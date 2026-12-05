//! The pictures of the pages' players on the desktop's Now Playing.
//!
//! WebKit announces a page that plays as an MPRIS player of its own
//! (org.mpris.MediaPlayer2.webkit.instance<pid>-<n>, or with an application
//! id, org.mpris.MediaPlayer2.org.webkit.app-<id>.Sandboxed.instance-<n>),
//! its picture the page's
//! artwork as a network address. The server's Now Playing fetches nothing
//! from the network, by design, so the card had no picture. The web service
//! fetched the page; it fetches the picture too: once, over HTTPS, into a
//! private file under the runtime directory (gone at logout, and with the
//! player), and hands the server the local copy (org.vergence.NowPlaying
//! SetArt), which shows it while the player still names that address.
//!
//! WebKit names its players "WebKit"; the server is told which application
//! they are of (SetApp, the program whose page plays), so the card says
//! Navigate with Navigate's icon.
//!
//! A thread of its own on the session bus, blocking calls only; only the
//! players of this service's own page processes are served.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use vergence_dbus::client::{Client, lookup};
use vergence_dbus::{Message, Value};

/// WebKit's players' names: without an application id, and with WebKit's
/// own (the web service gives none).
const PREFIXES: [&str; 2] = ["org.mpris.MediaPlayer2.webkit.instance", "org.mpris.MediaPlayer2.org.webkit.app-"];

fn webkits(name: &str) -> bool {
    PREFIXES.iter().any(|p| name.starts_with(p))
}
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const NOWPLAYING: &str = "org.vergence.NowPlaying";
const NOWPLAYING_PATH: &str = "/org/vergence/NowPlaying";

/// The application (its desktop entry id, as its program said at hello)
/// whose pages play: the one that last opened a view.
static APP: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The program `app_id` opened a view: its pages' players are its own.
pub fn set_app(app_id: &str) {
    if !app_id.is_empty() && app_id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        *APP.lock().unwrap_or_else(|e| e.into_inner()) = app_id.to_string();
    }
}

/// The server told which application player `name` is of.
fn tell_app(bus: &mut Client, name: &str) {
    let app = APP.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if app.is_empty() {
        return;
    }
    let m = Message::method_call(
        NOWPLAYING,
        NOWPLAYING_PATH,
        NOWPLAYING,
        "SetApp",
        &[Value::Str(name.into()), Value::Str(app)],
    );
    let _ = bus.call(m, Duration::from_secs(3));
}

/// The largest picture fetched.
const MAX_ART: u64 = 8 << 20;

/// Starts the thread (once); quietly nothing where there is no session bus.
pub fn start() {
    let _ = std::thread::Builder::new().name("nowplaying-art".into()).spawn(|| {
        // Started again after a failure (the bus going away a moment), a
        // little later each time; never quietly gone for good.
        let mut wait = Duration::from_secs(2);
        loop {
            match run() {
                Ok(()) => return,
                Err(e) => eprintln!("vergence-web: Now Playing's pictures: {e} (again in {}s)", wait.as_secs()),
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_secs(120));
        }
    });
}

/// Fetches a page's picture: over HTTPS to the internet only (never the
/// local network or this machine: the address is the page's choice, fetched
/// outside the page), small and quick (a slow server cannot hold the thread).
fn fetch_art(address: &str) -> Option<Vec<u8>> {
    let url = vergence_http::Url::parse(address).ok().filter(|u| u.https)?;
    let tls = vergence_tls::Tls::system()?;
    let opts = vergence_http::Options {
        tls: Some(std::sync::Arc::new(tls)),
        max_body: MAX_ART,
        connect: Duration::from_secs(5),
        answer: Duration::from_secs(15),
        public_only: true,
        ..Default::default()
    };
    let r = vergence_http::get(&url, &opts).ok()?;
    if r.status() != 200 {
        return None;
    }
    r.bytes().ok().filter(|b| !b.is_empty())
}

/// Where the copies are kept: the runtime directory's, owner-only (a real
/// folder of this user's, never one reached through a link).
fn art_dir() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let d = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("vergence-web-art");
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&d);
    let m = std::fs::symlink_metadata(&d).ok()?;
    // SAFETY: getuid takes nothing and cannot fail.
    (m.is_dir() && m.uid() == unsafe { getuid() } && m.mode() & 0o077 == 0).then_some(d)
}

unsafe extern "C" {
    fn getuid() -> u32;
}

