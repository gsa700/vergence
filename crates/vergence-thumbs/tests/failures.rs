//! Which failures are marked in the cache: a file that is no picture is, a
//! decoder that ran out of time is not (the machine was busy; the picture is
//! as good as before).
//!
//! The decoder is looked for beside the program that asks for it, so this
//! test copies itself into a folder and runs there, beside scripts that stand
//! in for the decoder.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const DIR: &str = "VERGENCE_THUMBS_TEST_DIR";

#[test]
fn only_what_the_file_is_to_blame_for_is_marked() {
    if let Some(dir) = std::env::var_os(DIR) {
        return fails_in_each_way(&PathBuf::from(dir));
    }
    let dir = std::env::temp_dir().join(format!("vergence-thumbs-failures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), dir.join("test")).unwrap();
    let ran = std::process::Command::new(dir.join("test"))
        .args(["--exact", "only_what_the_file_is_to_blame_for_is_marked", "--nocapture"])
        .env(DIR, &dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .status()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ran.success());
}

fn fails_in_each_way(dir: &Path) {
    let decoder = |script: &str| {
        let p = dir.join("vergence-decode");
        let _ = std::fs::remove_file(&p);
        std::fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let marks = || std::fs::read_dir(dir.join("cache/thumbnails/fail/vergence")).map_or(0, |d| d.count());
    let pic = dir.join("p.jpg");
    std::fs::write(&pic, b"\xFF\xD8\xFF\xE0 as far as anyone can tell").unwrap();

    decoder("exec sleep 60");
    assert!(vergence_thumbs::get(&pic).is_none());
    assert_eq!(marks(), 0, "out of time: tried again another day");

    // A program that cannot be started (its interpreter is not there).
    let p = dir.join("vergence-decode");
    std::fs::write(&p, "#!/nonexistent/interpreter\n").unwrap();
    assert!(vergence_thumbs::get(&pic).is_none());
    assert_eq!(marks(), 0, "the decoder did not start: tried again another day");

    decoder("echo 'not a picture' >&2; exit 1");
    assert!(vergence_thumbs::get(&pic).is_none());
    assert_eq!(marks(), 1, "refused: marked until it changes");
}
