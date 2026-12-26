//! Navigate's own logic, apart from its window (so it can be tested): what
//! is typed into the address field, and where downloads go.

use std::path::{Path, PathBuf};

pub mod downloads;
pub mod kept;

/// Where a search goes when the address field holds words, not an address.
/// DuckDuckGo: Protection's design builds on it (web milestone 1).
pub const SEARCH: &str = "https://duckduckgo.com/?q=";
/// Its name, as menus say it.
pub const SEARCH_NAME: &str = "DuckDuckGo";

/// What the address field's text means: an address as it is (it names its
/// scheme), a host to open over HTTPS (one word with a dot, `localhost`, an
/// address with a port), or words to search for.
pub fn to_uri(typed: &str) -> String {
    let t = typed.trim();
    if t.is_empty() {
        return "about:blank".into();
    }
    let lower = t.to_ascii_lowercase();
    // A script typed or pasted would run in the page shown (with its site's
    // cookies): searched for instead, as words. Checked as WebKit reads an
    // address: control characters and spaces at the start, and tabs and line
    // breaks anywhere, left out ("java\tscript:" is javascript: to it).
    let scheme: String =
        lower.trim_start_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    if scheme.starts_with("javascript:") {
        return format!("{SEARCH}{}", encode_query(t));
    }
    if lower.contains("://") || ["about:", "data:", "file:", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return t.to_string();
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let one_word = !t.contains(char::is_whitespace);
    let looks_like_host = host.contains('.')
        || host == "localhost"
        || host.starts_with("localhost:")
        || host.rsplit_once(':').is_some_and(|(h, p)| !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if one_word && looks_like_host && !host.starts_with('.') && !host.ends_with('.') {
        return format!("https://{t}");
    }
    format!("{SEARCH}{}", encode_query(t))
}

/// The address of the file at `path`: every byte of its name that an address
/// gives a meaning of its own ('#', '?', '%') or cannot hold as %XX.
pub fn file_address(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Words as a URL query's value: letters, digits and `-_.~` as they are,
/// spaces as `+`, every other byte as `%XX`.
pub fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Where a download named `name` is saved in `dir`: the name made safe (no
/// folders, nothing hidden), and a number added before its extension while
/// that name is taken ("report.pdf", "report (2).pdf").
pub fn download_path(dir: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    // No control or invisible format characters (a right-to-left override
    // makes "fdp.exe" read as "exe.pdf"), and no longer than a file system
    // takes.
    let clean: String = name.chars().filter(|c| !c.is_control() && !invisible(*c)).collect();
    let base = clean.rsplit(['/', '\\']).next().unwrap_or("").trim().trim_start_matches('.');
    let base = cut_bytes(base, 200);
    let base = if base.is_empty() { "download" } else { base };
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (base, String::new()),
    };
    let mut p = dir.join(base);
    let mut n = 2;
    while p.exists() || taken.contains(&p) {
        p = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    p
}

/// A character that draws nothing and changes how text around it reads
/// (Unicode's format characters: direction marks and overrides, zero-width
/// spaces and joiners, the soft hyphen, the byte-order mark).
fn invisible(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}')
}

/// `s` at most `max` bytes, cut on a character's edge.
fn cut_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The person's Downloads folder (`XDG_DOWNLOAD_DIR` is not read: the
/// desktop's folders are fixed, as FileView's are).
pub fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads"))
}

/// The tabs kept for the next start (their addresses in order, which is in
/// front), as the session file holds them: "front N", then one address a line.
pub fn session_text(tabs: &[String], front: usize) -> String {
    let mut t = format!("front {front}\n");
    for u in tabs {
        // An address never holds a line break; one that did is not kept.
        if !u.contains(['\n', '\r']) {
            t.push_str(u);
            t.push('\n');
        }
    }
    t
}

/// A tab's kept history as its file holds it: the address it is for, a line
/// break, then the history's bytes. The files are named by the tabs' places
/// alone, so the address says whose it is: one left by another session, or
/// beside a session file written anew, is not given to another page.
pub fn state_file(uri: &str, state: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(uri.len() + 1 + state.len());
    out.extend_from_slice(uri.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(state);
    out
}

/// The history in a kept file, if it is the one for `uri` and holds any.
pub fn kept_state<'a>(file: &'a [u8], uri: &str) -> Option<&'a [u8]> {
    let at = file.iter().position(|b| *b == b'\n')?;
    (&file[..at] == uri.as_bytes() && at + 1 < file.len()).then(|| &file[at + 1..])
}

/// The tabs a session file kept, and which was in front (within them).
pub fn parse_session(text: &str) -> (Vec<String>, usize) {
    let mut lines = text.lines();
    let front = lines.next().and_then(|l| l.strip_prefix("front ")).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    let tabs: Vec<String> = lines.map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    let front = front.min(tabs.len().saturating_sub(1));
    (tabs, front)
}

/// The start page's hints: how many times the address field was used (a
/// search or an address) and the shield's panel opened. Each hint goes once
/// What is wrong with a certificate a page was refused for, in words (the
/// warning page's lines), from GTlsCertificateFlags as the service tells them.
pub fn certificate_problems(flags: u32) -> Vec<&'static str> {
    let mut out = Vec::new();
    if flags & 1 != 0 {
        out.push("No authority vouches for it: the site made it itself, or its maker is not one this computer knows.");
    }
    if flags & 2 != 0 {
        out.push("It names another site than this one.");
    }
    if flags & 8 != 0 {
        out.push("It has run out.");
    }
    if flags & 4 != 0 {
        out.push("It is not good yet (or this computer's clock is wrong).");
    }
    if flags & 16 != 0 {
        out.push("Its maker has taken it back.");
    }
    if flags & 32 != 0 {
        out.push("It is made with a method no longer safe.");
    }
    if out.is_empty() {
        out.push("It could not be checked.");
    }
    out
}

