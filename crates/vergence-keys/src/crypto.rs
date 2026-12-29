//! The few libsodium calls used, declared by hand (libsodium is borrowed,
//! docs/borrowed-review.md; no bindings crate), and memory for keys.
//!
//! Rules every call here keeps, because the library leaves them to its user:
//!
//! - the stack is wiped after each call that touches a key: pieces of keys
//!   stay on it otherwise;
//! - every return value is looked at;
//! - lengths are checked here, since a too short BLAKE2b key is not refused;
//! - [ready] compares known answers before the first use.

use crate::Error;
use std::ffi::{c_char, c_int, c_ulonglong, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

#[link(name = "sodium")]
unsafe extern "C" {
    fn sodium_init() -> c_int;
    fn sodium_malloc(size: usize) -> *mut c_void;
    fn sodium_free(ptr: *mut c_void);
    fn sodium_mlock(addr: *mut c_void, len: usize) -> c_int;
    fn sodium_stackzero(len: usize);
    fn sodium_memzero(ptr: *mut c_void, len: usize);
    fn randombytes_buf(buf: *mut c_void, size: usize);
    fn crypto_pwhash(
        out: *mut u8,
        outlen: c_ulonglong,
        passwd: *const c_char,
        passwdlen: c_ulonglong,
        salt: *const u8,
        opslimit: c_ulonglong,
        memlimit: usize,
        alg: c_int,
    ) -> c_int;
    fn crypto_generichash(
        out: *mut u8,
        outlen: usize,
        input: *const u8,
        inlen: c_ulonglong,
        key: *const u8,
        keylen: usize,
    ) -> c_int;
    fn crypto_aead_xchacha20poly1305_ietf_encrypt(
        c: *mut u8,
        clen: *mut c_ulonglong,
        m: *const u8,
        mlen: c_ulonglong,
        ad: *const u8,
        adlen: c_ulonglong,
        nsec: *const u8,
        npub: *const u8,
        k: *const u8,
    ) -> c_int;
    fn crypto_aead_xchacha20poly1305_ietf_decrypt(
        m: *mut u8,
        mlen: *mut c_ulonglong,
        nsec: *mut u8,
        c: *const u8,
        clen: c_ulonglong,
        ad: *const u8,
        adlen: c_ulonglong,
        npub: *const u8,
        k: *const u8,
    ) -> c_int;
}

/// Argon2id, version 1.3 (crypto_pwhash_ALG_ARGON2ID13).
const ARGON2ID13: c_int = 2;
/// What is wiped below a call: more than any of these calls uses.
const STACK: usize = 65536;

pub const NONCE: usize = 24;
pub const TAG: usize = 16;
/// What sealing adds when the nonce goes with it.
pub const SEAL: usize = NONCE + TAG;
pub const SALT: usize = 16;

/// Runs a call that touches a key, then wipes the stack it used. Not inlined,
/// so that the call's frames and the wiped ones start at the same place.
#[inline(never)]
fn wiping<R>(call: impl FnOnce() -> R) -> R {
    let r = call();
    // SAFETY: writes only below this frame.
    unsafe { sodium_stackzero(STACK) };
    r
}

/// Wipes ordinary memory, in a way the compiler does not leave out.
pub fn wipe(bytes: &mut [u8]) {
    // SAFETY: the slice's own memory.
    unsafe { sodium_memzero(bytes.as_mut_ptr().cast(), bytes.len()) }
}

/// Ordinary memory that is wiped when dropped, for the opened list. Made at
/// its full size: one that grew would leave copies behind.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Wiped(pub Vec<u8>);

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::ops::Deref for Wiped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for Wiped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

/// Memory for a secret: between guard pages, out of swap and core files, wiped
/// when dropped. It cannot be copied, and printing it shows no byte.
pub struct Locked {
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: the memory is owned, and changed only through &mut.
unsafe impl Send for Locked {}
// SAFETY: as above.
unsafe impl Sync for Locked {}

impl Locked {
    /// Zeroed memory of len bytes.
    pub fn new(len: usize) -> Result<Locked, Error> {
        ready()?;
        Locked::unchecked(len)
    }

    fn unchecked(len: usize) -> Result<Locked, Error> {
        // SAFETY: plain allocation; null is looked at.
        let ptr = unsafe { sodium_malloc(len) }.cast::<u8>();
        let mut made = Locked { ptr: NonNull::new(ptr).ok_or(Error::NoMemory)?, len };
        // sodium_malloc says nothing when its lock failed; locking again is
        // harmless and answers. One byte at least: a length of 0 always succeeds.
        // SAFETY: the allocation's own pages (the byte before is its canary, same page).
        if unsafe { sodium_mlock(made.ptr.as_ptr().sub(1).cast(), len + 1) } != 0 {
            return Err(Error::NotLocked);
        }
        made.fill(0);
        Ok(made)
    }

    pub fn random(len: usize) -> Result<Locked, Error> {
        let mut made = Locked::new(len)?;
        random(&mut made)?;
        Ok(made)
    }

    /// A copy of bytes; the caller wipes its own.
    pub fn from_slice(bytes: &[u8]) -> Result<Locked, Error> {
        let mut made = Locked::new(bytes.len())?;
        made.copy_from_slice(bytes);
        Ok(made)
    }
}

impl std::ops::Deref for Locked {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: len bytes, initialized by sodium_malloc and unchecked().
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl std::ops::DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and borrowed alone.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: from sodium_malloc, freed once; it wipes first.
        unsafe { sodium_free(self.ptr.as_ptr().cast()) }
    }
}

impl std::fmt::Debug for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Locked({} bytes)", self.len)
    }
}

