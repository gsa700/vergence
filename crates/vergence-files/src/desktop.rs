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
//! - **The work** is FileView's own (`Desktop::work`): its menu, its keys, its
//!   copies on a worker, its undo, run by a `Viewer` with no window whose one
//!   tab is the Desktop folder. What is only the desktop's stays here: the
//!   cells, the fixed icons, the launchers' question.
//! - **Names**: two lines, the second cut in its middle with "…"; the one icon chosen shows
//!   its whole name, and so does a tip while the pointer rests on a cut one.
//! - **Questions** (Empty Trash, a name already taken, a launcher not yet
//!   allowed), a long copy's progress and what went wrong come in windows of
//!   their own in front: this window is under every other, where a question
//!   could wait unseen.
//! - **Launchers**: a desktop entry that is executable (the dock's "Add to
//!   desktop" makes them so) starts at once; any other (a download, or one
//!   copied or moved here from another disk: ops.rs) asks first, once ("Allow
//!   this launcher to start a program?"), as GNOME does: a file from the web
//!   must not start a program by a double click.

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

use crate::{Viewer, clip, going, ops};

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
    // The tests leave the person's own alone.
    if cfg!(test) {
        return None;
    }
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
    /// FileView's own questions: names taken, deleting for good.
    Work(crate::Ask),
    /// Something to be told: what went wrong.
    Told(String),
}

/// The commands: FileView's, and past its numbers the desktop's own.
mod cmd {
    pub(super) use crate::cmd::*;
    pub const BY_NAME: u32 = 2000;
    pub const BY_KIND: u32 = 2001;
    pub const BY_DATE: u32 = 2002;
    pub const OPEN_FOLDER: u32 = 2003;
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

/// A box pulled over the icons: what was chosen before it, whether Shift and
/// Ctrl were held, and where the pointer is once it is a box.
struct Boxed {
    before: Vec<PathBuf>,
    shift: bool,
    ctrl: bool,
    at: Option<(f32, f32)>,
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
    /// Those of them on their way here, their copying not done.
    coming: HashSet<String>,
    size: (f32, f32),
    chosen: Vec<PathBuf>,
    press: Option<(f32, f32, Option<usize>)>,
    dragged: bool,
    /// The bare ground pressed: what a box pulled from there begins with.
    boxing: Option<Boxed>,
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
    agreed: Rc<RefCell<Vec<(Ask, Said)>>>,
    /// What does the work on the files, as in FileView (its undo, its job,
    /// the name being changed).
    viewer: Viewer,
    /// The window a long job is shown in, and when that job began.
    going: Option<(Instant, going::ShownRef)>,
    /// How many marks were decoded when last drawn.
    marks_seen: usize,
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
    /// The cell of the right click whose menu is open (a new folder or a
    /// paste goes there), and where what is being made now goes.
    menu_cell: Option<(i32, i32)>,
    land_at: Option<(i32, i32)>,
    /// Where a Shift+click's run of icons begins.
    anchor: Option<PathBuf>,
    /// Drives ejected but not yet pulled out: their icons are hidden (the
    /// system still offers a drive that is plugged in, and an icon left
    /// standing reads as an eject that failed).
    ejected: HashSet<PathBuf>,
}

/// Where in its cell an icon is pressed, and touched by a box: all but the
/// edges, so neighbors are apart.
fn icon_place(c: &Rect) -> Rect {
    Rect::new(c.x + 4.0, c.y, c.w - 8.0, c.h - 4.0)
}

impl Desktop {
    pub fn new() -> Desktop {
        let desktop_text = vergence_config::effective_text_with(vergence_widgets::prefs::desktop_path().as_deref());
        let dir = desktop_dir();
        let _ = std::fs::create_dir_all(&dir);
        let mut d = Desktop {
            viewer: Viewer::for_desktop(dir.clone()),
            dir,
            entries: Vec::new(),
            fixed: HashMap::new(),
            stamp: None,
            placed: HashMap::new(),
            coming: HashSet::new(),
            size: (0.0, 0.0),
            chosen: Vec::new(),
            press: None,
            dragged: false,
            boxing: None,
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
            going: None,
            marks_seen: 0,
            name_press: None,
            rename_after: None,
            names: Rc::default(),
            tips: Tips::default(),
            desktop_text,
            scale: 1.0,
            order: Order::Name,
            menu_cell: None,
            land_at: None,
            anchor: None,
            ejected: HashSet::new(),
        };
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
        for e in &self.entries {
            self.coming.remove(&e.name);
        }
        let here: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        self.chosen.retain(|p| here.contains(p));
        if self.naming().is_some_and(|(p, _)| !here.contains(&p.to_path_buf())) {
            self.viewer.naming = None;
        }
    }

    fn load_places(&mut self) {
        let setup = self.setup();
        self.placed = read_places().into_iter().filter(|(s, ..)| *s == setup).map(|(_, c, r, n)| (n, (c, r))).collect();
    }

    fn save_places(&self) {
        let setup = self.setup();
        let mut all: Vec<(String, i32, i32, String)> =
            read_places().into_iter().filter(|(s, _, _, n)| *s != setup && self.may_return(n)).collect();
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
        let on = |c: &Rect| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h;
        self.cells().iter().position(|c| on(&icon_place(c)))
    }

    /// The box being pulled, if one is.
    fn box_rect(&self) -> Option<Rect> {
        let (px, py, _) = self.press?;
        let (x, y) = self.boxing.as_ref()?.at?;
        Some(Rect::new(px.min(x), py.min(y), (px - x).abs(), (py - y).abs()))
    }

    /// The box pulled to `x`, `y`: what it touches is chosen.
    fn box_to(&mut self, x: f32, y: f32) {
        let at = (x.clamp(0.0, self.size.0), y.clamp(0.0, self.size.1));
        let Some(b) = &mut self.boxing else { return };
        b.at = Some(at);
        let Some(r) = self.box_rect() else { return };
        let touched = |c: &Rect| {
            let c = icon_place(c);
            c.x <= r.x + r.w && r.x <= c.x + c.w && c.y <= r.y + r.h && r.y <= c.y + c.h
        };
        let cells = self.cells();
        let over = self.entries.iter().zip(&cells).filter(|(_, c)| touched(c)).map(|(e, _)| e.path.clone()).collect();
        if let Some(b) = &self.boxing {
            self.chosen = files::box_choice(&b.before, b.shift, b.ctrl, over);
        }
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

    /// Which entries are chosen, the fixed icons too.
    fn chosen_places(&self) -> Vec<usize> {
        (0..self.entries.len()).filter(|i| self.chosen.contains(&self.entries[*i].path)).collect()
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
                // Full while any item is in it (a few on the floor).
                Fixed::Trash => ("places", if ops::trash_full() { "trash-full" } else { "trash" }),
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

    /// Opens these icons: what is only the desktop's in its own way, the
    /// other files together, as FileView opens them.
    fn open_all(&mut self, which: Vec<usize>) {
        let mut files = Vec::new();
        for i in which {
            let Some(e) = self.entries.get(i) else { continue };
            if e.dir || Desktop::launcher(e) || Desktop::link_of(e).is_some() {
                self.open(i);
            } else {
                files.push(e.path.clone());
            }
        }
        if files.is_empty() {
            return;
        }
        self.lend();
        if let Some(t) = self.viewer.front_mut() {
            t.chosen = files.clone();
        }
        self.viewer.open_chosen();
        self.take_back(&files);
    }

    /// Opens an icon that is no plain file: a folder in FileView, a page, a
    /// launcher's program (asking first if it is not trusted).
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
            if !trusted(&e.path) {
                self.ask = Some(Ask::Trust(e.path.clone()));
                return;
            }
            self.start_launcher(&e);
        }
    }

