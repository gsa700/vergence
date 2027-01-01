//! The elevation prompt (elevation milestone 1): vdm asks, over the
//! session's standing connection, for the person to approve one named
//! action a program asked for. The server draws it as it draws the log out
//! dialog (every screen dimmed, a panel in front of everything, every key
//! and press its own while it shows) and the password as the lock does (a
//! `Secret` from the first key, no paste, PAM's conversation with vdm on
//! the elevate socket). It says what is asked, in vdm's words, and which
//! program asks, as the kernel named it to vdm. Escape or Cancel declines;
//! Enter or Allow answers. The lock, if it comes on, is in front of it.
//!
//! After the yes vdm may go on with pages of its own (vergence_dm::keys::run):
//! a recovery key to be written down is shown here and nowhere else, so no
//! program has it. The prompt is in no screenshot and no recording.
//!
//! An install from a live session (vergence_dm::install) is asked for in such
//! pages from the start: the session's password is known to everyone there, so
//! none is asked for, and nothing is shown before vdm's first page.

use crate::wake::InsertMarked;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Id, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
            },
            gles::GlesRenderer,
            utils::CommitCounter,
        },
    },
    reexports::calloop::channel::{self, Event},
    utils::{Logical, Point, Rectangle, Transform},
};
use vergence_dm::proto::{self, Service, ToVdm};
use vergence_dm::secret::{Secret, Wiping};
use vergence_scene::{Color, Point as ScenePoint, Rect as SceneRect, Scene};

use crate::{
    Server,
    decor::SceneElement,
    lock::{Heard, Page},
};

/// What vdm asked to show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ask {
    pub id: u128,
    pub what: String,
    pub who: String,
    /// vdm asks it all in pages of its own.
    pub pages: bool,
}

#[derive(Default)]
pub struct Elevate {
    pub ask: Option<Ask>,
    field: Option<Secret>,
    prompt: String,
    echo: bool,
    message: Option<(String, bool)>,
    /// What it says after the yes, in place of the question.
    page: Option<Page>,
    talk: Option<std::sync::mpsc::Sender<Option<Secret>>>,
    /// How many conversations there were: the number of the one going on.
    talks: u64,
    asked: bool,
    submit: bool,
    waiting: bool,
    pause_until: Option<Instant>,
    heard: Option<channel::Sender<Heard>>,
    /// What has the keyboard: 0 the password, 1 Cancel, 2 Allow.
    focus: u8,
    /// Cancel and Allow, as last drawn.
    buttons: [Rectangle<i32, Logical>; 2],
    dim: Option<(Id, CommitCounter)>,
    /// The desk's, and what a remote viewer sees.
    picture: [Option<(u64, MemoryRenderBuffer, i32, i32)>; 2],
    /// When it came up: keys and presses are taken only after a moment
    /// (review finding 4: typing meant for another window ran into it).
    shown_at: Option<Instant>,
    /// The window that had the keyboard, given it back when it closes.
    before: Option<crate::win::Win>,
    /// The question went away by itself. The panel stays and says so, and takes
    /// what is still being typed: a password begun for one question must reach
    /// neither the next one nor the window behind. Since when nobody types.
    over: Option<Instant>,
    /// What vdm asks meanwhile, for when that is closed.
    next: Option<Ask>,
}

impl Elevate {
    /// A page with nothing to type.
    fn only_read(&self) -> bool {
        self.page.as_ref().is_some_and(|p| p.key.is_some())
    }

    /// vdm asks in its own words by now: there is no password to try again.
    fn in_pages(&self) -> bool {
        self.page.is_some() || self.ask.as_ref().is_some_and(|a| a.pages)
    }
}

/// How long the prompt takes nothing after it comes up.
const SETTLE: Duration = Duration::from_millis(750);

/// How long a question that is over stays with no key pressed: at an empty
/// desk it must not be in a remote viewer's way for good.
const OVER: Duration = Duration::from_secs(10);

const W: f32 = 480.0;

impl Server {
    /// Whether the prompt is up (and not behind the lock).
    pub fn elevating(&self) -> bool {
        self.elevate.ask.is_some() && !self.lock.on
    }

