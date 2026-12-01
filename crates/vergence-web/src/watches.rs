//! What changed: pages, or parts of pages, the person watches (a price, a
//! version number, a forum thread). Each is read again in the background by
//! a view of the service's own that nobody sees, with Protection on and the
//! site's cookies (prices need the page's scripts, replies need its
//! sign-in), hourly, daily or weekly; what changed since it was last read is
//! kept until the person has looked at it, and notified only where they
//! asked for that. Kept on this computer only; no service anywhere checks.
//!
//! A part is found again by a path to its element (its id, or each parent's
//! tag and place among its kind), made when it was chosen; its text is what
//! is compared. A whole page compares its text by lines: those that went
//! and those that came are the change.

use std::path::Path;

use vergence_protocol::web::Every;

/// The longest text kept of a page or part (what is past it is not
/// compared: a page's top is what changes that matter are in, mostly).
pub const MAX_TEXT: usize = 64 * 1024;

/// The most watches kept.
pub const MAX_WATCHES: usize = 200;

/// The most lines a whole page's change names, each way.
const CHANGE_LINES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Watch {
    pub id: u64,
    pub uri: String,
    pub title: String,
    /// The part's text when it was chosen (empty: the whole page), and the
    /// path to its element.
    pub part: String,
    pub path: String,
    pub every: Every,
    pub notify: bool,
    /// When it was last read, and last found changed (seconds since 1970).
    pub checked: u64,
    pub changed: u64,
    /// The text as last read (empty: not read yet).
    pub text: String,
    /// The last change, as it was and as it came; looked at or not.
    pub before: String,
    pub after: String,
    pub seen: bool,
    pub error: String,
}

impl Watch {
    /// Due for reading again at `now`.
    pub fn due(&self, now: u64) -> bool {
        self.checked == 0 || now.saturating_sub(self.checked) >= self.every.seconds()
    }
}

