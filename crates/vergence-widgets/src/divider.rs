//! The line between two panes that is pulled to share the room between
//! them: one part for every app, sideways (a sidebar beside a page) or up
//! and down (graphs above a list), with its grip, its cursor and its name.
//! An app keeps the size and where it is saved; the pulling is the part's.
//!
//! ```text
//! // In the view, between the two panes:
//! divider(Axis::Side, "Sidebar width", Msg::Divide)
//! // In update:
//! Msg::Divide(e) => match self.pull.apply(e, self.side_w, SIDE_MIN, SIDE_MAX) {
//!     Pulled::To(w) => self.side_w = w,
//!     Pulled::Done(w) => save(w),
//!     Pulled::Reset => { self.side_w = SIDE_W; save(SIDE_W) }
//!     Pulled::Nothing => {}
//! }
//! ```

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_scene::{Color, Rect, Scene};

use crate::element::{Element, Length, Touch, drawing};

/// Which way the line runs between the panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Panes side by side; the line runs up and down and is pulled sideways.
    Side,
    /// Panes one above the other; the line runs across and is pulled up and down.
    Stack,
}

/// What the divider tells its app: where the pointer is along the pull, in
/// window points (the line moves under the pointer, so its own place would
/// not do), or that the pulling ended, or a double-click (back to the app's
/// own size).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Divide {
    Press(f32),
    Move(f32),
    Release,
    Reset,
}

/// A pull in progress: kept by the app beside the size it changes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pull {
    from: Option<(f32, f32)>,
}

/// What a `Divide` comes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pulled {
    Nothing,
    /// The size while it is pulled (whole points, within the bounds).
    To(f32),
    /// The pulling ended at this size: the time to save it.
    Done(f32),
    /// Double-clicked: back to the app's own size, and saved as that.
    Reset,
}

impl Pull {
    /// The pane before the line (left of it, or above it) grows as the line
    /// is pulled away from it, from `size` when the press came, within
    /// `min` and `max`.
    pub fn apply(&mut self, e: Divide, size: f32, min: f32, max: f32) -> Pulled {
        match e {
            Divide::Press(at) => {
                self.from = Some((at, size));
                Pulled::Nothing
            }
            Divide::Move(at) => match self.from {
                Some((at0, size0)) => Pulled::To((size0 + at - at0).clamp(min, max.max(min)).round()),
                None => Pulled::Nothing,
            },
            Divide::Release => match self.from.take() {
                Some(_) => Pulled::Done(size),
                None => Pulled::Nothing,
            },
            Divide::Reset => {
                self.from = None;
                Pulled::Reset
            }
        }
    }

    /// Whether the line is being pulled now.
    pub fn pulling(&self) -> bool {
        self.from.is_some()
    }
}

/// How thick the line's place is, the grip included: enough to take a
/// pointer without hunting for a one-point line.
pub const THICKNESS: f32 = 9.0;

