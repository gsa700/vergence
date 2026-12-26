//! Sound files played through Hymie's real helper with no sound made. At a
//! damaged frame the playing stops and says so, does not try the same frame
//! again without end, and goes on past it when asked. An output that fails is
//! opened again once; one that fails every time stops the playing in its place.
//!
//! The helper is looked for beside the program that asks for it, so each test
//! copies itself and the helper cargo built into a folder and runs there.
//! Skipped (and says so) where the helper is not built (`cargo test
//! --workspace`, or `cargo build -p vergence-hymie` first).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use vergence_play::listen::{Ask, Listen};

const DIR: &str = "VERGENCE_LISTEN_TEST_DIR";

/// Runs the test `name` again beside the helper, where it is given that folder.
fn beside_the_helper(name: &str, test: fn(&Path)) {
    if let Some(dir) = std::env::var_os(DIR) {
        return test(&PathBuf::from(dir));
    }
    let me = std::env::current_exe().unwrap();
    // target/debug/deps/listen-..., the helper two folders up.
    let helper = me.parent().and_then(Path::parent).unwrap().join("vergence-hymie");
    if !helper.is_file() {
        eprintln!("skipped: {} is not built", helper.display());
        return;
    }
    let dir = std::env::temp_dir().join(format!("vergence-listen-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&me, dir.join("listen")).unwrap();
    std::fs::copy(&helper, dir.join("vergence-hymie")).unwrap();
    let ran = Command::new(dir.join("listen"))
        .args(["--exact", name, "--nocapture"])
        .env(DIR, &dir)
        .env("VERGENCE_SOUND_OFF", "pace")
        .status()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ran.success());
}

#[test]
fn a_damaged_frame_stops_the_playing() {
    beside_the_helper("a_damaged_frame_stops_the_playing", plays_up_to_the_damage);
}

#[test]
fn a_passing_failure_of_the_output_is_forgotten() {
    beside_the_helper("a_passing_failure_of_the_output_is_forgotten", plays_once_there_is_an_output);
}

#[test]
fn an_output_that_takes_nothing_stops_the_playing() {
    beside_the_helper("an_output_that_takes_nothing_stops_the_playing", stops_at_a_dead_output);
}

#[test]
fn an_output_lost_once_is_opened_again() {
    beside_the_helper("an_output_lost_once_is_opened_again", goes_on_in_a_new_output);
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../vergence-hymie/fixtures/tone16.flac")
}

fn until(what: &str, is: &dyn Fn() -> bool) {
    let since = Instant::now();
    while !is() {
        assert!(since.elapsed() < Duration::from_secs(20), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// An output that takes `good` writes and refuses the rest, the frames taken counted.
struct Takes {
    rate: u32,
    channels: u32,
    good: usize,
    frames: Arc<AtomicU64>,
}

impl vergence_sound::Stream for Takes {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u32 {
        self.channels
    }
    fn write(&mut self, samples: &[i16]) -> std::io::Result<()> {
        self.good = self.good.checked_sub(1).ok_or_else(|| std::io::Error::other("the output is gone"))?;
        self.frames.fetch_add(samples.len() as u64 / self.channels as u64, Ordering::Relaxed);
        Ok(())
    }
}

/// The worker for the fixture, playing to outputs that take as many writes as
/// `good` says of each (the first, the second...; None: it does not open).
fn listen_on(good: fn(usize) -> Option<usize>) -> (Listen, Arc<AtomicUsize>, Arc<AtomicU64>) {
    let (opened, frames) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicU64::new(0)));
    let (o, f) = (opened.clone(), frames.clone());
    let output = Box::new(move |rate, channels| {
        let good = good(o.fetch_add(1, Ordering::Relaxed)).ok_or_else(|| std::io::Error::other("no output"))?;
        Ok(Box::new(Takes { rate, channels, good, frames: f.clone() }) as Box<dyn vergence_sound::Stream>)
    });
    (Listen::start_on(fixture(), 0, None, output), opened, frames)
}

fn plays_once_there_is_an_output(_: &Path) {
    let (l, _, _) = listen_on(|n| (n > 0).then_some(usize::MAX));
    let state = || l.state.lock().unwrap_or_else(|e| e.into_inner());
    l.ask(Ask::Play);
    until("said there is no output", &|| state().error.is_some());
    assert!(!state().playing);
    l.ask(Ask::Play);
    until("played to the end", &|| state().ended);
    assert_eq!(state().error, None, "it plays: no error any more");
}

fn stops_at_a_dead_output(_: &Path) {
    let (l, opened, frames) = listen_on(|_| Some(0));
    let state = || l.state.lock().unwrap_or_else(|e| e.into_inner());
    l.ask(Ask::Play);
    until("stopped", &|| state().ended || state().error.is_some());
    assert!(!state().ended, "it did not run through the file unheard");
    assert!(state().error.as_ref().is_some_and(|e| e.contains("No sound output")), "{:?}", state().error);
    assert!(!state().playing);
    assert_eq!((state().at, frames.load(Ordering::Relaxed)), (0, 0), "still where it was");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(opened.load(Ordering::Relaxed), 2, "opened once more, then not again by itself");
}

fn goes_on_in_a_new_output(_: &Path) {
    let (l, opened, frames) = listen_on(|n| Some(if n == 0 { 3 } else { usize::MAX }));
    let state = || l.state.lock().unwrap_or_else(|e| e.into_inner());
    l.ask(Ask::Play);
    until("played to the end", &|| state().ended);
    assert_eq!((state().error.clone(), opened.load(Ordering::Relaxed)), (None, 2));
    let length = state().info.as_ref().unwrap().frames;
    assert_eq!(frames.load(Ordering::Relaxed), length, "what the lost output refused is played in the new one");
}

fn plays_up_to_the_damage(dir: &Path) {
    let mut flac = std::fs::read(fixture()).unwrap();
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
    assert_eq!(state().error, None, "no error once it plays again");
    until("stopped at the damage again", &|| state().error.is_some());
    // Past it, the rest plays to the end.
    let length = state().info.as_ref().unwrap().frames;
    l.ask(Ask::Seek(length * 14 / 15));
    until("gone past the damage", &|| state().at == length * 14 / 15);
    assert_eq!(state().error, None, "no error past the damage");
    l.ask(Ask::Play);
    until("played to the end", &|| state().ended);
    assert_eq!(state().error, None);
}
