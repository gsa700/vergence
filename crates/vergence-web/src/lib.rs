//! vergence-web: WPE WebKit behind a platform of our own on Vergence's
//! protocol (web milestone 1).
//!
//! Milestone 1 shows one page in a plain window (`vergence-web-view`);
//! milestone 2 makes it the session's web service (`vergence-web`,
//! bin/vergence-web.rs): web views inside other programs' windows, over the
//! engine-neutral web protocol (vergence_protocol::web). Nothing here names
//! WebKit to the window code but this crate.
//!
//! Start reading: platform.rs (our WPE display, view and toplevel), then
//! ffi.rs (the calls into WebKit), then bin/vergence-web.rs (the service)
//! and bin/vergence-web-view.rs (one page in a window).
//!
//! Rule: WebKit is loaded at run time, never linked (ffi.rs); every call
//! into it happens on the thread that runs GLib's main loop.

pub mod bookmarks;
pub mod certs;
pub mod clipboard;
pub mod color;
pub mod downloads;
mod ffi;
pub mod filters;
pub mod host;
pub mod landing;
mod loads;
pub mod memory;
pub mod nowplaying;
pub mod page;
pub mod places;
mod platform;
pub mod protection;
mod refresh;
pub mod repeat;
pub mod report;
pub mod scriptlets;
pub mod sitedata;
pub mod trails;
pub mod waiting;
pub mod watches;

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint};

pub use ffi::LIB_NAME;
use ffi::{GPointer, wpe_enum};
use platform::lib;
pub use platform::{
    Frame, GpuFrame, Host, Platform, debug, debugging, on_gpu, prefetch_dns, set_pages_dark, set_screen,
    smooth_scrolling,
};

/// One web view and its WPE view.
pub struct WebView {
    web: GPointer,
    view: GPointer,
    /// The keyboard's modifiers, as WPE counts them.
    modifiers: u32,
    pointer: (f64, f64),
    /// What Find looks for now (empty: not finding).
    find_text: String,
    /// The size (points) and scale last configured.
    size: (f64, f64, f64),
    /// A trail resumed in it: the entry of its history the trail's page was
    /// loaded in (null: none), where Back goes to the page that led there
    /// (`behind`, its address) in place of the view's own history, and
    /// Forward along the pages stepped back from (`ahead`). `step`: a
    /// resume or step is under way, its entry not known yet.
    /// `floor_uri`: the floor's page as the trail has it (it may have moved,
    /// or been renamed by its own script).
    floor: GPointer,
    floor_uri: String,
    step: Option<Step>,
    behind: Option<String>,
    ahead: Vec<String>,
    /// Entries just before `floor` that are pages of the trail stepped away
    /// from (a step that had to add an entry): Back passes over them.
    over: i32,
    /// Pages of the trail to go back through once the view is at `floor`
    /// again (one of them chosen from further on: [`WebView::go_to`]).
    then: Vec<String>,
    /// Entries to go forward by once at the last of the trail's pages ahead
    /// (one beyond them chosen: [`WebView::go_to`]); 0: none.
    then_on: i32,
}

/// A resume, or a step along a resumed trail, on its way.
#[derive(Debug, Clone)]
pub struct Step {
    uri: String,
    /// What is ahead from there.
    ahead: Vec<String>,
    /// A trail resumed, not a step along one.
    resume: bool,
    /// The entry of the view's history it began at.
    from: GPointer,
    /// The address it leaves, if it leads to another place in that page.
    leaves: Option<String>,
    began: std::time::Instant,
    /// Its page could not load: WebKit's page saying so takes its place.
    failed: bool,
}

/// How long a step's load may take to begin with nothing loading in the view;
/// past it, one that never will no longer holds Back and Forward up.
const STEP_BEGINS: std::time::Duration = std::time::Duration::from_secs(2);

thread_local! {
    /// When a person last pressed a button in each view (by its id): what a
    /// page's script cannot make (WebKit marks a middle click as no gesture).
    static PRESSED: std::cell::RefCell<std::collections::HashMap<usize, std::time::Instant>> =
        Default::default();
}

fn pressed_now(web: usize) {
    PRESSED.with(|p| {
        let mut p = p.borrow_mut();
        p.retain(|_, at| at.elapsed() < std::time::Duration::from_secs(5));
        p.insert(web, std::time::Instant::now());
    });
}

/// A person pressed a pointer button in view `web` within the last second.
pub(crate) fn pressed_lately(web: usize) -> bool {
    PRESSED.with(|p| p.borrow().get(&web).is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)))
}

/// `s` cut to at most `max` bytes, on a character's edge (text from pages
/// kept or told: titles, addresses, a dialog's message).
pub fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// A pointer button in Vergence's terms (evdev's BTN_LEFT, BTN_RIGHT,
/// BTN_MIDDLE) as WPE numbers them (GDK's: 1 primary, 2 middle, 3 secondary).
pub fn wpe_button(evdev: u32) -> Option<u32> {
    match evdev {
        0x110 => Some(1),
        0x111 => Some(3),
        0x112 => Some(2),
        0x113 => Some(8),
        0x114 => Some(9),
        _ => None,
    }
}

/// xkb's modifier masks (Shift, Lock, Control, Mod1 = Alt, Mod4 = Super) as WPE's.
pub fn wpe_modifiers(xkb: u32) -> u32 {
    let mut m = 0;
    if xkb & 1 != 0 {
        m |= wpe_enum::MODIFIER_SHIFT;
    }
    if xkb & 2 != 0 {
        m |= wpe_enum::MODIFIER_CAPS_LOCK;
    }
    if xkb & 4 != 0 {
        m |= wpe_enum::MODIFIER_CONTROL;
    }
    if xkb & 8 != 0 {
        m |= wpe_enum::MODIFIER_ALT;
    }
    if xkb & 64 != 0 {
        m |= wpe_enum::MODIFIER_META;
    }
    m
}

/// A wheel's turn as WPE's scroll steps, so that one notch moves a page as far
/// as anything else in Vergence (WebKit may glide to where it leads:
/// `set_smooth`); down and right are negative, as WPE's Wayland platform sends
/// them. WebKit makes a step longer the longer the view is (`length`, the way
/// scrolled: its Scrollbar::pixelsPerLineStep), which is taken out again here.
pub fn wheel_steps(v120: i32, length: f64) -> f64 {
    let step = if length >= 1.0 { length.trunc().powf(2.0 / 3.0).trunc() } else { 40.0 };
    -(v120 as f64) / 120.0 * vergence_look::WHEEL_NOTCH as f64 / step
}

/// The size of a frame in pixels for a window of `w` by `h` points at `scale`.
pub fn pixels(w: f64, h: f64, scale: f64) -> (u32, u32) {
    ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32)
}

