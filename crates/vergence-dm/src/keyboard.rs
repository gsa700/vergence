//! The computer's keyboard layout: one for the login screen, every session
//! and the text consoles, so a password is typed the same everywhere.
//!
//! Read from /etc/vconsole.conf (XKBLAYOUT, XKBVARIANT, XKBOPTIONS; on Debian
//! a link to /etc/default/keyboard), else the console keymap (Void's KEYMAP in
//! /etc/rc.conf, FreeBSD's keymap= there, Fedora's KEYMAP) turned into an xkb
//! layout. vdm hands it to the login screen as XKB_DEFAULT_LAYOUT and
//! friends; a session's server reads it here and follows a change.
//!
//! Chosen in Settings from [`LAYOUTS`] and written by vdm ([`set`]). On Void
//! the start-up image takes KEYMAP from rc.conf when it is next made, so a
//! disk's password at start follows then, not at once.

use std::path::Path;

use vergence_types::whole::replace;

/// A layout to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub name: &'static str,
    pub layout: &'static str,
    pub variant: &'static str,
    /// The text console's keymap that types the same (kbd's name).
    pub console: &'static str,
}

const fn c(name: &'static str, layout: &'static str, variant: &'static str, console: &'static str) -> Choice {
    Choice { name, layout, variant, console }
}

/// The layouts offered: each types a to z by itself and has its like on the
/// text console. One that types another script needs a Latin one beside it and
/// a key to change between them (alone, a password in Latin letters could not
/// be typed again): not offered yet.
pub const LAYOUTS: [Choice; 47] = [
    c("Belgian", "be", "", "be-latin1"),
    c("Croatian", "hr", "", "croat"),
    c("Czech", "cz", "", "cz-qwertz"),
    c("Czech, QWERTY", "cz", "qwerty", "cz-lat2"),
    c("Danish", "dk", "", "dk-latin1"),
    c("Dutch", "nl", "", "nl"),
    c("English (UK)", "gb", "", "uk"),
    c("English (US)", "us", "", "us"),
    c("English (US), Colemak", "us", "colemak", "colemak"),
    c("English (US), Colemak-DH", "us", "colemak_dh", "mod-dh-ansi-us"),
    c("English (US), Dvorak", "us", "dvorak", "dvorak"),
    c("English (US), Dvorak for programmers", "us", "dvp", "dvorak-programmer"),
    c("English (US), accents with AltGr", "us", "altgr-intl", "us"),
    c("English (US), international with accent keys", "us", "intl", "us-acentos"),
    c("Estonian", "ee", "", "et"),
    c("Finnish", "fi", "", "fi"),
    c("Finnish, classic", "fi", "classic", "fi"),
    c("French", "fr", "", "fr"),
    c("French, BÉPO", "fr", "bepo", "fr-bepo"),
    c("French (Canada)", "ca", "", "cf"),
    c("French (Switzerland)", "ch", "fr", "fr_CH-latin1"),
    c("German", "de", "", "de-latin1"),
    c("German, no accent keys", "de", "nodeadkeys", "de-latin1-nodeadkeys"),
    c("German, Neo 2", "de", "neo", "neo"),
    c("German (Austria)", "at", "", "de-latin1"),
    c("German (Switzerland)", "ch", "", "sg-latin1"),
    c("Hungarian", "hu", "", "hu"),
    c("Icelandic", "is", "", "is-latin1"),
    c("Irish", "ie", "", "ie"),
    c("Italian", "it", "", "it"),
    c("Japanese", "jp", "", "jp106"),
    c("Latvian", "lv", "", "lv"),
    c("Lithuanian", "lt", "", "lt.baltic"),
    c("Norwegian", "no", "", "no-latin1"),
    c("Polish", "pl", "", "pl2"),
    c("Portuguese", "pt", "", "pt-latin1"),
    c("Portuguese (Brazil)", "br", "", "br-abnt2"),
    c("Romanian", "ro", "", "ro"),
    c("Serbian, Latin letters", "rs", "latin", "sr-latin"),
    c("Slovak", "sk", "", "sk-qwertz"),
    c("Slovak, QWERTY", "sk", "qwerty", "sk-qwerty"),
    c("Slovenian", "si", "", "slovene"),
    c("Spanish", "es", "", "es"),
    c("Spanish (Latin America)", "latam", "", "la-latin1"),
    c("Swedish", "se", "", "sv-latin1"),
    c("Turkish", "tr", "", "trq"),
    c("Turkish, F", "tr", "f", "trf"),
];