    /// The name being changed in its place: whose, and the text so far.
    fn naming(&self) -> Option<(&Path, &str)> {
        let n = self.viewer.naming.as_ref()?;
        Some((n.rename.as_deref()?, n.text.as_str()))
    }

    /// What is chosen here chosen in the viewer's folder, before it works.
    fn lend(&mut self) -> Vec<PathBuf> {
        let files: Vec<Entry> = self.entries.iter().filter(|e| self.fixed_of(e).is_none()).cloned().collect();
        let chosen = self.chosen_files();
        if let Some(t) = self.viewer.front_mut() {
            t.entries = files;
            t.chosen = chosen.clone();
            t.cursor = chosen.last().cloned();
        }
        chosen
    }

    /// What came of the viewer's work: what it chose (`before` is what was
    /// chosen when it began), what it says, and a cell for each thing new here.
    fn take_back(&mut self, before: &[PathBuf]) {
        // Stopped by the person, who knows it.
        if let Some(n) = self.viewer.notice.take().filter(|n| n != "Stopped.") {
            self.notice = Some(n);
        }
        let mut new = std::mem::take(&mut self.viewer.landing);
        let now = self.viewer.chosen_paths();
        if now != before {
            new.extend(now.iter().filter(|p| !new.contains(p)).cloned().collect::<Vec<_>>());
            self.anchor = now.last().cloned();
            self.chosen = now;
        }
        // One replaced keeps its cell.
        let names = new
            .iter()
            .filter(|p| p.parent() == Some(self.dir.as_path()) && !self.entries.iter().any(|e| e.path == **p))
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        self.place_at(names, self.land_at);
    }

    /// One of FileView's commands, done as it does it, to what is chosen here.
    fn work(&mut self, id: u32, window: &mut Window) {
        let before = self.lend();
        // Made from the bare desktop's menu: where the menu was opened.
        self.land_at = self.menu_cell.filter(|_| before.is_empty());
        let undone = self.viewer.shared.borrow().undo.last().filter(|_| id == cmd::UNDO).cloned();
        self.viewer.run(id, window);
        // A name given back: the icon keeps its cell, as when it was renamed.
        if let Some(ops::Done::Renamed(from, to)) = undone
            && from.symlink_metadata().is_ok()
        {
            self.keep_cell(&to, &from);
        }
        self.take_back(&before);
    }

    /// Files put into `dir` as FileView puts them; those that come here,
    /// from cell `at` on.
    fn put(&mut self, paths: Vec<PathBuf>, dir: PathBuf, cut: bool, at: Option<(i32, i32)>) {
        let before = self.lend();
        self.land_at = at;
        self.viewer.put_into(paths, dir, cut);
        self.take_back(&before);
    }

    fn to_trash(&mut self, paths: &[PathBuf]) {
        let before = self.lend();
        self.viewer.trash_these(paths);
        self.take_back(&before);
    }

    /// The icon of `from`, now named `to`, stays in its cell, not sorted off
    /// to another by its new name.
    fn keep_cell(&mut self, from: &Path, to: &Path) {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let at = self.entries.iter().position(|e| e.path == from).and_then(|i| self.cells().get(i).copied());
        if let Some(c) = at {
            self.placed.remove(&name(from));
            self.placed.insert(name(to), self.cell_at(c.x + c.w / 2.0, c.y + c.h / 2.0));
            self.save_places();
        }
    }

    /// The icons from the last one clicked to `i`, in the order they stand:
    /// down each column, then across.
    fn run_to(&self, i: usize) -> Vec<PathBuf> {
        let cells = self.cells();
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by(|a, b| (cells[*a].x, cells[*a].y).partial_cmp(&(cells[*b].x, cells[*b].y)).unwrap());
        let place = |i: usize| order.iter().position(|o| *o == i).unwrap_or(0);
        let from = self.anchor.as_ref().and_then(|p| self.entries.iter().position(|e| &e.path == p)).unwrap_or(i);
        let (a, b) = (place(from).min(place(i)), place(from).max(place(i)));
        order[a..=b].iter().map(|k| self.entries[*k].path.clone()).collect()
    }

    /// Space: the chosen icon's preview, a window of its own, or closed.
    fn toggle_peek(&mut self, window: &mut Window) {
        if self.peek.as_ref().is_some_and(|l| l.borrow().open) {
            return self.close_peek();
        }
        let last = self.chosen.last().and_then(|p| self.entries.iter().find(|e| &e.path == p)).cloned();
        if let Some(e) = last.filter(|e| self.fixed_of(e).is_none()) {
            let link = crate::preview::link(e);
            window.open_window(vergence_widgets::window(crate::preview::Peek::new(
                link.clone(),
                crate::files_theme(&self.desktop_text),
                self.scale,
            )));
            self.peek = Some(link);
        }
    }

    /// A long job's window: opened once it has run a while, looked at again
    /// as it goes on, closed when it is over.
    fn show_going(&mut self, window: &mut Window) {
        let job = self.viewer.job.as_ref().map(|j| (j.started, j.words.clone(), j.progress.clone()));
        if let Some((began, shown)) = &self.going {
            let over = job.as_ref().is_none_or(|(s, ..)| s != began);
            going::tell(shown, over);
            if over {
                self.going = None;
            }
        }
        if let Some((began, words, progress)) = job
            && self.going.is_none()
            && began.elapsed() >= going::SHOW_AFTER
            // In the session's list, its window has it.
            && !progress.listed.load(std::sync::atomic::Ordering::Relaxed)
        {
            let w = going::Going::new(APP_ID, &words, progress);
            self.going = Some((began, w.shown()));
            window.open_window(vergence_widgets::window(w));
        }
    }

    /// Whether an icon of this name is on the desktop now.
    fn is_here(&self, name: &str) -> bool {
        if name.starts_with("::") { self.fixed.contains_key(name) } else { self.may_return(name) }
    }

