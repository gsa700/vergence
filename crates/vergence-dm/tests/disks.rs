//! The writer as vdm starts it, on a file in place of a drive. No drive is
//! opened here: the process that opens one is tried in a virtual machine.
#![cfg(target_os = "linux")]

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vergence_dm::disks::Step;
use vergence_dm::disks::run::{self, Ended};
use vergence_dm::proto::{self, FromVdm};
use vergence_protocol::sock;

struct Image(PathBuf);

impl Image {
    fn new(name: &str, bytes: u64) -> Image {
        let p = std::env::temp_dir().join(format!("vergence-erase-{name}-{}.img", std::process::id()));
        File::create(&p).unwrap().set_len(bytes).unwrap();
        Image(p)
    }

    fn erase(&self, words: &[&str]) -> Option<i32> {
        let to = OpenOptions::new().write(true).open(&self.0).unwrap();
        let from = File::open(&self.0).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
        c.arg("disks-write")
            .args(words)
            .arg(std::process::id().to_string())
            .stdin(to)
            .stdout(from)
            .status()
            .unwrap()
            .code()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn tool(name: &str) -> Option<PathBuf> {
    let found = ["/usr/sbin", "/sbin", "/usr/bin"].map(|d| Path::new(d).join(name)).into_iter().find(|p| p.is_file());
    if found.is_none() {
        eprintln!("skip: {name} is not installed");
    }
    found
}

fn says(tool: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(tool).args(args).output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
}

#[test]
fn an_erased_image_is_what_others_read() {
    const GIB: u64 = 1 << 30;
    let cases = [
        ("sdb", "exfat", 512, 32_010_928_128, "dos"),
        ("sdb", "exfat", 4096, 8 * GIB, "dos"),
        ("sdb", "exfat", 512, 4_000_787_030_016, "gpt"),
        ("sdb", "fat32", 512, 32_010_928_128, "dos"),
        ("sdb", "fat32", 512, 64_000_000 / 512 * 512, "dos"),
        ("mmcblk0", "exfat", 512, 63_864_569_856, "dos"),
    ];
    for (i, (disk, format, sector, bytes, table)) in cases.into_iter().enumerate() {
        let image = Image::new(&i.to_string(), bytes);
        let (size, unit) = (bytes.to_string(), sector.to_string());
        assert_eq!(image.erase(&[disk, "7", &size, format, "BACKUP", &unit]), Some(0), "{format} {bytes}");
        let path = image.0.to_str().unwrap();
        if let Some(sfdisk) = tool("sfdisk") {
            let (ok, text) = says(&sfdisk, &["-d", "--sector-size", &unit, path]);
            assert!(ok && text.contains(&format!("label: {table}")), "{text}");
            assert_eq!(text.matches("start=").count(), 1, "{text}");
            let (ok, text) = says(&sfdisk, &["--verify", "--sector-size", &unit, path]);
            assert!(ok && text.contains("No errors detected"), "{text}");
        }
        // The volume cut out of the image, sparse as it is.
        let volume = Image::new(&format!("{i}-volume"), 0);
        let skip = (1 << 20).to_string();
        let len = ((bytes >> 20) - 2) << 20;
        let from = format!("if={path}");
        let to = format!("of={}", volume.0.display());
        let count = format!("count={}", len.min(2 * GIB));
        let dd = Path::new("/usr/bin/dd");
        let cut = says(
            dd,
            &[&from, &to, "bs=1M", "iflag=skip_bytes,count_bytes", &format!("skip={skip}"), &count, "conv=sparse"],
        );
        assert!(cut.0, "{}", cut.1);
        OpenOptions::new().write(true).open(&volume.0).unwrap().set_len(len).unwrap();
        if let Some(fsck) = tool(if format == "exfat" { "fsck.exfat" } else { "fsck.vfat" }) {
            let (ok, text) = says(&fsck, &["-n", volume.0.to_str().unwrap()]);
            assert!(ok, "{format} {bytes} {sector}: {text}");
        }
    }
}

#[test]
fn what_cannot_be_is_refused_with_nothing_written() {
    let image = Image::new("refused", 80 << 20);
    let size = (80u64 << 20).to_string();
    for words in [
        vec!["sdb", "7", &size, "fat32", "BACKUP", "4096"],
        vec!["sdb", "7", &size, "exfat", "BACKUP", "1024"],
        vec!["sdb", "7", &size, "exfat", "BACKUP"],
        vec![],
    ] {
        let code = image.erase(&words);
        assert!(matches!(code, Some(42..=48)), "{words:?}: {code:?}");
    }
    assert!(std::fs::read(&image.0).unwrap().iter().all(|b| *b == 0));
}

#[test]
fn a_smaller_drive_than_it_says_is_not_called_erased() {
    // Reading back past the file's end fails; a write there would make it grow,
    // as a counterfeit drive takes everything it is given.
    let image = Image::new("short", 80 << 20);
    let to = OpenOptions::new().write(true).open("/dev/null").unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
    c.args(["disks-write", "sdb", "7", &(80u64 << 20).to_string(), "exfat", "BACKUP", "512"])
        .arg(std::process::id().to_string());
    let code = c.stdin(to).stdout(File::open(&image.0).unwrap()).status().unwrap().code();
    assert!(code.is_some_and(|c| c > 48), "{code:?}");
}

#[test]
fn the_writer_does_not_go_on_alone() {
    let image = Image::new("alone", 80 << 20);
    let to = OpenOptions::new().write(true).open(&image.0).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
    // Started by another than the process it is told of.
    c.args(["disks-write", "sdb", "7", &(80u64 << 20).to_string(), "exfat", "BACKUP", "512", "1"]);
    assert_eq!(c.stdin(to).stdout(File::open(&image.0).unwrap()).status().unwrap().code(), Some(48));
    assert!(std::fs::read(&image.0).unwrap().iter().all(|b| *b == 0));
}

#[test]
fn the_writer_cannot_open_anything() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
    let s = c.args(["disks-write", "check"]).stdin(Stdio::null()).stdout(Stdio::null()).status().unwrap();
    // SIGSYS is 31 on both processors.
    assert_eq!(s.signal(), Some(31), "{s:?}");
}

/// A drive full of ones, of 80 MiB or what the image needs, and the writer of an image to it as the first
/// process starts and watches it. What the program is told comes back too.
fn write_image(name: &str, image: &[u8], program: impl FnOnce(UnixStream) + Send + 'static) -> (Ended, Vec<u8>) {
    write_image_when(name, image, program, || {})
}

fn write_image_when(
    name: &str,
    image: &[u8],
    program: impl FnOnce(UnixStream) + Send + 'static,
    ready: impl FnOnce(),
) -> (Ended, Vec<u8>) {
    let (drive, file) = (Image::new(name, 0), Image::new(&format!("{name}-image"), 0));
    let size = (80 << 20).max((image.len() >> 20 << 20) + (20 << 20));
    std::fs::write(&drive.0, vec![1; size]).unwrap();
    std::fs::write(&file.0, image).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
    c.args([run::WRITE_IMAGE, "sdb", "7", &size.to_string(), &image.len().to_string(), "an image.iso"]);
    c.stdin(OpenOptions::new().write(true).open(&drive.0).unwrap()).stdout(File::open(&drive.0).unwrap());
    let (ours, theirs) = UnixStream::pair().unwrap();
    let program = std::thread::spawn(move || program(theirs));
    ready();
    let ended = run::watched(c, &std::process::id().to_string(), ours, File::open(&file.0).unwrap());
    program.join().unwrap();
    (ended, std::fs::read(&drive.0).unwrap())
}

fn some_image(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i / 512 * 7 + i) as u8 | 1).collect()
}

