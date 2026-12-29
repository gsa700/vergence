//! A job told to the session's list of copies and downloads (bus v78): how far
//! it is, and what is asked of it there. A job that writes to a drive people
//! pull out waits for its turn at that drive first. With no server, or an
//! older one, work goes on as if this were not here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use vergence_media::drives;
use vergence_protocol::Client;
use vergence_protocol::bus::{ClientMsg, ServerMsg};
use vergence_protocol::transfers::{AGAIN, Ask, At, Begin, Say, State, TRANSFERS};

use crate::ops::{self, Done, Left, Progress};

/// A job that needs no turn is not worth telling of before it has run this long.
const WORTH: Duration = Duration::from_millis(400);
/// How often it says how far it is.
const EVERY: Duration = Duration::from_millis(200);

/// What a job is, for the list.
#[derive(Default)]
pub(crate) struct About {
    pub title: String,
    pub way: String,
    /// The folder it writes to.
    pub into: Option<PathBuf>,
    /// It can be held between two pieces.
    pub pauses: bool,
}

impl About {
    /// These copied, moved, or made into something in `into`.
    pub fn of(verb: &str, what: &[PathBuf], into: &Path) -> About {
        let title = match what {
            [one] => name(one),
            many => format!("{} items", many.len()),
        };
        let from = what.first().and_then(|p| p.parent());
        let from = from.filter(|d| what.iter().all(|p| p.parent() == Some(d))).map_or("several folders".into(), place);
        let within = what.iter().all(|p| p.parent() == Some(into));
        let way = if within {
            format!("{verb} in {}", place(into))
        } else {
            format!("{verb} from {from} to {}", place(into))
        };
        About { title, way, into: Some(into.to_path_buf()), pauses: false }
    }