/// A key of this run's for the copies' names, so a page cannot pick an
/// address whose copy is another's.
fn salt() -> u64 {
    use std::io::Read;
    let mut b = [0u8; 8];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok();
    if ok {
        u64::from_ne_bytes(b)
    } else {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64)
    }
}

/// The connection `unique` is one of this service's own page processes (a
/// child of it), by the process the bus says it is; where its parent cannot
/// be read (no /proc), taken as ours.
fn ours(bus: &mut Client, unique: &str) -> bool {
    let ask = Message::method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        &[Value::Str(unique.into())],
    );
    let Some(pid) = bus.call(ask, Duration::from_secs(3)).ok().and_then(|r| r.args().ok()?.first()?.as_u32()) else {
        return false;
    };
    parent_of(pid).is_none_or(|ppid| ppid == std::process::id())
}

/// A process's parent, from /proc ("pid (comm) state ppid ...": the comm may
/// hold spaces, so read after the last ')').
fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// The local copy's name for an address (FNV-1a: the same address, the same file).
fn file_for(dir: &std::path::Path, address: &str, salt: u64) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in salt.to_ne_bytes().into_iter().chain(address.bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    dir.join(format!("{h:016x}"))
}

/// The address a player's metadata names as its picture.
fn art_of(metadata: &Value) -> Option<String> {
    let v = lookup(metadata, "mpris:artUrl")?;
    let v = match v {
        Value::Variant(inner) => inner.as_ref(),
        v => v,
    };
    v.as_str().map(str::to_string)
}

struct Seen {
    /// The address last given a copy, and the copy.
    address: String,
    file: PathBuf,
}

