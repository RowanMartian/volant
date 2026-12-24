//! The private folder: where Mail, Notes and the Vault keep what they have.
//! It can have a pass. Then everything in it is encrypted (see
//! `volant_core::seal`), and it's read only once the pass is given, until it's
//! locked again.

use super::pages::News;
use super::{logins::away, mail, notes, stash};
use crate::os::{crypto, on_main, pages::tell, with, Browser};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use volant_core::seal::{self, Crypto, How, Key, Lock, Reader};

const PASS: &str = "pass";
/// The shortest pass there can be.
pub const SHORTEST: usize = 6;

/// The folder, for whoever may read it now.
pub struct Store {
    dir: PathBuf,
    key: Option<Arc<Key>>,
    /// New files are sealed.
    seals: bool,
    /// Files that aren't sealed are fine.
    plain: bool,
}

/// Files that are changed in place are written by one at a time, so that none
/// is sealed again as it was before the last change.
static GATE: Mutex<()> = Mutex::new(());

fn cipher() -> io::Result<&'static dyn Crypto> {
    crypto::get().map_err(io::Error::other)
}

/// Big, and never changed: these needn't wait for each other.
fn is_big(name: &str) -> bool {
    name.starts_with("file.")
}

impl Store {
    fn at(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn open(&self, name: &str) -> io::Result<Reader<File>> {
        Reader::open(cipher()?, self.key.as_deref(), self.plain, name, File::open(self.at(name))?)
    }

    pub fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut r = self.open(name)?;
        let len = usize::try_from(r.len()).map_err(io::Error::other)?;
        r.read_at(cipher()?, 0, len)
    }

    pub fn read_text(&self, name: &str) -> Option<String> {
        self.read(name).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Part of a file, and how long all of it is.
    #[cfg(any(target_os = "macos", test))]
    pub fn part(&self, name: &str, from: u64, most: usize) -> io::Result<(Vec<u8>, u64)> {
        let mut r = self.open(name)?;
        Ok((r.read_at(cipher()?, from, most)?, r.len()))
    }

    pub fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let _one = GATE.lock().unwrap_or_else(|e| e.into_inner());
        self.put(name, &mut { data }, self.seals).map(|_| ())
    }

    /// All that comes from `from`. Returns how much it was.
    pub fn write_from(&self, name: &str, from: &mut dyn Read) -> io::Result<u64> {
        self.put(name, from, self.seals)
    }

    fn put(&self, name: &str, from: &mut dyn Read, seals: bool) -> io::Result<u64> {
        let (path, tmp) = (self.at(name), self.at(&format!("{name}.new")));
        let done = (|| {
            let mut out = private_file(&tmp)?;
            let n = match &self.key {
                Some(key) if seals => seal::seal(cipher()?, key, name, from, &mut out)?,
                _ => io::copy(from, &mut out)?,
            };
            out.sync_all()?;
            fs::rename(&tmp, &path)?;
            Ok(n)
        })();
        if done.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        done
    }

    pub fn remove(&self, name: &str) {
        let _one = GATE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = fs::remove_file(self.at(name));
    }

    /// The names of the files that start like this.
    pub fn names(&self, start: &str) -> Vec<String> {
        names(&self.dir).into_iter().filter(|n| n.starts_with(start)).collect()
    }

    /// Seals every file that isn't, or opens every one that is.
    fn convert(&self, seals: bool) -> io::Result<()> {
        for name in names(&self.dir) {
            // (Big ones don't change, so there's no need to hold up the rest for them.)
            let _one = (!is_big(&name)).then(|| GATE.lock().unwrap_or_else(|e| e.into_inner()));
            let mut head = [0; 8];
            let sealed = match File::open(self.at(&name)).and_then(|mut f| f.read_exact(&mut head)) {
                Ok(()) => seal::is_sealed(&head),
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => false,
                // It was deleted meanwhile.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if sealed == seals {
                continue;
            }
            let r = Reader::open(cipher()?, self.key.as_deref(), true, &name, File::open(self.at(&name))?)?;
            self.put(&name, &mut seal::Stream(cipher()?, r, 0), seals)?;
        }
        Ok(())
    }
}

/// What's in the folder, but for the pass and what was left half-written.
fn names(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file()));
    all.filter_map(|e| e.file_name().into_string().ok()).filter(|n| n != PASS && !n.ends_with(".new") && !n.starts_with('.')).collect()
}

/// A new file that only its owner may read.
fn private_file(at: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(at)
}

fn save_pass(dir: &Path, lock: &Lock) -> io::Result<()> {
    let (at, tmp) = (dir.join(PASS), dir.join("pass.new"));
    let mut f = private_file(&tmp)?;
    f.write_all(lock.save().as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp, at)
}

