//! Bookmarks: pages a person keeps, in folders of their own. Two folders are
//! always there: the Toolbar (shown on the bookmarks toolbar and as the start
//! page's Pinned) and Other Bookmarks (everything else, and where the star
//! saves until the person picks a folder). All of it on this computer, in one
//! owner-only file; nothing syncs and nothing is fetched for it.
//!
//! The service keeps the one copy, as it keeps trails: every window sees the
//! same bookmarks, and a change one makes can't be lost to another's older
//! copy.

use std::collections::BTreeMap;
use std::path::Path;

/// The two folders that are always there.
pub const TOOLBAR: u64 = 1;
pub const OTHER: u64 = 2;

/// Bookmarks and folders kept at most, and how deep folders go (the Toolbar
/// and Other Bookmarks are the first level). Imports from other browsers
/// are far inside both; the limits keep a broken or hostile file from
/// growing the service without end.
pub const MAX_ITEMS: usize = 20_000;
pub const MAX_DEPTH: usize = 10;

/// The longest name and address kept.
pub const MAX_NAME: usize = 512;
pub const MAX_URI: usize = crate::trails::MAX_URI;

/// What the Toolbar holds before a person has kept anything: where the desktop
/// and the system under it come from and are explained, and one place to look
/// things up. All of it can be changed or removed, and stays that way.
const FIRST: [(&str, &str); 5] = [
    ("Vergence", "https://getvergence.org/"),
    ("Vergence on GitHub", "https://github.com/gsa700/vergence"),
    ("Void Linux", "https://voidlinux.org/"),
    ("Void Handbook", "https://docs.voidlinux.org/"),
    ("Wikipedia", "https://www.wikipedia.org/"),
];

/// A bookmark or a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    /// The folder it is in (0: the top, for the two fixed folders only).
    pub parent: u64,
    pub folder: bool,
    pub name: String,
    /// The page's address (empty for a folder).
    pub uri: String,
    /// When it was added (seconds since 1970).
    pub added: u64,
    /// A folder's items in order.
    pub children: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct Bookmarks {
    items: BTreeMap<u64, Item>,
    next: u64,
    /// Where the star saves: the folder last saved or moved to.
    last_folder: u64,
    /// Changes since the service started: a program reading the list in
    /// pages starts over when it moves.
    revision: u64,
}

impl Default for Bookmarks {
    fn default() -> Bookmarks {
        let mut items = BTreeMap::new();
        for (id, name) in [(TOOLBAR, "Toolbar"), (OTHER, "Other Bookmarks")] {
            items.insert(
                id,
                Item {
                    id,
                    parent: 0,
                    folder: true,
                    name: name.into(),
                    uri: String::new(),
                    added: 0,
                    children: Vec::new(),
                },
            );
        }
        Bookmarks { items, next: OTHER, last_folder: OTHER, revision: 0 }
    }
}

/// A name as kept: one line, trimmed, not past [`MAX_NAME`].
fn clean_name(name: &str) -> String {
    let one = name.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::cut(&one, MAX_NAME)
}

/// An address a bookmark may keep: a page on the web or a file, not too
/// long, one line (a javascript: or data: address is never kept).
pub fn kept(uri: &str) -> bool {
    uri.len() <= MAX_URI && !uri.contains(['\n', '\r', ' ']) && crate::trails::kept(uri)
}

impl Bookmarks {
    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.get(&id)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Where the star saves first.
    pub fn last_folder(&self) -> u64 {
        if self.items.get(&self.last_folder).is_some_and(|i| i.folder) { self.last_folder } else { OTHER }
    }

