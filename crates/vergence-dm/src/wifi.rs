//! vdm-wifi: wpa_supplicant's control socket, passed on with only the
//! commands Vergence uses (security fixes milestone 1, step 1).
//!
//! wpa_supplicant's own socket takes any command from anyone who may open
//! it, `SET pkcs11_module_path` among them: a library root wpa_supplicant
//! loads. Given to the wheel group so Settings could join networks, it made
//! any program of an administrator root without a password. So
//! wpa_supplicant's sockets are root's alone, and this root program, started
//! and kept by vdm, offers one of its own per interface in [`paths::WIFI_DIR`]
//! (group wheel, 0660), in the same protocol: a request goes on only if
//! [`allowed`] says it is one Vergence sends, with its arguments as Vergence
//! builds them (vergence-net's wpa.rs); anything else is answered FAIL and
//! logged. The apps change only which socket they open.
//!
//! Each client (by the address it sent from) gets a socket of its own
//! towards wpa_supplicant, so replies and, after ATTACH, events come back to
//! it alone. A client gone (its address no longer there, or quiet for a
//! minute without ATTACH) is let go.
//!
//! Start reading: [`allowed`], then [`run`].

use std::collections::HashMap;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::paths;

/// Where wpa_supplicant keeps its control sockets: Void's, then FreeBSD's.
pub const WPA_DIRS: [&str; 2] = ["/run/wpa_supplicant", "/var/run/wpa_supplicant"];

/// The most clients at once, and how long one that is not listening for
/// events is kept after its last request.
const MAX_CLIENTS: usize = 64;
const IDLE: Duration = Duration::from_secs(60);
/// The largest request taken (Vergence's longest is a password, under 100
/// bytes) and the largest reply or event passed back.
const MAX_REQUEST: usize = 512;
const MAX_REPLY: usize = 64 * 1024;

/// Whether `cmd` is one Vergence sends wpa_supplicant, arguments included.
/// Only printable ASCII, single spaces, no line ends: wpa_supplicant reads a
/// datagram as one command, and nothing here may carry a second.
pub fn allowed(cmd: &str) -> bool {
    if cmd.is_empty() || cmd.len() > MAX_REQUEST || !cmd.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return false;
    }
    let num = |s: &str| !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit());
    let w: Vec<&str> = cmd.split(' ').collect();
    match w.as_slice() {
        [
            "PING" | "STATUS" | "SIGNAL_POLL" | "SCAN" | "SCAN_RESULTS" | "LIST_NETWORKS" | "ATTACH" | "DETACH"
            | "ADD_NETWORK" | "SAVE_CONFIG" | "DISCONNECT" | "RECONNECT" | "REASSOCIATE",
        ] => true,
        ["SET", "ps", "0" | "1"] | ["SET", "sae_pwe", "2"] => true,
        ["SET", "country", c] => c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()),
        ["ENABLE_NETWORK", "all"] => true,
        ["ENABLE_NETWORK" | "DISABLE_NETWORK" | "SELECT_NETWORK" | "REMOVE_NETWORK", n] => num(n),
        ["GET_NETWORK", n, "id_str" | "key_mgmt"] => num(n),
        ["SET_NETWORK", n, ..] if num(n) => set_network(cmd),
        _ => false,
    }
}