    /// vdm's session messages for the prompt: show it, or it is over.
    pub(crate) fn elevate_from_vdm(&mut self, h: Heard) {
        match h {
            Heard::Ask { id, what, who, pages } => {
                if self.elevate.over.is_some() && self.elevate.next.is_none() {
                    self.elevate.next = Some(Ask { id, what, who, pages });
                    return;
                }
                if self.elevate.ask.is_some() {
                    // One at a time: vdm keeps it so too; a second is declined.
                    decline(id);
                    return;
                }
                if self.elevate.heard.is_none() {
                    let (tx, rx) = channel::channel::<Heard>();
                    if let Err(e) = self.loop_handle.insert_marked(rx, |event, _, st| {
                        if let Event::Msg(h) = event {
                            st.elevate_heard(h);
                        }
                    }) {
                        tracing::warn!("elevate: {e}");
                    }
                    self.elevate.heard = Some(tx);
                }
                // Not what for: it may name one of the person's saved passwords.
                tracing::info!("elevate: {who} asks");
                self.close_menu();
                self.launcher_close();
                self.session_dialog_close();
                self.card_close();
                self.drawer_close();
                // A drag under way is given up: its button's release still
                // comes through, and would drop it behind the prompt.
                self.native_drag_cancel();
                // Behind the lock nobody sees it, and a viewer behind the
                // curtain types on: at the unlock then.
                if !self.lock.on {
                    self.elevate_takes_the_keyboard();
                }
                let e = &mut self.elevate;
                e.shown_at = Some(Instant::now());
                e.focus = 0;
                e.ask = Some(Ask { id, what, who, pages });
                e.field = Secret::new();
                e.prompt = "Password".into();
                e.echo = false;
                e.message = None;
                e.page = None;
                e.talk = None;
                e.asked = false;
                e.submit = false;
                e.waiting = false;
                if pages {
                    self.elevate.waiting = self.elevate_talks();
                }
                self.redraw_all();
            }
            Heard::Withdrawn(id) if self.elevate.next.as_ref().is_some_and(|a| a.id == id) => self.elevate.next = None,
            Heard::Withdrawn(id) if self.elevate.ask.as_ref().is_some_and(|a| a.id == id) => self.elevate_over(),
            // An answer on its way says itself what became of it.
            Heard::Left if self.elevate.ask.is_some() && !self.elevate.waiting => {
                self.elevate.next = None;
                self.elevate_over();
            }
            _ => {}
        }
    }

    fn elevate_takes_the_keyboard(&mut self) {
        // No program keeps the keyboard or the pointer while it shows,
        // nor draws its own cursor over it (finding 1: a program's
        // cursor could have covered the panel's words).
        self.elevate.before = self.keyboard_window().or(self.elevate.before.take());
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, None, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        if let Some(old) = self.input.keyboard_native.take() {
            self.native_keyboard_leave(&old);
        }
        if let Some(p) = self.seat.get_pointer() {
            let pos = self.pointer_location();
            p.motion(
                self,
                None,
                &smithay::input::pointer::MotionEvent {
                    location: pos,
                    serial: smithay::utils::SERIAL_COUNTER.next_serial(),
                    time: smithay::backend::input::InputTime::now(),
                },
            );
            p.frame(self);
        }
        self.pointer_image.status = smithay::input::pointer::CursorImageStatus::default_named();
    }

    /// What was typed, and the conversation it was for, go.
    fn elevate_let_go(&mut self) {
        let e = &mut self.elevate;
        e.field = None;
        e.page = None;
        e.message = None;
        if let Some(t) = e.talk.take() {
            let _ = t.send(None);
        }
        e.picture = [None, None];
    }

    /// The question went away, and not by the person's doing.
    fn elevate_over(&mut self) {
        // Answered: nobody is typing any more. Or seen by nobody.
        if self.elevate.waiting || self.lock.on {
            return self.elevate_close();
        }
        self.elevate_let_go();
        self.elevate.over.get_or_insert_with(Instant::now);
        self.elevate.focus = 2;
        self.redraw_all();
    }

    /// The screen locks: what is half typed goes, and the prompt too if vdm
    /// has nothing to do with it any more.
    pub(crate) fn elevate_locks(&mut self) {
        if self.elevate.over.is_some() {
            return self.elevate_close();
        }
        if let Some(f) = self.elevate.field.as_mut() {
            f.clear();
        }
        self.elevate.picture = [None, None];
    }

    /// And unlocks: a prompt behind the lock comes up anew.
    pub(crate) fn elevate_unlocks(&mut self) {
        self.elevate.shown_at = Some(Instant::now());
        if self.elevate.ask.is_some() {
            self.elevate_takes_the_keyboard();
        }
    }

    fn elevate_close(&mut self) {
        self.elevate_let_go();
        let e = &mut self.elevate;
        e.ask = None;
        e.over = None;
        let next = e.next.take();
        // The keyboard back where it was.
        if let Some(w) = self.elevate.before.take().filter(smithay::utils::IsAlive::alive) {
            if !self.lock.on {
                self.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
            } else if self.lock.before.is_none() {
                // At the unlock.
                self.lock.before = Some(w);
            }
        }
        self.redraw_all();
        if let Some(Ask { id, what, who, pages }) = next {
            self.elevate_from_vdm(Heard::Ask { id, what, who, pages });
        }
    }

