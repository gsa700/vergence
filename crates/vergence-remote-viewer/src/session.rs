//! A session's window (remote milestone 1, step 4):
//! another Vergence machine's desktop in a
//! window, used as if sitting at it.
//!
//!     vergence-remote-viewer HOST      (ssh HOST vergence-remote)
//!     vergence-remote-viewer localhost (this machine's own session)
//!
//! The connection is the portable core's (vergence-remote's client.rs);
//! this is the shell for Vergence: the picture drawn in the window, the
//! window's pointer, buttons, keys and scrolling sent as the host's own, and
//! the view resized with the window (the host draws at exactly the window's
//! pixels, so the picture is sharp, one pixel to one; at most at the size
//! chosen for the desktop in the list, if one is and its picture is to be light,
//! and enlarged here).
//!
//! Its sound comes beside the picture, on a connection of its own (sound.rs),
//! and the bar's button mutes it.
//!
//! The picture is kept as tiles: the toolkit sends the server only images
//! it does not have yet, so a frame that changed a corner costs that corner.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use crate::carrying::{self, Hit};
use crate::clip::{Act, Clip};
use vergence_remote::client::{Session, State};
use vergence_remote::ear::{self, Ear};
use vergence_remote::proto::ToHost;
use vergence_scene::{Color, Image, Point, Rect, Scene};
use vergence_text::Fonts;
use vergence_ui::{App, Bar, BarButton, BarRow, Button, Cursor, Frame, Input, Waker, Window};
use vergence_widgets::ask::{Ask, Front, Said};
use vergence_widgets::toolbar::Icon;

/// A tile's side in pixels.
const TILE: u32 = 256;

/// The pixels tile `n` along one side of a picture `size` long shows, from and
/// to; and those its image holds: one more to each side that has one, for
/// the blending at its edges when the picture is enlarged.
fn span(n: u32, size: u32) -> ((u32, u32), (u32, u32)) {
    let (from, to) = (n * TILE, ((n + 1) * TILE).min(size));
    ((from, to), (from.saturating_sub(1), (to + 1).min(size)))
}

/// `v` on a whole device pixel.
fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}
const GROUND: Color = Color::rgb(14, 14, 16);
const INK: Color = Color::rgb(226, 230, 235);
const SOFT: Color = Color::rgb(150, 156, 164);
const BUTTON: Color = Color::rgb(52, 56, 63);
const LIT: Color = Color::rgb(74, 80, 90);

/// A mouse button's evdev code.
fn code_of(b: &Button) -> u32 {
    match b {
        Button::Left => 0x110,
        Button::Right => 0x111,
        Button::Middle => 0x112,
        Button::Other(c) => *c,
    }
}

/// The timer that takes [`Viewer::word`] away.
const WORD: u64 = 1;
/// The timer that looks at the copies of files again ([`Viewer::follow_files`]).
const FILES: u64 = 2;
const FILES_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

const APP_ID: &str = "vergence-remote-viewer";

fn clip_act(act: Option<Act>, window: &mut Window) {
    match act {
        Some(Act::Offer(kinds)) => window.offer(kinds),
        Some(Act::Paste(kind)) => window.paste_as(&kind),
        None => {}
    }
}

/// Why the clipboard is not shared: the far session never said that it does.
/// An update there does not reach a session that is running.
fn older(host: &str) -> String {
    format!(
        "The session on {host} is too old to share the clipboard. Check that {host} is updated, log out there and connect again."
    )
}

