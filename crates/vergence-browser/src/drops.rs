//! Bookmarks by dragging: what a drag of one carries, and where a drop of a
//! bookmark or a page would land, on the bookmarks bar and in the Bookmarks
//! window alike. The web service keeps the rules (nothing goes into itself);
//! they are read here too, so a drag says no before it is let go.

use vergence_protocol::web::BookmarkInfo;
use vergence_widgets::Bookmarks;

/// A bookmark or folder being dragged: its id.
const MARK_KIND: &str = "text/x-vergence-bookmark";
/// A page dragged out as a link with its title: "address\ntitle"
/// (vergence-files' desktop names the shortcut by it).
const LINK_KIND: &str = "text/x-vergence-link";
const URI_KIND: &str = "text/uri-list";

pub type Items = Vec<(String, Vec<u8>)>;

/// A page as a link (a folder or the desktop makes a shortcut of it), with
/// its title for the shortcut's name, and as text (a field takes the address).
pub fn page(uri: &str, title: &str) -> Items {
    vec![
        (URI_KIND.into(), format!("{uri}\r\n").into_bytes()),
        (LINK_KIND.into(), format!("{uri}\n{}", title.replace('\n', " ")).into_bytes()),
        ("text/plain".into(), uri.as_bytes().to_vec()),
    ]
}

/// A bookmark or folder; a page's bookmark is also the page's link, so the
/// desktop takes it. Never a file's: a folder it was dropped on would move
/// the file itself.
pub fn mark(b: &BookmarkInfo) -> Items {
    let mut items: Items = vec![(MARK_KIND.into(), b.id.to_string().into_bytes())];
    if !b.folder && (b.uri.starts_with("http://") || b.uri.starts_with("https://")) {
        items.extend(page(&b.uri, if b.name.is_empty() { &b.uri } else { &b.name }));
    }
    items
}

/// What a drag of these kinds would do where it can land: move a bookmark,
/// or keep a page.
pub fn action(kinds: &[String]) -> u8 {
    let has = |kind: &str| kinds.iter().any(|k| k == kind);
    if has(MARK_KIND) {
        vergence_ui::DROP_MOVE
    } else if has(LINK_KIND) || has(URI_KIND) {
        vergence_ui::DROP_COPY
    } else {
        vergence_ui::DROP_NONE
    }
}

/// What was dropped.
#[derive(Debug, Clone, PartialEq)]
pub enum Dropped {
    Mark(u64),
    Page { name: String, uri: String },
}

pub fn dropped(items: &[(String, Vec<u8>)]) -> Option<Dropped> {
    let text = |kind: &str| items.iter().find(|(k, _)| k == kind).map(|(_, v)| String::from_utf8_lossy(v).into_owned());
    if let Some(id) = text(MARK_KIND) {
        return id.parse().ok().map(Dropped::Mark);
    }
    if let Some(link) = text(LINK_KIND) {
        let (uri, name) = link.split_once('\n').unwrap_or((&link, ""));
        return Some(Dropped::Page { name: name.into(), uri: uri.into() });
    }
    let list = text(URI_KIND)?;
    let uri = list.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    Some(Dropped::Page { name: String::new(), uri: uri.into() })
}

/// What a drag is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// A bookmark or folder among its folder's items, and how far along it
    /// the pointer is (0 to 1).
    Item(u64, f32),
    /// The ground past a folder's items.
    End(u64),
    /// A folder shown for itself (the list at the window's left).
    Folder(u64),
}

/// Where a drop would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landing {
    pub folder: u64,
    /// Its place among the folder's items as they are now.
    pub index: usize,
    /// The drop goes into this folder, wherever it is shown: it is lit.
    /// Else a line shows between two items.
    pub into: bool,
}

impl Landing {
    /// Item `id`, `at` places along `folder` of `count`: whether the line is
    /// before it (false) or, the last, after it (true).
    pub fn line(&self, folder: u64, at: usize, count: usize) -> Option<bool> {
        if self.into || self.folder != folder {
            None
        } else if self.index == at {
            Some(false)
        } else {
            (at + 1 == count && self.index >= count).then_some(true)
        }
    }

    pub fn lights(&self, folder: u64) -> bool {
        self.into && self.folder == folder
    }
}

