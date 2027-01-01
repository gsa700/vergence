//! Navigate, Vergence's web browser (web milestone 2, step 5: the skeleton).
//!
//! A plain Vergence window: the server draws its tabs (`Bar::Tabs`), and under
//! them one toolbar Navigate draws (Back, Forward, Reload, the address field,
//! the Protection shield, the menu). Each tab is a web view
//! (vergence_widgets::WebView) whose page vergence-web shows in a region of
//! the window; a tab in back keeps its page in a region of no size. Its
//! history is the trails the web service keeps (shown on the start page); no
//! bookmarks yet. A page's own dialogs are
//! dialogs of the window (dialog.rs), a permission a page asks for is asked
//! in a bar under the toolbar (`permission_bar`, remembered for the site),
//! downloads go to ~/Downloads. A new tab shows the start page (start.rs),
//! drawn here in place of its page until something is opened in it.
//!
//! The shield opens Protection's panel over the page (`protection_panel`):
//! Protection on or off for every site, and for the site the front tab is
//! on; what is kept of that site's cookies and data, Forget Now, and its
//! remembered permissions. vergence-web keeps the settings, blocks and
//! forgets; Navigate only asks.
//!
//! Program name vergence-browser, display name Navigate.
//!
//! Start reading: `Navigate::view`, then `woken` (what pages said).

use std::cell::{Cell, RefCell};
use vergence_protocol::web::{
    BOOKMARKS_TOOLBAR, DownloadInfo, DownloadState, Every, Keep, Policy, ProtectionState, WebEvent,
};
use vergence_ui::{AppCommand as C, Bar, BarTab, MenuLine, Role, TabEvent};
use vergence_widgets::toolbar::{self, Icon};
use vergence_widgets::web::WENT_AWAY;

use vergence_scene::Rect;
use vergence_widgets::{
    DropOn, Element, Fit, Input, Length, Padding, Program, Theme, WebView, Window, column, drawing, field, label,
    panel, picture, row, space, stack, web_view,
};

use vergence_browser::kept::Kept;
use vergence_browser::{
    Hints, Prefs, Zooms, download_path, downloads_dir, parse_session, session_text, thousands, to_uri,
};

mod dialog;
mod drops;
mod library;
mod loadline;
mod network;
mod notify;
mod places;
mod settings;
mod start;
use loadline::LoadLine;
use vergence_browser::downloads::{self, Vessel};

const APP_ID: &str = "vergence-browser";
const NAME: &str = "Navigate";

mod cmd {
    pub const NEW_TAB: u32 = 1;
    pub const CLOSE_TAB: u32 = 2;
    pub const NEW_WINDOW: u32 = 3;
    pub const RELOAD: u32 = 4;
    pub const ABOUT: u32 = 5;
    pub const ADDRESS: u32 = 6;
    pub const SETTINGS: u32 = 7;
    pub const WATCH: u32 = 8;
    pub const ZOOM_IN: u32 = 9;
    pub const ZOOM_OUT: u32 = 10;
    pub const ZOOM_RESET: u32 = 11;
    pub const FULLSCREEN: u32 = 12;
    pub const NEXT_TAB: u32 = 13;
    pub const PREVIOUS_TAB: u32 = 14;
    /// A trail page's menu (start page): open it here, in a new tab, or
    /// remove the branch it is on.
    pub const OPEN_PAGE: u32 = 15;
    pub const OPEN_PAGE_TAB: u32 = 16;
    pub const REMOVE_BRANCH: u32 = 17;
    /// The star: the front page bookmarked, or its bookmark edited (Ctrl+D).
    pub const BOOKMARK: u32 = 18;
    /// A bookmarks toolbar item's menu: in a new tab, edited, removed.
    pub const MARK_OPEN_TAB: u32 = 19;
    pub const MARK_EDIT: u32 = 20;
    pub const MARK_REMOVE: u32 = 21;
    /// A bookmarks menu's line that only says something (an empty folder,
    /// how many more there are): faint, never chosen.
    pub const MARK_NOTE: u32 = 22;
    /// The Bookmarks & History window, on the bookmarks or on history.
    pub const LIBRARY: u32 = 23;
    pub const HISTORY: u32 = 24;
    pub const BACK: u32 = 25;
    pub const FORWARD: u32 = 26;
    /// The downloads' panel (Ctrl+J), and a line of one download's menu.
    pub const DOWNLOADS: u32 = 27;
    pub const DL_OPEN: u32 = 28;
    pub const DL_SHOW: u32 = 29;
    pub const DL_COPY_PATH: u32 = 30;
    pub const DL_COPY_ADDRESS: u32 = 31;
    pub const DL_REMOVE: u32 = 32;
    /// The page saved, and its source shown (the page's own menu has them too).
    pub const SAVE_PAGE: u32 = 33;
    pub const VIEW_SOURCE: u32 = 34;
    /// The page's loading stopped (Escape).
    pub const STOP: u32 = 35;
    /// The tab closed last, back (Ctrl+Shift+T, and a tab's menu).
    pub const REOPEN_TAB: u32 = 36;
    /// Find in Page (Ctrl+F), and its next and previous match.
    pub const FIND: u32 = 37;
    pub const FIND_NEXT: u32 = 38;
    pub const FIND_PREVIOUS: u32 = 39;
    /// The lines of the menu under Back and Forward, from here up (an index
    /// into its lines).
    pub const PLACES: u32 = 500;
    /// Straight to a tab: the first eight by their place, then the last one.
    pub const TAB_AT: u32 = 600;
    pub const TAB_LAST: u32 = TAB_AT + 8;
    /// The lines of a bookmarks toolbar folder's menu, from here up (an
    /// index into the menu's choices).
    pub const MARK_LINES: u32 = 1000;
}

#[derive(Debug, Clone)]
enum Msg {
    Back,
    Forward,
    /// The menu of the pages Back (or Forward) can reach.
    Places(bool),
    Reload,
    Stop,
    Address(String),
    Go,
    /// The shield: Protection's panel opened or closed.
    Shield,
    /// Find in Page's bar: its words typed, the next and the previous
    /// match, capitals told apart or not, and the bar closed.
    FindTyped(String),
    FindNext,
    FindPrevious,
    FindCase,
    FindClose,
    /// The downloads' button: its panel opened or closed.
    Downloads,
    /// A download's button in the panel: what can be done with it now
    /// (canceled while it comes, shown in FileView once saved, tried again).
    DownloadAct(u32),
    /// A saved download's row pressed (opened), and right-clicked (its menu).
    DownloadOpen(u32),
    DownloadMenu(u32),
    /// The panel's foot: the Downloads folder in FileView; the list emptied.
    DownloadsFolder,
    DownloadsClear,
    /// The window with the whole session's downloads and copies.
    DownloadsAll,
    /// Settings, at Protection, from the shield's panel.
    ProtectionSettings,
    /// The site icon (the address field's left end): its panel opened or
    /// closed; pulled away: the page's address dragged out (a shortcut on
    /// the desktop, the address in a field).
    SitePanel,
    SiteDrag,
    /// Protection on or off for every site, and for the front tab's site.
    Protect(bool),
    /// The panel's own site (the one it showed when clicked, not whatever
    /// the page has gone to since): Protection, what is kept, Forget Now, a
    /// remembered permission taken back by kind, sound by itself.
    ProtectSite(String, bool),
    UpdateLists,
    KeepData(String, Keep),
    ForgetSite(String),
    ForgetPermission(String, String),
    /// The answer to the front tab's first permission request: tab, ask, allowed.
    Permit(u32, u32, bool),
    Autoplay(String, bool),
    /// The bar saying a video cannot play, closed (by tab).
    CloseUnplayable(u32),
    /// The start page's Privacy Report opened to its sites, or closed.
    /// A trail resumed in the front tab, closed, renamed (begun, typed,
    /// done); the words closed trails are found by.
    /// A part of the start page folded away, or shown again; every open
    /// trail shown, or the most it shows again.
    Fold(start::Section),
    AllTrails,
    Resume(u64),
    /// A trail resumed at one of its pages (its address).
    ResumeAt(u64, String),
    CloseTrail(u64),
    Rename(u64),
    RenameText(String),
    RenameDone,
    FindTrails(String),
    /// A watched page opened in the front tab; a watch read hourly, daily
    /// or weekly and notified or not; unwatched; every watch read now; the
    /// list of every watch opened or closed.
    OpenWatched(String),
    /// A right click on a trail's page: its trail, address, and whether it
    /// is on a branch (one may be removed).
    PageMenu(u64, String, bool),
    SetWatch(u64, Every, bool),
    Unwatch(u64),
    CheckNow,
    /// The note under the toolbar (a page watched, or why not) closed, by tab.
    CloseNote(u32),
    /// Watch Part of This Page…'s picker, by tab: the pointer over it; the
    /// part found watched; another chosen; the picker closed.
    Pick(u32, vergence_widgets::Touch),
    PickWatch(u32),
    PickAgain(u32),
    PickCancel(u32),
    /// The front page back at its own size (the zoom's badge).
    ZoomReset,
    /// The star: the front page bookmarked, or its bookmark's editor opened
    /// or closed.
    Star,
    /// The editor's name typed, folder chosen (an index into the folders
    /// it lists), Remove, Done.
    BookmarkName(String),
    BookmarkFolder(usize),
    BookmarkRemove,
    BookmarkCancel,
    BookmarkDone,
    /// The bookmarks toolbar: a bookmark opened here, a folder's menu, the
    /// menu of those that don't fit, an item's right-click menu.
    MarkOpen(String),
    MarkFolder(u64),
    MarkMore,
    MarkMenu(u64),
    /// One pulled away: a drag starts. The bar's ground, under a drag.
    MarkDrag(u64),
    MarksGround,
    /// A refused certificate's warning: back, its words shown, accepted.
    CertBack,
    CertAdvanced,
    CertAccept,
}

/// A page refused for its certificate, as its warning shows it.
struct Refused {
    uri: String,
    host: String,
    problems: u32,
    subject: String,
    issuer: String,
    not_after: u64,
    fingerprint: String,
    /// Advanced: the certificate's words and Accept shown.
    advanced: bool,
}

/// Save As dialogs' answers, as they close: the tab, the download, where
/// (None: cancelled).
type Picked = std::sync::Arc<std::sync::Mutex<Vec<(u32, u32, Option<std::path::PathBuf>)>>>;

/// What a download asked for from the page's menu is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    SaveAs,
    Source,
}

/// What a line of a bookmarks toolbar menu does: a page opened, or a
/// folder's own menu opened in its place (menus go one level deep).
#[derive(Debug, Clone)]
enum MarkChoice {
    Open(String),
    Folder(u64),
}

/// The star's editor: the bookmark, its name as typed, the folder chosen,
/// and the folders it offers (their ids, and names indented by level).
struct Editing {
    id: u64,
    name: String,
    folder: u64,
    folders: Vec<(u64, String)>,
    /// Remove is offered (a folder with bookmarks in it is emptied first).
    removable: bool,
}

/// Watch Part of This Page…: an area being dragged out over a tab's page,
/// in the picker's own points (its top left is the page's, under the glass).
#[derive(Debug, Clone, Default)]
struct Pick {
    /// Where the drag began, and where the pointer is.
    start: Option<(f32, f32)>,
    now: (f32, f32),
    /// The area asked about (a click: no size), what the service found in it
    /// (where, and its first words), or why there is nothing to watch there.
    asked: Option<(f32, f32, f32, f32)>,
    found: Option<((f32, f32, f32, f32), String)>,
    error: Option<String>,
}

