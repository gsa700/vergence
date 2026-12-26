//! Web views in a toolkit window (web milestone 2, step 4).
//!
//! A program keeps a [`WebView`] handle in its state and puts
//! `web_view(&handle)` in its view, as it would a picture; the handle loads,
//! navigates and finds, and hands the program what the page said
//! ([`WebView::take_events`], from `Program::woken`). Nothing of WebKit is in
//! the program: the toolkit asks the server for a region of the window where
//! the element is laid out (vergence_ui::Embed), and hands the region's token
//! to vergence-web, the session's web service, which fills it
//! (vergence_protocol::web). The page's pixels and its input go between the
//! server and the service.
//!
//! The connection is made on a thread of its own (the first view of a
//! session starts the service, which takes a moment) that then reads the
//! service's events and wakes the window; requests asked before the view is
//! open wait in the handle and go in order once it is. A right click's menu
//! and a select list are shown as the server's menus, by the toolkit
//! (ui.rs), so they look as every other menu does.
//!
//! The native road only: on another road (no Vergence session) the element
//! shows a line saying so.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use vergence_protocol::web::{
    BookmarkInfo, Connection, EditCommand, Every, Keep, ListStatus, Policy, ProtectionState, Remembered, Security,
    SelectItem, TrailInfo, VisitInfo, WatchInfo, WebEvent, WebRequest,
};
use vergence_ui::Waker;

/// The program's number for a view on its connection: one view each.
const VIEW: u32 = 1;

/// Region numbers, unique in the process (a window's regions never meet
/// another's, but one counter is simplest).
pub(crate) static NEXT_REGION: AtomicU32 = AtomicU32::new(1);

/// What [`WebView::failed`] says when the service was there and ended (any
/// other word: it could not be reached at all).
pub const WENT_AWAY: &str = "the web service went away";

/// What the connection's thread shares with the window.
#[derive(Default)]
struct Shared {
    /// The connection to send on, once made.
    conn: Mutex<Option<Connection>>,
    /// Events read, not yet taken.
    incoming: Mutex<Vec<WebEvent>>,
    /// Why there is no connection (the service could not start, or went away).
    failed: Mutex<Option<String>>,
    /// The view was let go of: a connection made after that is ended at once.
    gone: std::sync::atomic::AtomicBool,
}

/// How long a download asked of a service before version 33 is known again by
/// its address.
const DOWNLOAD_ASKED: std::time::Duration = std::time::Duration::from_secs(60);

/// A page's certificate, in words (web protocol 19).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageCert {
    pub subject: String,
    pub issuer: String,
    /// When it runs out, seconds since 1970 (0: not known).
    pub not_after: u64,
    pub fingerprint: String,
}

/// A page's color as the web service told it: vergence-look's palette
/// analysis (hue in degrees; saturation and highlight 0 to 1), and whether it
/// was the page's own theme-color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageColor {
    pub hue: f64,
    pub saturation: f64,
    pub highlight: f64,
    pub theme: bool,
}

impl PageColor {
    /// Close enough to `other` that a toolbar shaded by one would hardly
    /// change for the other: both from the content (a theme-color is never
    /// near), hues within 18 degrees (or both without color), saturations
    /// within 0.08, highlights within 0.06.
    pub fn near(&self, other: &PageColor) -> bool {
        if self.theme || other.theme {
            return false;
        }
        let gray = |c: &PageColor| c.saturation <= 0.02;
        let d = (self.hue - other.hue).rem_euclid(360.0);
        let hue = d.min(360.0 - d) <= 18.0 || (gray(self) && gray(other));
        hue && (self.saturation - other.saturation).abs() <= 0.08 && (self.highlight - other.highlight).abs() <= 0.06
    }
}

/// What every program's pages use against the machine's budget for them,
/// and how many live pages there are in all (web::let_go makes a program's
/// share of what to let go of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub used: u64,
    pub budget: u64,
    pub short: bool,
    pub pages: u32,
}

/// What a page told last, kept for the program to read at any time.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub title: String,
    pub uri: String,
    /// How far it has loaded (0 to 1) and whether it still is.
    pub progress: (f64, bool),
    /// Whether Back and Forward can go anywhere.
    pub back: bool,
    pub forward: bool,
    pub security: Option<Security>,
    /// The page's certificate's words, for an HTTPS page (the site panel).
    pub certificate: Option<PageCert>,
    /// The page's color, told once it loaded (web protocol 20): kept until
    /// the next page's is told, so a toolbar shaded by it does not flash
    /// between pages.
    pub page_color: Option<PageColor>,
    /// The link under the pointer (empty: none).
    pub hovered: String,
    /// The host the page is held up by, its document not yet parsed
    /// (empty: it waits for none).
    pub waiting: String,
    /// What was kept from this page so far, by host: the loads Protection
    /// blocked, with how many (most first), and the hosts left out because
    /// they were not answering.
    pub blocked_hosts: Vec<(String, u32)>,
    pub left_out: Vec<String>,
    /// The site the page is on (`example.com`; empty: none, a blank page),
    /// and whether Protection blocks on it now.
    pub site: String,
    pub protected: bool,
    /// Protection as last told, for every site (none yet: not asked).
    pub protection: Option<Protection>,
    /// Loads Protection blocked on this page so far.
    pub blocked: u32,
    /// What is kept of the site's cookies and data, and its remembered
    /// permissions (kind, allowed).
    pub keep: Keep,
    pub permissions: Vec<(String, bool)>,
    /// The site may play sound by itself.
    pub autoplay: bool,
    /// Site data's settings for every site, as last told (none yet: not asked).
    pub site_data: Option<SiteData>,
    /// The page is fullscreen now.
    pub fullscreen: bool,
    /// The page plays sound now, and whether the view is muted.
    pub playing: bool,
    pub muted: bool,
    /// The page plays a video that is watched now, and sound that is heard
    /// (web protocol 25; `playing` counts a muted video too).
    pub video: bool,
    pub sound: bool,
    /// What Protection blocked over the last days, as last told (none yet:
    /// not asked).
    pub report: Option<BlockedReport>,
    /// The open trails as last told, and how many are closed (none yet: not
    /// asked); the closed ones last found, and the words they were found by.
    pub trails: Option<(Vec<TrailInfo>, u32)>,
    pub found_trails: Option<(String, Vec<TrailInfo>)>,
    /// The watched pages as last told (none yet: not asked).
    pub watches: Option<Vec<WatchInfo>>,
    /// The bookmarks, whole, as last read (none yet: not asked, or still
    /// coming in pages).
    pub bookmarks: Option<Bookmarks>,
    /// What the last import brought in (none: none made).
    pub imported: Option<Imported>,
    /// History as last read: the words it was found by, the visits from the
    /// first on (pages read so far), whether there are more, and how many
    /// days it is kept (none yet: not asked).
    pub history: Option<History>,
}