#[derive(Default)]
pub struct State {
    /// The folder, once it's there and open.
    pub store: Option<Arc<Store>>,
    lock: Option<Lock>,
    /// It was looked at.
    known: bool,
    /// A pass is being tried, or set.
    pub busy: bool,
    /// Files are being sealed or opened, all of them.
    pub converting: bool,
    used: Option<Instant>,
}

impl State {
    pub fn has_pass(&self) -> bool {
        self.lock.is_some()
    }
    pub fn is_locked(&self) -> bool {
        self.lock.is_some() && self.store.is_none()
    }
}

/// `.noindex` keeps Spotlight out, and the dot GNOME's search.
fn folder(b: &Browser) -> PathBuf {
    b.paths.data.join(".private.noindex")
}

/// A page that needs the folder is there: gets it ready, if it isn't locked.
pub fn enter(b: &mut Browser) {
    touch(b);
    if b.locker.known {
        return;
    }
    b.locker.known = true;
    let dir = folder(b);
    make_folder(&dir);
    // (What was being written when Volant last ended.)
    for e in fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".new")) {
        let _ = fs::remove_file(e.path());
    }
    match fs::read_to_string(dir.join(PASS)) {
        Ok(text) => match Lock::parse(&text) {
            Some(lock) => b.locker.lock = Some(lock),
            // It's there but can't be read: nothing is overwritten for that.
            None => {
                b.locker.known = false;
                tell(b, News::Locker("The private folder’s pass file is damaged."));
            }
        },
        Err(_) => opened(b, Store { dir, key: None, seals: false, plain: true }),
    }
}

fn make_folder(dir: &Path) {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
}

fn opened(b: &mut Browser, store: Store) {
    b.locker.store = Some(Arc::new(store));
    touch(b);
    mail::opened(b);
    notes::opened(b);
    stash::opened(b);
}

/// Something in it was used: it isn't time to lock yet.
pub fn touch(b: &mut Browser) {
    b.locker.used = Some(Instant::now());
}

/// Tries a pass.
pub fn unlock(b: &mut Browser, pass: &str) {
    let Some(lock) = b.locker.lock.clone().filter(|_| b.locker.is_locked() && !b.locker.busy) else { return };
    b.locker.busy = true;
    tell(b, News::Locker(""));
    let pass = pass.to_string();
    away(move || lock.open(cipher().ok()?, &pass), |b, key| {
        b.locker.busy = false;
        let Some(key) = key else { return tell(b, News::Locker("That isn’t the pass.")) };
        let how = b.locker.lock.as_ref().map_or(How::Sealed, |l| l.how);
        opened(b, Store { dir: folder(b), key: Some(Arc::new(key)), seals: how != How::Opening, plain: how != How::Sealed });
        tell(b, News::Locker(""));
        // It was in the middle of something when Volant last ended.
        if how != How::Sealed {
            convert(b);
        }
    });
}

/// Locks it: what was read of it is forgotten.
pub fn lock(b: &mut Browser) {
    if b.locker.lock.is_none() || b.locker.store.is_none() || b.locker.converting {
        return;
    }
    // (What's typed but not saved yet, first.)
    notes::closing(b);
    b.locker.store = None;
    b.mail = Default::default();
    b.notes = Default::default();
    b.stash = Default::default();
    tell(b, News::Locker(""));
    crate::os::ui::update_bar(b);
}

/// Volant is ending.
pub fn quitting(b: &mut Browser) {
    notes::closing(b);
}

/// Once a minute: whether it's been long enough.
pub fn tick(b: &mut Browser) {
    let after = b.settings.lock_minutes as u64 * 60;
    if after > 0 && b.locker.used.is_some_and(|t| t.elapsed().as_secs() >= after) && !stash::is_busy(b) {
        lock(b);
    }
}

/// As many rounds as take this computer about half a second.
fn rounds(c: &dyn Crypto) -> u32 {
    let start = Instant::now();
    c.stretch(b"how fast", b"is this computer", 50_000);
    let each = start.elapsed().as_secs_f64() / 50_000.0;
    ((0.5 / each.max(1e-9)) as u32).clamp(seal::ROUNDS, 20_000_000)
}

