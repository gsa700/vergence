//! The scroll bar: one part for every view that scrolls, the toolkit's own
//! (a scrolled place, a text area) and those an app draws itself (Terminal's
//! scrollback, Reader's pages), so a change to how scroll bars look or answer
//! is made once.
//!
//! The view says how much there is, how much shows and how far in; the bar
//! says where its thumb is, what a press on it took hold of, where a drag
//! puts the view, and draws itself. It never scrolls anything: the view keeps
//! its own offset and asks the bar what it should become.

use std::time::{Duration, Instant};

use vergence_scene::{Color, Rect, Scene};

/// Its width at rest, and when the pointer has come for it or holds it:
/// wider, easier to catch (as macOS and GNOME widen theirs). The numbers are
/// vergence-look's, which the server's own bars (the app menu) read too.
pub const WIDTH: f32 = vergence_look::SCROLL_BAR_W;
pub const WIDE: f32 = vergence_look::SCROLL_BAR_WIDE;
/// How far in from the view's edge the pointer has come for the bar.
pub const NEAR: f32 = vergence_look::SCROLL_BAR_NEAR;
/// How long the pointer stays near before the bar widens: one passing over
/// it on the way somewhere leaves it as it was.
pub const SETTLE: Duration = Duration::from_millis(vergence_look::SCROLL_BAR_SETTLE_MS);
/// The least length of the thumb, to take hold of.
pub const MIN_THUMB: f32 = vergence_look::SCROLL_BAR_MIN_THUMB;
/// The gap between the thumb and the view's edge.
pub const INSET: f32 = vergence_look::SCROLL_BAR_INSET;
/// How far before the thumb's inner side a press still counts as on the bar.
const SLACK: f32 = 3.0;

/// Which way the view scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Up and down: the bar along the view's right edge.
    Down,
    /// Side to side: the bar along its bottom edge.
    Across,
}

/// What a press on the track does (desktop.toml `[mouse]
/// scroll-bar-click`, Settings › Mouse): the thumb jumps to the spot
/// (the default), or the view moves one page toward it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Click {
    #[default]
    Jump,
    Page,
}

impl Click {
    /// The choice in desktop.toml's text.
    pub fn of(desktop: &str) -> Click {
        match vergence_ui::table_value(desktop, "[mouse]", "scroll-bar-click").as_deref() {
            Some("page") => Click::Page,
            _ => Click::Jump,
        }
    }
}

/// What a press on the bar does: hold the thumb this far along it, or move
/// the view to this offset (a page toward the press).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Grab(f32),
    Page(f32),
}

/// How the bar is drawn: at rest, come for (wide), or held (wide, darker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Rest,
    Near,
    Held,
}

impl State {
    pub fn wide(self) -> bool {
        self != State::Rest
    }
}

/// A view's scroll bar as it stands: its track, and the view's lengths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Where the thumb runs: the view's edge, less what of it lies under the
    /// window's bar (a scrolled place that reaches up under it).
    pub track: Rect,
    pub axis: Axis,
    /// All there is, how much shows, and how far in the view is, in points.
    pub content: f32,
    pub view: f32,
    pub offset: f32,
}

impl Bar {
    /// The bar for a view, or None when everything shows.
    pub fn new(track: Rect, axis: Axis, content: f32, view: f32, offset: f32) -> Option<Bar> {
        let room = match axis {
            Axis::Down => track.h,
            Axis::Across => track.w,
        };
        (content > view + 0.5 && view > 0.0 && room > 0.0).then_some(Bar { track, axis, content, view, offset })
    }

    fn room(&self) -> f32 {
        match self.axis {
            Axis::Down => self.track.h,
            Axis::Across => self.track.w,
        }
    }

