//! What will happen, shown in a drawing that moves through a few steps with a
//! sentence under each: our own shapes, outlined, in the theme's light or dark.
//!
//! A [`Film`] is what is shown. Each of its [`Step`]s has the same pieces in the
//! same order, at other places or faded out, and a piece goes from one to the
//! next. Where everything is follows from the clock alone ([`Art::at`]). It is
//! played twice and then rests at its end; with reduced motion it only rests
//! there. Nothing is said in it that the page does not say too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vergence_scene::{Color, Image, Point, Rect, Scene};
use vergence_text::Fonts;
use vergence_widgets::motion::{ease_in_out, mix};
use vergence_widgets::{Element, Length, Theme, column, drawing, label, row};

const WIDE: f32 = 580.0;
const HIGH: f32 = 184.0;
/// A step is this long, and its pieces move for the first part of it.
const STEP: Duration = Duration::from_millis(3600);
const MOVE: Duration = Duration::from_millis(900);
const ROUNDS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    None,
    Windows,
    Disk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Film {
    /// The chosen disk taken, and what is beside it left alone.
    Take { other: Other, holds: bool },
    /// How the two are started.
    Start { windows_first: bool, menu: bool },
    /// BitLocker's key fetched, and its protection paused.
    Key,
    /// The install at this step of its own.
    Work { at: u8, other: Other, holds: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Shape {
    Blue,
    Gray,
    Box,
    Vergence,
    Shield,
    Key,
    Lock,
    Pause,
    Screen,
    ToRight,
    ToLeft,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Shape(Shape),
    /// Words in a box, a line going up from it to a dot at the thing they name.
    Label(&'static str, f32),
    /// On the computer's screen.
    Words(&'static str),
    Mark,
}

/// Where: the middle of a label, the top left of all else.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece(What, f32, f32, f32);

pub struct Step {
    words: &'static str,
    pieces: Vec<Piece>,
}

impl Film {
    fn steps(&self) -> Vec<Step> {
        use Shape::*;
        use What::{Label, Mark, Words};
        let s = |shape, x, y, seen: bool| Piece(What::Shape(shape), x, y, f32::from(u8::from(seen)));
        match *self {
            Film::Take { other, holds } => {
                let at = |words, shield, gone: bool, there| Step {
                    words,
                    pieces: taken("The disk you choose", other, shield, holds && !gone, there),
                };
                let first = if holds {
                    "You choose a disk. What is on it now will be erased."
                } else {
                    "You choose a disk. Vergence takes all of it."
                };
                let last = if other == Other::None {
                    "\u{2026}and Vergence goes on it."
                } else {
                    "\u{2026}and Vergence goes on it. The other disk stays as it is."
                };
                let mut v = vec![at(first, false, false, None)];
                v.push(at("Nothing happens until you confirm at the very end.", true, false, None));
                if holds {
                    v.push(at("Then that disk is emptied\u{2026}", true, true, None));
                    v.push(at(last, true, true, Some(0.0)));
                } else {
                    v.push(at("Then that disk is prepared\u{2026}", true, true, None));
                    v.push(at(last, true, true, Some(0.0)));
                }
                v
            }
            Film::Work { at, other, holds } => {
                // It comes down as the system is copied, and stands once the disk starts.
                let down = |n: u8| (n >= 5).then(|| f32::from(9 - n.min(9)) * 7.0);
                let state = |n: u8| Step {
                    words: "",
                    pieces: taken("Vergence", other, other != Other::None, holds && n < 2, down(n)),
                };
                vec![state(at.saturating_sub(1)), state(at)]
            }
            Film::Start { windows_first, menu } => {
                // The mark is at the row that is chosen.
                let at = |words, windows: bool, left: bool, right: bool| Step {
                    words,
                    pieces: vec![
                        s(Blue, 24.0, 76.0, true),
                        Piece(Label("Windows", 0.0), 99.0, 170.0, 1.0),
                        s(Gray, 406.0, 76.0, true),
                        s(Vergence, 455.0, 37.0, true),
                        Piece(Label("Vergence", 0.0), 481.0, 170.0, 1.0),
                        s(Screen, 219.0, 20.0, true),
                        Piece(Mark, 236.0, if windows { 78.0 } else { 54.0 }, 1.0),
                        Piece(Words("Start:"), 244.0, 46.0, 0.7),
                        Piece(Words(if windows_first { "Windows" } else { "Vergence" }), 244.0, 68.0, 1.0),
                        Piece(
                            Words(if windows_first { "Vergence" } else { "Windows" }),
                            244.0,
                            92.0,
                            // Not in our menu, it is still in the computer's own list.
                            f32::from(u8::from(windows_first || menu || windows)),
                        ),
                        s(ToRight, if left { 172.0 } else { 150.0 }, 42.0, left),
                        s(ToLeft, if right { 366.0 } else { 388.0 }, 42.0, right),
                    ],
                };
                match (windows_first, menu) {
                    (true, _) => vec![
                        at("The computer is turned on, and starts as it does now.", false, false, false),
                        at("Do nothing, and Windows starts.", false, true, false),
                        at("Or open the computer's own start list and choose Vergence.", true, false, true),
                    ],
                    (false, true) => vec![
                        at("The computer is turned on. Vergence's menu waits a few seconds.", false, false, false),
                        at("Do nothing, and Vergence starts.", false, false, true),
                        at("Or choose Windows. It starts from its own disk, as always.", true, true, false),
                    ],
                    (false, false) => vec![
                        at("The computer is turned on. Vergence's menu waits a few seconds.", false, false, false),
                        at("Do nothing, and Vergence starts.", false, false, true),
                        at("Windows starts from the computer's own start list, as always.", true, true, false),
                    ],
                }
            }
            Film::Key => {
                let at = |words, key, pause, done| Step {
                    words,
                    pieces: vec![
                        s(Blue, 212.0, 86.0, true),
                        s(Lock, 262.0, 34.0, true),
                        s(Key, 40.0, if key { 54.0 } else { 34.0 }, key),
                        Piece(Label("Recovery key", 34.0), 84.0, 142.0, f32::from(u8::from(key))),
                        s(Pause, 324.0, 30.0, pause),
                        Piece(Label("Protection paused", 0.0), 452.0, 49.0, f32::from(u8::from(pause))),
                        s(Shield, 430.0, if done { 76.0 } else { 56.0 }, done),
                    ],
                };
                vec![
                    at("Windows is locked, and normally opens by itself.", false, false, false),
                    at("1. Get the key, and keep it somewhere other than this computer.", true, false, false),
                    at("2. Pause BitLocker in Windows, so that it does not ask.", true, true, false),
                    at("Then go on. Windows turns its protection back on by itself.", true, false, true),
                ]
            }
        }
    }

    /// The step a still picture shows: for the start, what happens unasked.
    fn rest(&self) -> usize {
        match self {
            Film::Start { .. } => 1,
            _ => self.steps().len() - 1,
        }
    }

    fn works(&self) -> bool {
        matches!(self, Film::Work { .. })
    }
}

/// Two disks, or one in the middle. `there`: Vergence, so far above its disk.
fn taken(name: &'static str, other: Other, shield: bool, full: bool, there: Option<f32>) -> Vec<Piece> {
    let on = |b: bool| f32::from(u8::from(b));
    let x = if other == Other::None { 212.0 } else { 366.0 };
    let mut v = Vec::new();
    if other != Other::None {
        let (shape, words) = match other {
            Other::Windows => (Shape::Blue, "Windows disk: not touched"),
            _ => (Shape::Gray, "Your other disk: not touched"),
        };
        v.extend([
            Piece(What::Shape(shape), 58.0, 76.0, 1.0),
            Piece(What::Label(words, 0.0), 133.0, 170.0, 1.0),
            Piece(What::Shape(Shape::Shield), 108.0, if shield { 30.0 } else { 8.0 }, on(shield)),
        ]);
    }
    v.extend([Piece(What::Shape(Shape::Gray), x, 76.0, 1.0), Piece(What::Label(name, 0.0), x + 75.0, 170.0, 1.0)]);
    let up = if full { 0.0 } else { -44.0 };
    for (dx, y) in [(36.0, 64.0), (70.0, 78.0), (70.0, 50.0)] {
        v.push(Piece(What::Shape(Shape::Box), x + dx, y + up, on(full)));
    }
    let above = there.map_or(-90.0, |h| -h);
    v.push(Piece(What::Shape(Shape::Vergence), x + 49.0, 58.0 + above, on(there.is_some())));
    v
}

// ---- the shapes ----

/// Around a shape's own size, for its outline.
const EDGE: f32 = 3.0;

const DRIVE: &str = r##"<path d="M0 34 70 0 150 30 80 66Z" fill="LID"/><path d="M0 34V54L80 87V66Z" fill="LEFT"/><path d="M150 30V50L80 87V66Z" fill="RIGHT"/><path d="M14 47 30 54M38 57.5 44 60" stroke="#fff" stroke-opacity=".6" stroke-width="3"/>"##;
const ARROW: &str = r#"<path d="M0 6H28V0L43 10 28 21V15H0Z" fill="LID"/>"#;

impl Shape {
    /// Its size, and what it is made of.
    fn drawn(self) -> ((f32, f32), String) {
        let drive = |lid: &str, left: &str, right: &str| {
            DRIVE.replace("LID", lid).replace("LEFT", left).replace("RIGHT", right)
        };
        match self {
            Shape::Blue => ((150.0, 87.0), drive("#9cc4ee", "#5d8fc9", "#4a78ad")),
            Shape::Gray => ((150.0, 87.0), drive("#d9dbe3", "#a9adbb", "#8f94a5")),
            Shape::Box => (
                (38.0, 32.0),
                r##"<path d="M0 9 18 0 38 8 20 17Z" fill="#e9c9a6"/><path d="M0 9V23L20 32V17Z" fill="#c99a6b"/><path d="M38 8V22L20 32V17Z" fill="#ad8055"/>"##.into(),
            ),
            Shape::Vergence => (
                (52.0, 47.0),
                r##"<path d="M0 12 24 0 52 11 28 24Z" fill="#8fa9ff"/><path d="M0 12V34L28 47V24Z" fill="#4b4fb5"/><path d="M52 11V33L28 47V24Z" fill="#373a93"/><path d="M7 21 13 36 21 29" fill="none" stroke="#fff" stroke-width="3.6"/>"##.into(),
            ),
            Shape::Shield => (
                (48.0, 56.0),
                r##"<path d="M24 0 48 8V26C48 41 37 50 24 56 11 50 0 41 0 26V8Z" fill="#7cc087"/><path d="M13 27 21 36 36 18" fill="none" stroke="#fff" stroke-width="5"/>"##.into(),
            ),
            Shape::Key => (
                (84.0, 39.0),
                r##"<path d="M34 15H84V26H76V34H67V26H60V32H52V26H34Z" fill="#f0b455"/><path d="M1 20A19 19 0 1 0 39 20 19 19 0 1 0 1 20ZM9 20A6 6 0 1 1 21 20 6 6 0 1 1 9 20Z" fill="#f0b455" fill-rule="evenodd"/>"##.into(),
            ),
            Shape::Lock => (
                (46.0, 54.0),
                r##"<path d="M10 22V13A13 13 0 0 1 36 13V22" fill="none" stroke-width="7"/><path d="M10 22V13A13 13 0 0 1 36 13V22" fill="none" stroke="#c9ccd6" stroke-width="2.6"/><rect x="2" y="21" width="42" height="32" rx="6" fill="#e07f6a"/><path d="M23 34V43" stroke-width="4.5"/>"##.into(),
            ),
            Shape::Pause => (
                (38.0, 38.0),
                r##"<circle cx="19" cy="19" r="18" fill="#fff"/><path d="M13.5 12V26M24.5 12V26" stroke="#5b84c4" stroke-width="5.5"/>"##.into(),
            ),
            Shape::Screen => (
                (140.0, 118.0),
                r##"<path d="M55 96 50 114H90L85 96Z" fill="#6c7084"/><path d="M36 115H104" stroke-width="5"/><rect width="140" height="96" rx="8" fill="#4a4f63"/><rect x="9" y="9" width="122" height="78" rx="4" fill="#20243a" stroke="none"/>"##.into(),
            ),
            Shape::ToRight => ((43.0, 21.0), ARROW.replace("LID", "#9cc4ee")),
            Shape::ToLeft => (
                (43.0, 21.0),
                format!(r#"<g transform="translate(43) scale(-1 1)">{}</g>"#, ARROW.replace("LID", "#8fa9ff")),
            ),
        }
    }

    fn picture(self, scale: f32, ink: Color) -> Option<Arc<Image>> {
        let ((w, h), body) = self.drawn();
        let (w, h) = (w + 2.0 * EDGE, h + 2.0 * EDGE);
        let px = |n: f32| (n * scale).round().max(1.0) as u32;
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="-{EDGE} -{EDGE} {w} {h}"><g stroke="#{:02x}{:02x}{:02x}" stroke-width="2.4" stroke-linejoin="round" stroke-linecap="round">{body}</g></svg>"##,
            ink.r, ink.g, ink.b
        );
        // Ours, and not a file of anyone's: decoded here.
        let p = vergence_decode::decode_bytes(svg.as_bytes(), Some((px(w), px(h)))).ok()?;
        let frame = p.frames.into_iter().next()?;
        Some(Arc::new(Image { width: p.width, height: p.height, rgba: frame.rgba }))
    }
}

// ---- the drawing ----

type Pictures = HashMap<(Shape, u32, bool), Option<Arc<Image>>>;

pub struct Art {
    film: Option<Film>,
    since: Instant,
    pub scale: f32,
    pictures: std::rc::Rc<RefCell<Pictures>>,
}

/// Which step, and how far its pieces have come from the one before.
#[derive(Debug, Clone, Copy, PartialEq)]
struct At(usize, f32);

impl Art {
    pub fn new() -> Art {
        Art { film: None, since: Instant::now(), scale: 1.0, pictures: Default::default() }
    }

    /// From its beginning, when it is another than is shown now.
    pub fn show(&mut self, film: Option<Film>) {
        if self.film != film {
            (self.film, self.since) = (film, Instant::now());
        }
    }

    fn at(film: &Film, steps: usize, gone: Duration, still: bool) -> At {
        let part = |d: Duration| ease_in_out((d.as_secs_f32() / MOVE.as_secs_f32()).min(1.0));
        if still {
            return At(film.rest(), 1.0);
        }
        if film.works() {
            return At(steps - 1, part(gone));
        }
        let n = (gone.as_millis() / STEP.as_millis()) as usize;
        if n >= steps * ROUNDS as usize {
            return At(steps - 1, 1.0);
        }
        At(n % steps, if n == 0 { 1.0 } else { part(gone - STEP * n as u32) })
    }

    pub fn moving(&self, still: bool) -> bool {
        let Some(f) = &self.film else { return false };
        Self::at(f, f.steps().len(), self.since.elapsed(), still).1 < 1.0
    }

    /// When the next step begins.
    pub fn next(&self, still: bool) -> Option<Instant> {
        let f = self.film.as_ref().filter(|f| !still && !f.works())?;
        let n = (self.since.elapsed().as_millis() / STEP.as_millis()) as u32 + 1;
        (n <= f.steps().len() as u32 * ROUNDS).then(|| self.since + STEP * n)
    }

    /// The drawing, and under it how far it is and the step's sentence.
    pub fn view<M: 'static>(&self, t: &Theme) -> Option<Element<M>> {
        let film = self.film.as_ref()?;
        let steps = film.steps();
        let At(n, part) = Self::at(film, steps.len(), self.since.elapsed(), t.reduced_motion);
        // The first comes after the last, when it is played again.
        let from = &steps[(n + steps.len() - 1) % steps.len()].pieces;
        let pieces: Vec<Piece> = from
            .iter()
            .zip(&steps[n].pieces)
            .map(|(a, b)| {
                // What was not there comes, and what goes does so, along its way.
                Piece(b.0, mix(a.1, b.1, part), mix(a.2, b.2, part), mix(a.3, b.3, part))
            })
            .collect();
        let (pictures, scale) = (self.pictures.clone(), self.scale);
        let said: Vec<&str> = steps.iter().map(|s| s.words).filter(|w| !w.is_empty()).collect();
        let picture = drawing(move |scene, fonts, r, t: &Theme| {
            let ground = if t.dark { Color::rgb(0x52, 0x57, 0x69) } else { Color::rgb(0xee, 0xee, 0xeb) };
            let edge = if t.dark { Color::rgb(0x6b, 0x72, 0x8c) } else { Color::rgb(0xc9, 0xd3, 0xea) };
            scene.fill_rounded(r, 12.0, ground).stroke(r, 12.0, 2.0, edge).push_clip(r, 12.0);
            let (x, y) = (r.x + (r.w - WIDE) / 2.0, r.y);
            for p in &pieces {
                place(scene, fonts, t, &mut pictures.borrow_mut(), scale, *p, x, y);
            }
            scene.pop_clip();
        })
        .height(Length::Fixed(HIGH))
        .name(said.join(" "));
        if said.is_empty() {
            return Some(picture);
        }
        let of = steps.len();
        let bars = drawing(move |scene, _, r, t: &Theme| {
            for i in 0..of {
                let bar = Rect::new(r.x + i as f32 * 31.0, r.y + (r.h - 4.0) / 2.0, 26.0, 4.0);
                scene.fill_rounded(bar, 2.0, if i <= n { t.accent } else { t.line });
            }
        })
        .width(Length::Fixed(of as f32 * 31.0))
        .height(Length::Fixed(20.0));
        let words = label(steps[n].words).weight(500).width(Length::FILL);
        Some(
            column(vec![picture, row(vec![bars, words]).spacing(12.0).width(Length::FILL)])
                .spacing(10.0)
                .width(Length::FILL),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn place(
    scene: &mut Scene,
    fonts: &mut Fonts,
    t: &Theme,
    pictures: &mut Pictures,
    scale: f32,
    Piece(what, x, y, seen): Piece,
    left: f32,
    top: f32,
) {
    if seen < 0.01 {
        return;
    }
    let (x, y) = (left + x, top + y);
    let ink = if t.dark { Color::rgb(0x14, 0x16, 0x20) } else { Color::rgb(0x2a, 0x2d, 0x38) };
    let from = scene.commands.len();
    let mut write = |scene: &mut Scene, size: f32, weight, color, at: Point, words: &str, middle: bool| {
        let Some(face) = fonts.face(&t.font, weight, false).or_else(|| fonts.face("sans-serif", weight, false)) else {
            return 0.0;
        };
        let wide = fonts.layout(face, size, words).1;
        let at = Point::new(at.x - if middle { wide / 2.0 } else { 0.0 }, at.y);
        if color != Color::rgba(0, 0, 0, 0) {
            vergence_render::text(scene, fonts, face, size, color, at, words);
        }
        wide
    };
    match what {
        What::Shape(s) => {
            let key = (s, (scale * 100.0) as u32, t.dark);
            if let Some(p) = pictures.entry(key).or_insert_with(|| s.picture(scale, ink)) {
                let id = scene.image(p.clone());
                let at = Rect::new(x - EDGE, y - EDGE, p.width as f32 / scale, p.height as f32 / scale);
                scene.draw_image(id, at, seen);
            }
            return;
        }
        What::Label(words, up) => {
            let wide = write(scene, 12.0, 600, Color::rgba(0, 0, 0, 0), Point::new(x, y), words, true) + 20.0;
            if up > 0.0 {
                let line = Color::rgb(0x77, 0x79, 0x8a);
                scene.line(Point::new(x, y), Point::new(x - 8.0, y - 12.0 - up), 1.5, line);
                scene.fill_rounded(Rect::new(x - 11.5, y - 15.5 - up, 7.0, 7.0), 3.5, ink);
            }
            let r = Rect::new(x - wide / 2.0, y - 11.0, wide, 22.0);
            scene.fill_rounded(r, 7.0, Color::rgb(0xff, 0xff, 0xff));
            scene.stroke(r, 7.0, 1.5, Color::rgb(0x77, 0x79, 0x8a));
            write(scene, 12.0, 600, Color::rgb(0x2a, 0x2d, 0x38), Point::new(x, y + 4.5), words, true);
        }
        What::Words(words) => {
            write(scene, 11.5, 600, Color::rgb(0xff, 0xff, 0xff), Point::new(x, y), words, false);
        }
        What::Mark => {
            scene.fill_rounded(Rect::new(x, y, 106.0, 20.0), 4.0, Color::rgb(0x5b, 0x84, 0xc4));
        }
    }
    if seen < 0.99 {
        scene.fade_from(from, seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Film> {
        let mut v = vec![Film::Key];
        for other in [Other::None, Other::Windows, Other::Disk] {
            v.extend([true, false].map(|holds| Film::Take { other, holds }));
            v.extend((0..=9).map(|at| Film::Work { at, other, holds: at % 2 == 0 }));
        }
        for menu in [true, false] {
            v.extend([true, false].map(|windows_first| Film::Start { windows_first, menu }));
        }
        v
    }

    #[test]
    fn each_step_has_the_pieces_of_the_one_before() {
        for f in all() {
            let steps = f.steps();
            assert!(steps.len() > 1);
            for s in &steps {
                let kinds = |s: &Step| s.pieces.iter().map(|p| p.0).collect::<Vec<_>>();
                assert_eq!(kinds(s), kinds(&steps[0]), "{f:?}");
                assert!(s.pieces.iter().all(|p| (0.0..WIDE).contains(&p.1)), "{f:?}");
            }
        }
    }

    #[test]
    fn it_is_played_twice_and_rests() {
        let at = |ms| Art::at(&Film::Key, 4, Duration::from_millis(ms), false);
        assert_eq!((at(0), at(3599)), (At(0, 1.0), At(0, 1.0)));
        assert!(at(3650).0 == 1 && at(3650).1 < 0.1);
        assert_eq!((at(4600), at(14400).0), (At(1, 1.0), 0));
        assert_eq!(at(3600 * 8), At(3, 1.0));
        assert_eq!(Art::at(&Film::Key, 4, Duration::ZERO, true), At(3, 1.0), "reduced motion");
        let mut a = Art::new();
        assert!(a.next(false).is_none() && !a.moving(false));
        a.show(Some(Film::Key));
        assert!(a.next(false).is_some() && a.next(true).is_none() && !a.moving(false));
        a.show(Some(Film::Work { at: 5, other: Other::None, holds: true }));
        assert!(a.moving(false) && !a.moving(true) && a.next(false).is_none());
    }

    #[test]
    fn every_shape_is_drawn() {
        use Shape::*;
        for s in [Blue, Gray, Box, Vergence, Shield, Key, Lock, Pause, Screen, ToRight, ToLeft] {
            let p = s.picture(2.0, Color::rgb(0, 0, 0)).unwrap();
            let ((w, h), _) = s.drawn();
            assert_eq!((p.width, p.height), ((w * 2.0) as u32 + 12, (h * 2.0) as u32 + 12), "{s:?}");
            assert!(p.rgba.chunks(4).filter(|c| c[3] > 200).count() * 5 > (p.width * p.height) as usize, "{s:?}");
        }
    }
}