fn run() -> std::io::Result<()> {
    let Some(dir) = art_dir() else { return Ok(()) };
    let salt = salt();
    // Copies a crashed service left.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let mut bus = Client::session()?;
    bus.add_match("type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged'")?;
    bus.add_match(&format!("type='signal',interface='{PROPERTIES}',member='PropertiesChanged',path='{MPRIS_PATH}'"))?;
    // Players by their well-known name: the connection owning it, and what was given.
    let mut players: HashMap<String, (String, Option<Seen>)> = HashMap::new();
    let names = bus
        .call(
            Message::method_call(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ListNames",
                &[],
            ),
            Duration::from_secs(5),
        )?
        .args()
        .ok()
        .and_then(|a| a.into_iter().next());
    if let Some(Value::Array(_, names)) = names {
        for n in names.iter().filter_map(Value::as_str).filter(|n| webkits(n)) {
            if let Some(unique) = owner_of(&mut bus, n)
                && ours(&mut bus, &unique)
            {
                players.insert(n.to_string(), (unique, None));
                tell_app(&mut bus, n);
                look(&mut bus, &dir, salt, &mut players, n);
            }
        }
    }
    loop {
        let Some(m) = bus.next_message(Duration::from_secs(3600))? else { continue };
        // Nothing is offered on this connection: a call to it answered so
        // (not kept waiting for ever in the queue).
        if m.kind == vergence_dbus::message::METHOD_CALL {
            let _ = bus.reply_error(&m, "org.freedesktop.DBus.Error.UnknownMethod", "nothing is offered here");
            continue;
        }
        let args = m.args().unwrap_or_default();
        match m.member.as_deref() {
            Some("NameOwnerChanged") => {
                let s = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                let (name, old, new) = (s(0), s(1), s(2));
                if !webkits(&name) {
                    continue;
                }
                if !old.is_empty()
                    && let Some((_, Some(seen))) = players.remove(&name)
                    && !players.values().any(|(_, s)| s.as_ref().is_some_and(|s| s.file == seen.file))
                {
                    let _ = std::fs::remove_file(&seen.file);
                }
                if !new.is_empty() && ours(&mut bus, &new) {
                    players.insert(name.clone(), (new, None));
                    tell_app(&mut bus, &name);
                    look(&mut bus, &dir, salt, &mut players, &name);
                }
            }
            Some("PropertiesChanged") => {
                let sender = m.sender.clone().unwrap_or_default();
                if args.get(1).is_some_and(|changed| lookup(changed, "Metadata").is_some()) {
                    let names: Vec<String> =
                        players.iter().filter(|(_, (owner, _))| *owner == sender).map(|(n, _)| n.clone()).collect();
                    for n in names {
                        look(&mut bus, &dir, salt, &mut players, &n);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The unique name owning `name`.
fn owner_of(bus: &mut Client, name: &str) -> Option<String> {
    let m = Message::method_call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        &[Value::Str(name.into())],
    );
    bus.call(m, Duration::from_secs(5)).ok()?.args().ok()?.first()?.as_str().map(str::to_string)
}

/// A player's picture now: a network one fetched (once) and its copy handed
/// to the server.
/// O_NOFOLLOW (Linux and FreeBSD differ, and Linux's by processor: x86's,
/// then ARM's, the kernel's generic one).
#[cfg(all(target_os = "linux", any(target_arch = "x86", target_arch = "x86_64")))]
const O_NOFOLLOW: i32 = 0o400_000;
#[cfg(all(target_os = "linux", not(any(target_arch = "x86", target_arch = "x86_64"))))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(target_os = "linux"))]
const O_NOFOLLOW: i32 = 0x0100;

fn look(
    bus: &mut Client,
    dir: &std::path::Path,
    salt: u64,
    players: &mut HashMap<String, (String, Option<Seen>)>,
    name: &str,
) {
    let Some((_, seen)) = players.get_mut(name) else { return };
    let name = name.to_string();
    let ask = Message::method_call(
        &name,
        MPRIS_PATH,
        PROPERTIES,
        "Get",
        &[Value::Str(PLAYER.into()), Value::Str("Metadata".into())],
    );
    let Some(metadata) = bus.call(ask, Duration::from_secs(3)).ok().and_then(|r| r.args().ok()?.into_iter().next())
    else {
        return;
    };
    let metadata = match metadata {
        Value::Variant(inner) => *inner,
        v => v,
    };
    let Some(address) = art_of(&metadata).filter(|a| a.starts_with("https://")) else { return };
    if seen.as_ref().is_some_and(|s| s.address == address) {
        return;
    }
    let file = file_for(dir, &address, salt);
    if !file.exists() {
        let Some(body) = fetch_art(&address) else { return };
        // Written beside, then put in place: a copy half written on an error
        // is never there to be shown.
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let part = file.with_extension("part");
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(O_NOFOLLOW)
            .open(&part)
            .and_then(|mut out| out.write_all(&body))
            .and_then(|_| std::fs::rename(&part, &file));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
            return;
        }
    }
    let old = seen.take().filter(|s| s.file != file);
    *seen = Some(Seen { address: address.clone(), file: file.clone() });
    // The last copy gone, unless another player shows it too.
    if let Some(old) = old
        && !players.values().any(|(_, s)| s.as_ref().is_some_and(|s| s.file == old.file))
    {
        let _ = std::fs::remove_file(old.file);
    }
    let tell = Message::method_call(
        NOWPLAYING,
        NOWPLAYING_PATH,
        NOWPLAYING,
        "SetArt",
        &[Value::Str(name), Value::Str(address), Value::Str(format!("file://{}", file.display()))],
    );
    let _ = bus.call(tell, Duration::from_secs(3));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkits_players_known_by_either_name() {
        assert!(webkits("org.mpris.MediaPlayer2.webkit.instance123-4"));
        assert!(webkits("org.mpris.MediaPlayer2.org.webkit.app-cc40.Sandboxed.instance-44"));
        assert!(!webkits("org.mpris.MediaPlayer2.albumwall"));
        assert!(!webkits("org.mpris.MediaPlayer2.firefox.instance_1_2"));
    }

    #[test]
    fn a_process_parent_read() {
        assert_eq!(parent_of(std::process::id()).is_some(), std::path::Path::new("/proc/self/stat").exists());
    }

    #[test]
    fn one_file_an_address() {
        let d = std::path::Path::new("/run/x");
        assert_eq!(file_for(d, "https://a.example/a.jpg", 1), file_for(d, "https://a.example/a.jpg", 1));
        assert_ne!(file_for(d, "https://a.example/a.jpg", 1), file_for(d, "https://a.example/b.jpg", 1));
        assert_ne!(file_for(d, "https://a.example/a.jpg", 1), file_for(d, "https://a.example/a.jpg", 2), "keyed");
    }

    #[test]
    fn the_picture_read_from_metadata() {
        let md = Value::Array(
            "{sv}".into(),
            vec![Value::Entry(
                Box::new(Value::Str("mpris:artUrl".into())),
                Box::new(Value::Variant(Box::new(Value::Str("https://i.example/t.jpg".into())))),
            )],
        );
        assert_eq!(art_of(&md).as_deref(), Some("https://i.example/t.jpg"));
    }
}
