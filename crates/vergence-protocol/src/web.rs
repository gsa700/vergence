//! The web protocol (web milestone 2, steps 2 and 3): between a program
//! that shows web pages and vergence-web, the session's one web service.
//!
//! Engine-neutral: nothing here names WebKit, so a program never links it and
//! the engine behind the service could change without the programs knowing.
//! The page's pixels never pass through the program either: the program asks
//! the server for a region of its window (`WinRequest::Embed`, bus v49),
//! hands the region's token to vergence-web in [`WebRequest::Open`], and
//! vergence-web fills the region (`EmbedJoin`) on its own connection to the
//! server, which composites it and sends it the input over it.
//!
//! The road: vergence-web's own socket, owner-only, in the runtime directory
//! ([`socket_path`]); the first program that wants a view starts the service
//! ([`Connection::open`]), which goes away a while after the last view closes
//! (web milestone 2, questions 2 and 3).
//!
//! Versions (packaging milestone 2, question 4): unlike the bus, this protocol
//! has a window of versions from its first release. The program says the
//! oldest and newest it speaks in [`WebRequest::Hello`]; the service answers
//! with the newest both speak ([`WebEvent::Welcome`]) or refuses. Inside the
//! window changes are additive: new messages, new fields at the end of a
//! message (the wire format ignores trailing bytes), nothing changed in
//! meaning. Version 1: open, load, navigate, zoom, close, the top
//! inset under a program's glass, editing commands, find, the answers to
//! select lists, permissions, a page's dialogs and downloads; told the title,
//! address, progress, history, security, the link under the pointer, load
//! failures, new windows and close asked for, what a right click is on,
//! select lists, permission requests, a page's dialogs, find's matches,
//! downloads, a crash. Version 2 (Protection milestone 1): a view's policy
//! says whether Protection may apply to it; Protection turned on and off,
//! its lists updated, a site's own setting; told Protection's state and its
//! lists', and the setting of the site a view shows. Version 3 (Protection
//! milestone 1, the settings window): Protection's state also names the sites
//! it is turned off for. Version 4: lists of a person's own added and
//! removed, and their own filters ("My Filters") read and written; told which
//! lists are their own, and how many of their own filters are in effect.
//! Version 5: told how many loads Protection blocked on a view's page; lists
//! a person turns on by name (cookie notices) turned on and off, and told.
//! Version 6 (Protection milestone 1, step 6): what is kept of a site's
//! cookies and data (kept, kept until the session ends, forgotten when its
//! last view closes), per site and for new sites, and a site's data forgotten
//! now; a permission's answer remembered for its site, and taken back; told
//! with a view's site, and all of them together for the settings window.
//! Version 7 (media milestone 1): told when a page goes fullscreen and back,
//! and when it plays sound; a view muted, its fullscreen ended; a site
//! allowed to play sound by itself (told with its site and in SiteData).
//! Version 8 (media milestone 1, step 6): told when a page's media cannot
//! play its source (a codec the system lacks, or a file that is no media);
//! Protection's state names the scriptlets its lists call that it lacks.
//! Version 9 (start page milestone 1): what Protection blocked over the last
//! days, in all and by site, asked and told (the start page's Privacy Report).
//! Version 10 (start page milestone 1, Trails): a view's policy says whether
//! its pages make trails (pages gathered by task); trails asked for, open or
//! closed ones found by words, resumed in a view, renamed and closed.
//! Version 11 (start page milestone 1, What changed): a view's page, or the
//! part of it selected, watched; the watches told with what changed since
//! they were last looked at; one checked hourly, daily or weekly, with a
//! notification or not; unwatched; all checked now; the changes marked seen.
//! Version 12: a link clicked with Ctrl or Shift held, or with the middle
//! button, asked for as a new view, in front or behind; a zoom of the text
//! only. Version 13: a view in sight or not, and whether its page may be
//! unloaded. Version 14: a trail's branch removed; told when Back or
//! Forward goes past the page's own history. Version 15 (bookmarks): the
//! bookmarks read in pages, added, edited, moved and removed, folders made;
//! every program told when they change. Version 16 (history): the pages
//! visited, newest first, found by words and read in pages; how long they
//! are kept; history cleared from a time on, named trails kept or not.
//! Version 17 (certificates): a page refused for its certificate told with
//! why and the certificate's words; that certificate accepted for its host,
//! kept; the accepted ones listed with site data, and taken back.
//! Version 18 (the page's menu): a right click tells the frame it was in
//! (an iframe's page); an address downloaded as a link's would be (Save
//! As, a page's source); a frame reloaded.
//! Version 19 (the site icon): a page's certificate told with its words
//! once its connection is known (who it is for, who issued it, when it runs
//! out, its fingerprint), for the address field's site panel.
//! Version 20 (navigate look milestone 1, step 6, the page's color): told
//! a page's color once it has loaded: its theme-color when it sets one,
//! else the colors at the top of the page, as a hue, saturation and
//! highlight (vergence-look's palette analysis), for the toolbar to take.
//! Version 21 (Mood Lighting's choice of source): a view told whether a
//! site's own theme-color counts; without it, the colors in view alone.
//! And told when a view's page takes the keyboard (a click in it): the
//! program's own fields let it go (an address field then shows the site).
//! Version 22 (navigate memory milestone 1): what the pages use against the
//! machine's budget for them, and how many of the program's pages to let go.
//! Version 23: a program is told when a view's new page has drawn its first
//! frame (till then the view shows the page before it); and a trail is
//! resumed at any of its pages, the pages that led there behind it for Back.
//! Version 25 (screen hold milestone 1): a program is told when a view's
//! page starts or stops playing a video that is watched, or sound that is
//! heard (`WebEvent::Media`), to keep the screens or the machine awake.
//! Version 30: the pages Back and Forward can reach are listed, and one of
//! them gone to at once.
//! Version 32: a page is kept at a place among a folder's bookmarks, not
//! only at its end (dropped there).
//! Version 33: a download a program asks for bears the program's own mark,
//! told with it, so a page's own of the same address is not taken for it;
//! and one that fails before it is told is said to have.
//!
//! Frames are the bus's ([`crate::wire`]); every frame from the peer is
//! untrusted and decoding never panics (tests/fuzz.rs).

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::sock;
use crate::wire::{Decoder, Encoder, Frame, FrameReader, WireError};

/// The most characters of selected text a right click's menu is told.
pub const SELECTED_MAX: usize = 1000;

/// A page dragged as a link, with its title: "address\ntitle".
pub const LINK_KIND: &str = "text/x-vergence-link";

/// What a drag of a page or a link carries: the address as a link (a folder
/// or the desktop makes a shortcut of it), with its title for the shortcut's
/// name, and as text (a field takes the address).
pub fn link_items(uri: &str, title: &str) -> Vec<(String, Vec<u8>)> {
    vec![
        ("text/uri-list".into(), format!("{uri}\r\n").into_bytes()),
        (LINK_KIND.into(), format!("{uri}\n{}", title.replace('\n', " ")).into_bytes()),
        ("text/plain".into(), uri.as_bytes().to_vec()),
    ]
}

/// The address of the file at `path`: every byte of its name that an address
/// gives a meaning of its own ('#', '?', '%') or cannot hold as %XX.
pub fn file_address(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The newest version this side speaks, and the oldest it still accepts.
pub const VERSION: u32 = 33;
pub const OLDEST: u32 = 1;

/// The service's socket: `$XDG_RUNTIME_DIR/vergence-web.sock`.
pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("vergence-web.sock"))
}

/// Where the service keeps the picture of watch `id` (PNG, 192 x 136, made
/// when the watch is read; none until its first reading): a program showing
/// the watches reads it from there, and again when the file is newer.
pub fn watch_picture_path(id: u64) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join(".local/share/vergence/web/watch-pictures").join(format!("{id}.png")))
}

/// The newest version both sides speak, if their windows meet.
pub fn agree(min: u32, max: u32) -> Option<u32> {
    let v = max.min(VERSION);
    (v >= min.max(OLDEST) && min <= max).then_some(v)
}

/// What a view may do, fixed when it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    /// JavaScript runs (a mail message's view says no).
    pub scripts: bool,
    /// Protection applies when it is on (version 2; a program's own local
    /// page may say no). Missing from a version 1 program's: yes.
    pub protection: bool,
    /// Its pages are gathered into trails (version 10: a browser's tabs say
    /// yes; a message's or a help page's view, and a private window, no).
    /// Missing from an older program's: no.
    pub trails: bool,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { scripts: true, protection: true, trails: false }
    }
}

/// A trail: pages a person went through for one task, in order (version 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailInfo {
    pub id: u64,
    /// Its name: the person's, or from its first search or page title.
    pub name: String,
    /// Its pages in order: address, title.
    pub pages: Vec<(String, String)>,
    /// The page it was left at (an index into `pages`).
    pub last: u32,
    /// Which pages are on a branch, shown a step in (version 14; empty from
    /// an older service: none).
    pub branched: Vec<bool>,
    /// When it last changed (seconds since 1970).
    pub updated: u64,
    /// Closed: in the archive, found by words, not shown with the open ones.
    pub closed: bool,
}

/// A bookmark or a folder (version 15). [`WebEvent::Bookmarks`] lists them
/// each folder before what is in it, in order, so a program rebuilds the tree
/// from the list as it comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkInfo {
    pub id: u64,
    /// The folder it is in (0: the top, for the Toolbar and Other Bookmarks).
    pub parent: u64,
    pub folder: bool,
    pub name: String,
    /// The page's address (empty for a folder).
    pub uri: String,
    /// When it was added (seconds since 1970).
    pub added: u64,
}

/// The two folders always there (version 15): the Toolbar (the bookmarks
/// toolbar, the start page's Pinned) and Other Bookmarks.
pub const BOOKMARKS_TOOLBAR: u64 = 1;
pub const BOOKMARKS_OTHER: u64 = 2;

/// The most bookmarks one [`WebEvent::Bookmarks`] carries (the service sends
/// fewer when their text would not fit a frame).
pub const MAX_BOOKMARKS: usize = 2000;

/// A page in history (version 16): its latest visit, and the trail it was
/// on then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitInfo {
    pub uri: String,
    pub title: String,
    /// When (seconds since 1970).
    pub at: u64,
    pub trail: u64,
}

/// The most visits one [`WebEvent::Visits`] carries (fewer when their text
/// would not fit a frame).
pub const MAX_VISITS: usize = 500;

/// A certificate the person accepted (version 17), as site data lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedCert {
    pub host: String,
    /// SHA-256 of the certificate, hex pairs with colons.
    pub fingerprint: String,
    /// When it runs out (seconds since 1970; 0: not known).
    pub not_after: u64,
}

/// The most accepted certificates told.
pub const MAX_CERTS: usize = 500;

/// How often a watched page is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Every {
    Hour,
    #[default]
    Day,
    Week,
}

impl Every {
    pub fn to_wire(self) -> u8 {
        match self {
            Every::Hour => 0,
            Every::Day => 1,
            Every::Week => 2,
        }
    }

    pub fn from_wire(v: u8) -> Result<Every, WireError> {
        Ok(match v {
            0 => Every::Hour,
            1 => Every::Day,
            2 => Every::Week,
            _ => return Err(WireError::BadValue("every")),
        })
    }

    /// Its length in seconds.
    pub fn seconds(self) -> u64 {
        match self {
            Every::Hour => 3600,
            Every::Day => 86_400,
            Every::Week => 7 * 86_400,
        }
    }
}

/// How a download stands (version 28).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    /// Still coming.
    Running,
    /// Saved.
    Done,
    /// Stopped by the person.
    Canceled,
    /// It did not come (`why` says so).
    Failed,
}

impl DownloadState {
    pub fn to_wire(self) -> u8 {
        match self {
            DownloadState::Running => 0,
            DownloadState::Done => 1,
            DownloadState::Canceled => 2,
            DownloadState::Failed => 3,
        }
    }

    pub fn from_wire(v: u8) -> Result<DownloadState, WireError> {
        Ok(match v {
            0 => DownloadState::Running,
            1 => DownloadState::Done,
            2 => DownloadState::Canceled,
            3 => DownloadState::Failed,
            _ => return Err(WireError::BadValue("download state")),
        })
    }
}

/// A download in the service's list (version 28): the one list every
/// program of the session shows.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadInfo {
    /// Its number: the `download` of the events about it while it comes.
    pub id: u32,
    /// Where it is saved (its name is the path's last part), and from where.
    pub path: String,
    pub uri: String,
    /// When it began and ended (seconds since 1970; 0: not ended).
    pub began: u64,
    pub ended: u64,
    pub state: DownloadState,
    /// While it comes: how far (0 to 1), its bytes so far and in all (0:
    /// the site did not say). Saved: both are its size.
    pub fraction: f64,
    pub received: u64,
    pub total: u64,
    /// Why it failed.
    pub why: String,
    /// It has ended, and the list was looked at since.
    pub seen: bool,
}

/// The most downloads told in one list.
pub const MAX_DOWNLOADS: usize = 100;

/// A watched page, or part of one (version 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchInfo {
    pub id: u64,
    pub uri: String,
    /// The page's title when last seen.
    pub title: String,
    /// The part watched, as its text read when it was chosen (empty: the
    /// whole page).
    pub part: String,
    pub every: Every,
    /// A notification when it changes (else the start page only).
    pub notify: bool,
    /// When it was last checked, and last changed (seconds since 1970; 0: never).
    pub checked: u64,
    pub changed: u64,
    /// What changed, as it was and as it is now (for a whole page, the
    /// lines that went and came), shown until marked seen.
    pub before: String,
    pub after: String,
    pub seen: bool,
    /// Why the last check failed ("": it did not).
    pub error: String,
}

/// The most watches one [`WebEvent::Watches`] carries, and the longest a
/// change's text is told.
pub const MAX_WATCHES: usize = 200;
pub const MAX_CHANGE_TEXT: usize = 2000;

/// The most trails one [`WebEvent::Trails`] carries, and pages a trail.
pub const MAX_TRAILS: usize = 50;
pub const MAX_TRAIL_PAGES: usize = 100;

/// One filter list of Protection's, as the settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListStatus {
    pub name: String,
    pub address: String,
    /// Filters in it, and how many of them are in effect.
    pub filters: u32,
    pub carried: u32,
    /// When the copy in use was fetched (seconds since 1970; 0: never).
    pub updated: u64,
    /// Why the last fetch failed ("" if it did not).
    pub error: String,
}

/// What Protection is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionState {
    /// Off, or on and blocking with the lists it has.
    Ready,
    /// Fetching its lists.
    Fetching,
    /// Making its filters from them.
    Compiling,
}

impl ProtectionState {
    fn to_wire(self) -> u8 {
        self as u8
    }

    fn from_wire(v: u8) -> Result<ProtectionState, WireError> {
        Ok(match v {
            0 => ProtectionState::Ready,
            1 => ProtectionState::Fetching,
            2 => ProtectionState::Compiling,
            _ => return Err(WireError::BadValue("protection state")),
        })
    }
}

/// What is kept of a site's cookies and data (version 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    /// Kept until the person forgets them.
    #[default]
    Keep,
    /// Kept until the session ends.
    UntilQuit,
    /// Forgotten a short while after the site's last view closes.
    Forget,
}

impl Keep {
    pub fn to_wire(self) -> u8 {
        self as u8
    }

    pub fn from_wire(v: u8) -> Result<Keep, WireError> {
        Ok(match v {
            0 => Keep::Keep,
            1 => Keep::UntilQuit,
            2 => Keep::Forget,
            _ => return Err(WireError::BadValue("keep")),
        })
    }
}

/// A permission's remembered answer for a site (version 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub site: String,
    /// geolocation, notifications, camera, microphone, screen, clipboard.
    pub kind: String,
    pub allow: bool,
}

/// The most sites with a setting of their own, and remembered permissions,
/// told at once (well inside a frame).
pub const MAX_SITE_DATA: usize = 1024;

/// A list's status is at least its strings' lengths and its numbers.
const MAX_LISTS: usize = 256;

/// The most sites Protection's state names as turned off (with its lists,
/// well inside a frame).
pub const MAX_SITES: usize = 1024;

/// An editing command, on the page's focused field or its selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
    Redo,
}

impl EditCommand {
    fn to_wire(self) -> u8 {
        self as u8
    }

    fn from_wire(v: u8) -> Result<EditCommand, WireError> {
        Ok(match v {
            0 => EditCommand::Cut,
            1 => EditCommand::Copy,
            2 => EditCommand::Paste,
            3 => EditCommand::SelectAll,
            4 => EditCommand::Undo,
            5 => EditCommand::Redo,
            _ => return Err(WireError::BadValue("edit command")),
        })
    }
}

/// How a page came: what the shield and the address field show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// From this machine or made here (file, about, data): nothing to trust.
    Local,
    /// HTTPS with a certificate that checks out.
    Secure,
    /// HTTPS, but some of the page came over plain HTTP.
    Mixed,
    /// Plain HTTP.
    Insecure,
    /// HTTPS whose certificate does not check out.
    Broken,
}

impl Security {
    fn to_wire(self) -> u8 {
        self as u8
    }

    fn from_wire(v: u8) -> Result<Security, WireError> {
        Ok(match v {
            0 => Security::Local,
            1 => Security::Secure,
            2 => Security::Mixed,
            3 => Security::Insecure,
            4 => Security::Broken,
            _ => return Err(WireError::BadValue("security")),
        })
    }
}

/// A page's own dialog (JavaScript's alert, confirm, prompt; leaving a page
/// that asks first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    BeforeUnload,
}

impl DialogKind {
    fn to_wire(self) -> u8 {
        self as u8
    }

    fn from_wire(v: u8) -> Result<DialogKind, WireError> {
        Ok(match v {
            0 => DialogKind::Alert,
            1 => DialogKind::Confirm,
            2 => DialogKind::Prompt,
            3 => DialogKind::BeforeUnload,
            _ => return Err(WireError::BadValue("dialog kind")),
        })
    }
}

/// One line of a page's select list.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectItem {
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
    /// A group's heading (an optgroup), not a choice.
    pub group_label: bool,
    /// A choice inside a group.
    pub group_child: bool,
}

/// The most lines of a select list told (a page can make thousands).
pub const MAX_SELECT_ITEMS: usize = 2000;