    /// The thumb: the share of the content that shows, at least
    /// [`MIN_THUMB`], where the view is along the track.
    pub fn thumb(&self, state: State) -> Rect {
        let room = self.room();
        let len = (room * self.view / self.content).max(MIN_THUMB).min(room);
        let f = (self.offset / (self.content - self.view)).clamp(0.0, 1.0);
        let along = (room - len) * f;
        let w = if state.wide() { WIDE } else { WIDTH };
        let t = self.track;
        match self.axis {
            Axis::Down => Rect::new(t.x + t.w - w - INSET, t.y + along, w, len),
            Axis::Across => Rect::new(t.x + along, t.y + t.h - w - INSET, len, w),
        }
    }

    /// Whether the pointer at (x, y) has come for the bar: within [`NEAR`]
    /// of the view's edge, along the track.
    pub fn near(&self, x: f32, y: f32) -> bool {
        let t = self.track;
        match self.axis {
            Axis::Down => x >= t.x + t.w - NEAR && x <= t.x + t.w && y >= t.y && y < t.y + t.h,
            Axis::Across => y >= t.y + t.h - NEAR && y <= t.y + t.h && x >= t.x && x < t.x + t.w,
        }
    }

    /// A press at (x, y): on the bar, where along the thumb it took hold
    /// (on the track, the thumb's middle: the view jumps there, see
    /// [`Bar::offset_at`]); None if not on the bar.
    pub fn press(&self, x: f32, y: f32, state: State) -> Option<f32> {
        let th = self.thumb(state);
        let t = self.track;
        let (across, along, from, len) = match self.axis {
            Axis::Down => (x >= th.x - SLACK && x <= t.x + t.w && y >= t.y && y <= t.y + t.h, y, th.y, th.h),
            Axis::Across => (y >= th.y - SLACK && y <= t.y + t.h && x >= t.x && x <= t.x + t.w, x, th.x, th.w),
        };
        across.then(|| if along >= from && along < from + len { along - from } else { len / 2.0 })
    }

    /// What a press at `x`, `y` does with `click` the desktop's choice: on
    /// the thumb, takes hold of it there; on the track, takes hold of its
    /// middle there (Jump) or moves the view a page toward it (Page). None:
    /// not on the bar.
    pub fn press_as(&self, x: f32, y: f32, state: State, click: Click) -> Option<Press> {
        let grab = self.press(x, y, state)?;
        let th = self.thumb(state);
        let (along, from, len) = match self.axis {
            Axis::Down => (y, th.y, th.h),
            Axis::Across => (x, th.x, th.w),
        };
        if click == Click::Jump || (along >= from && along < from + len) {
            return Some(Press::Grab(grab));
        }
        // A page, less a little kept in sight to read on from.
        let page = (self.view * 0.9).max(1.0);
        let to = if along < from { self.offset - page } else { self.offset + page };
        Some(Press::Page(to.clamp(0.0, self.content - self.view)))
    }

    /// Where the view goes with the thumb held at `grab` along it and the
    /// pointer at `at` (y down, x across): the offset, within its ends.
    pub fn offset_at(&self, at: f32, grab: f32) -> f32 {
        let th = self.thumb(State::Held);
        let (start, len) = match self.axis {
            Axis::Down => (self.track.y, th.h),
            Axis::Across => (self.track.x, th.w),
        };
        let f = ((at - grab - start) / (self.room() - len).max(1.0)).clamp(0.0, 1.0);
        f * (self.content - self.view)
    }

    /// How far in the view is, in whole percent of the way (for a screen
    /// reader: the meaning tree's "scroll:N%" state).
    pub fn percent(&self) -> u8 {
        (self.offset / (self.content - self.view) * 100.0).round().clamp(0.0, 100.0) as u8
    }

    /// The meaning tree's word for it: "scroll:N%".
    pub fn state_word(&self) -> String {
        format!("scroll:{}%", self.percent())
    }

    /// The thumb drawn in `ink`, a shade darker for each state.
    pub fn draw(&self, scene: &mut Scene, ink: Color, state: State) {
        self.draw_away(scene, ink, state, false);
    }

