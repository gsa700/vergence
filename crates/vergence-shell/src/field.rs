//! A one-line text field's text, caret and selection, and what the editing
//! keys do to them: the search field of the menus ([`crate::appmenu`]) and
//! of the launcher ([`crate::launcher`]), which edit as any field does.

use crate::appmenu::Key;

/// The most letters a field holds.
const MOST: usize = 60;

/// The text, the caret and the other end of the selection (byte offsets in
/// the text, the same where nothing is selected).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
}

impl Field {
    /// Nothing typed (spaces alone find nothing).
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    pub fn clear(&mut self) {
        *self = Field::default();
    }

    /// The whole text replaced, the caret after it.
    pub fn set(&mut self, text: String) {
        (self.caret, self.anchor) = (text.len(), text.len());
        self.text = text;
    }

    /// A key a field knows: whether the text changed. None: not a field's key.
    pub fn key(&mut self, key: Key) -> Option<bool> {
        let (a, b) = self.selection();
        match key {
            // A selection collapses to that end, else a letter on.
            Key::Left => self.move_caret(if a != b { a } else { self.prev(self.caret) }, false),
            Key::Right => self.move_caret(if a != b { b } else { self.next(self.caret) }, false),
            Key::SelectLeft => self.move_caret(self.prev(self.caret), true),
            Key::SelectRight => self.move_caret(self.next(self.caret), true),
            Key::Home | Key::SelectHome => self.move_caret(0, key == Key::SelectHome),
            Key::End | Key::SelectEnd => self.move_caret(self.text.len(), key == Key::SelectEnd),
            Key::SelectAll => (self.anchor, self.caret) = (0, self.text.len()),
            Key::Delete => return Some(self.delete(false, false)),
            Key::Back => return Some(self.delete(true, false)),
            Key::BackWord => return Some(self.delete(true, true)),
            Key::Char(c) if !c.is_control() => return Some(self.insert(c.encode_utf8(&mut [0; 4]))),
            _ => return None,
        }
        Some(false)
    }

    /// The selection, in order.
    pub fn selection(&self) -> (usize, usize) {
        let (a, b) = (self.caret.min(self.text.len()), self.anchor.min(self.text.len()));
        (a.min(b), a.max(b))
    }

    /// The selected text, for Copy (none selected: none).
    pub fn selected(&self) -> Option<String> {
        let (a, b) = self.selection();
        (a != b).then(|| self.text[a..b].to_string())
    }

    /// Cut: the selected text taken out and given back.
    pub fn cut(&mut self) -> Option<String> {
        let t = self.selected()?;
        self.delete(true, false);
        Some(t)
    }

    /// Paste: the text's first line, over the selection. True if any went in.
    pub fn paste(&mut self, text: &str) -> bool {
        let line: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
        !line.is_empty() && self.insert(&line)
    }

    /// The caret put at byte `at` of the text (a click; `extend`: Shift or a drag).
    pub fn place(&mut self, at: usize, extend: bool) {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        self.move_caret(at, extend);
    }

    /// `text` over the selection, as much as the field holds.
    fn insert(&mut self, text: &str) -> bool {
        let (a, b) = self.selection();
        let room = MOST.saturating_sub(self.text.chars().count() - self.text[a..b].chars().count());
        let text: String = text.chars().take(room).collect();
        if text.is_empty() && a == b {
            return false;
        }
        self.text.replace_range(a..b, &text);
        self.move_caret(a + text.len(), false);
        true
    }

    /// Backspace (`back`) or Delete: the selection, else the letter (or,
    /// `word`, the word) beside the caret. True if anything went.
    fn delete(&mut self, back: bool, word: bool) -> bool {
        let (mut a, mut b) = self.selection();
        if a == b {
            if back {
                a = if word { self.word_start(a) } else { self.prev(a) };
            } else {
                b = self.next(b);
            }
        }
        if a == b {
            return false;
        }
        self.text.replace_range(a..b, "");
        self.move_caret(a, false);
        true
    }

    /// Moves the caret (`extend`: the selection's end alone).
    fn move_caret(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    fn prev(&self, at: usize) -> usize {
        self.text[..at.min(self.text.len())].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        let at = at.min(self.text.len());
        self.text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
    }

    /// Where the word before `at` starts (spaces before it included).
    fn word_start(&self, at: usize) -> usize {
        let trimmed = self.text[..at].trim_end();
        trimmed.rfind(char::is_whitespace).map_or(0, |i| i + 1)
    }
}
