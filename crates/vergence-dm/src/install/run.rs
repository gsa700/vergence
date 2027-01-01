//! The prompt's pages, and the engine run.
//!
//! [`prompt`] is a process of its own, as every check of a password is. What is
//! typed there goes into a pipe that vdm holds and never reads; the engine gets
//! the pipe as its standard input once the process has ended with a yes. Until
//! then nothing has been started that could write to a disk.
//!
//! The engine has a process of vdm's above it ([`carry_out`], `vdm
//! install-run`), which tells the window how far it is. A window that is gone is
//! no reason to stop: half an install is worth nothing to anybody.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::plan::{self, Plan};
use super::{ENGINE, Facts, STATE, State, key};
use crate::elevate::{shortened, shown_name};
use crate::proto::{self, FromVdm, ShownKey, ToVdm};
use crate::secret::Secret;

/// vdm's first argument for the process above the engine.
pub const RUN: &str = "install-run";
/// How long the engine has to look at the disk before anything is asked.
pub const LOOK_LIMIT: Duration = Duration::from_secs(10);
/// All the pages together: a key is written down meanwhile.
pub const PROMPT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// And one of them. The server gives up a little sooner.
const PAGE_LIMIT: Duration = Duration::from_secs(proto::PAGE_SECONDS + 30);
/// How often one page is asked again.
const TRIES: usize = 5;
/// The engine's own folder; the plan is put there for it.
const WORK: &str = "/run/vergence-install";

// ---- before the prompt ----

/// libexec/vergence/vergence-install beside vdm's own folder (sbin or bin).
fn engine() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.parent()?.join("libexec/vergence").join(ENGINE);
    p.is_file().then_some(p)
}

fn engine_with(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").current_dir("/");
    c
}

/// Has the engine look at a disk. The caller reaps it and reads its output,
/// which fits a pipe whole. It leads a group of its own, with the tools it
/// starts: one that hangs on a dead disk is ended with it.
pub fn look(disk: &str) -> Result<Child, String> {
    let program = engine().ok_or("the installer is not on this system")?;
    let c =
        engine_with(&program).args(["look", disk]).stdin(Stdio::null()).stdout(Stdio::piped()).process_group(0).spawn();
    c.map_err(|e| format!("the disk could not be looked at: {e}"))
}

// ---- the prompt ----

/// The person said no, or the prompt or the window went away.
#[derive(Debug, PartialEq, Eq)]
pub struct Over;

/// Where a page is shown, and who waits for the answer.
struct Asking<'a> {
    server: &'a mut UnixStream,
    window: &'a UnixStream,
}

struct Words<'a> {
    title: &'a str,
    words: &'a str,
    label: &'a str,
    /// Seen as it is typed.
    echo: bool,
    /// Nothing typed is an answer too.
    empty: bool,
}

