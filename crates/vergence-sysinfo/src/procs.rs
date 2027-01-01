//! The running processes: who they are, what they use, and which kind of
//! core (Performance or Efficiency) their threads ran on. Linux reads
//! /proc/<pid>/stat, statm, io and task/*/stat; FreeBSD reads every thread
//! at once from the kern.proc.all sysctl (one kinfo_proc record per thread). Any user may read every process's name, user, CPU
//! and memory; disk use and the environment are the person's own (or
//! root's).
//!
//! [`Processes::sample`] is meant to run about once a second, off a
//! window's thread: it keeps the last reading to turn totals into rates.

use crate::drm::{self, GpuUse};
use crate::{CoreKind, Topology};
use std::collections::HashMap;
use std::time::Instant;

/// What a process is doing, in the letters ps and htop use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Sleeping,
    /// Waiting on a disk or another uninterruptible wait (Linux D).
    DiskWait,
    Stopped,
    Zombie,
    /// A kernel thread with nothing to do (Linux I) or a process still
    /// being made (FreeBSD SIDL).
    Idle,
    /// FreeBSD: an interrupt thread waiting (SWAIT) or blocked on a lock (SLOCK).
    Waiting,
    Other(char),
}

impl State {
    /// From Linux's /proc/<pid>/stat state letter.
    pub fn from_linux(c: char) -> State {
        match c {
            'R' => State::Running,
            'S' => State::Sleeping,
            'D' => State::DiskWait,
            'T' | 't' => State::Stopped,
            'Z' | 'X' => State::Zombie,
            'I' => State::Idle,
            c => State::Other(c),
        }
    }

    /// From FreeBSD's ki_stat (sys/proc.h: SIDL 1 .. SLOCK 7).
    pub fn from_freebsd(s: u8) -> State {
        match s {
            1 => State::Idle,
            2 => State::Running,
            3 => State::Sleeping,
            4 => State::Stopped,
            5 => State::Zombie,
            6 | 7 => State::Waiting,
            s => State::Other((b'0' + s % 10) as char),
        }
    }

    /// The one letter htop shows.
    pub fn letter(self) -> char {
        match self {
            State::Running => 'R',
            State::Sleeping => 'S',
            State::DiskWait => 'D',
            State::Stopped => 'T',
            State::Zombie => 'Z',
            State::Idle => 'I',
            State::Waiting => 'W',
            State::Other(c) => c,
        }
    }

    /// In words, for a details pane.
    pub fn word(self) -> &'static str {
        match self {
            State::Running => "Running",
            State::Sleeping => "Sleeping",
            State::DiskWait => "Waiting for disk",
            State::Stopped => "Stopped",
            State::Zombie => "Ended (zombie)",
            State::Idle => "Idle",
            State::Waiting => "Waiting",
            State::Other(_) => "Other",
        }
    }
}

/// One process as the list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    /// The account's name, or the number when the system has no name for it.
    pub user: String,
    /// Its name: the program's (argv[0]'s file name when the kernel's
    /// 15- or 19-letter name is cut short of it).
    pub name: String,
    /// The whole command line, its words joined by spaces; empty for a
    /// kernel thread (shown in brackets by the list, as ps does).
    pub command: String,
    pub state: State,
    /// The system's own priority number (Linux: 20 + nice for ordinary
    /// processes, negative for real-time; FreeBSD: pri_level - PZERO, as
    /// top and htop show it).
    pub priority: i32,
    pub nice: i32,
    pub threads: u32,
    /// Of one core, as top and htop count it: 200 = two cores' worth.
    pub cpu_percent: f32,
    /// Processor time used since it started (user + system), in milliseconds.
    pub cpu_ms: u64,
    /// Memory in use (resident), bytes.
    pub resident: u64,
    /// Address space (virtual size), bytes.
    pub virtual_size: u64,
    /// Resident memory shared with others (Linux statm); None on FreeBSD.
    pub shared: Option<u64>,
    /// Bytes read from and written to storage per second (Linux
    /// /proc/<pid>/io: the person's own processes only); None where not
    /// readable.
    pub disk_read_rate: Option<u64>,
    pub disk_write_rate: Option<u64>,
    /// When it started, seconds since 1970 (UTC).
    pub started: u64,
    /// A kernel thread or kernel process (htop hides them with K).
    pub kernel: bool,
    /// Processor time since the last reading on each kind of core,
    /// milliseconds (all in `plain_ms` on a chip with one kind).
    pub now_performance_ms: u64,
    pub now_efficiency_ms: u64,
    /// The same, added up since this reader first saw the process.
    pub performance_ms: u64,
    pub efficiency_ms: u64,
    pub plain_ms: u64,
    /// Its GPU use (Linux, a driver that keeps statistics, a process the
    /// reader may look into); None otherwise.
    pub gpu: Option<GpuUse>,
}

impl Process {
    /// Which kinds of core it ran on since the last reading: "P", "E",
    /// "P+E", or "" (idle, or a chip with one kind).
    pub fn kind_now(&self) -> &'static str {
        kind_text(self.now_performance_ms, self.now_efficiency_ms)
    }

    /// The same since it was first seen.
    pub fn kind_overall(&self) -> &'static str {
        kind_text(self.performance_ms, self.efficiency_ms)
    }

    /// The share of its time on Performance cores since it was first seen,
    /// 0..=1, when it ran on a hybrid chip's cores at all.
    pub fn performance_share(&self) -> Option<f32> {
        let t = self.performance_ms + self.efficiency_ms;
        (t > 0).then(|| self.performance_ms as f32 / t as f32)
    }
}

fn kind_text(p: u64, e: u64) -> &'static str {
    match (p > 0, e > 0) {
        (true, true) => "P+E",
        (true, false) => "P",
        (false, true) => "E",
        (false, false) => "",
    }
}

