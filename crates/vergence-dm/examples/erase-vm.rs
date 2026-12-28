//! For tools/lab/erase-vm: the two programs an erase is asked through, in a
//! virtual machine. `server WORDS...` registers as the session's server does,
//! runs `ask WORDS...` below itself, and says yes at the prompt; what the
//! prompt said and how it ended go to standard output. `power WORD` asks vdm
//! for sleep and the like.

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
        _ => std::process::exit(2),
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
