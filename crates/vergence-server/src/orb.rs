//! The dock's orb (dock milestone, 0.7): the apps button built into the
//! dock's head, round and a point larger than the dock is thick, so it
//! reads as the place the menu is and not as one more application. Drawn
//! here pixel by pixel: a navy ground lit from above, a thin light rim, a
//! soft shadow under it that sets it on the dock, and Vergence's mark, the
//! V whose two lines meet at a glowing point (the convergence).

/// How much larger across the orb is than the dock is thick, in points:
/// just past the dock's edges (Dave, 12-20: a tenth larger was too big).
pub const OVER: f64 = vergence_shell::running::ORB_OVER as f64;

/// The orb's picture, `across` pixels across: its side in pixels
/// (the orb and the room round it its shadow takes; the orb in its middle)
/// and its pixels, RGBA premultiplied, row by row. `dark_dock`: a stronger
/// rim, where a dark dock over a dark wallpaper leaves the orb's edge to it.
pub fn picture(across: f64, dark_dock: bool) -> (u32, Vec<u8>) {
    let r = (across / 2.0).max(4.0);
    let margin = (r * 0.18 + 2.0).ceil();
    let side = (2.0 * (r + margin)).ceil() as u32;
    let c = side as f64 / 2.0;
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for py in 0..side {
        for px in 0..side {
            let (x, y) = (px as f64 + 0.5 - c, py as f64 + 0.5 - c);
            let (rgb, alpha) = pixel(x, y, r, dark_dock);
            out.extend_from_slice(&[
                (rgb.0 * alpha * 255.0).round() as u8,
                (rgb.1 * alpha * 255.0).round() as u8,
                (rgb.2 * alpha * 255.0).round() as u8,
                (alpha * 255.0).round() as u8,
            ]);
        }
    }
    (side, out)
}

type Rgb = (f64, f64, f64);

fn mix(a: Rgb, b: Rgb, k: f64) -> Rgb {
    let k = k.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

fn unit(r: u8, g: u8, b: u8) -> Rgb {
    (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
}

/// How far (x, y) is from the segment a to b.
fn to_segment(x: f64, y: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((x - a.0 - t * dx).powi(2) + (y - a.1 - t * dy).powi(2)).sqrt()
}

/// One pixel at (x, y) from the orb's middle, for an orb of radius `r`:
/// its color (not premultiplied) and how much it covers.
fn pixel(x: f64, y: f64, r: f64, dark_dock: bool) -> (Rgb, f64) {
    let d = (x * x + y * y).sqrt();
    // The shadow: a little below, fading out past the edge.
    let drop = r * 0.05;
    let ds = (x * x + (y - drop).powi(2)).sqrt();
    let soft = r * 0.16 + 1.5;
    let shadow = 0.45 * (1.0 - (ds - r) / soft).clamp(0.0, 1.0).powi(2);
    let cover = (r - d + 0.5).clamp(0.0, 1.0);
    if cover <= 0.0 {
        return ((0.0, 0.0, 0.0), shadow);
    }
    // The ground: navy, lit from above the middle.
    let lit = ((x * x + (y + 0.35 * r).powi(2)).sqrt() / (1.35 * r)).clamp(0.0, 1.0);
    let mut c = mix(unit(70, 66, 164), unit(18, 17, 52), lit.powf(0.9));
    // The rim: a thin light ring just inside the edge.
    let rim_w = (r * 0.045).max(1.2);
    let rim = (1.0 - ((d - (r - rim_w / 2.0)).abs() / (rim_w / 2.0 + 0.5))).clamp(0.0, 1.0);
    c = mix(c, unit(200, 192, 245), rim * if dark_dock { 0.8 } else { 0.55 });
    // The mark: the V's two lines meeting at the point below.
    let point = (0.0, 0.33 * r);
    let half = r * 0.075;
    let arm = to_segment(x, y, (-0.30 * r, -0.30 * r), point).min(to_segment(x, y, (0.30 * r, -0.30 * r), point));
    c = mix(c, unit(222, 214, 255), (half - arm + 0.5).clamp(0.0, 1.0));
    // Where they meet, a glowing point: a core in a soft glow, dim enough
    // that the V's two lines still show where they come together.
    let g = (x * x + (y - point.1).powi(2)).sqrt();
    c = mix(c, unit(236, 230, 255), 0.58 * (-(g / (r * 0.155)).powi(2)).exp());
    c = mix(c, (1.0, 1.0, 1.0), 0.9 * (r * 0.062 - g + 0.5).clamp(0.0, 1.0));
    // Over its shadow at the edge.
    let alpha = cover + shadow * (1.0 - cover);
    (mix((0.0, 0.0, 0.0), c, cover / alpha.max(1e-6)), alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &(u32, Vec<u8>), x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.0 + x) * 4) as usize;
        [p.1[i], p.1[i + 1], p.1[i + 2], p.1[i + 3]]
    }

    #[test]
    fn the_orb_is_round_and_set_on_its_shadow() {
        let p = picture(66.0, true);
        let c = p.0 / 2;
        assert!(p.0 >= 66 && p.0 < 90, "side {}", p.0);
        assert_eq!(p.1.len(), (p.0 * p.0 * 4) as usize);
        // Solid in the middle, nothing in a corner.
        assert_eq!(at(&p, c, c - 20)[3], 255);
        assert_eq!(at(&p, 0, 0)[3], 0);
        // Its edge 33 pixels out (66 across): solid just inside, mostly
        // shadow just outside, more shadow below it than above it.
        assert_eq!(at(&p, c, c - 31)[3], 255);
        let (above, below) = (at(&p, c, c - 35)[3], at(&p, c, c + 35)[3]);
        assert!(below > above && below < 200, "shadow above {above}, below {below}");
        // Navy at the side, the glowing point bright, the V lighter than the ground.
        let side = at(&p, c - 24, c);
        assert!(side[2] > side[0] && side[2] < 150, "{side:?}");
        let point = at(&p, c, c + 10);
        assert!(point[0] > 230 && point[1] > 230, "{point:?}");
        let arm = at(&p, c - 7, c - 7);
        assert!(arm[0] > 150, "{arm:?}");
        // Premultiplied: no channel above its alpha.
        assert!(p.1.chunks(4).all(|q| q[0] <= q[3] && q[1] <= q[3] && q[2] <= q[3]));
    }

    #[test]
    fn a_dark_dock_gets_a_stronger_rim() {
        let (light, dark) = (picture(66.0, false), picture(66.0, true));
        let c = light.0 / 2;
        let rim = |p: &(u32, Vec<u8>)| at(p, c, c - 32)[0];
        assert!(rim(&dark) > rim(&light));
    }
}