/// Navigate's own choices that are not the web service's: kept in its state
/// folder, one "<name> <value>" a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    /// When the bookmarks toolbar shows under the address field.
    pub bookmarks_bar: MarksBar,
    /// Mood Lighting: the toolbar and the tab in front shaded by the page's
    /// color (on until turned off), how strongly (0 to 100 percent), and how
    /// fast a new color fades in (an index of MOOD_TRANSITIONS).
    pub page_color: bool,
    pub page_color_level: u32,
    pub page_color_transition: usize,
    /// A site's own color (its theme-color) taken when it sets one; off
    /// until turned on, the colors in view alone: a site's named color makes
    /// the toolbar look like part of the page's own header.
    pub page_color_site: bool,
    /// Pages dark while Navigate is (a site that has a dark style shows it:
    /// prefers-color-scheme), else always light (navigate look milestone 2).
    pub pages_follow: bool,
    /// The start page: how many trails it shows at most before "Show all"
    /// (fewer in a short window: as many as fit), which of its sections are
    /// folded away (What changed, Trails, the Privacy Report).
    pub trails_shown: u32,
    pub hide_changes: bool,
    pub hide_trails: bool,
    pub hide_report: bool,
}

/// The choices for [`Prefs::trails_shown`], in Settings.
pub const TRAILS_SHOWN: [u32; 4] = [3, 6, 9, 12];

/// When the bookmarks toolbar shows: always, on new tabs (the start page:
/// there when a new tab opens to choose where to go, out of the way once a
/// page is chosen), or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarksBar {
    Always,
    NewTabs,
    Never,
}

/// The choices in order: their names in Settings and words in the file.
pub const MARKS_BARS: [(MarksBar, &str, &str); 3] = [
    (MarksBar::Always, "Always", "always"),
    (MarksBar::NewTabs, "On new tabs", "new-tabs"),
    (MarksBar::Never, "Never", "never"),
];

impl MarksBar {
    /// Shown over a tab: on the start page or not.
    pub fn shown(self, start_page: bool) -> bool {
        match self {
            MarksBar::Always => true,
            MarksBar::NewTabs => start_page,
            MarksBar::Never => false,
        }
    }

    /// Its place among MARKS_BARS.
    pub fn index(self) -> usize {
        MARKS_BARS.iter().position(|(m, ..)| *m == self).unwrap_or(1)
    }
}

/// Mood Lighting's transitions: a name, its word in the prefs file, and how
/// long a fade takes. The middle one the default: slow enough that a color
/// becomes the next unnoticed.
pub const MOOD_TRANSITIONS: [(&str, &str, u64); 5] = [
    ("Quick", "quick", 2000),
    ("Easy", "easy", 4000),
    ("Gentle", "gentle", 8000),
    ("Slow", "slow", 12000),
    ("Very slow", "very-slow", 16000),
];

