//! GPU use per process on Linux, from the kernel's DRM client statistics:
//! every open GPU device file a process holds lists, in its
//! /proc/<pid>/fdinfo/<fd>, the time each of the GPU's engines spent on
//! that client's work and the memory it holds (the kernel's
//! drm-usage-stats). i915, amdgpu, xe, msm, panfrost and v3d report it;
//! nouveau does not, and FreeBSD has no such counters, so there the list
//! shows none.
//!
//! One client may be open through several file descriptors (a dup, a
//! render node opened twice): clients count once, by device and client id.
//! Engines report either nanoseconds (i915, amdgpu) or cycles against the
//! GPU's total cycles (xe); cycles become time as their share of the
//! interval.

use std::collections::HashMap;

/// One engine's counter, as the kernel gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Counter {
    /// Busy time, nanoseconds since the client opened.
    Ns(u64),
    /// Busy cycles and the GPU's total cycles in the same span (xe).
    Cycles { busy: u64, total: u64 },
}

/// One DRM client as one fdinfo file describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Client {
    pub driver: String,
    pub id: u64,
    /// The device's PCI address ("0000:00:02.0"), or empty.
    pub pdev: String,
    /// Engine name, counter, how many of that engine the GPU has.
    pub engines: Vec<(String, Counter, u32)>,
    /// GPU memory the client holds, resident, bytes (every region added).
    pub resident: u64,
}

/// A size as fdinfo writes it: "121596 KiB", "32 MiB", "0".
fn size(v: &str) -> Option<u64> {
    let mut w = v.split_whitespace();
    let n: u64 = w.next()?.parse().ok()?;
    Some(match w.next() {
        Some("KiB") => n << 10,
        Some("MiB") => n << 20,
        Some("GiB") => n << 30,
        _ => n,
    })
}

/// One fdinfo file's DRM client; None for a file that is not a GPU's.
pub fn parse_fdinfo(text: &str) -> Option<Client> {
    let mut c = Client::default();
    let mut capacity: HashMap<String, u32> = HashMap::new();
    let mut ns: Vec<(String, u64)> = Vec::new();
    let mut cycles: HashMap<String, u64> = HashMap::new();
    let mut totals: HashMap<String, u64> = HashMap::new();
    let mut resident = 0u64;
    let mut legacy_memory = 0u64;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        if k == "drm-driver" {
            c.driver = v.to_string();
        } else if k == "drm-client-id" {
            c.id = v.parse().ok()?;
        } else if k == "drm-pdev" {
            c.pdev = v.to_string();
        } else if let Some(e) = k.strip_prefix("drm-engine-capacity-") {
            capacity.insert(e.to_string(), v.parse().unwrap_or(1));
        } else if let Some(e) = k.strip_prefix("drm-engine-") {
            if let Some(n) = v.strip_suffix(" ns").and_then(|n| n.trim().parse().ok()) {
                ns.push((e.to_string(), n));
            }
        } else if let Some(e) = k.strip_prefix("drm-total-cycles-") {
            totals.insert(e.to_string(), v.parse().unwrap_or(0));
        } else if let Some(e) = k.strip_prefix("drm-cycles-") {
            cycles.insert(e.to_string(), v.parse().unwrap_or(0));
        } else if k.starts_with("drm-resident-") {
            resident += size(v).unwrap_or(0);
        } else if k.starts_with("drm-memory-") {
            // amdgpu before drm-resident-*: the same memory by region.
            legacy_memory += size(v).unwrap_or(0);
        }
    }
    if c.driver.is_empty() {
        return None;
    }
    c.resident = if resident > 0 { resident } else { legacy_memory };
    let cap = |e: &str| capacity.get(e).copied().unwrap_or(1).max(1);
    for (e, n) in ns {
        let k = cap(&e);
        c.engines.push((e, Counter::Ns(n), k));
    }
    let mut names: Vec<&String> = cycles.keys().collect();
    names.sort();
    for e in names {
        let busy = cycles[e];
        let total = totals.get(e).copied().unwrap_or(0);
        c.engines.push((e.clone(), Counter::Cycles { busy, total }, cap(e)));
    }
    Some(c)
}