    /// Still settling: it takes no key or press yet.
    fn elevate_settling(&self) -> bool {
        self.elevate.shown_at.is_some_and(|t| t.elapsed() < SETTLE)
    }

    fn elevate_decline(&mut self) {
        if let Some(a) = self.elevate.ask.as_ref() {
            tracing::info!("elevate: declined");
            decline(a.id);
        }
        self.elevate_close();
    }

    fn elevate_pause_left(&self) -> u64 {
        self.elevate.pause_until.map_or(0, |u| {
            let left = u.saturating_duration_since(Instant::now());
            left.as_secs() + u64::from(left.subsec_nanos() > 0)
        })
    }

    /// A key while it shows: typed into the field, Backspace, Escape
    /// (declines), Enter (answers).
    pub fn elevate_key(&mut self, sym: u32, typed: Option<char>, pressed: bool) {
        use xkbcommon::xkb::keysyms as k;
        if self.elevate.over.is_some() {
            // Enter is what ends a password: the last of it is taken here too.
            if pressed && matches!(sym, k::KEY_Escape | k::KEY_Return | k::KEY_KP_Enter) {
                return self.elevate_close();
            }
            self.elevate.over = Some(Instant::now());
            return;
        }
        if !pressed || self.elevate_settling() {
            return;
        }
        match sym {
            k::KEY_Escape => return self.elevate_decline(),
            // Tab goes round the password, Cancel and Allow; Enter (and
            // Space on a button) does the one with the keyboard. In the
            // password Enter allows, as in any password field.
            k::KEY_Tab | k::KEY_ISO_Left_Tab if self.elevate.only_read() => {
                self.elevate.focus = 3 - self.elevate.focus;
            }
            k::KEY_Tab => self.elevate.focus = (self.elevate.focus + 1) % 3,
            k::KEY_ISO_Left_Tab => self.elevate.focus = (self.elevate.focus + 2) % 3,
            k::KEY_Left | k::KEY_Right | k::KEY_KP_Left | k::KEY_KP_Right if self.elevate.focus != 0 => {
                self.elevate.focus = 3 - self.elevate.focus;
            }
            k::KEY_Return | k::KEY_KP_Enter | k::KEY_space if self.elevate.focus == 1 => {
                return self.elevate_decline();
            }
            k::KEY_space if self.elevate.focus == 2 => self.elevate_submit(),
            k::KEY_Return | k::KEY_KP_Enter => self.elevate_submit(),
            _ if self.elevate_pause_left() > 0 || self.elevate.only_read() => {}
            k::KEY_BackSpace => {
                if let Some(f) = self.elevate.field.as_mut() {
                    f.pop_char();
                }
            }
            _ => {
                // What is typed is the password's, wherever the keyboard was.
                if let Some(c) = typed.filter(|c| !c.is_control())
                    && let Some(f) = self.elevate.field.as_mut()
                {
                    self.elevate.focus = 0;
                    let mut b = [0u8; 4];
                    f.push_str(c.encode_utf8(&mut b));
                }
            }
        }
        self.redraw_all();
    }

    /// A press: Cancel or Allow; elsewhere nothing.
    pub fn elevate_press(&mut self, at: Point<f64, Logical>) {
        if self.elevate.over.is_some() {
            if self.elevate.buttons[1].to_f64().contains(at) {
                self.elevate_close();
            }
            return;
        }
        if self.elevate_settling() {
            return;
        }
        if self.elevate.buttons[0].to_f64().contains(at) {
            return self.elevate_decline();
        }
        if self.elevate.buttons[1].to_f64().contains(at) {
            self.elevate_submit();
            self.redraw_all();
        }
    }

    fn elevate_submit(&mut self) {
        if self.elevate_pause_left() > 0 || self.elevate.waiting {
            return;
        }
        // A page has its question already: nothing typed is no answer to it.
        let e = &self.elevate;
        if e.page.as_ref().is_some_and(|p| !p.empty) && !e.only_read() && e.field.as_ref().is_none_or(Secret::is_empty)
        {
            return;
        }
        if self.elevate.talk.is_none() && !self.elevate_talks() {
            return;
        }
        self.elevate.submit = true;
        self.elevate_answer();
    }

