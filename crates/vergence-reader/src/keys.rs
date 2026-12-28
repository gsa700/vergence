//! Reader's keys and the wheel: the shortcuts (`on_input`) and the pages
//! scrolled, turned and zoomed (`pdf_input`). The window itself is in
//! main.rs.

use vergence_ui::GesturePhase;
use vergence_widgets::{Input, Program, Window, motion};

use crate::{Content, Glides, Msg, Side, Viewer, cmd, pdf};

impl Viewer {
    /// The wheel, a pinch and keys: the wheel scrolls (Ctrl: zooms about the
    /// pointer); a trackpad's pinch zooms about its center; arrows, Page Up/Down and Space scroll; Home and End go to
    /// the first and last page; Left and Right go a page when it fits whole.
    fn pdf_input(&mut self, input: &Input, window: &mut Window) -> bool {
        let r = self.area.get();
        let ctrl = self.ctrl;
        if let Input::Hand { held } = input {
            self.hand_held = *held;
            window.redraw();
            return true;
        }
        if self.pdf_mut().is_none() {
            return false;
        }
        match input {
            Input::Scroll { x, y, dx, dy, wheel } => {
                let smooth = *wheel && !ctrl && motion::smooth_scrolling(&self.desktop);
                // As far as in every scroll area.
                let (over, down) = (vergence_widgets::scrolled(*dx, *wheel), vergence_widgets::scrolled(*dy, *wheel));
                let tr = self.thumb_area.get();
                if self.sidebar
                    && self.side == Side::Pages
                    && *x >= tr.x
                    && *x <= tr.x + tr.w
                    && *y >= tr.y
                    && *y <= tr.y + tr.h
                {
                    if smooth {
                        self.glide_by(Glides::Thumbs, 0.0, down);
                        window.redraw();
                        return true;
                    }
                    let Some(d) = self.pdf_mut() else { return false };
                    d.thumb_top += down;
                    d.clamp_thumbs(tr);
                    window.redraw();
                    return true;
                }
                let Some(d) = self.pdf_mut() else { return false };
                if *x < r.x || *x > r.x + r.w || *y < r.y || *y > r.y + r.h {
                    return false;
                }
                if ctrl {
                    let z = d.zoom(r);
                    let k = 1.0015f32.powf(-dy.clamp(-200.0, 200.0) * 10.0);
                    d.set_mode(pdf::Mode::Zoom(z * k), Some(*y), r);
                } else if !smooth {
                    d.scroll(down, over, r);
                } else if d.scroll_on(down, r) {
                    self.glide.stop();
                } else {
                    self.glide_by(Glides::Pages, over, down);
                }
            }
            // Free, as Ctrl and the wheel: by the fingers' spread since the
            // last step, about the pinch's center. One begun off the pages
            // (the sidebar, the bar) zooms nothing.
            Input::Pinch { x, y, scale, phase, .. } => {
                let inside = *x >= r.x && *x <= r.x + r.w && *y >= r.y && *y <= r.y + r.h;
                match phase {
                    GesturePhase::Begin if inside => self.pinch = Some(*scale),
                    GesturePhase::Update => {
                        let Some(last) = self.pinch.filter(|l| *l > 0.0 && *scale > 0.0) else { return false };
                        self.pinch = Some(*scale);
                        let Some(d) = self.pdf_mut() else { return false };
                        let z = d.zoom(r);
                        d.set_mode(pdf::Mode::Zoom(z * scale / last), Some(*y), r);
                    }
                    _ => return self.pinch.take().is_some(),
                }
            }
            Input::Key { sym, pressed: true, modifiers: m, text, .. } if !m.ctrl && !m.alt => {
                if text.as_deref() == Some("s") {
                    self.sidebar = !self.sidebar;
                    window.redraw();
                    return true;
                }
                if let Some(c) = match text.as_deref() {
                    Some("t") => Some(cmd::TOOL_TEXT),
                    Some("h") => Some(cmd::TOOL_HAND),
                    _ => None,
                } {
                    self.run(c, window);
                    return true;
                }
                if text.as_deref() == Some("n") {
                    self.pdf_run(cmd::NIGHT);
                    window.redraw();
                    return true;
                }
                let Some(d) = self.pdf_mut() else { return false };
                const LEFT: u32 = 0xff51;
                const UP: u32 = 0xff52;
                const RIGHT: u32 = 0xff53;
                const DOWN: u32 = 0xff54;
                const PAGE_UP: u32 = 0xff55;
                const PAGE_DOWN: u32 = 0xff56;
                const HOME: u32 = 0xff50;
                const END: u32 = 0xff57;
                let screen = r.h - 2.0 * pdf::MARGIN - 40.0;
                let command = match (*sym, text.as_deref().unwrap_or("")) {
                    (UP, _) => {
                        d.scroll(-48.0, 0.0, r);
                        None
                    }
                    (DOWN, _) => {
                        d.scroll(48.0, 0.0, r);
                        None
                    }
                    (PAGE_UP, _) => {
                        d.scroll(-screen, 0.0, r);
                        None
                    }
                    (PAGE_DOWN, _) => {
                        d.scroll(screen, 0.0, r);
                        None
                    }
                    (0x20, _) => {
                        d.scroll(if m.shift { -screen } else { screen }, 0.0, r);
                        None
                    }
                    (HOME, _) => {
                        d.go_to(0, r);
                        None
                    }
                    (END, _) => {
                        let last = d.pages.len() - 1;
                        d.go_to(last, r);
                        None
                    }
                    (LEFT | RIGHT, _) if d.page_fits(r) => {
                        let c = d.current(r);
                        d.go_to(if *sym == LEFT { c.saturating_sub(1) } else { c + 1 }, r);
                        None
                    }
                    (LEFT, _) => {
                        d.scroll(0.0, 48.0, r);
                        None
                    }
                    (RIGHT, _) => {
                        d.scroll(0.0, -48.0, r);
                        None
                    }
                    (_, "+" | "=") => Some(cmd::ZOOM_IN),
                    (_, "-") => Some(cmd::ZOOM_OUT),
                    (_, "0") => Some(cmd::FIT),
                    (_, "1") => Some(cmd::ACTUAL),
                    (_, "w" | "W") => Some(cmd::FIT_PAGE),
                    // R turns right and Shift+R left, as Close-Up's.
                    (_, "r") => Some(cmd::TURN_RIGHT),
                    (_, "R") => Some(cmd::TURN_LEFT),
                    _ => return false,
                };
                if let Some(c) = command {
                    self.pdf_run(c);
                }
            }
            _ => return false,
        }
        self.follow_thumb();
        window.redraw();
        true
    }

