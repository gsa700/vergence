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
        vergence_config::write_private(path, self.text().as_bytes())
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

/// A part's text as compared, in the page's script: what it says, or for a
/// part with no words (a chart, a picture) its pictures' alt text and
/// addresses as the page gives them (not the one the browser chose of a set,
/// which can differ from one reading to the next with nothing changed).
const TEXT_OF: &str = r##"var textOf = function (e) {
    if ((e.innerText || "").trim()) return e.innerText;
    var pics = [];
    var add = function (n) {
      if (n.tagName === "IMG") pics.push(("picture " + (n.alt || "") + " " + (n.getAttribute("src") || "")).trim());
    };
    add(e);
    if (e.querySelectorAll) e.querySelectorAll("img").forEach(add);
    return pics.slice(0, 20).join("\n");
  };"##;

/// The path to an element, in the page's script: as a selection's is made
/// ([`selection_script`]).
const PATH_OF: &str = r##"var pathOf = function (n) {
    var path = [];
    for (var e = n; e && e.nodeType === 1 && e !== document.body; e = e.parentElement) {
      if (e.id && document.querySelectorAll("#" + CSS.escape(e.id)).length === 1) { path.unshift("#" + CSS.escape(e.id)); break; }
      var i = 1;
      for (var p = e.previousElementSibling; p; p = p.previousElementSibling) if (p.tagName === e.tagName) i++;
      path.unshift(e.tagName.toLowerCase() + ":nth-of-type(" + i + ")");
    }
    if (path.length === 0 || path[0].charAt(0) !== "#") path.unshift("body");
    return path.join(" > ");
  };"##;

/// The part of the page in an area dragged out over it (`x`, `y`, `w`,
/// `h` in the page's own units, from its viewport's top left): the least
/// element holding every word and picture whose middle is in the area (an
/// area drawn around a price is the price, not the block it sits in), or,
/// for a click or an empty area, the element at its middle. Told to
/// `handler`: not `confirm`, "area" with where the part is (left, top,
/// width, height), then its path and text, or "areaerr" and why not;
/// `confirm`, as a selection is ("sel", the path, the text; or "err").
pub fn area_script(handler: &str, x: f64, y: f64, w: f64, h: f64, confirm: bool) -> String {
    let n = |v: f64| if v.is_finite() { v } else { 0.0 };
    let (x, y, w, h) = (n(x), n(y), n(w).max(0.0), n(h).max(0.0));
    format!(
        r##"(function () {{
  var tell = function (s) {{ window.webkit.messageHandlers.{handler}.postMessage(s); }};
  var confirm = {confirm};
  var ax = {x}, ay = {y}, aw = {w}, ah = {h};
  var bad = function (why) {{ tell((confirm ? "err\n" : "areaerr\n") + why); }};
  {TEXT_OF}
  {PATH_OF}
  var inside = function (r) {{
    var cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    return r.width > 0 && r.height > 0 && cx >= ax && cx <= ax + aw && cy >= ay && cy <= ay + ah;
  }};
  var found = [];
  if (aw >= 4 || ah >= 4) {{
    var walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    var range = document.createRange();
    for (var t = walk.nextNode(); t && found.length < 2000; t = walk.nextNode()) {{
      if (!t.data.trim()) continue;
      range.selectNodeContents(t);
      if (inside(range.getBoundingClientRect())) found.push(t.parentElement);
    }}
    document.body.querySelectorAll("img, svg, canvas, video").forEach(function (p) {{
      if (inside(p.getBoundingClientRect())) found.push(p);
    }});
  }}
  var e = null;
  if (found.length) {{
    e = found[0];
    for (var i = 1; i < found.length && e; i++) {{ while (e && !e.contains(found[i])) e = e.parentElement; }}
  }} else {{
    e = document.elementFromPoint(ax + aw / 2, ay + ah / 2);
    // An area dragged out over nothing finds the page itself: not a part.
    if (aw >= 4 || ah >= 4) {{
      if (e === document.body || e === document.documentElement) e = null;
    }}
  }}
  if (!e) {{ bad("nothing is in that area"); return; }}
  if (e.tagName === "IFRAME" || e.tagName === "FRAME") {{ bad("that area is inside a frame, which cannot be watched yet"); return; }}
  if (e === document.documentElement) e = document.body;
  var svg = e.closest ? e.closest("svg") : null;
  if (svg) e = svg;
  var text = textOf(e);
  if (!text.trim()) {{ bad("nothing in that area changes in a way Navigate can see"); return; }}
  var path = pathOf(e);
  if (confirm) {{ tell("sel\n" + path + "\n" + text); return; }}
  var r = e.getBoundingClientRect();
  var at = [r.left, r.top, r.width, r.height].map(function (v) {{ return Math.round(v * 10) / 10; }}).join(" ");
  tell("area " + at + "\n" + path + "\n" + text);
}})();"##
    )
}

