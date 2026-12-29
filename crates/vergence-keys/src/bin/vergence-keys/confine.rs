//! The service shut in, once it has its two descriptors and before it reads a
//! password: no files but the store's folder (Landlock), no new sockets, no
//! programs, no other process's memory (seccomp). A hole in what reads a store
//! file then reaches nothing else of the person's, and sends nothing anywhere.

use std::path::Path;

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
pub fn enter(folder: &Path) -> std::io::Result<()> {
    use std::ffi::{c_int, c_long};
    use std::io::Error;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    unsafe extern "C" {
        fn syscall(n: c_long, ...) -> c_long;
        fn prctl(option: c_int, a: u64, b: u64, c: u64, d: u64) -> c_int;
    }
    const NO_NEW_PRIVS: c_int = 38;
    // The same numbers on both processors.
    const CREATE_RULESET: c_long = 444;
    const ADD_RULE: c_long = 445;
    const RESTRICT_SELF: c_long = 446;

    // SAFETY: plain numbers.
    if unsafe { prctl(NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: asks for the version alone.
    let version = unsafe { syscall(CREATE_RULESET, std::ptr::null::<u8>(), 0usize, 1u32) };
    // A kernel without Landlock: the filter below still holds.
    if version >= 1 {
        // Every right over files up to version 3; the folder gets them back but
        // for running programs and making devices, sockets, pipes and links.
        let handled: u64 = match version {
            1 => (1 << 13) - 1,
            2 => (1 << 14) - 1,
            _ => (1 << 15) - 1,
        };
        const EXECUTE: u64 = 1;
        const MAKE_ODD: u64 = 1 << 6 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 12;
        #[repr(C, packed)]
        struct Beneath {
            rights: u64,
            fd: c_int,
        }
        let place = std::fs::File::open(folder)?;
        let rule = Beneath { rights: handled & !(EXECUTE | MAKE_ODD), fd: place.as_raw_fd() };
        // SAFETY: a rule set of one 64-bit field, the size said; then one valid
        // rule; every result is checked, and the set's descriptor closed.
        unsafe {
            let set = syscall(CREATE_RULESET, &raw const handled, 8usize, 0u32) as c_int;
            if set < 0 {
                return Err(Error::last_os_error());
            }
            let set = OwnedFd::from_raw_fd(set);
            if syscall(ADD_RULE, set.as_raw_fd(), 1 as c_int, &raw const rule, 0u32) != 0
                || syscall(RESTRICT_SELF, set.as_raw_fd(), 0u32) != 0
            {
                return Err(Error::last_os_error());
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    mod nr {
        pub const ARCH: u32 = 0xc000_003e;
        pub const SECCOMP: i64 = 317;
        /// socket, socketpair, connect, bind; execve, execveat; ptrace,
        /// process_vm_readv, process_vm_writev, pidfd_getfd; io_uring's three;
        /// bpf, userfaultfd, perf_event_open.
        pub const REFUSED: [u32; 16] = [41, 53, 42, 49, 59, 322, 101, 310, 311, 438, 425, 426, 427, 321, 323, 298];
    }
    #[cfg(target_arch = "aarch64")]
    mod nr {
        pub const ARCH: u32 = 0xc000_00b7;
        pub const SECCOMP: i64 = 277;
        /// As on x86-64.
        pub const REFUSED: [u32; 16] = [198, 199, 203, 200, 221, 281, 117, 270, 271, 438, 425, 426, 427, 280, 282, 241];
    }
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
    const LOAD: u16 = 0x20;
    const EQUAL: u16 = 0x15;
    const AT_LEAST: u16 = 0x35;
    const ANSWER: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const KILL: u32 = 0x8000_0000;
    const REFUSE: u32 = 0x0005_0000 | 1; // EPERM
    let f = |code, jt, jf, k| Filter { code, jt, jf, k };
    // The processor's own calls alone, not its 32-bit or x32 ones.
    let mut p = vec![
        f(LOAD, 0, 0, 4),
        f(EQUAL, 1, 0, nr::ARCH),
        f(ANSWER, 0, 0, KILL),
        f(LOAD, 0, 0, 0),
        f(AT_LEAST, 0, 1, 0x4000_0000),
        f(ANSWER, 0, 0, KILL),
    ];
    for call in nr::REFUSED {
        p.push(f(EQUAL, 0, 1, call));
        p.push(f(ANSWER, 0, 0, REFUSE));
    }
    p.push(f(ANSWER, 0, 0, ALLOW));
    let program = Program { len: p.len() as u16, filter: p.as_ptr() };
    // SAFETY: a valid program that outlives the call; set on every thread.
    if unsafe { syscall(nr::SECCOMP, 1u32, 1u32, &raw const program) } != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// Nothing is shut off here yet.
#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
pub fn enter(_folder: &Path) -> std::io::Result<()> {
    Ok(())
}