    /// Bookmarks and folders, the two fixed folders not counted.
    pub fn len(&self) -> usize {
        self.items.len() - 2
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A folder's level: the fixed folders are 1, a folder in them 2.
    fn depth(&self, id: u64) -> usize {
        let mut d = 0;
        let mut at = id;
        while at != 0 {
            d += 1;
            at = self.items.get(&at).map_or(0, |i| i.parent);
        }
        d
    }

    /// The levels of folders at and under `id` (a bookmark: 0).
    fn height(&self, id: u64) -> usize {
        match self.items.get(&id) {
            Some(i) if i.folder => 1 + i.children.iter().map(|c| self.height(*c)).max().unwrap_or(0),
            _ => 0,
        }
    }

    /// `id` is `folder` or inside it.
    fn within(&self, id: u64, folder: u64) -> bool {
        let mut at = id;
        while at != 0 {
            if at == folder {
                return true;
            }
            at = self.items.get(&at).map_or(0, |i| i.parent);
        }
        false
    }

    fn is_folder(&self, id: u64) -> bool {
        self.items.get(&id).is_some_and(|i| i.folder)
    }

    fn changed(&mut self) {
        self.revision += 1;
    }

    fn insert(&mut self, mut item: Item, index: usize) -> u64 {
        self.next += 1;
        item.id = self.next;
        let id = item.id;
        let parent = item.parent;
        self.items.insert(id, item);
        if let Some(p) = self.items.get_mut(&parent) {
            let at = index.min(p.children.len());
            p.children.insert(at, id);
        }
        id
    }

    /// A page kept in `folder` (None: where the star saves), at its end.
    pub fn add(&mut self, folder: Option<u64>, name: &str, uri: &str, now: u64) -> Option<u64> {
        self.add_at(folder, usize::MAX, name, uri, now)
    }

    /// The same, at `index` among the folder's items (past the end: last).
    pub fn add_at(&mut self, folder: Option<u64>, index: usize, name: &str, uri: &str, now: u64) -> Option<u64> {
        let parent = folder.unwrap_or_else(|| self.last_folder());
        if !kept(uri) || !self.is_folder(parent) || self.items.len() - 2 >= MAX_ITEMS {
            return None;
        }
        let name = clean_name(name);
        let item = Item { id: 0, parent, folder: false, name, uri: uri.into(), added: now, children: Vec::new() };
        let id = self.insert(item, index);
        if folder.is_some() {
            self.last_folder = parent;
        }
        self.changed();
        Some(id)
    }

    /// A new folder at the end of `parent`.
    pub fn new_folder(&mut self, parent: u64, name: &str, now: u64) -> Option<u64> {
        if !self.is_folder(parent) || self.depth(parent) >= MAX_DEPTH || self.items.len() - 2 >= MAX_ITEMS {
            return None;
        }
        let mut name = clean_name(name);
        if name.is_empty() {
            name = "New Folder".into();
        }
        let item = Item { id: 0, parent, folder: true, name, uri: String::new(), added: now, children: Vec::new() };
        let id = self.insert(item, usize::MAX);
        self.changed();
        Some(id)
    }

    /// A bookmark's name and address, or a folder's name (its `uri` not
    /// read). The fixed folders keep theirs.
    pub fn edit(&mut self, id: u64, name: &str, uri: &str) -> bool {
        if id == TOOLBAR || id == OTHER {
            return false;
        }
        let name = clean_name(name);
        let Some(item) = self.items.get_mut(&id) else { return false };
        if item.folder {
            if name.is_empty() || item.name == name {
                return false;
            }
            item.name = name;
        } else {
            if !kept(uri) || item.name == name && item.uri == uri {
                return false;
            }
            item.name = name;
            item.uri = uri.into();
        }
        self.changed();
        true
    }

    /// `id` moved into `folder` at `index` among its items (past the end:
    /// last). Never into itself, and never deeper than folders go.
    pub fn move_to(&mut self, id: u64, folder: u64, index: usize) -> bool {
        if id == TOOLBAR || id == OTHER || !self.items.contains_key(&id) || !self.is_folder(folder) {
            return false;
        }
        if self.within(folder, id) || self.depth(folder) + self.height(id) > MAX_DEPTH {
            return false;
        }
        let old = self.items[&id].parent;
        let Some(p) = self.items.get_mut(&old) else { return false };
        let was = p.children.iter().position(|c| *c == id);
        p.children.retain(|c| *c != id);
        // Within its own folder, an index counts the items as they were.
        let index = match was {
            Some(w) if old == folder && index > w => index - 1,
            _ => index,
        };
        let f = self.items.get_mut(&folder).expect("checked a folder");
        let at = index.min(f.children.len());
        f.children.insert(at, id);
        if let Some(i) = self.items.get_mut(&id) {
            i.parent = folder;
            if !i.folder {
                self.last_folder = folder;
            }
        }
        self.changed();
        true
    }

    /// A bookmark, or a folder with all that is in it. The fixed folders stay.
    pub fn remove(&mut self, id: u64) -> bool {
        if id == TOOLBAR || id == OTHER {
            return false;
        }
        let Some(item) = self.items.remove(&id) else { return false };
        if let Some(p) = self.items.get_mut(&item.parent) {
            p.children.retain(|c| *c != id);
        }
        let mut gone = item.children;
        while let Some(c) = gone.pop() {
            if let Some(i) = self.items.remove(&c) {
                gone.extend(i.children);
            }
        }
        self.changed();
        true
    }

    /// The bookmarks of the page at `uri` (the star is filled when any).
    pub fn of_uri(&self, uri: &str) -> Vec<u64> {
        self.items.values().filter(|i| !i.folder && i.uri == uri).map(|i| i.id).collect()
    }

    /// Everything in order, each folder before what is in it: the fixed
    /// folders first, then what they hold, as a list a program rebuilds the
    /// tree from.
    /// The sites of the Toolbar folder's bookmarks (and its folders'), each
    /// once, at most `max`: their addresses looked up ahead of a visit.
    pub fn toolbar_hosts(&self, max: usize) -> Vec<String> {
        let mut hosts: Vec<String> = Vec::new();
        let mut stack = vec![TOOLBAR];
        while let Some(id) = stack.pop() {
            let Some(item) = self.items.get(&id) else { continue };
            if item.folder {
                stack.extend(item.children.iter().rev());
                continue;
            }
            // One that came with Navigate: nothing asks about a site nobody chose.
            if item.added == 0 {
                continue;
            }
            let host = crate::protection::host_of(&item.uri);
            if !host.is_empty() && !hosts.contains(&host) {
                hosts.push(host);
                if hosts.len() == max {
                    break;
                }
            }
        }
        hosts
    }

    pub fn in_order(&self) -> Vec<&Item> {
        let mut out = Vec::with_capacity(self.items.len());
        let mut stack = vec![OTHER, TOOLBAR];
        while let Some(id) = stack.pop() {
            if let Some(i) = self.items.get(&id) {
                out.push(i);
                stack.extend(i.children.iter().rev());
            }
        }
        out
    }

    /// As the file keeps them: "vergence-bookmarks 1", "last <folder>", then
    /// each folder before what is in it, "folder <id> <parent> <added>
    /// <name>" and "mark <id> <parent> <added> <uri> <name>". The fixed
    /// folders are not written: they are always there.
    pub fn text(&self) -> String {
        let mut out = format!("vergence-bookmarks 1\nlast {}\n", self.last_folder());
        for i in self.in_order() {
            if i.id == TOOLBAR || i.id == OTHER {
                continue;
            }
            if i.folder {
                out.push_str(&format!("folder {} {} {} {}\n", i.id, i.parent, i.added, i.name));
            } else {
                out.push_str(&format!("mark {} {} {} {} {}\n", i.id, i.parent, i.added, i.uri, i.name));
            }
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped (an item
    /// whose folder is not before it, a second item of an id, an address
    /// not kept), and nothing past the limits is read.
    pub fn parse(text: &str) -> Bookmarks {
        let mut b = Bookmarks::default();
        let mut last = OTHER;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("last ") {
                last = rest.trim().parse().unwrap_or(OTHER);
                continue;
            }
            let (folder, rest) = if let Some(r) = line.strip_prefix("folder ") {
                (true, r)
            } else if let Some(r) = line.strip_prefix("mark ") {
                (false, r)
            } else {
                continue;
            };
            if b.items.len() - 2 >= MAX_ITEMS {
                break;
            }
            let mut f = rest.splitn(4, ' ');
            let (Some(id), Some(parent), Some(added)) = (f.next(), f.next(), f.next()) else { continue };
            let (Ok(id), Ok(parent), Ok(added)) = (id.parse::<u64>(), parent.parse::<u64>(), added.parse::<u64>())
            else {
                continue;
            };
            let rest = f.next().unwrap_or("");
            if id <= OTHER || b.items.contains_key(&id) || !b.is_folder(parent) {
                continue;
            }
            let (uri, name) = if folder { ("", rest) } else { rest.split_once(' ').unwrap_or((rest, "")) };
            if folder && b.depth(parent) >= MAX_DEPTH || !folder && !kept(uri) {
                continue;
            }
            let item =
                Item { id, parent, folder, name: clean_name(name), uri: uri.into(), added, children: Vec::new() };
            b.items.insert(id, item);
            if let Some(p) = b.items.get_mut(&parent) {
                p.children.push(id);
            }
            b.next = b.next.max(id);
        }
        b.last_folder = last;
        b
    }

    /// Read from `path`. None there: nothing was ever kept, and the Toolbar
    /// has [`FIRST`]. The first change writes the file, with whatever of them
    /// is left.
    pub fn load(path: &Path) -> Bookmarks {
        match std::fs::read_to_string(path) {
            Ok(t) => Bookmarks::parse(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Bookmarks::first(),
            Err(_) => Bookmarks::default(),
        }
    }

    fn first() -> Bookmarks {
        let mut b = Bookmarks::default();
        for (name, uri) in FIRST {
            // Added at no time: not by the person (toolbar_hosts).
            b.add(Some(TOOLBAR), name, uri, 0);
        }
        // The star saves where it does for everyone, and nothing has changed.
        b.last_folder = OTHER;
        b.revision = 0;
        b
    }

    /// Written to `path`, owner-only, whole or not at all.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::protection::write_whole(path, self.text().as_bytes())
    }
}

/// What an import brought in, and what it left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imported {
    pub bookmarks: usize,
    pub folders: usize,
    /// Already there (the same address and name in the same folder): an
    /// import made twice adds nothing the second time.
    pub already: usize,
    /// Addresses not kept (javascript: bookmarklets, place: queries) and
    /// anything past the limits.
    pub skipped: usize,
}

/// The longest file an import reads (a 20,000-bookmark export is a few MB).
pub const MAX_IMPORT: usize = 32 * 1024 * 1024;

/// A tag's attribute, its value's entities decoded (`tag`: the text
/// between `<` and `>`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let at = from + at;
        from = at + name.len();
        // A whole attribute name: space before it, `=` after it.
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest.split(char::is_whitespace).next().unwrap_or(""),
        };
        return Some(entities(value));
    }
    None
}