/// Whether `page` is one of those a [`WebEvent::PagesRemoved`] names: the
/// one at `uri`, or, that empty, any of `site` and the sites under it.
pub fn removed(page: &str, uri: &str, site: &str) -> bool {
    if !uri.is_empty() {
        return page == uri;
    }
    let Some((_, rest)) = page.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    let host = host.to_ascii_lowercase();
    !site.is_empty() && (host == site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.')))
}

/// History as read so far, newest first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub query: String,
    pub visits: Vec<VisitInfo>,
    pub more: bool,
    /// How many days it is kept (0: all of it).
    pub days: u32,
}

/// The bookmarks as the web service keeps them: each folder before what is
/// in it, in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bookmarks {
    pub revision: u64,
    /// Where the star saves.
    pub last_folder: u64,
    pub items: Vec<BookmarkInfo>,
}

impl Bookmarks {
    /// The bookmarks of the page at `uri`, first kept first.
    pub fn of_uri<'a>(&'a self, uri: &'a str) -> impl Iterator<Item = &'a BookmarkInfo> + 'a {
        self.items.iter().filter(move |b| !b.folder && !uri.is_empty() && b.uri == uri)
    }

    pub fn get(&self, id: u64) -> Option<&BookmarkInfo> {
        self.items.iter().find(|b| b.id == id)
    }

    /// The items in `folder`, in order.
    pub fn in_folder(&self, folder: u64) -> impl Iterator<Item = &BookmarkInfo> + '_ {
        self.items.iter().filter(move |b| b.parent == folder)
    }

    /// Every folder with its level (the Toolbar and Other Bookmarks: 0), in
    /// the order a list of them shows.
    pub fn folders(&self) -> Vec<(&BookmarkInfo, usize)> {
        let mut out: Vec<(&BookmarkInfo, usize)> = Vec::new();
        // The list comes each folder before what is in it: a folder's
        // level is its folder's plus one.
        let mut level: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
        for b in self.items.iter().filter(|b| b.folder) {
            let l = if b.parent == 0 { 0 } else { level.get(&b.parent).map_or(0, |l| l + 1) };
            level.insert(b.id, l);
            out.push((b, l));
        }
        out
    }
}

/// A line of a page's right-click menu that is the program's to carry out
/// (a browser offers them: [`WebView::offer_page_choices`]); taken with
/// [`WebView::take_page_choices`].
#[derive(Debug, Clone, PartialEq)]
pub enum PageChoice {
    BookmarkPage,
    SavePage,
    ViewSource,
    Screenshot,
    OpenLinkWindow(String),
    BookmarkLink(String),
    SaveLink(String),
    SaveImage(String),
    /// Search for the text selected, with the engine the program named
    /// ([`WebView::offer_search`]).
    Search(String),
    /// Go to the address the text selected names.
    GoTo(String),
    /// Watch Part of This Page… with nothing selected: the program lets an
    /// area be dragged out over the page ([`WebView::watch_area`]).
    WatchArea,
    /// What is done with the frame clicked in: its address and title.
    Frame(FrameChoice, String, String),
}

/// What is done with a frame (an iframe's page), from This Frame's submenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameChoice {
    /// Its page in the tab, in place of the page holding it.
    ShowOnly,
    NewTab,
    NewWindow,
    Reload,
    Bookmark,
    SaveAs,
    ViewSource,
}

/// What an import brought in, or why it could not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Imported {
    pub bookmarks: u32,
    pub folders: u32,
    pub already: u32,
    pub skipped: u32,
    pub error: String,
}

/// What Protection blocked over the last `days` days: in all, and by the
/// site whose page it was on, most first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlockedReport {
    pub days: u32,
    pub total: u32,
    pub sites: Vec<(String, u32)>,
}

/// What is kept of sites' cookies and data, and the remembered permissions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SiteData {
    /// For a site with no setting of its own.
    pub default: Keep,
    /// Sites with a setting of their own.
    pub sites: Vec<(String, Keep)>,
    pub permissions: Vec<Remembered>,
    /// Sites allowed to play sound by themselves.
    pub autoplay: Vec<String>,
    /// The certificates the person accepted.
    pub certificates: Vec<vergence_protocol::web::AcceptedCert>,
}

/// Protection's state as the web service last told it.
#[derive(Debug, Clone, PartialEq)]
pub struct Protection {
    pub on: bool,
    pub state: ProtectionState,
    /// Why the last update of its lists failed ("" if it did not).
    pub error: String,
    pub lists: Vec<ListStatus>,
    /// The sites it is turned off for.
    pub sites_off: Vec<String>,
    /// The addresses of the lists that are the person's own.
    pub own: Vec<String>,
    /// How many of the person's own filters are in effect.
    pub mine: u32,
    /// The lists turned on by name ("cookie-notices").
    pub extras: Vec<String>,
    /// Scriptlets the lists call that the web service lacks, with how many
    /// rules call each, most first.
    pub missing: Vec<(String, u32)>,
}

/// The view let go of (a tab closed): its connection ends with it. The
/// thread reading it returns, and the service lets go of what it kept for
/// the view: left open, a closed tab's connection stayed until the program
/// ended, and what the service told it (a download's end) reached nobody.
impl Drop for Inner {
    fn drop(&mut self) {
        self.shared.gone.store(true, Ordering::Relaxed);
        if let Some(c) = self.shared.conn.lock().unwrap_or_else(|e| e.into_inner()).take() {
            c.shutdown();
        }
    }
}

