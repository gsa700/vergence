//! For tools/lab/keys-vm/cuts.py: the first program of a virtual machine whose
//! power is cut again and again while this saves a store. Each start says what
//! the store holds, then saves and says so until the machine is gone.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use vergence_keys::{Hardening, Key, Paper, RecoveryKey, Save, Store, Unlock, kind, tag};

unsafe extern "C" {
    fn mount(what: *const i8, at: *const i8, kind: *const i8, flags: u64, data: *const i8) -> i32;
    fn syscall(number: i64, ...) -> i64;
}
const FINIT_MODULE: i64 = if cfg!(target_arch = "x86_64") { 313 } else { 273 };
const PASSWORD: &[u8] = b"cut";
const QUICK: Hardening = Hardening { passes: 3, memory_kib: 64 * 1024 };

fn mounted(what: &str, at: &str, kind: &str) {
    let [w, a, k] = [what, at, kind].map(|t| std::ffi::CString::new(t).unwrap());
    // SAFETY: strings that live across the call.
    let done = unsafe { mount(w.as_ptr().cast(), a.as_ptr().cast(), k.as_ptr().cast(), 0, std::ptr::null()) };
    assert_eq!(done, 0, "{what} at {at}: {}", std::io::Error::last_os_error());
}

fn number(store: &Store) -> u64 {
    let e = &store.entries()[0];
    let word = store.secret(&e.id, tag::PASSWORD).unwrap().unwrap();
    std::str::from_utf8(&word).unwrap().parse().unwrap()
}

fn main() {
    assert_eq!(std::process::id(), 1, "only in cuts.py's virtual machine");
    mounted("proc", "/proc", "proc");
    mounted("dev", "/dev", "devtmpfs");
    let mut modules: Vec<_> = std::fs::read_dir("/modules").unwrap().flatten().map(|m| m.path()).collect();
    modules.sort();
    for m in modules {
        let f = File::open(&m).unwrap();
        // SAFETY: an open file, no words, no flags. One that is built in is refused.
        unsafe { syscall(FINIT_MODULE, f.as_raw_fd(), c"".as_ptr(), 0) };
    }
    let words = std::fs::read_to_string("/proc/cmdline").unwrap();
    let system = words.split_whitespace().find_map(|w| w.strip_prefix("cuts=")).expect("cuts=");
    while !Path::new("/dev/vda").exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    mounted("/dev/vda", "/disk", system);
    let folder = Path::new("/disk/keys");
    let account = Key::from_slice(&[7; 32]).unwrap().unwrap();
    let unlock = || Unlock::Password { password: PASSWORD, account: &account };
    if !Path::new("/disk/made").exists() {
        let paper = RecoveryKey::random().unwrap();
        let mut s = Store::create(folder, PASSWORD, &account, &paper, QUICK).unwrap();
        for n in 0..300 {
            let id = s.add(kind::WEB).unwrap();
            s.set(&id, tag::NAME, format!("entry {n}").as_bytes()).unwrap();
            s.set(&id, tag::PASSWORD, b"0").unwrap();
            s.set(&id, tag::NOTE, &[b'n'; 700]).unwrap();
        }
        s.save(Save::Change).unwrap();
        let made = File::create("/disk/made").unwrap();
        made.sync_all().unwrap();
        File::open("/disk").unwrap().sync_all().unwrap();
    }
    let mut s = Store::open(folder, unlock()).unwrap_or_else(|e| {
        println!("LOST {e}");
        std::thread::sleep(std::time::Duration::from_secs(60));
        std::process::exit(1)
    });
    let mut n = number(&s);
    let older = s.dir().older();
    let whole = older.iter().filter(|o| Store::open_older(s.dir(), o, unlock()).is_ok());
    println!("found {n} entries {} older {} whole {}", s.entries().len(), older.len(), whole.count());
    loop {
        n += 1;
        let id = s.entries()[0].id;
        s.set(&id, tag::PASSWORD, n.to_string().as_bytes()).unwrap();
        s.save(Save::Change).unwrap();
        println!("saved {n}");
        if n.is_multiple_of(5) {
            s.save(Save::Use).unwrap();
        }
        if n.is_multiple_of(7) {
            s.change_keys(PASSWORD, &account, Paper::New(&RecoveryKey::random().unwrap())).unwrap();
        }
    }
}