/// A page's or part's text as compared: each line's spaces made one, empty
/// lines gone, at most [`MAX_TEXT`].
pub fn tidy(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        if out.len() + line.len() + 1 > MAX_TEXT {
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// What changed between two texts of a whole page: the lines that went, and
/// those that came (each at most [`CHANGE_LINES`], in their order).
pub fn page_change(old: &str, new: &str) -> (String, String) {
    use std::collections::HashMap;
    fn count(t: &str) -> HashMap<&str, i32> {
        let mut m: HashMap<&str, i32> = HashMap::new();
        for l in t.lines() {
            *m.entry(l).or_default() += 1;
        }
        m
    }
    let (mut in_new, mut in_old) = (count(new), count(old));
    let mut went = Vec::new();
    for l in old.lines() {
        match in_new.get_mut(l) {
            Some(n) if *n > 0 => *n -= 1,
            _ => went.push(l),
        }
    }
    let mut came = Vec::new();
    for l in new.lines() {
        match in_old.get_mut(l) {
            Some(n) if *n > 0 => *n -= 1,
            _ => came.push(l),
        }
    }
    let join = |v: Vec<&str>| v.into_iter().take(CHANGE_LINES).collect::<Vec<_>>().join("\n");
    (join(went), join(came))
}

/// Every watch.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Watches {
    list: Vec<Watch>,
}

impl Watches {
    pub fn get(&self, id: u64) -> Option<&Watch> {
        self.list.iter().find(|w| w.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Watch> {
        self.list.iter_mut().find(|w| w.id == id)
    }

    /// Most recently changed first, then most recently added.
    pub fn all(&self) -> Vec<&Watch> {
        let mut v: Vec<&Watch> = self.list.iter().collect();
        v.sort_by(|a, b| b.changed.cmp(&a.changed).then(b.id.cmp(&a.id)));
        v
    }

    /// `uri` watched, whole (`path` empty) or the part at `path` whose text
    /// is `part`; read first as `text` if known. The same page or part again:
    /// the watch it has. None past [`MAX_WATCHES`].
    pub fn add(&mut self, uri: &str, title: &str, part: &str, path: &str, text: &str, now: u64) -> Option<u64> {
        if let Some(w) = self.list.iter().find(|w| w.uri == uri && w.path == path) {
            return Some(w.id);
        }
        if self.list.len() >= MAX_WATCHES {
            return None;
        }
        let id = self.list.iter().map(|w| w.id).max().unwrap_or(0) + 1;
        let text = tidy(text);
        self.list.push(Watch {
            id,
            uri: uri.into(),
            title: crate::cut(title, crate::trails::MAX_TITLE),
            part: tidy(part),
            path: path.into(),
            checked: if text.is_empty() { 0 } else { now },
            text,
            seen: true,
            ..Watch::default()
        });
        Some(id)
    }

    pub fn set(&mut self, id: u64, every: Every, notify: bool) -> bool {
        let Some(w) = self.get_mut(id) else { return false };
        let changed = (w.every, w.notify) != (every, notify);
        (w.every, w.notify) = (every, notify);
        changed
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.list.len();
        self.list.retain(|w| w.id != id);
        self.list.len() != before
    }

    /// Those due at `now` (`all`: every one, due or not).
    pub fn due(&self, now: u64, all: bool) -> Vec<u64> {
        self.list.iter().filter(|w| all || w.due(now)).map(|w| w.id).collect()
    }

    /// Read at `now`: its title and text. True if it changed (the first
    /// reading is not a change: there was nothing to compare).
    pub fn read(&mut self, id: u64, now: u64, title: &str, text: &str) -> bool {
        let Some(w) = self.get_mut(id) else { return false };
        let text = tidy(text);
        w.checked = now;
        w.error.clear();
        if !title.trim().is_empty() {
            w.title = crate::cut(title.trim(), crate::trails::MAX_TITLE);
        }
        if w.text.is_empty() || text == w.text {
            if w.text.is_empty() {
                w.text = text;
            }
            return false;
        }
        (w.before, w.after) =
            if w.path.is_empty() { page_change(&w.text, &text) } else { (w.text.clone(), text.clone()) };
        w.text = text;
        w.changed = now;
        w.seen = false;
        true
    }

    /// Could not be read at `now`, and why (tried again when next due).
    pub fn failed(&mut self, id: u64, now: u64, why: &str) {
        if let Some(w) = self.get_mut(id) {
            w.checked = now;
            w.error = why.chars().take(200).collect();
        }
    }

    /// Every change looked at; true if any was new.
    pub fn seen_all(&mut self) -> bool {
        let mut any = false;
        for w in &mut self.list {
            any |= !w.seen;
            w.seen = true;
        }
        any
    }

    /// As the file keeps them: "watch <id> <hour|day|week> <notify 0|1>
    /// <checked> <changed> <seen 0|1> <uri>", then "title", "part", "path",
    /// "text", "before", "after" and "error" lines, each value with its
    /// backslashes and line breaks escaped.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for w in &self.list {
            let every = match w.every {
                Every::Hour => "hour",
                Every::Day => "day",
                Every::Week => "week",
            };
            out.push_str(&format!(
                "watch {} {every} {} {} {} {} {}\n",
                w.id, w.notify as u8, w.checked, w.changed, w.seen as u8, w.uri
            ));
            for (key, value) in [
                ("title", &w.title),
                ("part", &w.part),
                ("path", &w.path),
                ("text", &w.text),
                ("before", &w.before),
                ("after", &w.after),
                ("error", &w.error),
            ] {
                if !value.is_empty() {
                    out.push_str(&format!("{key} {}\n", escape(value)));
                }
            }
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped.
    pub fn parse(text: &str) -> Watches {
        let mut list: Vec<Watch> = Vec::new();
        // The lines that follow a watch's line are its own; a watch line
        // that makes no sense takes its lines with it.
        let mut taking = false;
        for line in text.lines() {
            let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
            if key == "watch" {
                taking = false;
                let f: Vec<&str> = rest.splitn(7, ' ').collect();
                if f.len() < 7 {
                    continue;
                }
                let every = match f[1] {
                    "hour" => Every::Hour,
                    "week" => Every::Week,
                    _ => Every::Day,
                };
                let (Ok(id), Ok(checked), Ok(changed)) = (f[0].parse(), f[3].parse(), f[4].parse()) else { continue };
                if list.iter().any(|w| w.id == id) || !crate::trails::kept(f[6]) || list.len() >= MAX_WATCHES {
                    continue;
                }
                list.push(Watch {
                    id,
                    uri: f[6].into(),
                    every,
                    notify: f[2] == "1",
                    checked,
                    changed,
                    seen: f[5] == "1",
                    ..Watch::default()
                });
                taking = true;
                continue;
            }
            let Some(w) = list.last_mut().filter(|_| taking) else { continue };
            let value = unescape(rest);
            match key {
                "title" => w.title = value,
                "part" => w.part = value,
                "path" => w.path = value,
                "text" => w.text = value,
                "before" => w.before = value,
                "after" => w.after = value,
                "error" => w.error = value,
                _ => {}
            }
        }
        Watches { list }
    }

    pub fn load(path: &Path) -> Watches {
        std::fs::read_to_string(path).map(|t| Watches::parse(&t)).unwrap_or_default()
    }

    /// Written to `path`, owner-only (what the person watches is theirs).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("new");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(self.text().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The script that finds what is selected in a page and tells its element's
/// path and text ("sel", the path, the text; or "err" and why), run in our
/// own world, told over `handler`.
pub fn selection_script(handler: &str) -> String {
    format!(
        r##"(function () {{
  var tell = function (s) {{ window.webkit.messageHandlers.{handler}.postMessage(s); }};
  var s = window.getSelection();
  if (!s || s.isCollapsed || !s.toString().trim()) {{ tell("err\nnothing is selected"); return; }}
  var n = s.getRangeAt(0).commonAncestorContainer;
  if (n.nodeType !== 1) n = n.parentElement;
  if (!n || n === document.documentElement) n = document.body;
  var path = [];
  for (var e = n; e && e.nodeType === 1 && e !== document.body; e = e.parentElement) {{
    if (e.id && document.querySelectorAll("#" + CSS.escape(e.id)).length === 1) {{ path.unshift("#" + CSS.escape(e.id)); break; }}
    var i = 1;
    for (var p = e.previousElementSibling; p; p = p.previousElementSibling) if (p.tagName === e.tagName) i++;
    path.unshift(e.tagName.toLowerCase() + ":nth-of-type(" + i + ")");
  }}
  if (path.length === 0 || path[0].charAt(0) !== "#") path.unshift("body");
  tell("sel\n" + path.join(" > ") + "\n" + (n.innerText || ""));
}})();"##
    )
}

/// The script that reads a watched page's text, or its part's at `path`
/// ("read", the title, the text; or "gone" when the part is not there).
/// Whether the page holds text typed and not sent (a field changed from what
/// the page gave it, or an editable part in focus with text), told to
/// `handler` as "typed\n1" or "typed\n0"; an error says yes (kept, not lost).
pub fn typed_script(handler: &str) -> String {
    format!(
        r##"(function () {{
  var typed = false;
  try {{
    var skip = ["hidden", "checkbox", "radio", "submit", "button", "reset", "image", "file", "range", "color"];
    document.querySelectorAll("input, textarea").forEach(function (e) {{
      if (skip.indexOf((e.type || "").toLowerCase()) < 0 && e.value !== e.defaultValue) typed = true;
    }});
    var a = document.activeElement;
    if (a && a.isContentEditable && (a.innerText || "").trim()) typed = true;
  }} catch (x) {{ typed = true; }}
  window.webkit.messageHandlers.{handler}.postMessage("typed\n" + (typed ? "1" : "0"));
}})();"##
    )
}