/// An engine's name in words: i915's and xe's, amdgpu's.
pub fn engine_word(name: &str) -> String {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    let w = match base {
        "render" | "rcs" | "gfx" => "3D",
        "copy" | "bcs" | "sdma" => "Copy",
        "video" | "vcs" | "dec" => "Video decode",
        "enc" => "Video encode",
        "video-enhance" | "vecs" | "vpe" => "Video processing",
        "compute" | "ccs" => "Compute",
        "jpeg" => "JPEG",
        _ => return name.to_string(),
    };
    w.to_string()
}

/// One engine's use for the list and a details pane.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineUse {
    /// The kernel's name ("render", "gfx", "vcs").
    pub name: String,
    /// In words ("3D", "Video decode").
    pub word: String,
    /// Busy time, milliseconds, since the reader first saw the client
    /// (with nanosecond counters: since the client opened).
    pub ms: u64,
    /// Busy share of the last interval, percent of all of that engine
    /// (two video engines both busy: 100).
    pub percent: f32,
}

/// A process's GPU use.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuUse {
    /// Busy time across its engines in the last interval, percent of the
    /// interval, as htop adds them (3D at 30% and video at 10%: 40).
    pub percent: f32,
    /// Busy time across its engines since it was first seen (its clients
    /// counted from when they opened), milliseconds.
    pub ms: u64,
    /// GPU memory its clients hold, bytes.
    pub memory: u64,
    /// The driver ("i915", "amdgpu", "xe").
    pub driver: String,
    pub engines: Vec<EngineUse>,
}

/// What a meter keeps of one process between readings.
#[derive(Debug, Clone, Default)]
pub struct Meter {
    last: HashMap<(String, u64, String), Counter>,
    /// Engine name: busy nanoseconds added up.
    total_ns: HashMap<String, f64>,
}

impl Meter {
    /// The process's clients now, `secs` after the last reading (None on
    /// the first): its use, or None when it holds no GPU client.
    pub fn update(&mut self, clients: &[Client], secs: Option<f64>) -> Option<GpuUse> {
        // One per device and client id, whatever file descriptors share it.
        let mut seen: Vec<&Client> = Vec::new();
        for c in clients {
            if !seen.iter().any(|s| s.id == c.id && s.pdev == c.pdev && s.driver == c.driver) {
                seen.push(c);
            }
        }
        if seen.is_empty() {
            self.last.clear();
            return None;
        }
        let mut now_ns: HashMap<String, f64> = HashMap::new();
        let mut caps: HashMap<String, u32> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut next = HashMap::new();
        for c in &seen {
            for (e, counter, cap) in &c.engines {
                let key = (c.pdev.clone(), c.id, e.clone());
                let before = self.last.get(&key);
                let added = match (counter, before) {
                    (Counter::Ns(n), Some(Counter::Ns(b))) => n.saturating_sub(*b) as f64,
                    // A client first seen: its time so far counts toward
                    // the total, not toward this interval's share.
                    (Counter::Ns(n), _) => {
                        *self.total_ns.entry(e.clone()).or_default() += *n as f64;
                        0.0
                    }
                    (Counter::Cycles { busy, total }, Some(Counter::Cycles { busy: b0, total: t0 })) => {
                        let dt = total.saturating_sub(*t0);
                        match (dt, secs) {
                            (0, _) | (_, None) => 0.0,
                            (dt, Some(s)) => busy.saturating_sub(*b0) as f64 / dt as f64 * s * 1e9,
                        }
                    }
                    (Counter::Cycles { .. }, _) => 0.0,
                };
                *now_ns.entry(e.clone()).or_default() += added;
                *self.total_ns.entry(e.clone()).or_default() += added;
                let c0 = caps.entry(e.clone()).or_insert(*cap);
                *c0 = (*c0).max(*cap);
                if !order.contains(e) {
                    order.push(e.clone());
                }
                next.insert(key, *counter);
            }
        }
        self.last = next;
        let pct = |ns: f64, cap: u32| secs.map_or(0.0, |s| (ns / (s * 1e9) * 100.0 / cap as f64) as f32);
        let engines: Vec<EngineUse> = order
            .iter()
            .map(|e| EngineUse {
                name: e.clone(),
                word: engine_word(e),
                ms: (self.total_ns.get(e).copied().unwrap_or(0.0) / 1e6) as u64,
                percent: pct(now_ns.get(e).copied().unwrap_or(0.0), caps.get(e).copied().unwrap_or(1)),
            })
            .collect();
        Some(GpuUse {
            percent: pct(now_ns.values().sum(), 1),
            ms: (self.total_ns.values().sum::<f64>() / 1e6) as u64,
            memory: seen.iter().map(|c| c.resident).sum(),
            driver: seen[0].driver.clone(),
            engines,
        })
    }
}