/// From the program to vergence-web. `view` is the program's own number for
/// a view, unique on its connection.
#[derive(Debug, Clone, PartialEq)]
pub enum WebRequest {
    /// First, once: the versions the program speaks and who it is.
    Hello {
        min: u32,
        max: u32,
        app_id: String,
    },
    /// A view filling the region whose token is `token` (from the server's
    /// `EmbedToken`). Answered `Opened`, or `Refused` with the view's number.
    Open {
        view: u32,
        token: String,
        policy: Policy,
    },
    /// Go to an address.
    Load {
        view: u32,
        uri: String,
    },
    /// Show `html` as a page at `base` (what its relative links mean).
    LoadHtml {
        view: u32,
        html: String,
        base: String,
    },
    Back {
        view: u32,
    },
    Forward {
        view: u32,
    },
    Reload {
        view: u32,
    },
    Stop {
        view: u32,
    },
    /// The page's zoom, 1.0 its own size.
    /// The page's zoom; `text_only` (version 12): the text alone grows,
    /// the pictures and layout as they are.
    Zoom {
        view: u32,
        level: f64,
        text_only: bool,
    },
    /// The view is done with; answered `Closed`.
    Close {
        view: u32,
    },
    /// The top `points` of the view are under the program's glass (its tabs
    /// and toolbar, frosted by the server): the page is laid out below them
    /// and scrolls up under them.
    TopInset {
        view: u32,
        points: f64,
    },
    /// Cut, copy, paste and the like, as the program's menus and keys ask.
    Edit {
        view: u32,
        command: EditCommand,
    },
    /// Find `text` on the page: again with the same text for the next match
    /// (or the one before, `backwards`); empty text ends finding. Answered
    /// `Found`.
    Find {
        view: u32,
        text: String,
        case_sensitive: bool,
        backwards: bool,
    },
    /// The answer to `SelectList`: the line chosen, or -1 for none.
    Choose {
        view: u32,
        index: i32,
    },
    /// The answer to `PermissionRequested` or `ScriptDialog` number `ask`:
    /// allowed (OK), or not; a prompt's text. `remember` (version 6): a
    /// permission's answer is kept for its site until taken back, so the
    /// site is not asked again (false from an older program).
    Answer {
        view: u32,
        ask: u32,
        yes: bool,
        text: String,
        remember: bool,
    },
    /// The answer to `Download`: where to save it (a full path), or empty to
    /// cancel it. Sent again with an empty path, it cancels it while it runs.
    SaveDownload {
        download: u32,
        path: String,
    },
    /// As `SaveDownload`, for a download that is the program's own
    /// business (a page's source read for an editor): it is not put in the
    /// downloads' list (version 28).
    SaveUnlisted {
        download: u32,
        path: String,
    },
    /// The downloads' list, answered by [`WebEvent::Downloads`], which is
    /// told to this program again whenever the list changes (version 28).
    /// A program that asks shows the list, so its downloads go in it from
    /// then on; one that never asks saves its downloads unlisted.
    DownloadsStatus,
    /// A download of the list stopped while it comes, by any program of
    /// the session (version 28).
    CancelDownload {
        id: u32,
    },
    /// One that has ended taken out of the list; never its file (version 28).
    RemoveDownload {
        id: u32,
    },
    /// Every one that has ended taken out of the list (version 28).
    ClearDownloads,
    /// The list was looked at: what has ended is seen (version 28).
    DownloadsSeen,
    /// Pages in the dark style or the light one (prefers-color-scheme), for
    /// every view of the service: the browser's choice, its own style when
    /// its pages follow it (version 29).
    SetPagesDark {
        dark: bool,
    },
    /// Protection's state, answered by [`WebEvent::Protection`] (version 2).
    ProtectionStatus,
    /// Protection on or off for every site; on for the first time, its lists
    /// are fetched then (version 2).
    SetProtection {
        on: bool,
    },
    /// The lists fetched again now, whether or not they are due (version 2).
    UpdateLists,
    /// Protection on or off for one site (`example.com` and what is under it),
    /// apart from the global switch (version 2).
    SetSiteProtection {
        site: String,
        on: bool,
    },
    /// A list of the person's own, fetched from `address` (HTTPS) with the
    /// others (version 4); `name` empty: named from the list or its host.
    AddList {
        name: String,
        address: String,
    },
    /// One of the person's own lists taken away (version 4).
    RemoveList {
        address: String,
    },
    /// The person's own filters, answered by [`WebEvent::MyFilters`] (version 4).
    MyFilters,
    /// The person's own filters, in the lists' language, replacing what was
    /// there (version 4). At most [`MAX_MY_FILTERS`] bytes.
    SetMyFilters {
        text: String,
    },
    /// One of the lists a person turns on in the settings, by its name
    /// ("cookie-notices"), on or off (version 5).
    SetExtra {
        name: String,
        on: bool,
    },
    /// What is kept of `site`'s cookies and data (version 6); `None`: as for
    /// new sites (its own setting taken away).
    SetSiteData {
        site: String,
        keep: Option<Keep>,
    },
    /// What is kept of a new site's cookies and data (version 6).
    SetDataDefault {
        keep: Keep,
    },
    /// Every cookie and all data of `site` (and what is under it) removed
    /// now (version 6).
    ForgetSite {
        site: String,
    },
    /// A permission's remembered answer for `site` taken back (version 6):
    /// the site asks again next time.
    ForgetPermission {
        site: String,
        kind: String,
    },
    /// Site data's settings and remembered permissions, answered by
    /// [`WebEvent::SiteData`] (version 6).
    SiteDataStatus,
    /// What Protection blocked over the last days, answered by
    /// [`WebEvent::BlockedReport`] (version 9).
    BlockedReport,
    /// The open trails (`query` empty), or the closed ones its words are in
    /// (their names, pages' titles or addresses), answered by
    /// [`WebEvent::Trails`] (version 10).
    Trails {
        query: String,
    },
    /// The view goes back to where `trail` was left, its later pages joining
    /// it (version 10); a closed trail is opened again.
    ResumeTrail {
        view: u32,
        trail: u64,
    },
    /// As ResumeTrail, at the trail's page `uri` (version 23; not one of its
    /// pages: nothing).
    ResumeTrailAt {
        view: u32,
        trail: u64,
        uri: String,
    },
    /// A trail named by the person (empty: named from its pages again).
    RenameTrail {
        trail: u64,
        name: String,
    },
    /// A trail closed: kept in the archive, found by words.
    CloseTrail {
        trail: u64,
    },
    /// A branch of a trail removed, from its page at `uri` on (version 14).
    RemoveBranch {
        trail: u64,
        uri: String,
    },
    /// The view's page watched, whole (`part` false) or the part of it
    /// selected now; told with [`WebEvent::Watching`] (version 11).
    Watch {
        view: u32,
        part: bool,
    },
    /// The part of the view's page in an area dragged out over it (version
    /// 26): `x`, `y`, `width`, `height` in the page's own units (CSS
    /// pixels, from its viewport's top left). Not `confirm`: what is there
    /// is found and told with [`WebEvent::AreaFound`], nothing watched;
    /// `confirm`: found again and watched, told with [`WebEvent::Watching`].
    WatchArea {
        view: u32,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        confirm: bool,
    },
    /// Every watch, told with [`WebEvent::Watches`] (version 11).
    Watches,
    /// How often a watch is checked, and whether a change is notified.
    SetWatch {
        watch: u64,
        every: Every,
        notify: bool,
    },
    Unwatch {
        watch: u64,
    },
    /// Every watch checked now, not waiting until it is due.
    CheckWatches,
    /// The changes shown were looked at: no longer new.
    SeenWatches,
    /// The view's sound muted or not (version 7).
    Mute {
        view: u32,
        muted: bool,
    },
    /// The page's fullscreen ended by the program (Escape, its window no
    /// longer fullscreen) (version 7).
    LeaveFullscreen {
        view: u32,
    },
    /// `site` allowed to play sound by itself, or not (version 7): media
    /// with sound otherwise waits for a click; muted media may always start.
    SetSiteAutoplay {
        site: String,
        allow: bool,
    },
    /// The view in sight, or not (a tab in back) (version 13): a page out of
    /// sight is hidden to WebKit, its animations stopped and its timers slowed.
    Shown {
        view: u32,
        shown: bool,
    },
    /// Whether the view's page may be unloaded to free what it holds (a tab
    /// long in back), told with [`WebEvent::MayUnload`] (version 13): not
    /// while it plays sound or holds text typed and not sent.
    MayUnload {
        view: u32,
    },
    /// The bookmarks from the `from`th on, answered by
    /// [`WebEvent::Bookmarks`] (version 15).
    Bookmarks {
        from: u32,
    },
    /// A page kept in `folder` (0: where the star saves: the folder last
    /// saved or moved to, at first Other Bookmarks), at its end.
    AddBookmark {
        folder: u64,
        name: String,
        uri: String,
    },
    /// A page kept in `folder` at `index` among its items (past the end:
    /// last), where it was dropped (version 32).
    AddBookmarkAt {
        folder: u64,
        index: u32,
        name: String,
        uri: String,
    },
    /// A bookmark's name and address, or a folder's name (`uri` not read).
    EditBookmark {
        id: u64,
        name: String,
        uri: String,
    },
    /// A bookmark or folder moved into `folder` at `index` among its items
    /// (past the end: last).
    MoveBookmark {
        id: u64,
        folder: u64,
        index: u32,
    },
    /// A bookmark, or a folder with all in it.
    RemoveBookmark {
        id: u64,
    },
    /// A new folder at the end of `parent`.
    NewFolder {
        parent: u64,
        name: String,
    },
    /// Bookmarks imported from another browser's export at `path` (an HTML
    /// bookmark file), answered by [`WebEvent::Imported`].
    ImportBookmarks {
        path: String,
    },
    /// History from the `from`th visit on, those `query`'s words are all in
    /// (empty: every one), answered by [`WebEvent::Visits`] (version 16).
    Visits {
        query: String,
        from: u32,
    },
    /// History kept for `days` days (0: all of it).
    SetHistoryDays {
        days: u32,
    },
    /// The certificate the view's page was last refused for accepted for its
    /// host, kept, and the page loaded again (version 17).
    AcceptCertificate {
        view: u32,
    },
    /// The certificate accepted for `host` taken back (version 17): refused
    /// again once the service next starts.
    ForgetCertificate {
        host: String,
    },
    /// `uri` downloaded as a link's download would be (version 18): told as
    /// a Download, saved where the program says and named by this address,
    /// wherever it led. `mark` (version 33): the program's own number for it,
    /// told with it; not 0.
    Download {
        view: u32,
        uri: String,
        mark: u32,
    },
    /// The view's frames showing `uri` loaded again (version 18).
    ReloadFrame {
        view: u32,
        uri: String,
    },
    /// History cleared from `since` on (seconds since 1970; 0: all of it),
    /// with the trails' pages of that time; trails the person named kept
    /// whole if `keep_named`.
    ClearHistory {
        since: u64,
        keep_named: bool,
    },
    /// Every visit to the page at `uri` gone from history and every trail
    /// (version 31), told with [`WebEvent::PagesRemoved`].
    RemovePage {
        uri: String,
    },
    /// Whether the view's page color may be its site's theme-color (`on`,
    /// as a view starts) or is only ever the colors in view (version 21).
    SiteColor {
        view: u32,
        on: bool,
    },
    /// What the pages use against the machine's budget for them, told with
    /// [`WebEvent::Memory`] (version 22).
    Memory,
    /// A state told by [`WebEvent::SavedState`] given back to a new view, in
    /// parts of at most [`STATE_PART`] bytes, `more` on all but the last
    /// (version 22). At the last, the view takes its history and loads its
    /// current page where it was scrolled to; `fallback` is loaded instead
    /// when the state cannot be read.
    RestoreState {
        view: u32,
        part: Vec<u8>,
        more: bool,
        fallback: String,
    },
    /// The pages Back (or Forward) can reach asked for (version 30): told
    /// as [`WebEvent::Places`].
    Places {
        view: u32,
        back: bool,
    },
    /// To the `index`th page of list `list`, the last told of the view
    /// (version 30). Nothing is done if its history is no longer as listed.
    GoTo {
        view: u32,
        list: u32,
        index: u32,
    },
}

/// The most pages listed under Back or Forward.
pub const MAX_PLACES: usize = 15;

impl WebRequest {
    /// The oldest version of the service that understands this request
    /// (sent to an older one, it would end the connection).
    pub fn since(&self) -> u32 {
        match self {
            WebRequest::Shown { .. } | WebRequest::MayUnload { .. } => 13,
            WebRequest::RemoveBranch { .. } => 14,
            WebRequest::Bookmarks { .. }
            | WebRequest::AddBookmark { .. }
            | WebRequest::EditBookmark { .. }
            | WebRequest::MoveBookmark { .. }
            | WebRequest::RemoveBookmark { .. }
            | WebRequest::NewFolder { .. }
            | WebRequest::ImportBookmarks { .. } => 15,
            WebRequest::Visits { .. } | WebRequest::SetHistoryDays { .. } | WebRequest::ClearHistory { .. } => 16,
            WebRequest::AcceptCertificate { .. } | WebRequest::ForgetCertificate { .. } => 17,
            WebRequest::Download { .. } | WebRequest::ReloadFrame { .. } => 18,
            WebRequest::SiteColor { .. } => 21,
            WebRequest::Memory | WebRequest::RestoreState { .. } => 22,
            WebRequest::ResumeTrailAt { .. } => 23,
            WebRequest::SaveUnlisted { .. }
            | WebRequest::DownloadsStatus
            | WebRequest::CancelDownload { .. }
            | WebRequest::RemoveDownload { .. }
            | WebRequest::ClearDownloads
            | WebRequest::DownloadsSeen => 28,
            WebRequest::SetPagesDark { .. } => 29,
            WebRequest::Places { .. } | WebRequest::GoTo { .. } => 30,
            WebRequest::RemovePage { .. } => 31,
            WebRequest::AddBookmarkAt { .. } => 32,
            _ => OLDEST,
        }
    }
}

/// The most of a person's own filters kept (well inside a frame).
pub const MAX_MY_FILTERS: usize = 48 * 1024;