/// Something about a view changed, or its page asks something (gathered
/// from WebKit's signals and handed over together from GLib's idle time,
/// never from inside a call into WebKit, so whoever handles them may call
/// WebKit again). Views are named by [`WebView::id`].
pub enum Change {
    /// Its title, address, progress, history or security may have changed: ask it.
    State(usize),
    /// The link under the pointer (empty: none).
    Hover(usize, String),
    /// A link is being pulled out of the page: its address and its words.
    LinkDrag(usize, String, String),
    /// Its web process ended unasked.
    /// Its page process ended; whether WebKit ended it for holding more
    /// memory than a page may (memory.rs page_limits).
    Crashed(usize, bool),
    /// A new page began loading (what was mixed about the last is forgotten).
    LoadStarted(usize),
    /// The new page took the old one's place (its frames from now on).
    Committed(usize),
    /// The new page drew its first frame.
    Painted(usize),
    /// The view stepped along its trail (Back or Forward at a resumed
    /// trail's page): the page coming is the trail's, not a new errand.
    Stepped(usize),
    /// Some of the page came over plain HTTP.
    Mixed(usize),
    /// A page could not load: its address, why.
    LoadFailed(usize, String, String),
    /// The page asks for a new window: the address, whether a click asked.
    NewView(usize, String, bool),
    /// A link clicked with Ctrl or Shift held, or the middle button: its
    /// address, to open in a new view; whether behind (not Shift).
    OpenLink(usize, String, bool),
    /// The page asks to be closed.
    CloseRequested(usize),
    /// A right click, and what it is on.
    ContextMenu(usize, page::Hit),
    /// A page refused for its certificate: the address, the certificate,
    /// what is wrong with it (certs.rs's flags).
    TlsError(usize, String, certs::Cert, u32),
    /// A select list at a rectangle of the view, with its lines.
    SelectList(usize, page::OptionMenu, (f64, f64, f64, f64), Vec<vergence_protocol::web::SelectItem>),
    /// A permission asked for, and of what kind.
    Permission(usize, page::Permission, String),
    /// The page's own dialog.
    Dialog(usize, page::Dialog),
    /// Find's matches (0: none).
    Found(usize, u32),
    /// A content blocker blocked a load, at this address (our package's patch).
    Blocked(usize, String),
    /// Protection blocked the page itself, at this address (our extension,
    /// Protection milestone 4): the service shows why in its place.
    BlockedPage(usize, String),
    /// The page went fullscreen, or left it.
    Fullscreen(usize, bool),
    /// A video or sound could not play its source: the type the page gave
    /// for it, its address, and whether the engine plays that type (so the
    /// file is at fault).
    MediaUnsupported(usize, String, String, bool),
    /// What one of the page's frames plays changed: a video that is
    /// watched, and sound that is heard (the frame's own mark, said by our
    /// media watcher).
    Media(usize, String, bool, bool),
    /// Our watcher's words from a page (watches.rs): a selection's path and
    /// text, or a watched page's text.
    WatchText(usize, String),
    /// What the page-color script found once the page loaded (color.rs).
    PageColor(usize, String),
    /// The mouse's side button asked for back (true) or forward where the
    /// page's history goes no further.
    NoHistory(usize, bool),
    /// A resource of the page began loading (waiting.rs): WebKit's own
    /// number for it, its address, and whether it is sent as a form.
    ResourceBegan(usize, usize, String, bool),
    /// That resource ended, loaded or failed.
    ResourceEnded(usize, usize),
    /// The page's document is parsed (the page process extension's word).
    Parsed(usize),
    /// The page's load ended, well or not; whether its page never came, and
    /// no other load is asked for.
    LoadEnded(usize, bool),
    /// A request of the page was refused: its host is not answering.
    LeftOut(usize, String),
    /// A download waiting for a destination.
    Download(page::Download),
    /// One the program asked for that failed before it came to that: its
    /// mark, why.
    DownloadFailed(usize, u32, String),
    /// A download's progress, by [`page::Download::id`].
    DownloadProgress(usize, f64, Option<(u64, u64)>),
    /// A download ended: where it was saved (empty: not), why not.
    DownloadDone(usize, String, String),
}

type OnChanges = Box<dyn FnMut(Vec<Change>)>;

