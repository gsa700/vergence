//! The computer's time zone: which it is, the ones there are to choose from, and setting it.
//!
//! The list is the system's own, from the time zone package beside the zones themselves
//! (`zone.tab`: a line for each country's zones, with the city each is named for; and
//! `iso3166.tab`: the countries' names), so it is as new as the zones are. `zone.tab` and not
//! the newer `zone1970.tab`: that one leaves out cities whose clocks have agreed since 1970
//! (Stockholm, under Berlin), and a person looks for their own.
//!
//! What is chosen is `/etc/localtime`: a link to the zone's file on Linux, a copy of it and the
//! name in `/var/db/zoneinfo` on FreeBSD. Two more files repeat the name on some systems and
//! are kept in step ([`set_in`]).
//!
//! A program reads `/etc/localtime` once and keeps what it read. [`refresh`] before a time is
//! made local has it look again, so what is open follows a change.

use std::path::{Path, PathBuf};

/// Where the zones are, below the root folder.
const ZONES: &str = "usr/share/zoneinfo";
const UTC: &str = "UTC";

/// A zone to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// As the system names it: "America/Chicago".
    pub name: String,
    /// The city it is named for: "Chicago".
    pub city: String,
    /// The country, and which part of it where it has several zones:
    /// "United States, Central (most areas)".
    pub place: String,
    /// The country's two letters: people type "us" and "nz".
    code: String,
}

impl Zone {
    /// Whether every word asked for starts one of the zone's own, in any
    /// order and case ("chic", "united central", "america/chi").
    pub fn matches(&self, query: &str) -> bool {
        let words = |s: &str| -> Vec<String> {
            s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
        };
        let mut own = words(&self.name);
        own.extend(words(&self.place));
        own.push(self.code.to_lowercase());
        words(query).iter().all(|asked| own.iter().any(|w| w.starts_with(asked.as_str())))
    }
}

/// This program's next local time by the zone as it is now, not as it was
/// when the program started. About half a microsecond: a look at the file.
pub fn refresh() {
    unsafe extern "C" {
        fn tzset();
    }
    // SAFETY: tzset(3) takes nothing, and locks what it changes against
    // localtime_r in other threads.
    unsafe { tzset() };
}

/// The zones, by city; UTC last. Empty where the system has no list.
pub fn list() -> Vec<Zone> {
    let dir = Path::new("/").join(ZONES);
    let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
    parse(&read("zone.tab"), &read("iso3166.tab"))
}

fn parse(zones: &str, countries: &str) -> Vec<Zone> {
    let lines = |t: &str| -> Vec<Vec<String>> {
        t.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').map(String::from).collect()).collect()
    };
    let countries = lines(countries);
    let mut out: Vec<Zone> = lines(zones)
        .into_iter()
        .filter_map(|f| {
            let (code, name) = (f.first()?, f.get(2)?);
            if !plain(name) {
                return None;
            }
            let country = countries.iter().find(|c| c.first() == Some(code)).and_then(|c| c.get(1)).unwrap_or(code);
            let place = match f.get(3).filter(|p| !p.is_empty()) {
                Some(part) => format!("{country}, {part}"),
                None => country.clone(),
            };
            Some(Zone { city: city(name), name: name.clone(), place, code: code.clone() })
        })
        .collect();
    out.sort_by(|a, b| (&a.city, &a.name).cmp(&(&b.city, &b.name)));
    if !out.is_empty() {
        out.push(Zone {
            name: UTC.into(),
            city: UTC.into(),
            place: "Coordinated Universal Time, the same all year".into(),
            code: String::new(),
        });
    }
    out
}

/// The city a zone is named for: "America/Argentina/Buenos_Aires" is Buenos Aires.
pub fn city(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).replace('_', " ")
}

/// A zone's name as they are written: no path out of the zones' folder, and
/// nothing a shell would read as more than a word (rc.conf is a shell's).
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .split('/')
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+')))
}

/// The name of the computer's zone, if the system says it.
pub fn current() -> Option<String> {
    current_in(Path::new("/"))
}

