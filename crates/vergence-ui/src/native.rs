//! The toolkit's native road (native milestone 1, step 5).
//!
//! In a Vergence session (`VERGENCE_BUS` names the server's bus) a window is
//! opened on the project's own protocol, on the connection that carries the
//! session bus. Elsewhere, or when the server refuses the window, [`run`]
//! returns an error that says which, before the program has been told
//! anything: our programs have no other road.
//!
//! The protocol (vergence-protocol's window.rs): one configure carries the
//! size in reference units and the monitor's exact scale; shared memory is
//! copied by the server when it reads the attach, so one buffer serves every
//! frame; a GPU buffer is free again once a later picture has been attached
//! and a frame has followed.
//!
//! A program may have several windows (bar milestone 1, step 4:
//! [`Window::open_window`]). They share the connection, the keyboard and its
//! repeat, the clipboard, the GPU and the fonts, and the waker (a wake goes
//! to every window); each has its own picture, size and scale, frames,
//! pointer, fingers, cursor and timers. The first window is created before
//! anything else; the others
//! as the program asks. The program ends when its last window closes.

use std::{
    io::{self, Read},
    os::fd::AsRawFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use vergence_protocol::{
    Client, ClientError,
    bus::{ClientMsg, ServerMsg},
    commands::fit_commands,
    shm::{ShmFile, read_shared},
    sock,
    window::{
        Buffer, COPY_REFUSED, COPY_SECRET, Fd, MAX_NODES, MAX_STATES, Node, Plane, SHM_ARGB8888, SHM_XRGB8888,
        WinEvent, WinRequest,
    },
};
use vergence_render::{Cpu, Gpu, GpuBuffer, GpuError, Order, Target, pixel_size};
use vergence_scene::{Color, Scene};
use vergence_text::Fonts;

use crate::{
    App, Button, Command, Cursor, Frame, GPU_BUFFERS, Input, MAX_KEYMAP, MAX_PASTE, MeaningTree, Modifiers,
    PASTE_TIMEOUT, Paste, Repeat, TEXT_KINDS, TabEvent, Waker, Window, keyboard, other, set_timer, touch,
};

/// A GPU buffer and whether the server may still be reading it.
struct Slot {
    buffer: GpuBuffer,
    busy: bool,
}

/// The program, borrowed for its first window, or a window it opened later.
pub(crate) enum Run<'a> {
    Borrowed(&'a mut dyn App),
    Owned(Box<dyn App>),
}

impl Run<'_> {
    pub(crate) fn get(&mut self) -> &mut dyn App {
        match self {
            Run::Borrowed(a) => &mut **a,
            Run::Owned(a) => a.as_mut(),
        }
    }
}

/// One window: the program that runs it and what the road keeps for it.
/// Windows go to the server as display lists unless VERGENCE_UI_PIXELS=1
/// (display lists milestone 1: for comparing, and for a program that wants
/// its pixels shown as drawn).
fn scenes_wanted() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| std::env::var_os("VERGENCE_UI_PIXELS").is_none_or(|v| v != "1"))
}

/// `VERGENCE_UI_TIMING=<file>`: each frame's time to draw (or build and
/// send, when the server draws it) appended there, for comparing the two
/// roads (display lists step 7): "window drawn-by ms".
fn timing(window: u32, by: &str, ms: f64) {
    static FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let f = FILE.get_or_init(|| {
        let path = std::env::var_os("VERGENCE_UI_TIMING")?;
        std::fs::OpenOptions::new().create(true).append(true).open(path).ok().map(std::sync::Mutex::new)
    });
    if let Some(f) = f {
        use std::io::Write;
        let _ = writeln!(f.lock().unwrap(), "{window} {by} {ms:.3}");
    }
}

struct Win<'a> {
    id: u32,
    app: Run<'a>,
    /// Created by the server (the first is before the loop; the others when
    /// their `Created` comes).
    created: bool,
    /// The window that opened it (its parent to the server); 0 for none.
    opened_by: u32,
    slots: Vec<Slot>,
    /// Its pictures as the server keeps them (display lists milestone 1):
    /// each picture's key by where it is in memory (the Weak tells a freed
    /// one from a new one at the same place), and the keys sent.
    scene_keys: std::collections::HashMap<usize, (u64, std::sync::Weak<vergence_scene::Image>)>,
    scene_sent: std::collections::HashSet<u64>,
    /// The slot attached last: the one the server shows until the next.
    showing: Option<usize>,
    /// The server stopped drawing this window's scenes (bus v31 ScenesOff):
    /// it sends its own pixels from then on.
    pixels: bool,
    drawn_by: &'static str,
    /// Shared memory for frames drawn in software: copied by the server at
    /// attach, so one serves every frame (its size, and whether it has alpha).
    shm: Option<(ShmFile, u32, u32, bool)>,
    started: Instant,
    width: u32,
    height: u32,
    scale: f64,
    /// Its screen's text factor (Frame::text).
    text: f64,
    configured: bool,
    dirty: bool,
    /// Its input events so far (WinEvent::input_window, counted as the
    /// server counts them), and the first whose handling asked for a picture
    /// not yet sent: what the next picture answers (WinRequest::Answers).
    inputs: u32,
    owed: Option<u32>,
    /// `owed` was set for the input being handled only in case it draws
    /// while it is handled: dropped after, if it asked for nothing.
    tentative: bool,
    /// The next picture is drawn because something moves (a Frame came
    /// while the app was animating): said with it (WinRequest::Answers).
    moving: bool,
    /// When its picture next changes by itself (App::changes_at).
    changes_at: Option<Instant>,
    /// A picture is out and its frame event has not come yet.
    frame_pending: bool,
    frames: u64,
    closing: bool,
    pointer_at: Option<(f32, f32)>,
    cursor: Cursor,
    fingers: Vec<(i32, f32, f32)>,
    timers: Vec<(u64, Instant)>,
    /// The server draws this window's tabbed bar (App::tabs_by_server).
    bar_by_server: bool,
    /// The strip under the server's bar it draws (look milestone 1), points.
    inset: f32,
    /// The meaning last sent, whole (the request cuts every text at 512
    /// characters): an agent's paged reading (bus v37) is answered from it.
    meaning: Option<MeaningTree>,
    /// The wallpaper's color behind it, as the server last said (Tint).
    tint: Option<Color>,
    /// The wallpaper's color behind it in either style (Wallpaper, bus v63).
    wallpaper: Option<Color>,
    /// The style last told the server (None: none yet), so a change while
    /// the window is open is sent again (the terminal's frosted glass
    /// follows its opacity; frost milestone 1).
    style: Option<crate::Style>,
    /// The hold last told the server (WinRequest::Hold).
    held: (crate::Hold, String),
}

/// The connection and what a program's windows share.
struct Native<'a> {
    client: Client,
    /// The app's own GPU renderer, made the first time a window draws its
    /// own pixels (`gpu_ready`): the server draws its scenes, so most apps
    /// never need one, and making it (28-59 ms) held every app's first frame.
    gpu: Option<Gpu>,
    gpu_tried: bool,
    cpu: Cpu,
    fonts: Fonts,
    windows: Vec<Win<'a>>,
    next_window: u32,
    /// Windows asked for and not yet answered: the request's serial, the window.
    creating: Vec<(u32, u32)>,
    /// The window with the keyboard.
    focus: Option<u32>,
    /// The serial of the last key or button press, any window's (to copy).
    input_serial: u32,
    keyboard: Option<keyboard::Keyboard>,
    repeat_rate: i32,
    repeat_delay: i32,
    repeat: Option<Repeat>,

    /// What the clipboard holds, as the server last offered it.
    clip_kinds: Vec<String>,
    /// What we put there, and whether the offer echoing our copy is yet to come.
    copied: Option<Arc<str>>,
    own_offer_due: bool,
    /// What we last put there, kept whatever offers came since: what is sent
    /// when the server asks for it. The server asks only the clipboard's
    /// owner, and tells the clipboard again to a window of ours that opens: an
    /// offer that is our own copy named once more must not leave its owner
    /// with nothing to send (text copied, a tab torn off, pasted as nothing).
    copied_last: Option<Arc<str>>,
    /// The other kinds `copied_last` was put there in ([`Window::copy_with`]).
    copied_more: Option<(Vec<String>, crate::Giver)>,
    /// What the last secret took the place of, to be put back should the server refuse it.
    before_secret: Option<(Option<Arc<str>>, Option<(Vec<String>, crate::Giver)>, Option<u32>)>,
    /// The same three for the primary selection (bus v61): its kinds, the
    /// text our windows selected, and whether the offer echoing it is due.
    primary_kinds: Vec<String>,
    primary: Option<Arc<str>>,
    own_primary_due: bool,
    /// As `copied_last`, for the primary selection.
    primary_last: Option<Arc<str>>,
    /// The window whose offer of its own ([`Window::offer`]) was the last
    /// thing we put on the clipboard, in place of text.
    offered: Option<u32>,
    /// Data asked for with [`Window::paste_as`]: serial, window, kind.
    asked: Vec<(u32, u32, String)>,
    /// The paste asked for (its serial and the window that asked), and the text on its way in.
    paste_serial: Option<u32>,
    paste_window: u32,
    paste: Option<Paste>,
    /// Input made here rather than read from the server, for a window next.
    inbox: Vec<(u32, Input)>,
    /// While an app is told a tab left its window (TabOut): the window, and
    /// where the tab was let go. The window the app opens for the tab takes both.
    torn: Option<(u32, crate::BarPlace)>,
    wake: std::fs::File,
    wake_pending: Arc<AtomicBool>,
    waker: Waker,
}

fn client_error(e: ClientError) -> io::Error {
    match e {
        ClientError::Io(e) => e,
        other => io::Error::other(other.to_string()),
    }
}