pub struct Viewer {
    host: String,
    /// Its name in the title until it has said its own.
    called: String,
    /// Where another start for this computer asks for this window.
    door: Option<crate::door::Door>,
    session: Option<Session>,
    waker: Option<Waker>,
    /// The picture as tiles (columns x rows), its size in pixels.
    tiles: Vec<Arc<Image>>,
    cols: u32,
    rows: u32,
    size: (u32, u32),
    /// The view's size last asked for (the window's pixels).
    want: (u32, u32),
    /// Where the picture is in the window: its top left, and window units per pixel.
    at: (f32, f32, f32),
    /// Keys held down, released if the window loses the keyboard (no key
    /// stays down on the host).
    held: Vec<u32>,
    buttons: Vec<u32>,
    /// The title last set.
    titled: String,
    /// The window has every key (the server's own shortcuts too), until
    /// Ctrl+Alt gives the keyboard back; a click takes it again.
    captured: bool,
    /// The command that reaches the host (`ssh HOST vergence-remote`).
    command: Vec<String>,
    /// Only looking, no input sent: a view of this very session, where input
    /// would come back to this window and go out again, round and round.
    view_only: bool,
    /// What the bar was last described from: described again only when it changed.
    bar_said: Option<BarSays>,
    /// The window has the whole screen; and Ctrl+Alt gave the keyboard back
    /// with the pointer still in it, which shows the bar there.
    whole: bool,
    given_back: bool,
    /// The clipboard shared with the far computer, once there is a session.
    clip: Option<Clip>,
    /// What is on the clipboard here, for the next one to begin with.
    clip_first: Vec<String>,
    /// A word to the person over the picture, for a few seconds.
    word: Option<String>,
    /// Where the lines about files on their way are drawn, what the pointer
    /// is on of them, and the buttons pressed there, which are not sent.
    lines: carrying::Drawn,
    over: Option<Hit>,
    pressed: Vec<u32>,
    /// The timer that follows those is set.
    following: bool,
    /// The line about a session older than what is installed there was put away.
    not_now: bool,
    /// The connection is made again, after that session was logged out of.
    again: bool,
    /// The pointer is on the picture; and it shows the far one's shape itself,
    /// as the far computer was told (which leaves its own out of the picture).
    on_picture: bool,
    own_pointer: bool,
    /// The question whether to close with files on their way, and its answer.
    closing: Option<Front>,
    said: Rc<Cell<Option<Said>>>,
    /// The far computer's sound while it is heard here.
    ear: Option<Ear>,
    /// Whether it is wanted, once that is known: as last chosen for this
    /// computer, else heard from a session with no monitors (it is heard
    /// nowhere else) and left at a desk until asked for.
    sound: Option<bool>,
    /// The pointer is over the window, and the window has the keyboard: the
    /// keyboard is taken whole only while both hold.
    inside: bool,
    focused: bool,
    /// This keyboard's Caps Lock and Num Lock as last seen, and as last told
    /// the host (version 3): the host sets its own to match.
    locks_seen: Option<(bool, bool)>,
    locks_told: Option<(bool, bool)>,
}

/// What the window's bar shows, and when.
#[derive(PartialEq)]
struct BarSays {
    /// There is a session, and it takes input from here.
    live: bool,
    /// Its desk can be blanked from here, and is: None for a session with no
    /// monitors, which has no desk (and before that is known).
    desk: Option<bool>,
    host: String,
    /// Its sound is heard here; None: not to be had.
    sound: Option<bool>,
    /// The clipboard is shared; None: it cannot be.
    shared: Option<bool>,
    whole: bool,
    /// Left out in the whole screen until the pointer rests at its top.
    hidden: bool,
}

/// The bar's buttons, by id.
const LOCK: u32 = 1;
const SOUND: u32 = 2;
const CLIPBOARD: u32 = 3;
const WHOLE: u32 = 4;

fn this_host() -> String {
    let mut buf = [0u8; 256];
    unsafe extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> i32;
    }
    // SAFETY: gethostname(3) into a buffer of its length.
    if unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return "A viewer".into();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

impl Viewer {
    /// A window for a session with `host` (an SSH destination, or "localhost").
    pub fn new(host: &str) -> Viewer {
        let (size, sharp) = (crate::machines::desktop_of(host), !crate::machines::light_of(host));
        let command = vergence_remote::client::command_for(host, size, sharp);
        Viewer { door: crate::door::Door::open(host), ..Viewer::with_command(host, command) }
    }

    /// A window for a session through `command` (tests: a stand-in host).
    pub fn with_command(host: &str, command: Vec<String>) -> Viewer {
        let view_only = host == "localhost";
        Viewer {
            door: None,
            command,
            view_only,
            bar_said: None,
            whole: false,
            given_back: false,
            clip: None,
            clip_first: Vec::new(),
            word: None,
            lines: Default::default(),
            over: None,
            pressed: Vec::new(),
            following: false,
            not_now: false,
            again: false,
            on_picture: false,
            own_pointer: false,
            closing: None,
            said: Rc::default(),
            ear: None,
            sound: None,
            inside: false,
            focused: false,
            locks_seen: None,
            locks_told: None,
            host: host.to_string(),
            called: crate::machines::name_of(host),
            session: None,
            waker: None,
            tiles: Vec::new(),
            cols: 0,
            rows: 0,
            size: (0, 0),
            want: (0, 0),
            at: (0.0, 0.0, 0.0),
            held: Vec::new(),
            buttons: Vec::new(),
            titled: String::new(),
            captured: false,
        }
    }

    /// The far computer's sound begun once its picture is there, if wanted.
    /// Never this very session's: it would hear itself.
    fn follow_sound(&mut self) {
        if self.view_only || self.sound.is_some() {
            return;
        }
        let Some(alone) = self
            .session
            .as_ref()
            .and_then(|s| s.shared.lock().ok().filter(|sh| sh.state == State::Live).map(|sh| sh.no_monitors()))
        else {
            return;
        };
        let on = crate::machines::sound_of(&self.host).unwrap_or(alone);
        self.sound = Some(on);
        if on {
            self.hear();
        }
    }