    /// The conversation with vdm begun; false when it could not be.
    fn elevate_talks(&mut self) -> bool {
        let (Some(a), Some(heard)) = (self.elevate.ask.clone(), self.elevate.heard.clone()) else { return false };
        let (tx, rx) = std::sync::mpsc::channel();
        self.elevate.talk = Some(tx);
        self.elevate.talks += 1;
        let number = self.elevate.talks;
        let first = vec![ToVdm::Hello { version: proto::VERSION, service: Service::Elevate }, ToVdm::Answering(a.id)];
        let begun = std::thread::Builder::new()
            .name("elevate".into())
            .spawn(move || crate::lock::converse(number, heard, rx, vergence_dm::paths::ELEVATE_SOCKET, first));
        if let Err(e) = begun {
            tracing::warn!("elevate: {e}");
            self.elevate.talk = None;
            return false;
        }
        true
    }

    fn elevate_answer(&mut self) {
        let e = &mut self.elevate;
        if !e.asked || !e.submit {
            return;
        }
        let Some(t) = e.talk.as_ref() else { return };
        let Some(answer) = std::mem::replace(&mut e.field, Secret::new()) else { return };
        if t.send(Some(answer)).is_ok() {
            e.asked = false;
            e.submit = false;
            e.waiting = true;
            e.message = None;
        }
    }

    fn elevate_heard(&mut self, h: Heard) {
        // Of the conversation going on alone: an answer to one given up is not
        // this prompt's.
        let Heard::Said(number, h) = h else { return };
        if self.elevate.ask.is_none() || self.elevate.talk.is_none() || number != self.elevate.talks {
            return;
        }
        match *h {
            Heard::Prompt { echo, text } => {
                let e = &mut self.elevate;
                e.prompt = text.trim().trim_end_matches(':').to_string();
                e.echo = echo;
                e.waiting = false;
                e.asked = true;
                self.elevate_answer();
            }
            Heard::Page(page) => {
                let e = &mut self.elevate;
                e.echo = page.echo;
                e.field = Secret::new();
                e.message = None;
                e.submit = false;
                e.waiting = false;
                e.asked = true;
                e.focus = 0;
                if page.key.is_some() {
                    // The Enter of the page before must not take the key away.
                    e.focus = 2;
                    e.shown_at = Some(Instant::now());
                } else if e.page.is_none() && e.ask.as_ref().is_some_and(|a| a.pages) {
                    // The first of it that is seen.
                    e.shown_at = Some(Instant::now());
                }
                e.page = Some(page);
            }
            Heard::Info(t) => self.elevate.message = Some((t, false)),
            Heard::Error(t) => self.elevate.message = Some((t, true)),
            Heard::Done { ok: true, .. } => {
                tracing::info!("elevate: allowed");
                return self.elevate_close();
            }
            // Nothing to try again: vdm says why to who asked.
            Heard::Done { ok: false, .. } if self.elevate.in_pages() => {
                self.elevate.waiting = false;
                return self.elevate_over();
            }
            Heard::Done { ok: false, wait } => {
                let e = &mut self.elevate;
                e.talk = None;
                e.waiting = false;
                e.asked = false;
                e.prompt = "Password".into();
                e.echo = false;
                if let Some(f) = e.field.as_mut() {
                    f.clear();
                }
                if wait > 0 {
                    e.pause_until = Some(Instant::now() + Duration::from_secs(wait as u64));
                }
                e.message = Some(("That was not right. Try again.".into(), true));
            }
            Heard::Gone(why) => {
                tracing::warn!("elevate: {why}");
                // vdm, which would say when it is over, may be gone: a recovery
                // key must not stay on the screen.
                if self.elevate.in_pages() {
                    self.elevate.waiting = false;
                    return self.elevate_over();
                }
                let e = &mut self.elevate;
                e.talk = None;
                e.waiting = false;
                e.message = Some(("vdm could not be reached".into(), true));
            }
            Heard::Idle => {
                let e = &mut self.elevate;
                e.talk = None;
                e.waiting = false;
                e.asked = false;
            }
            _ => {}
        }
        self.redraw_all();
    }

    /// `vctl prompt`: the prompt without vdm, for tests. What it is now is said.
    pub fn elevate_test(&mut self, words: &[&str]) -> String {
        let id = |w: &str| w.parse::<u128>().unwrap_or(0);
        match words {
            ["ask", n, what @ ..] => {
                self.elevate_from_vdm(Heard::Ask { id: id(n), what: what.join(" "), who: "Test".into(), pages: false });
            }
            ["left"] => self.elevate_from_vdm(Heard::Left),
            ["withdraw", n] => self.elevate_from_vdm(Heard::Withdrawn(id(n))),
            ["key", key] if self.elevate.ask.is_some() => {
                self.elevate.page = Some(Page {
                    title: "Write down your recovery key".into(),
                    words: "Keep it on paper.".into(),
                    label: String::new(),
                    key: proto::ShownKey::new(key.as_bytes()),
                    echo: false,
                    empty: false,
                });
                self.redraw_all();
            }
            _ => {}
        }
        let e = &self.elevate;
        let what = match &e.ask {
            None => "none".into(),
            Some(a) if e.over.is_some() => format!("over {}", a.id),
            Some(a) => format!("asks {}", a.id),
        };
        format!("{what}, {} typed, {} waits", e.field.as_ref().map_or(0, |f| f.chars()), e.next.is_some() as u8)
    }