/// Sets a pass, or changes it. `old`: the one there is.
pub fn set_pass(b: &mut Browser, old: &str, new: &str) {
    if b.locker.busy || b.locker.converting {
        return;
    }
    if new.chars().count() < SHORTEST {
        return tell(b, News::Locker("Make it at least 6 characters."));
    }
    let Some(store) = b.locker.store.clone() else { return };
    b.locker.busy = true;
    tell(b, News::Locker(""));
    let (dir, had, old, new) = (store.dir.clone(), b.locker.lock.clone(), old.to_string(), new.to_string());
    let make = move || -> Result<(Lock, Key), String> {
        let c = crypto::get()?;
        let (key, how) = match &had {
            Some(lock) => (lock.open(c, &old).ok_or("That isn’t the pass you have now.")?, lock.how),
            None => {
                let mut key = Key([0; 32]);
                c.random(&mut key.0);
                (key, How::Sealing)
            }
        };
        let lock = Lock::new(c, &key, &new, rounds(c), how);
        // It has to be there before anything is sealed with it, and has to work.
        save_pass(&dir, &lock).map_err(|e| format!("The pass couldn’t be saved: {e}"))?;
        let back = fs::read_to_string(dir.join(PASS)).ok().and_then(|t| Lock::parse(&t)?.open(c, &new));
        if back.as_ref() != Some(&key) {
            return Err("The pass couldn’t be saved.".into());
        }
        Ok((lock, key))
    };
    away(make, |b, made| {
        b.locker.busy = false;
        let (lock, key) = match made {
            Ok(m) => m,
            Err(e) => return tell(b, News::Locker(&e)),
        };
        let first = b.locker.lock.is_none();
        b.locker.lock = Some(lock);
        if first {
            replace(b, Store { dir: folder(b), key: Some(Arc::new(key)), seals: true, plain: true });
            convert(b);
        }
        tell(b, News::Locker(if first { "The pass is set. Everything is being encrypted." } else { "The pass is changed." }));
    });
}

/// Takes the pass away: everything is as it would be without.
pub fn clear_pass(b: &mut Browser, old: &str) {
    let Some(lock) = b.locker.lock.clone().filter(|_| b.locker.store.is_some() && !b.locker.busy && !b.locker.converting) else { return };
    b.locker.busy = true;
    tell(b, News::Locker(""));
    let old = old.to_string();
    away(move || lock.open(cipher().ok()?, &old), |b, key| {
        b.locker.busy = false;
        let Some(key) = key else { return tell(b, News::Locker("That isn’t the pass you have now.")) };
        if let Some(l) = &mut b.locker.lock {
            l.how = How::Opening;
            let _ = save_pass(&folder(b), b.locker.lock.as_ref().unwrap());
        }
        replace(b, Store { dir: folder(b), key: Some(Arc::new(key)), seals: false, plain: true });
        convert(b);
        tell(b, News::Locker("The pass is going. Everything is being decrypted."));
    });
}

/// The same folder, read and written another way from now on.
fn replace(b: &mut Browser, store: Store) {
    b.locker.store = Some(Arc::new(store));
    mail::moved(b);
}

/// Goes through every file until they're all as they should be.
fn convert(b: &mut Browser) {
    let Some(store) = b.locker.store.clone() else { return };
    let seals = store.seals;
    b.locker.converting = true;
    away(move || {
        // Twice: something may have been written the old way when it began.
        store.convert(seals).and_then(|_| store.convert(seals))
    }, move |b, done| {
        b.locker.converting = false;
        let dir = folder(b);
        let saved = done.and_then(|_| match b.locker.lock.as_mut() {
            Some(l) if seals => {
                l.how = How::Sealed;
                save_pass(&dir, l)
            }
            Some(_) => fs::remove_file(dir.join(PASS)),
            None => Ok(()),
        });
        if let Err(e) = saved {
            // What's done is done, and the rest goes on at the next start.
            return tell(b, News::Locker(&format!("Not everything could be changed: {e}")));
        }
        let key = b.locker.store.as_ref().and_then(|s| s.key.clone());
        if !seals {
            b.locker.lock = None;
        }
        replace(b, Store { dir, key: key.filter(|_| seals), seals, plain: !seals });
        tell(b, News::Locker(if seals { "Everything is encrypted." } else { "The pass is gone." }));
    });
}

/// Runs `job` elsewhere with the folder, and `then` here if it's still open.
pub fn work<T: Send + 'static>(b: &Browser, job: impl FnOnce(&Store) -> T + Send + 'static, then: impl FnOnce(&mut Browser, T) + Send + 'static) {
    let Some(store) = b.locker.store.clone() else { return };
    std::thread::spawn(move || {
        let got = job(&store);
        on_main(move || with(move |b| if b.locker.store.is_some() { then(b, got) }));
    });
}

