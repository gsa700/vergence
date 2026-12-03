//! The kitty keyboard protocol: keys as programs that ask for it read them
//! (Claude Code, Codex, Neovim, fish...). A program pushes flags (`CSI > n
//! u`, grid.rs) and from then on keys that xterm's encoding cannot tell
//! apart (Escape from Alt, Shift+Enter from Enter, Ctrl+I from Tab) arrive
//! as `CSI key ; modifiers u`; with more flags, every key, releases and
//! repeats, the shifted key and the text typed. Without flags, keys go as
//! xterm sends them (input.rs `key_bytes`).
//!
//! Flags: 1 disambiguate, 2 report event types (repeat, release), 4 report
//! alternate keys (the shifted one), 8 report all keys as escape codes, 16
//! report associated text (with 8).

use vergence_ui::{Modifiers, sym};

pub const DISAMBIGUATE: u8 = 1;
pub const EVENT_TYPES: u8 = 2;
pub const ALTERNATES: u8 = 4;
pub const ALL_KEYS: u8 = 8;
pub const TEXT: u8 = 16;
/// The flags this terminal has (a query answers with those in use).
pub const KNOWN: u8 = DISAMBIGUATE | EVENT_TYPES | ALTERNATES | ALL_KEYS | TEXT;

/// What happened to the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Press,
    Repeat,
    Release,
}

/// How a key is written: `CSI number ; mods u`, `CSI number ; mods ~`, or
/// with a letter (`CSI 1 ; mods A`, the arrows and a few others).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    U(u32),
    Tilde(u32),
    Letter(char),
}

const KP_ENTER: u32 = 0xff8d;
const BACK_TAB: u32 = 0xfe20;
const INSERT: u32 = 0xff63;
const F1: u32 = 0xffbe;

/// The keys that are not text: their form, and whether they are one of the
/// three (Enter, Tab, Backspace) a program without "all keys" gets as
/// before unless a modifier is held.
fn functional(key: u32) -> Option<(Form, bool)> {
    Some(match key {
        sym::ESCAPE => (Form::U(27), false),
        sym::RETURN | KP_ENTER => (Form::U(13), true),
        sym::TAB | BACK_TAB => (Form::U(9), true),
        sym::BACKSPACE => (Form::U(127), true),
        INSERT => (Form::Tilde(2), false),
        sym::DELETE => (Form::Tilde(3), false),
        sym::PAGE_UP => (Form::Tilde(5), false),
        sym::PAGE_DOWN => (Form::Tilde(6), false),
        sym::UP => (Form::Letter('A'), false),
        sym::DOWN => (Form::Letter('B'), false),
        sym::RIGHT => (Form::Letter('C'), false),
        sym::LEFT => (Form::Letter('D'), false),
        sym::HOME => (Form::Letter('H'), false),
        sym::END => (Form::Letter('F'), false),
        k if k == F1 => (Form::Letter('P'), false),
        k if k == F1 + 1 => (Form::Letter('Q'), false),
        // F3 as CSI 13 ~: CSI 1 ; m R would read as a cursor position report.
        k if k == F1 + 2 => (Form::Tilde(13), false),
        k if k == F1 + 3 => (Form::Letter('S'), false),
        k if (F1 + 4..F1 + 12).contains(&k) => {
            (Form::Tilde([15, 17, 18, 19, 20, 21, 23, 24][(k - F1 - 4) as usize]), false)
        }
        // The modifier keys themselves (only with "all keys").
        0xffe1 => (Form::U(57441), false),
        0xffe3 => (Form::U(57442), false),
        0xffe9 => (Form::U(57443), false),
        0xffeb => (Form::U(57444), false),
        0xffe2 => (Form::U(57447), false),
        0xffe4 => (Form::U(57448), false),
        0xffea => (Form::U(57449), false),
        0xffec => (Form::U(57450), false),
        0xffe5 => (Form::U(57358), false),
        0xff7f => (Form::U(57360), false),
        _ => return None,
    })
}

fn is_modifier_key(key: u32) -> bool {
    matches!(key, 0xffe1..=0xffee | 0xff7f)
}

/// The modifiers as the protocol counts them: one more than the sum of
/// Shift 1, Alt 2, Ctrl 4, Super 8, Caps Lock 64, Num Lock 128 (the locks
/// only with "all keys", so typing is the same with them on).
fn mods(m: Modifiers, flags: u8, back_tab: bool) -> u32 {
    let mut v = (m.shift || back_tab) as u32 | (m.alt as u32) << 1 | (m.ctrl as u32) << 2 | (m.logo as u32) << 3;
    if flags & ALL_KEYS != 0 {
        v |= (m.caps_lock as u32) << 6 | (m.num_lock as u32) << 7;
    }
    v + 1
}

