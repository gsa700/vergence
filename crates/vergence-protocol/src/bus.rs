//! The session bus (whitepaper §6.8): the messages between the server and a
//! client, version 1.
//!
//! A client connects to the socket named by `VERGENCE_BUS` (see
//! [`crate::socket_path`]), sends [`ClientMsg::Hello`] first, and gets
//! [`ServerMsg::Welcome`]. Requests carry a `serial` the client picks; the
//! reply to a request carries the same serial. Events the client subscribed
//! to arrive with serial 0.
//!
//! Version 1 has the bus itself and two topics: the monitors
//! ([`Topic::Outputs`]) and the desktop settings ([`Topic::Settings`]); and
//! notifications ([`ClientMsg::Notify`]), whose events go only to the client
//! that made them. Version 2 (bar milestone 1): the server
//! draws every native window's bar; `Create` lost `own_frame`, and the
//! window's own Move and Resize requests are gone. Version 3 (look
//! milestone 1): a window may draw under its bar (`UnderBar`), and
//! `Configure` carries the `inset` it draws there; a tab may be marked
//! `alert` (its program runs as the superuser). Version 4 (window
//! styles milestone 1): a window says its kind, whether it is modal,
//! and its smallest and largest size (`Style`). Version 5: a
//! bar may carry the program's own buttons and say where its title starts
//! (`Bar::Tools`), their presses heard as `BarButton`. Version 6:
//! the server tells a window the wallpaper's color behind it
//! (`Tint`), for a window that mixes a little of it into its grounds.
//! Version 7 (settings milestone 1): the input devices
//! ([`Topic::Inputs`]): those present and the kinds the machine has had, so
//! the settings app shows a Touchpad or Touchscreen page once there is one.
//! Version 8 (GPUs milestone 1): each screen says which GPU shows
//! it and which draws it (`OutputInfo::shown_by`, `drawn_by`). Version 9
//! (settings milestone 2): each screen lists its modes and which
//! is running (`OutputInfo::modes`, `mode`); window memory's apps can be
//! listed and forgotten (`ListPlaces`, `ForgetPlaces`, `Places`). Version 10
//! (app settings milestone 1): a window's commands for its app
//! menu (`WinRequest::Commands`, `WinEvent::Command`, crate::commands) and
//! its bar style (`WinRequest::BarStyle`). Version 11:
//! a command can be `featured`, one of the app's everyday few on the
//! menu's first panel. Version 12 (tools milestone 1): a window may ask for
//! a size (`WinRequest::Size`); the server decides. Version 13: Force
//! Quit's `ListApps`, `Apps` and `ForceQuit`. Version 14 (editor milestone
//! 1): `Tab::edited`. Version 15 (files milestone 1): `Open`, files and
//! links opened by the server with the applications chosen for their types.
//! Version 16 (files milestone 1, step 8): drag and drop between native
//! windows (`WinRequest::DragStart`/`DragAccept`, `WinEvent::DragOver`/
//! `DragLeave`/`DragDrop`/`DragEnded`), and `WinRequest::Activate`.
//! Version 17 (step 9): `WinKind::Desktop`, the desktop's icons. Version
//! 18: `WinRequest::ContextMenu`, a window's right click answered by the
//! server's menu. Version 19 (dock milestone 1): live tiles. Version 20
//! (backup milestone 1, step 1): `WinRequest::Menu`, a window's own
//! right-click menu by its lines (`window::MenuLine`), submenus included.
//! Version 21: `WinEvent::Configure::text`, a screen's text size factor.
//! Version 22: `OutputInfo::text_ratio`, for the settings app's text slider.
//! Version 23 (overview milestone 1, step 6): `WinRequest::GroundClicked`,
//! the desktop's bare ground clicked (the windows move aside). Version 24
//! (meaning milestone 1, step 1): `WinEvent::Act` and `WinRequest::Acted`,
//! a widget acted on by its meaning node (`window::Action`). Version 25
//! (step 2): `window::Node::items`, what a choice offers. Version 26 (step
//! 3): the agent interface, `ClientMsg::Agent`/`ServerMsg::Agent` (agent.rs).
//! Version 27 (step 4, part 2): `ListGrants`/`Grants` and `RevokeGrants`,
//! the agents' grants for the settings app's Privacy > Agents page.
//! Version 28 (step 6): an agent hears what it may do with each window's
//! app and the minutes left (`agent::AgentWindow::allowed`, `AgentChange::Time`).
//! Version 29 (the security review): `Grant::program`, `RevokeGrants::program`.
//! Version 30 (display lists milestone 1): `window::WinRequest::Scene`, a window as a display list.
//! Version 31 (display lists step 6): `window::WinEvent::ScenesOff`, the server stops drawing a window's scenes.
//! Version 32 (screenshots milestone 1): `ClientMsg::ScreenshotBar`, the Screenshot app opens the bar.
//! Version 33 (session milestone 1): `window::WinEvent::SessionEnding`, the close that follows is the session's.
//! Version 34 (drives milestone 1): [`Topic::Drives`], the drive list kept by the server;
//! `ClientMsg::Drive` (eject, mount, mount a disk image), `ServerMsg::DriveDone`.
//! Version 35 (preview milestone 1): `window::BarIcon::Label`, a bar button
//! showing its name; a dialog that asks for a size keeps its center.
//! Version 36 (preview milestone 1, step 6b): `window::WinRequest::Style::frosted`,
//! a window with no ground of its own, frosted by the server behind its whole body.
//! Version 37 (terminal agent milestone 1, paged reading): `agent::AgentRequest::Read` and
//! `agent::AgentEvent::Text`, a node's whole text in pages; `window::WinEvent::ReadText`
//! and `window::WinRequest::TextPage`, the window's side of it.
//! Version 38 (terminal agent milestone 1, typing): `window::Action::Type` and
//! `window::Action::Key`; `agent::AgentRequest::OpenTerminal` and
//! `agent::AgentEvent::Terminal`, an agent's terminal of its own;
//! `window::WinEvent::AgentActing`, who types; `window::WinRequest::RevokeAgent`,
//! the person's stop.
//! Version 39 (terminal agent milestone 1, the security review): `window::WinEvent::AgentTabs`,
//! the tabs agents hold a grant for, for the window's stop keys.
//! Version 40 (remote milestone 1, Vergence Remote's viewer): `window::WinRequest::CaptureKeys`
//! and `window::WinEvent::KeysCaptured`, a window that takes every key while it has the keyboard.
//! Version 41 (AlbumWall milestone 1, step 7): `window::WinRequest::Fullscreen`, a native window
//! asking for the whole screen (F11) and back.
//! Version 42 (Mind the battery): `window::WinEvent::Seen`, a window told when it cannot be
//! seen (minimized, or the session locked) and when it can again, so it can stop drawing.
//! Version 43 (AlbumWall's lyrics, as the Avalonia app's): scenes gain
//! `PushBlur` / `PopBlur` (vergence-scene wire opcodes 9 and 10), a group
//! drawn blurred; the renderers draw it as a picture (vergence-render's layers.rs).
//! Version 44 (AlbumWall milestone 2, step 6: Now Playing): a tile's card may carry a
//! `tile::Picture` (the cover art; a camera snapshot, a radar image), drawn by the server.
//! Version 45 (Now Playing, AlbumWall's buttons): `tile::ControlKind::Icon`, a round
//! button with a transport glyph; a run of them stands in one row. A tile may show an
//! icon from the theme (`Tile::icon`) with a glyph over its corner (`Tile::badge`).
//! Version 46 (AlbumWall's bar as its Avalonia app's): `window::Bar::Brand`, the title
//! as the program's name, bold and larger, beside the window's buttons.
//! Version 47 (AlbumWall's bar, its old look with our controls): `Bar::Brand` may
//! carry a `window::BrandLook`, the program's own ground, rule, ink and bar height.
//! Version 48 (AlbumWall's wordmark, its logo in place of the standard title):
//! `BrandLook::mark`, the name as lettering in place of the title, and `lead`, its first
//! letter's color.
//! Version 49 (web milestone 2: web views inside other programs' windows):
//! `WinRequest::Embed`, `EmbedRemove` and `EmbedJoin`, `WinEvent::EmbedToken` and
//! `EmbedState`: a region of one program's window that another fills, the server
//! compositing it and routing the input over it.
//! Version 50 (web milestone 2, the browser's frosted tabs and toolbar):
//! `WinRequest::Glass`, the top of a window's picture frosted by the server over
//! whatever shows there, its regions drawn behind the picture.
//! Version 51 (web milestone 2, the browser's essentials): `WinRequest::EmbedFocus`,
//! a window's keyboard handed to one of its regions (a page after its address is
//! entered); and while a region has the keyboard, a key that is one of the window's
//! own commands goes to the window as that command, not to the region.
//! Version 52 (Protection milestone 1, the shield's panel): `WinRequest::EmbedCover`,
//! parts of a window's picture that stand over its regions, where the pointer is
//! the window's (a panel opened from a browser's toolbar over its page).
//! Version 53: `OutputInfo::vrr`, whether the screen can change its refresh
//! to meet the frames (variable refresh: FreeSync, Adaptive-Sync), so the
//! settings app offers the choice only where it does something.
//! Version 54: a tab's sound (`Tab::sound`: playing, or muted), which the
//! server marks with a speaker before its title, and `WinEvent::TabMute`
//! when that speaker is clicked.
//! Version 55: `WinRequest::CaptureBar`, an app's Take Screenshot: the
//! capture bar opens with Window chosen and the asking window the one taken.
//! Version 56 (system tools milestone 1): `AppInfo::pids`, the processes of
//! an app's windows (the process list's icons); `ClientMsg::ServerGpu` and
//! `ServerMsg::ServerGpu`, the display server's own GPU statistics, which no
//! other process may read (the server refuses debuggers, which closes its
//! /proc entries to its own user too).
//! Version 57 (security fixes milestone 1): the agent interface's Hello
//! carries the agent's key, a secret from its own configuration (empty for
//! none); lasting grants are tied to it, so another program giving the same
//! name cannot use them.
//! Version 58: a tab's attention (`Tab::attention`: a terminal's bell in a
//! tab not in front), which the server marks, and `WinRequest::Attention`,
//! the dock asking for attention for a window without its coming forward.
//!
//! **Version 59 (app packages milestone 1): a window of versions.** Until 58
//! a client had to speak the server's version exactly, so every change to
//! the bus meant every program rebuilt and the session restarted. From 59
//! the server takes any client from [`FLOOR`] to its own [`VERSION`], and a
//! client may also be newer than the server: its Hello says the newest it
//! speaks and the oldest server it can work with (`oldest`, a field 58's
//! Hello did not have: read as its `version`), and Welcome answers with the
//! version both speak ([`agreed`]). Each side then speaks that version:
//!
//! - **The protocol only grows by addition.** A new message is a new
//!   opcode, said when it came ([`ServerMsg::since`],
//!   [`crate::window::WinEvent::since`]; the server never sends a client
//!   one newer than the version they agreed on, and a client asks the
//!   server only for what [`crate::Client::speaks`]). A new field goes at a
//!   message's end: an older reader ignores trailing bytes, and a newer one
//!   reads a field an older peer left off as its default
//!   ([`crate::wire::Decoder::at_end`]). A new value of an enum sent to a
//!   client is mapped to one the agreed version knows, or the message is not
//!   sent. Nothing changes meaning.
//! - **A change that can't be made by addition** waits for a release, which
//!   may raise [`FLOOR`]: the floor moves only at releases, so every program
//!   built since the last release keeps working until the next.
//! - **The one number:** a program's package needs a core whose bus version
//!   is at least the oldest it can work with; a server capability programs
//!   rely on (one with no message of its own, as color glyphs were) moves
//!   the version too.
//!
//! Version 60: `ClientMsg::LogOutDialog`, an app opens the Log Out dialog
//! (Settings > Shell, after the login shell changes: it starts at the next
//! login). The dialog is the person's to answer; no app logs anyone out.
//!
//! Version 61: the primary selection on the window: `WinRequest::Select`
//! (the text just selected) and `WinRequest::PastePrimary` (a middle
//! click's paste, answered with `WinEvent::ClipboardData`), and
//! `WinEvent::PrimaryOffer` / `WinEvent::PrimarySend`, as the clipboard's.
//! The server shares it with Wayland apps (primary-selection-unstable-v1)
//! and X11 (PRIMARY).
//!
//! Version 62: a menu (`WinRequest::Menu`) may have up to 512 lines, and
//! each submenu as many ([`crate::window::MAX_MENU_LINES`]); long menus
//! scroll. A client cuts its menus to 64 lines for an older server
//! ([`crate::window::MAX_MENU_LINES_BEFORE`]).
//!
//! Version 63: `WinEvent::Wallpaper`, the wallpaper's color behind a window
//! in light style as in dark (what `Tint` tells in dark style alone, by the
//! same switch and the same looks), for a program that colors something of
//! its own with it. An older program is not sent it.
//!
//! Version 64: `ServerMsg::DesktopChanged`, the settings files
//! (desktop.toml, settings.toml) were written: every program is told, so
//! none has to look at their times on a timer of its own to follow the look
//! (Mind the battery). It says only that they changed; a program reads them
//! as it did.
//!
//! Version 65 (title bar milestone 1): `window::Bar::Row`, one bar row the
//! program describes: its own buttons before and after the middle (its
//! title, its name, or its tabs), the server laying it out with room to take
//! hold of the window. A client sends an older server `Bar::older`.
//!
//! Version 66 (title bar milestone 2): `Bar::Row`'s `hidden`, a window that
//! draws under its bar asking for no bar over its picture now (a player's
//! controls faded); the server shows it again while the pointer is in its
//! strip or one of its menus is open. A client sends an older server
//! `Bar::unhidden`.
//!
//! Version 67 (title bar milestone 3): a bar row's buttons may be the
//! toolbar's icons (`BarIcon::Tool`), on (a tool that is on) or after a gap
//! (a group's start), up to 16 of them: a viewer's tools beside its title.
//! A client sends an older server `Bar::plainer`.
//!
//! Version 68 (title bar milestone 4): a bar row's middle may be tools
//! centered on the window with no title (`Middle::Tools`), and a row may be
//! taller than the desktop's bar in the desktop's look (`Bar::Row`'s
//! `height`): a client sends an older server `Bar::v67`. In the whole screen
//! the bar's Maximize gives way to Leave whole screen, for a v68 program: the
//! server leaves and tells it (`WinEvent::Fullscreen`).
//!
//! Version 69 (gestures milestone 1): a trackpad's pinch and hold over a
//! native window (`WinEvent::Gesture`), given to the window the pointer was
//! on when it began, till it ends. Three- and four-finger swipes stay the
//! desktop's.
//!
//! Version 70 (perception milestone 1): a native window says which of its
//! input events the picture it sends next answers (`WinRequest::Answers`),
//! so the server can time each from its input to the VBlank that showed it
//! (`vctl latency`). A client sends none to an older server, which then
//! guesses: the window's first new picture after an input.
//!
//! Version 71 (screen hold milestone 1): a native window may keep the
//! screens on, or only the machine awake, while it plays something
//! (`WinRequest::Hold`); the hold ends with the window or the connection. A
//! client sends none to an older server, whose idle clock counts input only.
//!
//! Version 72 (title bar milestone 2): a bar row's middle may be the program's
//! name with plain words beside it, views to choose or steps only shown, and
//! quiet text at the far end (`Middle::Named`). A client sends an older server
//! `Bar::v71`.
//!
//! Version 73 (remote clipboard milestone 1): among the kinds of a
//! `WinEvent::ClipboardOffer`, the copy's mark
//! ([`crate::window::COPY_MARK`]). An older program is not told it: it may
//! know its own copy by the kinds alone.
//!
//! Version 74: the Hand key (Caps Lock, where the person chose so) held or let
//! go is told to the native window under the pointer, whichever has the
//! keyboard (`WinEvent::Hand`): a drag then moves what it shows.
//!
//! Version 75 (color milestone 1): a program calibrating the screens has one
//! filled with an exact color ([`ClientMsg::Measure`]), answered once it is
//! on the screen, and is told when that ends without its asking
//! ([`ServerMsg::MeasureEnded`]).
//!
//! Version 76: a monitor's colors corrected by its profile, or not
//! ([`ClientMsg::Correct`]): once a new profile is kept, and to compare.
//!
//! Version 77: how long a monitor has been on ([`ClientMsg::LitFor`]): its
//! colors shift until it is warm, and whoever measures it should know.
//!
//! Version 78: long jobs on files ([`crate::transfers`]): programs report
//! theirs ([`ClientMsg::Transfer`]) and are told whose turn it is at a drive
//! ([`ServerMsg::TransferAsk`]); [`Topic::Transfers`] is the list.
//!
//! Version 79: downloads among them ([`crate::transfers::DOWNLOADS`]): a job
//! may have a second stage that writes elsewhere, and say which file it leaves,
//! which the person opens from the list. [`ServerMsg::Transfers`] says at its
//! end which jobs have one.
//!
//! Version 80: one that failed tried again ([`crate::transfers::AGAIN`]): its
//! program offers it, and [`ServerMsg::Transfers`] says at its end for which.
//!
//! Version 81: a private window ([`crate::window::WinRequest::Private`]): left
//! out of pictures of the screen and of what agents read. And a copy marked
//! secret ([`crate::window::COPY_SECRET`]) stays on this computer and goes
//! after a minute, or when the session locks.
//!
//! Version 82: a private window says that it is one again once it has put away
//! what it showed ([`crate::window::PRIVATE_SAID_AGAIN`]): a remote viewer
//! that comes sees nothing of it before.

