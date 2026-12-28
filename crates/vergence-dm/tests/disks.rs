//! The writer as vdm starts it, on a file in place of a drive. No drive is
//! opened here: the process that opens one is tried in a virtual machine.
#![cfg(target_os = "linux")]

use std::fs::{File, OpenOptions};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