    /// [`Bar::draw`] for a view that has a live end it can be away from (a
    /// terminal's screen, a log's last line): while `away`, the thumb at rest
    /// is a shade darker, so a glance says the view is not at the end.
    pub fn draw_away(&self, scene: &mut Scene, ink: Color, state: State, away: bool) {
        let th = self.thumb(state);
        let a: u8 = match state {
            State::Rest if away => 115,
            State::Rest => 80,
            State::Near => 115,
            State::Held => 150,
        };
        scene.fill_rounded(th, th.w.min(th.h) / 2.0, Color { a, ..ink });
    }

    /// [`Bar::draw`] over content of its own colors (a page, a picture)
    /// rather than the window's ground: stronger shades of a mid `ink`, so
    /// the thumb shows on white paper and on a dark ground alike.
    pub fn draw_over(&self, scene: &mut Scene, ink: Color, state: State) {
        let th = self.thumb(state);
        let a: u8 = match state {
            State::Rest => 170,
            State::Near => 205,
            State::Held => 240,
        };
        scene.fill_rounded(th, th.w.min(th.h) / 2.0, Color { a, ..ink });
    }
}

/// For a view that keeps its own time (an app drawing its own bars): whether
/// the bar the pointer is near widens yet. The toolkit's own places use the
/// same [`SETTLE`] through their `Ui`.
#[derive(Debug, Default)]
pub struct Settle {
    since: Option<Instant>,
    wide: bool,
}

impl Settle {
    /// The pointer is `near` the bar now (`held`: the bar is held): whether
    /// it is drawn wide, and when to look again if not yet.
    pub fn at(&mut self, near: bool, held: bool, now: Instant) -> (bool, Option<Duration>) {
        if held || (near && self.wide) {
            self.since = None;
            self.wide = true;
            return (true, None);
        }
        if !near {
            self.since = None;
            self.wide = false;
            return (false, None);
        }
        let since = *self.since.get_or_insert(now);
        let waited = now.duration_since(since);
        if waited >= SETTLE {
            self.since = None;
            self.wide = true;
            (true, None)
        } else {
            (false, Some(SETTLE - waited))
        }
    }