/// The area from `a` to `b`: left, top, width, height.
fn area_between(a: (f32, f32), b: (f32, f32)) -> (f32, f32, f32, f32) {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

struct Tab {
    id: u32,
    /// The tab whose page opened it (a link in a new tab), if one did: it
    /// went beside that tab, after the others that tab had opened.
    opener: Option<u32>,
    web: WebView,
    /// The top inset its page was told (the glass's height).
    inset: Cell<f32>,
    /// Permissions its page asked for, waiting for an answer: ask, kind,
    /// origin (the first is shown in the bar).
    asks: Vec<Ask>,
    /// Its page's media could not play: what it needs (a codec's name, or
    /// none known: a damaged file, or a format nothing here plays), shown in
    /// a bar until closed or the page changes.
    unplayable: Option<Unplayable>,
    /// The bar was closed: not shown again until the page changes.
    unplayable_closed: bool,
    /// What was said of watching its page (watching now, or why not), shown
    /// in a note under the toolbar until closed or the page changes.
    note: Option<String>,
    /// Watch Part of This Page…'s picker over its page, while it is open.
    picking: Option<Pick>,
    /// A warning of Navigate's about its page (a flood stopped), shown in the
    /// same bar until closed or WARNING_FOR has passed: not cleared by the
    /// page's own next address as the note is.
    warning: Option<(String, std::time::Instant)>,
    /// The zoom its page was last given, and whether of the text only.
    zoomed: Cell<(f64, bool)>,
    /// What its page did lately, to keep a page from flooding the person:
    /// tabs it opened, dialogs it showed, files it downloaded (when); the
    /// person's word that its page shows no more dialogs (kept until it goes
    /// to another site), and that site.
    opened: Vec<std::time::Instant>,
    dialog_times: Vec<std::time::Instant>,
    dialogs_stopped: std::rc::Rc<Cell<bool>>,
    downloads: Vec<std::time::Instant>,
    /// The page it was going to, refused for its certificate: a warning
    /// shows in its place until the person goes back or accepts it.
    refused: Option<Refused>,
    /// Downloads asked for from the page's menu, by their marks: to be saved
    /// where the person says (Save As), or read in Edit (a source); and the
    /// downloads of sources under way.
    wanted: Vec<(Want, u32)>,
    sources: Vec<u32>,
    page_host: String,
    /// It shows the start page: nothing has been opened in it yet (its view
    /// has loaded nothing, so no web process runs for it and nothing is
    /// fetched).
    start: bool,
    /// Whether its page was last told it is in sight (None: not yet told).
    shown: Cell<Option<bool>>,
    /// Since when it has been in back (None: in front).
    back_since: Cell<Option<std::time::Instant>>,
    /// When its page was asked whether it may be unloaded, no answer yet
    /// (waited for UNLOAD_ANSWER at most).
    asking_unload: Cell<Option<std::time::Instant>>,
    /// When it was last asked, answered or not.
    asked_unload: Cell<Option<std::time::Instant>>,
    /// When its page last said it may not (text typed and not sent): passed
    /// over for unload_after(), so the tabs behind it in line can go.
    kept_since: Cell<Option<std::time::Instant>>,
    /// Its page has been in front since it was opened: one opened behind
    /// and never looked at is not "used lately", and goes first.
    seen: Cell<bool>,
    /// Its page process was ended for holding more memory than a page may
    /// (told just before the page's end).
    over_memory: bool,
    /// The address and title its page last had (a page whose process ended
    /// has neither by the time Navigate hears of it).
    known: (String, String),
    /// Its page's history and places as the service saved them when it was
    /// let go of (parts so far, then whole), given back when it comes again,
    /// and kept until the page it came to has told its own: the service may
    /// end before that.
    saving: Vec<u8>,
    state: Vec<u8>,
    /// Its page's last frame at half size as PNG, told when it was let go of
    /// (parts so far, then whole), and the picture made of it while the
    /// page comes again (under the page, which covers it at its first
    /// frame), with since when.
    picturing: Vec<u8>,
    picture: Vec<u8>,
    showing: Option<(std::sync::Arc<vergence_scene::Image>, std::time::Instant)>,
    /// Its page unloaded, long in back: the address and title it had, loaded
    /// again when the tab comes to the front.
    unloaded: Option<(String, String)>,
    /// When its view was made, and that it waits, not laid out (the web
    /// service ended under the last one): it reaches for the service, starting
    /// it if need be, only once something is to be shown in it.
    born: std::time::Instant,
    resting: bool,
    /// The page it was opened for, until that has come.
    waiting: Option<network::Waiting>,
    /// Its page was opened from its start page: Back past the page's own
    /// history goes to the start page; and from there, Forward to the page
    /// again (kept behind it), while `start_ahead`.
    from_start: bool,
    start_ahead: bool,
    /// What was opened last was opened on the start page, and has not drawn:
    /// refused, Back leads to the start page, whatever page is kept behind it.
    left_start: bool,
    /// A page opened from the start page, since when: the view has nothing
    /// to show yet (or still holds the page left by Back), so the start page
    /// stays, the view kept hidden, until the new page has drawn, or
    /// ARRIVING_AT_MOST.
    arriving: Option<std::time::Instant>,
}

impl Tab {
    /// Something opened in it from the address field, a trail or a watch: no
    /// longer the start page, and Back past the page leads to it again. A
    /// page opened on the start page reached by Back starts afresh there (no
    /// Forward to the page it replaced).
    fn leave_start(&mut self) {
        // (A view that waited is empty: the last one's history is not its own.)
        if self.resting {
            self.state.clear();
        }
        self.wake();
        self.left_start = self.start;
        if self.start {
            self.from_start = true;
            // The view shows nothing yet, or the page left by Back, until
            // the new one draws (a service that does not tell when is not
            // waited for).
            if self.web.tells_painted() {
                self.arriving = Some(std::time::Instant::now());
            }
        }
        self.start = false;
        self.start_ahead = false;
    }

    /// A certificate's warning stands in front of a page the tab was on (its
    /// address says so: none in a tab that has had no page).
    fn page_behind_warning(&self) -> bool {
        let uri = self.web.facts().uri;
        self.refused.is_some() && !self.left_start && !uri.is_empty() && uri != "about:blank"
    }

    /// Something is to be shown in it: a view that waited no longer does, and
    /// what was let go of is not what it comes back to.
    fn wake(&mut self) {
        if std::mem::take(&mut self.resting) {
            self.note = None;
            self.unloaded = None;
        }
    }

    /// Its view replaced by a new one, empty: what was asked of or by the
    /// last one's page is gone with it.
    fn new_view(&mut self, site_color: bool) {
        self.web = Navigate::tab_web(site_color);
        self.born = std::time::Instant::now();
        self.inset.set(0.0);
        self.zoomed.set((1.0, false));
        self.shown.set(None);
        // Its page is gone with any question to it.
        self.asking_unload.set(None);
        self.asks.clear();
        // So are the downloads asked of it: the new view's marks begin again.
        self.wanted.clear();
    }

    /// The start page is what it shows: its own, or still, while the page
    /// opened from it has drawn nothing.
    fn on_start(&self) -> bool {
        self.start || self.arriving.is_some_and(|at| at.elapsed() < ARRIVING_AT_MOST)
    }
}

/// The menu under Back or Forward: asked for, then open.
struct PlacesMenu {
    tab: u32,
    back: bool,
    /// On the start page when asked: the page kept behind it comes first.
    from_start: bool,
    /// Where it hangs from.
    at: (f32, f32),
    asked: std::time::Instant,
    /// The web service's name for the list, once told, and the lines.
    list: u32,
    lines: Vec<places::Line>,
}

/// A list of pages told later than this after it was asked for is not
/// opened: the person has gone on to something else.
const PLACES_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

struct Navigate {
    tabs: Vec<Tab>,
    front: u32,
    /// The window cannot be seen (minimized, or the session locked).
    unseen: bool,
    next_id: u32,
    /// The address field's text, and whether it is being typed into (the
    /// front page's address waits until it is used).
    address: String,
    typing: bool,
    /// The site icon's panel is open (the connection and the certificate).
    site_panel: bool,
    /// The toolbar's tone from the front page, as 0xRRGGBB, when it has one:
    /// worked out in view, and given to the server for the tab in front
    /// (Bar::Tabs' accent), so the tab and the toolbar are one color.
    page_tone: Cell<Option<u32>>,
    /// The toolbar's tones as last drawn (None: the gray) and the tab they
    /// were for, and a fade under way: from, to, the tab, when it began.
    drawn_tones: Cell<Option<Tones>>,
    /// When they were drawn: a fade's next step is looked for from there.
    tones_at: Cell<std::time::Instant>,
    /// What the web service was last told of the pages' style (dark or
    /// not), and with how many tabs open (a new one may be the first view
    /// of a service started again): told again when either changes.
    pages_told: Cell<Option<(bool, usize)>>,
    drawn_for: Cell<Option<u32>>,
    fade: Cell<Option<Fade>>,
    /// The address field has the keyboard: it shows the whole address (else
    /// the site alone, as Safari's; navigate look milestone 1).
    address_focus: bool,
    size: (f32, f32),
    /// The load line, following the front tab's loading.
    load: LoadLine,
    /// The bar's height the view was last built for (Theme::top): the glass
    /// is it and the toolbar.
    top: Cell<f32>,
    /// desktop.toml's text, for the look (read once, at the start).
    /// desktop.toml as last read, and when it was written: read again when
    /// it changes (the accent chosen in Settings, light or dark), so the
    /// toolbar follows it as every other window does.
    desktop: RefCell<(String, Option<vergence_config::Stamp>)>,
    /// The look at desktop.toml's time is going (timer::DESKTOP).
    desktop_armed: bool,
    /// The address field lets go of the keyboard (after Return: the page's).
    let_go: bool,
    /// The address field takes the keyboard, its text chosen (Ctrl+L, a new tab).
    to_address: bool,
    /// The session file as last written (written again only when it changes).
    kept: String,
    /// Where they are kept: this window's own place (kept.rs).
    place: Option<Kept>,
    /// What other windows of the last session kept, given back in this one:
    /// theirs until this window has written them as its own.
    taken_up: Vec<Kept>,
    /// Each tab's kept history as last written, by a mark of its bytes.
    kept_states: Vec<u64>,
    /// When the web service was last lost, and whether the front page was to
    /// be opened again by itself then (service_gone).
    lost: Option<(std::time::Instant, bool)>,
    /// Find in Page's bar, while it is open (find_open()).
    finding: Option<Finding>,
    /// The tabs closed in this window, the last closed last: each one's
    /// address and its history as last kept, for Reopen Closed Tab. Gone
    /// with the window, and with Clear History.
    closed: Vec<(String, Vec<u8>)>,
    /// The session told us it is ending (the window's close is not the person's).
    ending: Option<std::time::Instant>,
    /// Protection's panel is open, under the shield; closed by a click
    /// elsewhere just now (the view made again for it).
    panel: bool,
    panel_closed: bool,
    /// The downloads' list as the web service last told it: the service
    /// keeps it, one for every Navigate window.
    downloads: Vec<DownloadInfo>,
    /// The toolbar's downloads button shows (from the first download there
    /// is something to say of, or its panel first opened); the panel is
    /// open; it was closed by a press in the toolbar just now (the button's
    /// own press then doesn't open it again); the download a menu was
    /// opened on.
    downloads_shown: bool,
    downloads_panel: bool,
    downloads_closed_at: Option<std::time::Instant>,
    download_item: Option<u32>,
    /// The tabs Clear History closed while a download comes, held a moment
    /// (and since when): the web service ends a download when no view of
    /// Navigate's is left, and the new tab's is not there at once.
    leaving: Vec<Tab>,
    leaving_at: Option<std::time::Instant>,
    /// Another Navigate window is open (the web service says): this one
    /// closing would not end the downloads.
    downloads_others: bool,
    /// Closing this window would end downloads, and the person is asked
    /// first: the question is open; what they said, until taken; they said
    /// to stop them and close.
    close_asking: bool,
    close_said: std::rc::Rc<Cell<Option<vergence_widgets::ask::Said>>>,
    close_ok: bool,
    /// The window has the keyboard: Navigate is in front.
    focused: bool,
    /// The star's editor is open, under the toolbar at the right; closed by
    /// a press in the toolbar just now (the star's own press then doesn't
    /// open it again).
    editing: Option<Editing>,
    editing_closed_at: Option<std::time::Instant>,
    /// Navigate's own choices (the bookmarks toolbar).
    prefs: Prefs,
    /// The open bookmarks toolbar menu's choices; the item whose
    /// right-click menu is open; where the last press was.
    mark_lines: Vec<MarkChoice>,
    mark_item: Option<u64>,
    /// The menu under Back or Forward.
    places: Option<PlacesMenu>,
    /// Save As dialogs' answers.
    picked: Picked,
    /// Addresses another start of Navigate handed over (opened as tabs here),
    /// and the socket they come in on, until its thread is started (handoff).
    handed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    listener: Option<std::os::unix::net::UnixListener>,
    /// This Navigate took the socket (its listener started or to start).
    holds_handoff: bool,
    /// Its window closed: it takes no more (an address taken as it ends
    /// would be lost), and a start after it opens a window of its own.
    closing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The front page is fullscreen: the window is, showing the page alone.
    fullscreen: bool,
    /// The tab whose page is fullscreen, and when it went so (a notice naming
    /// the site shows a few seconds: a page could draw a toolbar of its own).
    fullscreen_tab: u32,
    fullscreen_at: Option<std::time::Instant>,
    /// When the session file was last written (at most every few seconds: a
    /// page changing its address in a loop would sync the disk each time).
    kept_at: Option<std::time::Instant>,
    /// The look at tabs long in back is due (timer::UNLOAD).
    unload_armed: bool,
    /// The next look at the network is due.
    network_armed: bool,
    /// The mouse's forward button was pressed over the start page (acted on
    /// in saw_changed).
    side_forward: bool,
    /// And its back button over a certificate's warning.
    side_back: bool,
    /// The last right click's place, and the trail page whose menu is open.
    right_at: (f32, f32),
    page_menu: Option<(u64, String)>,
    /// What the settings window and this one share.
    link: settings::Shared,
    /// What the Bookmarks & History window and this one share.
    library: library::Shared,
    /// Where what is dragged over the bookmarks bar would land.
    landing: Option<drops::Landing>,
    /// The start page's Privacy Report is opened to its sites; Protection
    /// was turned on since a start page was last opened.
    just_on: bool,
    /// How far the start page's hints have done their work.
    hints: Hints,
    /// Each site's zoom, and whether zooming grows the text alone.
    zooms: Zooms,
    /// A trackpad's pinch: its scale when it last took the page a zoom step.
    pinch: Option<f32>,
    /// The start page's list of every watch is open.
    /// The watched pages' pictures as last read from the service's files,
    /// each with its file's time (read again when the file is newer).
    watch_pictures: start::Pictures,
    /// Every open trail shown on the start page, past the most it shows
    /// (Show all; this window, until Show fewer).
    all_trails: bool,
    /// The window's size changed since its view was built (the toolkit
    /// tells the size after building): built again at the next wake, so
    /// what is laid out by the window's width follows it at once.
    resized: bool,
    /// The trail being renamed and the name typed; the field takes the
    /// keyboard when it opens.
    renaming: Option<(u64, String)>,
    to_rename: bool,
    /// The words closed trails are found by.
    trail_query: String,
}

impl Navigate {
    fn new(urls: Vec<String>, new_window: bool) -> Navigate {
        let mut n = Navigate {
            tabs: Vec::new(),
            front: 0,
            next_id: 1,
            address: String::new(),
            typing: false,
            address_focus: false,
            site_panel: false,
            page_tone: Cell::new(None),
            drawn_tones: Cell::new(None),
            pages_told: Cell::new(None),
            drawn_for: Cell::new(None),
            fade: Cell::new(None),
            tones_at: Cell::new(std::time::Instant::now()),
            size: (0.0, 0.0),
            load: LoadLine::new(),
            top: Cell::new(0.0),
            desktop: RefCell::new(desktop_text()),
            desktop_armed: false,
            unseen: false,
            let_go: false,
            to_address: false,
            kept: String::new(),
            place: vergence_widgets::session::state_dir()
                .and_then(|d| Kept::claim(&d, &vergence_widgets::session::id(), new_window)),
            taken_up: Vec::new(),
            kept_states: Vec::new(),
            lost: None,
            closed: Vec::new(),
            finding: None,
            ending: None,
            panel: false,
            panel_closed: false,
            downloads: Vec::new(),
            downloads_shown: false,
            downloads_panel: false,
            downloads_closed_at: None,
            download_item: None,
            leaving: Vec::new(),
            leaving_at: None,
            downloads_others: false,
            close_asking: false,
            close_said: Default::default(),
            close_ok: false,
            focused: true,
            editing: None,
            editing_closed_at: None,
            prefs: prefs_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| Prefs::parse(&t))
                .unwrap_or_default(),
            mark_lines: Vec::new(),
            places: None,
            mark_item: None,
            picked: Default::default(),
            handed: Default::default(),
            listener: None,
            holds_handoff: false,
            closing: Default::default(),
            fullscreen: false,
            fullscreen_tab: 0,
            fullscreen_at: None,
            kept_at: None,
            unload_armed: false,
            network_armed: false,
            side_forward: false,
            side_back: false,
            right_at: (0.0, 0.0),
            page_menu: None,
            link: settings::Link::new(),
            library: library::Link::new(),
            landing: None,
            just_on: false,
            hints: hints_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| Hints::parse(&t))
                .unwrap_or_default(),
            all_trails: false,
            resized: false,
            watch_pictures: std::collections::HashMap::new(),
            zooms: zoom_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| Zooms::parse(&t))
                .unwrap_or_default(),
            pinch: None,
            renaming: None,
            to_rename: false,
            trail_query: String::new(),
        };
        {
            let mut l = n.link.borrow_mut();
            (l.zoom_text_only, l.zoomed_sites) = (n.zooms.text_only, n.zooms.sites.len());
            l.bookmarks_bar = n.prefs.bookmarks_bar;
            (l.page_color, l.page_color_level, l.page_color_transition, l.page_color_site) =
                (n.prefs.page_color, n.prefs.page_color_level, n.prefs.page_color_transition, n.prefs.page_color_site);
            l.trails_shown = n.prefs.trails_shown;
            l.pages_follow = n.prefs.pages_follow;
        }
        // Nothing asked: the tabs of the last session, if it ended from
        // outside (a logout, a crash), else one new tab.
        // A window beside another (New Window, a second start) has a place of
        // its own and gives nothing back: those tabs are open in the other.
        // The first one gives back what every window of the last session kept.
        let (mut urls, mut front, mut states) = (urls, usize::MAX, Vec::new());
        if urls.is_empty() && n.place.as_ref().is_some_and(Kept::first) && vergence_widgets::session::restore() {
            front = 0;
            n.taken_up = vergence_widgets::session::state_dir()
                .map(|d| Kept::left(&d, &vergence_widgets::session::id()))
                .unwrap_or_default();
            for k in n.place.iter().chain(&n.taken_up) {
                let Ok(text) = std::fs::read_to_string(&k.tabs) else { continue };
                let (tabs, f) = parse_session(&text);
                if urls.is_empty() {
                    front = f;
                }
                for (i, u) in tabs.into_iter().enumerate() {
                    let kept = std::fs::read(k.states.join(i.to_string())).ok();
                    states.push(kept.and_then(|kept| vergence_browser::kept_state(&kept, &u).map(<[u8]>::to_vec)));
                    urls.push(u);
                }
            }
        }
        states.resize(urls.len(), None);
        if urls.is_empty() {
            n.open_tab(None);
        }
        // A tab kept while it showed the start page shows it again; one kept
        // with its history (its place among the tabs names the file) comes
        // back with it: Back and Forward as they were.
        // What is there now is of the last session: none of it outlives this
        // start (each tab's is written again as its page says it).
        if let Some(k) = &n.place {
            k.forget_states();
        }
        for (u, state) in urls.iter().zip(states) {
            match (Some(u.as_str()).filter(|u| *u != "about:blank"), state) {
                (Some(u), Some(state)) => n.open_tab_with(Some(u), true, None, Some(&state)),
                (u, _) => n.open_tab(u),
            }
        }
        if let Some(t) = n.tabs.get(front) {
            n.front = t.id;
            n.show_front_address();
        }
        n
    }

    /// The tabs as the session file keeps them, written when they changed.
    /// The tabs kept now (`now`), or when KEEP_EVERY has passed since the last
    /// time; false when a change waits for that (a timer finishes it).
    fn keep(&mut self, now: bool) -> bool {
        if !now && self.kept_at.is_some_and(|at| at.elapsed() < KEEP_EVERY) {
            return false;
        }
        let Some(path) = self.place.as_ref().map(|k| k.tabs.clone()) else { return true };
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .map(|t| {
                // A page still coming (just opened, or given back at this
                // start) has no address of its own yet: kept as the one it
                // was opened for, or ended in that moment the tab would be
                // lost for a blank one.
                let u = t.unloaded.as_ref().map_or_else(|| t.web.facts().uri, |(u, _)| u.clone());
                if u.is_empty() && !t.start { t.known.0.clone() } else { u }
            })
            .map(|u| if u.is_empty() { "about:blank".into() } else { u })
            .collect();
        let front = self.tabs.iter().position(|t| t.id == self.front).unwrap_or(0);
        let text = session_text(&tabs, front);
        if text != self.kept && vergence_widgets::session::write_private(&path, &text).is_ok() {
            self.kept = text;
            self.kept_at = Some(std::time::Instant::now());
            // The other windows' tabs taken up at this start are in it now.
            for k in self.taken_up.drain(..) {
                k.forget();
            }
        }
        self.keep_states(&tabs);
        true
    }

    /// Each tab's history (Back and Forward, as the web service last told
    /// it) kept beside the session file, in a file named by the tab's place:
    /// given back with the tab at the next start. Written when it changed.
    /// They are history: Clear History takes them (history_cleared), and a
    /// tab whose pages were not kept as history would have none here.
    /// `uris`: each tab's address as the session file has it; a history is
    /// kept with the address it is for (lib.rs kept_state).
    fn keep_states(&mut self, uris: &[String]) {
        use std::hash::{Hash, Hasher};
        let Some(dir) = self.place.as_ref().map(|k| k.states.clone()) else { return };
        let marks: Vec<u64> = self
            .tabs
            .iter()
            .zip(uris)
            .map(|(t, uri)| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (uri, &t.state).hash(&mut h);
                h.finish()
            })
            .collect();
        if marks == self.kept_states {
            return;
        }
        for (i, t) in self.tabs.iter().enumerate() {
            if self.kept_states.get(i) == Some(&marks[i]) {
                continue;
            }
            let file = dir.join(i.to_string());
            match uris.get(i).filter(|_| !t.state.is_empty()) {
                Some(uri) => {
                    let _ = vergence_config::write_private(&file, &vergence_browser::state_file(uri, &t.state));
                }
                None => {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
        for i in self.tabs.len()..self.kept_states.len() {
            let _ = std::fs::remove_file(dir.join(i.to_string()));
        }
        self.kept_states = marks;
    }

    /// History was cleared from `since` on (0: all of it), here or in another
    /// window: clear means clear. What the tabs kept of their own goes; and
    /// cleared whole, the open tabs go too, since their Back and Forward are
    /// history that cannot be taken from a page while it is open. One new
    /// tab is left.
    fn history_cleared(&mut self, since: u64) {
        // The tabs closed are history too.
        self.closed.clear();
        for t in &mut self.tabs {
            t.state.clear();
            t.saving.clear();
        }
        // What a window no longer open left goes as well (an open one hears
        // of it and sees to its own).
        let left = vergence_widgets::session::state_dir()
            .map(|d| Kept::left(&d, &vergence_widgets::session::id()))
            .unwrap_or_default();
        for k in self.place.iter().chain(&self.taken_up) {
            k.forget_states();
        }
        for k in &left {
            if since == 0 { k.forget() } else { k.forget_states() }
        }
        remove_unfinished();
        self.kept_states.clear();
        // (The downloads' list goes by the same word: the web service clears it.)
        if since == 0 {
            let old = std::mem::take(&mut self.tabs);
            self.open_tab(None);
            // A download still coming stays: its tabs are held until the
            // new one's view is there (leaving).
            if self.downloads.iter().any(|d| d.state == DownloadState::Running) {
                self.leaving = old;
                self.leaving_at = Some(std::time::Instant::now());
            }
        }
    }

    /// A new tab in front, loading `uri` (none: the start page, its address
    /// field ready for typing).
    fn open_tab(&mut self, uri: Option<&str>) {
        self.open_tab_at(uri, true);
    }

    /// A new tab, in front or behind the one in front (a link opened with
    /// Ctrl held or the middle button: the page stays where it is).
    /// A tab's view, as every tab's starts.
    fn tab_web(site_color: bool) -> WebView {
        // A tab's pages gather into trails (a private window's would not).
        let web = WebView::new(Policy { trails: true, ..Policy::default() });
        // Mood Lighting's source: a view takes its site's color until told not to.
        if !site_color {
            web.set_site_color(false);
        }
        web.offer_watch(true);
        // Text selected: searched for, or the address it names gone to.
        web.offer_search(vergence_browser::SEARCH_NAME);
        // A browser's lines in its right-click menu (bookmarks, Save As, the
        // source, a screenshot, a frame's).
        web.offer_page_choices(true);
        // Protection's state, for the shield's panel (told again when it changes).
        web.protection_status();
        web.site_data_status();
        // The session's downloads, for the toolbar's button (told again when they change).
        web.downloads_status();
        // The bookmarks, for the star (read again when they change).
        web.bookmarks();
        web
    }

    fn open_tab_at(&mut self, uri: Option<&str>, front: bool) {
        self.open_tab_from(uri, front, None);
    }

    /// A new tab, in front or not, opened from tab `opener`'s page (a link
    /// in a new tab): beside it, after the tabs it opened before.
    fn open_tab_from(&mut self, uri: Option<&str>, front: bool, opener: Option<u32>) {
        self.open_tab_with(uri, front, opener, None);
    }

    /// As open_tab_from; with `given`, the tab's history kept at the last
    /// session's end, given back in place of a plain load of `uri`.
    fn open_tab_with(&mut self, uri: Option<&str>, front: bool, opener: Option<u32>, given: Option<&[u8]>) {
        // A full window says so (the server keeps a region for each tab, up
        // to 256 a window), rather than a tab that never shows its page.
        if self.tabs.len() >= MAX_TABS {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == self.front) {
                t.warning = Some((
                    format!("This window holds {MAX_TABS} tabs. Close some, or open a new window."),
                    std::time::Instant::now(),
                ));
            }
            return;
        }
        let web = Navigate::tab_web(self.prefs.page_color_site);
        let id = self.next_id;
        self.next_id += 1;
        let waiting = uri.map(|u| network::Waiting::new(u, network::now()));
        match uri {
            Some(u) => {
                match given {
                    Some(state) => web.restore_state(state, u),
                    None => web.load(u),
                }
                if front {
                    self.address = u.to_string();
                }
            }
            None => {
                // Nothing loaded: the start page is drawn in the page's place,
                // with what Protection blocked lately.
                web.blocked_report();
                web.trails("");
                web.watches();
                self.just_on = false;
                self.renaming = None;
                self.trail_query.clear();
                self.address.clear();
                // The keyboard to the address field, for what to open.
                web.take_keys(false);
                self.to_address = true;
            }
        }
        if front {
            self.typing = uri.is_none();
            self.panel = false;
            self.site_panel = false;
            self.downloads_panel = false;
            self.editing = None;
        }
        let at = opener.map_or(self.tabs.len(), |o| {
            let tabs: Vec<(u32, Option<u32>)> = self.tabs.iter().map(|t| (t.id, t.opener)).collect();
            vergence_browser::place_opened(&tabs, o)
        });
        self.tabs.insert(
            at,
            Tab {
                id,
                opener,
                web,
                inset: Cell::new(0.0),
                asks: Vec::new(),
                unplayable: None,
                unplayable_closed: false,
                note: None,
                picking: None,
                warning: None,
                start: uri.is_none(),
                zoomed: Cell::new((1.0, false)),
                opened: Vec::new(),
                dialog_times: Vec::new(),
                dialogs_stopped: std::rc::Rc::new(Cell::new(false)),
                downloads: Vec::new(),
                refused: None,
                wanted: Vec::new(),
                sources: Vec::new(),
                page_host: String::new(),
                shown: Cell::new(None),
                back_since: Cell::new(None),
                asking_unload: Cell::new(None),
                asked_unload: Cell::new(None),
                kept_since: Cell::new(None),
                seen: Cell::new(false),
                over_memory: false,
                known: (uri.unwrap_or_default().to_string(), String::new()),
                saving: Vec::new(),
                // Given back: kept as it is until the page says anew.
                state: given.map(<[u8]>::to_vec).unwrap_or_default(),
                picturing: Vec::new(),
                picture: Vec::new(),
                showing: None,
                unloaded: None,
                born: std::time::Instant::now(),
                resting: false,
                waiting,
                from_start: false,
                start_ahead: false,
                left_start: false,
                arriving: None,
            },
        );
        if front {
            self.front = id;
        }
    }

    /// The window fullscreen for the front page, the page alone in it; or back.
    fn set_fullscreen(&mut self, on: bool, window: &mut Window) {
        if self.fullscreen != on {
            self.fullscreen = on;
            self.panel = false;
            self.site_panel = false;
            self.downloads_panel = false;
            self.editing = None;
            if on {
                self.fullscreen_tab = self.front;
                self.fullscreen_at = Some(std::time::Instant::now());
                window.wake_after(timer::NOTICE, FULLSCREEN_NOTICE);
            }
            window.set_fullscreen(on);
        }
    }

    /// Fullscreen is the front page's alone: left when that tab goes or
    /// another takes the front (the window would otherwise stay fullscreen,
    /// with no toolbar, over another page).
    fn check_fullscreen(&mut self, window: &mut Window) {
        if self.fullscreen && self.front != self.fullscreen_tab {
            if let Some(t) = self.tabs.iter().find(|t| t.id == self.fullscreen_tab) {
                t.web.leave_fullscreen();
            }
            self.set_fullscreen(false, window);
        }
    }

    fn front_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == self.front)
    }

    /// Closes tab `id` (its page goes with its region); the window when it
    /// was the last.
    fn close_tab(&mut self, id: u32, window: &mut Window) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        // The last tab closes the window: asked first if that ends downloads.
        if self.tabs.len() == 1 && self.ask_to_stop(window) {
            return;
        }
        let gone = self.tabs.remove(i);
        if self.finding.as_ref().is_some_and(|f| f.tab == id) {
            self.finding = None;
        }
        self.remember_closed(gone);
        if self.tabs.is_empty() {
            window.close();
            return;
        }
        if self.front == id {
            let next = &self.tabs[i.min(self.tabs.len() - 1)];
            next.web.take_keys(true);
            self.front = next.id;
            self.show_front_address();
        }
    }

    /// Find in Page (Ctrl+F): its bar over the front page, its field with
    /// the keyboard. Asked again with the bar there, the field takes the
    /// keyboard again. The start page has nothing to find in.
    fn find_open(&mut self) {
        let Some((id, web)) = self.front_tab().filter(|t| !t.start).map(|t| (t.id, t.web.clone())) else { return };
        // Open on another tab: that one's is done with.
        if self.finding.as_ref().is_some_and(|f| f.tab != id) {
            self.find_close();
        }
        web.take_keys(false);
        match &mut self.finding {
            Some(f) => f.turn += 1,
            None => self.finding = Some(Finding { tab: id, text: String::new(), case: false, matches: None, turn: 1 }),
        }
    }

    /// The bar closed: the page's marks go, and the keyboard is the page's again.
    fn find_close(&mut self) {
        let Some(f) = self.finding.take() else { return };
        let front = self.front;
        if let Some(t) = self.tabs.iter().find(|t| t.id == f.tab) {
            t.web.find("", false, false);
            if t.id == front {
                t.web.take_keys(!t.start);
            }
        }
    }

    /// What is looked for, asked of the page afresh (new words, or capitals
    /// told apart or not): the page answers with how many it found.
    fn find_again(&mut self) {
        let Some(f) = &mut self.finding else { return };
        f.matches = None;
        let (tab, text, case) = (f.tab, f.text.clone(), f.case);
        if let Some(t) = self.tabs.iter().find(|t| t.id == tab) {
            // Ended first: the same words asked again are the next match,
            // not a new search.
            t.web.find("", false, false);
            if !text.is_empty() {
                t.web.find(&text, case, false);
            }
        }
    }

    /// The next match, or the one before.
    fn find_step(&mut self, backwards: bool) {
        let Some(f) = self.finding.as_ref().filter(|f| !f.text.is_empty()) else { return };
        if let Some(t) = self.tabs.iter().find(|t| t.id == f.tab) {
            t.web.find(&f.text, f.case, backwards);
        }
    }

    /// A tab that was closed, kept for Reopen Closed Tab: the last
    /// [`CLOSED_KEPT`], those that showed a page.
    fn remember_closed(&mut self, t: Tab) {
        let uri = t.unloaded.as_ref().map_or_else(|| t.web.facts().uri, |(u, _)| u.clone());
        if t.start || uri.is_empty() || uri == "about:blank" {
            return;
        }
        self.closed.push((uri, t.state));
        if self.closed.len() > CLOSED_KEPT {
            self.closed.remove(0);
        }
    }

    /// The tab closed last comes back, in front, with its Back and Forward
    /// where they were kept.
    fn reopen_tab(&mut self) {
        let Some((uri, state)) = self.closed.pop() else { return };
        self.open_tab_with(Some(&uri), true, None, (!state.is_empty()).then_some(state.as_slice()));
    }

    /// The downloads' panel opened or closed (its button, Ctrl+J).
    fn toggle_downloads(&mut self) {
        let just_closed = std::time::Duration::from_millis(300);
        if !self.downloads_panel && self.downloads_closed_at.take().is_some_and(|at| at.elapsed() < just_closed) {
            return;
        }
        self.close_editor(true);
        self.site_panel = false;
        self.panel = false;
        self.downloads_panel = !self.downloads_panel;
        if self.downloads_panel {
            // Opened by its key before any download: the button shows from now on.
            self.downloads_shown = true;
            // Looked at: here now, and in every window (the service's list).
            for d in &mut self.downloads {
                d.seen |= d.state != DownloadState::Running;
            }
            if let Some(t) = self.front_tab() {
                t.web.downloads_seen();
            }
        }
        // The keyboard to the window while the panel is open (Escape closes
        // it), and back to the page after (the address field on the start page).
        let open = self.downloads_panel;
        if let Some(t) = self.front_tab() {
            t.web.take_keys(!open && !t.start);
            if !open {
                self.to_address = t.start;
            }
        }
    }

    /// A program started on a path; that it could not be is said on the
    /// front tab.
    fn start_program(&mut self, program: &str, name: &str, path: &str) {
        if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
            let front = self.front;
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) {
                t.warning = Some((vergence_widgets::words::not_started(name, &e), std::time::Instant::now()));
            }
        }
    }

    /// This window closing would end downloads (some still come, with no
    /// other Navigate window open to keep them coming, on a desktop that does
    /// not list them itself): the person is asked first. True: asked, and the window stays for the answer
    /// (woken() takes it). A session that is ending does not ask.
    fn ask_to_stop(&mut self, window: &mut Window) -> bool {
        let coming = self.downloads.iter().filter(|d| d.state == DownloadState::Running).count();
        if coming == 0 || self.downloads_others || self.close_ok || vergence_widgets::session::ending(self.ending) {
            return false;
        }
        if self.close_asking {
            return true;
        }
        self.close_asking = true;
        let (said, waker) = (self.close_said.clone(), self.link.borrow().browser.clone());
        let (words, detail, go) = if coming == 1 {
            (
                "1 download is still coming".to_string(),
                "Closing Navigate stops it. It can be tried again from the Downloads panel.",
                "Stop and Close",
            )
        } else {
            (
                format!("{coming} downloads are still coming"),
                "Closing Navigate stops them. They can be tried again from the Downloads panel.",
                "Stop and Close",
            )
        };
        let ask = vergence_widgets::ask::Ask::new(APP_ID, &words, detail, go, "Keep Navigate Open").answer(move |s| {
            said.set(Some(s));
            if let Some(w) = &waker {
                w.wake();
            }
        });
        window.open_window(vergence_widgets::window(ask));
        true
    }

    /// A download of the list, by its number.
    fn download(&self, id: u32) -> Option<DownloadInfo> {
        self.downloads.iter().find(|d| d.id == id).cloned()
    }

    /// A download's button in the panel: canceled while it comes, shown in
    /// Files once saved, asked for again when it did not come (or its file
    /// is gone).
    fn download_act(&mut self, id: u32) {
        let Some(e) = self.download(id) else { return };
        match e.state {
            // Whichever tab or window began it: the list is the service's.
            DownloadState::Running => {
                if let Some(t) = self.front_tab() {
                    t.web.cancel_download(id);
                }
            }
            DownloadState::Done if std::path::Path::new(&e.path).exists() => {
                self.downloads_panel = false;
                self.start_program("vergence-files", "FileView", &e.path);
            }
            _ => {
                if e.uri.is_empty() {
                    return;
                }
                // Asked for again, in the row's place.
                if let Some(t) = self.front_tab() {
                    t.web.download(&e.uri);
                    t.web.remove_download(id);
                }
            }
        }
    }

    /// A saved download opened by its own app. A program is shown in FileView
    /// instead: nothing warns before one is run yet, so the panel runs none.
    fn download_open(&mut self, id: u32) {
        let Some(e) = self.download(id) else { return };
        if e.state != DownloadState::Done || !std::path::Path::new(&e.path).exists() {
            return;
        }
        self.downloads_panel = false;
        if vergence_types::origin::is_program(&downloads::name(&e)) {
            self.start_program("vergence-files", "FileView", &e.path);
        } else {
            self.start_program("vergence-open", "The app for this file", &e.path);
        }
    }

    /// A download one of this window's tabs heard the end of (one window
    /// hears it, so one tells): told by a notification when Navigate is not
    /// in front, or it took long enough that the person has likely looked
    /// away.
    fn download_ended(&mut self, id: u32) {
        let Some(e) = self.download(id) else { return };
        if self.focused && e.ended.saturating_sub(e.began) < NOTIFY_AFTER {
            return;
        }
        let name = downloads::name(&e);
        match e.state {
            DownloadState::Done => {
                notify::send("Download finished", &name, &e.path, !vergence_types::origin::is_program(&name));
            }
            DownloadState::Failed if e.why.is_empty() => notify::send("Download failed", &name, "", false),
            DownloadState::Failed => notify::send("Download failed", &format!("{name}: {}", e.why), "", false),
            _ => {}
        }
    }

    /// What the Bookmarks & History window asked, done or sent on the front
    /// tab's view; what the web service told, shown in that window.
    fn library_link(&mut self) {
        let asks = std::mem::take(&mut self.library.borrow_mut().asks);
        for a in asks {
            match a {
                library::Ask::Open(uri) => self.open_here(&uri),
                library::Ask::OpenTab(uri) => self.open_tab(Some(&uri)),
                a => {
                    let Some(t) = self.front_tab() else { continue };
                    match a {
                        library::Ask::Edit(id, name, uri) => t.web.edit_bookmark(id, &name, &uri),
                        library::Ask::Move(id, folder, index) => t.web.move_bookmark(id, folder, index),
                        library::Ask::Keep(folder, index, name, uri) => {
                            t.web.add_bookmark_at(folder, index, &name, &uri)
                        }
                        library::Ask::Remove(id) => t.web.remove_bookmark(id),
                        library::Ask::NewFolder(parent, name) => t.web.new_folder(parent, &name),
                        library::Ask::Bookmark(name, uri) => t.web.add_bookmark(0, &name, &uri),
                        library::Ask::Import(path) => t.web.import_bookmarks(&path),
                        library::Ask::History(q) => t.web.history(&q),
                        library::Ask::MoreHistory => t.web.more_history(),
                        library::Ask::RemovePage(uri) => t.web.remove_page(&uri),
                        library::Ask::ForgetSite(site) => t.web.forget_site(&site),
                        library::Ask::Bookmarks => t.web.bookmarks(),
                        library::Ask::Open(_) | library::Ask::OpenTab(_) => {}
                    }
                }
            }
        }
        if !self.library.borrow().open {
            return;
        }
        let facts = self.front_tab().map(|t| t.web.facts());
        let Some(f) = facts else { return };
        let mut l = self.library.borrow_mut();
        let mut told = false;
        if f.bookmarks.is_some() && f.bookmarks != l.bookmarks {
            l.bookmarks = f.bookmarks;
            told = true;
        }
        if f.history.is_some() && f.history != l.history {
            l.history = f.history;
            told = true;
        }
        if f.imported.is_some() && f.imported != l.imported {
            l.imported = f.imported;
            told = true;
        }
        if told && let Some(w) = &l.library {
            w.wake();
        }
    }

    /// What the settings window asked, sent on the front tab's view; what
    /// the web service told, shown in the settings window.
    fn settings_link(&mut self) {
        let mut asks = std::mem::take(&mut self.link.borrow_mut().asks);
        // Zoom's are Navigate's own.
        let mut zooms_changed = false;
        asks.retain(|a| match a {
            settings::Ask::ZoomTextOnly(on) => {
                self.zooms.text_only = *on;
                zooms_changed = true;
                false
            }
            settings::Ask::ResetZooms => {
                self.zooms.sites.clear();
                zooms_changed = true;
                false
            }
            settings::Ask::PageColor(_)
            | settings::Ask::PageColorLevel(_)
            | settings::Ask::PageColorTransition(_)
            | settings::Ask::PageColorSite(_) => {
                match a {
                    settings::Ask::PageColor(on) => self.prefs.page_color = *on,
                    settings::Ask::PageColorLevel(n) => self.prefs.page_color_level = (*n).min(100),
                    settings::Ask::PageColorTransition(i) => {
                        self.prefs.page_color_transition = (*i).min(vergence_browser::MOOD_TRANSITIONS.len() - 1)
                    }
                    settings::Ask::PageColorSite(on) => {
                        self.prefs.page_color_site = *on;
                        for t in &self.tabs {
                            t.web.set_site_color(*on);
                        }
                    }
                    _ => {}
                }
                if let Some(p) = prefs_path() {
                    let _ = vergence_widgets::session::write_private(&p, &self.prefs.text());
                }
                let mut l = self.link.borrow_mut();
                (l.page_color, l.page_color_level, l.page_color_transition, l.page_color_site) = (
                    self.prefs.page_color,
                    self.prefs.page_color_level,
                    self.prefs.page_color_transition,
                    self.prefs.page_color_site,
                );
                if let Some(w) = &l.settings {
                    w.wake();
                }
                false
            }
            settings::Ask::PagesFollow(on) => {
                self.prefs.pages_follow = *on;
                if let Some(p) = prefs_path() {
                    let _ = vergence_widgets::session::write_private(&p, &self.prefs.text());
                }
                let mut l = self.link.borrow_mut();
                l.pages_follow = *on;
                if let Some(w) = &l.settings {
                    w.wake();
                }
                drop(l);
                // The web service told at once (the view, for what changes
                // later: the desktop's style, a new tab).
                let pages = (self.theme().dark && *on, self.tabs.len());
                if let Some(t) = self.front_tab() {
                    t.web.set_pages_dark(pages.0);
                    self.pages_told.set(Some(pages));
                }
                false
            }
            settings::Ask::TrailsShown(n) => {
                self.prefs.trails_shown = (*n).clamp(1, 50);
                self.all_trails = false;
                self.save_prefs();
                let mut l = self.link.borrow_mut();
                l.trails_shown = self.prefs.trails_shown;
                if let Some(w) = &l.settings {
                    w.wake();
                }
                false
            }
            settings::Ask::BookmarksBar(m) => {
                self.prefs.bookmarks_bar = *m;
                if let Some(p) = prefs_path() {
                    let _ = vergence_widgets::session::write_private(&p, &self.prefs.text());
                }
                let mut l = self.link.borrow_mut();
                l.bookmarks_bar = *m;
                if let Some(w) = &l.settings {
                    w.wake();
                }
                false
            }
            _ => true,
        });
        if zooms_changed {
            self.keep_zooms();
        }
        if let Some(t) = self.front_tab() {
            for a in asks {
                match a {
                    settings::Ask::Protect(on) => t.web.set_protection(on),
                    settings::Ask::UpdateLists => t.web.update_lists(),
                    settings::Ask::Site(site, on) => t.web.set_site_protection(&site, on),
                    settings::Ask::AddList(address) => t.web.add_list("", &address),
                    settings::Ask::RemoveList(address) => t.web.remove_list(&address),
                    settings::Ask::MyFilters => t.web.my_filters(),
                    settings::Ask::SetMyFilters(text) => t.web.set_my_filters(&text),
                    settings::Ask::Extra(name, on) => t.web.set_extra(&name, on),
                    settings::Ask::SiteData(site, keep) => t.web.set_site_data(&site, keep),
                    settings::Ask::DataDefault(keep) => t.web.set_data_default(keep),
                    settings::Ask::ForgetPermission(site, kind) => t.web.forget_permission(&site, &kind),
                    settings::Ask::Autoplay(site, allow) => t.web.set_site_autoplay(&site, allow),
                    settings::Ask::ForgetCertificate(host) => t.web.forget_certificate(&host),
                    settings::Ask::HistoryDays(days) => t.web.set_history_days(days),
                    settings::Ask::ClearHistory(since, keep_named) => t.web.clear_history(since, keep_named),
                    settings::Ask::HistoryStatus => t.web.history(""),
                    settings::Ask::ZoomTextOnly(_)
                    | settings::Ask::ResetZooms
                    | settings::Ask::BookmarksBar(_)
                    | settings::Ask::PageColor(_)
                    | settings::Ask::PageColorLevel(_)
                    | settings::Ask::PageColorTransition(_)
                    | settings::Ask::PageColorSite(_)
                    | settings::Ask::PagesFollow(_)
                    | settings::Ask::TrailsShown(_) => {}
                }
            }
        }
        let site_data = self
            .front_tab()
            .and_then(|t| t.web.facts().site_data)
            .or_else(|| self.tabs.iter().find_map(|t| t.web.facts().site_data));
        {
            let mut l = self.link.borrow_mut();
            if site_data.is_some() && site_data != l.site_data {
                l.site_data = site_data;
                if let Some(w) = &l.settings {
                    w.wake();
                }
            }
        }
        // How long history is kept, as the service last told it.
        let days = self.front_tab().and_then(|t| t.web.facts().history.map(|h| h.days));
        {
            let mut l = self.link.borrow_mut();
            if days.is_some() && days != l.history_days {
                l.history_days = days;
                if let Some(w) = &l.settings {
                    w.wake();
                }
            }
        }
        let told = self
            .front_tab()
            .and_then(|t| t.web.facts().protection)
            .or_else(|| self.tabs.iter().find_map(|t| t.web.facts().protection));
        let mut l = self.link.borrow_mut();
        if told.is_some() && told != l.protection {
            l.protection = told;
            if let Some(w) = &l.settings {
                w.wake();
            }
        }
    }

    /// Each tab's page at its site's zoom (told only when it differs from
    /// what the page was last given).
    fn apply_zooms(&self) {
        for t in &self.tabs {
            let want = (self.zooms.of(&zoom_key(&t.web.facts())), self.zooms.text_only);
            if t.zoomed.get() != want {
                t.zoomed.set(want);
                t.web.zoom(want.0, want.1);
            }
        }
    }

    /// The zooms kept for the next start, the pages following them, the
    /// settings window told.
    fn keep_zooms(&mut self) {
        if let Some(p) = zoom_path() {
            let _ = vergence_widgets::session::write_private(&p, &self.zooms.text());
        }
        self.apply_zooms();
        let mut l = self.link.borrow_mut();
        (l.zoom_text_only, l.zoomed_sites) = (self.zooms.text_only, self.zooms.sites.len());
        if let Some(w) = &l.settings {
            w.wake();
        }
    }

    /// A step of a trackpad's pinch: the front page goes a zoom step each
    /// time the fingers have spread or closed far enough since the last.
    fn pinch(&mut self, scale: f32, phase: vergence_ui::GesturePhase) -> bool {
        match phase {
            vergence_ui::GesturePhase::Begin => self.pinch = Some(scale),
            vergence_ui::GesturePhase::Update => {
                let Some(from) = self.pinch else { return false };
                let Some(up) = vergence_browser::pinch_step(from, scale) else { return false };
                self.pinch = Some(scale);
                self.zoom_front(Some(up));
            }
            _ => self.pinch = None,
        }
        true
    }

    /// The front page zoomed a step in or out, or (None) back to its size;
    /// kept for its site.
    fn zoom_front(&mut self, up: Option<bool>) {
        let Some(t) = self.front_tab().filter(|t| !t.start) else { return };
        let key = zoom_key(&t.web.facts());
        let now = t.zoomed.get().0;
        let level = up.map_or(1.0, |up| vergence_browser::zoom_step(now, up));
        if key.is_empty() {
            t.zoomed.set((level, self.zooms.text_only));
            t.web.zoom(level, self.zooms.text_only);
            return;
        }
        self.zooms.set(&key, level);
        self.keep_zooms();
    }

    /// The front tab leaves its start page: the changes it showed were
    /// looked at.
    fn leave_start(&self) {
        if let Some(t) = self.front_tab().filter(|t| t.start)
            && t.web.facts().watches.is_some_and(|w| w.iter().any(|w| !w.seen))
        {
            t.web.seen_watches();
        }
    }

    /// A hint's count goes up, kept for every window and the next start
    /// (read again first: another window may have counted meanwhile). Kept
    /// no further once both hints are gone.
    fn count_hint(&mut self, count: impl Fn(&mut Hints)) {
        let Some(path) = hints_path() else { return };
        let mut h = std::fs::read_to_string(&path).map_or(self.hints, |t| Hints::parse(&t));
        if !h.search_hint() && !h.shield_arrow() {
            self.hints = h;
            return;
        }
        count(&mut h);
        self.hints = h;
        let _ = vergence_widgets::session::write_private(&path, &h.text());
    }

    fn show_front_address(&mut self) {
        self.address = self
            .front_tab()
            .map(|t| t.unloaded.as_ref().map(|(uri, _)| uri.clone()).unwrap_or_else(|| t.web.facts().uri))
            .unwrap_or_default();
        self.typing = false;
    }

    fn tab_title(t: &Tab) -> String {
        if let Some((uri, title)) = &t.unloaded {
            return if title.is_empty() { uri.clone() } else { title.clone() };
        }
        let f = t.web.facts();
        if !f.title.is_empty() {
            f.title
        } else if !t.known.1.is_empty() && (f.uri.is_empty() || f.uri == t.known.0) {
            // Coming again (let go of, or reloading): the title it had.
            t.known.1.clone()
        } else if !f.uri.is_empty() && f.uri != "about:blank" {
            f.uri
        } else {
            "New Tab".into()
        }
    }
}

