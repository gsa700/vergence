//! Waiting for a child to end without reaping it, so its process id stays ours until the
//! one who may kill it has decided (vergence-decode's watchman): a kill(2) by pid after std's `Child::wait`
//! has reaped the child could reach another process given the same number.

/// Blocks until our child `pid` has ended, leaving it unreaped (`waitid` with `WNOWAIT`):
/// a zombie whose pid no other process can take until `Child::wait` reaps it. False if it
/// could not be waited for this way (then the caller goes on as before).
pub(crate) fn ended_unreaped(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    mod c {
        pub const P_PID: i32 = 1;
        pub const WEXITED: i32 = 4;
        pub const WNOWAIT: i32 = 0x0100_0000;
        pub type Id = u32;
    }
    #[cfg(target_os = "freebsd")]
    mod c {
        pub const P_PID: i32 = 0;
        pub const WEXITED: i32 = 16;
        pub const WNOWAIT: i32 = 8;
        pub type Id = i64;
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        unsafe extern "C" {
            fn waitid(idtype: i32, id: c::Id, info: *mut u64, options: i32) -> i32;
        }
        // siginfo_t: 128 bytes on Linux, less on FreeBSD; aligned as it wants.
        let mut info = [0u64; 32];
        loop {
            // SAFETY: waitid(2) on our own child, into a buffer larger than siginfo_t.
            let r = unsafe { waitid(c::P_PID, pid as c::Id, info.as_mut_ptr(), c::WEXITED | c::WNOWAIT) };
            if r == 0 {
                return true;
            }
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return false;
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = pid;
        false
    }
}

/// kill(2) with signal 9 on our child `pid`, which the caller knows is not reaped yet.
pub(crate) fn kill_unreaped(pid: u32) {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // SAFETY: kill(2) on our own unreaped child; no memory passed.
    unsafe { kill(pid as i32, 9) };
}

#[cfg(test)]
mod tests {
    /// A child that has ended is found ended and is still there to reap: its exit status
    /// is read afterwards as it was.
    #[test]
    fn ended_but_not_reaped() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = std::process::Command::new("sh").args(["-c", "exit 7"]).spawn().unwrap();
        assert!(super::ended_unreaped(child.id()));
        // Still ours: a signal to it is no error (a zombie takes it and ignores it).
        super::kill_unreaped(child.id());
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(7), "{status:?} (signal {:?})", status.signal());
    }
}
