//! Copied files on their way to the far computer or from it, as the window
//! shows them: a line over the picture for each copy, with Stop. A program
//! there can ask for what was copied here without anybody pasting, so a line
//! cannot be put away, and it stays a moment after even the shortest copy.

use std::io::Cursor;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use vergence_archive::stream::{Message, read_message};
use vergence_remote::files::Carry;
use vergence_render::text;
use vergence_scene::{Color, Point, Rect, Scene};
use vergence_text::Fonts;
use vergence_widgets::files::size_words;

/// How long a copy that is over is still shown.
const AFTER: Duration = Duration::from_secs(4);
/// The most lines: the oldest that is over goes first.
const MOST: usize = 4;

/// What a list of copied files says: how many items, and their bytes in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    pub items: usize,
    pub bytes: u64,
}

impl Listed {
    /// None for a list that is not whole.
    pub fn read(list: &[u8]) -> Option<Listed> {
        let (mut r, mut l) = (Cursor::new(list), Listed { items: 0, bytes: 0 });
        loop {
            match read_message(&mut r).ok()? {
                Message::Entry(h) => {
                    l.items += 1;
                    l.bytes = l.bytes.saturating_add(h.size.unwrap_or(0));
                }
                Message::End => return Some(l),
                _ => return None,
            }
        }
    }
}

/// How a copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Going,
    Whole,
    Short,
}

/// A line's words.
fn words(gives: bool, how: How, listed: Option<Listed>, bytes: u64, host: &str) -> String {
    let what = match listed {
        _ if how == How::Short => "the files".to_string(),
        Some(Listed { items: 1, .. }) => "1 item".to_string(),
        Some(l) => format!("{} items", l.items),
        None => "files".to_string(),
    };
    let way = if gives { "to" } else { "from" };
    match how {
        How::Going => {
            let verb = if gives { "Sending" } else { "Receiving" };
            // (What goes is a little more than the files: their names too.)
            // Far more than was said: only what is so.
            let far = match listed.filter(|l| bytes <= l.bytes.saturating_add(l.bytes / 10).saturating_add(64 << 20)) {
                Some(l) => format!("{} of {}", size_words(bytes.min(l.bytes)), size_words(l.bytes)),
                None => size_words(bytes),
            };
            format!("{verb} {what} {way} {host} · {far}")
        }
        How::Whole => format!("{} {what} {way} {host}", if gives { "Sent" } else { "Received" }),
        How::Short => format!("Not all of {what} {} {host}", if gives { "went to" } else { "came from" }),
    }
}

struct One {
    /// Which it is, however the lines have moved since they were drawn.
    id: u64,
    carry: Carry,
    listed: Option<Listed>,
    /// Since when it is over.
    over: Option<Instant>,
}

/// The copies under way, and those just over.
#[derive(Default)]
pub struct Carrying(Vec<One>, u64);

/// A line to draw: its words, and its buttons, by what they do and say.
pub type Line = (String, Vec<(Hit, &'static str)>);

impl Carrying {
    pub fn add(&mut self, carry: Carry, listed: Option<Listed>) {
        if self.0.len() >= MOST
            && let Some(i) = self.0.iter().position(|o| o.carry.over())
        {
            self.0.remove(i);
        }
        self.1 += 1;
        self.0.push(One { id: self.1, carry, listed, over: None });
    }

    /// How many are under way.
    pub fn going(&self) -> usize {
        self.0.iter().filter(|o| !o.carry.over()).count()
    }

    pub fn stop_all(&mut self) {
        self.0.clear();
    }

    /// Stop pressed on copy `id`'s line. Of one that goes from here, every
    /// copy of it ends (true): the far side may have asked for it many times.
    pub fn stop(&self, id: u64) -> bool {
        let Some(o) = self.0.iter().find(|o| o.id == id) else { return false };
        o.carry.stop();
        if o.carry.gives {
            self.0.iter().filter(|o| o.carry.gives).for_each(|o| o.carry.stop());
        }
        o.carry.gives
    }

    /// Those over for long enough go. Whether any are left to show.
    pub fn follow(&mut self) -> bool {
        for o in self.0.iter_mut().filter(|o| o.over.is_none() && o.carry.over()) {
            o.over = Some(Instant::now());
        }
        self.0.retain(|o| o.over.is_none_or(|at| at.elapsed() < AFTER));
        !self.0.is_empty()
    }

    /// The lines, those that can be stopped first: a low window has no room
    /// for all.
    pub fn lines(&self, host: &str) -> Vec<Line> {
        let line = |o: &One| {
            let how = match (o.carry.over(), o.carry.whole()) {
                (false, _) => How::Going,
                (true, true) => How::Whole,
                (true, false) => How::Short,
            };
            (
                words(o.carry.gives, how, o.listed, o.carry.bytes.load(Ordering::Relaxed), host),
                (how == How::Going).then_some((Hit::Stop(o.id), "Stop")).into_iter().collect(),
            )
        };
        let mut all: Vec<Line> = self.0.iter().map(line).collect();
        all.sort_by_key(|l| l.1.is_empty());
        all
    }
}

/// Where the lines were drawn, for the pointer.
#[derive(Default)]
pub struct Drawn {
    lines: Vec<(Rect, Vec<(Hit, Rect)>)>,
}

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Line,
    Stop(u64),
    /// Of the line about a session that is older than what is installed there.
    LogOut,
    NotNow,
}

const HIGH: f32 = 36.0;
const STEP: f32 = HIGH + 6.0;

impl Drawn {
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let within = |r: &Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
        let (_, buttons) = self.lines.iter().find(|(r, _)| within(r))?;
        Some(buttons.iter().find(|(_, r)| within(r)).map_or(Hit::Line, |(hit, _)| *hit))
    }

    /// How far down the lines reach.
    pub fn height(&self) -> f32 {
        self.lines.len() as f32 * STEP
    }
}

