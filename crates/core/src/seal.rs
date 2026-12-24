//! How the private folder's files are sealed: AES-256 in counter mode, then
//! HMAC-SHA256 over what came out, in chunks, so a film can be played from its
//! middle and nothing of a file is believed before it's checked. The ciphers
//! themselves are the system's ([`Crypto`]); this is only the format.
//!
//! A sealed file is `MAGIC`, 24 random bytes, and chunks of up to [`CHUNK`]
//! bytes, each with a 32-byte tag. Its keys are its own: made of the folder's
//! key, those random bytes and the file's name, so files can't trade places.
//! A tag covers the chunk's number and whether it's the last, so none can be
//! moved, left out or cut off without it showing.

use std::io::{self, Read, Seek, SeekFrom, Write};

const MAGIC: &[u8; 8] = b"VLNTSEA1";
const HEAD: u64 = 8 + 24;
const TAG: usize = 32;
/// Bytes of a file in one chunk.
pub const CHUNK: usize = 128 << 10;

/// What the system's crypto library does for us.
pub trait Crypto: Sync {
    fn random(&self, out: &mut [u8]);
    /// AES-256-CTR, in place, with a 128-bit big-endian counter from `iv`.
    fn ctr(&self, key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]);
    /// HMAC-SHA256 of the parts, one after another.
    fn mac(&self, key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32];
    /// PBKDF2-HMAC-SHA512: a key from a pass, slowly.
    fn stretch(&self, pass: &[u8], salt: &[u8], rounds: u32) -> [u8; 32];
}

/// A key. Wiped when it's dropped.
#[derive(PartialEq)]
pub struct Key(pub [u8; 32]);