use crate::wire::{Decoder, Encoder, Frame, WireError};

/// The protocol version this crate speaks: the newest.
pub const VERSION: u32 = 82;

/// The oldest client version the server takes (see the module's notes:
/// it moves only at releases). 58 was the last version spoken exactly: its
/// programs are taken as they are.
pub const FLOOR: u32 = 58;

/// The oldest server a client built with this crate can work with: the
/// first that had the window (an older one takes only its own version).
pub const OLDEST_SERVER: u32 = 59;

/// The version a client and this server speak, from the client's Hello
/// (the newest it speaks, the oldest server it can work with); None if they
/// share none.
pub fn agreed(client_newest: u32, client_oldest: u32) -> Option<u32> {
    (client_newest >= FLOOR && client_oldest <= VERSION).then(|| client_newest.min(VERSION))
}

/// Something a client can subscribe to. Values are fixed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Topic {
    /// The monitors: their names, places and scales; sent again whenever
    /// one is added, removed, moved or rescaled.
    Outputs,
    /// The desktop settings (appearance, theme, fonts, cursor): all of them
    /// on subscribe, then the ones that changed.
    Settings,
    /// The input devices: on subscribe, then whenever one comes or goes or
    /// a kind is seen for the first time.
    Inputs,
    /// The drives (drives milestone 1): every drive, disk image and network
    /// mount the server knows, on subscribe and whenever the list changes.
    Drives,
    /// What keeps the screens on or the machine awake now (bus v71, screen
    /// hold milestone 1): on subscribe and whenever it changes.
    Holds,
    /// The session's copies, downloads and the like (bus v78): on subscribe
    /// and as they get on, a few times a second at most.
    Transfers,
}

impl Topic {
    pub fn to_wire(self) -> u16 {
        match self {
            Topic::Outputs => 1,
            Topic::Settings => 2,
            Topic::Inputs => 3,
            Topic::Drives => 4,
            Topic::Holds => 5,
            Topic::Transfers => 6,
        }
    }

    pub fn from_wire(v: u16) -> Option<Topic> {
        match v {
            1 => Some(Topic::Outputs),
            2 => Some(Topic::Settings),
            3 => Some(Topic::Inputs),
            4 => Some(Topic::Drives),
            5 => Some(Topic::Holds),
            6 => Some(Topic::Transfers),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Topic::Outputs => "outputs",
            Topic::Settings => "settings",
            Topic::Inputs => "inputs",
            Topic::Drives => "drives",
            Topic::Holds => "holds",
            Topic::Transfers => "transfers",
        }
    }

    pub fn from_name(s: &str) -> Option<Topic> {
        match s {
            "outputs" => Some(Topic::Outputs),
            "settings" => Some(Topic::Settings),
            "inputs" => Some(Topic::Inputs),
            "drives" => Some(Topic::Drives),
            "holds" => Some(Topic::Holds),
            "transfers" => Some(Topic::Transfers),
            _ => None,
        }
    }
}

/// One hold, as [`ServerMsg::Holds`] tells it: the screens (and the
/// machine), or the machine alone; the program, as people know it; why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldInfo {
    pub screens: bool,
    pub app: String,
    pub why: String,
}

/// What a drive is (drives milestone 1). Values are fixed on the wire; a kind
/// from a newer server is `Internal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriveKind {
    /// A USB stick, a card, a disk plugged in.
    Removable,
    /// A disc (CD, DVD).
    Optical,
    /// A disk image mounted (an ISO).
    Image,
    /// A file system reached over the network.
    Network,
    /// A disk of the machine's own, mounted where drives are.
    Internal,
}

impl DriveKind {
    pub fn to_wire(self) -> u8 {
        match self {
            DriveKind::Removable => 1,
            DriveKind::Optical => 2,
            DriveKind::Image => 3,
            DriveKind::Network => 4,
            DriveKind::Internal => 5,
        }
    }

    pub fn from_wire(v: u8) -> DriveKind {
        match v {
            1 => DriveKind::Removable,
            2 => DriveKind::Optical,
            3 => DriveKind::Image,
            4 => DriveKind::Network,
            _ => DriveKind::Internal,
        }
    }
}

/// One drive as the server lists it: its name, where it is (its mount
/// point, or where the automounter lists it), what it is, whether it is
/// mounted now, whether it can be ejected, and its device.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveInfo {
    pub name: String,
    pub path: String,
    pub kind: DriveKind,
    pub mounted: bool,
    pub ejectable: bool,
    pub device: String,
}

/// What a client asks the server to do with a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveAction {
    /// Let go of it (unmount; power off where the system can).
    Eject,
    /// Mount a drive the automounter lists but has not mounted.
    Mount,
    /// Mount the disk image at the path (read-only).
    MountImage,
}

impl DriveAction {
    fn to_wire(self) -> u8 {
        match self {
            DriveAction::Eject => 1,
            DriveAction::Mount => 2,
            DriveAction::MountImage => 3,
        }
    }

    fn from_wire(v: u8) -> Option<DriveAction> {
        match v {
            1 => Some(DriveAction::Eject),
            2 => Some(DriveAction::Mount),
            3 => Some(DriveAction::MountImage),
            _ => None,
        }
    }
}

/// What kind of input device something is. Values are fixed on the wire;
/// a kind from a newer server is kept as `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKind {
    Keyboard,
    Mouse,
    Touchpad,
    Touchscreen,
    Other(u8),
}

impl InputKind {
    pub fn to_wire(self) -> u8 {
        match self {
            InputKind::Keyboard => 1,
            InputKind::Mouse => 2,
            InputKind::Touchpad => 3,
            InputKind::Touchscreen => 4,
            InputKind::Other(v) => v,
        }
    }

    pub fn from_wire(v: u8) -> InputKind {
        match v {
            1 => InputKind::Keyboard,
            2 => InputKind::Mouse,
            3 => InputKind::Touchpad,
            4 => InputKind::Touchscreen,
            v => InputKind::Other(v),
        }
    }

    /// Its name in words and in files ("touchpad").
    pub fn name(self) -> &'static str {
        match self {
            InputKind::Keyboard => "keyboard",
            InputKind::Mouse => "mouse",
            InputKind::Touchpad => "touchpad",
            InputKind::Touchscreen => "touchscreen",
            InputKind::Other(_) => "other",
        }
    }

    pub fn from_name(s: &str) -> Option<InputKind> {
        [InputKind::Keyboard, InputKind::Mouse, InputKind::Touchpad, InputKind::Touchscreen]
            .into_iter()
            .find(|k| k.name() == s)
    }
}

