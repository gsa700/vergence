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

/// The times a trail was picked up again that are kept: past it, the oldest go.
pub const MAX_RESUMED: usize = 32;

/// A pause after which a tab's next page starts a new trail (seconds).
pub const PAUSE: u64 = 30 * 60;

/// A page of a trail, and the page it was reached from (an index into the
/// trail's pages, always an earlier one; None: the first). Pages are kept in
/// the order they were reached: going back and following another link
/// starts a branch off the page gone back to, the pages left kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub uri: String,
    pub title: String,
    pub from: Option<usize>,
    /// When it was last reached (seconds since 1970): history's time for it.
    pub at: u64,
}

/// A page as history lists it: its latest visit, on whichever trail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    pub uri: String,
    pub title: String,
    pub at: u64,
    pub trail: u64,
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
    /// When it was picked up again by a tab given back at a new start
    /// (seconds since 1970, oldest first, at most [`MAX_RESUMED`]): where
    /// one sitting ends and the next begins. Its pages keep the times they
    /// were reached: giving a tab back is not a visit.
    pub resumed: Vec<u64>,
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

    /// The pages that led to the one at `uri` (address and title), the
    /// nearest first, at most `most`: where Back goes from it.
    pub fn led_to(&self, uri: &str, most: usize) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut at = self.pages.iter().find(|p| p.uri == uri).and_then(|p| p.from);
        while let Some(p) = at.and_then(|i| self.pages.get(i)) {
            if out.len() == most {
                break;
            }
            out.push((p.uri.clone(), p.title.clone()));
            at = p.from;
        }
        out
    }

    /// Which pages are on a branch (shown a step in under where they came
    /// from): a page reached from another than the one before it, and those
    /// that follow on from it. One step only, however deep the branches go.
    pub fn branched(&self) -> Vec<bool> {
        let mut b = vec![false; self.pages.len()];
        for i in 1..self.pages.len() {
            b[i] = match self.pages[i].from {
                Some(f) if f + 1 == i => b[f],
                Some(_) => true,
                None => false,
            };
        }
        b
    }

    /// Only the pages `keep` says, each still reached from its nearest kept
    /// page before; where it was left moved with it (to the nearest kept
    /// page before, if it went).
    fn retain_pages(&mut self, keep: &[bool]) {
        let mut new_at = vec![None; self.pages.len()];
        let mut n = 0;
        for (i, k) in keep.iter().enumerate() {
            if *k {
                new_at[i] = Some(n);
                n += 1;
            }
        }
        // A kept page's from: its own, or that page's, up to one kept.
        let kept_from = |pages: &[Page], i: usize| -> Option<usize> {
            let mut f = pages[i].from;
            while let Some(j) = f {
                if let Some(at) = new_at[j] {
                    return Some(at);
                }
                f = pages[j].from;
            }
            None
        };
        let froms: Vec<Option<usize>> = (0..self.pages.len()).map(|i| kept_from(&self.pages, i)).collect();
        let last = (0..=self.last.min(self.pages.len().saturating_sub(1))).rev().find_map(|i| new_at[i]).unwrap_or(0);
        let old = std::mem::take(&mut self.pages);
        for (i, mut p) in old.into_iter().enumerate() {
            if keep[i] {
                // The first page left is reached from nothing.
                p.from = if self.pages.is_empty() { None } else { froms[i] };
                self.pages.push(p);
            }
        }
        self.last = last.min(self.pages.len().saturating_sub(1));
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
            t.pages[0].at = now;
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
            pages: vec![Page { uri: uri.into(), title: title.into(), from: None, at: now }],
            last: 0,
            updated: now,
            closed: false,
            resumed: Vec::new(),
        });
        self.trim();
        id
    }

    /// The open trail a tab left at `uri` would be on: the one left at that
    /// page, the most lately changed of them, none of `taken` (the trails
    /// other tabs are on now).
    pub fn left_at(&self, uri: &str, taken: &[u64]) -> Option<u64> {
        self.list
            .iter()
            .filter(|t| !t.closed && !taken.contains(&t.id))
            .filter(|t| t.pages.get(t.last).is_some_and(|p| p.uri == uri))
            .max_by_key(|t| t.updated)
            .map(|t| t.id)
    }

    /// Trail `id` goes on in a tab given back with its history. No page is
    /// reached by that: its pages keep their times. A trail not changed
    /// since `sitting` began (this start of the service) is picked up from
    /// an earlier sitting, and when is kept; one of this sitting (its tab
    /// was let go of to save memory) only goes on.
    pub fn pick_up(&mut self, id: u64, now: u64, sitting: u64) -> bool {
        let Some(t) = self.get_mut(id) else { return false };
        if t.updated < sitting {
            t.resumed.push(now);
            if t.resumed.len() > MAX_RESUMED {
                t.resumed.remove(0);
            }
        }
        t.updated = now;
        true
    }

    /// `uri` reached on trail `id`: a page it has already (gone back to, or
    /// reloaded) is where it is left now; a new one is reached from the page
    /// it was left at. Gone back and on by another link, the pages left stay:
    /// the new ones are a branch off the page gone back to.
    pub fn visit(&mut self, id: u64, now: u64, uri: &str, title: &str) {
        let title = &crate::cut(title, MAX_TITLE);
        let Some(t) = self.get_mut(id) else { return };
        t.updated = now;
        if let Some(i) = t.pages.iter().position(|p| p.uri == uri) {
            t.last = i;
            t.pages[i].at = now;
            if !title.is_empty() {
                t.pages[i].title = title.into();
            }
            return;
        }
        let from = Some(t.last.min(t.pages.len().saturating_sub(1)));
        t.pages.push(Page { uri: uri.into(), title: title.into(), from, at: now });
        if t.pages.len() > MAX_PAGES {
            let mut keep = vec![true; t.pages.len()];
            keep[0] = false;
            t.retain_pages(&keep);
        }
        t.last = t.pages.len() - 1;
    }

    /// The pages of `uri`'s branch gone from trail `id`: the page and every
    /// page reached from it, on and on; left at the page it branched from if
    /// it was left in it. Only a branch's page (not the trail's own line).
    pub fn remove_branch(&mut self, id: u64, uri: &str) -> bool {
        let Some(t) = self.get_mut(id) else { return false };
        let Some(i) = t.pages.iter().position(|p| p.uri == uri) else { return false };
        if !t.branched().get(i).copied().unwrap_or(false) {
            return false;
        }
        let mut keep = vec![true; t.pages.len()];
        keep[i] = false;
        for j in i + 1..t.pages.len() {
            if t.pages[j].from.is_some_and(|f| !keep[f]) {
                keep[j] = false;
            }
        }
        let back_to = t.pages[i].from;
        let left_in = !keep[t.last];
        t.retain_pages(&keep);
        if left_in {
            t.last = back_to.unwrap_or(0).min(t.pages.len().saturating_sub(1));
        }
        true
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
            let keep: Vec<bool> = t
                .pages
                .iter()
                .map(|p| {
                    let h = crate::protection::host_of(&p.uri);
                    h != site && !h.ends_with(&under)
                })
                .collect();
            if keep.contains(&false) {
                any = true;
                t.retain_pages(&keep);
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

    /// History: every page of every trail, open or closed, once each (at
    /// its latest visit), most recent first; only those `query`'s words are
    /// all in (its title or address, any case); from the `from`th on, `max`
    /// at most. And whether there are more after them.
    pub fn history(&self, query: &str, from: usize, max: usize) -> (Vec<Visit>, bool) {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut latest: std::collections::HashMap<&str, Visit> = std::collections::HashMap::new();
        for t in &self.list {
            for p in &t.pages {
                if !words.is_empty() {
                    let text = format!("{}\n{}", p.title.to_lowercase(), p.uri.to_lowercase());
                    if !words.iter().all(|w| text.contains(w.as_str())) {
                        continue;
                    }
                }
                let newer = latest.get(p.uri.as_str()).is_none_or(|v| p.at > v.at);
                if newer {
                    let v = Visit { uri: p.uri.clone(), title: p.title.clone(), at: p.at, trail: t.id };
                    latest.insert(&p.uri, v);
                }
            }
        }
        let mut all: Vec<Visit> = latest.into_values().collect();
        all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.uri.cmp(&b.uri)));
        let more = all.len() > from.saturating_add(max);
        (all.into_iter().skip(from).take(max).collect(), more)
    }

    /// Pages last reached before `cutoff` gone from every trail (history kept
    /// for a time), and trails left with none; true if any went.
    pub fn forget_before(&mut self, cutoff: u64) -> bool {
        self.remove_pages(|_, p| p.at < cutoff)
    }

    /// History cleared from `since` on (0: all of it): the pages reached
    /// since then gone from the trails, which are one record with history
    /// (else cleared history could still be read on the start page). With
    /// `keep_named`, trails the person named stay whole.
    pub fn clear(&mut self, since: u64, keep_named: bool) -> bool {
        self.remove_pages(|t, p| p.at >= since && !(keep_named && !t.named.is_empty()))
    }

    /// The page at `uri` gone from every trail, named ones too, and trails
    /// left with none; true if any went.
    pub fn remove_page(&mut self, uri: &str) -> bool {
        self.remove_pages(|_, p| p.uri == uri)
    }

    fn remove_pages(&mut self, gone: impl Fn(&Trail, &Page) -> bool) -> bool {
        let mut any = false;
        for i in 0..self.list.len() {
            let keep: Vec<bool> = self.list[i].pages.iter().map(|p| !gone(&self.list[i], p)).collect();
            if keep.contains(&false) {
                any = true;
                self.list[i].retain_pages(&keep);
            }
        }
        self.list.retain(|t| !t.pages.is_empty());
        any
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
    /// <title>" lines for pages reached from the one before, "pagefrom <n>
    /// <uri> <title>" for a branch's first page (reached from page n; a
    /// version that knows no branches skips it), then "at <t> <t>..." with
    /// when each page was last reached (a version that knows no history
    /// skips it). Line breaks in names and titles become spaces.
    pub fn text(&self) -> String {
        let one = |s: &str| s.replace(['\n', '\r'], " ");
        let mut out = String::new();
        for t in &self.list {
            let state = if t.closed { "closed" } else { "open" };
            out.push_str(&format!("trail {} {state} {} {} {}\n", t.id, t.updated, t.last, one(&t.named)));
            for (i, p) in t.pages.iter().enumerate() {
                match p.from {
                    Some(f) if f + 1 != i => out.push_str(&format!("pagefrom {f} {} {}\n", p.uri, one(&p.title))),
                    _ => out.push_str(&format!("page {} {}\n", p.uri, one(&p.title))),
                }
            }
            let at: Vec<String> = t.pages.iter().map(|p| p.at.to_string()).collect();
            out.push_str(&format!("at {}\n", at.join(" ")));
            if !t.resumed.is_empty() {
                let resumed: Vec<String> = t.resumed.iter().map(u64::to_string).collect();
                out.push_str(&format!("resumed {}\n", resumed.join(" ")));
            }
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped.
    pub fn parse(text: &str) -> Trails {
        let mut list: Vec<Trail> = Vec::new();
        // The last trail's page lines, read or skipped: its "at" line names
        // a time for each, kept or not.
        let mut read: Vec<bool> = Vec::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("at ")
                && let Some(t) = list.last_mut()
            {
                let kept_pages = read.iter().zip(rest.split_whitespace()).filter(|(r, _)| **r).map(|(_, at)| at);
                for (p, at) in t.pages.iter_mut().zip(kept_pages) {
                    if let Ok(at) = at.parse() {
                        p.at = at;
                    }
                }
                read.clear();
                continue;
            }
            if line.starts_with("trail ") {
                read.clear();
            }
            if let Some(rest) = line.strip_prefix("resumed ")
                && let Some(t) = list.last_mut()
            {
                t.resumed = rest.split_whitespace().filter_map(|t| t.parse().ok()).take(MAX_RESUMED).collect();
                continue;
            }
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
                    resumed: Vec::new(),
                });
            } else if let Some(rest) = line.strip_prefix("page ")
                && let Some(t) = list.last_mut()
            {
                let (uri, title) = rest.split_once(' ').unwrap_or((rest, ""));
                let take = kept(uri) && t.pages.len() < MAX_PAGES;
                read.push(take);
                if take {
                    let from = t.pages.len().checked_sub(1);
                    t.pages.push(Page { uri: uri.into(), title: title.into(), from, at: t.updated });
                }
            } else if let Some(rest) = line.strip_prefix("pagefrom ")
                && let Some(t) = list.last_mut()
                && let Some((from, rest)) = rest.split_once(' ')
                && let Ok(from) = from.parse::<usize>()
            {
                let (uri, title) = rest.split_once(' ').unwrap_or((rest, ""));
                let take = kept(uri) && t.pages.len() < MAX_PAGES && from < t.pages.len();
                read.push(take);
                if take {
                    t.pages.push(Page { uri: uri.into(), title: title.into(), from: Some(from), at: t.updated });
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
        vergence_config::write_private(path, self.text().as_bytes())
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
    fn going_back_and_on_by_another_link_keeps_a_branch() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/1", "1");
        t.visit(a, 11, "https://a.example/2", "2");
        t.visit(a, 12, "https://a.example/3", "3");
        t.visit(a, 13, "https://a.example/1", "");
        let tr = t.get(a).unwrap();
        assert_eq!((tr.last, tr.pages.len(), tr.pages[0].title.as_str()), (0, 3, "1"));
        // On from page 1 by another link: 2 and 3 stay, 4 a branch off 1.
        t.visit(a, 14, "https://a.example/4", "4");
        t.visit(a, 15, "https://a.example/5", "5");
        let tr = t.get(a).unwrap();
        let uris: Vec<&str> = tr.pages.iter().map(|p| p.uri.as_str()).collect();
        assert_eq!(
            uris,
            [
                "https://a.example/1",
                "https://a.example/2",
                "https://a.example/3",
                "https://a.example/4",
                "https://a.example/5"
            ]
        );
        assert_eq!(tr.branched(), [false, false, false, true, true], "4 and the page on from it, a step in");
        assert_eq!(tr.last, 4, "left at the newest");
        // A branch off the branch: still one step in.
        t.visit(a, 16, "https://a.example/4", "");
        t.visit(a, 17, "https://a.example/6", "6");
        assert_eq!(t.get(a).unwrap().branched(), [false, false, false, true, true, true]);
        // Kept as text and read back, branches and all.
        let back = Trails::parse(&t.text());
        assert_eq!(back.get(a).unwrap().branched(), [false, false, false, true, true, true]);
        assert_eq!(back.get(a).unwrap().pages[3].from, Some(0));
        // An older version's reading: the branch's first page is skipped.
        let old: String = t.text().lines().filter(|l| !l.starts_with("pagefrom ")).map(|l| format!("{l}\n")).collect();
        // (4 and 6 start branches; 5 follows on, kept as a plain page.)
        assert_eq!(Trails::parse(&old).get(a).unwrap().pages.len(), 4);
    }

    #[test]
    fn a_branch_removed_with_the_pages_on_from_it() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/1", "1");
        t.visit(a, 11, "https://a.example/2", "2");
        t.visit(a, 12, "https://a.example/1", "");
        t.visit(a, 13, "https://a.example/b1", "b1");
        t.visit(a, 14, "https://a.example/b2", "b2");
        assert!(!t.remove_branch(a, "https://a.example/2"), "the trail's own line is not a branch");
        assert!(t.remove_branch(a, "https://a.example/b1"));
        let tr = t.get(a).unwrap();
        let uris: Vec<&str> = tr.pages.iter().map(|p| p.uri.as_str()).collect();
        assert_eq!(uris, ["https://a.example/1", "https://a.example/2"]);
        assert_eq!(tr.last, 0, "left in the branch: back at the page it came from");
        assert_eq!(tr.branched(), [false, false]);
    }

    #[test]
    fn the_oldest_page_goes_past_the_limit_branches_kept_in_place() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/0", "");
        for i in 1..MAX_PAGES {
            t.visit(a, 10 + i as u64, &format!("https://a.example/{i}"), "");
        }
        t.visit(a, 500, "https://a.example/5", "");
        t.visit(a, 501, "https://a.example/branch", "");
        let tr = t.get(a).unwrap();
        assert_eq!(tr.pages.len(), MAX_PAGES);
        assert_eq!(tr.pages[0].uri, "https://a.example/1", "the first went");
        assert_eq!(tr.pages[0].from, None);
        let b = tr.pages.iter().position(|p| p.uri.ends_with("/branch")).unwrap();
        assert_eq!(tr.pages[tr.pages[b].from.unwrap()].uri, "https://a.example/5");
        assert!(tr.branched()[b]);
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
    fn a_page_removed_leaves_every_trail_and_history() {
        let mut t = Trails::default();
        let a = t.start(10, "https://a.example/1", "One");
        t.visit(a, 11, "https://a.example/2", "Two");
        t.visit(a, 12, "https://a.example/3", "Three");
        let b = t.start(20, "https://b.example/", "B");
        t.visit(b, 21, "https://a.example/2", "Two again");
        t.rename(b, "Kept by name");
        let c = t.start(30, "https://a.example/2", "Alone");
        t.set_closed(c, true, 31);
        assert!(t.remove_page("https://a.example/2"));
        assert!(t.get(c).is_none(), "a trail left with no pages goes");
        // The pages after it are reached from the one before it now.
        let tr = t.get(a).unwrap();
        assert_eq!(
            tr.pages.iter().map(|p| (p.uri.as_str(), p.from)).collect::<Vec<_>>(),
            [("https://a.example/1", None), ("https://a.example/3", Some(0))]
        );
        assert_eq!(t.get(b).unwrap().pages.len(), 1, "a named trail's too");
        let (all, _) = t.history("", 0, 10);
        assert!(all.iter().all(|v| v.uri != "https://a.example/2"));
        assert_eq!(all.len(), 3);
        assert!(!t.remove_page("https://a.example/2"));
        assert!(!t.remove_page("https://a.example/"), "the address whole, not its start");
    }

    #[test]
    fn a_tab_given_back_goes_on_with_its_trail_and_no_page_is_reached() {
        let mut t = Trails::default();
        let a = t.start(100, "https://a.example/1", "One");
        t.visit(a, 110, "https://a.example/2", "Two");
        let b = t.start(120, "https://b.example/", "B");
        // The trail left at that page; not one a tab is on already; not a closed one.
        assert_eq!(t.left_at("https://a.example/2", &[]), Some(a));
        assert_eq!(t.left_at("https://a.example/1", &[]), None, "left at its second page, not its first");
        assert_eq!(t.left_at("https://a.example/2", &[a]), None);
        t.set_closed(b, true, 130);
        assert_eq!(t.left_at("https://b.example/", &[]), None);
        // Picked up at a new start (the service began at 1000): when is kept,
        // the trail is of now, and its pages keep the times they were reached.
        assert!(t.pick_up(a, 1010, 1000));
        let trail = t.get(a).unwrap();
        assert_eq!((trail.resumed.clone(), trail.updated), (vec![1010], 1010));
        assert_eq!(trail.pages.iter().map(|p| p.at).collect::<Vec<_>>(), vec![100, 110]);
        // Given back again in the same sitting (let go of to save memory): no new mark.
        assert!(t.pick_up(a, 1020, 1000));
        assert_eq!(t.get(a).unwrap().resumed, vec![1010]);
        // Kept in the file and read back; a file without the line reads as before.
        let back = Trails::parse(&t.text());
        assert_eq!(back.get(a).unwrap().resumed, vec![1010]);
        assert!(back.get(b).unwrap().resumed.is_empty());
        assert!(!t.pick_up(999, 1, 0));
        // Only so many are kept.
        for i in 0..(MAX_RESUMED as u64 + 5) {
            t.pick_up(a, 2000 + i * 10, 2000 + i * 10 - 1);
        }
        let r = &t.get(a).unwrap().resumed;
        assert_eq!((r.len(), *r.last().unwrap()), (MAX_RESUMED, 2000 + (MAX_RESUMED as u64 + 4) * 10));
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
    fn history_each_page_once_at_its_latest_visit() {
        let mut t = Trails::default();
        let a = t.start(100, "https://a.example/", "A");
        t.visit(a, 110, "https://a.example/two", "Two");
        let b = t.start(120, "https://b.example/", "Bee");
        t.visit(b, 130, "https://a.example/", "A again");
        t.set_closed(a, true, 140);
        let (h, more) = t.history("", 0, 10);
        assert!(!more);
        let seen: Vec<(&str, u64)> = h.iter().map(|v| (v.uri.as_str(), v.at)).collect();
        assert_eq!(seen, [("https://a.example/", 130), ("https://b.example/", 120), ("https://a.example/two", 110)]);
        assert_eq!(h[0].trail, b, "the trail of its latest visit");
        // Words in the title or the address, closed trails too.
        let (h, _) = t.history("TWO example", 0, 10);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].title, "Two");
        // In pages.
        let (h, more) = t.history("", 1, 1);
        assert!(more);
        assert_eq!(h[0].uri, "https://b.example/");
        let (h, more) = t.history("", 2, 5);
        assert!(!more);
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn history_kept_for_a_time() {
        let mut t = Trails::default();
        let a = t.start(100, "https://old.example/", "");
        t.visit(a, 200, "https://new.example/", "");
        let b = t.start(150, "https://gone.example/", "");
        assert!(t.forget_before(160));
        assert!(t.get(b).is_none(), "a trail left with none goes");
        let a = t.get(a).unwrap();
        assert_eq!(a.pages.len(), 1);
        assert_eq!(a.pages[0].uri, "https://new.example/");
        assert_eq!(a.pages[0].from, None, "the first page left is reached from nothing");
        assert!(!t.clone().forget_before(160), "nothing more to go");
    }

    #[test]
    fn history_cleared_with_its_trails_named_ones_kept_if_asked() {
        let mut t = Trails::default();
        let a = t.start(100, "https://a.example/", "");
        t.visit(a, 300, "https://a.example/later", "");
        let named = t.start(310, "https://named.example/", "");
        t.rename(named, "Trip");
        // The last hour: the page reached since then goes, the earlier stays.
        assert!(t.clear(200, true));
        assert_eq!(t.get(a).unwrap().pages.len(), 1);
        assert!(t.get(named).is_some(), "a named trail kept whole");
        assert_eq!(t.history("", 0, 10).0.len(), 2);
        // All of it, named ones too.
        assert!(t.clear(0, false));
        assert!(t.history("", 0, 10).0.is_empty());
        assert!(t.find("", 10).is_empty(), "the trails went with it");
    }

    #[test]
    fn visit_times_kept_old_files_read_with_their_trails_time() {
        let mut t = Trails::default();
        let a = t.start(100, "https://a.example/", "A");
        t.visit(a, 150, "https://a.example/b", "B");
        let back = Trails::parse(&t.text());
        assert_eq!(back.get(a).unwrap().pages.iter().map(|p| p.at).collect::<Vec<_>>(), [100, 150]);
        // A file from before: no times, each page its trail's last change.
        let old: String = t.text().lines().filter(|l| !l.starts_with("at ")).map(|l| format!("{l}\n")).collect();
        let back = Trails::parse(&old);
        assert_eq!(back.get(a).unwrap().pages.iter().map(|p| p.at).collect::<Vec<_>>(), [150, 150]);
        // A page skipped in reading takes its time with it.
        let text = "trail 1 open 50 0 \npage https://a.example/ A\npage javascript:x X\npage https://c.example/ C\nat 10 20 30\n";
        let back = Trails::parse(text);
        assert_eq!(back.get(1).unwrap().pages.iter().map(|p| p.at).collect::<Vec<_>>(), [10, 30]);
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