impl Drop for Key {
    fn drop(&mut self) {
        for b in &mut self.0 {
            // SAFETY: a byte of ours. (Volatile, so that it isn't optimised away.)
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// One file's keys.
struct Pair {
    ctr: Key,
    mac: Key,
}

impl Pair {
    fn new(c: &dyn Crypto, key: &Key, name: &str, nonce: &[u8]) -> Self {
        let make = |what: &[u8]| Key(c.mac(&key.0, &[what, nonce, name.as_bytes()]));
        Pair { ctr: make(b"volant.ctr\0"), mac: make(b"volant.mac\0") }
    }

    fn iv(n: u64) -> [u8; 16] {
        let mut iv = [0; 16];
        iv[..8].copy_from_slice(&n.to_be_bytes());
        iv
    }

    fn tag(&self, c: &dyn Crypto, n: u64, last: bool, data: &[u8]) -> [u8; 32] {
        c.mac(&self.mac.0, &[&n.to_be_bytes(), &[last as u8], data])
    }

    fn open(&self, c: &dyn Crypto, n: u64, last: bool, chunk: &mut Vec<u8>) -> io::Result<()> {
        let end = chunk.len().checked_sub(TAG).ok_or_else(|| bad("cut off"))?;
        let want = self.tag(c, n, last, &chunk[..end]);
        // All of it, whatever's different: how long it takes tells nothing.
        if want.iter().zip(&chunk[end..]).fold(0, |d, (a, b)| d | (a ^ b)) != 0 {
            return Err(bad("it isn’t what was put there"));
        }
        chunk.truncate(end);
        c.ctr(&self.ctr.0, &Self::iv(n), chunk);
        Ok(())
    }
}

/// Fills `buf` as far as `from` goes.
fn fill(from: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut have = 0;
    while have < buf.len() {
        match from.read(&mut buf[have..]) {
            Ok(0) => break,
            Ok(n) => have += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(have)
}

/// Seals all of `from` into `to`. Returns how many bytes there were.
pub fn seal(c: &dyn Crypto, key: &Key, name: &str, from: &mut dyn Read, to: &mut dyn Write) -> io::Result<u64> {
    let mut nonce = [0; 24];
    c.random(&mut nonce);
    let pair = Pair::new(c, key, name, &nonce);
    to.write_all(MAGIC)?;
    to.write_all(&nonce)?;
    let (mut now, mut next) = (vec![0; CHUNK], vec![0; CHUNK]);
    let (mut have, mut n, mut total) = (fill(from, &mut now)?, 0, 0);
    loop {
        // (One ahead, to know which is the last.)
        let after = if have == CHUNK { fill(from, &mut next)? } else { 0 };
        let last = after == 0;
        c.ctr(&pair.ctr.0, &Pair::iv(n), &mut now[..have]);
        to.write_all(&now[..have])?;
        to.write_all(&pair.tag(c, n, last, &now[..have]))?;
        total += have as u64;
        if last {
            return Ok(total);
        }
        std::mem::swap(&mut now, &mut next);
        (have, n) = (after, n + 1);
    }
}

/// [`seal`], for a few bytes.
pub fn seal_bytes(c: &dyn Crypto, key: &Key, name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    let _ = seal(c, key, name, &mut { data }, &mut out);
    out
}

/// Whether what starts like this is a sealed file.
pub fn is_sealed(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// A file of the folder's being read: sealed, or as it is.
pub struct Reader<F> {
    file: F,
    len: u64,
    sealed: Option<Pair>,
    /// The chunk read last.
    at: Option<u64>,
    chunk: Vec<u8>,
}

impl<F: Read + Seek> Reader<F> {
    /// `plain`: whether it may be a file that isn't sealed.
    pub fn open(c: &dyn Crypto, key: Option<&Key>, plain: bool, name: &str, mut file: F) -> io::Result<Self> {
        let size = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        let mut head = [0; HEAD as usize];
        let n = fill(&mut file, &mut head)?;
        if !is_sealed(&head[..n]) {
            return if plain { Ok(Self { file, len: size, sealed: None, at: None, chunk: Vec::new() }) } else { Err(bad("it isn’t sealed")) };
        }
        let key = key.ok_or_else(|| bad("it’s locked"))?;
        let body = size.checked_sub(HEAD).ok_or_else(|| bad("cut off"))?;
        let each = (CHUNK + TAG) as u64;
        let chunks = body.div_ceil(each).max(1);
        let len = body.checked_sub(chunks * TAG as u64).ok_or_else(|| bad("cut off"))?;
        let mut r = Self { file, len, sealed: Some(Pair::new(c, key, name, &head[8..])), at: None, chunk: Vec::new() };
        // The last one says that it is: then the file's length is right too.
        r.load(c, chunks - 1)?;
        Ok(r)
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn load(&mut self, c: &dyn Crypto, n: u64) -> io::Result<()> {
        if self.at == Some(n) {
            return Ok(());
        }
        self.at = None;
        let each = (CHUNK + if self.sealed.is_some() { TAG } else { 0 }) as u64;
        let from = n * each + if self.sealed.is_some() { HEAD } else { 0 };
        self.file.seek(SeekFrom::Start(from))?;
        self.chunk.resize(each as usize, 0);
        let have = fill(&mut self.file, &mut self.chunk)?;
        self.chunk.truncate(have);
        if let Some(pair) = &self.sealed {
            pair.open(c, n, (n + 1) * CHUNK as u64 >= self.len, &mut self.chunk)?;
        }
        self.at = Some(n);
        Ok(())
    }

    /// Up to `most` bytes from `from` on.
    pub fn read_at(&mut self, c: &dyn Crypto, from: u64, most: usize) -> io::Result<Vec<u8>> {
        let end = self.len.min(from.saturating_add(most as u64));
        let mut out = Vec::with_capacity(end.saturating_sub(from) as usize);
        let mut at = from;
        while at < end {
            self.load(c, at / CHUNK as u64)?;
            let start = (at % CHUNK as u64) as usize;
            let part = self.chunk.get(start..self.chunk.len().min(start + (end - at) as usize)).filter(|p| !p.is_empty()).ok_or_else(|| bad("cut off"))?;
            out.extend_from_slice(part);
            at += part.len() as u64;
        }
        Ok(out)
    }

    /// All of it, a chunk at a time.
    pub fn copy(&mut self, c: &dyn Crypto, to: &mut dyn Write) -> io::Result<()> {
        let mut at = 0;
        while at < self.len {
            let part = self.read_at(c, at, CHUNK)?;
            to.write_all(&part)?;
            at += part.len() as u64;
        }
        Ok(())
    }
}

/// Reads through a [`Reader`] from its start.
pub struct Stream<'a, F>(pub &'a dyn Crypto, pub Reader<F>, pub u64);

impl<F: Read + Seek> Read for Stream<'_, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.1.read_at(self.0, self.2, buf.len().min(CHUNK))?;
        buf[..got.len()].copy_from_slice(&got);
        self.2 += got.len() as u64;
        Ok(got.len())
    }
}

/// How the folder's key is kept while there's a pass: sealed with a key made of
/// the pass, beside what that takes to make again.
#[derive(Clone, Debug, PartialEq)]
pub struct Lock {
    pub rounds: u32,
    salt: [u8; 32],
    wrapped: Vec<u8>,
    pub how: How,
}

/// Whether every file is sealed yet, or still is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// The pass is new: some files aren't yet.
    Sealing,
    Sealed,
    /// The pass is going: some files aren't any more.
    Opening,
}

/// The fewest rounds a pass goes through.
pub const ROUNDS: u32 = 600_000;

fn hex(b: &[u8]) -> String {
    crate::hash::hex(b)
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    s.len().is_multiple_of(2).then_some(())?;
    s.is_ascii().then_some(())?;
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

impl Lock {
    /// Locks `key` with a pass.
    pub fn new(c: &dyn Crypto, key: &Key, pass: &str, rounds: u32, how: How) -> Self {
        let mut salt = [0; 32];
        c.random(&mut salt);
        let with = Key(c.stretch(pass.as_bytes(), &salt, rounds));
        Lock { rounds, salt, wrapped: seal_bytes(c, &with, "pass", &key.0), how }
    }

    /// The key, if that's the pass.
    pub fn open(&self, c: &dyn Crypto, pass: &str) -> Option<Key> {
        let with = Key(c.stretch(pass.as_bytes(), &self.salt, self.rounds));
        let mut r = Reader::open(c, Some(&with), false, "pass", io::Cursor::new(&self.wrapped)).ok()?;
        Some(Key(r.read_at(c, 0, 32).ok()?.try_into().ok()?))
    }

    pub fn save(&self) -> String {
        let how = match self.how {
            How::Sealing => "sealing",
            How::Sealed => "sealed",
            How::Opening => "opening",
        };
        format!("volant private 1\nkdf=pbkdf2-hmac-sha512\nrounds={}\nsalt={}\nkey={}\nfiles={how}\n", self.rounds, hex(&self.salt), hex(&self.wrapped))
    }

    pub fn parse(t: &str) -> Option<Self> {
        let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
        t.starts_with("volant private 1\n").then_some(())?;
        Some(Lock {
            rounds: get("rounds")?.parse().ok().filter(|r| (1000..=100_000_000).contains(r))?,
            salt: unhex(get("salt")?)?.try_into().ok()?,
            wrapped: unhex(get("key")?)?,
            how: match get("files")? {
                "sealing" => How::Sealing,
                "opening" => How::Opening,
                _ => How::Sealed,
            },
        })
    }
}

/// How good a pass is: 0 (none) to 4. By its length and how many kinds of
/// characters it has, less what repeats.
pub fn strength(pass: &str) -> u8 {
    let kinds = [char::is_lowercase as fn(char) -> bool, char::is_uppercase, char::is_numeric, |c| !c.is_alphanumeric()];
    let room: f64 = kinds.iter().zip([26.0, 26.0, 10.0, 30.0]).filter(|(k, _)| pass.chars().any(|c| k(c))).map(|(_, n)| n).sum();
    let mut last = '\0';
    // A character that follows from the one before adds little.
    let worth: f64 = pass.chars().map(|c| {
        let step = (c as i64 - last as i64).abs();
        last = c;
        if step <= 1 { 0.3 } else { 1.0 }
    }).sum();
    let bits = worth * room.max(1.0).log2();
    match bits {
        _ if pass.is_empty() => 0,
        b if b < 28.0 => 1,
        b if b < 45.0 => 2,
        b if b < 65.0 => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::Sha256;

    /// Stands in for the system's, whose own tests are with it.
    struct Toy;

    impl Crypto for Toy {
        fn random(&self, out: &mut [u8]) {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            for (i, b) in out.iter_mut().enumerate() {
                *b = crate::hash::sha256(&(t + i as u128).to_be_bytes())[0];
            }
        }
        fn ctr(&self, key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) {
            for (i, block) in data.chunks_mut(32).enumerate() {
                let pad = self.mac(key, &[iv, &i.to_be_bytes()]);
                block.iter_mut().zip(pad).for_each(|(b, p)| *b ^= p);
            }
        }
        fn mac(&self, key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
            let mut h = Sha256::new();
            h.update(key);
            parts.iter().for_each(|p| h.update(p));
            h.finish()
        }
        fn stretch(&self, pass: &[u8], salt: &[u8], _: u32) -> [u8; 32] {
            self.mac(&[0; 32], &[salt, pass])
        }
    }

    fn open(key: &Key, name: &str, sealed: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        Reader::open(&Toy, Some(key), false, name, io::Cursor::new(sealed))?.copy(&Toy, &mut out)?;
        Ok(out)
    }

    #[test]
    fn what_goes_in_comes_out() {
        let key = Key([7; 32]);
        for n in [0, 1, 1000, CHUNK - 1, CHUNK, CHUNK + 1, CHUNK * 2, CHUNK * 3 + 17] {
            let data: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            let sealed = seal_bytes(&Toy, &key, "a", &data);
            assert!(open(&key, "a", &sealed).unwrap() == data, "{n}");
            let mut r = Reader::open(&Toy, Some(&key), false, "a", io::Cursor::new(&sealed)).unwrap();
            assert_eq!(r.len(), n as u64);
            for from in [0, n / 3, n.saturating_sub(5), n + 10] {
                let want = data.get(from..n.min(from + 5000).max(from)).unwrap_or(&[]);
                assert!(r.read_at(&Toy, from as u64, 5000).unwrap() == want, "{n} from {from}");
            }
        }
    }

    #[test]
    fn nothing_is_believed_that_was_touched() {
        let key = Key([7; 32]);
        let data = vec![5; CHUNK * 2 + 100];
        let good = seal_bytes(&Toy, &key, "a", &data);
        assert!(open(&key, "b", &good).is_err(), "another file's place");
        assert!(open(&Key([8; 32]), "a", &good).is_err(), "another key");
        let each = CHUNK + TAG;
        for cut in [1, 100 + TAG, 100 + TAG + 1, each + 100 + TAG, good.len() - 20, good.len()] {
            assert!(open(&key, "a", &good[..good.len() - cut]).is_err(), "cut by {cut}");
        }
        for at in [0, 9, 40, 32 + CHUNK, 32 + each + 3, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(open(&key, "a", &bad).is_err(), "changed at {at}");
        }
        let mut swapped = good.clone();
        let (a, b) = swapped[32..].split_at_mut(each);
        a.swap_with_slice(&mut b[..each]);
        assert!(open(&key, "a", &swapped).is_err(), "swapped");
        // The same thing twice looks different each time.
        assert_ne!(seal_bytes(&Toy, &key, "a", &data), good);
    }

    #[test]
    fn plain_files_only_where_they_may_be() {
        let read = |plain| Reader::open(&Toy, None, plain, "a", io::Cursor::new(b"hello")).and_then(|mut r| r.read_at(&Toy, 1, 3));
        assert_eq!(read(true).unwrap(), b"ell");
        assert!(read(false).is_err());
    }

    #[test]
    fn a_pass_opens_its_lock() {
        let key = Key([9; 32]);
        let lock = Lock::new(&Toy, &key, "blue heron", 1000, How::Sealed);
        let again = Lock::parse(&lock.save()).unwrap();
        assert_eq!(again, lock);
        assert!(again.open(&Toy, "blue heron").unwrap() == key);
        assert!(again.open(&Toy, "Blue heron").is_none());
        assert!(!lock.save().contains(&hex(&key.0)));
        assert!(Lock::parse("volant private 1\nrounds=5\n").is_none());
    }

    #[test]
    fn long_and_mixed_is_strong() {
        let s: Vec<u8> = ["", "1234", "aaaaaaaaaaaaaaaa", "sunrise", "tr4velling", "blue heron over Oslo", "k9!Vp2#xQz7&"].iter().map(|p| strength(p)).collect();
        assert_eq!(s[0], 0);
        assert!(s[1] == 1 && s[2] == 1 && s[3] <= 2 && s[5] >= 4 && s[6] >= 4, "{s:?}");
    }
}