    fn hear(&mut self) {
        let Some(command) = vergence_remote::ear::command_for(&self.command) else { return };
        self.ear = Some(crate::sound::listen(&command, self.wake()));
    }

    /// The clipboard's part of the session just begun. A view of this very
    /// session has none: there is one clipboard, not two.
    fn share_clipboard(&mut self) {
        let Some(s) = self.session.as_ref().filter(|_| !self.view_only) else { return };
        let send = s.sender();
        let mut clip =
            Clip::new(crate::machines::clipboard_of(&self.host), s.clips.clone(), move |m| send(ToHost::Clip(m)));
        clip.files_through(vergence_remote::files::command_for(&self.command));
        clip.focus(self.focused);
        if !self.clip_first.is_empty() {
            clip.changed(&self.clip_first);
        }
        self.clip = Some(clip);
    }

    /// What the far side said about the clipboard, and whether it is over.
    fn follow_clipboard(&mut self, window: &mut Window) {
        let (Some(s), Some(clip)) = (&self.session, &mut self.clip) else { return };
        let Ok((said, over)) = s.shared.lock().map(|mut sh| {
            // Nothing passes before the far desktop is seen here: until then
            // nobody knows that the clipboard is shared with anything.
            let seen = sh.size.0 > 0 && sh.size.1 > 0;
            (if seen { std::mem::take(&mut sh.clip) } else { Vec::new() }, matches!(sh.state, State::Ended(_)))
        }) else {
            return;
        };
        for m in said {
            clip_act(clip.hear(m), window);
        }
        if let Some(word) = clip.word() {
            self.word = Some(word.into());
            window.wake_after(WORD, std::time::Duration::from_secs(6));
        }
        if over {
            let theirs = clip.let_go();
            if theirs.is_some() {
                self.clip_first.clear();
            }
            clip_act(theirs, window);
            self.clip = None;
        }
        self.follow_files(window);
    }

    /// The lines about files on their way are drawn again while there are any.
    fn follow_files(&mut self, window: &mut Window) {
        let any = self.clip.as_mut().is_some_and(|c| c.carried.follow());
        if any && !self.following {
            self.following = true;
            window.wake_after(FILES, FILES_EVERY);
        }
    }

    /// The far computer's name: its own word, or how it was asked for.
    fn far_name(&self) -> String {
        let own = self.session.as_ref().and_then(|s| s.shared.lock().ok().map(|sh| sh.host.clone()));
        own.filter(|h| !h.is_empty()).unwrap_or_else(|| self.host.clone())
    }

    /// The line about a session older than the Vergence installed there.
    fn age_line(&self) -> Option<carrying::Line> {
        if self.not_now || self.view_only || self.size.0 == 0 {
            return None;
        }
        let log_out = self
            .session
            .as_ref()
            .and_then(|s| s.shared.lock().ok().filter(|sh| sh.state == State::Live).and_then(|sh| sh.outdated))?;
        let updated = format!("{} was updated after this session started.", self.far_name());
        Some(if log_out {
            let buttons = vec![(Hit::LogOut, "Log Out…"), (Hit::NotNow, "Not Now")];
            (format!("{updated} Log out to use the new version."), buttons)
        } else {
            (format!("{updated} The new version is used once you log out there."), vec![(Hit::NotNow, "OK")])
        })
    }

    /// The shape for the pointer here: the far one's while it is on the picture.
    fn shape(&self) -> Cursor {
        let far = self
            .session
            .as_ref()
            .filter(|_| self.own_pointer && self.on_picture && self.over.is_none())
            .and_then(|s| s.shared.lock().ok().filter(|sh| sh.state == State::Live).and_then(|sh| sh.shape));
        match far {
            None => Cursor::Default,
            Some(0) => Cursor::Hidden,
            Some(n) => Cursor::Shape(n),
        }
    }

    /// Logged out of, as asked: connected again, to a new session.
    fn connect_again(&mut self, window: &mut Window) {
        self.end(window);
        self.size = (0, 0);
        self.at = (0.0, 0.0, 0.0);
        self.tiles.clear();
        self.held.clear();
        self.buttons.clear();
        self.locks_told = None;
        self.sound = None;
        self.word = None;
        self.not_now = false;
        self.own_pointer = false;
        self.again = true;
    }

    /// Everything of the connection ended, for the window to close.
    fn end(&mut self, window: &mut Window) {
        if let Some(mut c) = self.clip.take() {
            clip_act(c.let_go(), window);
        }
        if let Some(e) = self.ear.take() {
            e.close();
        }
        if let Some(s) = self.session.take() {
            s.close();
        }
    }

