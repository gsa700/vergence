//! Commands by role (app settings milestone 1): what a native app's menu
//! holds. An app does not send "a menu"; it sends commands, each either a
//! **role** the desktop knows (Copy, New tab, Settings ...) or one of its
//! own (a menu's name, a label, keys). A role's menu, label and keys come
//! from [`ROLES`], here, for every app: the server draws them from this
//! table whatever the app sent, so Copy is called Copy, sits in Edit and is
//! Ctrl+C in every app.
//!
//! One rule bends the keys, the same way in every app that asks for it:
//! a **terminal** (an app whose Ctrl+letter keys belong to the programs it
//! runs) gets Shift added to each Ctrl+letter key ([`keys_for`]): Ctrl+T is
//! Ctrl+Shift+T there. Copy and Paste keep Ctrl+C and Ctrl+V: a terminal
//! copies with them while text is selected and passes them on otherwise.

/// What a command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// One of the app's own: its menu and label are what it sent.
    Own,
    About,
    Settings,
    Quit,
    NewWindow,
    NewTab,
    Open,
    Save,
    SaveAs,
    Print,
    CloseTab,
    CloseWindow,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindNext,
    Replace,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FullScreen,
    NextTab,
    PreviousTab,
}

/// Where a role goes, what it is called, its keys. `menu` "" is the menu's
/// own part (About and Settings at the top, Quit at the bottom); `{app}` in a
/// label is the app's name.
pub struct RoleInfo {
    pub role: Role,
    pub code: u16,
    pub menu: &'static str,
    pub label: &'static str,
    pub keys: &'static str,
}

/// Every role, in the order each menu lists them.
pub const ROLES: &[RoleInfo] = &[
    RoleInfo { role: Role::About, code: 1, menu: "", label: "About {app}", keys: "" },
    RoleInfo { role: Role::Settings, code: 2, menu: "", label: "Settings…", keys: "Ctrl+," },
    RoleInfo { role: Role::Quit, code: 3, menu: "", label: "Quit {app}", keys: "Ctrl+Q" },
    RoleInfo { role: Role::NewWindow, code: 10, menu: "File", label: "New window", keys: "Ctrl+N" },
    RoleInfo { role: Role::NewTab, code: 11, menu: "File", label: "New tab", keys: "Ctrl+T" },
    RoleInfo { role: Role::Open, code: 12, menu: "File", label: "Open…", keys: "Ctrl+O" },
    RoleInfo { role: Role::Save, code: 13, menu: "File", label: "Save", keys: "Ctrl+S" },
    RoleInfo { role: Role::SaveAs, code: 14, menu: "File", label: "Save as…", keys: "Ctrl+Shift+S" },
    RoleInfo { role: Role::Print, code: 15, menu: "File", label: "Print…", keys: "Ctrl+P" },
    RoleInfo { role: Role::CloseTab, code: 16, menu: "File", label: "Close tab", keys: "Ctrl+W" },
    RoleInfo { role: Role::CloseWindow, code: 17, menu: "File", label: "Close window", keys: "Ctrl+Shift+W" },
    RoleInfo { role: Role::Undo, code: 20, menu: "Edit", label: "Undo", keys: "Ctrl+Z" },
    RoleInfo { role: Role::Redo, code: 21, menu: "Edit", label: "Redo", keys: "Ctrl+Shift+Z" },
    RoleInfo { role: Role::Cut, code: 22, menu: "Edit", label: "Cut", keys: "Ctrl+X" },
    RoleInfo { role: Role::Copy, code: 23, menu: "Edit", label: "Copy", keys: "Ctrl+C" },
    RoleInfo { role: Role::Paste, code: 24, menu: "Edit", label: "Paste", keys: "Ctrl+V" },
    RoleInfo { role: Role::SelectAll, code: 25, menu: "Edit", label: "Select all", keys: "Ctrl+A" },
    RoleInfo { role: Role::Find, code: 26, menu: "Edit", label: "Find…", keys: "Ctrl+F" },
    RoleInfo { role: Role::FindNext, code: 27, menu: "Edit", label: "Find next", keys: "Ctrl+G" },
    RoleInfo { role: Role::Replace, code: 28, menu: "Edit", label: "Replace…", keys: "Ctrl+H" },
    RoleInfo { role: Role::ZoomIn, code: 30, menu: "View", label: "Zoom in", keys: "Ctrl+=" },
    RoleInfo { role: Role::ZoomOut, code: 31, menu: "View", label: "Zoom out", keys: "Ctrl+-" },
    RoleInfo { role: Role::ZoomReset, code: 32, menu: "View", label: "Actual size", keys: "Ctrl+0" },
    RoleInfo { role: Role::FullScreen, code: 33, menu: "View", label: "Full screen", keys: "F11" },
    RoleInfo { role: Role::NextTab, code: 40, menu: "Tab", label: "Next tab", keys: "Ctrl+Page Down" },
    RoleInfo { role: Role::PreviousTab, code: 41, menu: "Tab", label: "Previous tab", keys: "Ctrl+Page Up" },
];

