//! The desktop's icons (files milestone 1, step 9; §6): the desktop works as a
//! scratch folder for launchers and stray files,
//! as on Windows. `vergence-files --desktop`: a window of the Desktop kind
//! (bus v17), which the server sizes to the main screen's work area and keeps
//! under every window; its ground is clear, so the wallpaper shows.
//!
//! - **The icons**: ~/Desktop's files (the XDG desktop folder), each a mark
//!   (a picture's own, small; a launcher's application icon) over its name,
//!   which carries a shadow to read on any wallpaper.
//! - **Where they stand**: a grid from the top left down, then across, as
//!   Windows has it; dragged elsewhere, an icon keeps its cell, kept per size
//!   of the desktop (a set of screens, as window memory is kept) in
//!   ~/.local/state/vergence/desktop-places; a new file takes the next free cell.
//! - **What they do**: a click chooses (Ctrl+click adds), a double click
//!   opens (a folder in FileView, a file with its app, a launcher starts
//!   its program); dragged, they go to FileView, the dock, an app;
//!   dropped here, files are moved in; Delete moves to the Trash; F2, or a
//!   click on the name of the one icon chosen, renames in place, as in FileView.
//! - **Names**: two lines, the second cut in its middle with "…"; the one icon chosen shows
//!   its whole name, and so does a tip while the pointer rests on a cut one.
//! - **Questions** (Empty Trash, a launcher not yet allowed) and what went
//!   wrong come in windows of their own in front: this window is under every
//!   other, where a question could wait unseen.
//! - **Launchers**: a desktop entry that is executable (the dock's "Add to
//!   desktop" makes them so) starts at once; any other (a download, a copy)
//!   asks first, once ("Allow this launcher to start a program?"), as GNOME
//!   does: a file from the web must not start a program by a double click.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use vergence_protocol::web::LINK_KIND;
use vergence_scene::{Color, Image, Point, Rect};
use vergence_ui::{MenuLine, Modifiers};
use vergence_widgets::ask::{self, Said};
use vergence_widgets::files::{self, Entry, Kind};
use vergence_widgets::{
    Element, Input, Length, Program, Theme, Tips, Touch, Waker, Window, column, drawing, field, panel, row, space,
    stack,
};

use crate::ops;

const APP_ID: &str = "vergence-desktop";
/// A cell of the grid, and the margin around it all, in points.
const CELL_W: f32 = 96.0;
const CELL_H: f32 = 100.0;
const MARGIN: f32 = 12.0;
/// The icon's square in its cell, and the names under it: the first line's
/// baseline below the icon, a line's height, and how many an icon not chosen has.
const ICON: f32 = 56.0;
const ICON_TOP: f32 = 4.0;
const NAME_TEXT: f32 = 12.0;
const NAME_BASE: f32 = 14.0;
const NAME_STEP: f32 = 15.0;
const NAME_LINES: usize = 2;
/// The field a name is changed in, wider than the icon's cell.
const FIELD_W: f32 = 180.0;
/// The Desktop folder looked at where nothing tells of its changes
/// (vergence_ui::watch): a network share, a system with no watcher.
const WATCH_TIMER: u64 = 1;
const WATCH_EVERY: std::time::Duration = vergence_ui::watch::LOOK_EVERY;
/// A click on the chosen icon's name, once no second click can follow.
const RENAME_TIMER: u64 = 2;

/// The user's Desktop folder: the XDG user-dirs file's, else ~/Desktop.
pub fn desktop_dir() -> PathBuf {
    files::user_dirs()
        .into_iter()
        .find(|(n, _)| n == "Desktop")
        .map(|(_, p)| p)
        .unwrap_or_else(|| files::home().unwrap_or_else(|| PathBuf::from("/")).join("Desktop"))
}

fn places_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| files::home().map(|h| h.join(".local/state")))?;
    Some(base.join("vergence/desktop-places"))
}

/// Every setup's icon cells: lines "`setup<TAB>col<TAB>row<TAB>name`".
fn read_places() -> Vec<(String, i32, i32, String)> {
    let Some(p) = places_path() else { return Vec::new() };
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(4, '\t');
            Some((f.next()?.to_string(), f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.to_string()))
        })
        .take(20_000)
        .collect()
}

fn write_places(all: &[(String, i32, i32, String)]) {
    let Some(p) = places_path() else { return };
    let text: String = all
        .iter()
        .filter(|(_, _, _, n)| !n.contains(['\t', '\n']))
        .map(|(s, c, r, n)| format!("{s}\t{c}\t{r}\t{n}\n"))
        .collect();
    let _ = vergence_config::write_private(&p, text.as_bytes());
}

/// Cells for names: the placed keep theirs (if inside the grid and free),
/// the rest take free cells down each column, then across.
pub fn arrange(names: &[String], placed: &HashMap<String, (i32, i32)>, cols: i32, rows: i32) -> Vec<(i32, i32)> {
    let rows = rows.max(1);
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    let mut out: Vec<Option<(i32, i32)>> = vec![None; names.len()];
    for (i, n) in names.iter().enumerate() {
        if let Some(&(c, r)) = placed.get(n)
            && c >= 0
            && r >= 0
            && c < cols.max(1)
            && r < rows
            && taken.insert((c, r))
        {
            out[i] = Some((c, r));
        }
    }
    let mut next = (0, 0);
    for slot in out.iter_mut().filter(|s| s.is_none()) {
        while taken.contains(&next) {
            next = if next.1 + 1 >= rows { (next.0 + 1, 0) } else { (next.0, next.1 + 1) };
        }
        taken.insert(next);
        *slot = Some(next);
    }
    out.into_iter().map(|s| s.unwrap_or((0, 0))).collect()
}

/// The icons every desktop has before its files: Home, Trash and the mounted
/// volumes (files milestone 1). They open in
/// FileView and take drops (into Home or a disk; the Trash trashes), but
/// are not files of the Desktop folder: they cannot be renamed or trashed,
/// and dragged they only move on the desktop (their drag carries no file
/// links, so nothing can move Home itself). `[desktop] home`, `trash`,
/// `volumes` = false leaves one out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fixed {
    Home,
    Trash,
    Volume,
}

/// A drag of the desktop's own fixed icons: their keys, a line each.
const FIXED_KIND: &str = "application/x-vergence-desktop-icons";

#[derive(Clone, Debug, PartialEq)]
enum Ask {
    /// May this launcher start a program?
    Trust(PathBuf),
    /// Empty the Trash for good?
    EmptyTrash,
    /// Something to be told: what went wrong.
    Told(String),
}

/// A name being changed in its place: whose, and the text so far.
struct Naming {
    from: PathBuf,
    text: String,
}

/// Work on a thread of its own: what went wrong, once it has ended.
type Outcome = Arc<Mutex<Option<Option<String>>>>;

/// The right-click menu's commands (the server draws the menu; bus v18).
mod cmd {
    pub const OPEN: u32 = 1;
    pub const CLOSE_UP: u32 = 2;
    pub const RENAME: u32 = 3;
    pub const DUPLICATE: u32 = 4;
    pub const COPY: u32 = 5;
    pub const TRASH: u32 = 6;
    pub const SHOW: u32 = 7;
    pub const EMPTY_TRASH: u32 = 8;
    pub const EJECT: u32 = 9;
    pub const NEW_FOLDER: u32 = 20;
    pub const PASTE: u32 = 21;
    pub const BY_NAME: u32 = 22;
    pub const BY_KIND: u32 = 23;
    pub const BY_DATE: u32 = 24;
    pub const OPEN_FOLDER: u32 = 25;
    pub const TERMINAL: u32 = 26;
    pub const PROPERTIES: u32 = 27;
}

/// The order icons not placed by hand take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Name,
    Kind,
    Date,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Touch(Touch),
    NameTyped(String),
    NameDone,
}

pub struct Desktop {
    dir: PathBuf,
    entries: Vec<Entry>,
    /// The fixed icons among the entries (by their key, which is their entry's
    /// name: "::home", "::trash", "::volume:/mnt/x"), what, and what they are called.
    fixed: HashMap<String, (Fixed, String)>,
    stamp: Option<SystemTime>,
    /// This setup's placed cells, by name.
    placed: HashMap<String, (i32, i32)>,
    size: (f32, f32),
    chosen: Vec<PathBuf>,
    press: Option<(f32, f32, Option<usize>)>,
    dragged: bool,
    last_click: Option<(Instant, usize)>,
    mods: Modifiers,
    waker: Option<Waker>,
    /// The Desktop folder watched (None: looked at every WATCH_EVERY).
    watch: Option<vergence_ui::watch::Watch>,
    /// Space's preview (preview milestone 1), while it is open.
    peek: Option<crate::preview::LinkRef>,
    /// Marks decoded by workers: a picture's own, a launcher's icon.
    marks: Arc<Mutex<HashMap<PathBuf, Option<Arc<Image>>>>>,
    asked: RefCell<HashSet<PathBuf>>,
    /// Asked or told next (`ask_in_front` opens its window).
    ask: Option<Ask>,
    notice: Option<String>,
    /// The windows open for them, and what the answers agreed to.
    asking: Vec<(Ask, ask::Front)>,
    agreed: Rc<RefCell<Vec<Ask>>>,
    /// The Trash being emptied.
    emptying: Option<Outcome>,
    naming: Option<Naming>,
    /// The press was on the name of the one icon chosen; let go there, it is
    /// renamed once the double click's time has passed.
    name_press: Option<PathBuf>,
    rename_after: Option<(PathBuf, Instant)>,
    /// Where each entry's name was drawn, and the tips of those cut.
    names: Rc<RefCell<Vec<Rect>>>,
    tips: Tips,
    desktop_text: String,
    /// The screen's pixels to a point, for the preview's pictures.
    scale: f32,
    order: Order,
    /// The cell of the last right click (a new folder or a paste goes there).
    menu_cell: Option<(i32, i32)>,
    /// Drives ejected but not yet pulled out: their icons are hidden (the
    /// system still offers a drive that is plugged in, and an icon left
    /// standing reads as an eject that failed).
    ejected: HashSet<PathBuf>,
}