/// The default transition: the middle one.
pub const MOOD_TRANSITION: usize = 2;

impl Default for Prefs {
    fn default() -> Prefs {
        // Subtle: it should not take the eye from the page.
        Prefs {
            bookmarks_bar: MarksBar::NewTabs,
            page_color: true,
            page_color_level: 40,
            page_color_transition: MOOD_TRANSITION,
            page_color_site: false,
            pages_follow: true,
            trails_shown: 6,
            hide_changes: false,
            hide_trails: false,
            hide_report: false,
        }
    }
}

impl Prefs {
    /// Each line only where it is not the default: a choice never changed
    /// follows a later default.
    pub fn text(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let d = Prefs::default();
        let mut t = String::new();
        if self.bookmarks_bar != d.bookmarks_bar {
            t.push_str(&format!("bookmarks-bar {}\n", MARKS_BARS[self.bookmarks_bar.index()].2));
        }
        if self.page_color != d.page_color {
            t.push_str(&format!("page-color {}\n", on(self.page_color)));
        }
        if self.page_color_level != d.page_color_level {
            t.push_str(&format!("page-color-level {}\n", self.page_color_level));
        }
        if self.page_color_transition != d.page_color_transition
            && let Some((_, key, _)) = MOOD_TRANSITIONS.get(self.page_color_transition)
        {
            t.push_str(&format!("page-color-transition {key}\n"));
        }
        if self.page_color_site != d.page_color_site {
            t.push_str(&format!("page-color-site {}\n", on(self.page_color_site)));
        }
        if self.pages_follow != d.pages_follow {
            t.push_str(&format!("page-style {}\n", if self.pages_follow { "follow" } else { "light" }));
        }
        if self.trails_shown != d.trails_shown {
            t.push_str(&format!("trails-shown {}\n", self.trails_shown));
        }
        for (hidden, name) in
            [(self.hide_changes, "changes"), (self.hide_trails, "trails"), (self.hide_report, "report")]
        {
            if hidden {
                t.push_str(&format!("start-hide {name}\n"));
            }
        }
        t
    }

    /// Read from the file's text; a line it doesn't know is skipped, and a
    /// choice it doesn't name keeps its default.
    pub fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("bookmarks-bar ") {
                // "on" and "off" from when it was a switch: on is always,
                // off (then the default, and written whatever was changed)
                // the default now.
                p.bookmarks_bar = match v.trim() {
                    "on" | "always" => MarksBar::Always,
                    "never" => MarksBar::Never,
                    _ => MarksBar::NewTabs,
                };
            } else if let Some(v) = line.strip_prefix("page-color-level ") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    p.page_color_level = n.min(100);
                }
            } else if let Some(v) = line.strip_prefix("page-color-transition ") {
                if let Some(i) = MOOD_TRANSITIONS.iter().position(|(_, key, _)| *key == v.trim()) {
                    p.page_color_transition = i;
                }
            } else if let Some(v) = line.strip_prefix("page-style ") {
                p.pages_follow = v.trim() != "light";
            } else if let Some(v) = line.strip_prefix("page-color-site ") {
                p.page_color_site = v.trim() == "on";
            } else if let Some(v) = line.strip_prefix("page-color ") {
                p.page_color = v.trim() != "off";
            } else if let Some(v) = line.strip_prefix("trails-shown ") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    p.trails_shown = n.clamp(1, 50);
                }
            } else if let Some(v) = line.strip_prefix("start-hide ") {
                match v.trim() {
                    "changes" => p.hide_changes = true,
                    "trails" => p.hide_trails = true,
                    "report" => p.hide_report = true,
                    _ => {}
                }
            }
        }
        p
    }

    /// How long Mood Lighting's fade to a new color takes.
    pub fn page_color_fade(&self) -> std::time::Duration {
        let (_, _, ms) = MOOD_TRANSITIONS.get(self.page_color_transition).unwrap_or(&MOOD_TRANSITIONS[MOOD_TRANSITION]);
        std::time::Duration::from_millis(*ms)
    }

    /// How strongly the page's color shows in the toolbar, 0 to 1 (0: off).
    pub fn page_color_strength(&self) -> f64 {
        if self.page_color { self.page_color_level.min(100) as f64 / 100.0 } else { 0.0 }
    }
}

