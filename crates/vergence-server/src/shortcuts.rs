//! A window's own commands as keys while one of its regions has its keyboard
//! (bus v51, web milestone 2): a browser's page takes what is typed, but
//! Ctrl+T still opens a tab, Ctrl+L still goes to the address. The keys are
//! matched where every app's are (vergence_protocol::commands::command_for_key).
//!
//! Editing keys (Cut, Copy, Paste, Select All, Undo, Redo) stay the region's:
//! they act on what has the keyboard, the page's text.

use vergence_protocol::commands::{Command, KeyMods};
use vergence_seat::keyboard::Mods;

/// The window's command these keys are, if one.
pub fn command_for_key(commands: &[Command], terminal: bool, sym: u32, mods: Mods) -> Option<u32> {
    let mods = KeyMods { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo };
    vergence_protocol::commands::command_for_key(commands, terminal, sym, mods, false)
}