/// Read: "read" (then, for a part, where it is in the view: its left, top,
/// width and height in points), the title, the text.
pub fn read_script(handler: &str, path: &str) -> String {
    let path = path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r##"(function () {{
  var tell = function (s) {{ window.webkit.messageHandlers.{handler}.postMessage(s); }};
  var title = (document.title || "").replace(/\s+/g, " ");
  {TEXT_OF}
  var path = "{path}";
  var e = path ? document.querySelector(path) : document.body;
  if (!e) {{ tell("gone\n" + title); return; }}
  var at = "";
  if (path) {{
    // Where its content is (a short text in a block as wide as the page is
    // where the text is, not the block), else the element itself.
    var r = e.getBoundingClientRect();
    try {{
      var range = document.createRange();
      range.selectNodeContents(e);
      var c = range.getBoundingClientRect();
      if (c.width > 0 && c.height > 0) {{ r = c; }}
    }} catch (x) {{}}
    at = " " + [r.left, r.top, r.width, r.height].map(Math.round).join(" ");
  }}
  tell("read" + at + "\n" + title + "\n" + textOf(e));
}})();"##
    )
}

/// The part watched brought into the middle of the view, a moment before
/// the page is read: its picture is then of the part (nothing for a whole
/// page, pictured from its top).
pub fn show_script(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let path = path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r##"(function () {{
  var e = document.querySelector("{path}");
  if (e) {{ e.scrollIntoView({{ block: "center", inline: "center" }}); }}
}})();"##
    )
}

/// Where a part is, from a reading's first line ("read 10 20 300 40"): its
/// left, top, width and height in the view's points; None for a whole page.
pub fn part_at(kind: &str) -> Option<(f64, f64, f64, f64)> {
    let mut n = kind.split_whitespace().skip(1).map(|v| v.parse::<f64>().ok());
    let at = (n.next()??, n.next()??, n.next()??, n.next()??);
    (at.2 > 0.0 && at.3 > 0.0).then_some(at)
}

/// The size a watch's picture is kept at: twice what the start page shows
/// it at (96 x 68 points), for sharp screens.
pub const PICTURE_W: u32 = 192;
pub const PICTURE_H: u32 = 136;

/// The part of a frame `w` x `h` a watch's picture is cut from: the whole
/// width from the top for a page; for a part at `at`, the part with room
/// around it (never closer than twice the picture's size, so small text is
/// not blown up; never farther than six times, so it can be read), in the
/// picture's shape, kept inside the frame.
pub fn picture_cut(w: u32, h: u32, at: Option<(f64, f64, f64, f64)>) -> (u32, u32, u32, u32) {
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let shape = PICTURE_W as f64 / PICTURE_H as f64;
    let (cw, ch, cx, cy) = match at {
        None => {
            let cw = w.min(h * shape);
            (cw, cw / shape, (w - cw) / 2.0, 0.0)
        }
        Some((x, y, pw, ph)) => {
            // As tall as the part needs, and no wider than three times the
            // least: a part wider than that is pictured from its start
            // (where its words begin), large enough to read.
            let least = PICTURE_W as f64 * 2.0;
            let mut cw = (pw + 32.0).min(least * 3.0).max((ph + 32.0) * shape).max(least);
            cw = cw.min(w).min(h * shape);
            let ch = cw / shape;
            let cx = if pw + 32.0 > cw { x - 16.0 } else { x + pw / 2.0 - cw / 2.0 };
            (cw, ch, cx, y + ph / 2.0 - ch / 2.0)
        }
    };
    let cx = cx.clamp(0.0, (w - cw).max(0.0));
    let cy = cy.clamp(0.0, (h - ch).max(0.0));
    (cx.round() as u32, cy.round() as u32, (cw.round() as u32).max(1), (ch.round() as u32).max(1))
}

/// A watch's picture: `cut` (left, top, width, height) of the frame `rgba`
/// (`w` x `h`), shrunk to PICTURE_W x PICTURE_H, each pixel the mean of
/// those it covers. None if the frame is not what its size says.
pub fn picture(rgba: &[u8], w: u32, h: u32, cut: (u32, u32, u32, u32)) -> Option<Vec<u8>> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    let (cx, cy, cw, ch) = (cut.0 as usize, cut.1 as usize, (cut.2 as usize).max(1), (cut.3 as usize).max(1));
    let (pw, ph) = (PICTURE_W as usize, PICTURE_H as usize);
    let mut out = vec![255u8; pw * ph * 4];
    for py in 0..ph {
        let (y0, y1) = (cy + py * ch / ph, cy + ((py + 1) * ch / ph).max(py * ch / ph + 1));
        for px in 0..pw {
            let (x0, x1) = (cx + px * cw / pw, cx + ((px + 1) * cw / pw).max(px * cw / pw + 1));
            let mut sum = [0u32; 3];
            let mut n = 0u32;
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let p = (y * w + x) * 4;
                    sum[0] += rgba[p] as u32;
                    sum[1] += rgba[p + 1] as u32;
                    sum[2] += rgba[p + 2] as u32;
                    n += 1;
                }
            }
            if n > 0 {
                let o = (py * pw + px) * 4;
                out[o] = (sum[0] / n) as u8;
                out[o + 1] = (sum[1] / n) as u8;
                out[o + 2] = (sum[2] / n) as u8;
            }
        }
    }
    Some(out)
}