    /// Once a second (settings.rs): the pause counting down.
    pub fn elevate_tick(&mut self) {
        if self.elevate.over.is_some_and(|t| t.elapsed() >= OVER) {
            return self.elevate_close();
        }
        if self.elevate.ask.is_some() && self.elevate.pause_until.is_some() {
            if self.elevate_pause_left() == 0 {
                self.elevate.pause_until = None;
                self.elevate.message = None;
            }
            self.redraw_all();
        }
    }

    /// In front of everything on a screen: the panel (on the pointer's
    /// screen), then the dimming over the whole of it.
    pub fn elevate_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Vec<SceneElement> {
        let mut elements = Vec::new();
        if out.to_f64().contains(self.pointer_location())
            && let Some(e) = self.elevate_panel(renderer, out, scale)
        {
            elements.push(e);
        }
        let (id, commit) = self.elevate.dim.get_or_insert_with(|| (Id::new(), CommitCounter::default())).clone();
        let phys =
            Rectangle::<i32, smithay::utils::Physical>::from_size(out.size.to_f64().to_physical(scale).to_i32_round());
        elements.push(SceneElement::Solid(SolidColorRenderElement::new(
            id,
            phys,
            commit,
            [0.0, 0.0, 0.0, 0.5],
            Kind::Unspecified,
        )));
        elements
    }