/// The menus every app's menu lists first, in this order; an app's own
/// menus follow them in the order it first names them.
pub const MENUS: &[&str] = &["File", "Edit", "View", "Tab"];

impl Role {
    pub fn info(self) -> Option<&'static RoleInfo> {
        ROLES.iter().find(|r| r.role == self)
    }

    pub fn code(self) -> u16 {
        self.info().map_or(0, |i| i.code)
    }

    pub fn from_code(code: u16) -> Option<Role> {
        if code == 0 {
            return Some(Role::Own);
        }
        ROLES.iter().find(|r| r.code == code).map(|r| r.role)
    }
}

/// One command of a window's menu: an id the app chose (unique in the
/// window, not 0), its role, and for its own commands the menu, label and
/// keys (ignored for a role: [`ROLES`] says). `enabled`: it can be chosen
/// now; `checked`: a switch, on or off (None: not a switch); `featured`: one
/// of the app's everyday few, shown on the menu's first panel (the rest are
/// under All commands, as in GNOME Terminal's menu; see
/// app settings milestone 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub id: u32,
    pub role: Role,
    pub menu: String,
    pub label: String,
    pub keys: String,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub featured: bool,
}

impl Command {
    /// A role's command.
    pub fn role(id: u32, role: Role) -> Command {
        Command {
            id,
            role,
            menu: String::new(),
            label: String::new(),
            keys: String::new(),
            enabled: true,
            checked: None,
            featured: false,
        }
    }

    /// One of the app's own.
    pub fn own(id: u32, menu: &str, label: &str, keys: &str) -> Command {
        Command {
            id,
            role: Role::Own,
            menu: menu.into(),
            label: label.into(),
            keys: keys.into(),
            enabled: true,
            checked: None,
            featured: false,
        }
    }

    pub fn enabled(mut self, on: bool) -> Command {
        self.enabled = on;
        self
    }

    pub fn checked(mut self, on: bool) -> Command {
        self.checked = Some(on);
        self
    }

    /// One of the app's everyday few.
    pub fn featured(mut self) -> Command {
        self.featured = true;
        self
    }

    /// What names it across runs (ids are the app's and may change): a
    /// role by its code, one of its own by menu and label. The desktop keeps
    /// the commands a user added to an app's first panel by this.
    pub fn key(&self) -> String {
        match self.role.info() {
            Some(i) => format!("role:{}", i.code),
            None => format!("{}/{}", self.menu, self.label),
        }
    }

    /// The menu it goes in ("" the menu's own part), as shown.
    pub fn menu_shown(&self) -> &str {
        match self.role.info() {
            Some(i) => i.menu,
            None => &self.menu,
        }
    }

    /// About named otherwise: a core app's is "About Vergence" (its version
    /// is Vergence's, shown in Settings › About). Every other role keeps the
    /// desktop's words whatever an app sends.
    pub fn labeled(mut self, label: &str) -> Command {
        self.label = label.into();
        self
    }

    /// Its label as shown, `{app}` filled in; About's own, if it gave one.
    pub fn label_shown(&self, app: &str) -> String {
        match self.role.info() {
            Some(_) if self.role == Role::About && !self.label.is_empty() => self.label.clone(),
            Some(i) => i.label.replace("{app}", app),
            None => self.label.clone(),
        }
    }