struct Inner {
    region: u32,
    policy: Policy,
    shared: Arc<Shared>,
    /// The connection's thread was started.
    started: bool,
    /// The region's token, until the view is opened with it.
    token: Option<String>,
    /// Open was sent.
    open_sent: bool,
    /// Asked before Open was sent.
    queued: Vec<WebRequest>,
    /// For the program (take_events).
    for_program: Vec<WebEvent>,
    /// The last mark given to a download ([`WebView::download`]).
    last_mark: u32,
    /// Those asked for, by mark, address and when: a service before version
    /// 33 tells them by their address alone.
    downloads_asked: Vec<(u32, String, std::time::Instant)>,
    facts: Facts,
    /// The service fills the region now.
    joined: bool,
    /// Wakes the window (once started), so the program hears what the
    /// toolkit tells it as it hears the page.
    waker: Option<Waker>,
    /// The keyboard to the page (true) or back to the window (false), asked
    /// and not yet told the server.
    keys_wanted: Option<bool>,
    /// The page took the keyboard (a click in it) since the toolkit last
    /// looked: the window's own fields let it go.
    keys_in: bool,
    /// The service's last answer to [`WebView::ask_memory`], not yet taken.
    memory: Option<Memory>,
    /// Its right-click menu offers Watch This Page and Watch Part of This Page….
    offer_watch: bool,
    /// The search engine's name, if the program offers a search for the text
    /// selected (a browser's tabs).
    offer_search: Option<String>,
    /// Its right-click menu offers a browser's lines, and those chosen.
    offer_page: bool,
    page_choices: Vec<PageChoice>,
    /// The bookmarks were asked for: kept up to date as they change (read
    /// again at once while the view is shown, else when it next is).
    wants_bookmarks: bool,
    shown: bool,
    bookmarks_stale: bool,
    /// The bookmarks coming in pages: their revision, those so far.
    bookmarks_coming: Option<(u64, Vec<BookmarkInfo>)>,
}

/// A web view: a handle the program keeps, shown where `web_view(&handle)`
/// is laid out. Cloning gives another handle on the same view.
#[derive(Clone)]
pub struct WebView(Rc<RefCell<Inner>>);

impl std::fmt::Debug for WebView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WebView(region {})", self.region())
    }
}

impl Default for WebView {
    fn default() -> Self {
        WebView::new(Policy::default())
    }
}

impl WebView {
    /// A view that will load nothing until asked; `policy` fixes what its
    /// pages may do (scripts).
    pub fn new(policy: Policy) -> WebView {
        WebView(Rc::new(RefCell::new(Inner {
            region: NEXT_REGION.fetch_add(1, Ordering::Relaxed),
            policy,
            shared: Arc::new(Shared::default()),
            started: false,
            token: None,
            open_sent: false,
            queued: Vec::new(),
            for_program: Vec::new(),
            last_mark: 0,
            downloads_asked: Vec::new(),
            facts: Facts::default(),
            joined: false,
            waker: None,
            keys_wanted: None,
            keys_in: false,
            memory: None,
            offer_watch: false,
            offer_search: None,
            offer_page: false,
            page_choices: Vec::new(),
            wants_bookmarks: false,
            shown: true,
            bookmarks_stale: false,
            bookmarks_coming: None,
        })))
    }

    pub(crate) fn region(&self) -> u32 {
        self.0.borrow().region
    }

    pub(crate) fn same(&self, other: &WebView) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Sent now if the view is open, else when it is.
    fn ask(&self, r: WebRequest) {
        let mut inner = self.0.borrow_mut();
        if !inner.open_sent {
            inner.queued.push(r);
            return;
        }
        let shared = inner.shared.clone();
        drop(inner);
        let mut conn = shared.conn.lock().unwrap_or_else(|e| e.into_inner());
        // A request an older service would not understand is not sent to it.
        if conn.as_ref().is_some_and(|c| c.version < r.since()) {
            return;
        }
        if let Some(c) = conn.as_mut()
            && c.send(&r).is_err()
        {
            *conn = None;
        }
    }

    pub fn load(&self, uri: &str) {
        self.ask(WebRequest::Load { view: VIEW, uri: uri.into() });
    }

    /// Shows `html` as a page whose relative links are read against `base`.
    pub fn load_html(&self, html: &str, base: &str) {
        self.ask(WebRequest::LoadHtml { view: VIEW, html: html.into(), base: base.into() });
    }

    pub fn back(&self) {
        self.ask(WebRequest::Back { view: VIEW });
    }

    pub fn forward(&self) {
        self.ask(WebRequest::Forward { view: VIEW });
    }

    /// The pages Back (or Forward) can reach asked for: told as
    /// WebEvent::Places (version 30; an older service says nothing).
    pub fn places(&self, back: bool) {
        self.ask(WebRequest::Places { view: VIEW, back });
    }

    /// To the `index`th page of the list told last.
    pub fn go_to(&self, list: u32, index: u32) {
        self.ask(WebRequest::GoTo { view: VIEW, list, index });
    }

    pub fn reload(&self) {
        self.ask(WebRequest::Reload { view: VIEW });
    }

    pub fn stop(&self) {
        self.ask(WebRequest::Stop { view: VIEW });
    }

    /// The page's zoom (1 its own size); `text_only`: the text alone.
    pub fn zoom(&self, level: f64, text_only: bool) {
        self.ask(WebRequest::Zoom { view: VIEW, level, text_only });
    }

    /// The top `points` of the view lie under the window's glass.
    pub fn top_inset(&self, points: f64) {
        self.ask(WebRequest::TopInset { view: VIEW, points });
    }

    pub fn edit(&self, command: EditCommand) {
        self.ask(WebRequest::Edit { view: VIEW, command });
    }

    /// Finds `text` (again: the next match; empty: done); matches come as
    /// `WebEvent::Found`.
    pub fn find(&self, text: &str, case_sensitive: bool, backwards: bool) {
        self.ask(WebRequest::Find { view: VIEW, text: text.into(), case_sensitive, backwards });
    }

    /// The answer to a `PermissionRequested` or `ScriptDialog`.
    pub fn answer(&self, ask: u32, yes: bool, text: &str) {
        self.ask(WebRequest::Answer { view: VIEW, ask, yes, text: text.into(), remember: false });
    }

    /// The answer to a `PermissionRequested`, kept for the site until taken
    /// back (it is not asked again).
    pub fn answer_and_remember(&self, ask: u32, yes: bool) {
        self.ask(WebRequest::Answer { view: VIEW, ask, yes, text: String::new(), remember: true });
    }

    /// What is kept of `site`'s cookies and data (None: as for new sites).
    pub fn set_site_data(&self, site: &str, keep: Option<Keep>) {
        self.ask(WebRequest::SetSiteData { site: site.into(), keep });
    }

    /// What is kept of a new site's cookies and data.
    pub fn set_data_default(&self, keep: Keep) {
        self.ask(WebRequest::SetDataDefault { keep });
    }

    /// Every cookie and all data of `site` removed now.
    pub fn forget_site(&self, site: &str) {
        self.ask(WebRequest::ForgetSite { site: site.into() });
    }

    /// A remembered permission taken back: `site` asks again next time.
    pub fn forget_permission(&self, site: &str, kind: &str) {
        self.ask(WebRequest::ForgetPermission { site: site.into(), kind: kind.into() });
    }

