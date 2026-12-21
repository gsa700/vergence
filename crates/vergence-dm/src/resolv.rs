//! A VPN's name servers, put first among the machine's while its tunnel is up (vpn.rs).
//!
//! A tunnel into a home or an office is of little use by address alone: the names there
//! (`printer.home.arpa`) are known only to that network's own name server, which the tunnel's
//! settings file names (`DNS = 10.44.0.1`). While the tunnel is up that server is asked first,
//! for every name, as `wg-quick` and the phones' WireGuard apps do; the network's own servers
//! stay after it, so names are still found if the far server does not answer. (Asking the far
//! server only for the far network's names needs a resolver of our own on this machine: not
//! built.)
//!
//! Where: `/etc/resolv.conf`, the list every program's lookups read, on a system that keeps it
//! as a plain file (Void with dhcpcd; a text console's `dhcpcd`, `udhcpc`). Two files are
//! written, each change a marked block that is ours to take out again and nothing else's:
//!
//! - `/etc/resolv.conf` itself, so the change is at once;
//! - `/etc/resolv.conf.head`, which dhcpcd copies in at the top whenever it writes the file
//!   afresh (a new network, a lease renewed), so the block is not lost when the laptop moves
//!   to another network with the tunnel on.
//!
//! A system whose `/etc/resolv.conf` is not a plain file (a link into systemd-resolved's or
//! NetworkManager's own) is left alone and [`set`] says so: there the servers belong to that
//! resolver, to be told its own way (not built).
//!
//! The head file outlives a restart and the tunnels do not, so vdm takes out at its start
//! every block whose tunnel is not up ([`sweep`]).
//!
//! Start reading: [`block`], [`with`] and [`without`] (the text), then [`set`].

use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// The most servers of one tunnel's that are written: the C library asks three in all.
pub const SERVERS_MOST: usize = 2;

/// The two files, where they are on this system (or in a test).
#[derive(Debug, Clone)]
pub struct Files {
    pub conf: PathBuf,
    pub head: PathBuf,
}

impl Files {
    pub fn system() -> Files {
        Files { conf: "/etc/resolv.conf".into(), head: "/etc/resolv.conf.head".into() }
    }
}

fn begin(name: &str) -> String {
    format!("# Vergence VPN {name}: its name servers, asked first while it is on (vdm)")
}

fn end(name: &str) -> String {
    format!("# Vergence VPN {name}: end")
}

/// The lines for one tunnel: its marks around a `nameserver` line for each server.
pub fn block(name: &str, servers: &[IpAddr]) -> String {
    let mut out = begin(name);
    out.push('\n');
    for s in servers.iter().take(SERVERS_MOST) {
        out.push_str(&format!("nameserver {s}\n"));
    }
    out.push_str(&end(name));
    out.push('\n');
    out
}

/// Whether a line opens (true) or closes (false) a block of ours, and whose.
fn mark(line: &str) -> Option<(bool, &str)> {
    let rest = line.trim_end().strip_prefix("# Vergence VPN ")?;
    let (name, what) = rest.split_once(": ")?;
    if !crate::vpn::name_ok(name) {
        return None;
    }
    match what {
        "end" => Some((false, name)),
        w if w.starts_with("its name servers") => Some((true, name)),
        _ => None,
    }
}

