//! What the pages may use (navigate memory milestone 1): a budget from the
//! machine, what the service's page processes use now, whether the machine
//! is short of memory, and how many pages in back a program lets go so the
//! pages fit. Nobody chooses: a big machine keeps every page, a small one
//! fewer.
//!
//! The budget: about 40% of the machine's memory, and never more than what
//! is free now (counting what the pages hold already) less a reserve for
//! everything else, the larger of 1 GB and a tenth of the machine. How many
//! pages a program lets go of that: vergence_protocol::web::let_go, as each
//! connection is a page, and only the program knows which pages are its own.
//! Short of memory: the kernel says tasks wait on it, or free memory is
//! under half the reserve.

use std::path::Path;

/// A gigabyte.
const GB: u64 = 1 << 30;
/// The least budget: a page or so even where the machine is full.
const FLOOR: u64 = 512 << 20;
/// What a live page is taken to use where its processes cannot be read
/// (the 104-tab load test of Nov 30: about 115 MB a tab).
pub const PER_PAGE: u64 = 115 << 20;

/// The machine's memory now: all of it, and what is free to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    pub total: u64,
    pub available: u64,
}

/// The reserve kept for everything but the pages.
pub fn reserve(total: u64) -> u64 {
    (total / 10).max(GB)
}

/// The pages' budget on `m`, with `used` held by them now.
pub fn budget(m: Machine, used: u64) -> u64 {
    let share = m.total / 5 * 2;
    let room = (m.available + used).saturating_sub(reserve(m.total));
    share.min(room).max(FLOOR)
}

/// How long a page closed lately counts as gone though its process may
/// not have ended yet (they end within a minute or so; till then the memory
/// measured still holds them).
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(90);

/// What the pages use measured as `used`, `settling` pages closed lately
/// counted as gone already (each taken at the mean of the `pages` live and
/// `settling` together), so a program does not let go of more for memory
/// already on its way back.
pub fn used_settled(used: u64, pages: u32, settling: u32) -> u64 {
    let all = pages as u64 + settling as u64;
    if all == 0 {
        return used;
    }
    used.saturating_sub(used / all * settling as u64)
}

/// What one page process may hold, for WebKit's memory pressure settings:
/// a limit of a quarter of the machine (in MB, at least 1 GB), caches
/// dropped gently past a fifth of it and hard past two fifths, and the
/// process ended past the whole of it (a runaway page ends alone; its tab
/// says so).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageLimits {
    pub limit_mb: u32,
    pub conservative: f64,
    pub strict: f64,
    pub kill: f64,
}

pub fn page_limits(total: u64) -> PageLimits {
    let limit_mb = ((total / 4) >> 20).clamp(1024, u32::MAX as u64) as u32;
    PageLimits { limit_mb, conservative: 0.2, strict: 0.4, kill: 1.0 }
}

/// The machine's memory (Linux /proc/meminfo, FreeBSD's sysctls). Load
/// tests play a smaller machine with VERGENCE_WEB_MACHINE_GB: its total, and
/// free what that total leaves past what is used now in truth.
pub fn machine() -> Machine {
    let m = vergence_sysinfo::memory();
    let real = Machine { total: m.total, available: m.available };
    match std::env::var("VERGENCE_WEB_MACHINE_GB").ok().and_then(|v| v.parse::<u64>().ok()) {
        Some(gb) => smaller(real, gb * GB),
        None => real,
    }
}

/// `real` as if it had `total`, the same memory in use.
pub fn smaller(real: Machine, total: u64) -> Machine {
    let used = real.total.saturating_sub(real.available);
    Machine { total, available: total.saturating_sub(used) }
}

/// Whether to log what is measured and let go (VERGENCE_MEMORY_LOG=1: load
/// tests).
pub fn logging() -> bool {
    std::env::var_os("VERGENCE_MEMORY_LOG").is_some_and(|v| v == "1")
}

