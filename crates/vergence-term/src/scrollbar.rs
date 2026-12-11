//! The scrollbar: the toolkit's ([`vergence_widgets::scrollbar`]), at the
//! terminal's right edge, showing where the view is in the scrollback. The
//! terminal counts lines back from the live screen; the bar is given all the
//! lines, the screen's, and how far down from the oldest the view's top is.

use vergence_scene::{Color, Rect, Scene};
use vergence_widgets::scrollbar::{Axis, Bar, Click, Press, State};

/// The room between the label of lines back and the window's edge, left of
/// the bar.
pub const LABEL_GAP: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrollbar {
    bar: Bar,
    /// Lines of scrollback: how far the view can go.
    back: usize,
}

impl Scrollbar {
    /// The bar for a terminal that fills `area`, with `back` lines of
    /// scrollback above a screen of `rows`, the view `scroll` lines back.
    /// None when there is nothing to scroll.
    pub fn new(area: Rect, back: usize, rows: usize, scroll: usize) -> Option<Scrollbar> {
        if back == 0 || area.h < 8.0 {
            return None;
        }
        // The track a little in from the room's top and bottom, as the text is.
        let track = Rect::new(area.x, area.y + 4.0, area.w, area.h - 8.0);
        let from_top = (back - scroll.min(back)) as f32;
        let bar = Bar::new(track, Axis::Down, (back + rows) as f32, rows as f32, from_top)?;
        Some(Scrollbar { bar, back })
    }

    /// Its thumb, drawn as `state` says.
    #[cfg(test)]
    pub fn thumb(&self, state: State) -> Rect {
        self.bar.thumb(state)
    }

    /// True for a point the pointer has come for the bar from (it widens).
    pub fn near(&self, x: f32, y: f32) -> bool {
        self.bar.near(x, y)
    }

    /// A press at (x, y): on the bar, where along the thumb it took hold (the
    /// thumb's middle on the track: it jumps there); None off the bar.
    #[cfg(test)]
    pub fn press(&self, x: f32, y: f32, state: State) -> Option<f32> {
        self.bar.press(x, y, state)
    }

    /// A press at (x, y), as the desktop's choice has it: a hold of the
    /// thumb, or (Page) how many lines back the view goes, a page toward it.
    pub fn press_as(&self, x: f32, y: f32, state: State, click: Click) -> Option<Press> {
        self.bar.press_as(x, y, state, click)
    }

    /// How many lines back the view is at `offset` down the bar (lines from
    /// the scrollback's top).
    pub fn scroll_for(&self, offset: f32) -> usize {
        self.back - (offset.round() as usize).min(self.back)
    }

    /// How many lines back the view is with the thumb held at `grab` and the
    /// pointer at `y`.
    pub fn scroll_at(&self, y: f32, grab: f32) -> usize {
        self.scroll_for(self.bar.offset_at(y, grab))
    }

    /// The meaning tree's word for how far in the view is ("scroll:N%").
    pub fn state_word(&self) -> String {
        self.bar.state_word()
    }

    /// The bar in the terminal's ink, a shade darker while the view is
    /// `back` from the live screen.
    pub fn draw(&self, scene: &mut Scene, ink: Color, state: State, back: bool) {
        self.bar.draw_away(scene, ink, state, back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0.0, 40.0, 800.0, 408.0);

    #[test]
    fn the_thumb_shows_where_the_view_is() {
        assert_eq!(Scrollbar::new(AREA, 0, 24, 0), None, "nothing to scroll, no bar");
        // 72 lines back and 24 on screen: the thumb is a quarter of the track.
        let live = Scrollbar::new(AREA, 72, 24, 0).unwrap();
        let t = live.thumb(State::Rest);
        assert_eq!((t.h, t.y), (100.0, 344.0), "at the bottom on the live screen");
        assert_eq!(t.x + t.w, 800.0 - vergence_widgets::scrollbar::INSET);
        assert_eq!(Scrollbar::new(AREA, 72, 24, 72).unwrap().thumb(State::Rest).y, 44.0);
        assert_eq!(Scrollbar::new(AREA, 72, 24, 36).unwrap().thumb(State::Rest).y, 194.0);
        // A long scrollback: the thumb stays large enough to take hold of.
        assert_eq!(Scrollbar::new(AREA, 10_000, 24, 0).unwrap().thumb(State::Rest).h, 24.0);
        // Scrolled further than there is (the scrollback was just cleared): not past the top.
        assert_eq!(Scrollbar::new(AREA, 72, 24, 500).unwrap().thumb(State::Rest).y, 44.0);
    }

    #[test]
    fn dragging_the_thumb_moves_the_view() {
        let bar = Scrollbar::new(AREA, 72, 24, 0).unwrap();
        let t = bar.thumb(State::Rest);
        // Held where taken, where it is: the view stays.
        let grab = bar.press(t.x + 1.0, t.y + 10.0, State::Rest).unwrap();
        assert_eq!(grab, 10.0);
        assert_eq!(bar.scroll_at(t.y + 10.0, grab), 0);
        assert_eq!(bar.scroll_at(44.0 + 10.0, grab), 72, "to the top: all the way back");
        assert_eq!(bar.scroll_at(194.0 + 10.0, grab), 36);
        assert_eq!((bar.scroll_at(-500.0, grab), bar.scroll_at(5000.0, grab)), (72, 0), "no further than the ends");
        // On the track, by its middle: the thumb jumps there.
        let grab = bar.press(t.x + 1.0, 100.0, State::Rest).unwrap();
        assert_eq!(grab, 50.0);
        assert_eq!(bar.scroll_at(100.0, grab), 71);
        // The bar's strip at the right edge; the text beside it is not.
        assert!(bar.press(795.0, 200.0, State::Rest).is_some());
        assert!(bar.press(780.0, 200.0, State::Rest).is_none());
        assert!(bar.near(790.0, 200.0) && !bar.near(780.0, 200.0));
    }
}
