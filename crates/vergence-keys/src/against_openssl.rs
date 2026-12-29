//! libsodium's answers compared with OpenSSL's, which shares no code with it:
//! a mistake in one, or in how it was built for this processor, shows here.
//! Test-only; the program never links OpenSSL.

use crate::crypto::{Key, NONCE, TAG, open, seal, stretch};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use vergence_fuzz::{Rng, iters};

#[repr(C)]
struct Param {
    key: *const c_char,
    kind: c_uint,
    data: *mut c_void,
    size: usize,
    returned: usize,
}

const NUMBER: c_uint = 2;
const BYTES: c_uint = 5;

#[link(name = "crypto")]
unsafe extern "C" {
    fn OpenSSL_version_num() -> std::ffi::c_ulong;
    fn EVP_KDF_fetch(ctx: *mut c_void, name: *const c_char, props: *const c_char) -> *mut c_void;
    fn EVP_KDF_CTX_new(kdf: *mut c_void) -> *mut c_void;
    fn EVP_KDF_CTX_free(ctx: *mut c_void);
    fn EVP_KDF_free(kdf: *mut c_void);
    fn EVP_KDF_derive(ctx: *mut c_void, out: *mut u8, len: usize, params: *const Param) -> c_int;
    fn EVP_chacha20_poly1305() -> *const c_void;
    fn EVP_CIPHER_CTX_new() -> *mut c_void;
    fn EVP_CIPHER_CTX_free(ctx: *mut c_void);
    fn EVP_CIPHER_CTX_ctrl(ctx: *mut c_void, what: c_int, n: c_int, p: *mut c_void) -> c_int;
    fn EVP_EncryptInit_ex(ctx: *mut c_void, c: *const c_void, e: *mut c_void, k: *const u8, n: *const u8) -> c_int;
    fn EVP_EncryptUpdate(ctx: *mut c_void, out: *mut u8, n: *mut c_int, data: *const u8, len: c_int) -> c_int;
    fn EVP_EncryptFinal_ex(ctx: *mut c_void, out: *mut u8, n: *mut c_int) -> c_int;
}

/// Argon2id by OpenSSL, or None where it is too old to have it (before 3.2).
fn argon2id(password: &[u8], salt: &[u8], mut passes: u32, mut memory: u32) -> Option<[u8; 32]> {
    let mut lanes = 1u32;
    let bytes = |key: &'static CStr, b: &[u8]| Param {
        key: key.as_ptr(),
        kind: BYTES,
        data: b.as_ptr().cast_mut().cast(),
        size: b.len(),
        returned: usize::MAX,
    };
    let number = |key: &'static CStr, n: &mut u32| Param {
        key: key.as_ptr(),
        kind: NUMBER,
        data: (&raw mut *n).cast(),
        size: 4,
        returned: usize::MAX,
    };
    let params = [
        bytes(c"pass", password),
        bytes(c"salt", salt),
        number(c"iter", &mut passes),
        number(c"memcost", &mut memory),
        number(c"lanes", &mut lanes),
        Param { key: null(), kind: 0, data: null_mut(), size: 0, returned: 0 },
    ];
    let mut out = [0u8; 32];
    // SAFETY: OpenSSL's own objects, freed once; the parameters outlive the call.
    unsafe {
        let kdf = EVP_KDF_fetch(null_mut(), c"ARGON2ID".as_ptr(), null());
        if kdf.is_null() {
            return None;
        }
        let ctx = EVP_KDF_CTX_new(kdf);
        assert_eq!(EVP_KDF_derive(ctx, out.as_mut_ptr(), 32, params.as_ptr()), 1);
        EVP_KDF_CTX_free(ctx);
        EVP_KDF_free(kdf);
    }
    Some(out)
}