    /// Its role's keys among the window's commands `all`, Shift added in a
    /// terminal. Close window is Ctrl+W where the window has no tabs to
    /// close with it (no Close tab among its commands), as people expect of
    /// a window with one thing in it; Ctrl+Shift+W beside Close tab.
    fn role_keys(&self, all: &[Command], terminal: bool) -> Option<String> {
        let i = self.role.info()?;
        let keys = match i.role {
            Role::CloseWindow if !all.iter().any(|c| c.role == Role::CloseTab) => "Ctrl+W",
            _ => i.keys,
        };
        Some(keys_for(i.role, keys, terminal))
    }

    /// The keys it answers to, among the window's commands `all`: its own
    /// if it names any (a role may add to its keys: "Ctrl+Page Down,
    /// Ctrl+Tab"), else its role's.
    pub fn keys_in(&self, all: &[Command], terminal: bool) -> String {
        if self.keys.is_empty() {
            self.role_keys(all, terminal).unwrap_or_default()
        } else {
            keys_for(self.role, &self.keys, terminal)
        }
    }

    /// Its keys as its menu shows them, among the window's commands `all`:
    /// a role's from the table; an app's own, unless they are taken: by a
    /// role this window has (no app gives its own Close tab's keys to
    /// something else), by the desktop's lines of every menu (Quit,
    /// Settings), or by the editing keys every field answers. A role the
    /// window does not have takes nothing: Ctrl+H is History in a browser
    /// and Hidden files in a file manager, Replace only where there is one.
    /// An own command with several keys shows its first; the others work.
    pub fn keys_shown_in(&self, all: &[Command], terminal: bool) -> String {
        if let Some(keys) = self.role_keys(all, terminal) {
            return keys;
        }
        // Of several keys ("Enter, Alt+Down") the first is the one shown.
        let first = self.keys.split(", ").next().unwrap_or_default();
        let everywhere = |r: Role| edits(r) || matches!(r, Role::Quit | Role::Settings);
        let taken = ROLES.iter().filter(|r| !r.keys.is_empty()).any(|r| {
            let here = all.iter().find(|c| c.role == r.role);
            let keys = match here {
                Some(c) => c.role_keys(all, terminal).unwrap_or_default(),
                None if everywhere(r.role) => keys_for(r.role, r.keys, terminal),
                None => return false,
            };
            keys == first
        });
        if taken { String::new() } else { first.to_string() }
    }
}

/// A role's keys in an app: in a terminal, Ctrl+letter becomes
/// Ctrl+Shift+letter, except Copy and Paste.
pub fn keys_for(role: Role, keys: &str, terminal: bool) -> String {
    if !terminal || matches!(role, Role::Copy | Role::Paste) {
        return keys.to_string();
    }
    match keys.strip_prefix("Ctrl+") {
        Some(rest) if rest.len() == 1 && rest.chars().all(|c| c.is_ascii_alphabetic()) => format!("Ctrl+Shift+{rest}"),
        _ => keys.to_string(),
    }
}

/// The modifier keys held with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyMods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Super (logo) key.
    pub logo: bool,
}

/// The window's command these keys are, if one: the one place a key becomes
/// a command, for the server (a window whose region has the keyboard), the
/// toolkit (a key no control used) and a terminal alike. Each command's keys
/// are [`Command::keys_in`]: its own, else its role's, with Shift added in a
/// terminal. A command that is off is not found.
///
/// Only keys with Ctrl, Alt or Super, or a function key, are commands here:
/// a plain key is typing, or the app's own. `editing`: whether Cut, Copy,
/// Paste, Select All, Undo and Redo count; not where what has the keyboard
/// does them itself (a page's text).
pub fn command_for_key(commands: &[Command], terminal: bool, sym: u32, mods: KeyMods, editing: bool) -> Option<u32> {
    let key = key_name(sym)?;
    if !(mods.ctrl || mods.alt || mods.logo || key.starts_with('F') && key.len() > 1) {
        return None;
    }
    commands
        .iter()
        .filter(|c| c.enabled && (editing || !edits(c.role)))
        .find_map(|c| keys_match(&c.keys_in(commands, terminal), &key, mods).then_some(c.id))
}

/// The roles that act on the text where the keyboard is.
fn edits(role: Role) -> bool {
    matches!(role, Role::Cut | Role::Copy | Role::Paste | Role::SelectAll | Role::Undo | Role::Redo)
}

