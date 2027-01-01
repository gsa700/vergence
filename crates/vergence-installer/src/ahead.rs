//! The stick, read while the person answers. The install begins by reading the
//! whole image, to see that it is as it was made, and unpacks it after that:
//! what was read before is still in memory then, and need not be waited for.
//!
//! Nothing depends on it. It decides nothing, the check is the engine's as
//! before, and where memory is wanted for something else the system drops what
//! was read, and it is read again.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use vergence_install::source::{IMAGE, STICK};

/// What stays for the session beside it. With less, the programs that run from
/// the same stick would be dropped from memory to make room.
const SPARE: u64 = 1 << 30;

/// Under way for as long as this is there.
pub struct Ahead(Child);

impl Ahead {
    pub fn begin() -> Option<Ahead> {
        let memory = std::fs::read_to_string("/proc/meminfo").ok()?;
        Ahead::read(&Path::new(STICK).join(IMAGE), &memory)
    }

    /// A program of its own, which alone can be last in line for the stick:
    /// the session reads from it too.
    fn read(image: &Path, memory: &str) -> Option<Ahead> {
        if !fits(std::fs::metadata(image).ok()?.len(), memory) {
            return None;
        }
        let mut cat = Command::new("ionice");
        cat.args(["-c", "3", "nice", "-n", "19", "cat", "--"]).arg(image);
        cat.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok().map(Ahead)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `memory`: /proc/meminfo.
fn fits(image: u64, memory: &str) -> bool {
    let free = memory.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.parse().ok());
    free.is_some_and(|kb: u64| kb * 1024 >= image + SPARE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMORY: &str = "MemTotal:        4014084 kB\nMemFree:          181224 kB\nMemAvailable:    3072000 kB\n";

    #[test]
    fn only_where_there_is_room() {
        assert!(fits(1_574_395_904, MEMORY));
        assert!(!fits(3_000_000_000, MEMORY));
        assert!(!fits(1, "MemTotal: 4014084 kB\n"), "not known");
    }

    #[test]
    fn it_reads_and_can_be_stopped() {
        let file = std::env::temp_dir().join(format!("vergence-installer-ahead-{}", std::process::id()));
        std::fs::write(&file, vec![7; 1 << 20]).unwrap();
        let mut whole = Ahead::read(&file, MEMORY).expect("ionice is there");
        assert!(whole.0.wait().unwrap().success());
        drop(whole);
        // One that would go on forever ends with this.
        let endless = Ahead::read(Path::new("/dev/zero"), MEMORY).unwrap();
        let number = endless.0.id();
        drop(endless);
        assert!(!Path::new(&format!("/proc/{number}")).exists());
        std::fs::remove_file(&file).unwrap();
        assert!(Ahead::read(&file, MEMORY).is_none());
    }
}