/// Opens the window and runs until the program's last window is closed.
/// Not in a Vergence session, or the server would not open the window: an
/// error that says which, before the program has been called.
pub(crate) fn run(app: &mut dyn App, size: (u32, u32)) -> io::Result<()> {
    if std::env::var_os(vergence_protocol::BUS_ENV).is_none() {
        return Err(io::Error::other(format!(
            "not in a Vergence session ({} is not set): Vergence's apps run in a Vergence session only",
            vergence_protocol::BUS_ENV
        )));
    }
    let mut client = match Client::connect_needing(&app.app_id(), app.bus_needs()) {
        Ok(c) => c,
        Err(e) => return Err(io::Error::other(format!("the Vergence session could not be reached ({e})"))),
    };
    crate::times::mark("the session reached");
    crate::DESKTOP_TOLD.store(client.speaks(64), std::sync::atomic::Ordering::Relaxed);
    crate::BAR_HIDES.store(client.speaks(66), std::sync::atomic::Ordering::Relaxed);
    crate::BAR_TOOLS.store(client.speaks(67), std::sync::atomic::Ordering::Relaxed);
    let (bar_by_server, request) = create_request(app, 1, 0, size);
    let created = client.request(|serial| {
        let mut r = request.clone();
        if let WinRequest::Create { serial: s, .. } = &mut r {
            *s = serial;
        }
        ClientMsg::Window(r)
    });
    let token = match created {
        Ok(ServerMsg::Window(WinEvent::Created { token, .. })) => token,
        other => {
            let why = match &other {
                Ok(ServerMsg::Error { message, .. }) => message.clone(),
                Ok(m) => format!("{m:?}").chars().take(120).collect(),
                Err(e) => e.to_string(),
            };
            return Err(io::Error::other(format!("the Vergence session would not open the window ({why})")));
        }
    };
    crate::times::mark("the window made by the server");
    app.token_given(&token);
    app.opened(1);
    crate::times::mark("the GPU left for when it is needed (the server draws the scenes)");
    let (wake_read, wake_write) = sock::pipe()?;
    let wake_pending = Arc::new(AtomicBool::new(false));
    let waker = Waker { pipe: Arc::new(wake_write.into()), pending: wake_pending.clone() };
    app.waker(waker.clone());
    // On the native road the server draws every window's bar, whether or not
    // the app would draw one elsewhere (`bar_by_server` says only that): an app
    // that asks to draw under it, or describes it, is heard (the settings
    // app, which draws no frame, was once neither).
    let under_bar = app.under_bar();
    let app_style = app.style();
    let mut first = Win::new(1, Run::Borrowed(app), size, bar_by_server);
    first.created = true;
    // Told, so a change is told too (a glass whose height the first frame knows).
    first.style = Some(app_style);
    if under_bar {
        client.send(&ClientMsg::Window(WinRequest::UnderBar { window: 1 })).map_err(client_error)?;
    }
    if app_style.private {
        client.send(&ClientMsg::Window(WinRequest::Private { window: 1, on: true })).map_err(client_error)?;
    }
    if let Some(r) = style_request(app_style, 1) {
        client.send(&ClientMsg::Window(r)).map_err(client_error)?;
    }
    if app_style.glass > 0.0 {
        client
            .send(&ClientMsg::Window(WinRequest::Glass { window: 1, height: app_style.glass }))
            .map_err(client_error)?;
    }
    let mut n = Native {
        client,
        gpu: None,
        gpu_tried: false,
        cpu: Cpu::new(),
        fonts: {
            let f = Fonts::system();
            crate::times::mark("the fonts found");
            f
        },
        windows: vec![first],
        next_window: 2,
        creating: Vec::new(),
        focus: None,
        input_serial: 0,
        keyboard: None,
        repeat_rate: 0,
        repeat_delay: 0,
        repeat: None,
        clip_kinds: Vec::new(),
        copied: None,
        own_offer_due: false,
        copied_last: None,
        copied_more: None,
        before_secret: None,
        primary_kinds: Vec::new(),
        primary: None,
        own_primary_due: false,
        primary_last: None,
        offered: None,
        asked: Vec::new(),
        paste_serial: None,
        paste_window: 0,
        paste: None,
        inbox: Vec::new(),
        torn: None,
        wake: wake_read.into(),
        wake_pending,
        waker,
    };
    let result = n.run();
    for w in std::mem::take(&mut n.windows) {
        let _ = n.client.send(&ClientMsg::Window(WinRequest::Destroy { window: w.id }));
    }
    result
}

/// The Style request for an app's window, if it says anything a normal window
/// without limits would not.
fn style_request(s: crate::Style, window: u32) -> Option<WinRequest> {
    (s != crate::Style::default()).then_some(WinRequest::Style {
        window,
        kind: s.kind,
        modal: s.modal,
        min: s.min,
        max: s.max,
        frosted: s.frosted,
    })
}

/// The Create request for a window run by `app` (its serial filled in by the
/// sender), and whether the server draws a bar the app would otherwise draw.
fn create_request(app: &dyn App, window: u32, serial: u32, size: (u32, u32)) -> (bool, WinRequest) {
    // The server draws every native window's bar (bar milestone 1, step 8):
    // an app that draws its own elsewhere leaves it out here.
    let bar_by_server = app.own_frame();
    let request = WinRequest::Create {
        serial,
        window,
        role: app.role(),
        token: app.token(),
        title: app.title(),
        width: size.0.max(1) as f64,
        height: size.1.max(1) as f64,
        parent: 0,
        place: app.place(),
    };
    (bar_by_server, request)
}

impl<'a> Win<'a> {
    fn new(id: u32, app: Run<'a>, size: (u32, u32), bar_by_server: bool) -> Win<'a> {
        Win {
            id,
            app,
            created: false,
            opened_by: 0,
            slots: Vec::new(),
            scene_keys: std::collections::HashMap::new(),
            scene_sent: std::collections::HashSet::new(),
            showing: None,
            pixels: false,
            drawn_by: "",
            shm: None,
            started: Instant::now(),
            width: size.0.max(1),
            height: size.1.max(1),
            scale: 1.0,
            text: 1.0,
            configured: false,
            dirty: false,
            inputs: 0,
            owed: None,
            tentative: false,
            moving: false,
            changes_at: None,
            frame_pending: false,
            frames: 0,
            closing: false,
            pointer_at: None,
            cursor: Cursor::Default,
            fingers: Vec::new(),
            timers: Vec::new(),
            bar_by_server,
            inset: 0.0,
            meaning: None,
            tint: None,
            wallpaper: None,
            style: None,
            held: (crate::Hold::None, String::new()),
        }
    }
}

/// A new window's size before the server says (the first window's is the program's).
pub(crate) const OPENED_SIZE: (u32, u32) = (820, 520);

/// The size to ask for: the app's own wish, else that of the window a tab was
/// torn off (`left`), else the toolkit's.
fn opened_size(asked: Option<(u32, u32)>, left: Option<(u32, u32)>) -> (u32, u32) {
    asked.or(left).map_or(OPENED_SIZE, |(w, h)| (w.clamp(64, 16_384), h.clamp(48, 16_384)))
}

impl<'a> Native<'a> {
    fn send(&mut self, r: WinRequest) -> io::Result<()> {
        self.client.send(&ClientMsg::Window(r)).map_err(client_error)
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id)
    }

    fn run(&mut self) -> io::Result<()> {
        loop {
            // Closed windows go; the program ends with its last.
            let mut i = 0;
            while i < self.windows.len() {
                if self.windows[i].closing {
                    let w = self.windows.remove(i);
                    self.release_window(w)?;
                } else {
                    i += 1;
                }
            }
            if self.windows.is_empty() {
                return Ok(());
            }
            // Wait for the server, but no longer than the next key repeat, the
            // paste's limit or the next timer.
            let now = Instant::now();
            let repeat = self.repeat.as_ref().map(|r| r.next.saturating_duration_since(now));
            let paste = self.paste.as_ref().map(|p| (p.heard + PASTE_TIMEOUT).saturating_duration_since(now));
            let timer = self
                .windows
                .iter()
                .flat_map(|w| w.timers.iter().map(|t| t.1).chain(w.changes_at))
                .min()
                .map(|t| t.saturating_duration_since(now));
            let wait = if self.client.has_buffered() {
                Some(Duration::ZERO)
            } else {
                [repeat, paste, timer].into_iter().flatten().min()
            };
            let pipe = self.paste.as_ref().map(|p| p.pipe.as_raw_fd());
            let ready = sock::poll_readable(&[Some(self.client.raw_fd()), pipe, Some(self.wake.as_raw_fd())], wait)?;
            if ready[0] && !self.client.read_ready().map_err(client_error)? {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the display server closed the connection"));
            }
            while let Some(m) = self.client.try_event().map_err(client_error)? {
                self.handle(m)?;
            }
            self.read_paste(ready[1]);
            if ready[2] {
                // The flag is cleared first: a wake that comes while the program is being told is not lost.
                let mut drain = [0u8; 64];
                let _ = self.wake.read(&mut drain);
                self.wake_pending.store(false, Ordering::SeqCst);
                for id in self.windows.iter().map(|w| w.id).collect::<Vec<_>>() {
                    self.with_window(id, |app, window| app.woken(window))?;
                }
            }
            for (id, input) in std::mem::take(&mut self.inbox) {
                self.tell(id, input)?;
            }
            self.repeat_due()?;
            self.timers_due()?;
            for i in 0..self.windows.len() {
                let w = &self.windows[i];
                if w.created && w.configured && w.dirty && !w.frame_pending && !w.closing {
                    self.windows[i].dirty = false;
                    self.draw(i)?;
                }
            }
        }
    }

    /// A window is gone: its program told, its GPU buffers let go and the server told.
    fn release_window(&mut self, mut w: Win<'a>) -> io::Result<()> {
        w.app.get().closed();
        if let Some(gpu) = self.gpu.as_mut() {
            for s in w.slots {
                gpu.release(s.buffer);
            }
        }
        if self.focus == Some(w.id) {
            self.focus = None;
            self.repeat = None;
        }
        self.send(WinRequest::Destroy { window: w.id })
    }

    fn tell(&mut self, id: u32, input: Input) -> io::Result<()> {
        self.with_window(id, |app, window| app.input(&input, window))
    }