/// The offered layout of this name and variant.
pub fn offered(layout: &str, variant: &str) -> Option<&'static Choice> {
    LAYOUTS.iter().find(|c| c.layout == layout && c.variant == variant)
}

/// The files the layout is kept in: looked at for a change.
pub const FILES: [&str; 2] = ["/etc/vconsole.conf", "/etc/rc.conf"];

/// An xkb layout, variant and options (empty: xkb's default).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub layout: String,
    pub variant: String,
    pub options: String,
}

/// A console keymap's name as an xkb layout: the part before '-', '.' or
/// '_' ("de-latin1", "us.kbd", "fr_CH" ...), with the names that differ.
pub fn layout_of_keymap(keymap: &str) -> Option<String> {
    let keymap = keymap.trim().trim_matches('"');
    if let Some(c) = LAYOUTS.iter().find(|c| c.console == keymap && c.variant.is_empty()) {
        return Some(c.layout.to_string());
    }
    let base = keymap.trim().trim_matches('"').split(['-', '.', '_']).next()?.to_lowercase();
    let xkb = match base.as_str() {
        "" => return None,
        "en" | "defkeymap" => "us",
        "uk" => "gb",
        "dk" => "dk",
        "sg" => "ch",
        "jp106" => "jp",
        other if other.len() == 2 => other,
        _ => return None,
    };
    Some(xkb.to_string())
}

/// `KEY=value` lines (sh-style, quotes taken off).
fn values(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with('#') {
                return None;
            }
            l.split_once('=')
                .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').trim_matches('\'').to_string()))
        })
        .collect()
}

/// From the files' texts (vconsole.conf, rc.conf), for testing.
pub fn from_texts(vconsole: &str, rc_conf: &str) -> Option<Layout> {
    let v = values(vconsole);
    let get = |k: &str| v.iter().find(|(n, _)| n == k).map(|(_, x)| x.clone()).unwrap_or_default();
    let r = values(rc_conf);
    // Void's own file, changed by hand since [`set`] wrote both, is the newer word.
    let by_hand = r
        .iter()
        .find(|(n, k)| n == "KEYMAP" && !k.is_empty())
        .is_some_and(|(_, k)| !get("KEYMAP").is_empty() && *k != get("KEYMAP"));
    if by_hand {
        return from_texts("", rc_conf);
    }
    if !get("XKBLAYOUT").is_empty() {
        return Some(Layout { layout: get("XKBLAYOUT"), variant: get("XKBVARIANT"), options: get("XKBOPTIONS") });
    }
    let keymap = [get("KEYMAP")]
        .into_iter()
        .chain(r.iter().filter(|(n, _)| n == "KEYMAP" || n == "keymap").map(|(_, x)| x.clone()))
        .find(|k| !k.is_empty())?;
    Some(Layout { layout: layout_of_keymap(&keymap)?, ..Default::default() })
}

/// This machine's.
pub fn system() -> Option<Layout> {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    from_texts(&read("/etc/vconsole.conf"), &read("/etc/rc.conf"))
}

/// Makes `choice` the computer's layout (root).
pub fn set(choice: &Choice) -> Result<(), String> {
    set_in(Path::new("/"), choice)?;
    // The text consoles now, not only from the next start. No keymap there
    // is no reason to say that it failed: what was asked is done.
    if cfg!(target_os = "linux") {
        // Debian makes its keymap from the layout and keeps it, and a start
        // loads the one kept without a look at the layout: made again here.
        // Only made: setupcon cannot load it with a desktop in front, whose
        // console does not say that the others are in Unicode.
        let made = quietly("setupcon", &["-k", "--save-only"])
            .then(|| std::fs::read_to_string("/etc/console-setup/cached_setup_keyboard.sh").ok())
            .flatten()
            .and_then(|script| Some(loaded_by(&script)?.to_string()));
        quietly("loadkeys", &["-q", "-u", made.as_deref().unwrap_or(choice.console)]);
    }
    Ok(())
}