/// Navigate's toolbar: the shared toolbar's look, larger (the address is
/// read and typed all day): the strip's height below the bar, a tool's
/// square, its icon, the address field's height.
const BAR_H: f32 = 48.0;
const TOOL: f32 = 36.0;
const ICON: f32 = 20.0;
const FIELD_H: f32 = 34.0;

/// A tool of Navigate's toolbar (toolbar::tool, larger).
fn tool(which: Icon, name: &str, on: Option<Msg>) -> Element<Msg> {
    let b = vergence_widgets::button(toolbar::icon(which, ICON, on.is_none()))
        .look(vergence_widgets::ButtonLook::Plain)
        .padding(Padding::all(0.0))
        .width(Length::Fixed(TOOL))
        .height(Length::Fixed(TOOL))
        .name(name);
    match on {
        Some(m) => b.on_press(m),
        None => b,
    }
}

/// Protection's panel, as wide as this.
const PANEL_W: f32 = 320.0;

/// The most hosts of a kind the panel lists.
const PANEL_HOSTS: usize = 8;

/// A host in the panel's lists, and what is said of it at the right.
fn host_line(host: &str, said: &str, t: &Theme) -> Element<Msg> {
    row(vec![
        label(host.to_string()).size(t.text_size - 1.0).elide().width(Length::FILL),
        label(said.to_string()).size(t.text_size - 1.0).color(t.dim),
    ])
    .spacing(10.0)
    .width(Length::FILL)
}