/// A key of N bytes. The length is part of the type, so none is ever short.
#[derive(Debug)]
pub struct Key<const N: usize>(Locked);

impl<const N: usize> Key<N> {
    pub fn random() -> Result<Key<N>, Error> {
        Ok(Key(Locked::random(N)?))
    }

    /// A copy of bytes; the caller wipes its own. None for another length.
    pub fn from_slice(bytes: &[u8]) -> Result<Option<Key<N>>, Error> {
        if bytes.len() != N {
            return Ok(None);
        }
        Ok(Some(Key(Locked::from_slice(bytes)?)))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn zeroed() -> Result<Key<N>, Error> {
        Ok(Key(Locked::new(N)?))
    }

    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    /// The key for one purpose, made from this one: BLAKE2b keyed with it, over
    /// the purpose's label and what it is bound to. Labels differ, and what
    /// follows each has a fixed length, so no two inputs meet.
    pub(crate) fn derive(&self, label: &str, bound: &[&[u8]]) -> Result<Key<32>, Error> {
        const { assert!(N >= 16 && N <= 64) };
        let mut input = Locked::new(label.len() + bound.iter().map(|b| b.len()).sum::<usize>())?;
        let mut at = 0;
        for part in std::iter::once(label.as_bytes()).chain(bound.iter().copied()) {
            input[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        let mut out = Key::zeroed()?;
        blake2b(out.bytes_mut(), &input, self.bytes())?;
        Ok(out)
    }
}

/// Random bytes from the kernel. libsodium ends the program rather than give
/// weak ones.
pub fn random(out: &mut [u8]) -> Result<(), Error> {
    ready()?;
    // SAFETY: the slice's own memory.
    unsafe { randombytes_buf(out.as_mut_ptr().cast(), out.len()) };
    Ok(())
}

pub fn random_array<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0; N];
    random(&mut out)?;
    Ok(out)
}

/// The password made slow to guess: Argon2id, one lane.
pub(crate) fn stretch(password: &[u8], salt: &[u8; SALT], passes: u32, memory_kib: u32) -> Result<Key<32>, Error> {
    ready()?;
    stretch_unchecked(password, salt, passes, memory_kib)
}

fn stretch_unchecked(password: &[u8], salt: &[u8; SALT], passes: u32, memory_kib: u32) -> Result<Key<32>, Error> {
    let memory = usize::try_from(u64::from(memory_kib) * 1024).map_err(|_| Error::NoMemory)?;
    let mut out = Key(Locked::unchecked(32)?);
    let p = out.bytes_mut().as_mut_ptr();
    // SAFETY: out has 32 bytes, the salt 16, the password its length.
    let r = wiping(|| unsafe {
        crypto_pwhash(
            p,
            32,
            password.as_ptr().cast(),
            password.len() as c_ulonglong,
            salt.as_ptr(),
            passes.into(),
            memory,
            ARGON2ID13,
        )
    });
    // The format's limits are inside the library's, so memory is what is left.
    if r == 0 { Ok(out) } else { Err(Error::NoMemory) }
}

fn blake2b(out: &mut [u8], input: &[u8], key: &[u8]) -> Result<(), Error> {
    if !(16..=64).contains(&out.len()) || !(key.is_empty() || (16..=64).contains(&key.len())) {
        return Err(Error::Library("a length BLAKE2b is not used with"));
    }
    let (o, n) = (out.as_mut_ptr(), out.len());
    // SAFETY: each pointer with its own slice's length.
    let r = wiping(|| unsafe {
        crypto_generichash(o, n, input.as_ptr(), input.len() as c_ulonglong, key.as_ptr(), key.len())
    });
    if r == 0 { Ok(()) } else { Err(Error::Library("BLAKE2b failed")) }
}

/// Seals plain bound to ad, under a nonce the caller drew at random for
/// this one seal. XChaCha20-Poly1305: the tag is at the end.
pub(crate) fn seal(key: &Key<32>, nonce: &[u8; NONCE], ad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = vec![0u8; plain.len() + TAG];
    let mut n: c_ulonglong = 0;
    let (o, np) = (out.as_mut_ptr(), &raw mut n);
    // SAFETY: out has the plain text's length and the tag's; nonce 24 bytes, key 32.
    let r = wiping(|| unsafe {
        crypto_aead_xchacha20poly1305_ietf_encrypt(
            o,
            np,
            plain.as_ptr(),
            plain.len() as c_ulonglong,
            ad.as_ptr(),
            ad.len() as c_ulonglong,
            std::ptr::null(),
            nonce.as_ptr(),
            key.bytes().as_ptr(),
        )
    });
    if r == 0 && n == out.len() as c_ulonglong { Ok(out) } else { Err(Error::Library("sealing failed")) }
}

/// Opens what [seal] made, into out, which has the plain text's length.
/// False, and out all zeros, when anything at all was changed.
#[must_use]
pub(crate) fn open(key: &Key<32>, nonce: &[u8; NONCE], ad: &[u8], sealed: &[u8], out: &mut [u8]) -> bool {
    if sealed.len() != out.len() + TAG {
        out.fill(0);
        return false;
    }
    let mut n: c_ulonglong = 0;
    let (o, np) = (out.as_mut_ptr(), &raw mut n);
    // SAFETY: lengths as checked above; nonce 24 bytes, key 32.
    let r = wiping(|| unsafe {
        crypto_aead_xchacha20poly1305_ietf_decrypt(
            o,
            np,
            std::ptr::null_mut(),
            sealed.as_ptr(),
            sealed.len() as c_ulonglong,
            ad.as_ptr(),
            ad.len() as c_ulonglong,
            nonce.as_ptr(),
            key.bytes().as_ptr(),
        )
    });
    let whole = r == 0 && n == out.len() as c_ulonglong;
    if !whole {
        out.fill(0);
    }
    whole
}

/// [seal] with a fresh nonce, which goes in front.
pub(crate) fn seal_with_nonce(key: &Key<32>, ad: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    let nonce = random_array::<NONCE>()?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&seal(key, &nonce, ad, plain)?);
    Ok(out)
}