/// An input device present now: its name (the device's own, untrusted) and kind.
#[derive(Debug, Clone, PartialEq)]
pub struct InputInfo {
    pub name: String,
    pub kind: InputKind,
}

/// A setting's value. Tags are fixed on the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    U32(u32),
    I32(i32),
    F64(f64),
    Str(String),
    /// A color, each channel 0 to 1.
    Rgb(f64, f64, f64),
}

/// One setting: a namespace (e.g. "org.freedesktop.appearance"), a key
/// (e.g. "color-scheme") and its value. Namespaces and keys follow what
/// existing toolkits ask for, so the D-Bus edge can pass them on unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub namespace: String,
    pub key: String,
    pub value: SettingValue,
}

/// Why the server refused a request. Values are fixed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Anything sent before Hello.
    NoHello,
    /// Hello asked for a version the server doesn't speak.
    Version,
    /// A topic number the server doesn't know (from a newer client).
    UnknownTopic,
    /// An opcode the server doesn't know, or a message that didn't decode.
    BadMessage,
    /// Not allowed for this client (§7).
    Denied,
    /// Understood, but this server does not do it yet (native windows,
    /// before native milestone 1's step 3).
    NotYet,
    /// Understood and allowed, but it could not be done (a file no
    /// application opens, a program that would not start); the message says.
    Failed,
    /// A code from a newer server.
    Other(u16),
}

impl ErrorCode {
    pub fn to_wire(self) -> u16 {
        match self {
            ErrorCode::NoHello => 1,
            ErrorCode::Version => 2,
            ErrorCode::UnknownTopic => 3,
            ErrorCode::BadMessage => 4,
            ErrorCode::Denied => 5,
            ErrorCode::NotYet => 6,
            ErrorCode::Failed => 7,
            ErrorCode::Other(v) => v,
        }
    }

    pub fn from_wire(v: u16) -> ErrorCode {
        match v {
            1 => ErrorCode::NoHello,
            2 => ErrorCode::Version,
            3 => ErrorCode::UnknownTopic,
            4 => ErrorCode::BadMessage,
            5 => ErrorCode::Denied,
            6 => ErrorCode::NotYet,
            7 => ErrorCode::Failed,
            v => ErrorCode::Other(v),
        }
    }
}

/// One monitor, as the server shows it. Geometry is in the desktop's
/// logical coordinates (Contract 1's unit is still to come: today these are
/// the server's logical pixels).
#[derive(Debug, Clone, PartialEq)]
pub struct OutputInfo {
    /// The monitor's identity (a hash of its EDID): the same on any port, so
    /// settings kept per monitor follow it.
    pub id: String,
    /// The connector, e.g. "eDP-1", "HDMI-A-1".
    pub name: String,
    /// Make and model from the EDID, e.g. "ASUS VS229".
    pub description: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Pixels per logical pixel on this monitor (calculated from its EDID).
    pub scale: f64,
    /// How the scale was found, in words.
    pub note: String,
    /// The screen's default scale (the sharpest near the calculated one), and
    /// its scale before the size preference (chosen, or the default).
    pub default_scale: f64,
    pub base_scale: f64,
    /// The GPU the screen is connected to, in words ("NVIDIA graphics
    /// (nouveau)"), and the one that draws it (the same, or the main GPU
    /// when the frames are drawn there and copied: GPUs milestone 1).
    pub shown_by: String,
    pub drawn_by: String,
    /// The monitor's modes, each once (largest first, as the monitor lists
    /// them), and the one running: an index into `modes`, or `u32::MAX`.
    pub modes: Vec<ModeInfo>,
    pub mode: u32,
    /// The screen's calculated scale over its base scale (version 22): how
    /// much smaller than calculated its text is. Information only now:
    /// the text factor it once drove is gone (always 1).
    pub text_ratio: f64,
    /// The screen and its GPU can change its refresh to meet the frames
    /// (variable refresh, version 53).
    pub vrr: bool,
}

/// A monitor's mode: its size in pixels, its refresh in millihertz (59940 is
/// 59.94 Hz, kept apart from 60000), and whether the monitor prefers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeInfo {
    pub width: u32,
    pub height: u32,
    pub refresh_mhz: u32,
    pub preferred: bool,
}

/// Client to server.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientMsg {
    /// First message on a connection. `app_id` names the application (the
    /// same id its windows carry); the server records it but does not trust
    /// it for permissions (§7.4).
    Hello {
        /// The newest version the client speaks.
        version: u32,
        app_id: String,
        /// The oldest server version it can work with (version 59; a 58
        /// client sends none, read as its `version`).
        oldest: u32,
    },
    Ping {
        serial: u32,
    },
    /// Start receiving a topic's events. The reply is [`ServerMsg::Done`],
    /// followed at once by the topic's current state as an event.
    Subscribe {
        serial: u32,
        topic: Topic,
    },
    Unsubscribe {
        serial: u32,
        topic: Topic,
    },
    /// The monitors now, as a reply (no subscription).
    GetOutputs {
        serial: u32,
    },
    /// Every setting now, as a reply (no subscription).
    GetSettings {
        serial: u32,
    },
    /// Show a notification (or replace one of this client's: `replaces`, else
    /// 0). `urgency` 0 low, 1 normal, 2 critical; `timeout_ms` -1 for the
    /// server's choice, 0 to stay until clicked. `actions` are (key, label);
    /// "default" is a click on the notification. Reply: [`ServerMsg::Notified`].
    Notify {
        serial: u32,
        replaces: u32,
        summary: String,
        body: String,
        urgency: u8,
        timeout_ms: i32,
        actions: Vec<(String, String)>,
    },
    /// Close one of this client's notifications. Reply: Done, or an error.
    CloseNotification {
        serial: u32,
        id: u32,
    },
    /// The apps window memory keeps places for. Reply: [`ServerMsg::Places`].
    ListPlaces {
        serial: u32,
    },
    /// Forget every place of an app (its class), on every setup; an empty
    /// `app` forgets all. Reply: Done.
    ForgetPlaces {
        serial: u32,
        app: String,
    },
    /// The user's running applications (Force Quit, tools milestone 1).
    /// Reply: [`ServerMsg::Apps`].
    ListApps {
        serial: u32,
    },
    /// The server's own GPU statistics (answered by `ServerMsg::ServerGpu`).
    ServerGpu {
        serial: u32,
    },
    /// End an application at once: every process of its windows is sent
    /// SIGKILL (the user's own processes only). Reply: Done, or an error.
    ForceQuit {
        serial: u32,
        app: String,
    },
    /// The answer to [`ServerMsg::Alive`]: this client's loop is running.
    Alive {
        serial: u32,
    },
    /// Open files (absolute paths) and links with an application: `app`, a
    /// desktop entry id ("firefox.desktop"), or, empty, each one's default
    /// for its type (files milestone 1). The server starts them as the dock
    /// does. Reply: Done, or an error naming what could not be opened.
    Open {
        serial: u32,
        items: Vec<String>,
        app: String,
    },
    /// Put up a live tile on the dock, or change one of this client's with
    /// the same id (dock milestone 1; tile.rs). It stays until removed or
    /// until this connection ends. Reply: Done, or an error saying why the
    /// tile was refused.
    SetTile {
        serial: u32,
        tile: crate::tile::Tile,
    },
    /// Take down one of this client's tiles. Reply: Done, or an error.
    RemoveTile {
        serial: u32,
        id: String,
    },
    /// The agents' grants (Privacy > Agents; bus v27). Reply: [`ServerMsg::Grants`].
    ListGrants {
        serial: u32,
    },
    /// Take grants back: one agent's for one app, every one of an agent's
    /// (`app` empty), or every grant (both empty). They ask again next
    /// time. Reply: Done.
    RevokeGrants {
        serial: u32,
        agent: String,
        program: String,
        app: String,
    },
    /// Open the screenshot bar (Super+Shift+5's), on the screen under the
    /// pointer (bus v32; the Screenshot app). Reply: Done, or an error
    /// (locked, at the login screen).
    ScreenshotBar {
        serial: u32,
    },
    /// Open the Log Out dialog (bus v60), as the menu's Log Out… does: the
    /// person chooses there. Reply: Done, or an error (locked, at the login
    /// screen).
    LogOutDialog {
        serial: u32,
    },
    /// Do something with a drive (bus v34): eject or mount the one at
    /// `path`, or mount the disk image at `path`. Reply: DriveDone (where it
    /// is mounted, for a mount), or an error saying why not.
    Drive {
        serial: u32,
        action: DriveAction,
        path: String,
    },
    /// Fill a monitor (`screen`, its connector) with one color for a meter to
    /// read: red, green and blue as the screen is sent them, 0 to 65535. No
    /// pointer, nothing over it, nothing done to the color; the screens stay
    /// on. `None` gives the monitor back, as this connection's end does.
    /// Reply: Done, once the color is on the screen, or an error.
    Measure {
        serial: u32,
        screen: String,
        color: Option<[u16; 3]>,
    },
    /// Correct a monitor's colors by the profile kept for it (read again), or
    /// show them as they are, until the session ends or this is asked again.
    /// A monitor filled for a meter (`Measure`) is shown as it is unless
    /// `filled`, which lasts until it is given back. Reply: Done, once the
    /// screen shows it so, or an error saying why it cannot.
    Correct {
        serial: u32,
        screen: String,
        on: bool,
        filled: bool,
    },
    /// How long a monitor (`screen`, its connector) has been on, as far as
    /// this session knows. Reply: LitFor, or an error if there is no such one.
    LitFor {
        serial: u32,
        screen: String,
    },
    /// A long job of this program's (bus v78), by a number it chose. No reply
    /// but an error; what it is to do comes as TransferAsk. Its jobs that are
    /// not over when its connection ends have failed.
    Transfer {
        serial: u32,
        job: u32,
        say: crate::transfers::Say,
    },
    /// Something asked of a job in the list (its number there; 0: none).
    /// Reply: Done, or an error.
    TransferAct {
        serial: u32,
        id: u32,
        act: crate::transfers::Act,
    },
    /// Windows (window.rs).
    Window(crate::window::WinRequest),
    /// An agent's request (agent.rs; meaning milestone 1, step 3).
    Agent(crate::agent::AgentRequest),
}

impl ClientMsg {
    /// The bus version that brought this request (version 59's window: a client
    /// sends none newer than the version agreed with the server). Every kind
    /// is listed: a new one doesn't compile until it says its version.
    pub fn since(&self) -> u32 {
        match self {
            // A window's request: its own.
            ClientMsg::Window(r) => r.since(),
            ClientMsg::Subscribe { topic: Topic::Holds, .. } | ClientMsg::Unsubscribe { topic: Topic::Holds, .. } => {
                crate::window::HOLDS
            }
            ClientMsg::Subscribe { topic: Topic::Transfers, .. }
            | ClientMsg::Unsubscribe { topic: Topic::Transfers, .. } => crate::transfers::TRANSFERS,
            ClientMsg::Transfer { say, .. } => say.since(),
            ClientMsg::TransferAct { act, .. } => act.since(),
            ClientMsg::Hello { .. }
            | ClientMsg::Ping { .. }
            | ClientMsg::Subscribe { .. }
            | ClientMsg::Unsubscribe { .. }
            | ClientMsg::GetOutputs { .. }
            | ClientMsg::GetSettings { .. }
            | ClientMsg::Notify { .. }
            | ClientMsg::CloseNotification { .. }
            | ClientMsg::ListPlaces { .. }
            | ClientMsg::ForgetPlaces { .. }
            | ClientMsg::ListApps { .. }
            | ClientMsg::ServerGpu { .. }
            | ClientMsg::ForceQuit { .. }
            | ClientMsg::Alive { .. }
            | ClientMsg::Open { .. }
            | ClientMsg::SetTile { .. }
            | ClientMsg::RemoveTile { .. }
            | ClientMsg::ListGrants { .. }
            | ClientMsg::RevokeGrants { .. }
            | ClientMsg::ScreenshotBar { .. }
            | ClientMsg::Drive { .. }
            | ClientMsg::Agent { .. } => 58,
            ClientMsg::LogOutDialog { .. } => 60,
            ClientMsg::Measure { .. } => 75,
            ClientMsg::Correct { .. } => 76,
            ClientMsg::LitFor { .. } => 77,
        }
    }
}