/// Protection's panel, opened from the shield over the page: Protection for
/// every site (off until turned on: its lists are fetched then), and for the
/// site the front tab shows.
fn protection_panel(facts: &vergence_widgets::Facts, t: &Theme) -> Element<Msg> {
    let p = facts.protection.as_ref();
    let on = p.is_some_and(|p| p.on);
    let note = |s: String| label(s).size(t.text_size - 1.0).color(t.dim).wrap().width(Length::FILL);
    let mut lines = vec![
        row(vec![
            label("Protection").weight(600),
            space().width(Length::FILL),
            vergence_widgets::switch(on, Msg::Protect).name("Protection for every site"),
        ])
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL),
    ];
    let state = settings::protection_words(p);
    lines.push(note(state));
    if let Some(p) = p.filter(|p| !p.error.is_empty()) {
        lines.push(note(format!("The last update failed: {}", p.error)));
    }
    if on && !facts.site.is_empty() {
        lines.push(vergence_widgets::rule());
        lines.push(
            row(vec![
                label(facts.site.clone()).weight(600).elide().width(Length::FILL),
                vergence_widgets::switch(facts.protected, {
                    let site = facts.site.clone();
                    move |on| Msg::ProtectSite(site.clone(), on)
                })
                .name("Protection on this site"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        lines.push(note(if !facts.protected {
            "Off for this site: it is shown whole, ads and all.".into()
        } else if facts.blocked == 0 {
            "On for this site: its ads and trackers are blocked.".into()
        } else {
            let loads = if facts.blocked == 1 { "ad or tracker" } else { "ads and trackers" };
            format!("On for this site: {} {loads} blocked on this page.", thousands(facts.blocked))
        }));
        // Where they were asked of, those most blocked first: a site that
        // misbehaves can be traced to what was kept from it.
        if facts.protected {
            for (host, n) in facts.blocked_hosts.iter().take(PANEL_HOSTS) {
                lines.push(host_line(host, &thousands(*n), t));
            }
            if facts.blocked_hosts.len() > PANEL_HOSTS {
                lines.push(note(format!("and {} more", thousands((facts.blocked_hosts.len() - PANEL_HOSTS) as u32))));
            }
        }
    }
    // Hosts that never answered, left out so the page could go on: whether
    // or not Protection is on (it had no part in it).
    if !facts.left_out.is_empty() {
        lines.push(vergence_widgets::rule());
        lines.push(label("Not answering").weight(600));
        lines.push(note("Left out of this page so it could go on. Tried again in ten minutes.".into()));
        for host in facts.left_out.iter().take(PANEL_HOSTS) {
            lines.push(host_line(host, "", t));
        }
    }
    // The site's cookies and data, and its remembered permissions: whether or
    // not Protection is on.
    if !facts.site.is_empty() {
        if !on {
            lines.push(vergence_widgets::rule());
            lines.push(label(facts.site.clone()).weight(600).elide().width(Length::FILL));
        }
        lines.push(label("Cookies and site data").weight(600));
        for keep in [Keep::Keep, Keep::UntilQuit, Keep::Forget] {
            let words = settings::keep_words(keep);
            lines.push(
                vergence_widgets::radio(facts.keep == keep, words)
                    .name(words)
                    .on_press(Msg::KeepData(facts.site.clone(), keep)),
            );
        }
        lines.push(
            row(vec![
                note("Sign-ins and preferences go with them.".into()),
                vergence_widgets::button(label("Forget Now"))
                    .name("Forget this site's data now")
                    .on_press(Msg::ForgetSite(facts.site.clone())),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        lines.push(
            row(vec![
                label("Play sound by itself").width(Length::FILL),
                vergence_widgets::switch(facts.autoplay, {
                    let site = facts.site.clone();
                    move |on| Msg::Autoplay(site.clone(), on)
                })
                .name("Play sound by itself"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        if !facts.permissions.is_empty() {
            lines.push(label("Permissions").weight(600));
            for (kind, allow) in &facts.permissions {
                let name = settings::permission_name(kind);
                lines.push(
                    row(vec![
                        label(format!("{name}: {}", if *allow { "allowed" } else { "blocked" }))
                            .elide()
                            .width(Length::FILL),
                        vergence_widgets::button(label("Forget"))
                            .name(format!("Forget the {} answer", name.to_lowercase()))
                            .on_press(Msg::ForgetPermission(facts.site.clone(), kind.clone())),
                    ])
                    .spacing(10.0)
                    .align(vergence_widgets::Align::Center)
                    .width(Length::FILL),
                );
            }
        }
    }
    // The lists, My Filters and the sites it is off for are in Settings.
    let mut foot = vec![
        vergence_widgets::button(label("Protection Settings…"))
            .name("Protection Settings")
            .on_press(Msg::ProtectionSettings),
        space().width(Length::FILL),
    ];
    if on {
        let busy = p.is_some_and(|p| p.state != ProtectionState::Ready);
        let b = vergence_widgets::button(label("Update Lists")).name("Update Lists");
        foot.push(if busy { b } else { b.on_press(Msg::UpdateLists) });
    }
    lines.push(row(foot).spacing(10.0).width(Length::FILL));
    panel(column(lines).spacing(10.0).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::all(14.0))
        .width(Length::Fixed(PANEL_W))
        .name("Protection panel")
        .over_pages()
}

/// The note under the toolbar: what was said of watching the page.
fn note_bar(tab: u32, words: String, t: &Theme) -> Element<Msg> {
    panel(
        row(vec![
            label(words).wrap().width(Length::FILL),
            vergence_widgets::button(label("Close")).name("Close the watch note").on_press(Msg::CloseNote(tab)),
        ])
        .spacing(10.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL),
    )
    .color(t.card)
    .edge(t.line, 1.0)
    .radius(10.0)
    .padding(Padding::hv(8.0, 14.0))
    .width(Length::FILL)
    .name("Watch note")
    .over_pages()
}

/// The scale from a page's own units to the window's points: its zoom,
/// unless the zoom grows the text alone.
fn page_scale(tab: &Tab) -> f32 {
    let (level, text_only) = tab.zoomed.get();
    if text_only || !level.is_finite() || level <= 0.0 { 1.0 } else { level as f32 }
}

/// Watch Part of This Page…'s picker over the page: a crosshair, the area
/// dragged out lit and outlined as Super+Shift+4 shows one, then the part
/// found in it outlined in the accent; a bar at its top says what to do, the
/// area's size while dragging, and what was found, with Watch beside it.
fn pick_layer(id: u32, p: Pick, t: &Theme) -> Element<Msg> {
    use vergence_scene::Color;
    use vergence_widgets::{Align, ButtonLook, Over, button};
    let accent = t.accent;
    let shown = p.clone();
    let area = drawing(move |scene, _, r: Rect, _| {
        // A faint veil: the page is being chosen from, not used.
        scene.fill(r, Color::rgba(0, 0, 0, 24));
        if let Some(s) = shown.start {
            let (x, y, w, h) = area_between(s, shown.now);
            let a = Rect::new(r.x + x, r.y + y, w, h);
            scene.fill(a, Color::rgba(255, 255, 255, 40));
            // White on the dark, and a dark line outside it for light pages.
            scene.stroke(Rect::new(a.x - 1.0, a.y - 1.0, a.w + 2.0, a.h + 2.0), 0.0, 1.0, Color::rgba(0, 0, 0, 120));
            scene.stroke(a, 0.0, 1.0, Color::rgba(255, 255, 255, 200));
        } else if let Some(((x, y, w, h), _)) = &shown.found {
            let a = Rect::new(r.x + x - 3.0, r.y + y - 3.0, w + 6.0, h + 6.0);
            scene.fill_rounded(a, 4.0, Color::rgba(accent.r, accent.g, accent.b, 40));
            scene.stroke(a, 4.0, 2.0, accent);
        }
    })
    .part_chooser(|_, _| Over::Outside)
    .on_touch(move |touch| Some(Msg::Pick(id, touch)))
    .name("Area to watch")
    .width(Length::FILL)
    .height(Length::FILL)
    .over_pages();
    let words = match (&p.start, &p.found, &p.error) {
        (Some(s), ..) => {
            let (_, _, w, h) = area_between(*s, p.now);
            format!("{w:.0} × {h:.0}")
        }
        (None, Some((_, part)), _) => format!("Watch \u{201c}{part}\u{201d}?"),
        (None, None, Some(e)) => {
            let mut c = e.chars();
            let first = c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default();
            format!("{first}{}. Drag around another part.", c.as_str())
        }
        _ if p.asked.is_some() => "Finding what is there…".to_string(),
        _ => "Drag around the part of the page to watch, or click it.".to_string(),
    };
    let mut items = vec![label(words).wrap().width(Length::FILL)];
    if p.start.is_none() && p.found.is_some() {
        items.push(button(label("Watch")).look(ButtonLook::Accent).on_press(Msg::PickWatch(id)));
        items.push(button(label("Choose Again")).on_press(Msg::PickAgain(id)));
    }
    items.push(button(label("Cancel")).on_press(Msg::PickCancel(id)));
    let bar = panel(row(items).spacing(10.0).align(Align::Center).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::hv(8.0, 14.0))
        .width(Length::Fixed(560.0))
        .name("Watch part of this page")
        .over_pages();
    let top = row(vec![space().width(Length::FILL), bar, space().width(Length::FILL)])
        .padding(Padding { top: 10.0, bottom: 0.0, left: 10.0, right: 10.0 })
        .width(Length::FILL);
    stack(vec![area, column(vec![top, space().height(Length::FILL)]).width(Length::FILL).height(Length::FILL)])
        .width(Length::FILL)
        .height(Length::FILL)
}

/// What a page asks for, as the permission bar's question names it.
fn permission_noun(kind: &str) -> &'static str {
    match kind {
        "geolocation" => "your location",
        "notifications" => "notifications",
        "camera" => "your camera",
        "microphone" => "your microphone",
        "screen" => "seeing your screen",
        "clipboard" => "reading your clipboard",
        _ => "a part of this computer",
    }
}

/// A permission a page asked for, waiting: its number, kind, origin, when.
struct Ask {
    id: u32,
    kind: String,
    origin: String,
    at: std::time::Instant,
}

/// The bar under the toolbar for a tab's first permission request: who asks,
/// for what, and the two answers (remembered for the site).
/// How long a permission bar waits before Allow takes a click: a page can
/// raise the bar under a click it asked for (a double-click on a button).
const ALLOW_AFTER: std::time::Duration = std::time::Duration::from_millis(600);

fn permission_bar(tab: u32, ask: &Ask, t: &Theme) -> Element<Msg> {
    let Ask { id: ask, kind, origin, at } = ask;
    let who = vergence_browser::host_of(origin);
    let who = if who.is_empty() { "This page".to_string() } else { who };
    // What is asked first, then the site whole on its own (a long host cut at
    // its end hid both the real domain and the request).
    let allow = vergence_widgets::button(label("Allow")).look(vergence_widgets::ButtonLook::Accent).name("Allow");
    panel(
        row(vec![
            label(format!("Allow {}?", permission_noun(kind))).weight(600),
            label(who).elide().width(Length::FILL),
            vergence_widgets::button(label("Don't Allow")).name("Don't Allow").on_press(Msg::Permit(tab, *ask, false)),
            if at.elapsed() >= ALLOW_AFTER { allow.on_press(Msg::Permit(tab, *ask, true)) } else { allow },
        ])
        .spacing(10.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL),
    )
    .color(t.card)
    .edge(t.line, 1.0)
    .radius(10.0)
    .padding(Padding::hv(8.0, 14.0))
    .width(Length::FILL)
    .name("Permission request")
    .over_pages()
}

/// Why a page's video or sound cannot play, as far as can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unplayable {
    /// It needs this codec, which the system lacks.
    Codec(&'static str),
    /// Its format plays here: the file itself is at fault.
    Damaged,
    /// Neither can be told.
    Unknown,
}

/// The bar saying a page's video or sound cannot play, and what would let it.
fn unplayable_bar(tab: u32, what: Unplayable, t: &Theme) -> Element<Msg> {
    let words = match what {
        Unplayable::Codec(c) => format!(
            "This page's video or sound needs {c}, which this computer cannot play. Your system's codec package \
             (gst-libav on Void) plays it."
        ),
        Unplayable::Damaged => {
            "This page's video or sound could not be played: the file may be damaged, or not what it claims to be."
                .to_string()
        }
        Unplayable::Unknown => "This page's video or sound is in a format this computer has no codec for.".to_string(),
    };
    panel(
        row(vec![
            label(words).wrap().width(Length::FILL),
            vergence_widgets::button(label("Close")).name("Close the codec note").on_press(Msg::CloseUnplayable(tab)),
        ])
        .spacing(10.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL),
    )
    .color(t.card)
    .edge(t.line, 1.0)
    .radius(10.0)
    .padding(Padding::hv(8.0, 14.0))
    .width(Length::FILL)
    .name("Codec note")
    .over_pages()
}

/// Protection's shield, shaded while its panel is open, with how many loads
/// it blocked on the page beside it (none shown at 0, or from a WebKit
/// without our package's patch for counting).
/// The warning shown in place of a page refused for its certificate: what
/// is wrong, Go Back first; Advanced shows the certificate and lets the
/// person accept it for its host.
fn cert_warning(r: &Refused, top: f32, t: &Theme) -> Element<Msg> {
    let dim = |s: String| label(s).color(t.dim).wrap().width(Length::FILL);
    let mut lines = vec![
        label("This site's certificate isn't trusted").size(t.text_size + 7.0).weight(700),
        label(format!("Navigate stopped before showing {}, because its certificate:", r.host))
            .wrap()
            .width(Length::FILL),
    ];
    for p in vergence_browser::certificate_problems(r.problems) {
        lines.push(label(format!("•  {p}")).wrap().width(Length::FILL));
    }
    lines.push(dim("Someone could be pretending to be this site, to read what you send it. A device of your own, \
         such as a router or a server on your network, often has a certificate it made itself."
        .into()));
    lines.push(
        row(vec![
            vergence_widgets::button(label("Go Back"))
                .look(vergence_widgets::ButtonLook::Accent)
                .name("Go Back")
                .on_press(Msg::CertBack),
            vergence_widgets::button(label(if r.advanced { "Hide Details" } else { "Advanced…" }))
                .name("Advanced")
                .on_press(Msg::CertAdvanced),
        ])
        .spacing(10.0),
    );
    if r.advanced {
        lines.push(vergence_widgets::rule());
        let field = |name: &str, value: &str| {
            row(vec![
                label(name.to_string()).color(t.dim).width(Length::Fixed(150.0)),
                label(if value.is_empty() { "\u{2014}".to_string() } else { value.to_string() })
                    .wrap()
                    .width(Length::FILL),
            ])
            .spacing(10.0)
            .width(Length::FILL)
        };
        lines.push(field("Issued to", &r.subject));
        lines.push(field("Issued by", &r.issuer));
        let until = if r.not_after == 0 { String::new() } else { settings::when_words(r.not_after) };
        lines.push(field("Good until", &until));
        // Thirty-two pairs with nowhere to wrap: two lines of sixteen.
        let pairs: Vec<&str> = r.fingerprint.split(':').collect();
        let fp = if pairs.len() > 16 {
            format!("{}\n{}", pairs[..16].join(":"), pairs[16..].join(":"))
        } else {
            r.fingerprint.clone()
        };
        lines.push(field("Fingerprint (SHA-256)", &fp));
        lines.push(dim(format!(
            "Accepting it, Navigate remembers this certificate for {} and shows the site. If the site's \
             certificate ever changes, you're warned again. Accepted certificates are listed in Settings, \
             under Sites.",
            r.host
        )));
        lines.push(
            vergence_widgets::button(label("Accept the Risk and Continue"))
                .name("Accept the Risk and Continue")
                .on_press(Msg::CertAccept),
        );
    }
    let card = panel(column(lines).spacing(14.0).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::all(28.0))
        .max_width(680.0)
        .name("Certificate warning");
    panel(row(vec![space().width(Length::FILL), card, space().width(Length::FILL)]).width(Length::FILL))
        .color(t.page)
        .radius(0.0)
        .padding(Padding { top: top + 40.0, bottom: 0.0, left: 20.0, right: 20.0 })
        .width(Length::FILL)
        .height(Length::FILL)
}

/// A page the star can keep: on the web or a file (as the service keeps
/// only those).
fn bookmarkable(uri: &str) -> bool {
    ["https://", "http://", "file://"].iter().any(|s| uri.starts_with(s))
}

/// The star at the address field's end: filled when the page is bookmarked.
fn star(bookmarked: bool) -> Element<Msg> {
    let which = if bookmarked { Icon::StarFilled } else { Icon::Star };
    vergence_widgets::button(toolbar::icon(which, ICON - 2.0, false))
        .look(vergence_widgets::ButtonLook::Plain)
        .padding(Padding::all(0.0))
        .width(Length::Fixed(TOOL))
        .height(Length::Fixed(TOOL))
        .name(if bookmarked { "Edit This Bookmark" } else { "Bookmark This Page" })
        .value(if bookmarked { "bookmarked" } else { "" })
        .on_press(Msg::Star)
}

/// The star's editor: the bookmark's name, its folder, Remove, Cancel and Done.
fn bookmark_editor(e: &Editing, t: &Theme) -> Element<Msg> {
    let selected = e.folders.iter().position(|(id, _)| *id == e.folder);
    let names = e.folders.iter().map(|(_, n)| n.clone()).collect();
    let caption = |s: &str| label(s.to_string()).size(t.text_size - 1.0).color(t.dim);
    panel(
        column(vec![
            label("Bookmark").weight(600),
            caption("Name"),
            field(e.name.clone(), Msg::BookmarkName).on_submit(Msg::BookmarkDone).name("Name").autofocus(),
            caption("Folder"),
            vergence_widgets::choice(names, selected, Msg::BookmarkFolder).name("Folder").width(Length::FILL),
            row(vec![
                if e.removable {
                    vergence_widgets::button(label("Remove")).name("Remove").on_press(Msg::BookmarkRemove)
                } else {
                    vergence_widgets::button(label("Remove")).name("Remove")
                },
                space().width(Length::FILL),
                // Closed, nothing typed or chosen in it kept (as Escape).
                vergence_widgets::button(label("Cancel")).name("Cancel").on_press(Msg::BookmarkCancel),
                vergence_widgets::button(label("Done"))
                    .look(vergence_widgets::ButtonLook::Accent)
                    .name("Done")
                    .on_press(Msg::BookmarkDone),
            ])
            .spacing(8.0)
            .width(Length::FILL),
        ])
        .spacing(8.0)
        .width(Length::FILL),
    )
    .color(t.card)
    .edge(t.line, 1.0)
    .radius(10.0)
    .padding(Padding::all(14.0))
    .width(Length::Fixed(PANEL_W))
    .name("Bookmark editor")
    .over_pages()
}

/// The downloads' panel: wider than the others, for a name and a button a
/// row; the rows it shows before it scrolls; and how long a download takes
/// (seconds) before its end is told by a notification even with Navigate
/// in front.
const DOWNLOADS_W: f32 = 380.0;
const DOWNLOADS_ROWS: usize = 6;
const NOTIFY_AFTER: u64 = 10;
/// Find in Page, open on a tab: what is looked for, whether capitals are
/// told apart, and how many matches the page said (None: not said yet).
#[derive(Debug, Clone)]
struct Finding {
    tab: u32,
    text: String,
    case: bool,
    matches: Option<u32>,
    /// Counted up each time the bar is asked for: its field takes the
    /// keyboard again (Ctrl+F with the bar already there).
    turn: u64,
}

/// How tall Find in Page's bar is: a strip the window's whole width under
/// the toolbar. Its page is laid out below it while it is open.
const FIND_H: f32 = 40.0;
/// How wide its count is: the field and the keys beside it stay where they
/// are whatever it says.
const FIND_COUNT_W: f32 = 96.0;
/// How wide its field is.
const FIND_FIELD_W: f32 = 320.0;

/// The most matches WebKit counts in a page (vergence-web's find).
const FIND_MOST: u32 = 1000;

/// Find in Page's bar, a strip across the window under the toolbar: the
/// its close at the left, as a tab's and the window's are; in its middle
/// the words, the match before and after, capitals, and how many were found.
fn find_bar(f: &Finding, t: &Theme) -> Element<Msg> {
    let small = |text: &str, m: Msg, on: bool, name: &str| -> Element<Msg> {
        vergence_widgets::button(label(text.to_string()).size(12.0))
            .look(if on { vergence_widgets::ButtonLook::Chosen } else { vergence_widgets::ButtonLook::Plain })
            .padding(Padding::hv(3.0, 8.0))
            .on_press(m)
            .name(name)
    };
    let count = match (f.text.is_empty(), f.matches) {
        (true, _) | (_, None) => String::new(),
        (_, Some(0)) => "Not found".to_string(),
        (_, Some(1)) => "1 found".to_string(),
        (_, Some(n)) if n >= FIND_MOST => format!("{}+ found", thousands(FIND_MOST)),
        (_, Some(n)) => format!("{} found", thousands(n)),
    };
    let strip = panel(
        row(vec![
            // Its close where a tab's and the window's are: at the left.
            toolbar::tool(Icon::Remove, "Close Find", Some(Msg::FindClose)),
            space().width(Length::FILL),
            field(f.text.clone(), Msg::FindTyped)
                .placeholder("Find in page")
                .search()
                .on_submit(Msg::FindNext)
                .key(f.turn)
                .autofocus()
                .width(Length::Fixed(FIND_FIELD_W))
                .name("Find in page"),
            small("‹", Msg::FindPrevious, false, "Previous match"),
            small("›", Msg::FindNext, false, "Next match"),
            small("Aa", Msg::FindCase, f.case, "Match case"),
            label(count).size(12.0).color(t.dim).width(Length::Fixed(FIND_COUNT_W)),
            space().width(Length::FILL),
        ])
        .spacing(4.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL)
        .height(Length::FILL),
    )
    .color(t.card)
    .radius(0.0)
    .padding(Padding::hv(0.0, 10.0))
    .width(Length::FILL)
    .height(Length::Fixed(FIND_H - 1.0));
    let line = panel(space().height(Length::Fixed(1.0)).width(Length::FILL)).color(t.line).radius(0.0);
    panel(column(vec![strip, line]).width(Length::FILL)).radius(0.0).width(Length::FILL).name("Find bar").over_pages()
}

/// How many closed tabs a window keeps for Reopen Closed Tab.
const CLOSED_KEPT: usize = 10;
/// Reopen Closed Tab among a tab's own menu's entries.
const TAB_MENU_REOPEN: u32 = 1;
/// How long Clear History holds the tabs it closed while a download comes.
const LEAVING_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// Now, in seconds since 1970 (as history's times are).
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The downloads' arrow, a vessel (the icons' 16-unit box at `size`
/// points): an outline at rest, filled from its tip up as the downloads
/// come, full when one has finished and has not been looked at. It fills by
/// area, not by height: the head is wide and the shaft thin, and by height
/// the first half would be gone in a moment.
fn draw_vessel(scene: &mut vergence_scene::Scene, r: Rect, size: f32, v: Vessel, t: &Theme) {
    use vergence_scene::Point;
    // The shaft's sides and top, the head's sides where it meets the shaft,
    // the tip, the middle; the tray's line under it.
    const SL: f32 = 5.5;
    const SR: f32 = 10.5;
    const TOP: f32 = 1.4;
    const NECK: f32 = 6.8;
    const HL: f32 = 2.4;
    const HR: f32 = 13.6;
    const TIP: f32 = 12.4;
    const MID: f32 = 8.0;
    const TRAY: f32 = 14.7;
    let k = size / 16.0;
    let (ox, oy) = (r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0);
    let p = |x: f32, y: f32| Point::new(ox + x * k, oy + y * k);
    let w = 1.4f32.max(1.25 * k);
    let level = match v {
        // A download just begun shows at once: never less than a little.
        Vessel::Level(f) => Some((f as f32).clamp(0.08, 1.0)),
        Vessel::Full => Some(1.0),
        _ => None,
    };
    if let Some(f) = level {
        let head = (HR - HL) * (TIP - NECK) / 2.0;
        let shaft = (SR - SL) * (NECK - TOP);
        let area = f * (head + shaft);
        // The level that much area reaches, from the tip up.
        let top = if area <= head {
            TIP - (2.0 * area * (TIP - NECK) / (HR - HL)).sqrt()
        } else {
            NECK - (area - head) / (SR - SL)
        };
        // Filled by strokes across, close enough together to leave no gap
        // at any size, each kept inside the outline.
        let stroke = 1.0 / k;
        let mut y = TIP - stroke / 2.0;
        while y > top {
            let at = y.max(top + stroke / 2.0);
            let half = if at <= NECK { (SR - SL) / 2.0 } else { (HR - HL) / 2.0 * (TIP - at) / (TIP - NECK) };
            let half = half - stroke / 2.0;
            if half > 0.0 {
                scene.line(p(MID - half, at), p(MID + half, at), stroke * k, t.accent);
            }
            y -= stroke / 2.0;
        }
    }
    let ink = match v {
        Vessel::Coming | Vessel::Full => t.accent,
        _ => t.text,
    };
    let outline = [(SL, TOP), (SR, TOP), (SR, NECK), (HR, NECK), (MID, TIP), (HL, NECK), (SL, NECK), (SL, TOP)];
    for pair in outline.windows(2) {
        scene.line(p(pair[0].0, pair[0].1), p(pair[1].0, pair[1].1), w, ink);
    }
    scene.line(p(3.0, TRAY), p(13.0, TRAY), w, ink);
    // One failed and was not looked at: the status color's dot at its
    // corner (the panel says which, in words).
    if v == Vessel::Failed {
        scene.fill_rounded(Rect::new(ox + 10.8 * k, oy + 0.2 * k, 4.6 * k, 4.6 * k), 2.3 * k, t.red);
    }
}

/// The toolbar's downloads button: the indicator and the way into the panel.
fn downloads_button(v: Vessel, open: bool) -> Element<Msg> {
    let art = drawing(move |scene, _, r: Rect, t: &Theme| draw_vessel(scene, r, ICON, v, t))
        .width(Length::Fixed(ICON))
        .height(Length::Fixed(ICON));
    let said = match v {
        Vessel::Empty => String::new(),
        Vessel::Level(f) => format!("downloading {}%", (f * 100.0).round() as u32),
        Vessel::Coming => "downloading".to_string(),
        Vessel::Full => "finished".to_string(),
        Vessel::Failed => "failed".to_string(),
    };
    vergence_widgets::button(art)
        .look(if open { vergence_widgets::ButtonLook::Chosen } else { vergence_widgets::ButtonLook::Plain })
        .padding(Padding::all(0.0))
        .width(Length::Fixed(TOOL))
        .height(Length::Fixed(TOOL))
        .name("Downloads")
        .value(said)
        .on_press(Msg::Downloads)
}

/// One download in the panel: its name and how it stands, pressed to open
/// it once saved; at its right the one thing to do with it now.
fn download_row(e: &DownloadInfo, now: u64, t: &Theme) -> Element<Msg> {
    let name = downloads::name(e);
    let saved = e.state == DownloadState::Done;
    let there = saved && std::path::Path::new(&e.path).exists();
    let words = if saved && !there {
        "Moved or deleted".to_string()
    } else {
        downloads::words(e, now, |at| {
            vergence_widgets::files::when(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at))
        })
    };
    let act = match e.state {
        DownloadState::Running => "Cancel",
        DownloadState::Done if there => "Show in FileView",
        _ => "Try Again",
    };
    let failed = e.state == DownloadState::Failed;
    let mut text = vec![
        label(downloads::middle_cut(&name, 34)).elide().width(Length::FILL),
        label(words.clone())
            .size(t.text_size - 1.0)
            .color(if failed { t.red } else { t.dim })
            .elide()
            .width(Length::FILL),
    ];
    if e.state == DownloadState::Running {
        let far = if e.total > 0 { e.received.min(e.total) as f64 / e.total as f64 } else { e.fraction };
        text.push(vergence_widgets::chart::meter(far, 3.0));
    }
    let main = vergence_widgets::button(column(text).spacing(3.0).width(Length::FILL))
        .look(vergence_widgets::ButtonLook::Plain)
        .padding(Padding::hv(4.0, 6.0))
        .width(Length::FILL)
        .name(name.clone())
        .value(words)
        .on_menu(Msg::DownloadMenu(e.id));
    let main = if there { main.on_press(Msg::DownloadOpen(e.id)) } else { main };
    let b = vergence_widgets::button(label(act)).name(format!("{act}: {name}"));
    // Nothing to ask again for without its address.
    let b = if act == "Try Again" && e.uri.is_empty() { b } else { b.on_press(Msg::DownloadAct(e.id)) };
    row(vec![main, b]).spacing(8.0).align(vergence_widgets::Align::Center).width(Length::FILL)
}

/// The downloads' panel, opened from their button over the page: each
/// download a row, newest first, and at the foot the folder they are in.
fn downloads_panel(list: &[DownloadInfo], t: &Theme) -> Element<Msg> {
    let now = now_secs();
    let mut lines = vec![label("Downloads").weight(600)];
    if list.is_empty() {
        lines.push(label("Nothing downloaded yet.").size(t.text_size - 1.0).color(t.dim));
    } else {
        let rows: Vec<Element<Msg>> = list.iter().map(|e| download_row(e, now, t)).collect();
        let many = rows.len() > DOWNLOADS_ROWS;
        let rows = column(rows).spacing(4.0).width(Length::FILL);
        lines.push(if many {
            vergence_widgets::scroll(rows).width(Length::FILL).height(Length::Fixed(DOWNLOADS_ROWS as f32 * 50.0))
        } else {
            rows
        });
    }
    lines.push(vergence_widgets::rule());
    let clear = vergence_widgets::button(label("Clear List")).name("Clear List");
    lines.push(
        row(vec![
            vergence_widgets::button(label("Open Downloads Folder"))
                .name("Open Downloads Folder")
                .on_press(Msg::DownloadsFolder),
            space().width(Length::FILL),
            // What still comes stays: there is nothing to clear with only that.
            if list.iter().any(|e| e.state != DownloadState::Running) {
                clear.on_press(Msg::DownloadsClear)
            } else {
                clear
            },
        ])
        .spacing(10.0)
        .width(Length::FILL),
    );
    if vergence_widgets::transfers::listed(APP_ID) {
        let all = vergence_widgets::button(label("Show All Transfers")).name("Show All Transfers");
        lines.push(all.on_press(Msg::DownloadsAll));
    }
    panel(column(lines).spacing(10.0).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::all(14.0))
        .width(Length::Fixed(DOWNLOADS_W))
        .name("Downloads panel")
        .over_pages()
}

fn shield(blocked: u32, open: bool) -> Element<Msg> {
    let icon = toolbar::icon(Icon::Shield, ICON, false);
    let (child, width) = if blocked == 0 {
        (icon, Length::Fixed(TOOL))
    } else {
        let n = if blocked > 999 { "999+".to_string() } else { blocked.to_string() };
        (
            row(vec![icon, label(n).size(11.0).weight(600)]).spacing(3.0).align(vergence_widgets::Align::Center),
            Length::Shrink,
        )
    };
    let b = vergence_widgets::button(child)
        .look(if open { vergence_widgets::ButtonLook::Chosen } else { vergence_widgets::ButtonLook::Plain })
        .padding(Padding::hv(0.0, if blocked == 0 { 0.0 } else { 8.0 }))
        .width(width)
        .height(Length::Fixed(TOOL))
        .name("Protection")
        .on_press(Msg::Shield);
    if blocked == 0 { b } else { b.value(format!("{blocked} blocked")) }
}

/// The bookmarks toolbar's height, and the most an item of it takes.
const MARKS_H: f32 = 30.0;
const MARK_W: f32 = 168.0;

/// A bookmark's name as the bookmarks toolbar shows it: its own, else its
/// page's host.
fn mark_name(b: &vergence_protocol::web::BookmarkInfo) -> String {
    if b.name.is_empty() { vergence_browser::host_of(&b.uri) } else { b.name.clone() }
}

/// About how wide an item of the bookmarks toolbar is drawn (its name at the
/// bar's text size, a folder's mark, the button's edges), within MARK_W.
fn mark_width(b: &vergence_protocol::web::BookmarkInfo) -> f32 {
    let chars = mark_name(b).chars().count() as f32 + if b.folder { 2.0 } else { 0.0 };
    (chars * 6.6 + 20.0).min(MARK_W)
}

/// How many of the Toolbar folder's items fit a window `width` wide, the
/// "»" for the rest kept room for when not all do.
fn marks_fitting(list: &vergence_widgets::Bookmarks, width: f32) -> usize {
    let items: Vec<f32> = list.in_folder(BOOKMARKS_TOOLBAR).map(mark_width).collect();
    let room = width - 20.0;
    if items.iter().sum::<f32>() + 4.0 * items.len() as f32 <= room {
        return items.len();
    }
    let mut used = 34.0;
    items
        .iter()
        .take_while(|w| {
            used += *w + 4.0;
            used <= room
        })
        .count()
}

/// About where the bookmarks toolbar's item `id` starts (as laid out by
/// marks_bar; the window's left edge if it isn't on the bar).
fn mark_x(list: &vergence_widgets::Bookmarks, id: u64) -> f32 {
    let mut x = 10.0;
    for b in list.in_folder(BOOKMARKS_TOOLBAR) {
        if b.id == id {
            return x;
        }
        x += mark_width(b) + 4.0;
    }
    0.0
}

/// The bookmarks toolbar: the Toolbar folder's items in a row, a folder's
/// opening as a menu, "»" for those that don't fit.
fn marks_bar(
    list: &vergence_widgets::Bookmarks,
    width: f32,
    ink: Option<vergence_scene::Color>,
    landing: Option<drops::Landing>,
    t: &Theme,
) -> Element<Msg> {
    use vergence_widgets::Edge;
    // On the page's dark tone, the page's light text; else the theme's.
    let ink = ink.unwrap_or(t.text);
    let fits = marks_fitting(list, width);
    let all = list.in_folder(BOOKMARKS_TOOLBAR).count();
    let mut items: Vec<Element<Msg>> = list
        .in_folder(BOOKMARKS_TOOLBAR)
        .take(fits)
        .enumerate()
        .map(|(i, b)| {
            let line = landing.and_then(|l| l.line(BOOKMARKS_TOOLBAR, i, all));
            let lit = landing.is_some_and(|l| l.lights(b.id));
            let name = mark_name(b);
            let words = if b.folder { format!("{name} ▾") } else { name.clone() };
            let press = if b.folder { Msg::MarkFolder(b.id) } else { Msg::MarkOpen(b.uri.clone()) };
            vergence_widgets::button(label(words).size(t.text_size - 1.0).color(ink).elide())
                .look(if lit { vergence_widgets::ButtonLook::Chosen } else { vergence_widgets::ButtonLook::Plain })
                .padding(Padding::hv(2.0, 8.0))
                .max_width(MARK_W)
                .height(Length::Fixed(MARKS_H - 6.0))
                .name(if b.folder { format!("folder {name}") } else { format!("bookmark {name}") })
                .on_press(press)
                .on_menu(Msg::MarkMenu(b.id))
                .on_drag(Msg::MarkDrag(b.id))
                .drop_line(line.map(|after| if after { Edge::Right } else { Edge::Left }))
        })
        .collect();
    if all == 0 {
        items.push(
            label("Bookmarks you put in the Toolbar folder show here.")
                .size(t.text_size - 1.0)
                .color(t.dim)
                .drop_line(landing.map(|_| Edge::Left)),
        );
    }
    items.push(space().width(Length::FILL));
    if fits < all {
        items.push(
            vergence_widgets::button(label("»").size(t.text_size).weight(600).color(ink))
                .look(vergence_widgets::ButtonLook::Plain)
                .padding(Padding::hv(2.0, 8.0))
                .height(Length::Fixed(MARKS_H - 6.0))
                .name("More bookmarks")
                .on_press(Msg::MarkMore),
        );
    }
    row(items)
        .spacing(4.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL)
        // A point short of its band: the band's last point is the hairline
        // above the page (nav_toolbar).
        .height(Length::Fixed(MARKS_H - 1.0))
        .on_drop(Msg::MarksGround)
        .name("Bookmarks toolbar")
}

/// Back or Forward with the menu of the pages that way: by a right click,
/// held down, or by Down or the Menu key on it; none while there are none.
fn with_places(tool: Element<Msg>, back: bool, on: bool) -> Element<Msg> {
    if on { tool.on_menu(Msg::Places(back)).menu_on_hold() } else { tool }
}

/// A bookmarks toolbar menu's line for `b`: a page to open; a folder as a
/// submenu of its items when `sub` may go a level deeper, else a line that
/// opens the folder's own menu.
fn mark_line(
    list: &vergence_widgets::Bookmarks,
    b: &vergence_protocol::web::BookmarkInfo,
    sub: bool,
    choices: &mut Vec<MarkChoice>,
) -> MenuLine {
    let name = mark_name(b);
    if b.folder {
        if sub {
            return MenuLine::Sub { label: name, lines: mark_lines(list, b.id, false, choices) };
        }
        choices.push(MarkChoice::Folder(b.id));
        return MenuLine::item(cmd::MARK_LINES + choices.len() as u32 - 1, &format!("{name} ▸"), "");
    }
    choices.push(MarkChoice::Open(b.uri.clone()));
    MenuLine::item(cmd::MARK_LINES + choices.len() as u32 - 1, &name, "")
}

/// The most items a bookmarks menu lists (the server's menus scroll): all
/// a menu holds but the line saying how many more, for a folder larger
/// still (the Bookmarks window lists them all).
const MAX_MARK_LINES: usize = vergence_protocol::window::MAX_MENU_LINES - 1;

/// A folder's items as menu lines.
fn mark_lines(
    list: &vergence_widgets::Bookmarks,
    folder: u64,
    sub: bool,
    choices: &mut Vec<MarkChoice>,
) -> Vec<MenuLine> {
    let all = list.in_folder(folder).count();
    let mut lines: Vec<MenuLine> =
        list.in_folder(folder).take(MAX_MARK_LINES).map(|b| mark_line(list, b, sub, choices)).collect();
    if all > MAX_MARK_LINES {
        let more = all - MAX_MARK_LINES;
        lines.push(MenuLine::item(cmd::MARK_NOTE, &format!("{more} more in this folder"), "").enabled(false));
    }
    if lines.is_empty() {
        lines.push(MenuLine::item(cmd::MARK_NOTE, "(Empty)", "").enabled(false));
    }
    lines
}

/// The site icon at the address field's left end: the page's connection at a
/// glance (a lock; a lock with a mark; an open lock struck through; a page),
/// its panel on a click, the page's address when pulled away.
fn site_icon(security: Option<vergence_protocol::web::Security>, open: bool) -> Element<Msg> {
    use vergence_protocol::web::Security;
    let draw = drawing(move |scene, _, r: Rect, t: &Theme| {
        let k = r.w.min(r.h) / 16.0;
        let (ox, oy) = (r.x + (r.w - 16.0 * k) / 2.0, r.y + (r.h - 16.0 * k) / 2.0);
        let p = |x: f32, y: f32| vergence_scene::Point::new(ox + x * k, oy + y * k);
        let rect = |x: f32, y: f32, w: f32, h: f32| Rect::new(ox + x * k, oy + y * k, w * k, h * k);
        let ink = t.text;
        let warn = vergence_scene::Color::rgb(0xD9, 0x7A, 0x1E);
        let lock = |scene: &mut vergence_scene::Scene, open: bool| {
            // The shackle: an arch over the body (lifted at its right when open).
            let lift = if open { 3.0 } else { 0.0 };
            scene.line(p(5.2, 7.5), p(5.2, 5.0), 1.4 * k, ink);
            scene.line(p(10.8, 7.5 - lift), p(10.8, 5.0 - lift), 1.4 * k, ink);
            for i in 0..8 {
                let a0 = std::f32::consts::PI * (i as f32 / 8.0);
                let a1 = std::f32::consts::PI * ((i + 1) as f32 / 8.0);
                let at = |a: f32| p(8.0 - 2.8 * a.cos(), 5.0 - lift * (a / std::f32::consts::PI) - 2.8 * a.sin());
                scene.line(at(a0), at(a1), 1.4 * k, ink);
            }
            scene.fill_rounded(rect(3.5, 7.2, 9.0, 6.8), 1.4 * k, ink);
        };
        match security {
            Some(Security::Secure) => lock(scene, false),
            Some(Security::Mixed | Security::Broken) => {
                lock(scene, false);
                scene.fill_rounded(rect(10.5, 9.5, 5.0, 5.0), 2.5 * k, warn);
            }
            Some(Security::Insecure) => {
                lock(scene, true);
                scene.line(p(2.5, 14.0), p(13.5, 2.0), 1.4 * k, warn);
            }
            _ => {
                // A page: a sheet with its corner turned.
                scene.stroke(rect(4.0, 2.5, 8.0, 11.0), 1.0 * k, 1.2 * k, ink);
                scene.line(p(6.0, 6.5), p(10.0, 6.5), 1.0 * k, ink);
                scene.line(p(6.0, 9.0), p(10.0, 9.0), 1.0 * k, ink);
            }
        }
    })
    .width(Length::Fixed(18.0))
    .height(Length::Fixed(18.0));
    let words = match security {
        Some(Security::Secure) => "Site: connection is secure",
        Some(Security::Mixed) => "Site: parts of this page are not secure",
        Some(Security::Insecure) => "Site: connection is not secure",
        Some(Security::Broken) => "Site: certificate not trusted",
        _ => "Site",
    };
    vergence_widgets::button(draw)
        .look(if open { vergence_widgets::ButtonLook::Chosen } else { vergence_widgets::ButtonLook::Plain })
        .padding(Padding::hv(0.0, 4.0))
        .height(Length::Fixed(TOOL))
        .name(words)
        .on_press(Msg::SitePanel)
        .on_drag(Msg::SiteDrag)
}

/// Seconds since 1970 as "Dec 2, 2026" (local time).
fn date_words(secs: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match vergence_widgets::files::local(secs as i64) {
        Some(l) => format!("{} {}, {}", MONTHS[l.month.clamp(0, 11) as usize], l.mday, l.year),
        None => "not known".into(),
    }
}

/// The site icon's panel: the connection in words, and for HTTPS the
/// certificate (who it is for, who vouches for it, until when, its
/// fingerprint); how to make a shortcut. Protection's things stay the
/// shield's.
fn site_panel(facts: &vergence_widgets::Facts, t: &Theme) -> Element<Msg> {
    use vergence_protocol::web::Security;
    let note = |s: String| label(s).size(t.text_size - 1.0).color(t.dim).wrap().width(Length::FILL);
    let site = vergence_browser::site_of(&facts.uri);
    let (head, says) = match facts.security {
        Some(Security::Secure) => {
            ("Connection is secure", "What you send and see here is private between you and the site.")
        }
        Some(Security::Mixed) => (
            "Parts of this page are not secure",
            "Some of what it shows came over plain HTTP, which others on the network can read or change.",
        ),
        Some(Security::Insecure) => (
            "Not secure",
            "This page came over plain HTTP: others on the network can read or change it. Don't type passwords here.",
        ),
        Some(Security::Broken) => (
            "Certificate not trusted",
            "This site's certificate isn't one Navigate can check. You accepted it; Settings lists accepted certificates and takes them back.",
        ),
        _ => ("On this computer", "This page did not come over the network."),
    };
    let mut lines: Vec<Element<Msg>> = vec![
        label(if site.is_empty() { "This page".to_string() } else { site }).weight(600).elide().width(Length::FILL),
        label(head).weight(600),
        note(says.into()),
    ];
    if let Some(c) = &facts.certificate {
        lines.push(vergence_widgets::rule());
        lines.push(label("Certificate").weight(600));
        let row_of = |k: &str, v: String| {
            row(vec![
                label(k.to_string()).size(t.text_size - 1.0).color(t.dim).width(Length::Fixed(96.0)),
                label(v).size(t.text_size - 1.0).wrap().width(Length::FILL),
            ])
            .width(Length::FILL)
        };
        lines.push(row_of("Issued to", vergence_browser::dn_words(&c.subject)));
        lines.push(row_of("Issued by", vergence_browser::dn_words(&c.issuer)));
        lines.push(row_of("Valid until", if c.not_after == 0 { "not known".into() } else { date_words(c.not_after) }));
        // In lines of 8 pairs (one unbroken run ran past the panel).
        lines.push(row_of("Fingerprint", vergence_browser::fingerprint_lines(&c.fingerprint)));
    }
    if facts.uri.starts_with("http://") || facts.uri.starts_with("https://") {
        lines.push(vergence_widgets::rule());
        lines.push(note("Drag the icon to the desktop or a folder for a shortcut to this page.".into()));
    }
    panel(column(lines).spacing(8.0).width(Length::FILL))
        .color(t.card)
        .radius(10.0)
        .padding(Padding::hv(14.0, 16.0))
        .width(Length::Fixed(420.0))
        .name("Site")
}

/// The strip under the bar (toolbar::toolbar, taller), Navigate's own look
/// (navigate look milestone 1): a solid color, so the address field and
/// buttons stand on one steady ground whatever page scrolls beneath (frosted,
/// it took the page's colors and read as washed out): the front page's tone
/// when it has one (`tones`), else a cool gray. The bookmarks bar under it
/// a deeper step of that tone, ending in a hairline where the page begins,
/// or the same gray (the hairline in it too, unseen). It starts below
/// the bar: the part reaching up under the bar by `t.top` stays clear, so the
/// bar keeps its frost over the page.
/// How much of the bookmarks bar's tone covers the frosted page under it (of 255).
const MARKS_FROST: u8 = 140;

fn nav_toolbar(
    items: Vec<Element<Msg>>,
    marks: Option<Element<Msg>>,
    tones: Option<&Tones>,
    t: &Theme,
) -> Element<Msg> {
    let tools = row(items)
        .spacing(10.0)
        .align(vergence_widgets::Align::Center)
        .width(Length::FILL)
        .height(Length::Fixed(BAR_H));
    let band = |e: Element<Msg>, ground| {
        panel(e)
            .color(ground)
            .radius(0.0)
            .padding(Padding { top: 0.0, bottom: 0.0, left: 10.0, right: 10.0 })
            .width(Length::FILL)
    };
    let ground = tones.map_or(strip_ground(t.dark), |x| x.strip);
    let mut solid = vec![band(tools, ground)];
    if let Some(m) = marks {
        let marks = tones.map_or(ground, |x| x.marks);
        let line_color = tones.map_or(marks, |x| x.line);
        // Frosted: the page scrolled under it shows through the server's frost as soft color.
        // Its tone stays strong enough that its labels read as on a solid bar; the hairline
        // under it stays solid, so the bar reads as Navigate's and not the page's.
        let marks = vergence_scene::Color { a: MARKS_FROST, ..marks };
        let line = panel(space().height(Length::Fixed(1.0)).width(Length::FILL))
            .color(line_color)
            .radius(0.0)
            .padding(Padding { top: 0.0, bottom: 0.0, left: 0.0, right: 0.0 })
            .width(Length::FILL);
        solid.push(column(vec![band(m, marks), line]).width(Length::FILL));
    }
    column(vec![space().height(Length::Fixed(t.top)).width(Length::FILL), column(solid).width(Length::FILL)])
        .width(Length::FILL)
}

/// The toolbar's colors from the front page (navigate look milestone 1,
/// step 6), as AlbumWall's play bar takes an album cover's: vergence-look's
/// palette of the page's color. The strip is the palette's light tone (mixed
/// with the gray by `level`, 0 to 1), the field a lighter step of it, the
/// bookmarks bar a deeper step, with the same dark text. Not the palette's
/// dark surface: under a light toolbar a dark band reads as the site's own
/// header, part of the page. The palette assigns the lightnesses (the light
/// tone never under 0.62), so the toolbar's usual dark text and icons read
/// on every page's tone; the deeper step gives way where it would not.
/// A fade of the toolbar's tones, for one tab: from, to, when it began.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fade {
    from: Option<Tones>,
    to: Option<Tones>,
    tab: u32,
    at: std::time::Instant,
}

impl Fade {
    /// The tones at `now`, for a fade that takes `whole`: eased in and out
    /// along a half cosine, no step at either end.
    fn tones(&self, now: std::time::Instant, whole: std::time::Duration) -> Tones {
        let k = (now.saturating_duration_since(self.at).as_secs_f64() / whole.as_secs_f64().max(1e-3)).min(1.0);
        let eased = (1.0 - (std::f64::consts::PI * k).cos()) / 2.0;
        Tones::between(self.from.unwrap_or(GRAY_TONES), self.to.unwrap_or(GRAY_TONES), eased)
    }

    /// The first moment after `since`, when `drawn` was drawn, that the
    /// tones are others (None: they stay). Colors are whole steps, and a fade
    /// of seconds takes a few of them a second.
    fn next_step(
        &self,
        drawn: Tones,
        since: std::time::Instant,
        whole: std::time::Duration,
    ) -> Option<std::time::Instant> {
        const LOOK: std::time::Duration = std::time::Duration::from_millis(8);
        let end = self.at + whole;
        let mut at = since.max(self.at);
        while at < end {
            at = (at + LOOK).min(end);
            if self.tones(at, whole) != drawn {
                return Some(at);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Tones {
    strip: vergence_scene::Color,
    field: vergence_scene::Color,
    marks: vergence_scene::Color,
    /// The hairline under the bookmarks bar, where the page begins.
    line: vergence_scene::Color,
    /// The tab in front (the server's bar): the strip's tone.
    tab: vergence_scene::Color,
}

impl Tones {
    /// From `a` to `b` by `k` (0 to 1).
    fn between(a: Tones, b: Tones, k: f64) -> Tones {
        let k = k.clamp(0.0, 1.0);
        let m = |x: vergence_scene::Color, y: vergence_scene::Color| {
            let c = |p: u8, q: u8| (p as f64 + (q as f64 - p as f64) * k).round() as u8;
            vergence_scene::Color::rgb(c(x.r, y.r), c(x.g, y.g), c(x.b, y.b))
        };
        Tones {
            strip: m(a.strip, b.strip),
            field: m(a.field, b.field),
            marks: m(a.marks, b.marks),
            line: m(a.line, b.line),
            tab: m(a.tab, b.tab),
        }
    }
}

/// The light toolbar with no tones of its own (to fade from or to, should
/// the style change partway through a fade): the gray strip and bookmarks
/// bar, the near-white field, the server's own front tab (#FAFAFB).
const GRAY_TONES: Tones = Tones {
    strip: vergence_scene::Color::rgb(0xC5, 0xCA, 0xD3),
    field: vergence_scene::Color::rgb(0xF8, 0xF9, 0xFB),
    marks: vergence_scene::Color::rgb(0xC5, 0xCA, 0xD3),
    line: vergence_scene::Color::rgb(0xC5, 0xCA, 0xD3),
    tab: vergence_scene::Color::rgb(0xFA, 0xFA, 0xFB),
};

/// The tones of a page's color, mixed by `level` from `ground` (the
/// toolbar's own color, the accent's: [`accent_ground`]); a page with no
/// color (white or gray, the start page, a warning) or no level has the
/// ground's tones. (Not AlbumWall's warm neutral for a colorless page: it
/// would tint every plain page.) In the dark style (navigate look milestone
/// 2) the page's tone is the palette's dark surface, as AlbumWall's track
/// list is, mixed from the dark ground (accent_ground_dark): the field a
/// deeper step, the bookmarks bar a deeper one, all under the dark style's
/// light text.
fn page_tones(color: Option<vergence_widgets::PageColor>, level: f64, ground: vergence_look::Rgb, dark: bool) -> Tones {
    use vergence_look::Rgb;
    use vergence_look::palette::{Analysis, Palette, REFERENCE_LIGHT};
    let mix = |a: Rgb, b: Rgb, k: f64| {
        let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * k).round() as u8;
        Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
    };
    let strip = match color.filter(|c| c.saturation > 0.02 && level > 0.0) {
        Some(c) => {
            let a = Analysis { hue: c.hue, saturation: c.saturation, highlight: c.highlight, ..Analysis::default() };
            let p = Palette::of(&a, REFERENCE_LIGHT);
            mix(ground, if dark { p.surface } else { p.light }, level.clamp(0.0, 1.0))
        }
        None => ground,
    };
    let color = |c: Rgb| vergence_scene::Color::rgb(c.0, c.1, c.2);
    let (black, white) = (Rgb(0, 0, 0), Rgb(255, 255, 255));
    if dark {
        let marks = mix(strip, black, DARK_MARKS_DEEPER);
        return Tones {
            strip: color(strip),
            field: color(mix(strip, black, DARK_FIELD_DEEPER)),
            marks: color(marks),
            line: color(mix(marks, black, 0.30)),
            tab: color(strip),
        };
    }
    let marks = marks_tone(strip);
    Tones {
        strip: color(strip),
        field: color(mix(strip, white, 0.62)),
        marks: color(marks),
        line: color(mix(marks, black, 0.18)),
        tab: color(strip),
    }
}

/// The dark style's ground when a page gives no color: the accent's hue,
/// faint (at most DARK_ACCENT_SATURATION), at DARK_ACCENT_LIGHTNESS: the
/// dark strip's depth (#2B3142's), the person's color in it.
fn accent_ground_dark(accent: vergence_scene::Color) -> vergence_look::Rgb {
    use vergence_look::palette::{from_hsl, to_hsl};
    let (h, s, _) = to_hsl(vergence_look::Rgb(accent.r, accent.g, accent.b));
    from_hsl(h, s.min(DARK_ACCENT_SATURATION), DARK_ACCENT_LIGHTNESS)
}

/// The toolbar's ground for a style: accent_ground, or accent_ground_dark.
fn style_ground(accent: vergence_scene::Color, dark: bool) -> vergence_look::Rgb {
    if dark { accent_ground_dark(accent) } else { accent_ground(accent) }
}

const DARK_ACCENT_SATURATION: f64 = 0.22;
const DARK_ACCENT_LIGHTNESS: f64 = 0.20;
/// The dark style's field and bookmarks bar, deeper than its strip (toward black).
const DARK_FIELD_DEEPER: f64 = 0.40;
const DARK_MARKS_DEEPER: f64 = 0.18;

/// The toolbar's own color, when a page gives none: a soft tone of the
/// accent the person chose (its hue, at most ACCENT_SATURATION, at
/// ACCENT_LIGHTNESS), so Navigate is theirs and follows their settings. A
/// gray accent gives a gray. Light enough for the toolbar's dark text.
fn accent_ground(accent: vergence_scene::Color) -> vergence_look::Rgb {
    use vergence_look::palette::{from_hsl, to_hsl};
    let (h, s, _) = to_hsl(vergence_look::Rgb(accent.r, accent.g, accent.b));
    from_hsl(h, s.min(ACCENT_SATURATION), ACCENT_LIGHTNESS)
}

/// How much of the toolbar's tone the start page's ground takes at its top.
const START_WASH: f32 = 0.45;

const ACCENT_SATURATION: f64 = 0.30;
const ACCENT_LIGHTNESS: f64 = 0.79;

/// The bookmarks bar's tone under a strip of `strip`: MARKS_DEEPER deeper,
/// or less where the dark text would fall under vergence-look's floor for
/// text.
fn marks_tone(strip: vergence_look::Rgb) -> vergence_look::Rgb {
    use vergence_look::palette::{TEXT, ratio};
    let deeper = |k: f64| {
        let m = |x: u8| (x as f64 * (1.0 - k)).round() as u8;
        vergence_look::Rgb(m(strip.0), m(strip.1), m(strip.2))
    };
    let mut k = MARKS_DEEPER;
    while k > 0.0 && ratio(TOOLBAR_INK, deeper(k)) < TEXT {
        k -= 0.01;
    }
    deeper(k.max(0.0))
}

/// How much deeper than the strip the bookmarks bar is: different enough to
/// read as a row of its own, close enough to read as the toolbar's.
const MARKS_DEEPER: f64 = 0.12;

/// The light style's text (the theme's), for the bookmarks bar's contrast.
const TOOLBAR_INK: vergence_look::Rgb = vergence_look::Rgb(29, 29, 31);

/// The light strip's gray (#C5CAD3), the ground with no page color.
const GRAY_STRIP: vergence_look::Rgb = vergence_look::Rgb(0xC5, 0xCA, 0xD3);

/// The address field's frame: near-white on the light strip (#F8F9FB),
/// near-black on the dark one.
fn field_ground(dark: bool) -> vergence_scene::Color {
    if dark { vergence_scene::Color::rgb(0x15, 0x18, 0x1D) } else { vergence_scene::Color::rgb(0xF8, 0xF9, 0xFB) }
}

/// The strip's ground: light #C5CAD3, dark #2B3142 (a shade deeper than
/// the bar, as the light one is).
fn strip_ground(dark: bool) -> vergence_scene::Color {
    if dark {
        vergence_scene::Color::rgb(0x2B, 0x31, 0x42)
    } else {
        vergence_scene::Color::rgb(GRAY_STRIP.0, GRAY_STRIP.1, GRAY_STRIP.2)
    }
}

/// Navigate's timers: a permission bar's Allow coming alive, the fullscreen
/// notice going (the view made again at each).
mod timer {
    pub const ALLOW: u64 = 1;
    pub const NOTICE: u64 = 2;
    /// The tabs kept, a change having waited for KEEP_EVERY.
    pub const KEEP: u64 = 3;
    /// A warning's time over.
    pub const WARNING: u64 = 4;
    /// Tabs long in back looked at, to unload their pages.
    pub const UNLOAD: u64 = 5;
    /// desktop.toml's time looked at (DESKTOP_EVERY).
    pub const DESKTOP: u64 = 6;
    /// A page opened from the start page has had ARRIVING_AT_MOST to draw.
    pub const ARRIVING: u64 = 7;
    /// The network looked at, for pages that failed without it (network.rs).
    pub const NETWORK: u64 = 8;
}

/// How often desktop.toml's time is looked at where the server does not
/// tell it was written (bus v64 does): the view is made again only when
/// something happens, and an idle window would keep the old accent till then.
const DESKTOP_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// A tab in back less than this is kept even over the budget, unless the
/// machine is short of memory (someone going between a few tabs never waits
/// for one): five minutes, or the seconds VERGENCE_TAB_UNLOAD_SECS says
/// (tests).
fn unload_after() -> std::time::Duration {
    static AFTER: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
    *AFTER.get_or_init(|| {
        let secs = std::env::var("VERGENCE_TAB_UNLOAD_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300u64);
        std::time::Duration::from_secs(secs.max(1))
    })
}

/// How often the pages' memory is looked at: a tenth of that, 1 to 30 s.
fn unload_every() -> std::time::Duration {
    (unload_after() / 10).clamp(std::time::Duration::from_secs(1), std::time::Duration::from_secs(30))
}

/// How long a page asked whether it may be let go of has to answer before the
/// next in line is asked (a later answer still counts).
const UNLOAD_ANSWER: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether a tab in back since `back` (None: in front) was so already when
/// it was asked, at `asked`.
fn in_back_since(back: Option<std::time::Instant>, asked: Option<std::time::Instant>) -> bool {
    back.zip(asked).is_some_and(|(back, asked)| back <= asked)
}

/// A web service lost again sooner than this after the last time is not
/// started again unasked: what is open may be what ends it.
const LOSSES_APART: std::time::Duration = std::time::Duration::from_secs(300);

/// How long a page's picture stays under it while it comes again: past the
/// first, once it has loaded; never past the second.
/// How long the start page stays for a page opened from it that draws
/// nothing (a slow site, or a download: nothing to draw): then the view is
/// shown as it is, as before.
const ARRIVING_AT_MOST: std::time::Duration = std::time::Duration::from_secs(3);
const PICTURE_AT_LEAST: std::time::Duration = std::time::Duration::from_secs(1);
const PICTURE_AT_MOST: std::time::Duration = std::time::Duration::from_secs(10);

/// A page's picture as the web service made it (PNG, opaque), decoded. On
/// the window's thread, unlike pictures from outside: it is a small one our
/// own service wrote from the page's pixels, not a file a site sent.
fn unpng(bytes: &[u8]) -> Option<std::sync::Arc<vergence_scene::Image>> {
    if bytes.is_empty() {
        return None;
    }
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => {
            buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
        }
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        _ => return None,
    };
    Some(std::sync::Arc::new(vergence_scene::Image { width: info.width, height: info.height, rgba }))
}

/// How long the fullscreen notice shows, and how often the session file is
/// written at most.
const FULLSCREEN_NOTICE: std::time::Duration = std::time::Duration::from_secs(4);
const KEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
const WARNING_FOR: std::time::Duration = std::time::Duration::from_secs(15);

/// What a page may do in a while before Navigate stops it: tabs opened in a
/// second (a page's burst from one click; a person's own Ctrl-clicks come
/// seconds apart), files downloaded in 30 s; a second dialog in 10 s offers
/// to stop them.
/// The most tabs a window holds (inside the server's 256 regions a window).
const MAX_TABS: usize = 250;
const TABS_A_WHILE: (usize, std::time::Duration) = (3, std::time::Duration::from_secs(1));
const DOWNLOADS_A_WHILE: (usize, std::time::Duration) = (5, std::time::Duration::from_secs(30));
const DIALOGS_WHILE: std::time::Duration = std::time::Duration::from_secs(10);

/// Over the page while it goes fullscreen: which site it is, and the way out.
/// `top`: how far above the screen the window's picture starts (it draws
/// under its bar, fullscreen or not).
fn fullscreen_notice(uri: &str, top: f32, t: &Theme) -> Element<Msg> {
    let site = vergence_browser::host_of(uri);
    let site = if site.is_empty() { "This page".to_string() } else { site };
    column(vec![
        space().height(Length::Fixed(top + 24.0)),
        row(vec![
            space().width(Length::FILL),
            panel(label(format!("{site} is full screen. Press Esc or F11 to leave.")).weight(600))
                .color(t.card)
                .edge(t.line, 1.0)
                .radius(10.0)
                .padding(Padding::hv(10.0, 16.0))
                .name("Full screen notice")
                .over_pages(),
            space().width(Length::FILL),
        ])
        .width(Length::FILL),
    ])
    .width(Length::FILL)
}

/// Whether a page at `from` may have `uri` opened in a new tab: a web
/// address (or a blank page), a blob: the page made itself (a PDF or picture
/// it generated); a file only from a file's own page. A data: page, or a
/// file a web page names, is not opened for it.
fn page_may_open(uri: &str, from: &str) -> bool {
    let l = uri.trim_start().to_ascii_lowercase();
    let web = l.starts_with("https://")
        || l.starts_with("http://")
        || l == "about:blank"
        || l.starts_with("blob:https://")
        || l.starts_with("blob:http://");
    web || l.starts_with("file://") && from.to_ascii_lowercase().starts_with("file://")
}

/// Where Navigate keeps each site's zoom.
fn zoom_path() -> Option<std::path::PathBuf> {
    vergence_widgets::session::state_dir().map(|d| d.join("navigate-zoom"))
}

/// What a tab's zoom is kept under: its site, or "file:" for a file's page.
fn zoom_key(facts: &vergence_widgets::Facts) -> String {
    if !facts.site.is_empty() {
        facts.site.clone()
    } else if facts.uri.starts_with("file://") {
        "file:".into()
    } else {
        String::new()
    }
}

/// Where a page's source is kept to be read in Edit: a folder of Navigate's
/// in the session's runtime directory (owner only, gone at logout), named
/// for its site, its kind by the address's ending (HTML by default).
fn source_path(uri: &str, taken: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("navigate-source");
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let path = uri.split(['?', '#']).next().unwrap_or("");
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| ["css", "js", "json", "xml", "svg", "txt", "md"].contains(&e.as_str()))
        .unwrap_or_else(|| "html".into());
    let host = vergence_browser::host_of(uri);
    let host = if host.is_empty() { "page".to_string() } else { host };
    Some(download_path(&dir, &format!("{host} source.{ext}"), taken))
}

/// Where Navigate keeps its own choices.
impl Navigate {
    /// The watched pages' pictures for the start page in front: each read
    /// from the service's file when there is none yet or the file is newer
    /// (a look at each file's time: only while the start page shows them);
    /// a watch that is gone, forgotten.
    fn read_watch_pictures(&mut self) {
        let Some(watches) = self.front_tab().filter(|t| t.on_start()).and_then(|t| t.web.facts().watches) else {
            return;
        };
        if self.prefs.hide_changes {
            return;
        }
        self.watch_pictures.retain(|id, _| watches.iter().any(|w| w.id == *id));
        for w in watches.iter() {
            let Some(path) = vergence_protocol::web::watch_picture_path(w.id) else { continue };
            let Ok(written) = std::fs::metadata(&path).and_then(|m| m.modified()) else { continue };
            if self.watch_pictures.get(&w.id).is_some_and(|(at, _)| *at == written) {
                continue;
            }
            // Ours alone, and small (the service writes 192 x 136).
            let Some(picture) = std::fs::read(&path).ok().filter(|b| b.len() < 1 << 20).and_then(|b| unpng(&b)) else {
                continue;
            };
            self.watch_pictures.insert(w.id, (written, picture));
        }
    }

    /// Navigate's choices kept (navigate-prefs).
    fn save_prefs(&self) {
        if let Some(p) = prefs_path() {
            let _ = vergence_widgets::session::write_private(&p, &self.prefs.text());
        }
    }
}

fn prefs_path() -> Option<std::path::PathBuf> {
    vergence_widgets::session::state_dir().map(|d| d.join("navigate-prefs"))
}

/// Where Navigate keeps how far the start page's hints have done their work.
fn hints_path() -> Option<std::path::PathBuf> {
    vergence_widgets::session::state_dir().map(|d| d.join("navigate-hints"))
}

/// What writes cut short left of Navigate's own files (the tabs' addresses,
/// the sites zoomed) removed; another window's write going on is left alone.
fn remove_unfinished() {
    if let Some(dir) = vergence_widgets::session::state_dir() {
        vergence_config::remove_unfinished(&dir, |file| file.starts_with("navigate-"));
    }
    // The windows' histories' folders (kept.rs).
    let folders = vergence_widgets::session::state_dir().and_then(|d| std::fs::read_dir(d).ok());
    for e in folders.into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("navigate-tabs") && name.ends_with(".states") {
            vergence_config::remove_unfinished(&e.path(), |_| true);
        }
    }
}

/// desktop.toml's text (the look the person chose), or nothing.
/// As every program reads it (vergence-config): what is in effect, the shipped defaults and
/// the machine's under the person's own, and a stamp that changes when any of them does.
fn desktop_text() -> (String, Option<vergence_config::Stamp>) {
    let p = vergence_config::user_path();
    (vergence_config::effective_text_with(p.as_deref()), desktop_written())
}

fn desktop_written() -> Option<vergence_config::Stamp> {
    Some(vergence_config::stamp_with(vergence_config::user_path().as_deref()))
}

impl Navigate {
    /// The front tab's page in sight, every other tab's hidden (WebKit stops a
    /// hidden page's animation frames and slows its timers: a hundred tabs in
    /// back cost next to nothing); told only when it changes.
    fn show_front(&self) {
        for t in &self.tabs {
            let shown = t.id == self.front && !t.start;
            if t.shown.get() != Some(shown) {
                t.shown.set(Some(shown));
                t.web.set_shown(shown);
                t.back_since.set((!shown).then(std::time::Instant::now));
                if shown {
                    t.seen.set(true);
                }
            }
        }
    }

    /// Whether Back goes anywhere: the page's own history, or the start page
    /// it was opened from.
    fn can_back(&self) -> bool {
        self.front_tab().is_some_and(|t| !t.start && (t.web.facts().back || t.from_start || t.page_behind_warning()))
    }

    /// Whether Forward goes anywhere: from the start page to the page kept
    /// behind it, or the page's own history.
    fn can_forward(&self) -> bool {
        self.front_tab().is_some_and(|t| if t.start { t.start_ahead } else { t.web.facts().forward })
    }

    /// Back: in the page's history; past its start, to the start page it was
    /// opened from (the page kept behind it, for Forward).
    fn go_back(&mut self) {
        let front = self.front;
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) else { return };
        if t.start {
            return;
        }
        // Off a certificate's warning: the refused page never came, so what
        // it was to replace is still there, as it was left.
        if t.refused.is_some() {
            let page = t.page_behind_warning();
            t.refused = None;
            if page {
                t.web.take_keys(true);
            } else {
                self.go_to_start();
            }
            if self.front_tab().is_some_and(|t| !t.start) {
                self.show_front_address();
            }
            return;
        }
        if t.web.facts().back {
            t.web.back();
            return;
        }
        self.go_to_start();
    }

    /// The front tab to the start page it was opened from.
    fn go_to_start(&mut self) {
        let front = self.front;
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) else { return };
        if t.start || !t.from_start {
            return;
        }
        t.start = true;
        t.start_ahead = true;
        t.web.take_keys(false);
        t.web.blocked_report();
        t.web.trails("");
        t.web.watches();
        self.address.clear();
        self.typing = true;
        self.to_address = true;
        self.panel = false;
        self.site_panel = false;
        self.downloads_panel = false;
        self.editing = None;
        self.show_front();
    }

    /// The star (or Ctrl+D): the front page bookmarked where the star saves;
    /// already bookmarked, its editor opened (or closed, if open).
    fn star(&mut self) {
        // The press that closed the editor was the star's: it stays closed.
        if self.editing_closed_at.take().is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(600)) {
            return;
        }
        if self.editing.is_some() {
            self.close_editor(true);
            return;
        }
        let Some(t) = self.front_tab().filter(|t| !t.start) else { return };
        let facts = t.web.facts();
        if !bookmarkable(&facts.uri) {
            return;
        }
        let found = facts.bookmarks.as_ref().and_then(|list| list.of_uri(&facts.uri).next().map(|b| b.id));
        match found {
            Some(id) => self.open_editor(id),
            None => t.web.add_bookmark(0, &facts.title, &facts.uri),
        }
    }

    /// The editor opened on bookmark or folder `id`.
    fn open_editor(&mut self, id: u64) {
        let Some(t) = self.front_tab() else { return };
        let facts = t.web.facts();
        let Some(list) = facts.bookmarks.as_ref() else { return };
        let Some(b) = list.get(id) else { return };
        // The two fixed folders are not edited.
        if b.parent == 0 {
            return;
        }
        let folders = list
            .folders()
            .into_iter()
            .map(|(f, level)| (f.id, format!("{}{}", "    ".repeat(level), f.name)))
            .collect();
        let removable = !b.folder || list.in_folder(id).next().is_none();
        let web = t.web.clone();
        self.editing = Some(Editing { id, name: b.name.clone(), folder: b.parent, folders, removable });
        self.panel = false;
        self.site_panel = false;
        self.downloads_panel = false;
        // Typing goes to the editor's name.
        web.take_keys(false);
    }

    /// Open `uri` in the front tab (a bookmark chosen).
    fn open_here(&mut self, uri: &str) {
        let front = self.front;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == front) {
            tab.leave_start();
            tab.web.load(uri);
            tab.web.take_keys(true);
        }
        self.typing = false;
        self.show_front_address();
    }

    /// A bookmarks toolbar menu for `folder`, at the last press, under the bar.
    fn mark_menu(&mut self, folder: u64, window: &mut Window) {
        let Some(list) = self.front_tab().and_then(|t| t.web.facts().bookmarks) else { return };
        self.mark_lines.clear();
        let lines = mark_lines(&list, folder, true, &mut self.mark_lines);
        // Straight down from the folder: its button's left edge, wherever
        // on it the press was.
        let x = window.from().map_or_else(|| mark_x(&list, folder), |(x, ..)| x);
        window.menu(x, self.top.get() + BAR_H + MARKS_H, lines);
    }

    /// A line chosen in a page's right-click menu, for tab `tab_id`.
    fn page_choice(&mut self, tab_id: u32, c: vergence_widgets::PageChoice, window: &mut Window) {
        use vergence_widgets::{FrameChoice, PageChoice};
        let Some(web) = self.tabs.iter().find(|t| t.id == tab_id).map(|t| t.web.clone()) else { return };
        let page = web.facts().uri;
        let new_window = |uri: &str| {
            if let Ok(me) = std::env::current_exe() {
                let _ = std::process::Command::new(me).args([handoff::NEW_WINDOW, uri]).spawn();
            }
        };
        // A download to ask the service for: what it is for, and its address.
        let want = match c {
            PageChoice::BookmarkPage => {
                self.star();
                None
            }
            PageChoice::SavePage => Some((Want::SaveAs, page)),
            PageChoice::ViewSource => Some((Want::Source, page)),
            PageChoice::SaveLink(u) | PageChoice::SaveImage(u) => Some((Want::SaveAs, u)),
            PageChoice::OpenLinkWindow(u) => {
                new_window(&u);
                None
            }
            // Text selected, searched for or gone to: a new tab in front,
            // beside the page's.
            PageChoice::Search(words) => {
                let uri = format!("{}{}", vergence_browser::SEARCH, vergence_browser::encode_query(&words));
                self.open_tab_from(Some(&uri), true, Some(tab_id));
                None
            }
            PageChoice::GoTo(address) => {
                self.open_tab_from(Some(&to_uri(&address)), true, Some(tab_id));
                None
            }
            PageChoice::BookmarkLink(u) => {
                web.add_bookmark(0, "", &u);
                None
            }
            PageChoice::Screenshot => {
                window.capture_bar();
                None
            }
            // An area dragged out over the page, as Super+Shift+4 takes one;
            // the keyboard to the window meanwhile, so Escape closes it.
            PageChoice::WatchArea => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.picking = Some(Pick::default());
                    t.web.take_keys(false);
                }
                None
            }
            PageChoice::Frame(f, uri, title) => match f {
                FrameChoice::ShowOnly => {
                    self.open_here(&uri);
                    None
                }
                FrameChoice::NewTab => {
                    self.open_tab_from(Some(&uri), true, Some(tab_id));
                    None
                }
                FrameChoice::NewWindow => {
                    new_window(&uri);
                    None
                }
                FrameChoice::Reload => {
                    web.reload_frame(&uri);
                    None
                }
                FrameChoice::Bookmark => {
                    web.add_bookmark(0, &title, &uri);
                    None
                }
                FrameChoice::SaveAs => Some((Want::SaveAs, uri)),
                FrameChoice::ViewSource => Some((Want::Source, uri)),
            },
        };
        if let Some((w, uri)) = want
            && !uri.is_empty()
        {
            let mark = web.download(&uri);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                t.wanted.push((w, mark));
            }
        }
    }

    /// Where a download asked for with Save As goes: the Save dialog, its
    /// name suggested; cancelled, the download is too.
    fn save_as_dialog(&mut self, tab_id: u32, download: u32, name: &str, window: &mut Window) {
        let picked = self.picked.clone();
        let waker = self.link.borrow().browser.clone();
        let d = vergence_widgets::filedialog::FileDialog::save(APP_ID, "Save As", name, self.theme(), move |paths| {
            picked.lock().unwrap_or_else(|e| e.into_inner()).push((tab_id, download, paths.into_iter().next()));
            if let Some(w) = &waker {
                w.wake();
            }
        });
        let d = match downloads_dir() {
            Some(dir) => d.folder(&dir),
            None => d,
        };
        window.open_window(vergence_widgets::window(d));
    }

    /// The glass over the front tab: the toolbar, and the bookmarks toolbar
    /// when it shows there.
    fn glass_h(&self) -> f32 {
        BAR_H + if self.marks_shown() { MARKS_H } else { 0.0 }
    }

    /// The bookmarks toolbar shows over the front tab.
    fn marks_shown(&self) -> bool {
        self.prefs.bookmarks_bar.shown(self.front_tab().is_some_and(|t| t.on_start()))
    }

    /// What a page is told to leave at its top: the toolbar, and the
    /// bookmarks toolbar where it shows over pages (always). On new tabs it
    /// shows over the start page alone, which is not a page of the web: the
    /// pages are told the same whatever tab is in front, and never reflow.
    fn page_glass_h(&self) -> f32 {
        BAR_H + if self.prefs.bookmarks_bar.shown(false) { MARKS_H } else { 0.0 }
    }

    /// The star's editor closed: its name and folder kept if `save`.
    /// The settings window, at `page` if named: opened, or turned there if
    /// it is open already.
    fn open_settings(&mut self, page: Option<&str>, window: &mut Window) {
        let open = self.link.borrow().open;
        if open {
            let waker = {
                let mut l = self.link.borrow_mut();
                l.asked = page.map(str::to_string);
                l.settings.clone()
            };
            if let Some(w) = waker {
                w.wake();
            }
        } else {
            let w = settings::window(self.link.clone());
            let w = match page {
                Some(p) => w.at(p),
                None => w,
            };
            window.open_window(vergence_widgets::window(w));
        }
    }

    fn close_editor(&mut self, save: bool) {
        let Some(e) = self.editing.take() else { return };
        let Some(t) = self.front_tab() else { return };
        if save && let Some(b) = t.web.facts().bookmarks.as_ref().and_then(|list| list.get(e.id).cloned()) {
            if e.name.trim() != b.name {
                t.web.edit_bookmark(e.id, &e.name, &b.uri);
            }
            if e.folder != b.parent {
                t.web.move_bookmark(e.id, e.folder, u32::MAX);
            }
        }
        // The keyboard back to the page (the address field on the start page).
        t.web.take_keys(!t.start);
        self.to_address = t.start;
    }

    /// Forward: from the start page to the page kept behind it, else in the
    /// page's history.
    fn go_forward(&mut self) {
        let front = self.front;
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) else { return };
        if t.start {
            if t.start_ahead {
                t.start = false;
                t.start_ahead = false;
                t.web.take_keys(true);
                self.show_front_address();
                self.show_front();
            }
            return;
        }
        t.web.forward();
    }

    /// The menu of the pages Back (or Forward) can reach asked for: opened
    /// under its button when the web service has said which they are.
    fn ask_places(&mut self, back: bool, window: &Window) {
        if !(if back { self.can_back() } else { self.can_forward() }) {
            return;
        }
        let x = window.from().map_or(if back { 10.0 } else { 42.0 }, |(x, ..)| x);
        let at = (x, self.top.get() + BAR_H);
        let Some(t) = self.front_tab() else { return };
        t.web.places(back);
        self.places = Some(PlacesMenu {
            tab: t.id,
            back,
            from_start: t.start,
            at,
            asked: std::time::Instant::now(),
            list: 0,
            lines: Vec::new(),
        });
    }

    /// The web service's list for that menu, told by tab `tab`: opened, if
    /// the tab is still in front as it was.
    fn open_places(
        &mut self,
        tab: u32,
        back: bool,
        list: u32,
        found: &[(String, String)],
        more: bool,
        window: &mut Window,
    ) {
        let Some(mut menu) = self.places.take() else { return };
        let Some(t) = self.front_tab().filter(|t| t.id == tab && t.start == menu.from_start) else { return };
        if menu.tab != tab || menu.back != back || !menu.lines.is_empty() || menu.asked.elapsed() > PLACES_WAIT {
            return;
        }
        let facts = t.web.facts();
        let kept = menu.from_start.then_some((facts.uri, facts.title));
        let lines = places::lines(found, more, kept, back && t.from_start, vergence_protocol::web::MAX_PLACES);
        let mut shown = Vec::with_capacity(lines.len() + 1);
        for (i, (words, line)) in lines.iter().enumerate() {
            if *line == places::Line::History && i > 0 {
                shown.push(MenuLine::Separator);
            }
            shown.push(MenuLine::item(cmd::PLACES + i as u32, words, ""));
        }
        menu.list = list;
        menu.lines = lines.into_iter().map(|(_, l)| l).collect();
        window.menu(menu.at.0, menu.at.1, shown);
        self.places = Some(menu);
    }

    /// Line `i` of that menu chosen.
    fn choose_place(&mut self, i: usize, window: &mut Window) {
        let Some(menu) = self.places.take() else { return };
        // Another tab in front, or the start page come or gone since: not
        // what the lines were about.
        if !self.front_tab().is_some_and(|t| t.id == menu.tab && t.start == menu.from_start) {
            return;
        }
        match menu.lines.get(i) {
            Some(places::Line::Page(k)) => {
                if menu.from_start {
                    self.go_forward();
                }
                if let Some(t) = self.front_tab() {
                    t.web.go_to(menu.list, *k);
                }
            }
            Some(places::Line::Kept) => self.go_forward(),
            Some(places::Line::Start) => self.go_to_start(),
            Some(places::Line::History) => self.open_library(true, window),
            None => {}
        }
    }

    /// The Bookmarks & History window, on history or the bookmarks: opened,
    /// or, open already, turned to history when that is asked for.
    fn open_library(&mut self, on_history: bool, window: &mut Window) {
        let open = self.library.borrow().open;
        self.library.borrow_mut().start_on_history = on_history;
        if open {
            let waker = self.library.borrow().library.clone();
            if let Some(w) = waker {
                w.wake();
            }
            return;
        }
        let l = library::Library::new(self.library.clone(), self.theme());
        window.open_window(vergence_widgets::window(l));
    }

    /// The front page loaded again; one let go of (its page process ended)
    /// loaded from its address.
    fn reload_front(&mut self) {
        let front = self.front;
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) else { return };
        let (unloaded, rested) = (t.unloaded.take(), t.resting);
        t.wake();
        match unloaded {
            // The start page's lists, from the service started again.
            None if rested => {
                t.web.blocked_report();
                t.web.trails("");
                t.web.watches();
            }
            Some((uri, _)) => {
                t.note = None;
                t.showing = unpng(&std::mem::take(&mut t.picture)).map(|p| (p, std::time::Instant::now()));
                t.web.restore_state(&t.state, &uri);
                self.show_front();
            }
            None => t.web.reload(),
        }
    }

    /// Tab `id` brought to the front.
    fn choose_tab(&mut self, id: u32) {
        // Find in Page is of the page it was opened on.
        if id != self.front {
            self.find_close();
        }
        // An unloaded page loaded again, where it was.
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id)
            && let Some((uri, _)) = t.unloaded.take()
        {
            t.showing = unpng(&std::mem::take(&mut t.picture)).map(|p| (p, std::time::Instant::now()));
            t.web.restore_state(&t.state, &uri);
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.wake();
        }
        self.front = id;
        self.panel = false;
        self.site_panel = false;
        self.downloads_panel = false;
        self.editing = None;
        self.show_front_address();
        if let Some(t) = self.front_tab() {
            let (progress, loading) = t.web.facts().progress;
            self.load.snap(progress, loading, std::time::Instant::now());
        }
        // The chosen tab's page takes the keyboard (not one hidden
        // behind it); its address field does on the start page.
        if let Some(t) = self.front_tab() {
            let start = t.start;
            t.web.take_keys(!start);
            if start {
                t.web.blocked_report();
                t.web.trails("");
                t.web.watches();
            }
            self.to_address = start;
        }
        self.show_front();
    }

    /// Tab `id`'s page unloaded (all its page held let go: its view goes, a
    /// new one waits empty), its address and title kept for when it is
    /// chosen again.
    fn unload_tab(&mut self, id: u32) {
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) else { return };
        let f = t.web.facts();
        let (uri, title) = if f.uri.is_empty() || f.uri == "about:blank" { t.known.clone() } else { (f.uri, f.title) };
        if uri.is_empty() || t.unloaded.is_some() {
            return;
        }
        t.unloaded = Some((uri, title));
        t.new_view(self.prefs.page_color_site);
    }

    /// The web service ended with this window open (or could not be started):
    /// every page it had is gone. The tabs keep their addresses, titles and
    /// histories, each opened again when looked at, the one in front now. A
    /// service that ends again soon after, or never came, is not started over
    /// and over: the front tab says so, and Reload tries again.
    fn service_gone(&mut self, window: &mut Window) {
        let lost: Vec<(u32, std::time::Instant, String)> =
            self.tabs.iter().filter_map(|t| t.web.failed().map(|why| (t.id, t.born, why))).collect();
        let Some((_, _, why)) = lost.iter().find(|(id, ..)| *id == self.front).or(lost.first()) else { return };
        let why = why.clone();
        // A view older than the last loss is only late to say the same.
        if lost.iter().any(|(_, born, _)| self.lost.is_none_or(|(at, _)| *born > at)) {
            let again = self.lost.is_some_and(|(at, _)| at.elapsed() < LOSSES_APART);
            self.lost = Some((std::time::Instant::now(), why == WENT_AWAY && !again));
        }
        let recover = self.lost.is_some_and(|(_, recover)| recover);
        let front = self.front;
        for (id, ..) in &lost {
            let Some(t) = self.tabs.iter_mut().find(|t| t.id == *id) else { continue };
            let f = t.web.facts();
            if !t.start && t.unloaded.is_none() {
                // The page refused for its certificate, the one shown, or (not
                // yet come) the one asked for.
                let (uri, title) = match t.refused.take() {
                    Some(r) => (r.uri, String::new()),
                    None if f.uri.is_empty() || f.uri == "about:blank" => t.known.clone(),
                    None => (f.uri, f.title),
                };
                let uri = if uri.is_empty() && *id == front { self.address.clone() } else { uri };
                t.unloaded = (!uri.is_empty()).then_some((uri, title));
            }
            // The page kept behind a start page went too.
            t.start_ahead = false;
            t.arriving = None;
            t.sources.clear();
            t.saving.clear();
            t.picturing.clear();
            t.new_view(self.prefs.page_color_site);
            t.resting = true;
        }
        if self.fullscreen && lost.iter().any(|(id, ..)| *id == self.fullscreen_tab) {
            self.set_fullscreen(false, window);
        }
        if !lost.iter().any(|(id, ..)| *id == front) {
            return;
        }
        if recover {
            self.reload_front();
            let typing = self.typing;
            if let Some(t) = self.front_tab().filter(|t| !t.start && !typing) {
                t.web.take_keys(true);
            }
        } else if let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) {
            t.note = Some(if why == WENT_AWAY {
                "The web service stopped working. Reload to start it again.".into()
            } else {
                format!("The web service could not be started ({why}). Reload to try again.")
            });
        }
        if !self.typing {
            self.show_front_address();
        }
        self.show_front();
    }

    /// Pages that failed before there was a network loaded again when it has
    /// come, and looked for again in a moment while one waits.
    fn look_for_network(&mut self, window: &mut Window) {
        if self.network_armed {
            return;
        }
        let mut now = None;
        let mut waits = false;
        for t in &mut self.tabs {
            let Some(w) = t.waiting.as_mut().filter(|w| w.has_failed()) else { continue };
            if t.unloaded.is_some() || w.is_over() {
                t.waiting = None;
                continue;
            }
            if w.again(now.get_or_insert_with(network::now)) {
                t.web.reload();
            }
            waits = true;
        }
        if waits {
            self.network_armed = true;
            window.wake_after(timer::NETWORK, network::LOOK);
        }
    }

    /// The look at tabs long in back, due in unload_every(), if any could be
    /// unloaded and none is due already.
    fn arm_unload(&mut self, window: &mut Window) {
        if self.unload_armed {
            return;
        }
        let any = self.tabs.iter().any(|t| t.id != self.front && t.unloaded.is_none() && !t.start);
        if any {
            self.unload_armed = true;
            window.wake_after(timer::UNLOAD, unload_every());
        }
    }

    /// The service asked what the pages use against the machine's budget
    /// (navigate memory milestone 1); its answer comes to let_go_tabs. Any
    /// tab's connection serves: the answer is about every page.
    fn look_to_unload(&mut self) {
        if let Some(t) = self.tabs.iter().find(|t| t.id == self.front).or(self.tabs.first()) {
            t.web.ask_memory();
        }
    }

    /// Over the budget (or the machine short of memory): this window's share
    /// of pages to let go (web::let_go), the tabs in back used longest ago
    /// first, each page asked first whether it may go (not while text typed
    /// in it is unsent). Kept: the front tab, one playing, and one looked at
    /// and in back less than unload_after() unless the machine is short (one
    /// opened behind and never looked at goes first). Nothing goes on a
    /// machine with memory to spare.
    fn let_go_tabs(&mut self, m: vergence_widgets::web::Memory) {
        let live = |t: &&Tab| t.unloaded.is_none() && !t.start;
        let mine = self.tabs.iter().filter(live).count() as u32;
        // One that has not answered (its script never rests) stays, as one
        // that said no, and does not hold up the tabs behind it.
        for t in self.tabs.iter().filter(|t| t.asking_unload.get().is_some_and(|at| at.elapsed() >= UNLOAD_ANSWER)) {
            t.asking_unload.set(None);
            t.kept_since.set(Some(std::time::Instant::now()));
        }
        let asking = self.tabs.iter().filter(|t| t.asking_unload.get().is_some()).count() as u32;
        let n = vergence_protocol::web::let_go(m.used, m.budget, m.short, m.pages, mine).saturating_sub(asking);
        let mut back: Vec<(&Tab, std::time::Instant)> = self
            .tabs
            .iter()
            .filter(live)
            .filter(|t| t.id != self.front && t.asking_unload.get().is_none() && !t.web.facts().playing)
            .filter(|t| !t.kept_since.get().is_some_and(|at| at.elapsed() < unload_after()))
            .filter_map(|t| t.back_since.get().map(|at| (t, at)))
            .filter(|(t, at)| m.short || !t.seen.get() || at.elapsed() >= unload_after())
            .collect();
        // Those never looked at first, then the one used longest ago.
        back.sort_by_key(|(t, at)| (t.seen.get(), *at));
        if n > 0 && std::env::var_os("VERGENCE_MEMORY_LOG").is_some_and(|v| v == "1") {
            eprintln!(
                "vergence-browser: memory: {mine} live tabs here, letting go of {} ({n} due)",
                n.min(back.len() as u32)
            );
        }
        for (t, _) in back.into_iter().take(n as usize) {
            let now = Some(std::time::Instant::now());
            t.asking_unload.set(now);
            t.asked_unload.set(now);
            t.web.may_unload();
        }
    }

    /// Where a drop on the bookmarks bar at `on` lands.
    fn mark_landing(&self, kinds: &[String], on: Option<DropOn<Msg>>) -> Option<drops::Landing> {
        let action = drops::action(kinds);
        let on = on.filter(|_| action != vergence_ui::DROP_NONE)?;
        let spot = match on.message {
            Msg::MarkMenu(id) => drops::Spot::Item(id, on.across),
            Msg::MarksGround => drops::Spot::End(BOOKMARKS_TOOLBAR),
            _ => return None,
        };
        let list = self.front_tab()?.web.facts().bookmarks?;
        let moved = self.library.borrow().dragging.filter(|_| action == vergence_ui::DROP_MOVE);
        drops::landing(&list, spot, moved)
    }

    /// The tab `step` places along from the front one, round the ends.
    fn step_tab(&mut self, step: isize) {
        let n = self.tabs.len() as isize;
        let Some(i) = self.tabs.iter().position(|t| t.id == self.front) else { return };
        if n > 1 {
            let id = self.tabs[(i as isize + step).rem_euclid(n) as usize].id;
            self.choose_tab(id);
        }
    }

    fn update_for(&mut self, message: Msg, window: &mut Window) {
        let web = self.front_tab().map(|t| t.web.clone());
        match message {
            Msg::Back => self.go_back(),
            Msg::Forward => self.go_forward(),
            Msg::Places(back) => self.ask_places(back, window),
            Msg::Reload => self.reload_front(),
            Msg::Stop => web.iter().for_each(WebView::stop),
            Msg::Address(a) => {
                self.address = a;
                self.typing = true;
            }
            Msg::Go => {
                self.leave_start();
                if !self.address.trim().is_empty() {
                    self.count_hint(|h| h.searches = h.searches.saturating_add(1));
                }
                let uri = to_uri(&self.address);
                let front = self.front;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == front) {
                    tab.leave_start();
                }
                if let Some(w) = web {
                    w.load(&uri);
                    // Typing goes to the page from now on.
                    w.take_keys(true);
                }
                self.address = uri;
                self.typing = false;
                self.let_go = true;
                self.panel = false;
                self.site_panel = false;
                self.downloads_panel = false;
                self.editing = None;
            }
            // The menu: the server's, with Navigate's commands, at the button.
            Msg::Star => self.star(),
            Msg::BookmarkName(name) => {
                if let Some(e) = &mut self.editing {
                    e.name = name;
                }
            }
            Msg::BookmarkFolder(i) => {
                if let Some(e) = &mut self.editing
                    && let Some((id, _)) = e.folders.get(i)
                {
                    e.folder = *id;
                }
            }
            Msg::BookmarkRemove => {
                if let Some(e) = &self.editing
                    && let Some(w) = &web
                {
                    w.remove_bookmark(e.id);
                }
                self.close_editor(false);
            }
            Msg::BookmarkCancel => self.close_editor(false),
            Msg::BookmarkDone => self.close_editor(true),
            Msg::MarkOpen(uri) => self.open_here(&uri),
            Msg::CertAdvanced => {
                let front = self.front;
                if let Some(r) = self.tabs.iter_mut().find(|t| t.id == front).and_then(|t| t.refused.as_mut()) {
                    r.advanced = !r.advanced;
                }
            }
            Msg::CertAccept => {
                let front = self.front;
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == front)
                    && t.refused.take().is_some()
                {
                    t.web.accept_certificate();
                    t.web.take_keys(true);
                }
            }
            Msg::CertBack => self.go_back(),
            Msg::MarkFolder(id) => self.mark_menu(id, window),
            Msg::MarkMore => {
                // Those that didn't fit, as a menu of the Toolbar folder's
                // items from the first one left out.
                let Some(list) = self.front_tab().and_then(|t| t.web.facts().bookmarks) else { return };
                let shown = marks_fitting(&list, self.size.0);
                self.mark_lines.clear();
                let mut lines = Vec::new();
                for b in list.in_folder(BOOKMARKS_TOOLBAR).skip(shown).take(MAX_MARK_LINES) {
                    lines.push(mark_line(&list, b, true, &mut self.mark_lines));
                }
                // Straight down from », its right edge lined up with the
                // button's: » sits at the bar's end, so the menu stays in
                // the window.
                let right = window.from().map_or(self.size.0 - 4.0, |(x, _, w, _)| x + w);
                let x = (right - vergence_look::MENU_W).max(0.0);
                window.menu(x, self.top.get() + BAR_H + MARKS_H, lines);
            }
            Msg::MarkDrag(id) => {
                let facts = self.front_tab().map(|t| t.web.facts()).unwrap_or_default();
                if let Some(b) = facts.bookmarks.as_ref().and_then(|l| l.get(id)) {
                    self.library.borrow_mut().dragging = Some(id);
                    window.start_drag(&mark_name(b), drops::mark(b));
                }
            }
            // Only ever under a drag.
            Msg::MarksGround => {}
            Msg::MarkMenu(id) => {
                let Some(list) = self.front_tab().and_then(|t| t.web.facts().bookmarks) else { return };
                let Some(b) = list.get(id) else { return };
                let removable = !b.folder || list.in_folder(id).next().is_none();
                self.mark_item = Some(id);
                let (x, y) = self.right_at;
                window.menu(
                    x,
                    y,
                    vec![
                        MenuLine::item(cmd::MARK_OPEN_TAB, "Open in New Tab", "").enabled(!b.folder),
                        MenuLine::item(cmd::MARK_EDIT, "Edit…", ""),
                        MenuLine::item(cmd::MARK_REMOVE, "Remove", "").enabled(removable),
                    ],
                );
            }
            Msg::SitePanel => {
                self.close_editor(true);
                self.site_panel = !self.site_panel;
                self.downloads_panel = false;
                self.panel = false;
                if self.site_panel
                    && let Some(w) = web
                {
                    w.take_keys(false);
                }
            }
            Msg::SiteDrag => {
                let facts = self.front_tab().map(|t| t.web.facts()).unwrap_or_default();
                if facts.uri.starts_with("http://") || facts.uri.starts_with("https://") {
                    let title = if facts.title.is_empty() {
                        vergence_browser::site_of(&facts.uri)
                    } else {
                        facts.title.clone()
                    };
                    window.start_drag(&title, drops::page(&facts.uri, &title));
                }
            }
            Msg::ProtectionSettings => {
                self.panel = false;
                self.open_settings(Some("Protection"), window);
            }
            Msg::Shield => {
                self.close_editor(true);
                self.site_panel = false;
                self.downloads_panel = false;
                self.panel = !self.panel;
                if self.panel {
                    self.count_hint(|h| h.shield = h.shield.saturating_add(1));
                }
                // The keyboard to the window while the panel is open (Escape
                // closes it), whether the shield was clicked or pressed by an agent.
                if self.panel
                    && let Some(w) = web
                {
                    w.take_keys(false);
                }
            }
            Msg::FindTyped(text) => {
                if let Some(f) = &mut self.finding {
                    f.text = text;
                }
                self.find_again();
            }
            Msg::FindNext => self.find_step(false),
            Msg::FindPrevious => self.find_step(true),
            Msg::FindCase => {
                if let Some(f) = &mut self.finding {
                    f.case = !f.case;
                }
                self.find_again();
            }
            Msg::FindClose => self.find_close(),
            Msg::Downloads => self.toggle_downloads(),
            Msg::DownloadAct(id) => self.download_act(id),
            Msg::DownloadOpen(id) => self.download_open(id),
            Msg::DownloadMenu(id) => {
                let Some(e) = self.download(id) else { return };
                let there = e.state == DownloadState::Done && std::path::Path::new(&e.path).exists();
                let program = vergence_types::origin::is_program(&downloads::name(&e));
                let lines = vec![
                    MenuLine::item(cmd::DL_OPEN, "Open", "").enabled(there && !program),
                    MenuLine::item(cmd::DL_SHOW, "Show in FileView", "").enabled(there),
                    MenuLine::item(cmd::DL_COPY_PATH, "Copy Path", "").enabled(there),
                    MenuLine::item(cmd::DL_COPY_ADDRESS, "Copy Download Address", "").enabled(!e.uri.is_empty()),
                    MenuLine::item(cmd::DL_REMOVE, "Remove from List", "").enabled(e.state != DownloadState::Running),
                ];
                self.download_item = Some(id);
                let (x, y) = self.right_at;
                window.menu(x, y, lines);
            }
            Msg::DownloadsFolder => {
                self.downloads_panel = false;
                if let Some(d) = downloads_dir().filter(|d| std::fs::create_dir_all(d).is_ok()) {
                    self.start_program("vergence-files", "FileView", &d.to_string_lossy());
                }
            }
            Msg::DownloadsAll => {
                self.downloads_panel = false;
                vergence_widgets::transfers::show(APP_ID);
            }
            Msg::DownloadsClear => {
                if let Some(t) = self.front_tab() {
                    t.web.clear_downloads();
                }
            }
            Msg::Protect(on) => {
                web.iter().for_each(|w| w.set_protection(on));
                self.just_on = on;
            }
            resume @ (Msg::Resume(_) | Msg::ResumeAt(..)) => {
                self.leave_start();
                let front = self.front;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == front) {
                    tab.leave_start();
                    match &resume {
                        Msg::ResumeAt(id, uri) => tab.web.resume_trail_at(*id, uri),
                        Msg::Resume(id) => tab.web.resume_trail(*id),
                        _ => {}
                    }
                    tab.web.take_keys(true);
                }
                self.typing = false;
                self.let_go = true;
                self.renaming = None;
            }
            Msg::CloseTrail(id) => {
                if let Some(w) = web {
                    w.close_trail(id);
                    w.trails("");
                    if !self.trail_query.trim().is_empty() {
                        w.trails(self.trail_query.trim());
                    }
                }
                if self.renaming.as_ref().is_some_and(|(r, _)| *r == id) {
                    self.renaming = None;
                }
            }
            Msg::Rename(id) => {
                self.renaming = Some((id, String::new()));
                self.to_rename = true;
            }
            Msg::RenameText(text) => {
                if let Some((_, t)) = &mut self.renaming {
                    *t = text;
                }
            }
            // An empty name: named from its pages again.
            Msg::RenameDone => {
                if let (Some((id, name)), Some(w)) = (self.renaming.take(), web) {
                    w.rename_trail(id, name.trim());
                    w.trails("");
                }
                self.to_address = true;
            }
            Msg::FindTrails(words) => {
                self.trail_query = words;
                let q = self.trail_query.trim();
                if !q.is_empty()
                    && let Some(w) = web
                {
                    w.trails(q);
                }
            }
            Msg::PageMenu(trail, uri, branch) => {
                let (x, y) = self.right_at;
                self.page_menu = Some((trail, uri));
                window.menu(
                    x,
                    y,
                    vec![
                        MenuLine::item(cmd::OPEN_PAGE, "Open", ""),
                        MenuLine::item(cmd::OPEN_PAGE_TAB, "Open in New Tab", ""),
                        MenuLine::Item {
                            id: cmd::REMOVE_BRANCH,
                            label: "Remove This Branch".into(),
                            keys: String::new(),
                            enabled: branch,
                            checked: None,
                        },
                    ],
                );
            }
            Msg::OpenWatched(uri) => {
                self.leave_start();
                let front = self.front;
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == front) {
                    tab.leave_start();
                    tab.web.load(&uri);
                    tab.web.take_keys(true);
                }
                self.address = uri;
                self.typing = false;
                self.let_go = true;
            }
            Msg::SetWatch(id, every, notify) => web.iter().for_each(|w| w.set_watch(id, every, notify)),
            Msg::Unwatch(id) => web.iter().for_each(|w| w.unwatch(id)),
            Msg::CheckNow => web.iter().for_each(WebView::check_watches),
            Msg::ZoomReset => self.zoom_front(None),
            Msg::Fold(section) => {
                let hidden = match section {
                    start::Section::Changes => &mut self.prefs.hide_changes,
                    start::Section::Trails => &mut self.prefs.hide_trails,
                    start::Section::Report => &mut self.prefs.hide_report,
                };
                *hidden = !*hidden;
                self.save_prefs();
            }
            Msg::AllTrails => self.all_trails = !self.all_trails,
            Msg::CloseNote(id) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.note = None;
                    tab.warning = None;
                }
            }
            Msg::Pick(id, touch) => {
                use vergence_widgets::Touch;
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else { return };
                let (k, web) = (page_scale(tab), tab.web.clone());
                let Some(p) = tab.picking.as_mut() else { return };
                match touch {
                    Touch::Press { x, y } => *p = Pick { start: Some((x, y)), now: (x, y), ..Pick::default() },
                    Touch::Move { x, y, .. } => p.now = (x, y),
                    Touch::Release { x, y } => {
                        if let Some(s) = p.start.take() {
                            let mut a = area_between(s, (x, y));
                            // A click: the part under it.
                            if a.2 < 4.0 && a.3 < 4.0 {
                                a = (x, y, 0.0, 0.0);
                            }
                            p.asked = Some(a);
                            let (x, y, w, h) = (a.0 / k, a.1 / k, a.2 / k, a.3 / k);
                            web.watch_area(x as f64, y as f64, w as f64, h as f64, false);
                        }
                    }
                    Touch::Leave => {}
                }
            }
            Msg::PickWatch(id) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    let k = page_scale(tab);
                    if let Some(a) = tab.picking.take().and_then(|p| p.asked) {
                        let (x, y, w, h) = (a.0 / k, a.1 / k, a.2 / k, a.3 / k);
                        tab.web.watch_area(x as f64, y as f64, w as f64, h as f64, true);
                    }
                    tab.web.take_keys(true);
                }
            }
            Msg::PickAgain(id) => {
                if let Some(p) = self.tabs.iter_mut().find(|t| t.id == id).and_then(|t| t.picking.as_mut()) {
                    *p = Pick::default();
                }
            }
            Msg::PickCancel(id) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.picking = None;
                    tab.web.take_keys(true);
                }
            }
            Msg::ProtectSite(site, on) => {
                if let Some(w) = web.filter(|_| !site.is_empty()) {
                    w.set_site_protection(&site, on);
                }
            }
            Msg::UpdateLists => web.iter().for_each(WebView::update_lists),
            Msg::KeepData(site, keep) => {
                if let Some(w) = web.filter(|_| !site.is_empty()) {
                    w.set_site_data(&site, Some(keep));
                }
            }
            Msg::ForgetSite(site) => {
                if let Some(w) = web.filter(|_| !site.is_empty()) {
                    w.forget_site(&site);
                }
            }
            Msg::ForgetPermission(site, kind) => {
                if let Some(w) = web.filter(|_| !site.is_empty()) {
                    w.forget_permission(&site, &kind);
                }
            }
            Msg::CloseUnplayable(id) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.unplayable = None;
                    tab.unplayable_closed = true;
                }
            }
            Msg::Autoplay(site, allow) => {
                if let Some(w) = web.filter(|_| !site.is_empty()) {
                    w.set_site_autoplay(&site, allow);
                }
            }
            Msg::Permit(id, ask, yes) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.asks.retain(|a| a.id != ask);
                    tab.web.answer_and_remember(ask, yes);
                }
            }
        }
    }
}

