//! A sound file with a damaged frame, played through Hymie's real helper with
//! no sound made: the playing stops at the damage and says so, and does not
//! try the same frame again without end.
//!
//! The helper is looked for beside the program that asks for it, so this test
//! copies itself and the helper cargo built into a folder and runs there.
//! Skipped (and says so) where the helper is not built (`cargo test
//! --workspace`, or `cargo build -p vergence-hymie` first).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use vergence_play::listen::{Ask, Listen};

const DIR: &str = "VERGENCE_LISTEN_TEST_DIR";

#[test]
fn a_damaged_frame_stops_the_playing() {
    if let Some(dir) = std::env::var_os(DIR) {
        return plays_up_to_the_damage(&PathBuf::from(dir));
    }
    let me = std::env::current_exe().unwrap();
    // target/debug/deps/listen-..., the helper two folders up.
    let helper = me.parent().and_then(Path::parent).unwrap().join("vergence-hymie");
    if !helper.is_file() {
        eprintln!("skipped: {} is not built", helper.display());
        return;
    }
    let dir = std::env::temp_dir().join(format!("vergence-listen-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&me, dir.join("listen")).unwrap();
    std::fs::copy(&helper, dir.join("vergence-hymie")).unwrap();
    let ran = Command::new(dir.join("listen"))
        .args(["--exact", "a_damaged_frame_stops_the_playing", "--nocapture"])
        .env(DIR, &dir)
        .env("VERGENCE_SOUND_OFF", "pace")
        .status()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ran.success());
}

fn plays_up_to_the_damage(dir: &Path) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vergence-hymie/fixtures/tone16.flac");
    let mut flac = std::fs::read(fixture).unwrap();
    // One byte inside a late frame: its header is whole, its check sum is not.
    let at = flac.len() * 3 / 4;
    flac[at] ^= 0x55;
    let mut track = vergence_hymie::open(flac.clone()).unwrap();
    let mut piece = vec![0.0; 4096 * track.channels() as usize];
    let end = loop {
        match track.read(&mut piece) {
            Ok(0) => break Ok(()),
            Ok(_) => {}
            Err(e) => break Err(e),
        }
    };
    assert!(end.is_err(), "the damage is found while decoding");
    let path = dir.join("damaged.flac");
    std::fs::write(&path, flac).unwrap();

    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let wake = Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    });
    let l = Listen::start(path, 0, Some(wake), "test");
    let state = || l.state.lock().unwrap_or_else(|e| e.into_inner());
    let until = |what: &str, is: &dyn Fn() -> bool| {
        let since = Instant::now();
        while !is() {
            assert!(since.elapsed() < Duration::from_secs(20), "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    l.ask(Ask::Play);
    until("said the file is damaged", &|| state().error.is_some());
    let rests = || {
        std::thread::sleep(Duration::from_millis(300));
        let before = wakes.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(700));
        let woken = wakes.load(Ordering::Relaxed) - before;
        assert_eq!(woken, 0, "the window is not woken again and again");
        assert!(!state().playing, "paused at the damage");
    };
    rests();
    // Play pressed there: tried once more, and at rest again.
    l.ask(Ask::Play);
    rests();
    // The part before the damage still plays.
    l.ask(Ask::Seek(0));
    l.ask(Ask::Play);
    until("played from the start again", &|| state().playing && state().at > 0);
}
