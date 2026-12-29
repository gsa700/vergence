//! Erasing a removable drive: what is asked of vdm, and what comes before and after. vdm does it,
//! after its own checks and the person's password (vergence-dm's `disks`); no disk is opened here.

pub use vergence_dm::disks::{Erase, Format};

use crate::{Disk, Part, fixture_dir, size_text};

/// How an erase went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Done, in vdm's words.
    Done(String),
    /// The person said no at the prompt.
    Declined,
    Failed(String),
}

/// The erase to ask for, or why these choices will not do.
pub fn plan(d: &Disk, format: Format, name: &str) -> Result<Erase, String> {
    let seq = d.seq.ok_or("this disk cannot be erased here")?.to_string();
    Erase::parse(&[&d.name, &seq, &d.size.to_string(), format.word(), name]).map_err(|e| sentence(&e))
}

/// Whether this drive can be made one volume of the format.
pub fn fits(d: &Disk, format: Format) -> bool {
    plan(d, format, "").is_ok()
}

/// What is on the drive now, each volume by its name, its file system and how full it is.
pub fn holds(d: &Disk) -> Vec<String> {
    parts(d)
        .map(|p| {
            let what = [p.label.as_str(), p.fs.as_str(), p.ptype.as_str()].into_iter().find(|w| !w.is_empty());
            let mut more = Vec::new();
            if !p.label.is_empty() && !p.fs.is_empty() {
                more.push(p.fs.clone());
            }
            more.push(match p.usage {
                Some((total, free)) => format!("{} used", size_text(total.saturating_sub(free))),
                None => size_text(p.size),
            });
            format!("{} ({})", what.unwrap_or("A volume"), more.join(", "))
        })
        .collect()
}

/// vdm's words, as a sentence, when there is no more to say.
pub const DONE: &str = "The drive is erased.";

pub(crate) fn parts(d: &Disk) -> impl Iterator<Item = &Part> {
    d.parts.iter().chain(d.whole.iter())
}

/// Unmounts the drive, asks vdm, and waits: for the person's answer, then the erase. On a thread.
/// Not erased, what was mounted is mounted again.
pub fn run(d: &Disk, ask: &Erase) -> Outcome {
    if let Some(dir) = fixture_dir() {
        return pretend(&dir, ask);
    }
    let mounted = match unmounted(d) {
        Ok(m) => m,
        Err(e) => return e,
    };
    let words = ask.words();
    let mut all = vec!["disks.erase"];
    all.extend(words.iter().map(String::as_str));
    let outcome = heard(vergence_dm::elevate::request(&all), "erase");
    let kind = match ask.format {
        Format::ExFat => "exfat",
        Format::Fat32 => "vfat",
    };
    // An image may have been written to it before; it is gone only now.
    if let (Outcome::Done(_), Some(seq)) = (&outcome, d.seq) {
        vergence_media::mount_as_usual(seq);
    }
    match outcome {
        Outcome::Done(said) if said == DONE && !vergence_media::mount_made(&d.name, kind, &ask.name) => {
            Outcome::Done("It could not be mounted: unplug it and plug it in again to use it.".into())
        }
        Outcome::Done(_) => outcome,
        _ => {
            vergence_media::mount(&mounted);
            outcome
        }
    }
}

/// Unmounts what is mounted of it: those that were.
pub(crate) fn unmounted(d: &Disk) -> Result<Vec<String>, Outcome> {
    let mounted: Vec<String> = parts(d).filter(|p| p.mount.is_some()).map(|p| format!("/dev/{}", p.name)).collect();
    vergence_media::unmount(&mounted).map_err(|e| {
        Outcome::Failed(format!("The drive could not be unmounted: {} Nothing was changed.", sentence(&e)))
    })
}

/// Lets go of the drive: what is to be said then.
pub fn eject(d: &Disk) -> Result<String, String> {
    let name = if d.model.is_empty() { &d.name } else { &d.model };
    if parts(d).any(|p| p.role.contains("unlocked")) {
        return Err(format!("{name} could not be ejected: lock its encrypted volume first."));
    }
    match fixture_dir() {
        Some(dir) => std::fs::write(dir.join("ejected"), &d.name).map_err(|e| e.to_string()),
        None => vergence_media::eject_drive(&d.name),
    }
    .map(|_| format!("{name} can be unplugged now."))
    .map_err(|e| format!("{name} could not be ejected: {}", sentence(&e)))
}

/// `what`: "erase", "write to".
pub(crate) fn heard(said: Result<String, String>, what: &str) -> Outcome {
    match said {
        Ok(s) => Outcome::Done(sentence(&s)),
        Err(e) if e == vergence_dm::elevate::DECLINED => Outcome::Declined,
        Err(e) if e == "vdm is not running here" => {
            Outcome::Failed(format!("Vergence's login service (vdm) is not running, and only it may {what} a drive."))
        }
        Err(e) => Outcome::Failed(sentence(&e)),
    }
}

/// With made-up disks nothing real is touched: what would be asked is written beside them, and
/// the answer is a file there ("yes ..." or "no ...").
fn pretend(dir: &std::path::Path, ask: &Erase) -> Outcome {
    let _ = std::fs::write(dir.join("asked"), ask.words().join(" "));
    loop {
        if let Some(said) = answered(dir, "erase") {
            return said;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub(crate) fn answered(dir: &std::path::Path, what: &str) -> Option<Outcome> {
    let said = std::fs::read_to_string(dir.join("answer")).ok()?;
    let said = said.trim();
    let answer = match said.strip_prefix("yes ") {
        Some(s) => Ok(s.into()),
        None => Err(said.trim_start_matches("no ").into()),
    };
    Some(heard(answer, what))
}

/// vdm's words as a sentence.
pub(crate) fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    let mut out: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    if !out.is_empty() && !out.ends_with(['.', '?', '!']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick() -> Disk {
        Disk {
            name: "sdb".into(),
            size: 32_010_928_128,
            seq: Some(41),
            parts: vec![
                Part {
                    label: "PHOTOS".into(),
                    fs: "FAT32".into(),
                    usage: Some((32_000_000_000, 20_000_000_000)),
                    ..Default::default()
                },
                Part { ptype: "EFI system".into(), size: 100_000_000, ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn what_is_asked_is_what_vdm_reads() {
        let ask = plan(&stick(), Format::ExFat, "My photos").unwrap();
        assert_eq!(ask.words(), ["sdb", "41", "32010928128", "exfat", "My photos"]);
        assert!(plan(&stick(), Format::Fat32, "my photos").unwrap_err().starts_with("A FAT32 volume's name"));
        assert!(plan(&Disk { seq: None, ..stick() }, Format::ExFat, "").is_err());
        let big = Disk { size: 3_000_000_000_000, ..stick() };
        assert!(fits(&big, Format::ExFat) && !fits(&big, Format::Fat32));
    }

    #[test]
    fn what_is_lost_is_named() {
        assert_eq!(holds(&stick()), ["PHOTOS (FAT32, 12.0 GB used)", "EFI system (100 MB)"]);
    }

    #[test]
    fn an_answer_is_told_apart_and_put_in_a_sentence() {
        assert_eq!(heard(Ok("the drive is erased".into()), "erase"), Outcome::Done("The drive is erased.".into()));
        assert_eq!(heard(Err(vergence_dm::elevate::DECLINED.into()), "erase"), Outcome::Declined);
        assert_eq!(heard(Err("the drive is in use".into()), "erase"), Outcome::Failed("The drive is in use.".into()));
    }
}
