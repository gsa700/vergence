//! vdm-bluetooth: BlueZ asked on behalf of the people at the machine
//! (vergence_bluetooth::helper). Root's; started and kept by vdm.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;

fn main() {
    unsafe extern "C" {
        fn getuid() -> u32;
        fn getppid() -> i32;
        #[cfg(target_os = "linux")]
        fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
    }
    // SAFETY: getuid has no preconditions.
    if unsafe { getuid() } != 0 {
        eprintln!("vdm-bluetooth: runs as root (vdm starts it)");
        std::process::exit(2);
    }
    // vdm's child: when vdm goes, so does this (a vdm started again starts its
    // own). The kernel ends it then (PR_SET_PDEATHSIG 1, SIGTERM 15), so it
    // need not wake to look; a vdm gone before that took hold is seen here.
    // SAFETY: getppid has no preconditions; prctl with an option that takes one number.
    let parent = unsafe { getppid() };
    #[cfg(target_os = "linux")]
    unsafe {
        prctl(1, 15, 0, 0, 0);
    }
    // SAFETY: as above.
    if unsafe { getppid() } != parent {
        std::process::exit(0);
    }
    let path = vergence_dm::paths::BLUETOOTH_SOCKET;
    // Left by a run before: nobody's now.
    let _ = std::fs::remove_file(path);
    let listener = match UnixListener::bind(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("vdm-bluetooth: {path}: {e}");
            std::process::exit(1);
        }
    };
    // Any account may connect; who it is decides (helper.rs).
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666)) {
        eprintln!("vdm-bluetooth: {path}: {e}");
        std::process::exit(1);
    }
    // Root may; anyone else only with a session at the machine, on vdm's word
    // (no word, a vdm from before it knew the line among the reasons, is no).
    let at_machine = |uid: u32| uid == 0 || vergence_dm::bluetooth::at_machine(uid) == Ok(true);
    let e = vergence_bluetooth::helper::serve(listener, at_machine, |commands, events| {
        vergence_bluetooth::run(commands, events)
    });
    eprintln!("vdm-bluetooth: {path}: {e}");
    std::process::exit(1);
}