thread_local! {
    static CHANGES: RefCell<Vec<Change>> = const { RefCell::new(Vec::new()) };
    static ON_CHANGES: RefCell<Option<OnChanges>> = const { RefCell::new(None) };
    static FLUSH_QUEUED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Who hears [`Change`]s (one listener for the process).
pub fn on_changes(f: OnChanges) {
    ON_CHANGES.with(|c| *c.borrow_mut() = Some(f));
}

fn push_change(c: Change) {
    CHANGES.with(|q| {
        let mut q = q.borrow_mut();
        // Only the latest of what is asked again or replaces itself.
        let same = q.iter().position(|o| match (o, &c) {
            (Change::State(a), Change::State(b)) => a == b,
            (Change::Hover(a, _), Change::Hover(b, _)) => a == b,
            (Change::DownloadProgress(a, ..), Change::DownloadProgress(b, ..)) => a == b,
            _ => false,
        });
        match same {
            Some(_) if matches!(c, Change::State(_)) => {}
            Some(i) => q[i] = c,
            None => q.push(c),
        }
    });
    if !FLUSH_QUEUED.with(|f| f.replace(true)) {
        unsafe extern "C" fn flush(_: GPointer) -> ffi::Gboolean {
            FLUSH_QUEUED.with(|f| f.set(false));
            let changes = CHANGES.with(|q| std::mem::take(&mut *q.borrow_mut()));
            // Out of its cell while it runs, so it may close views (and their signals) freely.
            let f = ON_CHANGES.with(|c| c.borrow_mut().take());
            if let Some(mut f) = f {
                f(changes);
                ON_CHANGES.with(|c| {
                    let mut c = c.borrow_mut();
                    if c.is_none() {
                        *c = Some(f);
                    }
                });
            }
            0
        }
        // SAFETY: GLib's default context; the callback takes no data.
        unsafe { (lib().g_idle_add_full)(0, flush, std::ptr::null_mut(), None) };
    }
}

unsafe extern "C" fn on_notify(web: GPointer, _: GPointer, _: GPointer) {
    push_change(Change::State(web as usize));
}

/// The back-forward list changed: its view's history (`web`, the user data).
unsafe extern "C" fn on_history(_list: GPointer, _added: GPointer, _removed: GPointer, web: GPointer) {
    push_change(Change::State(web as usize));
}

/// WebKitWebProcessTerminationReason's WEBKIT_WEB_PROCESS_EXCEEDED_MEMORY_LIMIT.
const EXCEEDED_MEMORY_LIMIT: c_uint = 1;

unsafe extern "C" fn on_terminated(web: GPointer, reason: c_uint, _: GPointer) {
    push_change(Change::Crashed(web as usize, reason == EXCEEDED_MEMORY_LIMIT));
}

unsafe extern "C" fn on_mouse_target(web: GPointer, hit: GPointer, _modifiers: c_uint, _: GPointer) {
    let lib = lib();
    // SAFETY: the hit test result WebKit passes, alive for this call.
    let uri = unsafe {
        if hit.is_null() || (lib.webkit_hit_test_result_context_is_link)(hit) == 0 {
            String::new()
        } else {
            c_string((lib.webkit_hit_test_result_get_link_uri)(hit))
        }
    };
    push_change(Change::Hover(web as usize, uri));
}

/// A C string WebKit owns, copied (null: empty).
///
/// # Safety
/// `p` is null or a NUL-terminated string alive for this call.
unsafe fn c_string(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// Connects `handler` to `signal` of `object`, with `data` as its user data.
///
/// # Safety
/// `handler`'s C signature is the signal's, with the user data last.
unsafe fn connect(object: GPointer, signal: &str, handler: ffi::Callback, data: GPointer) {
    let s = CString::new(signal).expect("no NUL");
    // SAFETY: per the contract.
    unsafe { (lib().g_signal_connect_data)(object, s.as_ptr(), handler, data, std::ptr::null_mut(), 0) };
}

impl WebView {
    fn new(web: GPointer) -> WebView {
        // SAFETY: a WebKitWebView just made on our display; each handler has
        // its signal's signature (GObject's notify, WebKitWebView's
        // web-process-terminated and mouse-target-changed, the back-forward
        // list's changed); the list lives as long as the view.
        unsafe {
            connect(
                web,
                "notify",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(on_notify),
                std::ptr::null_mut(),
            );
            connect(
                web,
                "web-process-terminated",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, c_uint, GPointer), ffi::Callback>(on_terminated),
                std::ptr::null_mut(),
            );
            connect(
                web,
                "mouse-target-changed",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, c_uint, GPointer), ffi::Callback>(
                    on_mouse_target,
                ),
                std::ptr::null_mut(),
            );
            // History has no property of the view's to notify: its list says.
            connect(
                (lib().webkit_web_view_get_back_forward_list)(web),
                "changed",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer, GPointer), ffi::Callback>(
                    on_history,
                ),
                web,
            );
        }
        // SAFETY: as above.
        let view = unsafe { (lib().webkit_web_view_get_wpe_view)(web) };
        // SAFETY: as above.
        unsafe { page::connect_page(web) };
        WebView {
            web,
            view,
            modifiers: 0,
            pointer: (0.0, 0.0),
            find_text: String::new(),
            size: (0.0, 0.0, 1.0),
            floor: std::ptr::null_mut(),
            floor_uri: String::new(),
            step: None,
            over: 0,
            behind: None,
            ahead: Vec::new(),
            then: Vec::new(),
            then_on: 0,
        }
    }

    pub(crate) fn wpe_view(&self) -> GPointer {
        self.view
    }

    /// The number [`Change`]s name this view by.
    pub fn id(&self) -> usize {
        self.web as usize
    }

    /// The address to show: that of a load the program asked for from its
    /// start, of one the page started once its page is there (loads.rs).
    pub fn uri(&self) -> String {
        if crate::loads::coming(self.id()) == Some(false) { self.page_uri() } else { self.coming_uri() }
    }

    /// The address of the page that is there, whatever may be coming: who is
    /// asking, when a page asks for something.
    pub fn page_uri(&self) -> String {
        if crate::loads::coming(self.id()).is_none() || !self.progress().1 {
            return self.coming_uri();
        }
        let item = self.entry();
        if item.is_null() {
            return String::new();
        }
        // SAFETY: the view's own entry, its string read at once.
        unsafe { c_string((lib().webkit_back_forward_list_item_get_uri)(item)) }
    }

    /// The address being loaded, else the page's.
    pub fn coming_uri(&self) -> String {
        // SAFETY: the view's own string, read at once.
        unsafe { c_string((lib().webkit_web_view_get_uri)(self.web)) }
    }

    /// How far the page has loaded (0 to 1), and whether it still is.
    pub fn progress(&self) -> (f64, bool) {
        let lib = lib();
        // SAFETY: our view.
        unsafe {
            (
                (lib.webkit_web_view_get_estimated_load_progress)(self.web),
                (lib.webkit_web_view_is_loading)(self.web) != 0,
            )
        }
    }

    /// Whether the view's own history can go back and forward.
    fn own_history(&self) -> (bool, bool) {
        let lib = lib();
        // SAFETY: our view.
        unsafe {
            ((lib.webkit_web_view_can_go_back)(self.web) != 0, (lib.webkit_web_view_can_go_forward)(self.web) != 0)
        }
    }

    /// The entry of its history the view is at (compared, never read).
    fn entry(&self) -> GPointer {
        let lib = lib();
        // SAFETY: our view; its list lives as long as it does.
        unsafe {
            (lib.webkit_back_forward_list_get_current_item)((lib.webkit_web_view_get_back_forward_list)(self.web))
        }
    }

    /// At the entry a resumed trail's page is in, nothing under way.
    fn at_floor(&self) -> bool {
        self.step.is_none() && !self.floor.is_null() && self.entry() == self.floor
    }

    /// Whether Back and Forward can go anywhere: in the view's own history,
    /// or, at a resumed trail's page, along the trail.
    pub fn history(&self) -> (bool, bool) {
        let (back, forward) = self.own_history();
        if !self.at_floor() {
            return (back, forward);
        }
        let back = back && (self.over == 0 || !self.nth(-1 - self.over).is_null());
        (back || self.behind.is_some(), forward || !self.ahead.is_empty())
    }

    /// The entry of its history so many on from the one it is at (less than
    /// 0: back); null: none.
    fn nth(&self, n: i32) -> GPointer {
        let lib = lib();
        // SAFETY: our view; its list lives as long as it does.
        unsafe { (lib.webkit_back_forward_list_get_nth_item)((lib.webkit_web_view_get_back_forward_list)(self.web), n) }
    }

    /// The pages Back (or Forward) can reach, nearest first, at most `most`
    /// and one more (there are more, then); none while a step along the
    /// trail is under way. `trail`: the one its pages are on.
    pub fn places(&self, back: bool, trail: Option<&trails::Trail>, most: usize) -> Vec<places::Place> {
        if self.step.is_some() || !self.then.is_empty() {
            return Vec::new();
        }
        let title = |uri: &str| {
            let page = trail.and_then(|t| t.pages.iter().find(|p| p.uri == uri));
            page.map(|p| p.title.clone()).unwrap_or_default()
        };
        let mut floor = (back && self.at_floor()).then_some(0);
        let mut own = Vec::new();
        for n in 1..=most as i32 + 1 + self.over {
            let item = self.nth(if back { -n } else { n });
            if item.is_null() {
                break;
            }
            let lib = lib();
            // SAFETY: an item of the view's list, its strings read at once.
            let (uri, name) = unsafe {
                (
                    c_string((lib.webkit_back_forward_list_item_get_uri)(item)),
                    c_string((lib.webkit_back_forward_list_item_get_title)(item)),
                )
            };
            if back && !self.floor.is_null() && item == self.floor {
                floor = Some(n as usize);
            }
            // One only passed through may have gone before its title came.
            let named = if name.is_empty() { title(&uri) } else { name };
            own.push((uri, named));
        }
        let mut out = if back {
            let behind = trail.map(|t| t.led_to(&self.floor_uri, most + 1)).unwrap_or_default();
            places::back(own, floor, self.over as usize, behind)
        } else {
            let ahead = if self.at_floor() { self.ahead.as_slice() } else { &[] };
            places::forward(own, ahead.iter().rev().map(|u| (u.clone(), title(u))).collect())
        };
        out.truncate(most + 1);
        out
    }

    /// Which entry of its history the view is at, and its address: a list of
    /// places read at another is out of date.
    pub fn at(&self) -> (usize, String) {
        (self.entry() as usize, self.uri())
    }

    /// To one of [`WebView::places`], read just now.
    pub fn go_to(&mut self, to: &places::Reach) {
        if self.stepping() {
            return;
        }
        self.then.clear();
        let entry = match to {
            // Beyond the trail's pages ahead: through the last of them, as
            // Forward would go, or Back would miss those between.
            places::Reach::Entry(n) if *n > 0 && self.at_floor() && !self.ahead.is_empty() => {
                let last = self.ahead[0].clone();
                self.step(&last, Vec::new());
                self.then_on = *n;
                return;
            }
            places::Reach::Entry(n) => *n,
            places::Reach::Behind { floor: 0, through } => return self.step_through(through.clone()),
            places::Reach::Behind { floor, through } => {
                self.then = through.clone();
                -(*floor as i32)
            }
            places::Reach::Ahead(n) => {
                let mut left = self.ahead.clone();
                let over = left.split_off(left.len().saturating_sub(*n));
                if let Some(to) = over.first() {
                    self.step(to, left);
                }
                return;
            }
        };
        if !self.go_by(entry) {
            self.then.clear();
        }
    }

    /// To the entry so many on (less than 0: back); false: there is none.
    fn go_by(&self, n: i32) -> bool {
        let item = self.nth(n);
        if item.is_null() {
            return false;
        }
        crate::loads::asked(self.id());
        // SAFETY: our view and an item of its own list.
        unsafe { (lib().webkit_web_view_go_to_back_forward_list_item)(self.web, item) }
        true
    }

    /// Back along the trail through `through`, to the last of them: those
    /// passed are ahead, for Forward, as if each had been stepped to.
    fn step_through(&mut self, mut through: Vec<String>) {
        let Some(to) = through.pop() else { return };
        let mut ahead = self.ahead.clone();
        ahead.push(self.uri());
        ahead.append(&mut through);
        self.step(&to, ahead);
    }

    /// At the resumed trail's page again on the way to one behind it
    /// (`go_to`): on along the trail. Not while that page is still coming.
    pub fn go_on(&mut self) {
        if !self.then.is_empty() && self.at_floor() && !self.progress().1 {
            let through = std::mem::take(&mut self.then);
            self.step_through(through);
        }
    }

    /// Back: at a resumed trail's page, to the page of the trail that led
    /// there (the view's own history has only what was open before the
    /// trail was resumed); else in the view's own history.
    pub fn back(&mut self) {
        if self.stepping() {
            return;
        }
        if self.at_floor()
            && let Some(to) = self.behind.clone()
        {
            let mut ahead = self.ahead.clone();
            ahead.push(self.uri());
            self.step(&to, ahead);
            return;
        }
        if self.at_floor() && self.over > 0 {
            self.go_by(-1 - self.over);
            return;
        }
        crate::loads::asked(self.id());
        // SAFETY: our view.
        unsafe { (lib().webkit_web_view_go_back)(self.web) }
    }

    /// Forward: at a resumed trail's page, to the page stepped back from (it
    /// was passed last); else in the view's own history.
    pub fn forward(&mut self) {
        if self.stepping() {
            return;
        }
        if self.at_floor()
            && let Some((to, left)) = self.ahead.split_last()
        {
            let (to, left) = (to.clone(), left.to_vec());
            self.step(&to, left);
            return;
        }
        crate::loads::asked(self.id());
        // SAFETY: our view.
        unsafe { (lib().webkit_web_view_go_forward)(self.web) }
    }

    /// A trail resumed at its page `uri`: loaded, its entry where Back goes
    /// along the trail from then on.
    pub fn resume(&mut self, uri: &str) {
        self.begin_step(uri, Vec::new(), true);
        self.then.clear();
        self.then_on = 0;
        self.load_uri(uri);
    }

    /// A resume or step to `uri` begins, `ahead` what is ahead from there.
    fn begin_step(&mut self, uri: &str, ahead: Vec<String>, resume: bool) {
        self.step = Some(Step {
            uri: uri.to_string(),
            ahead,
            resume,
            from: self.entry(),
            leaves: Some(self.page_uri()).filter(|from| same_page(from, uri)),
            began: std::time::Instant::now(),
            failed: false,
        });
    }

    /// Whether a step is under way, for a new one to wait for. One left over
    /// (its load never began, and nothing told so) is ended here.
    fn stepping(&mut self) -> bool {
        if self.step.as_ref().is_some_and(|s| s.began.elapsed() >= STEP_BEGINS) && !self.progress().1 {
            self.step = None;
            self.came_to_nothing();
        }
        self.step.is_some()
    }

    /// The resume or step under way.
    pub fn under_way(&self) -> Option<Step> {
        self.step.clone()
    }

    /// A step refused begun again, now that its page may come (false: the
    /// view has gone elsewhere since).
    pub fn again(&mut self, s: Step) -> bool {
        if self.entry() != s.from {
            return false;
        }
        if s.resume {
            self.resume(&s.uri)
        } else {
            self.step(&s.uri, s.ahead)
        }
        true
    }

    /// A step to another place in the page shown is there: such a one loads
    /// nothing and only the address changes (to another than asked for, where
    /// the page renames its places), so no page is told to have come
    /// ([`WebView::committed`] is for the caller to call).
    pub fn moved(&self) -> bool {
        let Some((s, from)) = self.step.as_ref().and_then(|s| Some((s, s.leaves.as_ref()?))) else { return false };
        let at = self.uri();
        !self.progress().1 && (at == s.uri || at != *from && same_page(&at, &s.uri))
    }

    /// A step along the trail: `uri` takes the place of the entry the view
    /// is at (the page's own location.replace, in our world: a load would
    /// add an entry, and Back would then lead forward along the trail). A
    /// file no page from the web may go to: it is loaded, and the entry of
    /// the page left passed over from then on (`over`).
    fn step(&mut self, uri: &str, ahead: Vec<String>) {
        self.begin_step(uri, ahead, false);
        if uri.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("file://")) && !same_page(&self.page_uri(), uri) {
            self.load_uri(uri);
        } else {
            crate::loads::asked(self.id());
            self.run_isolated(&format!("location.replace({})", protection::js_string(uri)));
        }
        push_change(Change::Stepped(self.web as usize));
    }

    /// A page took the last one's place. After a resume or a step, the entry
    /// it is in is the trail's from now on; `behind` gives the address of the
    /// page that led to the one shown, asked while the view is at that entry.
    /// Gone on from it by other means, there is nothing ahead along the
    /// trail any more.
    pub fn committed(&mut self, behind: impl FnOnce(&str) -> Option<String>) {
        if let Some(s) = self.step.take() {
            self.floor = self.entry();
            self.floor_uri = s.uri;
            self.ahead = s.ahead;
            if s.resume {
                self.over = 0;
            } else if !s.from.is_null() && self.nth(-1) == s.from {
                self.over += 1;
            }
        } else if self.floor.is_null() || self.entry() != self.floor {
            self.ahead.clear();
        }
        if self.at_floor() {
            self.behind = behind(&self.floor_uri);
        }
        let then = std::mem::take(&mut self.then);
        if self.at_floor() && !then.is_empty() {
            self.step_through(then);
        }
        let on = std::mem::take(&mut self.then_on);
        if self.at_floor() && on > 0 {
            self.go_by(on);
        }
    }

    /// The page of a resume or step could not load. The page that says so
    /// stands in its place on the trail: its coming ends the step.
    pub fn step_failed(&mut self) {
        if let Some(s) = &mut self.step {
            s.failed = true;
        }
        self.then.clear();
        self.then_on = 0;
    }

    /// The load asked for is over, or never began, and no page came of it
    /// (stopped, refused, a download): the page it was to replace is still
    /// there, with what was behind and ahead of it.
    pub fn came_to_nothing(&mut self) {
        self.step = self.step.take().filter(|s| s.failed);
        self.then.clear();
        self.then_on = 0;
    }

    /// The page asked whether to leave it, and stays: what was asked for does
    /// not come.
    pub fn stays(&mut self) {
        crate::loads::not_coming(self.id());
        self.came_to_nothing();
        push_change(Change::State(self.id()));
    }

    /// No trail behind the view any more (its page starts another, or its
    /// process ended).
    pub fn leave_trail(&mut self) {
        self.floor = std::ptr::null_mut();
        self.over = 0;
        self.step = None;
        self.behind = None;
        self.ahead.clear();
        self.then.clear();
        self.then_on = 0;
    }

    /// `uri` downloaded as a link's download would be: the program is told
    /// of it by `mark` and says where it goes (Save As, a page's source).
    pub fn download(&self, uri: &str, mark: u32) {
        let Ok(u) = CString::new(uri) else { return };
        let lib = lib();
        // SAFETY: our view; WebKit copies the address; the download it hands
        // back is ours to let go of (download-started keeps its own).
        unsafe {
            let d = (lib.webkit_web_view_download_uri)(self.web, u.as_ptr());
            if !d.is_null() {
                page::asked_for(d, uri, mark);
                (lib.g_object_unref)(d);
            }
        }
    }

    /// The page's frames showing `uri` loaded again (those the page's own
    /// document holds: a frame in a frame is not reached).
    pub fn reload_frame(&self, uri: &str) {
        let js = format!(
            "for(const f of document.querySelectorAll('iframe,frame')){{if(f.src==={u}){{f.src=f.src}}}}",
            u = crate::protection::js_string(uri)
        );
        self.run_isolated(&js);
    }

    /// Runs `script` in the page's main frame, in a world of our own: it sees
    /// the page's elements, not its scripts, and the page cannot see it. Its
    /// result is not waited for.
    pub fn run_isolated(&self, script: &str) {
        let Ok(s) = CString::new(script) else { return };
        // SAFETY: our view; WebKit copies the script; no callback.
        unsafe {
            (lib().webkit_web_view_evaluate_javascript)(
                self.web,
                s.as_ptr(),
                -1,
                c"vergence".as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
            )
        }
    }

    pub fn reload(&mut self) {
        // In place of the page a step waits for, the one there again. (None
        // there yet: nothing is loaded again, and a resume goes on.)
        if !self.entry().is_null() {
            self.step = None;
        }
        crate::loads::asked(self.id());
        // SAFETY: our view.
        unsafe { (lib().webkit_web_view_reload)(self.web) }
    }

    pub fn stop(&self) {
        // SAFETY: our view.
        unsafe { (lib().webkit_web_view_stop_loading)(self.web) }
    }

    /// Whether a wheel's notch glides (WebKit eases it, over the same
    /// distance) or moves the page at once. WebKit reads this once, as it
    /// builds a page's scrolling: a view with a page open keeps what it had
    /// until it goes to another site, where WebKit begins a new page.
    pub fn set_smooth(&self, on: bool) {
        let lib = lib();
        // SAFETY: our view and its own settings object.
        unsafe {
            (lib.webkit_settings_set_enable_smooth_scrolling)((lib.webkit_web_view_get_settings)(self.web), on.into())
        }
    }

    /// Shows `html` as a page whose relative links are read against `base`.
    pub fn load_html(&self, html: &str, base: &str) {
        let (Ok(h), Ok(b)) = (CString::new(html), CString::new(base)) else { return };
        crate::loads::asked(self.id());
        // SAFETY: our view and C strings.
        unsafe { (lib().webkit_web_view_load_html)(self.web, h.as_ptr(), b.as_ptr()) }
    }

    /// The page's zoom, 1.0 its own size (kept within what WebKit takes).
    /// The page's zoom; `text_only`: the text alone grows.
    pub fn set_zoom(&self, level: f64, text_only: bool) {
        let lib = lib();
        // SAFETY: our view and its settings.
        unsafe {
            (lib.webkit_settings_set_zoom_text_only)((lib.webkit_web_view_get_settings)(self.web), text_only as c_int);
            (lib.webkit_web_view_set_zoom_level)(self.web, level.clamp(0.25, 5.0))
        }
    }

    /// Whether the page plays sound now, and whether the view is muted.
    pub fn playing(&self) -> (bool, bool) {
        let lib = lib();
        // SAFETY: our view.
        unsafe {
            ((lib.webkit_web_view_is_playing_audio)(self.web) != 0, (lib.webkit_web_view_get_is_muted)(self.web) != 0)
        }
    }

    /// In sight or not (a tab in back): WebKit takes a page that is not
    /// visible as hidden (document.hidden, no animation frames, timers slowed,
    /// nothing drawn); its sound plays on.
    pub fn set_shown(&self, shown: bool) {
        // SAFETY: our view.
        unsafe { (lib().wpe_view_set_visible)(self.view, shown as ffi::Gboolean) }
    }

    pub fn set_muted(&self, muted: bool) {
        // SAFETY: our view.
        unsafe { (lib().webkit_web_view_set_is_muted)(self.web, muted as c_int) }
    }

    /// The page's fullscreen ended from outside (the program's Escape): its
    /// toplevel no longer fullscreen, which WebKit follows.
    pub fn leave_fullscreen(&self) {
        let lib = lib();
        // SAFETY: our view and its toplevel, when it has one.
        unsafe {
            let top = (lib.wpe_view_get_toplevel)(self.view);
            if !top.is_null() {
                (lib.wpe_toplevel_state_changed)(top, wpe_enum::TOPLEVEL_STATE_ACTIVE);
            }
        }
    }

    /// Whether the page's scripts run.
    pub fn set_scripts(&self, on: bool) {
        let lib = lib();
        // SAFETY: the view's own settings object.
        unsafe {
            (lib.webkit_settings_set_enable_javascript)((lib.webkit_web_view_get_settings)(self.web), on as c_int)
        }
    }

    /// Its history both ways and the place scrolled to in each page, as
    /// WebKit keeps them (its session state, serialized): kept by the
    /// program when the page is let go of, given back to `restore`.
    pub fn saved_state(&self) -> Vec<u8> {
        let lib = lib();
        // SAFETY: the view's state, a new reference, serialized to GBytes we
        // own; both let go of after the copy.
        unsafe {
            let state = (lib.webkit_web_view_get_session_state)(self.web);
            if state.is_null() {
                return Vec::new();
            }
            let bytes = (lib.webkit_web_view_session_state_serialize)(state);
            (lib.webkit_web_view_session_state_unref)(state);
            if bytes.is_null() {
                return Vec::new();
            }
            let mut n = 0usize;
            let p = (lib.g_bytes_get_data)(bytes, &mut n);
            let v = if p.is_null() || n == 0 { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() };
            (lib.g_bytes_unref)(bytes);
            v
        }
    }

    /// A state from `saved_state` given back: its history, and its current
    /// page loaded where it was scrolled to. False (nothing done) when the
    /// state cannot be read or holds no page.
    pub fn restore(&mut self, state: &[u8]) -> bool {
        self.step = None;
        if state.is_empty() {
            return false;
        }
        let lib = lib();
        // SAFETY: GBytes copied from our slice; WebKit reads it into a new
        // session state (null when it cannot), restored into the view and
        // let go of; the list and its item are the view's own, read at once.
        unsafe {
            let bytes = (lib.g_bytes_new)(state.as_ptr(), state.len());
            let s = (lib.webkit_web_view_session_state_new)(bytes);
            (lib.g_bytes_unref)(bytes);
            if s.is_null() {
                return false;
            }
            (lib.webkit_web_view_restore_session_state)(self.web, s);
            (lib.webkit_web_view_session_state_unref)(s);
            let item =
                (lib.webkit_back_forward_list_get_current_item)((lib.webkit_web_view_get_back_forward_list)(self.web));
            if item.is_null() {
                return false;
            }
            crate::loads::asked(self.id());
            (lib.webkit_web_view_go_to_back_forward_list_item)(self.web, item);
        }
        true
    }

    pub fn load(&mut self, uri: &str) {
        self.step = None;
        self.load_uri(uri);
    }

    fn load_uri(&self, uri: &str) {
        let Ok(u) = CString::new(uri) else { return };
        crate::loads::asked(self.id());
        // SAFETY: the view and a C string.
        unsafe { (lib().webkit_web_view_load_uri)(self.web, u.as_ptr()) };
    }

    /// The page's title, if it has one.
    pub fn title(&self) -> Option<String> {
        // SAFETY: the view's own string, read at once.
        let t = unsafe { (lib().webkit_web_view_get_title)(self.web) };
        (!t.is_null()).then(|| unsafe { CStr::from_ptr(t) }.to_string_lossy().into_owned())
    }

    /// The window's size in points and its scale, from the server.
    pub fn configure(&mut self, width: f64, height: f64, scale: f64) {
        self.size = (width, height, scale);
        self.resize(width, height, scale);
    }

    fn resize(&self, width: f64, height: f64, scale: f64) {
        let lib = lib();
        let (w, h) = (width.round().max(1.0) as c_int, height.round().max(1.0) as c_int);
        // SAFETY: our view and its toplevel, when it has one.
        unsafe {
            let top = (lib.wpe_view_get_toplevel)(self.view);
            if !top.is_null() {
                (lib.wpe_toplevel_scale_changed)(top, scale);
                (lib.wpe_toplevel_resized)(top, w, h);
            }
            (lib.wpe_view_resized)(self.view, w, h);
        }
    }

    /// The server showed the last frame.
    pub fn frame_done(&self) {
        platform::frame_done(self.view);
    }

    pub fn focus(&self, focused: bool) {
        let lib = lib();
        // SAFETY: our view.
        unsafe { if focused { (lib.wpe_view_focus_in)(self.view) } else { (lib.wpe_view_focus_out)(self.view) } }
    }

    fn send(&self, event: GPointer) {
        if event.is_null() {
            return;
        }
        let lib = lib();
        // SAFETY: an event made for our view; WPE takes its own reference.
        unsafe {
            (lib.wpe_view_event)(self.view, event);
            (lib.wpe_event_unref)(event);
        }
    }

    pub fn pointer_enter(&mut self, time: u32, x: f64, y: f64) {
        self.pointer = (x, y);
        // SAFETY: WPE's event constructor with our view.
        let e = unsafe {
            (lib().wpe_event_pointer_move_new)(
                wpe_enum::EVENT_POINTER_ENTER,
                self.view,
                wpe_enum::INPUT_SOURCE_MOUSE,
                time,
                self.modifiers,
                x,
                y,
                0.0,
                0.0,
            )
        };
        self.send(e);
    }

    pub fn pointer_leave(&mut self, time: u32) {
        let (x, y) = self.pointer;
        // SAFETY: as above.
        let e = unsafe {
            (lib().wpe_event_pointer_move_new)(
                wpe_enum::EVENT_POINTER_LEAVE,
                self.view,
                wpe_enum::INPUT_SOURCE_MOUSE,
                time,
                self.modifiers,
                x,
                y,
                0.0,
                0.0,
            )
        };
        self.send(e);
    }

    pub fn pointer_motion(&mut self, time: u32, x: f64, y: f64) {
        let (dx, dy) = (x - self.pointer.0, y - self.pointer.1);
        self.pointer = (x, y);
        // SAFETY: as above.
        let e = unsafe {
            (lib().wpe_event_pointer_move_new)(
                wpe_enum::EVENT_POINTER_MOVE,
                self.view,
                wpe_enum::INPUT_SOURCE_MOUSE,
                time,
                self.modifiers,
                x,
                y,
                dx,
                dy,
            )
        };
        self.send(e);
    }

    pub fn pointer_button(&mut self, time: u32, evdev: u32, pressed: bool) {
        if pressed {
            pressed_now(self.web as usize);
        }
        // The mouse's side buttons (BTN_SIDE, BTN_EXTRA) go back and forward
        // in the page's history, as in every browser; WebKit leaves them to us.
        // Where its history goes no further, the program is told (it may
        // have somewhere of its own to go: a browser's start page).
        if matches!(evdev, 0x113 | 0x114) {
            if pressed {
                let back = evdev == 0x113;
                let (can_back, can_forward) = self.history();
                match (back, can_back, can_forward) {
                    (true, true, _) => self.back(),
                    (false, _, true) => self.forward(),
                    _ => push_change(Change::NoHistory(self.web as usize, back)),
                }
            }
            return;
        }
        let Some(button) = wpe_button(evdev) else { return };
        let bit = wpe_enum::MODIFIER_BUTTON1 << (button.min(5) - 1);
        let (x, y) = self.pointer;
        let kind = if pressed { wpe_enum::EVENT_POINTER_DOWN } else { wpe_enum::EVENT_POINTER_UP };
        // Pressed: the button counts as held in this event; released: no longer.
        let mods = if pressed { self.modifiers | bit } else { self.modifiers & !bit };
        // SAFETY: as above.
        let e = unsafe {
            (lib().wpe_event_pointer_button_new)(
                kind,
                self.view,
                wpe_enum::INPUT_SOURCE_MOUSE,
                time,
                mods,
                button as c_uint,
                x,
                y,
                if pressed { 1 } else { 0 },
            )
        };
        self.modifiers = mods;
        self.send(e);
    }

    /// Where scrolling goes from now on, the page hearing of no motion.
    pub fn scroll_from(&mut self, x: f64, y: f64) {
        self.pointer = (x, y);
    }

    /// Scrolling: a wheel by notches (`v120`), a touchpad by `dx`, `dy` points.
    pub fn scroll(&mut self, time: u32, source: u8, dx: f64, dy: f64, v120x: i32, v120y: i32) {
        let (x, y) = self.pointer;
        let wheel = source == 0 || source == 3;
        let (sx, sy, precise, src) = if wheel {
            (wheel_steps(v120x, self.size.0), wheel_steps(v120y, self.size.1), 0, wpe_enum::INPUT_SOURCE_MOUSE)
        } else {
            (-dx, -dy, 1, wpe_enum::INPUT_SOURCE_TOUCHPAD)
        };
        if sx == 0.0 && sy == 0.0 {
            return;
        }
        // SAFETY: as above.
        let e = unsafe { (lib().wpe_event_scroll_new)(self.view, src, time, self.modifiers, sx, sy, precise, 0, x, y) };
        self.send(e);
    }

    pub fn modifiers(&mut self, depressed: u32, locked: u32) {
        let buttons = self.modifiers & !0xff;
        self.modifiers = buttons | wpe_modifiers(depressed | (locked & 2));
    }

    /// A key, by its evdev code (xkb's keycode is 8 more).
    pub fn key(&mut self, time: u32, evdev: u32, pressed: bool) {
        let lib = lib();
        let keycode = evdev + 8;
        let mut keyval: c_uint = 0;
        // SAFETY: the display's keymap (WPE's own xkb one) and out-pointers.
        unsafe {
            let keymap = platform_keymap();
            if !keymap.is_null() {
                (lib.wpe_keymap_translate_keyboard_state)(
                    keymap,
                    keycode,
                    self.modifiers,
                    0,
                    &mut keyval,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
            }
        }
        let kind = if pressed { wpe_enum::EVENT_KEYBOARD_KEY_DOWN } else { wpe_enum::EVENT_KEYBOARD_KEY_UP };
        // SAFETY: as above.
        let e = unsafe {
            (lib.wpe_event_keyboard_new)(
                kind,
                self.view,
                wpe_enum::INPUT_SOURCE_KEYBOARD,
                time,
                self.modifiers,
                keycode,
                keyval,
            )
        };
        self.send(e);
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        crate::loads::gone(self.id());
        platform::forget(self.view);
        // SAFETY: the reference g_object_new gave the platform's web_view.
        unsafe { (lib().g_object_unref)(self.web) };
    }
}

