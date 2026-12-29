//! vergence-web: the session's web service (web milestone 2, step 2).
//!
//! One process per session, started by the first program that wants a web
//! view (vergence_protocol::web::Connection::open) and gone a while after the
//! last view closes. It listens on an owner-only socket in the runtime
//! directory for programs speaking the web protocol; each view a program
//! opens is a WebKitWebView on our WPE platform that fills a region of the
//! program's window: vergence-web presents the region's token to the server
//! (`EmbedJoin`) on its own connection, attaches the view's frames there and
//! takes the input over the region from the server. What the page asks
//! (a new window, a select list, a permission, its own dialogs, a download's
//! destination) is told to the program, which answers; what waits for an
//! answer gets a safe default if the program never gives one. The program never holds
//! the page's pixels, and WebKit never runs in the program. Pages run in
//! WebKit's own web processes, one per site, as WebKit does (web milestone 2, question 4).
//!
//! Installed in libexec/vergence. `VERGENCE_WEB_LINGER=S` keeps it S seconds
//! after the last view and program are gone (30 by default);
//! `VERGENCE_WEB_DEBUG=1` traces requests and frames on stderr, with times.
//!
//! Rule: never call into WebKit while the server connection is borrowed:
//! WebKit may hand over a frame from inside the call, and the view's host
//! sends it on that connection.
//!
//! Start reading: `main`, then `Service::request` (a program's requests) and
//! `Service::server_event` (the server's).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use std::time::{Duration, Instant};

use vergence_protocol::{
    Client,
    bus::{ClientMsg, OutputInfo, ServerMsg, Topic},
    sock,
    transfers::{self, Ask as Turn, At, Begin, Say, State},
    web::{self, Keep, ListStatus, ProtectionState, Remembered, Security, WebEvent, WebRequest},
    window::{GestureKind, WinEvent, WinRequest},
    wire::FrameReader,
};
use vergence_web::{
    Change, Platform, WebView,
    bookmarks::Bookmarks,
    certs::{self, Accepteds},
    filters::{Filter, Manager, Store},
    host::{KeepHost, ServerHost, Shown, handle_event},
    landing::{self, Drive, Work},
    page::{Dialog, Download, Fetch, OptionMenu, Permission},
    protection::{self, Paths, Settings},
    repeat::KeyRepeat,
    report::{self, Report},
    sitedata,
    trails::{self, Trails},
    watches::{self, Watches},
};

/// How long after a site's last page goes before its data is forgotten, when
/// it is forgotten on close (a reload or a quick return keeps it).
const FORGET_GRACE: Duration = Duration::from_secs(15);
/// How many of the toolbar's sites are looked up when the service starts.
const MAX_PREFETCH: usize = 20;

/// A program connected to the service.
struct Program {
    stream: UnixStream,
    reader: FrameReader,
    app_id: String,
    /// Its process, where the kernel says: two programs of one app from two
    /// processes are two windows of it.
    pid: Option<u32>,
    /// It asked for the downloads' list: it shows one, so what it saves goes
    /// in it. A program that shows none (a viewer, a test's tool) saves its
    /// downloads unlisted, or they would turn up in another program's list.
    lists: bool,
    /// Said hello and agreed a version, and which (events newer than it are
    /// not sent).
    welcomed: bool,
    version: u32,
}

/// What a view last told its program, to send only what changed.
#[derive(Default, PartialEq)]
struct Told {
    title: String,
    uri: String,
    progress: Option<(f64, bool)>,
    history: Option<(bool, bool)>,
    hover: String,
    security: Option<Security>,
    site: Option<SiteTold>,
    /// Whether the page plays sound, and whether the view is muted.
    playing: Option<(bool, bool)>,
    /// Whether it plays a video that is watched, and sound that is heard.
    media: (bool, bool),
}

/// The site shown, whether Protection applies to it, what is kept of its
/// data and its remembered permissions (kind, allowed).
type SiteTold = (String, bool, Keep, Vec<(String, bool)>, bool);

/// A question the page asked that waits for the program's answer.
enum Ask {
    /// The request, its kind and the site that asked.
    Permission(Permission, String, String),
    Dialog(Dialog),
}

struct View {
    program: u64,
    /// The program's own number for it.
    number: u32,
    web: WebView,
    /// Filled its region (the server answered the join).
    joined: bool,
    told: Told,
    /// Some of this page came over plain HTTP.
    mixed: bool,
    /// The select list open, waiting for Choose.
    menu: Option<OptionMenu>,
    /// Permission requests and dialogs waiting for Answer, by their number.
    asks: HashMap<u32, Ask>,
    next_ask: u32,
    /// Its content manager, when its policy lets Protection apply.
    manager: Option<Manager>,
    /// Protection's filters are in its manager now.
    filtered: bool,
    /// Loads Protection blocked on its page so far.
    blocked: u32,
    /// Their addresses (at most protection::MAX_COLLAPSE), for hiding what
    /// they were for; and whether that was done again once the page loaded.
    blocked_urls: Vec<String>,
    collapsed_at_load: bool,
    /// What its page has begun and not ended, and what holds it up (waiting.rs).
    waits: vergence_web::waiting::Waits,
    /// The host its page was last found waiting for ("": none).
    waiting_told: String,
    /// Hosts whose requests were refused on this page as not answering.
    left_out: Vec<String>,
    /// The hosts Protection blocked loads from on this page, and how many.
    blocked_hosts: Vec<(String, u32)>,
    /// What the page's frames play (each frame's mark): a video that is
    /// watched, sound that is heard.
    media: std::collections::HashMap<String, (bool, bool)>,
    /// The page-color script run since its page loaded (color.rs: once a load).
    colored_at_load: bool,
    /// Its site's own theme-color may be its page's color (SiteColor; yes
    /// until the program says otherwise).
    site_color: bool,
    /// The color last told for its page was its site's theme-color (a look
    /// again, after a scroll, leaves it be).
    theme_told: bool,
    /// Parts of a saved state given back so far (RestoreState).
    restoring: Vec<u8>,
    /// Its page was given back with its history (a tab of the last sitting,
    /// or one let go of to save memory): the page it comes to is not a
    /// visit, and goes on with the trail it was left on.
    given_back: bool,
    /// The frame it shows now (its host keeps it), for the page's color.
    shown: Rc<RefCell<vergence_web::host::Shown>>,
    /// The host of the page it shows (for forgetting a site's data once its
    /// last page is gone).
    host: String,
    /// Its pages make trails (its policy); the trail they join; the program
    /// asked for the page loading now (an address or search of the person's:
    /// a new trail); when it last reached a page (seconds since 1970).
    trails: bool,
    trail: Option<u64>,
    asked: bool,
    reached: u64,
    /// The certificate its page was last refused for, with the address and
    /// host, and the step along a trail that led there if one did: the
    /// person may accept it.
    refused: Option<(String, String, certs::Cert, Option<vergence_web::Step>)>,
    /// The places last listed for its program.
    listed: Option<Listed>,
    /// How many lists it was told.
    lists: u32,
}

/// The places Back or Forward could reach, as told to a program: its number,
/// where the view was, and how each is reached.
struct Listed {
    list: u32,
    back: bool,
    at: (usize, String),
    places: Vec<(String, vergence_web::places::Reach)>,
}

impl Listed {
    /// The list read now is the one told: the view still where it was, and
    /// the same pages reached the same way (their titles may have come since).
    fn holds(&self, at: &(usize, String), now: &[vergence_web::places::Place]) -> bool {
        self.at == *at
            && self.places.len() == now.len()
            && self.places.iter().zip(now).all(|(a, b)| a.0 == b.uri && a.1 == b.reach)
    }
}

/// Protection: the person's settings, its lists' state, and the filters
/// WebKit compiled from them.
struct Guard {
    paths: Option<Paths>,
    settings: Settings,
    state: ProtectionState,
    error: String,
    lists: Vec<ListStatus>,
    /// How many of the person's own filters are in effect.
    mine: u32,
    /// Scriptlets the lists call that are not ours yet, most called first.
    missing: Vec<(String, u32)>,
    store: Option<Store>,
    filters: Vec<Rc<Filter>>,
    /// A fingerprint of the scriptlet groups last handed over (handed again
    /// only when they change).
    scripts_from: u64,
    /// The text of the element hiding for named sites in place (as
    /// vergence_filter::styles::to_text writes it): made again only when it changes.
    styles_from: String,
    /// The generic hiding last given to the scriptlets, as text.
    generic_from: String,
    /// A refresh is running (on its thread, or WebKit compiling).
    busy: bool,
    /// Another was asked for meanwhile (forced, if any asked so).
    again: Option<bool>,
    /// What it blocked, by day and site, for the start page's report; changed
    /// since last written; when it was last written (written at most a
    /// minute apart while pages block, and as the service ends).
    report: Report,
    report_changed: bool,
    report_saved: Instant,
}

/// A download, told to the program whose view it came from.
/// Escape, as the server names keys (Linux's input codes).
const KEY_ESCAPE: u32 = 1;

/// How often at most the downloads' list is told while a download comes.
const LIST_EVERY: Duration = Duration::from_millis(250);

struct Saving {
    number: u32,
    /// The program that hears of it: the one whose view began it, or, that
    /// one gone, another of the same app, or NOBODY.
    program: u64,
    /// Saved where the program said, and in the downloads' list (a page's
    /// source read for an editor is saved and not listed).
    listed: bool,
    download: Download,
    /// Where it came from, and the page that led to it: the file's mark
    /// once it is saved (vergence_types::origin).
    url: String,
    page: String,
    /// In the desktop's list too (Transfers), which can stop it with no
    /// program of ours left; how far it was said to be there, and when.
    told: bool,
    said: (At, Instant),
    /// Where it goes in the end, and whether over a file that was there.
    to: PathBuf,
    replaces: bool,
    /// The drive people pull out that is on, and where the download is kept
    /// on its way there (landing.rs).
    drive: Option<Drive>,
    held: Option<PathBuf>,
}

/// The program of a download whose own is gone, with no other of its app:
/// their numbers begin at 1.
const NOBODY: u64 = 0;

impl Saving {
    /// One that waits to hear where it goes.
    fn new(number: u32, program: u64, download: Download) -> Saving {
        Saving {
            number,
            program,
            listed: false,
            download,
            url: String::new(),
            page: String::new(),
            told: false,
            said: (At::default(), Instant::now()),
            to: PathBuf::new(),
            replaces: false,
            drive: None,
            held: None,
        }
    }
}

/// What a download that failed is fetched again by.
struct Again {
    program: u64,
    url: String,
    page: String,
    to: PathBuf,
}

/// A download that has come, on its way to its drive.
struct Landing {
    number: u32,
    program: u64,
    url: String,
    page: String,
    to: PathBuf,
    replaces: bool,
    held: Option<PathBuf>,
    drive: Drive,
    /// Its turn was asked for by this serial, and has come.
    serial: u32,
    going: bool,
    work: Arc<Work>,
    said: At,
}

/// How a listed download ended.
enum Ending {
    Saved(PathBuf),
    Canceled,
    Failed(String),
    /// Not where it was to go: what happened, and where it is instead.
    Aside {
        notice: String,
        at: Option<PathBuf>,
    },
}

struct Service {
    platform: Platform,
    server: Rc<RefCell<Client>>,
    programs: HashMap<u64, Program>,
    /// The views, by the window number this connection gave their regions.
    views: HashMap<u32, View>,
    /// Joins asked of the server and not yet answered: serial to window.
    joining: HashMap<u32, u32>,
    /// Downloads, by WebKit's id for them.
    downloads: HashMap<usize, Saving>,
    /// Those that have come and are not on their drives yet; they are looked
    /// at a few times a second.
    landings: Vec<Landing>,
    landings_watched: bool,
    /// By their numbers, those that failed and can be asked for again in the
    /// desktop's list.
    offers: HashMap<u32, Again>,
    /// Those asked for again, until the site answers.
    fetches: HashMap<usize, (u32, Fetch, Again)>,
    next_download: u32,
    /// The downloads' list (downloads.rs): one for every program. As last
    /// written, and when it was last told.
    list: vergence_web::downloads::List,
    list_kept: Option<String>,
    list_told: Instant,
    /// Said once: this WebKit lacks the inset patch.
    no_inset_said: bool,
    next_program: u64,
    next_window: u32,
    idle_since: Option<Instant>,
    guard: Guard,
    /// Itself, for what answers later (a refresh's thread, WebKit's store).
    me: Weak<RefCell<Service>>,
    /// The key held in a page, repeated at the session's rate (repeat.rs),
    /// and when it was pressed: the server's time and ours.
    repeat: KeyRepeat,
    pressed_at: (u32, Instant),
    /// Hosts whose pages went away (closed, or moved to another site), and
    /// when: their data is forgotten after FORGET_GRACE if so set.
    leaving: Vec<(String, Instant)>,
    /// Hosts found not answering (waiting.rs): refused by the page
    /// processes until they are tried again.
    silent: vergence_web::waiting::Silent,
    /// When this sitting began (the service's start, seconds since 1970): a
    /// trail not changed since is of an earlier one (trails.rs pick_up).
    sitting: u64,
    /// Hosts being tried now; a look at what pages wait for is set; the
    /// list's next host is due to be tried again at a time set.
    probing: Vec<String>,
    look_due: bool,
    expiry_due: bool,
    /// The trails, changed since last written, and when that was (at most a
    /// minute apart, and as the service ends).
    trails: Trails,
    trails_changed: bool,
    /// When pages closed, the last memory::SETTLE: their processes may
    /// not have ended, their memory still measured.
    closed_at: Vec<std::time::Instant>,
    trails_saved: Instant,
    /// Pages a trail's page asked to open in a new view (a link to a new
    /// tab), and when: the view the program opens for one joins the trail.
    children: Vec<(String, u64, Instant)>,
    /// The bookmarks: written whole at each change (a person's edits come
    /// one at a time, and a bookmark is worth more than a minute's trail).
    bookmarks: Bookmarks,
    /// The certificates the person accepted, kept (certs.rs).
    certificates: Accepteds,
    /// The watched pages, changed since last written, and when that was.
    watches: Watches,
    watches_changed: bool,
    watches_saved: Instant,
    /// Watches being read now, and those waiting their turn.
    checks: Vec<Check>,
    queue: Vec<u64>,
    /// Selections asked for watching: the view's WebKit id, its program and
    /// number, its page and title, when asked.
    selecting: Vec<(usize, u64, u32, String, String, Instant)>,
    /// Pages asked whether they may be unloaded: the view's WebKit id, its
    /// program and number, when asked.
    unloading: Vec<(usize, u64, u32, Instant)>,
}

/// A watched page being read, in a view nobody sees.
struct Check {
    watch: u64,
    web: WebView,
    /// Its content manager (Protection's filters and our watcher in it).
    _manager: Option<Manager>,
    started: Instant,
    /// When it was seen loaded, and when it was asked for its text.
    loaded: Option<Instant>,
    asked: Option<Instant>,
    /// Its last frame, for the watch's picture; whether its part was brought
    /// into view for it; and, once read, where the part is in the view (None:
    /// a whole page), its picture taken at the checks' next turn.
    shown: Rc<RefCell<Shown>>,
    brought: bool,
    read: Option<Option<(f64, f64, f64, f64)>>,
}

/// Watches read at once at most (each a page process).
const CHECKS_AT_ONCE: usize = 2;

unsafe extern "C" {
    fn poll(fds: *mut PollOut, count: std::ffi::c_ulong, timeout_ms: i32) -> i32;
}

#[repr(C)]
struct PollOut {
    fd: i32,
    events: i16,
    revents: i16,
}