thread_local! {
    // The last press on any divider: one pointer presses one at a time.
    static LAST_PRESS: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The line's colors in a theme: the line, and its grip.
pub fn colors(t: &crate::Theme) -> (Color, Color) {
    let line = if t.high_contrast { t.text } else { t.line };
    (line, Color { a: if t.high_contrast { 200 } else { 70 }, ..t.text })
}

/// The line and its grip, drawn across the middle of `r` (the divider's
/// place, [`THICKNESS`] across). For an app whose panes are one surface it
/// draws itself (the Terminal's splits), so its lines look as every other.
pub fn draw(scene: &mut Scene, r: Rect, axis: Axis, line: Color, grip: Color) {
    match axis {
        Axis::Side => {
            scene.fill(Rect::new(r.x + r.w / 2.0 - 0.5, r.y, 1.0, r.h), line);
            // A grip in the middle, so the line reads as something to pull.
            scene.fill_rounded(Rect::new(r.x + r.w / 2.0 - 1.5, r.y + r.h / 2.0 - 12.0, 3.0, 24.0), 1.5, grip);
        }
        Axis::Stack => {
            scene.fill(Rect::new(r.x, r.y + r.h / 2.0 - 0.5, r.w, 1.0), line);
            scene.fill_rounded(Rect::new(r.x + r.w / 2.0 - 12.0, r.y + r.h / 2.0 - 1.5, 24.0, 3.0), 1.5, grip);
        }
    }
}

/// The pointer over the line.
pub fn cursor(axis: Axis) -> vergence_ui::Cursor {
    match axis {
        Axis::Side => vergence_ui::Cursor::ColResize,
        Axis::Stack => {
            vergence_ui::Cursor::Resize(vergence_ui::Edges { top: true, bottom: true, ..Default::default() })
        }
    }
}

/// A press on a line: true if it is the second within `within` (a
/// double-click: the panes back to their own sizes).
pub fn pressed_twice(within: Duration) -> bool {
    let now = Instant::now();
    let again = LAST_PRESS.with(|l| l.replace(Some(now)));
    if again.is_some_and(|then| now.duration_since(then) <= within) {
        LAST_PRESS.with(|l| l.set(None));
        return true;
    }
    false
}

/// The line between two panes. `name` says what it changes ("Sidebar
/// width"), for the meaning tree and the tests; `message` makes the app's
/// message from what happened.
pub fn divider<M: 'static>(axis: Axis, name: &str, message: impl Fn(Divide) -> M + 'static) -> Element<M> {
    let place: Rc<Cell<Rect>> = Rc::new(Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)));
    let drawn = place.clone();
    let double = Rc::new(Cell::new(Duration::from_millis(400)));
    let told = double.clone();
    let along = move |r: Rect, x: f32, y: f32| match axis {
        Axis::Side => r.x + x,
        Axis::Stack => r.y + y,
    };
    let el = drawing(move |scene, _, r: Rect, t: &crate::Theme| {
        drawn.set(r);
        told.set(Duration::from_millis(t.double_click as u64));
        let (line, grip) = colors(t);
        draw(scene, r, axis, line, grip);
    })
    // Only a press, a pull and a release mean something: a pointer passing
    // over the line sends nothing.
    .on_touch(move |touch| {
        let r = place.get();
        match touch {
            Touch::Press { x, y } => {
                if pressed_twice(double.get()) {
                    return Some(message(Divide::Reset));
                }
                Some(message(Divide::Press(along(r, x, y))))
            }
            Touch::Move { x, y, pressed: true } => Some(message(Divide::Move(along(r, x, y)))),
            Touch::Release { .. } | Touch::Leave => Some(message(Divide::Release)),
            Touch::Move { pressed: false, .. } => None,
        }
    })
    .cursor(cursor(axis))
    .name(name.to_string());
    match axis {
        Axis::Side => el.width(Length::Fixed(THICKNESS)).height(Length::FILL),
        Axis::Stack => el.width(Length::FILL).height(Length::Fixed(THICKNESS)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_press_soon_is_a_double_click_once() {
        let soon = Duration::from_secs(5);
        assert!(!pressed_twice(soon), "a first press");
        assert!(pressed_twice(soon), "a second, soon after");
        assert!(!pressed_twice(soon), "a third starts again");
    }

    #[test]
    fn a_pull_grows_the_pane_before_the_line_within_its_bounds() {
        let mut p = Pull::default();
        assert_eq!(p.apply(Divide::Move(300.0), 200.0, 120.0, 400.0), Pulled::Nothing, "no press, no pull");
        assert_eq!(p.apply(Divide::Press(250.0), 200.0, 120.0, 400.0), Pulled::Nothing);
        assert!(p.pulling());
        assert_eq!(p.apply(Divide::Move(290.4), 200.0, 120.0, 400.0), Pulled::To(240.0));
        assert_eq!(p.apply(Divide::Move(900.0), 240.0, 120.0, 400.0), Pulled::To(400.0));
        assert_eq!(p.apply(Divide::Move(0.0), 400.0, 120.0, 400.0), Pulled::To(120.0));
        assert_eq!(p.apply(Divide::Release, 120.0, 120.0, 400.0), Pulled::Done(120.0));
        assert!(!p.pulling());
        assert_eq!(p.apply(Divide::Release, 120.0, 120.0, 400.0), Pulled::Nothing, "a release with no pull");
    }

    #[test]
    fn a_double_click_puts_it_back() {
        let mut p = Pull::default();
        p.apply(Divide::Press(10.0), 200.0, 120.0, 400.0);
        assert_eq!(p.apply(Divide::Reset, 200.0, 120.0, 400.0), Pulled::Reset);
        assert!(!p.pulling());
    }
}