/// From vergence-web to the program.
#[derive(Debug, Clone, PartialEq)]
pub enum WebEvent {
    /// The answer to Hello: the version spoken from now on.
    Welcome { version: u32 },
    /// The view is open and fills its region.
    Opened { view: u32 },
    /// The view could not open (or a request named a view that is not open).
    Refused { view: u32, reason: String },
    /// The page's title (empty: none).
    Title { view: u32, title: String },
    /// The address shown (changes as a page redirects or its history moves).
    Address { view: u32, uri: String },
    /// Loading: how far, 0 to 1, and whether it still is.
    Progress { view: u32, fraction: f64, loading: bool },
    /// Whether Back and Forward can go anywhere.
    History { view: u32, back: bool, forward: bool },
    /// The link under the pointer (empty: none), for the program's overlay.
    HoveredLink { view: u32, uri: String },
    /// The page's process ended unasked; the view shows nothing until a load.
    Crashed { view: u32 },
    /// The view is gone: closed by the program, or its region went away.
    Closed { view: u32 },
    /// How the page came, as it changes.
    Security { view: u32, level: Security },
    /// A page could not load (shown nothing new; the program says why).
    LoadFailed { view: u32, uri: String, message: String },
    /// The page asks for a new window or tab (a link with a target, or
    /// window.open): the program opens one, or not. `user`: a click asked.
    /// `behind` (version 12): a link clicked with Ctrl held or the middle
    /// button, to open where it does not take the person away from this page.
    NewViewRequested { view: u32, uri: String, user: bool, behind: bool },
    /// The page asks to be closed (window.close()).
    CloseRequested { view: u32 },
    /// A right click on the page at `x`, `y` (in the view's points): what is
    /// under it, for the program's own menu (it acts with Edit, Load and its
    /// own new views).
    ContextMenu {
        view: u32,
        x: f64,
        y: f64,
        link: String,
        image: String,
        media: String,
        editable: bool,
        selection: bool,
        /// The frame clicked in, its address and title (version 18; empty:
        /// the page's own, or an older service).
        frame: String,
        frame_title: String,
        /// The text selected where the click was, cut to [`SELECTED_MAX`]
        /// characters (version 24; empty: none, or an older service).
        selected: String,
    },
    /// A select list opened at that rectangle of the view: the program shows
    /// its lines as its own menu and answers `Choose`.
    SelectList { view: u32, x: f64, y: f64, width: f64, height: f64, items: Vec<SelectItem> },
    /// The page asks for a permission (`kind`: geolocation, notifications,
    /// camera, microphone, screen, clipboard, other) for `origin`. Answered
    /// `Answer` with this `ask`; no answer by the view's close is no.
    PermissionRequested { view: u32, ask: u32, kind: String, origin: String },
    /// The page's own dialog: answered `Answer` with this `ask` (an alert's
    /// answer is only that it was seen).
    ScriptDialog { view: u32, ask: u32, kind: DialogKind, message: String, text: String },
    /// How many matches `Find` found (0: none).
    Found { view: u32, matches: u32 },
    /// A download begins, waiting for `SaveDownload`: its number, its
    /// address, the name the site suggests; the mark the program asked for it
    /// with (version 33; 0: the page's own doing).
    Download { view: u32, download: u32, uri: String, name: String, mark: u32 },
    /// The download asked for with this mark failed before it could be told
    /// (version 33): why.
    DownloadFailed { view: u32, mark: u32, error: String },
    /// How far a download is, 0 to 1.
    DownloadProgress { download: u32, fraction: f64 },
    /// The downloads' list, newest first (version 28): to a program that
    /// asked, and to every program when it changes (a download began or
    /// ended, one was removed, and a few times a second while any comes).
    /// `others`: they go on if this program closes: another process of its
    /// app is connected too, or the desktop lists them itself. One still
    /// coming says in `why` what is done with it, where that is not merely
    /// coming ("Waiting for USB").
    Downloads { downloads: Vec<DownloadInfo>, others: bool },
    /// A download ended: saved at `path`, or not (`error` says why; empty
    /// error, empty path: canceled).
    DownloadDone { download: u32, path: String, error: String },
    /// Protection's state, to every program when it changes and to one that
    /// asked (version 2).
    /// `sites_off`: the sites Protection is turned off for (version 3; none
    /// from an older service).
    /// `own`: the addresses of the lists that are the person's own, and
    /// `mine`: how many of their own filters are in effect (version 4).
    Protection {
        on: bool,
        state: ProtectionState,
        error: String,
        lists: Vec<ListStatus>,
        sites_off: Vec<String>,
        own: Vec<String>,
        mine: u32,
        /// The lists turned on by name (version 5).
        extras: Vec<String>,
        /// Scriptlets the lists call that the service lacks, each with how
        /// many rules call it, most first (version 8).
        missing: Vec<(String, u32)>,
    },
    /// The site a view shows and whether Protection applies to it (version 2):
    /// when the site changes, or its setting. `keep`: what is kept of its
    /// cookies and data, and `permissions`: its remembered answers, kind and
    /// allowed (version 6; Keep and none from an older service).
    /// `autoplay` (version 7): the site may play sound by itself.
    Site { view: u32, site: String, protection: bool, keep: Keep, permissions: Vec<(String, bool)>, autoplay: bool },
    /// The person's own filters, as asked (version 4).
    MyFilters { text: String },
    /// How many loads Protection has blocked on the view's page so far
    /// (version 5): 0 when a new page starts. Never sent by a WebKit without
    /// our package's patch for it.
    Blocked { view: u32, count: u32 },
    /// What is kept of new sites' cookies and data, the sites with a setting
    /// of their own, and every remembered permission (version 6): to every
    /// program when they change, and to one that asked.
    /// `autoplay`: the sites allowed to play sound by themselves (version 7).
    SiteData {
        default: Keep,
        sites: Vec<(String, Keep)>,
        permissions: Vec<Remembered>,
        autoplay: Vec<String>,
        /// The certificates the person accepted (version 17; empty from an
        /// older service).
        certificates: Vec<AcceptedCert>,
    },
    /// The page went fullscreen (a video's button, requestFullscreen), or
    /// left it (version 7): the program shows the view alone, or as before.
    Fullscreen { view: u32, on: bool },
    /// The page started or stopped playing sound (version 7), and whether
    /// the view is muted.
    Playing { view: u32, audio: bool, muted: bool },
    /// A video or sound on the page could not play its source (version 8):
    /// its address and the type the page gave for it (`video/mp4;
    /// codecs="avc1..."`; empty if none), for the program to name what is
    /// missing; `playable`: the engine can play that type (or the one its
    /// file's ending suggests), so the file itself is at fault.
    MediaUnsupported { view: u32, src: String, kind: String, playable: bool },
    /// What Protection blocked over the last `days` days (today among them),
    /// as asked (version 9): in all, and the sites whose pages it was blocked
    /// on, most first (at most [`MAX_REPORT_SITES`]). Kept by the service on
    /// this computer only; a site's forgotten with its data.
    BlockedReport { days: u32, total: u32, sites: Vec<(String, u32)> },
    /// Trails as asked (version 10), most recently changed first: the open
    /// ones (`query` empty) or the closed ones found; `closed`: how many
    /// closed trails there are in all.
    Trails { query: String, trails: Vec<TrailInfo>, closed: u32 },
    /// A view's page, or part, is watched now (version 11): `watch` its
    /// number, `part` the text of the part (empty: the whole page); or why
    /// not (`error`: nothing selected, a page that cannot be watched).
    Watching { view: u32, watch: u64, part: String, error: String },
    /// What an area asked of with [`WebRequest::WatchArea`] holds (version
    /// 26): the part found, where it is in the page's own units, and its
    /// text as it would be compared; or why there is nothing to watch there
    /// (`error`).
    AreaFound { view: u32, x: f64, y: f64, width: f64, height: f64, part: String, error: String },
    /// The host the view's page is held up by (version 27): its document
    /// is not parsed yet and something it asked of that host has not come
    /// for some seconds. Empty: it waits no more.
    Waiting { view: u32, host: String },
    /// What was kept from the view's page so far (version 27), by host:
    /// the loads Protection blocked, with how many (most first, at most
    /// [`MAX_PAGE_HOSTS`]), and the hosts left out because they were not
    /// answering. Both empty when a new page starts.
    PageReport { view: u32, blocked: Vec<(String, u32)>, left_out: Vec<String> },
    /// Every watch, most recently changed first (version 11): as asked, and
    /// to every program whenever a check finds a change.
    Watches { watches: Vec<WatchInfo> },
    /// The answer to MayUnload (version 13).
    MayUnload { view: u32, ok: bool },
    /// The person asked to go back (or forward) where the page's own history
    /// goes no further (the mouse's side button in the page) (version 14):
    /// the program may have somewhere of its own (a browser's start page).
    NoHistory { view: u32, back: bool },
    /// Bookmarks from the `from`th of `total` on, as asked (version 15), at
    /// `revision`: a program reading them in pages starts over when a later
    /// page's revision differs. `last_folder`: where the star saves.
    Bookmarks { revision: u64, total: u32, from: u32, last_folder: u64, items: Vec<BookmarkInfo> },
    /// The bookmarks changed (version 15), told to every program: those
    /// showing them ask again.
    BookmarksChanged { revision: u64 },
    /// What an import brought in (version 15): bookmarks and folders added,
    /// those already there, and those left out (bookmarklets, queries, past
    /// the limits); or why it could not read the file (`error`).
    Imported { bookmarks: u32, folders: u32, already: u32, skipped: u32, error: String },
    /// History as asked (version 16): from the `from`th visit, newest first;
    /// `more` after these; how many days it is kept (0: all of it).
    Visits { query: String, from: u32, visits: Vec<VisitInfo>, more: bool, days: u32 },
    /// History was cleared (version 16), told to every program: lists of it,
    /// and of trails, are asked for again.
    HistoryCleared,
    /// From when on history was cleared (version 27; 0: all of it), told
    /// with HistoryCleared: what a program keeps of its own of the pages
    /// gone (its tabs' histories for the next start) goes with them.
    ClearedSince { since: u64 },
    /// Pages the person took out of history (version 31), told to every
    /// program: the one at `uri`, or, that empty, every page of `site` and
    /// the sites under it. An older program is told HistoryCleared.
    PagesRemoved { uri: String, site: String },
    /// The view's page at `uri` was refused for its certificate (version
    /// 17): what is wrong with it (GTlsCertificateFlags: 1 no authority
    /// vouches for it, 2 another site's, 4 not yet good, 8 run out, 16 taken
    /// back, 32 made unsafely), and its words. The view shows nothing new;
    /// the program says why, and may ask to accept it.
    CertificateError {
        view: u32,
        uri: String,
        host: String,
        problems: u32,
        subject: String,
        issuer: String,
        not_after: u64,
        fingerprint: String,
    },
    /// The page's certificate, once its connection is known (version 19):
    /// its words, for the site panel. Told after `Security` for an HTTPS page.
    Certificate { view: u32, subject: String, issuer: String, not_after: u64, fingerprint: String },
    /// The page's color, once it has loaded (version 20): vergence-look's
    /// palette analysis of its theme-color (`theme`) or else of the colors
    /// at the top of the page as laid out: hue in degrees, saturation and
    /// highlight (lightness) from 0 to 1. A saturation of 0: no color to take.
    PageColor { view: u32, hue: f64, saturation: f64, highlight: f64, theme: bool },
    /// The view's page took the keyboard (version 21), by a click in it or
    /// as the program asked: nothing of the program's own has it now.
    KeysIn { view: u32 },
    /// The answer to Memory (version 22): bytes the pages of every program
    /// use now, the budget the machine gives them, whether the machine is
    /// short of memory now, and how many live pages there are in all (a
    /// program's share of what to let go: [`let_go`]).
    Memory { used: u64, budget: u64, short: bool, pages: u32 },
    /// Its page process was ended for holding more memory than a page may
    /// (version 22); Crashed follows.
    OverMemory { view: u32 },
    /// Its history both ways and the place scrolled to in each page, as the
    /// engine keeps them, in parts of at most [`STATE_PART`] bytes (`more` on
    /// all but the last), told before MayUnload says yes and before Crashed
    /// (version 22): the program keeps it, and gives it back with
    /// [`WebRequest::RestoreState`] when the page comes again.
    SavedState { view: u32, part: Vec<u8>, more: bool },
    /// Its last frame at half size as PNG, in parts of at most
    /// [`STATE_PART`] bytes (`more` on all but the last), told before
    /// MayUnload says yes (version 22): shown in the page's place, under it,
    /// while it comes again, till its first frame covers it.
    Picture { view: u32, part: Vec<u8>, more: bool },
    /// Its page drew its first frame since it took the last page's place
    /// (version 23): what the view shows is this page from now on, no longer
    /// the one before it.
    Painted { view: u32 },
    /// A trackpad's pinch on its page (version 24): the server tells it to
    /// the page's region, whose engine takes no pinch, so the program has it
    /// to zoom with. `x`, `y`: its center in the view's points; `scale`: the
    /// fingers' spread against the start (as [`crate::window::WinEvent::Gesture`]).
    Pinch { view: u32, x: f64, y: f64, scale: f64, phase: crate::window::GesturePhase },
    /// What the page plays changed (version 25), in any of its frames: a
    /// video that is watched (playing with its sound on, big enough to be
    /// the thing looked at: a muted loop behind a page's heading is not), and
    /// sound that is heard (playing and not muted; [`WebEvent::Playing`]'s
    /// `audio` counts a muted video too).
    Media { view: u32, video: bool, sound: bool },
    /// The pages Back (or Forward) can reach (version 30), nearest first, at
    /// most [`MAX_PLACES`]: each one's address (cut short if long: to show,
    /// not to load) and title; `more` past them. `list` names it for
    /// [`WebRequest::GoTo`].
    Places { view: u32, back: bool, list: u32, places: Vec<(String, String)>, more: bool },
}

impl WebEvent {
    /// The oldest version of the program's side that understands this event
    /// (sent to an older one, it would end the connection).
    pub fn since(&self) -> u32 {
        match self {
            WebEvent::NoHistory { .. } => 14,
            WebEvent::Bookmarks { .. } | WebEvent::BookmarksChanged { .. } | WebEvent::Imported { .. } => 15,
            WebEvent::Visits { .. } | WebEvent::HistoryCleared => 16,
            WebEvent::CertificateError { .. } => 17,
            WebEvent::Certificate { .. } => 19,
            WebEvent::PageColor { .. } => 20,
            WebEvent::KeysIn { .. } => 21,
            WebEvent::Memory { .. }
            | WebEvent::OverMemory { .. }
            | WebEvent::SavedState { .. }
            | WebEvent::Picture { .. } => 22,
            WebEvent::Painted { .. } => 23,
            WebEvent::Pinch { .. } => 24,
            WebEvent::Media { .. } => 25,
            WebEvent::AreaFound { .. } => 26,
            WebEvent::Waiting { .. } | WebEvent::PageReport { .. } | WebEvent::ClearedSince { .. } => 27,
            WebEvent::Downloads { .. } => 28,
            WebEvent::Places { .. } => 30,
            WebEvent::PagesRemoved { .. } => 31,
            WebEvent::DownloadFailed { .. } => 33,
            _ => OLDEST,
        }
    }
}

/// The most bytes of a saved state in one [`WebEvent::SavedState`] or
/// [`WebRequest::RestoreState`] (a frame holds 64 KB), and the most a state
/// may be in all (a longer one is not kept: the page comes back by its
/// address alone).
pub const STATE_PART: usize = 60 * 1024;
pub const MAX_STATE: usize = 4 << 20;

/// A state cut into parts of at most [`STATE_PART`] bytes, each with whether
/// more follow (one empty part for an empty state).
pub fn state_parts(state: &[u8]) -> Vec<(&[u8], bool)> {
    if state.is_empty() {
        return vec![(state, false)];
    }
    let n = state.len().div_ceil(STATE_PART);
    state.chunks(STATE_PART).enumerate().map(|(i, c)| (c, i + 1 < n)).collect()
}

/// How many of a program's `mine` live pages to let go (navigate memory
/// milestone 1), told [`WebEvent::Memory`]'s `used`, `budget`, `short` and
/// `pages` (live pages in all): over the budget, enough of what is over to be
/// under 90% of it (a margin, so pages do not come and go at the line), its
/// share by how many of the pages are its own, in whole pages rounded up;
/// short of memory, one more each time it asks.
pub fn let_go(used: u64, budget: u64, short: bool, pages: u32, mine: u32) -> u32 {
    let mine = mine.min(pages);
    let mut n = 0;
    if mine > 0 && used > budget {
        let per_page = (used / pages as u64).max(1);
        let over = used - budget / 10 * 9;
        let part = over as u128 * mine as u128 / pages as u128;
        n = part.div_ceil(per_page as u128).min(mine as u128) as u32;
    }
    if short && mine > 0 {
        n = (n + 1).min(mine);
    }
    n
}

/// The most sites a [`WebEvent::BlockedReport`] names.
pub const MAX_REPORT_SITES: usize = 50;
/// The most hosts of each kind in a [`WebEvent::PageReport`].
pub const MAX_PAGE_HOSTS: usize = 50;

mod op {
    pub const HELLO: u16 = 1;
    pub const OPEN: u16 = 2;
    pub const LOAD: u16 = 3;
    pub const LOAD_HTML: u16 = 4;
    pub const BACK: u16 = 5;
    pub const FORWARD: u16 = 6;
    pub const RELOAD: u16 = 7;
    pub const STOP: u16 = 8;
    pub const ZOOM: u16 = 9;
    pub const CLOSE: u16 = 10;
    pub const TOP_INSET: u16 = 11;
    pub const EDIT: u16 = 12;
    pub const FIND: u16 = 13;
    pub const CHOOSE: u16 = 14;
    pub const ANSWER: u16 = 15;
    pub const SAVE_DOWNLOAD: u16 = 16;
    pub const PROTECTION_STATUS: u16 = 17;
    pub const SET_PROTECTION: u16 = 18;
    pub const UPDATE_LISTS: u16 = 19;
    pub const SET_SITE_PROTECTION: u16 = 20;
    pub const ADD_LIST: u16 = 21;
    pub const REMOVE_LIST: u16 = 22;
    pub const MY_FILTERS_ASK: u16 = 23;
    pub const SET_MY_FILTERS: u16 = 24;
    pub const SET_EXTRA: u16 = 25;
    pub const SET_SITE_DATA: u16 = 26;
    pub const SET_DATA_DEFAULT: u16 = 27;
    pub const FORGET_SITE: u16 = 28;
    pub const FORGET_PERMISSION: u16 = 29;
    pub const SITE_DATA_STATUS: u16 = 30;
    pub const MUTE: u16 = 31;
    pub const LEAVE_FULLSCREEN: u16 = 32;
    pub const SET_SITE_AUTOPLAY: u16 = 33;
    pub const BLOCKED_REPORT_ASK: u16 = 34;
    pub const TRAILS_ASK: u16 = 35;
    pub const RESUME_TRAIL: u16 = 36;
    pub const RENAME_TRAIL: u16 = 37;
    pub const CLOSE_TRAIL: u16 = 38;
    pub const WATCH: u16 = 39;
    pub const WATCHES_ASK: u16 = 40;
    pub const SET_WATCH: u16 = 41;
    pub const UNWATCH: u16 = 42;
    pub const CHECK_WATCHES: u16 = 43;
    pub const SEEN_WATCHES: u16 = 44;
    pub const SHOWN: u16 = 45;
    pub const MAY_UNLOAD: u16 = 46;
    pub const REMOVE_BRANCH: u16 = 47;
    pub const BOOKMARKS_ASK: u16 = 48;
    pub const ADD_BOOKMARK: u16 = 49;
    pub const EDIT_BOOKMARK: u16 = 50;
    pub const MOVE_BOOKMARK: u16 = 51;
    pub const REMOVE_BOOKMARK: u16 = 52;
    pub const NEW_FOLDER: u16 = 53;
    pub const IMPORT_BOOKMARKS: u16 = 54;
    pub const VISITS_ASK: u16 = 55;
    pub const SET_HISTORY_DAYS: u16 = 56;
    pub const CLEAR_HISTORY: u16 = 57;
    pub const ACCEPT_CERTIFICATE: u16 = 58;
    pub const FORGET_CERTIFICATE: u16 = 59;
    pub const DOWNLOAD_ASK: u16 = 60;
    pub const RELOAD_FRAME: u16 = 61;
    pub const SITE_COLOR: u16 = 62;
    pub const MEMORY_ASK: u16 = 63;
    pub const RESTORE_STATE: u16 = 64;
    pub const RESUME_TRAIL_AT: u16 = 65;
    pub const WATCH_AREA: u16 = 66;
    pub const SAVE_UNLISTED: u16 = 67;
    pub const DOWNLOADS_STATUS: u16 = 68;
    pub const CANCEL_DOWNLOAD: u16 = 69;
    pub const REMOVE_DOWNLOAD: u16 = 70;
    pub const CLEAR_DOWNLOADS: u16 = 71;
    pub const DOWNLOADS_SEEN: u16 = 72;
    pub const SET_PAGES_DARK: u16 = 73;
    pub const PLACES_ASK: u16 = 74;
    pub const GO_TO: u16 = 75;
    pub const REMOVE_PAGE: u16 = 76;
    pub const ADD_BOOKMARK_AT: u16 = 77;