impl Desktop {
    pub fn new() -> Desktop {
        let desktop_text = vergence_config::effective_text_with(vergence_widgets::prefs::desktop_path().as_deref());
        let mut d = Desktop {
            dir: desktop_dir(),
            entries: Vec::new(),
            fixed: HashMap::new(),
            stamp: None,
            placed: HashMap::new(),
            size: (0.0, 0.0),
            chosen: Vec::new(),
            press: None,
            dragged: false,
            last_click: None,
            mods: Modifiers::default(),
            waker: None,
            watch: None,
            peek: None,
            marks: Arc::default(),
            asked: RefCell::default(),
            ask: None,
            notice: None,
            asking: Vec::new(),
            agreed: Rc::default(),
            emptying: None,
            naming: None,
            name_press: None,
            rename_after: None,
            names: Rc::default(),
            tips: Tips::default(),
            desktop_text,
            scale: 1.0,
            order: Order::Name,
            menu_cell: None,
            ejected: HashSet::new(),
        };
        let _ = std::fs::create_dir_all(&d.dir);
        d.read();
        d
    }

    /// This set of screens, as its desktop's size says.
    fn setup(&self) -> String {
        format!("{:.0}x{:.0}", self.size.0, self.size.1)
    }

    fn read(&mut self) {
        self.stamp = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        let mut e: Vec<Entry> = files::read_folder(&self.dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.name.starts_with('.'))
            .collect();
        match self.order {
            Order::Name => e.sort_by(|a, b| files::natural(&a.name, &b.name)),
            Order::Kind => e.sort_by(|a, b| {
                b.dir
                    .cmp(&a.dir)
                    .then_with(|| a.mime.map(|m| m.to_string()).cmp(&b.mime.map(|m| m.to_string())))
                    .then_with(|| files::natural(&a.name, &b.name))
            }),
            Order::Date => e.sort_by(|a, b| b.changed.cmp(&a.changed)),
        }
        // The fixed icons first: Home, the disks mounted, the Trash.
        let wants = |k: &str| vergence_ui::table_value(&self.desktop_text, "[desktop]", k).as_deref() != Some("false");
        let mut fixed: Vec<(String, Fixed, String, PathBuf)> = Vec::new();
        if wants("home")
            && let Some(h) = files::home()
        {
            fixed.push(("::home".into(), Fixed::Home, "Home".into(), h));
        }
        if wants("volumes") {
            for m in files::mounted_disks().into_iter().filter(|m| !self.ejected.contains(m)) {
                let name = m.file_name().map_or_else(|| m.display().to_string(), |n| n.to_string_lossy().into_owned());
                fixed.push((format!("::volume:{}", m.display()), Fixed::Volume, name, m));
            }
        }
        if wants("trash")
            && let Some(t) = ops::trash_dir()
        {
            fixed.push(("::trash".into(), Fixed::Trash, "Trash".into(), t.join("files")));
        }
        self.fixed = fixed.iter().map(|(k, f, n, _)| (k.clone(), (*f, n.clone()))).collect();
        let mut all: Vec<Entry> = fixed
            .into_iter()
            .map(|(k, _, _, p)| Entry {
                name: k,
                path: p,
                dir: true,
                mime: Some(vergence_types::FOLDER),
                size: 0,
                changed: None,
            })
            .collect();
        all.extend(e);
        self.entries = all;
        let here: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        self.chosen.retain(|p| here.contains(p));
        if self.naming.as_ref().is_some_and(|n| !here.contains(&n.from)) {
            self.naming = None;
        }
    }

    fn load_places(&mut self) {
        let setup = self.setup();
        self.placed = read_places().into_iter().filter(|(s, ..)| *s == setup).map(|(_, c, r, n)| (n, (c, r))).collect();
    }

    fn save_places(&self) {
        let setup = self.setup();
        let mut all: Vec<(String, i32, i32, String)> =
            read_places().into_iter().filter(|(s, ..)| *s != setup).collect();
        all.extend(self.placed.iter().map(|(n, (c, r))| (setup.clone(), *c, *r, n.clone())));
        write_places(&all);
    }

    fn grid(&self) -> (i32, i32) {
        let cols = ((self.size.0 - 2.0 * MARGIN) / CELL_W).floor().max(1.0) as i32;
        let rows = ((self.size.1 - 2.0 * MARGIN) / CELL_H).floor().max(1.0) as i32;
        (cols, rows)
    }

    /// Each entry's cell rectangle, in the entries' order.
    fn cells(&self) -> Vec<Rect> {
        let (cols, rows) = self.grid();
        let names: Vec<String> = self.entries.iter().map(|e| e.name.clone()).collect();
        arrange(&names, &self.placed, cols, rows)
            .into_iter()
            .map(|(c, r)| Rect::new(MARGIN + c as f32 * CELL_W, MARGIN + r as f32 * CELL_H, CELL_W, CELL_H))
            .collect()
    }

    fn cell_at(&self, x: f32, y: f32) -> (i32, i32) {
        let (cols, rows) = self.grid();
        (
            ((x - MARGIN) / CELL_W).floor().clamp(0.0, (cols - 1) as f32) as i32,
            ((y - MARGIN) / CELL_H).floor().clamp(0.0, (rows - 1) as f32) as i32,
        )
    }

    fn icon_at(&self, x: f32, y: f32) -> Option<usize> {
        self.cells().iter().position(|c| x >= c.x + 4.0 && x < c.x + c.w - 4.0 && y >= c.y && y < c.y + c.h - 4.0)
    }

    /// The one icon chosen, alone.
    fn only(&self) -> Option<usize> {
        let [one] = self.chosen.as_slice() else { return None };
        self.entries.iter().position(|e| &e.path == one)
    }