    /// Whether its place is worth keeping: a disk may be plugged in again, a
    /// file is there or on its way; one that is gone is gone.
    fn may_return(&self, name: &str) -> bool {
        name.starts_with("::")
            || self.coming.contains(name)
            || !self.dir.join(name).symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }

    /// These names to a cell or the next free ones down from it (none: they
    /// take free cells as new icons do), then the folder read again.
    fn place_at(&mut self, names: Vec<String>, at: Option<(i32, i32)>) {
        if let Some(mut cell) = at {
            let (cols, rows) = self.grid();
            let next = |c: (i32, i32)| if c.1 + 1 >= rows { ((c.0 + 1) % cols.max(1), 0) } else { (c.0, c.1 + 1) };
            // What is moved leaves its cells first: two side by side may move by one.
            for n in &names {
                self.placed.remove(n);
                if !self.is_here(n) {
                    self.coming.insert(n.clone());
                }
            }
            for n in names {
                // The cell of a file that is gone is free.
                let taken: HashSet<(i32, i32)> =
                    self.placed.iter().filter(|(n, _)| self.is_here(n)).map(|(_, at)| *at).collect();
                let mut guard = 0;
                while taken.contains(&cell) && guard < cols * rows {
                    cell = next(cell);
                    guard += 1;
                }
                // One that comes back takes another then.
                self.placed.retain(|_, at| *at != cell);
                self.placed.insert(n, cell);
                cell = next(cell);
            }
            let kept: HashSet<String> = self.placed.keys().filter(|n| self.may_return(n)).cloned().collect();
            self.placed.retain(|n, _| kept.contains(n));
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
                let naming = self.naming().is_some_and(|(p, _)| p == e.path);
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
        let boxed = self.box_rect();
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
                let (c, name, kind, img, chosen, fixed, _) = &items[i];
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
            if let Some(b) = boxed {
                vergence_widgets::draw_box(scene, Rect::new(r.x + b.x, r.y + b.y, b.w, b.h), t);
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
        let (from, text) = self.naming()?;
        let c = self.entries.iter().position(|e| e.path == from).and_then(|i| self.cells().get(i).copied())?;
        let x = (c.x + (c.w - FIELD_W) / 2.0).min(self.size.0 - FIELD_W - 4.0).max(4.0);
        let typed = field(text.to_string(), Msg::NameTyped)
            .on_submit(Msg::NameDone)
            .autofocus()
            // One for each file, so the next name's field takes the keyboard too.
            .key(files_key(from))
            .width(Length::Fixed(FIELD_W))
            .name("New name");
        let at = row(vec![space().width(Length::Fixed(x)), panel(typed).color(t.card).radius(6.0)]);
        Some(column(vec![space().height(Length::Fixed(c.y + ICON_TOP + ICON + 2.0)), at]))
    }

    /// The name of `p` becomes a field in its place.
    fn start_rename(&mut self, p: PathBuf) {
        self.rename_after = None;
        self.chosen = vec![p.clone()];
        self.viewer.start_rename(p);
    }

    /// The name typed is kept: Enter, or a press anywhere else. One that
    /// cannot be used says why; after Enter (`stay`) the field stays to mend it.
    fn name_done(&mut self, stay: bool) {
        let Some((from, to)) = self.naming().map(|(p, text)| (p.to_path_buf(), p.with_file_name(text.trim()))) else {
            return;
        };
        self.viewer.name_done();
        self.notice = self.viewer.notice.take().or(self.notice.take());
        if self.viewer.naming.is_some() {
            if !stay {
                self.viewer.naming = None;
            }
        } else if to != from && from.symlink_metadata().is_err() && to.symlink_metadata().is_ok() {
            self.keep_cell(&from, &to);
            self.chosen.iter_mut().filter(|p| **p == from).for_each(|p| *p = to.clone());
            self.read();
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
                // The file's own mark, where this is a link to it (a link has none).
                let mark = p.canonicalize().ok().and_then(|f| vergence_types::origin::read(&f));
                let from = match mark {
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
            Ask::Work(crate::Ask::EmptyTrash) => crate::asking::empty_trash(APP_ID)
                .unwrap_or_else(|| ask::Ask::notice(APP_ID, "Trash", "The Trash is empty.")),
            Ask::Work(crate::Ask::EmptyDrive(top)) => crate::asking::empty_drive(APP_ID, top)
                .unwrap_or_else(|| ask::Ask::notice(APP_ID, "Trash", "The Trash is empty.")),
            Ask::Work(crate::Ask::NoTrash(paths, why)) => {
                let name = paths.first().map(|p| self.viewer.shown_name(p)).unwrap_or_default();
                crate::asking::no_trash(APP_ID, &name, paths.len(), why)
            }
            Ask::Work(crate::Ask::Forever(paths)) => {
                let name = paths.first().map(|p| self.viewer.shown_name(p)).unwrap_or_default();
                crate::asking::forever(APP_ID, &name, paths.len())
            }
            Ask::Work(crate::Ask::Clash { names, dir, .. } | crate::Ask::ClashFar { names, dir, .. }) => {
                let place = if *dir == self.dir {
                    "on the desktop".to_string()
                } else {
                    format!("in “{}”", dir.file_name().unwrap_or_default().to_string_lossy())
                };
                let words = match names.as_slice() {
                    [one] => format!("“{one}” is already {place}."),
                    many => format!("{} items of these names are already {place}.", many.len()),
                };
                let what = if names.len() == 1 { "the one there goes" } else { "the ones there go" };
                let detail = format!("If you replace, {what} to the Trash.");
                ask::Ask::choices(APP_ID, &words, &detail, &["Skip", "Keep both", "Replace"], "Cancel")
            }
            Ask::Work(crate::Ask::HiddenFar { list, names, .. }) => {
                let all = names.len() == list.len();
                let (question, why) = crate::far::hidden_words(names, all);
                let answers: &[&str] = if all { &["Copy"] } else { &["Copy", "Leave out"] };
                ask::Ask::choices(APP_ID, &question, &why, answers, "Cancel")
            }
            Ask::Work(crate::Ask::Extract { why, .. }) => {
                ask::Ask::new(APP_ID, "Extract it anyway?", why, "Extract anyway", "Cancel")
            }
            Ask::Told(words) => ask::Ask::notice(APP_ID, "Desktop", words),
        }
    }

    /// What is to be asked or told, each in a window in front; one already
    /// open for the same thing comes forward instead.
    fn ask_in_front(&mut self, window: &mut Window) {
        self.asking.retain(|(_, f)| f.open());
        let work = self.viewer.ask.take().map(Ask::Work);
        for what in self.ask.take().into_iter().chain(work).chain(self.notice.take().map(Ask::Told)) {
            if let Some((_, f)) = self.asking.iter().find(|(w, _)| *w == what) {
                f.bring();
                continue;
            }
            let q = self.question(&what).apart();
            self.asking.push((what.clone(), q.front()));
            let (agreed, waker) = (self.agreed.clone(), self.waker.clone());
            window.open_window(vergence_widgets::window(q.answer(move |said| {
                if said != Said::Stay {
                    agreed.borrow_mut().push((what.clone(), said));
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            })));
        }
    }

    /// A question's answer was to go ahead.
    fn go_ahead(&mut self, what: Ask, said: Said) {
        match what {
            Ask::Trust(p) => {
                use std::os::unix::fs::PermissionsExt;
                // Allowed: not from the web any more, and runnable. A link to a
                // file that is no launcher starts this once, and that file is
                // left as it is.
                if let Some(f) = launcher_file(&p) {
                    let _ = vergence_types::origin::clear(&f);
                    let _ = std::fs::metadata(&f).and_then(|m| {
                        let mut perm = m.permissions();
                        perm.set_mode(perm.mode() | 0o100);
                        std::fs::set_permissions(&f, perm)
                    });
                }
                if let Some(e) = self.entries.iter().find(|e| e.path == p).cloned() {
                    self.start_launcher(&e);
                }
            }
            Ask::Work(work) => {
                let before = self.lend();
                match (work, said) {
                    (crate::Ask::Clash { sources, dir, cut, .. }, Said::Other(i)) => {
                        let answers = [ops::Clash::Skip, ops::Clash::KeepBoth, ops::Clash::Replace];
                        if let Some(clash) = answers.get(i) {
                            self.viewer.start_paste(sources, dir, cut, *clash);
                        }
                    }
                    (crate::Ask::ClashFar { list, dir, .. }, Said::Other(i)) => {
                        let answers = [ops::Clash::Skip, ops::Clash::KeepBoth, ops::Clash::Replace];
                        if let Some(clash) = answers.get(i) {
                            self.viewer.far_agreed(dir, list, *clash);
                        }
                    }
                    (crate::Ask::HiddenFar { list, dir, .. }, Said::Other(i)) => {
                        self.viewer.far_hidden(dir, list, i == 0)
                    }
                    (crate::Ask::Extract { archives, into, seen, .. }, Said::Go) => {
                        self.viewer.start_extract(archives, into, Some(seen))
                    }
                    (what, Said::Go) => self.viewer.delete_agreed(what),
                    _ => {}
                }
                self.take_back(&before);
            }
            Ask::Told(_) => {}
        }
    }

    /// The right-click menu (bus v20, drawn by the server): for the icons
    /// chosen, or for the desktop itself when none is.
    fn menu_lines(&mut self) -> Vec<MenuLine> {
        self.lend();
        let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
        if chosen.is_empty() {
            return vec![
                MenuLine::item(cmd::NEW_FOLDER, "New Folder", "Ctrl+Shift+N"),
                MenuLine::item(cmd::NEW_FILE, "New File", ""),
                MenuLine::Separator,
                MenuLine::item(cmd::UNDO, "Undo", "Ctrl+Z").enabled(!self.viewer.shared.borrow().undo.is_empty()),
                MenuLine::item(cmd::PASTE, "Paste", "Ctrl+V"),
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
                MenuLine::item(cmd::INFO, "Properties", "Ctrl+I"),
                // The desktop's own lines, the server's: Change wallpaper…,
                // Display settings… (Log Out is the launcher's power button).
                MenuLine::Separator,
                MenuLine::item(vergence_protocol::window::MENU_DESKTOP_LINES, "Desktop", ""),
            ];
        }
        let fixed: Vec<Fixed> = chosen.iter().filter_map(|e| self.fixed_of(e)).collect();
        let files = chosen.len() - fixed.len();
        // The files' lines are FileView's; the fixed icons have their own.
        let mut l = if files > 0 { self.viewer.item_menu() } else { vec![MenuLine::item(cmd::OPEN, "Open", "Enter")] };
        if fixed.contains(&Fixed::Trash) {
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::EMPTY_TRASH, "Empty Trash…", ""));
        }
        if fixed.contains(&Fixed::Volume) {
            l.push(MenuLine::Separator);
            l.push(MenuLine::item(cmd::EJECT, "Eject", ""));
            if let [one] = chosen.as_slice() {
                l.extend(crate::drives::empty_line(&one.path));
            }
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
                self.menu_cell = None;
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
                        if self.mods.shift {
                            self.chosen = self.run_to(i);
                        } else if self.mods.ctrl {
                            self.anchor = Some(p.clone());
                            match self.chosen.iter().position(|c| *c == p) {
                                Some(k) => {
                                    self.chosen.remove(k);
                                }
                                None => self.chosen.push(p),
                            }
                        } else {
                            self.anchor = Some(p.clone());
                            if !self.chosen.contains(&p) {
                                self.chosen = vec![p];
                            }
                        }
                        let now = Instant::now();
                        let double =
                            self.last_click.is_some_and(|(t, j)| j == i && now.duration_since(t) < self.double_gap());
                        self.last_click = Some((now, i));
                        if double {
                            self.last_click = None;
                            self.name_press = None;
                            self.open_all(vec![i]);
                        }
                    }
                    // The bare ground: nothing is chosen (Shift or Ctrl held, a
                    // box adds to what is), and a box can begin.
                    None => {
                        let (shift, ctrl) = (self.mods.shift, self.mods.ctrl);
                        self.boxing = Some(Boxed { before: self.chosen.clone(), shift, ctrl, at: None });
                        if !shift && !ctrl {
                            self.chosen.clear();
                        }
                    }
                }
            }
            Msg::Touch(Touch::Move { x, y, pressed: true }) => {
                if let Some((px, py, None)) = self.press
                    && self.boxing.is_some()
                    && (self.dragged || (x - px).powi(2) + (y - py).powi(2) > 36.0)
                {
                    self.dragged = true;
                    self.box_to(x, y);
                }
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
                        let mut items = vec![
                            ("text/uri-list".into(), uris.into_bytes()),
                            ("text/plain".into(), plain.into_bytes()),
                        ];
                        items.extend(crate::between::marks(&paths));
                        window.start_drag(&label, items);
                    }
                }
            }
            // A click on the bare ground (pressed and let go there, not
            // pulled): the windows move aside, or come back, as on the Mac
            // (overview milestone 1).
            Msg::Touch(Touch::Release { x, y }) => {
                if self.boxing.take().is_some_and(|b| b.at.is_some()) {
                    self.anchor = self.chosen.last().cloned();
                }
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
            Msg::Touch(Touch::Leave) => self.boxing = None,
            Msg::Touch(_) => {}
            Msg::NameTyped(s) => {
                if let Some(n) = &mut self.viewer.naming {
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
    /// for by Paste: what Cut or Copy took, here or in FileView, if the text
    /// is still theirs; else the files another program named.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        match input {
            Input::Button { button: vergence_ui::Button::Right, pressed: true, .. } if self.box_rect().is_some() => {
                true
            }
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
                let at = self.menu_cell;
                if clip::elsewhere(&self.viewer.clip_kinds) {
                    let path = |l: &str| l.starts_with('/') || vergence_types::path_of_link(l).is_some();
                    if !text.lines().any(|l| path(l.trim())) {
                        return false;
                    }
                    self.land_at = at;
                    self.viewer.far_paste(self.dir.clone(), window);
                    self.notice = self.viewer.notice.take();
                } else if let Some((paths, cut)) = clip::if_still(text) {
                    self.put(paths, self.dir.clone(), cut, at);
                } else {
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
                    self.put(paths, self.dir.clone(), false, at);
                }
                self.ask_in_front(window);
                window.redraw();
                true
            }
            _ => false,
        }
    }