    /// The state to draw in, from the last [`Settle::at`].
    pub fn state(&self, held: bool) -> State {
        if held {
            State::Held
        } else if self.wide {
            State::Near
        } else {
            State::Rest
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down() -> Bar {
        // A view 200 tall over 1000 of content, 400 in.
        Bar::new(Rect::new(0.0, 0.0, 300.0, 200.0), Axis::Down, 1000.0, 200.0, 400.0).unwrap()
    }

    #[test]
    fn no_bar_when_everything_shows() {
        let r = Rect::new(0.0, 0.0, 300.0, 200.0);
        assert!(Bar::new(r, Axis::Down, 200.0, 200.0, 0.0).is_none());
        assert!(Bar::new(r, Axis::Down, 200.3, 200.0, 0.0).is_none());
        assert!(Bar::new(r, Axis::Down, 201.0, 200.0, 0.0).is_some());
    }

    #[test]
    fn the_thumb_is_the_share_that_shows_where_the_view_is() {
        let b = down();
        let t = b.thumb(State::Rest);
        assert_eq!((t.h, t.y), (40.0, 80.0), "a fifth long; 400 of 800 in, halfway along 160");
        assert_eq!(t.x + t.w, 300.0 - INSET);
        assert_eq!(t.w, WIDTH);
        assert_eq!(b.thumb(State::Near).w, WIDE);
        // Never too short to take hold of.
        let long = Bar::new(b.track, Axis::Down, 100_000.0, 200.0, 0.0).unwrap();
        assert_eq!(long.thumb(State::Rest).h, MIN_THUMB);
        // Across: along the bottom.
        let a = Bar::new(Rect::new(0.0, 0.0, 400.0, 100.0), Axis::Across, 800.0, 400.0, 400.0).unwrap();
        let t = a.thumb(State::Rest);
        assert_eq!((t.x, t.w, t.y + t.h), (200.0, 200.0, 100.0 - INSET));
    }

    #[test]
    fn a_press_holds_the_thumb_where_taken_or_jumps_to_the_track() {
        let b = down();
        let t = b.thumb(State::Rest);
        assert_eq!(b.press(t.x + 1.0, t.y + 10.0, State::Rest), Some(10.0));
        assert_eq!(b.press(t.x + 1.0, 190.0, State::Rest), Some(t.h / 2.0), "on the track: its middle");
        assert_eq!(b.press(100.0, t.y + 10.0, State::Rest), None, "in the view");
        // Held where taken, the view follows the pointer and stops at the ends.
        assert_eq!(b.offset_at(t.y + 10.0, 10.0), 400.0);
        assert_eq!(b.offset_at(-50.0, 10.0), 0.0);
        assert_eq!(b.offset_at(500.0, 10.0), 800.0);
        // A press on the track at y puts the thumb's middle there.
        let grab = b.press(t.x + 1.0, 180.0, State::Rest).unwrap();
        let o = b.offset_at(180.0, grab);
        let moved = Bar { offset: o, ..b }.thumb(State::Rest);
        assert!((moved.y + moved.h / 2.0 - 180.0).abs() < 0.01 || moved.y + moved.h == 200.0);
    }

    #[test]
    fn a_press_on_the_track_jumps_or_moves_a_page_as_chosen() {
        let b = down();
        let th = b.thumb(State::Rest);
        let below = th.y + th.h + 20.0;
        assert!(matches!(b.press_as(th.x + 1.0, below, State::Rest, Click::Jump), Some(Press::Grab(_))));
        assert_eq!(b.press_as(th.x + 1.0, below, State::Rest, Click::Page), Some(Press::Page(b.offset + b.view * 0.9)));
        assert_eq!(
            b.press_as(th.x + 1.0, th.y - 20.0, State::Rest, Click::Page),
            Some(Press::Page(b.offset - b.view * 0.9))
        );
        // On the thumb: held, whichever the choice.
        assert!(matches!(b.press_as(th.x + 1.0, th.y + 2.0, State::Rest, Click::Page), Some(Press::Grab(_))));
        assert_eq!(Click::of("[mouse]\nscroll-bar-click = \"page\"\n"), Click::Page);
        assert_eq!(Click::of(""), Click::Jump);
    }

    #[test]
    fn a_screen_reader_hears_how_far_in() {
        let b = down();
        assert_eq!(b.state_word(), "scroll:50%");
        assert_eq!(Bar { offset: 0.0, ..b }.percent(), 0);
        assert_eq!(Bar { offset: 900.0, ..b }.percent(), 100, "never past the end");
    }

    #[test]
    fn the_pointer_comes_for_it_within_near_of_the_edge() {
        let b = down();
        assert!(b.near(300.0 - NEAR, 50.0));
        assert!(!b.near(300.0 - NEAR - 1.0, 50.0));
        assert!(!b.near(299.0, 250.0), "below the track");
    }

    #[test]
    fn it_widens_once_the_pointer_has_stayed_and_at_once_when_held() {
        let mut s = Settle::default();
        let t0 = Instant::now();
        assert_eq!(s.at(true, false, t0), (false, Some(SETTLE)));
        let (wide, again) = s.at(true, false, t0 + SETTLE / 2);
        assert!(!wide && again == Some(SETTLE / 2));
        assert_eq!(s.at(true, false, t0 + SETTLE), (true, None));
        assert_eq!(s.state(false), State::Near);
        // Gone: narrow at once; back: the wait again.
        assert_eq!(s.at(false, false, t0 + SETTLE * 2), (false, None));
        assert_eq!(s.state(false), State::Rest);
        assert!(!s.at(true, false, t0 + SETTLE * 3).0);
        // Held: wide whatever the wait.
        let mut h = Settle::default();
        assert_eq!(h.at(false, true, t0), (true, None));
        assert_eq!(h.state(true), State::Held);
    }
}