    pub const WELCOME: u16 = 100;
    pub const OPENED: u16 = 101;
    pub const REFUSED: u16 = 102;
    pub const TITLE: u16 = 103;
    pub const ADDRESS: u16 = 104;
    pub const PROGRESS: u16 = 105;
    pub const HISTORY: u16 = 106;
    pub const HOVERED_LINK: u16 = 107;
    pub const CRASHED: u16 = 108;
    pub const CLOSED: u16 = 109;
    pub const SECURITY: u16 = 110;
    pub const LOAD_FAILED: u16 = 111;
    pub const NEW_VIEW_REQUESTED: u16 = 112;
    pub const CLOSE_REQUESTED: u16 = 113;
    pub const CONTEXT_MENU: u16 = 114;
    pub const SELECT_LIST: u16 = 115;
    pub const PERMISSION_REQUESTED: u16 = 116;
    pub const SCRIPT_DIALOG: u16 = 117;
    pub const FOUND: u16 = 118;
    pub const DOWNLOAD: u16 = 119;
    pub const DOWNLOAD_PROGRESS: u16 = 120;
    pub const DOWNLOAD_DONE: u16 = 121;
    pub const PROTECTION: u16 = 122;
    pub const SITE: u16 = 123;
    pub const MY_FILTERS: u16 = 124;
    pub const BLOCKED: u16 = 125;
    pub const SITE_DATA: u16 = 126;
    pub const FULLSCREEN: u16 = 127;
    pub const PLAYING: u16 = 128;
    pub const MEDIA_UNSUPPORTED: u16 = 129;
    pub const BLOCKED_REPORT: u16 = 130;
    pub const TRAILS: u16 = 131;
    pub const WATCHING: u16 = 132;
    pub const WATCHES: u16 = 133;
    pub const MAY_UNLOAD_ANSWER: u16 = 134;
    pub const NO_HISTORY: u16 = 135;
    pub const BOOKMARKS: u16 = 136;
    pub const BOOKMARKS_CHANGED: u16 = 137;
    pub const IMPORTED: u16 = 138;
    pub const VISITS: u16 = 139;
    pub const HISTORY_CLEARED: u16 = 140;
    pub const CERTIFICATE_ERROR: u16 = 141;
    pub const CERTIFICATE: u16 = 142;
    pub const PAGE_COLOR: u16 = 143;
    pub const KEYS_IN: u16 = 144;
    pub const MEMORY: u16 = 145;
    pub const OVER_MEMORY: u16 = 146;
    pub const SAVED_STATE: u16 = 147;
    pub const PICTURE: u16 = 148;
    pub const PAINTED: u16 = 149;
    pub const PINCH: u16 = 150;
    pub const MEDIA: u16 = 151;
    pub const AREA_FOUND: u16 = 152;
    pub const WAITING: u16 = 153;
    pub const PAGE_REPORT: u16 = 154;
    pub const CLEARED_SINCE: u16 = 155;
    pub const DOWNLOADS: u16 = 156;
    pub const PLACES: u16 = 157;
    pub const PAGES_REMOVED: u16 = 158;
    pub const DOWNLOAD_FAILED: u16 = 159;
}

impl WebRequest {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            WebRequest::Hello { min, max, app_id } => {
                let mut e = Encoder::frame(op::HELLO);
                e.u32(*min).u32(*max).str(app_id);
                e
            }
            WebRequest::Open { view, token, policy } => {
                let mut e = Encoder::frame(op::OPEN);
                e.u32(*view).str(token).bool(policy.scripts).bool(policy.protection).bool(policy.trails);
                e
            }
            WebRequest::Load { view, uri } => {
                let mut e = Encoder::frame(op::LOAD);
                e.u32(*view).str(uri);
                e
            }
            WebRequest::LoadHtml { view, html, base } => {
                let mut e = Encoder::frame(op::LOAD_HTML);
                e.u32(*view).str(html).str(base);
                e
            }
            WebRequest::Back { view } => view_only(op::BACK, *view),
            WebRequest::Forward { view } => view_only(op::FORWARD, *view),
            WebRequest::Places { view, back } => {
                let mut e = Encoder::frame(op::PLACES_ASK);
                e.u32(*view).bool(*back);
                e
            }
            WebRequest::GoTo { view, list, index } => {
                let mut e = Encoder::frame(op::GO_TO);
                e.u32(*view).u32(*list).u32(*index);
                e
            }
            WebRequest::Reload { view } => view_only(op::RELOAD, *view),
            WebRequest::Stop { view } => view_only(op::STOP, *view),
            WebRequest::Zoom { view, level, text_only } => {
                let mut e = Encoder::frame(op::ZOOM);
                e.u32(*view).f64(*level).bool(*text_only);
                e
            }
            WebRequest::Close { view } => view_only(op::CLOSE, *view),
            WebRequest::TopInset { view, points } => {
                let mut e = Encoder::frame(op::TOP_INSET);
                e.u32(*view).f64(*points);
                e
            }
            WebRequest::Edit { view, command } => {
                let mut e = Encoder::frame(op::EDIT);
                e.u32(*view).u8(command.to_wire());
                e
            }
            WebRequest::Find { view, text, case_sensitive, backwards } => {
                let mut e = Encoder::frame(op::FIND);
                e.u32(*view).str(text).bool(*case_sensitive).bool(*backwards);
                e
            }
            WebRequest::Choose { view, index } => {
                let mut e = Encoder::frame(op::CHOOSE);
                e.u32(*view).i32(*index);
                e
            }
            WebRequest::Answer { view, ask, yes, text, remember } => {
                let mut e = Encoder::frame(op::ANSWER);
                e.u32(*view).u32(*ask).bool(*yes).str(text).bool(*remember);
                e
            }
            WebRequest::SaveDownload { download, path } => {
                let mut e = Encoder::frame(op::SAVE_DOWNLOAD);
                e.u32(*download).str(path);
                e
            }
            WebRequest::SaveUnlisted { download, path } => {
                let mut e = Encoder::frame(op::SAVE_UNLISTED);
                e.u32(*download).str(path);
                e
            }
            WebRequest::DownloadsStatus => Encoder::frame(op::DOWNLOADS_STATUS),
            WebRequest::CancelDownload { id } => {
                let mut e = Encoder::frame(op::CANCEL_DOWNLOAD);
                e.u32(*id);
                e
            }
            WebRequest::RemoveDownload { id } => {
                let mut e = Encoder::frame(op::REMOVE_DOWNLOAD);
                e.u32(*id);
                e
            }
            WebRequest::ClearDownloads => Encoder::frame(op::CLEAR_DOWNLOADS),
            WebRequest::DownloadsSeen => Encoder::frame(op::DOWNLOADS_SEEN),
            WebRequest::SetPagesDark { dark } => {
                let mut e = Encoder::frame(op::SET_PAGES_DARK);
                e.bool(*dark);
                e
            }
            WebRequest::ProtectionStatus => Encoder::frame(op::PROTECTION_STATUS),
            WebRequest::Memory => Encoder::frame(op::MEMORY_ASK),
            WebRequest::SetProtection { on } => {
                let mut e = Encoder::frame(op::SET_PROTECTION);
                e.bool(*on);
                e
            }
            WebRequest::UpdateLists => Encoder::frame(op::UPDATE_LISTS),
            WebRequest::SetSiteProtection { site, on } => {
                let mut e = Encoder::frame(op::SET_SITE_PROTECTION);
                e.str(site).bool(*on);
                e
            }
            WebRequest::AddList { name, address } => {
                let mut e = Encoder::frame(op::ADD_LIST);
                e.str(name).str(address);
                e
            }
            WebRequest::RemoveList { address } => {
                let mut e = Encoder::frame(op::REMOVE_LIST);
                e.str(address);
                e
            }
            WebRequest::MyFilters => Encoder::frame(op::MY_FILTERS_ASK),
            WebRequest::SetMyFilters { text } => {
                let mut e = Encoder::frame(op::SET_MY_FILTERS);
                e.str(text);
                e
            }
            WebRequest::SetExtra { name, on } => {
                let mut e = Encoder::frame(op::SET_EXTRA);
                e.str(name).bool(*on);
                e
            }
            WebRequest::SetSiteData { site, keep } => {
                let mut e = Encoder::frame(op::SET_SITE_DATA);
                // 255: no setting of its own.
                e.str(site).u8(keep.map_or(255, Keep::to_wire));
                e
            }
            WebRequest::SetDataDefault { keep } => {
                let mut e = Encoder::frame(op::SET_DATA_DEFAULT);
                e.u8(keep.to_wire());
                e
            }
            WebRequest::RemovePage { uri } => {
                let mut e = Encoder::frame(op::REMOVE_PAGE);
                e.str(uri);
                e
            }
            WebRequest::ForgetSite { site } => {
                let mut e = Encoder::frame(op::FORGET_SITE);
                e.str(site);
                e
            }
            WebRequest::ForgetPermission { site, kind } => {
                let mut e = Encoder::frame(op::FORGET_PERMISSION);
                e.str(site).str(kind);
                e
            }
            WebRequest::SiteDataStatus => Encoder::frame(op::SITE_DATA_STATUS),
            WebRequest::BlockedReport => Encoder::frame(op::BLOCKED_REPORT_ASK),
            WebRequest::Trails { query } => {
                let mut e = Encoder::frame(op::TRAILS_ASK);
                e.str(query);
                e
            }
            WebRequest::ResumeTrail { view, trail } => {
                let mut e = Encoder::frame(op::RESUME_TRAIL);
                e.u32(*view).u64(*trail);
                e
            }
            WebRequest::ResumeTrailAt { view, trail, uri } => {
                let mut e = Encoder::frame(op::RESUME_TRAIL_AT);
                e.u32(*view).u64(*trail).str(uri);
                e
            }
            WebRequest::RenameTrail { trail, name } => {
                let mut e = Encoder::frame(op::RENAME_TRAIL);
                e.u64(*trail).str(name);
                e
            }
            WebRequest::CloseTrail { trail } => {
                let mut e = Encoder::frame(op::CLOSE_TRAIL);
                e.u64(*trail);
                e
            }
            WebRequest::RemoveBranch { trail, uri } => {
                let mut e = Encoder::frame(op::REMOVE_BRANCH);
                e.u64(*trail).str(uri);
                e
            }
            WebRequest::Bookmarks { from } => {
                let mut e = Encoder::frame(op::BOOKMARKS_ASK);
                e.u32(*from);
                e
            }
            WebRequest::AddBookmark { folder, name, uri } => {
                let mut e = Encoder::frame(op::ADD_BOOKMARK);
                e.u64(*folder).str(name).str(uri);
                e
            }
            WebRequest::AddBookmarkAt { folder, index, name, uri } => {
                let mut e = Encoder::frame(op::ADD_BOOKMARK_AT);
                e.u64(*folder).u32(*index).str(name).str(uri);
                e
            }
            WebRequest::EditBookmark { id, name, uri } => {
                let mut e = Encoder::frame(op::EDIT_BOOKMARK);
                e.u64(*id).str(name).str(uri);
                e
            }
            WebRequest::MoveBookmark { id, folder, index } => {
                let mut e = Encoder::frame(op::MOVE_BOOKMARK);
                e.u64(*id).u64(*folder).u32(*index);
                e
            }
            WebRequest::RemoveBookmark { id } => {
                let mut e = Encoder::frame(op::REMOVE_BOOKMARK);
                e.u64(*id);
                e
            }
            WebRequest::NewFolder { parent, name } => {
                let mut e = Encoder::frame(op::NEW_FOLDER);
                e.u64(*parent).str(name);
                e
            }
            WebRequest::ImportBookmarks { path } => {
                let mut e = Encoder::frame(op::IMPORT_BOOKMARKS);
                e.str(path);
                e
            }
            WebRequest::Visits { query, from } => {
                let mut e = Encoder::frame(op::VISITS_ASK);
                e.str(query).u32(*from);
                e
            }
            WebRequest::SetHistoryDays { days } => {
                let mut e = Encoder::frame(op::SET_HISTORY_DAYS);
                e.u32(*days);
                e
            }
            WebRequest::ClearHistory { since, keep_named } => {
                let mut e = Encoder::frame(op::CLEAR_HISTORY);
                e.u64(*since).bool(*keep_named);
                e
            }
            WebRequest::AcceptCertificate { view } => {
                let mut e = Encoder::frame(op::ACCEPT_CERTIFICATE);
                e.u32(*view);
                e
            }
            WebRequest::ForgetCertificate { host } => {
                let mut e = Encoder::frame(op::FORGET_CERTIFICATE);
                e.str(host);
                e
            }
            WebRequest::Download { view, uri, mark } => {
                let mut e = Encoder::frame(op::DOWNLOAD_ASK);
                e.u32(*view).str(uri).u32(*mark);
                e
            }
            WebRequest::ReloadFrame { view, uri } => {
                let mut e = Encoder::frame(op::RELOAD_FRAME);
                e.u32(*view).str(uri);
                e
            }
            WebRequest::SiteColor { view, on } => {
                let mut e = Encoder::frame(op::SITE_COLOR);
                e.u32(*view).bool(*on);
                e
            }
            WebRequest::RestoreState { view, part, more, fallback } => {
                let mut e = Encoder::frame(op::RESTORE_STATE);
                e.u32(*view).bytes(part).bool(*more).str(fallback);
                e
            }
            WebRequest::Watch { view, part } => {
                let mut e = Encoder::frame(op::WATCH);
                e.u32(*view).bool(*part);
                e
            }
            WebRequest::WatchArea { view, x, y, width, height, confirm } => {
                let mut e = Encoder::frame(op::WATCH_AREA);
                e.u32(*view).f64(*x).f64(*y).f64(*width).f64(*height).bool(*confirm);
                e
            }
            WebRequest::Watches => Encoder::frame(op::WATCHES_ASK),
            WebRequest::SetWatch { watch, every, notify } => {
                let mut e = Encoder::frame(op::SET_WATCH);
                e.u64(*watch).u8(every.to_wire()).bool(*notify);
                e
            }
            WebRequest::Unwatch { watch } => {
                let mut e = Encoder::frame(op::UNWATCH);
                e.u64(*watch);
                e
            }
            WebRequest::CheckWatches => Encoder::frame(op::CHECK_WATCHES),
            WebRequest::SeenWatches => Encoder::frame(op::SEEN_WATCHES),
            WebRequest::Mute { view, muted } => {
                let mut e = Encoder::frame(op::MUTE);
                e.u32(*view).bool(*muted);
                e
            }
            WebRequest::LeaveFullscreen { view } => view_only(op::LEAVE_FULLSCREEN, *view),
            WebRequest::Shown { view, shown } => {
                let mut e = Encoder::frame(op::SHOWN);
                e.u32(*view).bool(*shown);
                e
            }
            WebRequest::MayUnload { view } => view_only(op::MAY_UNLOAD, *view),
            WebRequest::SetSiteAutoplay { site, allow } => {
                let mut e = Encoder::frame(op::SET_SITE_AUTOPLAY);
                e.str(site).bool(*allow);
                e
            }
        };
        e.finish()
    }

    pub fn decode(frame: &Frame) -> Result<WebRequest, WireError> {
        let mut d = Decoder::new(&frame.payload);
        Ok(match frame.opcode {
            op::HELLO => WebRequest::Hello { min: d.u32()?, max: d.u32()?, app_id: d.str()? },
            op::OPEN => {
                let (view, token, scripts) = (d.u32()?, d.str()?, d.bool()?);
                let protection = if d.at_end() { true } else { d.bool()? };
                let trails = if d.at_end() { false } else { d.bool()? };
                WebRequest::Open { view, token, policy: Policy { scripts, protection, trails } }
            }
            op::LOAD => WebRequest::Load { view: d.u32()?, uri: d.str()? },
            op::LOAD_HTML => WebRequest::LoadHtml { view: d.u32()?, html: d.str()?, base: d.str()? },
            op::BACK => WebRequest::Back { view: d.u32()? },
            op::FORWARD => WebRequest::Forward { view: d.u32()? },
            op::PLACES_ASK => WebRequest::Places { view: d.u32()?, back: d.bool()? },
            op::GO_TO => WebRequest::GoTo { view: d.u32()?, list: d.u32()?, index: d.u32()? },
            op::RELOAD => WebRequest::Reload { view: d.u32()? },
            op::STOP => WebRequest::Stop { view: d.u32()? },
            op::ZOOM => {
                let (view, level) = (d.u32()?, finite(d.f64()?, "zoom")?);
                let text_only = if d.at_end() { false } else { d.bool()? };
                WebRequest::Zoom { view, level, text_only }
            }
            op::CLOSE => WebRequest::Close { view: d.u32()? },
            op::TOP_INSET => WebRequest::TopInset { view: d.u32()?, points: finite(d.f64()?, "inset")? },
            op::EDIT => WebRequest::Edit { view: d.u32()?, command: EditCommand::from_wire(d.u8()?)? },
            op::FIND => {
                WebRequest::Find { view: d.u32()?, text: d.str()?, case_sensitive: d.bool()?, backwards: d.bool()? }
            }
            op::CHOOSE => WebRequest::Choose { view: d.u32()?, index: d.i32()? },
            op::ANSWER => {
                let (view, ask, yes, text) = (d.u32()?, d.u32()?, d.bool()?, d.str()?);
                let remember = if d.at_end() { false } else { d.bool()? };
                WebRequest::Answer { view, ask, yes, text, remember }
            }
            op::SAVE_DOWNLOAD => WebRequest::SaveDownload { download: d.u32()?, path: d.str()? },
            op::SAVE_UNLISTED => WebRequest::SaveUnlisted { download: d.u32()?, path: d.str()? },
            op::DOWNLOADS_STATUS => WebRequest::DownloadsStatus,
            op::CANCEL_DOWNLOAD => WebRequest::CancelDownload { id: d.u32()? },
            op::REMOVE_DOWNLOAD => WebRequest::RemoveDownload { id: d.u32()? },
            op::CLEAR_DOWNLOADS => WebRequest::ClearDownloads,
            op::DOWNLOADS_SEEN => WebRequest::DownloadsSeen,
            op::SET_PAGES_DARK => WebRequest::SetPagesDark { dark: d.bool()? },
            op::PROTECTION_STATUS => WebRequest::ProtectionStatus,
            op::MEMORY_ASK => WebRequest::Memory,
            op::SET_PROTECTION => WebRequest::SetProtection { on: d.bool()? },
            op::UPDATE_LISTS => WebRequest::UpdateLists,
            op::SET_SITE_PROTECTION => WebRequest::SetSiteProtection { site: d.str()?, on: d.bool()? },
            op::ADD_LIST => WebRequest::AddList { name: d.str()?, address: d.str()? },
            op::REMOVE_LIST => WebRequest::RemoveList { address: d.str()? },
            op::MY_FILTERS_ASK => WebRequest::MyFilters,
            op::SET_MY_FILTERS => WebRequest::SetMyFilters { text: d.str()? },
            op::SET_EXTRA => WebRequest::SetExtra { name: d.str()?, on: d.bool()? },
            op::SET_SITE_DATA => {
                let site = d.str()?;
                let keep = match d.u8()? {
                    255 => None,
                    v => Some(Keep::from_wire(v)?),
                };
                WebRequest::SetSiteData { site, keep }
            }
            op::SET_DATA_DEFAULT => WebRequest::SetDataDefault { keep: Keep::from_wire(d.u8()?)? },
            op::REMOVE_PAGE => WebRequest::RemovePage { uri: d.str()? },
            op::FORGET_SITE => WebRequest::ForgetSite { site: d.str()? },
            op::FORGET_PERMISSION => WebRequest::ForgetPermission { site: d.str()?, kind: d.str()? },
            op::SITE_DATA_STATUS => WebRequest::SiteDataStatus,
            op::BLOCKED_REPORT_ASK => WebRequest::BlockedReport,
            op::TRAILS_ASK => WebRequest::Trails { query: d.str()? },
            op::RESUME_TRAIL => WebRequest::ResumeTrail { view: d.u32()?, trail: d.u64()? },
            op::RESUME_TRAIL_AT => WebRequest::ResumeTrailAt { view: d.u32()?, trail: d.u64()?, uri: d.str()? },
            op::RENAME_TRAIL => WebRequest::RenameTrail { trail: d.u64()?, name: d.str()? },
            op::CLOSE_TRAIL => WebRequest::CloseTrail { trail: d.u64()? },
            op::WATCH => WebRequest::Watch { view: d.u32()?, part: d.bool()? },
            op::WATCH_AREA => WebRequest::WatchArea {
                view: d.u32()?,
                x: d.f64()?,
                y: d.f64()?,
                width: d.f64()?,
                height: d.f64()?,
                confirm: d.bool()?,
            },
            op::WATCHES_ASK => WebRequest::Watches,
            op::SET_WATCH => {
                WebRequest::SetWatch { watch: d.u64()?, every: Every::from_wire(d.u8()?)?, notify: d.bool()? }
            }
            op::UNWATCH => WebRequest::Unwatch { watch: d.u64()? },
            op::CHECK_WATCHES => WebRequest::CheckWatches,
            op::SEEN_WATCHES => WebRequest::SeenWatches,
            op::MUTE => WebRequest::Mute { view: d.u32()?, muted: d.bool()? },
            op::LEAVE_FULLSCREEN => WebRequest::LeaveFullscreen { view: d.u32()? },
            op::SHOWN => WebRequest::Shown { view: d.u32()?, shown: d.bool()? },
            op::MAY_UNLOAD => WebRequest::MayUnload { view: d.u32()? },
            op::REMOVE_BRANCH => WebRequest::RemoveBranch { trail: d.u64()?, uri: d.str()? },
            op::BOOKMARKS_ASK => WebRequest::Bookmarks { from: d.u32()? },
            op::ADD_BOOKMARK => WebRequest::AddBookmark { folder: d.u64()?, name: d.str()?, uri: d.str()? },
            op::ADD_BOOKMARK_AT => {
                WebRequest::AddBookmarkAt { folder: d.u64()?, index: d.u32()?, name: d.str()?, uri: d.str()? }
            }
            op::EDIT_BOOKMARK => WebRequest::EditBookmark { id: d.u64()?, name: d.str()?, uri: d.str()? },
            op::MOVE_BOOKMARK => WebRequest::MoveBookmark { id: d.u64()?, folder: d.u64()?, index: d.u32()? },
            op::REMOVE_BOOKMARK => WebRequest::RemoveBookmark { id: d.u64()? },
            op::NEW_FOLDER => WebRequest::NewFolder { parent: d.u64()?, name: d.str()? },
            op::IMPORT_BOOKMARKS => WebRequest::ImportBookmarks { path: d.str()? },
            op::VISITS_ASK => WebRequest::Visits { query: d.str()?, from: d.u32()? },
            op::SET_HISTORY_DAYS => WebRequest::SetHistoryDays { days: d.u32()? },
            op::CLEAR_HISTORY => WebRequest::ClearHistory { since: d.u64()?, keep_named: d.bool()? },
            op::ACCEPT_CERTIFICATE => WebRequest::AcceptCertificate { view: d.u32()? },
            op::FORGET_CERTIFICATE => WebRequest::ForgetCertificate { host: d.str()? },
            op::DOWNLOAD_ASK => {
                let (view, uri) = (d.u32()?, d.str()?);
                WebRequest::Download { view, uri, mark: if d.at_end() { 0 } else { d.u32()? } }
            }
            op::RELOAD_FRAME => WebRequest::ReloadFrame { view: d.u32()?, uri: d.str()? },
            op::SITE_COLOR => WebRequest::SiteColor { view: d.u32()?, on: d.bool()? },
            op::RESTORE_STATE => WebRequest::RestoreState {
                view: d.u32()?,
                part: d.bytes()?.to_vec(),
                more: d.bool()?,
                fallback: d.str()?,
            },
            op::SET_SITE_AUTOPLAY => WebRequest::SetSiteAutoplay { site: d.str()?, allow: d.bool()? },
            other => return Err(WireError::UnknownOpcode(other)),
        })
    }
}