    /// The commands for what is chosen: an icon's, or the bare desktop's.
    fn commands(&self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        use vergence_ui::{AppCommand as C, Role};
        let mut c = vec![
            C::own(cmd::NEW_FOLDER, "Desktop", "New folder", "Ctrl+Shift+N"),
            C::own(cmd::NEW_FILE, "Desktop", "New file", ""),
            C::role(cmd::UNDO, Role::Undo).enabled(!self.viewer.shared.borrow().undo.is_empty()),
            C::role(cmd::PASTE, Role::Paste),
            C::role(cmd::SELECT_ALL, Role::SelectAll),
        ];
        let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
        if chosen.is_empty() {
            c.extend([
                C::own(cmd::BY_NAME, "Desktop arrange", "Arrange by name", "").checked(self.order == Order::Name),
                C::own(cmd::BY_KIND, "Desktop arrange", "Arrange by kind", "").checked(self.order == Order::Kind),
                C::own(cmd::BY_DATE, "Desktop arrange", "Arrange by date", "").checked(self.order == Order::Date),
                C::own(cmd::OPEN_FOLDER, "Desktop open", "Open Desktop in FileView", ""),
                C::own(cmd::TERMINAL, "Desktop open", "Open Terminal here", ""),
                C::own(cmd::INFO, "Desktop", "Properties", "Ctrl+I"),
            ]);
            return Some((false, c));
        }
        let fixed: Vec<Fixed> = chosen.iter().filter_map(|e| self.fixed_of(e)).collect();
        let files = chosen.len() - fixed.len();
        c.push(C::own(cmd::OPEN, "Open", "Open", "Enter"));
        if files > 0 {
            c.push(C::own(cmd::PREVIEW, "Open", "Preview", "Space"));
            c.push(C::own(cmd::INFO, "Open", "Properties", "Ctrl+I"));
            c.push(C::role(cmd::CUT, Role::Cut));
            c.push(C::role(cmd::COPY, Role::Copy));
            c.push(C::own(cmd::DUPLICATE, "Edit", "Duplicate", "Ctrl+D"));
            if files == 1 && fixed.is_empty() {
                c.push(C::own(cmd::RENAME, "Edit", "Rename…", "F2"));
            }
            c.push(C::own(cmd::TRASH, "Trash", "Move to the Trash", "Delete"));
            c.push(C::own(cmd::DELETE, "Trash", "Delete for good…", "Shift+Delete"));
            if files == 1 {
                c.push(C::own(cmd::SHOW_IN_FOLDER, "Show", "Show in Folder", ""));
            }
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
                self.open_all(self.chosen_places());
            }
            cmd::PREVIEW => self.toggle_peek(window),
            cmd::SELECT_ALL => self.chosen = self.entries.iter().map(|e| e.path.clone()).collect(),
            // In FileView, chosen in the Desktop folder.
            cmd::SHOW_IN_FOLDER => {
                if let [one] = paths.as_slice() {
                    let at = if one.is_dir() { &self.dir } else { one };
                    let _ = crate::start(std::process::Command::new("vergence-files").arg(at));
                }
            }
            cmd::EMPTY_DRIVE => {
                if let Some(e) = chosen.iter().find(|e| self.fixed_of(e) == Some(Fixed::Volume)) {
                    self.ask = Some(Ask::Work(crate::Ask::EmptyDrive(e.path.clone())));
                }
            }
            cmd::EJECT => {
                let disks: Vec<Entry> =
                    chosen.iter().filter(|e| self.fixed_of(e) == Some(Fixed::Volume)).cloned().collect();
                for e in disks {
                    let name = self.fixed.get(&e.name).map(|(_, n)| n.clone()).unwrap_or_default();
                    self.viewer.eject(e.path, name);
                }
            }
            // Its text comes as Input::Paste.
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
            _ => self.work(id, window),
        }
        self.want_marks();
        self.ask_in_front(window);
        window.redraw();
    }

    fn saw(&mut self, input: &Input) {
        match input {
            // The keyboard went elsewhere: a click waiting is no rename.
            Input::Focus(false) => self.rename_after = None,
            // A command by its key is not the menu's.
            Input::Key { modifiers, pressed: true, .. } => {
                self.mods = *modifiers;
                self.menu_cell = None;
            }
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
        // A box being pulled has the keys: Escape gives it up.
        if self.box_rect().is_some() {
            if *sym == ESCAPE
                && let Some(b) = self.boxing.take()
            {
                self.chosen = b.before;
                window.redraw();
            }
            return Some(true);
        }
        // A name being typed: its field has the keys (Escape cancels it).
        if self.naming().is_some() {
            if *sym == ESCAPE {
                self.viewer.naming = None;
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
            let p = d.entries[i as usize].path.clone();
            if m.shift {
                // The choice grows; the last is where the arrows go on from.
                d.chosen.retain(|c| *c != p);
                d.chosen.push(p);
            } else {
                d.anchor = Some(p.clone());
                d.chosen = vec![p];
            }
        };
        match *sym {
            0x20 if !m.ctrl && !m.alt => self.toggle_peek(window),
            RETURN | KP_ENTER if m.shift && !self.chosen_files().is_empty() => {
                self.lend();
                if self.viewer.chosen_media() {
                    self.work(cmd::ADD_TO_QUEUE, window);
                }
            }
            RETURN | KP_ENTER => {
                self.close_peek();
                self.open_all(self.chosen_places());
            }
            ESCAPE if self.peek.is_some() => self.close_peek(),
            ESCAPE => self.chosen.clear(),
            DELETE if !self.chosen_files().is_empty() => {
                self.work(if m.shift { cmd::DELETE } else { cmd::TRASH }, window)
            }
            F2 => {
                if let [one] = self.chosen_files().as_slice() {
                    self.start_rename(one.clone());
                }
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

    /// A setting changed (the icons shown, the double click's time, the look).
    fn desktop_changed(&mut self, window: &mut Window) {
        self.desktop_text = vergence_config::effective_text_with(vergence_widgets::prefs::desktop_path().as_deref());
        self.viewer.desktop = self.desktop_text.clone();
        self.read();
        self.want_marks();
        window.redraw();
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
        self.viewer.waker = Some(waker.clone());
        *self.viewer.thumb_waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker.clone());
        waker.wake();
    }

    fn clipboard(&mut self, kinds: &[String]) {
        self.viewer.clip_kinds = kinds.to_vec();
    }

    fn clipboard_data(&mut self, kind: &str, pipe: Option<std::os::fd::OwnedFd>) -> bool {
        let changed = self.viewer.clipboard_comes(kind, pipe);
        // Said in a window, which is opened when woken.
        if self.viewer.notice.is_some()
            && let Some(w) = &self.waker
        {
            w.wake();
        }
        changed
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // A copy going on wakes this several times a second: the desktop, a
        // screen's worth, is drawn again only when something here changed.
        let mut changed = self.viewer.jobs().next().is_none();
        // The preview's keys (the arrows, Enter) as if pressed here; closed, let go of.
        if let Some(l) = self.peek.clone() {
            let keys = std::mem::take(&mut l.borrow_mut().keys);
            changed |= !keys.is_empty() || !l.borrow().open;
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
        for (what, said) in agreed {
            self.go_ahead(what, said);
            changed = true;
        }
        // A paste into a folder here: its text has come (actions.rs).
        if let Some(((paths, cut), dir)) = self.viewer.pasted() {
            self.put(paths, dir, cut, None);
            changed = true;
        }
        changed |= self.viewer.far_goes_on(window);
        let working = self.viewer.jobs().count();
        // What is chosen by now, which may not be what was when it began.
        let before = if working > 0 { self.lend() } else { self.viewer.chosen_paths() };
        self.viewer.work_woken();
        if !self.viewer.ejected.is_empty() {
            self.ejected.extend(self.viewer.ejected.drain(..));
            self.read();
            changed = true;
        }
        if self.viewer.jobs().count() != working || self.viewer.notice.is_some() {
            self.take_back(&before);
            changed = true;
        }
        self.show_going(window);
        self.ask_in_front(window);
        // Woken for a change told (the folder, the drives) or for the
        // preview: either way a look costs a stat and the drive list kept.
        if let Some(w) = &self.watch {
            w.take_changed();
        }
        changed |= self.look();
        let marks = self.marks.lock().unwrap_or_else(|e| e.into_inner()).len();
        changed |= std::mem::replace(&mut self.marks_seen, marks) != marks;
        if self.watch.is_none() {
            window.wake_after(WATCH_TIMER, WATCH_EVERY);
        }
        self.want_marks();
        changed
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        if id == RENAME_TIMER {
            // Still the one chosen, and no second click came: its name a field.
            let Some((p, at)) = self.rename_after.take() else { return false };
            let still = self.chosen == [p.clone()] && self.naming().is_none();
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

    /// Files dragged here: moved in, or copied from another disk (between.rs);
    /// the desktop's own: placed where let go.
    fn drag_over(&mut self, x: f32, y: f32, kinds: &[String], keys: vergence_ui::DragKeys) -> u8 {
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
        let onto = self.icon_at(x, y).and_then(|i| self.entries.get(i));
        // Over the Trash: moved there.
        if onto.and_then(|e| self.fixed_of(e)) == Some(Fixed::Trash) {
            return vergence_ui::DROP_MOVE;
        }
        let folder = onto.filter(|e| e.dir).map_or(&self.dir, |e| &e.path);
        crate::between::action(kinds, folder, keys)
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
                self.to_trash(&paths);
                self.ask_in_front(window);
                window.redraw();
                return;
            }
            if target.dir {
                self.put(paths, target.path, action == vergence_ui::DROP_MOVE, None);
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
            self.put(paths, self.dir.clone(), action == vergence_ui::DROP_MOVE, Some((c0, r0)));
            self.ask_in_front(window);
            window.redraw();
            return;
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

/// The launcher file `p` is, or leads to as a link. None where it leads to a
/// file of another kind: that one's execute bit says it is a program, not that
/// anyone allowed a launcher.
fn launcher_file(p: &Path) -> Option<PathBuf> {
    p.canonicalize().ok().filter(|f| f.extension().is_some_and(|e| e == "desktop") && listed(f))
}

/// Whether `f`'s name, byte for byte, is one its folder lists. Where the kernel
/// folds case, a file is found by names that are not its own ("ſ" for "s"), and
/// one that is no launcher by its name would pass for one. A folder that cannot
/// be listed says nothing for it.
fn listed(f: &Path) -> bool {
    let (Some(dir), Some(name)) = (f.parent(), f.file_name()) else { return false };
    std::fs::read_dir(dir).is_ok_and(|mut all| all.any(|e| e.is_ok_and(|e| e.file_name() == name)))
}

/// Whether a launcher starts without a question: made runnable here, and not
/// marked as from the web (a download, or something taken out of one, always
/// asks). Asked of the file itself, not of a link to it: the mark is never on
/// a link.
fn trusted(p: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // Asked before the name is looked at, and again at the end: a file put in
    // its place in between is not the one that was looked at.
    let Ok(was) = std::fs::metadata(p) else { return false };
    was.permissions().mode() & 0o100 != 0
        && launcher_file(p).is_some_and(|f| {
            vergence_types::origin::read(&f).is_none()
                && std::fs::metadata(&f).is_ok_and(|m| (m.dev(), m.ino()) == (was.dev(), was.ino()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_is_trusted_by_its_own_file_never_by_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        // In the build's own target directory: /tmp may keep no marks.
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target-check/trust-test")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let make = |name: &str, mode: u32| {
            let p = d.join(name);
            std::fs::write(&p, "[Desktop Entry]\nType=Application\nName=x\nExec=true\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        let link = |to: &str, name: &str| {
            symlink(to, d.join(name)).unwrap();
            d.join(name)
        };
        assert!(trusted(&make("allowed.desktop", 0o755)));
        assert!(!trusted(&make("new.desktop", 0o644)));
        // A program of another name, called a launcher by a link.
        make("payload", 0o755);
        assert!(!trusted(&link("payload", "Invoice.desktop")), "a link to a program");
        assert!(!trusted(&link("nothing", "gone.desktop")));
        // A link to a launcher allowed already starts it, as before.
        assert!(trusted(&link("allowed.desktop", "short.desktop")));
        // Marked as from the web: asked about, by its own name and by a link.
        let web = make("web.desktop", 0o755);
        let mark = vergence_types::origin::Mark { url: "https://example.com/a.zip".into(), ..Default::default() };
        if vergence_types::origin::write(&web, &mark).is_ok() {
            assert!(!trusted(&web));
            assert!(!trusted(&link("web.desktop", "web-link.desktop")), "the mark is seen through the link");
        } else {
            eprintln!("no user attributes where the tests build; the mark was not checked");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Runs the test `name` again with VERGENCE_FOLDING_DIR naming a folder where the kernel
    /// folds case: one in memory, in a mount namespace of its own, gone after. Says
    /// so where the system makes none.
    fn again_where_case_folds(name: &str, at: &Path) {
        std::fs::create_dir_all(at).unwrap();
        let ran = std::process::Command::new("unshare")
            .args(["-Urm", "sh", "-c"])
            .arg(
                "mount -t tmpfs -o casefold none \"$1\" && mkdir \"$1/f\" && chattr +F \"$1/f\" || exit 77
                VERGENCE_FOLDING_DIR=\"$1/f\" exec \"$2\" --exact \"$3\" --nocapture",
            )
            .arg("sh")
            .arg(at)
            .arg(std::env::current_exe().unwrap())
            .arg(name)
            .status();
        match ran.map(|s| s.code()) {
            Ok(Some(0)) => {}
            // A failed test's own code, or a crash.
            Ok(Some(101) | None) => panic!("{name} failed where case is folded"),
            _ => eprintln!("skipped: no folder that folds case can be made here; the links into one were not checked"),
        }
    }

    /// Names that are no launcher's by their bytes, and that a folder folding
    /// case takes for payload.desktop: a zero-width space, the Kelvin sign, a
    /// long s.
    #[test]
    fn a_launcher_is_trusted_by_the_name_its_folder_lists() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folds = std::env::var_os("VERGENCE_FOLDING_DIR").map(PathBuf::from);
        let d = folds
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("vergence-listed-test-{}", std::process::id())));
        if folds.is_none() {
            let _ = std::fs::remove_dir_all(&d);
        }
        let mode = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        for (n, name) in
            ["payload.desk\u{200b}top", "payload.des\u{212a}top", "payload.de\u{17f}ktop"].into_iter().enumerate()
        {
            let sub = d.join(n.to_string());
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join(name), "[Desktop Entry]\nType=Application\nName=x\nExec=true\n").unwrap();
            mode(&sub.join(name), 0o755);
            let link = sub.join("Invoice.desktop");
            symlink("payload.desktop", &link).unwrap();
            assert_eq!(link.exists(), folds.is_some(), "one name where case is folded");
            assert!(!trusted(&link), "{name:?} by a link");
            assert!(!trusted(&sub.join("payload.desktop")), "{name:?} by the other name");
            assert_eq!(launcher_file(&link), None, "nor is it made one when the question is answered");
            assert!(listed(&sub.join(name)) && !listed(&sub.join("payload.desktop")));
        }
        // By the name its folder lists, a launcher is trusted there as anywhere.
        let own = d.join("own.desktop");
        std::fs::write(&own, "[Desktop Entry]\n").unwrap();
        mode(&own, 0o755);
        symlink("own.desktop", d.join("short.desktop")).unwrap();
        assert!(trusted(&own) && trusted(&d.join("short.desktop")));
        if folds.is_some() {
            return;
        }
        again_where_case_folds("desktop::tests::a_launcher_is_trusted_by_the_name_its_folder_lists", &d.join("folds"));
        // A folder that does not list what it holds: asked about.
        mode(&d, 0o311);
        if std::fs::read_dir(&d).is_err() {
            assert!(own.is_file() && !trusted(&own));
        } else {
            eprintln!("skipped: every folder can be listed here (root)");
        }
        mode(&d, 0o755);
        let _ = std::fs::remove_dir_all(&d);
    }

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

    /// A desktop of its own folder, with these files, and no fixed icons.
    fn desk(tag: &str, files: &[&str]) -> Desktop {
        let dir = std::env::temp_dir().join(format!("vergence-desk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let mut d = Desktop::new();
        d.dir = dir.clone();
        d.desktop_text = "[desktop]\nhome = false\ntrash = false\nvolumes = false\n".into();
        d.viewer = Viewer::for_desktop(dir);
        d.size = (1000.0, 800.0);
        d.read();
        d
    }

    /// The work on the worker, waited for.
    fn finish(d: &mut Desktop, w: &mut Window) {
        for _ in 0..500 {
            if d.viewer.job.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            d.woken(w);
        }
        panic!("the job did not end");
    }

    #[test]
    fn a_box_from_the_bare_ground_chooses_the_icons_it_touches() {
        let mut d = desk("box", &["a.txt", "b.txt", "c.txt"]);
        let mut w = Window::default();
        let at = |d: &Desktop, i: usize| d.cells()[i];
        let touch = |d: &mut Desktop, t: Touch, w: &mut Window| d.update(Msg::Touch(t), w);
        let p = |d: &Desktop, n: &str| d.dir.join(n);
        let (a, b, c) = (p(&d, "a.txt"), p(&d, "b.txt"), p(&d, "c.txt"));
        // From the right of the column up over b and a's cells.
        let (x, y) = (at(&d, 0).x + 300.0, at(&d, 1).y + 60.0);
        d.chosen = vec![c.clone()];
        touch(&mut d, Touch::Press { x, y }, &mut w);
        assert!(d.chosen.is_empty());
        touch(&mut d, Touch::Move { x: x - 3.0, y, pressed: true }, &mut w);
        assert!(d.box_rect().is_none(), "a hand's shake is a click");
        let (tx, ty) = (at(&d, 0).x + 50.0, at(&d, 0).y + 50.0);
        touch(&mut d, Touch::Move { x: tx, y: ty, pressed: true }, &mut w);
        assert_eq!(d.chosen, [a.clone(), b.clone()]);
        // Pulled back off a, it is let go of.
        touch(&mut d, Touch::Move { x: tx, y, pressed: true }, &mut w);
        assert_eq!(d.chosen, [b.clone()]);
        touch(&mut d, Touch::Release { x: tx, y }, &mut w);
        assert!(d.box_rect().is_none());
        assert_eq!(d.anchor, Some(b.clone()));
        // Ctrl: those touched change over; Escape: as it was.
        d.mods.ctrl = true;
        touch(&mut d, Touch::Press { x, y }, &mut w);
        assert_eq!(d.chosen, [b.clone()], "Ctrl on the ground keeps the choice");
        touch(&mut d, Touch::Move { x: tx, y: ty, pressed: true }, &mut w);
        assert_eq!(d.chosen, [a.clone()]);
        let key = |sym| Input::Key {
            code: 0,
            sym,
            text: None,
            pressed: true,
            repeat: false,
            composing: false,
            modifiers: Modifiers::default(),
        };
        assert_eq!(d.key_first(&key(0xffff), &mut w), Some(true), "Delete waits for the box");
        assert!(a.exists());
        d.key_first(&key(0xff1b), &mut w);
        assert_eq!(d.chosen, [b.clone()]);
        touch(&mut d, Touch::Move { x: tx, y: ty, pressed: true }, &mut w);
        touch(&mut d, Touch::Release { x: tx, y: ty }, &mut w);
        assert_eq!(d.chosen, [b], "given up, it stays so");
    }

    #[test]
    fn copies_and_undo_are_fileviews() {
        let mut d = desk("copy", &["a.txt", "b.txt"]);
        let mut w = Window::default();
        d.chosen = vec![d.dir.join("a.txt")];
        d.command(cmd::DUPLICATE, &mut w);
        d.chosen = vec![d.dir.join("b.txt")];
        finish(&mut d, &mut w);
        assert_eq!(d.chosen, [d.dir.join("b.txt")], "chosen since: it stays so");
        assert!(d.dir.join("a copy.txt").exists());
        assert!(matches!(d.viewer.shared.borrow().undo.last(), Some(ops::Done::Copied(_))));
        // A new file, its name ready; renamed, it keeps its cell, and undone too.
        d.chosen.clear();
        d.menu_cell = Some((3, 2));
        d.command(cmd::NEW_FILE, &mut w);
        assert_eq!(d.naming().map(|(_, t)| t.to_string()), Some("New file.txt".into()));
        assert_eq!(d.placed.get("New file.txt"), Some(&(3, 2)));
        d.update(Msg::NameTyped("list.txt".into()), &mut w);
        d.update(Msg::NameDone, &mut w);
        assert!(d.dir.join("list.txt").exists());
        assert_eq!(d.placed.get("list.txt"), Some(&(3, 2)));
        d.menu_cell = None;
        d.command(cmd::UNDO, &mut w);
        assert!(d.dir.join("New file.txt").exists());
        assert_eq!(d.placed.get("New file.txt"), Some(&(3, 2)));
        std::fs::remove_dir_all(&d.dir).unwrap();
    }

    #[test]
    fn a_name_taken_is_asked_about_and_a_cut_moves() {
        let mut d = desk("clash", &["a.txt", "b.txt"]);
        let from = d.dir.with_extension("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "new").unwrap();
        std::fs::write(from.join("c.txt"), "c").unwrap();
        let mut w = Window::default();
        let both = vec![from.join("a.txt"), from.join("c.txt")];
        clip::set(Some((both.clone(), true)));
        d.menu_cell = Some((4, 1));
        // The same paths copied on another computer are not these files.
        d.viewer.clip_kinds = vec!["text/plain".into(), vergence_protocol::window::COPY_ELSEWHERE.into()];
        d.input(&Input::Paste(clip::text(&both)), &mut w);
        assert!(d.viewer.job.is_none() && from.join("c.txt").exists());
        assert!(matches!(d.asking.pop(), Some((Ask::Told(_), _))), "and it is said");
        d.viewer.clip_kinds = vec!["text/plain".into()];
        d.input(&Input::Paste(clip::text(&both)), &mut w);
        assert!(d.viewer.job.is_none() && from.join("c.txt").exists(), "asked first");
        let (what, _) = d.asking.last().cloned().expect("a question");
        assert!(matches!(&what, Ask::Work(crate::Ask::Clash { names, .. }) if names == &["a.txt"]));
        d.go_ahead(what, Said::Other(1));
        finish(&mut d, &mut w);
        assert!(d.dir.join("a 2.txt").exists() && d.dir.join("c.txt").exists());
        assert!(!from.join("a.txt").exists() && !from.join("c.txt").exists(), "a cut moves");
        assert!(clip::get().is_none(), "and is used once");
        assert_eq!((d.placed.get("a 2.txt"), d.placed.get("c.txt")), (Some(&(4, 1)), Some(&(4, 2))));
        std::fs::remove_dir_all(&d.dir).unwrap();
        std::fs::remove_dir_all(&from).unwrap();
    }

    #[test]
    fn shift_chooses_the_run_as_it_stands() {
        let mut d = desk("run", &["a", "b", "c", "d"]);
        // d stands between a and b.
        for (n, r) in [("a", 0), ("d", 1), ("b", 2), ("c", 3)] {
            d.placed.insert(n.into(), (0, r));
        }
        d.anchor = Some(d.dir.join("a"));
        let i = d.entries.iter().position(|e| e.name == "b").unwrap();
        let names: Vec<String> =
            d.run_to(i).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a", "d", "b"]);
        std::fs::remove_dir_all(&d.dir).unwrap();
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
    fn the_cell_of_a_file_that_is_gone_takes_another() {
        let mut d = desk("freed", &["a", "b", "c", "d"]);
        for (n, r) in [("a", 0), ("b", 1), ("c", 2), ("d", 3), ("::volume:/mnt/x", 5), ("::volume:/mnt/y", 6)] {
            d.placed.insert(n.into(), (0, r));
        }
        std::fs::remove_file(d.dir.join("a")).unwrap();
        std::fs::remove_file(d.dir.join("b")).unwrap();
        d.read();
        assert_eq!(d.placed.get("a"), Some(&(0, 0)), "put back before anything is moved, it has its cell again");
        d.place_at(vec!["c".into(), "d".into()], Some((0, 0)));
        assert_eq!((d.placed.get("c"), d.placed.get("d")), (Some(&(0, 0)), Some(&(0, 1))));
        assert!(!d.placed.contains_key("a") && !d.placed.contains_key("b"), "forgotten");
        d.place_at(vec!["d".into()], Some((0, 0)));
        assert_eq!(d.placed.get("d"), Some(&(0, 1)), "one that is there keeps its cell");
        d.place_at(vec!["c".into(), "d".into()], Some((0, 1)));
        assert_eq!((d.placed.get("c"), d.placed.get("d")), (Some(&(0, 1)), Some(&(0, 2))), "moved by one, together");
        // One being copied here holds its cell before it is there.
        d.place_at(vec!["new".into()], Some((2, 0)));
        d.place_at(vec!["d".into()], Some((2, 0)));
        assert_eq!((d.placed.get("new"), d.placed.get("d")), (Some(&(2, 0)), Some(&(2, 1))));
        // A disk that is away has its place kept, unless an icon is put there.
        d.place_at(vec!["c".into()], Some((0, 5)));
        assert_eq!(d.placed.get("c"), Some(&(0, 5)));
        assert!(!d.placed.contains_key("::volume:/mnt/x") && d.placed.contains_key("::volume:/mnt/y"));
        std::fs::remove_dir_all(&d.dir).unwrap();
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
