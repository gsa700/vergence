//! The frost: what lies under a bar, blurred and tinted (look milestone 1, step 3).
//!
//! One pass over the picture under the bar: a blur of up to [`MOST_TAPS`] samples laid
//! on a spiral (the golden angle), weighted by a bell, then the style's tint
//! laid over it. **The tint is only as heavy as reading needs**: it starts at
//! the frost's own strength and, pixel by pixel, is raised just far enough
//! that the bar's ink keeps the contrast it is asked for over what is under
//! it. Dark content under a dark bar stays clear; a white page under it gets
//! as much tint as the title needs. So the contrast rule is kept on whatever
//! the window shows, not on a guess about it.
//!
//! Pixel by pixel, a white page's paper and its letters both end at the one
//! shade a dark bar allows, and the letters are gone. So a dark bar over a
//! bright page (`level`) is brought down as a whole first, by what the paper
//! needs, and the letters stay as shadows; what is still too bright is then
//! tinted as before.
//!
//! The bar is a strip, so one pass with no picture in between is cheap
//! (3840 x 72 pixels at scale 2, a few dozen reads each). A dock, a menu or a
//! whole frosted window is not: a screen's worth of pixels, every frame, so
//! those keep to [`TAPS`] whatever the reach, and the server makes them
//! small ([`shrink`]). [`FROST_SHADER`] is
//! written for the GLES renderer the server composites with today (Smithay's
//! texture-shader conventions: `tex`, `alpha`, `v_coords`, the `//_DEFINES_`
//! line); it moves to vergence-render's own GPU renderer with Smithay's
//! replacement (docs/borrowed-review.md, step 2). [`frost`] is the same
//! arithmetic on the CPU: the reference the tests hold the rule to.
//!
//! Colors are blended as stored (sRGB values), as the renderers do; the
//! contrast is WCAG 2's, on those blended colors.

/// The fewest and the most samples per pixel, and the pixels each stands for
/// (a square of 4): fewer leave letters under the blur as speckles.
pub const TAPS: usize = 24;
pub const MOST_TAPS: usize = 64;
const TAP_AREA: f32 = 16.0;

/// The samples a blur of this reach takes (as the shader counts them): more
/// for a title bar's strip alone (`fine`), which has letters under it.
pub fn taps(radius: f32, fine: bool) -> usize {
    if !fine {
        return TAPS;
    }
    (radius * radius * std::f32::consts::PI / TAP_AREA).ceil().clamp(TAPS as f32, MOST_TAPS as f32) as usize
}

const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// The frost's fragment shader (GLSL ES 1.00) for a texture-shader program.
/// Its own uniforms: `texel` (vec2, one pixel of the picture in texture
/// coordinates), `radius` (float, the spiral's reach in pixels), `tint`
/// (vec4: the style's bar ground, sRGB, and the frost's own strength),
/// `ink` (vec3, sRGB), `need` (float, the contrast to keep) and `corner`
/// (float, the corners' radius in pixels; 0 for square) and `bottom`
/// (float: 1 rounds the bottom corners too, a dock's or a menu's) and
/// `invert` (float: 1 shows what is under inverted, for a bar of the other
/// style than its window: light text under a light bar is shown dark) and
/// `split` (float, a line across the picture in texture coordinates the blur
/// does not reach over, so a sidebar's edge stays crisp in the bar above it,
/// as the apps roadmap asks; 0 for none) and `cap` (float: 1 keeps the frost
/// from coming out lighter than the tint, channel by channel, so a white page
/// under a light bar cannot wash out its tabs; what is darker still shows through)
/// and `clear` (float: 1 keeps the picture's own alpha and fills nothing in: the
/// blur is moved toward `tint` (the window's own ground) by `tint.a` only where
/// the picture is, so the text under the bar of a window whose glass is its own,
/// as the frosted terminal's, is softened as under other bars and the glass
/// stays see-through; no contrast floor; frost milestone 1) and `level`
/// (float: 1 brings a dark bar over a bright page down as a whole, so what is
/// written on the page still shows). `level` and `clear` are a title bar's
/// strip only: with either, the blur takes as many samples as its reach needs
/// ([`taps`]), which over a whole window would cost several frames.
pub const FROST_SHADER: &str = r#"#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;
uniform vec2 texel;
uniform float radius;
uniform vec4 tint;
uniform vec3 ink;
uniform float need;
uniform float corner;
uniform float bottom;
uniform float invert;
uniform float split;
uniform float cap;
uniform float clear;
uniform float level;

