//! The helper as the server uses it: shared pictures, a file opened for it,
//! pictures at uneven times (a still screen sends none), the end's time
//! later than the last picture's. Skipped where GStreamer, or any video
//! encoder, is not installed.

use std::ffi::{c_char, c_int, c_uint};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use vergence_record::proto::{self, Ask, Formats, Sound, Told};

unsafe extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}
const F_SETFD: c_int = 2;

fn told(out: &mut impl Read) -> Option<Told> {
    let (k, body) = proto::read_frame(out).ok()??;
    Told::decode(k, &body)
}

/// A picture: dark, with a light band where `at` says (it moves).
fn picture(w: u32, h: u32, at: u32) -> Vec<u8> {
    let mut p = vec![0x20u8; proto::slot_len(w, h)];
    for y in 0..h {
        for x in at..(at + 40).min(w) {
            let i = ((y * w + x) * 4) as usize;
            p[i..i + 3].copy_from_slice(&[0xe0, 0xc0, 0x40]);
        }
    }
    p
}

fn record(formats: Formats, sound: Sound) -> Option<(Told, Told, Vec<u8>, Option<String>)> {
    let (w, h) = (640u32, 400u32);
    let dir = std::env::temp_dir().join(format!("vergence-record-test-{}-{formats:?}-{sound:?}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.part");
    let file = std::fs::File::create(&path).unwrap();
    // SAFETY: a name and no flags; the descriptor is checked and owned.
    let mem = unsafe { memfd_create(c"frames".as_ptr(), 0) };
    assert!(mem >= 0);
    let mem = unsafe { OwnedFd::from_raw_fd(mem) };
    let shared = std::fs::File::from(mem);
    shared.set_len((proto::slot_len(w, h) * proto::SLOTS as usize) as u64).unwrap();
    let (file_fd, mem_fd) = (file.as_raw_fd(), shared.as_raw_fd());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vergence-record"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    // Tones for the sound, never this machine's microphone.
    cmd.env("VERGENCE_RECORD_TEST_SOUND", "1");
    // SAFETY: only dup2 and fcntl between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            for (from, to) in [(file_fd, 3), (mem_fd, 4)] {
                if dup2(from, to) < 0 || fcntl(to, F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = child.stdout.take().unwrap();
    proto::write(&mut input, &Ask::Start { width: w, height: h, formats, sound, rate: 0 }.encode()).unwrap();
    // Missing before Ready: a part the recording goes on without (the
    // sound). Missing and the end: GStreamer itself is not here (skipped).
    let mut missing = None;
    let ready = loop {
        match told(&mut out) {
            Some(Told::Missing(why)) => missing = Some(why),
            Some(t) => break t,
            None => {
                let _ = child.wait();
                eprintln!("skipped: {missing:?}");
                return None;
            }
        }
    };
    // GStreamer without an encoder (only its base plugins): nothing to
    // record with, as without GStreamer.
    if let Told::Failed(why) = &ready
        && why.starts_with("no video encoder is installed")
    {
        let _ = proto::write(&mut input, &Ask::Quit.encode());
        drop(input);
        let _ = child.wait();
        eprintln!("skipped: {why}");
        return None;
    }
    assert!(matches!(ready, Told::Ready { .. }), "{ready:?}");
    // Thirty pictures 1/60 s apart, a still second, ten more.
    let mut free = [true; proto::SLOTS as usize];
    let mut slot = 0u8;
    let times: Vec<u64> =
        (0..30u64).map(|i| i * 16_666_667).chain((0..10u64).map(|i| 1_500_000_000 + i * 16_666_667)).collect();
    for (n, ns) in times.iter().enumerate() {
        while !free[slot as usize] {
            match told(&mut out) {
                Some(Told::Taken { slot: s }) => free[s as usize] = true,
                other => panic!("waiting for a slot: {other:?}"),
            }
        }
        let p = picture(w, h, (n as u32 * 15) % w);
        use std::os::unix::fs::FileExt;
        shared.write_at(&p, proto::slot_offset(w, h, slot) as u64).unwrap();
        free[slot as usize] = false;
        proto::write(&mut input, &Ask::Frame { slot, ns: *ns }.encode()).unwrap();
        slot = (slot + 1) % proto::SLOTS;
    }
    proto::write(&mut input, &Ask::Stop { ns: 2_500_000_000 }.encode()).unwrap();
    let done = loop {
        match told(&mut out) {
            Some(Told::Taken { .. }) => continue,
            Some(t) => break t,
            None => panic!("the helper ended without a word"),
        }
    };
    input.flush().ok();
    drop(input);
    assert!(child.wait().unwrap().success());
    let bytes = std::fs::read(&path).unwrap();
    // VERGENCE_RECORD_KEEP: the files stay, to be looked at.
    if std::env::var_os("VERGENCE_RECORD_KEEP").is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        eprintln!("kept {}", path.display());
    }
    Some((ready, done, bytes, missing))
}

#[test]
fn pictures_at_uneven_times_make_a_whole_file() {
    let Some((ready, done, bytes, _)) = record(Formats::Compatible, Sound::None) else { return };
    let Told::Ready { codec, extension, .. } = &ready else { unreachable!() };
    assert_eq!((codec.as_str(), extension.as_str()), ("H.264", "mp4"));
    assert_eq!(done, Told::Done { ns: 2_500_000_000, bytes: bytes.len() as u64 });
    assert!(bytes.len() > 1000);
    assert_eq!(&bytes[4..8], b"ftyp", "an MP4 from its start");
    assert!(bytes.windows(4).any(|w| w == b"moov"), "its index written at the end");
}

#[test]
fn the_best_formats_make_a_file_of_what_they_chose() {
    let Some((ready, done, bytes, _)) = record(Formats::Best, Sound::None) else { return };
    let Told::Ready { extension, .. } = &ready else { unreachable!() };
    assert!(matches!(done, Told::Done { ns: 2_500_000_000, .. }));
    match extension.as_str() {
        "mp4" => assert_eq!(&bytes[4..8], b"ftyp"),
        "webm" => assert_eq!(&bytes[..4], [0x1a, 0x45, 0xdf, 0xa3], "Matroska's mark"),
        e => panic!("{e}"),
    }
}

#[test]
fn both_sounds_are_mixed_into_the_file_beside_the_pictures() {
    let Some((ready, done, bytes, missing)) = record(Formats::Compatible, Sound::Both) else { return };
    assert_eq!(missing, None, "the sound was had");
    assert!(matches!(ready, Told::Ready { .. }), "{ready:?}");
    assert!(matches!(done, Told::Done { ns: 2_500_000_000, .. }));
    assert!(bytes.windows(4).any(|w| w == b"avc1"), "the pictures' track");
    assert!(
        bytes.windows(4).any(|w| w == b"mp4a" || w == b"Opus"),
        "a sound track (AAC, or Opus where no AAC encoder is installed)"
    );
}

#[test]
fn a_size_no_encoder_takes_is_said_so() {
    // H.264 only, at 5K: openh264 stops at 4096 x 2304, and most graphics
    // chips' H.264 too. Where one takes it (Ready), nothing to check.
    let (w, h) = (5120u32, 2880u32);
    // SAFETY: a name and no flags; the descriptor is checked and owned.
    let mem = unsafe { memfd_create(c"frames".as_ptr(), 0) };
    assert!(mem >= 0);
    let shared = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(mem) });
    shared.set_len((proto::slot_len(w, h) * proto::SLOTS as usize) as u64).unwrap();
    let path = std::env::temp_dir().join(format!("vergence-record-why-{}.part", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    let (file_fd, mem_fd) = (file.as_raw_fd(), shared.as_raw_fd());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vergence-record"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: only dup2 and fcntl between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            for (from, to) in [(file_fd, 3), (mem_fd, 4)] {
                if dup2(from, to) < 0 || fcntl(to, F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = child.stdout.take().unwrap();
    proto::write(
        &mut input,
        &Ask::Start { width: w, height: h, formats: Formats::Compatible, sound: Sound::None, rate: 0 }.encode(),
    )
    .unwrap();
    let said = told(&mut out);
    let _ = proto::write(&mut input, &Ask::Quit.encode());
    drop(input);
    let _ = child.wait();
    let _ = std::fs::remove_file(&path);
    match said {
        Some(Told::Failed(why)) => {
            eprintln!("said: {why}");
            assert!(
                why.contains("5120 x 2880 pixels is more than this computer's encoders take")
                    || why.starts_with("no video encoder is installed")
                    || why.contains("would not start"),
                "{why}"
            )
        }
        Some(Told::Ready { .. }) | Some(Told::Missing(_)) | None => eprintln!("skipped: {said:?}"),
        other => panic!("{other:?}"),
    }
}