/// `bytes` written to a program, waiting up to two seconds in all for room
/// when its socket is full (a program busy a moment); past that, an error and
/// the program goes. Without the wait a burst of events (a list to every
/// program) cut off a program that was only slow, its pages with it.
fn send_waiting(stream: &std::os::unix::net::UnixStream, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let until = Instant::now() + Duration::from_secs(2);
    let mut at = 0;
    while at < bytes.len() {
        match (&*stream).write(&bytes[at..]) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => at += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(e);
                }
                // POLLOUT is 4 on Linux and FreeBSD.
                let mut p = PollOut { fd: stream.as_raw_fd(), events: 4, revents: 0 };
                // SAFETY: one pollfd of ours; the fd is the stream's.
                unsafe { poll(&mut p, 1, left.as_millis().min(2000) as i32) };
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// What one frame may carry of a list event (the rest of MAX_FRAME is room
/// for the frame's own fields).
const LIST_BUDGET: usize = 56 * 1024;

/// An event cut to fit one frame: text from pages (titles, addresses, a
/// dialog's message, a download's name) bounded, and lists filled up to a
/// budget. A frame too large is never sent: a dialog the program never
/// heard of would leave its page waiting forever, a list never shown.
fn fit(e: WebEvent) -> WebEvent {
    use vergence_web::cut;
    match e {
        WebEvent::Title { view, title } => WebEvent::Title { view, title: cut(&title, 1024) },
        WebEvent::Address { view, uri } => WebEvent::Address { view, uri: cut(&uri, 8192) },
        WebEvent::HoveredLink { view, uri } => WebEvent::HoveredLink { view, uri: cut(&uri, 4096) },
        WebEvent::LoadFailed { view, uri, message } => {
            WebEvent::LoadFailed { view, uri: cut(&uri, 8192), message: cut(&message, 1024) }
        }
        WebEvent::Places { view, back, list, places, more } => {
            let places = places.iter().map(|(u, t)| (cut(u, 2048), cut(t, 200))).collect();
            WebEvent::Places { view, back, list, places, more }
        }
        WebEvent::NewViewRequested { view, uri, user, behind } => {
            WebEvent::NewViewRequested { view, uri: cut(&uri, 8192), user, behind }
        }
        WebEvent::ContextMenu { view, x, y, link, image, media, editable, selection, frame, frame_title, selected } => {
            WebEvent::ContextMenu {
                view,
                x,
                y,
                link: cut(&link, 8192),
                image: cut(&image, 8192),
                media: cut(&media, 8192),
                editable,
                selection,
                frame: cut(&frame, 8192),
                frame_title: cut(&frame_title, 300),
                selected: cut(&selected, web::SELECTED_MAX),
            }
        }
        WebEvent::ScriptDialog { view, ask, kind, message, text } => {
            WebEvent::ScriptDialog { view, ask, kind, message: cut(&message, 4000), text: cut(&text, 1000) }
        }
        WebEvent::PermissionRequested { view, ask, kind, origin } => {
            WebEvent::PermissionRequested { view, ask, kind: cut(&kind, 64), origin: cut(&origin, 1024) }
        }
        WebEvent::Download { view, download, uri, name, mark } => {
            WebEvent::Download { view, download, uri: cut(&uri, 8192), name: cut(&name, 255), mark }
        }
        WebEvent::DownloadFailed { view, mark, error } => {
            WebEvent::DownloadFailed { view, mark, error: cut(&error, 1000) }
        }
        WebEvent::SelectList { view, x, y, width, height, mut items } => {
            let mut used = 0;
            let mut keep = 0;
            for i in items.iter_mut() {
                i.label = cut(&i.label, 200);
                used += i.label.len() + 8;
                if used > LIST_BUDGET {
                    break;
                }
                keep += 1;
            }
            items.truncate(keep);
            WebEvent::SelectList { view, x, y, width, height, items }
        }
        WebEvent::Trails { query, trails, closed } => {
            let mut used = 0;
            let mut kept = Vec::new();
            for mut t in trails {
                // The last few pages in the order they were reached, where it was
                // left among them (a card shows five; Resume goes by the trail,
                // not by these); their branch marks with them.
                let last = (t.last as usize).min(t.pages.len().saturating_sub(1));
                let from = t.pages.len().saturating_sub(20).min(last);
                let end = (from + 20).min(t.pages.len());
                t.pages = t
                    .pages
                    .drain(..)
                    .skip(from)
                    .take(end - from)
                    .map(|(u, ti)| (cut(&u, 512), cut(&ti, 200)))
                    .collect();
                t.branched = t.branched.drain(..).skip(from).take(end - from).collect();
                t.last = (last - from) as u32;
                t.name = cut(&t.name, 200);
                used += t.name.len() + t.pages.iter().map(|(u, ti)| u.len() + ti.len() + 8).sum::<usize>() + 40;
                if used > LIST_BUDGET {
                    break;
                }
                kept.push(t);
            }
            WebEvent::Trails { query, trails: kept, closed }
        }
        WebEvent::Watches { watches } => {
            let mut used = 0;
            let mut kept = Vec::new();
            for mut w in watches {
                w.uri = cut(&w.uri, 1024);
                w.title = cut(&w.title, 200);
                w.part = cut(&w.part, 300);
                w.before = cut(&w.before, 800);
                w.after = cut(&w.after, 800);
                w.error = cut(&w.error, 200);
                used +=
                    w.uri.len() + w.title.len() + w.part.len() + w.before.len() + w.after.len() + w.error.len() + 60;
                if used > LIST_BUDGET {
                    break;
                }
                kept.push(w);
            }
            WebEvent::Watches { watches: kept }
        }
        e => e,
    }
}

/// A browser's bookmark export, read for an import: a file (not a device
/// or a pipe that never ends), at most MAX_IMPORT, as text.
fn read_export(path: &str) -> Result<String, String> {
    use vergence_web::bookmarks::MAX_IMPORT;
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > MAX_IMPORT as u64 {
        return Err("the file is too large to be a bookmark export".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_IMPORT as u64).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// How long a page's answer whether it may be let go of is passed on. The
/// program goes on to its next page long before; one busy for a while is let
/// go of when it says so all the same.
const UNLOAD_ANSWER: Duration = Duration::from_secs(60);

/// Seconds since 1970.
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Service {
    fn send(&mut self, program: u64, e: &WebEvent) {
        let Some(p) = self.programs.get(&program) else { return };
        // An event the program's version does not know would end its
        // connection: not sent (Welcome itself goes before a version is set).
        if p.welcomed && p.version < e.since() {
            return;
        }
        let e = fit(e.clone());
        let Ok(bytes) = e.encode() else {
            eprintln!("vergence-web: an event too large to tell was not told");
            return;
        };
        if send_waiting(&p.stream, &bytes).is_err() {
            // Gone or stuck: dropped with its views (on the next read it hangs up).
            let _ = p.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    fn window_of(&self, program: u64, number: u32) -> Option<u32> {
        self.views.iter().find(|(_, v)| v.program == program && v.number == number).map(|(w, _)| *w)
    }

    /// One request from a program. False: it broke the protocol and goes.
    fn request(&mut self, program: u64, r: WebRequest) -> bool {
        let welcomed = self.programs.get(&program).is_some_and(|p| p.welcomed);
        if let WebRequest::Hello { min, max, app_id } = r {
            if welcomed {
                return false;
            }
            return match web::agree(min, max) {
                Some(version) => {
                    if let Some(p) = self.programs.get_mut(&program) {
                        p.welcomed = true;
                        p.version = version;
                        p.app_id = app_id;
                    }
                    self.send(program, &WebEvent::Welcome { version });
                    // Another window of an app, maybe: whether closing one
                    // would end the downloads has changed for the others.
                    if self.list.running() {
                        self.tell_downloads();
                    }
                    true
                }
                None => {
                    self.send(program, &WebEvent::Refused { view: 0, reason: format!("versions {min}-{max}") });
                    false
                }
            };
        }
        if !welcomed {
            return false;
        }
        if let WebRequest::Open { view: number, token, policy } = r {
            if self.window_of(program, number).is_some() {
                self.send(program, &WebEvent::Refused { view: number, reason: "that view is open".into() });
                return true;
            }
            // Its pages' players are this program's (the desktop's Now Playing).
            if let Some(p) = self.programs.get(&program) {
                vergence_web::nowplaying::set_app(&p.app_id);
            }
            self.next_window = self.next_window.wrapping_add(1).max(1);
            let window = self.next_window;
            let manager = if policy.protection { Manager::new().ok() } else { None };
            let shown = Rc::new(RefCell::new(vergence_web::host::Shown::default()));
            let host = ServerHost::new(self.server.clone(), window).with_shown(shown.clone());
            let web = self.platform.web_view(Box::new(host), manager.as_ref());
            web.set_scripts(policy.scripts);
            vergence_web::scriptlets::manage(web.id(), manager.as_ref().map(Manager::raw));
            self.views.insert(
                window,
                View {
                    program,
                    number,
                    web,
                    joined: false,
                    told: Told::default(),
                    mixed: false,
                    menu: None,
                    asks: HashMap::new(),
                    next_ask: 0,
                    manager,
                    filtered: false,
                    blocked: 0,
                    blocked_urls: Vec::new(),
                    collapsed_at_load: false,
                    waits: Default::default(),
                    waiting_told: String::new(),
                    left_out: Vec::new(),
                    blocked_hosts: Vec::new(),
                    media: Default::default(),
                    colored_at_load: false,
                    site_color: true,
                    theme_told: false,
                    restoring: Vec::new(),
                    given_back: false,
                    shown,
                    host: String::new(),
                    trails: policy.trails,
                    trail: None,
                    asked: false,
                    reached: 0,
                    refused: None,
                    listed: None,
                    lists: 0,
                },
            );
            let serial = {
                let mut s = self.server.borrow_mut();
                let serial = s.next_serial();
                let _ = s.send(&ClientMsg::Window(WinRequest::EmbedJoin { serial, window, token }));
                serial
            };
            self.joining.insert(serial, window);
            return true;
        }
        if let WebRequest::SaveDownload { download, path } = r {
            self.save_download(program, download, &path, true);
            return true;
        }
        if let WebRequest::SaveUnlisted { download, path } = r {
            self.save_download(program, download, &path, false);
            return true;
        }
        // The downloads' list is every program's: any of them may stop one
        // that comes, take one out, or say the list was looked at.
        match r {
            WebRequest::DownloadsStatus => {
                if let Some(p) = self.programs.get_mut(&program) {
                    p.lists = true;
                }
                // Those that went on with nobody are its own now.
                let programs = self.downloads.values_mut().map(|s| &mut s.program);
                let programs = programs.chain(self.landings.iter_mut().map(|l| &mut l.program));
                let programs = programs.chain(self.offers.values_mut().map(|a| &mut a.program));
                for p in programs.chain(self.fetches.values_mut().map(|f| &mut f.2.program)) {
                    if *p == NOBODY {
                        *p = program;
                    }
                }
                let e = self.downloads_event(program);
                self.send(program, &e);
                return true;
            }
            WebRequest::CancelDownload { id } => {
                self.cancel_download(id);
                return true;
            }
            WebRequest::RemoveDownload { id } => {
                if self.list.remove(id) {
                    self.downloads_changed();
                }
                return true;
            }
            WebRequest::ClearDownloads => {
                if self.list.clear_since(0) {
                    self.downloads_changed();
                }
                return true;
            }
            WebRequest::DownloadsSeen => {
                if self.list.look() {
                    self.downloads_changed();
                }
                return true;
            }
            _ => {}
        }
        match r {
            WebRequest::ProtectionStatus => {
                let e = self.protection_event();
                self.send(program, &e);
                return true;
            }
            WebRequest::Memory => {
                let e = self.memory_event();
                self.send(program, &e);
                return true;
            }
            WebRequest::SetProtection { on } => {
                if self.guard.settings.on != on {
                    self.guard.settings.on = on;
                    sitedata::set_tracking_prevention(on);
                    self.save_settings();
                    if on {
                        self.start_refresh(false);
                    }
                    self.apply_all();
                }
                self.tell_protection();
                return true;
            }
            WebRequest::AddList { name, address } => {
                let address = address.trim().to_string();
                let own = &mut self.guard.settings.own;
                if protection::address_allowed(&address)
                    && own.len() < protection::MAX_OWN
                    && !own.iter().any(|(_, a)| *a == address)
                {
                    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
                    let name = if name.is_empty() { protection::name_for(&address) } else { name };
                    own.push((name, address));
                    self.save_settings();
                    self.list_changed();
                } else {
                    self.guard.error = if protection::address_allowed(&address) {
                        "That list is already there, or there are too many.".into()
                    } else {
                        "A list's address must start with https://.".into()
                    };
                    self.tell_protection();
                }
                return true;
            }
            WebRequest::RemoveList { address } => {
                let own = &mut self.guard.settings.own;
                if let Some(i) = own.iter().position(|(_, a)| *a == address) {
                    own.remove(i);
                    if let Some(paths) = &self.guard.paths {
                        let id = protection::own_id(&address);
                        let _ = std::fs::remove_file(paths.lists.join(format!("{id}.txt")));
                        let _ = std::fs::remove_file(paths.lists.join(format!("{id}.meta")));
                    }
                    self.save_settings();
                    self.list_changed();
                }
                return true;
            }
            // Every view's pages, dark or light, as the browser says.
            WebRequest::SetPagesDark { dark } => {
                vergence_web::set_pages_dark(dark);
                return true;
            }
            WebRequest::SetExtra { name, on } => {
                if let Some((key, id, ..)) = protection::EXTRAS.iter().find(|e| e.0 == name) {
                    let changed = if on {
                        self.guard.settings.extras.insert(key.to_string())
                    } else {
                        self.guard.settings.extras.remove(*key)
                    };
                    if changed {
                        // Off: its copy goes with it (fetched again if turned on).
                        if !on && let Some(paths) = &self.guard.paths {
                            let _ = std::fs::remove_file(paths.lists.join(format!("{id}.txt")));
                            let _ = std::fs::remove_file(paths.lists.join(format!("{id}.meta")));
                        }
                        self.save_settings();
                        self.list_changed();
                    }
                }
                return true;
            }
            WebRequest::MyFilters => {
                let text = self.guard.paths.as_ref().and_then(|p| std::fs::read_to_string(&p.mine).ok());
                self.send(program, &WebEvent::MyFilters { text: text.unwrap_or_default() });
                return true;
            }
            WebRequest::SetMyFilters { text } => {
                let mut end = text.len().min(vergence_protocol::web::MAX_MY_FILTERS);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if let Some(paths) = &self.guard.paths {
                    if let Some(dir) = paths.mine.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if let Err(e) = protection::write_whole(&paths.mine, &text.as_bytes()[..end]) {
                        eprintln!("vergence-web: Protection: your filters could not be kept: {e}");
                    }
                }
                self.list_changed();
                return true;
            }
            WebRequest::UpdateLists => {
                if self.guard.settings.on {
                    self.start_refresh(true);
                }
                return true;
            }
            WebRequest::SetSiteData { site, keep } => {
                if let Some(site) = protection::site_name(&site) {
                    let sites = &mut self.guard.settings.data_sites;
                    let changed = match keep {
                        Some(k) if sites.len() < protection::MAX_SITE_SETTINGS || sites.contains_key(&site) => {
                            sites.insert(site, k) != Some(k)
                        }
                        Some(_) => false,
                        None => sites.remove(&site).is_some(),
                    };
                    if changed {
                        self.site_data_changed();
                    }
                }
                return true;
            }
            WebRequest::SetDataDefault { keep } => {
                if self.guard.settings.data_default != keep {
                    self.guard.settings.data_default = keep;
                    self.site_data_changed();
                }
                return true;
            }
            WebRequest::ForgetSite { site } => {
                if let Some(site) = protection::site_name(&site) {
                    // Where the person was goes with the site's data.
                    if self.guard.report.forget(&site) {
                        self.guard.report_changed = true;
                        self.save_report(true);
                    }
                    if self.trails.forget_site(&site) {
                        self.trails_changed = true;
                        self.save_trails(true);
                    }
                    self.pages_removed("", &site);
                    if self.certificates.forget_site(&site) {
                        self.save_certificates();
                        self.site_data_changed();
                    }
                    sitedata::fetch(move |records| {
                        let names: Vec<String> = records.iter().map(|r| r.name.clone()).collect();
                        let pick = protection::records_of(&names, &site);
                        sitedata::remove(take(records, &pick));
                    });
                }
                return true;
            }
            WebRequest::ForgetPermission { site, kind } => {
                // The shield names the site it shows; the permission is kept by
                // the page's origin: both taken back.
                let mut keys: Vec<String> = self
                    .views
                    .values()
                    .filter(|v| self.site_for(&v.host) == site)
                    .map(|v| protection::permission_key(&v.web.uri()))
                    .collect();
                keys.push(site);
                let mut changed = false;
                for k in keys {
                    changed |= self.guard.settings.permissions.remove(&(k, kind.clone())).is_some();
                }
                if changed {
                    self.site_data_changed();
                }
                return true;
            }
            WebRequest::SiteDataStatus => {
                let e = self.site_data_event();
                self.send(program, &e);
                return true;
            }
            WebRequest::Bookmarks { from } => {
                let e = self.bookmarks_event(from as usize);
                self.send(program, &e);
                return true;
            }
            WebRequest::AddBookmark { folder, name, uri } => {
                let now = now_secs();
                let done = self.bookmarks.add((folder != 0).then_some(folder), &name, &uri, now).is_some();
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::AddBookmarkAt { folder, index, name, uri } => {
                let done = self.bookmarks.add_at(Some(folder), index as usize, &name, &uri, now_secs()).is_some();
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::EditBookmark { id, name, uri } => {
                let done = self.bookmarks.edit(id, &name, &uri);
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::MoveBookmark { id, folder, index } => {
                let done = self.bookmarks.move_to(id, folder, index as usize);
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::RemoveBookmark { id } => {
                let done = self.bookmarks.remove(id);
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::NewFolder { parent, name } => {
                let done = self.bookmarks.new_folder(parent, &name, now_secs()).is_some();
                self.bookmarks_changed(done);
                return true;
            }
            WebRequest::ImportBookmarks { path } => {
                let e = match read_export(&path) {
                    Ok(html) => {
                        let got = self.bookmarks.import_html(&html, now_secs());
                        self.bookmarks_changed(got.bookmarks + got.folders > 0);
                        WebEvent::Imported {
                            bookmarks: got.bookmarks as u32,
                            folders: got.folders as u32,
                            already: got.already as u32,
                            skipped: got.skipped as u32,
                            error: String::new(),
                        }
                    }
                    Err(error) => WebEvent::Imported { bookmarks: 0, folders: 0, already: 0, skipped: 0, error },
                };
                self.send(program, &e);
                return true;
            }
            WebRequest::ForgetCertificate { host } => {
                if self.certificates.forget(&host) {
                    self.save_certificates();
                    self.site_data_changed();
                }
                return true;
            }
            WebRequest::Visits { query, from } => {
                let e = self.visits_event(query, from as usize);
                self.send(program, &e);
                return true;
            }
            WebRequest::SetHistoryDays { days } => {
                // At most about ten years: a day count past that is all of it.
                let days = if days > 3660 { 0 } else { days };
                if self.guard.settings.history_days != days {
                    self.guard.settings.history_days = days;
                    self.save_settings();
                    if self.forget_old_history() {
                        self.history_cleared(None);
                    }
                }
                return true;
            }
            WebRequest::ClearHistory { since, keep_named } => {
                if self.trails.clear(since, keep_named) {
                    self.trails_changed = true;
                    self.save_trails(true);
                }
                // Told whether or not there was any: the program shows it gone.
                self.history_cleared(Some(since));
                return true;
            }
            WebRequest::RemovePage { uri } => {
                if self.trails.remove_page(&uri) {
                    self.trails_changed = true;
                    self.save_trails(true);
                }
                // Told whether or not there was one: the program shows it gone.
                self.pages_removed(&uri, "");
                return true;
            }
            WebRequest::Trails { query } => {
                let found = self.trails.find(&query, web::MAX_TRAILS);
                let trails = found
                    .into_iter()
                    .map(|t| web::TrailInfo {
                        id: t.id,
                        name: t.name(),
                        pages: t
                            .pages
                            .iter()
                            .take(web::MAX_TRAIL_PAGES)
                            .map(|p| (p.uri.clone(), p.title.clone()))
                            .collect(),
                        last: t.last as u32,
                        branched: t.branched().into_iter().take(web::MAX_TRAIL_PAGES).collect(),
                        updated: t.updated,
                        closed: t.closed,
                    })
                    .collect();
                let closed = self.trails.closed() as u32;
                self.send(program, &WebEvent::Trails { query, trails, closed });
                return true;
            }
            WebRequest::RenameTrail { trail, name } => {
                self.trails_changed |= self.trails.rename(trail, &name);
                return true;
            }
            WebRequest::RemoveBranch { trail, uri } => {
                self.trails_changed |= self.trails.remove_branch(trail, &uri);
                return true;
            }
            WebRequest::CloseTrail { trail } => {
                self.trails_changed |= self.trails.set_closed(trail, true, now_secs());
                // Its tabs' next pages start trails of their own.
                for v in self.views.values_mut().filter(|v| v.trail == Some(trail)) {
                    v.trail = None;
                }
                return true;
            }
            // Where it was left, or at the page asked for (one of its own):
            // the pages that led there are behind it for Back (WebView::resume).
            WebRequest::ResumeTrail { view, trail } | WebRequest::ResumeTrailAt { view, trail, .. } => {
                let now = now_secs();
                let asked = match &r {
                    WebRequest::ResumeTrailAt { uri, .. } => Some(uri.as_str()),
                    _ => None,
                };
                let at = self.trails.get(trail).and_then(|t| match asked {
                    Some(uri) => t.pages.iter().find(|p| p.uri == uri),
                    None => t.pages.get(t.last),
                });
                let at = at.map(|p| p.uri.clone());
                let window = self.window_of(program, view);
                if let (Some(uri), Some(w)) = (at, window) {
                    self.trails_changed |= self.trails.set_closed(trail, false, now);
                    if let Some(v) = self.views.get_mut(&w) {
                        if v.trails {
                            v.trail = Some(trail);
                            v.reached = now;
                        }
                        v.asked = false;
                        v.web.resume(&uri);
                    }
                }
                return true;
            }
            WebRequest::Places { view, back } => {
                let window = self.window_of(program, view);
                let Some(v) = window.and_then(|w| self.views.get_mut(&w)) else { return true };
                let trail = v.trail.and_then(|t| self.trails.get(t));
                let found = v.web.places(back, trail, web::MAX_PLACES);
                v.lists = v.lists.wrapping_add(1);
                let list = v.lists;
                let more = found.len() > web::MAX_PLACES;
                let places =
                    found.iter().take(web::MAX_PLACES).map(|p| (p.uri.clone(), p.title.clone())).collect::<Vec<_>>();
                v.listed = Some(Listed {
                    list,
                    back,
                    at: v.web.at(),
                    places: found.into_iter().map(|p| (p.uri, p.reach)).collect(),
                });
                self.send(program, &WebEvent::Places { view, back, list, places, more });
                return true;
            }
            WebRequest::GoTo { view, list, index } => {
                let window = self.window_of(program, view);
                let Some(v) = window.and_then(|w| self.views.get_mut(&w)) else { return true };
                let trail = v.trail.and_then(|t| self.trails.get(t));
                // One list, one choice; and only while it still says how
                // things are (a page may have gone elsewhere by itself).
                if let Some(l) = v.listed.take_if(|l| l.list == list) {
                    let now = v.web.places(l.back, trail, web::MAX_PLACES);
                    if l.holds(&v.web.at(), &now)
                        && let Some(p) = now.get(index as usize).filter(|_| (index as usize) < web::MAX_PLACES)
                    {
                        v.web.go_to(&p.reach);
                    }
                }
                return true;
            }
            WebRequest::Watch { view, part } => {
                let Some(v) = self.window_of(program, view).and_then(|w| self.views.get(&w)) else { return true };
                let (uri, title) = (v.web.uri(), v.web.title().unwrap_or_default());
                let refuse = |why: &str| WebEvent::Watching { view, watch: 0, part: String::new(), error: why.into() };
                if !trails::kept(&uri) {
                    self.send(program, &refuse("this page cannot be watched"));
                } else if part && v.manager.is_none() {
                    self.send(program, &refuse("a part of this page cannot be watched"));
                } else if part {
                    let id = v.web.id();
                    v.web.run_isolated(&watches::selection_script(vergence_web::scriptlets::WATCH_HANDLER));
                    self.selecting.retain(|s| s.5.elapsed() < Duration::from_secs(10));
                    self.selecting.push((id, program, view, uri, title, Instant::now()));
                } else {
                    match self.watches.add(&uri, &title, "", "", "", now_secs()) {
                        Some(watch) => {
                            self.watches_changed = true;
                            self.send(
                                program,
                                &WebEvent::Watching { view, watch, part: String::new(), error: String::new() },
                            );
                            self.tell_watches();
                        }
                        None => self.send(program, &refuse("too many pages are watched")),
                    }
                }
                return true;
            }
            WebRequest::WatchArea { view, x, y, width, height, confirm } => {
                let Some(v) = self.window_of(program, view).and_then(|w| self.views.get(&w)) else { return true };
                let (uri, title) = (v.web.uri(), v.web.title().unwrap_or_default());
                let refuse = |why: &str| {
                    if confirm {
                        WebEvent::Watching { view, watch: 0, part: String::new(), error: why.into() }
                    } else {
                        WebEvent::AreaFound { view, x, y, width, height, part: String::new(), error: why.into() }
                    }
                };
                if !trails::kept(&uri) {
                    self.send(program, &refuse("this page cannot be watched"));
                } else if v.manager.is_none() {
                    self.send(program, &refuse("a part of this page cannot be watched"));
                } else {
                    let id = v.web.id();
                    let handler = vergence_web::scriptlets::WATCH_HANDLER;
                    v.web.run_isolated(&watches::area_script(handler, x, y, width, height, confirm));
                    self.selecting.retain(|s| s.5.elapsed() < Duration::from_secs(10));
                    self.selecting.push((id, program, view, uri, title, Instant::now()));
                }
                return true;
            }
            WebRequest::Watches => {
                let e = self.watches_event();
                self.send(program, &e);
                return true;
            }
            WebRequest::SetWatch { watch, every, notify } => {
                if self.watches.set(watch, every, notify) {
                    self.watches_changed = true;
                    self.tell_watches();
                }
                return true;
            }
            WebRequest::Unwatch { watch } => {
                if self.watches.remove(watch) {
                    self.watches_changed = true;
                    self.queue.retain(|w| *w != watch);
                    if let Some(paths) = self.guard.paths.as_ref() {
                        let _ = std::fs::remove_file(watches::picture_path(&paths.watches, watch));
                    }
                    // Ended as every check is (its manager out of the scriptlets' table).
                    self.end_check(watch);
                    self.tell_watches();
                }
                return true;
            }
            WebRequest::CheckWatches => {
                for w in self.watches.due(now_secs(), true) {
                    if !self.queue.contains(&w) && !self.checks.iter().any(|c| c.watch == w) {
                        self.queue.push(w);
                    }
                }
                return true;
            }
            WebRequest::SeenWatches => {
                if self.watches.seen_all() {
                    self.watches_changed = true;
                    self.tell_watches();
                }
                return true;
            }
            WebRequest::BlockedReport => {
                let today = report::today();
                self.guard.report_changed |= self.guard.report.prune(today);
                let (total, mut sites) = self.guard.report.summary(today);
                sites.truncate(vergence_protocol::web::MAX_REPORT_SITES);
                self.send(program, &WebEvent::BlockedReport { days: report::DAYS, total, sites });
                return true;
            }
            WebRequest::SetSiteAutoplay { site, allow } => {
                if let Some(site) = protection::site_name(&site) {
                    let set = &mut self.guard.settings.autoplay;
                    let changed = if allow {
                        set.len() < protection::MAX_SITE_SETTINGS && set.insert(site)
                    } else {
                        set.remove(&site)
                    };
                    if changed {
                        self.site_data_changed();
                    }
                }
                return true;
            }
            WebRequest::SetSiteProtection { site, on } => {
                if let Some(site) = protection::site_name(&site) {
                    let changed = if on {
                        self.guard.settings.sites_off.remove(&site)
                    } else {
                        self.guard.settings.sites_off.insert(site)
                    };
                    if changed {
                        self.save_settings();
                        self.apply_all();
                        // The sites it is off for are part of its state (a settings window lists them).
                        self.tell_protection();
                    }
                }
                return true;
            }
            _ => {}
        }
        let number = match &r {
            WebRequest::TopInset { view, .. }
            | WebRequest::Edit { view, .. }
            | WebRequest::Find { view, .. }
            | WebRequest::Choose { view, .. }
            | WebRequest::Answer { view, .. }
            | WebRequest::Mute { view, .. }
            | WebRequest::Shown { view, .. }
            | WebRequest::MayUnload { view }
            | WebRequest::LeaveFullscreen { view } => *view,
            WebRequest::Load { view, .. }
            | WebRequest::LoadHtml { view, .. }
            | WebRequest::Back { view }
            | WebRequest::Forward { view }
            | WebRequest::Reload { view }
            | WebRequest::Stop { view }
            | WebRequest::Zoom { view, .. }
            | WebRequest::AcceptCertificate { view }
            | WebRequest::Download { view, .. }
            | WebRequest::ReloadFrame { view, .. }
            | WebRequest::SiteColor { view, .. }
            | WebRequest::RestoreState { view, .. }
            | WebRequest::Close { view } => *view,
            WebRequest::Hello { .. }
            | WebRequest::Open { .. }
            | WebRequest::SaveDownload { .. }
            | WebRequest::SaveUnlisted { .. }
            | WebRequest::DownloadsStatus
            | WebRequest::CancelDownload { .. }
            | WebRequest::RemoveDownload { .. }
            | WebRequest::ClearDownloads
            | WebRequest::DownloadsSeen
            | WebRequest::SetPagesDark { .. }
            | WebRequest::ProtectionStatus
            | WebRequest::Memory
            | WebRequest::SetProtection { .. }
            | WebRequest::UpdateLists
            | WebRequest::SetSiteProtection { .. }
            | WebRequest::AddList { .. }
            | WebRequest::RemoveList { .. }
            | WebRequest::MyFilters
            | WebRequest::SetMyFilters { .. }
            | WebRequest::SetExtra { .. }
            | WebRequest::SetSiteData { .. }
            | WebRequest::SetDataDefault { .. }
            | WebRequest::ForgetSite { .. }
            | WebRequest::ForgetPermission { .. }
            | WebRequest::SiteDataStatus
            | WebRequest::BlockedReport
            | WebRequest::Trails { .. }
            | WebRequest::Bookmarks { .. }
            | WebRequest::AddBookmark { .. }
            | WebRequest::AddBookmarkAt { .. }
            | WebRequest::EditBookmark { .. }
            | WebRequest::MoveBookmark { .. }
            | WebRequest::RemoveBookmark { .. }
            | WebRequest::NewFolder { .. }
            | WebRequest::ImportBookmarks { .. }
            | WebRequest::ForgetCertificate { .. }
            | WebRequest::Visits { .. }
            | WebRequest::SetHistoryDays { .. }
            | WebRequest::ClearHistory { .. }
            | WebRequest::RemovePage { .. }
            | WebRequest::ResumeTrail { .. }
            | WebRequest::Places { .. }
            | WebRequest::GoTo { .. }
            | WebRequest::ResumeTrailAt { .. }
            | WebRequest::RenameTrail { .. }
            | WebRequest::RemoveBranch { .. }
            | WebRequest::CloseTrail { .. }
            | WebRequest::Watch { .. }
            | WebRequest::WatchArea { .. }
            | WebRequest::Watches
            | WebRequest::SetWatch { .. }
            | WebRequest::Unwatch { .. }
            | WebRequest::CheckWatches
            | WebRequest::SeenWatches
            | WebRequest::SetSiteAutoplay { .. } => unreachable!("handled above"),
        };
        let Some(window) = self.window_of(program, number) else {
            self.send(program, &WebEvent::Refused { view: number, reason: "no such view".into() });
            return true;
        };
        if let WebRequest::Close { .. } = r {
            self.close(window, true);
            return true;
        }
        // The certificate the page was refused for, accepted for its host
        // (that one only: another on the same host is refused again), kept,
        // and the page loaded again.
        if let WebRequest::AcceptCertificate { .. } = r {
            let refused = self.views.get_mut(&window).and_then(|v| v.refused.take());
            if let Some((uri, host, cert, step)) = refused {
                cert.allow(&host);
                if let Some(v) = self.views.get_mut(&window) {
                    // Come to along a trail: the page takes its place there,
                    // however long the warning was read.
                    if step.is_some_and(|s| v.web.again(s)) {
                        v.asked = false;
                        v.reached = now_secs();
                    } else {
                        v.web.load(&uri);
                    }
                }
                if self.certificates.accept(&host, &cert) {
                    self.save_certificates();
                    self.site_data_changed();
                }
            }
            return true;
        }
        let Some(v) = self.views.get_mut(&window) else { return true };
        match r {
            WebRequest::Load { uri, .. } => {
                // A page a trail's page opened in a new view: the trail goes
                // on there. Anything else the program asks for is the
                // person's own address or search: a new trail.
                self.children.retain(|(_, _, at)| at.elapsed() < Duration::from_secs(30));
                match self.children.iter().position(|(u, _, _)| *u == uri) {
                    Some(i) if v.trail.is_none() => {
                        v.trail = Some(self.children.remove(i).1);
                        v.reached = now_secs();
                        v.asked = false;
                    }
                    _ => v.asked = true,
                }
                v.web.load(&uri)
            }
            WebRequest::LoadHtml { html, base, .. } => {
                v.asked = true;
                v.web.load_html(&html, &base)
            }
            WebRequest::RestoreState { part, more, fallback, .. } => {
                if v.restoring.len() + part.len() <= web::MAX_STATE {
                    v.restoring.extend_from_slice(&part);
                } else {
                    v.restoring.clear();
                }
                if !more {
                    let state = std::mem::take(&mut v.restoring);
                    v.given_back = true;
                    if !v.web.restore(&state) && !fallback.is_empty() {
                        v.web.load(&fallback);
                    }
                }
            }
            WebRequest::SiteColor { on, .. } => {
                // Changed on a page already looked at: looked at again, the
                // new way (not yet loaded, its load's look takes it).
                if v.site_color != on {
                    v.site_color = on;
                    if v.colored_at_load {
                        v.theme_told = false;
                        v.web.run_isolated(&vergence_web::color::script(on));
                    }
                }
            }
            WebRequest::Back { .. } => v.web.back(),
            WebRequest::Forward { .. } => v.web.forward(),
            WebRequest::Reload { .. } => v.web.reload(),
            WebRequest::AcceptCertificate { .. } => {}
            // Only a page on the web or a file: never a program's own page
            // (about:, data:) or a scheme WebKit would hand elsewhere.
            WebRequest::Download { uri, mark, .. } if vergence_web::trails::kept(&uri) => v.web.download(&uri, mark),
            WebRequest::Download { .. } => {}
            WebRequest::ReloadFrame { uri, .. } => v.web.reload_frame(&uri),
            WebRequest::Stop { .. } => v.web.stop(),
            WebRequest::Zoom { level, text_only, .. } => v.web.set_zoom(level, text_only),
            WebRequest::Mute { muted, .. } => v.web.set_muted(muted),
            WebRequest::Shown { shown, .. } => v.web.set_shown(shown),
            // Not while it plays sound; else the page is asked (in our own
            // world) whether it holds text typed and not sent, the answer told
            // when it comes (a page that never answers is never unloaded).
            WebRequest::MayUnload { .. } => {
                let (program, view) = (v.program, v.number);
                if v.web.playing().0 {
                    self.send(program, &WebEvent::MayUnload { view, ok: false });
                } else {
                    let id = v.web.id();
                    v.web.run_isolated(&vergence_web::watches::typed_script(vergence_web::scriptlets::WATCH_HANDLER));
                    self.unloading.retain(|u| u.3.elapsed() < UNLOAD_ANSWER && u.0 != id);
                    self.unloading.push((id, program, view, Instant::now()));
                }
            }
            WebRequest::LeaveFullscreen { .. } => v.web.leave_fullscreen(),
            WebRequest::TopInset { points, .. } => {
                if !v.web.set_top_inset(points) && !self.no_inset_said {
                    eprintln!(
                        "vergence-web: this WebKit lacks the inset patch: pages are not laid out below the glass"
                    );
                    self.no_inset_said = true;
                }
            }
            WebRequest::Edit { command, .. } => v.web.edit(command),
            WebRequest::Find { text, case_sensitive, backwards, .. } => v.web.find(&text, case_sensitive, backwards),
            WebRequest::Choose { index, .. } => {
                if let Some(m) = v.menu.take() {
                    m.choose(index);
                }
            }
            WebRequest::Answer { ask, yes, text, remember, .. } => match v.asks.remove(&ask) {
                Some(Ask::Permission(p, kind, site)) => {
                    p.answer(yes);
                    // Kept until taken back in the shield's panel or the settings.
                    if remember
                        && !site.is_empty()
                        && protection::PERMISSION_KINDS.contains(&kind.as_str())
                        && self.guard.settings.permissions.len() < protection::MAX_SITE_SETTINGS
                    {
                        self.guard.settings.permissions.insert((site, kind), yes);
                        self.site_data_changed();
                    }
                }
                Some(Ask::Dialog(d)) => {
                    let stays = d.kind == web::DialogKind::BeforeUnload && !yes;
                    d.answer(yes, &text);
                    if stays {
                        v.web.stays();
                    }
                }
                None => {}
            },
            WebRequest::Close { .. }
            | WebRequest::Hello { .. }
            | WebRequest::Open { .. }
            | WebRequest::SaveDownload { .. }
            | WebRequest::SaveUnlisted { .. }
            | WebRequest::DownloadsStatus
            | WebRequest::CancelDownload { .. }
            | WebRequest::RemoveDownload { .. }
            | WebRequest::ClearDownloads
            | WebRequest::DownloadsSeen
            | WebRequest::SetPagesDark { .. }
            | WebRequest::ProtectionStatus
            | WebRequest::Memory
            | WebRequest::SetProtection { .. }
            | WebRequest::UpdateLists
            | WebRequest::SetSiteProtection { .. }
            | WebRequest::AddList { .. }
            | WebRequest::RemoveList { .. }
            | WebRequest::MyFilters
            | WebRequest::SetMyFilters { .. }
            | WebRequest::SetExtra { .. }
            | WebRequest::SetSiteData { .. }
            | WebRequest::SetDataDefault { .. }
            | WebRequest::ForgetSite { .. }
            | WebRequest::ForgetPermission { .. }
            | WebRequest::SiteDataStatus
            | WebRequest::BlockedReport
            | WebRequest::Trails { .. }
            | WebRequest::Bookmarks { .. }
            | WebRequest::AddBookmark { .. }
            | WebRequest::AddBookmarkAt { .. }
            | WebRequest::EditBookmark { .. }
            | WebRequest::MoveBookmark { .. }
            | WebRequest::RemoveBookmark { .. }
            | WebRequest::NewFolder { .. }
            | WebRequest::ImportBookmarks { .. }
            | WebRequest::ForgetCertificate { .. }
            | WebRequest::Visits { .. }
            | WebRequest::SetHistoryDays { .. }
            | WebRequest::ClearHistory { .. }
            | WebRequest::RemovePage { .. }
            | WebRequest::ResumeTrail { .. }
            | WebRequest::Places { .. }
            | WebRequest::GoTo { .. }
            | WebRequest::ResumeTrailAt { .. }
            | WebRequest::RenameTrail { .. }
            | WebRequest::RemoveBranch { .. }
            | WebRequest::CloseTrail { .. }
            | WebRequest::Watch { .. }
            | WebRequest::WatchArea { .. }
            | WebRequest::Watches
            | WebRequest::SetWatch { .. }
            | WebRequest::Unwatch { .. }
            | WebRequest::CheckWatches
            | WebRequest::SeenWatches
            | WebRequest::SetSiteAutoplay { .. } => {}
        }
        true
    }

    fn site_data_event(&self) -> WebEvent {
        let s = &self.guard.settings;
        WebEvent::SiteData {
            default: s.data_default,
            sites: s.data_sites.iter().map(|(site, k)| (site.clone(), *k)).collect(),
            permissions: s
                .permissions
                .iter()
                .map(|((site, kind), allow)| Remembered { site: site.clone(), kind: kind.clone(), allow: *allow })
                .collect(),
            autoplay: s.autoplay.iter().cloned().collect(),
            certificates: self
                .certificates
                .list
                .iter()
                .map(|a| web::AcceptedCert {
                    host: a.host.clone(),
                    fingerprint: a.fingerprint.clone(),
                    not_after: a.not_after,
                })
                .collect(),
        }
    }

    /// Site data's settings or a remembered permission changed: kept, told
    /// to every program, and each view's site told again.
    fn site_data_changed(&mut self) {
        self.save_settings();
        vergence_web::page::set_autoplay_sites(self.guard.settings.autoplay.iter().cloned().collect());
        let e = self.site_data_event();
        let programs: Vec<u64> = self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, _)| *id).collect();
        for p in programs {
            self.send(p, &e);
        }
        let windows: Vec<u32> = self.views.keys().copied().collect();
        for w in windows {
            self.apply(w);
        }
    }

    /// The site a page on `host` is shown as: the site Protection is turned
    /// off for that it is under, else its own name.
    fn site_for(&self, host: &str) -> String {
        if host.is_empty() {
            return String::new();
        }
        self.guard
            .settings
            .site_of(host)
            .map(String::from)
            .unwrap_or_else(|| protection::site_name(host).unwrap_or_else(|| host.to_string()))
    }

    /// A view's page is on another host now (or gone: empty): the host it
    /// left may have its data forgotten.
    fn moved_host(&mut self, window: u32, host: String) {
        let Some(v) = self.views.get_mut(&window) else { return };
        let old = std::mem::replace(&mut v.host, host);
        if !old.is_empty() && old != v.host {
            self.leaving.push((old, Instant::now()));
        }
    }

    /// Hosts left longer ago than the grace: the data of those set to be
    /// forgotten on close, unless a page on the same site is open again.
    fn forget_left(&mut self) {
        if !self.leaving.iter().any(|(_, at)| at.elapsed() >= FORGET_GRACE) {
            return;
        }
        let (due, wait): (Vec<_>, Vec<_>) = self.leaving.drain(..).partition(|(_, at)| at.elapsed() >= FORGET_GRACE);
        self.leaving = wait;
        let leaving: Vec<String> = due.into_iter().map(|(h, _)| h).collect();
        // None of them forgotten on close: nothing to read.
        if !leaving.iter().any(|h| self.guard.settings.keep_for(h) == Keep::Forget) {
            return;
        }
        // Forgotten on close and no page of the site open: its place in the
        // report goes too.
        let open: Vec<String> = self.views.values().map(|v| self.site_for(&v.host)).collect();
        for h in &leaving {
            let site = self.site_for(h);
            if self.guard.settings.keep_for(h) == Keep::Forget && !open.contains(&site) {
                self.guard.report_changed |= self.guard.report.forget(&site);
                self.trails_changed |= self.trails.forget_site(&site);
            }
        }
        self.save_report(true);
        self.save_trails(true);
        let me = self.me.clone();
        sitedata::fetch(move |records| {
            let Some(s) = me.upgrade() else { return };
            let s = s.borrow();
            let open: Vec<String> = s.views.values().map(|v| v.host.clone()).filter(|h| !h.is_empty()).collect();
            let names: Vec<String> = records.iter().map(|r| r.name.clone()).collect();
            let pick = s.guard.settings.forget_on_leave(&names, &leaving, &open);
            sitedata::remove(take(records, &pick));
        });
    }

    fn protection_event(&self) -> WebEvent {
        let g = &self.guard;
        WebEvent::Protection {
            on: g.settings.on,
            state: g.state,
            error: g.error.clone(),
            lists: g.lists.clone(),
            sites_off: g.settings.sites_off.iter().take(vergence_protocol::web::MAX_SITES).cloned().collect(),
            own: g.settings.own.iter().map(|(_, a)| a.clone()).collect(),
            mine: g.mine,
            extras: g.settings.extras.iter().cloned().collect(),
            missing: g.missing.clone(),
        }
    }

    /// Protection's state to every program that said hello.
    fn tell_protection(&mut self) {
        let e = self.protection_event();
        let programs: Vec<u64> = self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, _)| *id).collect();
        for p in programs {
            self.send(p, &e);
        }
    }

    /// The lists or the person's own filters changed: made into filters again
    /// (a new list fetched) if Protection is on; told either way.
    fn list_changed(&mut self) {
        self.guard.error.clear();
        if self.guard.settings.on {
            self.start_refresh(false);
        }
        self.tell_protection();
    }

    /// The report written if it changed: now if `now`, else when a minute
    /// has passed since it was last.
    fn save_report(&mut self, now: bool) {
        let g = &mut self.guard;
        if !g.report_changed || !now && g.report_saved.elapsed() < Duration::from_secs(60) {
            return;
        }
        g.report_changed = false;
        g.report_saved = Instant::now();
        if let Some(paths) = &g.paths
            && let Err(e) = g.report.save(&paths.report)
        {
            eprintln!("vergence-web: what Protection blocked could not be kept: {e}");
        }
    }

    fn watches_event(&self) -> WebEvent {
        let watches = self
            .watches
            .all()
            .into_iter()
            .take(web::MAX_WATCHES)
            .map(|w| web::WatchInfo {
                id: w.id,
                uri: w.uri.clone(),
                title: w.title.clone(),
                part: w.part.clone(),
                every: w.every,
                notify: w.notify,
                checked: w.checked,
                changed: w.changed,
                before: w.before.clone(),
                after: w.after.clone(),
                seen: w.seen,
                error: w.error.clone(),
            })
            .collect();
        WebEvent::Watches { watches }
    }

    /// The watches to every program that said hello (one changed).
    fn tell_watches(&mut self) {
        let e = self.watches_event();
        let programs: Vec<u64> = self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, _)| *id).collect();
        for p in programs {
            self.send(p, &e);
        }
    }

    /// The bookmarks from the `from`th on, as many as fit one frame.
    fn bookmarks_event(&self, from: usize) -> WebEvent {
        let all = self.bookmarks.in_order();
        let mut used = 0;
        let items = all
            .iter()
            .skip(from)
            .take(web::MAX_BOOKMARKS)
            .take_while(|b| {
                used += b.name.len() + b.uri.len() + 48;
                used <= LIST_BUDGET
            })
            .map(|b| web::BookmarkInfo {
                id: b.id,
                parent: b.parent,
                folder: b.folder,
                name: b.name.clone(),
                uri: b.uri.clone(),
                added: b.added,
            })
            .collect();
        WebEvent::Bookmarks {
            revision: self.bookmarks.revision(),
            total: all.len() as u32,
            from: from.min(all.len()) as u32,
            last_folder: self.bookmarks.last_folder(),
            items,
        }
    }

    fn save_certificates(&self) {
        if let Some(paths) = &self.guard.paths
            && let Err(e) = self.certificates.save(&paths.certificates)
        {
            eprintln!("vergence-web: the accepted certificates could not be kept: {e}");
        }
    }

    /// History from the `from`th visit on, as many as fit one frame.
    fn visits_event(&self, query: String, from: usize) -> WebEvent {
        let (all, mut more) = self.trails.history(&query, from, web::MAX_VISITS);
        let mut used = 0;
        let n = all.len();
        let visits: Vec<web::VisitInfo> = all
            .into_iter()
            .map(|v| web::VisitInfo { uri: v.uri, title: vergence_web::cut(&v.title, 300), at: v.at, trail: v.trail })
            .take_while(|v| {
                used += v.uri.len() + v.title.len() + 32;
                used <= LIST_BUDGET
            })
            .collect();
        more |= visits.len() < n;
        WebEvent::Visits { query, from: from as u32, visits, more, days: self.guard.settings.history_days }
    }

    /// Pages older than history is kept for gone from the trails; true if any.
    fn forget_old_history(&mut self) -> bool {
        let days = self.guard.settings.history_days;
        if days == 0 || !self.trails.forget_before(now_secs().saturating_sub(days as u64 * 86_400)) {
            return false;
        }
        self.trails_changed = true;
        self.save_trails(true);
        true
    }

    /// Every program told history went (its lists of history and trails
    /// are asked for again).
    /// `since`: cleared by the person from then on (0: all of it), so what
    /// a program keeps of its own of those pages goes too; None: pages gone
    /// by their age alone.
    fn history_cleared(&mut self, since: Option<u64>) {
        if since.is_some()
            && let Some(p) = &self.guard.paths
        {
            p.remove_unfinished();
        }
        // The downloads' list is history too: what began in the time cleared
        // goes with it (never the files; one still coming stays).
        if let Some(since) = since
            && self.list.clear_since(since)
        {
            self.downloads_changed();
        }
        let programs: Vec<u64> = self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, _)| *id).collect();
        for p in programs {
            self.send(p, &WebEvent::HistoryCleared);
            if let Some(since) = since {
                self.send(p, &WebEvent::ClearedSince { since });
            }
        }
    }

    /// Every program told the page at `uri`, or `site`'s pages, left history.
    fn pages_removed(&mut self, uri: &str, site: &str) {
        if let Some(p) = &self.guard.paths {
            p.remove_unfinished();
        }
        let e = WebEvent::PagesRemoved { uri: uri.into(), site: site.into() };
        let programs: Vec<(u64, u32)> =
            self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, p)| (*id, p.version)).collect();
        for (p, version) in programs {
            self.send(p, if version < e.since() { &WebEvent::HistoryCleared } else { &e });
        }
    }

    /// After a bookmark request: if it changed anything, written and told
    /// to every program (a request that changed nothing tells nothing).
    fn bookmarks_changed(&mut self, done: bool) {
        if !done {
            return;
        }
        if let Some(paths) = &self.guard.paths
            && let Err(e) = self.bookmarks.save(&paths.bookmarks)
        {
            eprintln!("vergence-web: the bookmarks could not be kept: {e}");
        }
        let e = WebEvent::BookmarksChanged { revision: self.bookmarks.revision() };
        let programs: Vec<u64> = self.programs.iter().filter(|(_, p)| p.welcomed).map(|(id, _)| *id).collect();
        for p in programs {
            self.send(p, &e);
        }
    }

    fn save_watches(&mut self, now: bool) {
        if !self.watches_changed || !now && self.watches_saved.elapsed() < Duration::from_secs(60) {
            return;
        }
        self.watches_changed = false;
        self.watches_saved = Instant::now();
        if let Some(paths) = &self.guard.paths
            && let Err(e) = self.watches.save(&paths.watches)
        {
            eprintln!("vergence-web: the watched pages could not be kept: {e}");
        }
    }

    /// The watches' turn (every second): those due waiting, a few read at
    /// once while a program is about (the service is not kept for them);
    /// each read once its page has loaded and its scripts had a moment, or
    /// given up on.
    fn run_checks(&mut self) {
        if !self.programs.is_empty() {
            for w in self.watches.due(now_secs(), false) {
                if !self.queue.contains(&w) && !self.checks.iter().any(|c| c.watch == w) {
                    self.queue.push(w);
                }
            }
        }
        while self.checks.len() < CHECKS_AT_ONCE && !self.queue.is_empty() {
            let id = self.queue.remove(0);
            let Some(uri) = self.watches.get(id).map(|w| w.uri.clone()) else { continue };
            let manager = Manager::new().ok();
            // Its frames kept (not shown): the watch's picture is made of the last.
            let shown: Rc<RefCell<Shown>> = Rc::default();
            let mut web = self.platform.web_view(Box::new(KeepHost::new(shown.clone())), manager.as_ref());
            web.set_scripts(true);
            vergence_web::scriptlets::manage(web.id(), manager.as_ref().map(Manager::raw));
            // Protection on for it, whether or not it is for the person's own
            // browsing: a watch only reads.
            if let Some(m) = &manager {
                for f in &self.guard.filters {
                    m.add(f);
                }
            }
            web.configure(1280.0, 900.0, 1.0);
            web.load(&uri);
            self.checks.push(Check {
                watch: id,
                web,
                _manager: manager,
                started: Instant::now(),
                loaded: None,
                asked: None,
                shown,
                brought: false,
                read: None,
            });
        }
        let now = now_secs();
        // Those read at the last turn: their pictures taken, and done with.
        let read: Vec<u64> = self.checks.iter().filter(|c| c.read.is_some()).map(|c| c.watch).collect();
        for watch in read {
            self.keep_picture(watch);
            self.end_check(watch);
            self.tell_watches();
        }
        let mut failed = Vec::new();
        for c in &mut self.checks {
            // Nobody shows its frames: each is done with at once, so the
            // page can draw its next (one a turn is plenty for a picture).
            c.web.frame_done();
            let (fraction, loading) = c.web.progress();
            if c.loaded.is_none() && !loading && fraction > 0.0 && c.started.elapsed() > Duration::from_secs(1) {
                c.loaded = Some(Instant::now());
            }
            // The part watched into view a turn before the page is read, so
            // the frame its picture is made of shows it.
            if let Some(at) = c.loaded
                && !c.brought
                && at.elapsed() >= Duration::from_secs(2)
            {
                c.brought = true;
                let path = self.watches.get(c.watch).map(|w| w.path.clone()).unwrap_or_default();
                let script = watches::show_script(&path);
                if !script.is_empty() {
                    c.web.run_isolated(&script);
                }
            }
            if let Some(at) = c.loaded
                && c.asked.is_none()
                && at.elapsed() >= Duration::from_secs(3)
            {
                let path = self.watches.get(c.watch).map(|w| w.path.clone()).unwrap_or_default();
                c.web.run_isolated(&watches::read_script(vergence_web::scriptlets::WATCH_HANDLER, &path));
                c.asked = Some(Instant::now());
            }
            if c.read.is_some() {
                continue;
            }
            if c.asked.is_some_and(|at| at.elapsed() > Duration::from_secs(15)) {
                failed.push((c.watch, "the page could not be read"));
            } else if c.started.elapsed() > Duration::from_secs(60) {
                failed.push((c.watch, "the page did not load in a minute"));
            }
        }
        for (watch, why) in failed {
            self.end_check(watch);
            self.watches.failed(watch, now, why);
            self.watches_changed = true;
            self.tell_watches();
        }
    }

    /// Watch `watch`'s picture made of its check's last frame and kept beside
    /// the watches' file: the page from its top, or the part read with room
    /// around it. Without a frame (the page drew nothing) the last one stays.
    fn keep_picture(&mut self, watch: u64) {
        let Some(c) = self.checks.iter().find(|c| c.watch == watch) else { return };
        let Some(paths) = self.guard.paths.as_ref() else { return };
        let at = c.read.flatten();
        let Some((w, h, rgba)) = vergence_web::color::sample_at(&mut c.shown.borrow_mut(), |w, h| (w, h)) else {
            return;
        };
        let cut = watches::picture_cut(w, h, at);
        let Some(png) = watches::picture(&rgba, w, h, cut)
            .and_then(|p| vergence_web::memory::png(watches::PICTURE_W, watches::PICTURE_H, &p))
        else {
            return;
        };
        if let Err(e) = watches::save_picture(&watches::picture_path(&paths.watches, watch), &png) {
            eprintln!("vergence-web: a watched page's picture could not be kept: {e}");
        }
    }

    fn end_check(&mut self, watch: u64) {
        if let Some(i) = self.checks.iter().position(|c| c.watch == watch) {
            let c = self.checks.remove(i);
            vergence_web::scriptlets::manage(c.web.id(), None);
            // The check signed in with the site's cookies and may have been
            // given new ones: a site set to be forgotten on close is forgotten
            // again after it, as when a page of it closes.
            let host = protection::host_of(&c.web.uri());
            if !host.is_empty() {
                self.leaving.push((host, Instant::now()));
            }
        }
    }

    /// Our watcher's words from view `id`: a watched page read, or a
    /// selection chosen for watching.
    fn watch_text(&mut self, id: usize, text: String) {
        let now = now_secs();
        let mut lines = text.splitn(3, '\n');
        let (kind, a, b) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""), lines.next().unwrap_or(""));
        if let Some(c) = self.checks.iter_mut().find(|c| c.web.id() == id) {
            let watch = c.watch;
            if c.read.is_some() {
                return;
            }
            let read = kind == "read" || kind.starts_with("read ");
            if read {
                // Kept a turn more for its picture (run_checks ends it).
                c.read = Some(watches::part_at(kind));
            } else {
                self.end_check(watch);
            }
            let changed = if read {
                self.watches.read(watch, now, a, b)
            } else {
                self.watches.failed(watch, now, "the part watched is no longer on the page");
                false
            };
            self.watches_changed = true;
            self.tell_watches();
            if changed && let Some(w) = self.watches.get(watch).filter(|w| w.notify) {
                let name = if w.title.is_empty() { protection::host_of(&w.uri) } else { w.title.clone() };
                let body = if w.path.is_empty() {
                    w.after.lines().next().unwrap_or("").to_string()
                } else {
                    format!("{} → {}", w.before, w.after)
                };
                let (summary, body) = (format!("{name} changed"), body.chars().take(300).collect::<String>());
                // Its reply is not waited for: what else came meanwhile (a
                // frame's turn to draw) would be set aside, and nothing
                // would wake us for it.
                let mut server = self.server.borrow_mut();
                let serial = server.next_serial();
                let _ = server.send(&ClientMsg::Notify {
                    serial,
                    replaces: 0,
                    summary,
                    body,
                    urgency: 1,
                    timeout_ms: -1,
                    actions: Vec::new(),
                });
            }
            return;
        }
        if kind == "typed" {
            if let Some(i) = self.unloading.iter().position(|u| u.0 == id && u.3.elapsed() < UNLOAD_ANSWER) {
                let (_, program, view, _) = self.unloading.remove(i);
                if a == "0" {
                    for e in self.picture(id, view).into_iter().chain(self.saved_state(id, view)) {
                        self.send(program, &e);
                    }
                }
                self.send(program, &WebEvent::MayUnload { view, ok: a == "0" });
            }
            return;
        }
        self.selecting.retain(|s| s.5.elapsed() < Duration::from_secs(10));
        let Some(i) = self.selecting.iter().position(|s| s.0 == id) else { return };
        let (_, program, view, uri, title, _) = self.selecting.remove(i);
        // An area dragged out over the page: what it holds, shown before
        // it is watched (the watching itself comes as a selection's does).
        if let Some(at) = kind.strip_prefix("area ") {
            let mut n = at.split_whitespace().map(|v| v.parse::<f64>().unwrap_or(0.0));
            let mut next = || n.next().unwrap_or(0.0);
            let (x, y, width, height) = (next(), next(), next(), next());
            // Enough to say what it is; the whole is read again when watched.
            let part: String = b.chars().take(2000).collect();
            self.send(program, &WebEvent::AreaFound { view, x, y, width, height, part, error: String::new() });
            return;
        }
        if kind == "areaerr" {
            let e = WebEvent::AreaFound {
                view,
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
                part: String::new(),
                error: a.into(),
            };
            self.send(program, &e);
            return;
        }
        let e = match kind {
            "sel" if !b.trim().is_empty() => match self.watches.add(&uri, &title, b, a, b, now) {
                Some(watch) => {
                    self.watches_changed = true;
                    let part = self.watches.get(watch).map(|w| w.part.clone()).unwrap_or_default();
                    WebEvent::Watching { view, watch, part, error: String::new() }
                }
                None => WebEvent::Watching {
                    view,
                    watch: 0,
                    part: String::new(),
                    error: "too many pages are watched".into(),
                },
            },
            "err" => WebEvent::Watching { view, watch: 0, part: String::new(), error: a.into() },
            _ => WebEvent::Watching { view, watch: 0, part: String::new(), error: "nothing is selected".into() },
        };
        self.send(program, &e);
        self.tell_watches();
    }

    /// The trails written if they changed: now if `now`, else when a
    /// minute has passed since they were last.
    fn save_trails(&mut self, now: bool) {
        if !self.trails_changed || !now && self.trails_saved.elapsed() < Duration::from_secs(60) {
            return;
        }
        self.trails_changed = false;
        self.trails_saved = Instant::now();
        // History past what is kept goes as it ages (no one is told: the
        // pages went long ago, and no list of them is open for so long).
        let days = self.guard.settings.history_days;
        if days > 0 {
            self.trails.forget_before(now_secs().saturating_sub(days as u64 * 86_400));
        }
        if let Some(paths) = &self.guard.paths
            && let Err(e) = self.trails.save(&paths.trails)
        {
            eprintln!("vergence-web: the trails could not be kept: {e}");
        }
    }

    /// View `window` reached `uri`: on its trail if a link of the trail's
    /// led there, else on a new one.
    fn reached(&mut self, window: u32, uri: &str) {
        // The trails other views are on: a tab given back takes none of those.
        let taken: Vec<u64> = self.views.iter().filter(|(w, _)| **w != window).filter_map(|(_, v)| v.trail).collect();
        let Some(v) = self.views.get_mut(&window) else { return };
        if !v.trails || !trails::kept(uri) {
            return;
        }
        let now = now_secs();
        // Given back with its history: no page is reached by that. It goes
        // on with the trail it was left on, whose pages keep their times;
        // the links followed from here join it.
        if std::mem::take(&mut v.given_back)
            && let Some(t) = self.trails.left_at(uri, &taken)
        {
            self.trails.pick_up(t, now, self.sitting);
            v.trail = Some(t);
            v.asked = false;
            v.reached = now;
            self.trails_changed = true;
            return;
        }
        let title = v.web.title().unwrap_or_default();
        let go_on =
            v.trail.filter(|t| self.trails.open(*t) && !v.asked && now.saturating_sub(v.reached) < trails::PAUSE);
        match go_on {
            Some(t) => self.trails.visit(t, now, uri, &title),
            None => {
                v.trail = Some(self.trails.start(now, uri, &title));
                v.web.leave_trail();
            }
        }
        v.asked = false;
        v.reached = now;
        self.trails_changed = true;
    }

    fn save_settings(&self) {
        self.scriptlets_policy();
        if let Some(paths) = &self.guard.paths
            && let Err(e) = self.guard.settings.save(&paths.settings)
        {
            eprintln!("vergence-web: Protection's settings could not be kept: {e}");
        }
    }

    /// What each page waits for, looked at again (waiting.rs): the host it
    /// is held up by, a host tried, and the next look set for when the next
    /// thing falls due. No timer runs while no page is held up.
    fn look_waits(&mut self) -> Vec<(u64, WebEvent)> {
        let now = Instant::now();
        let mut out = Vec::new();
        let mut probes = Vec::new();
        let mut next: Option<Duration> = None;
        for v in self.views.values_mut() {
            let host = v.waits.waiting_for(now).unwrap_or("").to_string();
            if host != v.waiting_told {
                vergence_web::debug(&if host.is_empty() {
                    format!("view {}: waits no more", v.number)
                } else {
                    format!("view {}: waits for {host}", v.number)
                });
                out.push((v.program, WebEvent::Waiting { view: v.number, host: host.clone() }));
                v.waiting_told = host;
            }
            probes.extend(v.waits.to_probe(now));
            if let Some(d) = v.waits.next_look(now) {
                next = Some(next.map_or(d, |n| n.min(d)));
            }
        }
        for (host, port) in probes {
            self.probe(host, port);
        }
        if let (Some(d), false) = (next, self.look_due) {
            self.look_due = true;
            let me = self.me.clone();
            vergence_web::every(
                d.as_millis().clamp(50, 60_000) as u32 + 20,
                Box::new(move || {
                    if let Some(s) = me.upgrade() {
                        let mut s = s.borrow_mut();
                        s.look_due = false;
                        for (program, e) in s.look_waits() {
                            s.send(program, &e);
                        }
                    }
                    false
                }),
            );
        }
        out
    }

    /// Tries a host a page has waited on, on a thread of its own (the try
    /// waits); the answer is heard in [`Service::probed`].
    fn probe(&mut self, host: String, port: u16) {
        use vergence_web::waiting;
        if self.probing.contains(&host) || self.silent.list().contains(&host) {
            return;
        }
        let (Ok((wake_r, mut wake_w)), (tx, rx)) = (UnixStream::pair(), std::sync::mpsc::channel()) else { return };
        vergence_web::debug(&format!("trying {host}:{port}: a page has waited on it"));
        self.probing.push(host.clone());
        let tried = host.clone();
        std::thread::spawn(move || {
            let _ = tx.send(waiting::probe(&tried, port, waiting::PROBE_FOR));
            let _ = std::io::Write::write_all(&mut wake_w, b"1");
        });
        let me = self.me.clone();
        let fd = wake_r.as_raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |_| {
                let _keep = &wake_r;
                let answered = match rx.try_recv() {
                    Ok(a) => a,
                    Err(e) => return e == std::sync::mpsc::TryRecvError::Empty,
                };
                if let Some(s) = me.upgrade() {
                    s.borrow_mut().probed(&host, answered);
                }
                false
            }),
        );
    }

    /// A tried host's answer. One that is not answering is refused by the
    /// page processes from now on, and the pages it held up are loaded
    /// again to go on without it (where they did not come by a form sent).
    fn probed(&mut self, host: &str, answered: bool) {
        use vergence_web::waiting::Outcome;
        self.probing.retain(|h| h != host);
        vergence_web::debug(&format!(
            "{host} {}",
            if answered { "answers: left to its page" } else { "is not answering" }
        ));
        // Without the extension nothing would refuse it: a page loaded
        // again would only wait again.
        if answered || self.platform.table().is_none() {
            return;
        }
        self.silent.add(host, Instant::now());
        self.table_policy();
        self.silent_expiry();
        for v in self.views.values_mut() {
            match v.waits.not_answering(host) {
                Outcome::Reload => {
                    vergence_web::debug(&format!("view {}: loaded again without {host}", v.number));
                    v.web.reload();
                }
                Outcome::Offer => {
                    vergence_web::debug(&format!("view {}: came by a form sent; not loaded again unasked", v.number))
                }
                Outcome::Nothing => {}
            }
        }
    }

    /// Hosts whose time on the list is up are tried again by whatever page
    /// asks for them next; looked at when the first of them is due.
    fn silent_expiry(&mut self) {
        if self.expiry_due {
            return;
        }
        let Some(d) = self.silent.next_expiry(Instant::now()) else { return };
        self.expiry_due = true;
        let me = self.me.clone();
        vergence_web::every(
            d.as_millis().min(3_600_000) as u32 + 100,
            Box::new(move || {
                if let Some(s) = me.upgrade() {
                    let mut s = s.borrow_mut();
                    s.expiry_due = false;
                    if s.silent.expire(Instant::now()) {
                        s.table_policy();
                    }
                    s.silent_expiry();
                }
                false
            }),
        );
    }

    /// Where the scriptlets run: whether Protection is on, the sites it is off for.
    fn scriptlets_policy(&self) {
        let s = &self.guard.settings;
        vergence_web::scriptlets::set_policy(s.on, s.sites_off.iter().cloned().collect());
        self.table_policy();
    }

    /// Where the address table is used, told the page processes (again
    /// after a refresh: they look at the table file anew).
    fn table_policy(&self) {
        if let Some(table) = self.platform.table() {
            self.platform.set_protection_policy(&protection::table_policy(
                table,
                &self.guard.settings,
                &self.silent.list(),
            ));
            protection::set_popups(table, &self.guard.settings);
        }
    }

    /// The kept table where the page processes read it, then the policy.
    fn publish_table(&self) {
        if let (Some(paths), Some(table)) = (&self.guard.paths, self.platform.table()) {
            protection::publish_table(paths, table);
        }
        self.table_policy();
    }

    /// Protection's filters put in or taken out of a view's manager, as its
    /// site and the settings say; its program told the site's setting.
    fn apply(&mut self, window: u32) {
        let Some(v) = self.views.get_mut(&window) else { return };
        let host = protection::host_of(&v.web.uri());
        let permission_key = protection::permission_key(&v.web.uri());
        let applies = v.manager.is_some() && self.guard.settings.applies(&host);
        let want = applies && !self.guard.filters.is_empty();
        if let Some(m) = &v.manager
            && want != v.filtered
        {
            m.clear();
            if want {
                for f in &self.guard.filters {
                    m.add(f);
                }
            }
            v.filtered = want;
        }
        let site = self.site_for(&host);
        let keep = self.guard.settings.keep_for(&host);
        let permissions = self.guard.settings.permissions_of(&permission_key);
        let autoplay = self.guard.settings.autoplay_for(&host);
        let Some(v) = self.views.get_mut(&window) else { return };
        let told = (site.clone(), applies, keep, permissions.clone(), autoplay);
        if v.told.site.as_ref() != Some(&told) {
            v.told.site = Some(told);
            let (program, view) = (v.program, v.number);
            self.send(program, &WebEvent::Site { view, site, protection: applies, keep, permissions, autoplay });
        }
    }

    fn apply_all(&mut self) {
        let windows: Vec<u32> = self.views.keys().copied().collect();
        for w in windows {
            // New filters: every manager made again from them.
            if let Some(v) = self.views.get_mut(&w) {
                v.filtered = v.filtered && !self.guard.filters.is_empty() && v.manager.is_some();
            }
            self.apply(w);
        }
    }

    /// Brings the lists up to date on a thread of its own and has WebKit
    /// make the filters (`force`: every list fetched now).
    fn start_refresh(&mut self, force: bool) {
        if self.guard.busy {
            self.guard.again = Some(self.guard.again.unwrap_or(false) || force);
            return;
        }
        let Some(paths) = self.guard.paths.clone() else { return };
        self.guard.busy = true;
        self.guard.state = ProtectionState::Fetching;
        self.tell_protection();
        let (Ok((wake_r, mut wake_w)), (tx, rx)) = (UnixStream::pair(), std::sync::mpsc::channel()) else {
            self.guard.busy = false;
            return;
        };
        let sources = protection::sources(&self.guard.settings.own, &self.guard.settings.extras);
        let mine = std::fs::read_to_string(&paths.mine).unwrap_or_default();
        std::thread::spawn(move || {
            let r = protection::refresh(&sources, &mine, &paths, protection::now(), force, &protection::fetch);
            let _ = tx.send(r);
            let _ = std::io::Write::write_all(&mut wake_w, b"1");
        });
        let me = self.me.clone();
        let fd = wake_r.as_raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |_| {
                let _keep = &wake_r;
                let r = match rx.try_recv() {
                    Ok(r) => r,
                    Err(e) => return e == std::sync::mpsc::TryRecvError::Empty,
                };
                if let Some(s) = me.upgrade() {
                    Service::refreshed(&s, r);
                }
                false
            }),
        );
    }

    /// A refresh's lists, made into WebKit's filters (or loaded from its
    /// store when they are what they were).
    fn refreshed(service: &Rc<RefCell<Service>>, r: protection::Refreshed) {
        let mut s = service.borrow_mut();
        s.guard.lists = r.lists;
        s.guard.mine = r.mine;
        s.guard.error = r.error;
        let mut missing: Vec<(String, u32)> = r.missing.iter().map(|(n, c)| (n.clone(), *c)).collect();
        missing.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        missing.truncate(64);
        s.guard.missing = missing;
        let (Some(compiled), true) = (r.compiled, s.guard.store.is_some()) else {
            s.finish_refresh(None);
            return;
        };
        if !compiled.not_carried.is_empty() {
            eprintln!("vergence-web: Protection: WebKit cannot take {:?}", compiled.not_carried);
        }
        // The scriptlets: made again only when their rules changed, then put
        // in every view where Protection applies.
        let from = scriptlets_digest(&r.scriptlets);
        if from != s.guard.scripts_from {
            vergence_web::debug(&format!(
                "Protection: {} scriptlet groups; not ours yet: {:?}",
                r.scriptlets.len(),
                r.missing
            ));
            // Kept, so the next start has them before its first page loads.
            if let Some(paths) = &s.guard.paths {
                let text = vergence_filter::scriptlet::to_text(&r.scriptlets);
                let _ = protection::write_whole(&paths.lists.join("scriptlets"), text.as_bytes());
            }
            vergence_web::scriptlets::set_groups(r.scriptlets);
            s.guard.scripts_from = from;
        }
        // The element hiding for named sites, likewise.
        let text = vergence_filter::styles::to_text(&r.styles);
        if text != s.guard.styles_from {
            if let Some(paths) = &s.guard.paths {
                let _ = protection::write_whole(&paths.lists.join("styles"), text.as_bytes());
            }
            vergence_web::scriptlets::set_styles(r.styles);
            s.guard.styles_from = text;
        }
        // The generic hiding, likewise.
        let text = vergence_filter::generic::to_text(&r.generic);
        if text != s.guard.generic_from {
            if let Some(paths) = &s.guard.paths {
                let _ = protection::write_whole(&paths.lists.join("generic"), text.as_bytes());
            }
            vergence_web::scriptlets::set_generic(r.generic);
            s.guard.generic_from = text;
        }
        if r.unchanged && !s.guard.filters.is_empty() {
            s.finish_refresh(None);
            return;
        }
        s.guard.state = if r.unchanged { ProtectionState::Ready } else { ProtectionState::Compiling };
        s.tell_protection();
        // One filter after another, the next started when one is done.
        drop(s);
        Service::make_filters(service.clone(), Rc::new(compiled.filters), 0, r.unchanged, Vec::new());
    }

    fn make_filters(
        service: Rc<RefCell<Service>>,
        jsons: Rc<Vec<String>>,
        i: usize,
        load: bool,
        mut made: Vec<Rc<Filter>>,
    ) {
        if i == jsons.len() {
            let mut s = service.borrow_mut();
            if !load && let Some(paths) = &s.guard.paths {
                protection::mark_stored(paths, &jsons);
            }
            s.finish_refresh(Some(made));
            return;
        }
        let id = format!("protection-{i}");
        let svc = service.clone();
        let all = jsons.clone();
        let done = move |r: Result<Filter, String>| match r {
            Ok(f) => {
                made.push(Rc::new(f));
                Service::make_filters(svc, all, i + 1, load, made);
            }
            // Not in the store after all (removed under it): compiled again.
            Err(_) if load => Service::make_filters(svc, all, 0, false, Vec::new()),
            Err(e) => {
                eprintln!("vergence-web: Protection: WebKit refused filter {i}: {e}");
                let mut s = svc.borrow_mut();
                s.guard.error = format!("The filters could not be made: {e}");
                s.finish_refresh(None);
            }
        };
        let s = service.borrow();
        let Some(store) = s.guard.store.as_ref() else { return };
        if load {
            store.load(&id, done);
        } else {
            store.save(&id, &jsons[i], done);
        }
    }

    /// The refresh is over: new filters (if any) in every view, told.
    fn finish_refresh(&mut self, made: Option<Vec<Rc<Filter>>>) {
        self.publish_table();
        if let Some(m) = made {
            self.guard.filters = m;
            for v in self.views.values_mut() {
                v.filtered = false;
                if let Some(mgr) = &v.manager {
                    mgr.clear();
                }
            }
            self.apply_all();
        }
        self.guard.busy = false;
        self.guard.state = ProtectionState::Ready;
        self.tell_protection();
        if let Some(force) = self.guard.again.take() {
            self.start_refresh(force);
        }
    }

    /// The program's answer to a download: saved at `path`, or canceled
    /// (empty, or not a full path).
    /// `listed`: it goes in the downloads' list, from now on.
    fn save_download(&mut self, program: u64, number: u32, path: &str, listed: bool) {
        // Listed only for a program that shows the list.
        let listed = listed && self.programs.get(&program).is_some_and(|p| p.lists);
        let told = listed && self.tells();
        let coming = self.guard.paths.as_ref().map(|p| p.coming.clone());
        let Some(s) = self.downloads.values_mut().find(|s| s.program == program && s.number == number) else {
            return;
        };
        if !path.starts_with('/') {
            return s.download.cancel();
        }
        s.to = PathBuf::from(path);
        s.replaces = s.to.symlink_metadata().is_ok();
        set_off(s, told, coming);
        if !listed {
            return;
        }
        (s.listed, s.told) = (true, told);
        let url = s.url.clone();
        let begin = Begin {
            title: file_name(&s.to),
            way: way_of(&s.url, &s.page, &s.to),
            drive: s.drive.as_ref().map(|d| d.name.clone()).unwrap_or_default(),
            // (WebKit has no way to pause one; and Navigate's own button shows
            // it already, so no window opens for it.)
            ..Begin::default()
        };
        self.list.begin(number, path, &url, now_secs());
        if told {
            self.say(number, Say::Begin(begin));
        }
        self.downloads_changed();
    }

    /// The desktop lists downloads (Transfers): they can be seen and stopped
    /// there, so they need no program of ours.
    fn tells(&self) -> bool {
        self.server.borrow().speaks(transfers::DOWNLOADS)
    }

    /// Something said of a download to the desktop's list; the serial.
    fn say(&self, number: u32, say: Say) -> u32 {
        let mut server = self.server.borrow_mut();
        let serial = server.next_serial();
        let _ = server.send(&ClientMsg::Transfer { serial, job: number, say });
        serial
    }

    /// One that failed fetched again, asked for in Transfers: in its place in
    /// our list, with no page of ours needed.
    fn fetch_again(&mut self, number: u32) {
        let Some(mut a) = self.offers.remove(&number) else { return };
        a.to = landing::free(&a.to);
        let drive = landing::drive_of(&a.to).map(|d| d.name).unwrap_or_default();
        let way = way_of(&a.url, &a.page, &a.to);
        self.list.begin(number, &a.to.to_string_lossy(), &a.url, now_secs());
        self.say(number, Say::Begin(Begin { title: file_name(&a.to), way, drive, ..Begin::default() }));
        self.downloads_changed();
        let there = a.to.parent().is_some_and(|dir| dir.is_dir());
        match Fetch::begin(&a.url).filter(|_| there) {
            Some(f) => {
                self.fetches.insert(f.id(), (number, f, a));
            }
            None => {
                let why = format!("“{}” is not there", folder_name(&a.to));
                self.download_over(number, a.program, true, Ending::Failed(why), Some(a));
            }
        }
    }

    /// What is out of our list (removed, or fetched again from there) is no
    /// longer offered in the desktop's, nor its address kept.
    fn withdraw(&mut self) {
        let gone: Vec<u32> =
            self.offers.keys().filter(|n| !self.list.entries.iter().any(|e| e.id == **n)).copied().collect();
        for number in gone {
            self.offers.remove(&number);
            self.say(number, Say::End { how: State::Canceled, why: String::new(), notice: String::new() });
        }
    }

    /// Stopped by the person, from here or from Transfers.
    fn cancel_download(&mut self, number: u32) {
        if let Some((_, f, _)) = self.fetches.values().find(|f| f.0 == number) {
            return f.cancel();
        }
        if let Some(s) = self.downloads.values().find(|s| s.listed && s.number == number) {
            // (WebKit says when it is over.)
            return s.download.cancel();
        }
        let Some(i) = self.landings.iter().position(|l| l.number == number) else { return };
        if self.landings[i].going {
            self.landings[i].work.stop.store(true, Relaxed);
            return;
        }
        let l = self.landings.remove(i);
        if let Some(held) = &l.held {
            let _ = std::fs::remove_file(held);
        }
        self.download_over(number, l.program, true, Ending::Canceled, None);
    }

    /// Download `s` has come, all of it: now to its drive.
    fn land(&mut self, s: Saving, drive: Drive) {
        let mut l = Landing {
            number: s.number,
            program: s.program,
            url: s.url,
            page: s.page,
            to: s.to,
            replaces: s.replaces,
            held: s.held,
            serial: 0,
            going: false,
            work: Arc::default(),
            said: At::default(),
            drive,
        };
        // Written there already, it takes no turn: only its end is waited for.
        let waits = l.held.is_some();
        if waits {
            let way = format!("Copying to {}", l.drive.name);
            let (onto, drive) = (vec![l.drive.disk.clone()], l.drive.name.clone());
            l.serial = self.say(l.number, Say::Stage { way, onto, drive });
        }
        let number = l.number;
        self.landings.push(l);
        if !waits {
            self.landing_goes(number);
        }
        self.look_at_landings();
        if !self.landings_watched {
            self.landings_watched = true;
            let me = self.me.clone();
            vergence_web::every(
                LIST_EVERY.as_millis() as u32,
                Box::new(move || {
                    let Some(s) = me.upgrade() else { return false };
                    let mut s = s.borrow_mut();
                    s.look_at_landings();
                    s.landings_watched = !s.landings.is_empty();
                    s.landings_watched
                }),
            );
        }
    }

    /// Its turn has come.
    fn landing_goes(&mut self, number: u32) {
        let Some(l) = self.landings.iter_mut().find(|l| l.number == number && !l.going) else { return };
        l.going = true;
        let (url, page) = (l.url.clone(), l.page.clone());
        let ours = move |at: &Path| make_theirs(at, &url, &page);
        let (held, disk, work) = (l.held.clone(), l.drive.disk.clone(), l.work.clone());
        if let Err(e) = landing::start(held, l.to.clone(), l.replaces, disk, work, ours) {
            *l.work.end.lock().unwrap_or_else(|e| e.into_inner()) = Some(landing::End::Failed(e.to_string()));
        }
    }

    /// How far those on their way to a drive are, told; what is over, ended.
    fn look_at_landings(&mut self) {
        let mut over = Vec::new();
        let mut says = Vec::new();
        let mut changed = false;
        for l in &mut self.landings {
            if let Some(end) = l.work.end.lock().unwrap_or_else(|e| e.into_inner()).take() {
                over.push((l.number, end));
                continue;
            }
            let w = &l.work;
            let at = At {
                done: w.done.load(Relaxed),
                total: w.total.load(Relaxed),
                finishing: w.finishing.load(Relaxed),
                ..At::default()
            };
            let name = &l.drive.name;
            let words = match (l.going, at.finishing) {
                (false, _) => format!("Waiting for {name}"),
                (true, false) => format!("Copying to {name}"),
                (true, true) => format!("Finishing writing to {name}"),
            };
            self.list.stage(l.number, &words);
            let part = at.done as f64 / at.total.max(1) as f64;
            changed |= self.list.progress(l.number, part, Some((at.done, at.total)));
            if at != l.said {
                l.said = at.clone();
                changed = true;
                says.push((l.number, at));
            }
        }
        for (number, at) in says {
            self.say(number, Say::At(at));
        }
        for (number, end) in over {
            self.landed(number, end);
        }
        if changed {
            self.tell_downloads();
        }
    }

    fn landed(&mut self, number: u32, end: landing::End) {
        let Some(i) = self.landings.iter().position(|l| l.number == number) else { return };
        let l = self.landings.remove(i);
        let drive = &l.drive.name;
        let name = file_name(&l.to);
        let notice = match end {
            landing::End::There(at) => {
                if let Some(held) = &l.held {
                    let _ = std::fs::remove_file(held);
                }
                return self.download_over(number, l.program, true, Ending::Saved(at), None);
            }
            landing::End::Stopped => {
                if let Some(held) = &l.held {
                    let _ = std::fs::remove_file(held);
                }
                return self.download_over(number, l.program, true, Ending::Canceled, None);
            }
            landing::End::PulledOut => format!("“{drive}” was pulled out too early"),
            landing::End::Failed(why) => format!("“{name}” could not be put on “{drive}”: {why}"),
        };
        // It came whole, and coming again could take hours: it is not lost
        // with the drive.
        let at = l.held.as_deref().and_then(|held| landing::keep(held, &name));
        self.download_over(number, l.program, true, Ending::Aside { notice, at }, None);
    }

    /// A listed download is over: in our list, and in the desktop's (`told`),
    /// and its program hears of it, or, with none, the person does.
    /// `again`: what it could be fetched again by.
    fn download_over(&mut self, number: u32, program: u64, told: bool, end: Ending, again: Option<Again>) {
        let name = self.list.entries.iter().find(|e| e.id == number).map(|e| file_name(Path::new(&e.path)));
        let name = name.unwrap_or_default();
        let nobody = !self.programs.contains_key(&program);
        // What the program is told; and for the desktop's list how it went,
        // why, and what a notification is to say.
        let words = |at: &Path| at.to_string_lossy().into_owned();
        let (saved, error, how, why, notice) = match end {
            Ending::Saved(at) => {
                let notice = if nobody { "Download finished" } else { "" };
                (Some(at), String::new(), State::Done, name, notice.to_string())
            }
            Ending::Canceled => (None, String::new(), State::Canceled, String::new(), String::new()),
            Ending::Failed(e) => {
                let notice = if nobody { format!("“{name}” was not downloaded") } else { String::new() };
                (None, e.clone(), State::Failed, e, notice)
            }
            Ending::Aside { notice, at: Some(at) } => {
                let why = format!("“{}” is in {} instead.", file_name(&at), folder_name(&at));
                (Some(at), String::new(), State::Failed, why, notice)
            }
            Ending::Aside { notice, at: None } => {
                (None, notice.clone(), State::Failed, format!("“{name}” was not finished."), notice)
            }
        };
        let size = saved.as_ref().and_then(|at| at.metadata().ok()).map_or(0, |m| m.len());
        let path = saved.as_deref().map(words).unwrap_or_default();
        if self.list.ended(number, &path, &error, size, now_secs()) {
            self.downloads_changed();
        }
        // Said by the desktop already, it is not said by the program again.
        if notice.is_empty() || !told {
            self.send(program, &WebEvent::DownloadDone { download: number, path: path.clone(), error });
        }
        let path_none = path.is_empty();
        if told {
            if !path.is_empty() {
                let opens = !vergence_types::origin::is_program(&file_name(Path::new(&path)));
                self.say(number, Say::File { path, opens });
                // A quick one may never have said how large it is.
                self.say(number, Say::At(At { done: size, total: size, ..At::default() }));
            }
            // (An address of the page's own making is gone with the page.)
            let again = again.filter(|a| how == State::Failed && path_none && a.url.starts_with("http"));
            if let Some(a) = again.filter(|_| self.server.borrow().speaks(transfers::AGAIN)) {
                self.say(number, Say::Again);
                self.offers.insert(number, a);
            }
            self.say(number, Say::End { how, why, notice });
        }
    }

    /// The list as `program` is told it: with whether another process of
    /// its app is here too (another window, which keeps the downloads coming
    /// if this one closes).
    fn downloads_event(&self, program: u64) -> WebEvent {
        let others = self.programs.get(&program).is_some_and(|me| {
            self.programs.iter().any(|(id, q)| *id != program && q.welcomed && q.app_id == me.app_id && q.pid != me.pid)
        });
        // In the desktop's list, they need none of its windows.
        WebEvent::Downloads { downloads: self.list.entries.clone(), others: others || self.tells() }
    }

    /// The downloads' list told to every program.
    fn tell_downloads(&mut self) {
        self.list_told = Instant::now();
        let programs: Vec<u64> =
            self.programs.iter().filter(|(_, p)| p.welcomed && p.lists).map(|(id, _)| *id).collect();
        for p in programs {
            let e = self.downloads_event(p);
            self.send(p, &e);
        }
    }

    /// The downloads' list changed in more than how far one is: kept (the
    /// person's alone), and told.
    fn downloads_changed(&mut self) {
        self.withdraw();
        let text = self.list.text();
        if self.list_kept.as_deref() != Some(text.as_str()) {
            if let Some(paths) = &self.guard.paths
                && let Err(e) = vergence_config::write_private(&paths.downloads, text.as_bytes())
            {
                eprintln!("vergence-web: the downloads' list could not be kept: {e}");
            }
            self.list_kept = Some(text);
        }
        self.tell_downloads();
    }

    /// The view is gone; `ours`: we end its region's window (else the
    /// server already has). Its program is told.
    fn close(&mut self, window: u32, ours: bool) {
        let Some(v) = self.views.remove(&window) else { return };
        vergence_web::host::forget(window);
        let u = v.web.uri();
        if !u.is_empty() && u != "about:blank" {
            self.closed_at.push(std::time::Instant::now());
        }
        vergence_web::scriptlets::manage(v.web.id(), None);
        self.repeat.leave(window);
        if ours && v.joined {
            let _ = self.server.borrow_mut().send(&ClientMsg::Window(WinRequest::Destroy { window }));
        }
        let (program, number) = (v.program, v.number);
        if !v.host.is_empty() {
            self.leaving.push((v.host.clone(), Instant::now()));
        }
        drop(v);
        self.send(program, &WebEvent::Closed { view: number });
    }

    /// The program went away: its views with it.
    fn drop_program(&mut self, program: u64) {
        let mut app_id = None;
        if let Some(p) = self.programs.remove(&program) {
            eprintln!("vergence-web: {} left", if p.app_id.is_empty() { "a program" } else { &p.app_id });
            app_id = Some(p.app_id);
        }
        let windows: Vec<u32> = self.views.iter().filter(|(_, v)| v.program == program).map(|(w, _)| *w).collect();
        for w in windows {
            self.close(w, true);
        }
        // Its downloads in the list go on with another program of the same
        // app, which hears of their end and shows the same list: closing a
        // tab is not canceling what it was fetching. With none left, nobody
        // could see them or stop them but in the desktop's own list: they go
        // on there, or, where it has none, end, and our list says why. One not
        // in the list (never answered, or a page's source) has nobody left it
        // was for.
        let heir =
            app_id.and_then(|a| self.programs.iter().find(|(_, q)| q.welcomed && q.app_id == a).map(|(id, _)| *id));
        let mut closed = false;
        for s in self.downloads.values_mut().filter(|s| s.program == program) {
            match heir {
                Some(h) if s.listed => s.program = h,
                None if s.told => s.program = NOBODY,
                _ => {
                    if s.listed {
                        closed |= self.list.ended(s.number, "", vergence_web::downloads::CLOSED, 0, now_secs());
                    }
                    s.download.cancel();
                }
            }
        }
        let others = self.landings.iter_mut().map(|l| &mut l.program);
        let others = others.chain(self.offers.values_mut().map(|a| &mut a.program));
        for p in others.chain(self.fetches.values_mut().map(|f| &mut f.2.program)).filter(|p| **p == program) {
            *p = heir.unwrap_or(NOBODY);
        }
        if closed {
            self.downloads_changed();
        } else if self.list.running() {
            // A window fewer, maybe: told to those left.
            self.tell_downloads();
        }
    }

    /// One message from the server. False: it ended the session for us.
    fn server_event(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::Window(WinEvent::Created { serial, window, .. }) => {
                if self.joining.remove(&serial).is_some()
                    && let Some(v) = self.views.get_mut(&window)
                {
                    v.joined = true;
                    let (program, number) = (v.program, v.number);
                    self.send(program, &WebEvent::Opened { view: number });
                }
            }
            // The desktop's list would not have it in line: it takes no turn.
            ServerMsg::Error { serial, .. } if self.landings.iter().any(|l| l.serial == serial && !l.going) => {
                let number = self.landings.iter().find(|l| l.serial == serial).map(|l| l.number);
                number.into_iter().for_each(|n| self.landing_goes(n));
            }
            ServerMsg::TransferAsk { job, ask } => match ask {
                Turn::Go => self.landing_goes(job),
                Turn::Cancel => self.cancel_download(job),
                Turn::Again => self.fetch_again(job),
                Turn::Over => {
                    self.offers.remove(&job);
                }
                Turn::Wait | Turn::Pause | Turn::Other(_) => {}
            },
            ServerMsg::Error { serial, message, .. } => {
                if let Some(window) = self.joining.remove(&serial)
                    && let Some(v) = self.views.remove(&window)
                {
                    let (program, number) = (v.program, v.number);
                    // Out of the scriptlets' table before its manager goes.
                    vergence_web::scriptlets::manage(v.web.id(), None);
                    drop(v);
                    self.send(program, &WebEvent::Refused { view: number, reason: message });
                } else {
                    eprintln!("vergence-web: the server refused something: {message}");
                }
            }
            // The clipboard: another program copied; another program pastes
            // what a page here copied.
            ServerMsg::Window(WinEvent::ClipboardOffer { mut kinds }) => {
                kinds.retain(|k| !vergence_protocol::window::own_kind(k));
                vergence_web::clipboard::offered(&kinds)
            }
            ServerMsg::Window(WinEvent::ClipboardSend { kind, fd }) => {
                use std::io::Write;
                if let Some(bytes) = vergence_web::clipboard::local_bytes(&kind)
                    && let Ok(own) = std::sync::Arc::try_unwrap(fd.0)
                {
                    // On a thread of its own: a program pasting that reads slowly,
                    // or never, would otherwise hold every page here still.
                    let mut f = std::fs::File::from(own);
                    let _ = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
                        let _ = f.write_all(&bytes);
                    });
                }
            }
            ServerMsg::Window(WinEvent::Modifiers { depressed, locked, .. }) => {
                // The keyboard's, not a window's: every view keeps them.
                for v in self.views.values_mut() {
                    v.web.modifiers(depressed, locked);
                }
            }
            ServerMsg::Window(WinEvent::Repeat { rate, delay }) => self.repeat.set(rate, delay),
            ServerMsg::Outputs { outputs, .. } => tell_screen(&outputs),
            // The settings were written: the wheel's glide, if that is what changed.
            ServerMsg::DesktopChanged => {
                let on = vergence_web::smooth_scrolling();
                for v in self.views.values() {
                    v.web.set_smooth(on);
                }
            }
            ServerMsg::Window(ev) => {
                let Some(window) = window_of_event(&ev) else { return };
                match ev {
                    WinEvent::Key { key, pressed: true, time_ms, .. } => {
                        // Escape stops a page that is still coming, as the
                        // toolbar's Stop does: the page has the keyboard, so
                        // its program never sees the key. The page is given
                        // it all the same (its own use of Escape stands).
                        if key == KEY_ESCAPE
                            && let Some(v) = self.views.get(&window)
                            && v.web.progress().1
                        {
                            v.web.stop();
                        }
                        if let Some(n) = self.repeat.press(window, key) {
                            self.pressed_at = (time_ms, Instant::now());
                            self.start_repeat(n);
                        }
                    }
                    WinEvent::Key { key, pressed: false, .. } => self.repeat.release(key),
                    WinEvent::KeyboardLeave { .. } | WinEvent::Close { .. } => self.repeat.leave(window),
                    _ => {}
                }
                let Some(v) = self.views.get_mut(&window) else { return };
                // A pinch on the page: WebKit takes none from us, so its
                // program has it, to zoom the page with.
                if let WinEvent::Gesture { kind: GestureKind::Pinch, phase, x, y, scale, .. } = ev {
                    let (program, view) = (v.program, v.number);
                    self.send(program, &WebEvent::Pinch { view, x, y, scale, phase });
                    return;
                }
                // The page has the keyboard: its program's own fields let go.
                let keys_in = matches!(ev, WinEvent::KeyboardEnter { .. }).then_some((v.program, v.number));
                if !handle_event(&self.server, window, &mut v.web, ev) {
                    // The region went away (its window closed, or removed).
                    self.close(window, false);
                }
                if let Some((program, view)) = keys_in {
                    self.send(program, &WebEvent::KeysIn { view });
                }
            }
            _ => {}
        }
    }

    /// The Picture parts of view `id` (WebKit's id): its last frame at half
    /// size as PNG; none without a frame of its page, or past MAX_STATE.
    fn picture(&self, id: usize, view: u32) -> Vec<WebEvent> {
        let Some(v) = self.views.values().find(|v| v.web.id() == id) else { return Vec::new() };
        let Some((w, h, rgba)) =
            vergence_web::color::sample_at(&mut v.shown.borrow_mut(), vergence_web::memory::picture_size)
        else {
            return Vec::new();
        };
        let Some(png) = vergence_web::memory::png(w, h, &rgba).filter(|p| p.len() <= web::MAX_STATE) else {
            return Vec::new();
        };
        web::state_parts(&png)
            .into_iter()
            .map(|(part, more)| WebEvent::Picture { view, part: part.to_vec(), more })
            .collect()
    }

    /// The SavedState parts of view `id` (WebKit's id), for its program's
    /// `view`; none when it is too long to keep.
    fn saved_state(&self, id: usize, view: u32) -> Vec<WebEvent> {
        let Some(v) = self.views.values().find(|v| v.web.id() == id) else { return Vec::new() };
        let state = v.web.saved_state();
        if state.len() > web::MAX_STATE {
            return Vec::new();
        }
        web::state_parts(&state)
            .into_iter()
            .map(|(part, more)| WebEvent::SavedState { view, part: part.to_vec(), more })
            .collect()
    }

    /// What the pages use against the machine's budget (memory.rs); the
    /// program works out its share to let go (web::let_go). A live page: one
    /// that has loaded something (a start page or an unloaded tab has no
    /// page process). Under VERGENCE_WEB_BUDGET_MB (tests) each live page
    /// counts PER_PAGE, so a test's pages weigh the same on any machine.
    fn memory_event(&mut self) -> WebEvent {
        use vergence_web::memory;
        let pages = self
            .views
            .values()
            .filter(|v| {
                let u = v.web.uri();
                !u.is_empty() && u != "about:blank"
            })
            .count() as u32;
        let m = memory::machine();
        let (used, budget) = match memory::forced_budget() {
            Some(b) => (pages as u64 * memory::PER_PAGE, b),
            None => {
                // Measured: pages closed lately may still be in it.
                self.closed_at.retain(|at| at.elapsed() < memory::SETTLE);
                // The budget from what they hold in truth (free memory and
                // theirs together); what they use, less what is on its way back.
                let held = memory::pages_used(pages);
                (memory::used_settled(held, pages, self.closed_at.len() as u32), memory::budget(m, held))
            }
        };
        let short = memory::short(m);
        if memory::logging() {
            eprintln!(
                "vergence-web: memory: pages {pages} use {} MB of {} MB{}; machine {} MB, {} MB free",
                used >> 20,
                budget >> 20,
                if short { ", short" } else { "" },
                m.total >> 20,
                m.available >> 20
            );
        }
        WebEvent::Memory { used, budget, short, pages }
    }

    /// Repeats start `n`'s key after the delay, then at the rate, until it
    /// is let go, another key is pressed, or its view loses the keyboard.
    fn start_repeat(&mut self, n: u64) {
        let me = self.me.clone();
        vergence_web::every(
            self.repeat.first(),
            Box::new(move || {
                let Some(s) = me.upgrade() else { return false };
                if !s.borrow_mut().repeat_once(n) {
                    return false;
                }
                let interval = s.borrow().repeat.interval();
                let me = me.clone();
                vergence_web::every(
                    interval,
                    Box::new(move || me.upgrade().is_some_and(|s| s.borrow_mut().repeat_once(n))),
                );
                false
            }),
        );
    }

    /// One repeat of start `n`'s key, as another key down. False: it stopped.
    fn repeat_once(&mut self, n: u64) -> bool {
        let Some((window, key)) = self.repeat.current(n) else { return false };
        let Some(v) = self.views.get_mut(&window) else { return false };
        let (time, at) = self.pressed_at;
        v.web.key(time.wrapping_add(at.elapsed().as_millis() as u32), key, true);
        true
    }

    /// What WebKit said changed or asks, told to the views' programs.
    fn changes(&mut self, changes: Vec<Change>) {
        let mut out = Vec::new();
        // What some page waits for may have changed: looked at after the batch.
        let mut looked = false;
        // Views whose page's report changed (blocked, left out): told once.
        let mut reported: Vec<(u64, u32)> = Vec::new();
        // Views whose address changed: Protection follows the site.
        let mut moved = Vec::new();
        // Views whose blocked count went up: told once, after the batch; the
        // addresses blocked in this batch, collapsed after it.
        let mut counted = Vec::new();
        let mut collapse: Vec<(usize, Vec<String>)> = Vec::new();
        // The hosts of the pages loads were blocked on, one for each, for the report.
        let mut blocked_on: Vec<String> = Vec::new();
        // Pages views reached, and titles told, for the trails.
        let mut reached: Vec<(usize, String)> = Vec::new();
        let mut titled: Vec<(u64, String, String)> = Vec::new();
        // Our watcher's words, handled after the batch.
        let mut watch_texts: Vec<(usize, String)> = Vec::new();
        for c in changes {
            let c = match c {
                Change::WatchText(id, text) => {
                    watch_texts.push((id, text));
                    continue;
                }
                // One fetched again: where it goes is known.
                Change::Download(d) if self.fetches.contains_key(&d.id()) => {
                    let Some((number, _, a)) = self.fetches.remove(&d.id()) else { continue };
                    let id = d.id();
                    let mut s = Saving { listed: true, told: true, to: a.to, ..Saving::new(number, a.program, d) };
                    (s.url, s.page) = (a.url, a.page);
                    let coming = self.guard.paths.as_ref().map(|p| p.coming.clone());
                    set_off(&mut s, true, coming);
                    self.downloads.insert(id, s);
                    continue;
                }
                // A watched page's own download: nobody asked for it.
                Change::Download(d) if d.view().is_some_and(|v| self.checks.iter().any(|k| k.web.id() == v)) => {
                    d.cancel();
                    continue;
                }
                // A download for a view already closed: nobody to tell, so cancelled
                // (left, it waited for a place to be saved for good).
                Change::Download(d) if d.view().is_some_and(|v| !self.views.values().any(|x| x.web.id() == v)) => {
                    d.cancel();
                    continue;
                }
                c => c,
            };
            let id = match &c {
                // Downloads are the programs', not a view's, once begun.
                Change::Download(d) => {
                    let Some(view) = d.view() else {
                        d.cancel();
                        continue;
                    };
                    view
                }
                Change::DownloadProgress(d, fraction, bytes) => {
                    if let Some(s) = self.downloads.get(d) {
                        out.push((s.program, WebEvent::DownloadProgress { download: s.number, fraction: *fraction }));
                        let number = s.number;
                        if self.list.progress(number, *fraction, *bytes) && self.list_told.elapsed() >= LIST_EVERY {
                            self.tell_downloads();
                        }
                    }
                    let (done, total) = bytes.unwrap_or_default();
                    let at = At { done, total, ..At::default() };
                    if let Some(s) = self.downloads.get_mut(d)
                        && s.told
                        && s.said.0 != at
                        && s.said.1.elapsed() >= LIST_EVERY
                    {
                        s.said = (at.clone(), Instant::now());
                        let number = s.number;
                        self.say(number, Say::At(at));
                    }
                    continue;
                }
                // The site never answered, or it was stopped before.
                Change::DownloadDone(d, _, error) if self.fetches.contains_key(d) => {
                    if let Some((number, _, a)) = self.fetches.remove(d) {
                        let end = if error.is_empty() { Ending::Canceled } else { Ending::Failed(error.clone()) };
                        self.download_over(number, a.program, true, end, Some(a));
                    }
                    continue;
                }
                Change::DownloadDone(d, path, error) => {
                    let Some(s) = self.downloads.remove(d) else { continue };
                    let (mut path, mut error) = (path, error);
                    let (nothing, lost) = (String::new(), "The connection was lost".to_string());
                    if error.is_empty() && !path.is_empty() && landing::cut_off(Path::new(path), s.download.length()) {
                        let _ = std::fs::remove_file(path);
                        (path, error) = (&nothing, &lost);
                    }
                    let saved = error.is_empty() && !path.is_empty();
                    if saved {
                        make_theirs(Path::new(path), &s.url, &s.page);
                    }
                    if !s.listed {
                        let (path, error) = (path.clone(), error.clone());
                        out.push((s.program, WebEvent::DownloadDone { download: s.number, path, error }));
                        continue;
                    }
                    // What was told before it goes first.
                    for (p, e) in out.drain(..) {
                        self.send(p, &e);
                    }
                    if saved {
                        match s.drive.clone() {
                            Some(drive) => self.land(s, drive),
                            None => self.download_over(s.number, s.program, s.told, Ending::Saved(path.into()), None),
                        }
                        continue;
                    }
                    if let Some(held) = &s.held {
                        let _ = std::fs::remove_file(held);
                    }
                    let end = match &s.drive {
                        _ if error.is_empty() => Ending::Canceled,
                        Some(d) if s.held.is_none() && !vergence_media::drives::is_there(&d.disk) => {
                            Ending::Aside { notice: format!("“{}” was pulled out too early", d.name), at: None }
                        }
                        _ => Ending::Failed(error.clone()),
                    };
                    let again = Again { program: s.program, url: s.url, page: s.page, to: s.to };
                    self.download_over(s.number, s.program, s.told, end, Some(again));
                    continue;
                }
                Change::State(id)
                | Change::Hover(id, _)
                | Change::LinkDrag(id, ..)
                | Change::Crashed(id, _)
                | Change::LoadStarted(id)
                | Change::Mixed(id)
                | Change::LoadFailed(id, ..)
                | Change::NewView(id, ..)
                | Change::OpenLink(id, ..)
                | Change::CloseRequested(id)
                | Change::ContextMenu(id, _)
                | Change::TlsError(id, ..)
                | Change::SelectList(id, ..)
                | Change::Permission(id, ..)
                | Change::Dialog(id, _)
                | Change::Found(id, _)
                | Change::Blocked(id, _)
                | Change::BlockedPage(id, _)
                | Change::Fullscreen(id, _)
                | Change::MediaUnsupported(id, ..)
                | Change::Media(id, ..)
                | Change::NoHistory(id, _)
                | Change::WatchText(id, _)
                | Change::PageColor(id, _)
                | Change::ResourceBegan(id, ..)
                | Change::ResourceEnded(id, _)
                | Change::Parsed(id)
                | Change::LoadEnded(id, _)
                | Change::LeftOut(id, _)
                | Change::DownloadFailed(id, ..)
                | Change::Committed(id)
                | Change::Painted(id)
                | Change::Stepped(id) => *id,
            };
            let Some((window, v)) = self.views.iter_mut().find(|(_, v)| v.web.id() == id) else { continue };
            let (program, view) = (v.program, v.number);
            match c {
                Change::State(_) | Change::Mixed(_) => {
                    if matches!(c, Change::Mixed(_)) {
                        v.mixed = true;
                    }
                    let title = v.web.title().unwrap_or_default();
                    if title != v.told.title {
                        out.push((program, WebEvent::Title { view, title: title.clone() }));
                        if let Some(t) = v.trail {
                            titled.push((t, v.web.uri(), title.clone()));
                        }
                        v.told.title = title;
                    }
                    let uri = v.web.uri();
                    if uri != v.told.uri {
                        out.push((program, WebEvent::Address { view, uri: uri.clone() }));
                        v.told.uri = uri.clone();
                        moved.push(v.web.id());
                        reached.push((v.web.id(), uri));
                    }
                    // A step of the trail to a place in the page shown: there.
                    if v.web.moved() {
                        let trail = v.trail.and_then(|t| self.trails.get(t));
                        v.web.committed(|uri| trail?.led_to(uri, 1).pop().map(|(uri, _)| uri));
                    }
                    let progress = v.web.progress();
                    // Loaded: what was blocked collapsed once more, for the
                    // elements that came after their loads were blocked.
                    if !progress.1 && !v.collapsed_at_load && !v.blocked_urls.is_empty() {
                        v.collapsed_at_load = true;
                        v.web.run_isolated(&protection::collapse_script(&v.blocked_urls));
                    }
                    // Loaded: its color looked at, once (a program older than
                    // version 20 is not told, so not asked either).
                    if !progress.1 && !v.colored_at_load && self.programs.get(&program).is_some_and(|p| p.version >= 20)
                    {
                        v.colored_at_load = true;
                        v.web.run_isolated(&vergence_web::color::script(v.site_color));
                    }
                    if v.told.progress != Some(progress) {
                        out.push((program, WebEvent::Progress { view, fraction: progress.0, loading: progress.1 }));
                        v.told.progress = Some(progress);
                    }
                    // A page of the trail chosen from further on: at the
                    // resumed page without a load (an entry of its own making).
                    v.web.go_on();
                    let history = v.web.history();
                    if v.told.history != Some(history) {
                        out.push((program, WebEvent::History { view, back: history.0, forward: history.1 }));
                        v.told.history = Some(history);
                    }
                    if let Some(level) = v.web.security(v.mixed)
                        && v.told.security != Some(level)
                    {
                        out.push((program, WebEvent::Security { view, level }));
                        v.told.security = Some(level);
                        // Its certificate's words with it, for the site panel.
                        if !matches!(level, Security::Local | Security::Insecure)
                            && let Some(c) = v.web.certificate()
                        {
                            out.push((
                                program,
                                WebEvent::Certificate {
                                    view,
                                    subject: c.subject,
                                    issuer: c.issuer,
                                    not_after: c.not_after,
                                    fingerprint: c.fingerprint,
                                },
                            ));
                        }
                    }
                    let playing = v.web.playing();
                    if v.told.playing.unwrap_or((false, false)) != playing {
                        out.push((program, WebEvent::Playing { view, audio: playing.0, muted: playing.1 }));
                        v.told.playing = Some(playing);
                    }
                }
                Change::Fullscreen(_, on) => out.push((program, WebEvent::Fullscreen { view, on })),
                Change::PageColor(_, text) => {
                    // The theme-color as told; else the frame in view, as
                    // AlbumWall looks at a cover; else the band the script
                    // read (no frame to look at). A look again is the frame
                    // alone.
                    use vergence_web::color;
                    // The early look (the page's own watcher, scriptlets.rs)
                    // always reads the theme-color: left out where the
                    // program asked for what is in view alone.
                    let text = if v.site_color { text } else { color::without_theme(&text) };
                    let again = color::again(&text);
                    // A site's theme-color shown stays: a look again (a
                    // listener a look without it left) does not replace it.
                    if again && v.site_color && v.theme_told {
                        continue;
                    }
                    let posted = if again { None } else { color::analysis(&text) };
                    let c = match posted {
                        Some(c) if c.theme => Some(c),
                        _ => color::sample(&mut v.shown.borrow_mut())
                            .and_then(|px| color::content_analysis(&px))
                            .or(posted),
                    };
                    if let Some(c) = c {
                        v.theme_told = c.theme;
                        let a = c.analysis;
                        out.push((
                            program,
                            WebEvent::PageColor {
                                view,
                                hue: a.hue,
                                saturation: a.saturation,
                                highlight: a.highlight,
                                theme: c.theme,
                            },
                        ));
                    }
                }
                Change::NoHistory(_, back) => out.push((program, WebEvent::NoHistory { view, back })),
                Change::MediaUnsupported(_, kind, src, playable) => {
                    out.push((program, WebEvent::MediaUnsupported { view, src, kind, playable }))
                }
                Change::Media(_, frame, video, sound) => {
                    // Bounded: a page that makes frames without end holds no more.
                    if !(video || sound) {
                        v.media.remove(&frame);
                    } else if v.media.len() < 64 || v.media.contains_key(&frame) {
                        v.media.insert(frame, (video, sound));
                    }
                    let now = (v.media.values().any(|m| m.0), v.media.values().any(|m| m.1));
                    if now != v.told.media {
                        v.told.media = now;
                        out.push((program, WebEvent::Media { view, video: now.0, sound: now.1 }));
                    }
                }
                // The frame kept is the last page's until this one draws.
                Change::Committed(id) => {
                    {
                        let mut shown = v.shown.borrow_mut();
                        shown.fresh = false;
                        shown.awaited = Some(id);
                    }
                    // At a resumed trail's page, Back goes to the page of
                    // the trail that led to the one shown.
                    let trail = v.trail.and_then(|t| self.trails.get(t));
                    v.web.committed(|uri| trail?.led_to(uri, 1).pop().map(|(uri, _)| uri));
                    let history = v.web.history();
                    if v.told.history != Some(history) {
                        out.push((program, WebEvent::History { view, back: history.0, forward: history.1 }));
                        v.told.history = Some(history);
                    }
                }
                // A step along its trail: the page coming is the trail's.
                Change::Stepped(_) => {
                    v.asked = false;
                    v.reached = now_secs();
                }
                Change::Painted(_) => out.push((program, WebEvent::Painted { view })),
                // What the page has begun and not ended (waiting.rs).
                Change::ResourceBegan(_, resource, uri, form) => {
                    if form && uri == v.web.coming_uri() {
                        v.waits.form_sent();
                    }
                    v.waits.began(resource, &uri, Instant::now());
                    looked = true;
                }
                Change::ResourceEnded(_, resource) => {
                    v.waits.ended(resource);
                    looked = true;
                }
                Change::Parsed(_) => {
                    v.waits.parsed();
                    looked = true;
                }
                Change::LoadEnded(_, came_to_nothing) => {
                    v.waits.load_ended();
                    looked = true;
                    if came_to_nothing {
                        v.web.came_to_nothing();
                        let history = v.web.history();
                        if v.told.history != Some(history) {
                            out.push((program, WebEvent::History { view, back: history.0, forward: history.1 }));
                            v.told.history = Some(history);
                        }
                    }
                    // Its history as it stands now, for its program to keep
                    // with its tabs (given back at the next start). Only a
                    // view whose pages are kept as history: where they are
                    // not, there is nothing to come back to.
                    if v.trails {
                        let state = v.web.saved_state();
                        if state.len() <= web::MAX_STATE {
                            out.extend(web::state_parts(&state).into_iter().map(|(part, more)| {
                                (program, WebEvent::SavedState { view, part: part.to_vec(), more })
                            }));
                        }
                    }
                }
                Change::LeftOut(_, uri) => {
                    if let Some((host, _)) = vergence_web::waiting::host_port(&uri)
                        && !v.left_out.contains(&host)
                    {
                        v.left_out.push(host);
                        if !reported.contains(&(program, view)) {
                            reported.push((program, view));
                        }
                    }
                }
                Change::LoadStarted(_) => {
                    // A new page: what the last one waited for and was
                    // refused is gone with it, and what it played.
                    v.waits.load_started(&v.web.coming_uri(), false);
                    if !v.left_out.is_empty() || !v.blocked_hosts.is_empty() {
                        v.left_out.clear();
                        v.blocked_hosts.clear();
                        if !reported.contains(&(program, view)) {
                            reported.push((program, view));
                        }
                    }
                    looked = true;
                    v.media.clear();
                    if v.told.media != (false, false) {
                        v.told.media = (false, false);
                        out.push((program, WebEvent::Media { view, video: false, sound: false }));
                    }
                    v.mixed = false;
                    v.blocked_urls.clear();
                    v.collapsed_at_load = false;
                    v.colored_at_load = false;
                    v.theme_told = false;
                    if v.blocked != 0 {
                        v.blocked = 0;
                        out.push((program, WebEvent::Blocked { view, count: 0 }));
                    }
                }
                Change::Blocked(_, uri) => {
                    v.blocked = v.blocked.saturating_add(1);
                    if let Some((host, _)) = vergence_web::waiting::host_port(&uri) {
                        match v.blocked_hosts.iter_mut().find(|(h, _)| *h == host) {
                            Some((_, n)) => *n = n.saturating_add(1),
                            None => v.blocked_hosts.push((host, 1)),
                        }
                        if !reported.contains(&(program, view)) {
                            reported.push((program, view));
                        }
                    }
                    blocked_on.push(protection::host_of(&v.web.uri()));
                    if v.blocked_urls.len() < protection::MAX_COLLAPSE && !uri.is_empty() {
                        v.blocked_urls.push(uri.clone());
                        match collapse.iter_mut().find(|(i, _)| *i == id) {
                            Some((_, urls)) => urls.push(uri),
                            None => collapse.push((id, vec![uri])),
                        }
                    }
                    if !counted.contains(&(program, view)) {
                        counted.push((program, view));
                    }
                }
                Change::BlockedPage(_, uri) => {
                    v.blocked = v.blocked.saturating_add(1);
                    blocked_on.push(protection::host_of(&uri));
                    if !counted.contains(&(program, view)) {
                        counted.push((program, view));
                    }
                    // Why, in its place (at its address: Protection off for
                    // that site, a reload opens it).
                    v.web.load_html(&protection::blocked_page(&uri), &uri);
                }
                Change::Hover(_, uri) => {
                    // Where Protection is off, a hovered link's site is looked
                    // up ahead of the click (where it is on, nothing a page
                    // shows reaches the resolver unasked).
                    if uri != v.told.hover && !uri.is_empty() && (!self.guard.settings.on || v.manager.is_none()) {
                        let host = vergence_web::protection::host_of(&uri);
                        if !host.is_empty() {
                            vergence_web::prefetch_dns(&host);
                        }
                    }
                    if uri != v.told.hover {
                        out.push((program, WebEvent::HoveredLink { view, uri: uri.clone() }));
                        v.told.hover = uri;
                    }
                }
                // The page's window is ours, and the button is held on it: the
                // drag is started here, and the server refuses it if it is not.
                Change::LinkDrag(_, uri, words) => {
                    let label = if words.is_empty() { protection::host_of(&uri) } else { words };
                    let items = web::link_items(&uri, &label);
                    let start = WinRequest::DragStart { window: *window, label, items };
                    let _ = self.server.borrow_mut().send(&ClientMsg::Window(start));
                }
                Change::Crashed(_, memory) => {
                    if memory {
                        out.push((program, WebEvent::OverMemory { view }));
                    }
                    // Its history lives here, not in the ended process.
                    let state = v.web.saved_state();
                    if state.len() <= web::MAX_STATE {
                        out.extend(
                            web::state_parts(&state).into_iter().map(|(part, more)| {
                                (program, WebEvent::SavedState { view, part: part.to_vec(), more })
                            }),
                        );
                    }
                    out.push((program, WebEvent::Crashed { view }))
                }
                Change::LoadFailed(_, uri, message) => {
                    v.web.step_failed();
                    out.push((program, WebEvent::LoadFailed { view, uri, message }))
                }
                Change::OpenLink(_, uri, behind) => {
                    if let Some(t) = v.trail.filter(|_| v.trails) {
                        self.children.retain(|(_, _, at)| at.elapsed() < Duration::from_secs(30));
                        if self.children.len() < 32 {
                            self.children.push((uri.clone(), t, Instant::now()));
                        }
                    }
                    out.push((program, WebEvent::NewViewRequested { view, uri, user: true, behind }))
                }
                Change::NewView(_, uri, user) => {
                    if let Some(t) = v.trail.filter(|_| v.trails) {
                        self.children.retain(|(_, _, at)| at.elapsed() < Duration::from_secs(30));
                        if self.children.len() < 32 {
                            self.children.push((uri.clone(), t, Instant::now()));
                        }
                    }
                    out.push((program, WebEvent::NewViewRequested { view, uri, user, behind: false }))
                }
                Change::CloseRequested(_) => out.push((program, WebEvent::CloseRequested { view })),
                Change::TlsError(_, uri, cert, problems) => {
                    let host = protection::host_of(&uri);
                    let info = cert.info();
                    v.refused = Some((uri.clone(), host.clone(), cert, v.web.under_way()));
                    out.push((
                        program,
                        WebEvent::CertificateError {
                            view,
                            uri,
                            host,
                            problems,
                            subject: info.subject,
                            issuer: info.issuer,
                            not_after: info.not_after,
                            fingerprint: info.fingerprint,
                        },
                    ));
                }
                Change::ContextMenu(_, hit) => {
                    let (x, y) = v.web.pointer();
                    out.push((
                        program,
                        WebEvent::ContextMenu {
                            view,
                            x,
                            y,
                            link: hit.link,
                            image: hit.image,
                            media: hit.media,
                            editable: hit.editable,
                            selection: hit.selection,
                            frame: hit.frame,
                            frame_title: hit.frame_title,
                            selected: hit.selected,
                        },
                    ));
                }
                Change::SelectList(_, menu, (x, y, width, height), items) => {
                    // A list still open is closed first (the page opened another).
                    v.menu = Some(menu);
                    out.push((program, WebEvent::SelectList { view, x, y, width, height, items }));
                }
                Change::Permission(_, request, kind) => {
                    // The page that asks, never one that is only coming.
                    let uri = v.web.page_uri();
                    let site = protection::permission_key(&uri);
                    // Answered before for this origin: the same answer, not asked again.
                    if !site.is_empty()
                        && let Some(&allow) = self.guard.settings.permissions.get(&(site.clone(), kind.clone()))
                    {
                        request.answer(allow);
                        continue;
                    }
                    v.next_ask = v.next_ask.wrapping_add(1).max(1);
                    let ask = v.next_ask;
                    v.asks.insert(ask, Ask::Permission(request, kind.clone(), site));
                    let origin = vergence_web::page::origin(&uri);
                    out.push((program, WebEvent::PermissionRequested { view, ask, kind, origin }));
                }
                Change::Dialog(_, dialog) => {
                    v.next_ask = v.next_ask.wrapping_add(1).max(1);
                    let ask = v.next_ask;
                    let (kind, message, text) = (dialog.kind, dialog.message.clone(), dialog.text.clone());
                    v.asks.insert(ask, Ask::Dialog(dialog));
                    out.push((program, WebEvent::ScriptDialog { view, ask, kind, message, text }));
                }
                Change::Found(_, matches) => out.push((program, WebEvent::Found { view, matches })),
                Change::Download(d) => {
                    // Above every number in the list (those kept from before
                    // this start too): a download's number is its own there.
                    self.next_download = self.next_download.max(self.list.top()).wrapping_add(1).max(1);
                    let number = self.next_download;
                    // One the program asked for bears its mark, and is named
                    // as it asked (all an older program knows it by).
                    let (uri, mark) = d.asked.clone().unwrap_or_else(|| (d.uri(), 0));
                    let name = d.name.clone();
                    out.push((program, WebEvent::Download { view, download: number, uri, name, mark }));
                    let (id, url, page) = (d.id(), d.uri(), v.web.uri());
                    self.downloads.insert(id, Saving { url, page, ..Saving::new(number, program, d) });
                }
                Change::DownloadFailed(_, mark, error) => {
                    out.push((program, WebEvent::DownloadFailed { view, mark, error }))
                }
                Change::DownloadProgress(..) | Change::DownloadDone(..) | Change::WatchText(..) => {}
            }
        }
        for (id, urls) in collapse {
            if let Some(v) = self.views.values().find(|v| v.web.id() == id) {
                v.web.run_isolated(&protection::collapse_script(&urls));
            }
        }
        for (id, text) in watch_texts {
            self.watch_text(id, text);
        }
        for (id, uri) in reached {
            if let Some(w) = self.views.iter().find(|(_, v)| v.web.id() == id).map(|(w, _)| *w) {
                self.reached(w, &uri);
            }
        }
        for (t, uri, title) in titled {
            self.trails_changed |= self.trails.title(t, &uri, &title);
        }
        if !blocked_on.is_empty() {
            let today = report::today();
            for host in blocked_on {
                let site = self.site_for(&host);
                self.guard.report.add(today, &site, 1);
            }
            self.guard.report_changed = true;
        }
        for (program, view) in counted {
            if let Some(v) = self.views.values().find(|v| v.program == program && v.number == view) {
                out.push((program, WebEvent::Blocked { view, count: v.blocked }));
            }
        }
        for (program, view) in reported {
            if let Some(v) = self.views.values().find(|v| v.program == program && v.number == view) {
                // Those most blocked first.
                let mut blocked = v.blocked_hosts.clone();
                blocked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                out.push((program, WebEvent::PageReport { view, blocked, left_out: v.left_out.clone() }));
            }
        }
        if looked {
            out.extend(self.look_waits());
        }
        for (program, e) in out {
            self.send(program, &e);
        }
        for id in moved {
            if let Some((w, uri)) = self.views.iter().find(|(_, v)| v.web.id() == id).map(|(w, v)| (*w, v.web.uri())) {
                self.moved_host(w, protection::host_of(&uri));
                self.apply(w);
            }
        }
    }
}