/// One thread, for a selected process's details.
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    pub tid: u32,
    pub name: String,
    pub state: State,
    /// The processor it last ran on, and that processor's kind.
    pub last_cpu: Option<usize>,
    pub kind: CoreKind,
    pub cpu_ms: u64,
}

/// A selected process's details: read when asked, not every second.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    /// The program's file (Linux /proc/<pid>/exe; FreeBSD
    /// kern.proc.pathname); empty when not readable.
    pub path: String,
    /// Each word of its command line.
    pub args: Vec<String>,
    /// Its environment, NAME=value each; empty unless it is the person's
    /// own (or the reader is root).
    pub env: Vec<String>,
    pub threads: Vec<Thread>,
}

// ---------------------------------------------------------------------------
// What one reading of the system gives, before rates.

/// One process as read from the system, totals only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Raw {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub comm: String,
    pub state: Option<State>,
    pub priority: i32,
    pub nice: i32,
    pub threads: u32,
    /// Processor time in milliseconds.
    pub cpu_ms: u64,
    pub resident: u64,
    pub virtual_size: u64,
    pub shared: Option<u64>,
    /// Bytes read from and written to storage since it started.
    pub disk_read: Option<u64>,
    pub disk_write: Option<u64>,
    pub started: u64,
    pub kernel: bool,
    /// Its threads, when read this time: id, last processor, CPU ms.
    pub thread_cpus: Option<Vec<(u32, Option<usize>, u64)>>,
}

/// Linux /proc/<pid>/stat (or a thread's task/<tid>/stat), the fields the
/// list uses. The name is between the first '(' and the last ')': it may
/// hold spaces and parentheses itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PidStat {
    pub comm: String,
    pub state: char,
    pub ppid: u32,
    pub flags: u64,
    /// utime + stime, clock ticks.
    pub cpu_ticks: u64,
    pub priority: i32,
    pub nice: i32,
    pub threads: u32,
    /// Clock ticks after boot.
    pub start_ticks: u64,
    pub vsize: u64,
    /// Pages.
    pub rss: u64,
    pub processor: Option<usize>,
}

/// The real uid from a /proc/<pid>/status (`Uid:\treal\teffective\t...`).
pub fn status_uid(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.strip_prefix("Uid:")?.split_whitespace().next()?.parse().ok())
}

/// Linux's PF_KTHREAD in a stat's flags.
const PF_KTHREAD: u64 = 0x0020_0000;

impl PidStat {
    pub fn kernel(&self) -> bool {
        self.flags & PF_KTHREAD != 0
    }
}

pub fn parse_pid_stat(text: &str) -> Option<PidStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let f: Vec<&str> = text.get(close + 1..)?.split_whitespace().collect();
    // f[0] is field 3 (state); field n is f[n - 3].
    let num = |n: usize| f.get(n - 3).and_then(|s| s.parse::<i64>().ok());
    Some(PidStat {
        comm,
        state: f.first()?.chars().next()?,
        ppid: num(4)? as u32,
        flags: num(9)? as u64,
        cpu_ticks: num(14)? as u64 + num(15)? as u64,
        priority: num(18)? as i32,
        nice: num(19)? as i32,
        threads: num(20)? as u32,
        start_ticks: num(22)? as u64,
        vsize: num(23)? as u64,
        rss: num(24)?.max(0) as u64,
        processor: num(39).map(|p| p as usize),
    })
}

/// Linux /proc/<pid>/statm's shared pages (its third number).
pub fn parse_statm_shared(text: &str) -> Option<u64> {
    text.split_whitespace().nth(2)?.parse().ok()
}

/// Linux /proc/<pid>/io: (read_bytes, write_bytes), what reached storage.
pub fn parse_io(text: &str) -> Option<(u64, u64)> {
    let get = |k: &str| {
        text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).and_then(|v| v.trim().parse::<u64>().ok())
    };
    Some((get("read_bytes")?, get("write_bytes")?))
}

/// /etc/passwd's accounts: number to name. The first name for a number
/// wins, as getpwuid's does (FreeBSD's toor shares root's 0, after it).
pub fn parse_passwd(text: &str) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for l in text.lines().filter(|l| !l.starts_with('#')) {
        let mut f = l.split(':');
        let (Some(name), Some(uid)) = (f.next(), f.nth(1).and_then(|u| u.parse().ok())) else { continue };
        out.entry(uid).or_insert_with(|| name.to_string());
    }
    out
}