    /// The far desktop as it is here, or a word on why there is none.
    fn picture(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        let mut scene = Scene::new(frame.width, frame.height);
        scene.fill(Rect::new(0.0, 0.0, frame.width, frame.height), GROUND);
        // The window's own pixels, below the bar: the view the host draws.
        let px = (
            (frame.width * frame.scale).round().max(16.0) as u32,
            ((frame.height - frame.top) * frame.scale).round().max(16.0) as u32,
        );
        if self.session.is_none() {
            // Where this window is seen from, as of now: it changes. (Looking at
            // this very session is for tests, and goes round by nature.)
            let from = (!self.view_only).then(vergence_remote::chain::option).flatten();
            let command: Vec<String> = self.command.iter().cloned().chain(from).collect();
            self.session = Some(Session::connect(&command, &this_host(), px, frame.scale, self.wake()));
            self.share_clipboard();
            self.want = px;
        } else if px != self.want {
            self.want = px;
            self.send(ToHost::Resize { width: px.0, height: px.1 });
        }
        self.take_frame();
        self.follow_sound();
        // Ended by itself: why, once.
        if let Some(ear::State::Ended(why)) = self.ear.as_ref().map(Ear::state) {
            eprintln!("vergence-remote-viewer: no more sound from {}: {why}", self.host);
            self.ear = None;
        }
        let state =
            self.session.as_ref().and_then(|s| s.shared.lock().ok().map(|sh| (sh.state.clone(), sh.notice.clone())));
        match state {
            Some((State::Ended(why), notice)) => {
                if let Some(e) = self.ear.take() {
                    e.close();
                }
                let line = notice.unwrap_or_else(|| "The connection ended".into());
                self.say(&mut scene, fonts, frame, &line, &why);
                return scene;
            }
            Some((State::Connecting, _)) if self.size.0 == 0 => {
                let line = if self.again { "Starting a new session on" } else { "Connecting to" };
                self.say(&mut scene, fonts, frame, &format!("{line} {}…", self.host), "over SSH");
                return scene;
            }
            _ => {}
        }
        if self.size.0 == 0 {
            return scene;
        }
        // The picture fitted into the window below the bar, centered: one
        // pixel to one when the host drew it at the window's size.
        let (aw, ah) = (frame.width, frame.height - frame.top);
        let k = (aw / self.size.0 as f32).min(ah / self.size.1 as f32);
        // Less than a hundredth short of the window: not enlarged, which would
        // only blur it (vergence_remote::looks_like).
        let k = if (1.0..1.01).contains(&(k * frame.scale)) { 1.0 / frame.scale } else { k };
        // On whole device pixels: a tile at a fraction of a pixel is blended
        // at its edges, and the seams show as a faint grid.
        let snap = |v: f32| snap(v, frame.scale);
        let (ox, oy) =
            (snap((aw - self.size.0 as f32 * k) / 2.0), snap(frame.top + (ah - self.size.1 as f32 * k) / 2.0));
        self.at = (ox, oy, k);
        for (i, t) in self.tiles.iter().enumerate() {
            let (tx, ty) = (i as u32 % self.cols, i as u32 / self.cols);
            let id = scene.image(t.clone());
            // Each tile's image where its pixels belong, at a fraction of a
            // pixel when enlarged, and cut at the whole device pixels it and
            // its neighbors meet at.
            let (((ax, bx), (ix, _)), ((ay, by), (iy, _))) = (span(tx, self.size.0), span(ty, self.size.1));
            let (left, right) = (snap(ox + ax as f32 * k), snap(ox + bx as f32 * k));
            let (top, bottom) = (snap(oy + ay as f32 * k), snap(oy + by as f32 * k));
            let r = Rect::new(ox + ix as f32 * k, oy + iy as f32 * k, t.width as f32 * k, t.height as f32 * k);
            scene.push_clip(Rect::new(left, top, right - left, bottom - top), 0.0);
            scene.draw_image(id, r, 1.0);
            scene.pop_clip();
        }
        scene
    }

    /// The pointer on the lines over the picture: theirs, not the far computer's,
    /// but for a drag begun there.
    fn on_lines(&mut self, input: &Input, window: &mut Window) -> bool {
        let (x, y) = match input {
            Input::PointerMoved { x, y } | Input::Button { x, y, .. } => (*x, *y),
            _ => return false,
        };
        let hit = self.lines.hit(x, y).filter(|_| self.buttons.is_empty());
        if hit != self.over {
            self.over = hit;
            window.redraw();
        }
        let Input::Button { button, pressed, .. } = input else { return hit.is_some() };
        let code = code_of(button);
        if !pressed {
            let ours = self.pressed.contains(&code);
            self.pressed.retain(|b| *b != code);
            return ours;
        }
        let Some(hit) = hit else { return false };
        self.pressed.push(code);
        if *button == Button::Left {
            match hit {
                Hit::Stop(n) => {
                    if let Some(c) = &mut self.clip {
                        c.stop_copy(n);
                    }
                }
                // Its own dialog, in the picture: the answer is given there.
                Hit::LogOut => self.send(ToHost::LogOut),
                Hit::NotNow => self.not_now = true,
                Hit::Line => {}
            }
            window.redraw();
        }
        true
    }

