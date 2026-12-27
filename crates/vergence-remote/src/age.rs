//! Whether a running session is older than the Vergence installed here now,
//! and its Log Out dialog (the host's side only).
//!
//! An update does not replace a session that is running, and one with no
//! monitors runs on when its viewer goes: the next viewer joins the old
//! version. `vergence-remote` is started for each connection, so it is always
//! the installed one, and looks at the session from outside: one from before
//! any of this was known is noticed too.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use vergence_protocol::bus::{ClientMsg, ServerMsg};

/// The bus version that knows the request for the Log Out dialog.
const DIALOG_SINCE: u32 = 60;

/// The bus of the session whose remote socket is `socket`.
pub fn bus_of(socket: &Path) -> Option<PathBuf> {
    let session = socket.file_name()?.to_str()?.strip_prefix("vergence-remote-")?;
    Some(vergence_protocol::bus_socket_for(socket.parent()?, session))
}

/// The server's program beside this one: they are installed together.
pub fn installed_server() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("vergence-server"))
}

/// Whether the server `pid`, listening on `bus` since it started, runs an
/// older program than `installed`.
///
/// The system says which file a program runs from, and that it was replaced;
/// one put back unchanged is not newer. Where that is not to be seen (a server
/// closed to other programs, a system that does not say) the times tell: the
/// file was put there after the session began.
pub fn outdated(pid: Option<u32>, bus: &Path, installed: &Path) -> bool {
    let Ok(now) = std::fs::metadata(installed) else { return false };
    if let Some(exe) = pid.map(|p| PathBuf::from(format!("/proc/{p}/exe")))
        && let Ok(from) = std::fs::read_link(&exe)
    {
        let gone = from.to_str().and_then(|f| f.strip_suffix(" (deleted)"));
        return gone.is_some_and(|f| Path::new(f) == installed) && !same(&exe, installed);
    }
    std::fs::metadata(bus).is_ok_and(|b| (b.ctime(), b.ctime_nsec()) < (now.ctime(), now.ctime_nsec()))
}

/// Whether two files hold the same; not, if one cannot be read.
fn same(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let len = |f: &std::fs::File| f.metadata().map(|m| m.len()).ok();
    if len(&a) != len(&b) {
        return false;
    }
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            return true;
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// The session's own Log Out dialog opened, for the person to answer.
pub fn ask_log_out(bus: &Path) -> Result<(), String> {
    let mut c = vergence_protocol::Client::connect_to(bus, "vergence-remote").map_err(|e| e.to_string())?;
    if !c.speaks(DIALOG_SINCE) {
        return Err("the session does not know the request".into());
    }
    match c.request(|serial| ClientMsg::LogOutDialog { serial }) {
        Ok(ServerMsg::Done { .. }) => Ok(()),
        Ok(_) => Err("the session answered out of turn".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Waits until the session is wholly gone: a new one started before that would
/// meet the old one's sockets. False if it is still there after a while.
pub fn gone(pid: Option<u32>, socket: &Path) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let there = match pid {
            Some(p) => Path::new(&format!("/proc/{p}")).exists(),
            None => crate::connect(socket).is_ok(),
        };
        if !there {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-age-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_bus_is_the_one_beside_the_remote_socket() {
        assert_eq!(bus_of(Path::new("/run/x/vergence-remote-2")), Some("/run/x/vergence-bus-2".into()));
        assert_eq!(bus_of(Path::new("/run/x/other")), None);
    }

    #[test]
    fn by_the_times_a_program_put_there_later_is_newer() {
        let d = folder("times");
        let (bus, installed) = (d.join("bus"), d.join("server"));
        assert!(!outdated(None, &bus, &installed), "nothing installed");
        std::fs::write(&installed, "1").unwrap();
        assert!(!outdated(None, &bus, &installed), "no session");
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&bus, "").unwrap();
        assert!(!outdated(None, &bus, &installed));
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(d.join("new"), "2").unwrap();
        std::fs::rename(d.join("new"), &installed).unwrap();
        assert!(outdated(None, &bus, &installed));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_program_is_outdated_once_another_takes_its_place() {
        let d = std::fs::canonicalize(folder("exe")).unwrap();
        let (bus, installed) = (d.join("bus"), d.join("server"));
        let sleep = ["/usr/bin/sleep", "/bin/sleep"].iter().find(|p| Path::new(p).exists()).unwrap();
        // (By its own name: some systems' one program looks at what it is called.)
        let installed = installed.with_file_name("sleep");
        std::fs::copy(sleep, &installed).unwrap();
        let mut child = std::process::Command::new(&installed).arg("30").spawn().unwrap();
        let pid = Some(child.id());
        let put = |more: &[u8]| {
            let mut b = std::fs::read(&installed).unwrap();
            b.extend(more);
            std::fs::write(d.join("new"), b).unwrap();
            std::fs::rename(d.join("new"), &installed).unwrap();
        };
        assert!(!outdated(pid, &bus, &installed));
        put(b"");
        assert!(!outdated(pid, &bus, &installed), "the same program put there again");
        put(b"x");
        assert!(outdated(pid, &bus, &installed));
        assert!(!outdated(pid, &bus, Path::new("/proc/self/exe")), "it runs from somewhere else");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(gone(pid, &bus));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