/// Whether the machine is short of memory now: the kernel's pressure
/// (/proc/pressure/memory: some task waited on memory more than a tenth of
/// the last ten seconds), or free memory under half the reserve.
pub fn short(m: Machine) -> bool {
    let waiting = std::fs::read_to_string("/proc/pressure/memory").ok().and_then(|t| pressure_some(&t));
    waiting.is_some_and(|p| p > 10.0) || m.available < reserve(m.total) / 2
}

/// "some avg10=" of /proc/pressure/memory, in percent.
pub fn pressure_some(text: &str) -> Option<f64> {
    text.lines()
        .find(|l| l.starts_with("some "))?
        .split_whitespace()
        .find_map(|w| w.strip_prefix("avg10="))?
        .parse()
        .ok()
}

/// What the service and every process under it (WebKit's page and network
/// processes) use: their proportional set sizes (Linux smaps_rollup's Pss,
/// shared libraries counted once across them); where that cannot be read,
/// `live` pages at PER_PAGE.
pub fn pages_used(live: u32) -> u64 {
    pss_tree(Path::new("/proc"), std::process::id()).unwrap_or(live as u64 * PER_PAGE)
}

/// The Pss of `root` and its descendants under `proc` (None: no /proc).
pub fn pss_tree(proc: &Path, root: u32) -> Option<u64> {
    let mut parent = Vec::new();
    for e in std::fs::read_dir(proc).ok()?.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if let Some(ppid) = std::fs::read_to_string(e.path().join("stat")).ok().as_deref().and_then(stat_ppid) {
            parent.push((pid, ppid));
        }
    }
    let mut tree = vec![root];
    let mut i = 0;
    while i < tree.len() {
        let p = tree[i];
        tree.extend(parent.iter().filter(|(_, pp)| *pp == p).map(|(c, _)| *c));
        i += 1;
    }
    let mut sum = 0;
    let mut read_any = false;
    for pid in tree {
        if let Some(kb) = std::fs::read_to_string(proc.join(pid.to_string()).join("smaps_rollup"))
            .ok()
            .as_deref()
            .and_then(rollup_pss)
        {
            sum += kb * 1024;
            read_any = true;
        }
    }
    read_any.then_some(sum)
}

/// The parent's pid from /proc/<pid>/stat (after the name in parentheses,
/// which may hold spaces and parentheses itself).
pub fn stat_ppid(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// "Pss:" of smaps_rollup, in kB.
pub fn rollup_pss(text: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix("Pss:"))?.split_whitespace().next()?.parse().ok()
}

/// The size a page's picture is kept at, for its frame's (width, height):
/// half, no wider than 960 (it shows for a moment, enlarged, while the page
/// comes again; smaller costs the program less to keep).
pub fn picture_size(w: u32, h: u32) -> (u32, u32) {
    let pw = (w / 2).clamp(1, 960);
    let ph = ((h as u64 * pw as u64 / w.max(1) as u64) as u32).max(1);
    (pw, ph)
}

/// A picture (RGBA, `w` x `h`) as PNG, opaque; None if it cannot be made.
pub fn png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    if rgba.len() != w as usize * h as usize * 4 {
        return None;
    }
    let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().and_then(|mut wr| wr.write_image_data(&rgb)).ok()?;
    Some(out)
}