/// its count reaches its limit: by then the person knows where those are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hints {
    pub searches: u32,
    pub shield: u32,
}

impl Hints {
    /// Uses of the address field after which its hint is no longer shown.
    pub const SEARCHES: u32 = 5;
    /// Openings of the shield's panel after which its arrow is not shown.
    pub const SHIELD: u32 = 3;

    pub fn search_hint(&self) -> bool {
        self.searches < Hints::SEARCHES
    }

    pub fn shield_arrow(&self) -> bool {
        self.shield < Hints::SHIELD
    }

    /// As the state file keeps them: "searches N", "shield N".
    pub fn text(&self) -> String {
        format!("searches {}\nshield {}\n", self.searches, self.shield)
    }

    /// Read from the file's text; what makes no sense counts as none.
    pub fn parse(text: &str) -> Hints {
        let mut h = Hints::default();
        for line in text.lines() {
            let Some((key, n)) = line.split_once(' ') else { continue };
            let Ok(n) = n.trim().parse::<u32>() else { continue };
            match key {
                "searches" => h.searches = n,
                "shield" => h.shield = n,
                _ => {}
            }
        }
        h
    }
}

/// Zoom levels, as Ctrl+plus, Ctrl+minus and a pinch step through them:
/// even tenths, so each step feels the same, from 30% to 300%.
pub const ZOOM_STEPS: [f64; 28] = [
    0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2.0, 2.1, 2.2, 2.3, 2.4, 2.5,
    2.6, 2.7, 2.8, 2.9, 3.0,
];

/// The zoom one step in (`up`) or out from `level`: the next level past it.
pub fn zoom_step(level: f64, up: bool) -> f64 {
    let next = if up {
        ZOOM_STEPS.iter().copied().find(|z| *z > level + 0.001)
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|z| *z < level - 0.001)
    };
    next.unwrap_or(level)
}

/// Where a tab opened from tab `opener`'s page goes among `tabs` (each its
/// id and the tab it was opened from): just after the opener and the tabs it
/// opened before, as Firefox puts them; at the end when the opener is gone.
pub fn place_opened(tabs: &[(u32, Option<u32>)], opener: u32) -> usize {
    let Some(at) = tabs.iter().position(|(id, _)| *id == opener) else { return tabs.len() };
    at + 1 + tabs[at + 1..].iter().take_while(|(_, from)| *from == Some(opener)).count()
}

/// How far the fingers of a pinch spread (or close) for the page to go a
/// zoom step: the page is laid out again at each level, so a pinch goes by
/// steps, not freely.
pub const PINCH_STEP: f32 = 1.2;

/// A pinch's step: `scale` against its scale at the last step taken, in
/// (`Some(true)`), out, or not yet.
pub fn pinch_step(from: f32, scale: f32) -> Option<bool> {
    if from <= 0.0 || scale <= 0.0 {
        None
    } else if scale / from >= PINCH_STEP {
        Some(true)
    } else if from / scale >= PINCH_STEP {
        Some(false)
    } else {
        None
    }
}

/// Each site's zoom, and whether zooming grows the text alone: kept for the
/// next start, a site at its own size not kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Zooms {
    pub text_only: bool,
    pub sites: std::collections::BTreeMap<String, f64>,
}

impl Zooms {
    /// A site's zoom (its own size when none was chosen).
    pub fn of(&self, site: &str) -> f64 {
        self.sites.get(site).copied().unwrap_or(1.0)
    }

    pub fn set(&mut self, site: &str, level: f64) {
        if site.is_empty() {
            return;
        }
        if (level - 1.0).abs() < 0.001 {
            self.sites.remove(site);
        } else {
            self.sites.insert(site.to_string(), level);
        }
    }

    /// As the state file keeps them: "text-only 0|1", then "<site> <level>".
    pub fn text(&self) -> String {
        let mut t = format!("text-only {}\n", self.text_only as u8);
        for (site, z) in &self.sites {
            t.push_str(&format!("{site} {z}\n"));
        }
        t
    }

    pub fn parse(text: &str) -> Zooms {
        let mut z = Zooms::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(' ') else { continue };
            if key == "text-only" {
                z.text_only = value.trim() == "1";
            } else if let Ok(level) = value.trim().parse::<f64>()
                && level.is_finite()
                && (0.25..=5.0).contains(&level)
            {
                z.set(key, level);
            }
        }
        z
    }
}

