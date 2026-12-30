//! A shortcut kept in a file: to a page, or to a computer of Vergence Remote's.
//!
//! A `[Desktop Entry]` of `Type=Link`, which names a place and no command, so
//! that opening one runs nothing the file chose. The desktop, FileView, Navigate's
//! drags and Remote write and read them here alone: what is not one of the two is
//! no shortcut to any of them.
//!
//! A computer's address, `vergence-remote:DEST`, is for these files alone: no
//! program says that it opens such links (`x-scheme-handler`), so a page or a
//! document cannot send anyone to another computer with one.

use std::path::Path;

const REMOTE: &str = "vergence-remote:";

/// What a drag of a computer from Remote's list carries: its destination.
pub const COMPUTER_KIND: &str = "text/x-vergence-computer";

/// The longest file read as one.
const MOST: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// On the web, or a file: its address.
    Page(String),
    /// A destination as ssh takes it ([`destination`]).
    Computer(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub name: String,
    pub to: To,
    /// An icon's name.
    pub icon: String,
}

/// An SSH destination that may be kept: no spaces, no option-like start, no
/// shell's characters (it goes to ssh after `--`, never to a shell).
pub fn destination(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !host.starts_with('-')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || "@.-_:[]".contains(c))
}

/// What a computer is called under its icon: its name without the account and the
/// domain; an address made of numbers whole.
pub fn short_name(host: &str) -> String {
    let at = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let numbers = at.contains(':') || at.starts_with('[') || at.chars().all(|c| c.is_ascii_digit() || c == '.');
    let name = if numbers { at } else { at.split('.').next().unwrap_or(at) };
    if name.is_empty() { host.to_string() } else { name.to_string() }
}

/// The shortcut in a file's text.
pub fn parse(text: &str) -> Option<Shortcut> {
    let mut in_entry = false;
    let (mut link, mut name, mut url, mut icon) = (false, None, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| in_entry) else { continue };
        match k.trim() {
            "Type" => link = v.trim() == "Link",
            "Name" => name = Some(v.trim().to_string()),
            "URL" => url = Some(v.trim().to_string()),
            "Icon" => icon = Some(v.trim().to_string()),
            _ => {}
        }
    }
    let url = url.filter(|_| link)?;
    let to = To::from_address(&url)?;
    let name: String = name.unwrap_or(url).chars().filter(|c| !c.is_control()).take(120).collect();
    let icon = icon.filter(|i| !i.is_empty()).unwrap_or_else(|| to.icon().into());
    Some(Shortcut { name, to, icon })
}

/// The shortcut in this file, if it is named as one and is one.
pub fn read(path: &Path) -> Option<Shortcut> {
    if path.extension().is_none_or(|e| e != "desktop") {
        return None;
    }
    // (A plain file only: one so named may be a pipe or a device, which would hang.)
    parse(&String::from_utf8(crate::read_regular(path, MOST).ok()?).ok()?)
}

impl To {
    /// The place as a file's `URL` has it.
    pub fn address(&self) -> String {
        match self {
            To::Page(url) => url.clone(),
            To::Computer(host) => format!("{REMOTE}{host}"),
        }
    }

    pub fn from_address(url: &str) -> Option<To> {
        match url.strip_prefix(REMOTE) {
            Some(host) => destination(host).then(|| To::Computer(host.to_string())),
            None => ["https://", "http://", "file:///"]
                .iter()
                .any(|s| url.starts_with(s))
                .then(|| To::Page(url.to_string())),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            To::Page(_) => "vergence-browser",
            To::Computer(_) => "vergence-remote-viewer",
        }
    }

    /// The file's text for a shortcut there.
    fn text(&self, name: &str) -> String {
        let one_line = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
        let (name, address, icon) = (one_line(name), one_line(&self.address()), self.icon());
        format!("[Desktop Entry]\nType=Link\nName={name}\nURL={address}\nIcon={icon}\n")
    }
}

