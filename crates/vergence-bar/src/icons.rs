//! The tools' icons (files milestone 1, step 7), one set drawn as lines on a
//! 16-unit square: the toolkit's toolbar and the server's bar row draw the
//! same pictures, so a tool looks the same wherever it stands.

use vergence_scene::{Color, Point, Rect, Scene};

/// The icons, as the bus names them (`vergence_protocol::window::ToolIcon`):
/// a program asks for one in its bar row by the same name it draws in its
/// toolbar.
pub use vergence_protocol::window::ToolIcon as Icon;

/// Draws `which` at `size` points, centered in `r`, in `ink`; `dim` for a tool
/// that cannot be used now (the filled star keeps `ink` then, not `accent`).
pub fn draw(scene: &mut Scene, which: Icon, r: Rect, size: f32, ink: Color, accent: Color, dim: bool) {
    let k = size / 16.0;
    let (ox, oy) = (r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0);
    let p = |x: f32, y: f32| Point::new(ox + x * k, oy + y * k);
    let w = 1.4f32.max(1.25 * k);
    macro_rules! line {
        ($a:expr, $b:expr) => {{
            let (a, b): ((f32, f32), (f32, f32)) = ($a, $b);
            scene.line(p(a.0, a.1), p(b.0, b.1), w, ink);
        }};
    }
    let rect = |x: f32, y: f32, ww: f32, hh: f32| Rect::new(ox + x * k, oy + y * k, ww * k, hh * k);
    match which {
        Icon::Back | Icon::Previous => {
            line!((10.5, 3.0), (5.5, 8.0));
            line!((5.5, 8.0), (10.5, 13.0));
        }
        Icon::Forward | Icon::Next => {
            line!((5.5, 3.0), (10.5, 8.0));
            line!((10.5, 8.0), (5.5, 13.0));
        }
        Icon::Up => {
            line!((3.0, 10.5), (8.0, 5.5));
            line!((8.0, 5.5), (13.0, 10.5));
        }
        Icon::List => {
            for y in [4.0, 8.0, 12.0] {
                line!((2.5, y), (3.5, y));
                line!((5.5, y), (13.5, y));
            }
        }
        Icon::Tree => {
            line!((2.5, 3.5), (13.5, 3.5));
            line!((4.5, 3.5), (4.5, 12.5));
            line!((4.5, 8.0), (13.5, 8.0));
            line!((4.5, 12.5), (13.5, 12.5));
        }
        Icon::Play => {
            line!((5.0, 3.0), (13.0, 8.0));
            line!((13.0, 8.0), (5.0, 13.0));
            line!((5.0, 13.0), (5.0, 3.0));
        }
        Icon::SkipBack => {
            line!((4.0, 3.5), (4.0, 12.5));
            line!((12.5, 3.5), (6.0, 8.0));
            line!((6.0, 8.0), (12.5, 12.5));
            line!((12.5, 12.5), (12.5, 3.5));
        }
        Icon::SkipForward => {
            line!((12.0, 3.5), (12.0, 12.5));
            line!((3.5, 3.5), (10.0, 8.0));
            line!((10.0, 8.0), (3.5, 12.5));
            line!((3.5, 12.5), (3.5, 3.5));
        }
        Icon::Pause => {
            scene.stroke(rect(4.0, 3.5, 2.5, 9.0), 0.5 * k, w, ink);
            scene.stroke(rect(9.5, 3.5, 2.5, 9.0), 0.5 * k, w, ink);
        }
        Icon::Sound | Icon::Muted => {
            line!((2.5, 6.0), (5.0, 6.0));
            line!((5.0, 6.0), (8.5, 3.0));
            line!((8.5, 3.0), (8.5, 13.0));
            line!((8.5, 13.0), (5.0, 10.0));
            line!((5.0, 10.0), (2.5, 10.0));
            line!((2.5, 10.0), (2.5, 6.0));
            if which == Icon::Muted {
                line!((10.5, 6.0), (14.0, 10.0));
                line!((14.0, 6.0), (10.5, 10.0));
            } else {
                line!((11.0, 5.5), (12.5, 8.0));
                line!((12.5, 8.0), (11.0, 10.5));
            }
        }
        Icon::Fullscreen => {
            // Two arrows pulling the corners apart: Fit is the four corners,
            // and the two must not be taken for each other side by side.
            for (x, y, d) in [(13.5f32, 2.5f32, 1.0f32), (2.5, 13.5, -1.0)] {
                line!((x - 4.5 * d, y + 4.5 * d), (x, y));
                line!((x, y), (x - 4.0 * d, y));
                line!((x, y), (x, y + 4.0 * d));
            }
        }
        Icon::Grid => {
            for (x, y) in [(2.5, 2.5), (9.0, 2.5), (2.5, 9.0), (9.0, 9.0)] {
                scene.stroke(rect(x, y, 4.5, 4.5), 1.0 * k, w, ink);
            }
        }
        Icon::Pane => {
            scene.stroke(rect(2.0, 3.0, 12.0, 10.0), 1.5 * k, w, ink);
            line!((9.5, 3.0), (9.5, 13.0));
        }
        Icon::Search => {
            scene.stroke(rect(2.5, 2.5, 8.0, 8.0), 4.0 * k, w, ink);
            line!((9.3, 9.3), (13.5, 13.5));
        }
        Icon::NewFolder => {
            line!((2.0, 4.0), (6.0, 4.0));
            line!((6.0, 4.0), (7.5, 5.5));
            line!((7.5, 5.5), (14.0, 5.5));
            line!((14.0, 5.5), (14.0, 13.0));
            line!((14.0, 13.0), (2.0, 13.0));
            line!((2.0, 13.0), (2.0, 4.0));
            line!((8.0, 7.5), (8.0, 11.5));
            line!((6.0, 9.5), (10.0, 9.5));
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            scene.stroke(rect(2.0, 2.0, 9.0, 9.0), 4.5 * k, w, ink);
            line!((9.8, 9.8), (14.0, 14.0));
            line!((4.5, 6.5), (8.5, 6.5));
            if which == Icon::ZoomIn {
                line!((6.5, 4.5), (6.5, 8.5));
            }
        }
        Icon::Fit => {
            for (sx, sy) in [(1.0f32, 1.0f32), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                let (cx, cy) = (8.0 - sx * 5.5, 8.0 - sy * 5.5);
                line!((cx, cy), (cx + sx * 3.0, cy));
                line!((cx, cy), (cx, cy + sy * 3.0));
            }
        }
        Icon::Actual => {
            line!((4.0, 4.5), (5.5, 3.5));
            line!((5.5, 3.5), (5.5, 12.5));
            line!((10.0, 4.5), (11.5, 3.5));
            line!((11.5, 3.5), (11.5, 12.5));
            // Heavy enough to read as a colon at scale 1 (lighter, it read "11").
            scene.fill_rounded(rect(7.15, 5.3, 1.8, 1.8), 0.9 * k, ink);
            scene.fill_rounded(rect(7.15, 9.2, 1.8, 1.8), 0.9 * k, ink);
        }
        Icon::TurnLeft | Icon::TurnRight => {
            // A rounded arrow: three sides of a square, the head at the open end.
            let m = if which == Icon::TurnRight { -1.0 } else { 1.0 };
            let x = |v: f32| if m < 0.0 { 16.0 - v } else { v };
            line!((x(12.5), 13.0), (x(12.5), 6.0));
            line!((x(12.5), 6.0), (x(10.5), 4.0));
            line!((x(10.5), 4.0), (x(5.0), 4.0));
            line!((x(5.0), 4.0), (x(7.5), 1.5));
            line!((x(5.0), 4.0), (x(7.5), 6.5));
            line!((x(3.5), 9.0), (x(3.5), 13.0));
            line!((x(3.5), 13.0), (x(9.5), 13.0));
            line!((x(9.5), 13.0), (x(9.5), 9.0));
            line!((x(9.5), 9.0), (x(3.5), 9.0));
        }
        Icon::Reload => {
            // From the top right round to the right, three quarters of a circle.
            let (cx, cy, rr) = (8.0f32, 8.5f32, 5.0f32);
            let pt = |deg: f32| (cx + rr * deg.to_radians().cos(), cy - rr * deg.to_radians().sin());
            let steps = 14;
            for i in 0..steps {
                let a = 60.0 + 280.0 * i as f32 / steps as f32;
                let b = 60.0 + 280.0 * (i + 1) as f32 / steps as f32;
                line!(pt(a), pt(b));
            }
            // The arrowhead at the start, pointing on round.
            let tip = pt(60.0);
            line!(tip, (tip.0 - 3.2, tip.1 - 0.6));
            line!(tip, (tip.0 + 0.4, tip.1 + 3.1));
        }
        Icon::Shield => {
            line!((8.0, 1.5), (13.5, 3.5));
            line!((13.5, 3.5), (13.0, 8.5));
            line!((13.0, 8.5), (8.0, 14.5));
            line!((8.0, 14.5), (3.0, 8.5));
            line!((3.0, 8.5), (2.5, 3.5));
            line!((2.5, 3.5), (8.0, 1.5));
        }
        Icon::Star | Icon::StarFilled => {
            // Five points round (8, 8.4), the inner corners between them.
            let corner = |i: usize| {
                let a = (-90.0 + 36.0 * i as f32).to_radians();
                let r = if i.is_multiple_of(2) { 6.8 } else { 2.9 };
                (8.0 + r * a.cos(), 8.4 + r * a.sin())
            };
            let ink = if which == Icon::StarFilled && !dim { accent } else { ink };
            if which == Icon::StarFilled {
                // Filled by strokes from the middle to every edge, close
                // enough together to leave no gap at any size.
                for i in 0..10 {
                    let (a, b) = (corner(i), corner(i + 1));
                    for s in 0..=6 {
                        let f = s as f32 / 6.0;
                        let q = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                        scene.line(p(8.0, 8.4), p(q.0, q.1), w, ink);
                    }
                }
            }
            for i in 0..10 {
                let (a, b) = (corner(i), corner(i + 1));
                scene.line(p(a.0, a.1), p(b.0, b.1), w, ink);
            }
        }
        Icon::More => {
            for x in [3.0, 8.0, 13.0] {
                scene.fill_rounded(rect(x - 1.1, 6.9, 2.2, 2.2), 1.1 * k, ink);
            }
        }
        Icon::Crop => {
            line!((4.5, 1.5), (4.5, 11.5));
            line!((4.5, 11.5), (14.5, 11.5));
            line!((1.5, 4.5), (11.5, 4.5));
            line!((11.5, 4.5), (11.5, 14.5));
        }
        Icon::Info => {
            scene.stroke(rect(1.5, 1.5, 13.0, 13.0), 6.5 * k, w, ink);
            line!((8.0, 7.0), (8.0, 11.5));
            scene.fill_rounded(rect(7.4, 4.0, 1.2, 1.2), 0.6 * k, ink);
        }
        Icon::Trash => {
            line!((2.5, 4.0), (13.5, 4.0));
            line!((6.0, 4.0), (6.5, 2.0));
            line!((6.5, 2.0), (9.5, 2.0));
            line!((9.5, 2.0), (10.0, 4.0));
            line!((4.0, 4.0), (5.0, 14.0));
            line!((5.0, 14.0), (11.0, 14.0));
            line!((11.0, 14.0), (12.0, 4.0));
        }
        Icon::Open => {
            line!((2.0, 4.0), (6.0, 4.0));
            line!((6.0, 4.0), (7.5, 5.5));
            line!((7.5, 5.5), (12.0, 5.5));
            line!((12.0, 5.5), (12.0, 7.0));
            line!((2.0, 4.0), (2.0, 13.0));
            line!((2.0, 13.0), (12.5, 13.0));
            line!((12.5, 13.0), (14.5, 7.0));
            line!((14.5, 7.0), (4.5, 7.0));
            line!((4.5, 7.0), (2.0, 13.0));
        }
        Icon::Hidden => {
            // An eye.
            line!((1.5, 8.0), (5.0, 4.5));
            line!((5.0, 4.5), (11.0, 4.5));
            line!((11.0, 4.5), (14.5, 8.0));
            line!((14.5, 8.0), (11.0, 11.5));
            line!((11.0, 11.5), (5.0, 11.5));
            line!((5.0, 11.5), (1.5, 8.0));
            scene.stroke(rect(6.0, 6.0, 4.0, 4.0), 2.0 * k, w, ink);
        }
        Icon::PutBack => {
            // The head pointing left at the top, the shaft round and down.
            line!((2.5, 6.0), (5.5, 3.0));
            line!((2.5, 6.0), (5.5, 9.0));
            line!((2.5, 6.0), (10.0, 6.0));
            line!((10.0, 6.0), (12.5, 7.5));
            line!((12.5, 7.5), (13.5, 10.0));
            line!((13.5, 10.0), (12.5, 12.5));
            line!((12.5, 12.5), (10.0, 13.5));
            line!((10.0, 13.5), (6.0, 13.5));
        }
        Icon::Remove => {
            line!((4.0, 4.0), (12.0, 12.0));
            line!((12.0, 4.0), (4.0, 12.0));
        }
        Icon::Eject => {
            line!((3.0, 10.0), (8.0, 4.0));
            line!((8.0, 4.0), (13.0, 10.0));
            line!((13.0, 10.0), (3.0, 10.0));
            line!((3.0, 13.0), (13.0, 13.0));
        }
        Icon::FitWidth => {
            line!((1.5, 8.0), (14.5, 8.0));
            line!((1.5, 8.0), (4.0, 5.5));
            line!((1.5, 8.0), (4.0, 10.5));
            line!((14.5, 8.0), (12.0, 5.5));
            line!((14.5, 8.0), (12.0, 10.5));
            line!((1.5, 3.0), (1.5, 13.0));
            line!((14.5, 3.0), (14.5, 13.0));
        }
        Icon::OnePage => {
            scene.stroke(rect(4.0, 2.0, 8.0, 12.0), 1.0 * k, w, ink);
        }
        Icon::Continuous => {
            scene.stroke(rect(4.0, 1.0, 8.0, 6.0), 1.0 * k, w, ink);
            scene.stroke(rect(4.0, 9.0, 8.0, 6.0), 1.0 * k, w, ink);
        }
        Icon::TwoPages => {
            scene.stroke(rect(1.5, 3.0, 6.0, 10.0), 1.0 * k, w, ink);
            scene.stroke(rect(8.5, 3.0, 6.0, 10.0), 1.0 * k, w, ink);
        }
        Icon::Hand => {
            // Four fingers up, the thumb out to the left, the palm below.
            for (x, top) in [(5.5, 4.0), (7.5, 2.5), (9.5, 3.0), (11.5, 4.5)] {
                line!((x, top), (x, 9.0));
            }
            line!((5.5, 9.0), (3.0, 7.5));
            line!((3.0, 7.5), (5.0, 12.0));
            line!((5.0, 12.0), (7.0, 14.0));
            line!((7.0, 14.0), (11.0, 14.0));
            line!((11.0, 14.0), (12.5, 11.5));
            line!((12.5, 11.5), (11.5, 9.0));
            line!((11.5, 4.5), (12.5, 11.5));
        }
        Icon::TextSelect => {
            line!((8.0, 3.0), (8.0, 13.0));
            line!((5.5, 2.5), (7.0, 3.0));
            line!((7.0, 3.0), (9.0, 3.0));
            line!((9.0, 3.0), (10.5, 2.5));
            line!((5.5, 13.5), (7.0, 13.0));
            line!((7.0, 13.0), (9.0, 13.0));
            line!((9.0, 13.0), (10.5, 13.5));
        }
    }
}
