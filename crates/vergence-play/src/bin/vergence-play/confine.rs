//! The helper's confinement. GStreamer cannot run under the strict filter
//! the picture, PDF and Hymie helpers have (no file system, no new
//! descriptor): it loads its plugins as it meets formats, talks to the sound
//! server, and keeps a registry of its plugins. So the helper shuts off what
//! a decoder gone wrong would want instead:
//!
//! - **The person's files** (Linux: Landlock, the kernel's own, by three
//!   system calls): the helper may read the system (/usr, /etc and the
//!   like), use devices, read its runtime directory, and write the
//!   registry of plugins the helpers keep for themselves ([`registry_dir`]);
//!   nothing else under the home, /tmp, or any mounted
//!   drive can be opened. The file it plays was opened by the program and
//!   handed over as a descriptor, so it needs no path. [`files`], once
//!   GStreamer has started and the plugins that look for devices have
//!   loaded, while there is still one thread: Landlock binds the thread that
//!   enters it and those started after, so it refuses if there are more.
//! - **The network and other programs** (Linux: a seccomp filter): no
//!   internet, netlink or packet socket, no program started, no other
//!   process traced, no io_uring (its sockets never pass socket()), no other
//!   process's memory or descriptors, no BPF, userfaultfd or performance
//!   counters. [`calls`], once GStreamer has started (it may run its
//!   plugin scanner while starting), set on every thread.
//!
//! A kernel without Landlock (before 5.13, or with it turned off) still
//! plays, with the filter alone, and says so on standard error. On systems
//! other than Linux nothing is shut off yet: a port brings its own
//! (Capsicum cannot open plugins by path after entering; it needs their
//! directories opened first).

/// Where the helpers keep GStreamer's registry of its plugins: a folder of
/// their own under the cache, not the person's `gstreamer-1.0` there, which
/// every other GStreamer program reads and loads plugins by. A decoder taken
/// over by a crafted file can write the helpers' registry (it must, to keep
/// one), and nothing else's.
pub fn registry_dir(home: Option<std::path::PathBuf>, cache: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    cache.or_else(|| home.map(|h| h.join(".cache"))).map(|c| c.join("vergence-gstreamer"))
}

/// HOME and XDG_CACHE_HOME, where absolute: what [`registry_dir`] is reckoned from.
pub fn home_and_cache() -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
    let env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from).filter(|p| p.is_absolute());
    (env("HOME"), env("XDG_CACHE_HOME"))
}