impl WebEvent {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            WebEvent::Welcome { version } => {
                let mut e = Encoder::frame(op::WELCOME);
                e.u32(*version);
                e
            }
            WebEvent::Opened { view } => view_only(op::OPENED, *view),
            WebEvent::Refused { view, reason } => view_str(op::REFUSED, *view, reason),
            WebEvent::Title { view, title } => view_str(op::TITLE, *view, title),
            WebEvent::Address { view, uri } => view_str(op::ADDRESS, *view, uri),
            WebEvent::Progress { view, fraction, loading } => {
                let mut e = Encoder::frame(op::PROGRESS);
                e.u32(*view).f64(*fraction).bool(*loading);
                e
            }
            WebEvent::History { view, back, forward } => {
                let mut e = Encoder::frame(op::HISTORY);
                e.u32(*view).bool(*back).bool(*forward);
                e
            }
            WebEvent::HoveredLink { view, uri } => view_str(op::HOVERED_LINK, *view, uri),
            WebEvent::Crashed { view } => view_only(op::CRASHED, *view),
            WebEvent::Closed { view } => view_only(op::CLOSED, *view),
            WebEvent::Security { view, level } => {
                let mut e = Encoder::frame(op::SECURITY);
                e.u32(*view).u8(level.to_wire());
                e
            }
            WebEvent::LoadFailed { view, uri, message } => {
                let mut e = Encoder::frame(op::LOAD_FAILED);
                e.u32(*view).str(uri).str(message);
                e
            }
            WebEvent::NewViewRequested { view, uri, user, behind } => {
                let mut e = Encoder::frame(op::NEW_VIEW_REQUESTED);
                e.u32(*view).str(uri).bool(*user).bool(*behind);
                e
            }
            WebEvent::CloseRequested { view } => view_only(op::CLOSE_REQUESTED, *view),
            WebEvent::ContextMenu {
                view,
                x,
                y,
                link,
                image,
                media,
                editable,
                selection,
                frame,
                frame_title,
                selected,
            } => {
                let mut e = Encoder::frame(op::CONTEXT_MENU);
                e.u32(*view).f64(*x).f64(*y).str(link).str(image).str(media).bool(*editable).bool(*selection);
                // Version 18's frame, then version 24's selected text, at the
                // end (an older program stops before them).
                e.str(frame).str(frame_title).str(selected);
                e
            }
            WebEvent::SelectList { view, x, y, width, height, items } => {
                let mut e = Encoder::frame(op::SELECT_LIST);
                e.u32(*view).f64(*x).f64(*y).f64(*width).f64(*height).count(items.len());
                for i in items {
                    e.str(&i.label).bool(i.enabled).bool(i.selected).bool(i.group_label).bool(i.group_child);
                }
                e
            }
            WebEvent::PermissionRequested { view, ask, kind, origin } => {
                let mut e = Encoder::frame(op::PERMISSION_REQUESTED);
                e.u32(*view).u32(*ask).str(kind).str(origin);
                e
            }
            WebEvent::ScriptDialog { view, ask, kind, message, text } => {
                let mut e = Encoder::frame(op::SCRIPT_DIALOG);
                e.u32(*view).u32(*ask).u8(kind.to_wire()).str(message).str(text);
                e
            }
            WebEvent::Found { view, matches } => {
                let mut e = Encoder::frame(op::FOUND);
                e.u32(*view).u32(*matches);
                e
            }
            WebEvent::Download { view, download, uri, name, mark } => {
                let mut e = Encoder::frame(op::DOWNLOAD);
                e.u32(*view).u32(*download).str(uri).str(name).u32(*mark);
                e
            }
            WebEvent::DownloadFailed { view, mark, error } => {
                let mut e = Encoder::frame(op::DOWNLOAD_FAILED);
                e.u32(*view).u32(*mark).str(error);
                e
            }
            WebEvent::Downloads { downloads, others } => {
                let mut e = Encoder::frame(op::DOWNLOADS);
                e.bool(*others).count(downloads.len().min(MAX_DOWNLOADS));
                for i in downloads.iter().take(MAX_DOWNLOADS) {
                    e.u32(i.id).str(&i.path).str(&i.uri).u64(i.began).u64(i.ended).u8(i.state.to_wire());
                    e.f64(i.fraction).u64(i.received).u64(i.total).str(&i.why).bool(i.seen);
                }
                e
            }
            WebEvent::DownloadProgress { download, fraction } => {
                let mut e = Encoder::frame(op::DOWNLOAD_PROGRESS);
                e.u32(*download).f64(*fraction);
                e
            }
            WebEvent::DownloadDone { download, path, error } => {
                let mut e = Encoder::frame(op::DOWNLOAD_DONE);
                e.u32(*download).str(path).str(error);
                e
            }
            WebEvent::Protection { on, state, error, lists, sites_off, own, mine, extras, missing } => {
                let mut e = Encoder::frame(op::PROTECTION);
                e.bool(*on).u8(state.to_wire()).str(error).count(lists.len());
                for l in lists {
                    e.str(&l.name).str(&l.address).u32(l.filters).u32(l.carried).u64(l.updated).str(&l.error);
                }
                e.count(sites_off.len());
                for s in sites_off {
                    e.str(s);
                }
                e.count(own.len());
                for s in own {
                    e.str(s);
                }
                e.u32(*mine);
                e.count(extras.len());
                for x in extras {
                    e.str(x);
                }
                e.count(missing.len());
                for (name, n) in missing {
                    e.str(name).u32(*n);
                }
                e
            }
            WebEvent::MyFilters { text } => {
                let mut e = Encoder::frame(op::MY_FILTERS);
                e.str(text);
                e
            }
            WebEvent::Blocked { view, count } => {
                let mut e = Encoder::frame(op::BLOCKED);
                e.u32(*view).u32(*count);
                e
            }
            WebEvent::Site { view, site, protection, keep, permissions, autoplay } => {
                let mut e = Encoder::frame(op::SITE);
                e.u32(*view).str(site).bool(*protection).u8(keep.to_wire()).count(permissions.len());
                for (kind, allow) in permissions {
                    e.str(kind).bool(*allow);
                }
                e.bool(*autoplay);
                e
            }
            WebEvent::Fullscreen { view, on } => {
                let mut e = Encoder::frame(op::FULLSCREEN);
                e.u32(*view).bool(*on);
                e
            }
            WebEvent::Playing { view, audio, muted } => {
                let mut e = Encoder::frame(op::PLAYING);
                e.u32(*view).bool(*audio).bool(*muted);
                e
            }
            WebEvent::Watching { view, watch, part, error } => {
                let mut e = Encoder::frame(op::WATCHING);
                e.u32(*view).u64(*watch).str(part).str(error);
                e
            }
            WebEvent::AreaFound { view, x, y, width, height, part, error } => {
                let mut e = Encoder::frame(op::AREA_FOUND);
                e.u32(*view).f64(*x).f64(*y).f64(*width).f64(*height).str(part).str(error);
                e
            }
            WebEvent::Waiting { view, host } => {
                let mut e = Encoder::frame(op::WAITING);
                e.u32(*view).str(host);
                e
            }
            WebEvent::PageReport { view, blocked, left_out } => {
                let mut e = Encoder::frame(op::PAGE_REPORT);
                e.u32(*view).count(blocked.len().min(MAX_PAGE_HOSTS));
                for (host, count) in blocked.iter().take(MAX_PAGE_HOSTS) {
                    e.str(host).u32(*count);
                }
                e.count(left_out.len().min(MAX_PAGE_HOSTS));
                for host in left_out.iter().take(MAX_PAGE_HOSTS) {
                    e.str(host);
                }
                e
            }
            WebEvent::MayUnload { view, ok } => {
                let mut e = Encoder::frame(op::MAY_UNLOAD_ANSWER);
                e.u32(*view).bool(*ok);
                e
            }
            WebEvent::NoHistory { view, back } => {
                let mut e = Encoder::frame(op::NO_HISTORY);
                e.u32(*view).bool(*back);
                e
            }
            WebEvent::Bookmarks { revision, total, from, last_folder, items } => {
                let mut e = Encoder::frame(op::BOOKMARKS);
                e.u64(*revision).u32(*total).u32(*from).u64(*last_folder);
                e.count(items.len().min(MAX_BOOKMARKS));
                for b in items.iter().take(MAX_BOOKMARKS) {
                    e.u64(b.id).u64(b.parent).bool(b.folder).str(&b.name).str(&b.uri).u64(b.added);
                }
                e
            }
            WebEvent::BookmarksChanged { revision } => {
                let mut e = Encoder::frame(op::BOOKMARKS_CHANGED);
                e.u64(*revision);
                e
            }
            WebEvent::Imported { bookmarks, folders, already, skipped, error } => {
                let mut e = Encoder::frame(op::IMPORTED);
                e.u32(*bookmarks).u32(*folders).u32(*already).u32(*skipped).str(error);
                e
            }
            WebEvent::Visits { query, from, visits, more, days } => {
                let mut e = Encoder::frame(op::VISITS);
                e.str(query).u32(*from).bool(*more).u32(*days).count(visits.len().min(MAX_VISITS));
                for v in visits.iter().take(MAX_VISITS) {
                    e.str(&v.uri).str(&v.title).u64(v.at).u64(v.trail);
                }
                e
            }
            WebEvent::HistoryCleared => Encoder::frame(op::HISTORY_CLEARED),
            WebEvent::PagesRemoved { uri, site } => {
                let mut e = Encoder::frame(op::PAGES_REMOVED);
                e.str(uri).str(site);
                e
            }
            WebEvent::ClearedSince { since } => {
                let mut e = Encoder::frame(op::CLEARED_SINCE);
                e.u64(*since);
                e
            }
            WebEvent::PageColor { view, hue, saturation, highlight, theme } => {
                let mut e = Encoder::frame(op::PAGE_COLOR);
                e.u32(*view).f64(*hue).f64(*saturation).f64(*highlight).bool(*theme);
                e
            }
            WebEvent::KeysIn { view } => view_only(op::KEYS_IN, *view),
            WebEvent::Painted { view } => view_only(op::PAINTED, *view),
            WebEvent::Media { view, video, sound } => {
                let mut e = Encoder::frame(op::MEDIA);
                e.u32(*view).bool(*video).bool(*sound);
                e
            }
            WebEvent::Pinch { view, x, y, scale, phase } => {
                use crate::window::GesturePhase as P;
                let phase = match phase {
                    P::Begin => 0,
                    P::Update => 1,
                    P::End => 2,
                    P::Cancel => 3,
                };
                let mut e = Encoder::frame(op::PINCH);
                e.u32(*view).f64(*x).f64(*y).f64(*scale).u8(phase);
                e
            }
            WebEvent::OverMemory { view } => view_only(op::OVER_MEMORY, *view),
            WebEvent::Places { view, back, list, places, more } => {
                let mut e = Encoder::frame(op::PLACES);
                e.u32(*view).bool(*back).u32(*list).bool(*more);
                e.count(places.len().min(MAX_PLACES));
                for (uri, title) in places.iter().take(MAX_PLACES) {
                    e.str(uri).str(title);
                }
                e
            }
            WebEvent::SavedState { view, part, more } => {
                let mut e = Encoder::frame(op::SAVED_STATE);
                e.u32(*view).bytes(part).bool(*more);
                e
            }
            WebEvent::Picture { view, part, more } => {
                let mut e = Encoder::frame(op::PICTURE);
                e.u32(*view).bytes(part).bool(*more);
                e
            }
            WebEvent::Memory { used, budget, short, pages } => {
                let mut e = Encoder::frame(op::MEMORY);
                e.u64(*used).u64(*budget).bool(*short).u32(*pages);
                e
            }
            WebEvent::Certificate { view, subject, issuer, not_after, fingerprint } => {
                let mut e = Encoder::frame(op::CERTIFICATE);
                e.u32(*view).str(subject).str(issuer).u64(*not_after).str(fingerprint);
                e
            }
            WebEvent::CertificateError { view, uri, host, problems, subject, issuer, not_after, fingerprint } => {
                let mut e = Encoder::frame(op::CERTIFICATE_ERROR);
                e.u32(*view).str(uri).str(host).u32(*problems).str(subject).str(issuer).u64(*not_after);
                e.str(fingerprint);
                e
            }
            WebEvent::Watches { watches } => {
                let mut e = Encoder::frame(op::WATCHES);
                e.count(watches.len().min(MAX_WATCHES));
                let cut = |s: &str| -> String { s.chars().take(MAX_CHANGE_TEXT).collect() };
                for w in watches.iter().take(MAX_WATCHES) {
                    e.u64(w.id).str(&w.uri).str(&w.title).str(&cut(&w.part)).u8(w.every.to_wire()).bool(w.notify);
                    e.u64(w.checked).u64(w.changed).str(&cut(&w.before)).str(&cut(&w.after)).bool(w.seen);
                    e.str(&w.error);
                }
                e
            }
            WebEvent::Trails { query, trails, closed } => {
                let mut e = Encoder::frame(op::TRAILS);
                e.str(query).u32(*closed).count(trails.len().min(MAX_TRAILS));
                for t in trails.iter().take(MAX_TRAILS) {
                    e.u64(t.id).str(&t.name).u32(t.last).u64(t.updated).bool(t.closed);
                    e.count(t.pages.len().min(MAX_TRAIL_PAGES));
                    for (uri, title) in t.pages.iter().take(MAX_TRAIL_PAGES) {
                        e.str(uri).str(title);
                    }
                }
                // Each trail's branches after them all (version 14: an older
                // program stops before them).
                for t in trails.iter().take(MAX_TRAILS) {
                    let n = t.pages.len().min(MAX_TRAIL_PAGES);
                    e.count(n);
                    for i in 0..n {
                        e.bool(t.branched.get(i).copied().unwrap_or(false));
                    }
                }
                e
            }
            WebEvent::BlockedReport { days, total, sites } => {
                let mut e = Encoder::frame(op::BLOCKED_REPORT);
                e.u32(*days).u32(*total).count(sites.len().min(MAX_REPORT_SITES));
                for (site, n) in sites.iter().take(MAX_REPORT_SITES) {
                    e.str(site).u32(*n);
                }
                e
            }
            WebEvent::MediaUnsupported { view, src, kind, playable } => {
                let mut e = Encoder::frame(op::MEDIA_UNSUPPORTED);
                e.u32(*view).str(src).str(kind).bool(*playable);
                e
            }
            WebEvent::SiteData { default, sites, permissions, autoplay, certificates } => {
                let mut e = Encoder::frame(op::SITE_DATA);
                e.u8(default.to_wire()).count(sites.len());
                for (site, keep) in sites {
                    e.str(site).u8(keep.to_wire());
                }
                e.count(permissions.len());
                for p in permissions {
                    e.str(&p.site).str(&p.kind).bool(p.allow);
                }
                e.count(autoplay.len());
                for site in autoplay {
                    e.str(site);
                }
                // Version 17's certificates at the end.
                e.count(certificates.len().min(MAX_CERTS));
                for c in certificates.iter().take(MAX_CERTS) {
                    e.str(&c.host).str(&c.fingerprint).u64(c.not_after);
                }
                e
            }
        };
        e.finish()
    }

    pub fn decode(frame: &Frame) -> Result<WebEvent, WireError> {
        let mut d = Decoder::new(&frame.payload);
        Ok(match frame.opcode {
            op::WELCOME => WebEvent::Welcome { version: d.u32()? },
            op::OPENED => WebEvent::Opened { view: d.u32()? },
            op::REFUSED => WebEvent::Refused { view: d.u32()?, reason: d.str()? },
            op::TITLE => WebEvent::Title { view: d.u32()?, title: d.str()? },
            op::ADDRESS => WebEvent::Address { view: d.u32()?, uri: d.str()? },
            op::PROGRESS => {
                WebEvent::Progress { view: d.u32()?, fraction: finite(d.f64()?, "progress")?, loading: d.bool()? }
            }
            op::HISTORY => WebEvent::History { view: d.u32()?, back: d.bool()?, forward: d.bool()? },
            op::HOVERED_LINK => WebEvent::HoveredLink { view: d.u32()?, uri: d.str()? },
            op::CRASHED => WebEvent::Crashed { view: d.u32()? },
            op::CLOSED => WebEvent::Closed { view: d.u32()? },
            op::SECURITY => WebEvent::Security { view: d.u32()?, level: Security::from_wire(d.u8()?)? },
            op::LOAD_FAILED => WebEvent::LoadFailed { view: d.u32()?, uri: d.str()?, message: d.str()? },
            op::NEW_VIEW_REQUESTED => {
                let (view, uri, user) = (d.u32()?, d.str()?, d.bool()?);
                let behind = if d.at_end() { false } else { d.bool()? };
                WebEvent::NewViewRequested { view, uri, user, behind }
            }
            op::CLOSE_REQUESTED => WebEvent::CloseRequested { view: d.u32()? },
            op::CONTEXT_MENU => WebEvent::ContextMenu {
                view: d.u32()?,
                x: finite(d.f64()?, "x")?,
                y: finite(d.f64()?, "y")?,
                link: d.str()?,
                image: d.str()?,
                media: d.str()?,
                editable: d.bool()?,
                selection: d.bool()?,
                frame: if d.at_end() { String::new() } else { d.str()? },
                frame_title: if d.at_end() { String::new() } else { d.str()? },
                selected: if d.at_end() { String::new() } else { d.str()? },
            },
            op::SELECT_LIST => {
                let (view, x, y) = (d.u32()?, finite(d.f64()?, "x")?, finite(d.f64()?, "y")?);
                let (width, height) = (finite(d.f64()?, "width")?, finite(d.f64()?, "height")?);
                // Each line is at least its label's length and four flags.
                let n = d.count(8)?;
                if n > MAX_SELECT_ITEMS {
                    return Err(WireError::TooLong(n));
                }
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(SelectItem {
                        label: d.str()?,
                        enabled: d.bool()?,
                        selected: d.bool()?,
                        group_label: d.bool()?,
                        group_child: d.bool()?,
                    });
                }
                WebEvent::SelectList { view, x, y, width, height, items }
            }
            op::PERMISSION_REQUESTED => {
                WebEvent::PermissionRequested { view: d.u32()?, ask: d.u32()?, kind: d.str()?, origin: d.str()? }
            }
            op::SCRIPT_DIALOG => WebEvent::ScriptDialog {
                view: d.u32()?,
                ask: d.u32()?,
                kind: DialogKind::from_wire(d.u8()?)?,
                message: d.str()?,
                text: d.str()?,
            },
            op::FOUND => WebEvent::Found { view: d.u32()?, matches: d.u32()? },
            op::DOWNLOAD => {
                let (view, download, uri, name) = (d.u32()?, d.u32()?, d.str()?, d.str()?);
                WebEvent::Download { view, download, uri, name, mark: if d.at_end() { 0 } else { d.u32()? } }
            }
            op::DOWNLOAD_FAILED => WebEvent::DownloadFailed { view: d.u32()?, mark: d.u32()?, error: d.str()? },
            op::DOWNLOAD_PROGRESS => {
                WebEvent::DownloadProgress { download: d.u32()?, fraction: finite(d.f64()?, "progress")? }
            }
            op::DOWNLOAD_DONE => WebEvent::DownloadDone { download: d.u32()?, path: d.str()?, error: d.str()? },
            op::DOWNLOADS => {
                let others = d.bool()?;
                let n = d.count(58)?;
                if n > MAX_DOWNLOADS {
                    return Err(WireError::TooLong(n));
                }
                let mut downloads = Vec::with_capacity(n);
                for _ in 0..n {
                    let (id, path, uri, began, ended) = (d.u32()?, d.str()?, d.str()?, d.u64()?, d.u64()?);
                    let state = DownloadState::from_wire(d.u8()?)?;
                    let (fraction, received, total) = (finite(d.f64()?, "progress")?, d.u64()?, d.u64()?);
                    let (why, seen) = (d.str()?, d.bool()?);
                    downloads.push(DownloadInfo {
                        id,
                        path,
                        uri,
                        began,
                        ended,
                        state,
                        fraction,
                        received,
                        total,
                        why,
                        seen,
                    });
                }
                WebEvent::Downloads { downloads, others }
            }
            op::PROTECTION => {
                let (on, state, error) = (d.bool()?, ProtectionState::from_wire(d.u8()?)?, d.str()?);
                // Each list is at least its two strings' lengths, its numbers and its error's length.
                let n = d.count(4 + 4 + 4 + 4 + 8 + 4)?;
                if n > MAX_LISTS {
                    return Err(WireError::TooLong(n));
                }
                let mut lists = Vec::with_capacity(n);
                for _ in 0..n {
                    lists.push(ListStatus {
                        name: d.str()?,
                        address: d.str()?,
                        filters: d.u32()?,
                        carried: d.u32()?,
                        updated: d.u64()?,
                        error: d.str()?,
                    });
                }
                // Version 3's sites, at the end (none from an older service).
                let mut sites_off = Vec::new();
                if !d.at_end() {
                    let n = d.count(4)?;
                    if n > MAX_SITES {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        sites_off.push(d.str()?);
                    }
                }
                // Version 4's own lists and filters, at the end.
                let (mut own, mut mine) = (Vec::new(), 0);
                if !d.at_end() {
                    let n = d.count(4)?;
                    if n > MAX_LISTS {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        own.push(d.str()?);
                    }
                    mine = d.u32()?;
                }
                // Version 5's lists turned on by name.
                let mut extras = Vec::new();
                if !d.at_end() {
                    let n = d.count(4)?;
                    if n > MAX_LISTS {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        extras.push(d.str()?);
                    }
                }
                // Version 8's missing scriptlets.
                let mut missing = Vec::new();
                if !d.at_end() {
                    let n = d.count(8)?;
                    if n > MAX_LISTS {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        missing.push((d.str()?, d.u32()?));
                    }
                }
                WebEvent::Protection { on, state, error, lists, sites_off, own, mine, extras, missing }
            }
            op::SITE => {
                let (view, site, protection) = (d.u32()?, d.str()?, d.bool()?);
                // Version 6's data setting and permissions, at the end.
                let (mut keep, mut permissions) = (Keep::Keep, Vec::new());
                if !d.at_end() {
                    keep = Keep::from_wire(d.u8()?)?;
                    // Each is at least its kind's length and a flag.
                    let n = d.count(5)?;
                    if n > MAX_SITE_DATA {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        permissions.push((d.str()?, d.bool()?));
                    }
                }
                // Version 7's autoplay, at the end.
                let autoplay = if d.at_end() { false } else { d.bool()? };
                WebEvent::Site { view, site, protection, keep, permissions, autoplay }
            }
            op::FULLSCREEN => WebEvent::Fullscreen { view: d.u32()?, on: d.bool()? },
            op::PLAYING => WebEvent::Playing { view: d.u32()?, audio: d.bool()?, muted: d.bool()? },
            op::MEDIA_UNSUPPORTED => {
                WebEvent::MediaUnsupported { view: d.u32()?, src: d.str()?, kind: d.str()?, playable: d.bool()? }
            }
            op::SITE_DATA => {
                let default = Keep::from_wire(d.u8()?)?;
                let n = d.count(5)?;
                if n > MAX_SITE_DATA {
                    return Err(WireError::TooLong(n));
                }
                let mut sites = Vec::with_capacity(n);
                for _ in 0..n {
                    sites.push((d.str()?, Keep::from_wire(d.u8()?)?));
                }
                let n = d.count(9)?;
                if n > MAX_SITE_DATA {
                    return Err(WireError::TooLong(n));
                }
                let mut permissions = Vec::with_capacity(n);
                for _ in 0..n {
                    permissions.push(Remembered { site: d.str()?, kind: d.str()?, allow: d.bool()? });
                }
                let mut autoplay = Vec::new();
                if !d.at_end() {
                    let n = d.count(4)?;
                    if n > MAX_SITE_DATA {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        autoplay.push(d.str()?);
                    }
                }
                let mut certificates = Vec::new();
                if !d.at_end() {
                    let n = d.count(16)?;
                    if n > MAX_CERTS {
                        return Err(WireError::TooLong(n));
                    }
                    for _ in 0..n {
                        certificates.push(AcceptedCert { host: d.str()?, fingerprint: d.str()?, not_after: d.u64()? });
                    }
                }
                WebEvent::SiteData { default, sites, permissions, autoplay, certificates }
            }
            op::MY_FILTERS => WebEvent::MyFilters { text: d.str()? },
            op::BLOCKED => WebEvent::Blocked { view: d.u32()?, count: d.u32()? },
            op::BLOCKED_REPORT => {
                let (days, total) = (d.u32()?, d.u32()?);
                let n = d.count(8)?;
                if n > MAX_REPORT_SITES {
                    return Err(WireError::TooLong(n));
                }
                let mut sites = Vec::with_capacity(n);
                for _ in 0..n {
                    sites.push((d.str()?, d.u32()?));
                }
                WebEvent::BlockedReport { days, total, sites }
            }
            op::TRAILS => {
                let (query, closed) = (d.str()?, d.u32()?);
                let n = d.count(29)?;
                if n > MAX_TRAILS {
                    return Err(WireError::TooLong(n));
                }
                let mut trails = Vec::with_capacity(n);
                for _ in 0..n {
                    let (id, name, last, updated, closed) = (d.u64()?, d.str()?, d.u32()?, d.u64()?, d.bool()?);
                    let m = d.count(8)?;
                    if m > MAX_TRAIL_PAGES {
                        return Err(WireError::TooLong(m));
                    }
                    let mut pages = Vec::with_capacity(m);
                    for _ in 0..m {
                        pages.push((d.str()?, d.str()?));
                    }
                    trails.push(TrailInfo { id, name, pages, last, updated, closed, branched: Vec::new() });
                }
                if !d.at_end() {
                    for t in &mut trails {
                        let m = d.count(1)?;
                        if m > MAX_TRAIL_PAGES {
                            return Err(WireError::TooLong(m));
                        }
                        t.branched = (0..m).map(|_| d.bool()).collect::<Result<_, _>>()?;
                    }
                }
                WebEvent::Trails { query, trails, closed }
            }
            op::WATCHING => WebEvent::Watching { view: d.u32()?, watch: d.u64()?, part: d.str()?, error: d.str()? },
            op::AREA_FOUND => WebEvent::AreaFound {
                view: d.u32()?,
                x: d.f64()?,
                y: d.f64()?,
                width: d.f64()?,
                height: d.f64()?,
                part: d.str()?,
                error: d.str()?,
            },
            op::WAITING => WebEvent::Waiting { view: d.u32()?, host: d.str()? },
            op::PAGE_REPORT => {
                let view = d.u32()?;
                let n = d.count(8)?;
                if n > MAX_PAGE_HOSTS {
                    return Err(WireError::TooLong(n));
                }
                let mut blocked = Vec::with_capacity(n);
                for _ in 0..n {
                    blocked.push((d.str()?, d.u32()?));
                }
                let n = d.count(4)?;
                if n > MAX_PAGE_HOSTS {
                    return Err(WireError::TooLong(n));
                }
                let mut left_out = Vec::with_capacity(n);
                for _ in 0..n {
                    left_out.push(d.str()?);
                }
                WebEvent::PageReport { view, blocked, left_out }
            }
            op::MAY_UNLOAD_ANSWER => WebEvent::MayUnload { view: d.u32()?, ok: d.bool()? },
            op::NO_HISTORY => WebEvent::NoHistory { view: d.u32()?, back: d.bool()? },
            op::BOOKMARKS => {
                let (revision, total, from, last_folder) = (d.u64()?, d.u32()?, d.u32()?, d.u64()?);
                let n = d.count(33)?;
                if n > MAX_BOOKMARKS {
                    return Err(WireError::TooLong(n));
                }
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    let (id, parent, folder) = (d.u64()?, d.u64()?, d.bool()?);
                    items.push(BookmarkInfo { id, parent, folder, name: d.str()?, uri: d.str()?, added: d.u64()? });
                }
                WebEvent::Bookmarks { revision, total, from, last_folder, items }
            }
            op::BOOKMARKS_CHANGED => WebEvent::BookmarksChanged { revision: d.u64()? },
            op::VISITS => {
                let (query, from, more, days) = (d.str()?, d.u32()?, d.bool()?, d.u32()?);
                let n = d.count(24)?;
                if n > MAX_VISITS {
                    return Err(WireError::TooLong(n));
                }
                let mut visits = Vec::with_capacity(n);
                for _ in 0..n {
                    visits.push(VisitInfo { uri: d.str()?, title: d.str()?, at: d.u64()?, trail: d.u64()? });
                }
                WebEvent::Visits { query, from, visits, more, days }
            }
            op::HISTORY_CLEARED => WebEvent::HistoryCleared,
            op::PAGES_REMOVED => WebEvent::PagesRemoved { uri: d.str()?, site: d.str()? },
            op::CLEARED_SINCE => WebEvent::ClearedSince { since: d.u64()? },
            op::PAGE_COLOR => WebEvent::PageColor {
                view: d.u32()?,
                hue: d.f64()?,
                saturation: d.f64()?,
                highlight: d.f64()?,
                theme: d.bool()?,
            },
            op::KEYS_IN => WebEvent::KeysIn { view: d.u32()? },
            op::PAINTED => WebEvent::Painted { view: d.u32()? },
            op::PINCH => {
                use crate::window::GesturePhase as P;
                let view = d.u32()?;
                let (x, y, scale) = (d.f64()?, d.f64()?, d.f64()?);
                if !(x.is_finite() && y.is_finite() && scale.is_finite()) {
                    return Err(WireError::BadValue("pinch"));
                }
                let phase = match d.u8()? {
                    0 => P::Begin,
                    1 => P::Update,
                    2 => P::End,
                    3 => P::Cancel,
                    _ => return Err(WireError::BadValue("pinch phase")),
                };
                WebEvent::Pinch { view, x, y, scale, phase }
            }
            op::OVER_MEMORY => WebEvent::OverMemory { view: d.u32()? },
            op::PLACES => {
                let (view, back, list, more) = (d.u32()?, d.bool()?, d.u32()?, d.bool()?);
                let n = d.count(8)?;
                if n > MAX_PLACES {
                    return Err(WireError::BadValue("places"));
                }
                let mut places = Vec::with_capacity(n);
                for _ in 0..n {
                    places.push((d.str()?, d.str()?));
                }
                WebEvent::Places { view, back, list, places, more }
            }
            op::MEDIA => WebEvent::Media { view: d.u32()?, video: d.bool()?, sound: d.bool()? },
            op::SAVED_STATE => WebEvent::SavedState { view: d.u32()?, part: d.bytes()?.to_vec(), more: d.bool()? },
            op::PICTURE => WebEvent::Picture { view: d.u32()?, part: d.bytes()?.to_vec(), more: d.bool()? },
            op::MEMORY => WebEvent::Memory { used: d.u64()?, budget: d.u64()?, short: d.bool()?, pages: d.u32()? },
            op::CERTIFICATE => WebEvent::Certificate {
                view: d.u32()?,
                subject: d.str()?,
                issuer: d.str()?,
                not_after: d.u64()?,
                fingerprint: d.str()?,
            },
            op::CERTIFICATE_ERROR => WebEvent::CertificateError {
                view: d.u32()?,
                uri: d.str()?,
                host: d.str()?,
                problems: d.u32()?,
                subject: d.str()?,
                issuer: d.str()?,
                not_after: d.u64()?,
                fingerprint: d.str()?,
            },
            op::IMPORTED => WebEvent::Imported {
                bookmarks: d.u32()?,
                folders: d.u32()?,
                already: d.u32()?,
                skipped: d.u32()?,
                error: d.str()?,
            },
            op::WATCHES => {
                let n = d.count(46)?;
                if n > MAX_WATCHES {
                    return Err(WireError::TooLong(n));
                }
                let mut watches = Vec::with_capacity(n);
                for _ in 0..n {
                    let (id, uri, title, part) = (d.u64()?, d.str()?, d.str()?, d.str()?);
                    let (every, notify) = (Every::from_wire(d.u8()?)?, d.bool()?);
                    let (checked, changed, before, after, seen) = (d.u64()?, d.u64()?, d.str()?, d.str()?, d.bool()?);
                    let error = d.str()?;
                    watches.push(WatchInfo {
                        id,
                        uri,
                        title,
                        part,
                        every,
                        notify,
                        checked,
                        changed,
                        before,
                        after,
                        seen,
                        error,
                    });
                }
                WebEvent::Watches { watches }
            }
            other => return Err(WireError::UnknownOpcode(other)),
        })
    }

    /// The view an event is about (None: Welcome, and a download's later news).
    pub fn view(&self) -> Option<u32> {
        match self {
            WebEvent::Welcome { .. }
            | WebEvent::DownloadProgress { .. }
            | WebEvent::Downloads { .. }
            | WebEvent::DownloadDone { .. }
            | WebEvent::Protection { .. }
            | WebEvent::SiteData { .. }
            | WebEvent::BlockedReport { .. }
            | WebEvent::Trails { .. }
            | WebEvent::Watches { .. }
            | WebEvent::Bookmarks { .. }
            | WebEvent::BookmarksChanged { .. }
            | WebEvent::Imported { .. }
            | WebEvent::Visits { .. }
            | WebEvent::HistoryCleared
            | WebEvent::PagesRemoved { .. }
            | WebEvent::ClearedSince { .. }
            | WebEvent::Memory { .. }
            | WebEvent::MyFilters { .. } => None,
            WebEvent::Watching { view, .. }
            | WebEvent::AreaFound { view, .. }
            | WebEvent::Waiting { view, .. }
            | WebEvent::PageReport { view, .. }
            | WebEvent::MayUnload { view, .. }
            | WebEvent::NoHistory { view, .. }
            | WebEvent::Places { view, .. }
            | WebEvent::CertificateError { view, .. }
            | WebEvent::Certificate { view, .. }
            | WebEvent::PageColor { view, .. }
            | WebEvent::KeysIn { view }
            | WebEvent::OverMemory { view }
            | WebEvent::SavedState { view, .. }
            | WebEvent::Picture { view, .. }
            | WebEvent::Painted { view }
            | WebEvent::Pinch { view, .. }
            | WebEvent::Media { view, .. } => Some(*view),
            WebEvent::Opened { view }
            | WebEvent::Refused { view, .. }
            | WebEvent::Title { view, .. }
            | WebEvent::Address { view, .. }
            | WebEvent::Progress { view, .. }
            | WebEvent::History { view, .. }
            | WebEvent::HoveredLink { view, .. }
            | WebEvent::Crashed { view }
            | WebEvent::Closed { view }
            | WebEvent::Security { view, .. }
            | WebEvent::LoadFailed { view, .. }
            | WebEvent::NewViewRequested { view, .. }
            | WebEvent::CloseRequested { view }
            | WebEvent::ContextMenu { view, .. }
            | WebEvent::SelectList { view, .. }
            | WebEvent::PermissionRequested { view, .. }
            | WebEvent::ScriptDialog { view, .. }
            | WebEvent::Found { view, .. }
            | WebEvent::Download { view, .. }
            | WebEvent::DownloadFailed { view, .. }
            | WebEvent::Site { view, .. }
            | WebEvent::Fullscreen { view, .. }
            | WebEvent::Playing { view, .. }
            | WebEvent::MediaUnsupported { view, .. }
            | WebEvent::Blocked { view, .. } => Some(*view),
        }
    }
}