    /// Nothing but its words.
    pub fn words(title: &str) -> About {
        About { title: title.into(), ..Default::default() }
    }
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn place(dir: &Path) -> String {
    match std::env::var_os("HOME") {
        Some(home) if dir == Path::new(&home) => "Home".into(),
        _ => name(dir),
    }
}

/// The drive people pull out that `dir` is on: the disk, and its name for them.
fn drive_of(dir: &Path) -> Option<(String, String)> {
    use std::os::unix::fs::MetadataExt;
    let disk = drives::removable_disk(dir.metadata().ok()?.dev())?;
    let all = vergence_widgets::files::drive_list();
    let on = all.iter().filter(|d| dir.starts_with(&d.path)).max_by_key(|d| d.path.len());
    let called = on.map_or_else(|| disk.clone(), |d| d.name.clone());
    Some((disk, called))
}

/// Jobs that are not over: the program stays for them when its last window is
/// closed.
static WORKING: AtomicUsize = AtomicUsize::new(0);

struct Working;

impl Working {
    fn new() -> Working {
        WORKING.fetch_add(1, Relaxed);
        Working
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING.fetch_sub(1, Relaxed);
    }
}

/// Returns once no job is left.
pub(crate) fn wait_for_work() {
    while WORKING.load(Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
}

type Outcome = (Done, Option<String>);

/// `work` done and told of. On a thread of its own, for it waits.
pub(crate) fn told(about: About, p: &Arc<Progress>, work: impl FnOnce() -> Outcome) -> Outcome {
    told_on(None, about, p, work, |_| false).0
}

/// A paste done and told of. Should it fail, the session's list can have what
/// is left of it done again: that is waited for on a thread of its own, and
/// the program stays for it when its windows are closed.
pub(crate) fn paste(plan: Vec<(PathBuf, PathBuf)>, into: &Path, cut: bool, p: &Arc<Progress>) -> Outcome {
    let (out, again) = paste_on(None, ops::all_left(plan), into, cut, p);
    if let Some((mut bus, mut left)) = again {
        let (into, on_drive) = (into.to_path_buf(), drive_of(into).is_some() || pulled(&out));
        let working = Working::new();
        std::thread::spawn(move || {
            let _working = working;
            while asked_again(&mut bus) {
                // Nobody undoes it, nor sees what goes wrong, but in the list.
                let p = Arc::new(Progress::default());
                let there = into.is_dir() && (!on_drive || drive_of(&into).is_some());
                p.alone.store(there, Relaxed);
                let again = if there {
                    paste_on(Some(bus), left, &into, cut, &p).1
                } else {
                    let what: Vec<PathBuf> = left.iter().map(|l| l.from.clone()).collect();
                    let why = format!("“{}” is not there. Plug the drive in, then try again.", place(&into));
                    let work = || (Done::nothing(), Some(why));
                    told_on(Some(bus), about(&what, &into, cut), &p, work, |_| true).1.map(|bus| (bus, left))
                };
                let Some(again) = again else { return };
                (bus, left) = again;
            }
        });
    }
    out
}

fn about(what: &[PathBuf], into: &Path, cut: bool) -> About {
    About { pauses: true, ..About::of(if cut { "Moving" } else { "Copying" }, what, into) }
}

/// Whether the work ended by its drive being pulled out ([`told_on`]'s words).
fn pulled(out: &Outcome) -> bool {
    out.1.as_ref().is_some_and(|e| e.contains(PULLED))
}

const PULLED: &str = "was pulled out too early";

/// What is `left` of a paste done; and, if that failed and may be tried again,
/// what is left then, with the connection it is asked for on.
fn paste_on(
    bus: Option<Client>,
    left: Vec<Left>,
    into: &Path,
    cut: bool,
    p: &Arc<Progress>,
) -> (Outcome, Option<(Client, Vec<Left>)>) {
    let what: Vec<PathBuf> = left.iter().map(|l| l.from.clone()).collect();
    let (first, now) = (bus.is_none(), std::cell::RefCell::new(left));
    let work = || {
        if !first {
            let anew = ops::done_anew(&now.borrow(), p);
            match anew {
                Ok(l) => *now.borrow_mut() = l,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                    return (Done::nothing(), Some("Stopped.".into()));
                }
                Err(e) => return (Done::nothing(), Some(vergence_widgets::files::plain(&e))),
            }
        }
        let plan: Vec<(PathBuf, PathBuf)> = now.borrow().iter().map(|l| (l.from.clone(), l.to.clone())).collect();
        ops::run_paste(&plan, cut, p)
    };
    let rest = |done: &Done| {
        let left = ops::still_left(&now.borrow(), done, p);
        *now.borrow_mut() = left;
        !now.borrow().is_empty()
    };
    let (out, bus) = told_on(bus, about(&what, into, cut), p, work, rest);
    (out, bus.map(|bus| (bus, now.into_inner())))
}

/// Waits until a job that failed is asked for again. False: nobody will.
fn asked_again(bus: &mut Client) -> bool {
    loop {
        match bus.next_event() {
            Ok(ServerMsg::TransferAsk { ask: Ask::Again, .. }) => return true,
            Ok(ServerMsg::TransferAsk { ask: Ask::Over, .. }) | Err(_) => return false,
            Ok(_) => {}
        }
    }
}

/// `work` done and told of, as one more job on `bus` if one is given. If it
/// failed and `rest` says that something is left to do, that is offered, and
/// the connection on which it is asked for comes back.
fn told_on(
    bus: Option<Client>,
    about: About,
    p: &Arc<Progress>,
    work: impl FnOnce() -> Outcome,
    rest: impl FnOnce(&Done) -> bool,
) -> (Outcome, Option<Client>) {
    let _working = Working::new();
    let drive = about.into.as_deref().and_then(drive_of);
    let (go, went) = channel();
    let (over, ends) = channel();
    let teller = {
        let (p, drive) = (p.clone(), drive.clone());
        std::thread::spawn(move || {
            let bus = tell(bus, about, drive, &p, go, ends);
            // Whatever became of the list, the work is not to wait for it.
            p.listed.store(false, Relaxed);
            p.paused.store(false, Relaxed);
            bus
        })
    };
    let turn = drive.is_none() || its_turn(&went, p);
    p.waiting.store(false, Relaxed);
    let (done, error) = if turn { work() } else { (Done::nothing(), Some("Stopped.".into())) };
    // Known before the last sync, which finds nothing wrong with a drive that
    // is gone: what it was to write failed already.
    let cut = error.as_ref().map(|_| p.cut_short());
    let settled = if turn { crate::ops::settle(&done, p) } else { None };
    let unsettled = settled.is_some();
    let mut error = error.or(settled);
    let mut end = ending(p, error.as_deref(), unsettled);
    // Not the disk's error, which says less than what happened.
    if let (State::Failed, Some((disk, called))) = (end.0, &drive)
        && goes(disk)
    {
        let notice = format!("“{called}” {PULLED}");
        let why = cut.unwrap_or_else(|| p.cut_short());
        error = Some(format!("{notice}. {why}"));
        end = (State::Failed, why, notice);
    }
    let again = end.0 == State::Failed && rest(&done);
    let _ = over.send((end, again));
    let bus = teller.join().ok().flatten();
    ((done, error), bus)
}

/// Whether the drive is gone. Pulled out, its writes fail a moment before the
/// system takes it away.
fn goes(disk: &str) -> bool {
    (0..20).any(|_| {
        let gone = !drives::is_there(disk);
        if !gone {
            std::thread::sleep(Duration::from_millis(50));
        }
        gone
    })
}

/// How the work ended, for the list.
fn ending(p: &Progress, error: Option<&str>, unsettled: bool) -> (State, String, String) {
    let (done, total) = (p.done.load(Relaxed), p.total.load(Relaxed));
    match error {
        None => (State::Done, String::new(), String::new()),
        Some("Stopped.") => (State::Canceled, String::new(), String::new()),
        // All of it went, and there is a word about it.
        Some(_) if !unsettled && total > 0 && done >= total => (State::Done, String::new(), String::new()),
        Some(why) => {
            let notice = if p.alone.load(Relaxed) { "Not everything was done".into() } else { String::new() };
            (State::Failed, why.into(), notice)
        }
    }
}

/// Waits for the job's turn. False: it was stopped before it came.
fn its_turn(went: &Receiver<()>, p: &Progress) -> bool {
    loop {
        match went.recv_timeout(Duration::from_millis(100)) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return !p.stop.load(Relaxed),
            Err(RecvTimeoutError::Timeout) if p.stop.load(Relaxed) => return false,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Tells the server of the job until it is over. Returning lets the work begin.
/// The connection comes back if the job can be asked for again on it.
fn tell(
    bus: Option<Client>,
    about: About,
    drive: Option<(String, String)>,
    p: &Progress,
    go: Sender<()>,
    ends: Receiver<((State, String, String), bool)>,
) -> Option<Client> {
    let mut bus = match bus {
        Some(bus) => bus,
        None => {
            if drive.is_none() && !matches!(ends.recv_timeout(WORTH), Err(RecvTimeoutError::Timeout)) {
                return None;
            }
            std::env::var_os(vergence_protocol::BUS_ENV)?;
            Client::connect("vergence-files-work").ok().filter(|bus| bus.speaks(TRANSFERS))?
        }
    };
    let (disk, called) = drive.unzip();
    let begin = Begin {
        title: about.title,
        way: about.way,
        onto: disk.iter().cloned().collect(),
        drive: called.unwrap_or_default(),
        pauses: about.pauses,
        opens: true,
    };
    let say = |bus: &mut Client, say| {
        let serial = bus.next_serial();
        bus.send(&ClientMsg::Transfer { serial, job: 1, say }).is_ok()
    };
    if !say(&mut bus, Say::Begin(begin)) {
        return None;
    }
    p.listed.store(true, Relaxed);
    let (mut last, mut said_at) = (At::default(), Instant::now());
    loop {
        match ends.try_recv() {
            Ok(((how, why, notice), again)) => {
                let again = again && bus.speaks(AGAIN) && say(&mut bus, Say::Again);
                let said = say(&mut bus, Say::End { how, why, notice });
                return (again && said).then_some(bus);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        // Soon enough that a short job's end does not wait.
        let ready = vergence_protocol::sock::poll_readable(&[Some(bus.raw_fd())], Some(Duration::from_millis(50)));
        match ready {
            Ok(r) if r[0] && !bus.read_ready().unwrap_or(false) => return None,
            Err(_) => return None,
            Ok(_) => {}
        }
        loop {
            match bus.try_event() {
                Ok(Some(ServerMsg::TransferAsk { ask, .. })) => match ask {
                    Ask::Go => {
                        p.waiting.store(false, Relaxed);
                        p.paused.store(false, Relaxed);
                        let _ = go.send(());
                    }
                    Ask::Wait => p.waiting.store(true, Relaxed),
                    Ask::Pause => p.paused.store(true, Relaxed),
                    Ask::Cancel => p.stop.store(true, Relaxed),
                    Ask::Again | Ask::Over | Ask::Other(_) => {}
                },
                // The list would not have it: the work goes on without.
                Ok(Some(ServerMsg::Error { .. })) | Err(_) => return None,
                Ok(Some(_)) => {}
                Ok(None) => break,
            }
        }
        // Held for a drive that is gone, it would never say so.
        if p.paused.load(Relaxed) && disk.as_ref().is_some_and(|d| !drives::is_there(d)) {
            p.paused.store(false, Relaxed);
        }
        if said_at.elapsed() >= EVERY {
            said_at = Instant::now();
            let at = At {
                done: p.done.load(Relaxed),
                total: p.total.load(Relaxed),
                now: p.now.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                left: p.items_left.load(Relaxed),
                finishing: p.finishing.load(Relaxed),
            };
            if at != last {
                last = at.clone();
                if !say(&mut bus, Say::At(at)) {
                    return None;
                }
            }
        }
    }
}

/// The window that shows the list, in front.
pub(crate) fn show() {
    vergence_widgets::transfers::show("vergence-files-work");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_in_words() {
        let p = |s: &str| PathBuf::from(s);
        let a = About::of("Copying", &[p("/a/Downloads/x.iso")], Path::new("/run/media/me/USB"));
        assert_eq!((a.title.as_str(), a.way.as_str()), ("x.iso", "Copying from Downloads to USB"));
        let a = About::of("Moving", &[p("/a/b/x"), p("/a/b/y")], Path::new("/c"));
        assert_eq!((a.title.as_str(), a.way.as_str()), ("2 items", "Moving from b to c"));
        let a = About::of("Copying", &[p("/a/b/x"), p("/a/c/y")], Path::new("/"));
        assert_eq!(a.way, "Copying from several folders to /");
        assert_eq!(About::of("Compressing", &[p("/a/b/x")], Path::new("/a/b")).way, "Compressing in b");
    }

    #[test]
    fn how_a_job_ended() {
        let p = Progress::default();
        p.total.store(10, Relaxed);
        p.done.store(4, Relaxed);
        assert_eq!(ending(&p, None, false).0, State::Done);
        assert_eq!(ending(&p, Some("Stopped."), false).0, State::Canceled);
        assert_eq!(ending(&p, Some("it is full"), false), (State::Failed, "it is full".into(), String::new()));
        p.alone.store(true, Relaxed);
        assert!(!ending(&p, Some("it is full"), false).2.is_empty(), "its window is closed: said by a notice");
        // All went, with a word about what was left out; but not if the drive failed at the end.
        p.done.store(10, Relaxed);
        assert_eq!(ending(&p, Some("2 items were left out"), false).0, State::Done);
        assert_eq!(ending(&p, Some("Not all of it may be on the drive"), true).0, State::Failed);
    }

    /// On a real drive, slow, mounted at VERGENCE_SLOW_DRIVE and pulled out
    /// while this runs: tools/lab/erase-vm, which then looks what is on it.
    #[test]
    #[ignore]
    fn a_pulled_drive_is_told_of() {
        let Some(drive) = std::env::var_os("VERGENCE_SLOW_DRIVE").map(PathBuf::from) else { return };
        let from = PathBuf::from(std::env::var_os("VERGENCE_SLOW_FROM").unwrap());
        let mut names: Vec<_> = std::fs::read_dir(&from).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        let plan: Vec<_> = names.iter().map(|n| (from.join(n), drive.join(n))).collect();
        let p = Arc::new(Progress::default());
        let about = About::of("Copying", &[from.join(&names[0])], &drive);
        let (_, why) = told(about, &p, || crate::ops::run_paste(&plan, false, &p));
        println!("said: {}", why.unwrap_or_default());
    }

    #[test]
    fn work_goes_on_with_no_list() {
        let p = Arc::new(Progress::default());
        let (_, why) = told(About::words("Undoing"), &p, || (Done::nothing(), Some("no".into())));
        assert_eq!(why.as_deref(), Some("no"));
        wait_for_work();
    }
}