    fn elevate_panel(
        &mut self,
        renderer: &mut GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<SceneElement> {
        let light = self.light_style();
        let accent = self.accent();
        let paused = if self.elevate.over.is_some() { 0 } else { self.elevate_pause_left() };
        let accent = [accent.r, accent.g, accent.b];
        // A recovery key is for the person at the desk, not for whoever looks
        // on from another computer; nor is what is typed of it.
        let far = self.remote.drawing;
        let e = &self.elevate;
        let hidden = far && e.only_read();
        let ask = e.ask.as_ref()?;
        // Only dimmed until vdm's first page is here.
        if ask.pages && e.page.is_none() && e.over.is_none() {
            return None;
        }
        let (title, what, label) = match &e.page {
            _ if e.over.is_some() => (
                "This question is over".into(),
                format!("What {} asked went away by itself. Nothing you type now goes anywhere.", ask.who),
                String::new(),
            ),
            Some(p) if hidden => {
                (p.title.clone(), "It is shown on the computer's own screen only.".into(), String::new())
            }
            Some(p) => (p.title.clone(), p.words.clone(), p.label.clone()),
            None => (
                format!("{} asks for permission", ask.who),
                ask.what.clone(),
                format!("{}, to allow it", if e.prompt.is_empty() { "Password" } else { &e.prompt }),
            ),
        };
        let drawn = Drawn {
            title,
            what,
            label,
            recovery: e.page.as_ref().and_then(|p| p.key.clone()).filter(|_| !far),
            yes: match () {
                () if e.over.is_some() => "Close",
                () if e.page.is_some() => "Continue",
                () => "Allow",
            },
            over: e.over.is_some() || hidden,
            dots: e.field.as_ref().map_or(0, |f| f.chars()),
            shown: e.field.as_ref().filter(|_| e.echo && !far).map(|f| Wiping(f.as_bytes().to_vec())),
            message: e.message.clone(),
            waiting: e.waiting,
            paused,
            focus: e.focus,
            light,
            accent,
        };
        let mut hsh = std::collections::hash_map::DefaultHasher::new();
        (&drawn, scale.to_bits()).hash(&mut hsh);
        let key = hsh.finish();
        if self.elevate.picture[far as usize].as_ref().map(|(k, ..)| *k) != Some(key) {
            let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
            let scene = drawn.scene(fonts)?;
            let h = scene.height;
            let p = vergence_render::Cpu::new().render(&scene, fonts, scale as f32, Color::rgba(0, 0, 0, 0)).ok()?;
            let buffer = MemoryRenderBuffer::from_slice(
                &p.data,
                Fourcc::Abgr8888,
                (p.width as i32, p.height as i32),
                1,
                Transform::Normal,
                None,
            );
            self.elevate.picture[far as usize] = Some((key, buffer, W as i32, h as i32));
        }
        let (_, _, wi, hi) = self.elevate.picture[far as usize].as_ref()?;
        let (wi, hi) = (*wi, *hi);
        let at = (out.loc.x + (out.size.w - wi) / 2, out.loc.y + (out.size.h - hi) / 2);
        let (bw, bh, gap, pad) = (104, 32, 10, 22);
        let row_y = at.1 + hi - pad - bh;
        // Pressed at the desk only, where the panel may have another height.
        if !far {
            self.elevate.buttons = [
                Rectangle::new((at.0 + wi - pad - 2 * bw - gap, row_y).into(), (bw, bh).into()),
                Rectangle::new((at.0 + wi - pad - bw, row_y).into(), (bw, bh).into()),
            ];
        }
        let area: Rectangle<i32, Logical> = Rectangle::new(at.into(), (wi, hi).into());
        let a = (area.loc - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        let b = (area.loc + area.size.to_point() - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        let src = Rectangle::<f64, Logical>::from_size(((b.x - a.x) as f64, (b.y - a.y) as f64).into());
        let buffer = &self.elevate.picture[far as usize].as_ref()?.1;
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            a.to_f64(),
            buffer,
            None,
            Some(src),
            Some(area.size),
            Kind::Unspecified,
        )
        .ok()
        .map(SceneElement::Memory)
    }
}

/// Words in lines that fit. One longer than a line is broken: a name's end has
/// to be seen, or it could pass for another's.
fn wrapped(words: &str, mut fits: impl FnMut(&str) -> bool) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in words.split_whitespace() {
        if let Some(l) = lines.last_mut() {
            let longer = format!("{l} {word}");
            if fits(&longer) {
                *l = longer;
                continue;
            }
        }
        let mut line = String::new();
        for c in word.chars() {
            line.push(c);
            if line.chars().nth(1).is_some() && !fits(&line) {
                line.pop();
                lines.push(std::mem::replace(&mut line, c.to_string()));
            }
        }
        lines.push(line);
    }
    lines
}

/// What the panel shows, whole: the same again needs no new picture.
#[derive(Hash)]
struct Drawn {
    title: String,
    what: String,
    label: String,
    /// The recovery key, in the field's place.
    recovery: Option<proto::ShownKey>,
    yes: &'static str,
    /// Nothing to type, and one button.
    over: bool,
    /// What is typed: how much of it, or itself where that is wanted (a
    /// recovery key, from its paper). Our copy is wiped; the picture of it goes
    /// with the prompt.
    dots: usize,
    shown: Option<Wiping>,
    message: Option<(String, bool)>,
    waiting: bool,
    paused: u64,
    focus: u8,
    light: bool,
    accent: [u8; 3],
}

impl Drawn {
    fn accent(&self) -> Color {
        let [r, g, b] = self.accent;
        Color::rgb(r, g, b)
    }