/// A command line's words (NUL-separated, as /proc/<pid>/cmdline and
/// kern.proc.args give them).
pub fn split_nul(bytes: &[u8]) -> Vec<String> {
    bytes.split(|&b| b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect()
}

/// The name to show: the kernel's name, or argv[0]'s file name when the
/// kernel's is a cut-short start of it ("vergence-remote" for
/// "vergence-remote-viewer").
pub fn display_name(comm: &str, args: &[String]) -> String {
    // argv[0], or for a script the script's own path after its interpreter
    // ("/bin/sh /usr/bin/vergence-session": the kernel names it by the
    // script, cut to 15 letters).
    for a in args.iter().take(2) {
        let base = a.rsplit('/').next().unwrap_or(a);
        // Some programs put their whole command line in argv[0].
        let base = base.split(' ').next().unwrap_or(base);
        if base.len() > comm.len() && base.starts_with(comm) {
            return base.to_string();
        }
    }
    comm.to_string()
}

// ---------------------------------------------------------------------------
// FreeBSD's kinfo_proc records. The layout is FreeBSD's stable ABI
// (KINFO_PROC_SIZE, 1088 bytes on 64-bit machines; offsets read with
// offsetof from sys/user.h on FreeBSD 15.1 amd64). Parsed on every system so
// the tests run anywhere.

pub const KINFO_PROC_SIZE: usize = 1088;

mod kp {
    pub const STRUCTSIZE: usize = 0;
    pub const PID: usize = 72;
    pub const PPID: usize = 76;
    pub const UID: usize = 168;
    pub const SIZE: usize = 256;
    pub const RSSIZE: usize = 264;
    pub const RUNTIME: usize = 328;
    pub const START: usize = 336;
    pub const FLAG: usize = 368;
    pub const STAT: usize = 388;
    pub const NICE: usize = 389;
    pub const TDNAME: usize = 394;
    pub const TDNAME_LEN: usize = 17;
    pub const COMM: usize = 447;
    pub const COMM_LEN: usize = 20;
    pub const MORETDNAME: usize = 502;
    pub const MORETDNAME_LEN: usize = 4;
    pub const LASTCPU: usize = 572;
    pub const NUMTHREADS: usize = 596;
    pub const TID: usize = 600;
    pub const PRI_LEVEL: usize = 605;
    /// sys/param.h.
    pub const PZERO: i32 = 45;
    /// sys/proc.h: a kernel process.
    pub const P_KPROC: u64 = 0x4;
}

/// One kinfo_proc record (one thread of a process, with threads included).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KinfoThread {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub comm: String,
    pub tdname: String,
    pub tid: u32,
    pub stat: u8,
    pub nice: i32,
    pub priority: i32,
    pub threads: u32,
    pub runtime_us: u64,
    pub start_secs: u64,
    pub resident_pages: u64,
    pub virtual_size: u64,
    pub last_cpu: Option<usize>,
    pub kernel: bool,
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// Every record in a kern.proc.all buffer; none when its records are not
/// the size this reader knows (another ABI).
pub fn parse_kinfo(buf: &[u8]) -> Vec<KinfoThread> {
    let u32_at = |r: &[u8], o: usize| u32::from_ne_bytes(r[o..o + 4].try_into().unwrap());
    let i32_at = |r: &[u8], o: usize| i32::from_ne_bytes(r[o..o + 4].try_into().unwrap());
    let u64_at = |r: &[u8], o: usize| u64::from_ne_bytes(r[o..o + 8].try_into().unwrap());
    let mut out = Vec::new();
    for r in buf.as_chunks::<KINFO_PROC_SIZE>().0 {
        if i32_at(r, kp::STRUCTSIZE) as usize != KINFO_PROC_SIZE {
            return Vec::new();
        }
        let mut tdname = cstr(&r[kp::TDNAME..kp::TDNAME + kp::TDNAME_LEN]);
        tdname.push_str(&cstr(&r[kp::MORETDNAME..kp::MORETDNAME + kp::MORETDNAME_LEN]));
        let last = i32_at(r, kp::LASTCPU);
        out.push(KinfoThread {
            pid: u32_at(r, kp::PID),
            ppid: u32_at(r, kp::PPID),
            uid: u32_at(r, kp::UID),
            comm: cstr(&r[kp::COMM..kp::COMM + kp::COMM_LEN]),
            tdname,
            tid: u32_at(r, kp::TID),
            stat: r[kp::STAT],
            nice: r[kp::NICE] as i8 as i32,
            priority: r[kp::PRI_LEVEL] as i32 - kp::PZERO,
            threads: u32_at(r, kp::NUMTHREADS),
            runtime_us: u64_at(r, kp::RUNTIME),
            start_secs: u64_at(r, kp::START),
            resident_pages: u64_at(r, kp::RSSIZE),
            virtual_size: u64_at(r, kp::SIZE),
            last_cpu: (last >= 0).then_some(last as usize),
            kernel: u64_at(r, kp::FLAG) & kp::P_KPROC != 0,
        });
    }
    out
}

/// A process from its threads' records (all with the same pid).
pub fn raw_from_kinfo(threads: &[KinfoThread], page: u64) -> Option<Raw> {
    let first = threads.first()?;
    Some(Raw {
        pid: first.pid,
        ppid: first.ppid,
        uid: first.uid,
        comm: first.comm.clone(),
        // The process's state: running if any thread is, else the first's.
        state: Some(State::from_freebsd(threads.iter().map(|t| t.stat).find(|&s| s == 2).unwrap_or(first.stat))),
        priority: threads.iter().map(|t| t.priority).min().unwrap_or(first.priority),
        nice: first.nice,
        threads: first.threads.max(threads.len() as u32),
        cpu_ms: threads.iter().map(|t| t.runtime_us).sum::<u64>() / 1000,
        resident: first.resident_pages * page,
        virtual_size: first.virtual_size,
        shared: None,
        disk_read: None,
        disk_write: None,
        started: first.start_secs,
        kernel: first.kernel,
        thread_cpus: Some(threads.iter().map(|t| (t.tid, t.last_cpu, t.runtime_us / 1000)).collect()),
    })
}

// ---------------------------------------------------------------------------
// From two readings to the list.

/// What the reader keeps of a process between readings.
#[derive(Debug, Clone, Default)]
struct Kept {
    started: u64,
    cpu_ms: u64,
    disk: Option<(u64, u64)>,
    threads: HashMap<u32, u64>,
    performance_ms: u64,
    efficiency_ms: u64,
    plain_ms: u64,
    name: String,
    command: String,
    gpu: drm::Meter,
    /// Its GPU device file descriptors, looked for every few readings
    /// (Linux: elsewhere the system keeps no per-process GPU counters).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    gpu_fds: Option<Vec<u32>>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    gpu_look: u32,
}

/// How many readings apart a process's file descriptors are looked through
/// for GPU devices (a program opens its GPU once, near its start).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const GPU_LOOK_EVERY: u32 = 5;

#[cfg(target_os = "linux")]
fn gpu_clients(pid: u32, k: &mut Kept) -> Vec<drm::Client> {
    if k.gpu_look == 0 {
        k.gpu_fds = drm::gpu_fds(&pid.to_string());
    }
    k.gpu_look = (k.gpu_look + 1) % GPU_LOOK_EVERY;
    match &k.gpu_fds {
        Some(fds) if !fds.is_empty() => drm::clients(&pid.to_string(), fds),
        _ => Vec::new(),
    }
}

#[cfg(not(target_os = "linux"))]
fn gpu_clients(_pid: u32, _k: &mut Kept) -> Vec<drm::Client> {
    Vec::new()
}

/// A thread's processor time since the last reading, split by the kind of
/// the processor it last ran on: (performance, efficiency, plain) ms.
/// A thread first seen counts nothing (its time came before the reader
/// looked), on the reader's first look; later a new thread's whole time
/// counts (it started since the last look).
pub fn split_by_kind(
    before: &HashMap<u32, u64>,
    now: &[(u32, Option<usize>, u64)],
    kinds: &[CoreKind],
    first_look: bool,
) -> (u64, u64, u64) {
    let (mut p, mut e, mut n) = (0, 0, 0);
    for &(tid, cpu, ms) in now {
        let d = match before.get(&tid) {
            Some(&b) => ms.saturating_sub(b),
            None if first_look => 0,
            None => ms,
        };
        if d == 0 {
            continue;
        }
        match cpu.and_then(|c| kinds.get(c)).copied().unwrap_or(CoreKind::Plain) {
            CoreKind::Performance => p += d,
            CoreKind::Efficiency => e += d,
            CoreKind::Plain => n += d,
        }
    }
    (p, e, n)
}

/// Reads the processes once a second and keeps what it needs to turn
/// totals into rates. One per window that lists processes.
pub struct Processes {
    kinds: Vec<CoreKind>,
    kept: HashMap<u32, Kept>,
    users: HashMap<u32, String>,
    last: Option<Instant>,
}

impl Processes {
    /// A reader for this machine's chip (its layout says which processors
    /// are Performance and which Efficiency).
    pub fn new(t: &Topology) -> Processes {
        let mut kinds = Vec::new();
        for s in &t.sections {
            for c in s.clusters.iter().flat_map(|c| &c.cores) {
                for &cpu in &c.threads {
                    if kinds.len() <= cpu {
                        kinds.resize(cpu + 1, CoreKind::Plain);
                    }
                    kinds[cpu] = s.kind;
                }
            }
        }
        Processes { kinds, kept: HashMap::new(), users: HashMap::new(), last: None }
    }

    /// The kind of processor `cpu`.
    pub fn kind_of(&self, cpu: usize) -> CoreKind {
        self.kinds.get(cpu).copied().unwrap_or(CoreKind::Plain)
    }

    /// Every process now. The first reading's rates are zero.
    pub fn sample(&mut self) -> Vec<Process> {
        let now = Instant::now();
        let secs = self.last.map(|l| now.duration_since(l).as_secs_f64()).filter(|s| *s > 0.0);
        self.last = Some(now);
        let first = secs.is_none();
        let raws = os::read_all(&|pid, started, cpu_ms| {
            // Threads only for processes that used the processor since the
            // last reading (or are new): most sleep, and a busy machine has
            // thousands of threads.
            first || self.kept.get(&pid).is_none_or(|k| k.started != started || k.cpu_ms != cpu_ms)
        });
        if raws.iter().any(|r| !self.users.contains_key(&r.uid)) {
            self.users = parse_passwd(&std::fs::read_to_string("/etc/passwd").unwrap_or_default());
        }
        let mut out = Vec::with_capacity(raws.len());
        let mut kept = HashMap::with_capacity(raws.len());
        for r in raws {
            // Taken out and put back: what is not put back has ended.
            let prev = self.kept.remove(&r.pid).filter(|k| k.started == r.started);
            let known = prev.is_some();
            let new_here = !known && !first;
            let mut k = prev.unwrap_or_else(|| {
                let args = os::args(r.pid);
                Kept {
                    started: r.started,
                    name: display_name(&r.comm, &args),
                    command: args.join(" "),
                    ..Default::default()
                }
            });
            let d_cpu = if known || new_here { r.cpu_ms.saturating_sub(k.cpu_ms) } else { 0 };
            let (mut np, mut ne) = (0, 0);
            if let Some(tc) = &r.thread_cpus {
                let (p, e, n) = split_by_kind(&k.threads, tc, &self.kinds, first);
                k.performance_ms += p;
                k.efficiency_ms += e;
                k.plain_ms += n;
                np = p;
                ne = e;
                k.threads = tc.iter().map(|&(t, _, ms)| (t, ms)).collect();
            }
            let rate = |now: Option<u64>, before: Option<u64>| -> Option<u64> {
                let (n, s) = (now?, secs?);
                Some((n.saturating_sub(before.unwrap_or(n)) as f64 / s) as u64)
            };
            let disk_now = r.disk_read.zip(r.disk_write);
            let (dr, dw) = match disk_now {
                Some((rd, wr)) => (rate(Some(rd), k.disk.map(|d| d.0)), rate(Some(wr), k.disk.map(|d| d.1))),
                None => (None, None),
            };
            let (dr, dw) = if disk_now.is_some() && first { (Some(0), Some(0)) } else { (dr, dw) };
            k.disk = disk_now;
            k.cpu_ms = r.cpu_ms;
            let clients = gpu_clients(r.pid, &mut k);
            let gpu = k.gpu.update(&clients, secs);
            out.push(Process {
                pid: r.pid,
                ppid: r.ppid,
                uid: r.uid,
                user: self.users.get(&r.uid).cloned().unwrap_or_else(|| r.uid.to_string()),
                name: k.name.clone(),
                command: k.command.clone(),
                state: r.state.unwrap_or(State::Other('?')),
                priority: r.priority,
                nice: r.nice,
                threads: r.threads,
                cpu_percent: secs.map_or(0.0, |s| (d_cpu as f64 / 10.0 / s) as f32),
                cpu_ms: r.cpu_ms,
                resident: r.resident,
                virtual_size: r.virtual_size,
                shared: r.shared,
                disk_read_rate: dr,
                disk_write_rate: dw,
                started: r.started,
                kernel: r.kernel,
                now_performance_ms: np,
                now_efficiency_ms: ne,
                performance_ms: k.performance_ms,
                efficiency_ms: k.efficiency_ms,
                plain_ms: k.plain_ms,
                gpu,
            });
            kept.insert(r.pid, k);
        }
        self.kept = kept;
        out
    }

    /// A process's details, with each thread's last processor and its kind.
    pub fn details(&self, pid: u32) -> Details {
        let mut d = os::details(pid);
        for t in &mut d.threads {
            t.kind = t.last_cpu.map_or(CoreKind::Plain, |c| self.kind_of(c));
        }
        d
    }
}

/// Who a process is, read from the kernel: what an action on it is
/// checked against (its start, so a pid reused since it was chosen is not
/// the one acted on), and what a prompt names it by.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    /// When it started, seconds since 1970, as [`Process::started`].
    pub started: u64,
    /// The kernel's name for it.
    pub name: String,
    /// Its owner: the real user, as the kernel has it.
    pub uid: u32,
    /// Its parent process.
    pub ppid: u32,
    /// A kernel thread or process (Linux PF_KTHREAD, FreeBSD P_KPROC).
    pub kernel: bool,
}