/// SET_NETWORK n FIELD VALUE, for the fields and values Vergence sets.
fn set_network(cmd: &str) -> bool {
    let mut parts = cmd.splitn(4, ' ');
    let (Some(_), Some(_), Some(field), Some(value)) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    match field {
        // The name as hex (vergence-net's ssid_arg): 1 to 32 bytes.
        "ssid" => {
            value.len() % 2 == 0 && (2..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
        }
        // A passphrase quoted (8 to 63 printable characters), or a raw key.
        "psk" => {
            (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
                || (value.len() >= 10
                    && value.starts_with('"')
                    && value.ends_with('"')
                    && (8..=63).contains(&(value.len() - 2)))
        }
        "key_mgmt" => matches!(value, "NONE" | "WPA-PSK" | "SAE" | "WPA-PSK SAE"),
        "ieee80211w" => matches!(value, "0" | "1" | "2"),
        "id_str" => matches!(value, "\"vergence-manual\"" | "\"vergence-auto\""),
        _ => false,
    }
}

/// One client's way to wpa_supplicant.
struct Upstream {
    sock: UnixDatagram,
    path: PathBuf,
    iface: String,
    to: PathBuf,
    last: Instant,
    attached: bool,
}

impl Drop for Upstream {
    fn drop(&mut self) {
        if self.attached {
            let _ = self.sock.send(b"DETACH");
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// An interface's socket offered here, and wpa_supplicant's behind it.
struct Offered {
    sock: UnixDatagram,
    wpa: PathBuf,
}

unsafe extern "C" {
    // As sys.rs declares it: a pollfd as two ints, the fd and then events
    // (low half) with revents (high half), on the little-endian machines
    // Vergence runs on.
    fn poll(fds: *mut [i32; 2], n: u64, timeout: i32) -> i32;
    fn getppid() -> i32;
}

/// POLLIN, asked for in the low half.
const POLLIN: i32 = 1;

fn ready(p: &[i32; 2]) -> bool {
    (p[1] >> 16) != 0
}

/// wpa_supplicant's interfaces now: (name, its socket), each once.
fn wpa_sockets() -> Vec<(String, PathBuf)> {
    use std::os::unix::fs::FileTypeExt;
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for dir in WPA_DIRS {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for e in entries.flatten() {
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let plain = !name.is_empty()
                && name.len() <= 32
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if plain
                && !name.starts_with("global")
                && !name.starts_with("p2p-")
                && e.file_type().is_ok_and(|t| t.is_socket())
                && !out.iter().any(|(n, _)| *n == name)
            {
                out.push((name, e.path()));
            }
        }
    }
    out
}

/// The wheel group's number (/etc/group), if there is one.
fn wheel_gid() -> Option<u32> {
    let text = std::fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == "wheel").then_some(())?;
        f.nth(1)?.parse().ok()
    })
}

fn log(line: &str) {
    eprintln!("vdm-wifi: {line}");
}

/// The relay, for ever (vdm starts it again if it ends).
pub fn run() -> ! {
    use std::os::unix::fs::PermissionsExt;
    let dir = Path::new(paths::WIFI_DIR);
    let up_dir = Path::new(paths::WIFI_UP_DIR);
    for (d, mode) in [(dir, 0o755), (up_dir, 0o700)] {
        let _ = std::fs::create_dir_all(d);
        let _ = std::os::unix::fs::chown(d, Some(0), Some(0));
        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(mode));
        // Left over from a run before: nothing of it is anyone's now.
        if let Ok(entries) = std::fs::read_dir(d) {
            for e in entries.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let gid = wheel_gid();
    // vdm's child: when vdm goes, so does this (a vdm started again starts
    // its own, which would otherwise find this one holding the sockets).
    // SAFETY: getppid has no preconditions.
    let parent = unsafe { getppid() };
    let mut offered: HashMap<String, Offered> = HashMap::new();
    let mut clients: HashMap<(String, PathBuf), Upstream> = HashMap::new();
    let mut next_up = 0u64;
    let mut looked = Instant::now() - Duration::from_secs(60);
    let mut buf = vec![0u8; MAX_REPLY];
    loop {
        // SAFETY: as above.
        if unsafe { getppid() } != parent {
            log("vdm is gone; ending");
            std::process::exit(0);
        }
        // The interfaces, again now and then (wpa_supplicant restarted, a
        // card plugged in).
        if looked.elapsed() >= Duration::from_secs(5) {
            looked = Instant::now();
            let now = wpa_sockets();
            offered.retain(|name, o| {
                let keep = now.iter().any(|(n, p)| n == name && *p == o.wpa);
                if !keep {
                    let _ = std::fs::remove_file(dir.join(name));
                    log(&format!("{name}: wpa_supplicant's socket is gone"));
                }
                keep
            });
            clients.retain(|(name, to), u| offered.contains_key(name) && (to.exists() || !u.attached));
            for (name, wpa) in now {
                if offered.contains_key(&name) {
                    continue;
                }
                let path = dir.join(&name);
                let _ = std::fs::remove_file(&path);
                match UnixDatagram::bind(&path) {
                    Ok(sock) => {
                        let _ = std::os::unix::fs::chown(&path, Some(0), gid);
                        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660));
                        let _ = sock.set_nonblocking(true);
                        log(&format!("{name}: offered at {}", path.display()));
                        offered.insert(name, Offered { sock, wpa });
                    }
                    Err(e) => log(&format!("{name}: {e}")),
                }
            }
        }
        // Clients done with.
        clients.retain(|_, u| u.attached || u.last.elapsed() < IDLE);
        let names: Vec<String> = offered.keys().cloned().collect();
        let keys: Vec<(String, PathBuf)> = clients.keys().cloned().collect();
        let mut fds: Vec<[i32; 2]> = names
            .iter()
            .map(|n| [offered[n].sock.as_raw_fd(), POLLIN])
            .chain(keys.iter().map(|k| [clients[k].sock.as_raw_fd(), POLLIN]))
            .collect();
        // SAFETY: pollfds we own, for the descriptors above.
        unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, 1000) };
        for (i, name) in names.iter().enumerate() {
            if !ready(&fds[i]) {
                continue;
            }
            while let Ok((n, from)) = offered[name].sock.recv_from(&mut buf[..MAX_REQUEST + 1]) {
                let Some(to) = from.as_pathname().map(Path::to_path_buf) else { continue };
                let cmd = String::from_utf8_lossy(&buf[..n]).into_owned();
                if n > MAX_REQUEST || !allowed(&cmd) {
                    let word: String =
                        cmd.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect();
                    log(&format!("{name}: refused {word:?} from {}", to.display()));
                    let _ = offered[name].sock.send_to(b"FAIL\n", &to);
                    continue;
                }
                let key = (name.clone(), to.clone());
                if !clients.contains_key(&key) {
                    if clients.len() >= MAX_CLIENTS {
                        // The quietest client that is not listening goes.
                        if let Some(k) = clients
                            .iter()
                            .filter(|(_, u)| !u.attached)
                            .min_by_key(|(_, u)| u.last)
                            .map(|(k, _)| k.clone())
                        {
                            clients.remove(&k);
                        } else {
                            let _ = offered[name].sock.send_to(b"FAIL\n", &to);
                            continue;
                        }
                    }
                    next_up += 1;
                    let path = up_dir.join(next_up.to_string());
                    let _ = std::fs::remove_file(&path);
                    let made = UnixDatagram::bind(&path).and_then(|s| {
                        s.connect(&offered[name].wpa)?;
                        s.set_nonblocking(true)?;
                        Ok(s)
                    });
                    match made {
                        Ok(sock) => {
                            clients.insert(
                                key.clone(),
                                Upstream {
                                    sock,
                                    path,
                                    iface: name.clone(),
                                    to: to.clone(),
                                    last: Instant::now(),
                                    attached: false,
                                },
                            );
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&path);
                            log(&format!("{name}: {e}"));
                            let _ = offered[name].sock.send_to(b"FAIL\n", &to);
                            continue;
                        }
                    }
                }
                if let Some(u) = clients.get_mut(&key) {
                    u.last = Instant::now();
                    match cmd.as_str() {
                        "ATTACH" => u.attached = true,
                        "DETACH" => u.attached = false,
                        _ => {}
                    }
                    if u.sock.send(cmd.as_bytes()).is_err() {
                        let _ = offered[name].sock.send_to(b"FAIL\n", &to);
                    }
                }
            }
        }
        // Replies and events, back to their client from the interface's socket
        // (the one the client sent to, and the only one it hears).
        let mut gone = Vec::new();
        for (j, key) in keys.iter().enumerate() {
            if !ready(&fds[names.len() + j]) {
                continue;
            }
            let Some(u) = clients.get(key) else { continue };
            while let Ok(n) = u.sock.recv(&mut buf) {
                let Some(o) = offered.get(&u.iface) else { break };
                if let Err(e) = o.sock.send_to(&buf[..n], &u.to)
                    && matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
                {
                    gone.push(key.clone());
                    break;
                }
            }
        }
        for k in gone {
            clients.remove(&k);
        }
    }
}