    /// Whether its page may be unloaded (long in back); told with
    /// WebEvent::MayUnload.
    pub fn may_unload(&self) {
        self.ask(WebRequest::MayUnload { view: VIEW });
    }

    /// The view in sight, or not (a tab in back): its page hidden to WebKit.
    pub fn set_shown(&self, shown: bool) {
        let stale = {
            let mut inner = self.0.borrow_mut();
            inner.shown = shown;
            shown && std::mem::take(&mut inner.bookmarks_stale)
        };
        self.ask(WebRequest::Shown { view: VIEW, shown });
        if stale {
            self.ask(WebRequest::Bookmarks { from: 0 });
        }
    }

    /// Its right-click menu offers a browser's lines ([`PageChoice`]).
    pub fn offer_page_choices(&self, on: bool) {
        self.0.borrow_mut().offer_page = on;
    }

    pub(crate) fn offers_page_choices(&self) -> bool {
        self.0.borrow().offer_page
    }

    /// A browser's line chosen in the page's menu: the program's to carry
    /// out, woken to take it.
    pub(crate) fn choose_page(&self, c: PageChoice) {
        let mut inner = self.0.borrow_mut();
        inner.page_choices.push(c);
        if let Some(w) = &inner.waker {
            w.wake();
        }
    }

    /// The lines chosen since last taken.
    pub fn take_page_choices(&self) -> Vec<PageChoice> {
        std::mem::take(&mut self.0.borrow_mut().page_choices)
    }

    /// `uri` downloaded as a link's download would be: told as a Download,
    /// or DownloadFailed, with the mark given here.
    pub fn download(&self, uri: &str) -> u32 {
        let mark = {
            let mut inner = self.0.borrow_mut();
            inner.last_mark = inner.last_mark.wrapping_add(1).max(1);
            let mark = inner.last_mark;
            inner.downloads_asked.retain(|(_, _, at)| at.elapsed() < DOWNLOAD_ASKED);
            inner.downloads_asked.push((mark, uri.into(), std::time::Instant::now()));
            mark
        };
        self.ask(WebRequest::Download { view: VIEW, uri: uri.into(), mark });
        mark
    }

    /// The view's frames showing `uri` loaded again.
    pub fn reload_frame(&self, uri: &str) {
        self.ask(WebRequest::ReloadFrame { view: VIEW, uri: uri.into() });
    }

    /// The bookmarks read (into [`Facts::bookmarks`]), and read again
    /// whenever they change from now on.
    pub fn bookmarks(&self) {
        self.0.borrow_mut().wants_bookmarks = true;
        self.ask(WebRequest::Bookmarks { from: 0 });
    }

    /// A page kept in `folder` (0: where the star saves).
    pub fn add_bookmark(&self, folder: u64, name: &str, uri: &str) {
        self.ask(WebRequest::AddBookmark { folder, name: name.into(), uri: uri.into() });
    }

    /// The same, at `index` among the folder's items (u32::MAX: last).
    pub fn add_bookmark_at(&self, folder: u64, index: u32, name: &str, uri: &str) {
        self.ask(WebRequest::AddBookmarkAt { folder, index, name: name.into(), uri: uri.into() });
    }

    /// A bookmark's name and address, or a folder's name.
    pub fn edit_bookmark(&self, id: u64, name: &str, uri: &str) {
        self.ask(WebRequest::EditBookmark { id, name: name.into(), uri: uri.into() });
    }

    /// Moved into `folder` at `index` (u32::MAX: last).
    pub fn move_bookmark(&self, id: u64, folder: u64, index: u32) {
        self.ask(WebRequest::MoveBookmark { id, folder, index });
    }

    pub fn remove_bookmark(&self, id: u64) {
        self.ask(WebRequest::RemoveBookmark { id });
    }

    pub fn new_folder(&self, parent: u64, name: &str) {
        self.ask(WebRequest::NewFolder { parent, name: name.into() });
    }

    /// The certificate the page was refused for accepted for its host, and
    /// the page loaded again.
    pub fn accept_certificate(&self) {
        self.ask(WebRequest::AcceptCertificate { view: VIEW });
    }

    /// The certificate accepted for `host` taken back.
    pub fn forget_certificate(&self, host: &str) {
        self.ask(WebRequest::ForgetCertificate { host: host.into() });
    }

    /// Bookmarks imported from another browser's export (an HTML file).
    pub fn import_bookmarks(&self, path: &str) {
        self.ask(WebRequest::ImportBookmarks { path: path.into() });
    }

    /// History read again from its newest visit (into [`Facts::history`]),
    /// those `query`'s words are in (empty: all).
    pub fn history(&self, query: &str) {
        self.ask(WebRequest::Visits { query: query.into(), from: 0 });
    }

    /// The next page of history after those read (a list scrolled to its end).
    pub fn more_history(&self) {
        let next = {
            let inner = self.0.borrow();
            inner.facts.history.as_ref().filter(|h| h.more).map(|h| (h.query.clone(), h.visits.len() as u32))
        };
        if let Some((query, from)) = next {
            self.ask(WebRequest::Visits { query, from });
        }
    }

    /// Whether its page's color may be its site's theme-color, or only
    /// ever the colors in view (an older service: always the theme-color).
    pub fn set_site_color(&self, on: bool) {
        self.ask(WebRequest::SiteColor { view: VIEW, on });
    }

    /// History kept for `days` days (0: all of it).
    pub fn set_history_days(&self, days: u32) {
        self.ask(WebRequest::SetHistoryDays { days });
    }

    /// History cleared from `since` on (0: all of it); named trails kept
    /// whole if `keep_named`.
    pub fn clear_history(&self, since: u64, keep_named: bool) {
        self.ask(WebRequest::ClearHistory { since, keep_named });
    }

    /// Every visit to the page at `uri` gone from history and the trails.
    pub fn remove_page(&self, uri: &str) {
        self.ask(WebRequest::RemovePage { uri: uri.into() });
    }

    /// The view's sound muted, or not.
    pub fn mute(&self, muted: bool) {
        self.ask(WebRequest::Mute { view: VIEW, muted });
    }

    /// The page's fullscreen ended (Escape).
    pub fn leave_fullscreen(&self) {
        self.ask(WebRequest::LeaveFullscreen { view: VIEW });
    }

    /// `site` allowed to play sound by itself, or not.
    pub fn set_site_autoplay(&self, site: &str, allow: bool) {
        self.ask(WebRequest::SetSiteAutoplay { site: site.into(), allow });
    }

