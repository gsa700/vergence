//! Writing an image to a drive: what is asked of vdm, how far it is, and what comes before and
//! after. vdm does it (vergence-dm's `disks`); only the image is opened here, as the person.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use vergence_dm::disks::Step;
use vergence_dm::disks::WriteImage;
use vergence_dm::elevate::Cancel;

use crate::erase::{Outcome, heard, parts, sentence};
use crate::{Disk, fixture_dir};

/// An image that was chosen.
pub struct Image {
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    /// Something to know before it is written.
    pub warning: Option<&'static str>,
    file: File,
}

impl Image {
    /// Opens it and looks at its beginning; or why it will not do.
    pub fn open(path: &Path) -> Result<Image, String> {
        let failed =
            |e: std::io::Error| format!("The image could not be opened: {}", vergence_widgets::files::plain(&e));
        // A pipe of that name would be waited for.
        if !std::fs::metadata(path).map_err(failed)?.is_file() {
            return Err("This is not an image.".into());
        }
        let file = File::open(path).map_err(failed)?;
        let bytes = file.metadata().map_err(failed)?.len();
        if bytes == 0 {
            return Err("The image is empty.".into());
        }
        let mut start = Vec::new();
        (&file).take(START).read_to_end(&mut start).map_err(failed)?;
        let warning = judged(&start)?;
        // As vdm takes a file's name: one line.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        while name.len() > 255 {
            name.pop();
        }
        Ok(Image { path: path.to_path_buf(), name, bytes, warning, file })
    }
}

/// Up to where a disc says what it is (its sector 16).
const START: u64 = 0x8000 + 6;

/// What an image's beginning says of it. Err: it cannot be written as it is.
fn judged(start: &[u8]) -> Result<Option<&'static str>, String> {
    let packed: [&[u8]; 6] =
        [b"\xFD7zXZ\0", b"\x1F\x8B", b"\x28\xB5\x2F\xFD", b"BZh", b"PK\x03\x04", b"7z\xBC\xAF\x27\x1C"];
    if packed.iter().any(|p| start.starts_with(p)) {
        return Err("This file is compressed. Unpack it first, then write the image in it.".into());
    }
    let table = start.get(510..512) == Some(&[0x55, 0xAA]);
    let disc = start.get(0x8001..0x8006) == Some(b"CD001");
    Ok(match (table, disc) {
        (true, _) => None,
        (false, true) => Some("This image is made for discs. A computer may not start from the drive."),
        (false, false) => {
            Some("This does not look like an image that a computer starts from. It can still be written.")
        }
    })
}

/// The drives an image can be written to.
pub fn drives(all: Vec<Disk>) -> Vec<Disk> {
    all.into_iter().filter(|d| d.seq.is_some()).collect()
}

/// What to ask for, or why this image and this drive will not do.
pub fn plan(d: &Disk, image: &Image) -> Result<WriteImage, String> {
    if parts(d).filter_map(|p| p.mount.as_deref()).any(|m| m != "/" && image.path.starts_with(m)) {
        return Err("The image is on this drive. Copy it to the computer first.".into());
    }
    let seq = d.seq.ok_or("this disk cannot be written here")?.to_string();
    WriteImage::parse(&[&d.name, &seq, &d.size.to_string(), &image.bytes.to_string(), &image.name])
        .map_err(|e| sentence(&e))
}

/// How far it is, for the window.
#[derive(Default)]
pub struct Working {
    /// The step, when it began, and how much of it is done.
    pub far: Option<(Step, Instant, u64)>,
    cancel: Option<Cancel>,
    canceled: bool,
}

impl Working {
    /// Whether it can still be canceled: not before the yes, nor at its very end.
    pub fn cancels(&self) -> bool {
        !self.canceled && self.far.is_some_and(|(s, ..)| s < Step::Finishing)
    }

    pub fn cancel(&mut self) {
        self.canceled = true;
        if let Some(c) = &self.cancel {
            c.now();
        }
        if let Some(dir) = fixture_dir() {
            let _ = std::fs::write(dir.join("canceled"), "");
        }
    }

    fn at(&mut self, step: Step, done: u64) {
        let since = self.far.filter(|(s, ..)| *s == step).map_or_else(Instant::now, |(_, since, _)| since);
        self.far = Some((step, since, done));
    }

    /// The seconds the step still takes, when that can be said.
    pub fn left(&self, bytes: u64) -> Option<u32> {
        let (_, since, done) = self.far?;
        still(since.elapsed(), done, bytes)
    }
}

fn still(took: Duration, done: u64, all: u64) -> Option<u32> {
    // The first seconds say little: the drive fills its own memory first.
    if done == 0 || took < Duration::from_secs(4) {
        return None;
    }
    Some((took.as_secs_f64() * all.saturating_sub(done) as f64 / done as f64).min(1e9) as u32)
}

pub type Shared = Arc<Mutex<Working>>;