/// Whether `to` is a place in the page at `from`: going there loads nothing.
fn same_page(from: &str, to: &str) -> bool {
    to.split_once('#').is_some_and(|(page, _)| page == from.split('#').next().unwrap_or(""))
}

fn platform_keymap() -> GPointer {
    // SAFETY: our own display vfunc; it takes no display state.
    unsafe { platform::display_keymap() }
}

thread_local! {
    static LOOP: std::cell::Cell<GPointer> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

type Watch = Box<dyn FnMut(bool) -> bool>;
type Tick = Box<dyn FnMut() -> bool>;

/// Calls `f(true)` whenever `fd` is readable, or `f(false)` once when it hangs
/// up or fails; the watch ends when `f` returns false (and after `f(false)`).
/// One hung up with something still to read is readable first: what was sent
/// last is not lost with the sender.
pub fn watch(fd: std::os::fd::RawFd, f: Watch) {
    unsafe extern "C" fn ready(_: c_int, cond: c_uint, data: GPointer) -> ffi::Gboolean {
        // SAFETY: the box made below, alive until GLib calls drop_watch.
        let f = unsafe { &mut *(data as *mut Watch) };
        let ok = cond & ffi::G_IO_IN != 0 || cond & (ffi::G_IO_HUP | ffi::G_IO_ERR) == 0;
        (f(ok) && ok) as ffi::Gboolean
    }
    unsafe extern "C" fn drop_watch(data: GPointer) {
        // SAFETY: the box made below, given back once.
        drop(unsafe { Box::from_raw(data as *mut Watch) });
    }
    let data = Box::into_raw(Box::new(f)) as GPointer;
    // SAFETY: GLib's default context; the box is ours until drop_watch.
    unsafe { (lib().g_unix_fd_add_full)(0, fd, ffi::G_IO_IN | ffi::G_IO_HUP | ffi::G_IO_ERR, ready, data, drop_watch) };
}

/// Calls `f` every `ms` milliseconds until it returns false.
pub fn every(ms: u32, f: Tick) {
    unsafe extern "C" fn tick(data: GPointer) -> ffi::Gboolean {
        // SAFETY: the box made below, alive until GLib calls drop_tick.
        let f = unsafe { &mut *(data as *mut Tick) };
        f() as ffi::Gboolean
    }
    unsafe extern "C" fn drop_tick(data: GPointer) {
        // SAFETY: the box made below, given back once.
        drop(unsafe { Box::from_raw(data as *mut Tick) });
    }
    let data = Box::into_raw(Box::new(f)) as GPointer;
    // SAFETY: as in watch.
    unsafe { (lib().g_timeout_add_full)(0, ms, tick, data, drop_tick) };
}

/// Runs GLib's main loop until [`quit`].
pub fn run_loop() {
    let lib = lib();
    // SAFETY: GLib's default context.
    unsafe {
        let lp = (lib.g_main_loop_new)(std::ptr::null_mut(), 0);
        LOOP.with(|l| l.set(lp));
        (lib.g_main_loop_run)(lp);
        LOOP.with(|l| l.set(std::ptr::null_mut()));
    }
}

/// Ends [`run_loop`].
pub fn quit() {
    let lp = LOOP.with(|l| l.get());
    if !lp.is_null() {
        // SAFETY: the running loop.
        unsafe { (lib().g_main_loop_quit)(lp) };
    }
}

/// Runs GLib's main loop for one connection (vergence-web-view): `on_fd(true)`
/// whenever `fd` (the server's socket) is readable, and `on_fd(false)` once at
/// the start for what was read already (a request's wait queues the events it
/// passed). The loop ends when it returns false or the socket hangs up.
pub fn run(fd: std::os::fd::RawFd, mut on_fd: Box<dyn FnMut(bool) -> bool>) {
    if !on_fd(false) {
        return;
    }
    watch(
        fd,
        Box::new(move |ok| {
            let keep = ok && on_fd(true);
            if !keep {
                quit();
            }
            keep
        }),
    );
    run_loop();
}

/// The name a download is offered under. WebKit suggests one from what the
/// site says, and where the site says no name it takes the address's and
/// gives it the ending it knows for the content's type: a disk image
/// served as `application/x-iso9660-image` comes out as "name.iso9660". Where
/// the suggestion is the address's own file name with only its ending
/// changed, the address's name is the one the person clicked: kept.
pub fn download_name(suggested: &str, uri: &str) -> String {
    let path = uri.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    // Left alone where the address's name is written in escapes: WebKit has read those.
    if last.is_empty() || last.contains('%') || last == suggested {
        return suggested.to_string();
    }
    match (last.rsplit_once('.'), suggested.rsplit_once('.')) {
        (Some((stem, ext)), Some((offered, _))) if !stem.is_empty() && !ext.is_empty() && stem == offered => {
            last.to_string()
        }
        _ => suggested.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_download_keeps_the_name_in_its_address() {
        // WebKit's ending for the type, in place of the one clicked: the address's.
        assert_eq!(download_name("void-live.iso9660", "https://example.org/live/void-live.iso"), "void-live.iso");
        assert_eq!(download_name("a.b.tgz", "https://example.org/a.b.tar?x=1#top"), "a.b.tar");
        // The same, or a name of the site's own saying: as suggested.
        assert_eq!(download_name("void-live.iso", "https://example.org/void-live.iso"), "void-live.iso");
        assert_eq!(download_name("report-2026.pdf", "https://example.org/download?id=3"), "report-2026.pdf");
        assert_eq!(download_name("report.pdf", "https://example.org/files/other.bin"), "report.pdf");
        // No ending in the address, or escapes in it: as suggested.
        assert_eq!(download_name("latest.zip", "https://example.org/latest"), "latest.zip");
        assert_eq!(download_name("my file.zip", "https://example.org/my%20file.zip"), "my file.zip");
        assert_eq!(download_name("", "https://example.org/x.iso"), "");
    }

    #[test]
    fn only_a_place_in_the_same_page_loads_nothing() {
        assert!(same_page("https://example.org/a", "https://example.org/a#part"));
        assert!(same_page("https://example.org/a#one", "https://example.org/a#two"));
        assert!(!same_page("https://example.org/a#one", "https://example.org/a"), "no place named: loaded");
        assert!(!same_page("https://example.org/a?x", "https://example.org/a#one"));
        assert!(!same_page("", "https://example.org/a#one"));
    }

    #[test]
    fn buttons() {
        assert_eq!(wpe_button(0x110), Some(1));
        assert_eq!(wpe_button(0x111), Some(3));
        assert_eq!(wpe_button(0x112), Some(2));
        assert_eq!(wpe_button(0x200), None);
    }

    #[test]
    fn modifiers() {
        assert_eq!(wpe_modifiers(1 | 4), wpe_enum::MODIFIER_SHIFT | wpe_enum::MODIFIER_CONTROL);
        assert_eq!(wpe_modifiers(8 | 64), wpe_enum::MODIFIER_ALT | wpe_enum::MODIFIER_META);
        assert_eq!(wpe_modifiers(0), 0);
    }

    #[test]
    fn a_notch_goes_as_far_in_a_view_of_any_size() {
        for height in [300.0f64, 826.0, 1038.5, 1500.0] {
            let step = height.trunc().powf(2.0 / 3.0).trunc();
            assert!((wheel_steps(120, height) * step + 60.0).abs() < 1e-9);
            assert!((wheel_steps(-240, height) * step - 120.0).abs() < 1e-9);
        }
        assert_eq!(wheel_steps(120, 0.0), -1.5);
    }

    #[test]
    fn frame_pixels() {
        assert_eq!(pixels(800.0, 600.0, 1.0), (800, 600));
        assert_eq!(pixels(800.0, 600.0, 1.3333), (1067, 800));
    }
}

/// Whether this machine's WebKit can be used: the library found and every
/// call the web service needs read from it, or what is missing. For
/// installers (`vergence-web --check-webkit`): Navigate only where it works.
pub fn webkit_check() -> Result<(), String> {
    ffi::Lib::open().map(|_| ())
}