/// What a key sends under `flags` (not 0), or None: nothing at all for a
/// release or repeat the program did not ask for, or the xterm sequence
/// (the caller's) for a key this protocol leaves as it was (plain typing
/// with only "disambiguate").
pub fn encode(flags: u8, key: u32, text: Option<&str>, m: Modifiers, event: Event) -> Option<Vec<u8>> {
    let event = match event {
        Event::Repeat if flags & EVENT_TYPES == 0 => Event::Press,
        e => e,
    };
    let all = flags & ALL_KEYS != 0;
    let held = m.ctrl || m.alt || m.logo;
    let (form, legacy_three, codepoint_text) = match functional(key) {
        Some((form, three)) => (form, three, None),
        None => {
            // A text key: its character without Shift (a letter's small form).
            let c = char::from_u32(key).filter(|c| !c.is_control())?;
            let base = c.to_lowercase().next().unwrap_or(c);
            (Form::U(base as u32), false, Some(c))
        }
    };
    if event == Event::Release && flags & EVENT_TYPES == 0 {
        return None;
    }
    if is_modifier_key(key) && !all {
        return None;
    }
    let sent = all
        || match (form, codepoint_text) {
            // Escape always, so a program can tell it from Alt.
            (Form::U(27), _) => true,
            // Enter, Tab, Backspace: as before unless a modifier is held.
            _ if legacy_three => m.shift || held || key == BACK_TAB,
            // Text: as before when typed plainly or with Shift alone.
            (_, Some(_)) => held,
            // The arrows and the others: CSI with their modifiers.
            _ => true,
        };
    if !sent {
        return None;
    }
    // Releases only for keys that are not typing, unless every key is sent.
    if event == Event::Release && !all && (legacy_three || (codepoint_text.is_some() && !held)) {
        return None;
    }
    let mv = mods(m, flags, key == BACK_TAB);
    let ev = match event {
        Event::Press => 1,
        Event::Repeat => 2,
        Event::Release => 3,
    };
    // "mods[:event]" where needed; nothing at all for a plain press.
    let mods_field = if ev != 1 {
        format!("{mv}:{ev}")
    } else if mv != 1 {
        mv.to_string()
    } else {
        String::new()
    };
    let out = match form {
        Form::U(n) => {
            let mut s = format!("\x1b[{n}");
            if flags & ALTERNATES != 0
                && m.shift
                && let Some(c) = codepoint_text
                && c as u32 != n
            {
                s.push_str(&format!(":{}", c as u32));
            }
            let typed = text.filter(|t| all && flags & TEXT != 0 && event != Event::Release && !t.is_empty());
            match (mods_field.is_empty(), typed) {
                (true, None) => {}
                (_, None) => s.push_str(&format!(";{mods_field}")),
                (_, Some(t)) => {
                    // The modifiers' field is written out (1 for none) when text follows it.
                    let points: Vec<String> = t.chars().map(|c| (c as u32).to_string()).collect();
                    let mods_field = if mods_field.is_empty() { "1" } else { mods_field.as_str() };
                    s.push_str(&format!(";{mods_field};{}", points.join(":")));
                }
            }
            s.push('u');
            s
        }
        Form::Tilde(n) => {
            if mods_field.is_empty() {
                format!("\x1b[{n}~")
            } else {
                format!("\x1b[{n};{mods_field}~")
            }
        }
        Form::Letter(c) => {
            if mods_field.is_empty() {
                format!("\x1b[{c}")
            } else {
                format!("\x1b[1;{mods_field}{c}")
            }
        }
    };
    Some(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers =
        Modifiers { shift: false, ctrl: false, alt: false, logo: false, caps_lock: false, num_lock: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };

    fn k(flags: u8, key: u32, text: Option<&str>, m: Modifiers, e: Event) -> Option<String> {
        encode(flags, key, text, m, e).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn disambiguate() {
        let d = |key, text, m| k(DISAMBIGUATE, key, text, m, Event::Press);
        // What xterm cannot tell apart.
        assert_eq!(d(sym::ESCAPE, None, NONE).as_deref(), Some("\x1b[27u"));
        assert_eq!(d(sym::RETURN, None, SHIFT).as_deref(), Some("\x1b[13;2u"), "Shift+Enter");
        assert_eq!(d(sym::RETURN, None, CTRL).as_deref(), Some("\x1b[13;5u"));
        assert_eq!(d(sym::TAB, None, CTRL).as_deref(), Some("\x1b[9;5u"));
        assert_eq!(d(0xfe20, None, SHIFT).as_deref(), Some("\x1b[9;2u"), "Shift+Tab");
        assert_eq!(d('a' as u32, None, CTRL).as_deref(), Some("\x1b[97;5u"));
        assert_eq!(d('i' as u32, None, CTRL).as_deref(), Some("\x1b[105;5u"), "Ctrl+I, not Tab");
        assert_eq!(d('[' as u32, None, CTRL).as_deref(), Some("\x1b[91;5u"), "Ctrl+[, not Escape");
        assert_eq!(d('x' as u32, Some("x"), ALT).as_deref(), Some("\x1b[120;3u"));
        assert_eq!(d('A' as u32, None, Modifiers { shift: true, ctrl: true, ..NONE }).as_deref(), Some("\x1b[97;6u"));
        // As before: typing, plain Enter, Tab and Backspace (the caller's xterm bytes).
        assert_eq!(d('a' as u32, Some("a"), NONE), None);
        assert_eq!(d('A' as u32, Some("A"), SHIFT), None);
        assert_eq!(d(sym::RETURN, None, NONE), None);
        assert_eq!(d(sym::BACKSPACE, None, NONE), None);
        // The arrows and the others, with their modifiers.
        assert_eq!(d(sym::UP, None, NONE).as_deref(), Some("\x1b[A"));
        assert_eq!(d(sym::LEFT, None, CTRL).as_deref(), Some("\x1b[1;5D"));
        assert_eq!(d(sym::DELETE, None, SHIFT).as_deref(), Some("\x1b[3;2~"));
        assert_eq!(d(0xffbe + 2, None, NONE).as_deref(), Some("\x1b[13~"), "F3");
        assert_eq!(d(0xffbe, None, ALT).as_deref(), Some("\x1b[1;3P"), "Alt+F1");
        // The modifier keys alone: nothing without "all keys".
        assert_eq!(d(0xffe1, None, SHIFT), None);
        // No releases asked for.
        assert_eq!(k(DISAMBIGUATE, sym::ESCAPE, None, NONE, Event::Release), None);
        assert_eq!(k(DISAMBIGUATE, sym::ESCAPE, None, NONE, Event::Repeat).as_deref(), Some("\x1b[27u"));
    }

    #[test]
    fn event_types() {
        let f = DISAMBIGUATE | EVENT_TYPES;
        assert_eq!(k(f, sym::ESCAPE, None, NONE, Event::Repeat).as_deref(), Some("\x1b[27;1:2u"));
        assert_eq!(k(f, sym::ESCAPE, None, NONE, Event::Release).as_deref(), Some("\x1b[27;1:3u"));
        assert_eq!(k(f, sym::UP, None, CTRL, Event::Release).as_deref(), Some("\x1b[1;5:3A"));
        // Typing's releases only with "all keys".
        assert_eq!(k(f, 'a' as u32, Some("a"), NONE, Event::Release), None);
        assert_eq!(k(f, sym::RETURN, None, NONE, Event::Release), None);
    }

    #[test]
    fn all_keys_alternates_and_text() {
        let f = DISAMBIGUATE | ALL_KEYS;
        assert_eq!(k(f, 'a' as u32, Some("a"), NONE, Event::Press).as_deref(), Some("\x1b[97u"));
        assert_eq!(k(f, sym::RETURN, None, NONE, Event::Press).as_deref(), Some("\x1b[13u"));
        assert_eq!(k(f, 0xffe1, None, SHIFT, Event::Press).as_deref(), Some("\x1b[57441;2u"), "Shift itself");
        let f = f | ALTERNATES | TEXT;
        assert_eq!(k(f, 'A' as u32, Some("A"), SHIFT, Event::Press).as_deref(), Some("\x1b[97:65;2;65u"));
        assert_eq!(k(f, 'a' as u32, Some("a"), NONE, Event::Press).as_deref(), Some("\x1b[97;1;97u"));
        let f = f | EVENT_TYPES;
        assert_eq!(k(f, 'a' as u32, Some("a"), NONE, Event::Release).as_deref(), Some("\x1b[97;1:3u"));
        // The locks are told only with "all keys".
        let caps = Modifiers { caps_lock: true, ..NONE };
        assert_eq!(
            k(DISAMBIGUATE, 'a' as u32, None, Modifiers { ctrl: true, ..caps }, Event::Press).as_deref(),
            Some("\x1b[97;5u")
        );
        assert_eq!(k(f, 'a' as u32, Some("a"), caps, Event::Press).as_deref(), Some("\x1b[97;65;97u"));
    }
}