    fn scene(&self, fonts: &mut vergence_text::Fonts) -> Option<Scene> {
        let Drawn { title, what, label, recovery, yes, dots, shown, message, .. } = self;
        let (waiting, paused, focus, light, dots) = (self.waiting, self.paused, self.focus, self.light, *dots);
        let s = vergence_look::shelf_look(light);
        let ink = |c: vergence_look::Rgb| Color::rgb(c.0, c.1, c.2);
        let face = fonts.face("sans-serif", 400, false)?;
        let bold = fonts.face("sans-serif", 600, false).unwrap_or(face);
        // What is asked, wrapped to the panel.
        let pad = 22.0f32;
        let lines = wrapped(what, |t| fonts.layout(face, 13.5, t).1 <= W - 2.0 * pad);
        let what_top = 58.0f32;
        let field_top = what_top + lines.len() as f32 * 19.0 + 30.0;
        // The key takes the field's place, in two lines.
        let h = field_top
            + match () {
                () if self.over => 34.0,
                () if recovery.is_some() => 134.0,
                () => 120.0,
            };
        let mut scene = Scene::new(W, h);
        scene.fill_rounded(SceneRect::new(0.0, 0.0, W, h), vergence_look::RADIUS * 2.0, ink(s.menu));
        scene.stroke(SceneRect::new(0.0, 0.0, W, h), vergence_look::RADIUS * 2.0, vergence_look::EDGE, ink(s.edge));
        let m = fonts.metrics(bold, 16.0);
        vergence_render::text(
            &mut scene,
            fonts,
            bold,
            16.0,
            ink(s.menu_ink),
            ScenePoint::new(pad, (22.0 + m.ascent).round()),
            title,
        );
        let m = fonts.metrics(face, 13.5);
        for (i, l) in lines.iter().enumerate() {
            vergence_render::text(
                &mut scene,
                fonts,
                face,
                13.5,
                ink(s.menu_ink),
                ScenePoint::new(pad, (what_top + i as f32 * 19.0 + m.ascent).round()),
                l,
            );
        }
        if let Some(key) = recovery {
            // Letters of one width, in two lines: six groups of letters, or the
            // eight of digits an encrypted disk's has.
            let mono = fonts.face("monospace", 400, false).unwrap_or(face);
            let groups: Vec<&str> = key.text().split('-').collect();
            let m = fonts.metrics(mono, 20.0);
            for (i, row) in groups.chunks(groups.len().div_ceil(2)).enumerate() {
                let row = row.join("-");
                let w = fonts.layout(mono, 20.0, &row).1;
                let y = field_top - 12.0 + i as f32 * 33.0 + m.ascent;
                let at = ScenePoint::new(((W - w) / 2.0).round(), y.round());
                vergence_render::text(&mut scene, fonts, mono, 20.0, ink(s.menu_ink), at, &row);
            }
        } else if !self.over {
            let m = fonts.metrics(face, 12.0);
            vergence_render::text(
                &mut scene,
                fonts,
                face,
                12.0,
                ink(s.menu_ink_off),
                ScenePoint::new(pad, (field_top - 18.0 + m.ascent).round()),
                &format!("{label}:"),
            );
            let field = SceneRect::new(pad, field_top, W - 2.0 * pad, 32.0);
            scene.fill_rounded(
                field,
                vergence_look::RADIUS,
                if paused > 0 { Color::rgba(s.field.0, s.field.1, s.field.2, 110) } else { ink(s.field) },
            );
            scene.stroke(
                field,
                vergence_look::RADIUS,
                vergence_look::EDGE,
                if paused > 0 || focus != 0 { ink(s.edge) } else { self.accent() },
            );
            match shown {
                Some(t) => {
                    let mut t = std::str::from_utf8(t).unwrap_or_default();
                    // Its end, where there is not room for all of it.
                    while fonts.layout(face, 14.0, t).1 > field.w - 24.0 {
                        t = t.char_indices().nth(1).map_or("", |(i, _)| &t[i..]);
                    }
                    let m = fonts.metrics(face, 14.0);
                    vergence_render::text(
                        &mut scene,
                        fonts,
                        face,
                        14.0,
                        ink(s.menu_ink),
                        ScenePoint::new(
                            field.x + 12.0,
                            (field.y + (field.h - m.ascent - m.descent) / 2.0 + m.ascent).round(),
                        ),
                        t,
                    );
                }
                None => {
                    for i in 0..dots.min(28) {
                        scene.fill_rounded(
                            SceneRect::new(field.x + 14.0 + i as f32 * 12.0, field.y + field.h / 2.0 - 4.0, 8.0, 8.0),
                            4.0,
                            ink(s.menu_ink),
                        );
                    }
                }
            }
        }
        let (msg, bad) = match (message, waiting) {
            _ if paused > 0 => (format!("Try again in {paused} s"), true),
            (_, true) => ("Checking…".to_string(), false),
            (Some((m, bad)), _) => (m.clone(), *bad),
            (None, _) => (String::new(), false),
        };
        let m = fonts.metrics(face, 12.0);
        vergence_render::text(
            &mut scene,
            fonts,
            face,
            12.0,
            if bad { Color::rgb(0xd9, 0x3f, 0x3f) } else { ink(s.menu_ink_off) },
            ScenePoint::new(pad, (h - 76.0 + m.ascent).round()),
            &msg,
        );
        // Cancel and Allow, Allow the default (Enter), at the bottom right.
        let (bw, bh, gap) = (104.0f32, 32.0f32, 10.0f32);
        let row_y = h - pad - bh;
        for (i, label) in ["Cancel", *yes].iter().enumerate().skip(self.over.into()) {
            let r = SceneRect::new(W - pad - 2.0 * bw - gap + i as f32 * (bw + gap), row_y, bw, bh);
            let (ground, text) =
                if i == 1 { (self.accent(), Color::rgb(0xff, 0xff, 0xff)) } else { (ink(s.tile), ink(s.tile_ink)) };
            scene.fill_rounded(r, vergence_look::RADIUS, ground);
            if focus as usize == i + 1 {
                scene.stroke(
                    SceneRect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0),
                    vergence_look::RADIUS + 2.0,
                    2.0,
                    ink(s.menu_ink),
                );
            }
            let lw = fonts.layout(face, 13.5, label).1;
            let lm = fonts.metrics(face, 13.5);
            vergence_render::text(
                &mut scene,
                fonts,
                face,
                13.5,
                text,
                ScenePoint::new(
                    (r.x + (r.w - lw) / 2.0).round(),
                    (r.y + (r.h - lm.ascent - lm.descent) / 2.0 + lm.ascent).round(),
                ),
                label,
            );
        }
        Some(scene)
    }
}

