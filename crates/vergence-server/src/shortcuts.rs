//! A window's own commands as keys while one of its regions has its keyboard
//! (bus v51, web milestone 2): a browser's page takes what is typed, but
//! Ctrl+T still opens a tab, Ctrl+L still goes to the address. Each command's
//! keys are the ones its app menu shows (its own, else its role's, with Shift
//! added in a terminal: commands::keys_for).
//!
//! Editing keys (Cut, Copy, Paste, Select All, Undo, Redo) stay the region's:
//! they act on what has the keyboard, the page's text. Only keys with Ctrl,
//! Alt or Super, or a function key, are taken: a plain letter is typing.

use vergence_protocol::commands::{Command, Role, keys_for};
use vergence_seat::keyboard::Mods;

/// The window's command these keys are, if one.
pub fn command_for_key(commands: &[Command], terminal: bool, sym: u32, mods: Mods) -> Option<u32> {
    let key = key_name(sym)?;
    if !(mods.ctrl || mods.alt || mods.logo || key.starts_with('F') && key.len() > 1) {
        return None;
    }
    commands.iter().filter(|c| c.enabled && !editing(c.role)).find_map(|c| {
        let own = if c.keys.is_empty() { c.role.info().map_or("", |i| i.keys) } else { c.keys.as_str() };
        let keys = keys_for(c.role, own, terminal);
        matches(&keys, &key, mods).then_some(c.id)
    })
}

/// The roles that act on the text where the keyboard is.
fn editing(role: Role) -> bool {
    matches!(role, Role::Cut | Role::Copy | Role::Paste | Role::SelectAll | Role::Undo | Role::Redo)
}

/// A key symbol as app menus name keys ("T", "1", ",", "F5", "Escape").
pub fn key_name(sym: u32) -> Option<String> {
    Some(match sym {
        0x61..=0x7a => ((sym as u8 - 0x20) as char).to_string(),
        0x21..=0x60 | 0x7b..=0x7e => (sym as u8 as char).to_string(),
        0xffbe..=0xffc9 => format!("F{}", sym - 0xffbe + 1),
        0xff1b => "Escape".into(),
        0xffff => "Delete".into(),
        0xff0d => "Return".into(),
        // Shift+Tab arrives as ISO_Left_Tab: the same key.
        0xff09 | 0xfe20 => "Tab".into(),
        0xff08 => "BackSpace".into(),
        0xff50 => "Home".into(),
        0xff57 => "End".into(),
        0xff51 => "Left".into(),
        0xff52 => "Up".into(),
        0xff53 => "Right".into(),
        0xff54 => "Down".into(),
        0xff55 => "Page_Up".into(),
        0xff56 => "Page_Down".into(),
        _ => return None,
    })
}

/// Whether keys written as a menu writes them ("Ctrl+Shift+S", "Ctrl++";
/// several, "Ctrl+Page Down, Ctrl+Tab") are this key with these modifiers.
/// A key's name may be written with a space or an underscore ("Page Down").
fn matches(keys: &str, key: &str, mods: Mods) -> bool {
    if keys.contains(", ") {
        return keys.split(", ").any(|k| matches(k, key, mods));
    }
    if keys.is_empty() {
        return false;
    }
    let key = &key.replace('_', " ");
    // "Ctrl++": the key is "+" itself.
    let (head, last) = match keys.strip_suffix("++") {
        Some(h) => (h, "+"),
        None => match keys.rsplit_once('+') {
            Some((h, l)) => (h, l),
            None => ("", keys),
        },
    };
    let (mut ctrl, mut alt, mut shift, mut logo) = (false, false, false, false);
    for m in head.split('+').filter(|m| !m.is_empty()) {
        match m {
            "Ctrl" => ctrl = true,
            "Alt" => alt = true,
            "Shift" => shift = true,
            "Super" => logo = true,
            _ => return false,
        }
    }
    (ctrl, alt, shift, logo) == (mods.ctrl, mods.alt, mods.shift, mods.logo)
        && last.replace('_', " ").eq_ignore_ascii_case(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, shift: bool) -> Mods {
        Mods { ctrl, alt: false, shift, logo: false }
    }

    fn commands() -> Vec<Command> {
        vec![
            Command::role(1, Role::NewTab),
            Command::role(2, Role::CloseTab),
            Command::own(3, "View", "Reload", "Ctrl+R"),
            Command::own(4, "View", "Address", "Ctrl+L"),
            Command::role(5, Role::Copy),
            Command::own(6, "View", "Full screen", "F11"),
        ]
    }

    #[test]
    fn a_command_by_its_keys() {
        let c = commands();
        assert_eq!(command_for_key(&c, false, 0x74, mods(true, false)), Some(1)); // Ctrl+T
        assert_eq!(command_for_key(&c, false, 0x77, mods(true, false)), Some(2)); // Ctrl+W
        assert_eq!(command_for_key(&c, false, 0x72, mods(true, false)), Some(3)); // Ctrl+R
        assert_eq!(command_for_key(&c, false, 0x6c, mods(true, false)), Some(4)); // Ctrl+L
        assert_eq!(command_for_key(&c, false, 0xffc8, mods(false, false)), Some(6)); // F11
    }

    #[test]
    fn tabs_by_either_key() {
        let mut next = Command::role(7, Role::NextTab);
        next.keys = "Ctrl+Page Down, Ctrl+Tab".into();
        let c = vec![next, Command::role(8, Role::PreviousTab)];
        assert_eq!(command_for_key(&c, false, 0xff56, mods(true, false)), Some(7)); // Ctrl+Page Down
        assert_eq!(command_for_key(&c, false, 0xff09, mods(true, false)), Some(7)); // Ctrl+Tab
        assert_eq!(command_for_key(&c, false, 0xff55, mods(true, false)), Some(8)); // the role's own Ctrl+Page Up
    }

    #[test]
    fn typing_and_editing_stay_the_regions() {
        let c = commands();
        assert_eq!(command_for_key(&c, false, 0x74, mods(false, false)), None); // t
        assert_eq!(command_for_key(&c, false, 0x63, mods(true, false)), None); // Ctrl+C: the page's copy
        assert_eq!(command_for_key(&c, false, 0x74, mods(true, true)), None); // Ctrl+Shift+T: not New tab
        assert_eq!(command_for_key(&c, false, 0x71, mods(true, false)), None); // Ctrl+Q: not listed
    }

    #[test]
    fn a_terminal_adds_shift() {
        let c = commands();
        assert_eq!(command_for_key(&c, true, 0x54, mods(true, true)), Some(1)); // Ctrl+Shift+T
        assert_eq!(command_for_key(&c, true, 0x74, mods(true, false)), None);
    }

    #[test]
    fn keys_as_menus_write_them() {
        assert!(matches("Ctrl++", "+", mods(true, false)));
        assert!(matches("Ctrl+,", ",", mods(true, false)));
        assert!(!matches("Ctrl+Shift+S", "S", mods(true, false)));
        assert!(!matches("Hyper+S", "S", mods(true, false)));
        assert_eq!(key_name(0x2c).as_deref(), Some(","));
        assert_eq!(key_name(0x41).as_deref(), Some("A"));
        assert_eq!(key_name(0x61).as_deref(), Some("A"));
    }
}