float lin(float c) {
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

float lum(vec3 c) {
    return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

float contrast(vec3 a, vec3 b) {
    float la = lum(a);
    float lb = lum(b);
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05);
}

void main() {
    vec4 sum = vec4(0.0);
    float weights = 0.0;
    float taps = 24.0;
    if (level > 0.5 || clear > 0.5) {
        taps = clamp(ceil(radius * radius * 3.14159265 / 16.0), 24.0, 64.0);
    }
    for (int i = 0; i < 64; i++) {
        float f = float(i);
        if (f >= taps) {
            break;
        }
        float r = sqrt((f + 0.5) / taps);
        float a = f * 2.3999632;
        vec2 offset = vec2(cos(a), sin(a)) * (r * radius);
        float w = exp(-2.0 * r * r);
        vec2 at = v_coords + offset * texel;
        // Samples stay on the fragment's own side of the split line.
        if (split > 0.0) {
            at.x = v_coords.x < split ? min(at.x, split - 0.5 * texel.x) : max(at.x, split + 0.5 * texel.x);
        }
        vec4 c = texture2D(tex, at);
#if defined(NO_ALPHA)
        c.a = 1.0;
#endif
        sum += c * w;
        weights += w;
    }
    vec4 blurred = sum / weights;
    // A bar of the other style than its window: what shows through, inverted
    // (alpha multiplied in: the inverse of c is a - c).
    if (invert > 0.5) {
        blurred.rgb = vec3(blurred.a) - blurred.rgb;
    }
    // A see-through picture shows the tint where it is clear (its colors
    // have their alpha multiplied in).
    vec3 under = blurred.rgb + (1.0 - blurred.a) * tint.rgb;
    float strength = tint.a;
    if (contrast(ink, mix(under, tint.rgb, strength)) < need) {
        float low = strength;
        float high = 1.0;
        for (int k = 0; k < 10; k++) {
            float mid = 0.5 * (low + high);
            if (contrast(ink, mix(under, tint.rgb, mid)) >= need) {
                high = mid;
            } else {
                low = mid;
            }
        }
        strength = high;
    }
    // The bar's top corners, rounded (look milestone 1, step 7; 0: square).
    float cover = 1.0;
    if (corner > 0.0) {
        vec2 p = v_coords / texel;
        float h = 1.0 / texel.y;
        if (p.y < corner) {
            vec2 c = vec2(clamp(p.x, corner, 1.0 / texel.x - corner), corner);
            cover = clamp(corner - distance(p, c) + 0.5, 0.0, 1.0);
        } else if (bottom > 0.5 && p.y > h - corner) {
            vec2 c = vec2(clamp(p.x, corner, 1.0 / texel.x - corner), h - corner);
            cover = clamp(corner - distance(p, c) + 0.5, 0.0, 1.0);
        }
    }
    vec3 frosted = mix(under, tint.rgb, strength);
    if (level > 0.5 && lum(ink) > lum(tint.rgb)) {
        // The page along the bar, at 24 places in three rows: its brightest
        // (the paper) and how bright it is over all.
        vec3 paper = vec3(0.0);
        float bright = 0.0;
        for (int j = 0; j < 3; j++) {
            vec3 most = vec3(0.0);
            float y = clamp(v_coords.y + (float(j) - 1.0) * radius * texel.y, 0.5 * texel.y, 1.0 - 0.5 * texel.y);
            y = (floor(y / texel.y) + 0.5) * texel.y;
            for (int i = 0; i < 8; i++) {
                float x = (floor((float(i) + 0.3 + 0.2 * float(j)) / 8.0 / texel.x) + 0.5) * texel.x;
                vec4 c = texture2D(tex, vec2(x, y));
#if defined(NO_ALPHA)
                c.a = 1.0;
#endif
                vec3 p = c.rgb + (1.0 - c.a) * tint.rgb;
                most = max(most, p);
                bright += dot(p, vec3(0.2126, 0.7152, 0.0722)) / 24.0;
            }
            paper += most / 3.0;
        }
        vec3 bare = mix(paper, tint.rgb, tint.a);
        float page = smoothstep(0.45, 0.7, bright);
        if (page > 0.0 && contrast(ink, bare) < need) {
            float low = tint.a;
            float high = 1.0;
            for (int k = 0; k < 10; k++) {
                float mid = 0.5 * (low + high);
                if (contrast(ink, mix(paper, tint.rgb, mid)) >= need) {
                    high = mid;
                } else {
                    low = mid;
                }
            }
            vec3 down = (bare - mix(paper, tint.rgb, high)) * page;
            vec3 leveled = max(mix(under, tint.rgb, tint.a) - down, tint.rgb * 0.6);
            if (lum(leveled) < lum(frosted)) {
                frosted = leveled;
            }
        }
    }
    if (cap > 0.5) {
        frosted = min(frosted, tint.rgb);
    }
    vec4 glass = vec4(mix(blurred.rgb, tint.rgb * blurred.a, tint.a), blurred.a);
    gl_FragColor = clear > 0.5 ? glass * (alpha * cover) : vec4(frosted, 1.0) * (alpha * cover);
}
"#;

/// How much smaller, each way, a frost over a dock, a menu or a whole window is
/// made: what is behind is shrunk, frosted there with the reach shrunk too, and
/// stretched back ([`GLASS_SHADER`]). The blur leaves nothing finer than the
/// small picture's pixels, and the many samples are taken for a sixteenth of
/// them. A short reach is made at half the size, or whole (1).
pub fn shrink(radius: f32) -> i32 {
    match radius {
        r if r >= 12.0 => 4,
        r if r >= 6.0 => 2,
        _ => 1,
    }
}

/// A frost made small, stretched over its place, its corners rounded there:
/// `texel`, `corner` and `bottom` as [`FROST_SHADER`]'s, in the place's pixels.
pub const GLASS_SHADER: &str = r#"#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;
uniform vec2 texel;
uniform float corner;
uniform float bottom;

void main() {
    float cover = 1.0;
    if (corner > 0.0) {
        vec2 p = v_coords / texel;
        float h = 1.0 / texel.y;
        if (p.y < corner) {
            vec2 c = vec2(clamp(p.x, corner, 1.0 / texel.x - corner), corner);
            cover = clamp(corner - distance(p, c) + 0.5, 0.0, 1.0);
        } else if (bottom > 0.5 && p.y > h - corner) {
            vec2 c = vec2(clamp(p.x, corner, 1.0 / texel.x - corner), h - corner);
            cover = clamp(corner - distance(p, c) + 0.5, 0.0, 1.0);
        }
    }
    gl_FragColor = vec4(texture2D(tex, v_coords).rgb, 1.0) * (alpha * cover);
}
"#;

/// What a frost is made with: the style's tint (sRGB) and the frost's own
/// strength (0 to 1), the ink that must read on it, the contrast to keep,
/// and the blur's reach in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frost {
    pub tint: [u8; 3],
    pub strength: f32,
    pub ink: [u8; 3],
    pub need: f32,
    pub radius: f32,
    /// What is under shows inverted (a bar of the other style than its window).
    pub invert: bool,
    /// Its alpha kept (alpha multiplied in): the blur moved toward the tint
    /// (the window's own ground) by the strength where the picture is, no
    /// contrast floor, nothing made opaque.
    pub clear: bool,
    /// No lighter than the tint (a light bar's: a white page cannot wash it out).
    pub cap: bool,
    /// A dark bar over a bright page brought down as a whole, so what is
    /// written on the page still shows.
    pub level: bool,
}

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn lum(c: [f32; 3]) -> f32 {
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// The tint's strength over a color `under` (sRGB, 0 to 1) that keeps the
/// ink's contrast: the frost's own, or raised just far enough (as the shader
/// finds it, by halving ten times).
pub fn strength_over(under: [f32; 3], f: &Frost) -> f32 {
    let tint = f.tint.map(|v| v as f32 / 255.0);
    let ink = f.ink.map(|v| v as f32 / 255.0);
    if contrast(ink, mix(under, tint, f.strength)) >= f.need {
        return f.strength;
    }
    let (mut low, mut high) = (f.strength, 1.0f32);
    for _ in 0..10 {
        let mid = 0.5 * (low + high);
        if contrast(ink, mix(under, tint, mid)) >= f.need {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

/// How far a dark bar over the page along row `y` is brought down, channel by
/// channel, so the page's paper leaves the ink its contrast; None where the
/// page is not bright or needs nothing.
fn level_down(rgba: &[u8], width: usize, height: usize, y: usize, f: &Frost) -> Option<[f32; 3]> {
    let tint = f.tint.map(|v| v as f32 / 255.0);
    let ink = f.ink.map(|v| v as f32 / 255.0);
    if !f.level || lum(ink) <= lum(tint) {
        return None;
    }
    let (mut paper, mut bright) = ([0f32; 3], 0f32);
    for j in 0..3 {
        let mut most = [0f32; 3];
        let row = (y as f32 + 0.5 + (j as f32 - 1.0) * f.radius).clamp(0.5, height as f32 - 0.5).floor() as usize;
        for i in 0..8 {
            let x = ((i as f32 + 0.3 + 0.2 * j as f32) / 8.0 * width as f32).floor() as usize;
            let p = &rgba[(row * width + x) * 4..][..4];
            let a = p[3] as f32 / 255.0;
            let p = [0, 1, 2].map(|c| p[c] as f32 / 255.0 + (1.0 - a) * tint[c]);
            most = [0, 1, 2].map(|c| most[c].max(p[c]));
            bright += (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]) / 24.0;
        }
        paper = [0, 1, 2].map(|c| paper[c] + most[c] / 3.0);
    }
    let t = ((bright - 0.45) / 0.25).clamp(0.0, 1.0);
    let page = t * t * (3.0 - 2.0 * t);
    let bare = mix(paper, tint, f.strength);
    if page <= 0.0 || contrast(ink, bare) >= f.need {
        return None;
    }
    let read = mix(paper, tint, strength_over(paper, f));
    Some([0, 1, 2].map(|c| (bare[c] - read[c]) * page))
}

/// The frost of a picture's top `rows` (8-bit RGBA, alpha multiplied in,
/// `width` pixels a row): opaque RGBA of `width` x `rows` (with `clear`, as
/// see-through as the picture, alpha multiplied in), the CPU's
/// reference for [`FROST_SHADER`] (samples taken at the nearest pixel, the
/// picture's edges repeated beyond it).
pub fn frost(rgba: &[u8], width: usize, height: usize, rows: usize, f: &Frost) -> Vec<u8> {
    let rows = rows.min(height);
    let tint = f.tint.map(|v| v as f32 / 255.0);
    let count = taps(f.radius, f.level || f.clear);
    let taps: Vec<(f32, f32, f32)> = (0..count)
        .map(|i| {
            let r = ((i as f32 + 0.5) / count as f32).sqrt();
            let a = i as f32 * GOLDEN_ANGLE;
            (a.cos() * r * f.radius, a.sin() * r * f.radius, (-2.0 * r * r).exp())
        })
        .collect();
    let weights: f32 = taps.iter().map(|t| t.2).sum();
    let mut out = vec![0u8; width * rows * 4];
    for y in 0..rows {
        let down = level_down(rgba, width, height, y, f);
        for x in 0..width {
            let mut sum = [0f32; 4];
            for (dx, dy, w) in &taps {
                let sx = ((x as f32 + 0.5 + dx).floor() as isize).clamp(0, width as isize - 1) as usize;
                let sy = ((y as f32 + 0.5 + dy).floor() as isize).clamp(0, height as isize - 1) as usize;
                let p = &rgba[(sy * width + sx) * 4..][..4];
                for c in 0..4 {
                    sum[c] += p[c] as f32 / 255.0 * w;
                }
            }
            let mut b = sum.map(|v| v / weights);
            if f.invert {
                for i in 0..3 {
                    b[i] = b[3] - b[i];
                }
            }
            if f.clear {
                let o = &mut out[(y * width + x) * 4..][..4];
                for i in 0..3 {
                    let v = b[i] + (tint[i] * b[3] - b[i]) * f.strength;
                    o[i] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                o[3] = (b[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                continue;
            }
            let under = [b[0] + (1.0 - b[3]) * tint[0], b[1] + (1.0 - b[3]) * tint[1], b[2] + (1.0 - b[3]) * tint[2]];
            let mut c = mix(under, tint, strength_over(under, f));
            if let Some(d) = down {
                let bare = mix(under, tint, f.strength);
                let leveled = [0, 1, 2].map(|i| (bare[i] - d[i]).max(tint[i] * 0.6));
                if lum(leveled) < lum(c) {
                    c = leveled;
                }
            }
            if f.cap {
                c = [c[0].min(tint[0]), c[1].min(tint[1]), c[2].min(tint[2])];
            }
            let o = &mut out[(y * width + x) * 4..][..4];
            for i in 0..3 {
                o[i] = (c[i] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            o[3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Frost = Frost {
        tint: [51, 61, 82],
        strength: 0.5,
        ink: [235, 235, 235],
        need: 7.0,
        radius: 14.0,
        invert: false,
        clear: false,
        cap: false,
        level: false,
    };
    const LIGHT: Frost = Frost {
        tint: [228, 230, 235],
        strength: 0.5,
        ink: [29, 29, 31],
        need: 5.85,
        radius: 14.0,
        invert: false,
        clear: false,
        cap: false,
        level: false,
    };

    fn picture(width: usize, height: usize, at: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        let mut v = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                v.extend(at(x, y));
            }
        }
        v
    }

    fn worst(out: &[u8], ink: [u8; 3]) -> f32 {
        let ink = ink.map(|v| v as f32 / 255.0);
        out.chunks(4)
            .map(|p| contrast(ink, [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]))
            .fold(f32::MAX, f32::min)
    }

    /// Light text on a dark window under a light bar, inverted, shows as
    /// shadows darker than the bar, not as pale smudges on it.
    #[test]
    fn inverted_light_text_under_a_light_bar_shows_darker() {
        let text = picture(32, 16, |x, _| if x % 4 == 0 { [235, 235, 235, 255] } else { [30, 30, 30, 255] });
        let plain = frost(&text, 32, 16, 16, &LIGHT);
        let inverted = frost(&text, 32, 16, 16, &Frost { invert: true, ..LIGHT });
        let mean = |p: &[u8]| p.chunks(4).map(|c| c[0] as u32).sum::<u32>() / (p.len() / 4) as u32;
        assert!(
            mean(&inverted) > mean(&plain),
            "the dark ground inverted is light: {} vs {}",
            mean(&inverted),
            mean(&plain)
        );
        assert!(worst(&inverted, LIGHT.ink) >= LIGHT.need - 0.1, "the ink still reads");
    }

    /// A light bar over a dark terminal, inverted: the focused bar is a shade
    /// darker than the unfocused one, as everywhere in the light style (228
    /// and 240), not the mid grey against white it was before (focus looked
    /// reversed); and the text under it still shows.
    #[test]
    fn over_a_dark_window_inverted_the_focused_light_bar_is_not_the_dimmer() {
        let text = picture(32, 16, |x, y| if (x + y) % 5 == 0 { [235, 235, 235, 255] } else { [46, 52, 54, 255] });
        let focused = frost(&text, 32, 16, 16, &Frost { invert: true, ..LIGHT });
        let unfocused = frost(
            &text,
            32,
            16,
            16,
            &Frost { tint: [240, 240, 241], ink: [112, 112, 116], need: 4.05, invert: true, ..LIGHT },
        );
        let mean = |p: &[u8]| p.chunks(4).map(|c| c[0] as f32).sum::<f32>() / (p.len() / 4) as f32;
        assert!(
            mean(&focused) >= 185.0 && mean(&unfocused) - mean(&focused) <= 40.0,
            "focused {} unfocused {}",
            mean(&focused),
            mean(&unfocused)
        );
        // Not inverted, the focused bar was far dimmer: the gap this fixes.
        let before = frost(&text, 32, 16, 16, &LIGHT);
        assert!(mean(&before) < mean(&focused) - 20.0, "before {} after {}", mean(&before), mean(&focused));
        let spread = |p: &[u8]| {
            let v: Vec<u8> = p.chunks(4).map(|c| c[0]).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        assert!(spread(&focused) >= 8, "the text under it still shows: spread {}", spread(&focused));
    }

    /// The rule itself: whatever is under the bar, every pixel of the frost
    /// keeps the ink's contrast (allowing for the result being stored in 8 bits).
    #[test]
    fn the_frost_keeps_the_ink_readable_over_anything() {
        let (w, h) = (64, 40);
        let pictures = [
            picture(w, h, |_, _| [255, 255, 255, 255]),
            picture(w, h, |_, _| [0, 0, 0, 255]),
            picture(w, h, |x, _| if (x / 3) % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }),
            picture(w, h, |x, y| [(x * 4) as u8, (y * 6) as u8, ((x + y) * 3) as u8, 255]),
            picture(w, h, |x, y| if (x * 7 + y * 13) % 5 == 0 { [255, 255, 0, 255] } else { [20, 40, 200, 255] }),
            // A see-through picture (the terminal's ground at half).
            picture(w, h, |_, _| [128, 128, 128, 128]),
        ];
        for f in [DARK, LIGHT, Frost { level: true, ..DARK }] {
            for p in &pictures {
                let out = frost(p, w, h, 24, &f);
                let c = worst(&out, f.ink);
                assert!(c >= f.need * 0.97, "{f:?}: worst {c:.2} < {}", f.need);
            }
        }
    }

    /// Dark content under a dark bar is not tinted beyond the frost's own
    /// strength: the frost stays as clear as it was set.
    #[test]
    fn readable_content_keeps_the_frost_clear() {
        let under = [0.08, 0.09, 0.11];
        assert_eq!(strength_over(under, &DARK), DARK.strength);
        let white = [1.0, 1.0, 1.0];
        let s = strength_over(white, &DARK);
        // 7:1 over the bare frost (headroom for the shapes on it) takes about 91%.
        assert!(s > 0.85 && s < 0.95, "white under a dark bar: {s}");
        assert_eq!(strength_over(white, &LIGHT), LIGHT.strength);
    }

    /// Only a title bar's strip takes more samples for a longer reach.
    #[test]
    fn a_whole_window_keeps_to_the_fewest_samples() {
        for radius in [6.0, 24.0, 60.0] {
            assert_eq!(taps(radius, false), TAPS);
            assert!((TAPS..=MOST_TAPS).contains(&taps(radius, true)));
        }
    }

    /// The blur is a blur: a single bright column spreads to its neighbors.
    #[test]
    fn a_sharp_edge_is_softened() {
        let (w, h) = (40, 30);
        let p = picture(w, h, |x, _| if x == 20 { [255, 255, 255, 255] } else { [0, 0, 0, 255] });
        let f = Frost {
            tint: [0, 0, 0],
            strength: 0.0,
            ink: [255, 255, 255],
            need: 1.0,
            radius: 6.0,
            invert: false,
            clear: false,
            cap: false,
            level: false,
        };
        let out = frost(&p, w, h, 10, &f);
        let at = |x: usize| out[(5 * w + x) * 4];
        assert!(at(20) < 200, "the line itself is spread out: {}", at(20));
        assert!(at(22) > 0 && at(18) > 0, "its neighbors catch some of it");
        assert_eq!(at(0), 0);
    }

    /// A white page under a light bar, capped: the bar keeps its ground (no
    /// lighter: the white washed out the tabs), while dark
    /// text under it still shows, darker than the ground.
    #[test]
    fn a_capped_light_frost_is_no_lighter_than_its_ground() {
        let tint = [216, 219, 226];
        let page = picture(32, 16, |x, _| if x % 8 == 0 { [20, 20, 20, 255] } else { [255, 255, 255, 255] });
        let f = Frost { tint, cap: true, ..LIGHT };
        let out = frost(&page, 32, 16, 16, &f);
        assert!(
            out.chunks(4).all(|p| p[0] <= tint[0] && p[1] <= tint[1] && p[2] <= tint[2]),
            "nothing lighter than the ground"
        );
        assert!(out.chunks(4).any(|p| p[0] + 8 < tint[0]), "the text still shows, darker");
        let open = frost(&page, 32, 16, 16, &Frost { tint, ..LIGHT });
        assert!(
            open.chunks(4).any(|p| p[0] > tint[0]),
            "without the cap the white shows lighter (what washed the bar out)"
        );
        assert!(worst(&out, LIGHT.ink) >= LIGHT.need - 0.1, "the ink still reads");
    }

    /// Text on a see-through ground (the frosted terminal's, under its glass
    /// bar), clear: blurred, as see-through as it was, no tint filled in.
    #[test]
    fn a_clear_frost_keeps_the_pictures_alpha() {
        let a = 230u8;
        let pm = |c: u8| (c as u32 * a as u32 / 255) as u8;
        let text =
            picture(
                32,
                16,
                |x, _| if x % 6 == 0 { [pm(235), pm(235), pm(235), a] } else { [pm(20), pm(22), pm(30), a] },
            );
        let ground = [20u8, 22, 30];
        let spread = |out: &[u8]| {
            let (lo, hi) = out.chunks(4).fold((255u8, 0u8), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
            hi - lo
        };
        let blur = frost(&text, 32, 16, 16, &Frost { clear: true, strength: 0.0, ..DARK });
        let out = frost(&text, 32, 16, 16, &Frost { clear: true, tint: ground, strength: 0.5, ..DARK });
        assert!(out.chunks(4).all(|p| p[3].abs_diff(a) <= 1), "the alpha is the picture's");
        assert!(spread(&blur) < pm(235) - pm(20), "the text is softened by the blur");
        assert!(spread(&out) < spread(&blur), "and more toward the ground");
        assert!(spread(&out) > 0, "but still shows");
        assert!(out.chunks(4).all(|p| p[0] <= p[3]), "alpha stays multiplied in");
    }

    /// A white page of text under a dark bar: without `level` the paper and
    /// the letters end at one shade; with it the letters show as shadows, the
    /// ink still reads, and a dark page of light text is as it was.
    #[test]
    fn a_page_of_text_shows_under_a_dark_bar() {
        let (w, h) = (96, 48);
        let gray = Frost { tint: [56, 56, 56], radius: 6.0, ..DARK };
        let level = Frost { level: true, ..gray };
        let page = |ink: u8, paper: u8| {
            picture(w, h, move |x, y| {
                let c = if y % 12 < 6 && (30..70).contains(&x) && x % 3 != 0 { ink } else { paper };
                [c, c, c, 255]
            })
        };
        let spread = |out: &[u8]| {
            let (lo, hi) = out.chunks(4).fold((255u8, 0u8), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
            hi - lo
        };
        let white = page(20, 255);
        let (before, after) = (frost(&white, w, h, 36, &gray), frost(&white, w, h, 36, &level));
        let (lost, shown) = (spread(&before), spread(&after));
        assert!(shown >= 12 && shown >= 3 * lost, "the letters show: {shown}, {lost} without");
        assert!(worst(&after, level.ink) >= level.need * 0.97, "the ink reads: {}", worst(&after, level.ink));
        let dark = page(235, 24);
        assert_eq!(frost(&dark, w, h, 36, &gray), frost(&dark, w, h, 36, &level), "a dark page is as it was");
    }

    #[test]
    fn the_shader_names_what_the_server_sets() {
        for name in [
            "texel",
            "radius",
            "tint",
            "ink",
            "need",
            "corner",
            "cap",
            "clear",
            "level",
            "//_DEFINES_",
            "v_coords",
            "alpha",
        ] {
            assert!(FROST_SHADER.contains(name), "{name}");
        }
        assert!(FROST_SHADER.contains(&format!("i < {MOST_TAPS}")));
        assert!(FROST_SHADER.contains(&format!("{TAPS}.0, {MOST_TAPS}.0")));
    }
}
