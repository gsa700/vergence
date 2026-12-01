//! Trails: a browser's history kept by task, not by time. A trail is the
//! pages a person went through for one thing, in order: the links followed
//! from one page to the next (or opened from it in a new tab) stay on the
//! tab's trail; an address or a search of their own, or coming back after a
//! long pause, starts another. A trail is named from its first search, else
//! its first page's title, until the person names it; it is kept until they
//! close it, and closed ones go to an archive that is found by words, not
//! deleted. All of it on this computer, made by these rules alone.
//!
//! Which view's pages make trails is the program's to say (its policy): a
//! browser's tabs, not a message shown in a mail program. A site whose data
//! is forgotten leaves the trails too.

use std::path::Path;

/// A trail's pages at most: past it, the oldest go.
pub const MAX_PAGES: usize = 100;

/// Closed trails kept at most (the archive), and open ones: past them, the
/// longest unchanged go.
pub const MAX_CLOSED: usize = 1000;
pub const MAX_OPEN: usize = 200;

/// The longest title and address a trail keeps (a page's own title can be
/// megabytes; a trail is a list to read).
pub const MAX_TITLE: usize = 512;
pub const MAX_URI: usize = 4096;

/// A pause after which a tab's next page starts a new trail (seconds).
pub const PAUSE: u64 = 30 * 60;

/// A page of a trail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub uri: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trail {
    pub id: u64,
    /// The person's name for it (empty: named from its pages).
    pub named: String,
    pub pages: Vec<Page>,
    /// The page it was left at.
    pub last: usize,
    /// When it last changed (seconds since 1970).
    pub updated: u64,
    pub closed: bool,
}

impl Trail {
    /// Its name: the person's, else its first search's words, else its first
    /// page's title, else its first page's host.
    pub fn name(&self) -> String {
        if !self.named.is_empty() {
            return self.named.clone();
        }
        if let Some(q) = self.pages.iter().find_map(|p| search_words(&p.uri)) {
            return q;
        }
        if let Some(p) = self.pages.iter().find(|p| !p.title.trim().is_empty()) {
            return p.title.trim().to_string();
        }
        self.pages.first().map(|p| crate::protection::host_of(&p.uri)).unwrap_or_default()
    }

    /// Its words are in its name, or a page's title or address (any case).
    fn has(&self, words: &[String]) -> bool {
        let mut text = self.name().to_lowercase();
        for p in &self.pages {
            text.push('\n');
            text.push_str(&p.title.to_lowercase());
            text.push('\n');
            text.push_str(&p.uri.to_lowercase());
        }
        words.iter().all(|w| text.contains(w.as_str()))
    }
}

/// The words of a search, if `uri` is a search engine's results page (its
/// query in `q` or `p`).
pub fn search_words(uri: &str) -> Option<String> {
    let host = crate::protection::host_of(uri);
    let engine = ["duckduckgo.", "google.", "bing.", "startpage.", "kagi.", "ecosia.", "search.brave.", "yahoo."]
        .iter()
        .any(|e| host.starts_with(e) || host.contains(&format!(".{e}")));
    if !engine {
        return None;
    }
    let query = uri.split_once('?')?.1.split('#').next()?;
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        let words = if k == "q" || k == "p" { decode_query(v) } else { return None };
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        (!words.is_empty()).then_some(words)
    })
}