/// Tell vdm the person said no to prompt `id` (in a thread: vdm answers nothing).
fn decline(id: u128) {
    let _ = std::thread::Builder::new().name("elevate-no".into()).spawn(move || {
        if let Ok(mut s) = std::os::unix::net::UnixStream::connect(vergence_dm::paths::ELEVATE_SOCKET) {
            let _ = proto::send_to_vdm(&mut s, &ToVdm::Hello { version: proto::VERSION, service: Service::Elevate });
            let _ = proto::send_to_vdm(&mut s, &ToVdm::Decline(id));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, what: &str, label: &str) -> Drawn {
        Drawn {
            title: title.into(),
            what: what.into(),
            label: label.into(),
            recovery: None,
            yes: "Continue",
            over: false,
            dots: 0,
            shown: None,
            message: None,
            waiting: false,
            paused: 0,
            focus: 0,
            light: false,
            accent: [0x3d, 0x7e, 0xff],
        }
    }

    #[test]
    fn long_words_are_broken() {
        let fits = |t: &str| t.chars().count() <= 6;
        assert_eq!(wrapped("a bc defghijklmnop q", fits), ["a bc", "defghi", "jklmno", "p q"]);
        assert_eq!(wrapped("ab", |_| false), ["a", "b"]);
        assert!(wrapped(" ", fits).is_empty());
    }

    /// Every page has its room. The prompt is in no screenshot, so this is
    /// where to see it: VERGENCE_PICTURES names a folder for the pictures.
    #[test]
    fn pages_drawn() {
        let mut fonts = vergence_text::Fonts::system();
        let words = "Keep it on paper, away from this computer. It opens your passwords without your login password. \
                     It is shown only now, and nobody can find it for you later. Next, you type it once, so a slip of \
                     the pen shows now.";
        let key = "K7QMX-2XWP4-9RTDC-H4VN8-C6JYW-3GKSA";
        let ask = Drawn {
            yes: "Allow",
            dots: 9,
            ..page("Passwords asks for permission", "Show the password of “Example Shop”", "Password, to allow it")
        };
        let mut write = page("Write down your recovery key", words, "");
        write.recovery = proto::ShownKey::new(key.as_bytes());
        write.focus = 2;
        assert!(write.recovery.is_some());
        let mut back = page("Type your recovery key", "From the paper.", "Recovery key");
        back.shown = Some(Wiping(key.into()));
        let digits = "123456-789012-345678-901234-567890-123456-789012-345678";
        let mut disk = page("Write down your recovery key", words, "");
        (disk.recovery, disk.focus) = (proto::ShownKey::new(digits.as_bytes()), 2);
        assert!(disk.recovery.is_some());
        let mut typed = page("Type your recovery key", "From the paper.", "Recovery key");
        typed.shown = Some(Wiping(digits.into()));
        let mut over = page(
            "This question is over",
            "What Passwords asked went away by itself. Nothing you type now goes anywhere.",
            "",
        );
        (over.over, over.yes, over.focus) = (true, "Close", 2);
        for (name, mut p) in
            [("ask", ask), ("write", write), ("back", back), ("disk", disk), ("typed", typed), ("over", over)]
        {
            for light in [false, true] {
                p.light = light;
                let Some(scene) = p.scene(&mut fonts) else { return eprintln!("no fonts here: not drawn") };
                let picture =
                    vergence_render::Cpu::new().render(&scene, &mut fonts, 2.0, Color::rgba(0, 0, 0, 0)).unwrap();
                assert_eq!((picture.width, picture.height), (2 * W as u32, (2.0 * scene.height) as u32));
                if let Some(to) = std::env::var_os("VERGENCE_PICTURES") {
                    let name = format!("elevate-{name}-{}.png", if light { "light" } else { "dark" });
                    let file = std::fs::File::create(std::path::Path::new(&to).join(name)).unwrap();
                    let mut enc = png::Encoder::new(file, picture.width, picture.height);
                    enc.set_color(png::ColorType::Rgba);
                    enc.write_header().unwrap().write_image_data(&picture.data).unwrap();
                }
            }
        }
    }
}
