//! `vergence-install` (libexec), as root in a live session:
//!
//!     vergence-install disks               the disks, which may be installed on, and any Windows
//!     vergence-install look DISK           one of them, for vdm
//!     vergence-install check               whether the stick is as it was made
//!     vergence-install run PLAN [--dry-run]
//!
//! `run` reads three secrets from its standard input: the account's password,
//! the disk's (empty without encryption) and the recovery key (empty where none
//! is wanted), each as its length in four bytes, the smallest first, and then
//! itself. vdm has shown the key to the person, and had it typed back, before
//! this is started: nothing that is still to be written down comes out of it.
//! It says how far it is on its standard output, a line each: `step N OF WORDS`,
//! and at the end `done` or `failed WORDS`. What it did is in
//! /run/vergence-install/log.
//!
//! `look` says what install::Facts (vergence-dm) reads.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::ExitCode;

use vergence_dm::install::{Facts, State, key};
use vergence_dm::secret::Wiping;
use vergence_install::layout::Numbers;
use vergence_install::plan::{self, Plan};
use vergence_install::steps::{Install, Secrets, Told, WORK, check_stick};
use vergence_install::tools::{Tools, framed, job};
use vergence_install::{Wrong, disk, source, windows};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["disks"] => {
            disks();
            return ExitCode::SUCCESS;
        }
        ["look", name] => {
            say(&looked(name));
            return ExitCode::SUCCESS;
        }
        ["check"] => ready(false).and_then(|mut t| check_stick(&mut t).map_err(Wrong::before)),
        ["run", plan] => run(Path::new(plan), false),
        ["run", plan, "--dry-run"] => run(Path::new(plan), true),
        _ => {
            eprintln!("usage: vergence-install disks | look DISK | check | run PLAN [--dry-run]");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => {
            say("done");
            ExitCode::SUCCESS
        }
        Err(why) => {
            say(&format!("failed {why}"));
            ExitCode::FAILURE
        }
    }
}

/// Nobody hearing it is no reason to stop.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn disks() {
    let at = disk::Places::system();
    let mounts = std::fs::read_to_string(&at.mounts).unwrap_or_default();
    let stick = source::disks(&mounts, &at.sys, source::STICK);
    for (name, found) in disk::all(&at, stick.as_deref()) {
        match found {
            Ok(f) => {
                let holds = if f.holds.is_empty() { "nothing".into() } else { f.holds.join("; ") };
                let (n, b) = (f.sequence, f.bytes);
                say(&format!("{name} {n} {b} {}, serial ...{}, holds {holds}", f.model, f.serial));
            }
            Err(why) => say(&format!("{name} no: {why}")),
        }
    }
    let windows = windows::Seen::look(&at);
    for (name, s) in &windows.starts {
        let listed = if s.listed { ", and is in the computer's own list" } else { "" };
        say(&format!("Windows starts from {name}, file system {}{listed}", s.fat));
    }
    match windows::first(&at.efi) {
        Some(windows::First::Windows { .. }) => say("the computer starts Windows by itself"),
        Some(windows::First::Vergence) => say("the computer starts Vergence by itself"),
        None => {}
    }
    windows.old.iter().for_each(|name| say(&format!("Windows starts from {name}, the old way")));
    for (name, _) in windows.volumes.iter().filter(|(_, locked)| *locked) {
        say(&format!("{name} has a volume encrypted with BitLocker"));
    }
}

fn looked(name: &str) -> String {
    let at = disk::Places::system();
    let mounts = std::fs::read_to_string(&at.mounts).unwrap_or_default();
    let stick = source::disks(&mounts, &at.sys, source::STICK);
    let facts = disk::look(&at, name, stick.as_deref()).map(|f| Facts {
        name: f.name.clone(),
        serial: f.serial,
        sequence: f.sequence,
        bytes: f.bytes,
        usb: f.usb,
        model: if f.model.is_empty() { f.name } else { f.model },
        holds: f.holds,
    });
    Facts::say(&facts)
}

/// The log open, in a folder only root sees, and no other install running.
fn ready(dry: bool) -> Result<Tools, Wrong> {
    if dry {
        return Ok(Tools::new(Box::new(std::io::stderr()), true));
    }
    let wrong = |e: std::io::Error| Wrong::before(format!("{WORK} could not be made ({e})"));
    if !vergence_dm::sys::live_session() {
        return Err(Wrong::before("this is not a live session"));
    }
    match std::fs::DirBuilder::new().mode(0o700).create(WORK) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(wrong(e)),
        _ => {}
    }
    let mut open = std::fs::OpenOptions::new();
    let log = open.append(true).create(true).mode(0o600).open(Path::new(WORK).join("log")).map_err(wrong)?;
    // Held until this process ends.
    log.try_lock().map_err(|_| Wrong::before("an install is running already"))?;
    Ok(Tools::new(Box::new(log), false))
}

fn run(file: &Path, dry: bool) -> Result<(), Wrong> {
    let mut tools = ready(dry)?;
    let text = std::fs::read_to_string(file).map_err(|e| Wrong::before(format!("the plan could not be read ({e})")))?;
    let plan = Plan::parse(&text).map_err(Wrong::before)?;
    let mut input = std::io::stdin().lock();
    let mut secret = || framed(&mut input, 1024).map(Wiping).map_err(|_| Wrong::before("no password was handed over"));
    let (login, disk, recovery) = (secret()?, secret()?, secret()?);
    plan::password(&login.0).map_err(Wrong::before)?;
    if plan.encrypt {
        plan::disk_password(&disk.0).map_err(Wrong::before)?;
    } else if !disk.0.is_empty() {
        return Err(Wrong::before("a disk's password came for a disk that is not to be encrypted"));
    }
    if recovery.0.is_empty() == plan.recovery || plan.recovery && !key::whole(&recovery.0) {
        return Err(Wrong::before("the recovery key handed over is not what the plan says"));
    }
    if !dry {
        // What is mounted from here on, no other program sees; and it goes with
        // this process, however that ends.
        apart().map_err(|e| Wrong::before(format!("no mounts of its own ({e})")))?;
        tools.run(job("mount", ["--make-rprivate", "/"])).map_err(Wrong::before)?;
    }
    let numbers = Numbers::new().map_err(|e| Wrong::before(format!("no random numbers ({e})")))?;
    let tell =
        Box::new(|Told(n, of, part, words): Told| say(&State::Step(n as u8, of as u8, part, words.into()).line()));
    let secrets = Secrets { login: &login.0, disk: &disk.0, recovery: &recovery.0 };
    Install::new(&plan, secrets, numbers, tools, tell).run()
}

#[cfg(target_os = "linux")]
fn apart() -> std::io::Result<()> {
    unsafe extern "C" {
        fn unshare(flags: i32) -> i32;
    }
    const CLONE_NEWNS: i32 = 0x20000;
    // SAFETY: a plain number.
    if unsafe { unshare(CLONE_NEWNS) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(not(target_os = "linux"))]
fn apart() -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