/// The process `pid` now, if there is one.
pub fn identity(pid: u32) -> Option<Identity> {
    os::identity(pid)
}

/// When the process `pid` started, as the kernel counts it: with the number it
/// says which process is meant, for as long as the computer is on. On Linux it
/// is counted from the boot and stays the same when the clock is set, which
/// [`Identity::started`] does not.
pub fn start_count(pid: u32) -> Option<u64> {
    os::start_count(pid)
}

/// The process `pid`'s program, command line, environment (its owner's or
/// root's to read) and threads.
pub fn details(pid: u32) -> Details {
    os::details(pid)
}

// ---------------------------------------------------------------------------
// The systems.

#[cfg(target_os = "linux")]
mod os {
    use super::*;

    unsafe extern "C" {
        fn sysconf(name: i32) -> i64;
    }
    // glibc and musl's numbers.
    const SC_CLK_TCK: i32 = 2;
    const SC_PAGESIZE: i32 = 30;

    fn read(p: &str) -> Option<String> {
        std::fs::read_to_string(p).ok()
    }

    fn boot_time() -> u64 {
        read("/proc/stat")
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok()))
            .unwrap_or(0)
    }

    fn ticks_to_ms(t: u64, hz: u64) -> u64 {
        t * 1000 / hz
    }

    fn threads(pid: u32, hz: u64) -> Vec<(u32, Option<usize>, u64, PidStat)> {
        let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
        dir.flatten()
            .filter_map(|e| {
                let tid: u32 = e.file_name().to_str()?.parse().ok()?;
                let st = parse_pid_stat(&read(&format!("/proc/{pid}/task/{tid}/stat"))?)?;
                Some((tid, st.processor, ticks_to_ms(st.cpu_ticks, hz), st))
            })
            .collect()
    }

    pub fn read_all(want_threads: &dyn Fn(u32, u64, u64) -> bool) -> Vec<Raw> {
        let hz = unsafe { sysconf(SC_CLK_TCK) }.max(1) as u64;
        let page = unsafe { sysconf(SC_PAGESIZE) }.max(1) as u64;
        let boot = boot_time();
        let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
        let mut out = Vec::new();
        for e in dir.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            use std::os::unix::fs::MetadataExt;
            let Ok(meta) = e.metadata() else { continue };
            let Some(st) = read(&format!("/proc/{pid}/stat")).and_then(|t| parse_pid_stat(&t)) else { continue };
            let started = boot + st.start_ticks / hz;
            let cpu_ms = ticks_to_ms(st.cpu_ticks, hz);
            let io = read(&format!("/proc/{pid}/io")).and_then(|t| parse_io(&t));
            let thread_cpus = want_threads(pid, started, cpu_ms)
                .then(|| threads(pid, hz).into_iter().map(|(t, c, ms, _)| (t, c, ms)).collect());
            out.push(Raw {
                pid,
                ppid: st.ppid,
                uid: meta.uid(),
                comm: st.comm.clone(),
                state: Some(State::from_linux(st.state)),
                priority: st.priority,
                nice: st.nice,
                threads: st.threads,
                cpu_ms,
                resident: st.rss * page,
                virtual_size: st.vsize,
                shared: read(&format!("/proc/{pid}/statm")).and_then(|t| parse_statm_shared(&t)).map(|p| p * page),
                disk_read: io.map(|i| i.0),
                disk_write: io.map(|i| i.1),
                started,
                kernel: st.kernel(),
                thread_cpus,
            });
        }
        out
    }

    pub fn args(pid: u32) -> Vec<String> {
        split_nul(&std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default())
    }

    pub fn start_count(pid: u32) -> Option<u64> {
        Some(parse_pid_stat(&read(&format!("/proc/{pid}/stat"))?)?.start_ticks)
    }

    pub fn identity(pid: u32) -> Option<Identity> {
        use std::os::unix::fs::MetadataExt;
        let hz = unsafe { sysconf(SC_CLK_TCK) }.max(1) as u64;
        // The real uid from status: /proc/<pid> itself is root's for a
        // process that is not dumpable (a setuid program, one that refuses
        // debuggers), which is not who owns it.
        let uid = match read(&format!("/proc/{pid}/status")).as_deref().and_then(status_uid) {
            Some(u) => u,
            None => std::fs::metadata(format!("/proc/{pid}")).ok()?.uid(),
        };
        let st = parse_pid_stat(&read(&format!("/proc/{pid}/stat"))?)?;
        let kernel = st.kernel();
        Some(Identity { started: boot_time() + st.start_ticks / hz, name: st.comm, uid, ppid: st.ppid, kernel })
    }

    pub fn details(pid: u32) -> Details {
        let hz = unsafe { sysconf(SC_CLK_TCK) }.max(1) as u64;
        Details {
            path: std::fs::read_link(format!("/proc/{pid}/exe")).map(|p| p.display().to_string()).unwrap_or_default(),
            args: args(pid),
            env: split_nul(&std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default()),
            threads: threads(pid, hz)
                .into_iter()
                .map(|(tid, cpu, ms, st)| Thread {
                    tid,
                    name: st.comm,
                    state: State::from_linux(st.state),
                    last_cpu: cpu,
                    kind: CoreKind::Plain,
                    cpu_ms: ms,
                })
                .collect(),
        }
    }
}