/// The tests start programs: one that is started while another has a file
/// under a number to be handed on would keep it open.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn an_image_is_written_and_the_program_hears_how_far() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let image = some_image(30_000_001);
    let (heard, hears) = std::sync::mpsc::channel();
    let (ended, drive) = write_image("written", &image, move |mut s| {
        while let Ok(FromVdm::Progress { step, done }) = proto::read_from_vdm(&mut s) {
            heard.send((step, done)).unwrap();
        }
    });
    assert_eq!(ended, Ended::Written);
    assert!(drive[..image.len()] == image[..] && drive[79 << 20..].iter().all(|b| *b == 0));
    let told: Vec<_> = hears.try_iter().collect();
    assert!(told.is_sorted() && told.iter().any(|(s, _)| *s == Step::Checking), "{told:?}");
}

#[test]
fn a_cancel_ends_it_and_a_program_that_goes_away_does_not() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // Long enough to be canceled: how far it is is told four times a second, and
    // a release build writes and compares a small one before the second time.
    let long = some_image(320 << 20);
    let (ended, drive) = write_image("canceled", &long, |mut s| {
        // Once its ends are cleared.
        while !matches!(proto::read_from_vdm(&mut s).unwrap(), FromVdm::Progress { done: 1.., .. }) {}
        s.write_all(&proto::CANCEL).unwrap();
        while proto::read_from_vdm(&mut s).is_ok() {}
    });
    assert_eq!(ended, Ended::Canceled);
    assert!(drive[..1 << 20].iter().all(|b| *b == 0), "it looks empty");
    let image = some_image(60 << 20);
    let (told, tells) = std::sync::mpsc::channel();
    let early = move |mut s: UnixStream| {
        s.write_all(&proto::CANCEL).unwrap();
        told.send(()).unwrap();
        while proto::read_from_vdm(&mut s).is_ok() {}
    };
    let (ended, drive) = write_image_when("early", &image, early, || tells.recv().unwrap());
    assert_eq!(ended, Ended::NotBegun);
    assert!(drive.iter().all(|b| *b == 1), "nothing was changed");
    assert_eq!(write_image("left", &image, drop).0, Ended::Written);
    assert_eq!(write_image("chatter", &image, |mut s| drop(s.write_all(&[9; 64]))).0, Ended::Written);
}