    /// Asks for site data's settings: they come as [`Facts::site_data`].
    /// What Protection blocked over the last days, told as
    /// [`Facts::report`] (a web service before version 9 never answers).
    pub fn blocked_report(&self) {
        self.ask(WebRequest::BlockedReport);
    }

    /// The open trails (`query` empty), told as [`Facts::trails`], or the
    /// closed ones its words are in, told as [`Facts::found_trails`].
    pub fn trails(&self, query: &str) {
        self.ask(WebRequest::Trails { query: query.into() });
    }

    /// The page goes back to where `trail` was left, and goes on with it.
    pub fn resume_trail(&self, trail: u64) {
        self.ask(WebRequest::ResumeTrail { view: VIEW, trail });
    }

    /// As [`WebView::resume_trail`], at the trail's page `uri` (version 23;
    /// an older service is asked to resume where the trail was left).
    pub fn resume_trail_at(&self, trail: u64, uri: &str) {
        if self.tells_painted() {
            self.ask(WebRequest::ResumeTrailAt { view: VIEW, trail, uri: uri.into() });
        } else {
            self.resume_trail(trail);
        }
    }

    pub fn rename_trail(&self, trail: u64, name: &str) {
        self.ask(WebRequest::RenameTrail { trail, name: name.into() });
    }

    /// A branch of a trail removed, from its page at `uri` on.
    pub fn remove_branch(&self, trail: u64, uri: &str) {
        self.ask(WebRequest::RemoveBranch { trail, uri: uri.into() });
    }

    pub fn close_trail(&self, trail: u64) {
        self.ask(WebRequest::CloseTrail { trail });
    }

    /// The page watched, whole or the part selected; told with
    /// WebEvent::Watching.
    pub fn watch(&self, part: bool) {
        self.ask(WebRequest::Watch { view: VIEW, part });
    }

    /// The part of the page in an area dragged out over it, in the page's
    /// own units (CSS pixels from its viewport's top left): found and told
    /// with WebEvent::AreaFound, or, `confirm`, watched and told with
    /// WebEvent::Watching.
    pub fn watch_area(&self, x: f64, y: f64, width: f64, height: f64, confirm: bool) {
        self.ask(WebRequest::WatchArea { view: VIEW, x, y, width, height, confirm });
    }

    /// The page's right-click menu offers Watch This Page and Watch Part of
    /// This Page… (a browser's tabs; not a message's view).
    pub fn offer_watch(&self, on: bool) {
        self.0.borrow_mut().offer_watch = on;
    }

    pub(crate) fn offers_watch(&self) -> bool {
        self.0.borrow().offer_watch
    }

    /// The page's right-click menu offers "Search `engine`" for the text
    /// selected, and "Go to" an address selected (a browser's tabs): both
    /// told the program as a [`PageChoice`].
    pub fn offer_search(&self, engine: &str) {
        self.0.borrow_mut().offer_search = Some(engine.to_string());
    }

    pub(crate) fn offers_search(&self) -> Option<String> {
        self.0.borrow().offer_search.clone()
    }

    /// Every watch, told as [`Facts::watches`] (and again whenever one changes).
    pub fn watches(&self) {
        self.ask(WebRequest::Watches);
    }

    pub fn set_watch(&self, watch: u64, every: Every, notify: bool) {
        self.ask(WebRequest::SetWatch { watch, every, notify });
    }

    pub fn unwatch(&self, watch: u64) {
        self.ask(WebRequest::Unwatch { watch });
    }

    /// Every watch read now, due or not.
    pub fn check_watches(&self) {
        self.ask(WebRequest::CheckWatches);
    }

    /// The changes shown were looked at.
    pub fn seen_watches(&self) {
        self.ask(WebRequest::SeenWatches);
    }

    pub fn site_data_status(&self) {
        self.ask(WebRequest::SiteDataStatus);
    }

    /// Asks for Protection's state: it comes as [`Facts::protection`] (and
    /// a `Protection` event), as it does whenever it changes.
    pub fn protection_status(&self) {
        self.ask(WebRequest::ProtectionStatus);
    }

    /// Protection on or off for every site (on the first time, its lists
    /// are fetched then).
    pub fn set_protection(&self, on: bool) {
        self.ask(WebRequest::SetProtection { on });
    }

    /// Protection's lists fetched again now.
    pub fn update_lists(&self) {
        self.ask(WebRequest::UpdateLists);
    }

    /// Protection on or off for `site` (as [`Facts::site`] names it).
    pub fn set_site_protection(&self, site: &str, on: bool) {
        self.ask(WebRequest::SetSiteProtection { site: site.into(), on });
    }

    /// A list of the person's own, fetched with the others (`name` empty:
    /// named from its address).
    pub fn add_list(&self, name: &str, address: &str) {
        self.ask(WebRequest::AddList { name: name.into(), address: address.into() });
    }

    /// One of the person's own lists taken away.
    pub fn remove_list(&self, address: &str) {
        self.ask(WebRequest::RemoveList { address: address.into() });
    }

    /// One of the lists turned on by name ("cookie-notices"), on or off.
    pub fn set_extra(&self, name: &str, on: bool) {
        self.ask(WebRequest::SetExtra { name: name.into(), on });
    }

    /// Every view's pages in the dark style or the light one
    /// (prefers-color-scheme), for the whole service (web protocol 29).
    pub fn set_pages_dark(&self, dark: bool) {
        self.ask(WebRequest::SetPagesDark { dark });
    }

    /// Asks for the person's own filters: they come as a `MyFilters` event.
    pub fn my_filters(&self) {
        self.ask(WebRequest::MyFilters);
    }

    /// The person's own filters, replacing what was there.
    pub fn set_my_filters(&self, text: &str) {
        self.ask(WebRequest::SetMyFilters { text: text.into() });
    }

    /// The answer to a `Download`: where to save it, or empty to cancel.
    pub fn save_download(&self, download: u32, path: &str) {
        self.ask(WebRequest::SaveDownload { download, path: path.into() });
    }

    /// As [`Self::save_download`], for a download that is the program's
    /// own business (a page's source read for an editor): it is not put in
    /// the downloads' list.
    pub fn save_unlisted(&self, download: u32, path: &str) {
        self.ask(WebRequest::SaveUnlisted { download, path: path.into() });
    }

    /// The session's downloads asked for: told as `WebEvent::Downloads`
    /// now, and again whenever the list changes.
    pub fn downloads_status(&self) {
        self.ask(WebRequest::DownloadsStatus);
    }

