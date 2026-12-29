// The drive list (drives milestone 1): the
// server keeps the one list, since the desktop's icons and FileView, each
// reading the mounts on its own, disagreed about a USB stick. A thread looks at the
// mount table and the automounter's /media (vergence-media drives.rs) every
// two seconds, and at once when poked (after an action); the list goes to
// the subscribers of the bus topic `Drives` whenever it changes. Eject,
// Mount and Mount Disk Image are done here on a worker, so one "Safe to
// remove" comes from the server whichever app asked (a disk image put away
// says nothing), and before it "Finishing writing" while that takes a while:
// the drive is gone from the list at once, and written to for minutes after. `vctl drives` prints the list.
// A drive let go of with trash of the person's on it says how much, with a
// button that mounts it once more, empties that and lets go of it again; until
// the notice is closed the drive is left on for it.

use crate::wake::InsertMarked;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use smithay::reexports::calloop::channel::{self, Event};
use vergence_media::{Kept, trash};
use vergence_protocol::bus::{DriveAction, DriveInfo, DriveKind, ErrorCode, ServerMsg, Topic};

use crate::Server;

/// How often the drives are looked at when nothing pokes.
const EVERY: Duration = Duration::from_secs(2);

/// How long an eject takes before it is told of.
const SOON: Duration = Duration::from_millis(1500);

/// How long the trash on a drive is counted before it is let go of; more than
/// that is told of without its size.
const COUNTED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Drives {
    pub list: Vec<DriveInfo>,
    /// Pokes the watching thread to look again now.
    poke: Option<mpsc::Sender<()>>,
    /// Sends a finished action's answer back to the event loop.
    done: Option<channel::Sender<Heard>>,
    /// The drives being ejected, by who asked (client and serial), and the
    /// notice that says so, once there is one.
    ejecting: HashMap<(u32, u32), Option<u32>>,
    /// The notices that offer to empty the trash left on a drive: the drive
    /// and its name.
    trash: HashMap<u32, (Kept, String)>,
}

/// The trash on a drive let go of: its size, if it was counted in time, and
/// the drive, if it can be mounted once more.
pub struct Left {
    size: Option<u64>,
    kept: Option<Kept>,
}

/// What the threads tell the event loop.
pub enum Heard {
    List(Vec<DriveInfo>),
    /// An eject that is taking a while: the drive's name.
    Writing {
        client: u32,
        serial: u32,
        name: String,
    },
    /// An action done: the client and its serial, and where it is mounted (or why not);
    /// the drive's name and kind, for the notice.
    Done {
        client: u32,
        serial: u32,
        result: Result<String, String>,
        action: DriveAction,
        name: String,
        kind: Option<DriveKind>,
        left: Option<Left>,
    },
    /// A drive's trash emptied and the drive let go of again: how many items
    /// stayed, or why it was not (and whether the drive is mounted still).
    /// `note` says that it is going on.
    Emptied {
        note: u32,
        name: String,
        result: Result<usize, (String, bool)>,
    },
}

