// Whether anyone can be asked at the computer's own screen. What is the same
// for everyone here (the time zone, the keyboard's layout) takes a yes at
// vdm's prompt, and vdm shows that only on a session at the computer: one made
// for Remote, with no monitor, has none. The pages say so before a choice is
// made. It decides nothing: vdm refuses by itself.

use std::os::unix::net::UnixStream;
use std::sync::OnceLock;

pub const ONLY_THERE: &str = "This can only be changed at the computer itself, not over Remote.";

/// This session has no screen of its own. Asked of the server that has the
/// session's bus, by its command line: a variable in the environment would
/// outlive its session in a shell that runs on.
pub fn over_remote() -> bool {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        vergence_protocol::socket_path()
            .and_then(|p| UnixStream::connect(p).ok())
            .and_then(|s| vergence_protocol::sock::peer_pid(&s))
            .is_some_and(|pid| vergence_sysinfo::procs::details(pid).args.iter().any(|a| a == "--monitorless"))
    })
}