    /// A download of the list stopped while it comes (whichever view began it).
    pub fn cancel_download(&self, id: u32) {
        self.ask(WebRequest::CancelDownload { id });
    }

    /// One that has ended taken out of the list; never its file.
    pub fn remove_download(&self, id: u32) {
        self.ask(WebRequest::RemoveDownload { id });
    }

    /// Every one that has ended taken out of the list.
    pub fn clear_downloads(&self) {
        self.ask(WebRequest::ClearDownloads);
    }

    /// The list was looked at: what has ended is seen, in every program.
    pub fn downloads_seen(&self) {
        self.ask(WebRequest::DownloadsSeen);
    }

    /// The window's keyboard to the page (a browser after its address is
    /// entered), or back to the window (`false`: its own field takes it).
    pub fn take_keys(&self, to_page: bool) {
        self.0.borrow_mut().keys_wanted = Some(to_page);
    }

    pub(crate) fn keys_wanted(&self) -> Option<bool> {
        self.0.borrow_mut().keys_wanted.take()
    }

    /// Whether the page took the keyboard since last asked.
    pub(crate) fn took_keys(&self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().keys_in)
    }

    /// What the pages use against the machine's budget for them, told once
    /// as [`WebView::take_memory`] (version 22; an older service says
    /// nothing).
    pub fn ask_memory(&self) {
        self.ask(WebRequest::Memory);
    }

    /// Whether the service tells when a new page has drawn its first frame
    /// (WebEvent::Painted, version 23); false until it has answered.
    pub fn tells_painted(&self) -> bool {
        let inner = self.0.borrow();
        let conn = inner.shared.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.as_ref().is_some_and(|c| c.version >= 23)
    }

    /// A state the service told in WebEvent::SavedState given back: the page
    /// takes its history and comes back where it was; `fallback` (its
    /// address) is loaded instead when the state cannot be read, or by an
    /// older service, which knows no states.
    pub fn restore_state(&self, state: &[u8], fallback: &str) {
        let old = {
            let inner = self.0.borrow();
            let conn = inner.shared.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.as_ref().is_some_and(|c| c.version < 22)
        };
        if old || state.is_empty() {
            self.load(fallback);
            return;
        }
        for (part, more) in vergence_protocol::web::state_parts(state) {
            self.ask(WebRequest::RestoreState { view: VIEW, part: part.to_vec(), more, fallback: fallback.into() });
        }
    }

    /// The service's answer to [`WebView::ask_memory`], once.
    pub fn take_memory(&self) -> Option<Memory> {
        self.0.borrow_mut().memory.take()
    }

    /// As if the service had said `e` (the toolkit's tests).
    #[cfg(test)]
    pub(crate) fn heard(&self, e: WebEvent) {
        let shared = self.0.borrow().shared.clone();
        shared.incoming.lock().unwrap().push(e);
    }

    /// What the page said since last asked, for the program: everything but
    /// the right-click menus and select lists the toolkit shows itself.
    pub fn take_events(&self) -> Vec<WebEvent> {
        std::mem::take(&mut self.0.borrow_mut().for_program)
    }

    /// What the page told last.
    pub fn facts(&self) -> Facts {
        self.0.borrow().facts.clone()
    }

    /// Why the view cannot show (the service would not start, or went away).
    pub fn failed(&self) -> Option<String> {
        self.0.borrow().shared.failed.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Starts the connection, once, on its own thread: it wakes the window
    /// when it is made and whenever the service says something.
    pub(crate) fn start(&self, waker: &Waker, app_id: &str) {
        let mut inner = self.0.borrow_mut();
        if inner.started {
            return;
        }
        inner.started = true;
        inner.waker = Some(waker.clone());
        let (shared, waker, app_id) = (inner.shared.clone(), waker.clone(), app_id.to_string());
        let spawned = std::thread::Builder::new().name("web view".into()).spawn(move || {
            let reader = match Connection::open(&app_id).and_then(|c| {
                let r = c.try_clone().map_err(vergence_protocol::web::WebError::Io)?;
                Ok((c, r))
            }) {
                Ok((c, r)) => {
                    // Let go of while it was being made: ended here.
                    if shared.gone.load(Ordering::Relaxed) {
                        c.shutdown();
                        return;
                    }
                    *shared.conn.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
                    // (Let go of between the two: the same.)
                    if shared.gone.load(Ordering::Relaxed)
                        && let Some(c) = shared.conn.lock().unwrap_or_else(|e| e.into_inner()).take()
                    {
                        c.shutdown();
                        return;
                    }
                    waker.wake();
                    r
                }
                Err(e) => {
                    *shared.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
                    waker.wake();
                    return;
                }
            };
            let mut reader = reader;
            loop {
                match reader.read() {
                    Ok(Some(e)) => {
                        shared.incoming.lock().unwrap_or_else(|e| e.into_inner()).push(e);
                        waker.wake();
                    }
                    _ => {
                        *shared.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(WENT_AWAY.into());
                        *shared.conn.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        waker.wake();
                        return;
                    }
                }
            }
        });
        if spawned.is_err() {
            *inner.shared.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some("no thread for the web view".into());
        }
    }

    /// The server gave the region's token.
    pub(crate) fn token(&self, token: &str) {
        self.0.borrow_mut().token = Some(token.to_string());
        self.open_if_ready();
    }

    pub(crate) fn joined(&self, joined: bool) {
        self.0.borrow_mut().joined = joined;
    }

    /// Opens the view once there is both a connection and a token, then
    /// sends what waited.
    fn open_if_ready(&self) {
        let mut inner = self.0.borrow_mut();
        if inner.open_sent {
            return;
        }
        let Some(token) = inner.token.clone() else { return };
        let shared = inner.shared.clone();
        let mut conn = shared.conn.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = conn.as_mut() else { return };
        let mut ok = c.send(&WebRequest::Open { view: VIEW, token, policy: inner.policy.clone() }).is_ok();
        for r in std::mem::take(&mut inner.queued) {
            if c.version >= r.since() {
                ok = ok && c.send(&r).is_ok();
            }
        }
        if !ok {
            *conn = None;
        }
        inner.open_sent = true;
        inner.token = None;
    }

    /// After a wake: what the service said, sorted. Returns the right-click
    /// menu or select list to show, if one came (the last wins).
    pub(crate) fn pump(&self) -> Option<WebEvent> {
        self.open_if_ready();
        let incoming = {
            let inner = self.0.borrow();
            let shared = inner.shared.clone();
            drop(inner);
            std::mem::take(&mut *shared.incoming.lock().unwrap_or_else(|e| e.into_inner()))
        };
        let mut shown = None;
        // Pages of bookmarks to ask for once the view is let go of.
        let mut ask_from: Option<u32> = None;
        let mut inner = self.0.borrow_mut();
        let marks_missing = {
            let conn = inner.shared.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.as_ref().is_some_and(|c| c.version < 33)
        };
        for e in incoming {
            match &e {
                WebEvent::Bookmarks { revision, total, from, last_folder, items } => {
                    let coming = inner.bookmarks_coming.take();
                    let mut have = match coming {
                        Some((r, have)) if r == *revision && have.len() == *from as usize => have,
                        _ if *from == 0 => Vec::new(),
                        // A page of another revision, or not the next: start over.
                        _ => {
                            ask_from = Some(0);
                            Vec::new()
                        }
                    };
                    if *from as usize == have.len() {
                        have.extend(items.iter().cloned());
                    }
                    if have.len() >= *total as usize {
                        inner.facts.bookmarks =
                            Some(Bookmarks { revision: *revision, last_folder: *last_folder, items: have });
                    } else if !items.is_empty() && ask_from.is_none() {
                        // More to come (an empty page short of the total
                        // would ask forever: let go).
                        ask_from = Some(have.len() as u32);
                        inner.bookmarks_coming = Some((*revision, have));
                    }
                }
                WebEvent::BookmarksChanged { revision } => {
                    let had = inner.facts.bookmarks.as_ref().map(|b| b.revision);
                    if inner.wants_bookmarks && had != Some(*revision) {
                        if inner.shown {
                            ask_from = Some(0);
                        } else {
                            inner.bookmarks_stale = true;
                        }
                    }
                }
                WebEvent::Visits { query, from, visits, more, days } => {
                    let h = inner.facts.history.get_or_insert_with(History::default);
                    if *from == 0 || h.query != *query || h.visits.len() != *from as usize {
                        // A first page, or not the next one: the list starts over.
                        h.visits.clear();
                    }
                    if h.visits.len() == *from as usize {
                        h.visits.extend(visits.iter().cloned());
                    }
                    h.query = query.clone();
                    h.more = *more;
                    h.days = *days;
                }
                WebEvent::HistoryCleared => {
                    // What was read is stale: read again by whoever shows it.
                    if let Some(h) = inner.facts.history.as_mut() {
                        h.visits.clear();
                        h.more = false;
                    }
                }
                // The rest of what was read stands, and where a list of it is.
                WebEvent::PagesRemoved { uri, site } => {
                    if let Some(h) = inner.facts.history.as_mut() {
                        h.visits.retain(|v| !removed(&v.uri, uri, site));
                    }
                }
                WebEvent::Imported { bookmarks, folders, already, skipped, error } => {
                    inner.facts.imported = Some(Imported {
                        bookmarks: *bookmarks,
                        folders: *folders,
                        already: *already,
                        skipped: *skipped,
                        error: error.clone(),
                    });
                }
                _ => {}
            }
            let f = &mut inner.facts;
            match &e {
                WebEvent::Title { title, .. } => f.title = title.clone(),
                WebEvent::Address { uri, .. } => f.uri = uri.clone(),
                WebEvent::Progress { fraction, loading, .. } => f.progress = (*fraction, *loading),
                WebEvent::History { back, forward, .. } => (f.back, f.forward) = (*back, *forward),
                WebEvent::Security { level, .. } => {
                    // A new connection's state: the old certificate's words go
                    // (the new one's follow, for HTTPS).
                    f.security = Some(*level);
                    f.certificate = None;
                }
                WebEvent::Certificate { subject, issuer, not_after, fingerprint, .. } => {
                    f.certificate = Some(PageCert {
                        subject: subject.clone(),
                        issuer: issuer.clone(),
                        not_after: *not_after,
                        fingerprint: fingerprint.clone(),
                    })
                }
                WebEvent::PageColor { hue, saturation, highlight, theme, .. } => {
                    let c = PageColor { hue: *hue, saturation: *saturation, highlight: *highlight, theme: *theme };
                    // A look at the content close to the last one leaves it:
                    // scrolling through a page does not make its color
                    // wander.
                    if !f.page_color.is_some_and(|old| old.near(&c)) {
                        f.page_color = Some(c);
                    }
                }
                WebEvent::HoveredLink { uri, .. } => f.hovered = uri.clone(),
                WebEvent::KeysIn { .. } => inner.keys_in = true,
                WebEvent::Memory { used, budget, short, pages } => {
                    inner.memory = Some(Memory { used: *used, budget: *budget, short: *short, pages: *pages })
                }
                WebEvent::Site { site, protection, keep, permissions, autoplay, .. } => {
                    (f.site, f.protected, f.keep, f.permissions, f.autoplay) =
                        (site.clone(), *protection, *keep, permissions.clone(), *autoplay)
                }
                WebEvent::SiteData { default, sites, permissions, autoplay, certificates } => {
                    f.site_data = Some(SiteData {
                        default: *default,
                        sites: sites.clone(),
                        permissions: permissions.clone(),
                        autoplay: autoplay.clone(),
                        certificates: certificates.clone(),
                    })
                }
                WebEvent::Fullscreen { on, .. } => f.fullscreen = *on,
                WebEvent::Playing { audio, muted, .. } => (f.playing, f.muted) = (*audio, *muted),
                WebEvent::Media { video, sound, .. } => (f.video, f.sound) = (*video, *sound),
                WebEvent::Blocked { count, .. } => f.blocked = *count,
                WebEvent::Waiting { host, .. } => f.waiting = host.clone(),
                WebEvent::PageReport { blocked, left_out, .. } => {
                    f.blocked_hosts = blocked.clone();
                    f.left_out = left_out.clone();
                }
                WebEvent::Watches { watches } => f.watches = Some(watches.clone()),
                WebEvent::Trails { query, trails, closed } => {
                    if query.is_empty() {
                        f.trails = Some((trails.clone(), *closed));
                    } else {
                        f.found_trails = Some((query.clone(), trails.clone()));
                    }
                }
                WebEvent::BlockedReport { days, total, sites } => {
                    f.report = Some(BlockedReport { days: *days, total: *total, sites: sites.clone() })
                }
                WebEvent::Protection { on, state, error, lists, sites_off, own, mine, extras, missing } => {
                    f.protection = Some(Protection {
                        on: *on,
                        state: *state,
                        error: error.clone(),
                        lists: lists.clone(),
                        sites_off: sites_off.clone(),
                        own: own.clone(),
                        mine: *mine,
                        extras: extras.clone(),
                        missing: missing.clone(),
                    })
                }
                _ => {}
            }
            match e {
                WebEvent::Download { view, download, uri, name, mark: 0 } if marks_missing => {
                    let i =
                        inner.downloads_asked.iter().position(|(_, u, at)| *u == uri && at.elapsed() < DOWNLOAD_ASKED);
                    let mark = i.map_or(0, |i| inner.downloads_asked.remove(i).0);
                    inner.for_program.push(WebEvent::Download { view, download, uri, name, mark });
                }
                WebEvent::ContextMenu { .. } => shown = Some(e),
                WebEvent::SelectList { .. } => shown = Some(e),
                e => inner.for_program.push(e),
            }
        }
        drop(inner);
        if let Some(from) = ask_from {
            self.ask(WebRequest::Bookmarks { from });
        }
        shown
    }

    /// The person chose line `index` of the select list (or none: -1).
    pub(crate) fn choose(&self, index: i32) {
        self.ask(WebRequest::Choose { view: VIEW, index });
    }

    /// For the program, as if the page had asked it (a menu's "Open Link in
    /// New Tab" is the program's to do, as a page's new window is).
    pub(crate) fn tell_program(&self, e: WebEvent) {
        let mut inner = self.0.borrow_mut();
        inner.for_program.push(e);
        if let Some(w) = &inner.waker {
            w.wake();
        }
    }
}

