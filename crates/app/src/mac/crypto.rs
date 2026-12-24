//! Ciphers, from macOS's CommonCrypto.

use std::ffi::{c_int, c_void};
use volant_core::seal::Crypto;

/// `CCHmacContext`: 96 words.
#[repr(C)]
struct HmacContext([u32; 96]);

extern "C" {
    fn CCRandomGenerateBytes(out: *mut u8, len: usize) -> c_int;
    fn CCCryptorCreateWithMode(op: u32, mode: u32, alg: u32, padding: u32, iv: *const u8, key: *const u8, key_len: usize, tweak: *const u8, tweak_len: usize, rounds: c_int, options: u32, out: *mut *mut c_void) -> c_int;
    fn CCCryptorUpdate(c: *mut c_void, from: *const u8, len: usize, to: *mut u8, room: usize, moved: *mut usize) -> c_int;
    fn CCCryptorRelease(c: *mut c_void) -> c_int;
    fn CCHmacInit(ctx: *mut HmacContext, alg: u32, key: *const u8, len: usize);
    fn CCHmacUpdate(ctx: *mut HmacContext, data: *const u8, len: usize);
    fn CCHmacFinal(ctx: *mut HmacContext, out: *mut u8);
    fn CCKeyDerivationPBKDF(alg: u32, pass: *const u8, pass_len: usize, salt: *const u8, salt_len: usize, prf: u32, rounds: u32, out: *mut u8, len: usize) -> c_int;
}

const ENCRYPT: u32 = 0;
const CTR: u32 = 4;
const CTR_BE: u32 = 2;
const AES: u32 = 0;
const HMAC_SHA256: u32 = 2;
const PBKDF2: u32 = 2;
const PRF_SHA512: u32 = 5;

struct Lib;

/// The system's crypto.
pub fn get() -> Result<&'static dyn Crypto, String> {
    Ok(&Lib)
}

/// Nothing may go on with a key or a cipher that isn't there.
fn must(code: c_int) {
    assert!(code == 0, "CommonCrypto: error {code}");
}

impl Crypto for Lib {
    fn random(&self, out: &mut [u8]) {
        // SAFETY: fills what it's given.
        must(unsafe { CCRandomGenerateBytes(out.as_mut_ptr(), out.len()) });
    }

    fn ctr(&self, key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) {
        if data.is_empty() {
            return;
        }
        let (mut c, mut moved) = (std::ptr::null_mut(), 0);
        // SAFETY: a stream cipher, which may write over what it reads.
        unsafe {
            must(CCCryptorCreateWithMode(ENCRYPT, CTR, AES, 0, iv.as_ptr(), key.as_ptr(), 32, std::ptr::null(), 0, 0, CTR_BE, &mut c));
            must(CCCryptorUpdate(c, data.as_ptr(), data.len(), data.as_mut_ptr(), data.len(), &mut moved));
            CCCryptorRelease(c);
        }
        assert!(moved == data.len(), "CommonCrypto: it stopped short");
    }

    fn mac(&self, key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
        let (mut ctx, mut out) = (HmacContext([0; 96]), [0; 32]);
        // SAFETY: the context is as big as the headers say.
        unsafe {
            CCHmacInit(&mut ctx, HMAC_SHA256, key.as_ptr(), 32);
            for p in parts {
                CCHmacUpdate(&mut ctx, p.as_ptr(), p.len());
            }
            CCHmacFinal(&mut ctx, out.as_mut_ptr());
        }
        out
    }

    fn stretch(&self, pass: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
        let mut out = [0; 32];
        // (As on Linux, where there has to be something to start with.)
        let pass = if pass.is_empty() { &b"\0"[..] } else { pass };
        // SAFETY: reads and fills what it's given.
        must(unsafe { CCKeyDerivationPBKDF(PBKDF2, pass.as_ptr(), pass.len(), salt.as_ptr(), salt.len(), PRF_SHA512, rounds, out.as_mut_ptr(), 32) });
        out
    }
}