impl Asking<'_> {
    fn ask(&mut self, w: Words, key: Option<ShownKey>) -> Result<Secret, Over> {
        let page = FromVdm::Page {
            title: w.title.into(),
            words: w.words.into(),
            label: w.label.into(),
            echo: w.echo,
            empty: w.empty,
            key,
        };
        proto::send_from_vdm(self.server, &page).map_err(|_| Over)?;
        let both = [Some(self.server.as_raw_fd()), Some(self.window.as_raw_fd())];
        let ready = vergence_protocol::sock::poll_readable(&both, Some(PAGE_LIMIT)).map_err(|_| Over)?;
        // The window has nothing to say now, so it is the end of it.
        if ready[1] || !ready[0] {
            return Err(Over);
        }
        match proto::read_to_vdm(self.server) {
            Ok(ToVdm::Answer(s)) => Ok(s),
            _ => Err(Over),
        }
    }

    /// A password typed twice. `fine` says what is wrong with one.
    fn twice(&mut self, w: Words, again: &str, fine: impl Fn(&[u8]) -> Result<(), String>) -> Result<Secret, Over> {
        let mut said = String::new();
        for _ in 0..TRIES {
            let words = if said.is_empty() { w.words } else { &said };
            let first = self.ask(Words { words, ..w }, None)?;
            if first.is_empty() && w.empty {
                return Ok(first);
            }
            if let Err(why) = fine(first.as_bytes()) {
                said = format!("{}. Choose another.", capital(&why));
                continue;
            }
            let once_more = Words {
                title: again,
                words: "So that a slip of the finger shows now.",
                label: "The same password",
                echo: false,
                empty: false,
            };
            if self.ask(once_more, None)?.as_bytes() == first.as_bytes() {
                return Ok(first);
            }
            said = "The two were not the same. Type the password again, twice.".into();
        }
        Err(Over)
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Everything that is asked, in order. What was typed goes to `to` as the
/// engine reads it, all of it at the end: it holds less than a pipe does.
pub fn prompt(
    server: &mut UnixStream,
    window: &UnixStream,
    plan: &Plan,
    facts: &Facts,
    to: &mut impl Write,
) -> Result<(), Over> {
    let _ = server.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = server.set_write_timeout(Some(Duration::from_secs(10)));
    let mut asking = Asking { server, window };
    erase(&mut asking, facts)?;

    let words = format!("You log in as {} with it, and change the system's settings. Typed twice.", plan.user);
    let login = Words { title: "Choose your password", words: &words, label: "Password", echo: false, empty: false };
    let login = asking.twice(login, "Your password, once more", plan::password)?;
    let disk = if plan.encrypt { Some(disk_password(&mut asking, &login)?) } else { None };
    let key = if plan.recovery { Some(recovery_key(&mut asking)?) } else { None };

    let disk = disk.as_ref().map_or(&b""[..], |d| if d.is_empty() { login.as_bytes() } else { d.as_bytes() });
    for secret in [login.as_bytes(), disk, key.as_ref().map_or(b"", |k| k.as_bytes())] {
        let length = (secret.len() as u32).to_le_bytes();
        to.write_all(&length).and_then(|()| to.write_all(secret)).map_err(|_| Over)?;
    }
    Ok(())
}

/// The yes: which disk, as the engine found it, and a word nobody types by
/// mistake.
fn erase(asking: &mut Asking, f: &Facts) -> Result<(), Over> {
    let holds = match f.holds.as_slice() {
        [] => "It seems to be empty.".to_string(),
        h => format!("On it now: {}.", shown_name(&h.join(", "))),
    };
    let what = format!(
        "\u{201c}{}\u{201d}, {}, {} ({}). Vergence is installed on it, and everything on it is lost. This cannot be undone. {}",
        shortened(&shown_name(&f.model), 60),
        crate::disks::size_words(f.bytes),
        if f.usb { "connected by USB" } else { "inside this computer" },
        shown_name(&super::which(&f.name, &f.serial)),
        shortened(&holds, 200),
    );
    for n in 0..TRIES {
        let label = "To go on, type the word ERASE";
        let words = if n == 0 { what.clone() } else { format!("That was another word. {what}") };
        let w = Words { title: "Erase this disk?", words: &words, label, echo: true, empty: false };
        if asking.ask(w, None)?.as_bytes().trim_ascii().eq_ignore_ascii_case(b"ERASE") {
            return Ok(());
        }
    }
    Err(Over)
}

/// Empty: the login password, which then is one that will do.
fn disk_password(asking: &mut Asking, login: &Secret) -> Result<Secret, Over> {
    let (title, again) = ("The disk's password", "The disk's password, once more");
    let page = |words, empty| Words { title, words, label: "Disk password", echo: false, empty };
    let words = "You type it each time the computer starts. Leave this empty to use your login password for the disk \
                 too. Another one is typed twice.";
    let disk = asking.twice(page(words, true), again, plan::disk_password)?;
    if !disk.is_empty() {
        return Ok(disk);
    }
    let Err(why) = plan::disk_password(login.as_bytes()) else { return Ok(disk) };
    let words = format!("Your login password cannot be used here: {why}. Choose one for the disk.");
    asking.twice(page(&words, false), again, plan::disk_password)
}

/// Made, shown, and typed back from the paper.
fn recovery_key(asking: &mut Asking) -> Result<Secret, Over> {
    let key = key::make().ok_or(Over)?;
    let mut words = "On paper, and not kept with the computer. It opens the disk when its password is forgotten: type \
                     it where that is asked for, without the dashes. It is shown only now, and nobody can find it for \
                     you later. Next, you type it once, so that a slip of the pen shows now.";
    for _ in 0..TRIES {
        let title = "Write down your recovery key";
        asking
            .ask(Words { title, words, label: "", echo: false, empty: false }, Some(key::shown(&key).ok_or(Over)?))?;
        let back = Words {
            title: "Type your recovery key",
            words: "From the paper. The dashes can be left out.",
            label: "Recovery key",
            echo: true,
            empty: false,
        };
        if key::same(&key, &asking.ask(back, None)?) {
            return Ok(key);
        }
        words = "What you typed is not this key. Compare what you wrote down with it, digit by digit. Next, you type \
                 it again.";
    }
    Err(Over)
}

// ---- after it ----

/// Starts the install; the caller reaps it. `secrets`: the pipe the prompt
/// filled.
pub fn start(plan: &Plan, secrets: OwnedFd, window: &UnixStream) -> Result<u32, String> {
    let failed = |e: std::io::Error| format!("the install could not be started ({e}). Nothing was changed.");
    let window = OwnedFd::from(window.try_clone().map_err(failed)?);
    let mut c = crate::disks::run::anew(RUN);
    c.args(plan.lines()).stdin(secrets).stdout(window).spawn().map(|c| c.id()).map_err(failed)
}

/// Said where the process above the engine ended without a word.
pub const CRASHED: &str = "The install stopped unexpectedly. What was on the disk may be lost. Installing can be tried again from the beginning.";

/// The process above the engine: its exit code is 0 when Vergence is installed,
/// and 1 when it is not and the window was told why.
pub fn carry_out(lines: &[&str]) -> i32 {
    let window = std::io::stdout().as_fd().try_clone_to_owned().map(UnixStream::from);
    let state = Path::new(STATE);
    let ended = match (engine(), Plan::parse(&lines.join("\n"))) {
        (Some(program), Ok(plan)) => watched(&program, Path::new(WORK), state, &plan, window.as_ref().ok()),
        (None, _) => State::Failed("The installer is not on this system. Nothing was changed.".into()),
        (_, Err(why)) => State::Failed(format!("{}. Nothing was changed.", capital(&why))),
    };
    if let State::Failed(why) = &ended {
        eprintln!("vdm: install: {why}");
    }
    let _ = ended.keep(state);
    let (said, ok) = match &ended {
        State::Failed(why) => (FromVdm::Error(fitting(why)), false),
        _ => (FromVdm::Info("Vergence is installed".into()), true),
    };
    if let Ok(mut w) = window {
        let _ = proto::send_from_vdm(&mut w, &said);
        let _ = proto::send_from_vdm(&mut w, &FromVdm::Done { ok, wait: 0 });
    }
    i32::from(!ok)
}

/// If vdm finds that process gone without its word: the same for a window that
/// is opened later.
pub fn crashed() {
    let _ = State::Failed(CRASHED.into()).keep(Path::new(STATE));
}

/// Whether an engine is at work, also one that the vdm before this one started:
/// it says so, and holds its log.
pub fn at_work() -> bool {
    at_work_in(Path::new(STATE), &Path::new(WORK).join("log"))
}

fn at_work_in(state: &Path, log: &Path) -> bool {
    matches!(State::read(state), Some(State::Step(..)))
        && std::fs::File::open(log).is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// As vdm starts: one that ended while no vdm was there to say so is not for
/// ever at its last step, which would keep the session from a restart.
pub fn left_over() {
    if matches!(State::now(), Some(State::Step(..))) && !at_work() {
        crashed();
    }
}

/// Why, and then what became of the disk: that end is never what is cut off.
fn fitting(why: &str) -> String {
    const DOTS: &str = "\u{2026}";
    if why.len() <= proto::MAX_TEXT {
        return why.into();
    }
    let half = proto::MAX_TEXT / 2;
    let (mut head, mut end) = (half - DOTS.len(), why.len() - half);
    while !why.is_char_boundary(head) {
        head -= 1;
    }
    while !why.is_char_boundary(end) {
        end += 1;
    }
    format!("{}{DOTS}{}", &why[..head], &why[end..])
}

/// The engine, from its start to its end; its last word.
fn watched(program: &Path, work: &Path, state: &Path, plan: &Plan, window: Option<&UnixStream>) -> State {
    let before = |what: &str, e: std::io::Error| State::Failed(format!("{what} ({e}). Nothing was changed."));
    let file = work.join("plan");
    let put = || {
        match std::fs::DirBuilder::new().mode(0o700).create(work) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?;
        f.write_all((plan.lines().join("\n") + "\n").as_bytes())
    };
    if let Err(e) = put() {
        return before("The plan could not be handed over", e);
    }
    let mut c = engine_with(program);
    c.arg("run").arg(&file).stdin(Stdio::inherit()).stdout(Stdio::piped());
    let me = std::process::id();
    // Nobody would hear of it any more, and the computer could be turned off
    // under it: it ends with this process.
    // SAFETY: one system call, which allocates nothing.
    unsafe {
        c.pre_exec(move || match crate::sys::end_with_parent(me) {
            true => Ok(()),
            false => Err(std::io::ErrorKind::Other.into()),
        })
    };
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => return before("The installer could not be started", e),
    };
    // A window that stands still must not hold it up for long, nor twice.
    let mut window = window.and_then(|w| w.try_clone().ok());
    if let Some(w) = &window {
        let _ = w.set_write_timeout(Some(Duration::from_secs(1)));
    }
    let (mut last, mut begun) = (None, false);
    for line in BufReader::new(child.stdout.take().expect("piped")).split(b'\n').map_while(Result::ok) {
        let Some(s) = State::parse(&String::from_utf8_lossy(&line)) else { continue };
        if let State::Step(n, of, words) = &s {
            // The first is the look at the stick.
            begun |= *n > 1;
            let _ = s.keep(state);
            let at = FromVdm::At { step: *n, of: *of, words: words.clone() };
            if window.as_mut().is_some_and(|w| proto::send_from_vdm(w, &at).is_err()) {
                window = None;
            }
        }
        last = Some(s);
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    match last {
        Some(State::Done) if ok => State::Done,
        Some(State::Failed(why)) => State::Failed(why),
        _ if begun => State::Failed(CRASHED.into()),
        _ => State::Failed("The installer stopped unexpectedly. Nothing was changed.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const PLAN: &str = "disk=vdb\nsequence=9\nbytes=25769803776\nencrypt=yes\nrecovery=yes\nuser=ada\n\
name=Ada Lovelace\ncomputer=engine\nzone=America/Chicago\nkeyboard=de\nnetworks=no";

    fn facts() -> Facts {
        let holds = vec!["a Windows volume".into(), "photos\u{202e}".into()];
        let (name, serial, model) = ("vdb".into(), "00AB12".into(), "Fine Disk".into());
        Facts { name, serial, sequence: 9, bytes: 25_769_803_776, usb: false, model, holds }
    }

    /// The pages shown, and what came out for the engine, when each page is
    /// answered as `answer` says; None is the person's no.
    fn asked(plan: &str, mut answer: impl FnMut(&str, &str) -> Option<String>) -> (Vec<String>, Result<Vec<u8>, Over>) {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        let (window, _kept) = UnixStream::pair().unwrap();
        let plan = Plan::parse(plan).unwrap();
        let there = std::thread::spawn(move || {
            let mut out = Vec::new();
            prompt(&mut theirs, &window, &plan, &facts(), &mut out).map(|()| out)
        });
        let (mut pages, mut key) = (Vec::new(), String::new());
        while let Ok(FromVdm::Page { title, words, key: shown, empty, .. }) = proto::read_from_vdm(&mut ours) {
            pages.push(format!("{title}: {words}"));
            if let Some(k) = shown {
                key = k.text().to_string();
            }
            let say = match answer(&title, &words) {
                Some(s) => s.replace("KEY", &key),
                None => {
                    proto::send_to_vdm(&mut ours, &ToVdm::Cancel).unwrap();
                    break;
                }
            };
            assert!(!say.is_empty() || empty || title.starts_with("Write down"), "{title} cannot be left empty");
            let mut s = Secret::new().unwrap();
            s.push_str(&say);
            proto::send_to_vdm(&mut ours, &ToVdm::Answer(s)).unwrap();
        }
        drop(ours);
        (pages, there.join().unwrap())
    }

    /// The three as the engine reads them.
    fn read(mut b: &[u8]) -> Vec<String> {
        let mut all = Vec::new();
        while let Some((n, rest)) = b.split_first_chunk::<4>() {
            let (s, rest) = rest.split_at(u32::from_le_bytes(*n) as usize);
            all.push(String::from_utf8(s.to_vec()).unwrap());
            b = rest;
        }
        all
    }

    fn usual(title: &str) -> String {
        match title {
            "Erase this disk?" => "ERASE",
            "Type your recovery key" => "KEY",
            t if t.contains("recovery key") => "",
            t if t.contains("disk's") => "disk-secret",
            _ => "login-secret",
        }
        .into()
    }

    #[test]
    fn everything_asked_and_handed_over() {
        let (pages, out) = asked(PLAN, |t, _| Some(usual(t)));
        let out = read(&out.unwrap());
        assert_eq!((out.len(), out[0].as_str(), out[1].as_str()), (3, "login-secret", "disk-secret"));
        assert!(key::whole(out[2].as_bytes()));
        assert_eq!(pages.len(), 7, "{pages:?}");
        assert!(pages[0].contains("Fine Disk") && pages[0].contains("26 GB") && pages[0].contains("a Windows volume"));
        assert!(pages[0].contains("(vdb, serial number ending in 00AB12)"), "one of two alike: {}", pages[0]);
        assert!(!pages[0].contains('\u{202e}'));
        let plain = PLAN.replace("encrypt=yes\nrecovery=yes", "encrypt=no\nrecovery=no");
        let (pages, out) = asked(&plain, |t, _| Some(usual(t)));
        assert_eq!(read(&out.unwrap()), ["login-secret", "", ""]);
        assert_eq!(pages.len(), 3);
    }

    #[test]
    fn a_no_on_any_page_hands_nothing_over() {
        for at in 0..7 {
            let mut n = 0;
            let (pages, out) = asked(PLAN, |t, _| {
                n += 1;
                (n <= at).then(|| usual(t))
            });
            assert_eq!((pages.len(), out), (at + 1, Err(Over)));
        }
    }

    #[test]
    fn the_word_has_to_be_typed() {
        let (pages, out) = asked(PLAN, |_, _| Some("yes".into()));
        assert_eq!((pages.len(), out), (TRIES, Err(Over)));
        let mut n = 0;
        let (pages, out) = asked(PLAN, |t, _| {
            n += 1;
            Some(if n == 1 { "ERASED".into() } else { usual(t) })
        });
        assert!(out.is_ok() && pages[1].contains("another word"), "another try, and why: {pages:?}");
    }

    #[test]
    fn a_password_typed_otherwise_is_asked_again() {
        let mut n = 0;
        let (pages, out) = asked(PLAN, |t, _| {
            n += 1;
            Some(if n == 3 { "login-secrte".into() } else { usual(t) })
        });
        assert_eq!(read(&out.unwrap())[0], "login-secret");
        assert!(pages[3].contains("not the same"), "{pages:?}");
    }

    #[test]
    fn the_disk_with_the_login_password() {
        let (pages, out) = asked(PLAN, |t, _| Some(if t.contains("disk's") { String::new() } else { usual(t) }));
        assert_eq!(read(&out.unwrap())[..2], ["login-secret", "login-secret"]);
        assert_eq!(pages.len(), 6);
        // One that could not be typed at the start: said why, and another asked for.
        let (pages, out) = asked(PLAN, |t, w| {
            Some(match t {
                _ if t.contains("disk's") && w.contains("Leave this empty") => String::new(),
                _ if t.contains("assword") && !t.contains("disk's") => "p\u{e9}ch\u{e9}".into(),
                _ => usual(t),
            })
        });
        assert_eq!(read(&out.unwrap())[..2], ["p\u{e9}ch\u{e9}", "disk-secret"]);
        assert!(pages.iter().any(|p| p.contains("cannot be used here") && p.contains("plain letters")), "{pages:?}");
        // And the disk's own.
        let mut first = true;
        let (pages, out) = asked(PLAN, |t, _| {
            let bad = t.contains("disk's") && std::mem::take(&mut first);
            Some(if bad { "gr\u{fc}n".into() } else { usual(t) })
        });
        assert_eq!(read(&out.unwrap())[1], "disk-secret");
        assert!(pages[4].contains("plain letters"), "{pages:?}");
    }

    #[test]
    fn a_key_written_down_wrong_is_shown_again() {
        let mut first = true;
        let (pages, out) = asked(PLAN, |t, _| {
            let bad = t == "Type your recovery key" && std::mem::take(&mut first);
            Some(if bad { "123456".into() } else { usual(t) })
        });
        assert!(out.is_ok());
        assert_eq!(pages.iter().filter(|p| p.starts_with("Write down")).count(), 2);
    }

    #[test]
    fn a_window_that_closes_ends_it() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        let (window, other) = UnixStream::pair().unwrap();
        let there = std::thread::spawn(move || {
            prompt(&mut theirs, &window, &Plan::parse(PLAN).unwrap(), &facts(), &mut std::io::sink())
        });
        assert!(matches!(proto::read_from_vdm(&mut ours), Ok(FromVdm::Page { .. })));
        drop(other);
        assert_eq!(there.join().unwrap(), Err(Over));
    }

    /// An engine that says `script`, and what came of it.
    fn engine_says(name: &str, script: &str, listening: bool) -> (State, Option<State>, Vec<String>) {
        let d = std::env::temp_dir().join(format!("vdm-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let program = d.join("engine");
        std::fs::write(
            &program,
            format!("#!/bin/sh\n[ \"$1\" = run ] || exit 9\ngrep -q '^user=ada$' \"$2\" || exit 9\n{script}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (ours, theirs) = UnixStream::pair().unwrap();
        let hears = listening.then(|| {
            let mut ours = ours.try_clone().unwrap();
            std::thread::spawn(move || {
                let mut all = Vec::new();
                while let Ok(FromVdm::At { step, of, words }) = proto::read_from_vdm(&mut ours) {
                    all.push(format!("{step}/{of} {words}"));
                }
                all
            })
        });
        drop(ours);
        let (work, state) = (d.join("work"), d.join("state"));
        let ended = watched(&program, &work, &state, &Plan::parse(PLAN).unwrap(), Some(&theirs));
        drop(theirs);
        let heard = hears.map(|h| h.join().unwrap()).unwrap_or_default();
        let kept = State::read(&state);
        std::fs::remove_dir_all(&d).unwrap();
        (ended, kept, heard)
    }

    #[test]
    fn the_engine_heard_to_its_end() {
        let steps = "echo step 1 9 Looking; echo noise; echo step 5 9 Copying the system";
        let (ended, kept, heard) = engine_says("done", &format!("{steps}; echo done"), true);
        assert_eq!((ended, heard), (State::Done, vec!["1/9 Looking".into(), "5/9 Copying the system".to_string()]));
        assert_eq!(kept, Some(State::Step(5, 9, "Copying the system".into())));
        // Nobody hears it: it goes on all the same.
        assert_eq!(
            engine_says("alone", &format!("{steps}; sleep 0.2; echo step 9 9 x; echo done"), false).0,
            State::Done
        );
        let (ended, ..) = engine_says("failed", &format!("{steps}; echo 'failed It is full. Lost.'; exit 1"), true);
        assert_eq!(ended, State::Failed("It is full. Lost.".into()));
        // Gone without a word: what it had begun decides what is said.
        assert_eq!(engine_says("killed", &format!("{steps}; kill -9 $$"), true).0, State::Failed(CRASHED.into()));
        let State::Failed(why) = engine_says("early", "echo step 1 9 x; kill -9 $$", true).0 else { panic!() };
        assert!(why.ends_with("Nothing was changed."));
        // "done" and then a failure is none.
        assert_eq!(engine_says("both", "echo step 2 9 x; echo done; exit 1", true).0, State::Failed(CRASHED.into()));
    }

    #[test]
    fn what_became_of_the_disk_is_never_cut_off() {
        let end = "What was on the disk is lost, and it does not start.";
        for filler in ["x", "\u{e9}", "\u{65e5}", "\u{1f600}"] {
            let said = fitting(&format!("{}. {end}", filler.repeat(900)));
            assert!(said.len() <= proto::MAX_TEXT && said.ends_with(end) && said.starts_with(filler), "{said}");
        }
        assert_eq!(fitting(end), end);
        for n in 500..530 {
            assert!(fitting(&"\u{1f600}".repeat(n)).len() <= proto::MAX_TEXT);
        }
    }

    #[test]
    fn an_install_that_an_earlier_vdm_began() {
        let d = std::env::temp_dir().join(format!("vdm-install-at-work-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (state, log) = (d.join("state"), d.join("log"));
        assert!(!at_work_in(&state, &log), "none was");
        let engine = std::fs::File::create(&log).unwrap();
        engine.try_lock().unwrap();
        State::Step(5, 9, "Copying".into()).keep(&state).unwrap();
        assert_eq!(std::fs::metadata(&state).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(at_work_in(&state, &log));
        drop(engine);
        assert!(!at_work_in(&state, &log), "it is gone, whatever its last word was");
        let _engine = std::fs::File::open(&log).unwrap().try_lock();
        State::Done.keep(&state).unwrap();
        assert!(!at_work_in(&state, &log));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