    fn wake(&self) -> impl Fn() + Send + 'static {
        let waker = self.waker.clone();
        move || {
            if let Some(w) = &waker {
                w.wake();
            }
        }
    }

    /// Whether the sound is heard here now (or about to be).
    fn hearing(&self) -> bool {
        self.ear.as_ref().is_some_and(|e| !matches!(e.state(), ear::State::Ended(_)))
    }

    /// The tiles a frame touched, made again from the picture.
    fn take_frame(&mut self) {
        let Some(s) = &self.session else { return };
        let Ok(mut sh) = s.shared.lock() else { return };
        if sh.size.0 == 0 || sh.size.1 == 0 {
            return;
        }
        if sh.size != self.size {
            self.size = sh.size;
            self.cols = self.size.0.div_ceil(TILE);
            self.rows = self.size.1.div_ceil(TILE);
            let blank = Arc::new(Image { width: 1, height: 1, rgba: vec![0; 4] });
            self.tiles = (0..self.cols * self.rows).map(|_| blank.clone()).collect();
            sh.dirty = vec![(0, 0, self.size.0, self.size.1)];
        }
        let dirty = std::mem::take(&mut sh.dirty);
        let mut touched = vec![false; self.tiles.len()];
        for (x, y, w, h) in dirty {
            // A pixel more all round: a tile's image holds its neighbors' edges.
            for ty in y.saturating_sub(1) / TILE..(y + h + 1).div_ceil(TILE).min(self.rows) {
                for tx in x.saturating_sub(1) / TILE..(x + w + 1).div_ceil(TILE).min(self.cols) {
                    touched[(ty * self.cols + tx) as usize] = true;
                }
            }
        }
        let stride = self.size.0 as usize * 4;
        for (i, t) in touched.iter().enumerate() {
            if !t {
                continue;
            }
            let (tx, ty) = (i as u32 % self.cols, i as u32 / self.cols);
            let ((_, (x0, x1)), (_, (y0, y1))) = (span(tx, self.size.0), span(ty, self.size.1));
            let (w, h) = (x1 - x0, y1 - y0);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in y0..y1 {
                let at = y as usize * stride + x0 as usize * 4;
                rgba.extend_from_slice(&sh.picture[at..at + w as usize * 4]);
            }
            self.tiles[i] = Arc::new(Image { width: w, height: h, rgba });
        }
    }

    /// A place in the window as a place in the view's pixels, if on the picture.
    fn to_view(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (ox, oy, k) = self.at;
        if k <= 0.0 || self.size.0 == 0 {
            return None;
        }
        let (px, py) = ((x - ox) / k, (y - oy) / k);
        (px >= 0.0 && py >= 0.0 && px < self.size.0 as f32 && py < self.size.1 as f32).then_some((px, py))
    }

    /// Input to the host; a resize always (the view follows the window).
    fn send(&self, m: ToHost) {
        let input = !matches!(m, ToHost::Resize { .. } | ToHost::Bye | ToHost::Ack { .. } | ToHost::Hello { .. });
        // (Privacy counts as input: a view of this very computer never blanks its own desk.)
        if input && self.view_only {
            return;
        }
        if let Some(s) = &self.session {
            s.send(m);
        }
    }

    fn say(&self, scene: &mut Scene, fonts: &mut Fonts, frame: &Frame, line: &str, small: &str) {
        let Some(face) = fonts.face("sans-serif", 600, false) else { return };
        let w = vergence_render::text(scene, fonts, face, 18.0, INK, Point::new(-10_000.0, -10_000.0), line);
        let y = frame.top + (frame.height - frame.top) / 2.0;
        vergence_render::text(scene, fonts, face, 18.0, INK, Point::new((frame.width - w) / 2.0, y), line);
        if let Some(face) = fonts.face("sans-serif", 400, false) {
            let w = vergence_render::text(scene, fonts, face, 13.0, SOFT, Point::new(-10_000.0, -10_000.0), small);
            vergence_render::text(scene, fonts, face, 13.0, SOFT, Point::new((frame.width - w) / 2.0, y + 28.0), small);
        }
    }
}