fn view_only(opcode: u16, view: u32) -> Encoder {
    let mut e = Encoder::frame(opcode);
    e.u32(view);
    e
}

fn view_str(opcode: u16, view: u32, s: &str) -> Encoder {
    let mut e = Encoder::frame(opcode);
    e.u32(view).str(s);
    e
}

fn finite(v: f64, what: &'static str) -> Result<f64, WireError> {
    if v.is_finite() { Ok(v) } else { Err(WireError::BadValue(what)) }
}

#[derive(Debug)]
pub enum WebError {
    Io(io::Error),
    Wire(WireError),
    /// No runtime directory, so no socket.
    NoSocket,
    /// The service could not be started, or never answered.
    NoService(String),
    /// The service speaks no version this program does.
    Refused,
    /// Something other than Welcome came first.
    Unexpected,
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebError::Io(e) => write!(f, "{e}"),
            WebError::Wire(e) => write!(f, "{e}"),
            WebError::NoSocket => write!(f, "no XDG_RUNTIME_DIR, so no web service socket"),
            WebError::NoService(why) => write!(f, "the web service did not start: {why}"),
            WebError::Refused => write!(f, "the web service speaks no version this program does"),
            WebError::Unexpected => write!(f, "the web service did not say hello"),
        }
    }
}