#[cfg(target_os = "freebsd")]
mod os {
    use super::*;

    unsafe extern "C" {
        fn sysctl(
            name: *const i32,
            namelen: u32,
            oldp: *mut std::ffi::c_void,
            oldlenp: *mut usize,
            newp: *const std::ffi::c_void,
            newlen: usize,
        ) -> i32;
        fn getpagesize() -> i32;
    }
    const CTL_KERN: i32 = 1;
    const KERN_PROC: i32 = 14;
    const KERN_PROC_ALL: i32 = 0;
    const KERN_PROC_INC_THREAD: i32 = 0x10;
    const KERN_PROC_PID: i32 = 1;
    const KERN_PROC_ARGS: i32 = 7;
    const KERN_PROC_PATHNAME: i32 = 12;
    const KERN_PROC_ENV: i32 = 35;

    /// A sysctl's bytes by its numbers; the size asked first, with room for
    /// what starts between the asking and the reading.
    fn sysctl_mib(mib: &[i32]) -> Option<Vec<u8>> {
        for _ in 0..4 {
            let mut len = 0usize;
            unsafe {
                if sysctl(mib.as_ptr(), mib.len() as u32, std::ptr::null_mut(), &mut len, std::ptr::null(), 0) != 0 {
                    return None;
                }
            }
            len += len / 8 + 4096;
            let mut buf = vec![0u8; len];
            let r = unsafe {
                sysctl(mib.as_ptr(), mib.len() as u32, buf.as_mut_ptr().cast(), &mut len, std::ptr::null(), 0)
            };
            if r == 0 {
                buf.truncate(len);
                return Some(buf);
            }
            // ENOMEM: it grew past the room; ask again.
        }
        None
    }