impl App for Viewer {
    fn title(&self) -> String {
        let host = self
            .session
            .as_ref()
            .and_then(|s| s.shared.lock().ok().map(|sh| sh.host.clone()))
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| self.called.clone());
        if self.view_only {
            format!("{host} — Vergence Remote (this computer: looking only)")
        } else if self.captured {
            format!("{host} — Vergence Remote (Ctrl+Alt gives the keyboard back)")
        } else {
            format!("{host} — Vergence Remote")
        }
    }

    fn keys_captured(&mut self, on: bool, window: &mut Window) {
        self.captured = on;
        // Taken back as the pointer left the window, it is no wish for the bar.
        self.given_back = !on && self.inside && self.focused;
        // The bar is asked for with a frame.
        window.redraw();
        // The far machine's lock keys put in step as it takes the keyboard.
        if on && let Some(l) = self.locks_seen {
            self.send(ToHost::Locks { caps: l.0, num: l.1 });
            self.locks_told = Some(l);
        }
        let title = self.title();
        if title != self.titled {
            window.set_title(&title);
            self.titled = title;
        }
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    /// Each computer's window keeps a size and place of its own, and the list
    /// of computers its own.
    fn role(&self) -> String {
        format!("session {}", self.host)
    }

    /// Not the list's window, though opened from it: a window with an opener
    /// is not put back at its last size (it may be a dialog), and the far
    /// session's screen is made at the size this one opens at.
    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { alone: true, ..Default::default() }
    }

    fn background(&self) -> Color {
        GROUND
    }

    fn waker(&mut self, waker: Waker) {
        if let Some(d) = &self.door {
            d.waker(waker.clone());
        }
        self.waker = Some(waker);
    }

    fn woken(&mut self, window: &mut Window) {
        if self.door.as_ref().is_some_and(crate::door::Door::wanted) {
            window.activate();
            // Opened again: one that has ended connects again.
            let ended = |s: &Session| s.shared.lock().is_ok_and(|sh| matches!(sh.state, State::Ended(_)));
            if self.session.as_ref().is_some_and(ended) {
                self.connect_again(window);
                self.again = false;
                window.redraw();
            }
        }
        // The host's own name, once its Welcome came, in the title.
        let title = self.title();
        if title != self.titled {
            window.set_title(&title);
            self.titled = title;
        }
        self.follow_clipboard(window);
        let left = |s: &Session| s.shared.lock().is_ok_and(|sh| sh.logged_out && matches!(sh.state, State::Ended(_)));
        if self.session.as_ref().is_some_and(left) {
            self.connect_again(window);
        }
        // Logged out of from in here: done with, as the person knows. Any other
        // end keeps the window, which says why.
        let over = |s: &Session| {
            s.shared
                .lock()
                .is_ok_and(|sh| matches!(&sh.state, State::Ended(why) if why == vergence_remote::proto::LOGGED_OUT))
        };
        if self.session.as_ref().is_some_and(over) {
            self.end(window);
            return window.close();
        }
        if self.said.take() == Some(Said::Go) {
            self.end(window);
            return window.close();
        }
        let told = |s: &Session| s.shared.lock().is_ok_and(|sh| sh.shape.is_some());
        if !self.own_pointer && !self.view_only && self.session.as_ref().is_some_and(told) {
            self.own_pointer = true;
            self.send(ToHost::OwnPointer);
        }
        window.set_cursor(self.shape());
        window.redraw();
    }

    fn timer(&mut self, id: u64, window: &mut Window) {
        if id == WORD {
            self.word = None;
            window.redraw();
        }
        if id == FILES {
            self.following = false;
            self.follow_files(window);
            window.redraw();
        }
    }

    fn clipboard(&mut self, kinds: &[String], _window: &mut Window) {
        self.clip_first = kinds.to_vec();
        if let Some(c) = &mut self.clip {
            c.changed(kinds);
        }
    }

    fn clipboard_wanted(&mut self, kind: &str, pipe: std::os::fd::OwnedFd, _window: &mut Window) {
        if let Some(c) = &mut self.clip {
            c.wanted(kind, pipe);
        }
    }

    fn clipboard_data(&mut self, kind: &str, pipe: Option<std::os::fd::OwnedFd>, window: &mut Window) {
        let wake = self.wake();
        if let Some(c) = &mut self.clip {
            c.data(kind, pipe, wake);
        }
        self.follow_files(window);
        window.redraw();
    }

    fn scene(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        let mut scene = self.picture(frame, fonts);
        // Over whatever is shown, or nothing yet: files never go unseen.
        let mut lines: Vec<carrying::Line> = self.age_line().into_iter().collect();
        lines.extend(self.clip.iter().flat_map(|c| c.carried.lines(&self.far_name())));
        let look = carrying::Look { ground: GROUND, ink: INK, button: BUTTON, lit: LIT };
        let top = snap(frame.top + 20.0, frame.scale);
        self.lines = carrying::draw(&mut scene, fonts, &lines, (frame.width, top), &look, self.over);
        if let (Some(word), Some(face)) = (&self.word, fonts.face("sans-serif", 400, false))
            && self.clip.is_some()
        {
            let w = vergence_render::text(&mut scene, fonts, face, 13.0, INK, Point::new(-10_000.0, -10_000.0), word);
            let (x, y) = (snap((frame.width - w) / 2.0, frame.scale), top + self.lines.height());
            scene.fill_rounded(Rect::new(x - 16.0, y, w + 32.0, 36.0), 18.0, GROUND);
            vergence_render::text(&mut scene, fonts, face, 13.0, INK, Point::new(x, y + 23.0), word);
        }
        scene
    }

    fn input(&mut self, input: &Input, window: &mut Window) {
        // The keyboard taken whole when the window gets it, and again at a
        // click after Ctrl+Alt gave it back (the server's shortcuts then go
        // to the far machine too; switching consoles stays here).
        // As a KVM's software does, the keyboard follows the pointer:
        // leaving the window gives it back to this computer at
        // once (its shortcuts work again), coming back in takes it again if
        // the window has the keyboard; a click takes it too.
        match input {
            _ if self.view_only => {}
            Input::Focus(on) => {
                self.focused = *on;
                if let Some(c) = &mut self.clip {
                    c.focus(*on);
                }
                if *on && self.inside {
                    window.capture_keys(true);
                }
            }
            Input::PointerLeft => {
                self.inside = false;
                if self.captured {
                    window.capture_keys(false);
                }
            }
            Input::PointerMoved { .. } if !self.inside => {
                self.inside = true;
                if self.focused && !self.captured {
                    window.capture_keys(true);
                }
            }
            Input::Button { pressed: true, .. } if !self.captured => window.capture_keys(true),
            _ => {}
        }
        match input {
            Input::PointerMoved { x, y } => self.on_picture = self.to_view(*x, *y).is_some(),
            Input::PointerLeft => self.on_picture = false,
            _ => {}
        }
        let on_lines = self.on_lines(input, window);
        window.set_cursor(self.shape());
        if on_lines {
            return;
        }
        match input {
            Input::PointerMoved { x, y } => {
                if let Some((px, py)) = self.to_view(*x, *y) {
                    self.send(ToHost::Pointer { x: px, y: py });
                }
            }
            Input::Button { button, pressed, x, y, modifiers } => {
                self.locks_seen = Some((modifiers.caps_lock, modifiers.num_lock));
                let code = code_of(button);
                if let Some((px, py)) = self.to_view(*x, *y) {
                    self.send(ToHost::Pointer { x: px, y: py });
                }
                if *pressed {
                    self.buttons.push(code);
                } else {
                    self.buttons.retain(|b| *b != code);
                }
                self.send(ToHost::Button { code, pressed: *pressed });
            }
            Input::Scroll { dx, dy, .. } => self.send(ToHost::Scroll { dx: *dx, dy: *dy }),
            // The physical key, so the host applies its own layout; repeats
            // are the host's to make. Its lock keys are put in step first if
            // they drifted (Caps Lock pressed while the keyboard was this
            // machine's), but never on Caps Lock or Num Lock themselves: those
            // go over and toggle both.
            Input::Key { code, pressed, repeat: false, modifiers, .. } if *code > 0 => {
                let locks = (modifiers.caps_lock, modifiers.num_lock);
                self.locks_seen = Some(locks);
                if *pressed && *code != 58 && *code != 69 && self.locks_told != Some(locks) {
                    self.send(ToHost::Locks { caps: locks.0, num: locks.1 });
                    self.locks_told = Some(locks);
                } else if *code == 58 || *code == 69 {
                    self.locks_told = None;
                }
                if *pressed {
                    self.held.push(*code);
                } else {
                    self.held.retain(|c| c != code);
                }
                self.send(ToHost::Key { code: *code, pressed: *pressed });
            }
            Input::Focus(false) => {
                self.pressed.clear();
                for code in std::mem::take(&mut self.held) {
                    self.send(ToHost::Key { code, pressed: false });
                }
                for code in std::mem::take(&mut self.buttons) {
                    self.send(ToHost::Button { code, pressed: false });
                }
            }
            _ => {}
        }
    }

    /// The server draws the bar, and with it the window's own button (no
    /// tabs: a row with the title and the button after it).
    fn tabs_by_server(&self) -> bool {
        true
    }

    /// The bar's own buttons: the far computer's sound heard here, or not; the
    /// clipboard shared with it, or not;
    /// the host's desk blanked (its monitors locked behind a curtain while
    /// this window goes on using it), or shown, where there is one; and the
    /// whole screen, where the bar goes away while the far computer has the keyboard.
    fn bar(&mut self) -> Option<Bar> {
        let (live, desk, host) = self
            .session
            .as_ref()
            .and_then(|s| s.shared.lock().ok())
            .map(|sh| {
                let desk = !sh.screens.is_empty() && !sh.no_monitors();
                (sh.state == State::Live, desk.then_some(sh.privacy), sh.host.clone())
            })
            .unwrap_or((false, None, String::new()));
        let now = BarSays {
            live: live && !self.view_only,
            desk,
            // The machine named, not "remote" (from the far side, this one is the
            // remote): "Lock HOST's Screen" says what happens there.
            host: if host.is_empty() { self.host.clone() } else { host },
            sound: (live && !self.view_only && self.sound.is_some()).then(|| self.hearing()),
            shared: self.clip.as_ref().filter(|_| live).and_then(Clip::shared),
            whole: self.whole,
            hidden: live && !self.given_back,
        };
        if self.bar_said.as_ref() == Some(&now) {
            return None;
        }
        let sound = if now.sound == Some(true) { "Mute" } else { "Play Sound" };
        let sound = BarButton { enabled: now.sound.is_some(), ..BarRow::label(SOUND, sound) };
        let clip = if now.shared == Some(true) { "Unshare Clipboard" } else { "Share Clipboard" };
        // (Where it cannot be shared it is not grayed out, with no reason to be
        // seen: a press says why.)
        let clip = BarButton { enabled: now.live, ..BarRow::label(CLIPBOARD, clip) };
        let mut row = BarRow::title().trail(sound).trail(clip);
        if let Some(blanked) = now.desk {
            let name = format!("{} {}'s Screen", if blanked { "Unlock" } else { "Lock" }, now.host);
            row = row.trail(BarButton { enabled: now.live, ..BarRow::label(LOCK, &name) });
        }
        if vergence_ui::bar_tools() {
            let name = if now.whole { "Leave the whole screen" } else { "Whole screen" };
            row = row.trail(BarRow::toggle(WHOLE, Icon::Fullscreen, name, now.whole));
        }
        let row = row.height(BarRow::WITH_TOOLS).hidden(now.hidden);
        self.bar_said = Some(now);
        Some(row.into_bar())
    }

    /// The server took the window out of the whole screen (its bar's own button).
    fn fullscreen(&mut self, on: bool, window: &mut Window) {
        self.whole = on;
        window.redraw();
    }

    fn bar_button(&mut self, id: u32, window: &mut Window) {
        if id == WHOLE {
            self.whole = !self.whole;
            window.set_fullscreen(self.whole);
            if self.whole && self.bar_said.as_ref().is_some_and(|b| b.hidden) {
                self.word = Some("Rest the pointer at the top of the screen for the bar".into());
                window.wake_after(WORD, std::time::Duration::from_secs(6));
            }
            return window.redraw();
        }
        if self.view_only {
            return;
        }
        if id == CLIPBOARD {
            if let Some(c) = &mut self.clip
                && let Some(on) = c.shared()
            {
                clip_act(c.share(!on), window);
                crate::machines::keep_clipboard(&self.host, !on);
                window.redraw();
            } else if self.clip.is_some() {
                let host = self.bar_said.as_ref().map_or(&self.host, |b| &b.host);
                self.word = Some(older(host));
                window.wake_after(WORD, std::time::Duration::from_secs(12));
                window.redraw();
            }
            return;
        }
        if id == SOUND {
            let on = !self.hearing();
            if let Some(e) = self.ear.take() {
                e.close();
            }
            self.sound = Some(on);
            crate::machines::keep_sound(&self.host, on);
            if on {
                self.hear();
            }
            return;
        }
        if id != LOCK {
            return;
        }
        let privacy = self.session.as_ref().and_then(|s| s.shared.lock().ok().map(|sh| sh.privacy)).unwrap_or(false);
        self.send(ToHost::Privacy { on: !privacy });
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        if self.clip.as_ref().is_none_or(|c| c.carried.going() == 0) {
            self.end(window);
            return true;
        }
        if let Some(f) = self.closing.as_ref().filter(|f| f.open()) {
            f.bring();
            return false;
        }
        let detail = format!(
            "Files are still on their way to or from {}. What has arrived whole stays, and the rest is not copied.",
            self.far_name()
        );
        let question = Ask::new(APP_ID, "Stop and close?", &detail, "Stop and Close", "Keep Going");
        self.closing = Some(question.front());
        let (said, wake) = (self.said.clone(), self.wake());
        window.open_window(vergence_widgets::window(question.answer(move |s| {
            said.set(Some(s));
            wake();
        })));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_picture_once_and_hold_their_neighbors_edges() {
        for size in [1u32, 255, 256, 257, 1080, 1920] {
            let mut at = 0;
            for n in 0..size.div_ceil(TILE) {
                let ((from, to), (held, held_to)) = span(n, size);
                assert_eq!(from, at);
                assert!(to > from && to <= size);
                assert_eq!((held, held_to), (from.max(1) - 1, (to + 1).min(size)));
                at = to;
            }
            assert_eq!(at, size);
        }
    }
}