/// An agent's grant for one app, as Privacy > Agents lists it (bus v27).
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub agent: String,
    /// The program the server saw run it (bus v29).
    pub program: String,
    /// The app's id, and its name for people (a window title of it, else the id).
    pub app: String,
    pub shown: String,
    /// "just now", "timed", "session", "always" or "never".
    pub span: String,
    /// What a timed grant has left, in minutes (0 for the others).
    pub minutes_left: u32,
    /// The agent has worked with the app in the last two minutes.
    pub working: bool,
}

/// A running application, as Force Quit lists it: its key (the dock's),
/// name, icon (`icon_side` square, RGBA; empty if none), whether it is
/// answering, and whether it is being force-quit now (asked to end, killed
/// in a moment if it does not).
#[derive(Debug, Clone, PartialEq)]
pub struct AppInfo {
    pub key: String,
    pub name: String,
    pub icon_side: u16,
    pub icon: Vec<u8>,
    pub responding: bool,
    pub quitting: bool,
    /// The processes of its windows.
    pub pids: Vec<u32>,
}

/// One of the server's GPU clients, as the kernel's DRM statistics give it
/// (vergence-sysinfo's drm::Client, without the dependency).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GpuClient {
    pub driver: String,
    pub id: u64,
    pub pdev: String,
    pub resident: u64,
    pub engines: Vec<GpuEngine>,
}

/// One engine's counter: busy nanoseconds (`total` 0), or busy cycles
/// against the GPU's total cycles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GpuEngine {
    pub name: String,
    pub cycles: bool,
    pub busy: u64,
    pub total: u64,
    pub capacity: u32,
}

/// The icon side Apps carries (points; drawn sharp at scale 1, smooth above).
pub const APP_ICON: u16 = 32;
/// The most files or links one Open asks for (more are refused by the server).
pub const MAX_OPEN: usize = 256;
/// The most applications one Apps message lists with icons (a frame is 64 KB).
pub const MAX_APP_ICONS: usize = 12;

/// Server to client.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMsg {
    Welcome {
        version: u32,
        client_id: u32,
    },
    Pong {
        serial: u32,
    },
    /// A request that has no other reply succeeded.
    Done {
        serial: u32,
    },
    Error {
        serial: u32,
        code: ErrorCode,
        message: String,
    },
    /// The monitors: a reply (serial of the request) or an event (serial 0),
    /// and the setup they make (the set of their EDIDs, hashed): settings kept
    /// per setup (the arrangement) are keyed by it.
    Outputs {
        serial: u32,
        outputs: Vec<OutputInfo>,
        setup: String,
    },
    /// Settings: a reply or the first event after subscribing (`complete`:
    /// every setting), or an event with the ones that changed. A setting
    /// that disappeared is not sent; a later version may add removals.
    Settings {
        serial: u32,
        complete: bool,
        settings: Vec<Setting>,
    },
    /// The id of a notification just shown.
    Notified {
        serial: u32,
        id: u32,
    },
    /// One of this client's notifications closed. `reason`: 1 expired, 2
    /// dismissed by the user, 3 closed by the client.
    NotificationClosed {
        id: u32,
        reason: u32,
    },
    /// The user chose an action on one of this client's notifications.
    ActionInvoked {
        id: u32,
        key: String,
    },
    /// The input devices present, and every kind this machine has had
    /// (remembered by the server across sessions): an event (serial 0).
    Inputs {
        serial: u32,
        devices: Vec<InputInfo>,
        seen: Vec<InputKind>,
    },
    /// The drives (bus v34): an event (serial 0) on subscribe and whenever
    /// the list changes.
    Drives {
        serial: u32,
        drives: Vec<DriveInfo>,
    },
    /// The settings files (desktop.toml, settings.toml) were written (bus
    /// v64): told to every program, which reads them as it did before.
    DesktopChanged,
    /// What keeps the screens on or the machine awake now (bus v71): an
    /// event (serial 0) on subscribe to [`Topic::Holds`] and on each change.
    Holds {
        serial: u32,
        holds: Vec<HoldInfo>,
    },
    /// A drive action done: where the drive or image is mounted (empty for an eject).
    DriveDone {
        serial: u32,
        path: String,
    },
    /// The apps window memory keeps places for (their class) and how many places each.
    Places {
        serial: u32,
        apps: Vec<(String, u32)>,
    },
    /// The agents' grants (bus v27).
    Grants {
        serial: u32,
        grants: Vec<Grant>,
    },
    /// The user's running applications.
    Apps {
        serial: u32,
        apps: Vec<AppInfo>,
    },
    /// The server's process and its GPU clients (none where the system
    /// keeps no statistics).
    ServerGpu {
        serial: u32,
        pid: u32,
        clients: Vec<GpuClient>,
    },
    /// Is this client's loop running? Answer with [`ClientMsg::Alive`] (the
    /// toolkit does, from its loop): a client that has not answered for a
    /// few seconds is "not responding" in Force Quit.
    Alive {
        serial: u32,
    },
    /// One of this client's tiles: its card opened (a live card may now
    /// publish about once a second) or closed (back to quiet).
    CardOpened {
        id: String,
    },
    CardClosed {
        id: String,
    },
    /// A click on one of this client's tiles that names no settings page.
    TileClicked {
        id: String,
    },
    /// A control on one of this client's cards was used (tile.rs `Control`).
    TileAction {
        id: String,
        control: String,
        value: f64,
    },
    /// A monitor this client had filled for a meter ([`ClientMsg::Measure`])
    /// was given back without its asking; `why` is for people.
    MeasureEnded {
        screen: String,
        why: String,
    },
    /// The answer to [`ClientMsg::LitFor`]. At least this long: a monitor may
    /// have been on before the session began.
    LitFor {
        serial: u32,
        seconds: u32,
    },
    /// What a job of this program's is to do now (bus v78).
    TransferAsk {
        job: u32,
        ask: crate::transfers::Ask,
    },
    /// The session's jobs (bus v78), in the order they began: an event
    /// (serial 0).
    Transfers {
        serial: u32,
        jobs: Vec<crate::transfers::Job>,
        /// Those of them that left a file (bus v79).
        files: Vec<crate::transfers::Leaves>,
        /// Those that failed and can be tried again (version 80).
        again: Vec<u32>,
    },
    /// Windows (window.rs).
    Window(crate::window::WinEvent),
    /// A reply to an agent (agent.rs; meaning milestone 1, step 3).
    Agent(crate::agent::AgentEvent),
}

impl ServerMsg {
    /// The bus version that brought this message (version 59's window: the
    /// server sends none newer than the version agreed with a client). Every
    /// kind is listed: a new one doesn't compile until it says its version.
    pub fn since(&self) -> u32 {
        match self {
            // A window's event: its own.
            ServerMsg::Window(e) => e.since(),
            ServerMsg::Welcome { .. }
            | ServerMsg::Pong { .. }
            | ServerMsg::Done { .. }
            | ServerMsg::Error { .. }
            | ServerMsg::Outputs { .. }
            | ServerMsg::Settings { .. }
            | ServerMsg::Notified { .. }
            | ServerMsg::NotificationClosed { .. }
            | ServerMsg::ActionInvoked { .. }
            | ServerMsg::Inputs { .. }
            | ServerMsg::Drives { .. }
            | ServerMsg::DriveDone { .. }
            | ServerMsg::Places { .. }
            | ServerMsg::Grants { .. }
            | ServerMsg::Apps { .. }
            | ServerMsg::ServerGpu { .. }
            | ServerMsg::Alive { .. }
            | ServerMsg::CardOpened { .. }
            | ServerMsg::CardClosed { .. }
            | ServerMsg::TileClicked { .. }
            | ServerMsg::TileAction { .. }
            | ServerMsg::Agent { .. } => 58,
            ServerMsg::DesktopChanged => 64,
            ServerMsg::MeasureEnded { .. } => 75,
            ServerMsg::LitFor { .. } => 77,
            ServerMsg::Holds { .. } => crate::window::HOLDS,
            ServerMsg::TransferAsk { .. } | ServerMsg::Transfers { .. } => crate::transfers::TRANSFERS,
        }
    }
}

mod op {
    // Client to server.
    pub const HELLO: u16 = 1;
    pub const PING: u16 = 2;
    pub const SUBSCRIBE: u16 = 3;
    pub const UNSUBSCRIBE: u16 = 4;
    pub const GET_OUTPUTS: u16 = 5;
    pub const GET_SETTINGS: u16 = 6;
    pub const NOTIFY: u16 = 7;
    pub const CLOSE_NOTIFICATION: u16 = 8;
    pub const LIST_PLACES: u16 = 9;
    pub const FORGET_PLACES: u16 = 10;
    pub const LIST_APPS: u16 = 11;
    pub const FORCE_QUIT: u16 = 12;
    pub const ALIVE_REPLY: u16 = 13;
    pub const OPEN: u16 = 14;
    pub const SET_TILE: u16 = 15;
    pub const REMOVE_TILE: u16 = 16;
    pub const LIST_GRANTS: u16 = 17;
    pub const REVOKE_GRANTS: u16 = 18;
    pub const SCREENSHOT_BAR: u16 = 19;
    pub const DRIVE: u16 = 20;
    pub const SERVER_GPU: u16 = 21;
    pub const LOG_OUT_DIALOG: u16 = 22;
    pub const MEASURE: u16 = 23;
    pub const CORRECT: u16 = 24;
    pub const LIT_FOR: u16 = 25;
    pub const TRANSFER: u16 = 26;
    pub const TRANSFER_ACT: u16 = 27;
    // Server to client.
    pub const WELCOME: u16 = 1;
    pub const PONG: u16 = 2;
    pub const DONE: u16 = 3;
    pub const ERROR: u16 = 4;
    pub const OUTPUTS: u16 = 5;
    pub const SETTINGS: u16 = 6;
    pub const NOTIFIED: u16 = 7;
    pub const NOTIFICATION_CLOSED: u16 = 8;
    pub const ACTION_INVOKED: u16 = 9;
    pub const INPUTS: u16 = 10;
    pub const PLACES: u16 = 11;
    pub const APPS: u16 = 12;
    pub const ALIVE: u16 = 13;
    pub const CARD_OPENED: u16 = 14;
    pub const CARD_CLOSED: u16 = 15;
    pub const TILE_CLICKED: u16 = 16;
    pub const TILE_ACTION: u16 = 17;
    pub const GRANTS: u16 = 18;
    pub const DRIVES: u16 = 19;
    pub const DRIVE_DONE: u16 = 20;
    pub const SERVER_GPU_INFO: u16 = 21;
    pub const DESKTOP_CHANGED: u16 = 22;
    pub const HOLDS: u16 = 23;
    pub const MEASURE_ENDED: u16 = 24;
    pub const LIT: u16 = 25;
    pub const TRANSFER_ASK: u16 = 26;
    pub const TRANSFERS: u16 = 27;
}

fn put_setting_value(e: &mut Encoder, v: &SettingValue) {
    match v {
        SettingValue::Bool(b) => e.u8(1).bool(*b),
        SettingValue::U32(x) => e.u8(2).u32(*x),
        SettingValue::I32(x) => e.u8(3).i32(*x),
        SettingValue::F64(x) => e.u8(4).f64(*x),
        SettingValue::Str(s) => e.u8(5).str(s),
        SettingValue::Rgb(r, g, b) => e.u8(6).f64(*r).f64(*g).f64(*b),
    };
}

fn get_setting_value(d: &mut Decoder) -> Result<SettingValue, WireError> {
    Ok(match d.u8()? {
        1 => SettingValue::Bool(d.bool()?),
        2 => SettingValue::U32(d.u32()?),
        3 => SettingValue::I32(d.i32()?),
        4 => SettingValue::F64(d.f64()?),
        5 => SettingValue::Str(d.str()?),
        6 => SettingValue::Rgb(d.f64()?, d.f64()?, d.f64()?),
        _ => return Err(WireError::BadValue("setting value")),
    })
}

