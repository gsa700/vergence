//! The keeper as a terminal meets it: a shell outlives its terminal's
//! connection and comes back with its output, a hang-up ends it, and the end
//! of the session ends the keeper and its shells.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vergence_term_keeper as keep;

/// Reads from `r` until `want` has come (or five seconds pass).
fn read_until(r: &mut impl Read, want: &str) -> String {
    let mut all = Vec::new();
    let mut buf = [0u8; 4096];
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => all.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
        if String::from_utf8_lossy(&all).contains(want) {
            break;
        }
    }
    String::from_utf8_lossy(&all).into_owned()
}

fn alive(pid: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // A zombie still answers; /proc says which (Linux), else signal 0.
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => (unsafe { kill(pid as i32, 0) }) == 0,
    }
}

fn wait_for(mut what: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if what() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn a_shell_outlives_its_terminal_and_ends_with_the_session() {
    // A session of the test's own: a runtime directory, and a stand-in for
    // the launcher whose end is the session's end.
    let dir = std::env::temp_dir().join(format!("vergence-keeper-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    // The keeper starts only for the session launcher: a stand-in by that name.
    let launcher = dir.join("vergence-session");
    std::fs::write(&launcher, "sleep 60\n").unwrap();
    let mut session = Command::new("/bin/sh").arg(&launcher).spawn().unwrap();
    // SAFETY: this test is the only one in its binary; nothing reads the
    // environment on another thread while it is set.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        std::env::set_var(keep::SESSION_ENV, session.id().to_string());
        // A user keeper of the person at the machine (Keep shells running
        // after logging out) would be asked first: this test's has its own.
        std::env::set_var(keep::TMPDIR_ENV, &dir);
        // Only the installed Terminal may ask; this test asks instead (debug builds only).
        std::env::set_var("VERGENCE_TERM_KEEPER_CLIENT", std::env::current_exe().unwrap());
    }
    let mut keeper = Command::new(env!("CARGO_BIN_EXE_vergence-term-keeper")).stdin(Stdio::null()).spawn().unwrap();
    let path = keep::socket_path().unwrap();
    assert!(wait_for(|| path.exists()), "the keeper made its socket");

    // A shell, and its output through the keeper.
    let env = vec![("PATH".to_string(), std::env::var("PATH").unwrap_or_default()), ("PS1".into(), "$ ".into())];
    let k = keep::open("/bin/sh", &[], 80, 24, None, &env).unwrap();
    let (id, pid) = (k.id, k.pid);
    let mut m = k.master.try_clone().unwrap();
    m.write_all(b"echo first-$((40+2))\n").unwrap();
    let mut conn = k.conn.try_clone().unwrap();
    conn.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    assert!(read_until(&mut conn, "first-42").contains("first-42"));

    // The terminal goes without hanging up (a restart): the shell runs on,
    // still read by the keeper.
    drop((k, m, conn));
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(pid), "the shell outlived its terminal");
    assert_eq!(keep::list(), vec![keep::Listed { id, pid, attached: false }]);

    // A terminal attaches again: the same shell, its old output first, and it
    // still answers.
    let k = keep::attach(id, 100, 30).unwrap().expect("the shell is still there");
    assert_eq!((k.id, k.pid), (id, pid));
    assert!(k.replay > 0, "output from before came first");
    let mut conn = k.conn.try_clone().unwrap();
    conn.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut m = k.master.try_clone().unwrap();
    m.write_all(b"echo second-$((40+3))\n").unwrap();
    let seen = read_until(&mut conn, "second-43");
    assert!(seen.contains("first-42") && seen.contains("second-43"), "{seen}");
    assert!(keep::list()[0].attached);
    // Never handed to a second terminal while this one holds it.
    assert!(keep::attach(id, 80, 24).is_err(), "a held shell is not handed over");

    // The user closes the tab: the shell ends, and so does its connection.
    k.hang_up();
    assert!(wait_for(|| !alive(pid)), "a hang-up ended the shell");
    assert!(keep::attach(id, 80, 24).unwrap().is_none(), "a shell that ended is gone");
    drop((k, m, conn));

    // A second shell, then the session ends: the keeper ends it and goes.
    let k = keep::open("/bin/sh", &[], 80, 24, None, &env).unwrap();
    let pid2 = k.pid;
    drop(k);
    session.kill().unwrap();
    session.wait().unwrap();
    let ended = wait_for(|| keeper.try_wait().ok().flatten().is_some());
    if !ended {
        let _ = keeper.kill();
    }
    assert!(ended, "the keeper ended with the session");
    assert!(wait_for(|| !alive(pid2)), "and its shells with it");
    assert!(!path.exists(), "its socket is gone");
    let _ = std::fs::remove_dir_all(&dir);
}