fn current_in(root: &Path) -> Option<String> {
    if let Ok(target) = std::fs::read_link(root.join("etc/localtime"))
        && let Some((_, name)) = target.to_string_lossy().split_once("zoneinfo/")
    {
        return Some(name.to_string());
    }
    let kept = std::fs::read_to_string(root.join("var/db/zoneinfo")).ok()?;
    Some(kept.trim().to_string()).filter(|s| !s.is_empty())
}

/// Whether `name` may be chosen: in the system's list, and its file there.
pub fn offered(name: &str) -> bool {
    plain(name) && list().iter().any(|z| z.name == name) && is_zone(&Path::new("/").join(ZONES).join(name))
}

fn is_zone(file: &Path) -> bool {
    use std::io::Read;
    let mut start = [0u8; 4];
    std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut start)).is_ok() && &start == b"TZif"
}

/// Makes `name` the computer's zone (root).
pub fn set(name: &str) -> Result<(), String> {
    if !offered(name) {
        return Err(format!("this system has no time zone {name}"));
    }
    set_in(Path::new("/"), name, cfg!(target_os = "freebsd"))
}

/// `copied`: as FreeBSD keeps it. The files that repeat the name come first:
/// if one cannot be written nothing has changed yet that a person sees.
fn set_in(root: &Path, name: &str, copied: bool) -> Result<(), String> {
    let failed = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    // Void links /etc/localtime afresh at each start from TIMEZONE here, where
    // it is set: left as it was, the old zone would be back.
    let rc = root.join("etc/rc.conf");
    if let Ok(text) = std::fs::read_to_string(&rc)
        && let Some(new) = with_timezone(&text, name)
    {
        replace(&rc, new.as_bytes()).map_err(|e| failed(&rc, e))?;
    }
    // Debian's, which some programs read for the name. Only where there is one.
    let debian = root.join("etc/timezone");
    if debian.is_file() {
        replace(&debian, format!("{name}\n").as_bytes()).map_err(|e| failed(&debian, e))?;
    }
    let local = root.join("etc/localtime");
    let file = root.join(ZONES).join(name);
    if copied {
        let bytes = std::fs::read(&file).map_err(|e| failed(&file, e))?;
        let kept = root.join("var/db/zoneinfo");
        replace(&kept, format!("{name}\n").as_bytes()).map_err(|e| failed(&kept, e))?;
        return replace(&local, &bytes).map_err(|e| failed(&local, e));
    }
    // Beside it and renamed over it: a program that looks in between finds
    // one zone or the other, never none (which is UTC).
    let part = beside(&local);
    let _ = std::fs::remove_file(&part);
    std::os::unix::fs::symlink(Path::new("/").join(ZONES).join(name), &part)
        .and_then(|()| std::fs::rename(&part, &local))
        .map_err(|e| {
            let _ = std::fs::remove_file(&part);
            failed(&local, e)
        })
}

/// rc.conf's text with its TIMEZONE lines naming `name`; None if it sets none
/// (the line it comes with is a comment) or names it already.
fn with_timezone(text: &str, name: &str) -> Option<String> {
    let sets = |l: &str| l.trim_start().starts_with("TIMEZONE=");
    let new: String = text
        .split_inclusive('\n')
        .map(|l| match sets(l) {
            true => format!("TIMEZONE=\"{name}\"{}", if l.ends_with('\n') { "\n" } else { "" }),
            false => l.to_string(),
        })
        .collect();
    (new != text).then_some(new)
}

fn beside(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.vergence"))
}