/// Opens what [seal_with_nonce] made. None when it was changed or is not one.
pub(crate) fn open_with_nonce(key: &Key<32>, ad: &[u8], sealed: &[u8]) -> Result<Option<Locked>, Error> {
    let Some((nonce, rest)) = sealed.split_first_chunk::<NONCE>() else { return Ok(None) };
    let Some(len) = rest.len().checked_sub(TAG) else { return Ok(None) };
    let mut out = Locked::new(len)?;
    Ok(open(key, nonce, ad, rest, &mut out).then_some(out))
}

/// Starts the library and compares known answers, once. A library that was
/// built wrong, or replaced, is found here and not in a file nobody can open.
pub fn ready() -> Result<(), Error> {
    static READY: OnceLock<Result<(), &'static str>> = OnceLock::new();
    if let Some(known) = READY.get() {
        return known.map_err(Error::Library);
    }
    match known_answers() {
        // Kept for the run. A lack of memory is not: it may pass.
        Ok(()) => READY.get_or_init(|| Ok(())).map_err(Error::Library),
        Err(Error::Library(what)) => READY.get_or_init(|| Err(what)).map_err(Error::Library),
        Err(e) => Err(e),
    }
}

fn known_answers() -> Result<(), Error> {
    // SAFETY: may be called at any time; below 0 is a failure, 1 "already".
    if unsafe { sodium_init() } < 0 {
        return Err(Error::Library("it did not start"));
    }

    // BLAKE2b, the published answers: "abc", and an empty input under a key.
    let mut out = [0u8; 64];
    blake2b(&mut out, b"abc", &[])?;
    let abc = hex::<64>(
        "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d1\
         7d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
    );
    let count: [u8; 64] = std::array::from_fn(|i| i as u8);
    let mut keyed = [0u8; 64];
    blake2b(&mut keyed, &[], &count)?;
    let empty = hex::<64>(
        "10ebb67700b1868efb4417987acf4690ae9d972fb7a590c2f02871799aaa4786\
         b5e996e8f0f4eb981fc214b005f42d2ff4233499391653df7aefcbc13fc51568",
    );
    if out != abc || keyed != empty {
        return Err(Error::Library("BLAKE2b gave a wrong answer"));
    }

    // XChaCha20-Poly1305, the example in draft-irtf-cfrg-xchacha: the first
    // block, and the tag, which covers all of it.
    let mut key = Key::<32>(Locked::unchecked(32)?);
    key.bytes_mut().iter_mut().zip(0x80u8..).for_each(|(k, v)| *k = v);
    let nonce: [u8; NONCE] = std::array::from_fn(|i| 0x40 + i as u8);
    let ad = hex::<12>("50515253c0c1c2c3c4c5c6c7");
    let plain = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, \
                  sunscreen would be it.";
    let mut sealed = seal(&key, &nonce, &ad, plain)?;
    let good = sealed[..16] == hex::<16>("bd6d179d3e83d43b9576579493c0e939")
        && sealed[plain.len()..] == hex::<16>("c0875924c1c7987947deafd8780acf49");
    let mut back = [0u8; 114];
    if !good || !open(&key, &nonce, &ad, &sealed, &mut back) || &back != plain {
        return Err(Error::Library("XChaCha20-Poly1305 gave a wrong answer"));
    }
    sealed[3] ^= 1;
    if open(&key, &nonce, &ad, &sealed, &mut back) || back != [0; 114] {
        return Err(Error::Library("a changed message was accepted"));
    }

    // Argon2id at 64 KiB. The RFC's example uses four lanes and a secret, which
    // libsodium does not offer, so this answer was made with OpenSSL 3.5.
    let salt: [u8; SALT] = std::array::from_fn(|i| i as u8);
    let hard = stretch_unchecked(b"correct horse battery staple", &salt, 3, 64)?;
    if hard.bytes() != hex::<32>("bc240e180a205bd2e782cdc64983f247e76aeb8fb2133aec1570b70cccd68bff") {
        return Err(Error::Library("Argon2id gave a wrong answer"));
    }
    Ok(())
}