/// The GPU clients a process holds, by the given file descriptor numbers
/// (Linux; `pid` "self" works for the reader's own, which is how a process
/// others may not look into, such as the display server, reads its own).
#[cfg(target_os = "linux")]
pub fn clients(pid: &str, fds: &[u32]) -> Vec<Client> {
    fds.iter()
        .filter_map(|fd| std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{fd}")).ok())
        .filter_map(|t| parse_fdinfo(&t))
        .collect()
}

/// Which of a process's file descriptors are GPU device files
/// (/dev/dri/*); None when its descriptors cannot be read (another user's,
/// or a process that keeps others out).
#[cfg(target_os = "linux")]
pub fn gpu_fds(pid: &str) -> Option<Vec<u32>> {
    let dir = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(
        dir.flatten()
            .filter(|e| std::fs::read_link(e.path()).is_ok_and(|p| p.starts_with("/dev/dri/")))
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect(),
    )
}

/// This process's own GPU clients (for the display server, which others
/// may not look into, to report its own use).
#[cfg(target_os = "linux")]
pub fn own_clients() -> Vec<Client> {
    gpu_fds("self").map(|fds| clients("self", &fds)).unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
pub fn own_clients() -> Vec<Client> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    // i915 on Linux 6.18 (a web content process).
    const I915: &str = "pos:\t0\nflags:\t02100002\nmnt_id:\t24\nino:\t331\ndrm-driver:\ti915\ndrm-client-id:\t8835\ndrm-pdev:\t0000:00:02.0\ndrm-total-system0:\t121596 KiB\ndrm-shared-system0:\t32 MiB\ndrm-active-system0:\t0\ndrm-resident-system0:\t121596 KiB\ndrm-purgeable-system0:\t436 KiB\ndrm-total-stolen-system0:\t0\ndrm-resident-stolen-system0:\t0\ndrm-engine-render:\t147689828 ns\ndrm-engine-copy:\t0 ns\ndrm-engine-video:\t0 ns\ndrm-engine-capacity-video:\t2\ndrm-engine-video-enhance:\t0 ns\n";

    // xe's cycles, per the kernel's drm-usage-stats.
    const XE: &str = "drm-driver:\txe\ndrm-client-id:\t4\ndrm-pdev:\t0000:03:00.0\ndrm-resident-vram0:\t2 MiB\ndrm-cycles-rcs:\t1000\ndrm-total-cycles-rcs:\t10000\ndrm-cycles-vcs:\t0\ndrm-total-cycles-vcs:\t10000\ndrm-engine-capacity-vcs:\t2\n";

    #[test]
    fn i915_client() {
        let c = parse_fdinfo(I915).unwrap();
        assert_eq!(c.driver, "i915");
        assert_eq!(c.id, 8835);
        assert_eq!(c.pdev, "0000:00:02.0");
        assert_eq!(c.resident, 121596 << 10);
        assert_eq!(c.engines.len(), 4);
        assert_eq!(c.engines[0], ("render".into(), Counter::Ns(147689828), 1));
        assert_eq!(c.engines[2].2, 2, "two video engines");
        // A file that is not a GPU's.
        assert!(parse_fdinfo("pos:\t0\nflags:\t02\nmnt_id:\t24\nino:\t331\n").is_none());
    }

    #[test]
    fn xe_and_amdgpu_clients() {
        let c = parse_fdinfo(XE).unwrap();
        assert_eq!(c.resident, 2 << 20);
        assert_eq!(c.engines[0], ("rcs".into(), Counter::Cycles { busy: 1000, total: 10000 }, 1));
        assert_eq!(c.engines[1].2, 2);
        let amd = "drm-driver:\tamdgpu\ndrm-client-id:\t12\ndrm-pdev:\t0000:0c:00.0\ndrm-memory-vram:\t1024 KiB\ndrm-memory-gtt:\t1024 KiB\ndrm-engine-gfx:\t5000000 ns\ndrm-engine-dec:\t0 ns\n";
        let c = parse_fdinfo(amd).unwrap();
        assert_eq!(c.resident, 2048 << 10, "older amdgpu's drm-memory-*");
        assert_eq!(engine_word("gfx"), "3D");
        assert_eq!(engine_word("enc_1"), "Video encode");
        assert_eq!(engine_word("video-enhance"), "Video processing");
        assert_eq!(engine_word("mystery"), "mystery");
    }

    fn client(id: u64, render_ns: u64, video_ns: u64) -> Client {
        Client {
            driver: "i915".into(),
            id,
            pdev: "0000:00:02.0".into(),
            engines: vec![("render".into(), Counter::Ns(render_ns), 1), ("video".into(), Counter::Ns(video_ns), 2)],
            resident: 1 << 20,
        }
    }

    #[test]
    fn meter_rates_and_dedup() {
        let mut m = Meter::default();
        // First look: two file descriptors of one client, its history.
        let u = m.update(&[client(1, 2_000_000_000, 0), client(1, 2_000_000_000, 0)], None).unwrap();
        assert_eq!(u.ms, 2000);
        assert_eq!(u.percent, 0.0);
        assert_eq!(u.memory, 1 << 20, "one client, counted once");
        // A second later: render busy half the second, video one engine
        // of two for the whole second.
        let u = m.update(&[client(1, 2_500_000_000, 1_000_000_000)], Some(1.0)).unwrap();
        assert!((u.percent - 150.0).abs() < 0.01, "{}", u.percent);
        assert_eq!(u.ms, 3500);
        let render = &u.engines[0];
        assert_eq!((render.word.as_str(), render.ms), ("3D", 2500));
        assert!((render.percent - 50.0).abs() < 0.01);
        assert!((u.engines[1].percent - 50.0).abs() < 0.01, "one of two video engines");
        // The client closes: no use, and the total starts over if it returns.
        assert!(m.update(&[], Some(1.0)).is_none());
    }

    #[test]
    fn meter_cycles() {
        let mut m = Meter::default();
        let xe = |busy, total| Client {
            driver: "xe".into(),
            id: 4,
            pdev: "x".into(),
            engines: vec![("rcs".into(), Counter::Cycles { busy, total }, 1)],
            resident: 0,
        };
        m.update(&[xe(0, 0)], None);
        // A quarter of the GPU's cycles over two seconds: 25%, 500 ms.
        let u = m.update(&[xe(2500, 10000)], Some(2.0)).unwrap();
        assert!((u.percent - 25.0).abs() < 0.01, "{}", u.percent);
        assert_eq!(u.ms, 500);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn own_render_node() {
        // Open a render node, if this machine has one with statistics, and
        // read it back as this process's own client.
        let Ok(dir) = std::fs::read_dir("/dev/dri") else { return };
        let nodes: Vec<_> = dir
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
            .filter_map(|e| std::fs::OpenOptions::new().read(true).write(true).open(e.path()).ok())
            .collect();
        let own = own_clients();
        if nodes.is_empty() {
            return;
        }
        // nouveau keeps no statistics; i915/amdgpu/xe do. i915 and xe list
        // every engine from the start; amdgpu lists only those a client has
        // used, so a node just opened and given no work shows none there.
        for c in &own {
            assert!(!c.driver.is_empty());
            if c.driver != "amdgpu" {
                assert!(!c.engines.is_empty(), "{} lists engines", c.driver);
            }
        }
        drop(nodes);
    }
}