/// A budget in MB from VERGENCE_WEB_BUDGET_MB (tests: a small machine on a
/// big one), else None.
pub fn forced_budget() -> Option<u64> {
    std::env::var("VERGENCE_WEB_BUDGET_MB").ok()?.parse::<u64>().ok().map(|mb| mb << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn m(total_gb: u64, available_gb: u64) -> Machine {
        Machine { total: total_gb * GB, available: available_gb * GB }
    }

    #[test]
    fn the_budget_follows_the_machine() {
        // A Pi 5: 8 GB, the desktop and a few apps holding 2.5 of it.
        let pi = budget(Machine { total: 8 * GB, available: 5 * GB + 512 * MB }, 0);
        assert!((3 * GB..=3 * GB + 300 * MB).contains(&pi), "{}", pi / MB);
        // 16 GB, the usual: about 6.4 GB.
        let mid = budget(m(16, 12), 0);
        assert_eq!(mid, 16 * GB / 5 * 2);
        // A large workstation: 123 GB holds 104 tabs (~12 GB) and far more.
        assert!(budget(m(123, 110), 12 * GB) > 40 * GB);
        // A full machine: what the pages hold counts as theirs to keep, and
        // the floor stays.
        assert_eq!(budget(m(8, 1), 0), FLOOR);
        assert_eq!(budget(m(8, 1), 2 * GB), 2 * GB, "1 GB free and 2 held, less the 1 GB reserve");
    }

    #[test]
    fn pages_closed_lately_count_as_gone() {
        assert_eq!(used_settled(3000 * MB, 20, 0), 3000 * MB);
        assert_eq!(used_settled(3000 * MB, 20, 10), 2000 * MB);
        assert_eq!(used_settled(3000 * MB, 0, 0), 3000 * MB);
        assert_eq!(used_settled(3000 * MB, 0, 5), 0, "all of it on its way back");
        // 104 tabs' 4 GB on a 3.3 GB budget, 30 just closed: no more due.
        let used = used_settled(4100 * MB, 74, 30);
        assert_eq!(vergence_protocol::web::let_go(used, 3276 * MB, false, 74, 74), 0);
    }

    #[test]
    fn a_page_process_may_hold_a_quarter_of_the_machine() {
        assert_eq!(page_limits(8 * GB).limit_mb, 2048);
        assert_eq!(page_limits(16 * GB).limit_mb, 4096);
        assert_eq!(page_limits(2 * GB).limit_mb, 1024, "at least a gigabyte");
        let l = page_limits(123 * GB);
        assert!(l.conservative < l.strict && l.strict < l.kill);
    }

    #[test]
    fn a_page_s_picture_is_kept_at_half_size_as_png() {
        assert_eq!(picture_size(2200, 1600), (960, 698));
        assert_eq!(picture_size(1100, 800), (550, 400));
        assert_eq!(picture_size(1, 1), (1, 1));
        let p = png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        assert_eq!(&p[1..4], b"PNG");
        assert_eq!(png(2, 2, &[0; 4]), None, "the wrong length");
    }

    #[test]
    fn a_smaller_machine_is_played_with_what_is_used_in_truth() {
        let s = smaller(m(31, 25), 8 * GB);
        assert_eq!(s, Machine { total: 8 * GB, available: 2 * GB });
        assert_eq!(smaller(m(31, 2), 8 * GB).available, 0);
    }

    #[test]
    fn the_kernel_s_words_read() {
        let t = "some avg10=12.50 avg60=3.00 avg300=1.00 total=123\nfull avg10=1.00 avg60=0.00 avg300=0.00 total=9\n";
        assert_eq!(pressure_some(t), Some(12.5));
        assert_eq!(pressure_some("nonsense"), None);
        assert_eq!(stat_ppid("4242 (WPE Web (Process)) S 4100 4242 ..."), Some(4100));
        assert_eq!(rollup_pss("Rss:  2000 kB\nPss:   1234 kB\nShared_Clean: 1 kB\n"), Some(1234));
    }

    #[test]
    fn a_process_tree_adds_up() {
        let dir = std::env::temp_dir().join(format!("vergence-web-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proc = |pid: u32, ppid: u32, pss: u64| {
            let d = dir.join(pid.to_string());
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("stat"), format!("{pid} (x y) S {ppid} 1 1")).unwrap();
            std::fs::write(d.join("smaps_rollup"), format!("Rss: 9 kB\nPss: {pss} kB\n")).unwrap();
        };
        proc(10, 1, 100);
        proc(11, 10, 200);
        proc(12, 11, 300);
        proc(13, 1, 4000);
        assert_eq!(pss_tree(&dir, 10), Some(600 * 1024));
        assert_eq!(pss_tree(&dir.join("none"), 10), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