/// Where a drop at `spot` lands; `moved`: the bookmark dragged, where it is
/// known. None: it would do nothing there.
pub fn landing(list: &Bookmarks, spot: Spot, moved: Option<u64>) -> Option<Landing> {
    let count = |folder: u64| list.in_folder(folder).count();
    let into = |folder: u64| Landing { folder, index: count(folder), into: true };
    let l = match spot {
        Spot::Folder(id) => into(list.get(id).filter(|b| b.folder)?.id),
        Spot::End(id) => Landing { into: false, ..into(id) },
        Spot::Item(id, part) => {
            let b = list.get(id)?;
            // A folder's middle half is the folder; its edges, beside it.
            if b.folder && (0.25..=0.75).contains(&part) {
                into(id)
            } else {
                let at = list.in_folder(b.parent).position(|i| i.id == id)?;
                Landing { folder: b.parent, index: at + usize::from(part >= 0.5), into: false }
            }
        }
    };
    let Some(m) = moved.and_then(|id| list.get(id)) else { return Some(l) };
    // Never into itself, or a folder inside it.
    let mut up = l.folder;
    while up != 0 {
        if up == m.id {
            return None;
        }
        up = list.get(up).map_or(0, |f| f.parent);
    }
    // Where it is already.
    let here = list.in_folder(l.folder).position(|i| i.id == m.id);
    (!here.is_some_and(|at| l.index == at || l.index == at + 1)).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1: the toolbar, with 10, the folder 11 (with 20 and the folder 21) and 12.
    fn list() -> Bookmarks {
        let item = |id, parent, folder: bool| BookmarkInfo {
            id,
            parent,
            folder,
            name: format!("n{id}"),
            uri: if folder { String::new() } else { format!("https://{id}.example/") },
            added: 0,
        };
        Bookmarks {
            revision: 1,
            last_folder: 1,
            items: vec![
                item(1, 0, true),
                item(10, 1, false),
                item(11, 1, true),
                item(20, 11, false),
                item(21, 11, true),
                item(12, 1, false),
                item(2, 0, true),
            ],
        }
    }

    fn at(spot: Spot, moved: Option<u64>) -> Option<(u64, usize, bool)> {
        landing(&list(), spot, moved).map(|l| (l.folder, l.index, l.into))
    }

    #[test]
    fn a_drop_lands_beside_an_item_or_in_a_folder() {
        assert_eq!(at(Spot::Item(10, 0.2), None), Some((1, 0, false)));
        assert_eq!(at(Spot::Item(10, 0.6), None), Some((1, 1, false)));
        assert_eq!(at(Spot::Item(11, 0.1), None), Some((1, 1, false)));
        assert_eq!(at(Spot::Item(11, 0.5), None), Some((11, 2, true)));
        assert_eq!(at(Spot::Item(11, 0.9), None), Some((1, 2, false)));
        assert_eq!(at(Spot::End(1), None), Some((1, 3, false)));
        assert_eq!(at(Spot::Folder(2), None), Some((2, 0, true)));
        assert_eq!(at(Spot::Folder(10), None), None, "not a folder");
        assert_eq!(at(Spot::Item(99, 0.5), None), None, "gone meanwhile");
    }

    #[test]
    fn a_drop_that_would_do_nothing_is_refused() {
        // Into itself, or below itself.
        assert_eq!(at(Spot::Item(11, 0.5), Some(11)), None);
        assert_eq!(at(Spot::Item(20, 0.1), Some(11)), None);
        assert_eq!(at(Spot::Folder(21), Some(11)), None);
        // Where it is.
        assert_eq!(at(Spot::Item(10, 0.9), Some(10)), None);
        assert_eq!(at(Spot::Item(11, 0.1), Some(10)), None);
        assert_eq!(at(Spot::End(1), Some(12)), None);
        // And past its neighbor, it moves.
        assert_eq!(at(Spot::Item(11, 0.9), Some(10)), Some((1, 2, false)));
        assert_eq!(at(Spot::Folder(1), Some(20)), Some((1, 3, true)));
    }

    #[test]
    fn the_line_is_before_an_item_or_after_the_last() {
        let l = |index, into| Landing { folder: 1, index, into };
        assert_eq!(l(1, false).line(1, 1, 3), Some(false));
        assert_eq!(l(1, false).line(1, 0, 3), None);
        assert_eq!(l(3, false).line(1, 2, 3), Some(true));
        assert_eq!(l(1, false).line(2, 1, 3), None, "another folder's");
        assert_eq!(l(1, true).line(1, 1, 3), None);
        assert!(l(1, true).lights(1) && !l(1, true).lights(2) && !l(1, false).lights(1));
    }

    #[test]
    fn what_is_dragged_is_read_back() {
        let b = list();
        assert_eq!(dropped(&mark(b.get(10).unwrap())), Some(Dropped::Mark(10)));
        assert_eq!(mark(b.get(11).unwrap()).len(), 1, "a folder is no link");
        let file = BookmarkInfo { uri: "file:///home/u/a.html".into(), ..b.get(10).unwrap().clone() };
        assert_eq!(mark(&file).len(), 1, "nor a file: a folder would move it");
        let p = Dropped::Page { name: "A b".into(), uri: "https://a.example/".into() };
        assert_eq!(dropped(&page("https://a.example/", "A\nb")), Some(p));
        let list = |t: &str| dropped(&[(URI_KIND.to_string(), t.as_bytes().to_vec())]);
        let bare = Dropped::Page { name: String::new(), uri: "https://a.example/".into() };
        assert_eq!(list("# note\r\nhttps://a.example/\r\nhttps://b.example/\r\n"), Some(bare));
        assert_eq!(list("\r\n"), None);
        assert_eq!(dropped(&[(MARK_KIND.to_string(), b"x".to_vec())]), None);
        let kinds = |k: &[&str]| action(&k.iter().map(|k| k.to_string()).collect::<Vec<_>>());
        assert_eq!(kinds(&[MARK_KIND, URI_KIND]), vergence_ui::DROP_MOVE);
        assert_eq!(kinds(&[URI_KIND]), vergence_ui::DROP_COPY);
        assert_eq!(kinds(&["text/plain"]), vergence_ui::DROP_NONE);
    }
}