/// The colors of the lines: their ground, words, and the button's.
pub struct Look {
    pub ground: Color,
    pub ink: Color,
    pub button: Color,
    pub lit: Color,
}

/// The start of `words` that is no wider than `room`, as `measure` says.
fn fitted(words: &str, room: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(words) <= room {
        return words.to_string();
    }
    let start = |n: usize| words.chars().take(n).collect::<String>().trim_end().to_string() + "…";
    // The most characters that fit: at least `some`, fewer than `all`.
    let (mut some, mut all) = (0, words.chars().count());
    while some + 1 < all {
        let half = (some + all) / 2;
        *(if measure(&start(half)) <= room { &mut some } else { &mut all }) = half;
    }
    if some == 0 { String::new() } else { start(some) }
}

/// The lines drawn, centered in `width` from `top` down; `over`: what the
/// pointer is on.
pub fn draw(
    scene: &mut Scene,
    fonts: &mut Fonts,
    lines: &[Line],
    (width, top): (f32, f32),
    look: &Look,
    over: Option<Hit>,
) -> Drawn {
    let mut drawn = Drawn::default();
    let Some(face) = fonts.face("sans-serif", 400, false) else { return drawn };
    let measure = |scene: &mut Scene, fonts: &mut Fonts, s: &str| {
        text(scene, fonts, face, 13.0, look.ink, Point::new(-10_000.0, -10_000.0), s)
    };
    for (n, (words, buttons)) in lines.iter().enumerate() {
        let wide: Vec<f32> = buttons.iter().map(|(_, says)| measure(scene, fonts, says) + 24.0).collect();
        // The buttons are always in the window, whatever becomes of the words.
        let rest = 16.0 + if wide.is_empty() { 16.0 } else { 12.0 + wide.iter().map(|w| w + 6.0).sum::<f32>() };
        let room = (width - 8.0 - rest).max(0.0);
        let words = fitted(words, room, |s| measure(scene, fonts, s));
        // In steps, so that it does not shake as the numbers change.
        let w = ((measure(scene, fonts, &words) / 24.0).ceil() * 24.0).min(room);
        let all = rest + w;
        let r = Rect::new(((width - all) / 2.0).round().max(4.0), top + n as f32 * STEP, all, HIGH);
        scene.fill_rounded(r, HIGH / 2.0, look.ground);
        text(scene, fonts, face, 13.0, look.ink, Point::new(r.x + 16.0, r.y + 23.0), &words);
        let mut at = r.x + r.w - (rest - 28.0);
        let mut places = Vec::new();
        for ((hit, says), w) in buttons.iter().zip(wide) {
            let b = Rect::new(at, r.y + 6.0, w, HIGH - 12.0);
            scene.fill_rounded(b, b.h / 2.0, if over == Some(*hit) { look.lit } else { look.button });
            text(scene, fonts, face, 13.0, look.ink, Point::new(b.x + 12.0, r.y + 23.0), says);
            places.push((*hit, b));
            at += w + 6.0;
        }
        drawn.lines.push((r, places));
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_archive::stream::{Header, Kind, write_end, write_entry};

    #[test]
    fn a_list_is_counted_and_a_broken_one_is_not() {
        let mut b = Vec::new();
        for size in [Some(5), None, Some(u64::MAX)] {
            let h = Header { kind: Kind::File, perm: 0, mtime: 0, size, name: b"a".to_vec(), link: Vec::new() };
            write_entry(&mut b, &h).unwrap();
        }
        assert_eq!(Listed::read(&b), None, "it does not end");
        write_end(&mut b).unwrap();
        assert_eq!(Listed::read(&b).map(|l| l.items), Some(3));
        assert_eq!(Listed::read(b"what is this"), None);
    }

    #[test]
    fn the_words_say_what_goes_where_and_how_far() {
        let three = Some(Listed { items: 3, bytes: 4_000_000_000 });
        assert_eq!(
            words(true, How::Going, three, 1_200_000_000, "desk"),
            format!("Sending 3 items to desk · {} of {}", size_words(1_200_000_000), size_words(4_000_000_000))
        );
        let one = Some(Listed { items: 1, bytes: 10 });
        assert_eq!(words(false, How::Going, one, 900, "desk"), "Receiving 1 item from desk · 10 bytes of 10 bytes");
        assert_eq!(words(true, How::Whole, one, 900, "desk"), "Sent 1 item to desk");
        assert_eq!(words(false, How::Short, one, 900, "desk"), "Not all of the files came from desk");
    }

    #[test]
    fn a_copy_that_is_over_is_shown_a_while_and_only_a_going_one_is_waited_for() {
        let mut c = Carrying::default();
        let (_r, w) = std::io::pipe().unwrap();
        c.add(Carry::start(&["false".into()], 1, w.into(), false, |_| {}), None);
        let begun = Instant::now();
        while c.going() > 0 && begun.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(c.going(), 0);
        assert!(c.follow());
        assert_eq!(c.lines("desk"), [("Not all of the files came from desk".to_string(), vec![])]);
        c.0[0].over = Instant::now().checked_sub(AFTER);
        assert!(!c.follow());
    }

    #[test]
    fn stop_is_in_the_window_whatever_the_words_and_its_width() {
        let ink = Color::rgb(0, 0, 0);
        let look = Look { ground: ink, ink, button: ink, lit: ink };
        let mut fonts = Fonts::system();
        if fonts.face("sans-serif", 400, false).is_none() {
            return;
        }
        let long = format!("Sending 3 items to {}", "W".repeat(4000));
        let stop = vec![(Hit::Stop(3), "Stop")];
        let two = vec![(Hit::LogOut, "Log Out…"), (Hit::NotNow, "Not Now")];
        for (width, words, buttons) in [
            (1200.0, long.as_str(), &stop),
            (200.0, long.as_str(), &stop),
            (96.0, "Sending", &stop),
            (900.0, "Sending", &stop),
            (1200.0, long.as_str(), &two),
            (240.0, long.as_str(), &two),
        ] {
            let lines = [(words.to_string(), buttons.clone())];
            let d = draw(&mut Scene::new(width, 200.0), &mut fonts, &lines, (width, 20.0), &look, None);
            let (line, places) = &d.lines[0];
            assert!(line.x >= 0.0 && line.x + line.w <= width, "{width}: {line:?}");
            assert_eq!(places.iter().map(|p| p.0).collect::<Vec<_>>(), buttons.iter().map(|b| b.0).collect::<Vec<_>>());
            let mut from = line.x;
            for (_, b) in places {
                assert!(b.x >= from && b.x + b.w <= line.x + line.w, "{width}: {b:?}");
                from = b.x + b.w;
            }
        }
    }

    #[test]
    fn stop_ends_the_copy_it_was_drawn_for_and_every_one_of_what_goes_out() {
        let mut c = Carrying::default();
        let mut pipes = Vec::new();
        for gives in [false, true, true, false] {
            let (r, w) = std::io::pipe().unwrap();
            let (end, kept): (std::os::fd::OwnedFd, std::os::fd::OwnedFd) =
                if gives { (r.into(), w.into()) } else { (w.into(), r.into()) };
            pipes.push(kept);
            c.add(Carry::start(&["sleep".into(), "20".into()], 1, end, gives, |_| {}), None);
        }
        assert!(!c.stop(1));
        assert_eq!(c.going(), 3);
        c.0.remove(0);
        assert!(c.stop(2), "the lines moved, the copy is the same");
        assert_eq!(c.going(), 1);
        assert_eq!(c.lines("desk")[0].1, [(Hit::Stop(4), "Stop")], "what can be stopped is first");
    }

    #[test]
    fn the_pointer_finds_stop_and_the_line_around_it() {
        let line = (Rect::new(100.0, 20.0, 200.0, 36.0), vec![(Hit::Stop(7), Rect::new(240.0, 26.0, 54.0, 24.0))]);
        let d = Drawn { lines: vec![line] };
        assert_eq!(d.hit(250.0, 30.0), Some(Hit::Stop(7)));
        assert_eq!(d.hit(120.0, 30.0), Some(Hit::Line));
        assert_eq!(d.hit(250.0, 60.0), None);
    }
}