/// Where `close` (an ASCII end tag such as `</a>`) first is in `text`, any
/// case (without copying the rest of a document for each tag).
fn find_close(text: &str, close: &str) -> Option<usize> {
    text.match_indices("</")
        .map(|(i, _)| i)
        .find(|i| text.as_bytes().get(*i..*i + close.len()).is_some_and(|b| b.eq_ignore_ascii_case(close.as_bytes())))
}

/// Text with HTML's entities decoded (the few an export writes, and
/// numbered ones).
fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e <= 12);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => {
                    let n = if let Some(h) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                        u32::from_str_radix(h, 16).ok()
                    } else {
                        name.strip_prefix('#').and_then(|d| d.parse().ok())
                    };
                    n.and_then(char::from_u32)
                }
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl Bookmarks {
    /// The folder named `name` in `parent`, made if there is none (an
    /// import made again goes into the folders it made the first time).
    fn folder_named(&mut self, parent: u64, name: &str, added: u64, got: &mut Imported) -> Option<u64> {
        let name = clean_name(name);
        let found = self.items.get(&parent)?.children.iter().copied().find(|c| {
            let i = &self.items[c];
            i.folder && i.name == name
        });
        if found.is_some() {
            return found;
        }
        let id = self.new_folder(parent, &name, added)?;
        got.folders += 1;
        Some(id)
    }

    /// Bookmarks read from a browser's export (the Netscape bookmark file
    /// Firefox, Chrome and others write), their folders kept as they are.
    /// The export's toolbar folder becomes the Toolbar; everything else
    /// goes into Other Bookmarks (an export's own "Other Bookmarks" folder
    /// is merged into ours).
    pub fn import_html(&mut self, html: &str, now: u64) -> Imported {
        let mut got = Imported::default();
        let r0 = self.revision;
        // The folders the export's lists stand for, innermost last (None:
        // a folder that could not be made, whose contents are skipped).
        let mut stack: Vec<Option<u64>> = Vec::new();
        // A heading seen, waiting for the list it names: its folder.
        let mut pending: Option<Option<u64>> = None;
        let mut rest = html;
        while let Some(lt) = rest.find('<') {
            rest = &rest[lt + 1..];
            let Some(gt) = rest.find('>') else { break };
            let tag = &rest[..gt];
            rest = &rest[gt + 1..];
            let word = tag.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("").to_ascii_lowercase();
            let here = stack.last().copied().unwrap_or(Some(OTHER));
            match word.as_str() {
                "dl" => {
                    // The first list is the export's top; a heading's list is its folder.
                    let folder = pending.take().unwrap_or(if stack.is_empty() { Some(OTHER) } else { None });
                    stack.push(folder);
                }
                "/dl" => {
                    stack.pop();
                    pending = None;
                }
                "h1" => {
                    // The export's title, not a folder.
                    if let Some(end) = find_close(rest, "</h1>") {
                        rest = &rest[end + 5..];
                    }
                }
                "h3" => {
                    let end = find_close(rest, "</h3>").unwrap_or(rest.len());
                    let name = entities(&rest[..end]);
                    rest = &rest[(end + 5).min(rest.len())..];
                    let added = attribute(tag, "add_date").and_then(|d| d.parse().ok()).unwrap_or(now);
                    let top = stack.len() == 1;
                    pending = Some(if attribute(tag, "personal_toolbar_folder").is_some_and(|v| v == "true") {
                        Some(TOOLBAR)
                    } else if top && attribute(tag, "unfiled_bookmarks_folder").is_some_and(|v| v == "true") {
                        Some(OTHER)
                    } else {
                        here.and_then(|p| self.folder_named(p, &name, added, &mut got))
                    });
                    if pending == Some(None) {
                        got.skipped += 1;
                    }
                }
                "a" => {
                    let end = find_close(rest, "</a>").unwrap_or(rest.len());
                    let name = clean_name(&entities(&rest[..end]));
                    rest = &rest[(end + 4).min(rest.len())..];
                    let uri = attribute(tag, "href").unwrap_or_default();
                    let added = attribute(tag, "add_date").and_then(|d| d.parse().ok()).unwrap_or(now);
                    let Some(folder) = here else {
                        got.skipped += 1;
                        continue;
                    };
                    let there = self.items[&folder].children.iter().any(|c| {
                        let i = &self.items[c];
                        !i.folder && i.uri == uri && i.name == name
                    });
                    if there {
                        got.already += 1;
                        continue;
                    }
                    let last = self.last_folder;
                    match self.add(Some(folder), &name, &uri, added) {
                        Some(_) => got.bookmarks += 1,
                        None => got.skipped += 1,
                    }
                    // An import doesn't choose where the star saves.
                    self.last_folder = last;
                }
                _ => {}
            }
        }
        // One change, however many items: a reader starts over once.
        if self.revision != r0 {
            self.revision = r0 + 1;
        }
        got
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(b: &Bookmarks, folder: u64) -> Vec<String> {
        b.get(folder).unwrap().children.iter().map(|c| b.get(*c).unwrap().name.clone()).collect()
    }

    #[test]
    fn the_toolbar_s_sites_once_each_and_no_more_than_asked() {
        let mut b = Bookmarks::default();
        b.add(Some(TOOLBAR), "A", "https://a.example/x", 1).unwrap();
        let f = b.new_folder(TOOLBAR, "News", 2).unwrap();
        b.add(Some(f), "B", "https://B.example:8443/", 3).unwrap();
        b.add(Some(f), "A again", "https://a.example/y", 4).unwrap();
        b.add(Some(TOOLBAR), "C", "http://c.example/", 5).unwrap();
        b.add(Some(TOOLBAR), "A file", "file:///home/x.html", 6).unwrap();
        b.add(Some(OTHER), "Not on the toolbar", "https://d.example/", 7).unwrap();
        assert_eq!(b.toolbar_hosts(20), ["a.example", "b.example", "c.example"]);
        assert_eq!(b.toolbar_hosts(2), ["a.example", "b.example"]);
    }

    #[test]
    fn the_first_bookmarks_until_a_person_changes_them() {
        let d = std::env::temp_dir().join(format!("vergence-first-bookmarks-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("bookmarks");
        let mut b = Bookmarks::load(&file);
        assert_eq!((b.len(), b.last_folder(), b.revision()), (FIRST.len(), OTHER, 0));
        assert!(b.toolbar_hosts(20).is_empty(), "no site is asked about before anyone chose it");
        for id in b.get(TOOLBAR).unwrap().children.clone() {
            assert!(b.remove(id));
        }
        b.save(&file).unwrap();
        assert!(Bookmarks::load(&file).is_empty(), "removed is removed");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_two_folders_are_always_there() {
        let b = Bookmarks::default();
        assert!(b.is_empty());
        assert_eq!(b.in_order().iter().map(|i| i.id).collect::<Vec<_>>(), vec![TOOLBAR, OTHER]);
        let b = Bookmarks::parse("");
        assert_eq!(b.get(TOOLBAR).unwrap().name, "Toolbar");
        assert_eq!(b.get(OTHER).unwrap().name, "Other Bookmarks");
    }

    #[test]
    fn the_star_saves_to_other_bookmarks_then_the_last_folder_used() {
        let mut b = Bookmarks::default();
        let a = b.add(None, "A", "https://a.example/", 1).unwrap();
        assert_eq!(b.get(a).unwrap().parent, OTHER);
        let f = b.new_folder(TOOLBAR, "Work", 2).unwrap();
        // Making a folder doesn't move where the star saves.
        assert_eq!(b.last_folder(), OTHER);
        b.add(Some(f), "B", "https://b.example/", 3).unwrap();
        assert_eq!(b.last_folder(), f);
        let c = b.add(None, "C", "https://c.example/", 4).unwrap();
        assert_eq!(b.get(c).unwrap().parent, f);
        // Moving a bookmark is picking its folder too.
        b.move_to(c, TOOLBAR, 0);
        assert_eq!(b.last_folder(), TOOLBAR);
        // The folder gone: Other Bookmarks again.
        b.remove(f);
        b.last_folder = f;
        assert_eq!(b.last_folder(), OTHER);
    }

    #[test]
    fn a_page_dropped_between_two_is_kept_there() {
        let mut b = Bookmarks::default();
        b.add(Some(TOOLBAR), "A", "https://a.example/", 1).unwrap();
        b.add(Some(TOOLBAR), "B", "https://b.example/", 2).unwrap();
        b.add_at(Some(TOOLBAR), 1, "Between", "https://c.example/", 3).unwrap();
        b.add_at(Some(TOOLBAR), 0, "First", "https://d.example/", 4).unwrap();
        b.add_at(Some(TOOLBAR), 99, "Last", "https://e.example/", 5).unwrap();
        assert_eq!(names(&b, TOOLBAR), ["First", "A", "Between", "B", "Last"]);
        assert!(b.add_at(Some(TOOLBAR), 0, "No", "javascript:alert(1)", 6).is_none());
    }

    #[test]
    fn only_pages_on_the_web_or_files() {
        let mut b = Bookmarks::default();
        assert!(b.add(None, "x", "javascript:alert(1)", 1).is_none());
        assert!(b.add(None, "x", "data:text/html,hi", 1).is_none());
        assert!(b.add(None, "x", "https://a.example/\nmark 9 2 0 https://evil.example/ x", 1).is_none());
        assert!(b.add(None, "x", &format!("https://a.example/{}", "a".repeat(MAX_URI)), 1).is_none());
        assert!(b.add(None, "x", "file:///home/me/notes.html", 1).is_some());
        let a = b.add(None, "x", "https://a.example/", 1).unwrap();
        assert!(!b.edit(a, "x", "javascript:void(0)"));
        assert_eq!(b.get(a).unwrap().uri, "https://a.example/");
    }

    #[test]
    fn names_kept_on_one_line() {
        let mut b = Bookmarks::default();
        let a = b.add(None, "  Two\nlines\r\n ", "https://a.example/", 1).unwrap();
        assert_eq!(b.get(a).unwrap().name, "Two lines");
        let long = "é".repeat(MAX_NAME);
        let l = b.add(None, &long, "https://b.example/", 1).unwrap();
        assert!(b.get(l).unwrap().name.len() <= MAX_NAME);
        let f = b.new_folder(OTHER, " ", 1).unwrap();
        assert_eq!(b.get(f).unwrap().name, "New Folder");
    }

    #[test]
    fn the_fixed_folders_stay_as_they_are() {
        let mut b = Bookmarks::default();
        assert!(!b.remove(TOOLBAR));
        assert!(!b.remove(OTHER));
        assert!(!b.edit(TOOLBAR, "Mine", ""));
        assert!(!b.move_to(OTHER, TOOLBAR, 0));
        let f = b.new_folder(OTHER, "F", 1).unwrap();
        assert!(b.edit(f, "G", ""));
        assert_eq!(b.get(f).unwrap().name, "G");
    }

    #[test]
    fn moved_in_order_never_into_itself() {
        let mut b = Bookmarks::default();
        let ids: Vec<u64> =
            ["a", "b", "c", "d"].iter().map(|n| b.add(Some(OTHER), n, "https://x.example/", 1).unwrap()).collect();
        // Down past one: the index counts the items as they were.
        assert!(b.move_to(ids[0], OTHER, 2));
        assert_eq!(names(&b, OTHER), ["b", "a", "c", "d"]);
        assert!(b.move_to(ids[3], OTHER, 0));
        assert_eq!(names(&b, OTHER), ["d", "b", "a", "c"]);
        assert!(b.move_to(ids[1], OTHER, 99));
        assert_eq!(names(&b, OTHER), ["d", "a", "c", "b"]);
        let f = b.new_folder(OTHER, "f", 1).unwrap();
        let g = b.new_folder(f, "g", 1).unwrap();
        assert!(!b.move_to(f, g, 0), "into its own folder");
        assert!(!b.move_to(f, f, 0), "into itself");
        assert!(!b.move_to(f, ids[0], 0), "into a bookmark");
        assert!(b.move_to(g, TOOLBAR, 0));
        assert_eq!(b.get(g).unwrap().parent, TOOLBAR);
        assert_eq!(names(&b, TOOLBAR), ["g"]);
    }

    #[test]
    fn folders_go_ten_levels_deep_at_most() {
        let mut b = Bookmarks::default();
        let mut at = OTHER;
        for i in 2..=MAX_DEPTH {
            at = b.new_folder(at, &format!("level {i}"), 1).unwrap();
        }
        assert!(b.new_folder(at, "too deep", 1).is_none());
        assert!(b.add(Some(at), "fine", "https://a.example/", 1).is_some(), "a bookmark at the deepest level");
        // A folder two levels high can't go where it would end past the limit.
        let two = b.new_folder(TOOLBAR, "two", 1).unwrap();
        b.new_folder(two, "inner", 1).unwrap();
        let ninth = b.get(at).unwrap().parent;
        assert!(!b.move_to(two, ninth, 0));
        let eighth = b.get(ninth).unwrap().parent;
        assert!(b.move_to(two, eighth, 0));
    }

    #[test]
    fn a_folder_removed_with_all_in_it() {
        let mut b = Bookmarks::default();
        let f = b.new_folder(OTHER, "f", 1).unwrap();
        let g = b.new_folder(f, "g", 1).unwrap();
        b.add(Some(g), "a", "https://a.example/", 1).unwrap();
        let kept = b.add(Some(OTHER), "b", "https://b.example/", 1).unwrap();
        assert_eq!(b.len(), 4);
        assert!(b.remove(f));
        assert_eq!(b.len(), 1);
        assert!(b.get(kept).is_some());
        assert!(b.of_uri("https://a.example/").is_empty());
        assert_eq!(b.of_uri("https://b.example/"), vec![kept]);
    }

    #[test]
    fn no_more_than_the_limit() {
        let mut b = Bookmarks::default();
        for _ in 0..MAX_ITEMS {
            b.add(Some(OTHER), "", "https://a.example/", 1).unwrap();
        }
        assert!(b.add(Some(OTHER), "", "https://a.example/", 1).is_none());
        assert!(b.new_folder(OTHER, "f", 1).is_none());
        let read = Bookmarks::parse(&format!("{}mark 99999 2 1 https://b.example/ b\n", b.text()));
        assert_eq!(read.len(), MAX_ITEMS);
    }

    #[test]
    fn every_change_moves_the_revision() {
        let mut b = Bookmarks::default();
        let r = b.revision();
        let a = b.add(None, "a", "https://a.example/", 1).unwrap();
        assert!(b.revision() > r);
        let r = b.revision();
        assert!(!b.edit(a, "a", "https://a.example/"), "nothing changed");
        assert_eq!(b.revision(), r);
        assert!(b.edit(a, "b", "https://a.example/"));
        assert!(b.revision() > r);
    }

    #[test]
    fn kept_as_text_and_read_back() {
        let mut b = Bookmarks::default();
        let work = b.new_folder(TOOLBAR, "Work", 10).unwrap();
        b.add(Some(work), "Mail", "https://mail.example/inbox?x=1 2", 11);
        b.add(Some(work), "Mail", "https://mail.example/", 11).unwrap();
        let deep = b.new_folder(work, "Deep folder", 12).unwrap();
        b.add(Some(deep), "", "https://deep.example/", 13).unwrap();
        b.add(Some(OTHER), "A page", "file:///home/me/a.html", 14).unwrap();
        b.add(Some(TOOLBAR), "Last", "https://last.example/", 15).unwrap();
        let read = Bookmarks::parse(&b.text());
        assert_eq!(read.text(), b.text());
        assert_eq!(read.in_order(), b.in_order());
        assert_eq!(read.last_folder(), TOOLBAR);
        // New ids go on past the ones read.
        let mut read = read;
        let n = read.add(None, "n", "https://n.example/", 16).unwrap();
        assert!(b.get(n).is_none());
    }

    #[test]
    fn a_broken_file_read_as_far_as_it_makes_sense() {
        let text = "vergence-bookmarks 1\n\
                    last 77\n\
                    folder 5 1 0 Kept\n\
                    mark 6 5 0 https://a.example/ A\n\
                    mark 6 5 0 https://twice.example/ second of an id\n\
                    mark 7 40 0 https://b.example/ folder not before it\n\
                    mark 8 6 0 https://c.example/ in a bookmark\n\
                    mark 9 5 0 javascript:alert(1) not kept\n\
                    folder 1 0 0 the toolbar again\n\
                    mark x 5 0 https://d.example/ not a number\n\
                    garbage\n\
                    mark 10 5 0 https://e.example/\n";
        let b = Bookmarks::parse(text);
        assert_eq!(b.len(), 3);
        assert_eq!(b.get(TOOLBAR).unwrap().name, "Toolbar");
        assert_eq!(b.get(6).unwrap().uri, "https://a.example/");
        assert_eq!(b.get(10).unwrap().name, "");
        assert_eq!(b.last_folder(), OTHER, "no folder 77");
        // Folders past the deepest level are skipped with what is in them.
        let mut deep = String::new();
        let mut parent = OTHER;
        for id in 100..100 + MAX_DEPTH as u64 {
            deep.push_str(&format!("folder {id} {parent} 0 f\n"));
            parent = id;
        }
        deep.push_str(&format!("mark 500 {parent} 0 https://deep.example/ x\n"));
        let b = Bookmarks::parse(&deep);
        assert_eq!(b.len(), MAX_DEPTH - 1);
        assert!(b.get(500).is_none());
    }

    #[test]
    fn random_text_never_panics() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let words = ["folder", "mark", "last", "1", "2", "3", "0", "https://a.example/", "x", "\n", "é", "99"];
        for _ in 0..2000 {
            let mut text = String::new();
            for _ in 0..(next() % 60) {
                text.push_str(words[(next() % words.len() as u64) as usize]);
                text.push(if next() % 4 == 0 { '\n' } else { ' ' });
            }
            let b = Bookmarks::parse(&text);
            // What was read is whole: every item's folder holds it.
            for i in b.in_order() {
                if i.parent != 0 {
                    assert!(b.get(i.parent).unwrap().children.contains(&i.id));
                }
            }
            assert_eq!(b.in_order().len(), b.len() + 2);
            assert_eq!(Bookmarks::parse(&b.text()).text(), b.text());
        }
    }
    const EXPORT: &str = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- This is an automatically generated file. -->
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks Menu</H1>

<DL><p>
    <DT><A HREF="https://menu.example/" ADD_DATE="1600000000" LAST_MODIFIED="1600000001">On the menu</A>
    <DT><H3 ADD_DATE="1600000002" LAST_MODIFIED="1600000003" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks Toolbar</H3>
    <DL><p>
        <DT><A HREF="https://mail.example/?a=1&amp;b=2" ADD_DATE="1600000004">Mail &amp; more</A>
        <DT><H3 ADD_DATE="1600000005">Radio</H3>
        <DL><p>
            <DT><A HREF="https://qrz.example/" ADD_DATE="1600000006">QRZ &#8212; lookup</A>
            <DT><A HREF="javascript:void(document.title)">A bookmarklet</A>
            <DT><H3>Antennas</H3>
            <DL><p>
                <DT><A HREF="https://ant.example/" ICON="data:image/png;base64,iVBOR&gt;">Antenna</A>
            </DL><p>
        </DL><p>
        <HR>
        <DT><A HREF="place:sort=8&maxResults=10">Most Visited</A>
    </DL><p>
    <DT><H3 ADD_DATE="1600000007" UNFILED_BOOKMARKS_FOLDER="true">Other Bookmarks</H3>
    <DL><p>
        <DT><A HREF="file:///home/me/notes.html">Notes</A>
        <DD>A description, not a bookmark
    </DL><p>
</DL>
"#;

    #[test]
    fn a_firefox_export_imported_as_its_folders_are() {
        let mut b = Bookmarks::default();
        let got = b.import_html(EXPORT, 99);
        assert_eq!(got, Imported { bookmarks: 5, folders: 2, already: 0, skipped: 2 });
        assert_eq!(names(&b, TOOLBAR), ["Mail & more", "Radio"]);
        assert_eq!(names(&b, OTHER), ["On the menu", "Notes"]);
        let radio = b.get(TOOLBAR).unwrap().children[1];
        assert_eq!(names(&b, radio), ["QRZ \u{2014} lookup", "Antennas"]);
        let mail = b.get(b.get(TOOLBAR).unwrap().children[0]).unwrap();
        assert_eq!(mail.uri, "https://mail.example/?a=1&b=2");
        assert_eq!(mail.added, 1_600_000_004);
        let notes = b.get(b.get(OTHER).unwrap().children[1]).unwrap();
        assert_eq!(notes.added, 99, "no date: when imported");
        assert_eq!(b.last_folder(), OTHER, "an import doesn't move where the star saves");
    }

    #[test]
    fn an_import_made_twice_adds_nothing_more() {
        let mut b = Bookmarks::default();
        b.import_html(EXPORT, 1);
        let text = b.text();
        let r = b.revision();
        let got = b.import_html(EXPORT, 2);
        assert_eq!(got, Imported { bookmarks: 0, folders: 0, already: 5, skipped: 2 });
        assert_eq!(b.text(), text);
        assert_eq!(b.revision(), r, "nothing changed");
    }

    #[test]
    fn an_import_moves_the_revision_once() {
        let mut b = Bookmarks::default();
        let r = b.revision();
        b.import_html(EXPORT, 1);
        assert_eq!(b.revision(), r + 1);
    }

    #[test]
    fn entities_decoded_and_broken_ones_left() {
        assert_eq!(entities("a &amp; b &lt;c&gt; &#65;&#x42; &nope; & end"), "a & b <c> AB &nope; & end");
        assert_eq!(entities("&#1114112;"), "&#1114112;", "past the last character");
        assert_eq!(attribute(r#"A HREF="x" DATA-HREF="y""#, "href").as_deref(), Some("x"));
        assert_eq!(attribute(r#"A DATA-HREF="y" HREF='z'"#, "href").as_deref(), Some("z"));
        assert_eq!(attribute("A HREF=bare ADD_DATE=1", "href").as_deref(), Some("bare"));
        assert_eq!(attribute("A", "href"), None);
    }

    #[test]
    fn broken_exports_never_panic() {
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2000 {
            let mut text = EXPORT.as_bytes().to_vec();
            for _ in 0..(next() % 8) {
                if text.is_empty() {
                    break;
                }
                let at = (next() % text.len() as u64) as usize;
                match next() % 3 {
                    0 => {
                        text.remove(at);
                    }
                    1 => text.insert(at, b"<>&;\"'/ \xc3"[(next() % 9) as usize]),
                    _ => text.truncate(at),
                }
            }
            let mut b = Bookmarks::default();
            b.import_html(&String::from_utf8_lossy(&text), 1);
            assert_eq!(Bookmarks::parse(&b.text()).text(), b.text());
        }
        // Lists opened and never closed, deeper than folders go.
        let deep = "<DL>".to_string() + &"<DT><H3>f</H3><DL>".repeat(40) + "<DT><A HREF=\"https://a.example/\">a</A>";
        let mut b = Bookmarks::default();
        let got = b.import_html(&deep, 1);
        assert_eq!(got.folders, MAX_DEPTH - 1);
        assert_eq!(got.bookmarks, 0);
        assert!(got.skipped > 0);
    }

    /// A real export, when there is one to read: VERGENCE_BOOKMARKS_HTML=<file>
    /// cargo test -p vergence-web -- --ignored real_export
    #[test]
    #[ignore]
    fn a_real_export() {
        let Some(path) = std::env::var_os("VERGENCE_BOOKMARKS_HTML") else { return };
        let html = std::fs::read_to_string(path).unwrap();
        let mut b = Bookmarks::default();
        let got = b.import_html(&html, 1);
        let deepest = b.in_order().iter().map(|i| b.depth(i.id)).max().unwrap_or(0);
        println!(
            "{got:?}, {} items, {} in the toolbar, deepest {deepest}",
            b.len(),
            b.get(TOOLBAR).unwrap().children.len()
        );
        assert_eq!(Bookmarks::parse(&b.text()).text(), b.text());
        assert_eq!(b.import_html(&html, 2).bookmarks, 0);
    }
}