    fn page() -> u64 {
        unsafe { getpagesize() }.max(1) as u64
    }

    pub fn read_all(_want_threads: &dyn Fn(u32, u64, u64) -> bool) -> Vec<Raw> {
        // KERN_PROC_ALL gives one record per thread already (adding
        // KERN_PROC_INC_THREAD to it names no node), each with its own
        // runtime and last processor: threads cost nothing more here.
        let Some(buf) = sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_ALL]) else {
            return Vec::new();
        };
        let mut by_pid: Vec<(u32, Vec<KinfoThread>)> = Vec::new();
        let mut at: HashMap<u32, usize> = HashMap::new();
        for t in parse_kinfo(&buf) {
            match at.get(&t.pid) {
                Some(&i) => by_pid[i].1.push(t),
                None => {
                    at.insert(t.pid, by_pid.len());
                    by_pid.push((t.pid, vec![t]));
                }
            }
        }
        let page = page();
        by_pid.iter().filter_map(|(_, ts)| raw_from_kinfo(ts, page)).collect()
    }

    pub fn args(pid: u32) -> Vec<String> {
        sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_ARGS, pid as i32]).map(|b| split_nul(&b)).unwrap_or_default()
    }

    /// The kernel gives the time alone.
    pub fn start_count(pid: u32) -> Option<u64> {
        Some(identity(pid)?.started)
    }

    pub fn identity(pid: u32) -> Option<Identity> {
        let t = parse_kinfo(&sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_PID, pid as i32])?).into_iter().next()?;
        (t.pid == pid).then_some(Identity {
            started: t.start_secs,
            name: t.comm,
            uid: t.uid,
            ppid: t.ppid,
            kernel: t.kernel,
        })
    }

    pub fn details(pid: u32) -> Details {
        let path =
            sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_PATHNAME, pid as i32]).map(|b| cstr(&b)).unwrap_or_default();
        let env =
            sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_ENV, pid as i32]).map(|b| split_nul(&b)).unwrap_or_default();
        let threads = sysctl_mib(&[CTL_KERN, KERN_PROC, KERN_PROC_PID | KERN_PROC_INC_THREAD, pid as i32])
            .map(|b| parse_kinfo(&b))
            .unwrap_or_default()
            .into_iter()
            .map(|t| Thread {
                tid: t.tid,
                name: if t.tdname.is_empty() { t.comm.clone() } else { t.tdname.clone() },
                state: State::from_freebsd(t.stat),
                last_cpu: t.last_cpu,
                kind: CoreKind::Plain,
                cpu_ms: t.runtime_us / 1000,
            })
            .collect();
        Details { path, args: args(pid), env, threads }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