pub fn read_script(handler: &str, path: &str) -> String {
    let path = path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r##"(function () {{
  var tell = function (s) {{ window.webkit.messageHandlers.{handler}.postMessage(s); }};
  var title = (document.title || "").replace(/\s+/g, " ");
  var path = "{path}";
  var e = path ? document.querySelector(path) : document.body;
  if (!e) {{ tell("gone\n" + title); return; }}
  tell("read\n" + title + "\n" + (e.innerText || ""));
}})();"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_changes_as_a_whole_the_first_reading_is_not_a_change() {
        let mut w = Watches::default();
        let id = w.add("https://shop.example/psu", "PSU", "$199.99", "#price", "", 100).unwrap();
        assert!(w.get(id).unwrap().due(100), "not read yet: due at once");
        assert!(!w.read(id, 110, "RM1000x", "$199.99"));
        assert!(!w.get(id).unwrap().due(110 + 3600));
        assert!(w.get(id).unwrap().due(110 + 86_400));
        assert!(!w.read(id, 200, "", "  $199.99 "), "the same text, spaced otherwise");
        assert!(w.read(id, 300, "", "$179.99"));
        let x = w.get(id).unwrap();
        assert_eq!((x.before.as_str(), x.after.as_str(), x.seen, x.changed), ("$199.99", "$179.99", false, 300));
        assert_eq!(x.title, "RM1000x");
        assert!(w.seen_all());
        assert!(!w.seen_all());
    }

    #[test]
    fn a_page_changes_by_lines() {
        let (went, came) = page_change("a\nb\nc\nb", "a\nb\nd\nb\ne");
        assert_eq!((went.as_str(), came.as_str()), ("c", "d\ne"));
        let mut w = Watches::default();
        let id = w.add("https://forum.example/t/1", "", "", "", "Thread\nreply one", 10).unwrap();
        assert!(w.read(id, 20, "", "Thread\nreply one\nreply two"));
        assert_eq!(w.get(id).unwrap().after, "reply two");
        assert_eq!(w.get(id).unwrap().before, "");
    }

    #[test]
    fn the_same_page_or_part_watched_once() {
        let mut w = Watches::default();
        let a = w.add("https://a.example/", "", "", "", "", 1).unwrap();
        assert_eq!(w.add("https://a.example/", "", "", "", "", 2), Some(a));
        let b = w.add("https://a.example/", "", "1.2", "#v", "", 3).unwrap();
        assert_ne!(a, b);
        assert!(w.set(b, Every::Hour, true));
        assert!(!w.set(b, Every::Hour, true));
        assert!(w.remove(a));
        assert_eq!(w.due(4, true), vec![b]);
    }

    #[test]
    fn kept_as_text_and_read_back() {
        let mut w = Watches::default();
        let id = w.add("https://a.example/x", "A \\ title", "line\none", "body > p:nth-of-type(2)", "t", 5).unwrap();
        w.set(id, Every::Week, true);
        w.read(id, 6, "", "t\nmore");
        w.failed(id, 7, "the page did not load");
        let back = Watches::parse(&(w.text() + "watch nonsense\ntitle orphan\n"));
        assert_eq!(back, w);
    }

    #[test]
    fn text_tidied_and_cut() {
        assert_eq!(tidy("  a   b \n\n\t c\n"), "a b\nc");
        let long = "x".repeat(100) + "\n";
        assert!(tidy(&long.repeat(2000)).len() <= MAX_TEXT);
    }

    #[test]
    fn a_path_is_quoted_into_the_script() {
        let s = read_script("h", "a[title=\"x\"]");
        assert!(s.contains(r#"var path = "a[title=\"x\"]";"#));
        assert!(selection_script("vergenceWatch").contains("messageHandlers.vergenceWatch"));
    }
}