impl Navigate {
    /// What the window keeps from going idle (screen hold milestone 1): the
    /// screens, while the front tab plays a video that is watched and the
    /// window can be seen; the machine alone, while any tab plays sound.
    /// The toolkit tells the server only when this changes.
    fn keep_awake(&self, window: &mut Window) {
        let front = self.tabs.iter().find(|t| t.id == self.front);
        let (hold, why) = if !self.unseen && front.is_some_and(|t| t.web.facts().video) {
            (vergence_ui::Hold::Screens, "playing a video")
        } else if self.tabs.iter().any(|t| {
            let f = t.web.facts();
            f.sound && !f.muted
        }) {
            (vergence_ui::Hold::Machine, "playing sound")
        } else {
            (vergence_ui::Hold::None, "")
        };
        window.hold(hold, why);
    }
}

impl Program for Navigate {
    fn focus_moved(&mut self, name: Option<String>) {
        self.address_focus = name.as_deref() == Some("Address");
    }

    type Message = Msg;

    /// The desktop's look; no spelling marks (addresses are not words, as
    /// FileView's names are not).
    fn theme(&self) -> Theme {
        // Asked each time the view is built: a look at the file's time, and
        // the file again only when it was written since.
        let written = desktop_written();
        if written != self.desktop.borrow().1 {
            *self.desktop.borrow_mut() = desktop_text();
        }
        let t = Theme::from_desktop(&self.desktop.borrow().0, false, "[browser]");
        // A point larger: the address is read and typed all day.
        Theme { spell: false, text_size: t.text_size + 1.0, ..t }
    }