/// Whether a tool of the system's is there and did it.
fn quietly(tool: &str, args: &[&str]) -> bool {
    std::process::Command::new(tool)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The keymap that Debian's script for a start loads.
fn loaded_by(script: &str) -> Option<&str> {
    let named = script.lines().find_map(|l| l.trim_start().strip_prefix("loadkeys '"))?;
    named.split_once('\'').map(|(path, _)| path).filter(|p| p.starts_with('/'))
}

/// The same for the system in the folder `root`, whose consoles are not running.
pub fn set_in(root: &Path, choice: &Choice) -> Result<(), String> {
    let write = |p: &Path, text: String| replace(p, text.as_bytes()).map_err(|e| format!("{}: {e}", p.display()));
    // Void's text consoles and start-up image. Its rc.conf comes with the line
    // as a comment; FreeBSD's has no KEYMAP at all.
    let rc = root.join("etc/rc.conf");
    if let Ok(text) = std::fs::read_to_string(&rc)
        && text.lines().any(|l| names(l.trim_start_matches(['#', ' ']), "KEYMAP"))
    {
        write(&rc, with(&text, "KEYMAP", choice.console))?;
    }
    let kept = root.join("etc/vconsole.conf");
    let text = std::fs::read_to_string(&kept).unwrap_or_default();
    let mut text = with(&with(&text, "XKBLAYOUT", choice.layout), "XKBVARIANT", choice.variant);
    // Debian's (a link to a file its own tools read) names no console keymap.
    if !kept.is_symlink() {
        text = with(&text, "KEYMAP", choice.console);
    }
    write(&kept, text)?;
    // The start-up screen says which one it asks with (data/start-up): the
    // next start-up image takes this along with the layout.
    let named = root.join("usr/share/vergence/start-up/keyboards").join(picture(choice));
    let theme = root.join(START_UP_THEME);
    if theme.is_dir()
        && let Ok(picture) = std::fs::read(named)
    {
        replace(&theme.join("yours.png"), &picture).map_err(|e| format!("{}: {e}", theme.display()))?;
    }
    Ok(())
}

/// The start-up screen's folder, where it is installed.
pub const START_UP_THEME: &str = "usr/share/plymouth/themes/vergence";

/// The name of a layout's picture there.
pub fn picture(c: &Choice) -> String {
    format!("{}{}{}.png", c.layout, if c.variant.is_empty() { "" } else { "-" }, c.variant)
}

fn names(line: &str, key: &str) -> bool {
    line.trim_start().strip_prefix(key).is_some_and(|rest| rest.starts_with('='))
}

fn has(text: &str, key: &str) -> bool {
    text.lines().any(|l| names(l, key))
}

/// `text` with its `key=` lines saying `value` (a word of ours, never one a
/// program sent), or one added at the end.
fn with(text: &str, key: &str, value: &str) -> String {
    let mut out: String =
        text.lines().map(|l| if names(l, key) { format!("{key}=\"{value}\"\n") } else { format!("{l}\n") }).collect();
    if !has(text, key) {
        out += &format!("{key}=\"{value}\"\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_up_screen_names_the_layout() {
        let root = std::env::temp_dir().join(format!("vergence-start-up-{}", std::process::id()));
        let named = root.join("usr/share/vergence/start-up/keyboards");
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::create_dir_all(&named).unwrap();
        std::fs::write(named.join("us-dvorak.png"), b"dvorak").unwrap();
        let (dvorak, yours) = (offered("us", "dvorak").unwrap(), root.join(START_UP_THEME).join("yours.png"));
        set_in(&root, dvorak).unwrap();
        assert!(!yours.exists(), "no such screen here: nothing is made");
        std::fs::create_dir_all(root.join(START_UP_THEME)).unwrap();
        set_in(&root, dvorak).unwrap();
        assert_eq!(std::fs::read(&yours).unwrap(), b"dvorak");
        std::fs::remove_dir_all(&root).unwrap();
        // Each layout has a picture of its own in the checkout.
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/start-up/keyboards");
        let names: std::collections::BTreeSet<_> = LAYOUTS.iter().map(picture).collect();
        assert_eq!(names.len(), LAYOUTS.len());
        assert!(names.iter().all(|n| here.join(n).is_file()));
    }

    #[test]
    fn debians_script_names_its_keymap() {
        let script = "#!/bin/sh\nkbd_mode '-u' < '/dev/tty1' \nloadkeys '/etc/console-setup/cached_UTF-8_del.kmap.gz' > '/dev/null' \n";
        assert_eq!(loaded_by(script), Some("/etc/console-setup/cached_UTF-8_del.kmap.gz"));
        assert_eq!(loaded_by("#!/bin/sh\n"), None);
        assert_eq!(loaded_by("loadkeys '-u' '/a'\n"), None);
    }

    #[test]
    fn each_choice_once_and_a_plain_word() {
        for (i, a) in LAYOUTS.iter().enumerate() {
            assert!(
                LAYOUTS[i + 1..].iter().all(|b| b.name != a.name && (b.layout, b.variant) != (a.layout, a.variant))
            );
            for w in [a.layout, a.variant, a.console] {
                assert!(w.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)), "{w}");
            }
        }
        assert_eq!(offered("de", "nodeadkeys").map(|c| c.console), Some("de-latin1-nodeadkeys"));
        assert!(offered("ru", "").is_none() && offered("de", "; reboot").is_none());
    }

    #[test]
    fn a_change_is_read_back_and_a_later_one_by_hand_wins() {
        let root = std::env::temp_dir().join(format!("vergence-keyboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("etc/default")).unwrap();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_default();
        let now = || from_texts(&read("etc/vconsole.conf"), &read("etc/rc.conf")).unwrap();

        // Void: KEYMAP comes empty, and there is no vconsole.conf.
        std::fs::write(root.join("etc/rc.conf"), "# KEYMAP=x\nKEYMAP=\nTTYS=2\n").unwrap();
        set_in(&root, offered("us", "dvorak").unwrap()).unwrap();
        assert_eq!(read("etc/rc.conf"), "# KEYMAP=x\nKEYMAP=\"dvorak\"\nTTYS=2\n");
        assert_eq!((now().layout.as_str(), now().variant.as_str()), ("us", "dvorak"));
        set_in(&root, offered("de", "").unwrap()).unwrap();
        assert_eq!((now().layout.as_str(), now().variant.as_str()), ("de", ""));
        std::fs::write(root.join("etc/rc.conf"), "KEYMAP=uk\n").unwrap();
        assert_eq!(now().layout, "gb", "changed by hand");

        // Debian: a link, followed and kept; no console keymap in it.
        // As the package has it: a comment, which stays.
        std::fs::write(root.join("etc/rc.conf"), "#KEYMAP=\"es\"\n").unwrap();
        set_in(&root, offered("de", "").unwrap()).unwrap();
        assert_eq!(read("etc/rc.conf"), "#KEYMAP=\"es\"\nKEYMAP=\"de-latin1\"\n");
        std::fs::write(root.join("etc/rc.conf"), "ifconfig_em0=\"DHCP\"\n").unwrap();
        set_in(&root, offered("de", "").unwrap()).unwrap();
        assert_eq!(read("etc/rc.conf"), "ifconfig_em0=\"DHCP\"\n", "FreeBSD's has no such line");
        std::fs::remove_file(root.join("etc/rc.conf")).unwrap();
        std::fs::remove_file(root.join("etc/vconsole.conf")).unwrap();
        let debian = "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"us\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"\"\n";
        std::fs::write(root.join("etc/default/keyboard"), debian).unwrap();
        std::os::unix::fs::symlink("default/keyboard", root.join("etc/vconsole.conf")).unwrap();
        set_in(&root, offered("fr", "bepo").unwrap()).unwrap();
        assert!(root.join("etc/vconsole.conf").is_symlink());
        assert_eq!(
            read("etc/default/keyboard"),
            "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"fr\"\nXKBVARIANT=\"bepo\"\nXKBOPTIONS=\"\"\n"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn layouts_from_the_systems_files() {
        let fedora = "KEYMAP=us\nFONT=eurlatgr\nXKBLAYOUT=us\nXKBOPTIONS=caps:none\n";
        assert_eq!(
            from_texts(fedora, ""),
            Some(Layout { layout: "us".into(), variant: String::new(), options: "caps:none".into() })
        );
        assert_eq!(from_texts("", "# Keymap\nKEYMAP=en\n").map(|l| l.layout), Some("us".into()));
        assert_eq!(from_texts("", "keymap=\"de.kbd\"\n").map(|l| l.layout), Some("de".into()));
        assert_eq!(from_texts("KEYMAP=de-latin1\n", "").map(|l| l.layout), Some("de".into()));
        assert_eq!(from_texts("", "KEYMAP=uk\n").map(|l| l.layout), Some("gb".into()));
        assert_eq!(from_texts("", ""), None);
        assert_eq!(layout_of_keymap("colemak"), None);
    }
}