/// The first line of `text` with words in it, at most `max` characters: cut
/// at a word, with an ellipsis, where it is longer (a watched part's words in
/// a note or a question).
pub fn first_words(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    if line.chars().count() <= max {
        return line.to_string();
    }
    let cut: String = line.chars().take(max).collect();
    let at = cut.rfind(char::is_whitespace).filter(|&i| i > max / 2).unwrap_or(cut.len());
    format!("{}\u{2026}", cut[..at].trim_end())
}

/// A count with commas between its thousands: 138,678.
pub fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The host of an address (`https://a.example:8080/x` gives `a.example`),
/// lowercase, without `www.`; "" when it has none.
pub fn host_of(uri: &str) -> String {
    let Some((_, rest)) = uri.split_once("://") else { return String::new() };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if authority.starts_with('[') {
        authority.split_once(']').map_or(authority, |(h, _)| h).trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host.to_ascii_lowercase();
    host.strip_prefix("www.").map(String::from).unwrap_or(host)
}

/// The codec a page's video or sound needs, named from the type it gave
/// (`video/mp4; codecs="avc1.42E01E"`) or, with none, its file's ending;
/// None when it cannot be told.
pub fn codec_of(kind: &str, src: &str) -> Option<&'static str> {
    let k = kind.to_ascii_lowercase();
    let codecs = k.split_once("codecs=").map_or("", |(_, c)| c);
    let has = |p: &str| codecs.split([',', ' ', '"', '\'']).any(|c| c.starts_with(p));
    if has("avc1") || has("avc3") {
        return Some("H.264");
    }
    if has("hev1") || has("hvc1") {
        return Some("H.265");
    }
    if has("av01") {
        return Some("AV1");
    }
    if has("vp09") || has("vp9") {
        return Some("VP9");
    }
    if has("mp4a") {
        return Some("AAC");
    }
    if has("ac-3") || has("ec-3") {
        return Some("Dolby Digital");
    }
    let path = src.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    if k.starts_with("video/mp4") || path.ends_with(".mp4") || path.ends_with(".m4v") || path.ends_with(".mov") {
        return Some("H.264");
    }
    if k.starts_with("audio/mp4") || k.starts_with("audio/aac") || path.ends_with(".m4a") || path.ends_with(".aac") {
        return Some("AAC");
    }
    None
}

