//! Compress onto a drive without hard links (a FAT or exFAT stick, some
//! network shares), where link(2) is refused as that kernel refuses it.
//!
//! This program's own `linkat` stands before the C library's, so
//! std::fs::hard_link comes here: a program of its own, since it holds for
//! every test in it.
#![cfg(target_os = "linux")]

use std::ffi::{c_char, c_int};
use std::fs;

use vergence_archive::make;
use vergence_archive::unpack::Progress;

const EPERM: c_int = 1;

unsafe extern "C" {
    fn __errno_location() -> *mut c_int;
}

#[unsafe(no_mangle)]
extern "C" fn linkat(_: c_int, _: *const c_char, _: c_int, _: *const c_char, _: c_int) -> c_int {
    // SAFETY: this thread's own errno.
    unsafe { *__errno_location() = EPERM };
    -1
}

#[test]
fn compress_works_where_there_are_no_hard_links() {
    let d = std::env::temp_dir().join(format!("vergence-archive-nolinks-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("note.md"), b"# note").unwrap();
    assert!(fs::hard_link(d.join("note.md"), d.join("other")).is_err(), "links are refused here");
    let names = || {
        let mut n: Vec<String> =
            fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    };

    let to = d.join("Archive.zip");
    make::compress(&[d.join("note.md")], &to, &Progress::default()).unwrap();
    let zip = fs::read(&to).unwrap();
    assert!(zip.starts_with(b"PK"), "the whole archive is in its place");
    assert_eq!(names(), ["Archive.zip", "note.md"], "nothing else is left");

    // Still never a replacement.
    fs::write(&to, b"someone else's").unwrap();
    let again = make::compress(&[d.join("note.md")], &to, &Progress::default());
    assert_eq!(again.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&to).unwrap(), b"someone else's");
    assert_eq!(names(), ["Archive.zip", "note.md"]);
    let _ = fs::remove_dir_all(&d);
}