/// Bytes from their hexadecimal digits, for the constants above.
pub(crate) fn hex<const N: usize>(digits: &str) -> [u8; N] {
    let value = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    let d = digits.as_bytes();
    std::array::from_fn(|i| value(d[2 * i]) << 4 | value(d[2 * i + 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answers_hold() {
        ready().unwrap();
    }

    #[test]
    fn locked_memory_is_zeroed_and_shows_nothing() {
        for len in [0, 1, 32, 5000] {
            let mut l = Locked::new(len).unwrap();
            assert!(l.iter().all(|b| *b == 0) && l.len() == len);
            l.fill(7);
            assert_eq!(format!("{l:?}"), format!("Locked({len} bytes)"));
        }
    }

    #[test]
    fn a_key_has_its_length() {
        assert!(Key::<16>::from_slice(&[1; 15]).unwrap().is_none());
        assert!(Key::<16>::from_slice(&[1; 16]).unwrap().is_some());
        assert!(blake2b(&mut [0; 32], b"x", &[1; 15]).is_err(), "a short key is refused, not ignored");
    }

    #[test]
    fn short_or_changed_seals_do_not_open() {
        let key = Key::random().unwrap();
        let sealed = seal_with_nonce(&key, b"ad", b"secret").unwrap();
        assert_eq!(&*open_with_nonce(&key, b"ad", &sealed).unwrap().unwrap(), b"secret");
        assert!(open_with_nonce(&key, b"da", &sealed).unwrap().is_none());
        for n in 0..sealed.len() {
            assert!(open_with_nonce(&key, b"ad", &sealed[..n]).unwrap().is_none());
        }
    }

    /// Runs f on a stack of its own and counts the 8-byte pieces of secrets
    /// left on it: the leftovers this module's wiping is for.
    fn left_on_stack(f: impl FnOnce() -> Vec<Locked> + Send) -> usize {
        // A thread's stack is unmapped at its end, so it is read from inside,
        // well below the frame that ran f. Copied first and compared after:
        // comparing puts the secrets on this same stack.
        #[inline(never)]
        fn below(copy: &mut [u8]) {
            let here = 0u8;
            let from = &raw const here as usize - 512 - copy.len();
            for (i, b) in copy.iter_mut().enumerate() {
                // SAFETY: this thread's own mapped stack, 1 MiB of it.
                *b = unsafe { std::ptr::read_volatile((from + i) as *const u8) };
            }
        }
        let run = move || {
            let mut copy = vec![0u8; 48 * 1024];
            let secrets = f();
            below(&mut copy);
            let pieces: Vec<&[u8]> = secrets.iter().flat_map(|s| s.as_chunks::<8>().0).map(|c| &c[..]).collect();
            copy.windows(8).filter(|w| pieces.contains(w)).count()
        };
        std::thread::scope(|s| {
            std::thread::Builder::new().stack_size(1 << 20).spawn_scoped(s, run).unwrap().join().unwrap()
        })
    }

    #[test]
    fn no_key_is_left_on_the_stack() {
        ready().unwrap();
        let password = Locked::random(40).unwrap();
        let n = left_on_stack(|| {
            let k = stretch(&password, &[3; SALT], 3, 1024).unwrap();
            vec![Locked::from_slice(&password).unwrap(), k.0]
        });
        assert_eq!(n, 0, "after hardening");
        let n = left_on_stack(|| {
            let key = Key::random().unwrap();
            let s = seal(&key, &[5; NONCE], b"", &password).unwrap();
            let mut out = Locked::new(40).unwrap();
            assert!(open(&key, &[5; NONCE], b"", &s, &mut out));
            let d = key.derive("label", &[&password]).unwrap();
            vec![key.0, out, d.0]
        });
        assert_eq!(n, 0, "after sealing, opening and deriving");
    }
}
