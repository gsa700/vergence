//! A window's own commands as keys while one of its regions has its keyboard
//! (bus v51, web milestone 2): a browser's page takes what is typed, but
//! Ctrl+T still opens a tab, Ctrl+L still goes to the address. The keys are
//! matched where every app's are (vergence_protocol::commands::command_for_key).
//!
//! Editing keys (Cut, Copy, Paste, Select All, Undo, Redo) stay the region's:
//! they act on what has the keyboard, the page's text.

use vergence_protocol::commands::{Command, KeyMods, Role, key_name, keys_for, keys_match};
use vergence_seat::keyboard::Mods;

/// Whether these keys are Quit's: the desktop's line of every app's menu, so
/// the desktop's key in every app (Ctrl+Q; with Shift in a terminal, whose
/// Ctrl+Q is the program's).
pub fn is_quit(terminal: bool, sym: u32, mods: Mods) -> bool {
    let (Some(key), Some(info)) = (key_name(sym), Role::Quit.info()) else { return false };
    let mods = KeyMods { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo };
    keys_match(&keys_for(Role::Quit, info.keys, terminal), &key, mods)
}

/// The window's command these keys are, if one.
pub fn command_for_key(commands: &[Command], terminal: bool, sym: u32, mods: Mods) -> Option<u32> {
    let mods = KeyMods { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo };
    vergence_protocol::commands::command_for_key(commands, terminal, sym, mods, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, shift: bool) -> Mods {
        Mods { ctrl, alt: false, shift, logo: false }
    }

    #[test]
    fn quit_is_ctrl_q_and_shifted_in_a_terminal() {
        assert!(is_quit(false, 0x71, mods(true, false)));
        assert!(!is_quit(false, 0x51, mods(true, true)));
        assert!(!is_quit(false, 0x71, mods(false, false)), "q is typing");
        assert!(is_quit(true, 0x51, mods(true, true)));
        assert!(!is_quit(true, 0x71, mods(true, false)), "Ctrl+Q is the program's in a terminal");
    }
}