/// A key symbol as app menus name keys ("T", "1", ",", "F5", "Escape"). The
/// keypad's keys are their twins: its Enter is Return, its + is +.
pub fn key_name(sym: u32) -> Option<String> {
    Some(match sym {
        0x61..=0x7a => ((sym as u8 - 0x20) as char).to_string(),
        0x21..=0x60 | 0x7b..=0x7e => (sym as u8 as char).to_string(),
        0x20 => "Space".into(),
        0xffbe..=0xffc9 => format!("F{}", sym - 0xffbe + 1),
        0xff1b => "Escape".into(),
        0xffff | 0xff9f => "Delete".into(),
        0xff0d | 0xff8d => "Return".into(),
        // Shift+Tab arrives as ISO_Left_Tab: the same key.
        0xff09 | 0xfe20 => "Tab".into(),
        0xff08 => "BackSpace".into(),
        0xff50 | 0xff95 => "Home".into(),
        0xff57 | 0xff9c => "End".into(),
        0xff51 | 0xff96 => "Left".into(),
        0xff52 | 0xff97 => "Up".into(),
        0xff53 | 0xff98 => "Right".into(),
        0xff54 | 0xff99 => "Down".into(),
        0xff55 | 0xff9a => "Page_Up".into(),
        0xff56 | 0xff9b => "Page_Down".into(),
        // The keypad's * + - . / and digits.
        0xffaa..=0xffaf | 0xffb0..=0xffb9 => ((sym - 0xff80) as u8 as char).to_string(),
        _ => return None,
    })
}

