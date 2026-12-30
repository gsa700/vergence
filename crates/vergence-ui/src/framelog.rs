//! Each picture a window sends, summed up, for the suite's pre-echo checks
//! (perception milestone 1, step 7; whitepaper principle 9): with
//! VERGENCE_FRAME_LOG set to a file, every picture appends one JSON line:
//! the window, the picture's number and time, whether it answers input or is
//! one of a motion's frames, the window's size, and what it draws: each run
//! of text and each image, by a key for its content and where it stands
//! (images also how big), and the totals. A blank or half-drawn picture
//! between two whole ones, or the same text or picture moved with nothing to
//! answer, is then plain to tools/display-suite/preecho.py. Nothing is
//! written otherwise, and what the text says is never written (only a hash
//! of its glyphs).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use vergence_scene::{Command, Scene};

/// The most items one line lists (a long page: the first ones).
const MOST_ITEMS: usize = 400;

fn file() -> Option<&'static Mutex<std::fs::File>> {
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    FILE.get_or_init(|| {
        let path = std::env::var_os("VERGENCE_FRAME_LOG")?;
        std::fs::OpenOptions::new().create(true).append(true).open(path).ok().map(Mutex::new)
    })
    .as_ref()
}

/// Whether pictures are being logged.
pub(crate) fn on() -> bool {
    file().is_some()
}

/// One picture of window `window`: its line.
pub(crate) fn log(window: u32, number: u64, moving: bool, input: bool, scene: &Scene) {
    let Some(f) = file() else { return };
    let line = line(window, number, moving, input, scene, now_ms());
    if let Ok(mut f) = f.lock() {
        let _ = f.write_all(line.as_bytes());
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// The line for a picture (one JSON object and a newline).
pub(crate) fn line(window: u32, number: u64, moving: bool, input: bool, scene: &Scene, ms: u128) -> String {
    let (mut glyphs, mut image_area) = (0usize, 0f64);
    let mut txt = Vec::new();
    let mut img = Vec::new();
    for c in &scene.commands {
        match c {
            Command::Glyphs { font, size, origin, glyphs: g, .. } => {
                glyphs += g.len();
                if txt.len() < MOST_ITEMS && !g.is_empty() {
                    let mut h = DefaultHasher::new();
                    (font, size.to_bits()).hash(&mut h);
                    for gl in g {
                        gl.id.hash(&mut h);
                    }
                    txt.push(format!("[\"{:016x}\",{:.1},{:.1}]", h.finish(), origin.x, origin.y));
                }
            }
            Command::Cells { cells, .. } => glyphs += cells.len(),
            Command::Image { image, rect, opacity } => {
                if *opacity <= 0.0 {
                    continue;
                }
                // What shows of it: within the window (a page taller than the
                // view counts only as far as the view).
                let (x0, y0) = (rect.x.max(0.0), rect.y.max(0.0));
                let (x1, y1) = ((rect.x + rect.w).min(scene.width), (rect.y + rect.h).min(scene.height));
                image_area += ((x1 - x0).max(0.0) * (y1 - y0).max(0.0)) as f64;
                if img.len() < MOST_ITEMS {
                    let key = scene.images.get(*image as usize).map_or(0, |i| image_key(i));
                    img.push(format!("[\"{key:016x}\",{:.1},{:.1},{:.1},{:.1}]", rect.x, rect.y, rect.w, rect.h));
                }
            }
            _ => {}
        }
    }
    format!(
        "{{\"win\":{window},\"n\":{number},\"ms\":{ms},\"moving\":{moving},\"input\":{input},\"w\":{:.1},\"h\":{:.1},\"glyphs\":{glyphs},\"imgarea\":{image_area:.0},\"txt\":[{}],\"img\":[{}]}}\n",
        scene.width,
        scene.height,
        txt.join(","),
        img.join(",")
    )
}

/// An image's key: its size and a sample of its pixels (every 4 KiB), so
/// the same picture keeps its key and another seldom shares it, without
/// reading all of a large one.
fn image_key(i: &vergence_scene::Image) -> u64 {
    let mut h = DefaultHasher::new();
    (i.width, i.height).hash(&mut h);
    for b in i.rgba.iter().step_by(4096) {
        b.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vergence_scene::{Color, Glyph, Image, Point, Rect};

    #[test]
    fn a_line_says_what_is_drawn_and_where_never_what_it_says() {
        let mut s = Scene::new(400.0, 300.0);
        let font = s.font("sans-serif", 400, false);
        s.commands.push(Command::Glyphs {
            font,
            size: 12.0,
            color: Color::rgb(0, 0, 0),
            origin: Point::new(10.0, 20.0),
            glyphs: vec![Glyph { id: 5, x: 0.0, y: 0.0 }, Glyph { id: 7, x: 6.0, y: 0.0 }].into(),
        });
        s.images.push(Arc::new(Image { width: 2, height: 2, rgba: vec![9; 16] }));
        s.commands.push(Command::Image { image: 0, rect: Rect::new(0.0, 40.0, 200.0, 100.0), opacity: 1.0 });
        let l = line(3, 7, false, true, &s, 1000);
        assert!(l.starts_with("{\"win\":3,\"n\":7,\"ms\":1000,\"moving\":false,\"input\":true,\"w\":400.0,\"h\":300.0,\"glyphs\":2,\"imgarea\":20000,"));
        assert!(l.contains(",10.0,20.0]") && l.contains(",0.0,40.0,200.0,100.0]"));
        assert!(l.ends_with("]}\n"));
        // The same text at another place keeps its key; other text has another.
        let key = |l: &str| l.split("\"txt\":[[\"").nth(1).unwrap()[..16].to_string();
        let mut moved = s.clone();
        if let Command::Glyphs { origin, .. } = &mut moved.commands[0] {
            *origin = Point::new(10.0, 60.0);
        }
        assert_eq!(key(&l), key(&line(3, 8, false, false, &moved, 1016)));
        let mut other = s.clone();
        if let Command::Glyphs { glyphs, .. } = &mut other.commands[0] {
            glyphs[0].id = 6;
        }
        assert_ne!(key(&l), key(&line(3, 8, false, false, &other, 1016)));
    }

    #[test]
    fn an_image_counts_only_as_far_as_the_window() {
        let mut s = Scene::new(400.0, 300.0);
        s.images.push(Arc::new(Image { width: 2, height: 2, rgba: vec![9; 16] }));
        // A page taller than the window, half above it: 400 x 200 shows.
        s.commands.push(Command::Image { image: 0, rect: Rect::new(0.0, -400.0, 400.0, 600.0), opacity: 1.0 });
        // One wholly below it: nothing shows.
        s.commands.push(Command::Image { image: 0, rect: Rect::new(0.0, 300.0, 400.0, 600.0), opacity: 1.0 });
        assert!(line(1, 1, false, false, &s, 0).contains("\"imgarea\":80000,"));
    }
}
