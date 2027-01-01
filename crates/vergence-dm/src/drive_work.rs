//! What is being done to a drive now, for everyone to read: the computer stays
//! on meanwhile. vdm writes it as the work begins. The session looks before its
//! Restart closes every app, where vdm's own no would come too late, and so does
//! a vdm that was started after the work.
//!
//! The process that works is named with its start, so a line left behind counts
//! for nothing once that has ended. Not with the time of day it started: a live
//! session's clock is set once there is a network, in the middle of it maybe.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[cfg(target_os = "linux")]
pub const FILE: &str = "/run/vdm/drive-work";
#[cfg(not(target_os = "linux"))]
pub const FILE: &str = "/var/run/vdm/drive-work";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Vergence installed on it, from a live session.
    Install,
    /// Erased, or an image written to it.
    Erase,
}

impl Work {
    fn word(self) -> &'static str {
        match self {
            Work::Install => "install",
            Work::Erase => "erase",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Work::Install => "Vergence is being installed",
            Work::Erase => "a drive is being erased or written",
        }
    }
}

/// `work` is what process `pid` does from now on (root).
pub fn begun(pid: u32, work: Work) -> std::io::Result<()> {
    begun_in(Path::new(FILE), pid, work)
}

fn begun_in(file: &Path, pid: u32, work: Work) -> std::io::Result<()> {
    let start = vergence_sysinfo::procs::start_count(pid).ok_or(std::io::ErrorKind::NotFound)?;
    let beside = file.with_extension("new");
    std::fs::write(&beside, format!("{} {pid} {}\n", work.word(), start))?;
    // Set outright, whatever vdm's umask: the session reads it.
    std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(beside, file)
}

pub fn ended() {
    let _ = std::fs::remove_file(FILE);
}

pub fn now() -> Option<Work> {
    now_in(Path::new(FILE))
}

pub fn now_in(file: &Path) -> Option<Work> {
    let text = std::fs::read_to_string(file).ok()?;
    let [word, pid, start] = text.split_whitespace().collect::<Vec<_>>()[..] else { return None };
    let work = [Work::Install, Work::Erase].into_iter().find(|w| w.word() == word)?;
    let (pid, start) = (pid.parse().ok()?, start.parse().ok()?);
    (vergence_sysinfo::procs::start_count(pid) == Some(start)).then_some(work)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_while_the_process_runs() {
        let d = std::env::temp_dir().join(format!("vdm-drive-work-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("drive-work");
        assert_eq!(now_in(&file), None);
        let mut works = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        for w in [Work::Install, Work::Erase] {
            begun_in(&file, works.id(), w).unwrap();
            assert_eq!(now_in(&file), Some(w));
        }
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644);
        // Another process has its number now.
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.trim_end().to_string() + "1\n").unwrap();
        assert_eq!(now_in(&file), None);
        std::fs::write(&file, &text).unwrap();
        works.kill().unwrap();
        works.wait().unwrap();
        assert_eq!(now_in(&file), None, "left behind");
        for bad in ["", "erase", "erase x y", "erase 1 2 3", "other 1 1"] {
            std::fs::write(&file, bad).unwrap();
            assert_eq!(now_in(&file), None, "{bad}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