    fn focus_to(&mut self) -> Option<Option<String>> {
        if std::mem::take(&mut self.to_rename) {
            self.to_address = false;
            return Some(Some("Trail name".into()));
        }
        if std::mem::take(&mut self.to_address) {
            self.let_go = false;
            return Some(Some("Address".into()));
        }
        std::mem::take(&mut self.let_go).then_some(None)
    }

    /// Escape, ahead of the widgets: it lets go of what is under way, the
    /// innermost first.
    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        let Input::Key { sym, pressed: true, modifiers, .. } = input else { return None };
        // Escape leaves a page's fullscreen (when the page did not take it).
        if *sym == 0xff1b && self.fullscreen && !modifiers.ctrl && !modifiers.alt && !modifiers.logo {
            if let Some(t) = self.front_tab() {
                t.web.leave_fullscreen();
            }
            self.set_fullscreen(false, window);
            return Some(true);
        }
        // Escape closes Watch Part of This Page…'s picker.
        if *sym == 0xff1b && !modifiers.ctrl && !modifiers.alt && !modifiers.logo {
            let front = self.front;
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == front && t.picking.is_some()) {
                t.picking = None;
                t.web.take_keys(true);
                return Some(true);
            }
        }
        // Escape while typing an address: the page's own back in the field.
        if *sym == 0xff1b
            && self.typing
            && !self.panel
            && self.editing.is_none()
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.logo
        {
            self.show_front_address();
            return Some(true);
        }
        // Escape closes Find in Page.
        if *sym == 0xff1b && self.finding.is_some() && !modifiers.ctrl && !modifiers.alt && !modifiers.logo {
            self.find_close();
            return Some(true);
        }
        // Escape closes the star's editor, keeping nothing typed in it.
        if *sym == 0xff1b && self.editing.is_some() && !modifiers.ctrl && !modifiers.alt && !modifiers.logo {
            self.close_editor(false);
            return Some(true);
        }
        // Escape closes Protection's panel.
        if *sym == 0xff1b
            && (self.panel || self.downloads_panel)
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.logo
        {
            self.panel = false;
            self.site_panel = false;
            self.downloads_panel = false;
            // The keyboard back to the page the panel took it from (the
            // address field on the start page).
            if let Some(t) = self.front_tab() {
                t.web.take_keys(!t.start);
                self.to_address = t.start;
            }
            return Some(true);
        }
        // Escape stops the page loading, as the Stop button does (while the
        // page has the keyboard, the web service does it).
        if *sym == 0xff1b
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.logo
            && let Some(t) = self.front_tab().filter(|t| !t.start && t.web.facts().progress.1)
        {
            t.web.stop();
            return Some(true);
        }
        // The commands' keys (Ctrl+T, Ctrl+L, Ctrl+R and F5, the tab keys,
        // Alt+Left and the rest) come as commands, from the table in
        // `commands`: from the toolkit while Navigate has the keyboard, from
        // the server while a page has it.
        None
    }

    fn title(&self) -> String {
        // The start page is Navigate's own, whatever page waits behind it.
        // A page let go of, or coming again, keeps the title it had.
        let title = |t: &Tab| match &t.unloaded {
            Some((_, title)) => title.clone(),
            None => {
                let f = t.web.facts();
                if f.title.is_empty() && (f.uri.is_empty() || f.uri == t.known.0) { t.known.1.clone() } else { f.title }
            }
        };
        match self.front_tab().filter(|t| !t.start).map(title).filter(|t| !t.is_empty()) {
            Some(t) => format!("{t} — {NAME}"),
            None => NAME.into(),
        }
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn under_bar(&self) -> bool {
        true
    }

    fn bar(&self) -> Option<Bar> {
        // The tabs, in the middle of the bar's row.
        let middle = vergence_ui::BarMiddle::Tabs {
            tabs: self
                .tabs
                .iter()
                .map(|t| BarTab {
                    id: t.id,
                    title: Navigate::tab_title(t),
                    closable: true,
                    alert: false,
                    edited: false,
                    // A speaker while its page plays sound (or is muted mid-play).
                    sound: {
                        let f = t.web.facts();
                        f.playing.then_some(f.muted)
                    },
                    attention: false,
                })
                .collect(),
            front: self.front,
            plus: true,
            accent: self.page_tone.get(),
            // A tab's menu, after the server's own lines.
            menu: if self.closed.is_empty() {
                Vec::new()
            } else {
                vec![vergence_ui::BarMenuEntry { id: TAB_MENU_REOPEN, label: "Reopen Closed Tab".into() }]
            },
        };
        // No look of its own, Mood Lighting on or off: a program's own ground
        // is solid, and the page should show through the bar's frost.
        Some(Bar::Row { lead: Vec::new(), middle, trail: Vec::new(), from: 0.0, look: None, hidden: false, height: 0 })
    }

    fn tab(&mut self, event: TabEvent, window: &mut Window) {
        match event {
            // Its speaker: muted, or heard again.
            TabEvent::Mute(id) => {
                if let Some(t) = self.tabs.iter().find(|t| t.id == id) {
                    let muted = t.web.facts().muted;
                    t.web.mute(!muted);
                }
            }
            TabEvent::Chosen(id) => self.choose_tab(id),
            TabEvent::Close(id) => self.close_tab(id, window),
            TabEvent::CloseOthers(id) => {
                let (keep, gone): (Vec<Tab>, Vec<Tab>) =
                    std::mem::take(&mut self.tabs).into_iter().partition(|t| t.id == id);
                self.tabs = keep;
                for t in gone {
                    self.remember_closed(t);
                }
                self.front = id;
                self.show_front_address();
            }
            TabEvent::New => self.open_tab(None),
            TabEvent::Moved { tab, to } => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    let t = self.tabs.remove(i);
                    let to = (to as usize).min(self.tabs.len());
                    self.tabs.insert(to, t);
                }
            }
            // Tabs between windows wait for Navigate's own windows (a page's
            // region belongs to one window).
            TabEvent::Menu { entry: TAB_MENU_REOPEN, .. } => self.reopen_tab(),
            TabEvent::Out { .. } | TabEvent::Join { .. } | TabEvent::Menu { .. } => {}
        }
        self.check_fullscreen(window);
        window.redraw();
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let facts = self.front_tab().map(|t| t.web.facts()).unwrap_or_default();
        let loading = facts.progress.1;
        // The address field as it was, full width (navigate look milestone 1):
        // the site alone until it has the keyboard (the whole address then),
        // and the page's zoom and the star inside its frame at the right, as
        // they belong to the page in it (Firefox's, Safari's). The field is
        // bare and framed here, with them.
        let shown = if self.typing || self.address_focus {
            self.address.clone()
        } else {
            vergence_browser::site_of(&self.address)
        };
        let star_el = match self.front_tab().filter(|t| !t.start && bookmarkable(&facts.uri)) {
            Some(_) => star(facts.bookmarks.as_ref().is_some_and(|b| b.of_uri(&facts.uri).next().is_some())),
            None => space().width(Length::Fixed(0.0)),
        };
        // The page's zoom when not its own size: clicked, back to it.
        let zoom_el = match self.front_tab().map(|t| t.zoomed.get().0).filter(|z| (z - 1.0).abs() > 0.001) {
            Some(z) => vergence_widgets::button(label(format!("{}%", (z * 100.0).round())).size(12.0).weight(600))
                .look(vergence_widgets::ButtonLook::Plain)
                .height(Length::Fixed(TOOL))
                .name(format!("Zoom {}%: back to the page's own size", (z * 100.0).round()))
                .on_press(Msg::ZoomReset),
            None => space().width(Length::Fixed(0.0)),
        };
        // The pages' style: dark while Navigate is, if they follow it.
        let pages = (t.dark && self.prefs.pages_follow, self.tabs.len());
        if self.pages_told.get() != Some(pages)
            && let Some(tab) = self.front_tab()
        {
            tab.web.set_pages_dark(pages.0);
            self.pages_told.set(Some(pages));
        }
        // The toolbar's tones, light or dark: the accent's, shaded by the
        // page in front's color (not the start page's or a warning's).
        let tones = self.front_tab().map(|tab| {
            let page = (!tab.start && tab.refused.is_none()).then_some(facts.page_color).flatten();
            page_tones(page, self.prefs.page_color_strength(), style_ground(t.accent, t.dark), t.dark)
        });
        // Faded to at the person's speed, never jumped to (subtle: not to
        // draw the eye): a new page, its first color, a look again once
        // scrolled. A fade starts only when where it is going changes: a
        // page tells its color again and again while it loads, and each
        // telling starting it over (at the ease's slow start) held the
        // toolbar nearly still. Another tab chosen is at once: its toolbar
        // should match it.
        let target = tones;
        let drawn = self.drawn_tones.get();
        let now = std::time::Instant::now();
        let mut fade = self.fade.get().filter(|f| f.tab == self.front);
        if fade.map_or(drawn, |f| f.to) != target {
            fade = (self.drawn_for.get() == Some(self.front)).then_some(Fade {
                from: drawn,
                to: target,
                tab: self.front,
                at: now,
            });
        }
        let fade_for = self.prefs.page_color_fade();
        let tones = match fade {
            Some(f) if f.from != f.to && now.saturating_duration_since(f.at) < fade_for => Some(f.tones(now, fade_for)),
            _ => {
                fade = None;
                target
            }
        };
        self.fade.set(fade);
        self.drawn_for.set(Some(self.front));
        self.drawn_tones.set(tones);
        self.tones_at.set(now);
        self.page_tone.set(tones.map(|x| (x.tab.r as u32) << 16 | (x.tab.g as u32) << 8 | x.tab.b as u32));
        let address = panel(
            stack(vec![
                row(vec![
                    site_icon(facts.security, self.site_panel),
                    field(shown, Msg::Address)
                        .placeholder("Search or type an address")
                        .on_submit(Msg::Go)
                        .name("Address")
                        .bare()
                        .width(Length::FILL)
                        .height(Length::Fixed(FIELD_H)),
                    zoom_el,
                    star_el,
                ])
                .spacing(2.0)
                .align(vergence_widgets::Align::Center)
                .width(Length::FILL),
                // The load line along its bottom edge, in the accent.
                self.load.element(t.accent, std::time::Instant::now()),
            ])
            // As wide as the field (a stack shrinks to what it holds, and the
            // address would have none of the room).
            .width(Length::FILL),
        )
        .color(tones.map_or(field_ground(t.dark), |x| x.field))
        .edge(if self.address_focus { t.accent } else { t.line }, if self.address_focus { 2.0 } else { 1.0 })
        .radius(6.0)
        .padding(Padding { top: 0.0, bottom: 0.0, left: 4.0, right: 4.0 })
        .width(Length::FILL)
        .height(Length::Fixed(FIELD_H));
        let mut tools = vec![
            toolbar::group(vec![
                with_places(tool(Icon::Back, "Back", self.can_back().then_some(Msg::Back)), true, self.can_back()),
                with_places(
                    tool(Icon::Forward, "Forward", self.can_forward().then_some(Msg::Forward)),
                    false,
                    self.can_forward(),
                ),
                if loading {
                    tool(Icon::Remove, "Stop", Some(Msg::Stop))
                } else {
                    tool(Icon::Reload, "Reload", Some(Msg::Reload))
                },
            ]),
            address,
        ];
        // The downloads' button, once there is something to say: its arrow
        // fills as they come, and its panel is where each is acted on.
        if self.downloads_shown {
            tools.push(downloads_button(downloads::vessel(&self.downloads), self.downloads_panel));
        }
        // Protection's shield: its panel, shaded while open; the last
        // thing (the load line in the field says a page is coming).
        tools.push(shield(facts.blocked, self.panel));
        // The glass: the bar and the toolbar, frosted by the server over the
        // page, which scrolls up under them (its top inset the same height).
        self.top.set(t.top);
        // Fullscreen: the page alone, nothing over it and nothing under glass.
        let glass = if self.fullscreen { 0.0 } else { t.top + self.page_glass_h() };
        // Every tab's page is laid out over the whole window, under the
        // glass; those in back at no size, so they keep their pages hidden.
        let mut pages: Vec<Element<Msg>> = self
            .tabs
            .iter()
            .map(|tab| {
                // Find in Page's strip stands over its tab's page too: that
                // page is laid out below it while it is open.
                let finding = !self.fullscreen && self.finding.as_ref().is_some_and(|f| f.tab == tab.id);
                let glass = glass + if finding { FIND_H } else { 0.0 };
                if tab.inset.get() != glass {
                    tab.web.top_inset(glass as f64);
                    tab.inset.set(glass);
                }
                // (One that waits is not laid out: that would start the
                // service. In front, a plain ground is in its place.)
                if tab.resting {
                    let front = tab.id == self.front && !tab.on_start();
                    let size = if front { Length::FILL } else { Length::Fixed(0.0) };
                    let ground = drawing(|scene, _, r: Rect, t: &Theme| {
                        scene.fill(r, t.page);
                    });
                    return ground.width(size).height(size);
                }
                let v = web_view(&tab.web);
                if tab.id == self.front && !tab.on_start() && tab.refused.is_none() {
                    // Its last picture under it while it comes again: the
                    // page's region draws nothing till its first frame,
                    // which then covers the picture.
                    match &tab.showing {
                        Some((p, _)) => stack(vec![
                            picture(p.clone()).fit(Fit::Stretch).width(Length::FILL).height(Length::FILL),
                            v,
                        ])
                        .width(Length::FILL)
                        .height(Length::FILL),
                        None => v,
                    }
                } else {
                    v.width(Length::Fixed(0.0)).height(Length::Fixed(0.0))
                }
            })
            .collect();
        // Tabs held a moment by Clear History (leaving): their views at no size.
        pages.extend(
            self.leaving.iter().map(|tab| web_view(&tab.web).width(Length::Fixed(0.0)).height(Length::Fixed(0.0))),
        );
        // The link under the pointer, in a small card at the page's bottom
        // left while the pointer is on it (no status bar by default); with
        // no link there, the host a page is held up by, while it is.
        let said = if !facts.hovered.is_empty() {
            facts.hovered.clone()
        } else if !facts.waiting.is_empty() {
            format!("Waiting for {}…", facts.waiting)
        } else {
            String::new()
        };
        let hovered = if said.is_empty() {
            space().height(Length::Fixed(0.0))
        } else {
            row(vec![
                panel(label(said).size(12.0).elide())
                    .color(t.card)
                    .radius(6.0)
                    .padding(Padding::hv(4.0, 8.0))
                    .max_width(640.0),
                space().width(Length::FILL),
            ])
            .width(Length::FILL)
        };
        // Protection's panel under the shield, at the window's right; the
        // site icon's under it, at the left.
        let shield_panel = if self.site_panel && self.editing.is_none() {
            column(vec![
                space().height(Length::Fixed(6.0)),
                row(vec![space().width(Length::Fixed(104.0)), site_panel(&facts, t), space().width(Length::FILL)])
                    .width(Length::FILL),
            ])
            .width(Length::FILL)
        } else if let Some(e) = &self.editing {
            column(vec![
                space().height(Length::Fixed(6.0)),
                row(vec![space().width(Length::FILL), bookmark_editor(e, t), space().width(Length::Fixed(10.0))])
                    .width(Length::FILL),
            ])
            .width(Length::FILL)
        } else if self.panel {
            column(vec![
                space().height(Length::Fixed(6.0)),
                row(vec![space().width(Length::FILL), protection_panel(&facts, t), space().width(Length::Fixed(10.0))])
                    .width(Length::FILL),
            ])
            .width(Length::FILL)
        } else if self.downloads_panel {
            column(vec![
                space().height(Length::Fixed(6.0)),
                row(vec![
                    space().width(Length::FILL),
                    downloads_panel(&self.downloads, t),
                    space().width(Length::Fixed(10.0)),
                ])
                .width(Length::FILL),
            ])
            .width(Length::FILL)
        } else {
            space().height(Length::Fixed(0.0))
        };
        // A permission the front page asks for, in a bar under the toolbar.
        let asking = match self.front_tab().and_then(|tab| tab.asks.first().map(|a| (tab.id, a))) {
            Some((id, a)) => {
                panel(permission_bar(id, a, t)).padding(Padding { top: 6.0, bottom: 0.0, left: 10.0, right: 10.0 })
            }
            None => space().height(Length::Fixed(0.0)),
        };
        // A video that cannot play, under any permission request.
        let codec_note = match self.front_tab().and_then(|tab| tab.unplayable.map(|c| (tab.id, c))) {
            Some((id, c)) => {
                panel(unplayable_bar(id, c, t)).padding(Padding { top: 6.0, bottom: 0.0, left: 10.0, right: 10.0 })
            }
            None => space().height(Length::Fixed(0.0)),
        };
        // What was said of watching the front page.
        let watch_note = match self.front_tab().and_then(|tab| {
            let warning = tab.warning.as_ref().filter(|(_, at)| at.elapsed() < WARNING_FOR).map(|(w, _)| w.clone());
            warning.or_else(|| tab.note.clone()).map(|n| (tab.id, n))
        }) {
            Some((id, n)) => {
                panel(note_bar(id, n, t)).padding(Padding { top: 6.0, bottom: 0.0, left: 10.0, right: 10.0 })
            }
            None => space().height(Length::Fixed(0.0)),
        };
        if self.fullscreen {
            let mut layers = vec![stack(pages).width(Length::FILL).height(Length::FILL)];
            if self.fullscreen_at.is_some_and(|at| at.elapsed() < FULLSCREEN_NOTICE) {
                layers.push(fullscreen_notice(&facts.uri, t.top, t));
            }
            return stack(layers).width(Length::FILL).height(Length::FILL);
        }
        // The front tab's start page, or a refused page's warning, in its
        // page's place under the glass.
        let refused = self.front_tab().filter(|tab| !tab.start).and_then(|tab| tab.refused.as_ref());
        let start = match self.front_tab().filter(|tab| tab.on_start()) {
            None if refused.is_some() => cert_warning(refused.expect("checked"), t.top + self.glass_h(), t),
            Some(_) => {
                let protection = self.tabs.iter().find_map(|tab| tab.web.facts().protection);
                let blocked = facts.report.clone().or_else(|| self.tabs.iter().find_map(|tab| tab.web.facts().report));
                let report = start::Report {
                    protection: protection.as_ref(),
                    blocked: blocked.as_ref(),
                    just_on: self.just_on,
                    hidden: self.prefs.hide_report,
                };
                let found = facts.found_trails.as_ref().filter(|(q, _)| *q == self.trail_query.trim());
                let watches = start::WatchesView {
                    watches: facts.watches.as_deref(),
                    hidden: self.prefs.hide_changes,
                    pictures: &self.watch_pictures,
                };
                let trails = start::TrailsView {
                    open: facts.trails.as_ref().map(|(open, _)| open.as_slice()),
                    closed: facts.trails.as_ref().map_or(0, |(_, closed)| *closed),
                    query: &self.trail_query,
                    found: found.map(|(_, f)| f.as_slice()),
                    renaming: self.renaming.as_ref().map(|(id, text)| (*id, text.as_str())),
                    hidden: self.prefs.hide_trails,
                    most: self.prefs.trails_shown as usize,
                    all: self.all_trails,
                    // Under the toolbar, the section's name and the line
                    // under the cards, to the window's foot.
                    room: self.size.1 - (t.top + self.glass_h()) - 110.0,
                };
                // Mood Lighting on the start page: a soft tone of the
                // wallpaper behind the window let down into the page, as the
                // desktop looks (the accent's, the toolbar's own, where the
                // server tells none: an older one, or the tint switched off).
                // In the dark style, the dark ground's tone.
                let lit = self.prefs.page_color.then(|| {
                    let g = style_ground(t.wallpaper.unwrap_or(t.accent), t.dark);
                    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * START_WASH).round() as u8;
                    vergence_scene::Color::rgb(m(t.page.r, g.0), m(t.page.g, g.1), m(t.page.b, g.2))
                });
                let top = t.top + self.glass_h() - BAR_H;
                start::start_page(&report, &watches, &trails, self.hints, (top, self.size.0), lit, t)
            }
            None => space().height(Length::Fixed(0.0)),
        };
        let marks = match facts.bookmarks.as_ref().filter(|_| self.marks_shown()) {
            Some(list) => Some(marks_bar(list, self.size.0, None, self.landing, t)),
            None if self.marks_shown() => Some(space().height(Length::Fixed(MARKS_H - 1.0))),
            None => None,
        };
        // Find in Page's bar, for the tab it was opened on.
        let finding = match self.finding.as_ref().filter(|f| f.tab == self.front) {
            Some(f) => find_bar(f, t),
            None => space().height(Length::Fixed(0.0)),
        };
        let over = column(vec![
            nav_toolbar(tools, marks, tones.as_ref(), t),
            finding,
            asking,
            codec_note,
            watch_note,
            shield_panel,
            space().height(Length::FILL),
            hovered,
        ])
        .width(Length::FILL)
        .height(Length::FILL);
        let mut layers = vec![stack(pages).width(Length::FILL).height(Length::FILL), start, over];
        // Watch Part of This Page…'s picker over the front page, under the glass.
        if let Some((id, p)) = self
            .front_tab()
            .filter(|tab| !tab.on_start() && tab.refused.is_none())
            .and_then(|tab| tab.picking.clone().map(|p| (tab.id, p)))
        {
            layers.push(
                column(vec![space().height(Length::Fixed(glass)), pick_layer(id, p, t)])
                    .width(Length::FILL)
                    .height(Length::FILL),
            );
        }
        stack(layers).width(Length::FILL).height(Length::FILL)
    }

    fn update(&mut self, message: Msg, window: &mut Window) {
        self.update_for(message, window);
        self.show_front();
        self.keep_awake(window);
    }

    fn seen(&mut self, seen: bool, window: &mut Window) {
        self.unseen = !seen;
        self.keep_awake(window);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // What the person said to closing with downloads still coming.
        if let Some(said) = self.close_said.take() {
            self.close_asking = false;
            if said == vergence_widgets::ask::Said::Go {
                self.close_ok = true;
                window.close();
                return true;
            }
        }
        let resized = std::mem::take(&mut self.resized);
        // Addresses another start handed over: each a new tab in front, the window brought forward.
        let handed: Vec<String> = std::mem::take(&mut *self.handed.lock().unwrap_or_else(|e| e.into_inner()));
        for uri in &handed {
            self.open_tab(Some(uri));
        }
        if !handed.is_empty() {
            window.activate();
        }
        // desktop.toml's time looked at on a timer only where nothing tells
        // it was written (an older server).
        if !self.desktop_armed && !vergence_ui::desktop_told() {
            self.desktop_armed = true;
            window.wake_after(timer::DESKTOP, DESKTOP_EVERY);
        }
        let changed = self.woken_pages(window) || !handed.is_empty() || resized;
        self.keep_awake(window);
        changed
    }

    fn drag_over_on(
        &mut self,
        _x: f32,
        _y: f32,
        kinds: &[String],
        _keys: vergence_ui::DragKeys,
        on: Option<DropOn<Msg>>,
    ) -> u8 {
        self.landing = self.mark_landing(kinds, on);
        self.landing.map_or(vergence_ui::DROP_NONE, |_| drops::action(kinds))
    }

    fn drag_left(&mut self) {
        self.landing = None;
    }

    /// A bookmark or a page let go on the bookmarks bar.
    fn dropped_on(
        &mut self,
        _x: f32,
        _y: f32,
        _action: u8,
        items: &[(String, Vec<u8>)],
        on: Option<DropOn<Msg>>,
        _window: &mut Window,
    ) {
        self.landing = None;
        let kinds: Vec<String> = items.iter().map(|(k, _)| k.clone()).collect();
        let (Some(l), Some(t)) = (self.mark_landing(&kinds, on), self.front_tab()) else { return };
        match drops::dropped(items) {
            Some(drops::Dropped::Mark(id)) => t.web.move_bookmark(id, l.folder, l.index as u32),
            Some(drops::Dropped::Page { name, uri }) => t.web.add_bookmark_at(l.folder, l.index as u32, &name, &uri),
            None => {}
        }
    }

    fn drag_ended(&mut self, _action: u8, _window: &mut Window) {
        self.landing = None;
        self.library.borrow_mut().dragging = None;
    }

    /// Protection's panel closes when the window lets go of the keyboard
    /// (a click in the page, another window), as a menu would, and at a
    /// click anywhere in the window but the panel and the shield.
    fn saw(&mut self, input: &Input) {
        // Whether Navigate is in front: a download that ends while it is
        // not is told by a notification.
        if let Input::Focus(on) = input {
            self.focused = *on;
        }
        match input {
            // Closed in the state alone, the panel stayed drawn until something
            // else made the view again: it is made again now.
            // The mouse's side buttons over the start page (the page's own
            // are the page's): Forward to the page kept behind it.
            Input::Button { button: vergence_ui::Button::Other(0x114), pressed: true, .. }
                if self.front_tab().is_some_and(|t| t.start && t.start_ahead) =>
            {
                self.side_forward = true;
            }
            // And Back over a certificate's warning, in the page's place.
            Input::Button { button: vergence_ui::Button::Other(0x113), pressed: true, .. }
                if self.front_tab().is_some_and(|t| !t.start && t.refused.is_some()) =>
            {
                self.side_back = true;
            }
            // Where a right click was: a menu it opens is put there.
            Input::Button { button: vergence_ui::Button::Right, pressed: true, x, y, .. } => {
                self.right_at = (*x, *y);
            }
            Input::Focus(false) if self.panel || self.downloads_panel => {
                self.panel = false;
                self.site_panel = false;
                self.downloads_panel = false;
                self.panel_closed = true;
            }
            Input::Button { pressed: true, x, y, .. } if self.editing.is_some() => {
                let (w, bar) = (self.size.0, self.top.get() + self.glass_h());
                let under = *y >= bar && *x >= w - 10.0 - PANEL_W && *x <= w - 10.0;
                if !under {
                    self.close_editor(true);
                    if *y < bar {
                        self.editing_closed_at = Some(std::time::Instant::now());
                    }
                    self.panel_closed = true;
                }
            }
            Input::Button { pressed: true, x, y, .. } if self.downloads_panel => {
                let (w, bar) = (self.size.0, self.top.get() + self.glass_h());
                let under = *y >= bar && *x >= w - 10.0 - DOWNLOADS_W && *x <= w - 10.0;
                if !under {
                    self.downloads_panel = false;
                    if *y < bar {
                        self.downloads_closed_at = Some(std::time::Instant::now());
                    }
                    self.panel_closed = true;
                }
            }
            Input::Button { pressed: true, x, y, .. } if self.panel => {
                let (w, bar) = (self.size.0, self.top.get() + BAR_H);
                let shield_x = w - start::SHIELD_FROM_RIGHT;
                let on_shield = *y < bar && (*x - shield_x).abs() <= TOOL / 2.0;
                let under = *y >= bar && *x >= w - 10.0 - PANEL_W && *x <= w - 10.0;
                if !on_shield && !under {
                    self.panel = false;
                    self.site_panel = false;
                    self.downloads_panel = false;
                    self.panel_closed = true;
                }
            }
            _ => {}
        }
    }

    /// A timer of Navigate's: the view made again (Allow alive, the notice gone).
    /// A trackpad's pinch zooms the front page by Ctrl+plus's and
    /// Ctrl+minus's steps, kept for its site as they are.
    /// (Over the toolbar; over the page the web service passes it on, and
    /// woken_pages does the same with it.)
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Pinch { scale, phase, .. } = input else { return false };
        let changed = self.pinch(*scale, *phase);
        if changed {
            window.redraw();
        }
        changed
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        if id == timer::DESKTOP {
            window.wake_after(timer::DESKTOP, DESKTOP_EVERY);
            // Made again only when it was written (theme() reads it then).
            return desktop_written() != self.desktop.borrow().1;
        }
        if id == timer::UNLOAD {
            self.unload_armed = false;
            self.look_to_unload();
            self.arm_unload(window);
            return false;
        }
        if id == timer::NETWORK {
            self.network_armed = false;
            self.look_for_network(window);
            return false;
        }
        if id == timer::KEEP {
            let _ = self.keep(false);
            return false;
        }
        matches!(id, timer::ALLOW | timer::NOTICE | timer::WARNING | timer::ARRIVING)
    }

    fn saw_changed(&mut self) -> bool {
        if std::mem::take(&mut self.side_forward) {
            self.go_forward();
            return true;
        }
        if std::mem::take(&mut self.side_back) {
            self.go_back();
            return true;
        }
        std::mem::take(&mut self.panel_closed)
    }

    fn waker(&mut self, waker: vergence_widgets::Waker) {
        if let Some(l) = self.listener.take() {
            let w = waker.clone();
            handoff::listen(l, self.handed.clone(), move || w.wake(), self.closing.clone());
        }
        self.library.borrow_mut().browser = Some(waker.clone());
        self.link.borrow_mut().browser = Some(waker);
    }

    fn session_ending(&mut self) {
        self.ending = Some(std::time::Instant::now());
        let _ = self.keep(true);
    }

    /// Closing it would end downloads: asked first (ask_to_stop).
    fn close_asked(&mut self, window: &mut Window) -> bool {
        !self.ask_to_stop(window)
    }

    /// Closed by the person: the next start is a new tab, not these.
    fn closed(&mut self) {
        self.closing.store(true, std::sync::atomic::Ordering::SeqCst);
        if self.holds_handoff {
            handoff::give_up();
        }
        if !vergence_widgets::session::ending(self.ending) {
            for k in self.place.iter().chain(&self.taken_up) {
                k.forget();
            }
        }
    }

    /// Its bar in its own style, so the glass and what stands on it agree.
    fn bar_style(&self) -> Option<vergence_ui::BarStyle> {
        Some(if self.theme().dark { vergence_ui::BarStyle::Dark } else { vergence_ui::BarStyle::Light })
    }

    fn animating(&self) -> bool {
        // The load line alone: Mood Lighting's fade steps now and then
        // (changes_at), and the fullscreen notice's end and a permission
        // bar's Allow coming alive have timers.
        self.load.moving(std::time::Instant::now())
    }

    fn changes_at(&self) -> Option<std::time::Instant> {
        let fade = self.fade.get().filter(|f| f.tab == self.front && f.from != f.to)?;
        let drawn = self.drawn_tones.get().unwrap_or(GRAY_TONES);
        fade.next_step(drawn, self.tones_at.get(), self.prefs.page_color_fade())
    }

    fn resized(&mut self, width: f32, height: f32) {
        if self.size != (width, height) {
            self.size = (width, height);
            self.resized = true;
            if let Some(w) = &self.link.borrow().browser {
                w.wake();
            }
        }
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        // In no menu (nine lines would crowd it), but keys all the same, and
        // listed with the others by F1. On whatever tabs there are: with no
        // such tab the page is not handed the key instead.
        let tab_keys = (0..8)
            .map(|i| C::own(cmd::TAB_AT + i, "", &format!("Tab {}", i + 1), &format!("Ctrl+{}", i + 1)))
            .chain([C::own(cmd::TAB_LAST, "", "Last tab", "Ctrl+9")]);
        // A page in front (not the start page), and whether it is still coming.
        let page = self.front_tab().is_some_and(|t| !t.on_start());
        let loading = self.front_tab().is_some_and(|t| t.web.facts().progress.1);
        let mut list = vec![
            C::role(cmd::NEW_TAB, Role::NewTab).featured(),
            C::role(cmd::NEW_WINDOW, Role::NewWindow).featured(),
            C::role(cmd::CLOSE_TAB, Role::CloseTab),
            C::own(cmd::REOPEN_TAB, "File", "Reopen closed tab", "Ctrl+Shift+T").enabled(!self.closed.is_empty()),
            C::own(cmd::SAVE_PAGE, "File", "Save Page As…", "Ctrl+S").enabled(page),
            C::role(cmd::FIND, Role::Find).enabled(page),
            C { keys: "Ctrl+G, F3".into(), ..C::role(cmd::FIND_NEXT, Role::FindNext).enabled(page) },
            C::own(cmd::FIND_PREVIOUS, "Edit", "Find previous", "Ctrl+Shift+G, Shift+F3").enabled(page),
            // Both of the usual keys, where Navigate has the keyboard or a
            // page does.
            C { keys: "Ctrl+Page Down, Ctrl+Tab".into(), ..C::role(cmd::NEXT_TAB, Role::NextTab) },
            C { keys: "Ctrl+Page Up, Ctrl+Shift+Tab".into(), ..C::role(cmd::PREVIOUS_TAB, Role::PreviousTab) },
            // F5 too, as browsers have it.
            C::own(cmd::RELOAD, "View", "Reload", "Ctrl+R, F5").featured(),
            // Its key is shown, not matched here: Escape is a plain key
            // (key_first, and the web service, stop the page for it).
            C::own(cmd::STOP, "View", "Stop", "Escape").enabled(loading),
            C::own(cmd::VIEW_SOURCE, "View", "Page Source", "Ctrl+U").enabled(page),
            // The toolbar's arrows, by the keys every app with places gone
            // through has.
            C::own(cmd::BACK, "Go", "Back", "Alt+Left").enabled(self.can_back()),
            C::own(cmd::FORWARD, "Go", "Forward", "Alt+Right").enabled(self.can_forward()),
            C::own(cmd::ADDRESS, "View", "Address", "Ctrl+L"),
            C::own(cmd::WATCH, "View", "Watch This Page", ""),
            C::own(cmd::BOOKMARK, "View", "Bookmark This Page", "Ctrl+D"),
            C::own(cmd::LIBRARY, "View", "Bookmarks", "Ctrl+Shift+O").featured(),
            C::own(cmd::HISTORY, "View", "History", "Ctrl+H").featured(),
            C::own(cmd::DOWNLOADS, "View", "Downloads", "Ctrl+J"),
            C::role(cmd::ZOOM_IN, Role::ZoomIn),
            C::role(cmd::ZOOM_OUT, Role::ZoomOut),
            C::role(cmd::ZOOM_RESET, Role::ZoomReset),
            C::role(cmd::SETTINGS, Role::Settings),
            C::role(cmd::FULLSCREEN, Role::FullScreen),
            C::role(cmd::ABOUT, Role::About),
        ];
        list.extend(tab_keys);
        Some((false, list))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::NEW_TAB => self.open_tab(None),
            cmd::CLOSE_TAB => self.close_tab(self.front, window),
            cmd::REOPEN_TAB => self.reopen_tab(),
            cmd::FIND => self.find_open(),
            // With no bar yet, the bar; with one, the match after or before.
            cmd::FIND_NEXT | cmd::FIND_PREVIOUS => {
                if self.finding.as_ref().is_some_and(|f| f.tab == self.front) {
                    self.find_step(id == cmd::FIND_PREVIOUS);
                } else {
                    self.find_open();
                }
            }
            cmd::SAVE_PAGE => self.page_choice(self.front, vergence_widgets::PageChoice::SavePage, window),
            cmd::VIEW_SOURCE => self.page_choice(self.front, vergence_widgets::PageChoice::ViewSource, window),
            // The menu's Stop (Escape itself is a plain key, never a command's:
            // key_first stops the page for it, or the web service while the
            // page has the keyboard).
            cmd::STOP => {
                if let Some(t) = self.front_tab() {
                    t.web.stop();
                }
            }
            cmd::OPEN_PAGE => {
                if let Some((_, uri)) = self.page_menu.take() {
                    let front = self.front;
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == front) {
                        tab.leave_start();
                        tab.web.load(&uri);
                        tab.web.take_keys(true);
                    }
                    self.show_front_address();
                }
            }
            cmd::OPEN_PAGE_TAB => {
                if let Some((_, uri)) = self.page_menu.take() {
                    self.open_tab(Some(&uri));
                }
            }
            cmd::REMOVE_BRANCH => {
                if let Some((trail, uri)) = self.page_menu.take()
                    && let Some(t) = self.front_tab()
                {
                    t.web.remove_branch(trail, &uri);
                    t.web.trails(&self.trail_query);
                }
            }
            cmd::BOOKMARK => self.star(),
            cmd::DOWNLOADS => self.toggle_downloads(),
            cmd::DL_OPEN | cmd::DL_SHOW | cmd::DL_COPY_PATH | cmd::DL_COPY_ADDRESS | cmd::DL_REMOVE => {
                let Some(e) = self.download_item.take().and_then(|i| self.download(i)) else { return };
                match id {
                    cmd::DL_OPEN => self.download_open(e.id),
                    cmd::DL_SHOW => {
                        self.downloads_panel = false;
                        self.start_program("vergence-files", "FileView", &e.path);
                    }
                    cmd::DL_COPY_PATH => window.copy(&e.path),
                    cmd::DL_COPY_ADDRESS => window.copy(&e.uri),
                    _ => {
                        if let Some(t) = self.front_tab() {
                            t.web.remove_download(e.id);
                        }
                    }
                }
            }
            cmd::MARK_OPEN_TAB => {
                let uri = self.mark_item.take().and_then(|id| {
                    self.front_tab().and_then(|t| t.web.facts().bookmarks?.get(id).map(|b| b.uri.clone()))
                });
                if let Some(uri) = uri {
                    self.open_tab(Some(&uri));
                }
            }
            cmd::MARK_EDIT => {
                if let Some(id) = self.mark_item.take() {
                    self.open_editor(id);
                }
            }
            cmd::MARK_REMOVE => {
                if let Some(id) = self.mark_item.take()
                    && let Some(t) = self.front_tab()
                {
                    t.web.remove_bookmark(id);
                }
            }
            id if (cmd::PLACES..cmd::TAB_AT).contains(&id) => {
                self.choose_place((id - cmd::PLACES) as usize, window);
            }
            id if id >= cmd::MARK_LINES => match self.mark_lines.get((id - cmd::MARK_LINES) as usize).cloned() {
                Some(MarkChoice::Open(uri)) => self.open_here(&uri),
                Some(MarkChoice::Folder(folder)) => self.mark_menu(folder, window),
                None => {}
            },
            cmd::NEXT_TAB => self.step_tab(1),
            cmd::TAB_AT..=cmd::TAB_LAST => {
                let at =
                    if id == cmd::TAB_LAST { self.tabs.len().wrapping_sub(1) } else { (id - cmd::TAB_AT) as usize };
                if let Some(id) = self.tabs.get(at).map(|t| t.id).filter(|id| *id != self.front) {
                    self.choose_tab(id);
                }
            }
            cmd::PREVIOUS_TAB => self.step_tab(-1),
            cmd::NEW_WINDOW => {
                if let Ok(me) = std::env::current_exe() {
                    let _ = std::process::Command::new(me).arg(handoff::NEW_WINDOW).spawn();
                }
            }
            cmd::RELOAD => self.reload_front(),
            cmd::BACK => self.go_back(),
            cmd::FORWARD => self.go_forward(),
            // F11 (and Escape's command while a page holds the keyboard): out
            // of a page's fullscreen.
            cmd::FULLSCREEN => {
                if self.fullscreen {
                    if let Some(t) = self.front_tab() {
                        t.web.leave_fullscreen();
                    }
                    self.set_fullscreen(false, window);
                }
            }
            cmd::ZOOM_IN => self.zoom_front(Some(true)),
            cmd::ZOOM_OUT => self.zoom_front(Some(false)),
            cmd::ZOOM_RESET => self.zoom_front(None),
            cmd::WATCH => {
                if let Some(t) = self.front_tab().filter(|t| !t.start) {
                    t.web.watch(false);
                }
            }
            cmd::ADDRESS => {
                if let Some(t) = self.front_tab() {
                    t.web.take_keys(false);
                }
                self.to_address = true;
            }
            // One settings window: asked again while open, nothing more opens.
            cmd::LIBRARY | cmd::HISTORY => {
                self.open_library(id == cmd::HISTORY, window);
            }
            cmd::SETTINGS => {
                self.open_settings(None, window);
            }
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    NAME,
                    env!("CARGO_PKG_VERSION"),
                    "Vergence's web browser: pages shown by vergence-web, WebKit kept out of the browser itself.",
                    self.theme(),
                );
                window.open_window(vergence_widgets::window(about));
            }
            _ => {}
        }
        self.check_fullscreen(window);
        self.show_front();
        window.redraw();
    }

    fn style(&self) -> vergence_ui::Style {
        let top = self.top.get();
        vergence_ui::Style {
            min: (480.0, 360.0),
            // Known once the view has been built for the bar's height; none
            // while a page is fullscreen (nothing over it to frost).
            // While the fullscreen notice shows, one point: with any glass the
            // server draws the window's pages behind its picture (else in
            // front, and the notice would be hidden under the page).
            glass: if self.fullscreen {
                if self.fullscreen_at.is_some_and(|at| at.elapsed() < FULLSCREEN_NOTICE) { 1.0 } else { 0.0 }
            } else if top > 0.0 {
                (top + self.glass_h()) as f64
            } else {
                0.0
            },
            ..Default::default()
        }
    }
}