/// A query's value as text: `+` a space, `%XX` its byte.
fn decode_query(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(x) => {
                        out.push(x);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a page belongs in trails: one on the web or a file, not a blank
/// or a program's own page.
pub fn kept(uri: &str) -> bool {
    let l = uri.to_ascii_lowercase();
    (l.starts_with("https://") || l.starts_with("http://") || l.starts_with("file://"))
        && !uri.contains(char::is_whitespace)
        && uri.len() <= MAX_URI
}

/// Every trail.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trails {
    list: Vec<Trail>,
    next: u64,
}

impl Trails {
    pub fn get(&self, id: u64) -> Option<&Trail> {
        self.list.iter().find(|t| t.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Trail> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    /// Whether `id` is a trail still open (a tab's pages may join it).
    pub fn open(&self, id: u64) -> bool {
        self.get(id).is_some_and(|t| !t.closed)
    }

    /// A new trail, its first page `uri`; its number. An open trail that is
    /// that page alone (the same address typed again) is taken up instead of
    /// a second one like it.
    pub fn start(&mut self, now: u64, uri: &str, title: &str) -> u64 {
        let title = &crate::cut(title, MAX_TITLE);
        if let Some(t) = self.list.iter_mut().find(|t| !t.closed && t.pages.len() == 1 && t.pages[0].uri == uri) {
            t.updated = now;
            if !title.is_empty() {
                t.pages[0].title = title.into();
            }
            return t.id;
        }
        self.next = self.next.max(self.list.iter().map(|t| t.id).max().unwrap_or(0)) + 1;
        let id = self.next;
        self.list.push(Trail {
            id,
            named: String::new(),
            pages: vec![Page { uri: uri.into(), title: title.into() }],
            last: 0,
            updated: now,
            closed: false,
        });
        self.trim();
        id
    }

    /// `uri` reached on trail `id`: a page it has already (gone back to, or
    /// reloaded) is where it is left now; a new one follows the page it was
    /// left at, the pages that came after that (gone back from) giving way,
    /// as a tab's history does.
    pub fn visit(&mut self, id: u64, now: u64, uri: &str, title: &str) {
        let title = &crate::cut(title, MAX_TITLE);
        let Some(t) = self.get_mut(id) else { return };
        t.updated = now;
        if let Some(i) = t.pages.iter().position(|p| p.uri == uri) {
            t.last = i;
            if !title.is_empty() {
                t.pages[i].title = title.into();
            }
            return;
        }
        t.pages.truncate(t.last + 1);
        t.pages.push(Page { uri: uri.into(), title: title.into() });
        if t.pages.len() > MAX_PAGES {
            t.pages.remove(0);
        }
        t.last = t.pages.len() - 1;
    }

    /// A page's title, known after it was reached.
    pub fn title(&mut self, id: u64, uri: &str, title: &str) -> bool {
        let title = &crate::cut(title, MAX_TITLE);
        let Some(p) = self.get_mut(id).and_then(|t| t.pages.iter_mut().find(|p| p.uri == uri)) else { return false };
        if p.title == *title {
            return false;
        }
        p.title = title.into();
        true
    }

    /// Named by the person (empty: from its pages again).
    pub fn rename(&mut self, id: u64, name: &str) -> bool {
        let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        match self.get_mut(id) {
            Some(t) => {
                t.named = name;
                true
            }
            None => false,
        }
    }

    /// Closed (to the archive), or opened again.
    pub fn set_closed(&mut self, id: u64, closed: bool, now: u64) -> bool {
        let Some(t) = self.get_mut(id) else { return false };
        if t.closed == closed {
            return false;
        }
        t.closed = closed;
        t.updated = now;
        self.trim();
        true
    }

    /// The pages of `site` and the sites under it gone from every trail, and
    /// a trail left with none; true if any went.
    pub fn forget_site(&mut self, site: &str) -> bool {
        let under = format!(".{site}");
        let mut any = false;
        for t in &mut self.list {
            let at = t.pages.get(t.last).map(|p| p.uri.clone());
            let before = t.pages.len();
            t.pages.retain(|p| {
                let h = crate::protection::host_of(&p.uri);
                h != site && !h.ends_with(&under)
            });
            if t.pages.len() != before {
                any = true;
                t.last =
                    at.and_then(|u| t.pages.iter().position(|p| p.uri == u)).unwrap_or(t.pages.len().saturating_sub(1));
            }
        }
        self.list.retain(|t| !t.pages.is_empty());
        any
    }

    /// The open trails, or the closed ones `query`'s words are all in; most
    /// recently changed first, `max` at most.
    pub fn find(&self, query: &str, max: usize) -> Vec<&Trail> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut found: Vec<&Trail> =
            self.list.iter().filter(|t| if words.is_empty() { !t.closed } else { t.closed && t.has(&words) }).collect();
        found.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.id.cmp(&a.id)));
        found.truncate(max);
        found
    }

    /// How many are closed.
    pub fn closed(&self) -> usize {
        self.list.iter().filter(|t| t.closed).count()
    }

    /// The longest unchanged go past the limits.
    fn trim(&mut self) {
        for (closed, max) in [(true, MAX_CLOSED), (false, MAX_OPEN)] {
            let n = self.list.iter().filter(|t| t.closed == closed).count();
            if n > max {
                let mut times: Vec<u64> = self.list.iter().filter(|t| t.closed == closed).map(|t| t.updated).collect();
                times.sort_unstable();
                let cut = times[n - max - 1];
                let mut drop = n - max;
                self.list.retain(|t| {
                    if drop > 0 && t.closed == closed && t.updated <= cut {
                        drop -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
        }
    }

    /// As the file keeps them: a line "trail <id> <open|closed> <updated>
    /// <last> <name>" (the person's name, maybe empty), then "page <uri>
    /// <title>" lines. Line breaks in names and titles become spaces.
    pub fn text(&self) -> String {
        let one = |s: &str| s.replace(['\n', '\r'], " ");
        let mut out = String::new();
        for t in &self.list {
            let state = if t.closed { "closed" } else { "open" };
            out.push_str(&format!("trail {} {state} {} {} {}\n", t.id, t.updated, t.last, one(&t.named)));
            for p in &t.pages {
                out.push_str(&format!("page {} {}\n", p.uri, one(&p.title)));
            }
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped.
    pub fn parse(text: &str) -> Trails {
        let mut list: Vec<Trail> = Vec::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("trail ") {
                let mut f = rest.splitn(5, ' ');
                let (Some(id), Some(state), Some(updated), Some(last)) = (f.next(), f.next(), f.next(), f.next())
                else {
                    continue;
                };
                let (Ok(id), Ok(updated), Ok(last)) = (id.parse(), updated.parse(), last.parse()) else { continue };
                if list.iter().any(|t| t.id == id) {
                    continue;
                }
                list.push(Trail {
                    id,
                    named: f.next().unwrap_or("").trim().to_string(),
                    pages: Vec::new(),
                    last,
                    updated,
                    closed: state == "closed",
                });
            } else if let Some(rest) = line.strip_prefix("page ")
                && let Some(t) = list.last_mut()
            {
                let (uri, title) = rest.split_once(' ').unwrap_or((rest, ""));
                if kept(uri) && t.pages.len() < MAX_PAGES {
                    t.pages.push(Page { uri: uri.into(), title: title.into() });
                }
            }
        }
        list.retain(|t| !t.pages.is_empty());
        for t in &mut list {
            t.last = t.last.min(t.pages.len() - 1);
        }
        let next = list.iter().map(|t| t.id).max().unwrap_or(0);
        Trails { list, next }
    }

    /// Read from `path` (none there: none).
    pub fn load(path: &Path) -> Trails {
        std::fs::read_to_string(path).map(|t| Trails::parse(&t)).unwrap_or_default()
    }

    /// Written to `path`, owner-only (it is where the person has been).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_from_the_first_search_else_the_first_title() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/", "");
        t.visit(a, 11, "https://duckduckgo.com/?q=rm1000x+review&t=h", "rm1000x review at DuckDuckGo");
        t.visit(a, 12, "https://b.example/rm1000x", "RM1000x");
        assert_eq!(t.get(a).unwrap().name(), "rm1000x review");
        let b = t.start(20, "https://c.example/", "");
        t.title(b, "https://c.example/", "ArgyllCMS");
        assert_eq!(t.get(b).unwrap().name(), "ArgyllCMS");
        t.rename(b, "  Color   calibration ");
        assert_eq!(t.get(b).unwrap().name(), "Color calibration");
        t.rename(b, "");
        assert_eq!(t.get(b).unwrap().name(), "ArgyllCMS");
    }

    #[test]
    fn going_back_moves_where_it_was_left_and_a_new_link_takes_over() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/1", "1");
        t.visit(a, 11, "https://a.example/2", "2");
        t.visit(a, 12, "https://a.example/3", "3");
        t.visit(a, 13, "https://a.example/1", "");
        let tr = t.get(a).unwrap();
        assert_eq!((tr.last, tr.pages.len(), tr.pages[0].title.as_str()), (0, 3, "1"));
        t.visit(a, 14, "https://a.example/4", "4");
        let uris: Vec<&str> = t.get(a).unwrap().pages.iter().map(|p| p.uri.as_str()).collect();
        assert_eq!(uris, ["https://a.example/1", "https://a.example/4"]);
        assert_eq!(t.get(a).unwrap().last, 1);
    }

    #[test]
    fn the_same_address_again_takes_up_its_trail() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/", "A");
        assert_eq!(t.start(20, "https://a.example/", ""), a);
        assert_eq!(t.get(a).unwrap().updated, 20);
        t.visit(a, 21, "https://a.example/next", "");
        assert_ne!(t.start(30, "https://a.example/", ""), a, "a trail that went on is a task of its own");
    }

    #[test]
    fn closed_trails_found_by_words_open_ones_listed() {
        let mut t = Trails::default();
        let a = t.start(10, "https://psu.example/rm1000x", "Corsair RM1000x");
        let b = t.start(20, "https://argyll.example/", "ArgyllCMS");
        assert_eq!(t.find("", 10).iter().map(|t| t.id).collect::<Vec<_>>(), [b, a]);
        assert!(t.set_closed(a, true, 30));
        assert_eq!(t.find("", 10).len(), 1);
        assert_eq!(t.find("corsair", 10).iter().map(|t| t.id).collect::<Vec<_>>(), [a]);
        assert_eq!(t.find("psu.example rm1000x", 10).len(), 1);
        assert!(t.find("argyll", 10).is_empty(), "open ones are not in the archive");
        assert_eq!(t.closed(), 1);
        assert!(t.set_closed(a, false, 40));
        assert!(!t.open(99));
        assert!(t.open(a));
    }

    #[test]
    fn a_forgotten_site_leaves_every_trail() {
        let mut t = Trails::default();
        let a = t.start(10, "https://news.example/x", "x");
        t.visit(a, 11, "https://other.example/y", "y");
        t.visit(a, 12, "https://www.news.example/z", "z");
        t.visit(a, 13, "https://other.example/y", "");
        let b = t.start(20, "https://news.example/only", "");
        assert!(t.forget_site("news.example"));
        assert!(t.get(b).is_none(), "a trail left with no pages goes");
        let tr = t.get(a).unwrap();
        assert_eq!(tr.pages.len(), 1);
        assert_eq!(tr.pages[tr.last].uri, "https://other.example/y");
        assert!(!t.forget_site("news.example"));
    }

    #[test]
    fn kept_as_text_and_read_back() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/", "A page\nwith a break");
        t.visit(a, 11, "file:///home/u/notes.html", "");
        t.rename(a, "Notes");
        let b = t.start(12, "https://b.example/", "B");
        t.set_closed(b, true, 13);
        let back = Trails::parse(&(t.text() + "nonsense\ntrail x\npage not-an-address title\n"));
        assert_eq!(back.get(a).unwrap().pages[0].title, "A page with a break");
        assert_eq!(back.get(a).unwrap().name(), "Notes");
        assert!(back.get(b).unwrap().closed);
        assert_eq!(back.text(), Trails::parse(&back.text()).text());
        let mut back = back;
        assert!(back.start(14, "https://c.example/", "") > b, "numbers are never used twice");
    }

    #[test]
    fn the_longest_unchanged_go_past_the_limit() {
        let mut t = Trails::default();
        for i in 0..MAX_OPEN as u64 + 3 {
            t.start(i, &format!("https://s{i}.example/"), "");
        }
        assert_eq!(t.find("", usize::MAX).len(), MAX_OPEN);
        assert!(t.find("", usize::MAX).iter().all(|t| t.updated >= 3));
    }

    #[test]
    fn searches_read_from_engines_only() {
        assert_eq!(search_words("https://duckduckgo.com/?q=caf%C3%A9+near+me"), Some("café near me".into()));
        assert_eq!(search_words("https://www.google.com/search?hl=en&q=a%2Bb"), Some("a+b".into()));
        assert_eq!(search_words("https://shop.example/?q=boots"), None);
        assert_eq!(search_words("https://duckduckgo.com/?q=%"), Some("%".into()));
        assert_eq!(search_words("https://duckduckgo.com/"), None);
    }

    #[test]
    fn only_pages_on_the_web_or_files() {
        assert!(kept("https://a.example/") && kept("file:///tmp/x.html"));
        assert!(!kept("about:blank") && !kept("data:text/html,hi") && !kept("vergence:start"));
    }
}