/// What a page's words to the folder mean.
pub fn handle(b: &mut Browser, cmd: &str, value: &str) {
    match cmd {
        "lockerUnlock" => unlock(b, value),
        "lockerLock" => lock(b),
        "lockerSet" => {
            let (old, new) = value.split_once('\n').unwrap_or(("", value));
            set_pass(b, old, new)
        }
        "lockerClear" => clear_pass(b, value),
        "lockerTouch" => touch(b),
        // A page of the Mac's is there, and wants what it shows.
        #[cfg(target_os = "macos")]
        "lockerEnter" => {
            enter(b);
            tell(b, News::Locker(""));
            if b.locker.store.is_some() {
                match value {
                    "mail" => {
                        mail::look(b, volant_core::imap::Role::Inbox);
                        tell(b, News::Mail(None));
                    }
                    "notes" => tell(b, News::Notes),
                    _ => tell(b, News::Shelf),
                }
            }
        }
        // Nothing's to be said any more.
        "lockerSaid" => tell(b, News::Locker("")),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        volant_core::hash::hex(b)
    }

    #[test]
    fn the_systems_ciphers_are_the_ones_we_mean() {
        let c = crypto::get().unwrap();
        // NIST SP 800-38A, F.5.5: AES-256-CTR.
        let key: [u8; 32] = std::array::from_fn(|i| [0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae, 0xf0, 0x85, 0x7d, 0x77, 0x81, 0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61, 0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3, 0x09, 0x14, 0xdf, 0xf4][i]);
        let iv: [u8; 16] = std::array::from_fn(|i| 0xf0 + i as u8);
        let mut data = [0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a, 0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51];
        c.ctr(&key, &iv, &mut data);
        assert_eq!(hex(&data), "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c5");
        // HMAC-SHA256 of "Hi There" (RFC 4231, with its key filled up with zeros, as HMAC does).
        let mut key = [0; 32];
        key[..20].fill(0x0b);
        assert_eq!(hex(&c.mac(&key, &[b"Hi ", b"", b"There"])), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        // PBKDF2-HMAC-SHA512 (as OpenSSL and Python have it).
        assert_eq!(hex(&c.stretch(b"password", b"salt", 1000)), "afe6c5530785b6cc6b1c6453384731bd5ee432ee549fd42fb6695779ad8a1c5b");
        let (mut a, mut b) = ([0; 40], [0; 40]);
        c.random(&mut a);
        c.random(&mut b);
        assert_ne!(a, b);
    }

    fn store(dir: &Path, key: Option<u8>, seals: bool, plain: bool) -> Store {
        Store { dir: dir.into(), key: key.map(|k| Arc::new(Key([k; 32]))), seals, plain }
    }

    #[test]
    fn a_folder_is_sealed_and_opened_again() {
        let dir = std::env::temp_dir().join(format!("volant-locker-{}", std::process::id()));
        make_folder(&dir);
        let big = vec![42; 300_000];
        let before = store(&dir, None, false, true);
        before.write("note.1", b"hello").unwrap();
        before.write("empty", b"").unwrap();
        before.write_from("file.1", &mut &big[..]).unwrap();
        assert_eq!(fs::read(dir.join("note.1")).unwrap(), b"hello");

        store(&dir, Some(1), true, true).convert(true).unwrap();
        for n in ["note.1", "empty", "file.1"] {
            assert!(seal::is_sealed(&fs::read(dir.join(n)).unwrap()), "{n}");
        }
        let sealed = store(&dir, Some(1), true, false);
        assert_eq!(sealed.read("note.1").unwrap(), b"hello");
        assert_eq!(sealed.read("empty").unwrap(), b"");
        assert!(sealed.read("file.1").unwrap() == big);
        assert_eq!(sealed.part("file.1", 299_990, 100).unwrap(), (vec![42; 10], 300_000));
        assert!(before.read("note.1").is_err() && store(&dir, Some(2), true, false).read("note.1").is_err());
        // Someone puts in a file of their own.
        fs::write(dir.join("note.2"), "not yours").unwrap();
        assert!(sealed.read("note.2").is_err());
        fs::remove_file(dir.join("note.2")).unwrap();
        sealed.write("note.3", b"new").unwrap();
        assert!(seal::is_sealed(&fs::read(dir.join("note.3")).unwrap()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(dir.join("note.3")).unwrap().permissions().mode() & 0o777, 0o600);

        store(&dir, Some(1), false, true).convert(false).unwrap();
        assert_eq!((fs::read(dir.join("note.1")).unwrap(), fs::read(dir.join("note.3")).unwrap()), (b"hello".to_vec(), b"new".to_vec()));
        assert!(fs::read(dir.join("file.1")).unwrap() == big);
        let mut left = names(&dir);
        left.sort();
        assert_eq!(left, ["empty", "file.1", "note.1", "note.3"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
