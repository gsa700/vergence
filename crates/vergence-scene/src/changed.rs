//! What changed between two scenes of the same window: nothing, some
//! regions, or too much to tell (redraw it all). A renderer that keeps the
//! last picture redraws only the regions, clipped, with every command, so a
//! text cursor's blink costs a cell instead of the window.
//!
//! The answer may be larger than what really changed, never smaller: when
//! unsure it says [`Changed::All`]. Regions are in the scene's reference
//! units, with room for antialiasing and glyphs drawn past their cells.

use std::sync::Arc;

use crate::{Command, Rect, Scene};

/// What differs between two scenes.
#[derive(Debug, Clone, PartialEq)]
pub enum Changed {
    Nothing,
    /// Only these regions (reference units, inside the scene).
    Regions(Vec<Rect>),
    /// Redraw the whole scene.
    All,
}

/// Past this share of the window, a full redraw costs about the same.
const MOST: f32 = 0.6;
/// More regions than this are merged into one around them all.
const MAX_REGIONS: usize = 64;
/// How far ahead the two lists are searched for where they agree again.
const AHEAD: usize = 8;
/// Room for antialiasing around anything that changed, in reference units.
const EDGE: f32 = 1.0;

/// What changed from `old` to `new` (see the module's comment).
pub fn changed(old: &Scene, new: &Scene) -> Changed {
    if old.width != new.width
        || old.height != new.height
        || old.fonts != new.fonts
        || old.images.len() != new.images.len()
        || old.images.iter().zip(&new.images).any(|(a, b)| !Arc::ptr_eq(a, b) && a != b)
    {
        return Changed::All;
    }
    // A blur reads what is around it: anything changing near one changes it.
    if new.commands.iter().any(|c| matches!(c, Command::PushBlur { .. })) {
        return if old.commands == new.commands { Changed::Nothing } else { Changed::All };
    }
    let mut regions: Vec<Rect> = Vec::new();
    // The two lists walked together: what stands in both, in the same order,
    // draws the same; what is in one alone changed where it draws. A highlight
    // that leaves one row and comes to another moves every command between
    // them along by one, and none of those changed.
    let (olds, news) = (&old.commands, &new.commands);
    let clips = |c: &Command| matches!(c, Command::PushClip { .. } | Command::PopClip | Command::PopBlur);
    let (mut i, mut j) = (0, 0);
    while i < olds.len() || j < news.len() {
        if let (Some(a), Some(b)) = (olds.get(i), news.get(j)) {
            if a == b {
                (i, j) = (i + 1, j + 1);
                continue;
            }
            if cells_changed(a, b, &mut regions) {
                (i, j) = (i + 1, j + 1);
                continue;
            }
        }
        // The nearest place where the lists agree again.
        let (left, right) = (&olds[i..], &news[j..]);
        let (gone, came) = (1..=2 * AHEAD)
            .flat_map(|n| (0..=n).map(move |g| (g, n - g)))
            .find(|&(g, c)| g <= AHEAD && c <= AHEAD && left.get(g).is_some() && left.get(g) == right.get(c))
            .unwrap_or((left.len().min(1), right.len().min(1)));
        for c in left[..gone].iter().chain(&right[..came]) {
            if clips(c) {
                return Changed::All;
            }
            regions.push(bounds(c));
        }
        (i, j) = (i + gone, j + came);
        if regions.len() > 4 * MAX_REGIONS {
            regions = vec![around(&regions)];
        }
    }
    if regions.is_empty() {
        return Changed::Nothing;
    }
    let scene = Rect::new(0.0, 0.0, new.width, new.height);
    let mut regions: Vec<Rect> = regions.iter().filter_map(|r| clip(grow(*r, EDGE), scene)).collect();
    if regions.len() > MAX_REGIONS {
        regions = vec![around(&regions)];
    }
    let area: f32 = regions.iter().map(|r| r.w * r.h).sum();
    let all = around(&regions);
    if area >= MOST * new.width * new.height || all.w * all.h >= MOST * new.width * new.height && regions.len() == 1 {
        return Changed::All;
    }
    Changed::Regions(regions)
}