/// XChaCha20-Poly1305 from OpenSSL's ChaCha20-Poly1305 and HChaCha20 below, as
/// the draft defines it.
fn xchacha(key: &[u8; 32], nonce: &[u8; NONCE], ad: &[u8], plain: &[u8]) -> Vec<u8> {
    let sub = hchacha20(key, nonce[..16].try_into().unwrap());
    let mut short = [0u8; 12];
    short[4..].copy_from_slice(&nonce[16..]);
    let mut out = vec![0u8; plain.len() + TAG];
    let (mut n, mut last) = (0, [0u8; 16]);
    // SAFETY: OpenSSL's own object, freed once; every pointer with its length.
    unsafe {
        let ctx = EVP_CIPHER_CTX_new();
        let cipher = EVP_chacha20_poly1305();
        assert_eq!(EVP_EncryptInit_ex(ctx, cipher, null_mut(), sub.as_ptr(), short.as_ptr()), 1);
        if !ad.is_empty() {
            assert_eq!(EVP_EncryptUpdate(ctx, null_mut(), &mut n, ad.as_ptr(), ad.len() as c_int), 1);
        }
        if !plain.is_empty() {
            assert_eq!(EVP_EncryptUpdate(ctx, out.as_mut_ptr(), &mut n, plain.as_ptr(), plain.len() as c_int), 1);
        }
        assert_eq!(EVP_EncryptFinal_ex(ctx, last.as_mut_ptr(), &mut n), 1);
        // EVP_CTRL_AEAD_GET_TAG
        assert_eq!(EVP_CIPHER_CTX_ctrl(ctx, 0x10, 16, out[plain.len()..].as_mut_ptr().cast()), 1);
        EVP_CIPHER_CTX_free(ctx);
    }
    out
}

fn hchacha20(key: &[u8; 32], nonce: &[u8; 16]) -> [u8; 32] {
    let input = [&b"expand 32-byte k"[..], key, nonce].concat();
    let mut x: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes(input[4 * i..4 * i + 4].try_into().unwrap()));
    let mut quarter = |a: usize, b: usize, c: usize, d: usize| {
        for (left, right) in [(16, 12), (8, 7)] {
            x[a] = x[a].wrapping_add(x[b]);
            x[d] = (x[d] ^ x[a]).rotate_left(left);
            x[c] = x[c].wrapping_add(x[d]);
            x[b] = (x[b] ^ x[c]).rotate_left(right);
        }
    };
    for _ in 0..10 {
        (0..4).for_each(|i| quarter(i, i + 4, i + 8, i + 12));
        (0..4).for_each(|i| quarter(i, (i + 1) % 4 + 4, (i + 2) % 4 + 8, (i + 3) % 4 + 12));
    }
    std::array::from_fn(|i| x[if i < 16 { i / 4 } else { i / 4 + 8 }].to_le_bytes()[i % 4])
}

#[test]
fn hardening_agrees() {
    let mut rng = Rng::new(0x6172_676f);
    for i in 0..iters(150) {
        let (passes, memory) = (1 + rng.below(4) as u32, 8 + rng.below(3000) as u32);
        let len = if i % 17 == 0 { 0 } else { rng.below(200) };
        let password = rng.bytes(len);
        let salt: [u8; 16] = rng.bytes(16).try_into().unwrap();
        let Some(theirs) = argon2id(&password, &salt, passes, memory) else {
            // SAFETY: no arguments, no state.
            assert!(unsafe { OpenSSL_version_num() } < 0x3020_0000, "OpenSSL 3.2 and later have it");
            eprintln!("this OpenSSL has no Argon2id: not compared");
            return;
        };
        let ours = stretch(&password, &salt, passes, memory).unwrap();
        assert_eq!(ours.bytes(), theirs, "passes {passes}, {memory} KiB, {len} bytes");
    }
}

#[test]
fn sealing_agrees() {
    let mut rng = Rng::new(0x7365_616c);
    for i in 0..iters(3000) {
        // Every length across the vector paths' edges, then longer ones.
        let len = if i < 1300 { i } else { rng.below(70_000) };
        let ad_len = rng.below(400);
        let (plain, ad) = (rng.bytes(len), rng.bytes(ad_len));
        let (k, nonce): ([u8; 32], [u8; NONCE]) =
            (rng.bytes(32).try_into().unwrap(), rng.bytes(NONCE).try_into().unwrap());
        let key = Key::from_slice(&k).unwrap().unwrap();
        let sealed = seal(&key, &nonce, &ad, &plain).unwrap();
        assert!(sealed == xchacha(&k, &nonce, &ad, &plain), "{len} bytes");
        let mut back = vec![0; len];
        assert!(open(&key, &nonce, &ad, &sealed, &mut back) && back == plain);
    }
}