/// The file written whole or not at all, readable by everyone, as it was
/// allowed before where it was there. A link is followed, not replaced.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = std::fs::metadata(&path).map_or(0o644, |m| m.permissions().mode() & 0o777);
    let part = beside(&path);
    let _ = std::fs::remove_file(&part);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&part)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.set_permissions(std::fs::Permissions::from_mode(mode))?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&part, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE_TAB: &str = "# a comment\n\
        US\t+415100-0873900\tAmerica/Chicago\tCentral (most areas)\n\
        SE\t+5920+01803\tEurope/Stockholm\n\
        AR\t-3436-05827\tAmerica/Argentina/Buenos_Aires\tBuenos Aires (BA, CF)\n\
        XX\t+0000+00000\t../../etc/passwd\n";
    const COUNTRIES: &str = "#code\tname\nUS\tUnited States\nSE\tSweden\nAR\tArgentina\n";

    #[test]
    fn the_list_is_by_city_with_utc_last() {
        let l = parse(ZONE_TAB, COUNTRIES);
        let cities: Vec<&str> = l.iter().map(|z| z.city.as_str()).collect();
        assert_eq!(cities, ["Buenos Aires", "Chicago", "Stockholm", "UTC"]);
        assert_eq!(l[1].place, "United States, Central (most areas)");
        assert_eq!(l[2].place, "Sweden");
        assert!(parse("", "").is_empty());
    }

    #[test]
    fn a_search_by_city_country_or_name() {
        let l = parse(ZONE_TAB, COUNTRIES);
        let found = |q: &str| l.iter().filter(|z| z.matches(q)).map(|z| z.city.as_str()).collect::<Vec<_>>();
        assert_eq!(found("chic"), ["Chicago"]);
        assert_eq!(found("central united"), ["Chicago"]);
        assert_eq!(found("America/Chicago"), ["Chicago"]);
        assert_eq!(found("us"), ["Chicago"]);
        assert_eq!(found("SWEDEN"), ["Stockholm"]);
        assert_eq!(found("buenos aires"), ["Buenos Aires"]);
        assert_eq!(found("utc"), ["UTC"]);
        assert!(found("hicago").is_empty());
        assert_eq!(found("  ").len(), 4);
    }

    #[test]
    fn only_a_zones_name_is_one() {
        for good in ["UTC", "America/Port-au-Prince", "Etc/GMT+5", "America/North_Dakota/New_Salem"] {
            assert!(plain(good), "{good}");
        }
        for bad in ["", "/etc/passwd", "../x", "America//Chicago", "America/", "a b", "x\"; reboot; \"", "$(x)", "a.b"]
        {
            assert!(!plain(bad), "{bad}");
            assert!(!offered(bad), "{bad}");
        }
    }

    #[test]
    fn rc_conf_s_own_line_follows() {
        let comes_with = "KEYMAP=us\n#TIMEZONE=\"Europe/Madrid\"\n";
        assert_eq!(with_timezone(comes_with, "Asia/Tokyo"), None);
        assert_eq!(
            with_timezone("A=1\nTIMEZONE=Europe/Madrid\nB=2", "Asia/Tokyo").as_deref(),
            Some("A=1\nTIMEZONE=\"Asia/Tokyo\"\nB=2")
        );
        assert_eq!(with_timezone("TIMEZONE=\"Asia/Tokyo\"\n", "Asia/Tokyo"), None);
    }

    #[test]
    fn a_change_reaches_every_file_that_says_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("vergence-zone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["etc", "var/db", "usr/share/zoneinfo/Asia"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("usr/share/zoneinfo/Asia/Tokyo"), b"TZif2").unwrap();
        std::fs::write(root.join("etc/rc.conf"), "TIMEZONE=UTC\n").unwrap();
        std::fs::set_permissions(root.join("etc/rc.conf"), std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink("/usr/share/zoneinfo/UTC", root.join("etc/localtime")).unwrap();
        assert_eq!(current_in(&root).as_deref(), Some("UTC"));

        set_in(&root, "Asia/Tokyo", false).unwrap();
        assert_eq!(current_in(&root).as_deref(), Some("Asia/Tokyo"));
        assert_eq!(std::fs::read_to_string(root.join("etc/rc.conf")).unwrap(), "TIMEZONE=\"Asia/Tokyo\"\n");
        assert_eq!(std::fs::metadata(root.join("etc/rc.conf")).unwrap().permissions().mode() & 0o777, 0o640);
        assert!(!root.join("etc/timezone").exists(), "made only where the system has one");

        // As FreeBSD keeps it, and Debian's file beside.
        std::fs::remove_file(root.join("etc/localtime")).unwrap();
        std::fs::write(root.join("etc/timezone"), "Etc/UTC\n").unwrap();
        set_in(&root, "Asia/Tokyo", true).unwrap();
        assert_eq!(std::fs::read(root.join("etc/localtime")).unwrap(), b"TZif2");
        assert_eq!(current_in(&root).as_deref(), Some("Asia/Tokyo"));
        assert_eq!(std::fs::read_to_string(root.join("etc/timezone")).unwrap(), "Asia/Tokyo\n");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