    /// Whether entry `i`'s name, as last drawn, is at `x`, `y`.
    fn name_at(&self, i: usize, x: f32, y: f32) -> bool {
        self.names.borrow().get(i).is_some_and(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
    }

    /// The icon pressed: the chosen one's whole name lies over what is under it.
    fn pressed_at(&self, x: f32, y: f32) -> Option<usize> {
        self.only().filter(|&i| self.name_at(i, x, y)).or_else(|| self.icon_at(x, y))
    }

    fn fixed_of(&self, e: &Entry) -> Option<Fixed> {
        self.fixed.get(&e.name).map(|(f, _)| *f)
    }

    /// The chosen files of the Desktop folder (the fixed icons left out).
    fn chosen_files(&self) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| self.chosen.contains(&e.path) && self.fixed_of(e).is_none())
            .map(|e| e.path.clone())
            .collect()
    }

    /// Whether an entry is a launcher (a desktop entry file).
    fn launcher(e: &Entry) -> bool {
        e.name.ends_with(".desktop") && !e.dir
    }

    /// A shortcut to a page (`Type=Link`, as Navigate's site icon dragged
    /// here makes): its name, its address, its icon. Only addresses on the web
    /// or files: it opens them in Navigate without asking, since it runs no
    /// program. Anything else is no link here (asked about as a launcher).
    fn link_of(e: &Entry) -> Option<(String, String, String)> {
        if !Desktop::launcher(e) {
            return None;
        }
        let bytes = vergence_types::read_regular(&e.path, 64 * 1024).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        link_entry(&text)
    }

    /// A shortcut to `url` made on the desktop, named for `title` (a new file,
    /// never over one: "Title 2" if the name is taken); its file's name.
    fn make_link(&mut self, title: &str, url: &str) -> Option<String> {
        use std::io::Write;
        let base: String = title
            .chars()
            .map(|c| if c == '/' || c.is_control() { ' ' } else { c })
            .collect::<String>()
            .trim()
            .trim_start_matches('.')
            .chars()
            .take(80)
            .collect();
        let base = if base.is_empty() { "Page".to_string() } else { base };
        for n in 1..100 {
            let name = if n == 1 { format!("{base}.desktop") } else { format!("{base} {n}.desktop") };
            match std::fs::OpenOptions::new().write(true).create_new(true).open(self.dir.join(&name)) {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(link_file_text(title, url).as_bytes()) {
                        self.notice = Some(format!("The shortcut could not be made: {e}"));
                        return None;
                    }
                    return Some(name);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    self.notice = Some(format!("The shortcut could not be made: {e}"));
                    return None;
                }
            }
        }
        None
    }

    /// A launcher's entry, read.
    fn entry_of(e: &Entry) -> Option<vergence_shell::desktop::Entry> {
        // A plain file of launcher size only: one named *.desktop may be a
        // pipe or a device (from a stick), which a whole read would hang on.
        let bytes = vergence_types::read_regular(&e.path, 64 * 1024).ok()?;
        if bytes.len() > 64 * 1024 {
            return None;
        }
        let text = String::from_utf8(bytes).ok()?;
        vergence_shell::desktop::parse(e.name.trim_end_matches(".desktop"), &text)
    }

    /// Which of Vergence's own icons an entry shows (tools/make-icons.py):
    /// the fixed ones', a folder's, a file's kind's; and the key it is kept
    /// under (one decode for every entry of the same kind).
    fn own_icon(&self, e: &Entry) -> Option<(&'static str, &'static str)> {
        if let Some(f) = self.fixed_of(e) {
            return Some(match f {
                Fixed::Home => ("places", "home"),
                Fixed::Volume => ("places", "usb"),
                // Full while anything is in it (a few on the floor).
                Fixed::Trash => (
                    "places",
                    if std::fs::read_dir(&e.path).is_ok_and(|mut d| d.next().is_some()) {
                        "trash-full"
                    } else {
                        "trash"
                    },
                ),
            });
        }
        if Desktop::launcher(e) {
            return None;
        }
        if e.mime == Some("application/pdf") {
            return Some(("kinds", "pdf"));
        }
        Some(match e.kind() {
            Kind::Folder => ("places", "folder"),
            Kind::Program => ("kinds", "program"),
            Kind::Text => ("kinds", "text"),
            Kind::Picture => ("kinds", "picture"),
            Kind::Sound => ("kinds", "sound"),
            Kind::Video => ("kinds", "video"),
            Kind::Archive => ("kinds", "archive"),
            Kind::Document => ("kinds", "document"),
            Kind::Other => ("kinds", "other"),
        })
    }

    /// The key an entry's mark is kept under: its own path (a picture's
    /// thumbnail, a launcher's icon), else its own icon's ("::icon:places/home").
    fn mark_key(&self, e: &Entry) -> PathBuf {
        let thumb =
            Desktop::launcher(e) || (!e.dir && vergence_thumbs::has_thumbnail(e.mime) && self.fixed_of(e).is_none());
        match self.own_icon(e) {
            // By the theme too, so a theme chosen in Settings is drawn anew.
            Some((g, n)) if !thumb => PathBuf::from(format!("::icon:{}/{g}/{n}", files::icon_theme())),
            _ => e.path.clone(),
        }
    }

    /// The marks to decode: pictures (small), launchers' icons, and our own
    /// icons for the fixed ones, folders and files of each kind.
    fn want_marks(&self) {
        for e in &self.entries {
            let key = self.mark_key(e);
            if self.asked.borrow().contains(&key) {
                continue;
            }
            // Our icons and launchers' from the icon theme chosen in Settings
            // (Vergence's unless another is), ours where it has none.
            let theme = files::icon_theme();
            let own = self
                .own_icon(e)
                .filter(|_| key != e.path)
                .and_then(|(g, n)| vergence_shell::icons::themed(&theme, g, n, 128));
            let source = if let Some(own) = own {
                Some(own)
            } else if let Some((_, _, icon)) = Desktop::link_of(e) {
                vergence_shell::icons::find(&theme, &icon, 128)
            } else if Desktop::launcher(e) {
                Desktop::entry_of(e).filter(|x| !x.icon.is_empty()).and_then(|x| {
                    if x.icon.starts_with('/') {
                        Some(PathBuf::from(x.icon))
                    } else {
                        vergence_shell::icons::find(&theme, &x.icon, 128)
                    }
                })
            } else if !e.dir && vergence_thumbs::has_thumbnail(e.mime) {
                Some(e.path.clone())
            } else {
                None
            };
            let Some(source) = source else { continue };
            self.asked.borrow_mut().insert(key.clone());
            let picture = key == e.path && !Desktop::launcher(e);
            let (out, waker) = (self.marks.clone(), self.waker.clone());
            std::thread::spawn(move || {
                // A picture's thumbnail comes from the shared cache (made once);
                // a launcher's icon is decoded small.
                let img = if picture {
                    vergence_thumbs::get(&source).map(Arc::new)
                } else {
                    vergence_decode::decode_file(&source, Some((128, 128))).ok().and_then(|p| {
                        let f = p.frames.into_iter().next()?;
                        Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
                    })
                };
                out.lock().unwrap_or_else(|e| e.into_inner()).insert(key, img);
                if let Some(w) = waker {
                    w.wake();
                }
            });
        }
    }

    /// Opens an icon: a folder in FileView, a launcher's program (asking
    /// first if it is not trusted), a file with its app.
    fn open(&mut self, i: usize) {
        let Some(e) = self.entries.get(i).cloned() else { return };
        // The Trash: its own window (backup milestone 1), made if not there yet.
        if self.fixed_of(&e) == Some(Fixed::Trash) {
            let _ = crate::start(std::process::Command::new("vergence-files").arg("--trash"));
            return;
        }
        // A folder, Home, a disk: in FileView.
        if e.dir {
            let _ = crate::start(std::process::Command::new("vergence-files").arg(&e.path));
            return;
        }
        // A shortcut to a page: opened in Navigate (it runs no program).
        if let Some((_, url, _)) = Desktop::link_of(&e) {
            let _ = crate::start(std::process::Command::new("vergence-browser").arg(url));
            return;
        }
        if Desktop::launcher(&e) {
            use std::os::unix::fs::PermissionsExt;
            // Trusted: made runnable here, and not marked as from the web
            // (a download, or something taken out of one, always asks).
            let trusted = std::fs::metadata(&e.path).is_ok_and(|m| m.permissions().mode() & 0o100 != 0)
                && vergence_types::origin::read(&e.path).is_none();
            if !trusted {
                self.ask = Some(Ask::Trust(e.path.clone()));
                return;
            }
            return self.start_launcher(&e);
        }
        if let Err(why) = crate::open_files(&[e.path.clone()]) {
            self.notice = Some(why);
        }
    }

    /// These names to a cell or the next free ones down from it (none: they
    /// take free cells as new icons do), then the folder read again.
    fn place_at(&mut self, names: Vec<String>, at: Option<(i32, i32)>) {
        if let Some(mut cell) = at {
            let (cols, rows) = self.grid();
            let next = |c: (i32, i32)| if c.1 + 1 >= rows { ((c.0 + 1) % cols.max(1), 0) } else { (c.0, c.1 + 1) };
            for n in names {
                self.placed.remove(&n);
                let taken: HashSet<(i32, i32)> = self.placed.values().copied().collect();
                let mut guard = 0;
                while taken.contains(&cell) && guard < cols * rows {
                    cell = next(cell);
                    guard += 1;
                }
                self.placed.insert(n, cell);
                cell = next(cell);
            }
            self.save_places();
        }
        self.read();
        self.want_marks();
    }

    fn start_launcher(&mut self, e: &Entry) {
        let Some(entry) = Desktop::entry_of(e) else {
            self.notice = Some(format!("“{}” is not a launcher this can start.", e.name));
            return;
        };
        for argv in vergence_shell::open::commands(&entry, &[]) {
            if let Some((p, rest)) = argv.split_first() {
                let _ = crate::start(std::process::Command::new(p).args(rest).stdin(std::process::Stdio::null()));
            }
        }
    }

    fn view_icons(&self, t: &Theme) -> Element<Msg> {
        let cells = self.cells();
        let marks = self.marks.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let items: Vec<(Rect, String, Kind, Option<Arc<Image>>, bool, Option<Fixed>, bool)> = self
            .entries
            .iter()
            .zip(cells)
            .map(|(e, c)| {
                let name = match self.fixed.get(&e.name) {
                    Some((_, n)) => n.clone(),
                    None if Desktop::launcher(e) => Desktop::link_of(e)
                        .map(|(n, _, _)| n)
                        .or_else(|| Desktop::entry_of(e).map(|x| x.name))
                        .unwrap_or_else(|| e.name.clone()),
                    None => e.name.clone(),
                };
                let naming = self.naming.as_ref().is_some_and(|n| n.from == e.path);
                (
                    c,
                    name,
                    e.kind(),
                    marks.get(&self.mark_key(e)).cloned().flatten(),
                    self.chosen.contains(&e.path),
                    self.fixed_of(e),
                    naming,
                )
            })
            .collect();
        // The one icon chosen, with its whole name: drawn last, over its neighbors.
        let whole = self.only();
        let mut order: Vec<usize> = (0..items.len()).filter(|i| Some(*i) != whole).collect();
        order.extend(whole);
        let (names, tips) = (self.names.clone(), self.tips.clone());
        let accent = t.accent;
        drawing(move |scene, fonts, r: Rect, t: &Theme| {
            let face = fonts.face("sans-serif", 400, false);
            let mut names = names.borrow_mut();
            names.clear();
            names.resize(items.len(), Rect::new(0.0, 0.0, 0.0, 0.0));
            let mut tips = tips.borrow_mut();
            tips.clear();
            // Every name's lines; the whole name's as many as it takes, down to
            // the window's end.
            let fitted: Vec<(Vec<String>, bool)> = (items.iter().enumerate())
                .map(|(i, (c, name, .., naming))| {
                    let base = r.y + c.y + ICON_TOP + ICON + NAME_BASE;
                    let most = if whole == Some(i) {
                        (((r.y + r.h - base - 6.0) / NAME_STEP) as usize + 1).clamp(NAME_LINES, 10)
                    } else {
                        NAME_LINES
                    };
                    match face {
                        Some(f) if !naming => vergence_widgets::words::fit_lines(name, c.w - 8.0, most, &mut |s| {
                            fonts.layout(f, NAME_TEXT, s).1
                        }),
                        _ => (Vec::new(), false),
                    }
                })
                .collect();
            // A chosen icon's ground, and how far it reaches past its cell.
            // Wider than the name, which can fill its line.
            let ground_of = |i: usize| {
                let c = items[i].0;
                let more = fitted[i].0.len().saturating_sub(NAME_LINES) as f32 * NAME_STEP;
                (Rect::new(r.x + c.x, r.y + c.y + 1.0, c.w, c.h - 4.0 + more), more)
            };
            let over = whole.map(ground_of).filter(|(_, more)| *more > 0.0).map(|(ground, _)| ground);
            for &i in &order {
                let (c, name, kind, img, chosen, fixed, naming) = &items[i];
                let c = Rect::new(r.x + c.x, r.y + c.y, c.w, c.h);
                let icon = Rect::new(c.x + (c.w - ICON) / 2.0, c.y + ICON_TOP, ICON, ICON);
                let base = icon.y + ICON + NAME_BASE;
                let (lines, short) = &fitted[i];
                if *chosen {
                    let (ground, more) = ground_of(i);
                    if more > 0.0 {
                        // Over the icon below: dark enough to read on it.
                        scene.fill_rounded(ground, 8.0, Color::rgba(24, 27, 34, 225));
                    }
                    scene.fill_rounded(ground, 8.0, Color { a: 110, ..accent });
                }
                match img {
                    // Our own icon, else the mark drawn here (no icon file found).
                    None if fixed.is_some() => draw_fixed(scene, icon, fixed.unwrap_or(Fixed::Home), t),
                    Some(img) => {
                        let s = (ICON / img.width as f32).min(ICON / img.height as f32);
                        let (w, h) = (img.width as f32 * s, img.height as f32 * s);
                        let id = scene.image(img.clone());
                        scene.draw_image(
                            id,
                            Rect::new(icon.x + (ICON - w) / 2.0, icon.y + (ICON - h) / 2.0, w, h),
                            1.0,
                        );
                    }
                    None => files::draw_kind(scene, icon, 3.2, *kind, t),
                }
                // The name, white with a shadow: it reads on any picture.
                let Some(f) = face else { continue };
                let place = Rect::new(c.x + 4.0, icon.y + ICON + 2.0, c.w - 8.0, lines.len() as f32 * NAME_STEP + 2.0);
                names[i] = place;
                // Under the whole name, even in part: not drawn, or a sliver of
                // it would show below that one's ground.
                if whole != Some(i)
                    && over.is_some_and(|o| {
                        o.x < place.x + place.w && place.x < o.x + o.w && o.y < place.y + place.h && place.y < o.y + o.h
                    })
                {
                    continue;
                }
                if *short {
                    tips.push((place, name.clone()));
                }
                for (k, text) in lines.iter().enumerate() {
                    let w = fonts.layout(f, NAME_TEXT, text).1;
                    let at = Point::new(c.x + (c.w - w) / 2.0, base + k as f32 * NAME_STEP);
                    let shadow = Point::new(at.x + 1.0, at.y + 1.0);
                    vergence_render::text(scene, fonts, f, NAME_TEXT, Color::rgba(0, 0, 0, 200), shadow, text);
                    vergence_render::text(scene, fonts, f, NAME_TEXT, Color::rgb(255, 255, 255), at, text);
                }
            }
        })
        // A pointer passing with no button held means nothing here, and any
        // message redraws the whole desktop (a full-screen scene): not sent.
        .on_touch(|t| (!matches!(t, Touch::Move { pressed: false, .. })).then_some(Msg::Touch(t)))
        .tips(self.tips.clone())
        .width(Length::FILL)
        .height(Length::FILL)
    }

    /// The name being changed: a field where the name stands.
    fn name_field(&self, t: &Theme) -> Option<Element<Msg>> {
        let n = self.naming.as_ref()?;
        let c = self.entries.iter().position(|e| e.path == n.from).and_then(|i| self.cells().get(i).copied())?;
        let x = (c.x + (c.w - FIELD_W) / 2.0).min(self.size.0 - FIELD_W - 4.0).max(4.0);
        let typed = field(n.text.clone(), Msg::NameTyped)
            .on_submit(Msg::NameDone)
            .autofocus()
            // One for each file, so the next name's field takes the keyboard too.
            .key(files_key(&n.from))
            .width(Length::Fixed(FIELD_W))
            .name("New name");
        let at = row(vec![space().width(Length::Fixed(x)), panel(typed).color(t.card).radius(6.0)]);
        Some(column(vec![space().height(Length::Fixed(c.y + ICON_TOP + ICON + 2.0)), at]))
    }

    /// The name of `p` becomes a field in its place.
    fn start_rename(&mut self, p: PathBuf) {
        self.rename_after = None;
        let text = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.chosen = vec![p.clone()];
        self.naming = Some(Naming { from: p, text });
    }

    /// The name typed is kept: Enter, or a press anywhere else. One that
    /// cannot be used says why; after Enter (`stay`) the field stays to mend it.
    fn name_done(&mut self, stay: bool) {
        let Some(n) = self.naming.take() else { return };
        let name = n.text.trim().to_string();
        let to = n.from.with_file_name(&name);
        if name.is_empty() || name == "." || name == ".." || to == n.from {
            return;
        }
        let why = if name.contains('/') {
            "A name cannot have / in it.".to_string()
        } else if to.symlink_metadata().is_ok() {
            format!("Something named “{name}” is already here.")
        } else if let Err(e) = std::fs::rename(&n.from, &to) {
            format!("It could not be renamed: {}", files::plain(&e))
        } else {
            // It stays in its cell, not sorted off to another by its new name.
            let old = n.from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let at = self.entries.iter().position(|e| e.path == n.from).and_then(|i| self.cells().get(i).copied());
            if let Some(c) = at {
                self.placed.remove(&old);
                self.placed.insert(name, self.cell_at(c.x + c.w / 2.0, c.y + c.h / 2.0));
                self.save_places();
            }
            self.chosen.iter_mut().filter(|p| **p == n.from).for_each(|p| *p = to.clone());
            self.read();
            return;
        };
        self.notice = Some(why);
        if stay {
            self.naming = Some(n);
        }
    }

    /// A new folder where the menu was opened, its name ready to be typed.
    fn new_folder(&mut self) {
        let name = ops::free_name("New folder", |x| self.dir.join(x).symlink_metadata().is_ok());
        let to = self.dir.join(&name);
        match std::fs::create_dir(&to) {
            Ok(()) => {
                self.place_at(vec![name], self.menu_cell);
                self.start_rename(to);
            }
            Err(e) => self.notice = Some(format!("The folder could not be made: {}", files::plain(&e))),
        }
    }

    /// The window a question or a notice is shown in.
    fn question(&self, what: &Ask) -> ask::Ask {
        match what {
            Ask::Trust(p) => {
                // Its own name is its own word (a launcher can call itself
                // "Invoice.pdf"): the file's real name, the program it
                // starts, and where it came from are said too.
                let entry = self.entries.iter().find(|e| &e.path == p).and_then(Desktop::entry_of);
                let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let shown = entry.as_ref().map_or(file.clone(), |x| x.name.clone());
                let program = entry
                    .as_ref()
                    .and_then(|x| x.exec.first().cloned())
                    .map_or("a program".to_string(), |x| format!("“{x}”"));
                let from = match vergence_types::origin::read(p) {
                    Some(m) if !m.host().is_empty() => format!("It was downloaded from {}.", m.host()),
                    Some(_) => "It was downloaded.".to_string(),
                    None => "It came from elsewhere.".to_string(),
                };
                ask::Ask::new(
                    APP_ID,
                    &format!("Allow “{shown}” to start {program}?"),
                    &format!("The launcher is the file {file}. {from} Allow it only if you trust it."),
                    "Allow and Start",
                    "Cancel",
                )
            }
            Ask::EmptyTrash => crate::asking::empty_trash(APP_ID)
                .unwrap_or_else(|| ask::Ask::notice(APP_ID, "Trash", "The Trash is empty.")),
            Ask::Told(words) => ask::Ask::notice(APP_ID, "Desktop", words),
        }
    }

    /// What is to be asked or told, each in a window in front; one already
    /// open for the same thing comes forward instead.
    fn ask_in_front(&mut self, window: &mut Window) {
        self.asking.retain(|(_, f)| f.open());
        for what in self.ask.take().into_iter().chain(self.notice.take().map(Ask::Told)) {
            if let Some((_, f)) = self.asking.iter().find(|(w, _)| *w == what) {
                f.bring();
                continue;
            }
            let q = self.question(&what).apart();
            self.asking.push((what.clone(), q.front()));
            let (agreed, waker) = (self.agreed.clone(), self.waker.clone());
            window.open_window(vergence_widgets::window(q.answer(move |said| {
                if said == Said::Go {
                    agreed.borrow_mut().push(what.clone());
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            })));
        }
    }

    /// A question's answer was to go ahead.
    fn go_ahead(&mut self, what: Ask) {
        match what {
            Ask::Trust(p) => {
                use std::os::unix::fs::PermissionsExt;
                // Allowed: not from the web any more, and runnable.
                let _ = vergence_types::origin::clear(&p);
                let _ = std::fs::metadata(&p).and_then(|m| {
                    let mut perm = m.permissions();
                    perm.set_mode(perm.mode() | 0o100);
                    std::fs::set_permissions(&p, perm)
                });
                if let Some(e) = self.entries.iter().find(|e| e.path == p).cloned() {
                    self.start_launcher(&e);
                }
            }
            // On a worker: a full Trash takes a while, and the desktop goes on.
            Ask::EmptyTrash if self.emptying.is_none() => {
                let outcome = Outcome::default();
                self.emptying = Some(outcome.clone());
                let waker = self.waker.clone();
                std::thread::spawn(move || {
                    let error = ops::empty_trash(&ops::Progress::default()).err();
                    let error = error.map(|e| format!("The Trash could not be emptied: {}", files::plain(&e)));
                    *outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
            }
            Ask::EmptyTrash | Ask::Told(_) => {}
        }
    }

    /// The right-click menu (bus v20, drawn by the server): for the icons
    /// chosen, or for the desktop itself when none is.
    fn menu_lines(&self) -> Vec<MenuLine> {
        let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
        if chosen.is_empty() {
            return vec![
                MenuLine::item(cmd::NEW_FOLDER, "New Folder", ""),
                MenuLine::item(cmd::PASTE, "Paste", ""),
                MenuLine::Separator,
                MenuLine::Sub {
                    label: "Arrange By".into(),
                    lines: vec![
                        MenuLine::item(cmd::BY_NAME, "Name", "").checked(self.order == Order::Name),
                        MenuLine::item(cmd::BY_KIND, "Kind", "").checked(self.order == Order::Kind),
                        MenuLine::item(cmd::BY_DATE, "Date Changed", "").checked(self.order == Order::Date),
                    ],
                },
                MenuLine::Separator,
                MenuLine::item(cmd::OPEN_FOLDER, "Open Desktop in FileView", ""),
                MenuLine::item(cmd::TERMINAL, "Open in Terminal", ""),
                MenuLine::Separator,
                MenuLine::item(cmd::PROPERTIES, "Properties", ""),
                // The desktop's own lines, the server's: Change wallpaper…,
                // Display settings… (Log Out is the launcher's power button).
                MenuLine::Separator,
                MenuLine::item(vergence_protocol::window::MENU_DESKTOP_LINES, "Desktop", ""),
            ];
        }
        let fixed: Vec<Fixed> = chosen.iter().filter_map(|e| self.fixed_of(e)).collect();
        let files = chosen.len() - fixed.len();
        let mut l = vec![MenuLine::item(cmd::OPEN, "Open", "Enter")];
        if let [one] = chosen.as_slice()
            && !one.dir
            && !Desktop::launcher(one)
        {
            l.push(MenuLine::item(cmd::CLOSE_UP, "Open in Close-Up", ""));
        }
        if files > 0 {
            l.push(MenuLine::item(cmd::SHOW, "Show in FileView", ""));
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::COPY, "Copy", ""));
            l.push(MenuLine::item(cmd::DUPLICATE, "Duplicate", ""));
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::RENAME, "Rename…", "F2").enabled(files == 1 && fixed.is_empty()));
            l.push(MenuLine::item(cmd::TRASH, "Move to the Trash", "Delete"));
        }
        if fixed.contains(&Fixed::Trash) {
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::EMPTY_TRASH, "Empty Trash…", ""));
        }
        if fixed.contains(&Fixed::Volume) {
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::EJECT, "Eject", ""));
        }
        if files > 0 {
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::PROPERTIES, "Properties", ""));
        }
        l
    }
}