    fn with_window(&mut self, id: u32, call: impl FnOnce(&mut dyn App, &mut Window)) -> io::Result<()> {
        let Some(i) = self.index(id) else { return Ok(()) };
        let mut window = Window::default();
        call(self.windows[i].app.get(), &mut window);
        for command in window.commands {
            let Some(i) = self.index(id) else { break };
            match command {
                Command::Redraw => self.windows[i].dirty = true,
                Command::Close => self.windows[i].closing = true,
                // The server's bar and edges move and resize a native window.
                Command::Cursor(cursor) => {
                    let w = &mut self.windows[i];
                    if cursor != w.cursor {
                        w.cursor = cursor;
                        if w.pointer_at.is_some() {
                            self.send(WinRequest::Cursor { window: id, shape: cursor.wire() })?;
                        }
                    }
                }
                Command::Title(title) => self.send(WinRequest::Title { window: id, title })?,
                Command::Maximize(on) => self.send(WinRequest::Maximize { window: id, on })?,
                Command::Size(w, h) => self.send(WinRequest::Size { window: id, width: w as f64, height: h as f64 })?,
                Command::Drag(label, items) => self.send(WinRequest::DragStart { window: id, label, items })?,
                Command::Activate => self.send(WinRequest::Activate { window: id })?,
                Command::Attention => self.send(WinRequest::Attention { window: id })?,
                Command::CaptureBar => self.send(WinRequest::CaptureBar { window: id })?,
                Command::RevokeAgent(node, agent) => self.send(WinRequest::RevokeAgent { window: id, node, agent })?,
                Command::CaptureKeys(on) => self.send(WinRequest::CaptureKeys { window: id, on })?,
                Command::ContextMenu(x, y) => {
                    // The menu shows the commands as they are now.
                    if let Some((terminal, commands)) = self.windows[i].app.get().commands() {
                        self.send(WinRequest::Commands { window: id, terminal, commands: fit_commands(commands) })?;
                    }
                    // Back from the scene's points to the window's: the scene
                    // starts below the strip under the bar (PointerMotion adds it).
                    let y = y as f64 - self.windows[i].inset as f64;
                    self.send(WinRequest::ContextMenu { window: id, x: x as f64, y })?;
                }
                Command::Menu(x, y, lines) => {
                    let y = y as f64 - self.windows[i].inset as f64;
                    // An older server reads no more than 64 lines a menu.
                    let lines = if self.client.speaks(vergence_protocol::window::LONG_MENUS) {
                        lines
                    } else {
                        vergence_protocol::window::cut_menu(lines, vergence_protocol::window::MAX_MENU_LINES_BEFORE)
                    };
                    self.send(WinRequest::Menu { window: id, x: x as f64, y, lines })?
                }
                Command::GroundClicked => self.send(WinRequest::GroundClicked { window: id })?,
                Command::Minimize => self.send(WinRequest::Minimize { window: id })?,
                Command::Fullscreen(on) => self.send(WinRequest::Fullscreen { window: id, on })?,
                Command::Hold(hold, why) => {
                    let why = if hold == crate::Hold::None { String::new() } else { why };
                    if self.windows[i].held != (hold, why.clone())
                        && self.client.speaks(vergence_protocol::window::HOLDS)
                    {
                        self.windows[i].held = (hold, why.clone());
                        let kind = match hold {
                            crate::Hold::None => vergence_protocol::window::HOLD_NONE,
                            crate::Hold::Machine => vergence_protocol::window::HOLD_MACHINE,
                            crate::Hold::Screens => vergence_protocol::window::HOLD_SCREENS,
                        };
                        self.send(WinRequest::Hold { window: id, kind, why })?;
                    }
                }
                Command::Copy(text) => self.copy(text, None)?,
                Command::CopyWith(text, kinds, give) => self.copy(text, Some((kinds, give)))?,
                Command::CopySecret(text) => {
                    if self.client.speaks(vergence_protocol::window::PRIVATE) {
                        let give: crate::Giver = Arc::new(|_, pipe| crate::send_selection("secret".into(), pipe));
                        let before = (self.copied_last.take(), self.copied_more.take(), self.offered);
                        self.copy(text, Some((vec![COPY_SECRET.into()], give)))?;
                        self.before_secret = Some(before);
                    }
                }
                Command::Offer(kinds) if kinds.is_empty() && self.offered != Some(id) => {}
                Command::Offer(kinds) => {
                    self.offered = (!kinds.is_empty()).then_some(id);
                    (self.copied, self.copied_last, self.own_offer_due) = (None, None, false);
                    self.copied_more = None;
                    self.send(WinRequest::Copy { input_serial: self.input_serial, kinds })?;
                }
                Command::PasteAs(kind) => {
                    let serial = self.client.next_serial();
                    self.asked.push((serial, id, kind.clone()));
                    self.send(WinRequest::Paste { serial, kind })?;
                }
                Command::Paste => self.start_paste(id)?,
                Command::Select(text) => self.select(text)?,
                Command::PastePrimary => self.start_paste_primary(id)?,
                Command::Timer(timer, at) => set_timer(&mut self.windows[i].timers, timer, at),
                Command::Place(place) => self.send(WinRequest::Place { window: id, place })?,
                Command::Open(app) => self.open(app, id)?,
            }
        }
        Ok(())
    }

    /// Another window of the program, opened by window `opener` (its parent,
    /// for a place it asks relative to it): asked of the server now, run when
    /// it is created.
    fn open(&mut self, mut app: Box<dyn App>, opener: u32) -> io::Result<()> {
        let id = self.next_window;
        self.next_window += 1;
        let serial = self.client.next_serial();
        // A torn-off tab's window: as large as the one it left and where the
        // tab was let go, whichever app it is, unless the app asks otherwise.
        let torn = self.torn.take_if(|(from, _)| *from == opener);
        let left =
            torn.as_ref().and_then(|_| self.index(opener)).map(|i| (self.windows[i].width, self.windows[i].height));
        let size = opened_size(app.opening_size(), left);
        let (bar_by_server, mut request) = create_request(app.as_ref(), id, serial, size);
        if let WinRequest::Create { parent, place, .. } = &mut request {
            *parent = if app.style().alone { 0 } else { opener };
            if let Some((_, dropped)) = torn
                && matches!(place, crate::BarPlace::Anywhere)
            {
                *place = dropped;
            }
        }
        app.opened(id);
        app.waker(self.waker.clone());
        self.send(request)?;
        self.creating.push((serial, id));
        let mut win = Win::new(id, Run::Owned(app), size, bar_by_server);
        win.opened_by = opener;
        self.windows.push(win);
        Ok(())
    }

    /// Text of ours on the clipboard, and the other kinds it is there in.
    fn copy(&mut self, text: String, more: Option<(Vec<String>, crate::Giver)>) -> io::Result<()> {
        let others = more.iter().flat_map(|(kinds, _)| kinds.iter().cloned());
        self.send(WinRequest::Copy {
            input_serial: self.input_serial,
            kinds: TEXT_KINDS.iter().map(|k| k.to_string()).chain(others).collect(),
        })?;
        let text: Arc<str> = text.into();
        self.copied_last = Some(text.clone());
        self.copied = Some(text);
        self.copied_more = more;
        self.before_secret = None;
        self.own_offer_due = true;
        self.offered = None;
        Ok(())
    }

    /// Asks whoever owns the clipboard for its text, for window `id`.
    fn start_paste(&mut self, id: u32) -> io::Result<()> {
        // Our own copy needs no trip through the server.
        if let Some(text) = &self.copied {
            self.inbox.push((id, Input::Paste(text.to_string())));
            return Ok(());
        }
        let Some(kind) = TEXT_KINDS.iter().find(|k| self.clip_kinds.iter().any(|have| have == *k)) else {
            return Ok(());
        };
        let serial = self.client.next_serial();
        self.send(WinRequest::Paste { serial, kind: kind.to_string() })?;
        self.paste_serial = Some(serial);
        self.paste_window = id;
        Ok(())
    }

    /// The user selected text: it is the primary selection, for every
    /// program where the server speaks bus v61, else for this one. Empty:
    /// let go of it.
    fn select(&mut self, text: String) -> io::Result<()> {
        // The server takes a Select only from the window with the keyboard:
        // without it, sent anyway, the echo expected would be another's offer.
        let speaks = self.client.speaks(61) && self.focus.is_some();
        if text.is_empty() {
            self.primary_last = None;
            if self.primary.take().is_some() && speaks {
                self.send(WinRequest::Select { kinds: Vec::new() })?;
            }
            return Ok(());
        }
        if speaks {
            self.send(WinRequest::Select { kinds: TEXT_KINDS.iter().map(|k| k.to_string()).collect() })?;
            self.own_primary_due = true;
        }
        let text: Arc<str> = text.into();
        self.primary_last = Some(text.clone());
        self.primary = Some(text);
        Ok(())
    }

    /// Asks whoever holds the primary selection for its text, for window `id`.
    fn start_paste_primary(&mut self, id: u32) -> io::Result<()> {
        if let Some(text) = &self.primary {
            self.inbox.push((id, Input::Paste(text.to_string())));
            return Ok(());
        }
        if !self.client.speaks(61) {
            return Ok(());
        }
        let Some(kind) = TEXT_KINDS.iter().find(|k| self.primary_kinds.iter().any(|have| have == *k)) else {
            return Ok(());
        };
        let serial = self.client.next_serial();
        self.send(WinRequest::PastePrimary { serial, kind: kind.to_string() })?;
        self.paste_serial = Some(serial);
        self.paste_window = id;
        Ok(())
    }

    /// As lib.rs: what has arrived of a paste; all of it (or too much, or too
    /// late) goes to the window that asked.
    fn read_paste(&mut self, ready: bool) {
        let Some(paste) = &mut self.paste else { return };
        let mut done = paste.heard.elapsed() >= PASTE_TIMEOUT;
        if ready {
            let mut chunk = [0u8; 64 * 1024];
            match paste.pipe.read(&mut chunk) {
                Ok(0) | Err(_) => done = true,
                Ok(n) => {
                    paste.data.extend_from_slice(&chunk[..n]);
                    (paste.heard, done) = (Instant::now(), false);
                    done |= paste.data.len() >= MAX_PASTE;
                }
            }
        }
        if done && let Some(mut paste) = self.paste.take() {
            paste.data.truncate(MAX_PASTE);
            if !paste.data.is_empty() {
                self.inbox.push((self.paste_window, Input::Paste(String::from_utf8_lossy(&paste.data).into_owned())));
            }
        }
    }