/// The window a server event is for (None: one that names no window).
fn window_of_event(ev: &WinEvent) -> Option<u32> {
    Some(match ev {
        WinEvent::Configure { window, .. }
        | WinEvent::Frame { window, .. }
        | WinEvent::Close { window }
        | WinEvent::PointerEnter { window, .. }
        | WinEvent::PointerLeave { window, .. }
        | WinEvent::PointerMotion { window, .. }
        | WinEvent::PointerButton { window, .. }
        | WinEvent::PointerAxis { window, .. }
        | WinEvent::KeyboardEnter { window, .. }
        | WinEvent::KeyboardLeave { window, .. }
        | WinEvent::Key { window, .. }
        | WinEvent::Hand { window, .. }
        | WinEvent::Gesture { window, .. } => *window,
        _ => return None,
    })
}

unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

/// The service's socket, if this process is the one: a lock beside it decides
/// (two programs may start the service at once), then a socket left by one
/// that went away is replaced.
fn listen() -> Result<(UnixListener, std::fs::File), String> {
    let path = web::socket_path().ok_or("no XDG_RUNTIME_DIR")?;
    let lock_path = path.with_extension("lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    let _ = std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o600));
    // SAFETY: flock on a descriptor we own.
    if unsafe { flock(lock.as_raw_fd(), LOCK_EX | LOCK_NB) } != 0 {
        return Err("another vergence-web runs".into());
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    Ok((listener, lock))
}

/// Reads what a program sent; false: it hung up or broke the protocol. What
/// it sent before it hung up is done all the same: closing its window at once
/// after a change does not lose the change.
fn read_program(service: &Rc<RefCell<Service>>, program: u64) -> bool {
    let mut requests = Vec::new();
    let mut gone = false;
    {
        let mut s = service.borrow_mut();
        let Some(p) = s.programs.get_mut(&program) else { return false };
        // At most a megabyte a turn (the rest waits for the next): a program
        // that keeps writing cannot hold every page's events back.
        let mut buf = [0u8; 16384];
        for _ in 0..64 {
            match (&p.stream).read(&mut buf) {
                Ok(0) => {
                    gone = true;
                    break;
                }
                Ok(n) => p.reader.push(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    gone = true;
                    break;
                }
            }
        }
        loop {
            match p.reader.next_frame() {
                Ok(Some(f)) => match WebRequest::decode(&f) {
                    Ok(r) => requests.push(r),
                    Err(_) => return false,
                },
                Ok(None) => break,
                Err(_) => return false,
            }
        }
    }
    for r in requests {
        vergence_web::debug(&format!("request {r:?}"));
        if !service.borrow_mut().request(program, r) {
            return false;
        }
    }
    !gone
}

/// Every message read from the server and not yet handled; false if the
/// connection broke (the service ends).
fn drain(service: &Rc<RefCell<Service>>, server: &Rc<RefCell<Client>>) -> bool {
    loop {
        // The connection's borrow ends with this statement.
        let m = server.borrow_mut().try_event();
        match m {
            Ok(Some(m)) => service.borrow_mut().server_event(m),
            Ok(None) => return true,
            Err(_) => {
                eprintln!("vergence-web: lost the server");
                vergence_web::quit();
                return false;
            }
        }
    }
}

/// The server's clipboard for WPE's (vergence_web::clipboard).
struct ServerClipboard {
    server: Rc<RefCell<Client>>,
    service: Rc<RefCell<Service>>,
}

impl vergence_web::clipboard::Backend for ServerClipboard {
    /// Asked of the server and waited for (WPE reads at once); what came in
    /// meanwhile is handled from GLib's next turn.
    fn read(&mut self, format: &str) -> Option<Vec<u8>> {
        if vergence_protocol::window::own_kind(format) {
            return None;
        }
        let reply = {
            let mut c = self.server.try_borrow_mut().ok()?;
            c.request(|serial| ClientMsg::Window(WinRequest::Paste { serial, kind: format.into() })).ok()?
        };
        let (service, server) = (self.service.clone(), self.server.clone());
        vergence_web::every(
            1,
            Box::new(move || {
                drain(&service, &server);
                false
            }),
        );
        let ServerMsg::Window(WinEvent::ClipboardData { fd, .. }) = reply else { return None };
        read_pipe(fd)
    }

    fn offer(&mut self, mut formats: Vec<String>) {
        formats.retain(|k| !vergence_protocol::window::own_kind(k));
        if formats.is_empty() {
            return;
        }
        let input_serial = vergence_web::host::last_input_serial();
        if let Ok(mut c) = self.server.try_borrow_mut() {
            let _ = c.send(&ClientMsg::Window(WinRequest::Copy { input_serial, kinds: formats }));
        }
    }
}

/// All a pipe holds, up to 16 MiB, giving up after 2 s of nothing.
fn read_pipe(fd: vergence_protocol::window::Fd) -> Option<Vec<u8>> {
    use std::io::Read;
    let own = std::sync::Arc::try_unwrap(fd.0).ok()?;
    let mut f = std::fs::File::from(own);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        let raw = f.as_raw_fd();
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() || !sock::poll_readable(&[Some(raw)], Some(wait)).ok()?.first().copied().unwrap_or(false) {
            return None;
        }
        match f.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > 16 << 20 {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Ends the service before it served: said, and its socket taken away.
fn fail(e: String) -> ! {
    eprintln!("vergence-web: {e}");
    if let Some(p) = web::socket_path() {
        let _ = std::fs::remove_file(p);
    }
    std::process::exit(1);
}

/// A fingerprint of the scriptlet groups (FNV-1a over their sites and calls):
/// whether they changed, not a guard against anyone.
/// This program's file as it was at start, to tell when an install puts
/// another in its place.
struct OwnFile {
    path: Option<std::path::PathBuf>,
    id: Option<(u64, u64, i64)>,
}

impl OwnFile {
    fn now() -> OwnFile {
        let path = std::env::current_exe().ok();
        let id = path.as_deref().and_then(OwnFile::id_of);
        OwnFile { path, id }
    }

    fn id_of(p: &std::path::Path) -> Option<(u64, u64, i64)> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino(), m.mtime()))
    }

    /// Whether another file is at our path now (one removed and not put back
    /// is not: nothing new to hand over to).
    fn replaced(&self) -> bool {
        match (&self.path, self.id) {
            (Some(p), Some(id)) => OwnFile::id_of(p).is_some_and(|now| now != id),
            _ => false,
        }
    }
}

fn scriptlets_digest(groups: &[vergence_filter::scriptlet::Group]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |s: &str| {
        for b in s.bytes().chain(std::iter::once(0)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    for g in groups {
        g.allow.iter().for_each(|s| eat(s));
        eat("|");
        g.block.iter().for_each(|s| eat(s));
        eat("|");
        for (n, args) in &g.calls {
            eat(n);
            args.iter().for_each(|a| eat(a));
        }
        eat("#");
    }
    h.max(1)
}

/// The screen pages are told they are on: the monitors' first at the
/// desktop's origin (where windows open first), else the first; its size in
/// points, its scale; and the fastest monitor's refresh, since a page may be
/// on any (refresh.rs).
fn tell_screen(outputs: &[OutputInfo]) {
    let Some(o) = outputs.iter().find(|o| o.x == 0 && o.y == 0).or_else(|| outputs.first()) else { return };
    let running = |o: &OutputInfo| o.modes.get(o.mode as usize).map_or(0, |m| m.refresh_mhz as i32);
    let refresh = outputs.iter().map(running).max().unwrap_or(0);
    vergence_web::set_screen(o.x, o.y, o.width, o.height, o.scale, refresh, (0, 0));
}

/// The records at `pick` (indices into `records`, ascending), the rest dropped.
fn take(records: Vec<sitedata::Record>, pick: &[usize]) -> Vec<sitedata::Record> {
    records.into_iter().enumerate().filter(|(i, _)| pick.contains(i)).map(|(_, r)| r).collect()
}

/// Whether this is the first start of the service in this session (the
/// server's id for it, VERGENCE_SESSION), noting it: what is kept only until
/// the session ends is forgotten then. Without an id, never.
fn new_session(paths: &Paths) -> bool {
    let Ok(id) = std::env::var("VERGENCE_SESSION") else { return false };
    let Some(dir) = paths.lists.parent() else { return false };
    let file = dir.join("session");
    if std::fs::read_to_string(&file).is_ok_and(|t| t.trim() == id) {
        return false;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = protection::write_whole(&file, id.as_bytes());
    true
}

/// What WebKit's TLS (glib-networking over GnuTLS) offers a server: forward
/// secret key exchange and TLS 1.2 and 1.3 only, as browsers have offered for
/// years. GnuTLS's own default still offers TLS 1.0 and 1.1 and RSA key
/// exchange, a handshake no mainstream browser makes, and sites behind bot
/// screening (eBay) refuse it as a robot's.
const TLS_PRIORITY: &str = "PFS:-VERS-TLS1.0:-VERS-TLS1.1:-VERS-DTLS-ALL:-DHE-RSA:-DHE-DSS";

/// GStreamer elements the web process must never pick for a page's media on
/// its own: both parse XML with the system's libxml2 (the copy carried inside
/// our WebKit doesn't reach them), and no page needs them. Smooth Streaming
/// manifests went out with Silverlight; SVG is drawn by WebKit, never decoded
/// as video. WebKit already does the same for its DASH and HLS demuxers
/// (sites fall back to Media Source).
const GST_DEMOTED: &str = "mssdemux:NONE,rsvgdec:NONE";

/// GST_PLUGIN_FEATURE_RANK for the web processes: ours first, so a person's
/// own entries, read later, still win.
fn gst_feature_rank(theirs: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
    let mut value = std::ffi::OsString::from(GST_DEMOTED);
    if let Some(theirs) = theirs.filter(|t| !t.is_empty()) {
        value.push(",");
        value.push(theirs);
    }
    value
}

/// A download is the person's file, not Navigate's data: it has the modes their
/// session would give it (the service's own umask is owner-only), and is
/// marked as from the web: the desktop asks before running anything that comes
/// of it, saying where it came from.
fn make_theirs(at: &Path, url: &str, page: &str) {
    if !std::fs::symlink_metadata(at).is_ok_and(|m| m.is_file()) {
        return;
    }
    let mode = 0o666 & !SESSION_UMASK.load(Relaxed);
    let _ = std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode));
    // A blob: or data: address names nothing; the page does.
    let named = !url.starts_with("blob:") && !url.starts_with("data:");
    let mark = vergence_types::origin::Mark {
        url: if named { url } else { page }.to_string(),
        referrer: page.to_string(),
        when: vergence_types::origin::now(),
        by: "navigate".into(),
    };
    if let Err(e) = vergence_types::origin::write(at, &mark) {
        eprintln!("vergence-web: the download's origin was not kept ({e})");
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The folder `path` is in, by its name for people.
fn folder_name(path: &Path) -> String {
    let dir = path.parent().unwrap_or(Path::new("/"));
    match std::env::var_os("HOME") {
        Some(home) if dir == Path::new(&home) => "Home".into(),
        _ => file_name(dir),
    }
}

/// "From example.org to Downloads": never the whole address, which may hold
/// what is nobody else's to read.
fn way_of(url: &str, page: &str, to: &Path) -> String {
    let host = [url, page].map(protection::host_of).into_iter().find(|h| !h.is_empty());
    format!("From {} to {}", host.unwrap_or_else(|| "the page".into()), folder_name(to))
}

/// `s` saved where it is to go, or kept in `coming` on its way to a drive
/// people pull out, if the desktop's list has it (`told`).
fn set_off(s: &mut Saving, told: bool, coming: Option<PathBuf>) {
    if told {
        s.drive = landing::drive_of(&s.to);
        let holds = s.drive.is_some();
        s.held = coming.filter(|_| holds).and_then(|dir| landing::place(&dir, s.number, s.download.length()));
    }
    s.download.save(&s.held.as_ref().unwrap_or(&s.to).to_string_lossy());
}

/// The umask the service was started with (downloads get its modes).
static SESSION_UMASK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0o022);

unsafe extern "C" {
    fn umask(mask: u32) -> u32;
    fn getuid() -> u32;
}

/// WebKit's own folders under the person's home, owner-only: it makes them
/// with the session's umask (group-writable, world-readable on many systems),
/// and they hold every site's storage.
fn tighten(dirs: &[std::path::PathBuf]) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // SAFETY: getuid takes nothing and cannot fail.
    let me = unsafe { getuid() };
    for d in dirs {
        // Its own folder only, never followed through a link.
        if let Ok(m) = std::fs::symlink_metadata(d)
            && m.is_dir()
            && m.uid() == me
            && m.mode() & 0o077 != 0
        {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
    }
}

fn main() {
    // For installers: whether this machine's WebKit can run the web service.
    if std::env::args().nth(1).as_deref() == Some("--check-webkit") {
        match vergence_web::webkit_check() {
            Ok(()) => {
                println!("WebKit: every call found");
                std::process::exit(0);
            }
            Err(why) => {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
    }
    // Everything this service and WebKit make is the person's alone (the
    // socket from the moment it is bound, site data, cookies).
    // SAFETY: umask takes a mask and cannot fail.
    let session = unsafe { umask(0o077) };
    SESSION_UMASK.store(session, std::sync::atomic::Ordering::Relaxed);
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        tighten(&[home.join(".local/share/wpe"), home.join(".cache/wpe"), home.join(".local/share/vergence/web")]);
    }
    // Before GLib's TLS is first used (WebKit's network process inherits it);
    // a person's own setting is left alone.
    if std::env::var_os("G_TLS_GNUTLS_PRIORITY").is_none() {
        // SAFETY: at the very start, before any thread is made.
        unsafe { std::env::set_var("G_TLS_GNUTLS_PRIORITY", TLS_PRIORITY) };
    }
    // Likewise before GStreamer starts (in the web process, which inherits it).
    let rank = gst_feature_rank(std::env::var_os("GST_PLUGIN_FEATURE_RANK").as_deref());
    // SAFETY: at the very start, before any thread is made.
    unsafe { std::env::set_var("GST_PLUGIN_FEATURE_RANK", rank) };
    let (listener, _lock) = match listen() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("vergence-web: {e}");
            std::process::exit(if e.starts_with("another") { 0 } else { 1 });
        }
    };
    // The one service now: what the last one was writing when it was ended.
    if let Some(p) = Paths::home() {
        p.remove_unfinished();
        landing::clear_left(&p.coming);
    }
    let socket = web::socket_path();
    let server = match Client::connect("vergence-web") {
        Ok(c) => Rc::new(RefCell::new(c)),
        Err(e) => fail(format!("no Vergence session: {e:?}")),
    };
    let platform = match Platform::new() {
        Ok(p) => p,
        Err(e) => fail(e),
    };
    // The monitors, now and as they change: the screen pages are told.
    if let Ok(ServerMsg::Outputs { outputs, .. }) =
        server.borrow_mut().request(|serial| ClientMsg::GetOutputs { serial })
    {
        tell_screen(&outputs);
    }
    let _ = server.borrow_mut().request(|serial| ClientMsg::Subscribe { serial, topic: Topic::Outputs });
    eprintln!(
        "vergence-web: serving, drawing on the {}",
        if vergence_web::on_gpu() { "GPU (dmabuf)" } else { "processor (shared memory)" }
    );
    let linger =
        Duration::from_secs(std::env::var("VERGENCE_WEB_LINGER").ok().and_then(|v| v.parse().ok()).unwrap_or(30));
    let service = Rc::new(RefCell::new(Service {
        platform,
        server: server.clone(),
        programs: HashMap::new(),
        views: HashMap::new(),
        joining: HashMap::new(),
        downloads: HashMap::new(),
        landings: Vec::new(),
        landings_watched: false,
        offers: HashMap::new(),
        fetches: HashMap::new(),
        list: Paths::home().map(|p| vergence_web::downloads::List::load(&p.downloads)).unwrap_or_default(),
        list_kept: None,
        list_told: Instant::now(),
        next_download: 0,
        no_inset_said: false,
        next_program: 0,
        next_window: 0,
        idle_since: None,
        guard: {
            let paths = Paths::home();
            let settings = paths.as_ref().map(|p| Settings::load(&p.settings)).unwrap_or_default();
            let store = paths.as_ref().and_then(|p| match Store::new(&p.store) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("vergence-web: Protection has no filter store: {e}");
                    None
                }
            });
            let mut report = paths.as_ref().map(|p| Report::load(&p.report)).unwrap_or_default();
            report.prune(report::today());
            Guard {
                paths,
                settings,
                state: ProtectionState::Ready,
                error: String::new(),
                lists: Vec::new(),
                mine: 0,
                missing: Vec::new(),
                store,
                filters: Vec::new(),
                scripts_from: 0,
                styles_from: String::new(),
                generic_from: String::new(),
                busy: false,
                again: None,
                report,
                report_changed: false,
                report_saved: Instant::now(),
            }
        },
        me: Weak::new(),
        repeat: KeyRepeat::default(),
        pressed_at: (0, Instant::now()),
        leaving: Vec::new(),
        silent: Default::default(),
        sitting: now_secs(),
        probing: Vec::new(),
        look_due: false,
        expiry_due: false,
        trails: Paths::home().map(|p| Trails::load(&p.trails)).unwrap_or_default(),
        trails_changed: false,
        closed_at: Vec::new(),
        trails_saved: Instant::now(),
        children: Vec::new(),
        bookmarks: Paths::home().map(|p| Bookmarks::load(&p.bookmarks)).unwrap_or_default(),
        certificates: Paths::home().map(|p| Accepteds::load(&p.certificates)).unwrap_or_default(),
        watches: Paths::home().map(|p| Watches::load(&p.watches)).unwrap_or_default(),
        watches_changed: false,
        watches_saved: Instant::now(),
        checks: Vec::new(),
        queue: Vec::new(),
        selecting: Vec::new(),
        unloading: Vec::new(),
    }));
    service.borrow_mut().me = Rc::downgrade(&service);
    protection::use_table(service.borrow().platform.table().is_some());
    // The table as last made, in place before the first page loads.
    service.borrow().publish_table();
    // The pages' players' pictures for the desktop's Now Playing.
    vergence_web::nowplaying::start();
    service.borrow().scriptlets_policy();
    // History older than it is kept for, gone before anyone asks for it.
    service.borrow_mut().forget_old_history();
    // The certificates accepted before, allowed again before any page loads.
    service.borrow().certificates.allow_all();
    // The scriptlets as last made: in place before the first page loads (the
    // lists take seconds to read again, and a page loaded meanwhile would
    // have none: its ads shown).
    {
        let mut s = service.borrow_mut();
        let kept = s.guard.paths.as_ref().and_then(|p| std::fs::read_to_string(p.lists.join("scriptlets")).ok());
        if let Some(text) = kept {
            let groups = vergence_filter::scriptlet::from_text(&text);
            s.guard.scripts_from = scriptlets_digest(&groups);
            vergence_web::scriptlets::set_groups(groups);
        }
        let kept = s.guard.paths.as_ref().and_then(|p| std::fs::read_to_string(p.lists.join("styles")).ok());
        if let Some(text) = kept {
            let styles = vergence_filter::styles::from_text(&text);
            s.guard.styles_from = vergence_filter::styles::to_text(&styles);
            vergence_web::scriptlets::set_styles(styles);
        }
        let kept = s.guard.paths.as_ref().and_then(|p| std::fs::read_to_string(p.lists.join("generic")).ok());
        if let Some(text) = kept {
            let generic = vergence_filter::generic::from_text(&text);
            s.guard.generic_from = vergence_filter::generic::to_text(&generic);
            vergence_web::scriptlets::set_generic(generic);
        }
    }
    // Cookies: tracking prevention with Protection; with no pages open yet,
    // what should not have outlived the last session (or this service) goes.
    {
        let s = service.borrow();
        // Cookies on disk (they lived in memory only), before any page.
        if let Some(p) = &s.guard.paths {
            sitedata::keep_cookies(&p.cookies);
        }
        sitedata::set_tracking_prevention(s.guard.settings.on);
        // The toolbar's sites looked up now: the first visit of the day
        // starts with their addresses known.
        for host in s.bookmarks.toolbar_hosts(MAX_PREFETCH) {
            vergence_web::prefetch_dns(&host);
        }
        let fresh = s.guard.paths.as_ref().is_some_and(new_session);
        let me = Rc::downgrade(&service);
        sitedata::fetch(move |records| {
            let Some(s) = me.upgrade() else { return };
            let names: Vec<String> = records.iter().map(|r| r.name.clone()).collect();
            let pick = s.borrow().guard.settings.forget_at_start(&names, fresh);
            sitedata::remove(take(records, &pick));
        });
    }
    // Autoplay with sound only where the person allowed it, asked as each page loads.
    vergence_web::page::set_autoplay_sites(service.borrow().guard.settings.autoplay.iter().cloned().collect());
    // Sites whose last page went away: forgotten after the grace, if so set.
    {
        let service = service.clone();
        vergence_web::every(
            5000,
            Box::new(move || {
                let mut s = service.borrow_mut();
                s.forget_left();
                s.save_report(false);
                s.save_trails(false);
                s.save_watches(false);
                true
            }),
        );
    }
    // Protection on: its filters from WebKit's store (the lists fetched only
    // if due), and looked at again every hour.
    if service.borrow().guard.settings.on {
        service.borrow_mut().start_refresh(false);
    }
    {
        let service = service.clone();
        vergence_web::every(
            3600 * 1000,
            Box::new(move || {
                let mut s = service.borrow_mut();
                if s.guard.settings.on {
                    s.start_refresh(false);
                }
                true
            }),
        );
    }

    // What WebKit says changed.
    {
        let service = service.clone();
        vergence_web::on_changes(Box::new(move |c| service.borrow_mut().changes(c)));
    }

    // The clipboard between pages and other programs: the server's.
    vergence_web::clipboard::set_backend(Box::new(ServerClipboard {
        server: server.clone(),
        service: service.clone(),
    }));

    // The server: its events for our regions' windows.
    {
        let service = service.clone();
        let fd = server.borrow().raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |ok| {
                let alive = ok && matches!(server.borrow_mut().read_ready(), Ok(true));
                if !drain(&service, &server) {
                    return false;
                }
                if !alive {
                    eprintln!("vergence-web: the session ended");
                    vergence_web::quit();
                }
                alive
            }),
        );
    }

    // Programs connecting.
    {
        let service = service.clone();
        let fd = listener.as_raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |ok| {
                if !ok {
                    return false;
                }
                let Ok((stream, _)) = listener.accept() else { return true };
                // Owner-only socket, and the peer checked as every socket's is.
                if !sock::same_user(&stream) {
                    return true;
                }
                if stream.set_nonblocking(true).is_err() {
                    return true;
                }
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let program = {
                    let mut s = service.borrow_mut();
                    s.next_program += 1;
                    let id = s.next_program;
                    let pfd = stream.as_raw_fd();
                    s.programs.insert(
                        id,
                        Program {
                            pid: vergence_protocol::sock::peer_pid(&stream),
                            lists: false,
                            stream,
                            reader: FrameReader::new(),
                            app_id: String::new(),
                            welcomed: false,
                            version: 0,
                        },
                    );
                    (id, pfd)
                };
                let (id, pfd) = program;
                let service = service.clone();
                vergence_web::watch(
                    pfd,
                    Box::new(move |ok| {
                        if ok && read_program(&service, id) {
                            return true;
                        }
                        service.borrow_mut().drop_program(id);
                        false
                    }),
                );
                true
            }),
        );
    }

    // Watched pages read when due.
    {
        let service = service.clone();
        vergence_web::every(
            1000,
            Box::new(move || {
                service.borrow_mut().run_checks();
                true
            }),
        );
    }
    // Gone a while after the last view and program.
    {
        let service = service.clone();
        let program = OwnFile::now();
        let (mut outdated, mut ticks, mut last_held) = (false, 0u32, (0, 0, 0, false, 0, 0));
        vergence_web::every(
            1000,
            Box::new(move || {
                let mut s = service.borrow_mut();
                // An install replaced our program: once nothing is open the
                // next program starts the new one, without the linger.
                if !outdated && ticks.is_multiple_of(5) && program.replaced() {
                    outdated = true;
                    vergence_web::debug("this program was replaced (an install): ending once nothing is open");
                }
                ticks = ticks.wrapping_add(1);
                let held = (
                    s.programs.len(),
                    s.views.len(),
                    s.downloads.len() + s.landings.len() + s.offers.len() + s.fetches.len(),
                    s.guard.busy,
                    s.leaving.len(),
                    s.checks.len(),
                );
                if held != (0, 0, 0, false, 0, 0) {
                    if held != last_held {
                        vergence_web::debug(&format!(
                            "held by {} programs, {} views, {} downloads, refresh {}, {} leaving, {} checks",
                            held.0, held.1, held.2, held.3, held.4, held.5
                        ));
                        last_held = held;
                    }
                    s.idle_since = None;
                    return true;
                }
                last_held = held;
                let since = *s.idle_since.get_or_insert_with(Instant::now);
                if outdated || since.elapsed() >= linger {
                    vergence_web::quit();
                    return false;
                }
                true
            }),
        );
    }

    vergence_web::run_loop();
    service.borrow_mut().save_report(true);
    service.borrow_mut().save_trails(true);
    service.borrow_mut().save_watches(true);
    // Views first (WebKit's), then the socket; the lock goes with the process.
    service.borrow_mut().views.clear();
    if let Some(p) = &socket {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gst_feature_rank_keeps_a_persons_own_entries_last() {
        assert_eq!(gst_feature_rank(None), GST_DEMOTED);
        assert_eq!(gst_feature_rank(Some("".as_ref())), GST_DEMOTED);
        assert_eq!(gst_feature_rank(Some("rsvgdec:PRIMARY".as_ref())), "mssdemux:NONE,rsvgdec:NONE,rsvgdec:PRIMARY");
    }
}