/// Makes a shortcut in `dir`: a new file, never over one ("Name 2" where the
/// name is taken). The file's name.
pub fn make(dir: &Path, name: &str, to: &To) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Write};
    let base: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .trim_start_matches('.')
        .chars()
        .take(80)
        .collect();
    let base = if base.is_empty() { "Page".to_string() } else { base };
    for n in 1..100 {
        let end = if n == 1 { String::new() } else { format!(" {n}") };
        let file = format!("{base}{end}.desktop");
        match std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(&file)) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(to.text(&format!("{name}{end}")).as_bytes()) {
                    // (Half a shortcut is none.)
                    let _ = std::fs::remove_file(dir.join(&file));
                    return Err(e);
                }
                return Ok(file);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::new(ErrorKind::AlreadyExists, "there are too many of that name"))
}

/// The shortcut to `to` that is in `dir` already, if one is.
pub fn found(dir: &Path, to: &To) -> Option<Shortcut> {
    std::fs::read_dir(dir).ok()?.flatten().take(10_000).filter_map(|e| read(&e.path())).find(|s| s.to == *to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_s_is_kept_to_the_web_and_files() {
        let to = To::Page("https://example.com/sb-102".into());
        let text = to.text("Restoring a \nHeathkit");
        assert!(!text.contains("\n\n") && text.contains("Name=Restoring a Heathkit"), "{text}");
        let s = parse(&text).unwrap();
        assert_eq!((s.name.as_str(), &s.to, s.icon.as_str()), ("Restoring a Heathkit", &to, "vergence-browser"));
        assert_eq!(parse("[Desktop Entry]\nType=Link\nName=x\nURL=javascript:alert(1)\n"), None);
        assert_eq!(parse("[Desktop Entry]\nType=Application\nName=x\nURL=https://a\nExec=sh\n"), None);
        assert_eq!(parse("[Other]\nType=Link\nURL=https://a\n"), None);
    }

    #[test]
    fn a_computer_s_holds_a_destination_and_nothing_else() {
        for host in ["kepler", "user@kepler.example", "user@192.0.2.7", "user@[2001:db8::7]", "::1"] {
            let to = To::Computer(host.into());
            let s = parse(&to.text("kepler")).unwrap();
            assert_eq!((s.to, s.icon.as_str()), (to, "vergence-remote-viewer"));
        }
        for bad in ["", "-oProxyCommand=x", "a b", "a;b", "a$(b)", "a/b", "a%20b", "a\"b", "//kepler", "ké"] {
            assert_eq!(
                parse(&format!("[Desktop Entry]\nType=Link\nName=x\nURL=vergence-remote:{bad}\n")),
                None,
                "{bad}"
            );
        }
    }

    #[test]
    fn computers_are_called_by_their_short_names() {
        for (host, name) in [
            ("kepler", "kepler"),
            ("user@kepler.example", "kepler"),
            ("user@192.0.2.7", "192.0.2.7"),
            ("2001:db8::7", "2001:db8::7"),
            ("user@[2001:db8::7]", "[2001:db8::7]"),
            ("user@", "user@"),
        ] {
            assert_eq!(short_name(host), name);
        }
    }

    #[test]
    fn made_beside_one_of_that_name_and_found_again() {
        let dir = std::env::temp_dir().join(format!("vergence-shortcut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (one, two) = (To::Computer("a@kepler.example".into()), To::Computer("b@kepler.example".into()));
        assert_eq!(make(&dir, "kepler", &one).unwrap(), "kepler.desktop");
        assert_eq!(found(&dir, &two), None);
        assert_eq!(make(&dir, "kepler", &two).unwrap(), "kepler 2.desktop");
        assert_eq!(found(&dir, &two).unwrap().name, "kepler 2");
        assert_eq!(read(&dir.join("kepler.desktop")).unwrap().to, one);
        // Whatever it is called, in this folder and not hidden.
        let odd = make(&dir, "../.x/y", &one).unwrap();
        assert!(!odd.contains('/') && !odd.starts_with('.') && dir.join(&odd).is_file(), "{odd}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
