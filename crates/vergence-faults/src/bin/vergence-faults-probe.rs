//! What tests/faults.rs runs with the library loaded: file calls made the
//! way Vergence's programs make them (Rust's std over the C library), each
//! answered on one line: `ok <bytes>` or `err <errno> after <bytes>`.
//!
//!   vergence-faults-probe write PATH BYTES     (made, written, synced)
//!   vergence-faults-probe read PATH
//!   vergence-faults-probe list DIR
//!   vergence-faults-probe space PATH            (statvfs, as df asks)
//!   vergence-faults-probe pull PATH TRIGGER     (open, read, make TRIGGER, read, open again)
//!   vergence-faults-probe givenfd FD TRIGGER    (read a descriptor given open, make TRIGGER, read)

use std::io::{Read, Write};

fn said(r: std::io::Result<u64>, done: u64) {
    match r {
        Ok(n) => println!("ok {n}"),
        Err(e) => println!("err {} after {done}", e.raw_os_error().unwrap_or(-1)),
    }
}

fn write(path: &str, bytes: u64) {
    let mut done = 0u64;
    let r = (|| {
        let mut f = std::fs::File::create(path)?;
        let chunk = vec![b'x'; 16 * 1024];
        while done < bytes {
            let n = chunk.len().min((bytes - done) as usize);
            f.write_all(&chunk[..n])?;
            done += n as u64;
        }
        f.sync_all()?;
        Ok(done)
    })();
    said(r, done);
}

fn read(path: &str) {
    let mut done = 0u64;
    let r = (|| {
        let mut f = std::fs::File::open(path)?;
        let mut buf = vec![0u8; 4096];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                return Ok(done);
            }
            done += n as u64;
        }
    })();
    said(r, done);
}

fn space(path: &str) {
    unsafe extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut u8) -> i32;
    }
    let c = std::ffi::CString::new(path).unwrap();
    let mut buf = [0u8; 256];
    // SAFETY: a NUL-ended path and a buffer larger than struct statvfs.
    let r = unsafe { statvfs(c.as_ptr(), buf.as_mut_ptr()) };
    said(if r == 0 { Ok(0) } else { Err(std::io::Error::last_os_error()) }, 0);
}

fn pull(path: &str, trigger: &str) {
    let mut f = std::fs::File::open(path).unwrap();
    let mut buf = [0u8; 8];
    said(f.read(&mut buf).map(|n| n as u64), 0);
    std::fs::write(trigger, b"").unwrap();
    said(f.read(&mut buf).map(|n| n as u64), 8);
    said(std::fs::File::open(path).map(|_| 0), 0);
}

fn givenfd(fd: i32, trigger: &str) {
    use std::os::fd::FromRawFd;
    // SAFETY: the descriptor the shell gave this process open, used once.
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut buf = [0u8; 8];
    said(f.read(&mut buf).map(|n| n as u64), 0);
    std::fs::write(trigger, b"").unwrap();
    said(f.read(&mut buf).map(|n| n as u64), 8);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("write") => write(&a[2], a[3].parse().unwrap()),
        Some("read") => read(&a[2]),
        Some("list") => said(std::fs::read_dir(&a[2]).map(|d| d.count() as u64), 0),
        Some("space") => space(&a[2]),
        Some("pull") => pull(&a[2], &a[3]),
        Some("givenfd") => givenfd(a[2].parse().unwrap(), &a[3]),
        _ => {
            eprintln!("usage: vergence-faults-probe write|read|list|space|pull ...");
            std::process::exit(2);
        }
    }
}