impl Navigate {
    /// What the pages and the web service said since the last look (the
    /// Program's woken, after what another start handed over).
    fn woken_pages(&mut self, window: &mut Window) -> bool {
        let mut close = Vec::new();
        let mut open = Vec::new();
        let mut dialogs = Vec::new();
        let mut fullscreen = None;
        // Downloads named in this pass (two of the same name at once); a
        // permission asked (its Allow comes alive in a moment).
        let mut saving: Vec<std::path::PathBuf> = Vec::new();
        let mut asked = false;
        // A page asked for more tabs, or downloads, than it may at once.
        let mut flooded = false;
        let mut flooded_downloads = false;
        let mut unload = Vec::new();
        let mut crashed = Vec::new();
        let mut pinches = Vec::new();
        // History cleared by the person, from when on (told to every tab).
        let mut cleared: Option<u64> = None;
        let mut to_start = Vec::new();
        // The pages under Back or Forward, for their menu.
        let mut told_places = None;
        let front = self.front;
        // The front tab's page refused for its certificate: its address shown.
        let mut refused_address = None;
        // Lines chosen in pages' menus, and Save As dialogs to open (after
        // the tabs are let go of).
        let mut choices: Vec<(u32, vergence_widgets::PageChoice)> = Vec::new();
        let mut save_as: Vec<(u32, u32, String)> = Vec::new();
        // Where Save As dialogs said (or nothing: cancelled).
        let picked: Vec<(u32, u32, Option<std::path::PathBuf>)> =
            std::mem::take(&mut *self.picked.lock().unwrap_or_else(|e| e.into_inner()));
        for (tab_id, download, path) in picked {
            if let Some(t) = self.tabs.iter().find(|t| t.id == tab_id) {
                t.web.save_download(download, &path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
            }
        }
        // Downloads that ended in this pass (told after the tabs are let go of).
        let mut ended: Vec<u32> = Vec::new();
        // The downloads' list as told last in this pass (every tab hears it).
        let mut listed: Option<(Vec<DownloadInfo>, bool)> = None;
        for tab in &mut self.tabs {
            choices.extend(tab.web.take_page_choices().into_iter().map(|c| (tab.id, c)));
            for e in tab.web.take_events() {
                match e {
                    WebEvent::CertificateError {
                        uri, host, problems, subject, issuer, not_after, fingerprint, ..
                    } => {
                        if tab.id == front {
                            refused_address = Some(uri.clone());
                        }
                        tab.refused = Some(Refused {
                            uri,
                            host,
                            problems,
                            subject,
                            issuer,
                            not_after,
                            fingerprint,
                            advanced: false,
                        });
                    }
                    // A source read: in Edit, which knows HTML and the rest.
                    WebEvent::DownloadDone { download, path, error } if tab.sources.contains(&download) => {
                        tab.sources.retain(|d| *d != download);
                        if error.is_empty() && !path.is_empty() {
                            if std::process::Command::new("vergence-edit").arg(&path).spawn().is_err() {
                                tab.warning = Some((
                                    "Edit could not be started to show the source.".into(),
                                    std::time::Instant::now(),
                                ));
                            }
                        } else {
                            tab.warning =
                                Some((format!("The source could not be read: {error}"), std::time::Instant::now()));
                        }
                    }
                    // A download asked for from the page's menu, told by its
                    // mark. Any other is the page's own.
                    WebEvent::Download { download, uri, name, mark, .. }
                        if tab.wanted.iter().any(|(_, m)| *m == mark) =>
                    {
                        let Some(i) = tab.wanted.iter().position(|(_, m)| *m == mark) else { continue };
                        let (want, _) = tab.wanted.remove(i);
                        match want {
                            Want::SaveAs => save_as.push((tab.id, download, name)),
                            Want::Source => {
                                let path = source_path(&uri, &saving);
                                if let Some(p) = &path {
                                    saving.push(p.clone());
                                    tab.sources.push(download);
                                }
                                let path = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                                tab.web.save_unlisted(download, &path);
                            }
                        }
                    }
                    WebEvent::DownloadFailed { mark, error, .. } => {
                        let Some(i) = tab.wanted.iter().position(|(_, m)| *m == mark) else { continue };
                        let what = match tab.wanted.remove(i).0 {
                            Want::SaveAs => "The page could not be saved",
                            Want::Source => "The source could not be read",
                        };
                        tab.warning = Some((format!("{what}: {error}"), std::time::Instant::now()));
                    }
                    // History cleared (here or by another window): a start
                    // page shows its trails as they are now.
                    WebEvent::HistoryCleared if tab.start => tab.web.trails(""),
                    // Pages taken out of history: out of the start page's
                    // trails, and not to be had back by Reopen Closed Tab.
                    WebEvent::PagesRemoved { uri, site } => {
                        if tab.start {
                            tab.web.trails("");
                        }
                        self.closed.retain(|(at, _)| !vergence_widgets::removed(at, &uri, &site));
                    }
                    // Every tab hears it: once is enough, the furthest back.
                    WebEvent::ClearedSince { since } => cleared = Some(cleared.map_or(since, |c: u64| c.min(since))),
                    WebEvent::Address { uri, .. } => {
                        // Gone elsewhere: a refused page's warning goes.
                        if tab.refused.as_ref().is_some_and(|r| r.uri != uri) {
                            tab.refused = None;
                        }
                        // Gone to another site: what the last one asked is moot.
                        let host = vergence_browser::host_of(&uri);
                        tab.asks.retain(|a| vergence_browser::host_of(&a.origin) == host);
                        // Another site: the last one's floods and its stopped
                        // dialogs are not this one's.
                        if host != tab.page_host {
                            tab.page_host = host.clone();
                            tab.dialogs_stopped.set(false);
                            tab.dialog_times.clear();
                            tab.opened.clear();
                            tab.downloads.clear();
                        }
                        // A new page: what the last could not play is moot,
                        // and what was said of watching it.
                        tab.unplayable = None;
                        tab.note = None;
                        if tab.picking.take().is_some() {
                            tab.web.take_keys(true);
                        }
                        tab.unplayable_closed = false;
                        // Something opened in it (by Navigate or the page): no
                        // longer the start page.
                        if !uri.is_empty() && uri != "about:blank" {
                            tab.start = false;
                        }
                        if tab.id == front && !self.typing {
                            self.address = uri;
                        }
                    }
                    // A tab a person asked for (a click on a link with a target,
                    // Ctrl or the middle button, the menu's Open Link), at most a
                    // few a while from one page, web addresses only; behind
                    // when its page is not the one in front.
                    WebEvent::NewViewRequested { uri, user, behind, .. } => {
                        let now = std::time::Instant::now();
                        tab.opened.retain(|at| now.duration_since(*at) < TABS_A_WHILE.1);
                        if !user || !page_may_open(&uri, &tab.web.facts().uri) {
                            continue;
                        }
                        if tab.opened.len() >= TABS_A_WHILE.0 {
                            flooded = true;
                            continue;
                        }
                        tab.opened.push(now);
                        open.push((uri, behind || tab.id != front, tab.id));
                    }
                    // The mouse's back button where the page's history ends: its
                    // start page, if it was opened from there.
                    WebEvent::NoHistory { back: true, .. } if tab.from_start && !tab.start => {
                        to_start.push(tab.id);
                    }
                    WebEvent::Places { back, list, places, more, .. } => {
                        told_places = Some((tab.id, back, list, places, more));
                    }
                    WebEvent::OverMemory { .. } => tab.over_memory = true,
                    WebEvent::LoadFailed { uri, .. } => {
                        if let Some(w) = &mut tab.waiting {
                            w.failed(&uri);
                        }
                    }
                    WebEvent::Painted { .. } => {
                        tab.arriving = None;
                        tab.left_start = false;
                    }
                    // A pinch on the page, which the service passes on (the
                    // engine takes none): Navigate zooms the page in front.
                    WebEvent::Pinch { scale, phase, .. } if tab.id == front => pinches.push((scale as f32, phase)),
                    WebEvent::Picture { part, more, .. } => {
                        tab.picturing.extend_from_slice(&part);
                        if !more {
                            tab.picture = std::mem::take(&mut tab.picturing);
                        }
                    }
                    WebEvent::SavedState { part, more, .. } => {
                        tab.saving.extend_from_slice(&part);
                        if !more {
                            tab.state = std::mem::take(&mut tab.saving);
                        }
                    }
                    // Its page process ended: the tab is let go of as if
                    // unloaded (address and title kept), loaded again when
                    // chosen or, in front, at Reload.
                    WebEvent::Crashed { .. } => crashed.push((tab.id, std::mem::take(&mut tab.over_memory))),
                    WebEvent::MayUnload { ok, .. } => {
                        tab.asking_unload.set(None);
                        if !ok {
                            tab.kept_since.set(Some(std::time::Instant::now()));
                        }
                        // Late, it may be about a page used again since.
                        let still =
                            !tab.web.facts().playing && in_back_since(tab.back_since.get(), tab.asked_unload.get());
                        if ok && still && tab.id != front && tab.unloaded.is_none() {
                            unload.push(tab.id);
                        }
                    }
                    WebEvent::AreaFound { x, y, width, height, part, error, .. } => {
                        let k = page_scale(tab) as f64;
                        if let Some(p) = tab.picking.as_mut().filter(|p| p.asked.is_some()) {
                            if error.is_empty() {
                                let at = ((x * k) as f32, (y * k) as f32, (width * k) as f32, (height * k) as f32);
                                p.found = Some((at, vergence_browser::first_words(&part, 60)));
                                p.error = None;
                            } else {
                                p.found = None;
                                p.error = Some(error);
                            }
                        }
                    }
                    WebEvent::Watching { part, error, .. } => {
                        tab.note = Some(if !error.is_empty() {
                            format!("This could not be watched: {error}.")
                        } else if part.is_empty() {
                            "Watching this page: what changes on it shows on the start page.".to_string()
                        } else {
                            let part = vergence_browser::first_words(&part, 60);
                            format!("Watching \u{201c}{part}\u{201d}: when it changes, it shows on the start page.")
                        });
                    }
                    // Said once a page: the first that cannot play, or a later
                    // one that names its codec where the first could not.
                    WebEvent::MediaUnsupported { src, kind, playable, .. } => {
                        let what = match vergence_browser::codec_of(&kind, &src) {
                            _ if playable => Unplayable::Damaged,
                            Some(c) => Unplayable::Codec(c),
                            None => Unplayable::Unknown,
                        };
                        let first = tab.unplayable.is_none() && !tab.unplayable_closed;
                        let better = tab.unplayable != Some(what) && matches!(what, Unplayable::Codec(_));
                        if first || tab.unplayable.is_some() && better {
                            tab.unplayable = Some(what);
                        }
                    }
                    WebEvent::Fullscreen { on, .. } if tab.id == front => fullscreen = Some(on),
                    WebEvent::CloseRequested { .. } => close.push(tab.id),
                    // A page's dialog, unless the person stopped its dialogs; a
                    // second one in a short while offers to stop them (a page
                    // showing them in a loop would hold the whole window).
                    WebEvent::ScriptDialog { ask, kind, message, text, .. } => {
                        if tab.dialogs_stopped.get() {
                            // Leaving a page whose dialogs were stopped is allowed
                            // (answering "stay" would trap the tab on it, unseen).
                            let leave = kind == vergence_protocol::web::DialogKind::BeforeUnload;
                            tab.web.answer(ask, leave, "");
                            continue;
                        }
                        let now = std::time::Instant::now();
                        tab.dialog_times.retain(|at| now.duration_since(*at) < DIALOGS_WHILE);
                        let stop = (!tab.dialog_times.is_empty()).then(|| tab.dialogs_stopped.clone());
                        tab.dialog_times.push(now);
                        dialogs.push((tab.web.clone(), ask, kind, message, text, stop));
                    }
                    // Asked in the bar; at most a few waiting (a page that
                    // asks again and again is answered no for the rest).
                    WebEvent::PermissionRequested { ask, kind, origin, .. } => {
                        if tab.asks.len() < 4 {
                            tab.asks.push(Ask { id: ask, kind, origin, at: std::time::Instant::now() });
                            asked = true;
                        } else {
                            tab.web.answer(ask, false, "");
                        }
                    }
                    // Their own filters, for the settings window.
                    WebEvent::MyFilters { text } => {
                        let mut l = self.link.borrow_mut();
                        l.my_filters = Some(text);
                        if let Some(w) = &l.settings {
                            w.wake();
                        }
                    }
                    // Saved to Downloads, said by the toolbar's button (it
                    // shows from the first one on, and begins to fill); a
                    // page that downloads file after file is stopped after a
                    // few (an empty path cancels).
                    WebEvent::Download { download, name, .. } => {
                        let now = std::time::Instant::now();
                        tab.downloads.retain(|at| now.duration_since(*at) < DOWNLOADS_A_WHILE.1);
                        if tab.downloads.len() >= DOWNLOADS_A_WHILE.0 {
                            tab.web.save_download(download, "");
                            tab.warning = Some((
                                "This page tried to download many files; the rest were stopped.".into(),
                                std::time::Instant::now(),
                            ));
                            flooded_downloads = true;
                            continue;
                        }
                        tab.downloads.push(now);
                        let path = downloads_dir()
                            .filter(|d| std::fs::create_dir_all(d).is_ok())
                            .map(|d| download_path(&d, &name, &saving));
                        if let Some(p) = &path {
                            saving.push(p.clone());
                        }
                        let path = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        tab.web.save_download(download, &path);
                    }
                    // The downloads' list, the web service's: the same in
                    // every tab and every window.
                    WebEvent::Downloads { downloads, others } => listed = Some((downloads, others)),
                    // How many matches Find in Page's words have in this tab's page.
                    WebEvent::Found { matches, .. } => {
                        if let Some(f) = self.finding.as_mut().filter(|f| f.tab == tab.id) {
                            f.matches = Some(matches);
                        }
                    }
                    // One a tab of this window hears the end of: told by a
                    // notification if it should be, once this pass's list
                    // is taken.
                    WebEvent::DownloadDone { download, .. } => ended.push(download),
                    _ => {}
                }
            }
        }
        if let Some(uri) = refused_address {
            self.address = uri;
            self.typing = false;
        }
        // Tabs held for a download's sake: the new tab's view is there by now.
        if self.leaving_at.is_some_and(|at| at.elapsed() >= LEAVING_FOR) {
            self.leaving.clear();
            self.leaving_at = None;
        }
        if let Some((list, others)) = listed {
            self.downloads_others = others;
            let ended_unseen = list.iter().any(|d| d.state != DownloadState::Running && !d.seen);
            // Something to say: the button shows from now on.
            if ended_unseen || list.iter().any(|d| d.state == DownloadState::Running) {
                self.downloads_shown = true;
            }
            // Ended with the panel open: looked at already.
            if self.downloads_panel
                && ended_unseen
                && let Some(t) = self.front_tab()
            {
                t.web.downloads_seen();
            }
            self.downloads = list;
        }
        for id in ended {
            self.download_ended(id);
        }
        for (tab_id, download, name) in save_as {
            self.save_as_dialog(tab_id, download, &name, window);
        }
        if let Some((tab, back, list, found, more)) = told_places {
            self.open_places(tab, back, list, &found, more, window);
        }
        for (tab_id, c) in choices {
            self.page_choice(tab_id, c, window);
        }
        if let Some(on) = fullscreen {
            self.set_fullscreen(on, window);
        }
        for (uri, behind, opener) in open {
            self.open_tab_from(Some(&uri), !behind, Some(opener));
        }
        // Said where it is seen: on the tab in front (maybe one just opened).
        if flooded {
            let front = self.front;
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == front) {
                t.warning =
                    Some(("A page tried to open more tabs; they were not opened.".into(), std::time::Instant::now()));
            }
        }
        // A page's dialogs, each a dialog of this window.
        for (web, ask, kind, message, text, stop) in dialogs {
            let d = dialog::PageDialog::new(web, ask, kind, message, text, stop, self.theme());
            window.open_window(vergence_widgets::window(d));
        }
        for id in close {
            self.close_tab(id, window);
        }
        for id in unload {
            self.unload_tab(id);
        }
        for t in &mut self.tabs {
            let f = t.web.facts();
            // (A page loading again has no title yet: the one it had is kept.)
            if t.unloaded.is_none()
                && !f.uri.is_empty()
                && f.uri != "about:blank"
                && (f.uri != t.known.0 || !f.title.is_empty())
            {
                t.known = (f.uri.clone(), f.title);
            }
            // Come, or gone elsewhere: nothing to load again by itself.
            let elsewhere = !f.uri.is_empty() && f.uri != "about:blank";
            if t.waiting
                .as_mut()
                .is_some_and(|w| elsewhere && !w.is_for(&f.uri) || w.has_come(f.progress.0, f.progress.1))
            {
                t.waiting = None;
            }
            // A page opened from the start page that has drawn nothing in
            // ARRIVING_AT_MOST, or cannot be shown: no longer waited for.
            if t.arriving.is_some_and(|at| at.elapsed() > ARRIVING_AT_MOST) || t.refused.is_some() || t.start {
                t.arriving = None;
            }
            // The picture let go of once its page has loaded (it is covered
            // by then), or after a while whatever the page does.
            if t.showing.as_ref().is_some_and(|(_, at)| {
                let e = at.elapsed();
                (e > PICTURE_AT_LEAST && !f.progress.1) || e > PICTURE_AT_MOST
            }) {
                t.showing = None;
            }
        }
        self.read_watch_pictures();
        for (scale, phase) in pinches {
            self.pinch(scale, phase);
        }
        if let Some(since) = cleared {
            self.history_cleared(since);
        }
        for (id, memory) in crashed {
            self.unload_tab(id);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id && t.id == front && t.unloaded.is_some()) {
                t.note = Some(if memory {
                    "This page held more memory than a page may, so it was stopped. Reload to open it again.".into()
                } else {
                    "This page stopped working. Reload to open it again.".into()
                });
            }
            if id == front {
                self.show_front_address();
            }
            self.show_front();
        }
        self.service_gone(window);
        // The service's word on memory (asked by look_to_unload), the last.
        if let Some(m) = self.tabs.iter().filter_map(|t| t.web.take_memory()).last() {
            self.let_go_tabs(m);
        }
        for id in to_start {
            if id == self.front {
                self.go_back();
            }
        }
        self.arm_unload(window);
        self.look_for_network(window);
        self.check_fullscreen(window);
        if asked {
            window.wake_after(timer::ALLOW, ALLOW_AFTER + std::time::Duration::from_millis(30));
        }
        if self.tabs.iter().any(|t| t.arriving.is_some()) {
            window.wake_after(timer::ARRIVING, ARRIVING_AT_MOST + std::time::Duration::from_millis(30));
        }
        // A warning goes by itself after a while (the view made again then).
        if flooded || flooded_downloads {
            window.wake_after(timer::WARNING, WARNING_FOR + std::time::Duration::from_millis(30));
        }
        // The load line follows the front tab.
        if let Some((progress, loading)) = self.front_tab().map(|t| t.web.facts().progress) {
            self.load.follow(progress, loading, std::time::Instant::now());
        }
        if !self.keep(false) {
            window.wake_after(timer::KEEP, KEEP_EVERY);
        }
        // A page on another site: that site's zoom.
        self.apply_zooms();
        self.settings_link();
        self.library_link();
        // Tabs opened or closed by pages (and those opened at start): only the
        // front one in sight.
        self.show_front();
        // The title, the tabs' names and the toolbar follow the pages.
        window.redraw();
        true
    }
}