    fn modifiers(&self) -> Modifiers {
        self.keyboard.as_ref().map(keyboard::Keyboard::modifiers).unwrap_or_default()
    }

    fn handle(&mut self, m: ServerMsg) -> io::Result<()> {
        let ev = match m {
            ServerMsg::Window(ev) => ev,
            // The settings files were written (bus v64): each window's program told.
            ServerMsg::DesktopChanged => {
                // The text weight measured with matches the one the server draws with.
                if crate::read_text_weight() {
                    for w in &mut self.windows {
                        w.dirty = true;
                    }
                }
                let ids: Vec<u32> = self.windows.iter().map(|w| w.id).collect();
                for id in ids {
                    self.with_window(id, |app, w| app.desktop_changed(w))?;
                }
                return Ok(());
            }
            // Asked whether the loop runs (Force Quit's "not responding"): it does.
            ServerMsg::Alive { serial } => {
                self.client.send(&ClientMsg::Alive { serial }).map_err(client_error)?;
                return Ok(());
            }
            // A paste the server could not serve: nothing comes.
            ServerMsg::Error { serial, .. } if Some(serial) == self.paste_serial => {
                self.paste_serial = None;
                return Ok(());
            }
            ServerMsg::Error { serial, .. } if self.asked.iter().any(|a| a.0 == serial) => {
                let i = self.asked.iter().position(|a| a.0 == serial).unwrap();
                let (_, window, kind) = self.asked.remove(i);
                return self.with_window(window, |app, w| app.clipboard_data(&kind, None, w));
            }
            // A window the server would not open: it goes, unseen.
            ServerMsg::Error { serial, .. } if self.creating.iter().any(|c| c.0 == serial) => {
                let pos = self.creating.iter().position(|c| c.0 == serial).unwrap();
                let (_, id) = self.creating.remove(pos);
                if let Some(i) = self.index(id) {
                    self.windows.remove(i);
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        // An input counted, and if its handling asks for a picture, owed
        // an answer (perception milestone 1: the server times it to the
        // VBlank that shows that picture).
        let counted = ev.input_window().filter(|id| self.index(*id).is_some());
        if let Some(i) = counted.and_then(|id| self.index(id)) {
            let w = &mut self.windows[i];
            w.inputs = w.inputs.wrapping_add(1);
            // Owed from here in case the window draws while handling it (a
            // key answered at once draws before this returns).
            if w.owed.is_none() {
                (w.owed, w.tentative) = (Some(w.inputs), true);
            }
        }
        let done = self.window_event(ev);
        if let Some(i) = counted.and_then(|id| self.index(id)) {
            let w = &mut self.windows[i];
            // Not drawn while handled: owed only if it asked for a picture.
            if std::mem::take(&mut w.tentative) && !w.dirty {
                w.owed = None;
            }
        }
        done
    }

    /// A window's picture is about to be sent: which inputs it answers, and
    /// whether it is drawn because something moves, said first (bus version
    /// 70; an older server is told nothing and guesses).
    fn answers(&mut self, i: usize) -> io::Result<()> {
        let w = &mut self.windows[i];
        w.tentative = false;
        let moving = std::mem::take(&mut w.moving);
        let (from, through) = match w.owed.take() {
            Some(from) => (from, w.inputs),
            None => (0, 0),
        };
        let window = w.id;
        if self.client.version >= 70 {
            self.send(WinRequest::Answers { window, from, through, moving })?;
        }
        Ok(())
    }

    fn window_event(&mut self, ev: WinEvent) -> io::Result<()> {
        match ev {
            WinEvent::Created { serial, window, token } => {
                if let Some(pos) = self.creating.iter().position(|c| c.0 == serial && c.1 == window) {
                    self.creating.remove(pos);
                    if let Some(i) = self.index(window) {
                        self.windows[i].created = true;
                        self.windows[i].app.get().token_given(&token);
                        if self.windows[i].app.get().under_bar() {
                            self.send(WinRequest::UnderBar { window })?;
                        }
                        // A window another opened always says its kind: until it
                        // does, the server takes it for a dialog (no window memory).
                        let style = self.windows[i].app.get().style();
                        self.windows[i].style = Some(style);
                        if style.private {
                            self.send(WinRequest::Private { window, on: true })?;
                        }
                        if style.glass > 0.0 {
                            self.send(WinRequest::Glass { window, height: style.glass })?;
                        }
                        let opened = self.windows[i].opened_by != 0;
                        if let Some(r) = style_request(style, window).or_else(|| {
                            opened.then_some(WinRequest::Style {
                                window,
                                kind: style.kind,
                                modal: style.modal,
                                min: style.min,
                                max: style.max,
                                frosted: style.frosted,
                            })
                        }) {
                            self.send(r)?;
                        }
                    }
                }
            }
            WinEvent::Configure { window, serial, width, height, scale, inset, text, .. } => {
                static FIRST: AtomicBool = AtomicBool::new(false);
                crate::times::once(&FIRST, "the first configure (the window's size)");
                self.send(WinRequest::AckConfigure { window, serial })?;
                let Some(i) = self.index(window) else { return Ok(()) };
                let w = &mut self.windows[i];
                w.inset = if inset.is_finite() && (0.0..=vergence_protocol::window::MAX_INSET).contains(&inset) {
                    inset as f32
                } else {
                    0.0
                };
                if width.is_finite() && height.is_finite() && width >= 1.0 && height >= 1.0 {
                    (w.width, w.height) = (width.round() as u32, height.round() as u32);
                }
                if scale.is_finite() && scale > 0.0 {
                    w.scale = scale;
                }
                if text.is_finite()
                    && (vergence_protocol::window::MIN_TEXT..=vergence_protocol::window::MAX_TEXT).contains(&text)
                {
                    w.text = text;
                }
                w.configured = true;
                w.dirty = true;
            }
            WinEvent::Close { window } => {
                // Closed if its program agrees (App::close_asked).
                let mut yes = false;
                self.with_window(window, |app, w| yes = app.close_asked(w))?;
                if yes && let Some(i) = self.index(window) {
                    self.windows[i].closing = true;
                }
            }
            WinEvent::Frame { window, .. } => {
                static FIRST: AtomicBool = AtomicBool::new(false);
                crate::times::once(&FIRST, "the first frame shown (the server drew the first picture)");
                let Some(i) = self.index(window) else { return Ok(()) };
                let w = &mut self.windows[i];
                w.frame_pending = false;
                // Every GPU buffer but the one now showing is free again.
                for (j, s) in w.slots.iter_mut().enumerate() {
                    if Some(j) != w.showing {
                        s.busy = false;
                    }
                }
                if w.app.get().animating() {
                    w.dirty = true;
                    w.moving = true;
                }
            }
            WinEvent::PointerEnter { window, x, y, .. } => {
                let Some(i) = self.index(window) else { return Ok(()) };
                // Positions in the scene's points: below the strip under the bar.
                let y = y + self.windows[i].inset as f64;
                self.windows[i].pointer_at = Some((x as f32, y as f32));
                // A pointer that enters has no shape until it is given one.
                let shape = self.windows[i].cursor.wire();
                self.send(WinRequest::Cursor { window, shape })?;
                self.tell(window, Input::PointerMoved { x: x as f32, y: y as f32 })?;
            }
            WinEvent::PointerLeave { window } => {
                if let Some(i) = self.index(window) {
                    self.windows[i].pointer_at = None;
                }
                self.tell(window, Input::PointerLeft)?;
            }
            WinEvent::PointerMotion { window, x, y, .. } => {
                let y = y + self.index(window).map_or(0.0, |i| self.windows[i].inset as f64);
                if let Some(i) = self.index(window) {
                    self.windows[i].pointer_at = Some((x as f32, y as f32));
                }
                self.tell(window, Input::PointerMoved { x: x as f32, y: y as f32 })?;
            }
            WinEvent::PointerButton { window, serial, button, pressed, .. } => {
                let Some(i) = self.index(window) else { return Ok(()) };
                if pressed {
                    self.input_serial = serial;
                }
                let button = match button {
                    0x110 => Button::Left,
                    0x111 => Button::Right,
                    0x112 => Button::Middle,
                    other => Button::Other(other),
                };
                let (x, y) = self.windows[i].pointer_at.unwrap_or_default();
                let modifiers = self.modifiers();
                self.tell(window, Input::Button { button, pressed, x, y, modifiers })?;
            }
            WinEvent::PointerAxis { window, source, dx, dy, .. } => {
                let Some(i) = self.index(window) else { return Ok(()) };
                let (x, y) = self.windows[i].pointer_at.unwrap_or_default();
                self.tell(
                    window,
                    Input::Scroll { x, y, dx: dx as f32, dy: dy as f32, wheel: matches!(source, 0 | 3) },
                )?;
            }
            // A trackpad's pinch (bus v69); its hold and the desktop's swipes
            // are nothing of the toolkit's yet.
            WinEvent::Gesture {
                window,
                kind: vergence_protocol::window::GestureKind::Pinch,
                phase,
                x,
                y,
                scale,
                turn,
                ..
            } => {
                let Some(i) = self.index(window) else { return Ok(()) };
                let (x, y) = (x as f32, y as f32 + self.windows[i].inset);
                self.tell(window, Input::Pinch { x, y, scale: scale as f32, turn: turn as f32, phase })?;
            }
            WinEvent::Gesture { .. } => {}
            WinEvent::Hand { window, held } => self.tell(window, Input::Hand { held })?,
            WinEvent::Touch { window, id, phase, x, y, .. } => {
                let Some(i) = self.index(window) else { return Ok(()) };
                let (x, y) = (x as f32, y as f32 + self.windows[i].inset);
                match phase {
                    0 => {
                        // A finger's press is as good as a button's (the clipboard, moving).
                        let fingers = &mut self.windows[i].fingers;
                        fingers.retain(|f| f.0 != id);
                        if fingers.len() < 16 {
                            fingers.push((id, x, y));
                        }
                        self.tell(window, Input::Touch { id, phase: touch::Phase::Down, x, y })?;
                    }
                    1 => {
                        if let Some(f) = self.windows[i].fingers.iter_mut().find(|f| f.0 == id) {
                            (f.1, f.2) = (x, y);
                            self.tell(window, Input::Touch { id, phase: touch::Phase::Moved, x, y })?;
                        }
                    }
                    2 => {
                        if let Some(j) = self.windows[i].fingers.iter().position(|f| f.0 == id) {
                            let (_, x, y) = self.windows[i].fingers.remove(j);
                            self.tell(window, Input::Touch { id, phase: touch::Phase::Up, x, y })?;
                        }
                    }
                    _ => {
                        for (id, x, y) in std::mem::take(&mut self.windows[i].fingers) {
                            self.tell(window, Input::Touch { id, phase: touch::Phase::Cancelled, x, y })?;
                        }
                    }
                }
            }
            WinEvent::Keymap { fd, size } => {
                if let Ok(text) = read_shared(&fd.0, size as usize, MAX_KEYMAP) {
                    self.keyboard = keyboard::Keyboard::from_text(&text);
                }
            }
            WinEvent::Repeat { rate, delay } => (self.repeat_rate, self.repeat_delay) = (rate, delay),
            WinEvent::KeyboardEnter { window, .. } => {
                self.focus = Some(window);
                self.tell(window, Input::Focus(true))?;
            }
            WinEvent::KeyboardLeave { window } => {
                if self.focus == Some(window) {
                    self.focus = None;
                    self.own_primary_due = false;
                }
                self.repeat = None;
                if let Some(k) = &mut self.keyboard {
                    k.reset_compose();
                }
                self.tell(window, Input::Focus(false))?;
            }
            WinEvent::Modifiers { depressed, latched, locked, group } => {
                if let Some(k) = &mut self.keyboard {
                    k.update(depressed, latched, locked, group);
                }
            }
            WinEvent::Key { window, serial, key, pressed, .. } => {
                if pressed {
                    self.input_serial = serial;
                    let repeats = self.repeat_rate > 0 && self.keyboard.as_ref().is_some_and(|k| k.repeats(key));
                    self.repeat = repeats.then(|| Repeat {
                        key,
                        next: Instant::now() + Duration::from_millis(self.repeat_delay.max(0) as u64),
                    });
                } else if self.repeat.as_ref().is_some_and(|r| r.key == key) {
                    self.repeat = None;
                }
                self.key(window, key, pressed, false)?;
            }
            WinEvent::ClipboardOffer { mut kinds } => {
                let secret = |kinds: &[String]| kinds.iter().any(|k| k == COPY_SECRET);
                let ours = self.copied_more.as_ref().is_some_and(|(k, _)| secret(k));
                let told = kinds.len();
                kinds.retain(|k| k != COPY_REFUSED);
                let refused = kinds.len() != told;
                if ours && self.own_offer_due && !refused && !secret(&kinds) {
                    // On its way before our secret was there: ours is still to come.
                } else {
                    // The offer that follows our own copy keeps it; any other means
                    // someone else has the clipboard now.
                    if !std::mem::take(&mut self.own_offer_due) {
                        self.copied = None;
                    }
                    // A secret of ours that is there no more (its time is up, or it
                    // was refused) is not kept here either.
                    if ours && (refused || !secret(&kinds)) {
                        (self.copied, self.copied_last, self.copied_more) = (None, None, None);
                        if refused && let Some(b) = self.before_secret.take() {
                            (self.copied_last, self.copied_more, self.offered) = b;
                        }
                    }
                    self.before_secret = None;
                }
                self.clip_kinds =
                    kinds.into_iter().take(crate::MAX_KINDS).filter(|k| k.len() <= crate::MAX_KIND_NAME).collect();
                let kinds = self.clip_kinds.clone();
                for id in self.windows.iter().map(|w| w.id).collect::<Vec<_>>() {
                    self.with_window(id, |app, w| app.clipboard(&kinds, w))?;
                }
            }
            WinEvent::ClipboardSend { kind, fd } => {
                if let Some(id) = self.offered {
                    let pipe = Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?;
                    self.with_window(id, |app, w| app.clipboard_wanted(&kind, pipe, w))?;
                } else if let Some((_, give)) = self.copied_more.as_ref().filter(|(k, _)| k.contains(&kind)) {
                    let give = give.clone();
                    give(&kind, Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?);
                } else if let Some(text) = self.copied.as_ref().or(self.copied_last.as_ref())
                    && TEXT_KINDS.contains(&kind.as_str())
                {
                    let text = text.clone();
                    let pipe = Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?;
                    crate::send_selection(text, pipe);
                }
            }
            WinEvent::PrimaryOffer { kinds } => {
                // As the clipboard's: the offer after our own Select keeps ours.
                if !std::mem::take(&mut self.own_primary_due) {
                    self.primary = None;
                }
                self.primary_kinds =
                    kinds.into_iter().take(crate::MAX_KINDS).filter(|k| k.len() <= crate::MAX_KIND_NAME).collect();
            }
            WinEvent::PrimarySend { kind, fd } => {
                if let Some(text) = self.primary.as_ref().or(self.primary_last.as_ref())
                    && TEXT_KINDS.contains(&kind.as_str())
                {
                    let text = text.clone();
                    let pipe = Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?;
                    crate::send_selection(text, pipe);
                }
            }
            WinEvent::ClipboardData { serial, fd } => {
                if self.paste_serial == Some(serial) {
                    self.paste_serial = None;
                    let pipe = Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?;
                    self.paste = Some(Paste { pipe: pipe.into(), data: Vec::new(), heard: Instant::now() });
                } else if let Some(i) = self.asked.iter().position(|a| a.0 == serial) {
                    let (_, window, kind) = self.asked.remove(i);
                    let pipe = Arc::try_unwrap(fd.0).map_or_else(|a| a.try_clone(), Ok)?;
                    self.with_window(window, |app, w| app.clipboard_data(&kind, Some(pipe), w))?;
                }
            }
            // The bar's events (bar milestone 1): what was done with the tabs the server drew.
            WinEvent::TabChosen { window, tab } => {
                self.with_window(window, |app, w| app.tab(TabEvent::Chosen(tab), w))?
            }
            WinEvent::BarButton { window, id } => self.with_window(window, |app, w| app.bar_button(id, w))?,
            WinEvent::Command { window, id } => self.with_window(window, |app, w| app.command(id, w))?,
            // An agent's action on a widget by its meaning node (bus v24).
            WinEvent::Act { window, serial, node, action } => {
                let mut done = Err("no such window".to_string());
                self.with_window(window, |app, w| done = app.act(node, &action, w))?;
                let (ok, why) = match done {
                    Ok(()) => (true, String::new()),
                    Err(e) => (false, e),
                };
                self.send(WinRequest::Acted { window, serial, ok, why })?;
            }
            // Who is about to type (bus v38): the window may show it.
            WinEvent::AgentActing { window, node, agent } => {
                self.with_window(window, |app, w| app.agent_acting(node, &agent, w))?;
            }
            // Every key to the window, or no longer (bus v40).
            WinEvent::KeysCaptured { window, on } => {
                self.with_window(window, |app, w| app.keys_captured(on, w))?;
            }
            // Whether the window can be seen (bus v42).
            // The server left the whole screen (bus v68: the bar's Leave
            // whole screen), so the program's toggle follows.
            WinEvent::Fullscreen { window, on } => {
                self.with_window(window, |app, w| app.fullscreen(on, w))?;
            }
            WinEvent::Seen { window, seen } => {
                let mut private = false;
                self.with_window(window, |app, w| {
                    app.seen(seen, w);
                    private = app.style().private;
                })?;
                // What it showed is put away: pictures from here on are without it.
                if !seen && private && self.client.speaks(vergence_protocol::window::PRIVATE_SAID_AGAIN) {
                    self.send(WinRequest::Private { window, on: true })?;
                }
            }
            // Regions for other programs (bus v49): the toolkit's web view.
            WinEvent::EmbedToken { window, region, token } => {
                self.with_window(window, |app, w| app.embed_token(region, &token, w))?;
            }
            WinEvent::EmbedState { window, region, joined } => {
                self.with_window(window, |app, w| app.embed_state(region, joined, w))?;
            }
            // The tabs agents hold a grant for (bus v39).
            WinEvent::AgentTabs { window, tabs } => {
                let tabs: Vec<(u64, String, bool)> = tabs.into_iter().map(|t| (t.node, t.agent, t.typing)).collect();
                self.with_window(window, |app, w| app.agent_tabs(&tabs, w))?;
            }
            // A page of a widget's whole text, for an agent (bus v37).
            WinEvent::ReadText { window, serial, node, offset, len } => {
                let page = self
                    .index(window)
                    .and_then(|i| self.windows[i].meaning.as_ref())
                    .and_then(|tree| text_page(tree, node, offset, len));
                let (found, total, text) = match page {
                    Some((total, text)) => (true, total, text),
                    None => (false, 0, String::new()),
                };
                self.send(WinRequest::TextPage { window, serial, node, found, offset, total, text })?;
            }
            // Drag and drop (files milestone 1, step 8).
            // In the picture's own points, as the pointer's are: the strip
            // under the server's bar (inset) counted in (files milestone 3:
            // drops on FileView's sidebar landed a row too high without it).
            WinEvent::DragOver { window, x, y, kinds, mods } => {
                let y = y + self.index(window).map_or(0.0, |i| self.windows[i].inset as f64);
                let mut action = crate::DROP_NONE;
                let keys = crate::DragKeys {
                    ctrl: mods & vergence_protocol::window::DRAG_CTRL != 0,
                    shift: mods & vergence_protocol::window::DRAG_SHIFT != 0,
                };
                self.with_window(window, |app, w| action = app.drag_over(x as f32, y as f32, &kinds, keys, w))?;
                self.send(WinRequest::DragAccept { window, action })?;
            }
            WinEvent::DragLeave { window } => self.with_window(window, |app, w| app.drag_left(w))?,
            WinEvent::DragDrop { window, x, y, action, items } => {
                let y = y + self.index(window).map_or(0.0, |i| self.windows[i].inset as f64);
                self.with_window(window, |app, w| app.dropped(x as f32, y as f32, action, &items, w))?
            }
            WinEvent::DragEnded { window, action } => self.with_window(window, |app, w| app.drag_ended(action, w))?,
            // The server will not draw this window's scenes (one too costly,
            // or too slow): its own pixels from now on; the refused frame
            // will have no Frame, so another is drawn at once.
            // An exit is closing the session's windows (bus v33): the close
            // after this is not the user's (App::session_ending).
            WinEvent::SessionEnding { window } => self.with_window(window, |app, _| app.session_ending())?,
            WinEvent::ScenesOff { window, why } => {
                if let Some(i) = self.index(window) {
                    eprintln!(
                        "vergence-ui: window {window}: the server draws its scenes no more ({why}); drawing its pixels"
                    );
                    let w = &mut self.windows[i];
                    w.pixels = true;
                    w.frame_pending = false;
                    w.dirty = true;
                }
            }
            WinEvent::Tint { window, rgb } => {
                if let Some(i) = self.index(window) {
                    let w = &mut self.windows[i];
                    w.tint = rgb.map(|c| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                    w.dirty = true;
                }
            }
            WinEvent::Wallpaper { window, rgb } => {
                if let Some(i) = self.index(window) {
                    let w = &mut self.windows[i];
                    w.wallpaper = rgb.map(|c| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
                    w.dirty = true;
                }
            }
            WinEvent::TabClose { window, tab } => {
                self.with_window(window, |app, w| app.tab(TabEvent::Close(tab), w))?
            }
            WinEvent::TabCloseOthers { window, tab } => {
                self.with_window(window, |app, w| app.tab(TabEvent::CloseOthers(tab), w))?
            }
            WinEvent::TabMute { window, tab } => self.with_window(window, |app, w| app.tab(TabEvent::Mute(tab), w))?,
            WinEvent::TabNew { window } => self.with_window(window, |app, w| app.tab(TabEvent::New, w))?,
            WinEvent::TabMoved { window, tab, to } => {
                self.with_window(window, |app, w| app.tab(TabEvent::Moved { tab, to }, w))?
            }
            WinEvent::TabOut { window, tab, place } => {
                self.torn = Some((window, place.clone()));
                let told = self.with_window(window, |app, w| app.tab(TabEvent::Out { tab, place }, w));
                // Not left for a window opened later, if the app opened none.
                self.torn = None;
                told?
            }
            WinEvent::TabJoin { window, tab, into, to } => {
                self.with_window(window, |app, w| app.tab(TabEvent::Join { tab, into, to }, w))?
            }
            WinEvent::TabMenu { window, tab, entry } => {
                self.with_window(window, |app, w| app.tab(TabEvent::Menu { tab, entry }, w))?
            }
        }
        Ok(())
    }

    fn key(&mut self, window: u32, key: u32, pressed: bool, repeat: bool) -> io::Result<()> {
        let Some(keyboard) = &mut self.keyboard else { return Ok(()) };
        let modifiers = keyboard.modifiers();
        let (sym, text, composing) = if pressed {
            let p = keyboard.press(key);
            (p.sym, p.text, p.composing)
        } else {
            (keyboard.key(key).0, None, false)
        };
        self.tell(window, Input::Key { sym, code: key, text, pressed, repeat, composing, modifiers })
    }

    fn timers_due(&mut self) -> io::Result<()> {
        let now = Instant::now();
        let mut due: Vec<(u32, u64, Instant)> = Vec::new();
        for w in &mut self.windows {
            // Its picture changes by itself now (drawn once the last is shown).
            w.dirty |= w.changes_at.take_if(|at| *at <= now).is_some();
            w.timers.retain(|t| {
                let keep = t.1 > now;
                if !keep {
                    due.push((w.id, t.0, t.1));
                }
                keep
            });
        }
        due.sort_by_key(|t| t.2);
        for (window, id, _) in due {
            self.with_window(window, |app, w| app.timer(id, w))?;
        }
        Ok(())
    }

    fn repeat_due(&mut self) -> io::Result<()> {
        let Some(window) = self.focus else { return Ok(()) };
        let step = Duration::from_secs_f64(1.0 / self.repeat_rate.max(1) as f64);
        for _ in 0..4 {
            let now = Instant::now();
            let Some(r) = self.repeat.as_mut().filter(|r| r.next <= now) else { break };
            r.next = (r.next + step).max(now);
            let key = r.key;
            self.key(window, key, true, true)?;
        }
        Ok(())
    }

    /// The app's GPU renderer, made now if it was not tried yet (a window
    /// draws its own pixels: VERGENCE_UI_PIXELS, or the server stopped
    /// drawing its scenes). Software when asked, or when the GPU can't be
    /// used: said once, on the error output (the server's log for apps it
    /// starts), so a session that draws in software says why.
    fn gpu_ready(&mut self) -> bool {
        if !std::mem::replace(&mut self.gpu_tried, true) {
            self.gpu = if std::env::var("VERGENCE_RENDER").as_deref() == Ok("cpu") {
                None
            } else {
                match Gpu::new() {
                    Ok(g) if g.shares_buffers() => Some(g),
                    Ok(_) => {
                        eprintln!(
                            "vergence-ui: drawing in software: the GPU can't make buffers to share with the display server"
                        );
                        None
                    }
                    Err(e) => {
                        eprintln!("vergence-ui: drawing in software: no GPU renderer ({e:?})");
                        None
                    }
                }
            };
            crate::times::mark(if self.gpu.is_some() { "the GPU ready" } else { "drawing in software" });
        }
        self.gpu.is_some()
    }

    /// Lets go of the GPU renderer and every window's buffers, for good: software from here on.
    fn give_up_gpu(&mut self) {
        if let Some(mut gpu) = self.gpu.take() {
            for w in &mut self.windows {
                for s in w.slots.drain(..) {
                    gpu.release(s.buffer);
                }
                w.showing = None;
                w.dirty = true;
            }
        }
    }

    /// Draws the scene into a free GPU buffer of this size and attaches it,
    /// for window `i`. Ok(false): not this time (draw in software).
    fn draw_on_gpu(
        &mut self,
        i: usize,
        scene: &Scene,
        scale: f32,
        background: Color,
        pw: u32,
        ph: u32,
    ) -> io::Result<bool> {
        if !self.gpu_ready() {
            return Ok(false);
        }
        let Some(gpu) = self.gpu.as_mut() else { return Ok(false) };
        let w = &mut self.windows[i];
        // Buffers of another size the server is done with are let go.
        let mut j = 0;
        while j < w.slots.len() {
            let s = &w.slots[j];
            if !s.busy && (s.buffer.width, s.buffer.height) != (pw, ph) {
                let old = w.slots.remove(j);
                gpu.release(old.buffer);
                if let Some(sh) = w.showing.as_mut() {
                    if *sh == j {
                        w.showing = None;
                    } else if *sh > j {
                        *sh -= 1;
                    }
                }
            } else {
                j += 1;
            }
        }
        let fits = |s: &Slot| (s.buffer.width, s.buffer.height) == (pw, ph);
        let index = match w.slots.iter().position(|s| !s.busy && fits(s)) {
            Some(k) => k,
            None if w.slots.iter().filter(|s| fits(s)).count() < GPU_BUFFERS => match gpu.buffer(pw, ph) {
                Ok(buffer) => {
                    w.slots.push(Slot { buffer, busy: false });
                    w.slots.len() - 1
                }
                Err(e) => {
                    eprintln!("vergence-ui: drawing in software from now: no GPU buffer of {pw}x{ph} ({e:?})");
                    self.give_up_gpu();
                    return Ok(false);
                }
            },
            // All busy: this frame in software.
            None => return Ok(false),
        };
        match gpu.draw_into(&w.slots[index].buffer, scene, &mut self.fonts, scale, background) {
            Ok(()) => {}
            Err(GpuError::Unsupported(what)) => {
                // This frame in software; said once for each reason (a window
                // drawn in software has no frost under its bar or rounded corners).
                static SAID: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
                let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
                if !said.contains(&what) {
                    said.push(what);
                    eprintln!("vergence-ui: a frame drawn in software: not on the GPU yet: {what}");
                }
                return Ok(false);
            }
            Err(e) => {
                eprintln!("vergence-ui: drawing in software from now: the GPU could not draw ({e:?})");
                self.give_up_gpu();
                return Ok(false);
            }
        }
        let b = &w.slots[index].buffer;
        let plane = Plane { fd: Fd(Arc::new(b.fd.try_clone()?)), offset: b.offset, stride: b.stride };
        let buffer = Buffer::Dmabuf {
            planes: vec![plane],
            width: b.width,
            height: b.height,
            format: b.format,
            modifier: b.modifier,
        };
        let id = w.id;
        w.slots[index].busy = true;
        w.showing = Some(index);
        // What this picture answers, said first (bus 70).
        self.answers(i)?;
        self.send(WinRequest::Attach { window: id, buffer, damage: Vec::new() })?;
        Ok(true)
    }

    /// The window as a display list (display lists milestone 1, step 3):
    /// its scene, with the app's ground as its first fill, sent for the
    /// server to draw at each scale; each picture under a key, sent whole
    /// only the first time, keys no longer used forgotten.
    fn send_scene(&mut self, i: usize, mut scene: Scene, background: Color) -> io::Result<()> {
        static NEXT_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        if background.a > 0 {
            let all = vergence_scene::Rect::new(0.0, 0.0, scene.width, scene.height);
            scene.commands.insert(0, vergence_scene::Command::Fill { rect: all, radius: 0.0, color: background });
        }
        let w = &mut self.windows[i];
        let mut keys = Vec::with_capacity(scene.images.len());
        for im in &scene.images {
            let at = Arc::as_ptr(im) as usize;
            let known = w
                .scene_keys
                .get(&at)
                .filter(|(_, weak)| weak.upgrade().is_some_and(|o| Arc::ptr_eq(&o, im)))
                .map(|(k, _)| *k);
            let key = known.unwrap_or_else(|| {
                let k = NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                w.scene_keys.insert(at, (k, Arc::downgrade(im)));
                k
            });
            keys.push(key);
        }
        let sent = &w.scene_sent;
        let bytes = vergence_scene::Wiped(scene.encode_keyed(&keys, &|k| sent.contains(&k)).map_err(other)?);
        // Pictures this frame does not show: the server lets them go.
        let used: std::collections::HashSet<u64> = keys.iter().copied().collect();
        let forget: Vec<u64> = w
            .scene_sent
            .iter()
            .copied()
            .filter(|k| !used.contains(k))
            .take(vergence_protocol::window::MAX_FORGET)
            .collect();
        for k in &forget {
            w.scene_sent.remove(k);
        }
        w.scene_keys.retain(|_, (k, weak)| used.contains(k) || (weak.strong_count() > 0 && w.scene_sent.contains(k)));
        w.scene_sent.extend(keys.iter().copied());
        // A new file each frame: the server reads it when it reads the message.
        let mut file = ShmFile::new(bytes.len().max(1))?;
        file.bytes()[..bytes.len()].copy_from_slice(&bytes);
        // SAFETY: the ShmFile's descriptor is open for this call.
        let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(file.fd()) }.try_clone_to_owned()?;
        let id = w.id;
        // What this picture answers, said first (bus 70).
        self.answers(i)?;
        self.send(WinRequest::Scene { window: id, fd: Fd(Arc::new(fd)), len: bytes.len() as u32, forget })
    }

    fn draw(&mut self, i: usize) -> io::Result<()> {
        static FIRST: AtomicBool = AtomicBool::new(false);
        crate::times::once(&FIRST, "the first picture begun (the app's view built and drawn)");
        let t = Instant::now();
        let w = &mut self.windows[i];
        let frame = Frame {
            width: w.width as f32,
            height: w.height as f32 + w.inset,
            scale: w.scale as f32,
            time: w.started.elapsed().as_secs_f64(),
            number: w.frames,
            drawn_by: w.drawn_by,
            bar_by_server: w.bar_by_server,
            top: w.inset,
            tint: w.tint,
            wallpaper: w.wallpaper,
            text: w.text as f32,
            native: true,
        };
        let id = w.id;
        let scene = w.app.get().scene(&frame, &mut self.fonts);
        // With VERGENCE_FRAME_LOG: the picture summed up, with whether it
        // answers input or moves (said to the server just below), for the
        // suite's pre-echo checks (framelog.rs).
        if crate::framelog::on() {
            let w = &self.windows[i];
            crate::framelog::log(id, frame.number, w.moving, w.owed.is_some(), &scene);
        }
        // Private from this picture on: said before the server has it.
        let private = self.windows[i].app.get().style().private;
        if private && self.windows[i].style.is_some_and(|told| !told.private) {
            self.send(WinRequest::Private { window: id, on: true })?;
            self.windows[i].style.as_mut().unwrap().private = true;
        }
        let background = self.windows[i].app.get().background();
        let (pw, ph) = pixel_size(&scene, frame.scale).map_err(other)?;
        // The server draws the scene (bus v30; the server and the apps always
        // speak the same version), unless pixels are asked for.
        if scenes_wanted() && !self.windows[i].pixels {
            self.send_scene(i, scene, background)?;
            static SENT: AtomicBool = AtomicBool::new(false);
            crate::times::once(&SENT, "the first picture sent (its scene, for the server to draw)");
            self.windows[i].drawn_by = "server";
        } else if self.draw_on_gpu(i, &scene, frame.scale, background, pw, ph)? {
            self.windows[i].drawn_by = "GPU";
        } else {
            let w = &mut self.windows[i];
            w.drawn_by = "CPU";
            let alpha = background.a != 255;
            let stride = pw as usize * 4;
            if !w.shm.as_ref().is_some_and(|(_, sw, sh, a)| (*sw, *sh, *a) == (pw, ph, alpha)) {
                w.shm = Some((ShmFile::new(stride * ph as usize)?, pw, ph, alpha));
            }
            let (file, ..) = w.shm.as_mut().unwrap();
            // Drawn in place in the server's byte order; the server copies it at attach.
            let target = Target { data: file.bytes(), width: pw, height: ph, order: Order::Bgra };
            self.cpu.render_target(&scene, &mut self.fonts, frame.scale, background, target, 0..ph).map_err(other)?;
            // SAFETY: the ShmFile's descriptor is open while the window's shm holds it, which outlives this borrow.
            let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(file.fd()) }.try_clone_to_owned()?;
            let format = if alpha { SHM_ARGB8888 } else { SHM_XRGB8888 };
            let buffer = Buffer::Shm { fd: Fd(Arc::new(fd)), width: pw, height: ph, stride: stride as u32, format };
            w.showing = None;
            // What this picture answers, said first (bus 70).
            self.answers(i)?;
            self.send(WinRequest::Attach { window: id, buffer, damage: Vec::new() })?;
        }
        let w = &mut self.windows[i];
        w.frame_pending = true;
        w.frames += 1;
        w.changes_at = w.app.get().changes_at();
        // The pointer's shape as the new frame has it (a shape that changed
        // under a pointer at rest, as Reader's hand does when let go).
        if w.pointer_at.is_some()
            && let Some(c) = w.app.get().cursor_now()
            && c != w.cursor
        {
            w.cursor = c;
            let window = w.id;
            self.send(WinRequest::Cursor { window, shape: c.wire() })?;
        }
        let w = &mut self.windows[i];
        let ms = t.elapsed().as_secs_f64() * 1e3;
        timing(w.id, w.drawn_by, ms);
        if !w.app.get().shown(&frame, ms) {
            w.closing = true;
        }
        // The bar, when the server draws it and it has changed (bar milestone 1).
        if w.app.get().tabs_by_server()
            && let Some(mut bar) = w.app.get().bar()
        {
            // A title longer than the bus takes (a web page's can be any
            // length) would make the server drop the connection: cut to fit.
            if let vergence_protocol::window::Bar::Tabs { tabs, .. }
            | vergence_protocol::window::Bar::Row {
                middle: vergence_protocol::window::Middle::Tabs { tabs, .. },
                ..
            } = &mut bar
            {
                for t in tabs.iter_mut() {
                    fit_title(&mut t.title);
                }
            }
            if let vergence_protocol::window::Bar::Row {
                middle: vergence_protocol::window::Middle::Named { name, words, note, .. },
                ..
            } = &mut bar
            {
                fit_title(name);
                fit_title(note);
                words.iter_mut().for_each(|w| fit_title(&mut w.title));
            }
            // A server older than a name with words (bus v72): the views as tabs.
            if !self.client.speaks(72) {
                bar = bar.v71();
            }
            // A server older than centered tools and a row's height (bus v68):
            // the tools after the lead, the desktop's height.
            if !self.client.speaks(68) {
                bar = bar.v67();
            }
            // A server older than a row's tools (bus v67): the plain row.
            if !self.client.speaks(67) {
                bar = bar.plainer();
            }
            // A server older than a hidden bar (bus v66): the row shown.
            if !self.client.speaks(66) {
                bar = bar.unhidden();
            }
            // A server older than the row (bus v65): the nearest kind it draws.
            if !self.client.speaks(65) {
                bar = bar.older();
            }
            self.send(WinRequest::Bar { window: id, bar })?;
        }
        // The window's meaning, when it has changed (Contract 3).
        if let Some(tree) = self.windows[i].app.get().meaning() {
            self.send(meaning_request(id, &tree))?;
            self.windows[i].meaning = Some(tree);
        }
        // Its regions for other programs, where they moved (bus v49): in the
        // picture's points, as the scene's are (a region of a window drawing
        // under its bar counts from the picture's top, under the bar).
        for e in self.windows[i].app.get().embeds() {
            self.send(match e {
                crate::Embed::Set { region, x, y, width, height } => WinRequest::Embed {
                    window: id,
                    region,
                    x: x as f64,
                    y: y as f64,
                    width: width as f64,
                    height: height as f64,
                },
                crate::Embed::Remove(region) => WinRequest::EmbedRemove { window: id, region },
                crate::Embed::Focus(region) => WinRequest::EmbedFocus { window: id, region },
                crate::Embed::Cover(rects) => {
                    WinRequest::EmbedCover { window: id, rects: rects.iter().map(|r| r.map(f64::from)).collect() }
                }
            })?;
        }
        // Its app menu and bar style, when they have changed (app settings milestone 1).
        if let Some((terminal, commands)) = self.windows[i].app.get().commands() {
            self.send(WinRequest::Commands { window: id, terminal, commands: fit_commands(commands) })?;
        }
        if let Some(style) = self.windows[i].app.get().bar_style() {
            self.send(WinRequest::BarStyle { window: id, style })?;
        }
        // Its kind, limits and frost, when they have changed since told.
        let style = self.windows[i].app.get().style();
        if let Some(told) = self.windows[i].style.filter(|s| *s != style) {
            self.windows[i].style = Some(style);
            if told.private != style.private {
                self.send(WinRequest::Private { window: id, on: style.private })?;
            }
            if told.glass != style.glass {
                self.send(WinRequest::Glass { window: id, height: style.glass })?;
            }
            self.send(WinRequest::Style {
                window: id,
                kind: style.kind,
                modal: style.modal,
                min: style.min,
                max: style.max,
                frosted: style.frosted,
            })?;
        }
        Ok(())
    }
}

/// The most of a meaning message's frame its nodes may fill (the protocol's
/// frames are at most 64 KB), and the longest name or value sent. A tree
/// that does not fit is cut at a node (a first version: Contract 3's tree in
/// pieces comes when a window needs more).
const MEANING_BUDGET: usize = 60 * 1024;
const MEANING_TEXT: usize = 512;

/// A page of node `node`'s text (its value, else its name): from character
/// `offset`, at most `len` characters (and never more than a page). None if
/// there is no such node. Characters, never bytes, so a page never splits one.
fn text_page(tree: &MeaningTree, node: u64, offset: u32, len: u32) -> Option<(u32, String)> {
    let n = tree.nodes.iter().find(|n| n.id == node)?;
    let text = n.value.as_deref().unwrap_or(&n.name);
    let len = len.min(vergence_protocol::window::TEXT_PAGE_MAX) as usize;
    // Where each PAGE_STEP-th character starts, made once for a text and kept
    // while the same text is read on (the security review: a 4 MB text read
    // whole in pages walked from its start for every page).
    let probe = text_probe(text);
    PAGE_INDEX.with(|cell| {
        let mut cell = cell.borrow_mut();
        if !cell.as_ref().is_some_and(|p| p.node == node && p.len == text.len() && p.probe == probe) {
            let mut marks = Vec::new();
            let mut total = 0;
            for (i, (b, _)) in text.char_indices().enumerate() {
                if i % PAGE_STEP == 0 {
                    marks.push(b);
                }
                total = i + 1;
            }
            *cell = Some(PageIndex { node, len: text.len(), probe, marks, total });
        }
        let p = cell.as_ref()?;
        let total = p.total.min(u32::MAX as usize) as u32;
        let off = offset as usize;
        if off >= p.total {
            return Some((total, String::new()));
        }
        let m = off / PAGE_STEP;
        let start = p.marks.get(m).copied().filter(|b| text.is_char_boundary(*b))?;
        Some((total, text[start..].chars().skip(off - m * PAGE_STEP).take(len).collect()))
    })
}

/// Every this many characters, where the character starts ([`text_page`]).
const PAGE_STEP: usize = 4096;

/// The last text read in pages: its node, length, probe, the marks and its
/// length in characters.
struct PageIndex {
    node: u64,
    len: usize,
    probe: u64,
    marks: Vec<usize>,
    total: usize,
}

thread_local! {
    static PAGE_INDEX: std::cell::RefCell<Option<PageIndex>> = const { std::cell::RefCell::new(None) };
}

/// A cheap fingerprint of a text (its ends and length): the same text read on.
fn text_probe(text: &str) -> u64 {
    let b = text.as_bytes();
    let head = &b[..b.len().min(256)];
    let tail = &b[b.len().saturating_sub(256)..];
    let mid = &b[b.len() / 2..(b.len() / 2 + 64).min(b.len())];
    head.iter()
        .chain(mid)
        .chain(tail)
        .fold(0xcbf2_9ce4_8422_2325u64 ^ b.len() as u64, |h, x| (h ^ u64::from(*x)).wrapping_mul(0x100_0000_01b3))
}

/// The tree as the protocol's Meaning request, within its limits.
fn meaning_request(window: u32, tree: &MeaningTree) -> WinRequest {
    let cut = |s: &str| -> String { s.chars().take(MEANING_TEXT).collect() };
    let mut nodes = Vec::new();
    let mut used = 64;
    for n in tree.nodes.iter().take(MAX_NODES) {
        let node = Node {
            id: n.id,
            parent: n.parent,
            role: cut(&n.role),
            name: cut(&n.name),
            value: n.value.as_deref().map(cut),
            states: n.states.iter().take(MAX_STATES).map(|s| cut(s)).collect(),
            x: n.x as f64,
            y: n.y as f64,
            w: n.w as f64,
            h: n.h as f64,
            items: {
                // A choice's items, within their share: a long list is cut.
                let mut room = MEANING_TEXT * 8;
                n.items
                    .iter()
                    .take(vergence_protocol::window::MAX_ITEMS)
                    .map(|i| cut(i))
                    .take_while(|i| room.checked_sub(i.len() + 4).map(|r| room = r).is_some())
                    .collect()
            },
        };
        // Its share of the frame: ids and bounds, the strings with their lengths.
        let size = 8
            + 8
            + 32
            + 4 * (4 + node.states.len() + node.items.len())
            + 1
            + node.role.len()
            + node.name.len()
            + node.value.as_ref().map_or(0, String::len)
            + node.states.iter().map(String::len).sum::<usize>()
            + node.items.iter().map(String::len).sum::<usize>();
        if used + size > MEANING_BUDGET {
            break;
        }
        used += size;
        nodes.push(node);
    }
    let caret = tree.caret.map(|(x, y, w, h)| (x as f64, y as f64, w as f64, h as f64));
    WinRequest::Meaning { window, focus: tree.focus, caret, nodes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(i: u64, name_len: usize) -> crate::MeaningNode {
        crate::MeaningNode {
            id: i + 1,
            parent: 0,
            role: "label".into(),
            name: "n".repeat(name_len),
            value: Some("v".repeat(name_len)),
            states: vec!["focused".into(); 20],
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            items: vec![],
        }
    }

    #[test]
    fn a_torn_off_tabs_window_is_as_large_as_the_one_it_left() {
        assert_eq!(opened_size(None, Some((860, 620))), (860, 620));
        assert_eq!(opened_size(Some((400, 300)), Some((860, 620))), (400, 300), "the app's own wish wins");
        assert_eq!(opened_size(None, None), OPENED_SIZE);
    }

    #[test]
    fn a_tree_too_big_for_one_message_is_cut_to_fit_and_still_encodes() {
        // 5,000 widgets with 2,000-character names: far past the 64 KB frame.
        let tree = MeaningTree { focus: 1, caret: None, nodes: (0..5000).map(|i| node(i, 2000)).collect() };
        let req = meaning_request(1, &tree);
        let WinRequest::Meaning { nodes, .. } = &req else { panic!("not a Meaning") };
        assert!(!nodes.is_empty() && nodes.len() < 5000, "{} nodes kept", nodes.len());
        assert!(nodes.iter().all(|n| n.name.chars().count() <= MEANING_TEXT && n.states.len() <= MAX_STATES));
        let bytes = ClientMsg::Window(req).encode().expect("fits one frame");
        assert!(bytes.len() <= 64 * 1024, "{} bytes", bytes.len());
    }

    #[test]
    fn a_long_value_reads_back_whole_in_pages() {
        // Node 6 (the helper numbers from 1): 2,000 characters, some of them several bytes long: the tree cuts it
        // at 512, the pages give it back whole.
        let long: String =
            (0..2000).map(|i| if i % 7 == 0 { 'é' } else { char::from(b'a' + (i % 26) as u8) }).collect();
        let mut n = node(5, 3);
        n.value = Some(long.clone());
        let tree =
            MeaningTree { focus: 0, caret: None, nodes: vec![crate::MeaningNode { value: None, ..node(1, 3) }, n] };
        let WinRequest::Meaning { nodes, .. } = meaning_request(1, &tree) else { panic!() };
        assert_eq!(nodes[1].value.as_ref().unwrap().chars().count(), MEANING_TEXT, "the tree cuts it");
        let mut read = String::new();
        let mut offset = 0;
        loop {
            let (total, page) = text_page(&tree, 6, offset, 700).expect("the node");
            assert_eq!(total, 2000);
            if page.is_empty() {
                break;
            }
            offset += page.chars().count() as u32;
            read.push_str(&page);
        }
        assert_eq!(read, long);
        assert!(text_page(&tree, 99, 0, 10).is_none(), "no such node");
        assert_eq!(text_page(&tree, 2, 0, 10).unwrap().1, node(1, 3).name, "no value: the name");
        let (_, big) = text_page(&tree, 6, 0, u32::MAX).unwrap();
        assert!(big.chars().count() <= vergence_protocol::window::TEXT_PAGE_MAX as usize);
    }

    #[test]
    fn pages_past_the_index_marks_match_a_plain_walk() {
        // Longer than several PAGE_STEPs, with characters of 1 to 4 bytes.
        let long: String = (0..30_000)
            .map(|i| match i % 11 {
                0 => '\u{e9}',
                1 => '\u{4e2d}',
                2 => '\u{1f600}',
                _ => char::from(b'a' + (i % 26) as u8),
            })
            .collect();
        let mut n = node(5, 3);
        n.value = Some(long.clone());
        let tree = MeaningTree { focus: 0, caret: None, nodes: vec![node(1, 3), n] };
        for offset in [0u32, 1, 4095, 4096, 4097, 8191, 12_345, 29_990, 30_000, 40_000] {
            let (total, page) = text_page(&tree, 6, offset, 100).unwrap();
            assert_eq!(total, 30_000);
            let want: String = long.chars().skip(offset as usize).take(100).collect();
            assert_eq!(page, want, "at {offset}");
        }
        // A different text in the same node: the index is made again.
        let mut n2 = node(5, 3);
        n2.value = Some("short".into());
        let tree2 = MeaningTree { focus: 0, caret: None, nodes: vec![node(1, 3), n2] };
        assert_eq!(text_page(&tree2, 6, 1, 3).unwrap(), (5, "hor".to_string()));
    }

    #[test]
    fn a_small_tree_goes_whole() {
        let tree =
            MeaningTree { focus: 2, caret: Some((1.0, 2.0, 1.0, 14.0)), nodes: (0..40).map(|i| node(i, 12)).collect() };
        let WinRequest::Meaning { focus, caret, nodes, .. } = meaning_request(1, &tree) else { panic!() };
        assert_eq!((focus, nodes.len(), caret), (2, 40, Some((1.0, 2.0, 1.0, 14.0))));
    }
}

/// A tab title cut to what the bus takes (MAX_TAB_TITLE bytes), at a
/// character's edge, with an ellipsis where it was cut.
fn fit_title(title: &mut String) {
    let max = vergence_protocol::window::MAX_TAB_TITLE;
    if title.len() <= max {
        return;
    }
    let mut end = max - '…'.len_utf8();
    while !title.is_char_boundary(end) {
        end -= 1;
    }
    title.truncate(end);
    title.push('…');
}

#[cfg(test)]
mod fit_tests {
    #[test]
    fn long_titles_fit_the_bus() {
        let max = vergence_protocol::window::MAX_TAB_TITLE;
        let mut t = "é".repeat(max);
        super::fit_title(&mut t);
        assert!(t.len() <= max && t.ends_with('…'));
        let mut short = "a page".to_string();
        super::fit_title(&mut short);
        assert_eq!(short, "a page");
    }
}