/// The lines of a select list as the server's menu: choices by their
/// index, a group's heading and disabled lines faint, the selected one
/// checked.
pub(crate) fn list_lines(items: &[SelectItem], base: u32) -> Vec<vergence_ui::MenuLine> {
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let label = if it.group_child { format!("    {}", it.label) } else { it.label.clone() };
            vergence_ui::MenuLine::Item {
                id: base + i as u32,
                label,
                keys: String::new(),
                enabled: it.enabled && !it.group_label,
                checked: (!it.group_label).then_some(it.selected),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_color_near_the_last_leaves_it() {
        use super::PageColor;
        let c = |hue, saturation, theme| PageColor { hue, saturation, highlight: 0.7, theme };
        assert!(c(355.0, 0.5, false).near(&c(8.0, 0.45, false)), "across red, close");
        assert!(!c(200.0, 0.5, false).near(&c(230.0, 0.5, false)), "a hue apart");
        assert!(!c(200.0, 0.5, false).near(&c(200.0, 0.3, false)), "duller");
        assert!(c(10.0, 0.0, false).near(&c(250.0, 0.01, false)), "both gray");
        assert!(!c(200.0, 0.5, true).near(&c(200.0, 0.5, false)), "a theme-color always wins");
    }

    use super::*;

    #[test]
    fn requests_wait_for_the_view() {
        let v = WebView::default();
        v.load("https://example.org/");
        v.top_inset(84.0);
        assert_eq!(v.0.borrow().queued.len(), 2);
        // No connection yet: a token alone opens nothing.
        v.token("0123456789abcdef0123456789abcdef");
        assert!(!v.0.borrow().open_sent);
        assert_eq!(v.0.borrow().queued.len(), 2);
    }

    #[test]
    fn menus_go_to_the_toolkit_the_rest_to_the_program() {
        let v = WebView::default();
        let shared = v.0.borrow().shared.clone();
        shared.incoming.lock().unwrap().extend([
            WebEvent::Title { view: 1, title: "Example".into() },
            WebEvent::ContextMenu {
                view: 1,
                x: 1.0,
                y: 2.0,
                link: String::new(),
                image: String::new(),
                media: String::new(),
                editable: false,
                selection: false,
                frame: String::new(),
                frame_title: String::new(),
                selected: String::new(),
            },
            WebEvent::Found { view: 1, matches: 2 },
        ]);
        assert!(matches!(v.pump(), Some(WebEvent::ContextMenu { .. })));
        assert_eq!(v.facts().title, "Example");
        let told = v.take_events();
        assert_eq!(told.len(), 2);
        assert!(matches!(told[1], WebEvent::Found { matches: 2, .. }));
    }

    #[test]
    fn a_select_list_as_menu_lines() {
        let item = |label: &str, enabled, selected, group_label, group_child| SelectItem {
            label: label.into(),
            enabled,
            selected,
            group_label,
            group_child,
        };
        let lines = list_lines(&[item("Fruit", false, false, true, false), item("Pear", true, true, false, true)], 100);
        assert_eq!(
            lines[0],
            vergence_ui::MenuLine::Item {
                id: 100,
                label: "Fruit".into(),
                keys: String::new(),
                enabled: false,
                checked: None
            }
        );
        assert_eq!(
            lines[1],
            vergence_ui::MenuLine::Item {
                id: 101,
                label: "    Pear".into(),
                keys: String::new(),
                enabled: true,
                checked: Some(true)
            }
        );
    }
}

/// The address a selection names, as a person would type it, if it is one:
/// a single word that names its web scheme, or a host with a dot and a
/// lettered last part ("example.org/path", not "3.14" or "e.g."). None for
/// anything else, which is searched for instead.
pub fn selected_address(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', ',', ';', ':', ')', '!', '?']).trim_start_matches('(');
    if t.is_empty() || t.contains(char::is_whitespace) || t.chars().count() > 300 {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) {
        return (!rest.is_empty()).then(|| t.to_string());
    }
    if lower.contains("://") || lower.contains('@') {
        return None;
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels.last().copied().unwrap_or("");
    let ok = labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && last.chars().count() >= 2
        && last.chars().all(char::is_alphabetic);
    ok.then(|| t.to_string())
}

#[cfg(test)]
mod selected_tests {
    use super::selected_address;

    #[test]
    fn an_address_selected_is_told_apart_from_words() {
        assert_eq!(selected_address("example.org").as_deref(), Some("example.org"));
        assert_eq!(selected_address(" store.ui.com/us/en, ").as_deref(), Some("store.ui.com/us/en"));
        assert_eq!(selected_address("https://a.example/x?y=1").as_deref(), Some("https://a.example/x?y=1"));
        assert_eq!(selected_address("(news.example:8080/today)").as_deref(), Some("news.example:8080/today"));
        assert_eq!(selected_address("3.14"), None, "a number");
        assert_eq!(selected_address("e.g."), None);
        assert_eq!(selected_address("two words.com"), None);
        assert_eq!(selected_address("me@example.org"), None, "a mail address");
        assert_eq!(selected_address("javascript:alert(1)"), None);
        assert_eq!(selected_address("ftp://files.example"), None);
        assert_eq!(selected_address("hello"), None);
    }
}