/// A widget's key for a file's name field.
fn files_key(p: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}

impl Desktop {
    /// A double click's longest gap: the desktop's own (Settings > Mouse).
    fn double_gap(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.theme().double_click.clamp(100, 2000) as u64)
    }

    fn close_peek(&mut self) {
        if let Some(l) = self.peek.take() {
            l.borrow_mut().close = true;
            if let Some(w) = &self.waker {
                w.wake();
            }
        }
    }

    /// The preview follows the chosen icon (the arrows move it).
    fn sync_peek(&self) {
        let Some(l) = &self.peek else { return };
        let now = self
            .chosen
            .last()
            .and_then(|p| self.entries.iter().find(|e| &e.path == p))
            .filter(|e| self.fixed_of(e).is_none())
            .cloned();
        let mut link = l.borrow_mut();
        if !link.open || now.is_none() || link.entry.as_ref().map(|e| &e.path) == now.as_ref().map(|e| &e.path) {
            return;
        }
        link.entry = now;
        link.serial += 1;
        drop(link);
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

impl Program for Desktop {
    type Message = Msg;

    fn title(&self) -> String {
        "Desktop".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    /// A clear ground: the wallpaper shows between the icons.
    fn theme(&self) -> Theme {
        let mut t = Theme::from_desktop(&self.desktop_text, true, "[desktop]");
        t.opacity = 0.0;
        t
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { kind: vergence_ui::WinKind::Desktop, ..Default::default() }
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        self.sync_peek();
        let icons = self.view_icons(t);
        match self.name_field(t) {
            Some(s) => stack(vec![icons, s]).width(Length::FILL).height(Length::FILL),
            None => icons,
        }
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Touch(Touch::Press { x, y }) => {
                self.name_done(false);
                self.rename_after = None;
                let hit = self.pressed_at(x, y);
                self.press = Some((x, y, hit));
                let plain = !self.mods.ctrl && !self.mods.shift && !self.mods.alt;
                self.name_press = hit
                    .filter(|&i| plain && self.only() == Some(i) && self.name_at(i, x, y))
                    .and_then(|i| self.entries.get(i))
                    .filter(|e| self.fixed_of(e).is_none())
                    .map(|e| e.path.clone());
                self.dragged = false;
                match hit {
                    Some(i) => {
                        let p = self.entries[i].path.clone();
                        if self.mods.ctrl {
                            match self.chosen.iter().position(|c| *c == p) {
                                Some(k) => {
                                    self.chosen.remove(k);
                                }
                                None => self.chosen.push(p),
                            }
                        } else if !self.chosen.contains(&p) {
                            self.chosen = vec![p];
                        }
                        let now = Instant::now();
                        let double =
                            self.last_click.is_some_and(|(t, j)| j == i && now.duration_since(t) < self.double_gap());
                        self.last_click = Some((now, i));
                        if double {
                            self.last_click = None;
                            self.name_press = None;
                            self.open(i);
                        }
                    }
                    None => self.chosen.clear(),
                }
            }
            Msg::Touch(Touch::Move { x, y, pressed: true }) => {
                // An icon pulled away: a drag of what is chosen.
                if let Some((px, py, Some(_))) = self.press
                    && !self.dragged
                    && ((x - px).powi(2) + (y - py).powi(2)) > 36.0
                {
                    self.dragged = true;
                    // The fixed icons only move on the desktop: their drag has no file links.
                    let keys: Vec<String> = self
                        .entries
                        .iter()
                        .filter(|e| self.chosen.contains(&e.path) && self.fixed_of(e).is_some())
                        .map(|e| e.name.clone())
                        .collect();
                    if !keys.is_empty() {
                        let label = if keys.len() == 1 {
                            self.fixed.get(&keys[0]).map(|(_, n)| n.clone()).unwrap_or_default()
                        } else {
                            format!("{} items", keys.len())
                        };
                        window.start_drag(&label, vec![(FIXED_KIND.into(), keys.join("\n").into_bytes())]);
                        window.redraw();
                        return;
                    }
                    let paths = self.chosen.clone();
                    let uris: String = paths.iter().map(|p| format!("file://{}\r\n", ops::escape(p))).collect();
                    let plain = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
                    let label = match paths.as_slice() {
                        [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        many => format!("{} items", many.len()),
                    };
                    if uris.len() + plain.len() <= vergence_protocol::window::MAX_DRAG_BYTES {
                        window.start_drag(
                            &label,
                            vec![
                                ("text/uri-list".into(), uris.into_bytes()),
                                ("text/plain".into(), plain.into_bytes()),
                            ],
                        );
                    }
                }
            }
            // A click on the bare ground (pressed and let go there, not
            // pulled): the windows move aside, or come back, as on the Mac
            // (overview milestone 1).
            Msg::Touch(Touch::Release { x, y }) => {
                let press = self.press.take();
                if let Some(p) = self.name_press.take().filter(|_| !self.dragged) {
                    // Renamed once no second click can make it a double click.
                    self.rename_after = Some((p, Instant::now()));
                    window.wake_after(RENAME_TIMER, self.double_gap() + std::time::Duration::from_millis(60));
                }
                if let Some((px, py, None)) = press
                    && !self.dragged
                    && ((x - px).powi(2) + (y - py).powi(2)) <= 36.0
                    && !self.mods.ctrl
                    && !self.mods.shift
                {
                    window.ground_clicked();
                }
            }
            Msg::Touch(_) => {}
            Msg::NameTyped(s) => {
                if let Some(n) = &mut self.naming {
                    n.text = s;
                }
            }
            Msg::NameDone => self.name_done(true),
        }
        self.want_marks();
        self.ask_in_front(window);
        window.redraw();
    }

    /// A right press: the icon under it chosen (or none), then the
    /// right-click menu for what is chosen ([`Desktop::menu_lines`]). The clipboard's text, asked
    /// for by Paste: its files copied here.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        match input {
            Input::Button { button: vergence_ui::Button::Right, pressed: true, x, y, .. } => {
                self.name_done(false);
                self.ask_in_front(window);
                match self.pressed_at(*x, *y) {
                    Some(i) => {
                        let p = self.entries[i].path.clone();
                        if !self.chosen.contains(&p) {
                            self.chosen = vec![p];
                        }
                    }
                    None => self.chosen.clear(),
                }
                self.menu_cell = Some(self.cell_at(*x, *y));
                window.redraw();
                window.menu(*x, *y, self.menu_lines());
                true
            }
            Input::Paste(text) => {
                let paths: Vec<PathBuf> = text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .filter_map(|l| {
                        vergence_types::path_of_link(l).or_else(|| l.starts_with('/').then(|| PathBuf::from(l)))
                    })
                    .filter(|p| p.symlink_metadata().is_ok())
                    .collect();
                if paths.is_empty() {
                    return false;
                }
                let plan = ops::plan_paste(&paths, &self.dir, false, ops::Clash::KeepBoth);
                let (_, error) = ops::run_paste(&plan, false, &Arc::new(ops::Progress::default()));
                if let Some(e) = error {
                    self.notice = Some(e);
                }
                let names = plan
                    .iter()
                    .filter_map(|(_, to)| to.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                self.place_at(names, self.menu_cell);
                self.ask_in_front(window);
                true
            }
            _ => false,
        }
    }

    /// The commands for what is chosen: an icon's, or the bare desktop's.
    fn commands(&self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        use vergence_ui::AppCommand as C;
        let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
        if chosen.is_empty() {
            return Some((
                false,
                vec![
                    C::own(cmd::NEW_FOLDER, "Desktop", "New folder", ""),
                    C::own(cmd::PASTE, "Desktop", "Paste", ""),
                    C::own(cmd::BY_NAME, "Desktop arrange", "Arrange by name", "").checked(self.order == Order::Name),
                    C::own(cmd::BY_KIND, "Desktop arrange", "Arrange by kind", "").checked(self.order == Order::Kind),
                    C::own(cmd::BY_DATE, "Desktop arrange", "Arrange by date", "").checked(self.order == Order::Date),
                    C::own(cmd::OPEN_FOLDER, "Desktop open", "Open Desktop in FileView", ""),
                    C::own(cmd::TERMINAL, "Desktop open", "Open Terminal here", ""),
                ],
            ));
        }
        let fixed: Vec<Fixed> = chosen.iter().filter_map(|e| self.fixed_of(e)).collect();
        let files = chosen.len() - fixed.len();
        let mut c = vec![C::own(cmd::OPEN, "Open", "Open", "Enter")];
        if let [one] = chosen.as_slice()
            && !one.dir
            && !Desktop::launcher(one)
        {
            c.push(C::own(cmd::CLOSE_UP, "Open", "Open in Close-Up", ""));
        }
        if files > 0 {
            if files == 1 && fixed.is_empty() {
                c.push(C::own(cmd::RENAME, "Edit", "Rename…", "F2"));
            }
            c.push(C::own(cmd::DUPLICATE, "Edit", "Duplicate", ""));
            c.push(C::own(cmd::COPY, "Edit", "Copy", ""));
            c.push(C::own(cmd::TRASH, "Trash", "Move to the Trash", "Delete"));
            c.push(C::own(cmd::SHOW, "Show", "Show in FileView", ""));
        }
        if fixed.contains(&Fixed::Trash) {
            c.push(C::own(cmd::EMPTY_TRASH, "Trash", "Empty Trash…", ""));
        }
        if fixed.contains(&Fixed::Volume) {
            c.push(C::own(cmd::EJECT, "Disk", "Eject", ""));
        }
        Some((false, c))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        let chosen: Vec<Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).cloned().collect();
        let paths = self.chosen_files();
        self.rename_after = None;
        self.name_done(false);
        match id {
            cmd::OPEN => {
                let idx: Vec<usize> = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| self.chosen.contains(&e.path))
                    .map(|(i, _)| i)
                    .collect();
                for i in idx {
                    self.open(i);
                }
            }
            cmd::CLOSE_UP => {
                if let [one] = paths.as_slice() {
                    let _ = crate::start(std::process::Command::new("vergence-closeup").arg(one));
                }
            }
            cmd::RENAME => {
                if let [one] = paths.as_slice() {
                    self.start_rename(one.clone());
                }
            }
            cmd::DUPLICATE => {
                let plan = ops::plan_paste(&paths, &self.dir, false, ops::Clash::KeepBoth);
                let (_, error) = ops::run_paste(&plan, false, &Arc::new(ops::Progress::default()));
                if let Some(e) = error {
                    self.notice = Some(e);
                }
                self.read();
            }
            cmd::COPY => window.copy(&paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")),
            cmd::TRASH => {
                for p in &paths {
                    if let Err(e) = ops::trash(p) {
                        self.notice = Some(format!(
                            "“{}” could not be moved to the Trash: {e}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        break;
                    }
                }
                self.read();
            }
            cmd::SHOW => {
                let _ = crate::start(std::process::Command::new("vergence-files").arg(&self.dir));
            }
            cmd::EMPTY_TRASH => self.ask = Some(Ask::EmptyTrash),
            cmd::EJECT => {
                let disks: Vec<Entry> =
                    chosen.iter().filter(|e| self.fixed_of(e) == Some(Fixed::Volume)).cloned().collect();
                for e in disks {
                    let name = self.fixed.get(&e.name).map(|(_, n)| n.clone()).unwrap_or_default();
                    let image = files::is_image_mount(&e.path);
                    match files::eject(&e.path) {
                        Ok(told) => {
                            // A disk image put away: nothing to pull out, nothing to say;
                            // the server tells of a drive it ejected itself.
                            if !image && !told {
                                crate::notify(&format!("Safe to remove “{name}”"), "The drive can be pulled out now.");
                            }
                            self.ejected.insert(e.path.clone());
                        }
                        Err(why) => self.notice = Some(format!("“{name}” could not be ejected: {why}")),
                    }
                }
                self.read();
            }
            cmd::NEW_FOLDER => self.new_folder(),
            cmd::PASTE => window.paste(),
            cmd::BY_NAME | cmd::BY_KIND | cmd::BY_DATE => {
                self.order = match id {
                    cmd::BY_KIND => Order::Kind,
                    cmd::BY_DATE => Order::Date,
                    _ => Order::Name,
                };
                // Arranged afresh: the cells placed by hand let go.
                self.placed.clear();
                self.save_places();
                self.read();
            }
            cmd::OPEN_FOLDER => {
                let _ = crate::start(std::process::Command::new("vergence-files").arg(&self.dir));
            }
            cmd::TERMINAL => {
                let _ = crate::start(std::process::Command::new("vergence-term").current_dir(&self.dir));
            }
            // Its own window, as FileView's (one per item, at most eight);
            // the Desktop folder's own when nothing is chosen.
            cmd::PROPERTIES => {
                let items = if paths.is_empty() { vec![self.dir.clone()] } else { paths.clone() };
                for p in items.into_iter().take(8) {
                    window.open_window(vergence_widgets::window(crate::props::Properties::new(
                        p,
                        crate::lone_shared(),
                        crate::files_theme(&self.desktop_text),
                    )));
                }
            }
            _ => {}
        }
        self.want_marks();
        self.ask_in_front(window);
        window.redraw();
    }

    fn saw(&mut self, input: &Input) {
        match input {
            // The keyboard went elsewhere: a click waiting is no rename.
            Input::Focus(false) => self.rename_after = None,
            Input::Button { modifiers, .. } | Input::Key { modifiers, .. } => self.mods = *modifiers,
            _ => {}
        }
    }

    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        const RETURN: u32 = 0xff0d;
        const KP_ENTER: u32 = 0xff8d;
        const ESCAPE: u32 = 0xff1b;
        const DELETE: u32 = 0xffff;
        const F2: u32 = 0xffbf;
        const LEFT: u32 = 0xff51;
        const RIGHT: u32 = 0xff53;
        const UP: u32 = 0xff52;
        const DOWN: u32 = 0xff54;
        let Input::Key { sym, pressed: true, modifiers: m, .. } = input else { return None };
        self.rename_after = None;
        // A name being typed: its field has the keys (Escape cancels it).
        if self.naming.is_some() {
            if *sym == ESCAPE {
                self.naming = None;
                window.redraw();
                return Some(true);
            }
            return None;
        }
        let at = self.chosen.last().and_then(|p| self.entries.iter().position(|e| &e.path == p));
        let (_, rows) = self.grid();
        let step = |by: i32, d: &mut Desktop| {
            let n = d.entries.len() as i32;
            if n == 0 {
                return;
            }
            let i = match at {
                Some(i) => (i as i32 + by).clamp(0, n - 1),
                None => 0,
            };
            d.chosen = vec![d.entries[i as usize].path.clone()];
        };
        match *sym {
            // Space: the chosen icon's preview, a window of its own, or closed.
            0x20 if !m.ctrl && !m.alt => {
                if self.peek.as_ref().is_some_and(|l| l.borrow().open) {
                    self.close_peek();
                } else if let Some(e) = at.map(|i| self.entries[i].clone()).filter(|e| self.fixed_of(e).is_none()) {
                    let link = crate::preview::link(e);
                    window.open_window(vergence_widgets::window(crate::preview::Peek::new(
                        link.clone(),
                        crate::files_theme(&self.desktop_text),
                        self.scale,
                    )));
                    self.peek = Some(link);
                }
            }
            RETURN | KP_ENTER => {
                self.close_peek();
                if let Some(i) = at {
                    self.open(i);
                }
            }
            ESCAPE if self.peek.is_some() => self.close_peek(),
            ESCAPE => self.chosen.clear(),
            DELETE if !self.chosen_files().is_empty() => {
                for p in self.chosen_files() {
                    if let Err(e) = ops::trash(&p) {
                        self.notice = Some(format!(
                            "“{}” could not be moved to the Trash: {e}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        break;
                    }
                }
                self.read();
            }
            F2 => {
                if let [one] = self.chosen_files().as_slice() {
                    self.start_rename(one.clone());
                }
            }
            s if m.ctrl && (s == 0x61 || s == 0x41) => {
                self.chosen = self.entries.iter().map(|e| e.path.clone()).collect()
            }
            // The arrows move through the icons in their order (down a column, then across).
            UP => step(-1, self),
            DOWN => step(1, self),
            LEFT => step(-rows, self),
            RIGHT => step(rows, self),
            _ => return None,
        }
        self.ask_in_front(window);
        window.redraw();
        Some(true)
    }

    fn scale(&mut self, scale: f32) -> bool {
        self.scale = scale;
        false
    }

    fn resized(&mut self, width: f32, height: f32) {
        let was = self.setup();
        self.size = (width, height);
        if self.setup() != was {
            self.load_places();
        }
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        // Told when the folder changes or a drive comes or goes, rather than
        // looking on a timer: the desktop left alone wakes for nothing.
        let w = waker.clone();
        self.watch = vergence_ui::watch::Watch::start(std::slice::from_ref(&self.dir), move || w.wake());
        files::wake_on_drives(waker.clone());
        waker.wake();
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // The preview's keys (the arrows, Enter) as if pressed here; closed, let go of.
        if let Some(l) = self.peek.clone() {
            let keys = std::mem::take(&mut l.borrow_mut().keys);
            for sym in keys {
                let key = Input::Key {
                    code: 0,
                    sym,
                    text: None,
                    pressed: true,
                    repeat: false,
                    composing: false,
                    modifiers: Modifiers::default(),
                };
                self.key_first(&key, window);
            }
            if !l.borrow().open {
                self.peek = None;
            }
        }
        self.sync_peek();
        let agreed = std::mem::take(&mut *self.agreed.borrow_mut());
        for what in agreed {
            self.go_ahead(what);
        }
        let ended = self.emptying.as_ref().and_then(|o| o.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(error) = ended {
            self.emptying = None;
            self.notice = error;
        }
        self.ask_in_front(window);
        // Woken for a change told (the folder, the drives) or for the
        // preview: either way a look costs a stat and the drive list kept.
        if let Some(w) = &self.watch {
            w.take_changed();
        }
        self.look();
        if self.watch.is_none() {
            window.wake_after(WATCH_TIMER, WATCH_EVERY);
        }
        self.want_marks();
        true
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        if id == RENAME_TIMER {
            // Still the one chosen, and no second click came: its name a field.
            let Some((p, at)) = self.rename_after.take() else { return false };
            let still = self.chosen == [p.clone()] && self.naming.is_none();
            if still && at.elapsed() >= self.double_gap() {
                self.start_rename(p);
                return true;
            }
            return false;
        }
        if id != WATCH_TIMER {
            return false;
        }
        window.wake_after(WATCH_TIMER, WATCH_EVERY);
        self.look()
    }

    /// Files dragged here: moved in (Ctrl copies); the desktop's own: placed where let go.
    fn drag_over(&mut self, x: f32, y: f32, kinds: &[String], ctrl: bool) -> u8 {
        if kinds.iter().any(|k| k == FIXED_KIND) {
            return vergence_ui::DROP_MOVE;
        }
        // A page dragged from Navigate's site icon: a shortcut is made here.
        if kinds.iter().any(|k| k == LINK_KIND) {
            return vergence_ui::DROP_COPY;
        }
        if !kinds.iter().any(|k| k == "text/uri-list") {
            return vergence_ui::DROP_NONE;
        }
        // Over the Trash: moved there.
        if self.icon_at(x, y).and_then(|i| self.entries.get(i)).and_then(|e| self.fixed_of(e)) == Some(Fixed::Trash) {
            return vergence_ui::DROP_MOVE;
        }
        if ctrl { vergence_ui::DROP_COPY } else { vergence_ui::DROP_MOVE }
    }

    fn dropped(&mut self, x: f32, y: f32, action: u8, items: &[(String, Vec<u8>)], window: &mut Window) {
        let (c0, r0) = self.cell_at(x, y);
        // The fixed icons, moved on the desktop.
        let fixed_keys: Vec<String> = items
            .iter()
            .find(|(k, _)| k == FIXED_KIND)
            .map(|(_, v)| {
                String::from_utf8_lossy(v).lines().map(str::to_string).filter(|k| self.fixed.contains_key(k)).collect()
            })
            .unwrap_or_default();
        let paths: Vec<PathBuf> = items
            .iter()
            .find(|(k, _)| k == "text/uri-list")
            .map(|(_, v)| {
                String::from_utf8_lossy(v).lines().filter_map(|l| vergence_types::path_of_link(l.trim())).collect()
            })
            .unwrap_or_default();
        // Pages (web addresses, not files): a shortcut to each, where let go.
        let links = dropped_links(items);
        if paths.is_empty() && fixed_keys.is_empty() && !links.is_empty() {
            let names: Vec<String> = links.iter().filter_map(|(url, title)| self.make_link(title, url)).collect();
            self.read();
            self.place_at(names, Some((c0, r0)));
            self.ask_in_front(window);
            window.redraw();
            return;
        }
        if paths.is_empty() && fixed_keys.is_empty() {
            return;
        }
        // Onto an icon that takes files: the Trash, Home, a disk, a folder.
        let onto = self
            .icon_at(x, y)
            .and_then(|i| self.entries.get(i).cloned())
            .filter(|e| fixed_keys.is_empty() && !paths.contains(&e.path));
        if let Some(target) = onto {
            if self.fixed_of(&target) == Some(Fixed::Trash) {
                for p in &paths {
                    if let Err(e) = ops::trash(p) {
                        self.notice = Some(format!(
                            "“{}” could not be moved to the Trash: {e}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        break;
                    }
                }
                self.read();
                self.ask_in_front(window);
                window.redraw();
                return;
            }
            if target.dir {
                let plan =
                    ops::plan_paste(&paths, &target.path, action == vergence_ui::DROP_MOVE, ops::Clash::KeepBoth);
                let (_, error) =
                    ops::run_paste(&plan, action == vergence_ui::DROP_MOVE, &Arc::new(ops::Progress::default()));
                if let Some(e) = error {
                    self.notice = Some(e);
                }
                self.read();
                self.ask_in_front(window);
                window.redraw();
                return;
            }
        }
        let names: Vec<String> = if !fixed_keys.is_empty() {
            fixed_keys
        } else if paths.iter().all(|p| p.parent() == Some(self.dir.as_path())) && action == vergence_ui::DROP_MOVE {
            // The desktop's own icons, moved: to where they were let go.
            paths.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect()
        } else {
            let plan = ops::plan_paste(&paths, &self.dir, action == vergence_ui::DROP_MOVE, ops::Clash::KeepBoth);
            let progress = Arc::new(ops::Progress::default());
            let (_, error) = ops::run_paste(&plan, action == vergence_ui::DROP_MOVE, &progress);
            if let Some(e) = error {
                self.notice = Some(e);
            }
            plan.iter().filter_map(|(_, to)| to.file_name().map(|n| n.to_string_lossy().into_owned())).collect()
        };
        self.place_at(names, Some((c0, r0)));
        self.ask_in_front(window);
        window.redraw();
    }

    fn drag_ended(&mut self, _action: u8, window: &mut Window) {
        self.read();
        window.redraw();
    }
}

/// A fixed icon's mark: a house, a drive, a trash can, drawn in the icon's square.
fn draw_fixed(scene: &mut vergence_scene::Scene, r: Rect, f: Fixed, t: &Theme) {
    let k = r.w / 16.0;
    let p = |x: f32, y: f32| Point::new(r.x + x * k, r.y + y * k);
    let ink = Color::rgb(255, 255, 255);
    let w = 1.2 * k;
    match f {
        Fixed::Home => {
            scene.fill_rounded(Rect::new(r.x + 3.0 * k, r.y + 7.0 * k, 10.0 * k, 8.0 * k), 1.0 * k, t.accent);
            for (a, b) in [((1.5, 8.0), (8.0, 1.8)), ((8.0, 1.8), (14.5, 8.0))] {
                scene.line(p(a.0, a.1), p(b.0, b.1), w * 1.4, t.accent);
            }
            scene.fill_rounded(Rect::new(r.x + 6.8 * k, r.y + 10.0 * k, 2.4 * k, 5.0 * k), 0.5 * k, ink);
        }
        Fixed::Volume => {
            scene.fill_rounded(
                Rect::new(r.x + 1.5 * k, r.y + 5.0 * k, 13.0 * k, 7.0 * k),
                1.5 * k,
                Color::rgb(0x8a, 0x92, 0xa3),
            );
            scene.fill_rounded(
                Rect::new(r.x + 2.5 * k, r.y + 9.5 * k, 11.0 * k, 1.0 * k),
                0.5 * k,
                Color::rgb(0x5d, 0x65, 0x75),
            );
            scene.fill_rounded(
                Rect::new(r.x + 11.5 * k, r.y + 6.5 * k, 1.5 * k, 1.5 * k),
                0.75 * k,
                Color::rgb(0x6f, 0xd0, 0x80),
            );
        }
        Fixed::Trash => {
            let body = Color::rgb(0xd5, 0xd8, 0xde);
            scene.fill_rounded(Rect::new(r.x + 3.5 * k, r.y + 4.5 * k, 9.0 * k, 10.5 * k), 1.2 * k, body);
            scene.fill_rounded(Rect::new(r.x + 2.5 * k, r.y + 3.0 * k, 11.0 * k, 1.6 * k), 0.8 * k, body);
            scene.fill_rounded(Rect::new(r.x + 6.0 * k, r.y + 1.8 * k, 4.0 * k, 1.4 * k), 0.6 * k, body);
            for x in [5.8, 8.0, 10.2] {
                scene.line(p(x, 6.5), p(x, 13.5), w, Color::rgb(0x8a, 0x92, 0xa3));
            }
        }
    }
}

/// The desktop's window: runs until the session ends.
pub fn run() {
    if let Err(e) = vergence_widgets::run(Desktop::new(), (1280, 720)) {
        eprintln!("vergence-files --desktop: {e}");
        std::process::exit(1);
    }
}

/// A `[Desktop Entry]` of `Type=Link` whose `URL` is on the web or a file:
/// (its Name, the URL, its Icon or Navigate's).
fn link_entry(text: &str) -> Option<(String, String, String)> {
    let mut in_entry = false;
    let (mut link, mut name, mut url, mut icon) = (false, None, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| in_entry) else { continue };
        match k.trim() {
            "Type" => link = v.trim() == "Link",
            "Name" => name = Some(v.trim().to_string()),
            "URL" => url = Some(v.trim().to_string()),
            "Icon" => icon = Some(v.trim().to_string()),
            _ => {}
        }
    }
    let url = url.filter(|u| u.starts_with("https://") || u.starts_with("http://") || u.starts_with("file:///"))?;
    let shown = |c: char| !c.is_control();
    let name: String = name.unwrap_or_else(|| url.clone()).chars().filter(|c| shown(*c)).take(120).collect();
    link.then(|| (name, url, icon.filter(|i| !i.is_empty()).unwrap_or_else(|| "vergence-browser".into())))
}

/// A shortcut's file for a page: its name (the page's title) and address.
fn link_file_text(name: &str, url: &str) -> String {
    let one_line = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
    format!("[Desktop Entry]\nType=Link\nName={}\nURL={}\nIcon=vergence-browser\n", one_line(name), one_line(url))
}

/// The pages in a drop: (address, title), from Navigate's own kind, else the
/// web addresses in a link list (titled by their site). Files are not pages.
fn dropped_links(items: &[(String, Vec<u8>)]) -> Vec<(String, String)> {
    let web = |u: &str| u.starts_with("https://") || u.starts_with("http://");
    if let Some((_, v)) = items.iter().find(|(k, _)| k == LINK_KIND) {
        let text = String::from_utf8_lossy(v);
        let (url, title) = text.split_once('\n').unwrap_or((&text, ""));
        let url = url.trim();
        if web(url) {
            let title = if title.trim().is_empty() { url } else { title.trim() };
            return vec![(url.to_string(), title.to_string())];
        }
        return Vec::new();
    }
    items
        .iter()
        .find(|(k, _)| k == "text/uri-list")
        .map(|(_, v)| {
            String::from_utf8_lossy(v)
                .lines()
                .map(str::trim)
                .filter(|l| web(l))
                .take(32)
                .map(|u| {
                    let host = u.split_once("://").map_or(u, |(_, r)| r).split('/').next().unwrap_or(u);
                    (u.to_string(), host.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

impl Desktop {
    /// The Desktop folder read again if it changed, and drive icons put in
    /// or taken out; true if anything did.
    fn look(&mut self) -> bool {
        let now = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        // A drive plugged in or ejected: its icon comes or goes.
        let all = files::mounted_disks();
        // A drive ejected and then pulled out is forgotten (plugged in again, it shows).
        self.ejected.retain(|p| all.contains(p));
        let disks: Vec<String> =
            all.iter().filter(|m| !self.ejected.contains(*m)).map(|m| format!("::volume:{}", m.display())).collect();
        let shown: Vec<String> =
            self.entries.iter().filter(|e| self.fixed_of(e) == Some(Fixed::Volume)).map(|e| e.name.clone()).collect();
        let wants_volumes =
            vergence_ui::table_value(&self.desktop_text, "[desktop]", "volumes").as_deref() != Some("false");
        if now != self.stamp || (wants_volumes && disks != shown) {
            self.read();
            self.want_marks();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shortcut_is_made_read_and_kept_to_the_web() {
        let text = link_file_text("Restoring a \nHeathkit", "https://example.com/sb-102");
        assert!(!text.contains("\n\n") && text.contains("Name=Restoring a Heathkit"), "{text}");
        assert_eq!(
            link_entry(&text),
            Some(("Restoring a Heathkit".into(), "https://example.com/sb-102".into(), "vergence-browser".into()))
        );
        // Only the web and files: anything else is no link (a launcher, asked about).
        assert_eq!(link_entry("[Desktop Entry]\nType=Link\nName=x\nURL=javascript:alert(1)\n"), None);
        assert_eq!(link_entry("[Desktop Entry]\nType=Application\nName=x\nURL=https://a\nExec=sh\n"), None);
        assert_eq!(link_entry("[Other]\nType=Link\nURL=https://a\n"), None);
        // Drops: Navigate's kind with its title, else web addresses by their site; files are not pages.
        let ours = vec![(LINK_KIND.to_string(), b"https://example.com/a\nA page".to_vec())];
        assert_eq!(dropped_links(&ours), vec![("https://example.com/a".into(), "A page".into())]);
        let list = vec![("text/uri-list".to_string(), b"file:///home/a/x.pdf\r\nhttps://example.org/b\r\n".to_vec())];
        assert_eq!(dropped_links(&list), vec![("https://example.org/b".into(), "example.org".into())]);
    }

    #[test]
    fn icons_take_free_cells_down_then_across_and_keep_their_places() {
        let names: Vec<String> = ["a", "b", "c", "d", "e"].iter().map(|s| s.to_string()).collect();
        let mut placed = HashMap::new();
        assert_eq!(arrange(&names, &placed, 3, 2), vec![(0, 0), (0, 1), (1, 0), (1, 1), (2, 0)]);
        placed.insert("e".to_string(), (0, 0));
        placed.insert("c".to_string(), (9, 9));
        assert_eq!(
            arrange(&names, &placed, 3, 2),
            vec![(0, 1), (1, 0), (1, 1), (2, 0), (0, 0)],
            "e keeps its cell; c's is off the grid, so it is free"
        );
    }

    #[test]
    fn places_round_trip() {
        let all = vec![
            ("1280x720".to_string(), 1, 2, "a b.txt".to_string()),
            ("2560x1440".to_string(), 0, 0, "x".to_string()),
        ];
        let text: String = all.iter().map(|(s, c, r, n)| format!("{s}\t{c}\t{r}\t{n}\n")).collect();
        let back: Vec<(String, i32, i32, String)> = text
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(4, '\t');
                Some((f.next()?.to_string(), f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.to_string()))
            })
            .collect();
        assert_eq!(back, all);
    }
}