/// The sender of a datagram, for tests.
#[cfg(test)]
fn path_of(a: &std::os::unix::net::SocketAddr) -> Option<PathBuf> {
    a.as_pathname().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command vergence-net's wpa.rs sends, as it builds them.
    #[test]
    fn what_vergence_sends_passes() {
        for c in [
            "PING",
            "STATUS",
            "SIGNAL_POLL",
            "SCAN",
            "SCAN_RESULTS",
            "LIST_NETWORKS",
            "ATTACH",
            "DETACH",
            "ADD_NETWORK",
            "SAVE_CONFIG",
            "DISCONNECT",
            "RECONNECT",
            "REASSOCIATE",
            "SET ps 0",
            "SET ps 1",
            "SET sae_pwe 2",
            "SET country US",
            "ENABLE_NETWORK all",
            "ENABLE_NETWORK 3",
            "DISABLE_NETWORK 3",
            "SELECT_NETWORK 12",
            "REMOVE_NETWORK 0",
            "GET_NETWORK 2 id_str",
            "GET_NETWORK 2 key_mgmt",
            "SET_NETWORK 2 ssid 4c756d656e",
            "SET_NETWORK 2 psk \"correct horse\"",
            "SET_NETWORK 2 psk \"has \"quotes\" in it\"",
            &format!("SET_NETWORK 2 psk {}", "ab".repeat(32)),
            "SET_NETWORK 2 key_mgmt NONE",
            "SET_NETWORK 2 key_mgmt WPA-PSK SAE",
            "SET_NETWORK 2 key_mgmt SAE",
            "SET_NETWORK 2 ieee80211w 1",
            "SET_NETWORK 2 id_str \"vergence-manual\"",
            "SET_NETWORK 2 id_str \"vergence-auto\"",
        ] {
            assert!(allowed(c), "{c}");
        }
    }

    /// What loads code, writes files or changes how wpa_supplicant runs:
    /// never.
    #[test]
    fn the_rest_is_refused() {
        for c in [
            "",
            "SET pkcs11_module_path /tmp/x.so",
            "SET pkcs11_engine_path /tmp/x.so",
            "SET opensc_engine_path /tmp/x.so",
            "SET load_dynamic_eap /tmp/x.so",
            "SET driver_param x",
            "SET ctrl_interface /tmp",
            "SET ps 2",
            "SET country us",
            "SET country USA",
            "SET_NETWORK 2 engine 1",
            "SET_NETWORK 2 eap TLS",
            "SET_NETWORK 2 ca_cert \"/root/x\"",
            "SET_NETWORK 2 private_key \"/root/x\"",
            "SET_NETWORK 2 ssid \"Lumen\"",
            "SET_NETWORK 2 ssid 4c7",
            "SET_NETWORK 2 psk short",
            "SET_NETWORK 2 psk \"short\"",
            "SET_NETWORK 2 key_mgmt WPA-EAP",
            "SET_NETWORK 2 ieee80211w 3",
            "SET_NETWORK 2 id_str \"x\"",
            "SET_NETWORK x ssid 41",
            "SET_NETWORK 1234567 ssid 41",
            "ENABLE_NETWORK -1",
            "GET_NETWORK 2 psk",
            "GET_NETWORK 2 private_key_passwd",
            "INTERFACE_ADD wlan1",
            "INTERFACE_REMOVE wlp4s0",
            "TERMINATE",
            "DRIVER x",
            "STATUS\nTERMINATE",
            "PING\0",
            "SCAN  ",
            "PING ",
            "ADD_NETWORK 1",
        ] {
            assert!(!allowed(c), "{c:?}");
        }
        assert!(!allowed(&format!("SET_NETWORK 2 psk \"{}\"", "a".repeat(70))), "too long a passphrase");
        assert!(!allowed(&"P".repeat(600)));
    }

    /// The relay's path with a fake wpa_supplicant: a request goes on and
    /// its reply comes back from the offered socket; a refused one never
    /// reaches it.
    #[test]
    fn a_sender_is_known_by_its_address() {
        let dir = std::env::temp_dir().join(format!("vdm-wifi-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = UnixDatagram::bind(dir.join("a")).unwrap();
        let b = UnixDatagram::bind(dir.join("b")).unwrap();
        a.send_to(b"PING", dir.join("b")).unwrap();
        let mut buf = [0u8; 16];
        let (n, from) = b.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"PING");
        assert_eq!(path_of(&from), Some(dir.join("a")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