/// Where watch `id`'s picture is kept, beside the watches' own file
/// (`watches`): the start page reads it from there
/// (`vergence_protocol::web::watch_picture_path`, which must agree).
pub fn picture_path(watches: &Path, id: u64) -> std::path::PathBuf {
    watches.with_file_name("watch-pictures").join(format!("{id}.png"))
}

/// A watch's picture kept (PNG bytes), the person's alone.
pub fn save_picture(path: &Path, png: &[u8]) -> std::io::Result<()> {
    vergence_config::write_private(path, png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_script_says_what_it_is_for() {
        let s = area_script("watch", 10.0, 20.5, 300.0, 40.0, false);
        assert!(s.contains("var confirm = false;"));
        assert!(s.contains("var ax = 10, ay = 20.5, aw = 300, ah = 40;"));
        assert!(s.contains("var textOf") && s.contains("var pathOf"));
        assert!(s.contains("messageHandlers.watch.postMessage"));
        // The page's script says each answer's lines apart with an escape, as
        // one line of script (a line break inside its quotes would not run).
        assert!(s.contains(r#""area " + at + "\n" + path"#) && s.contains(r#""areaerr\n""#));
        // Nothing but numbers reaches the page's script.
        let s = area_script("watch", f64::NAN, f64::INFINITY, -5.0, 2.0, true);
        assert!(s.contains("var confirm = true;"));
        assert!(s.contains("var ax = 0, ay = 0, aw = 0, ah = 2;"));
    }

    #[test]
    fn a_reading_compares_pictures_where_a_part_has_no_words() {
        let s = read_script("watch", "#price");
        assert!(s.contains("var textOf") && s.contains("textOf(e)"));
    }

    #[test]
    fn a_watch_s_picture_is_cut_around_its_part_inside_the_frame() {
        // A whole page: the frame's width from its top, in the picture's shape.
        let (x, y, w, h) = picture_cut(1280, 900, None);
        assert!(x <= 5 && y == 0, "{x},{y}");
        assert!(w <= 1280 && h <= 900 && (w as f64 / h as f64 - 192.0 / 136.0).abs() < 0.01, "{w} x {h}");
        // A small part: room around it, never closer than twice the picture.
        let (x, y, w, h) = picture_cut(1280, 900, Some((600.0, 440.0, 80.0, 20.0)));
        assert_eq!((w, h), (384, 272));
        assert!(x <= 600 && x + w >= 680 && y <= 440 && y + h >= 460, "the part inside: {x},{y}");
        // At the frame's edge: kept inside it.
        let (x, y, w, h) = picture_cut(1280, 900, Some((1250.0, 880.0, 30.0, 20.0)));
        assert!(x + w <= 1280 && y + h <= 900);
        // Far wider than a picture can show and be read: from its start.
        let (x, _, w, _) = picture_cut(1280, 900, Some((40.0, 100.0, 4000.0, 50.0)));
        assert_eq!((x, w), (24, 1152));
        assert_eq!(part_at("read 10 20 300 40"), Some((10.0, 20.0, 300.0, 40.0)));
        assert_eq!(part_at("read"), None);
        assert_eq!(part_at("read 10 20 0 40"), None);
        assert_eq!(part_at("read 10 x 30 40"), None);
    }

    #[test]
    fn a_watch_s_picture_is_the_mean_of_what_it_covers() {
        // Left half red, right half blue, 384 x 272: shrunk by two each way.
        let (w, h) = (384usize, 272usize);
        let mut rgba = vec![255u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let p = (y * w + x) * 4;
                (rgba[p], rgba[p + 1], rgba[p + 2]) = if x < w / 2 { (200, 0, 0) } else { (0, 0, 200) };
            }
        }
        let out = picture(&rgba, w as u32, h as u32, (0, 0, w as u32, h as u32)).unwrap();
        assert_eq!(out.len(), (PICTURE_W * PICTURE_H * 4) as usize);
        assert_eq!(&out[..3], &[200, 0, 0]);
        let last = out.len() - 4;
        assert_eq!(&out[last..last + 3], &[0, 0, 200]);
        assert!(picture(&rgba[..8], w as u32, h as u32, (0, 0, 1, 1)).is_none());
        assert_eq!(picture_path(Path::new("/d/web/watches"), 7), Path::new("/d/web/watch-pictures/7.png"));
    }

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