mod os {
    use super::*;

    pub fn read_all(_want_threads: &dyn Fn(u32, u64, u64) -> bool) -> Vec<Raw> {
        Vec::new()
    }

    pub fn args(_pid: u32) -> Vec<String> {
        Vec::new()
    }

    pub fn start_count(_pid: u32) -> Option<u64> {
        None
    }

    pub fn identity(_pid: u32) -> Option<Identity> {
        None
    }

    pub fn details(_pid: u32) -> Details {
        Details::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A real line from Linux 6.x (Firefox's content process), its name
    // holding a space and parentheses.
    const STAT: &str = "4242 (Web Content (x)) S 1 4200 4200 0 -1 4194560 50 0 0 0 1234 567 0 0 20 0 27 0 98765 2147483648 51200 18446744073709551615 1 1 0 0 0 0 0 4096 1260 0 0 0 17 5 0 0 0 0 0 0 0 0 0 0 0 0 0";

    #[test]
    fn pid_stat_fields() {
        let s = parse_pid_stat(STAT).unwrap();
        assert_eq!(s.comm, "Web Content (x)");
        assert_eq!(s.state, 'S');
        assert_eq!(s.ppid, 1);
        assert_eq!(s.cpu_ticks, 1234 + 567);
        assert_eq!(s.priority, 20);
        assert_eq!(s.nice, 0);
        assert_eq!(s.threads, 27);
        assert_eq!(s.start_ticks, 98765);
        assert_eq!(s.vsize, 2147483648);
        assert_eq!(s.rss, 51200);
        assert_eq!(s.processor, Some(5));
        assert!(!s.kernel());
    }

    #[test]
    fn the_real_uid_is_read_from_status() {
        assert_eq!(status_uid("Name:\tzsh\nUmask:\t0022\nUid:\t1000\t0\t0\t0\nGid:\t1000\n"), Some(1000));
        assert_eq!(status_uid("Name:\tzsh\n"), None);
        assert_eq!(status_uid("Uid:\t\n"), None);
    }

    #[test]
    fn kernel_thread_flag() {
        let k = "2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 3 0 0 20 0 1 0 1 0 0 18446744073709551615 0 0 0 0 0 0 0 2147483647 0 0 0 0 17 3 0 0 0 0 0 0 0 0 0 0 0 0 0";
        let s = parse_pid_stat(k).unwrap();
        assert!(s.kernel());
        assert_eq!(s.processor, Some(3));
        assert!(parse_pid_stat("garbage").is_none());
    }

    #[test]
    fn statm_io_passwd() {
        assert_eq!(parse_statm_shared("123456 51200 9000 10 0 40000 0"), Some(9000));
        let io =
            "rchar: 10\nwchar: 20\nsyscr: 1\nsyscw: 2\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n";
        assert_eq!(parse_io(io), Some((4096, 8192)));
        assert_eq!(parse_io("rchar: 1\n"), None);
        let u = parse_passwd(
            "# comment\nroot:x:0:0:root:/root:/bin/sh\ntoor:*:0:0::/root:\nalice:x:1000:1000::/home/alice:/bin/zsh\nbad\n",
        );
        assert_eq!(u.get(&0).map(String::as_str), Some("root"));
        assert_eq!(u.get(&1000).map(String::as_str), Some("alice"));
        assert_eq!(u.len(), 2);
    }

    #[test]
    fn names_and_args() {
        let args = split_nul(b"/usr/bin/vergence-remote-viewer\0--host\0example.org\0");
        assert_eq!(args, ["/usr/bin/vergence-remote-viewer", "--host", "example.org"]);
        assert_eq!(display_name("vergence-remote", &args), "vergence-remote-viewer");
        // A name argv[0] does not continue stays the kernel's.
        assert_eq!(display_name("Web Content", &split_nul(b"/usr/lib/firefox/firefox\0-contentproc\0")), "Web Content");
        assert_eq!(display_name("kworker/0:1", &[]), "kworker/0:1");
        // A script run by its interpreter.
        assert_eq!(
            display_name("vergence-sessio", &split_nul(b"/bin/sh\0/usr/bin/vergence-session\0")),
            "vergence-session"
        );
        // argv[0] holding the whole command line (setproctitle).
        assert_eq!(display_name("sshd-sessio", &["sshd-session: alice [priv]".into()]), "sshd-session:");
    }

    #[test]
    fn states() {
        assert_eq!(State::from_linux('D').letter(), 'D');
        assert_eq!(State::from_linux('I'), State::Idle);
        assert_eq!(State::from_freebsd(2), State::Running);
        assert_eq!(State::from_freebsd(5).letter(), 'Z');
        assert_eq!(State::from_freebsd(7), State::Waiting);
    }

    fn record(pid: u32, tid: u32, comm: &str, runtime_us: u64, last_cpu: i32, stat: u8) -> Vec<u8> {
        let mut r = vec![0u8; KINFO_PROC_SIZE];
        r[kp::STRUCTSIZE..4].copy_from_slice(&(KINFO_PROC_SIZE as i32).to_ne_bytes());
        r[kp::PID..kp::PID + 4].copy_from_slice(&pid.to_ne_bytes());
        r[kp::PPID..kp::PPID + 4].copy_from_slice(&1u32.to_ne_bytes());
        r[kp::UID..kp::UID + 4].copy_from_slice(&1001u32.to_ne_bytes());
        r[kp::COMM..kp::COMM + comm.len()].copy_from_slice(comm.as_bytes());
        r[kp::TDNAME..kp::TDNAME + 4].copy_from_slice(b"wkr\0");
        r[kp::TID..kp::TID + 4].copy_from_slice(&tid.to_ne_bytes());
        r[kp::STAT] = stat;
        r[kp::NICE] = (-5i8) as u8;
        r[kp::PRI_LEVEL] = 120;
        r[kp::NUMTHREADS..kp::NUMTHREADS + 4].copy_from_slice(&2u32.to_ne_bytes());
        r[kp::RUNTIME..kp::RUNTIME + 8].copy_from_slice(&runtime_us.to_ne_bytes());
        r[kp::START..kp::START + 8].copy_from_slice(&1_764_600_000u64.to_ne_bytes());
        r[kp::RSSIZE..kp::RSSIZE + 8].copy_from_slice(&100u64.to_ne_bytes());
        r[kp::SIZE..kp::SIZE + 8].copy_from_slice(&(1u64 << 30).to_ne_bytes());
        r[kp::LASTCPU..kp::LASTCPU + 4].copy_from_slice(&last_cpu.to_ne_bytes());
        r
    }

    #[test]
    fn kinfo_records() {
        let mut buf = record(77, 100077, "vergence-server", 1_500_000, 3, 3);
        buf.extend(record(77, 100078, "vergence-server", 500_000, -1, 2));
        let ts = parse_kinfo(&buf);
        assert_eq!(ts.len(), 2);
        assert_eq!(ts[0].comm, "vergence-server");
        assert_eq!(ts[0].tdname, "wkr");
        assert_eq!(ts[0].nice, -5);
        assert_eq!(ts[0].priority, 120 - 45);
        assert_eq!(ts[0].last_cpu, Some(3));
        assert_eq!(ts[1].last_cpu, None);
        let r = raw_from_kinfo(&ts, 4096).unwrap();
        assert_eq!(r.pid, 77);
        assert_eq!(r.uid, 1001);
        assert_eq!(r.cpu_ms, 2000);
        assert_eq!(r.resident, 100 * 4096);
        assert_eq!(r.state, Some(State::Running));
        assert_eq!(r.thread_cpus.as_ref().unwrap().len(), 2);
        // Another ABI's record size: nothing rather than nonsense.
        let mut odd = record(1, 1, "init", 0, 0, 3);
        odd[0..4].copy_from_slice(&1000i32.to_ne_bytes());
        assert!(parse_kinfo(&odd).is_empty());
    }

    #[test]
    fn time_split_by_core_kind() {
        use CoreKind::*;
        // cpu0-1 Performance, cpu2-3 Efficiency.
        let kinds = [Performance, Performance, Efficiency, Efficiency];
        let before: HashMap<u32, u64> = [(1, 100), (2, 50)].into();
        let now = [(1, Some(0), 130), (2, Some(3), 70), (3, Some(1), 500), (4, None, 9)];
        // Thread 3 and 4 are new to a process seen before: their whole time
        // counts (they started since the last look).
        assert_eq!(split_by_kind(&before, &now, &kinds, false), (30 + 500, 20, 9));
        // On the reader's first look nothing new counts: it is history.
        assert_eq!(split_by_kind(&before, &now, &kinds, true), (30, 20, 0));
        // A thread whose time went backwards (a reused id) counts nothing.
        assert_eq!(split_by_kind(&[(1, 900)].into(), &[(1, Some(0), 5)], &kinds, false), (0, 0, 0));
    }

    #[test]
    fn kind_words() {
        let mut p = Process {
            pid: 1,
            ppid: 0,
            uid: 0,
            user: "root".into(),
            name: "init".into(),
            command: String::new(),
            state: State::Sleeping,
            priority: 20,
            nice: 0,
            threads: 1,
            cpu_percent: 0.0,
            cpu_ms: 0,
            resident: 0,
            virtual_size: 0,
            shared: None,
            disk_read_rate: None,
            disk_write_rate: None,
            started: 0,
            kernel: false,
            now_performance_ms: 10,
            now_efficiency_ms: 0,
            performance_ms: 30,
            efficiency_ms: 10,
            plain_ms: 0,
            gpu: None,
        };
        assert_eq!(p.kind_now(), "P");
        assert_eq!(p.kind_overall(), "P+E");
        assert_eq!(p.performance_share(), Some(0.75));
        p.now_performance_ms = 0;
        assert_eq!(p.kind_now(), "");
    }

    // The live system: every process readable, this one among them.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn live_reading_finds_itself() {
        let mut ps = Processes::new(&crate::topology());
        let first = ps.sample();
        let me = std::process::id();
        let mine = first.iter().find(|p| p.pid == me).expect("this test's own process");
        assert!(mine.threads >= 1);
        assert!(mine.resident > 0);
        assert!(mine.started > 1_600_000_000);
        assert!(!mine.kernel);
        // Burn a little processor time, then look again.
        let t = Instant::now();
        let mut x = 0u64;
        while t.elapsed().as_millis() < 300 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        let second = ps.sample();
        let mine = second.iter().find(|p| p.pid == me).unwrap();
        assert!(mine.cpu_percent > 5.0, "cpu {}", mine.cpu_percent);
        assert!(mine.performance_ms + mine.efficiency_ms + mine.plain_ms > 0);
        let d = ps.details(me);
        assert!(!d.threads.is_empty());
        assert!(d.path.contains("vergence_sysinfo") || !d.path.is_empty());
        assert!(!d.env.is_empty(), "own environment readable");
        // Its identity: the same start the list gave, its own user.
        let id = identity(me).unwrap();
        assert_eq!(id.started, mine.started);
        assert_eq!(Some(id.uid), crate::euid_of(me));
        assert!(identity(u32::MAX - 1).is_none());
    }
}