/// What [`files`] did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Files {
    /// Shut off, by this Landlock version.
    Landlock(u32),
    /// This kernel has none.
    None,
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{CString, c_int, c_long, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    unsafe extern "C" {
        fn syscall(n: c_long, ...) -> c_long;
        fn prctl(option: c_int, a: u64, b: u64, c: u64, d: u64) -> c_int;
        fn open(path: *const std::ffi::c_char, flags: c_int, ...) -> c_int;
        fn close(fd: c_int) -> c_int;
    }

    // The same numbers on every processor (they came after the tables were unified).
    const SYS_LANDLOCK_CREATE_RULESET: c_long = 444;
    const SYS_LANDLOCK_ADD_RULE: c_long = 445;
    const SYS_LANDLOCK_RESTRICT_SELF: c_long = 446;
    const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
    const LANDLOCK_RULE_PATH_BENEATH: c_int = 1;
    const PR_SET_NO_NEW_PRIVS: c_int = 38;
    const O_PATH: c_int = 0o10000000;
    const O_CLOEXEC: c_int = 0o2000000;

    // Landlock's rights over files (linux/landlock.h).
    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REMOVE_FILE: u64 = 1 << 5;
    const MAKE_REG: u64 = 1 << 8;
    /// Every right of the first version: all are refused where no rule gives them.
    const ALL_V1: u64 = (1 << 13) - 1;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    /// Version 4's rights over the network: TCP bound or connected.
    const NET_TCP: u64 = 0b11;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
    }

    #[repr(C, packed)]
    struct PathBeneathAttr {
        allowed_access: u64,
        parent_fd: c_int,
    }

    /// What the helper may do, and where: read and run the system; use
    /// devices; read its runtime directory; read, write and make files in
    /// GStreamer's own cache; read the person's fonts (subtitles), sound
    /// settings and own plugins.
    fn rules(home: Option<PathBuf>, runtime: Option<PathBuf>, cache: Option<PathBuf>) -> Vec<(PathBuf, u64)> {
        let read = READ_FILE | READ_DIR;
        let write = read | WRITE_FILE | MAKE_REG | REMOVE_FILE | TRUNCATE;
        let mut out: Vec<(PathBuf, u64)> = Vec::new();
        for system in
            ["/usr", "/lib", "/lib64", "/lib32", "/bin", "/sbin", "/opt", "/etc", "/var/cache", "/var/lib", "/nix"]
        {
            out.push((system.into(), read | EXECUTE));
        }
        // Of /run only what udev knows of the devices: drives are mounted
        // under it (/run/media/<user>), and a rule holds for everything
        // beneath its place, mounts too. The sockets there (the sound
        // server's, the system bus) are connected to, which needs no right.
        for told in ["/proc", "/sys", "/run/udev"] {
            out.push((told.into(), read));
        }
        out.push(("/dev".into(), read | WRITE_FILE));
        out.push(("/dev/shm".into(), write));
        // The runtime directory read only: its sockets (the sound server's,
        // the bus) are reached by connecting, which needs no right here, and
        // nothing in it is the helper's to change or remove.
        if let Some(r) = runtime {
            out.push((r, read));
        }
        if let Some(r) = super::registry_dir(home.clone(), cache.clone()) {
            out.push((r, write));
        }
        let cache = cache.or_else(|| home.as_ref().map(|h| h.join(".cache")));
        if let Some(c) = &cache {
            out.push((c.join("fontconfig"), read));
        }
        if let Some(h) = &home {
            for (theirs, rights) in [
                (".local/share/gstreamer-1.0", read | EXECUTE),
                (".local/share/fonts", read),
                (".fonts", read),
                (".config/fontconfig", read),
                (".config/pulse", read),
                (".config/pipewire", read),
            ] {
                out.push((h.join(theirs), rights));
            }
        }
        out
    }

    /// The helper's threads by name ("vergence-record, vergence-r:cs0"), for
    /// a refusal to say what was in the way.
    fn thread_names() -> String {
        let mut names: Vec<String> = std::fs::read_dir("/proc/self/task")
            .map(|d| {
                d.flatten()
                    .map(|e| std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names.join(", ")
    }

    pub fn files() -> Result<super::Files, String> {
        // SAFETY: asks only for the version; no ruleset is made.
        let version = unsafe {
            syscall(SYS_LANDLOCK_CREATE_RULESET, std::ptr::null::<c_void>(), 0usize, LANDLOCK_CREATE_RULESET_VERSION)
        };
        if version < 1 {
            return Ok(super::Files::None);
        }
        // A thread started before would be left free. One may still be on its
        // way out: the graphics driver's own (Mesa's command submission
        // queue, "cs0"), started while the encoders were looked for and ended
        // when that look closed the device, can take a few milliseconds to go
        // on a busy machine. So wait for it, a second at most, and name what
        // stays.
        let threads = || std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(1);
        let since = std::time::Instant::now();
        while threads() > 1 && since.elapsed() < std::time::Duration::from_secs(1) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if threads() > 1 {
            return Err(format!(
                "the files were to be shut off with one thread running, and more were: {}",
                thread_names()
            ));
        }
        let mut handled = ALL_V1;
        if version >= 2 {
            handled |= REFER;
        }
        if version >= 3 {
            handled |= TRUNCATE;
        }
        let attr =
            RulesetAttr { handled_access_fs: handled, handled_access_net: if version >= 4 { NET_TCP } else { 0 } };
        // The first three versions know only the first field.
        let size = if version >= 4 { std::mem::size_of::<RulesetAttr>() } else { 8 };
        // SAFETY: a valid attribute of the size said; the result is checked.
        let ruleset = unsafe { syscall(SYS_LANDLOCK_CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) } as c_int;
        if ruleset < 0 {
            return Err(format!("Landlock's rules could not be made: {}", std::io::Error::last_os_error()));
        }
        // The registry's folder is made first if it is not there: a rule needs a place.
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let (home, cache) = super::home_and_cache();
        if let Some(r) = super::registry_dir(home.clone(), cache.clone()) {
            let _ = std::fs::create_dir_all(r);
        }
        for (path, rights) in rules(home, env("XDG_RUNTIME_DIR"), cache) {
            add(ruleset, &path, rights & handled);
        }
        // SAFETY: plain numbers; then the ruleset made above, closed after.
        let ok = unsafe {
            prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0 && syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset, 0u32) == 0
        };
        let why = std::io::Error::last_os_error();
        // SAFETY: our descriptor, not used again.
        unsafe { close(ruleset) };
        if ok {
            Ok(super::Files::Landlock(version as u32))
        } else {
            Err(format!("Landlock could not be entered: {why}"))
        }
    }

    /// One rule; a place that is not there needs none.
    fn add(ruleset: c_int, path: &Path, rights: u64) {
        let Ok(c) = CString::new(path.as_os_str().as_bytes()) else { return };
        // SAFETY: a C string; the descriptor, if any, is closed below.
        let fd = unsafe { open(c.as_ptr(), O_PATH | O_CLOEXEC) };
        if fd < 0 {
            return;
        }
        let rule = PathBeneathAttr { allowed_access: rights, parent_fd: fd };
        // SAFETY: a valid rule for a live ruleset and place.
        unsafe {
            syscall(SYS_LANDLOCK_ADD_RULE, ruleset, LANDLOCK_RULE_PATH_BENEATH, &rule as *const PathBeneathAttr, 0u32);
            close(fd);
        }
    }

    // The seccomp filter: classic BPF over the call's number and first argument.
    #[repr(C)]
    struct Filter {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    #[repr(C)]
    struct Program {
        len: u16,
        filter: *const Filter,
    }

    const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JEQ: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const JGE: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
    const RET: u16 = 0x06; // BPF_RET | BPF_K
    const ALLOW: u32 = 0x7fff_0000;
    const KILL: u32 = 0x8000_0000;
    /// Refused with "operation not permitted" (EPERM).
    const REFUSE: u32 = 0x0005_0000 | 1;
    // Where things are in the call's data (struct seccomp_data), little-endian.
    const NR: u32 = 0;
    const ARCH: u32 = 4;
    const ARG0: u32 = 16;

    #[cfg(target_arch = "x86_64")]
    mod nr {
        pub const ARCH: u32 = 0xc000_003e;
        pub const SOCKET: u32 = 41;
        pub const EXECVE: u32 = 59;
        pub const EXECVEAT: u32 = 322;
        pub const PTRACE: u32 = 101;
        pub const SECCOMP: i64 = 317;
        /// Calls a decoder gone wrong would use to reach past the filter or
        /// into other processes: io_uring (its own sockets, never through
        /// socket()), other processes' memory and descriptors, BPF programs,
        /// userfaultfd, performance counters.
        pub const REFUSED: [u32; 9] = [425, 426, 427, 310, 311, 438, 321, 323, 298];
    }
    #[cfg(target_arch = "aarch64")]
    mod nr {
        pub const ARCH: u32 = 0xc000_00b7;
        pub const SOCKET: u32 = 198;
        pub const EXECVE: u32 = 221;
        pub const EXECVEAT: u32 = 281;
        pub const PTRACE: u32 = 117;
        pub const SECCOMP: i64 = 277;
        /// As on x86-64, by the generic numbers: io_uring_setup, _enter,
        /// _register; process_vm_readv, _writev; pidfd_getfd; bpf;
        /// userfaultfd; perf_event_open.
        pub const REFUSED: [u32; 9] = [425, 426, 427, 270, 271, 438, 280, 282, 241];
    }

    /// The socket families refused: IPv4, IPv6, netlink, packet.
    const FAMILIES: [u32; 4] = [2, 10, 16, 17];

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn program() -> Vec<Filter> {
        let f = |code, jt, jf, k| Filter { code, jt, jf, k };
        let mut p = vec![
            // Another processor's calls (a 32-bit call on a 64-bit kernel) are not ours.
            f(LOAD, 0, 0, ARCH),
            f(JEQ, 1, 0, nr::ARCH),
            f(RET, 0, 0, KILL),
            f(LOAD, 0, 0, NR),
            // The x32 calls (numbers from 0x40000000) would pass the checks below.
            f(JGE, 0, 1, 0x4000_0000),
            f(RET, 0, 0, REFUSE),
        ];
        for call in [nr::EXECVE, nr::EXECVEAT, nr::PTRACE].into_iter().chain(nr::REFUSED) {
            p.push(f(JEQ, 0, 1, call));
            p.push(f(RET, 0, 0, REFUSE));
        }
        // socket(family, ...): refused for the families above.
        p.push(f(JEQ, 1, 0, nr::SOCKET));
        p.push(f(RET, 0, 0, ALLOW));
        p.push(f(LOAD, 0, 0, ARG0));
        for family in FAMILIES {
            p.push(f(JEQ, 0, 1, family));
            p.push(f(RET, 0, 0, REFUSE));
        }
        p.push(f(RET, 0, 0, ALLOW));
        p
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    pub fn calls() -> Result<(), String> {
        const SECCOMP_SET_MODE_FILTER: u32 = 1;
        const SECCOMP_FILTER_FLAG_TSYNC: u32 = 1;
        let filter = program();
        let prog = Program { len: filter.len() as u16, filter: filter.as_ptr() };
        // SAFETY: plain numbers; then a valid program that lives through
        // the call (the kernel copies it), set on every thread.
        let ok = unsafe {
            prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && syscall(nr::SECCOMP, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &prog as *const Program)
                    == 0
        };
        if ok {
            Ok(())
        } else {
            Err(format!("the system call filter could not be set: {}", std::io::Error::last_os_error()))
        }
    }

    /// A processor the filter is not written for: nothing set (said by the caller).
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub fn calls() -> Result<(), String> {
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn nothing_of_the_persons_but_the_helpers_registry() {
            let all = rules(Some("/home/a".into()), Some("/run/user/1000".into()), None);
            let of = |p: &str| all.iter().find(|(q, _)| q == Path::new(p)).map(|(_, r)| *r);
            assert_eq!(of("/home/a"), None, "the home itself is never opened");
            assert_eq!(of("/tmp"), None);
            let cache = of("/home/a/.cache/vergence-gstreamer").expect("the helpers' registry");
            assert!(cache & WRITE_FILE != 0 && cache & MAKE_REG != 0);
            // The person's own registry, which every other GStreamer program reads, is not opened.
            assert_eq!(of("/home/a/.cache/gstreamer-1.0"), None);
            assert_eq!(of("/usr").map(|r| r & WRITE_FILE), Some(0), "the system is read, never written");
            assert!(of("/usr").is_some_and(|r| r & EXECUTE != 0), "plugins are loaded from it");
            // The runtime directory is read (its sockets are connected to), never changed.
            let run = of("/run/user/1000").expect("the runtime directory");
            assert!(run & READ_FILE != 0 && run & (WRITE_FILE | MAKE_REG | REMOVE_FILE | TRUNCATE) == 0);
            // Drives are mounted under /run/media: no rule holds them, or /run whole.
            let drive = Path::new("/run/media/a/STICK/private.txt");
            assert!(!all.iter().any(|(p, _)| drive.starts_with(p)), "a mounted drive can be read");
            assert!(of("/run/udev").is_some(), "what udev knows of the devices");
            // Every rule under the home is one of the few named, none writable but the cache.
            for (p, r) in all.iter().filter(|(p, _)| p.starts_with("/home/a")) {
                let cache = p.ends_with(".cache/vergence-gstreamer");
                assert_eq!(r & WRITE_FILE != 0, cache, "{}", p.display());
            }
            // With the caches elsewhere, the registry follows.
            let moved = rules(Some("/home/a".into()), None, Some("/var/tmp/c".into()));
            assert!(moved.iter().any(|(p, _)| p == Path::new("/var/tmp/c/vergence-gstreamer")));
        }

        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        #[test]
        fn the_filter_is_well_formed() {
            let p = program();
            // Every jump lands inside the program, and it ends by answering.
            for (i, f) in p.iter().enumerate() {
                if f.code == JEQ || f.code == JGE {
                    assert!(i + 1 + (f.jt.max(f.jf) as usize) < p.len(), "jump {i}");
                }
            }
            assert_eq!(p.last().map(|f| (f.code, f.k)), Some((RET, ALLOW)));
            assert_eq!(
                p.iter().filter(|f| f.code == RET && f.k == REFUSE).count(),
                1 + 3 + nr::REFUSED.len() + FAMILIES.len()
            );
        }
    }
}

/// Shuts the person's files off (see the top of this file). Once GStreamer
/// and the plugins that look for devices have loaded, while the helper has
/// one thread.
pub fn files() -> Result<Files, String> {
    #[cfg(target_os = "linux")]
    return linux::files();
    #[cfg(not(target_os = "linux"))]
    Ok(Files::None)
}

/// Shuts the network and other programs off. Once GStreamer has started.
pub fn calls() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::calls();
    #[cfg(not(target_os = "linux"))]
    Ok(())
}