/// `text` without the blocks `gone` names (by tunnel); every other line as it was. A block
/// never closed ends at the next mark or the end of the text, so a file cut short by hand
/// loses no line that is not ours beyond the `nameserver` lines under our own mark.
pub fn without(text: &str, gone: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.lines() {
        match mark(line) {
            Some((true, name)) => {
                skipping = gone(name);
                if skipping {
                    continue;
                }
            }
            Some((false, name)) => {
                let was = skipping;
                skipping = false;
                if was || gone(name) {
                    continue;
                }
            }
            // Inside a block of ours only name servers are ours; anything else ends it.
            None if skipping && !line.trim_start().starts_with("nameserver ") => skipping = false,
            None if skipping => continue,
            None => {}
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// `text` with this tunnel's block at the top (above any other tunnel's, and above the
/// network's own servers: the first listed is the first asked), in place of one it had.
pub fn with(text: &str, name: &str, servers: &[IpAddr]) -> String {
    format!("{}{}", block(name, servers), without(text, |n| n == name))
}

/// The tunnels whose blocks are in `text`.
pub fn tunnels(text: &str) -> Vec<String> {
    let mut names: Vec<String> =
        text.lines().filter_map(mark).filter(|(open, _)| *open).map(|(_, n)| n.to_string()).collect();
    names.dedup();
    names
}

/// Writes `text` in place of the file at `path`, whole or not at all, readable by everyone
/// (as the file every program's lookups read must be).
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().unwrap_or(Path::new("/"));
    let part = dir.join(format!(".{}.vergence", path.file_name().and_then(|n| n.to_str()).unwrap_or("resolv")));
    let _ = std::fs::remove_file(&part);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&part)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// Whether the machine's list is a plain file, ours to add a block to.
fn plain(f: &Files) -> bool {
    std::fs::symlink_metadata(&f.conf).is_ok_and(|m| m.file_type().is_file())
}

/// Puts a tunnel's servers first (root). Ok(false): it names none, so nothing was changed.
/// Err: why they were not set; the tunnel is none the worse, names on its far side are
/// simply not found.
pub fn set(f: &Files, name: &str, servers: &[IpAddr]) -> Result<bool, String> {
    if !crate::vpn::name_ok(name) {
        return Err("not a name for a VPN".into());
    }
    if servers.is_empty() {
        return clear(f, name).map(|_| false);
    }
    if !plain(f) {
        return Err(format!(
            "{} is not a plain file here: this system's own resolver keeps the name servers, and it was not told of the tunnel's",
            f.conf.display()
        ));
    }
    // The head first: if only one of the two is written, it is the one that lasts.
    let head = std::fs::read_to_string(&f.head).unwrap_or_default();
    replace(&f.head, &with(&head, name, servers)).map_err(|e| format!("{}: {e}", f.head.display()))?;
    let conf = std::fs::read_to_string(&f.conf).map_err(|e| format!("{}: {e}", f.conf.display()))?;
    replace(&f.conf, &with(&conf, name, servers)).map_err(|e| format!("{}: {e}", f.conf.display()))?;
    Ok(true)
}

/// Takes the blocks `gone` names out of both files; a head file left with nothing in it is
/// removed. Whether anything was taken out.
fn take_out(f: &Files, gone: impl Fn(&str) -> bool + Copy) -> Result<bool, String> {
    let mut changed = false;
    if let Ok(head) = std::fs::read_to_string(&f.head) {
        let left = without(&head, gone);
        if left != head {
            changed = true;
            if left.trim().is_empty() {
                std::fs::remove_file(&f.head).map_err(|e| format!("{}: {e}", f.head.display()))?;
            } else {
                replace(&f.head, &left).map_err(|e| format!("{}: {e}", f.head.display()))?;
            }
        }
    }
    if plain(f)
        && let Ok(conf) = std::fs::read_to_string(&f.conf)
    {
        let left = without(&conf, gone);
        if left != conf {
            changed = true;
            replace(&f.conf, &left).map_err(|e| format!("{}: {e}", f.conf.display()))?;
        }
    }
    Ok(changed)
}

/// Takes a tunnel's servers out again (root). Ok(false): there were none of its.
pub fn clear(f: &Files, name: &str) -> Result<bool, String> {
    take_out(f, |n| n == name)
}

/// Takes out every block whose tunnel `up` does not say is up (root): what a restart, or a
/// tunnel gone some other way, left behind. The tunnels taken out.
pub fn sweep(f: &Files, up: impl Fn(&str) -> bool + Copy) -> Vec<String> {
    let mut stale: Vec<String> = [&f.head, &f.conf]
        .into_iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .flat_map(|t| tunnels(&t))
        .filter(|n| !up(n))
        .collect();
    stale.sort();
    stale.dedup();
    if stale.is_empty() || take_out(f, |n| !up(n)).is_err() {
        return Vec::new();
    }
    stale
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const DHCP: &str = "# Generated by dhcpcd from wlp4s0.dhcp\n# /etc/resolv.conf.head can replace this line\ndomain example.net\nnameserver 192.168.43.1\n# /etc/resolv.conf.tail can replace this line\n";

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn files() -> Files {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vergence-resolv-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("resolv.conf"), DHCP).unwrap();
        Files { conf: dir.join("resolv.conf"), head: dir.join("resolv.conf.head") }
    }

    fn servers(text: &str) -> Vec<&str> {
        text.lines().filter_map(|l| l.strip_prefix("nameserver ")).collect()
    }

    #[test]
    fn a_tunnels_servers_first_and_out_again() {
        let on = with(DHCP, "Lab-WG", &[ip("10.44.0.1")]);
        assert_eq!(servers(&on), vec!["10.44.0.1", "192.168.43.1"]);
        assert!(on.starts_with("# Vergence VPN Lab-WG: its name servers"));
        assert_eq!(tunnels(&on), vec!["Lab-WG".to_string()]);
        // Again: once, not twice. Another tunnel: above it, and each out by itself.
        assert_eq!(with(&on, "Lab-WG", &[ip("10.44.0.1")]), on);
        let two = with(&on, "Work", &[ip("fd00::53"), ip("172.16.0.2"), ip("172.16.0.3")]);
        assert_eq!(
            servers(&two),
            vec!["fd00::53", "172.16.0.2", "10.44.0.1", "192.168.43.1"],
            "two of a tunnel's at most"
        );
        assert_eq!(without(&two, |n| n == "Work"), on);
        assert_eq!(without(&two, |n| n == "Lab-WG"), with(DHCP, "Work", &[ip("fd00::53"), ip("172.16.0.2")]));
        assert_eq!(without(&two, |_| true), DHCP);
        assert_eq!(without(DHCP, |_| true), DHCP, "a file with nothing of ours is as it was");
    }

    #[test]
    fn only_our_own_lines_are_ever_taken_out() {
        // A block never closed (the file cut by hand): our servers go, the rest stays.
        let cut = "# Vergence VPN Lab-WG: its name servers, asked first while it is on (vdm)\nnameserver 10.44.0.1\ndomain example.net\nnameserver 192.168.43.1\n";
        assert_eq!(without(cut, |_| true), "domain example.net\nnameserver 192.168.43.1\n");
        // A closing mark with no opening; a comment that only looks like ours; a name that is not one.
        let odd = "# Vergence VPN Lab-WG: end\n# Vergence VPN notes: mine\n# Vergence VPN ../x: its name servers\nnameserver 9.9.9.9\n";
        assert_eq!(
            without(odd, |_| true),
            "# Vergence VPN notes: mine\n# Vergence VPN ../x: its name servers\nnameserver 9.9.9.9\n"
        );
        // Another tunnel's block is not this one's to take.
        let on = with(DHCP, "Work", &[ip("172.16.0.2")]);
        assert_eq!(without(&on, |n| n == "Lab-WG"), on);
    }

    #[test]
    fn both_files_written_and_put_back() {
        let f = files();
        assert_eq!(set(&f, "Lab-WG", &[ip("10.44.0.1")]), Ok(true));
        let conf = std::fs::read_to_string(&f.conf).unwrap();
        assert_eq!(servers(&conf), vec!["10.44.0.1", "192.168.43.1"]);
        assert_eq!(std::fs::read_to_string(&f.head).unwrap(), block("Lab-WG", &[ip("10.44.0.1")]));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&f.conf).unwrap().permissions().mode() & 0o777, 0o644);
        // dhcpcd writes the file afresh on another network, the head at its top: still first.
        let head = std::fs::read_to_string(&f.head).unwrap();
        std::fs::write(&f.conf, format!("# Generated by dhcpcd from wlp4s0.dhcp\n{head}nameserver 172.20.10.1\n"))
            .unwrap();
        assert_eq!(servers(&std::fs::read_to_string(&f.conf).unwrap()), vec!["10.44.0.1", "172.20.10.1"]);
        // Off: both as if it had never been, the head file gone.
        assert_eq!(clear(&f, "Lab-WG"), Ok(true));
        assert_eq!(
            std::fs::read_to_string(&f.conf).unwrap(),
            "# Generated by dhcpcd from wlp4s0.dhcp\nnameserver 172.20.10.1\n"
        );
        assert!(!f.head.exists());
        assert_eq!(clear(&f, "Lab-WG"), Ok(false));
        // A tunnel that names no server changes nothing.
        assert_eq!(set(&f, "Lab-WG", &[]), Ok(false));
        assert!(!f.head.exists());
    }

    #[test]
    fn a_head_file_someone_keeps_is_kept() {
        let f = files();
        std::fs::write(&f.head, "# mine\noptions timeout:2\n").unwrap();
        set(&f, "Lab-WG", &[ip("10.44.0.1")]).unwrap();
        assert!(std::fs::read_to_string(&f.head).unwrap().ends_with("# mine\noptions timeout:2\n"));
        clear(&f, "Lab-WG").unwrap();
        assert_eq!(std::fs::read_to_string(&f.head).unwrap(), "# mine\noptions timeout:2\n");
    }

    #[test]
    fn a_resolver_of_the_systems_own_is_left_alone() {
        let f = files();
        let real = f.conf.with_file_name("stub-resolv.conf");
        std::fs::rename(&f.conf, &real).unwrap();
        std::os::unix::fs::symlink(&real, &f.conf).unwrap();
        let why = set(&f, "Lab-WG", &[ip("10.44.0.1")]).unwrap_err();
        assert!(why.contains("not a plain file"), "{why}");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), DHCP);
        assert!(!f.head.exists());
        assert_eq!(clear(&f, "Lab-WG"), Ok(false));
    }

    #[test]
    fn what_a_restart_left_behind_is_swept() {
        let f = files();
        set(&f, "Lab-WG", &[ip("10.44.0.1")]).unwrap();
        set(&f, "Work", &[ip("172.16.0.2")]).unwrap();
        // Work's tunnel is up still; Lab-WG's is not.
        assert_eq!(sweep(&f, |n| n == "Work"), vec!["Lab-WG".to_string()]);
        assert_eq!(servers(&std::fs::read_to_string(&f.conf).unwrap()), vec!["172.16.0.2", "192.168.43.1"]);
        assert_eq!(tunnels(&std::fs::read_to_string(&f.head).unwrap()), vec!["Work".to_string()]);
        assert!(sweep(&f, |n| n == "Work").is_empty());
        assert_eq!(sweep(&f, |_| false), vec!["Work".to_string()]);
        assert_eq!(std::fs::read_to_string(&f.conf).unwrap(), DHCP);
        assert!(!f.head.exists());
    }
}