impl std::error::Error for WebError {}

impl From<io::Error> for WebError {
    fn from(e: io::Error) -> WebError {
        WebError::Io(e)
    }
}

impl From<WireError> for WebError {
    fn from(e: WireError) -> WebError {
        WebError::Wire(e)
    }
}

/// Where the service's program is: `VERGENCE_WEB_SERVICE`, else beside this
/// program (a build's target folder) or one folder up (a cargo example's),
/// else libexec/vergence beside this program's prefix, else the system's.
fn service_program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VERGENCE_WEB_SERVICE") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-web"),
        // A cargo example's folder sits beside the build's programs.
        dir.parent()?.join("vergence-web"),
        dir.parent()?.join("libexec/vergence/vergence-web"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-web"),
        PathBuf::from("/usr/libexec/vergence/vergence-web"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// How long a service just started has to be there before another is.
const START_AGAIN: Duration = Duration::from_secs(2);

/// Whether `e` says the other end closed.
fn hung_up(e: &io::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
    matches!(e.kind(), BrokenPipe | ConnectionAborted | ConnectionReset | UnexpectedEof)
}

/// A program's connection to vergence-web. For a program with an event loop
/// of its own: poll [`Connection::raw_fd`], call [`Connection::read_ready`]
/// when it is readable, then take what [`Connection::try_event`] has.
pub struct Connection {
    stream: UnixStream,
    reader: FrameReader,
    pub version: u32,
}

impl Connection {
    /// Connects to the session's web service, starting it if none runs, and
    /// says hello.
    pub fn open(app_id: &str) -> Result<Connection, WebError> {
        let path = socket_path().ok_or(WebError::NoSocket)?;
        Connection::open_at(&path, app_id, || {
            let program = service_program().ok_or_else(|| WebError::NoService("vergence-web not found".into()))?;
            // Its stdout carries pages' console messages when debugging
            // (VERGENCE_WEB_DEBUG=1); otherwise nowhere.
            let debugging = std::env::var("VERGENCE_WEB_DEBUG").is_ok_and(|v| v == "1");
            let mut child = std::process::Command::new(&program)
                .stdin(std::process::Stdio::null())
                .stdout(if debugging { std::process::Stdio::inherit() } else { std::process::Stdio::null() })
                .spawn()
                .map_err(|e| WebError::NoService(format!("{}: {e}", program.display())))?;
            // Reaped when it ends, whichever of us goes first.
            std::thread::spawn(move || child.wait());
            Ok(())
        })
    }

    /// As [`Connection::open`], at `path`; `start` starts a service. One that
    /// is ending may still take a connection it will never answer: hung up on
    /// before its Welcome is no service yet. One started while the last still
    /// held its lock has given up, so another is started after a while.
    fn open_at(
        path: &std::path::Path,
        app_id: &str,
        mut start: impl FnMut() -> Result<(), WebError>,
    ) -> Result<Connection, WebError> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut started: Option<Instant> = None;
        loop {
            let why = match UnixStream::connect(path) {
                Ok(stream) => match Connection::greet(stream, app_id) {
                    Err(WebError::Io(e)) if hung_up(&e) => e,
                    done => return done,
                },
                Err(e) => {
                    if started.is_none_or(|at| at.elapsed() >= START_AGAIN) {
                        start()?;
                        started = Some(Instant::now());
                    }
                    e
                }
            };
            if Instant::now() > deadline {
                return Err(WebError::NoService(why.to_string()));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Hello, and the service's Welcome.
    fn greet(stream: UnixStream, app_id: &str) -> Result<Connection, WebError> {
        let mut c = Connection { stream, reader: FrameReader::new(), version: 0 };
        c.send(&WebRequest::Hello { min: OLDEST, max: VERSION, app_id: app_id.into() })?;
        c.stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        match c.read()? {
            Some(WebEvent::Welcome { version }) => c.version = version,
            Some(WebEvent::Refused { .. }) => return Err(WebError::Refused),
            Some(_) => return Err(WebError::Unexpected),
            None => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
        }
        c.stream.set_read_timeout(None)?;
        Ok(c)
    }

    pub fn send(&mut self, r: &WebRequest) -> Result<(), WebError> {
        sock::send_all(&self.stream, &r.encode()?, &[])?;
        Ok(())
    }

    /// The next event, waiting for one (None: the service went away).
    pub fn read(&mut self) -> Result<Option<WebEvent>, WebError> {
        loop {
            if let Some(f) = self.reader.next_frame()? {
                return Ok(Some(WebEvent::decode(&f)?));
            }
            let mut buf = [0u8; 4096];
            let n = io::Read::read(&mut &self.stream, &mut buf)?;
            if n == 0 {
                return Ok(None);
            }
            self.reader.push(&buf[..n]);
        }
    }

    /// Ends the connection, for every clone of it: one blocked reading it
    /// returns at once, and the service lets go of what it kept for it.
    pub fn shutdown(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    pub fn raw_fd(&self) -> std::os::fd::RawFd {
        std::os::fd::AsRawFd::as_raw_fd(&self.stream)
    }

    /// A second handle on the same connection, for a thread that reads
    /// while this one sends (then only that one reads).
    pub fn try_clone(&self) -> io::Result<Connection> {
        Ok(Connection { stream: self.stream.try_clone()?, reader: FrameReader::new(), version: self.version })
    }

    /// Reads what the socket has without waiting; false: the service went away.
    pub fn read_ready(&mut self) -> Result<bool, WebError> {
        self.stream.set_nonblocking(true)?;
        let mut buf = [0u8; 4096];
        let r = loop {
            match io::Read::read(&mut &self.stream, &mut buf) {
                Ok(0) => break Ok(false),
                Ok(n) => self.reader.push(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e.into()),
            }
        };
        self.stream.set_nonblocking(false)?;
        r
    }

    /// An event already read, if there is one; never waits.
    pub fn try_event(&mut self) -> Result<Option<WebEvent>, WebError> {
        Ok(match self.reader.next_frame()? {
            Some(f) => Some(WebEvent::decode(&f)?),
            None => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8]) -> Frame {
        let mut r = FrameReader::new();
        r.push(bytes);
        r.next_frame().unwrap().unwrap()
    }

    /// A service that is ending takes a connection and hangs up: the one
    /// started after it is reached all the same.
    #[test]
    fn a_service_that_hangs_up_before_its_welcome_is_none_yet() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("vergence-web-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Hung up on with the Hello unread (a reset), and with it read (an end).
        for read_first in [false, true] {
            let path = dir.join(format!("{read_first}.sock"));
            let ending = UnixListener::bind(&path).unwrap();
            let end = std::thread::spawn(move || {
                let (mut s, _) = ending.accept().unwrap();
                if read_first {
                    let _ = io::Read::read(&mut s, &mut [0u8; 4096]).unwrap();
                } else {
                    std::thread::sleep(Duration::from_millis(100));
                }
                drop(ending);
            });
            let mut starts = 0;
            let c = Connection::open_at(&path, "test", || {
                starts += 1;
                std::fs::remove_file(&path)?;
                let next = UnixListener::bind(&path)?;
                std::thread::spawn(move || {
                    let (s, _) = next.accept().unwrap();
                    sock::send_all(&s, &WebEvent::Welcome { version: VERSION }.encode().unwrap(), &[]).unwrap();
                    // Open until the other end goes.
                    let _ = io::Read::read_to_end(&mut &s, &mut Vec::new());
                });
                Ok(())
            });
            assert_eq!(c.unwrap().version, VERSION);
            assert_eq!(starts, 1);
            end.join().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn requests() -> Vec<WebRequest> {
        vec![
            WebRequest::Hello { min: 1, max: 1, app_id: "vergence-browser".into() },
            WebRequest::Open { view: 1, token: "0123456789abcdef0123456789abcdef".into(), policy: Policy::default() },
            WebRequest::Open {
                view: 2,
                token: String::new(),
                policy: Policy { scripts: false, protection: false, trails: false },
            },
            WebRequest::Open { view: 3, token: String::new(), policy: Policy { trails: true, ..Policy::default() } },
            WebRequest::Trails { query: String::new() },
            WebRequest::Trails { query: "power supply".into() },
            WebRequest::ResumeTrail { view: 1, trail: u64::MAX },
            WebRequest::ResumeTrailAt { view: 1, trail: 7, uri: "https://example.org/a".into() },
            WebRequest::RenameTrail { trail: 7, name: "Power supplies".into() },
            WebRequest::CloseTrail { trail: 7 },
            WebRequest::RemoveBranch { trail: 7, uri: "https://a.example/b".into() },
            WebRequest::Watch { view: 1, part: true },
            WebRequest::WatchArea { view: 1, x: 12.5, y: 40.0, width: 300.0, height: 48.0, confirm: false },
            WebRequest::WatchArea { view: 1, x: 0.0, y: 0.0, width: 1.0, height: 1.0, confirm: true },
            WebRequest::Watches,
            WebRequest::SetWatch { watch: 4, every: Every::Hour, notify: true },
            WebRequest::SetWatch { watch: 4, every: Every::Week, notify: false },
            WebRequest::Unwatch { watch: 4 },
            WebRequest::CheckWatches,
            WebRequest::SeenWatches,
            WebRequest::Load { view: 1, uri: "https://example.org/a b?c=d#é".into() },
            WebRequest::LoadHtml { view: 2, html: "<p>Hi</p>".into(), base: "about:blank".into() },
            WebRequest::Back { view: 1 },
            WebRequest::Forward { view: 1 },
            WebRequest::Places { view: 1, back: true },
            WebRequest::GoTo { view: 1, list: 7, index: 14 },
            WebRequest::Reload { view: 1 },
            WebRequest::Stop { view: 1 },
            WebRequest::Zoom { view: 1, level: 1.25, text_only: false },
            WebRequest::Zoom { view: 1, level: 0.9, text_only: true },
            WebRequest::Close { view: 2 },
            WebRequest::TopInset { view: 1, points: 84.0 },
            WebRequest::Edit { view: 1, command: EditCommand::SelectAll },
            WebRequest::Find { view: 1, text: "suite".into(), case_sensitive: false, backwards: true },
            WebRequest::Find { view: 1, text: String::new(), case_sensitive: true, backwards: false },
            WebRequest::Choose { view: 1, index: -1 },
            WebRequest::Answer { view: 1, ask: 7, yes: true, text: "a name".into(), remember: true },
            WebRequest::SetSiteData { site: "example.org".into(), keep: Some(Keep::Forget) },
            WebRequest::SetSiteData { site: "example.org".into(), keep: None },
            WebRequest::SetDataDefault { keep: Keep::UntilQuit },
            WebRequest::ForgetSite { site: "example.org".into() },
            WebRequest::RemovePage { uri: "https://example.org/a".into() },
            WebRequest::ForgetPermission { site: "example.org".into(), kind: "geolocation".into() },
            WebRequest::SiteDataStatus,
            WebRequest::BlockedReport,
            WebRequest::Mute { view: 1, muted: true },
            WebRequest::Shown { view: 1, shown: false },
            WebRequest::MayUnload { view: 1 },
            WebRequest::LeaveFullscreen { view: 1 },
            WebRequest::SetSiteAutoplay { site: "video.example".into(), allow: true },
            WebRequest::SaveDownload { download: 3, path: "/home/u/Downloads/a b.zip".into() },
            WebRequest::SaveUnlisted { download: 4, path: "/run/user/1000/source.html".into() },
            WebRequest::DownloadsStatus,
            WebRequest::CancelDownload { id: 3 },
            WebRequest::RemoveDownload { id: 3 },
            WebRequest::ClearDownloads,
            WebRequest::DownloadsSeen,
            WebRequest::SetPagesDark { dark: true },
            WebRequest::ProtectionStatus,
            WebRequest::SetProtection { on: true },
            WebRequest::UpdateLists,
            WebRequest::SetSiteProtection { site: "example.org".into(), on: false },
            WebRequest::AddList { name: "Mine".into(), address: "https://lists.example/mine.txt".into() },
            WebRequest::RemoveList { address: "https://lists.example/mine.txt".into() },
            WebRequest::MyFilters,
            WebRequest::SetMyFilters { text: "||ads.example^\n".into() },
            WebRequest::SetExtra { name: "cookie-notices".into(), on: true },
            WebRequest::Bookmarks { from: 2000 },
            WebRequest::AddBookmark { folder: 0, name: "Mail".into(), uri: "https://mail.example/".into() },
            WebRequest::EditBookmark { id: 3, name: "Inbox".into(), uri: "https://mail.example/inbox".into() },
            WebRequest::AddBookmarkAt {
                folder: BOOKMARKS_TOOLBAR,
                index: 2,
                name: "A page".into(),
                uri: "https://example.org/a".into(),
            },
            WebRequest::MoveBookmark { id: 3, folder: BOOKMARKS_TOOLBAR, index: u32::MAX },
            WebRequest::RemoveBookmark { id: 3 },
            WebRequest::NewFolder { parent: BOOKMARKS_OTHER, name: "Work".into() },
            WebRequest::ImportBookmarks { path: "/home/u/Downloads/bookmarks.html".into() },
            WebRequest::Visits { query: "radio".into(), from: 500 },
            WebRequest::SetHistoryDays { days: 30 },
            WebRequest::ClearHistory { since: 1_800_000_000, keep_named: true },
            WebRequest::AcceptCertificate { view: 1 },
            WebRequest::ForgetCertificate { host: "10.44.0.6".into() },
            WebRequest::Download { view: 1, uri: "https://example.org/a.html".into(), mark: 7 },
            WebRequest::ReloadFrame { view: 1, uri: "https://mail.example/body".into() },
            WebRequest::SiteColor { view: 1, on: false },
            WebRequest::Memory,
            WebRequest::RestoreState {
                view: 1,
                part: vec![1, 2, 3],
                more: false,
                fallback: "https://example.com/".into(),
            },
        ]
    }

    #[test]
    fn requests_round_trip() {
        for m in requests() {
            assert_eq!(WebRequest::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn events_round_trip() {
        for m in [
            WebEvent::Welcome { version: 1 },
            WebEvent::Opened { view: 1 },
            WebEvent::Refused { view: 3, reason: "no region has that token".into() },
            WebEvent::Title { view: 1, title: "Example Domain".into() },
            WebEvent::Address { view: 1, uri: "https://example.org/".into() },
            WebEvent::Progress { view: 1, fraction: 0.4, loading: true },
            WebEvent::History { view: 1, back: true, forward: false },
            WebEvent::HoveredLink { view: 1, uri: String::new() },
            WebEvent::Crashed { view: 1 },
            WebEvent::Closed { view: 1 },
            WebEvent::Security { view: 1, level: Security::Broken },
            WebEvent::LoadFailed { view: 1, uri: "https://nowhere.invalid/".into(), message: "not found".into() },
            WebEvent::NewViewRequested { view: 1, uri: "https://example.org/b".into(), user: true, behind: false },
            WebEvent::NewViewRequested { view: 1, uri: "https://example.org/c".into(), user: true, behind: true },
            WebEvent::CloseRequested { view: 1 },
            WebEvent::ContextMenu {
                view: 1,
                x: 10.5,
                y: 20.0,
                link: "https://example.org/".into(),
                image: String::new(),
                media: String::new(),
                editable: false,
                selection: true,
                frame: "https://mail.example/body".into(),
                frame_title: "A message".into(),
                selected: "example.org".into(),
            },
            WebEvent::SelectList {
                view: 1,
                x: 1.0,
                y: 2.0,
                width: 120.0,
                height: 24.0,
                items: vec![
                    SelectItem {
                        label: "Fruit".into(),
                        enabled: false,
                        selected: false,
                        group_label: true,
                        group_child: false,
                    },
                    SelectItem {
                        label: "Pear".into(),
                        enabled: true,
                        selected: true,
                        group_label: false,
                        group_child: true,
                    },
                ],
            },
            WebEvent::PermissionRequested {
                view: 1,
                ask: 2,
                kind: "geolocation".into(),
                origin: "https://maps.example".into(),
            },
            WebEvent::ScriptDialog {
                view: 1,
                ask: 3,
                kind: DialogKind::Prompt,
                message: "Your name?".into(),
                text: "Dave".into(),
            },
            WebEvent::Found { view: 1, matches: 4 },
            WebEvent::Download {
                view: 1,
                download: 5,
                uri: "https://example.org/a.zip".into(),
                name: "a.zip".into(),
                mark: 7,
            },
            WebEvent::DownloadFailed { view: 1, mark: 7, error: "no such host".into() },
            WebEvent::DownloadProgress { download: 5, fraction: 0.5 },
            WebEvent::Downloads { downloads: Vec::new(), others: false },
            WebEvent::Downloads {
                others: true,
                downloads: vec![
                    DownloadInfo {
                        id: 5,
                        path: "/home/u/Downloads/a.zip".into(),
                        uri: "https://example.org/a.zip".into(),
                        began: 1_800_000_000,
                        ended: 0,
                        state: DownloadState::Running,
                        fraction: 0.5,
                        received: 40_000_000,
                        total: 80_000_000,
                        why: String::new(),
                        seen: false,
                    },
                    DownloadInfo {
                        id: 4,
                        path: "/home/u/Downloads/b.iso".into(),
                        uri: "https://example.org/b.iso".into(),
                        began: 1_799_999_000,
                        ended: 1_799_999_100,
                        state: DownloadState::Failed,
                        fraction: 0.0,
                        received: 0,
                        total: 0,
                        why: "The connection was lost".into(),
                        seen: true,
                    },
                ],
            },
            WebEvent::DownloadDone { download: 5, path: "/tmp/a.zip".into(), error: String::new() },
            WebEvent::Protection {
                on: true,
                state: ProtectionState::Fetching,
                error: String::new(),
                lists: vec![ListStatus {
                    name: "EasyList".into(),
                    address: "https://easylist.to/easylist/easylist.txt".into(),
                    filters: 79_402,
                    carried: 78_832,
                    updated: 1_795_900_000,
                    error: String::new(),
                }],
                sites_off: vec!["example.org".into(), "news.example".into()],
                own: vec!["https://lists.example/mine.txt".into()],
                mine: 3,
                extras: vec!["cookie-notices".into()],
                missing: vec![("aost".into(), 32)],
            },
            WebEvent::MyFilters { text: "||ads.example^\nexample.org##.banner\n".into() },
            WebEvent::Blocked { view: 1, count: 42 },
            WebEvent::Site {
                view: 1,
                site: "example.org".into(),
                protection: false,
                keep: Keep::UntilQuit,
                permissions: vec![("geolocation".into(), true), ("notifications".into(), false)],
                autoplay: true,
            },
            WebEvent::Fullscreen { view: 1, on: true },
            WebEvent::Playing { view: 1, audio: true, muted: false },
            WebEvent::MediaUnsupported {
                view: 1,
                src: "https://a.example/v.mp4".into(),
                kind: "video/mp4".into(),
                playable: true,
            },
            WebEvent::SiteData {
                default: Keep::Forget,
                sites: vec![("example.org".into(), Keep::Keep)],
                permissions: vec![Remembered { site: "example.org".into(), kind: "camera".into(), allow: false }],
                autoplay: vec!["video.example".into()],
                certificates: vec![AcceptedCert {
                    host: "10.44.0.6".into(),
                    fingerprint: "AB:CD".into(),
                    not_after: 1_900_000_000,
                }],
            },
            WebEvent::CertificateError {
                view: 1,
                uri: "https://10.44.0.6:8443/".into(),
                host: "10.44.0.6".into(),
                problems: 3,
                subject: "CN=pve".into(),
                issuer: "CN=pve CA".into(),
                not_after: 1_900_000_000,
                fingerprint: "AB:CD".into(),
            },
            WebEvent::Certificate {
                view: 2,
                subject: "CN=example.com".into(),
                issuer: "CN=R11, O=Let's Encrypt".into(),
                not_after: 1_900_000_000,
                fingerprint: "AB:CD:EF".into(),
            },
            WebEvent::BlockedReport {
                days: 7,
                total: 412,
                sites: vec![("news.example".into(), 300), ("a.example".into(), 112)],
            },
            WebEvent::BlockedReport { days: 7, total: 0, sites: vec![] },
            WebEvent::Trails {
                query: String::new(),
                trails: vec![TrailInfo {
                    id: 3,
                    name: "rm1000x review".into(),
                    pages: vec![
                        ("https://a.example/".into(), "A".into()),
                        ("https://b.example/x".into(), String::new()),
                    ],
                    last: 1,
                    updated: 1_800_000_000,
                    closed: false,
                    branched: vec![false, true],
                }],
                closed: 12,
            },
            WebEvent::Watching { view: 1, watch: 4, part: "$1,099.99".into(), error: String::new() },
            WebEvent::Watching { view: 1, watch: 0, part: String::new(), error: "nothing is selected".into() },
            WebEvent::AreaFound {
                view: 1,
                x: 10.0,
                y: 220.5,
                width: 96.0,
                height: 24.0,
                part: "$1,099.99".into(),
                error: String::new(),
            },
            WebEvent::AreaFound {
                view: 1,
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
                part: String::new(),
                error: "that area is inside a frame".into(),
            },
            WebEvent::Waiting { view: 1, host: "cdn.consent.example".into() },
            WebEvent::Waiting { view: 1, host: String::new() },
            WebEvent::PageReport {
                view: 1,
                blocked: vec![("ads.example.net".into(), 12), ("tracker.example.org".into(), 1)],
                left_out: vec!["cdn.consent.example".into()],
            },
            WebEvent::PageReport { view: 1, blocked: Vec::new(), left_out: Vec::new() },
            WebEvent::MayUnload { view: 1, ok: true },
            WebEvent::NoHistory { view: 1, back: true },
            WebEvent::Places {
                view: 1,
                back: true,
                list: 7,
                places: vec![
                    ("https://example.org/a".into(), "A".into()),
                    ("https://example.org/b".into(), String::new()),
                ],
                more: true,
            },
            WebEvent::Places { view: 1, back: false, list: 8, places: Vec::new(), more: false },
            WebEvent::Painted { view: 1 },
            WebEvent::Bookmarks {
                revision: 7,
                total: 3,
                from: 0,
                last_folder: BOOKMARKS_OTHER,
                items: vec![
                    BookmarkInfo {
                        id: BOOKMARKS_TOOLBAR,
                        parent: 0,
                        folder: true,
                        name: "Toolbar".into(),
                        uri: String::new(),
                        added: 0,
                    },
                    BookmarkInfo {
                        id: 3,
                        parent: BOOKMARKS_TOOLBAR,
                        folder: false,
                        name: "Mail".into(),
                        uri: "https://mail.example/".into(),
                        added: 1_800_000_000,
                    },
                ],
            },
            WebEvent::BookmarksChanged { revision: 8 },
            WebEvent::Visits {
                query: "radio".into(),
                from: 500,
                visits: vec![VisitInfo {
                    uri: "https://qrz.example/".into(),
                    title: "QRZ".into(),
                    at: 1_800_000_000,
                    trail: 4,
                }],
                more: true,
                days: 365,
            },
            WebEvent::HistoryCleared,
            WebEvent::PagesRemoved { uri: "https://example.org/a".into(), site: String::new() },
            WebEvent::PagesRemoved { uri: String::new(), site: "example.org".into() },
            WebEvent::ClearedSince { since: 0 },
            WebEvent::ClearedSince { since: 1_797_700_000 },
            WebEvent::KeysIn { view: 1 },
            WebEvent::Pinch { view: 1, x: 300.5, y: 200.0, scale: 1.25, phase: crate::window::GesturePhase::Update },
            WebEvent::Media { view: 1, video: true, sound: true },
            WebEvent::Media { view: 1, video: false, sound: true },
            WebEvent::OverMemory { view: 1 },
            WebEvent::SavedState { view: 1, part: vec![9; 70], more: true },
            WebEvent::Picture { view: 1, part: vec![0x89, b'P', b'N', b'G'], more: false },
            WebEvent::Memory { used: 6 << 30, budget: 5 << 30, short: false, pages: 52 },
            WebEvent::Imported { bookmarks: 802, folders: 70, already: 0, skipped: 3, error: String::new() },
            WebEvent::Imported { bookmarks: 0, folders: 0, already: 0, skipped: 0, error: "no such file".into() },
            WebEvent::Watches {
                watches: vec![WatchInfo {
                    id: 4,
                    uri: "https://shop.example/rm1000x".into(),
                    title: "RM1000x".into(),
                    part: "$199.99".into(),
                    every: Every::Day,
                    notify: false,
                    checked: 1_800_000_000,
                    changed: 1_799_990_000,
                    before: "$199.99".into(),
                    after: "$179.99".into(),
                    seen: false,
                    error: String::new(),
                }],
            },
        ] {
            assert_eq!(WebEvent::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn versions_meet_or_not() {
        assert_eq!(agree(1, 1), Some(1));
        // A newer program's window reaches past ours: ours is the newest both speak.
        assert_eq!(agree(1, 99), Some(VERSION));
        assert_eq!(agree(2, 2), Some(2));
        assert_eq!(agree(2, 99), Some(VERSION));
        assert_eq!(agree(VERSION + 1, 99), None);
        assert_eq!(agree(0, 0), None);
        assert_eq!(agree(3, 1), None);
    }

    #[test]
    fn a_version_1_open_has_protection() {
        // Version 1's Open ended at its scripts flag.
        let mut e = Encoder::frame(op::OPEN);
        e.u32(1).str("token").bool(true);
        let r = WebRequest::decode(&frame(&e.finish().unwrap())).unwrap();
        assert_eq!(r, WebRequest::Open { view: 1, token: "token".into(), policy: Policy::default() });
    }

    #[test]
    fn older_site_and_answer_read_as_before() {
        // A version 5 service's Site, and a version 5 program's Answer.
        let mut e = Encoder::frame(op::SITE);
        e.u32(2).str("example.org").bool(true);
        let site = WebEvent::decode(&frame(&e.finish().unwrap())).unwrap();
        assert_eq!(
            site,
            WebEvent::Site {
                view: 2,
                site: "example.org".into(),
                protection: true,
                keep: Keep::Keep,
                permissions: vec![],
                autoplay: false
            }
        );
        let mut e = Encoder::frame(op::ANSWER);
        e.u32(1).u32(3).bool(false).str("");
        let answer = WebRequest::decode(&frame(&e.finish().unwrap())).unwrap();
        assert_eq!(answer, WebRequest::Answer { view: 1, ask: 3, yes: false, text: String::new(), remember: false });
    }

    #[test]
    fn a_files_address_names_that_file() {
        use std::os::unix::ffi::OsStrExt;
        let at = |p: &[u8]| file_address(std::path::Path::new(std::ffi::OsStr::from_bytes(p)));
        assert_eq!(at(b"/home/u/a-b_c.html"), "file:///home/u/a-b_c.html");
        assert_eq!(at(b"/d/Report #3.html"), "file:///d/Report%20%233.html");
        assert_eq!(at(b"/d/what?.html"), "file:///d/what%3F.html");
        assert_eq!(at(b"/d/100%25.html"), "file:///d/100%2525.html");
        assert_eq!(at(b"/d/\xc3\xa9\xff"), "file:///d/%C3%A9%FF", "bytes, whatever they spell");
    }

    #[test]
    fn a_download_without_a_mark_reads_as_before() {
        // A version 32 program's request, and a version 32 service's word.
        let mut e = Encoder::frame(op::DOWNLOAD_ASK);
        e.u32(1).str("https://example.org/a");
        let asked = WebRequest::decode(&frame(&e.finish().unwrap())).unwrap();
        assert_eq!(asked, WebRequest::Download { view: 1, uri: "https://example.org/a".into(), mark: 0 });
        let mut e = Encoder::frame(op::DOWNLOAD);
        e.u32(1).u32(5).str("https://example.org/a").str("a");
        let told = WebEvent::decode(&frame(&e.finish().unwrap())).unwrap();
        let (uri, name) = ("https://example.org/a".into(), "a".into());
        assert_eq!(told, WebEvent::Download { view: 1, download: 5, uri, name, mark: 0 });
    }

    #[test]
    fn a_later_field_is_ignored() {
        // A newer program adds a field at the end of Open: this side still reads it.
        let mut bytes = WebRequest::Load { view: 4, uri: "about:blank".into() }.encode().unwrap();
        bytes.extend_from_slice(&[7, 7, 7]);
        let len = (bytes.len() - 4) as u32;
        bytes[..4].copy_from_slice(&len.to_le_bytes());
        assert_eq!(
            WebRequest::decode(&frame(&bytes)).unwrap(),
            WebRequest::Load { view: 4, uri: "about:blank".into() }
        );
    }

    #[test]
    fn a_zoom_that_is_not_a_number_is_refused() {
        let bytes = WebRequest::Zoom { view: 1, level: f64::NAN, text_only: false }.encode().unwrap();
        assert!(WebRequest::decode(&frame(&bytes)).is_err());
    }

    #[test]
    fn a_program_lets_go_its_share_of_what_is_over() {
        const MB: u64 = 1 << 20;
        // Under or at the budget: none.
        assert_eq!(let_go(5000 * MB, 6000 * MB, false, 40, 40), 0);
        assert_eq!(let_go(6000 * MB, 6000 * MB, false, 40, 40), 0);
        // 104 pages of 115 MB on a 16 GB machine's 6.4 GB budget: enough to
        // be under 90% of it, and no more.
        let (used, budget) = (104 * 115 * MB, 16 * 1024 * MB / 5 * 2);
        let n = let_go(used, budget, false, 104, 104) as u64;
        assert!(used - n * 115 * MB <= budget / 10 * 9);
        assert!(used - (n - 1) * 115 * MB > budget / 10 * 9);
        // Two windows, 30 and 10 pages: the bigger lets go more, together
        // enough.
        let (used, budget) = (4000 * MB, 3000 * MB);
        let (a, c) = (let_go(used, budget, false, 40, 30), let_go(used, budget, false, 40, 10));
        let need = (used - budget / 10 * 9).div_ceil(100 * MB) as u32;
        assert!(a + c >= need && a + c <= need + 2, "{a} + {c} for {need}");
        assert!(a > 2 * c);
        // None of its own: none, whatever else.
        assert_eq!(let_go(used, budget, true, 40, 0), 0);
        // Short of memory: one more each time, never more than it has.
        assert_eq!(let_go(2000 * MB, 6000 * MB, true, 20, 5), 1);
        assert_eq!(let_go(9000 * MB, 1000 * MB, true, 20, 3), 3);
        // A count of pages that disagrees (a page loading as asked): kept sane.
        assert_eq!(let_go(9000 * MB, 1000 * MB, false, 0, 3), 0);
    }

    #[test]
    fn a_saved_state_goes_in_parts_that_fit_a_frame() {
        assert_eq!(state_parts(&[]), vec![(&[][..], false)]);
        let small = vec![7u8; 100];
        assert_eq!(state_parts(&small), vec![(&small[..], false)]);
        let big = vec![3u8; STATE_PART * 2 + 5];
        let parts = state_parts(&big);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts.iter().map(|p| p.1).collect::<Vec<_>>(), vec![true, true, false]);
        assert_eq!(parts.iter().map(|p| p.0.len()).sum::<usize>(), big.len());
        for (part, more) in parts {
            let e = WebEvent::SavedState { view: 1, part: part.to_vec(), more };
            assert!(e.encode().is_ok(), "a full part fits a frame");
            let r = WebRequest::RestoreState { view: 1, part: part.to_vec(), more, fallback: "x".repeat(2000) };
            assert!(r.encode().is_ok(), "with a long address too");
        }
    }
}