/// What the address field shows when it does not have the keyboard: the
/// site alone (`https://www.example.com/a/b?c` as `example.com`), as Safari
/// does; anything not on the web (a file, the start page's empty field) as
/// it is.
pub fn site_of(address: &str) -> String {
    let Some(rest) = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://")) else {
        return address.to_string();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// A certificate's name as people read it: its common name, and its
/// organization after it when that says something more ("Cloudflare TLS
/// Issuing ECC CA 3 (SSL Corporation)"); as written if it has neither.
pub fn dn_words(dn: &str) -> String {
    let part = |key: &str| {
        dn.split(',').map(str::trim).find_map(|p| p.strip_prefix(key).map(str::trim)).filter(|v| !v.is_empty())
    };
    match (part("CN="), part("O=")) {
        (Some(cn), Some(o)) if !cn.contains(o) => format!("{cn} ({o})"),
        (Some(cn), _) => cn.to_string(),
        (None, Some(o)) => o.to_string(),
        (None, None) => dn.to_string(),
    }
}

/// A fingerprint's hex pairs ("AB:CD:..."), 8 to a line.
pub fn fingerprint_lines(f: &str) -> String {
    let pairs: Vec<&str> = f.split(':').collect();
    pairs.chunks(8).map(|c| c.join(":")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_files_address_names_that_file() {
        use super::file_address;
        use std::os::unix::ffi::OsStrExt;
        let at = |p: &[u8]| file_address(std::path::Path::new(std::ffi::OsStr::from_bytes(p)));
        assert_eq!(at(b"/home/u/a-b_c.html"), "file:///home/u/a-b_c.html");
        assert_eq!(at(b"/d/Report #3.html"), "file:///d/Report%20%233.html");
        assert_eq!(at(b"/d/what?.html"), "file:///d/what%3F.html");
        assert_eq!(at(b"/d/100%25.html"), "file:///d/100%2525.html");
        assert_eq!(at(b"/d/\xc3\xa9\xff"), "file:///d/%C3%A9%FF", "bytes, whatever they spell");
    }

    #[test]
    fn a_parts_words_cut_at_a_word() {
        use super::first_words;
        assert_eq!(first_words("  $1,099.99 \n in stock", 60), "$1,099.99");
        let long = "This domain is for use in documentation examples without needing permission.";
        assert_eq!(first_words(long, 60), "This domain is for use in documentation examples without\u{2026}");
        // One long word: cut where it must.
        assert_eq!(first_words("abcdefghij", 4), "abcd\u{2026}");
        assert_eq!(first_words("", 10), "");
    }

    #[test]
    fn prefs_round_trip_and_default_to_page_color_on() {
        use super::Prefs;
        let d = Prefs::parse("bookmarks-bar on\n");
        assert!(d.bookmarks_bar == MarksBar::Always && d.page_color && d.page_color_level == 40);
        let p = Prefs {
            bookmarks_bar: MarksBar::Never,
            page_color: false,
            page_color_level: 70,
            page_color_transition: 3,
            page_color_site: true,
            pages_follow: false,
            trails_shown: 9,
            hide_changes: true,
            hide_trails: false,
            hide_report: true,
        };
        assert_eq!(Prefs::parse(&p.text()), p);
        // The start page as it comes: six trails, nothing folded away, the
        // watched pages listed.
        let d = Prefs::default();
        assert!(d.trails_shown == 6 && !d.hide_changes && !d.hide_trails && !d.hide_report);
        assert_eq!(Prefs::parse("trails-shown 0\nstart-hide trails\nstart-hide nothing").trails_shown, 1);
        assert!(Prefs::parse("start-hide trails").hide_trails && !Prefs::parse("start-hide trails").hide_changes);
        assert!(!Prefs::default().page_color_site && !Prefs::default().text().contains("page-color-site"));
        assert!(Prefs::parse("page-color-site on\npage-color on").page_color_site);
        assert!(!Prefs::parse("page-color-site off").page_color_site);
        assert!(Prefs::default().pages_follow && !Prefs::default().text().contains("page-style"));
        assert!(!Prefs::parse("page-style light").pages_follow && Prefs::parse("page-style follow").pages_follow);
        assert_eq!(p.page_color_strength(), 0.0);
        assert_eq!(Prefs::parse("page-color-level 900\npage-color-level x").page_color_level, 100);
        assert_eq!(Prefs { page_color_level: 60, ..Prefs::default() }.page_color_strength(), 0.6);
        assert_eq!(Prefs::default().page_color_strength(), 0.4);
        assert_eq!(Prefs::default().page_color_fade(), std::time::Duration::from_secs(8));
        assert_eq!(p.page_color_fade(), std::time::Duration::from_secs(12));
        assert_eq!(Prefs::parse("page-color-transition sideways").page_color_transition, MOOD_TRANSITION);
        assert_eq!(
            Prefs::parse("page-color-transition very-slow").page_color_fade(),
            std::time::Duration::from_secs(16)
        );
        assert_eq!(Prefs { bookmarks_bar: MarksBar::Always, ..Prefs::default() }.text(), "bookmarks-bar always\n");
        assert_eq!(Prefs::default().text(), "");
    }

    #[test]
    fn certificate_names_and_fingerprints_read_well() {
        assert_eq!(
            super::dn_words("C=US,O=SSL Corporation,CN=Cloudflare TLS Issuing ECC CA 3"),
            "Cloudflare TLS Issuing ECC CA 3 (SSL Corporation)"
        );
        assert_eq!(super::dn_words("CN=example.com"), "example.com");
        assert_eq!(super::dn_words("C=US, O=Let's Encrypt, CN=R11"), "R11 (Let's Encrypt)");
        assert_eq!(super::dn_words("weird"), "weird");
        let f: Vec<String> = (0..32).map(|i| format!("{i:02X}")).collect();
        let lines = super::fingerprint_lines(&f.join(":"));
        assert_eq!(lines.lines().count(), 4);
        assert!(lines.lines().all(|l| l.split(':').count() == 8));
    }

    #[test]
    fn the_site_alone() {
        assert_eq!(super::site_of("https://www.example.com/a/b?c#d"), "example.com");
        assert_eq!(super::site_of("http://user@files.example.org:8080/x"), "files.example.org:8080");
        assert_eq!(super::site_of("file:///home/a/page.html"), "file:///home/a/page.html", "not the web: as it is");
        assert_eq!(super::site_of(""), "");
    }

    use super::*;

    #[test]
    fn a_tab_opened_from_a_page_goes_beside_it_after_its_others() {
        let tabs = [(1, None), (2, None), (3, None)];
        assert_eq!(place_opened(&tabs, 1), 1, "just after its opener");
        let tabs = [(1, None), (4, Some(1)), (5, Some(1)), (2, None)];
        assert_eq!(place_opened(&tabs, 1), 3, "after the ones it opened before");
        assert_eq!(place_opened(&tabs, 2), 4, "the last tab: at the end");
        assert_eq!(place_opened(&tabs, 9), 4, "an opener gone: at the end");
    }

    #[test]
    fn a_pinch_goes_a_step_each_fifth_wider_or_narrower() {
        assert_eq!(pinch_step(1.0, 1.1), None, "too little yet");
        assert_eq!(pinch_step(1.0, 1.2), Some(true));
        assert_eq!(pinch_step(1.2, 1.3), None, "from the last step taken, not the start");
        assert_eq!(pinch_step(1.0, 0.8), Some(false));
        assert_eq!(pinch_step(1.0, 0.9), None);
        assert_eq!(pinch_step(0.0, 1.0), None);
    }

    #[test]
    fn zoom_steps_and_sites_kept() {
        assert_eq!(zoom_step(1.0, true), 1.1);
        assert_eq!(zoom_step(1.0, false), 0.9);
        assert_eq!(zoom_step(3.0, true), 3.0);
        assert_eq!(zoom_step(0.3, false), 0.3);
        assert_eq!(zoom_step(1.25, true), 1.3, "between steps (a zoom kept from before): the next one past it");
        assert_eq!(zoom_step(1.25, false), 1.2);
        let mut z = Zooms { text_only: true, ..Zooms::default() };
        z.set("news.example", 1.25);
        z.set("a.example", 1.0);
        z.set("", 2.0);
        assert_eq!(z.of("news.example"), 1.25);
        assert_eq!(z.of("a.example"), 1.0);
        assert_eq!(z.sites.len(), 1, "a site at its own size is not kept");
        assert_eq!(Zooms::parse(&(z.text() + "bad nan\nx 99\n")), z);
    }

    #[test]
    fn hints_fade_after_their_counts() {
        let mut h = Hints::default();
        assert!(h.search_hint() && h.shield_arrow());
        h.searches = Hints::SEARCHES - 1;
        h.shield = Hints::SHIELD;
        assert!(h.search_hint() && !h.shield_arrow());
        h.searches += 1;
        assert!(!h.search_hint());
        assert_eq!(Hints::parse(&h.text()), h);
        assert_eq!(Hints::parse("searches x\nshield 2\nnonsense\n"), Hints { searches: 0, shield: 2 });
    }

    #[test]
    fn certificate_problems_in_words() {
        assert_eq!(certificate_problems(1).len(), 1);
        assert_eq!(certificate_problems(1 | 2 | 8).len(), 3);
        assert_eq!(certificate_problems(0), ["It could not be checked."]);
    }

    #[test]
    fn prefs_kept_and_read() {
        assert_eq!(Prefs::default().bookmarks_bar, MarksBar::NewTabs, "the bookmarks toolbar on new tabs");
        for (m, ..) in MARKS_BARS {
            let p = Prefs { bookmarks_bar: m, ..Prefs::default() };
            assert_eq!(Prefs::parse(&p.text()), p);
        }
        assert_eq!(Prefs::parse("bookmarks-bar off\n").bookmarks_bar, MarksBar::NewTabs);
        assert_eq!(Prefs::parse("nonsense\nbookmarks-bar maybe\n"), Prefs::default());
        assert!(MarksBar::NewTabs.shown(true) && !MarksBar::NewTabs.shown(false));
        assert!(MarksBar::Always.shown(false) && !MarksBar::Never.shown(true));
    }

    #[test]
    fn codecs_named() {
        assert_eq!(codec_of("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"", ""), Some("H.264"));
        assert_eq!(codec_of("video/mp4; codecs=\"hvc1.1.6.L93.B0\"", ""), Some("H.265"));
        assert_eq!(codec_of("", "https://a.example/clip.mp4?x=1"), Some("H.264"));
        assert_eq!(codec_of("audio/mp4", ""), Some("AAC"));
        assert_eq!(codec_of("video/x-strange", "https://a.example/v.bin"), None);
    }

    #[test]
    fn hosts_of_addresses() {
        assert_eq!(host_of("https://www.Example.org:8080/a?b"), "example.org");
        assert_eq!(host_of("https://user@maps.example.org/"), "maps.example.org");
        assert_eq!(host_of("http://[::1]:8000/"), "::1");
        assert_eq!(host_of("about:blank"), "");
    }

    #[test]
    fn counts_with_commas() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(138_678), "138,678");
        assert_eq!(thousands(4_294_967_295), "4,294,967,295");
    }

    #[test]
    fn a_session_kept_and_read() {
        let tabs = vec!["https://example.org/".to_string(), "about:blank".to_string()];
        let t = session_text(&tabs, 1);
        assert_eq!(parse_session(&t), (tabs, 1));
        assert_eq!(parse_session("front 9\nhttps://a.example/\n"), (vec!["https://a.example/".to_string()], 0));
        assert_eq!(parse_session(""), (vec![], 0));
        // A tab's kept history: only for the address it was kept with.
        let f = state_file("https://a.example/x", b"\x00history\nbytes");
        assert_eq!(kept_state(&f, "https://a.example/x"), Some(&b"\x00history\nbytes"[..]));
        assert_eq!(kept_state(&f, "https://b.example/"), None, "another page's");
        assert_eq!(kept_state(&state_file("https://a.example/x", b""), "https://a.example/x"), None, "none kept");
        assert_eq!(kept_state(b"no line break", "no line break"), None);
    }

    #[test]
    fn addresses_hosts_and_words() {
        assert_eq!(to_uri("https://example.org/a"), "https://example.org/a");
        assert!(to_uri("javascript://%0aalert(1)").starts_with(SEARCH), "a script typed is searched for");
        assert!(to_uri("\x01javascript://%0aalert(1)").starts_with(SEARCH), "behind a control character");
        assert!(to_uri("java\tscript://%0aalert(1)").starts_with(SEARCH), "with a tab inside");
        assert!(to_uri("JaVa\nScRiPt:alert(1)").starts_with(SEARCH), "with a line break inside");
        assert!(to_uri("JavaScript:alert(1)").starts_with(SEARCH));
        assert_eq!(to_uri("  example.org  "), "https://example.org");
        assert_eq!(to_uri("example.org/path?q=1"), "https://example.org/path?q=1");
        assert_eq!(to_uri("localhost:8080"), "https://localhost:8080");
        assert_eq!(to_uri("about:blank"), "about:blank");
        assert_eq!(to_uri("file:///home/u/a.html"), "file:///home/u/a.html");
        assert_eq!(to_uri("rust borrow checker"), format!("{SEARCH}rust+borrow+checker"));
        assert_eq!(to_uri("what is 2+2?"), format!("{SEARCH}what+is+2%2B2%3F"));
        assert_eq!(to_uri("vergence"), format!("{SEARCH}vergence"));
        assert_eq!(to_uri(""), "about:blank");
    }

    #[test]
    fn download_names() {
        let dir = std::env::temp_dir().join(format!("navigate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(download_path(&dir, "report.pdf", &[]), dir.join("report.pdf"));
        std::fs::write(dir.join("report.pdf"), b"x").unwrap();
        assert_eq!(download_path(&dir, "report.pdf", &[]), dir.join("report (2).pdf"));
        assert_eq!(download_path(&dir, "../../etc/passwd", &[]), dir.join("passwd"));
        assert_eq!(download_path(&dir, ".bashrc", &[]), dir.join("bashrc"));
        assert_eq!(download_path(&dir, "", &[]), dir.join("download"));
        assert_eq!(
            download_path(&dir, "invoice\u{202E}fdp.exe", &[]),
            dir.join("invoicefdp.exe"),
            "no direction override"
        );
        assert_eq!(download_path(&dir, "a\nb.txt", &[]), dir.join("ab.txt"));
        assert!(download_path(&dir, &"x".repeat(400), &[]).file_name().unwrap().len() <= 200);
        let first = download_path(&dir, "same.zip", &[]);
        assert_eq!(
            download_path(&dir, "same.zip", std::slice::from_ref(&first)),
            dir.join("same (2).zip"),
            "a name taken in the same moment"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