/// What the process that takes the image makes of it, for one of 5000 bytes.
fn taken(send: impl FnOnce(&UnixStream)) -> (u8, bool) {
    let ((program, its), (first, ours)) = (UnixStream::pair().unwrap(), UnixStream::pair().unwrap());
    let mut c = Command::new(env!("CARGO_BIN_EXE_vdm"));
    c.args([run::TAKE_IMAGE, "5000"]).stdin(OwnedFd::from(its)).stdout(OwnedFd::from(ours));
    let mut child = c.spawn().unwrap();
    // This side's copies of the other ends.
    drop(c);
    send(&program);
    drop(program);
    let (mut word, mut files) = ([0], Default::default());
    sock::recv_with_fds(&first, &mut word, &mut files, 4).unwrap();
    child.wait().unwrap();
    (word[0], files.len() == 1)
}

#[test]
fn only_a_plain_readable_file_of_the_right_size_is_taken() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (file, other) = (Image::new("taken", 5000), Image::new("taken-other", 5001));
    let hand = |files: &[&File]| {
        let fds: Vec<i32> = files.iter().map(|f| f.as_raw_fd()).collect();
        taken(|s| sock::send_all(s, &[run::HERE], &fds).unwrap())
    };
    let no = |e: Ended| (e.code() as u8, false);
    let (good, larger) = (File::open(&file.0).unwrap(), File::open(&other.0).unwrap());
    assert_eq!(hand(&[&good]), (run::HERE, true));
    assert_eq!(hand(&[&larger]), no(Ended::ImageChanged));
    assert_eq!(hand(&[&good, &good]), no(Ended::NoImage), "two files");
    assert_eq!(hand(&[]), no(Ended::NoImage), "none");
    assert_eq!(hand(&[&OpenOptions::new().write(true).open(&file.0).unwrap()]), no(Ended::NoImage), "not for reading");
    let both = OpenOptions::new().read(true).write(true).open(&file.0).unwrap();
    assert_eq!(hand(&[&both]), no(Ended::NoImage), "for writing too");
    assert_eq!(hand(&[&File::open("/tmp").unwrap()]), no(Ended::NoImage), "a folder");
    assert_eq!(hand(&[&File::open("/dev/zero").unwrap()]), no(Ended::NoImage), "a device");
    // A pipe is on no mount.
    assert_eq!(hand(&[&File::from(sock::pipe().unwrap().0)]), no(Ended::ImageAway));
    assert_eq!(taken(|mut s| s.write_all(&proto::CANCEL).unwrap()), no(Ended::NotBegun));
    assert_eq!(taken(|_| {}), no(Ended::NoImage), "it went away");
}