/// Two grids of cells of the same shape: the cells that differ, added to
/// `regions`. False if they are not that.
fn cells_changed(a: &Command, b: &Command, regions: &mut Vec<Rect>) -> bool {
    let (
        Command::Cells { origin: o1, cell_w: w1, cell_h: h1, baseline: b1, size: s1, columns: c1, cells: x1 },
        Command::Cells { origin: o2, cell_w: w2, cell_h: h2, baseline: b2, size: s2, columns: c2, cells: x2 },
    ) = (a, b)
    else {
        return false;
    };
    if o1 != o2 || w1 != w2 || h1 != h2 || b1 != b2 || s1 != s2 || c1 != c2 || x1.len() != x2.len() {
        return false;
    }
    let columns = (*c1).max(1) as usize;
    for (i, (p, q)) in x1.iter().zip(x2).enumerate() {
        if p != q {
            let (col, row) = ((i % columns) as f32, (i / columns) as f32);
            // One cell either side: a glyph may reach into its neighbors.
            regions.push(Rect::new(o1.x + (col - 1.0) * w1, o1.y + row * h1, 3.0 * w1, *h1));
        }
    }
    true
}

/// Where a command may draw, generously.
fn bounds(c: &Command) -> Rect {
    match c {
        Command::Fill { rect, .. } | Command::Image { rect, .. } => *rect,
        Command::Stroke { rect, width, .. } => grow(*rect, *width),
        Command::Line { from, to, width, .. } => {
            grow(Rect::new(from.x.min(to.x), from.y.min(to.y), (from.x - to.x).abs(), (from.y - to.y).abs()), *width)
        }
        Command::Glyphs { size, origin, glyphs, .. } => {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for g in glyphs {
                x0 = x0.min(g.x);
                y0 = y0.min(g.y);
                x1 = x1.max(g.x);
                y1 = y1.max(g.y);
            }
            if glyphs.is_empty() {
                return Rect::new(origin.x, origin.y, 0.0, 0.0);
            }
            // A glyph's box reaches above its baseline by about its size, below
            // by half of it, and past its pen position by up to twice it.
            Rect::new(origin.x + x0 - size, origin.y + y0 - 1.5 * size, x1 - x0 + 3.0 * size, y1 - y0 + 2.25 * size)
        }
        Command::Cells { origin, cell_w, cell_h, columns, cells, .. } => {
            let rows = cells.len().div_ceil((*columns).max(1) as usize) as f32;
            Rect::new(origin.x - cell_w, origin.y, (*columns as f32 + 2.0) * cell_w, rows * cell_h)
        }
        Command::PushClip { rect, .. } | Command::PushBlur { rect, .. } => *rect,
        Command::PopClip | Command::PopBlur => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

fn grow(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

/// The part of `r` inside `within`, if any.
fn clip(r: Rect, within: Rect) -> Option<Rect> {
    let (x0, y0) = (r.x.max(within.x), r.y.max(within.y));
    let (x1, y1) = ((r.x + r.w).min(within.x + within.w), (r.y + r.h).min(within.y + within.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// The rectangle around them all.
pub fn around(rs: &[Rect]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for r in rs {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
    }
    if rs.is_empty() { Rect::new(0.0, 0.0, 0.0, 0.0) } else { Rect::new(x0, y0, x1 - x0, y1 - y0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CELL_GLYPH, Cell, Color, Point};

    fn term(cursor: usize) -> Scene {
        let mut s = Scene::new(800.0, 600.0);
        s.fill(Rect::new(0.0, 0.0, 800.0, 600.0), Color::rgb(20, 20, 20));
        let mut cells = vec![Cell::default(); 80 * 30];
        for (i, c) in cells.iter_mut().enumerate() {
            c.glyph = (i % 50) as u32;
            c.flags = CELL_GLYPH;
            c.ink = Color::rgb(200, 200, 200);
        }
        cells[cursor].ground = Color::rgb(90, 140, 220);
        s.commands.push(Command::Cells {
            origin: Point::new(4.0, 4.0),
            cell_w: 9.0,
            cell_h: 18.0,
            baseline: 14.0,
            size: 13.0,
            columns: 80,
            cells,
        });
        s
    }

    #[test]
    fn the_same_scene_changed_nothing() {
        assert_eq!(changed(&term(5), &term(5)), Changed::Nothing);
    }

    #[test]
    fn a_blink_is_its_cell_and_neighbors() {
        let Changed::Regions(r) = changed(&term(85), &term(85).tap_cursor_off(85)) else { panic!("regions") };
        assert_eq!(r.len(), 1);
        // Cell 85: column 5, row 1; one cell either side, a unit of room around.
        let want = Rect::new(4.0 + 4.0 * 9.0 - 1.0, 4.0 + 18.0 - 1.0, 27.0 + 2.0, 18.0 + 2.0);
        assert_eq!(r[0], want);
    }

    #[test]
    fn a_moved_cursor_is_two_places() {
        let Changed::Regions(r) = changed(&term(85), &term(400)) else { panic!("regions") };
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn a_cursor_drawn_then_not_is_its_place() {
        // A terminal's cursor drawn as its own fill while it is on.
        let off = term(5);
        let mut on = term(5);
        on.fill(Rect::new(40.0, 22.0, 9.0, 18.0), Color::rgb(90, 140, 220));
        let Changed::Regions(r) = changed(&on, &off) else { panic!("regions") };
        assert_eq!(r, vec![Rect::new(39.0, 21.0, 11.0, 20.0)]);
        let Changed::Regions(r) = changed(&off, &on) else { panic!("regions") };
        assert_eq!(r, vec![Rect::new(39.0, 21.0, 11.0, 20.0)]);
    }

    #[test]
    fn unsure_means_all() {
        let mut bigger = term(5);
        bigger.width = 900.0;
        assert_eq!(changed(&term(5), &bigger), Changed::All, "another size");
        let mut clipped = term(5);
        clipped.commands.insert(1, Command::PushClip { rect: Rect::new(0.0, 0.0, 10.0, 10.0), radius: 0.0 });
        clipped.commands.push(Command::PopClip);
        assert_eq!(changed(&term(5), &clipped), Changed::All, "a clip added");
        let mut blurred = term(5);
        blurred.commands.insert(0, Command::PushBlur { rect: Rect::new(0.0, 0.0, 10.0, 10.0), radius: 4.0 });
        blurred.commands.push(Command::PopBlur);
        let mut blurred2 = blurred.clone();
        if let Command::Fill { color, .. } = &mut blurred2.commands[1] {
            *color = Color::rgb(0, 0, 0);
        }
        assert_eq!(changed(&blurred, &blurred2), Changed::All, "a blur in the scene");
        // Most of the window changed: as good as all.
        let mut dark = term(5);
        if let Command::Fill { color, .. } = &mut dark.commands[0] {
            *color = Color::rgb(0, 0, 0);
        }
        assert_eq!(changed(&term(5), &dark), Changed::All);
    }

    #[test]
    fn a_small_fill_is_its_place() {
        let mut a = Scene::new(400.0, 300.0);
        a.fill(Rect::new(10.0, 10.0, 20.0, 20.0), Color::rgb(1, 2, 3));
        let mut b = a.clone();
        if let Command::Fill { color, .. } = &mut b.commands[0] {
            *color = Color::rgb(9, 9, 9);
        }
        assert_eq!(
            changed(&a, &b),
            Changed::Regions(vec![Rect::new(9.0, 9.0, 22.0, 22.0), Rect::new(9.0, 9.0, 22.0, 22.0)])
        );
    }

    /// Rows of a list, each a ground and its words; a highlight under one.
    fn rows(lit: usize) -> Scene {
        let mut s = Scene::new(400.0, 1000.0);
        for i in 0..20 {
            let r = Rect::new(10.0, i as f32 * 50.0, 380.0, 40.0);
            if i == lit {
                s.fill(r, Color::rgba(255, 255, 255, 20));
            }
            s.commands.push(Command::PushClip { rect: r, radius: 4.0 });
            s.fill(Rect::new(r.x, r.y, 40.0, 40.0), Color::rgb(i as u8, 90, 90));
            s.commands.push(Command::PopClip);
            s.stroke(r, 4.0, 1.0, Color::rgb(60, 60, 60));
        }
        s
    }

    #[test]
    fn a_highlight_that_moves_is_the_row_it_left_and_the_one_it_came_to() {
        for (from, to) in [(2, 3), (3, 2), (0, 19), (19, 0), (7, 12)] {
            let Changed::Regions(r) = changed(&rows(from), &rows(to)) else { panic!("{from} to {to}: regions") };
            let row =
                |i: usize| Rect::new(9.0, (i as f32 * 50.0 - 1.0).max(0.0), 382.0, if i == 0 { 41.0 } else { 42.0 });
            let (first, last) = (from.min(to), from.max(to));
            assert_eq!(r, vec![row(first), row(last)], "{from} to {to}");
        }
    }

    /// What is drawn on each unit of a scene of fills and clips, in order.
    fn drawn(s: &Scene) -> Vec<Vec<(Color, Rect)>> {
        let within = |r: &Rect, x: f32, y: f32| x > r.x && x < r.x + r.w && y > r.y && y < r.y + r.h;
        let mut out = Vec::new();
        for i in 0..(s.width * s.height) as usize {
            let (x, y) = ((i % s.width as usize) as f32 + 0.5, (i / s.width as usize) as f32 + 0.5);
            let (mut clips, mut here) = (Vec::new(), Vec::new());
            for c in &s.commands {
                match c {
                    Command::PushClip { rect, .. } => clips.push(*rect),
                    Command::PopClip => drop(clips.pop()),
                    Command::Fill { rect, color, .. } if clips.iter().chain([rect]).all(|r| within(r, x, y)) => {
                        here.push((*color, *rect))
                    }
                    _ => {}
                }
            }
            out.push(here);
        }
        out
    }

    #[test]
    fn nothing_changes_outside_what_it_answers() {
        // Scenes edited at random: outside the regions, every unit is drawn
        // by the same fills in the same order.
        let mut seed = 7u64;
        let mut roll = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut told = 0;
        for round in 0..3000 {
            let fill = |roll: &mut dyn FnMut(u64) -> u64| Command::Fill {
                rect: Rect::new(roll(36) as f32, roll(36) as f32, 1.0 + roll(6) as f32, 1.0 + roll(6) as f32),
                radius: 0.0,
                color: Color::rgb(roll(3) as u8, 0, 0),
            };
            let mut old = Scene::new(40.0, 40.0);
            for _ in 0..roll(24) {
                if roll(4) == 0 {
                    let rect = Rect::new(roll(20) as f32, roll(20) as f32, 20.0, 20.0);
                    old.commands.push(Command::PushClip { rect, radius: 0.0 });
                    old.commands.push(fill(&mut roll));
                    old.commands.push(Command::PopClip);
                } else {
                    old.commands.push(fill(&mut roll));
                }
            }
            let mut new = old.clone();
            for _ in 0..1 + roll(4) {
                let at = roll(new.commands.len() as u64 + 1) as usize;
                match (roll(3), new.commands.get(at)) {
                    (0, Some(Command::Fill { .. })) => drop(new.commands.remove(at)),
                    (1, Some(Command::Fill { .. })) => new.commands[at] = fill(&mut roll),
                    _ => new.commands.insert(at, fill(&mut roll)),
                }
            }
            let regions = match changed(&old, &new) {
                Changed::All => continue,
                Changed::Nothing => Vec::new(),
                Changed::Regions(r) => r,
            };
            told += 1;
            for (i, (a, b)) in drawn(&old).iter().zip(&drawn(&new)).enumerate() {
                let (x, y) = ((i % 40) as f32 + 0.5, (i / 40) as f32 + 0.5);
                let inside = regions.iter().any(|r| x > r.x && x < r.x + r.w && y > r.y && y < r.y + r.h);
                assert!(a == b || inside, "round {round}: {x},{y} changed outside {regions:?}");
            }
        }
        assert!(told > 1000, "most answers are regions: {told}");
    }

    trait CursorOff {
        fn tap_cursor_off(self, at: usize) -> Self;
    }
    impl CursorOff for Scene {
        fn tap_cursor_off(mut self, at: usize) -> Scene {
            if let Some(Command::Cells { cells, .. }) = self.commands.last_mut() {
                cells[at].ground = Color::rgba(0, 0, 0, 0);
            }
            self
        }
    }
}