    /// A notch for `what` to glide by. One for the other place, or another
    /// document, starts anew: what was left there stays undone.
    fn glide_by(&mut self, what: Glides, dx: f32, dy: f32) {
        let on = (self.front, what);
        if self.gliding != on {
            self.glide.stop();
            self.gliding = on;
        }
        self.glide.push(dx, dy, std::time::Instant::now());
    }

    /// The glide moved on, before a frame.
    pub(crate) fn glide_on(&mut self, now: std::time::Instant) {
        let (front, what) = self.gliding;
        let (r, tr) = (self.area.get(), self.thumb_area.get());
        let (dx, dy) = self.glide.step(now);
        let d = if front == self.front { self.pdf_mut() } else { None };
        let Some(d) = d else { return self.glide.stop() };
        match what {
            Glides::Pages => {
                d.scroll_within(dy, dx, r);
                self.follow_thumb();
            }
            Glides::Thumbs => {
                d.thumb_top += dy;
                d.clamp_thumbs(tr);
            }
        }
    }

    pub(crate) fn on_input(&mut self, input: &Input, window: &mut Window) -> bool {
        if let Input::Key { sym, pressed, modifiers, .. } = input {
            self.ctrl = if matches!(*sym, 0xffe3 | 0xffe4) { *pressed } else { modifiers.ctrl };
        }
        if let Input::Focus(false) = input {
            self.ctrl = false;
        }
        if self.front_tab().is_some_and(|t| matches!(t.content, Content::Locked { .. })) {
            return false;
        }
        if let Input::Key { sym, pressed: true, modifiers: m, .. } = input {
            // The commands' keys (Ctrl+O, Ctrl+F, Ctrl+G and F3, the zoom keys,
            // Alt+Left and the rest) come as commands, from the table in
            // `on_commands`. Escape is no command: it lets go of what is under way.
            const ESCAPE: u32 = 0xff1b;
            match *sym {
                ESCAPE if self.page_focus && !m.ctrl && !m.alt => {
                    self.page_key += 1;
                    self.page_focus = false;
                    self.page_field = None;
                    window.redraw();
                    return true;
                }
                ESCAPE if self.is_pdf() && !m.ctrl && !m.alt => {
                    if self.finding.is_some() {
                        self.update(Msg::FindDone, window);
                    } else if let Some(d) = self.pdf_mut() {
                        d.selection = None;
                        window.redraw();
                    }
                    return true;
                }
                _ => {}
            }
        }
        if self.pdf_input(input, window) {
            self.place_soon(window);
            return true;
        }
        false
    }
}