/// A decode failure that the server answers with an error rather than
/// ending the connection: the frame was well formed but its content wasn't
/// understood (a newer client, most likely).
#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    /// The request's serial when it could be read, else 0.
    pub serial: u32,
    pub code: ErrorCode,
    pub error: WireError,
}

fn topic(d: &mut Decoder) -> Result<Topic, (u16, WireError)> {
    let v = d.u16().map_err(|e| (0, e))?;
    Topic::from_wire(v).ok_or((v, WireError::BadValue("topic")))
}

impl ClientMsg {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            ClientMsg::Hello { version, app_id, oldest } => {
                let mut e = Encoder::frame(op::HELLO);
                e.u32(*version).str(app_id).u32(*oldest);
                e
            }
            ClientMsg::Ping { serial } => {
                let mut e = Encoder::frame(op::PING);
                e.u32(*serial);
                e
            }
            ClientMsg::Subscribe { serial, topic } | ClientMsg::Unsubscribe { serial, topic } => {
                let opcode = if matches!(self, ClientMsg::Subscribe { .. }) { op::SUBSCRIBE } else { op::UNSUBSCRIBE };
                let mut e = Encoder::frame(opcode);
                e.u32(*serial).u16(topic.to_wire());
                e
            }
            ClientMsg::GetOutputs { serial } => {
                let mut e = Encoder::frame(op::GET_OUTPUTS);
                e.u32(*serial);
                e
            }
            ClientMsg::GetSettings { serial } => {
                let mut e = Encoder::frame(op::GET_SETTINGS);
                e.u32(*serial);
                e
            }
            ClientMsg::Notify { serial, replaces, summary, body, urgency, timeout_ms, actions } => {
                let mut e = Encoder::frame(op::NOTIFY);
                e.u32(*serial).u32(*replaces).str(summary).str(body).u8(*urgency).i32(*timeout_ms).count(actions.len());
                for (k, l) in actions {
                    e.str(k).str(l);
                }
                e
            }
            ClientMsg::CloseNotification { serial, id } => {
                let mut e = Encoder::frame(op::CLOSE_NOTIFICATION);
                e.u32(*serial).u32(*id);
                e
            }
            ClientMsg::ListPlaces { serial } => {
                let mut e = Encoder::frame(op::LIST_PLACES);
                e.u32(*serial);
                e
            }
            ClientMsg::ListGrants { serial } => {
                let mut e = Encoder::frame(op::LIST_GRANTS);
                e.u32(*serial);
                e
            }
            ClientMsg::RevokeGrants { serial, agent, program, app } => {
                let mut e = Encoder::frame(op::REVOKE_GRANTS);
                e.u32(*serial).str(agent).str(program).str(app);
                e
            }
            ClientMsg::ForgetPlaces { serial, app } => {
                let mut e = Encoder::frame(op::FORGET_PLACES);
                e.u32(*serial).str(app);
                e
            }
            ClientMsg::ListApps { serial } => {
                let mut e = Encoder::frame(op::LIST_APPS);
                e.u32(*serial);
                e
            }
            ClientMsg::ServerGpu { serial } => {
                let mut e = Encoder::frame(op::SERVER_GPU);
                e.u32(*serial);
                e
            }
            ClientMsg::LogOutDialog { serial } => {
                let mut e = Encoder::frame(op::LOG_OUT_DIALOG);
                e.u32(*serial);
                e
            }
            ClientMsg::Measure { serial, screen, color } => {
                let mut e = Encoder::frame(op::MEASURE);
                e.u32(*serial).str(screen).bool(color.is_some());
                for v in color.iter().flatten() {
                    e.u16(*v);
                }
                e
            }
            ClientMsg::Correct { serial, screen, on, filled } => {
                let mut e = Encoder::frame(op::CORRECT);
                e.u32(*serial).str(screen).bool(*on).bool(*filled);
                e
            }
            ClientMsg::Transfer { serial, job, say } => {
                let mut e = Encoder::frame(op::TRANSFER);
                e.u32(*serial).u32(*job);
                say.encode(&mut e);
                e
            }
            ClientMsg::TransferAct { serial, id, act } => {
                let mut e = Encoder::frame(op::TRANSFER_ACT);
                e.u32(*serial).u32(*id);
                crate::transfers::put_act(&mut e, *act);
                e
            }
            ClientMsg::LitFor { serial, screen } => {
                let mut e = Encoder::frame(op::LIT_FOR);
                e.u32(*serial).str(screen);
                e
            }
            ClientMsg::ScreenshotBar { serial } => {
                let mut e = Encoder::frame(op::SCREENSHOT_BAR);
                e.u32(*serial);
                e
            }
            ClientMsg::Drive { serial, action, path } => {
                let mut e = Encoder::frame(op::DRIVE);
                e.u32(*serial).u8(action.to_wire()).str(path);
                e
            }
            ClientMsg::ForceQuit { serial, app } => {
                let mut e = Encoder::frame(op::FORCE_QUIT);
                e.u32(*serial).str(app);
                e
            }
            ClientMsg::Open { serial, items, app } => {
                let mut e = Encoder::frame(op::OPEN);
                e.u32(*serial).str(app).count(items.len());
                for i in items {
                    e.str(i);
                }
                e
            }
            ClientMsg::Alive { serial } => {
                let mut e = Encoder::frame(op::ALIVE_REPLY);
                e.u32(*serial);
                e
            }
            ClientMsg::SetTile { serial, tile } => {
                let mut e = Encoder::frame(op::SET_TILE);
                e.u32(*serial);
                tile.encode(&mut e);
                e
            }
            ClientMsg::RemoveTile { serial, id } => {
                let mut e = Encoder::frame(op::REMOVE_TILE);
                e.u32(*serial).str(id);
                e
            }
            // Its descriptors are lost here: send it with encode_with_fds.
            ClientMsg::Window(w) => return w.encode().map(|(bytes, _)| bytes),
            ClientMsg::Agent(a) => return a.encode(),
        };
        e.finish()
    }

    /// The frame and the descriptors that go beside it (borrowed from the
    /// message, which must outlive the write).
    pub fn encode_with_fds(&self) -> Result<(Vec<u8>, Vec<std::os::fd::RawFd>), WireError> {
        match self {
            ClientMsg::Window(w) => w.encode(),
            m => Ok((m.encode()?, Vec::new())),
        }
    }

    /// As [`ClientMsg::decode`], taking the descriptors a message carries
    /// from `fds`. A window message that does not decode is an error to end
    /// the connection with (its descriptors may be out of step).
    pub fn decode_with_fds(frame: &Frame, fds: &mut dyn crate::window::FdSource) -> Result<ClientMsg, Unknown> {
        if crate::window::is_window_opcode(frame.opcode) {
            return crate::window::WinRequest::decode(frame.opcode, &frame.payload, fds)
                .map(ClientMsg::Window)
                .map_err(|error| Unknown { serial: 0, code: ErrorCode::BadMessage, error });
        }
        ClientMsg::decode(frame)
    }

    pub fn decode(frame: &Frame) -> Result<ClientMsg, Unknown> {
        if crate::window::is_window_opcode(frame.opcode) {
            return ClientMsg::decode_with_fds(frame, &mut crate::window::NoFds);
        }
        if crate::agent::is_agent_opcode(frame.opcode) {
            return crate::agent::AgentRequest::decode(frame.opcode, &frame.payload)
                .map(ClientMsg::Agent)
                .map_err(|(serial, error)| Unknown { serial, code: ErrorCode::BadMessage, error });
        }
        let mut d = Decoder::new(&frame.payload);
        let bad = |serial: u32, error: WireError| Unknown { serial, code: ErrorCode::BadMessage, error };
        match frame.opcode {
            op::HELLO => {
                let version = d.u32().map_err(|e| bad(0, e))?;
                let app_id = d.str().map_err(|e| bad(0, e))?;
                // Version 58's Hello ends here: it works only with a server of its own version.
                let oldest = if d.at_end() { version } else { d.u32().map_err(|e| bad(0, e))? };
                Ok(ClientMsg::Hello { version, app_id, oldest })
            }
            op::PING => Ok(ClientMsg::Ping { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::SUBSCRIBE | op::UNSUBSCRIBE => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let topic = topic(&mut d).map_err(|(v, error)| Unknown {
                    serial,
                    code: if v == 0 && error == WireError::Short {
                        ErrorCode::BadMessage
                    } else {
                        ErrorCode::UnknownTopic
                    },
                    error,
                })?;
                Ok(if frame.opcode == op::SUBSCRIBE {
                    ClientMsg::Subscribe { serial, topic }
                } else {
                    ClientMsg::Unsubscribe { serial, topic }
                })
            }
            op::GET_OUTPUTS => Ok(ClientMsg::GetOutputs { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::GET_SETTINGS => Ok(ClientMsg::GetSettings { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::NOTIFY => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    let replaces = d.u32()?;
                    let summary = d.str()?;
                    let body = d.str()?;
                    let urgency = d.u8()?;
                    let timeout_ms = d.i32()?;
                    let n = d.count(8)?;
                    let mut actions = Vec::with_capacity(n);
                    for _ in 0..n {
                        actions.push((d.str()?, d.str()?));
                    }
                    Ok(ClientMsg::Notify { serial, replaces, summary, body, urgency, timeout_ms, actions })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            op::CLOSE_NOTIFICATION => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let id = d.u32().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::CloseNotification { serial, id })
            }
            op::LIST_PLACES => Ok(ClientMsg::ListPlaces { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::LIST_GRANTS => Ok(ClientMsg::ListGrants { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::REVOKE_GRANTS => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let (agent, program, app) = (
                    d.str().map_err(|e| bad(serial, e))?,
                    d.str().map_err(|e| bad(serial, e))?,
                    d.str().map_err(|e| bad(serial, e))?,
                );
                Ok(ClientMsg::RevokeGrants { serial, agent, program, app })
            }
            op::FORGET_PLACES => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let app = d.str().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::ForgetPlaces { serial, app })
            }
            op::LIST_APPS => Ok(ClientMsg::ListApps { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::SERVER_GPU => Ok(ClientMsg::ServerGpu { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::SCREENSHOT_BAR => Ok(ClientMsg::ScreenshotBar { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::LOG_OUT_DIALOG => Ok(ClientMsg::LogOutDialog { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::MEASURE => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    let screen = d.str()?;
                    let color = if d.bool()? { Some([d.u16()?, d.u16()?, d.u16()?]) } else { None };
                    Ok(ClientMsg::Measure { serial, screen, color })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            op::TRANSFER => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    Ok(ClientMsg::Transfer { serial, job: d.u32()?, say: crate::transfers::Say::decode(&mut d)? })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            op::TRANSFER_ACT => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    Ok(ClientMsg::TransferAct { serial, id: d.u32()?, act: crate::transfers::get_act(&mut d)? })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            op::LIT_FOR => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let screen = d.str().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::LitFor { serial, screen })
            }
            op::CORRECT => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    Ok(ClientMsg::Correct { serial, screen: d.str()?, on: d.bool()?, filled: d.bool()? })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            op::DRIVE => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let action = DriveAction::from_wire(d.u8().map_err(|e| bad(serial, e))?)
                    .ok_or_else(|| bad(serial, WireError::BadValue("drive action")))?;
                let path = d.str().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::Drive { serial, action, path })
            }
            op::FORCE_QUIT => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let app = d.str().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::ForceQuit { serial, app })
            }
            op::ALIVE_REPLY => Ok(ClientMsg::Alive { serial: d.u32().map_err(|e| bad(0, e))? }),
            op::SET_TILE => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let tile = crate::tile::Tile::decode(&mut d).map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::SetTile { serial, tile })
            }
            op::REMOVE_TILE => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let id = d.str().map_err(|e| bad(serial, e))?;
                Ok(ClientMsg::RemoveTile { serial, id })
            }
            op::OPEN => {
                let serial = d.u32().map_err(|e| bad(0, e))?;
                let rest = (|| -> Result<ClientMsg, WireError> {
                    let app = d.str()?;
                    let n = d.count(4)?;
                    let mut items = Vec::with_capacity(n.min(MAX_OPEN));
                    for _ in 0..n {
                        items.push(d.str()?);
                    }
                    Ok(ClientMsg::Open { serial, items, app })
                })();
                rest.map_err(|e| bad(serial, e))
            }
            other => {
                // Every request starts with its serial; answer with it if present.
                let serial = d.u32().unwrap_or(0);
                Err(bad(serial, WireError::UnknownOpcode(other)))
            }
        }
    }
}

impl ServerMsg {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            ServerMsg::Welcome { version, client_id } => {
                let mut e = Encoder::frame(op::WELCOME);
                e.u32(*version).u32(*client_id);
                e
            }
            ServerMsg::Pong { serial } => {
                let mut e = Encoder::frame(op::PONG);
                e.u32(*serial);
                e
            }
            ServerMsg::Done { serial } => {
                let mut e = Encoder::frame(op::DONE);
                e.u32(*serial);
                e
            }
            ServerMsg::Error { serial, code, message } => {
                let mut e = Encoder::frame(op::ERROR);
                e.u32(*serial).u16(code.to_wire()).str(message);
                e
            }
            ServerMsg::Outputs { serial, outputs, setup } => {
                let mut e = Encoder::frame(op::OUTPUTS);
                e.u32(*serial).count(outputs.len());
                for o in outputs {
                    e.str(&o.id)
                        .str(&o.name)
                        .str(&o.description)
                        .i32(o.x)
                        .i32(o.y)
                        .i32(o.width)
                        .i32(o.height)
                        .f64(o.scale)
                        .str(&o.note)
                        .f64(o.default_scale)
                        .f64(o.base_scale)
                        .str(&o.shown_by)
                        .str(&o.drawn_by)
                        .count(o.modes.len());
                    for m in &o.modes {
                        e.u32(m.width).u32(m.height).u32(m.refresh_mhz).bool(m.preferred);
                    }
                    e.u32(o.mode).f64(o.text_ratio).bool(o.vrr);
                }
                e.str(setup);
                e
            }
            ServerMsg::Settings { serial, complete, settings } => {
                let mut e = Encoder::frame(op::SETTINGS);
                e.u32(*serial).bool(*complete).count(settings.len());
                for s in settings {
                    e.str(&s.namespace).str(&s.key);
                    put_setting_value(&mut e, &s.value);
                }
                e
            }
            ServerMsg::Notified { serial, id } => {
                let mut e = Encoder::frame(op::NOTIFIED);
                e.u32(*serial).u32(*id);
                e
            }
            ServerMsg::NotificationClosed { id, reason } => {
                let mut e = Encoder::frame(op::NOTIFICATION_CLOSED);
                e.u32(*id).u32(*reason);
                e
            }
            ServerMsg::DesktopChanged => Encoder::frame(op::DESKTOP_CHANGED),
            ServerMsg::MeasureEnded { screen, why } => {
                let mut e = Encoder::frame(op::MEASURE_ENDED);
                e.str(screen).str(why);
                e
            }
            ServerMsg::LitFor { serial, seconds } => {
                let mut e = Encoder::frame(op::LIT);
                e.u32(*serial).u32(*seconds);
                e
            }
            ServerMsg::TransferAsk { job, ask } => {
                let mut e = Encoder::frame(op::TRANSFER_ASK);
                e.u32(*job);
                crate::transfers::put_ask(&mut e, *ask);
                e
            }
            ServerMsg::Transfers { serial, jobs, files, again } => {
                let mut e = Encoder::frame(op::TRANSFERS);
                e.u32(*serial).count(jobs.len());
                for j in jobs {
                    j.encode(&mut e);
                }
                crate::transfers::put_leaves(&mut e, files);
                crate::transfers::put_ids(&mut e, again);
                e
            }
            ServerMsg::Holds { serial, holds } => {
                let mut e = Encoder::frame(op::HOLDS);
                e.u32(*serial).count(holds.len());
                for h in holds {
                    e.bool(h.screens).str(&h.app).str(&h.why);
                }
                e
            }
            ServerMsg::ActionInvoked { id, key } => {
                let mut e = Encoder::frame(op::ACTION_INVOKED);
                e.u32(*id).str(key);
                e
            }
            ServerMsg::Alive { serial } => {
                let mut e = Encoder::frame(op::ALIVE);
                e.u32(*serial);
                e
            }
            ServerMsg::CardOpened { id } | ServerMsg::CardClosed { id } | ServerMsg::TileClicked { id } => {
                let opcode = match self {
                    ServerMsg::CardOpened { .. } => op::CARD_OPENED,
                    ServerMsg::CardClosed { .. } => op::CARD_CLOSED,
                    _ => op::TILE_CLICKED,
                };
                let mut e = Encoder::frame(opcode);
                e.str(id);
                e
            }
            ServerMsg::TileAction { id, control, value } => {
                let mut e = Encoder::frame(op::TILE_ACTION);
                e.str(id).str(control).f64(*value);
                e
            }
            ServerMsg::Apps { serial, apps } => {
                let mut e = Encoder::frame(op::APPS);
                e.u32(*serial).count(apps.len());
                for a in apps {
                    e.str(&a.key).str(&a.name).u16(a.icon_side).bytes(&a.icon).bool(a.responding).bool(a.quitting);
                    e.count(a.pids.len());
                    for p in &a.pids {
                        e.u32(*p);
                    }
                }
                e
            }
            ServerMsg::ServerGpu { serial, pid, clients } => {
                let mut e = Encoder::frame(op::SERVER_GPU_INFO);
                e.u32(*serial).u32(*pid).count(clients.len());
                for c in clients {
                    e.str(&c.driver).u64(c.id).str(&c.pdev).u64(c.resident).count(c.engines.len());
                    for g in &c.engines {
                        e.str(&g.name).bool(g.cycles).u64(g.busy).u64(g.total).u32(g.capacity);
                    }
                }
                e
            }
            ServerMsg::Places { serial, apps } => {
                let mut e = Encoder::frame(op::PLACES);
                e.u32(*serial).count(apps.len());
                for (a, n) in apps {
                    e.str(a).u32(*n);
                }
                e
            }
            ServerMsg::Grants { serial, grants } => {
                let mut e = Encoder::frame(op::GRANTS);
                e.u32(*serial).count(grants.len());
                for g in grants {
                    e.str(&g.agent)
                        .str(&g.program)
                        .str(&g.app)
                        .str(&g.shown)
                        .str(&g.span)
                        .u32(g.minutes_left)
                        .bool(g.working);
                }
                e
            }
            ServerMsg::Drives { serial, drives } => {
                let mut e = Encoder::frame(op::DRIVES);
                e.u32(*serial).count(drives.len());
                for d in drives {
                    e.str(&d.name).str(&d.path).u8(d.kind.to_wire()).bool(d.mounted).bool(d.ejectable).str(&d.device);
                }
                e
            }
            ServerMsg::DriveDone { serial, path } => {
                let mut e = Encoder::frame(op::DRIVE_DONE);
                e.u32(*serial).str(path);
                e
            }
            ServerMsg::Inputs { serial, devices, seen } => {
                let mut e = Encoder::frame(op::INPUTS);
                e.u32(*serial).count(devices.len());
                for dev in devices {
                    e.str(&dev.name).u8(dev.kind.to_wire());
                }
                e.count(seen.len());
                for k in seen {
                    e.u8(k.to_wire());
                }
                e
            }
            // Its descriptors are lost here: send it with encode_with_fds.
            ServerMsg::Window(w) => return w.encode().map(|(bytes, _)| bytes),
            ServerMsg::Agent(a) => return a.encode(),
        };
        e.finish()
    }

    /// The frame and the descriptors that go beside it.
    pub fn encode_with_fds(&self) -> Result<(Vec<u8>, Vec<std::os::fd::RawFd>), WireError> {
        match self {
            ServerMsg::Window(w) => w.encode(),
            m => Ok((m.encode()?, Vec::new())),
        }
    }

    /// As [`ServerMsg::decode`], taking the descriptors a message carries from `fds`.
    pub fn decode_with_fds(frame: &Frame, fds: &mut dyn crate::window::FdSource) -> Result<ServerMsg, WireError> {
        if crate::window::is_window_opcode(frame.opcode) {
            return crate::window::WinEvent::decode(frame.opcode, &frame.payload, fds).map(ServerMsg::Window);
        }
        ServerMsg::decode(frame)
    }

    pub fn decode(frame: &Frame) -> Result<ServerMsg, WireError> {
        if crate::window::is_window_opcode(frame.opcode) {
            return ServerMsg::decode_with_fds(frame, &mut crate::window::NoFds);
        }
        if crate::agent::is_agent_opcode(frame.opcode) {
            return crate::agent::AgentEvent::decode(frame.opcode, &frame.payload).map(ServerMsg::Agent);
        }
        let mut d = Decoder::new(&frame.payload);
        Ok(match frame.opcode {
            op::WELCOME => ServerMsg::Welcome { version: d.u32()?, client_id: d.u32()? },
            op::PONG => ServerMsg::Pong { serial: d.u32()? },
            op::DONE => ServerMsg::Done { serial: d.u32()? },
            op::ERROR => ServerMsg::Error { serial: d.u32()?, code: ErrorCode::from_wire(d.u16()?), message: d.str()? },
            op::OUTPUTS => {
                let serial = d.u32()?;
                // Each output: six strings (4 bytes each at least), four i32, three f64, a count and an index.
                let n = d.count(4 + 4 + 4 + 16 + 8 + 4 + 16 + 4 + 4 + 8)?;
                let mut outputs = Vec::with_capacity(n);
                for _ in 0..n {
                    outputs.push(OutputInfo {
                        id: d.str()?,
                        name: d.str()?,
                        description: d.str()?,
                        x: d.i32()?,
                        y: d.i32()?,
                        width: d.i32()?,
                        height: d.i32()?,
                        scale: d.f64()?,
                        note: d.str()?,
                        default_scale: d.f64()?,
                        base_scale: d.f64()?,
                        shown_by: d.str()?,
                        drawn_by: d.str()?,
                        modes: {
                            let n = d.count(13)?;
                            let mut v = Vec::with_capacity(n);
                            for _ in 0..n {
                                v.push(ModeInfo {
                                    width: d.u32()?,
                                    height: d.u32()?,
                                    refresh_mhz: d.u32()?,
                                    preferred: d.bool()?,
                                });
                            }
                            v
                        },
                        mode: d.u32()?,
                        text_ratio: d.f64()?,
                        vrr: d.bool()?,
                    });
                }
                let setup = d.str()?;
                ServerMsg::Outputs { serial, outputs, setup }
            }
            op::SETTINGS => {
                let serial = d.u32()?;
                let complete = d.bool()?;
                // Each setting: two strings and a tagged value (at least 4 + 4 + 2 bytes).
                let n = d.count(10)?;
                let mut settings = Vec::with_capacity(n);
                for _ in 0..n {
                    settings.push(Setting { namespace: d.str()?, key: d.str()?, value: get_setting_value(&mut d)? });
                }
                ServerMsg::Settings { serial, complete, settings }
            }
            op::NOTIFIED => ServerMsg::Notified { serial: d.u32()?, id: d.u32()? },
            op::NOTIFICATION_CLOSED => ServerMsg::NotificationClosed { id: d.u32()?, reason: d.u32()? },
            op::ACTION_INVOKED => ServerMsg::ActionInvoked { id: d.u32()?, key: d.str()? },
            op::DESKTOP_CHANGED => ServerMsg::DesktopChanged,
            op::MEASURE_ENDED => ServerMsg::MeasureEnded { screen: d.str()?, why: d.str()? },
            op::LIT => ServerMsg::LitFor { serial: d.u32()?, seconds: d.u32()? },
            op::TRANSFER_ASK => ServerMsg::TransferAsk { job: d.u32()?, ask: crate::transfers::get_ask(&mut d)? },
            op::TRANSFERS => {
                let serial = d.u32()?;
                let n = d.count(crate::transfers::Job::LEAST)?;
                let jobs = (0..n).map(|_| crate::transfers::Job::decode(&mut d)).collect::<Result<_, _>>()?;
                let files = crate::transfers::get_leaves(&mut d)?;
                ServerMsg::Transfers { serial, jobs, files, again: crate::transfers::get_ids(&mut d)? }
            }
            op::HOLDS => {
                let serial = d.u32()?;
                let n = d.count(3)?;
                let mut holds = Vec::with_capacity(n);
                for _ in 0..n {
                    holds.push(HoldInfo { screens: d.bool()?, app: d.str()?, why: d.str()? });
                }
                ServerMsg::Holds { serial, holds }
            }
            op::ALIVE => ServerMsg::Alive { serial: d.u32()? },
            op::CARD_OPENED => ServerMsg::CardOpened { id: d.str()? },
            op::CARD_CLOSED => ServerMsg::CardClosed { id: d.str()? },
            op::TILE_CLICKED => ServerMsg::TileClicked { id: d.str()? },
            op::TILE_ACTION => ServerMsg::TileAction { id: d.str()?, control: d.str()?, value: d.f64()? },
            op::APPS => {
                let serial = d.u32()?;
                let n = d.count(14)?;
                let mut apps = Vec::with_capacity(n);
                for _ in 0..n {
                    let (key, name, icon_side) = (d.str()?, d.str()?, d.u16()?);
                    let icon = d.bytes()?.to_vec();
                    if !icon.is_empty() && icon.len() != icon_side as usize * icon_side as usize * 4 {
                        return Err(WireError::BadValue("app icon"));
                    }
                    let (responding, quitting) = (d.bool()?, d.bool()?);
                    let np = d.count(4)?;
                    let mut pids = Vec::with_capacity(np);
                    for _ in 0..np {
                        pids.push(d.u32()?);
                    }
                    apps.push(AppInfo { key, name, icon_side, icon, responding, quitting, pids });
                }
                ServerMsg::Apps { serial, apps }
            }
            op::SERVER_GPU_INFO => {
                let (serial, pid) = (d.u32()?, d.u32()?);
                // Each client: two strings, two u64 and a count, at least.
                let n = d.count(28)?;
                let mut clients = Vec::with_capacity(n);
                for _ in 0..n {
                    let (driver, id, pdev, resident) = (d.str()?, d.u64()?, d.str()?, d.u64()?);
                    // Each engine: a string, a bool, two u64 and a u32.
                    let m = d.count(25)?;
                    let mut engines = Vec::with_capacity(m);
                    for _ in 0..m {
                        engines.push(GpuEngine {
                            name: d.str()?,
                            cycles: d.bool()?,
                            busy: d.u64()?,
                            total: d.u64()?,
                            capacity: d.u32()?,
                        });
                    }
                    clients.push(GpuClient { driver, id, pdev, resident, engines });
                }
                ServerMsg::ServerGpu { serial, pid, clients }
            }
            op::PLACES => {
                let serial = d.u32()?;
                let n = d.count(8)?;
                let mut apps = Vec::with_capacity(n);
                for _ in 0..n {
                    apps.push((d.str()?, d.u32()?));
                }
                ServerMsg::Places { serial, apps }
            }
            op::GRANTS => {
                let serial = d.u32()?;
                let n = d.count(16 + 5)?;
                let mut grants = Vec::with_capacity(n);
                for _ in 0..n {
                    grants.push(Grant {
                        agent: d.str()?,
                        program: d.str()?,
                        app: d.str()?,
                        shown: d.str()?,
                        span: d.str()?,
                        minutes_left: d.u32()?,
                        working: d.bool()?,
                    });
                }
                ServerMsg::Grants { serial, grants }
            }
            op::DRIVES => {
                let serial = d.u32()?;
                // Each drive: three strings (4 bytes at least each), a kind, two flags.
                let n = d.count(15)?;
                let mut drives = Vec::with_capacity(n);
                for _ in 0..n {
                    drives.push(DriveInfo {
                        name: d.str()?,
                        path: d.str()?,
                        kind: DriveKind::from_wire(d.u8()?),
                        mounted: d.bool()?,
                        ejectable: d.bool()?,
                        device: d.str()?,
                    });
                }
                ServerMsg::Drives { serial, drives }
            }
            op::DRIVE_DONE => ServerMsg::DriveDone { serial: d.u32()?, path: d.str()? },
            op::INPUTS => {
                let serial = d.u32()?;
                // Each device: a string (4 bytes at least) and its kind.
                let n = d.count(5)?;
                let mut devices = Vec::with_capacity(n);
                for _ in 0..n {
                    devices.push(InputInfo { name: d.str()?, kind: InputKind::from_wire(d.u8()?) });
                }
                let n = d.count(1)?;
                let mut seen = Vec::with_capacity(n);
                for _ in 0..n {
                    seen.push(InputKind::from_wire(d.u8()?));
                }
                ServerMsg::Inputs { serial, devices, seen }
            }
            other => return Err(WireError::UnknownOpcode(other)),
        })
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// Version 59's window: the version a client and this server speak.
    #[test]
    fn the_version_both_speak() {
        assert_eq!(agreed(VERSION, OLDEST_SERVER), Some(VERSION));
        assert_eq!(agreed(FLOOR, FLOOR), Some(FLOOR), "the oldest taken");
        assert_eq!(agreed(FLOOR - 1, FLOOR - 1), None, "older than the floor");
        assert_eq!(agreed(VERSION + 3, VERSION), Some(VERSION), "a newer client that can work with us: ours");
        assert_eq!(agreed(VERSION + 3, VERSION + 1), None, "a newer client that needs more");
    }

    /// A 58 client's Hello (no `oldest`) reads as working only with its own version.
    #[test]
    fn a_58_hello_still_reads() {
        let mut e = Encoder::frame(op::HELLO);
        e.u32(58).str("vergence-term");
        let bytes = e.finish().unwrap();
        let frame = Frame { opcode: op::HELLO, payload: bytes[6..].to_vec() };
        let m = ClientMsg::decode(&frame).unwrap();
        assert_eq!(m, ClientMsg::Hello { version: 58, app_id: "vergence-term".into(), oldest: 58 });
        assert_eq!(agreed(58, 58), Some(58));
    }

    /// Nothing today is newer than the floor, so a 58 client is sent everything it was.
    #[test]
    fn every_message_today_is_old_enough_for_58() {
        let msgs = [
            ServerMsg::Welcome { version: 58, client_id: 1 },
            ServerMsg::Pong { serial: 1 },
            ServerMsg::Window(crate::window::WinEvent::Close { window: 1 }),
        ];
        for m in msgs {
            assert!(m.since() <= FLOOR, "{m:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfers::{Act, Ask, At, Begin, Job, Leaves, Say, State};
    use crate::wire::FrameReader;

    fn frame(bytes: &[u8]) -> Frame {
        let mut r = FrameReader::new();
        r.push(bytes);
        r.next_frame().unwrap().unwrap()
    }

    fn outputs() -> Vec<OutputInfo> {
        vec![
            OutputInfo {
                id: "3f2a9c0e1b7d4a55".into(),
                name: "eDP-1".into(),
                description: "14\" 4K".into(),
                x: 0,
                y: 0,
                width: 1170,
                height: 658,
                scale: 3.283_333,
                note: "calculated".into(),
                default_scale: 3.0,
                base_scale: 3.0,
                shown_by: "Intel graphics (i915)".into(),
                drawn_by: "Intel graphics (i915)".into(),
                modes: vec![
                    ModeInfo { width: 3840, height: 2160, refresh_mhz: 60000, preferred: true },
                    ModeInfo { width: 1920, height: 1080, refresh_mhz: 59940, preferred: false },
                ],
                mode: 0,
                text_ratio: 1.09,
                vrr: true,
            },
            OutputInfo {
                id: "9b1c22d4e5f60718".into(),
                name: "HDMI-A-1".into(),
                description: "ASUS VS229".into(),
                x: 1170,
                y: 0,
                width: 1794,
                height: 1009,
                scale: 1.075,
                note: "set by hand".into(),
                default_scale: 1.0,
                base_scale: 1.25,
                shown_by: "NVIDIA graphics (nouveau)".into(),
                drawn_by: "Intel graphics (i915)".into(),
                modes: Vec::new(),
                mode: u32::MAX,
                text_ratio: 0.86,
                vrr: false,
            },
        ]
    }

    fn job_at() -> At {
        At { done: 2_700_000_000, total: 5_900_000_000, now: "a.iso".into(), left: 6, finishing: false }
    }

    fn sample_tile() -> crate::tile::Tile {
        use crate::tile::{Card, Control, ControlKind, Tile, TileState};
        Tile {
            id: "ups".into(),
            value: "23 m".into(),
            label: "UPS".into(),
            state: TileState::Warning,
            group: "Lab".into(),
            page: String::new(),
            icon: "battery".into(),
            badge: Some(crate::tile::Icon::Play),
            card: Card {
                title: "UPS (rack)".into(),
                big: String::new(),
                rows: vec![("Load".into(), "27 %".into()), ("On".into(), "battery".into())],
                chart: vec![25.0, 26.5, 27.25],
                controls: vec![
                    Control { id: "test".into(), label: "Self-test".into(), kind: ControlKind::Button },
                    Control { id: "beep".into(), label: "Beeper".into(), kind: ControlKind::Switch(true) },
                    Control {
                        id: "next".into(),
                        label: "Next".into(),
                        kind: ControlKind::Icon(crate::tile::Icon::Next),
                    },
                    Control {
                        id: "x".into(),
                        label: "X".into(),
                        kind: ControlKind::Slider { value: 0.5, min: 0.0, max: 1.0, step: 0.05 },
                    },
                ],
                note: "sample".into(),
                // Two pixels, red and green: a picture survives the wire whole.
                picture: crate::tile::Picture::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255], "two dots".into()),
            },
        }
    }

    #[test]
    fn a_tile_is_checked_before_it_is_taken() {
        use crate::tile::{Control, ControlKind};
        assert!(sample_tile().check().is_ok());
        assert!(crate::tile::Tile::default().check().is_err(), "no id");
        let mut t = sample_tile();
        t.value = "x".repeat(25);
        assert!(t.check().is_err(), "a value too long for the dock");
        let mut t = sample_tile();
        t.card.chart.push(f32::NAN);
        assert!(t.check().is_err());
        let mut t = sample_tile();
        t.card.controls.push(Control {
            id: "s".into(),
            label: String::new(),
            kind: ControlKind::Slider { value: 0.0, min: 1.0, max: 1.0, step: 0.0 },
        });
        assert!(t.check().is_err(), "a slider with no range");
        let mut t = sample_tile();
        t.id = "a\nb".into();
        assert!(t.check().is_err());
        let mut t = sample_tile();
        t.icon = "/etc/passwd".into();
        assert!(t.check().is_err(), "an icon is a theme's name, never a path");
        // A picture whose bytes do not fill it, or larger than a card's, is never made.
        assert!(crate::tile::Picture::new(2, 2, vec![0; 8], String::new()).is_none());
        assert!(crate::tile::Picture::new(257, 1, vec![0; 257 * 4], String::new()).is_none());
        // Its key follows its bytes.
        let a = crate::tile::Picture::new(1, 1, vec![1, 2, 3, 4], String::new()).unwrap();
        let b = crate::tile::Picture::new(1, 1, vec![1, 2, 3, 5], String::new()).unwrap();
        assert_ne!(a.key(), b.key());
    }

    #[test]
    fn client_messages_round_trip() {
        for m in [
            ClientMsg::Hello { version: VERSION, app_id: "vergence-settings".into(), oldest: OLDEST_SERVER },
            ClientMsg::Ping { serial: 9 },
            ClientMsg::Subscribe { serial: 10, topic: Topic::Outputs },
            ClientMsg::Unsubscribe { serial: 11, topic: Topic::Outputs },
            ClientMsg::GetOutputs { serial: 12 },
            ClientMsg::GetSettings { serial: 13 },
            ClientMsg::Subscribe { serial: 14, topic: Topic::Settings },
            ClientMsg::Notify {
                serial: 15,
                replaces: 0,
                summary: "Build finished".into(),
                body: "vergence-server, 14 s".into(),
                urgency: 1,
                timeout_ms: -1,
                actions: vec![("default".into(), "Open".into()), ("log".into(), "Show log".into())],
            },
            ClientMsg::CloseNotification { serial: 16, id: 3 },
            ClientMsg::ListPlaces { serial: 17 },
            ClientMsg::ListGrants { serial: 40 },
            ClientMsg::RevokeGrants {
                serial: 41,
                agent: "Claude".into(),
                program: "/usr/local/bin/vergence-agent-mcp".into(),
                app: String::new(),
            },
            ClientMsg::ForgetPlaces { serial: 18, app: "vergence-term".into() },
            ClientMsg::ForgetPlaces { serial: 19, app: String::new() },
            ClientMsg::ListApps { serial: 22 },
            ClientMsg::ServerGpu { serial: 27 },
            ClientMsg::ForceQuit { serial: 23, app: "firefox".into() },
            ClientMsg::ScreenshotBar { serial: 24 },
            ClientMsg::LogOutDialog { serial: 31 },
            ClientMsg::Measure { serial: 32, screen: "DP-1".into(), color: Some([0, 32768, 65535]) },
            ClientMsg::Measure { serial: 33, screen: "DP-1".into(), color: None },
            ClientMsg::Correct { serial: 34, screen: "DP-1".into(), on: true, filled: false },
            ClientMsg::LitFor { serial: 35, screen: "DP-1".into() },
            ClientMsg::Transfer {
                serial: 36,
                job: 1,
                say: Say::Begin(Begin {
                    title: "11 items".into(),
                    way: "Copying from Downloads to USB".into(),
                    onto: vec!["sdb".into()],
                    drive: "USB".into(),
                    pauses: true,
                    opens: true,
                }),
            },
            ClientMsg::Transfer { serial: 37, job: 1, say: Say::At(job_at()) },
            ClientMsg::Transfer {
                serial: 38,
                job: 1,
                say: Say::End { how: State::Failed, why: "it is full".into(), notice: String::new() },
            },
            ClientMsg::TransferAct { serial: 39, id: 4, act: Act::Pause },
            ClientMsg::Transfer {
                serial: 41,
                job: 1,
                say: Say::Stage { way: "Copying to USB".into(), onto: vec!["sdb".into()], drive: "USB".into() },
            },
            ClientMsg::Transfer {
                serial: 42,
                job: 1,
                say: Say::File { path: "/home/me/Downloads/a.iso".into(), opens: true },
            },
            ClientMsg::TransferAct { serial: 43, id: 4, act: Act::Open },
            ClientMsg::TransferAct { serial: 44, id: 4, act: Act::Reveal },
            ClientMsg::Transfer { serial: 45, job: 1, say: Say::Again },
            ClientMsg::TransferAct { serial: 46, id: 4, act: Act::Again },
            ClientMsg::Subscribe { serial: 40, topic: Topic::Transfers },
            ClientMsg::Drive { serial: 25, action: DriveAction::Eject, path: "/media/USB".into() },
            ClientMsg::Drive {
                serial: 26,
                action: DriveAction::MountImage,
                path: "/home/d/Downloads/Fedora 45.iso".into(),
            },
            ClientMsg::Alive { serial: 25 },
            ClientMsg::Open {
                serial: 26,
                items: vec!["/home/u/a b.png".into(), "https://example.org".into()],
                app: String::new(),
            },
            ClientMsg::Open { serial: 27, items: vec![], app: "firefox.desktop".into() },
            ClientMsg::SetTile { serial: 28, tile: crate::tile::Tile::default() },
            ClientMsg::SetTile { serial: 29, tile: sample_tile() },
            ClientMsg::RemoveTile { serial: 30, id: "ups".into() },
        ] {
            assert_eq!(ClientMsg::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn server_messages_round_trip() {
        for m in [
            ServerMsg::Welcome { version: VERSION, client_id: 3 },
            ServerMsg::Pong { serial: 9 },
            ServerMsg::Done { serial: 10 },
            ServerMsg::Error { serial: 11, code: ErrorCode::UnknownTopic, message: "no topic 9".into() },
            ServerMsg::Error { serial: 12, code: ErrorCode::Other(77), message: String::new() },
            ServerMsg::Outputs { serial: 0, outputs: outputs(), setup: "ab12".into() },
            ServerMsg::Outputs { serial: 4, outputs: Vec::new(), setup: String::new() },
            ServerMsg::Notified { serial: 15, id: 3 },
            ServerMsg::NotificationClosed { id: 3, reason: 2 },
            ServerMsg::ActionInvoked { id: 3, key: "log".into() },
            ServerMsg::DesktopChanged,
            ServerMsg::MeasureEnded { screen: "DP-1".into(), why: "the screen was locked".into() },
            ServerMsg::LitFor { serial: 35, seconds: 480 },
            ServerMsg::TransferAsk { job: 1, ask: Ask::Go },
            ServerMsg::TransferAsk { job: 1, ask: Ask::Other(99) },
            ServerMsg::TransferAsk { job: 1, ask: Ask::Again },
            ServerMsg::TransferAsk { job: 1, ask: Ask::Over },
            ServerMsg::Transfers {
                serial: 0,
                jobs: vec![Job {
                    id: 4,
                    title: "11 items".into(),
                    way: "Copying from Downloads to USB".into(),
                    drive: "USB".into(),
                    pauses: true,
                    state: State::Running,
                    at: job_at(),
                    speed: 34_000_000,
                    left: 94,
                    why: String::new(),
                    ended: 0,
                }],
                files: vec![Leaves { id: 4, opens: false }],
                again: vec![4],
            },
            ServerMsg::Holds {
                serial: 0,
                holds: vec![HoldInfo { screens: true, app: "Navigate".into(), why: "playing a video".into() }],
            },
            ServerMsg::Holds { serial: 0, holds: Vec::new() },
            ServerMsg::Inputs {
                serial: 0,
                devices: vec![
                    InputInfo { name: "AT Translated Set 2 keyboard".into(), kind: InputKind::Keyboard },
                    InputInfo { name: "ELAN0712:00 04F3:30FD Touchpad".into(), kind: InputKind::Touchpad },
                    InputInfo { name: "a pen".into(), kind: InputKind::Other(9) },
                ],
                seen: vec![InputKind::Keyboard, InputKind::Touchpad, InputKind::Touchscreen],
            },
            ServerMsg::Inputs { serial: 0, devices: Vec::new(), seen: Vec::new() },
            ServerMsg::Drives {
                serial: 0,
                drives: vec![
                    DriveInfo {
                        name: "USB".into(),
                        path: "/media/USB".into(),
                        kind: DriveKind::Removable,
                        mounted: false,
                        ejectable: true,
                        device: "/dev/msdosfs/USB".into(),
                    },
                    DriveInfo {
                        name: "Fedora".into(),
                        path: "/mnt/Fedora".into(),
                        kind: DriveKind::Image,
                        mounted: true,
                        ejectable: true,
                        device: "/dev/md0".into(),
                    },
                ],
            },
            ServerMsg::DriveDone { serial: 9, path: "/mnt/Fedora".into() },
            ServerMsg::Places { serial: 20, apps: vec![("vergence-term".into(), 3), ("firefox".into(), 1)] },
            ServerMsg::Places { serial: 21, apps: Vec::new() },
            ServerMsg::Grants {
                serial: 40,
                grants: vec![Grant {
                    agent: "Claude".into(),
                    program: "/usr/local/bin/vergence-agent-mcp".into(),
                    app: "vergence-calc".into(),
                    shown: "Calculator".into(),
                    span: "timed".into(),
                    minutes_left: 42,
                    working: true,
                }],
            },
            ServerMsg::Alive { serial: 26 },
            ServerMsg::CardOpened { id: "ups".into() },
            ServerMsg::CardClosed { id: "ups".into() },
            ServerMsg::TileClicked { id: "ups".into() },
            ServerMsg::TileAction { id: "sound".into(), control: "volume".into(), value: 0.66 },
            ServerMsg::Apps {
                serial: 24,
                apps: vec![
                    AppInfo {
                        key: "vergence-calc".into(),
                        name: "Calculator".into(),
                        icon_side: 2,
                        icon: vec![9; 16],
                        responding: true,
                        quitting: false,
                        pids: vec![4242, 4243],
                    },
                    AppInfo {
                        key: "firefox".into(),
                        name: "Firefox".into(),
                        icon_side: 0,
                        icon: Vec::new(),
                        responding: false,
                        quitting: true,
                        pids: Vec::new(),
                    },
                ],
            },
            ServerMsg::ServerGpu {
                serial: 27,
                pid: 1234,
                clients: vec![GpuClient {
                    driver: "i915".into(),
                    id: 8835,
                    pdev: "0000:00:02.0".into(),
                    resident: 1 << 20,
                    engines: vec![
                        GpuEngine { name: "render".into(), cycles: false, busy: 147_689_828, total: 0, capacity: 1 },
                        GpuEngine { name: "rcs".into(), cycles: true, busy: 1000, total: 10_000, capacity: 2 },
                    ],
                }],
            },
            ServerMsg::ServerGpu { serial: 28, pid: 1, clients: Vec::new() },
            ServerMsg::Settings {
                serial: 0,
                complete: true,
                settings: vec![
                    Setting {
                        namespace: "org.freedesktop.appearance".into(),
                        key: "color-scheme".into(),
                        value: SettingValue::U32(1),
                    },
                    Setting {
                        namespace: "org.freedesktop.appearance".into(),
                        key: "accent-color".into(),
                        value: SettingValue::Rgb(0.2, 0.5, 1.0),
                    },
                    Setting {
                        namespace: "org.gnome.desktop.interface".into(),
                        key: "font-name".into(),
                        value: SettingValue::Str("Sans 10".into()),
                    },
                    Setting { namespace: "n".into(), key: "b".into(), value: SettingValue::Bool(true) },
                    Setting { namespace: "n".into(), key: "i".into(), value: SettingValue::I32(-24) },
                    Setting { namespace: "n".into(), key: "d".into(), value: SettingValue::F64(1.25) },
                ],
            },
        ] {
            assert_eq!(ServerMsg::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn unknown_requests_keep_their_serial() {
        // Opcode 99 from a newer client, serial 42.
        let mut e = Encoder::frame(99);
        e.u32(42).str("whatever");
        let u = ClientMsg::decode(&frame(&e.finish().unwrap())).unwrap_err();
        assert_eq!((u.serial, u.code), (42, ErrorCode::BadMessage));
        // Subscribe to topic 9, unknown here.
        let mut e = Encoder::frame(op::SUBSCRIBE);
        e.u32(43).u16(9);
        let u = ClientMsg::decode(&frame(&e.finish().unwrap())).unwrap_err();
        assert_eq!((u.serial, u.code), (43, ErrorCode::UnknownTopic));
    }

    #[test]
    fn newer_fields_at_the_end_are_ignored() {
        let mut e = Encoder::frame(op::PING);
        e.u32(5).str("a field from version 2");
        assert_eq!(ClientMsg::decode(&frame(&e.finish().unwrap())).unwrap(), ClientMsg::Ping { serial: 5 });
    }

    #[test]
    fn a_lying_output_count_is_rejected() {
        let mut e = Encoder::frame(op::OUTPUTS);
        e.u32(0).count(1000);
        assert!(ServerMsg::decode(&frame(&e.finish().unwrap())).is_err());
    }

    #[test]
    fn topics_by_name() {
        assert_eq!(Topic::from_name("outputs"), Some(Topic::Outputs));
        assert_eq!(Topic::from_name(Topic::Outputs.name()), Some(Topic::Outputs));
        assert_eq!(Topic::from_name("settings"), Some(Topic::Settings));
        assert_eq!(Topic::from_name("inputs"), Some(Topic::Inputs));
        assert_eq!(InputKind::from_name("touchpad"), Some(InputKind::Touchpad));
        assert_eq!(InputKind::from_name(InputKind::Touchscreen.name()), Some(InputKind::Touchscreen));
        assert_eq!(Topic::from_name("notifications"), None);
    }
}
