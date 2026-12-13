//! A part chooser by itself (the display suite's 134-part-chooser): a
//! drawing with a part marked in its middle, the pointer's shape the
//! toolkit's (the crosshair outside, the hand inside, arrows on the edges).
//! Its presses go on to the program, as a crop's do in Close-Up; the title
//! counts them.
//! `cargo run --release -p vergence-widgets --example vchooser`.
use std::cell::Cell;
use std::rc::Rc;
use vergence_scene::{Color, Rect};
use vergence_ui::Edges;
use vergence_widgets::{Element, Input, Length, Over, Program, Theme, Window, drawing, run};

/// How near an edge the pointer takes hold of it, in points.
const REACH: f32 = 6.0;

/// The part: the middle half of the drawing.
fn part(r: Rect) -> Rect {
    Rect::new(r.w * 0.25, r.h * 0.25, r.w * 0.5, r.h * 0.5)
}

/// What a point (in the drawing's own coordinates) is over.
fn over(r: Rect, x: f32, y: f32) -> Over {
    let p = part(r);
    let near = |a: f32, b: f32| (a - b).abs() <= REACH;
    let across = x >= p.x - REACH && x <= p.x + p.w + REACH;
    let down = y >= p.y - REACH && y <= p.y + p.h + REACH;
    let edges = Edges {
        left: near(x, p.x) && down,
        right: near(x, p.x + p.w) && down,
        top: near(y, p.y) && across,
        bottom: near(y, p.y + p.h) && across,
    };
    if edges != Edges::default() {
        Over::Edge(edges)
    } else if x > p.x && x < p.x + p.w && y > p.y && y < p.y + p.h {
        Over::Inside
    } else {
        Over::Outside
    }
}

struct Chooser {
    area: Rc<Cell<Rect>>,
    presses: u32,
}

impl Program for Chooser {
    type Message = ();
    fn title(&self) -> String {
        format!("Part chooser, {} presses", self.presses)
    }
    fn app_id(&self) -> String {
        "vchooser".into()
    }
    fn view(&self, _: &Theme) -> Element<()> {
        let area = self.area.clone();
        let size = self.area.clone();
        drawing(move |scene, _, r, _| {
            area.set(r);
            scene.fill(r, Color::rgb(0x30, 0x30, 0x34));
            let p = part(Rect::new(0.0, 0.0, r.w, r.h));
            scene.fill(Rect::new(r.x + p.x, r.y + p.y, p.w, p.h), Color::rgb(0x5a, 0x8f, 0xd8));
        })
        .part_chooser(move |x, y| {
            let r = size.get();
            over(Rect::new(0.0, 0.0, r.w, r.h), x, y)
        })
        .width(Length::FILL)
        .height(Length::FILL)
    }
    fn update(&mut self, _: (), _: &mut Window) {}
    fn input(&mut self, input: &Input, _: &mut Window) -> bool {
        if let Input::Button { pressed: true, .. } = input {
            self.presses += 1;
            return true;
        }
        false
    }
}

fn main() -> std::io::Result<()> {
    run(Chooser { area: Rc::new(Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0))), presses: 0 }, (600, 400))
}