/// Unmounts the drive, asks vdm, and waits: for the person's answer, then the writing. On a
/// thread; `moved` when `working` changed. The drive stays unmounted when it is written;
/// not touched, what was mounted is mounted again.
pub fn run(d: &Disk, image: &Image, ask: &WriteImage, working: &Shared, moved: impl Fn()) -> Outcome {
    let lock = || working.lock().unwrap_or_else(|e| e.into_inner());
    let on = |step, done| {
        lock().at(step, done);
        moved();
    };
    if let Some(dir) = fixture_dir() {
        return pretend(&dir, ask, on);
    }
    let mounted = match crate::erase::unmounted(d) {
        Ok(m) => m,
        Err(e) => return e,
    };
    if let Some(seq) = d.seq {
        vergence_media::leave_alone(seq);
    }
    let started = |c| lock().cancel = Some(c);
    let outcome = heard(vergence_dm::elevate::write_image(ask, &image.file, started, on), "write to");
    let begun = lock().cancel.is_some();
    if !touched(begun, &outcome) {
        if let Some(seq) = d.seq {
            vergence_media::mount_as_usual(seq);
        }
        vergence_media::mount(&mounted);
    }
    outcome
}

/// Whether the drive may not be as it was. Before vdm has begun, nothing can have
/// been written; after that, only what says so has changed nothing.
fn touched(begun: bool, outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Done(_) => true,
        Outcome::Declined => false,
        Outcome::Failed(said) => begun && !said.contains("Nothing was changed"),
    }
}

/// As an erase's: what is asked is written beside the made-up disks. How far it is comes from
/// the file "far" there ("writing 1200000"), the answer from "answer".
fn pretend(dir: &Path, ask: &WriteImage, on: impl Fn(Step, u64)) -> Outcome {
    let _ = std::fs::write(dir.join("asked"), ask.words().join(" "));
    let mut last = String::new();
    loop {
        if let Ok(far) = std::fs::read_to_string(dir.join("far"))
            && far != last
            && let Some((step, done)) = far.trim().split_once(' ')
            && let Ok(done) = done.parse()
        {
            let step = match step {
                "writing" => Step::Writing,
                "checking" => Step::Checking,
                _ => Step::Finishing,
            };
            last = far.clone();
            on(step, done);
        }
        if let Some(said) = crate::erase::answered(dir, "write to") {
            return said;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(table: bool, disc: bool) -> Vec<u8> {
        let mut b = vec![0; START as usize];
        if table {
            b[510..512].copy_from_slice(&[0x55, 0xAA]);
        }
        if disc {
            b[0x8001..0x8006].copy_from_slice(b"CD001");
        }
        b
    }

    #[test]
    fn an_images_beginning_says_what_it_is() {
        assert_eq!(judged(&start(true, true)), Ok(None), "an ISO that starts from both");
        assert_eq!(judged(&start(true, false)), Ok(None));
        assert!(judged(&start(false, true)).unwrap().unwrap().contains("made for discs"));
        assert!(judged(&start(false, false)).unwrap().unwrap().contains("can still be written"));
        assert!(judged(b"short").unwrap().is_some());
        assert!(judged(b"\xFD7zXZ\0 and more").unwrap_err().contains("Unpack it first"));
        assert!(judged(b"\x1F\x8B\x08").is_err());
    }

    #[test]
    fn what_is_asked_names_the_image_and_the_drive() {
        let dir = std::env::temp_dir().join(format!("vergence-disks-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a\tb live.iso");
        std::fs::write(&path, start(true, true)).unwrap();
        let image = Image::open(&path).unwrap();
        let mut d = Disk { name: "sdb".into(), size: 32_010_928_128, seq: Some(41), ..Default::default() };
        assert_eq!(plan(&d, &image).unwrap().words(), ["sdb", "41", "32010928128", "32774", "a b live.iso"]);
        d.parts = vec![crate::Part { mount: Some(dir.to_string_lossy().into_owned()), ..Default::default() }];
        assert!(plan(&d, &image).unwrap_err().contains("is on this drive"));
        d = Disk { size: 1 << 23, parts: Vec::new(), ..d };
        std::fs::File::create(&path).unwrap().set_len(1 << 24).unwrap();
        assert!(plan(&d, &Image::open(&path).unwrap()).unwrap_err().contains("does not fit"));
        std::fs::File::create(&path).unwrap();
        assert!(Image::open(&path).is_err_and(|e| e.contains("empty")));
        assert!(Image::open(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_time_left_is_said_after_a_moment() {
        assert_eq!(still(Duration::from_secs(1), 10, 100), None);
        assert_eq!(still(Duration::from_secs(10), 0, 100), None);
        assert_eq!(still(Duration::from_secs(10), 10, 100), Some(90));
        assert_eq!(still(Duration::from_secs(10), 100, 100), Some(0));
    }

    #[test]
    fn a_drive_is_mounted_again_only_when_it_was_not_touched() {
        for e in vergence_dm::disks::run::Ended::ALL {
            let outcome = heard(e.told(), "write to");
            assert_eq!(touched(true, &outcome), e.begun(), "{e:?}: {outcome:?}");
        }
        let failed = |s: &str| Outcome::Failed(s.into());
        assert!(touched(true, &failed("Vdm answered out of turn.")), "not known of: it may have");
        assert!(!touched(false, &failed("Vdm is not running.")));
        assert!(!touched(false, &Outcome::Declined));
    }
}
