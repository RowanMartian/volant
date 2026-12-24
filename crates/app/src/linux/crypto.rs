//! Ciphers, from libgcrypt, which WebKitGTK brings along.

use super::ffi::{Str, P};
use std::ffi::{c_int, c_uint, c_ulong};
use std::sync::OnceLock;
use volant_core::seal::Crypto;

extern "C" {
    fn dlopen(name: Str, how: c_int) -> P;
    fn dlsym(lib: P, name: Str) -> P;
    fn getrandom(out: *mut u8, len: usize, flags: c_uint) -> isize;
}

/// What we use of libgcrypt.
pub struct Lib {
    cipher_open: unsafe extern "C" fn(*mut P, c_int, c_int, c_uint) -> c_uint,
    cipher_setkey: unsafe extern "C" fn(P, *const u8, usize) -> c_uint,
    cipher_setctr: unsafe extern "C" fn(P, *const u8, usize) -> c_uint,
    cipher_encrypt: unsafe extern "C" fn(P, *mut u8, usize, *const u8, usize) -> c_uint,
    cipher_close: unsafe extern "C" fn(P),
    mac_open: unsafe extern "C" fn(*mut P, c_int, c_uint, P) -> c_uint,
    mac_setkey: unsafe extern "C" fn(P, *const u8, usize) -> c_uint,
    mac_write: unsafe extern "C" fn(P, *const u8, usize) -> c_uint,
    mac_read: unsafe extern "C" fn(P, *mut u8, *mut usize) -> c_uint,
    mac_close: unsafe extern "C" fn(P),
    kdf: unsafe extern "C" fn(*const u8, usize, c_int, c_int, *const u8, usize, c_ulong, usize, *mut u8) -> c_uint,
}

const AES256: c_int = 9;
const CTR: c_int = 6;
const HMAC_SHA256: c_int = 101;
const PBKDF2: c_int = 34;
const SHA512: c_int = 10;

/// The system's crypto, or why there's none.
pub fn get() -> Result<&'static dyn Crypto, String> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    let load = || unsafe {
        let lib = dlopen(c"libgcrypt.so.20".as_ptr(), 2);
        let f = |name: Str| if lib.is_null() { None } else { Some(dlsym(lib, name)).filter(|p| !p.is_null()) };
        // SAFETY: these are their types in libgcrypt 1.8's headers, and since. Asking
        // for its version starts it, if WebKit hasn't yet.
        let version: unsafe extern "C" fn(Str) -> Str = std::mem::transmute(f(c"gcry_check_version".as_ptr())?);
        if version(c"1.8.0".as_ptr()).is_null() {
            return None;
        }
        Some(Lib {
            cipher_open: std::mem::transmute::<P, _>(f(c"gcry_cipher_open".as_ptr())?),
            cipher_setkey: std::mem::transmute::<P, _>(f(c"gcry_cipher_setkey".as_ptr())?),
            cipher_setctr: std::mem::transmute::<P, _>(f(c"gcry_cipher_setctr".as_ptr())?),
            cipher_encrypt: std::mem::transmute::<P, _>(f(c"gcry_cipher_encrypt".as_ptr())?),
            cipher_close: std::mem::transmute::<P, _>(f(c"gcry_cipher_close".as_ptr())?),
            mac_open: std::mem::transmute::<P, _>(f(c"gcry_mac_open".as_ptr())?),
            mac_setkey: std::mem::transmute::<P, _>(f(c"gcry_mac_setkey".as_ptr())?),
            mac_write: std::mem::transmute::<P, _>(f(c"gcry_mac_write".as_ptr())?),
            mac_read: std::mem::transmute::<P, _>(f(c"gcry_mac_read".as_ptr())?),
            mac_close: std::mem::transmute::<P, _>(f(c"gcry_mac_close".as_ptr())?),
            kdf: std::mem::transmute::<P, _>(f(c"gcry_kdf_derive".as_ptr())?),
        })
    };
    LIB.get_or_init(load).as_ref().map(|l| l as &dyn Crypto).ok_or_else(|| "libgcrypt isn’t installed".into())
}

/// Nothing may go on with a key or a cipher that isn't there.
fn must(code: c_uint) {
    assert!(code == 0, "libgcrypt: error {}", code & 0xffff);
}

impl Crypto for Lib {
    fn random(&self, out: &mut [u8]) {
        for part in out.chunks_mut(256) {
            // SAFETY: up to 256 bytes always come whole.
            assert!(unsafe { getrandom(part.as_mut_ptr(), part.len(), 0) } == part.len() as isize, "no random numbers");
        }
    }

    fn ctr(&self, key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) {
        if data.is_empty() {
            return;
        }
        unsafe {
            let mut h = std::ptr::null_mut();
            must((self.cipher_open)(&mut h, AES256, CTR, 0));
            must((self.cipher_setkey)(h, key.as_ptr(), 32));
            must((self.cipher_setctr)(h, iv.as_ptr(), 16));
            // (No input: it's what's there already.)
            must((self.cipher_encrypt)(h, data.as_mut_ptr(), data.len(), std::ptr::null(), 0));
            (self.cipher_close)(h);
        }
    }

    fn mac(&self, key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
        let (mut out, mut len) = ([0; 32], 32);
        unsafe {
            let mut h = std::ptr::null_mut();
            must((self.mac_open)(&mut h, HMAC_SHA256, 0, std::ptr::null_mut()));
            must((self.mac_setkey)(h, key.as_ptr(), 32));
            for p in parts {
                must((self.mac_write)(h, p.as_ptr(), p.len()));
            }
            must((self.mac_read)(h, out.as_mut_ptr(), &mut len));
            (self.mac_close)(h);
        }
        assert!(len == 32, "libgcrypt: a short tag");
        out
    }

    fn stretch(&self, pass: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
        let mut out = [0; 32];
        // (It wants something to start with, even of nothing.)
        let pass = if pass.is_empty() { &b"\0"[..] } else { pass };
        unsafe { must((self.kdf)(pass.as_ptr(), pass.len(), PBKDF2, SHA512, salt.as_ptr(), salt.len(), rounds as c_ulong, 32, out.as_mut_ptr())) };
        out
    }
}