fn main() -> std::io::Result<()> {
    // Addresses on the command line, each in a tab; a local path opens as a file.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let new_window = args.iter().any(|a| a == handoff::NEW_WINDOW);
    let urls: Vec<String> = args
        .iter()
        .filter(|a| *a != handoff::NEW_WINDOW)
        .map(|a| (a, a.to_string_lossy()))
        .map(|(a, text)| match std::fs::canonicalize(a) {
            Ok(p) if !text.contains("://") => vergence_protocol::web::file_address(&p),
            _ => to_uri(&text),
        })
        .collect();
    // Something to open, and Navigate already running in this session: it opens them, as
    // tabs in its window, and this start ends (a new window only when asked for one).
    if !new_window && !urls.is_empty() && handoff::hand_over(&urls) {
        return Ok(());
    }
    remove_unfinished();
    let mut navigate = Navigate::new(urls, new_window);
    navigate.listener = handoff::claim();
    navigate.holds_handoff = navigate.listener.is_some();
    vergence_widgets::run(navigate, (1100, 800))
}

/// One Navigate a session takes what is opened from elsewhere (FileView, the
/// desktop, a link in Terminal): the first window started listens on a socket
/// of the session's own (in XDG_RUNTIME_DIR, the person's alone); a later start
/// with addresses hands them over and ends, and they open as tabs there. Its
/// own New Window starts with NEW_WINDOW and keeps to itself.
mod handoff {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    pub const NEW_WINDOW: &str = "--new-window";
    /// At most this much is read from one start (a few addresses).
    const MOST: u64 = 64 * 1024;

    fn path() -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        // One a session: a headless test session beside the real one has its own.
        let session = vergence_protocol::socket_path()
            .and_then(|b| vergence_protocol::session_of(&b))
            .unwrap_or_default()
            .replace('/', "_");
        Some(std::path::Path::new(&dir).join(format!("vergence-navigate-{session}.sock")))
    }

    /// The addresses handed to the running Navigate; false if none is listening.
    pub fn hand_over(urls: &[String]) -> bool {
        let Some(p) = path() else { return false };
        let Ok(mut s) = UnixStream::connect(&p) else { return false };
        let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let mut text = urls.join("\n");
        text.push('\n');
        if s.write_all(text.as_bytes()).is_err() || s.shutdown(std::net::Shutdown::Write).is_err() {
            return false;
        }
        let mut answer = String::new();
        s.read_to_string(&mut answer).is_ok() && answer.trim() == "ok"
    }

    /// The socket, if no other Navigate holds it (one left by a Navigate that
    /// ended is taken over).
    pub fn claim() -> Option<UnixListener> {
        let p = path()?;
        if UnixStream::connect(&p).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(&p);
        let l = UnixListener::bind(&p).ok()?;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        Some(l)
    }

    /// The socket let go, as the window closes: a start after this one
    /// claims it for its own window.
    pub fn give_up() {
        if let Some(p) = path() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Each start's addresses, kept for the window and the window woken;
    /// none once `closing` (the window gone, the program ending): "no", so
    /// that start opens them itself.
    pub fn listen(
        l: UnixListener,
        handed: Arc<Mutex<Vec<String>>>,
        wake: impl Fn() + Send + 'static,
        closing: Arc<std::sync::atomic::AtomicBool>,
    ) {
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut urls = Vec::new();
                for line in BufReader::new((&s).take(MOST)).lines() {
                    let Ok(line) = line else { break };
                    let u = line.trim();
                    // Only what Navigate opens: web addresses and files.
                    if ["http://", "https://", "file://"].iter().any(|p| u.starts_with(p)) && u.len() < 8192 {
                        urls.push(u.to_string());
                    }
                }
                let ok = !urls.is_empty() && !closing.load(std::sync::atomic::Ordering::SeqCst);
                if ok {
                    handed.lock().unwrap_or_else(|e| e.into_inner()).extend(urls);
                    wake();
                }
                let _ = (&s).write_all(if ok { b"ok\n" } else { b"no\n" });
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        fn ask(p: &std::path::Path, url: &str) -> String {
            let mut s = UnixStream::connect(p).unwrap();
            s.write_all(format!("{url}\n").as_bytes()).unwrap();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            let mut answer = String::new();
            s.read_to_string(&mut answer).unwrap();
            answer.trim().to_string()
        }

        #[test]
        fn a_navigate_whose_window_closed_takes_no_more_addresses() {
            let p = std::env::temp_dir().join(format!("vergence-handoff-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&p);
            let handed = Arc::new(Mutex::new(Vec::new()));
            let closing = Arc::new(AtomicBool::new(false));
            listen(UnixListener::bind(&p).unwrap(), handed.clone(), || {}, closing.clone());
            assert_eq!(ask(&p, "https://example.org/"), "ok");
            closing.store(true, Ordering::SeqCst);
            assert_eq!(ask(&p, "https://example.org/later"), "no", "its window gone: that start opens it itself");
            assert_eq!(*handed.lock().unwrap(), vec!["https://example.org/".to_string()]);
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_look::Rgb;

    #[test]
    fn a_tab_in_front_since_it_was_asked_is_not_let_go_of() {
        let asked = std::time::Instant::now();
        let later = asked + std::time::Duration::from_secs(20);
        assert!(in_back_since(Some(asked), Some(asked)), "in back all along");
        assert!(!in_back_since(Some(later), Some(asked)), "in front in between");
        assert!(!in_back_since(None, Some(asked)), "in front now");
        assert!(!in_back_since(Some(asked), None), "never asked");
    }

    #[test]
    fn a_fade_is_drawn_when_its_color_steps_and_at_its_end() {
        use std::time::{Duration, Instant};
        use vergence_scene::Color;
        let start = Instant::now();
        let whole = Duration::from_secs(8);
        let to = Tones { strip: Color::rgb(0xD5, 0xBA, 0xC3), ..GRAY_TONES };
        let f = Fade { from: Some(GRAY_TONES), to: Some(to), tab: 1, at: start };
        let (mut drawn, mut since, mut steps) = (GRAY_TONES, start, 0);
        while let Some(at) = f.next_step(drawn, since, whole) {
            let now = f.tones(at, whole);
            assert!(at > since && now != drawn, "each is another picture, later");
            (drawn, since, steps) = (now, at, steps + 1);
        }
        assert_eq!(drawn, to, "it ends where it was going");
        // Sixteen steps of three channels, where 120 frames a second drew 960.
        assert!((16..=48).contains(&steps), "{steps}");
        assert_eq!(f.next_step(to, start + whole, whole), None, "over: nothing more");
        let still = Fade { to: Some(GRAY_TONES), ..f };
        assert_eq!(still.next_step(GRAY_TONES, start, whole), None, "a fade to the same color");
    }
    use vergence_look::palette::{Analysis, Palette, REFERENCE_LIGHT, TEXT, luminance, ratio};

    #[test]
    fn the_bookmarks_bar_is_deeper_than_the_toolbar_and_its_text_reads() {
        // Every hue at its most saturated, the light tone at the palette's
        // floor for highlights: the deepest strips there are.
        for hue in (0..360).step_by(5) {
            let a = Analysis { hue: hue as f64, saturation: 1.0, highlight: 0.0, ..Analysis::default() };
            let strip = Palette::of(&a, REFERENCE_LIGHT).light;
            let marks = marks_tone(strip);
            assert!(ratio(TOOLBAR_INK, marks) >= TEXT, "hue {hue}: {marks:?} under {strip:?}");
            assert!(luminance(marks) < luminance(strip), "hue {hue}: not deeper");
        }
        // The gray, untouched by any floor: the whole step.
        assert_eq!(marks_tone(GRAY_STRIP), Rgb(173, 178, 186));
    }

    #[test]
    fn the_toolbar_is_the_accents_soft_tone_and_its_text_reads_on_every_one() {
        use vergence_scene::Color;
        // The default accent (#729FCF): a soft blue.
        let blue = accent_ground(Color::rgb(0x72, 0x9f, 0xcf));
        assert!(blue.2 > blue.0 + 20, "{blue:?}");
        // A gray accent, a gray; every hue's tone and its bookmarks bar read.
        let gray = accent_ground(Color::rgb(0x80, 0x80, 0x80));
        assert!(gray.0 == gray.1 && gray.1 == gray.2, "{gray:?}");
        for hue in (0..360).step_by(10) {
            let c = vergence_look::palette::from_hsl(hue as f64, 1.0, 0.5);
            let g = accent_ground(Color::rgb(c.0, c.1, c.2));
            assert!(ratio(TOOLBAR_INK, g) >= TEXT && ratio(TOOLBAR_INK, marks_tone(g)) >= TEXT, "hue {hue}: {g:?}");
        }
        // No page color, or no strength: the accent's tone itself.
        let t = page_tones(None, 0.75, blue, false);
        assert_eq!(t.strip, Color::rgb(blue.0, blue.1, blue.2));
        assert_eq!(t.tab, t.strip);
        let page = vergence_widgets::PageColor { hue: 15.0, saturation: 0.6, highlight: 0.5, theme: true };
        assert_eq!(page_tones(Some(page), 0.0, blue, false).strip, t.strip);
        assert_ne!(page_tones(Some(page), 0.75, blue, false).strip, t.strip);
    }

    fn rgb(c: vergence_scene::Color) -> Rgb {
        Rgb(c.r, c.g, c.b)
    }

    #[test]
    fn the_dark_style_has_its_own_tones_under_light_text() {
        use vergence_scene::Color;
        // The dark style's text (the theme's) on every tone it may stand on.
        let ink = Rgb(0xEE, 0xEE, 0xF0);
        for hue in (0..360).step_by(10) {
            let c = vergence_look::palette::from_hsl(hue as f64, 1.0, 0.5);
            let g = accent_ground_dark(Color::rgb(c.0, c.1, c.2));
            let page = vergence_widgets::PageColor { hue: hue as f64, saturation: 0.7, highlight: 0.5, theme: true };
            for tones in [page_tones(None, 0.4, g, true), page_tones(Some(page), 1.0, g, true)] {
                for (what, x) in [("strip", tones.strip), ("field", tones.field), ("marks", tones.marks)] {
                    assert!(ratio(ink, rgb(x)) >= TEXT, "hue {hue}: {what} {x:?}");
                }
                assert!(luminance(rgb(tones.field)) < luminance(rgb(tones.strip)), "hue {hue}: field deeper");
                assert!(luminance(rgb(tones.marks)) < luminance(rgb(tones.strip)), "hue {hue}: marks deeper");
                assert_eq!(tones.tab, tones.strip);
            }
        }
        // Near the dark strip it replaces (#2B3142) for the default accent.
        let blue = accent_ground_dark(Color::rgb(0x72, 0x9f, 0xcf));
        assert!(blue.2 > blue.0 && luminance(blue) < 0.06, "{blue:?}");
    }
}