impl Server {
    /// Starts watching the drives (any session but the login screen's).
    pub fn drives_start(&mut self) {
        if crate::greeter() {
            return;
        }
        let (tx, rx) = channel::channel::<Heard>();
        let res = self.loop_handle.insert_marked(rx, |event, _, state| {
            if let Event::Msg(heard) = event {
                state.drives_heard(heard);
            }
        });
        if let Err(e) = res {
            return tracing::warn!("drives: {e}");
        }
        let (poke, poked) = mpsc::channel::<()>();
        let list_tx = tx.clone();
        let started = std::thread::Builder::new().name("drives".into()).spawn(move || {
            let mut last: Vec<DriveInfo> = Vec::new();
            let mut first = true;
            loop {
                // A drive ejected and since pulled out is forgotten (plugged in again, it shows).
                vergence_media::drives::prune_ejected();
                // A drive pulled out while mounted is let go of (FreeBSD keeps its mount).
                for stale in vergence_media::drives::stale_mounts() {
                    match vergence_media::eject(&stale) {
                        Ok(_) => tracing::info!("drives: {} was pulled out while mounted; unmounted", stale.display()),
                        Err(e) => tracing::warn!(
                            "drives: {} was pulled out while mounted and could not be unmounted: {e}",
                            stale.display()
                        ),
                    }
                }
                let now = vergence_media::drives::scan();
                if now != last || first {
                    first = false;
                    last = now.clone();
                    if list_tx.send(Heard::List(now)).is_err() {
                        return;
                    }
                }
                match poked.recv_timeout(EVERY) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        if let Err(e) = started {
            return tracing::warn!("drives: can't start watching: {e}");
        }
        // FreeBSD: devd tells when a disk's node comes or goes; looked at at
        // once, so a drive shows up without waiting for the next scan.
        #[cfg(target_os = "freebsd")]
        {
            let p = poke.clone();
            let _ = std::thread::Builder::new().name("drives devd".into()).spawn(move || devd_disks(p));
        }
        self.drives.poke = Some(poke);
        self.drives.done = Some(tx);
    }

    fn drives_heard(&mut self, heard: Heard) {
        match heard {
            Heard::List(list) => {
                tracing::info!(
                    "drives: {}",
                    list.iter()
                        .map(|d| format!("{} ({:?}{})", d.path, d.kind, if d.mounted { "" } else { ", not mounted" }))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                self.drives.list = list;
                // One mounted again some other way: no longer safe to remove.
                let back: Vec<u32> = (self.drives.trash.iter())
                    .filter(|(_, (k, _))| {
                        self.drives.list.iter().any(|d| d.mounted && k.top.as_os_str() == d.path.as_str())
                    })
                    .map(|(id, _)| *id)
                    .collect();
                for id in back {
                    self.drives.trash.remove(&id);
                    self.notify_close(crate::notify::Origin::Server, id);
                }
                let m = ServerMsg::Drives { serial: 0, drives: self.drives.list.clone() };
                for id in self.bus_subscribers(Topic::Drives) {
                    self.bus_send(id, m.clone());
                }
            }
            Heard::Writing { client, serial, name } => {
                // Over meanwhile: nothing to say.
                if self.drives.ejecting.contains_key(&(client, serial)) {
                    let id = self.drive_note(0, format!("Finishing writing to “{name}”"), LEAVE_IT, Vec::new());
                    self.drives.ejecting.insert((client, serial), Some(id));
                }
            }
            Heard::Done { client, serial, result, action, name, kind, left } => {
                let note = self.drives.ejecting.remove(&(client, serial)).flatten();
                if let Some(id) = note.filter(|_| result.is_err()) {
                    self.notify_close(crate::notify::Origin::Server, id);
                }
                match &result {
                    Ok(path) => {
                        self.bus_send(client, ServerMsg::DriveDone { serial, path: path.clone() });
                        // One notice, from here (the server's one "Safe to remove"; see
                        // drives milestone 1); a disk image or a network mount let go of says nothing.
                        if action == DriveAction::Eject
                            && matches!(kind, Some(DriveKind::Removable | DriveKind::Optical))
                        {
                            let (size, kept) = left.map_or((None, None), |l| (Some(l.size), l.kept));
                            let body = removable_words(size);
                            let empty = kept.iter().map(|_| ("empty".into(), "Empty Trash".into())).collect();
                            let id =
                                self.drive_note(note.unwrap_or(0), format!("Safe to remove “{name}”"), &body, empty);
                            if let Some(kept) = kept {
                                self.drives.trash.insert(id, (kept, name));
                            }
                        }
                    }
                    Err(why) => self
                        .bus_send(client, ServerMsg::Error { serial, code: ErrorCode::Failed, message: why.clone() }),
                }
                self.drives_poke();
            }
            Heard::Emptied { note, name, result } => {
                let (summary, body) = emptied_words(&name, result);
                self.drive_note(note, summary, &body, Vec::new());
                self.drives_poke();
            }
        }
    }

    fn drives_poke(&self) {
        if let Some(p) = &self.drives.poke {
            let _ = p.send(());
        }
    }

    /// Empty Trash on the notice of a drive let go of; false if `id` is not one.
    pub fn drive_note_action(&mut self, id: u32) -> bool {
        let Some((kept, name)) = self.drives.trash.remove(&id) else { return false };
        let Some(done) = self.drives.done.clone() else { return true };
        let note = self.drive_note(0, format!("Emptying the trash on “{name}”"), LEAVE_IT, Vec::new());
        let started = std::thread::Builder::new().name("drive trash".into()).spawn(move || {
            let result = empty_kept(&kept);
            let _ = done.send(Heard::Emptied { note, name, result });
        });
        if let Err(e) = started {
            tracing::warn!("drives: can't empty the trash: {e}");
            self.notify_close(crate::notify::Origin::Server, note);
        }
        true
    }

    /// A notice of the server's is closed: a drive left on for it is powered off.
    pub fn drive_note_closed(&mut self, id: u32) {
        if let Some((kept, _)) = self.drives.trash.remove(&id) {
            let off = move || vergence_media::power_off(&kept);
            if let Err(e) = std::thread::Builder::new().name("drive off".into()).spawn(off) {
                tracing::warn!("drives: can't power a drive off: {e}");
            }
        }
    }

    /// A notice about a drive, in place of the one before (0: none).
    fn drive_note(&mut self, replaces: u32, summary: String, body: &str, actions: Vec<(String, String)>) -> u32 {
        let req = crate::notify::Request {
            app: String::new(),
            replaces,
            summary,
            body: body.into(),
            urgency: 1,
            timeout_ms: 0,
            actions,
        };
        self.notify(crate::notify::Origin::Server, req)
    }

    /// The topic's state for a new subscriber.
    pub fn bus_drives(&self) -> ServerMsg {
        ServerMsg::Drives { serial: 0, drives: self.drives.list.clone() }
    }

    /// A client's drive action: done on a worker, answered when it is.
    pub fn drive_action(&mut self, client: u32, serial: u32, action: DriveAction, path: String) {
        let Some(done) = self.drives.done.clone() else {
            return self.bus_send(
                client,
                ServerMsg::Error {
                    serial,
                    code: ErrorCode::Failed,
                    message: "the drives are not watched in this session".into(),
                },
            );
        };
        let known = self.drives.list.iter().find(|d| d.path == path).cloned();
        // Only drives the list has are ejected or mounted; an image is any file
        // (vergence-media checks it, and the FreeBSD helper again as root).
        if action != DriveAction::MountImage && known.is_none() {
            return self.bus_send(
                client,
                ServerMsg::Error {
                    serial,
                    code: ErrorCode::Failed,
                    message: format!("{path} is not a drive this session knows"),
                },
            );
        }
        let name = known.as_ref().map_or_else(
            || std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            |d| d.name.clone(),
        );
        let kind = known.as_ref().map(|d| d.kind);
        if action == DriveAction::Eject && kind == Some(DriveKind::Removable) {
            self.drives.ejecting.insert((client, serial), None);
            let (late, name) = (done.clone(), name.clone());
            let _ = std::thread::Builder::new().name("drive eject".into()).spawn(move || {
                std::thread::sleep(SOON);
                let _ = late.send(Heard::Writing { client, serial, name });
            });
        }
        let started = std::thread::Builder::new().name("drive action".into()).spawn(move || {
            let p = std::path::Path::new(&path);
            let mut left = None;
            let result = match action {
                DriveAction::Eject if kind == Some(DriveKind::Removable) => eject_told(p).map(|l| {
                    left = l;
                    String::new()
                }),
                DriveAction::Eject => eject(p).map(|()| String::new()),
                // Looked into, the automounter mounts it.
                DriveAction::Mount => std::fs::read_dir(p).map(|_| path.clone()).map_err(|e| e.to_string()),
                DriveAction::MountImage => vergence_media::mount_image(p).map(|at| at.to_string_lossy().into_owned()),
            };
            let _ = done.send(Heard::Done { client, serial, result, action, name, kind, left });
        });
        if let Err(e) = started {
            self.drives.ejecting.remove(&(client, serial));
            tracing::warn!("drives: can't start the action: {e}");
        }
    }
}

/// FreeBSD: reads devd's pipe (as drm.rs does for monitors; each reader has
/// every event) and pokes the drive thread when a disk's or a label's node
/// is made or taken away.
#[cfg(target_os = "freebsd")]
fn devd_disks(poke: mpsc::Sender<()>) {
    use std::io::BufRead;
    loop {
        if let Ok(stream) = std::os::unix::net::UnixStream::connect("/var/run/devd.pipe") {
            for line in std::io::BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                if is_disk_node(&line) && poke.send(()).is_err() {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// devd's "!system=DEVFS subsystem=CDEV type=CREATE cdev=da0s1" and the like,
/// for disks, cards, discs, md devices and the labels the automounter uses.
#[cfg_attr(not(target_os = "freebsd"), allow(dead_code))]
fn is_disk_node(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('!') else { return false };
    if !rest.contains("system=DEVFS") || !rest.contains("subsystem=CDEV") {
        return false;
    }
    rest.split_whitespace().filter_map(|w| w.strip_prefix("cdev=")).any(|c| {
        let base: String = c.chars().take_while(|x| x.is_ascii_alphabetic()).collect();
        matches!(base.as_str(), "da" | "cd" | "mmcsd" | "sdda" | "md")
            || ["msdosfs/", "iso9660/", "label/", "ext2fs/", "ntfs/", "exfat/", "ufs/"].iter().any(|d| c.starts_with(d))
    })
}

const LEAVE_IT: &str = "Leave the drive plugged in until it is safe to remove.";

/// What is said of a drive let go of; `trash`: there is some on it, of this size.
fn removable_words(trash: Option<Option<u64>>) -> String {
    let left = match trash {
        None => return "The drive can be pulled out now.".into(),
        Some(None | Some(0)) => "There is still trash on it.".to_string(),
        Some(Some(n)) => format!("{} of trash is still on it.", vergence_media::drives::size_words(n)),
    };
    format!("The drive can be pulled out now. {left}")
}

/// What came of emptying a drive's trash after it was let go of.
fn emptied_words(name: &str, result: Result<usize, (String, bool)>) -> (String, String) {
    let safe = format!("Safe to remove “{name}”");
    match result {
        Ok(0) => (safe, "Its trash is empty. The drive can be pulled out now.".into()),
        Ok(_) => (safe, "Some of its trash could not be deleted. The drive can be pulled out now.".into()),
        Err((why, false)) => (format!("The trash on “{name}” was not emptied"), why),
        Err((why, true)) => (format!("“{name}” could not be ejected"), why),
    }
}

/// Lets go of a drive people pull out, and says what trash is left on it.
fn eject_told(path: &std::path::Path) -> Result<Option<Left>, String> {
    let Some(dir) = trash::at(path).filter(|d| trash::any(d)) else { return eject(path).map(|()| None) };
    let size = trash::size(&dir, std::time::Instant::now() + COUNTED);
    let kept = vergence_media::eject_kept(path)?;
    match kept {
        Some(_) => note_ejected(path),
        None => eject(path)?,
    }
    Ok(Some(Left { size, kept }))
}

/// Mounts the drive once more, empties its trash and lets go of it for good.
fn empty_kept(kept: &Kept) -> Result<usize, (String, bool)> {
    let top = vergence_media::mount_again(kept).map_err(|e| (e, false))?;
    let stay = trash::at(&top).map_or(0, |dir| trash::empty(&dir));
    // A window that shows the Trash may be looking into it for a moment.
    for left in (0..5).rev() {
        match eject(&top) {
            Ok(()) => break,
            Err(e) if left == 0 => return Err((e, true)),
            Err(_) => std::thread::sleep(Duration::from_millis(300)),
        }
    }
    Ok(stay)
}

/// FreeBSD leaves an ejected drive under /media: noted, so the list leaves it
/// out while it stays plugged in.
fn note_ejected(path: &std::path::Path) {
    if path.starts_with("/media/") {
        vergence_media::drives::note_ejected(path);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_said_of_the_trash_on_a_drive() {
        use super::{emptied_words, removable_words};
        assert_eq!(removable_words(None), "The drive can be pulled out now.");
        assert_eq!(
            removable_words(Some(Some(1_200_000_000))),
            "The drive can be pulled out now. 1.2 GB of trash is still on it."
        );
        for uncounted in [None, Some(0)] {
            assert!(removable_words(Some(uncounted)).ends_with(" There is still trash on it."));
        }
        assert_eq!(emptied_words("S", Ok(0)).0, "Safe to remove “S”");
        assert!(emptied_words("S", Ok(2)).1.starts_with("Some of its trash could not be deleted."));
        assert_eq!(emptied_words("S", Err(("busy".into(), true))).0, "“S” could not be ejected");
        assert_eq!(emptied_words("S", Err(("gone".into(), false))).0, "The trash on “S” was not emptied");
    }

    #[test]
    fn devd_disk_nodes_are_told_apart() {
        assert!(super::is_disk_node("!system=DEVFS subsystem=CDEV type=CREATE cdev=da0s1"));
        assert!(super::is_disk_node("!system=DEVFS subsystem=CDEV type=DESTROY cdev=msdosfs/USB"));
        assert!(!super::is_disk_node("!system=DEVFS subsystem=CDEV type=CREATE cdev=ttyU0"));
        assert!(!super::is_disk_node("!system=DRM subsystem=CONNECTOR type=HOTPLUG"));
    }
}

/// Lets go of a drive: through vergence-media (udisks2, the FreeBSD helper),
/// else `umount` (a network mount); a drive under /media noted as ejected,
/// so the list leaves it out while it stays plugged in.
fn eject(path: &std::path::Path) -> Result<(), String> {
    if vergence_media::eject(path)? {
        note_ejected(path);
        return Ok(());
    }
    let kind = vergence_media::drives::mounts().into_iter().find(|m| m.at == path).map(|m| m.kind).unwrap_or_default();
    let mut tries: Vec<(&str, Vec<&str>)> = Vec::new();
    if kind.starts_with("fuse.") && cfg!(target_os = "linux") {
        tries.push(("fusermount3", vec!["-u"]));
        tries.push(("fusermount", vec!["-u"]));
    }
    // By its full path where there is one: the session's PATH may not have /sbin.
    tries.push((if std::path::Path::new("/sbin/umount").exists() { "/sbin/umount" } else { "umount" }, vec![]));
    let mut why = String::new();
    for (program, args) in tries {
        match std::process::Command::new(program).args(&args).arg(path).stdin(std::process::Stdio::null()).output() {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) => why = String::from_utf8_lossy(&o.stderr).trim().to_string(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => why = e.to_string(),
        }
    }
    Err(if why.is_empty() { "it could not be unmounted.".into() } else { why })
}
