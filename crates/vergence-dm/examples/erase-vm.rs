//! For tools/lab/erase-vm: the two programs an erase is asked through, in a
//! virtual machine. `server WORDS...` registers as the session's server does,
//! runs `ask WORDS...` below itself, and says yes at the prompt; what the
//! prompt said and how it ended go to standard output. `power WORD` asks vdm
//! for sleep and the like. `stuck FOLDER` mounts a file system there that
//! stops answering, as a network drive does whose server is gone, and keeps its
//! root folder open.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use vergence_dm::proto::{self, FromVdm, Service, ToVdm};
use vergence_dm::{elevate, paths};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    match args.first().map(String::as_str) {
        Some("ask") => match elevate::request(&words) {
            Ok(said) => println!("ENDED yes: {said}"),
            Err(said) => println!("ENDED no: {said}"),
        },
        Some("server") => serve(&words),
        Some("power") => println!("{}", power(&words.join(" "))),
        #[cfg(target_os = "linux")]
        Some("stuck") => stuck(words[0]),
        _ => std::process::exit(2),
    }
}

/// FUSE by hand (linux/fuse.h): it answers until its root folder is open, then
/// takes every question and says nothing.
#[cfg(target_os = "linux")]
fn stuck(at: &str) {
    use std::ffi::{CString, c_char, c_int, c_ulong, c_void};
    use std::io::Read;
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn mount(
            from: *const c_char,
            at: *const c_char,
            kind: *const c_char,
            flags: c_ulong,
            data: *const c_void,
        ) -> c_int;
    }
    let mut fuse = std::fs::OpenOptions::new().read(true).write(true).open("/dev/fuse").unwrap();
    let c = |s: &str| CString::new(s).unwrap();
    let how = c(&format!("fd={},rootmode=40000,user_id=0,group_id=0,allow_other", fuse.as_raw_fd()));
    let (name, folder, kind) = (c("stuck"), c(at), c("fuse"));
    // SAFETY: strings that outlive the call.
    let done = unsafe { mount(name.as_ptr(), folder.as_ptr(), kind.as_ptr(), 0, how.as_ptr().cast()) };
    assert_eq!(done, 0, "{}", std::io::Error::last_os_error());
    let folder = at.to_string();
    std::thread::spawn(move || {
        let _open = std::fs::File::open(folder).unwrap();
        println!("HELD");
        loop {
            std::thread::park();
        }
    });
    let mut asked = vec![0; 1 << 20];
    let mut quiet = false;
    while fuse.read(&mut asked).is_ok_and(|n| n >= 40) {
        if quiet {
            continue;
        }
        let word = |v: u32, at: usize, to: &mut Vec<u8>| to[at..at + 4].copy_from_slice(&v.to_ne_bytes());
        let mut said = Vec::new();
        let mut error = 0;
        match u32::from_ne_bytes(asked[4..8].try_into().unwrap()) {
            // INIT: version 7.31, writes of 4096.
            26 => {
                said.resize(64, 0);
                word(7, 0, &mut said);
                word(31, 4, &mut said);
                word(4096, 20, &mut said);
            }
            // GETATTR: folder 1.
            3 => {
                said.resize(104, 0);
                word(1, 16, &mut said);
                word(0o40755, 76, &mut said);
                word(2, 80, &mut said);
            }
            // OPENDIR.
            27 => {
                said.resize(16, 0);
                quiet = true;
            }
            _ => error = -38,
        }
        let mut answer = (16 + said.len() as u32).to_ne_bytes().to_vec();
        answer.extend(i32::to_ne_bytes(error));
        answer.extend(&asked[8..16]);
        answer.extend(said);
        let _ = fuse.write_all(&answer);
    }
}

fn power(word: &str) -> String {
    let mut s = UnixStream::connect(paths::POWER_SOCKET).expect("vdm's power socket");
    s.write_all(format!("{word}\n").as_bytes()).unwrap();
    let mut said = String::new();
    let _ = BufReader::new(s).read_line(&mut said);
    said.trim().to_string()
}

fn serve(words: &[&str]) {
    let mut session = UnixStream::connect(paths::SESSION_SOCKET).expect("vdm's session socket");
    session.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    // Registered when vdm's loop has seen it.
    std::thread::sleep(Duration::from_millis(1500));
    let mut asking = Command::new(std::env::current_exe().unwrap()).arg("ask").args(words).spawn().unwrap();
    while asking.try_wait().unwrap().is_none() {
        if let Ok(FromVdm::Ask { id, what, who }) = proto::read_from_vdm(&mut session) {
            println!("ASKED {what} | {who}");
            let mut answer = UnixStream::connect(paths::ELEVATE_SOCKET).unwrap();
            proto::send_to_vdm(&mut answer, &ToVdm::Hello { version: proto::VERSION, service: Service::Elevate })
                .unwrap();
            proto::send_to_vdm(&mut answer, &ToVdm::Answering(id)).unwrap();
            println!("ANSWERED {:?}", proto::read_from_vdm(&mut answer));
        }
    }
}
