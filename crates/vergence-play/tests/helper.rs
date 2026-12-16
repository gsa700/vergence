//! The helper on a real file: a short clip made here by GStreamer's own
//! tools, opened, played to its end and sought in, with no sound made.
//! Skipped (and says so) where GStreamer, or what makes the clip, is not
//! installed: the helper plays what the system can.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use vergence_play::{Ask, State, Video};

/// A second of video (160 by 120, 30 pictures) and sound in WebM, or None
/// where this system cannot make one.
fn clip(dir: &Path) -> Option<PathBuf> {
    for element in ["videotestsrc", "audiotestsrc", "vp8enc", "vorbisenc", "webmmux", "playbin", "appsink"] {
        let found = Command::new("gst-inspect-1.0").args(["--exists", element]).status();
        if !found.is_ok_and(|s| s.success()) {
            eprintln!("skipped: GStreamer has no {element}");
            return None;
        }
    }
    let path = dir.join("clip.webm");
    let made = Command::new("gst-launch-1.0")
        .args(["-q", "webmmux", "name=m", "!", "filesink"])
        .arg(format!("location={}", path.display()))
        .args("videotestsrc num-buffers=30 ! video/x-raw,width=160,height=120,framerate=30/1 ! vp8enc ! m.".split(' '))
        .args("audiotestsrc num-buffers=44 ! audio/x-raw,rate=44100 ! vorbisenc ! m.".split(' '))
        .status();
    made.is_ok_and(|s| s.success()).then_some(path)
}

/// Waits until the state is as asked, or fails with what it was.
fn until(video: &Video, what: &str, seconds: u64, is: impl Fn(&State) -> bool) -> State {
    let start = Instant::now();
    loop {
        let s = video.state().clone();
        if is(&s) {
            return s;
        }
        assert!(start.elapsed() < Duration::from_secs(seconds), "never {what}: {s:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_clip_is_opened_played_to_its_end_and_sought_in() {
    let dir = std::env::temp_dir().join(format!("vergence-play-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let Some(path) = clip(&dir) else { return };
    // SAFETY: the only test in this program; nothing else reads the
    // environment while it is set. The helper it starts makes no sound.
    unsafe { std::env::set_var("VERGENCE_SOUND_OFF", "pace") };
    let helper = Path::new(env!("CARGO_BIN_EXE_vergence-play"));

    let mut video = Video::open_with(helper, &path, || {}).expect("the helper starts");
    let s = until(&video, "ready", 20, |s| s.ready || s.failed.is_some());
    assert_eq!(s.failed, None);
    assert!(!s.subtitles, "no subtitles of its own, none beside it");
    assert_eq!(s.video, Some((160, 120)));
    assert!(s.seekable);
    let length = s.duration.expect("a length");
    assert!((900_000_000..1_300_000_000).contains(&length), "{length}");
    assert!(!s.playing);

    // Played to its end at the real rate: about a second, every picture shown.
    let start = Instant::now();
    video.ask(Ask::Play);
    let s = until(&video, "at its end", 20, |s| s.ended);
    assert!(start.elapsed() >= Duration::from_millis(700), "played too fast: {:?}", start.elapsed());
    assert!(s.pictures >= 25, "{} pictures", s.pictures);

    // Sought to its middle, paused: it rests there, on a picture of its own.
    video.ask(Ask::Seek { ns: length / 2, exact: true });
    let s = until(&video, "at its middle", 20, |n| n.pictures > s.pictures && n.at.abs_diff(length / 2) < 100_000_000);
    assert!(!s.playing && !s.ended);

    // With a subtitle file beside it under its name: found, handed over, told.
    std::fs::write(dir.join("clip.srt"), "1\n00:00:00,000 --> 00:00:01,000\nWords under the picture\n").unwrap();
    let with = Video::open_with(helper, &path, || {}).expect("the helper starts");
    let s = until(&with, "ready", 20, |s| s.ready || s.failed.is_some());
    assert_eq!(s.failed, None);
    assert!(s.subtitles, "the subtitles beside it");
    drop(with);

    // A file that is no video: said, not played.
    let not = dir.join("not-a-video.webm");
    std::fs::write(&not, b"this is not a video").unwrap();
    let broken = Video::open_with(helper, &not, || {}).expect("the helper starts");
    let s = until(&broken, "refused", 20, |s| s.failed.is_some());
    assert!(!s.ready && s.trouble().is_some());

    // Let go of, a helper goes, and is not left behind as a dead process.
    let pids = [video.pid(), broken.pid()];
    drop(video);
    drop(broken);
    let start = Instant::now();
    while pids.iter().any(|p| Path::new(&format!("/proc/{p}")).exists()) {
        assert!(start.elapsed() < Duration::from_secs(10), "a helper stayed");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The helper confined as for playing (`--probe`): where the kernel has
/// Landlock, a file of the person's is refused; everywhere on Linux, an
/// internet socket and another program are.
#[cfg(target_os = "linux")]
#[test]
fn a_confined_helper_cannot_open_files_reach_the_network_or_start_programs() {
    if !Command::new("gst-inspect-1.0").arg("--version").status().is_ok_and(|s| s.success()) {
        eprintln!("skipped: GStreamer is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("vergence-play-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, b"the person's own").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vergence-play"))
        .arg("--probe")
        .arg(&secret)
        .output()
        .expect("the helper runs");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{said} {}", String::from_utf8_lossy(&out.stderr));
    assert!(said.contains("socket refused"), "{said}");
    assert!(said.contains("program refused"), "{said}");
    if said.contains("landlock yes") {
        assert!(said.contains("file refused"), "{said}");
    } else {
        eprintln!("this kernel has no Landlock: the file was not shut off ({})", said.replace('\n', ", "));
    }
}