/// Whether keys written as a menu writes them ("Ctrl+Shift+S", "Ctrl++";
/// several, "Ctrl+Page Down, Ctrl+Tab") are this key with these modifiers.
/// A key's name may be written with a space or an underscore ("Page Down").
/// "+" is also the "=" key: Ctrl++ zooms in where the menu says Ctrl+=,
/// whether it came from the keypad or with Shift.
pub fn keys_match(keys: &str, key: &str, mods: KeyMods) -> bool {
    if keys.contains(", ") {
        return keys.split(", ").any(|k| keys_match(k, key, mods));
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
    let last = last.replace('_', " ");
    // The Enter key is Return by its symbol's name; menus say Enter.
    let last = if last.eq_ignore_ascii_case("Enter") { "Return".to_string() } else { last };
    if key == "+" && last == "=" {
        return (ctrl, alt, logo) == (mods.ctrl, mods.alt, mods.logo);
    }
    (ctrl, alt, shift, logo) == (mods.ctrl, mods.alt, mods.shift, mods.logo) && last.eq_ignore_ascii_case(key)
}

/// A key's name as menus write it that some key can be: one printable
/// character, or one of the named keys ([`key_name`]'s, and Enter).
fn key_named(name: &str) -> bool {
    const NAMED: &[&str] = &[
        "Escape",
        "Delete",
        "Return",
        "Enter",
        "Tab",
        "BackSpace",
        "Backspace",
        "Home",
        "End",
        "Left",
        "Up",
        "Right",
        "Down",
        "Page Up",
        "Page Down",
        "Space",
    ];
    let name = name.replace('_', " ");
    let function = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
    function
        || NAMED.iter().any(|k| k.eq_ignore_ascii_case(&name))
        || (name.chars().count() == 1 && name.chars().all(|c| c.is_ascii_graphic()))
}

/// What is wrong with a window's command table as a table of keys, a line
/// each (none: nothing): keys no key can be ("Ctrl+Retrun", "Hyper+S"), and
/// keys two commands both answer to (the first in the table would take
/// them, the other never). For the check that reads every app's table
/// (`vctl commands`): a key written wrong is a shortcut that silently
/// does nothing.
pub fn table_faults(commands: &[Command], terminal: bool) -> Vec<String> {
    let mut faults = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for c in commands {
        let label = c.label_shown("");
        for keys in c.keys_in(commands, terminal).split(", ").filter(|k| !k.is_empty()) {
            let (head, last) = match keys.strip_suffix("++") {
                Some(h) => (h, "+"),
                None => keys.rsplit_once('+').unwrap_or(("", keys)),
            };
            let mods_ok =
                head.split('+').filter(|m| !m.is_empty()).all(|m| matches!(m, "Ctrl" | "Alt" | "Shift" | "Super"));
            if !mods_ok || !key_named(last) {
                faults.push(format!("{label}: no key is \"{keys}\""));
                continue;
            }
            let same = keys.to_ascii_lowercase().replace('_', " ");
            match seen.iter().find(|(k, _)| *k == same) {
                Some((_, other)) => faults.push(format!("{label}: {keys} is {other}'s too")),
                None => seen.push((same, label.clone())),
            }
        }
    }
    faults
}

/// The most commands a window may send, and the longest label, menu name and keys.
pub const MAX_COMMANDS: usize = 256;
pub const MAX_LABEL: usize = 80;

/// Menu text as the server accepts it: control characters made spaces,
/// trimmed, and cut with "…" to fit [`MAX_LABEL`] bytes.
pub fn fit_text(t: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = t.trim();
    if t.len() <= MAX_LABEL {
        return t.to_string();
    }
    let mut end = MAX_LABEL - '…'.len_utf8();
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", t[..end].trim_end())
}

/// A window's commands as the server accepts them, whatever a program made:
/// text within [`MAX_LABEL`] (cut with "…"), no control characters, at most
/// [`MAX_COMMANDS`], no id 0 or an id used twice (the first kept), none of
/// its own without a label. The server ends the connection of a program
/// that sends anything else, so a menu built from what people named (file
/// names, bookmarks) would close every window it has.
pub fn fit_commands(commands: Vec<Command>) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::with_capacity(commands.len().min(MAX_COMMANDS));
    for mut c in commands {
        if out.len() == MAX_COMMANDS {
            break;
        }
        c.menu = fit_text(&c.menu);
        c.label = fit_text(&c.label);
        c.keys = fit_text(&c.keys);
        if c.id == 0 || out.iter().any(|o| o.id == c.id) || (c.role == Role::Own && c.label.is_empty()) {
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, shift: bool) -> KeyMods {
        KeyMods { ctrl, shift, ..KeyMods::default() }
    }

    fn some_commands() -> Vec<Command> {
        vec![
            Command::role(1, Role::NewTab),
            Command::role(2, Role::CloseTab),
            Command::own(3, "View", "Reload", "Ctrl+R"),
            Command::own(4, "View", "Address", "Ctrl+L"),
            Command::role(5, Role::Copy),
            Command::own(6, "View", "Full screen", "F11"),
            Command::role(9, Role::ZoomIn),
            Command::role(10, Role::ZoomOut),
            Command::own(11, "View", "Off", "Ctrl+K").enabled(false),
        ]
    }

    #[test]
    fn a_command_by_its_keys() {
        let c = some_commands();
        assert_eq!(command_for_key(&c, false, 0x74, mods(true, false), false), Some(1)); // Ctrl+T
        assert_eq!(command_for_key(&c, false, 0x77, mods(true, false), false), Some(2)); // Ctrl+W
        assert_eq!(command_for_key(&c, false, 0x72, mods(true, false), false), Some(3)); // Ctrl+R
        assert_eq!(command_for_key(&c, false, 0x6c, mods(true, false), false), Some(4)); // Ctrl+L
        assert_eq!(command_for_key(&c, false, 0xffc8, mods(false, false), false), Some(6)); // F11
        assert_eq!(command_for_key(&c, false, 0x6b, mods(true, false), true), None, "a command that is off");
    }

    #[test]
    fn tabs_by_either_key() {
        let mut next = Command::role(7, Role::NextTab);
        next.keys = "Ctrl+Page Down, Ctrl+Tab".into();
        let c = vec![next, Command::role(8, Role::PreviousTab)];
        assert_eq!(command_for_key(&c, false, 0xff56, mods(true, false), false), Some(7)); // Ctrl+Page Down
        assert_eq!(command_for_key(&c, false, 0xff09, mods(true, false), false), Some(7)); // Ctrl+Tab
        assert_eq!(command_for_key(&c, false, 0xff55, mods(true, false), false), Some(8)); // the role's own Ctrl+Page Up
    }

    #[test]
    fn typing_stays_typing_and_editing_is_asked_for() {
        let c = some_commands();
        assert_eq!(command_for_key(&c, false, 0x74, mods(false, false), true), None); // t
        assert_eq!(command_for_key(&c, false, 0x63, mods(true, false), false), None); // Ctrl+C: the page's copy
        assert_eq!(command_for_key(&c, false, 0x63, mods(true, false), true), Some(5)); // Ctrl+C: the app's
        assert_eq!(command_for_key(&c, false, 0x74, mods(true, true), true), None); // Ctrl+Shift+T: not New tab
        assert_eq!(command_for_key(&c, false, 0x71, mods(true, false), true), None); // Ctrl+Q: not listed
    }

    #[test]
    fn a_terminal_adds_shift_to_its_commands() {
        let c = some_commands();
        assert_eq!(command_for_key(&c, true, 0x54, mods(true, true), false), Some(1)); // Ctrl+Shift+T
        assert_eq!(command_for_key(&c, true, 0x74, mods(true, false), false), None);
    }

    #[test]
    fn keys_as_menus_write_them() {
        assert!(keys_match("Ctrl++", "+", mods(true, false)));
        assert!(keys_match("Ctrl+,", ",", mods(true, false)));
        assert!(!keys_match("Ctrl+Shift+S", "S", mods(true, false)));
        assert!(!keys_match("Hyper+S", "S", mods(true, false)));
        assert_eq!(key_name(0x2c).as_deref(), Some(","));
        assert_eq!(key_name(0x41).as_deref(), Some("A"));
        assert_eq!(key_name(0x61).as_deref(), Some("A"));
    }

    #[test]
    fn the_keypad_and_plus_zoom() {
        let c = some_commands();
        // Ctrl+= as the menu says; Ctrl++ (Shift held) and the keypad's + and -.
        assert_eq!(command_for_key(&c, false, 0x3d, mods(true, false), false), Some(9));
        assert_eq!(command_for_key(&c, false, 0x2b, mods(true, true), false), Some(9));
        assert_eq!(command_for_key(&c, false, 0xffab, mods(true, false), false), Some(9));
        assert_eq!(command_for_key(&c, false, 0xffad, mods(true, false), false), Some(10));
        assert_eq!(key_name(0xff8d).as_deref(), Some("Return"));
        assert_eq!(key_name(0xffb0).as_deref(), Some("0"));
        assert_eq!(key_name(0xffaa).as_deref(), Some("*"));
        assert_eq!(key_name(0xfe20).as_deref(), Some("Tab"));
    }

    #[test]
    fn every_role_has_one_code_and_a_known_menu() {
        let mut codes: Vec<u16> = ROLES.iter().map(|r| r.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), ROLES.len());
        for r in ROLES {
            assert!(r.menu.is_empty() || MENUS.contains(&r.menu), "{}", r.label);
            assert_eq!(Role::from_code(r.code), Some(r.role));
        }
        assert_eq!(Role::from_code(0), Some(Role::Own));
        assert_eq!(Role::from_code(999), None);
    }

    #[test]
    fn a_role_is_the_same_whatever_the_app_sends() {
        let c = Command {
            id: 1,
            role: Role::Copy,
            menu: "Stuff".into(),
            label: "Duplicate".into(),
            keys: "Ctrl+D".into(),
            enabled: true,
            checked: None,
            featured: false,
        };
        assert_eq!(c.key(), "role:23");
        assert_eq!(Command::own(2, "Tab", "Split", "").key(), "Tab/Split");
        assert_eq!(
            (c.menu_shown(), c.label_shown("Terminal").as_str(), c.keys_shown_in(&[], false).as_str()),
            ("Edit", "Copy", "Ctrl+C")
        );
        assert_eq!(Command::role(2, Role::Quit).label_shown("Terminal"), "Quit Terminal");
    }

    #[test]
    fn a_terminal_shifts_ctrl_letters_but_not_copy_and_paste() {
        assert_eq!(Command::role(1, Role::NewTab).keys_shown_in(&[], true), "Ctrl+Shift+T");
        assert_eq!(Command::role(1, Role::Copy).keys_shown_in(&[], true), "Ctrl+C");
        assert_eq!(Command::role(1, Role::Paste).keys_shown_in(&[], true), "Ctrl+V");
        assert_eq!(Command::role(1, Role::Settings).keys_shown_in(&[], true), "Ctrl+,");
        assert_eq!(Command::role(1, Role::About).label_shown("Files"), "About Files");
        assert_eq!(Command::role(1, Role::About).labeled("About Vergence").label_shown("Files"), "About Vergence");
        assert_eq!(Command::role(1, Role::Redo).keys_shown_in(&[], true), "Ctrl+Shift+Z");
        assert_eq!(Command::role(1, Role::NewTab).keys_shown_in(&[], false), "Ctrl+T");
    }

    #[test]
    fn an_app_cannot_take_the_keys_of_a_role_it_has() {
        let tabs = [Command::role(9, Role::NewTab), Command::role(8, Role::Replace)];
        // The editing keys, Quit's and Settings' are taken in every window.
        assert_eq!(Command::own(1, "Tab", "Split", "Ctrl+C").keys_shown_in(&[], false), "");
        assert_eq!(Command::own(1, "Tab", "Split", "Ctrl+Q").keys_shown_in(&[], false), "");
        assert_eq!(Command::own(1, "Tab", "Split", "Ctrl+Shift+T").keys_shown_in(&tabs, true), "");
        assert_eq!(
            Command::own(1, "Tab", "Split side by side", "Ctrl+Shift+R").keys_shown_in(&tabs, true),
            "Ctrl+Shift+R"
        );
        // Ctrl+H is Replace's only where there is a Replace.
        assert_eq!(Command::own(1, "View", "Hidden files", "Ctrl+H").keys_shown_in(&tabs, false), "");
        assert_eq!(Command::own(1, "View", "Hidden files", "Ctrl+H").keys_shown_in(&[], false), "Ctrl+H");
        // Several keys: the first is shown, each one works.
        let open = [Command::own(1, "File", "Open", "Enter, Alt+Down, Ctrl+Down")];
        assert_eq!(open[0].keys_shown_in(&open, false), "Enter");
        let alt = KeyMods { alt: true, ..KeyMods::default() };
        assert_eq!(command_for_key(&open, false, 0xff54, alt, true), Some(1));
    }

    #[test]
    fn a_table_of_keys_is_checked() {
        let good = [
            Command::role(1, Role::NewTab),
            Command::own(2, "View", "Reload", "Ctrl+R, F5"),
            Command::own(3, "File", "Open", "Enter, Alt+Down"),
            Command::own(4, "View", "Zoom in", "Ctrl++"),
            Command::own(5, "Go", "Next", "Ctrl+Page Down"),
            Command::own(6, "View", "No keys", ""),
        ];
        assert_eq!(table_faults(&good, false), Vec::<String>::new());
        let bad = [
            Command::own(1, "View", "Reload", "Ctrl+Retrun"),
            Command::own(2, "View", "Odd", "Hyper+S"),
            Command::role(3, Role::NewTab),
            Command::own(4, "Tab", "Tree", "Ctrl+T"),
        ];
        assert_eq!(
            table_faults(&bad, false),
            ["Reload: no key is \"Ctrl+Retrun\"", "Odd: no key is \"Hyper+S\"", "Tree: Ctrl+T is New tab's too"]
        );
        // Enter is the Return key, whatever the menu calls it.
        let ctrl = KeyMods { ctrl: true, ..KeyMods::default() };
        assert!(keys_match("Ctrl+Enter", "Return", ctrl));
    }

    #[test]
    fn close_window_is_ctrl_w_where_there_are_no_tabs() {
        let one = [Command::role(1, Role::CloseWindow)];
        let tabbed = [Command::role(1, Role::CloseWindow), Command::role(2, Role::CloseTab)];
        let ctrl = KeyMods { ctrl: true, ..KeyMods::default() };
        let ctrl_shift = KeyMods { ctrl: true, shift: true, ..KeyMods::default() };
        assert_eq!(one[0].keys_shown_in(&one, false), "Ctrl+W");
        assert_eq!(command_for_key(&one, false, 0x77, ctrl, false), Some(1));
        assert_eq!(tabbed[0].keys_shown_in(&tabbed, false), "Ctrl+Shift+W");
        assert_eq!(command_for_key(&tabbed, false, 0x77, ctrl, false), Some(2));
        assert_eq!(command_for_key(&tabbed, false, 0x57, ctrl_shift, false), Some(1));
    }
}
