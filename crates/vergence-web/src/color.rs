//! A page's color (navigate look milestone 1, step 6): what Navigate's
//! toolbar takes, as AlbumWall's play bar takes a cover's.
//!
//! As soon as a page's markup is in (its theme-color with it, before its
//! pictures and the rest have loaded: Mood Lighting from the start), as one
//! of the page's watchers (scriptlets.rs), and again once it has loaded,
//! [`SCRIPT`] runs in our own world (it sees the
//! page's elements, not its scripts) and posts what it found to our handler:
//! the page's theme-color if it sets one (and its media query matches), and
//! the background colors at points across the top of the page as laid out
//! (each element's own background, laid over those behind it, down to the
//! page's ground). No pixels are read back and nothing runs per frame: two
//! looks per load (the battery).
//!
//! [`analysis`] turns what was posted into vergence-look's palette analysis
//! (hue, saturation, highlight). The theme-color, when there is one, is the
//! page's own word for its color and wins. The sampled colors count toward a
//! hue only as far as they cover the band: a white page with one blue button
//! is a white page, not a blue one.
//!
//! A page with no theme-color is looked at as AlbumWall looks at a cover:
//! the frame it shows, shrunk to [`GRID_W`] x [`GRID_H`] (on the GPU when
//! the frame is there, a few hundred bytes read back; from the shared
//! picture when WebKit draws on the processor), its photos and colored
//! blocks counting as far as they cover it ([`content_analysis`]). The
//! script asks again a moment after the page has loaded (pictures decoded)
//! and once scrolling stops (`r`), so the color follows what is in view;
//! the band is what is left when there is no frame to look at.

use vergence_look::Rgb;
use vergence_look::palette::{Analysis, Sample, analyze};

/// The handler the script posts to (registered in the media watcher's world).
pub const HANDLER: &str = "vergenceColor";

/// Points across the band: 16 across, at three depths from the top.
const ACROSS: usize = 16;
const ROWS: usize = 3;

/// The share of the band that must hold color for its color to count fully
/// (a colored header across the top is about a third to two thirds of it).
const FULL_COVER: f64 = 0.3;

/// The frame looked at this small: about one point a 70 across a window.
pub const GRID_W: u32 = 24;
pub const GRID_H: u32 = 16;

/// The share of the view that must hold color for its color to count fully
/// (less than the band's: a photo in a column of text is the page's color),
/// and the least that counts at all (an icon or a colored word is not).
const FULL_COVER_CONTENT: f64 = 0.15;
const LEAST_COVER_CONTENT: f64 = 0.04;

/// Posts lines "t r g b" (the theme-color, if any) and "s r g b" (each point
/// of the band, top row first). Without a theme-color it then posts "r" (look
/// again) 800 ms on, and 300 ms after each scroll stops (a listener of its
/// own world, set once a document). Errors are swallowed: a page that breaks
/// the look simply gets no color. The script as [`script`] gives it.
const SCRIPT: &str = r#"(()=>{try{
const parse=s=>{const m=/rgba?\(([^)]+)\)/.exec(s||'');if(!m)return null;
const p=m[1].split(/[\s,\/]+/).filter(Boolean).map(Number);return [p[0],p[1],p[2],p.length>3?p[3]:1]};
const probe=c=>{const d=document.createElement('i');d.style.color='rgba(0,0,0,0)';d.style.color=c;
(document.body||document.documentElement).appendChild(d);const v=parse(getComputedStyle(d).color);d.remove();return v};
const out=[];
if(SITE)for(const m of document.querySelectorAll('meta[name="theme-color" i]')){
const media=m.getAttribute('media');if(media&&!matchMedia(media).matches)continue;
const c=probe(m.getAttribute('content'));if(c&&c[3]>0){out.push('t '+c.slice(0,3).map(Math.round).join(' '));break}}
const root=parse(getComputedStyle(document.documentElement).backgroundColor);
const body=document.body?parse(getComputedStyle(document.body).backgroundColor):null;
const ground=(root&&root[3]>0)?root:(body&&body[3]>0)?body:[255,255,255,1];
const bg=el=>{const layers=[];while(el&&el.nodeType===1){const c=parse(getComputedStyle(el).backgroundColor);
if(c&&c[3]>0){layers.push(c);if(c[3]>=1)break}el=el.parentElement}
let px=ground.slice(0,3);for(const c of layers.reverse()){px=px.map((v,i)=>v*(1-c[3])+c[i]*c[3])}
return px.map(Math.round)};
const w=innerWidth;
for(const y of [6,24,48]){for(let i=0;i<16;i++){out.push('s '+bg(document.elementFromPoint((i+0.5)*w/16,y)).join(' '))}}
const post=t=>window.webkit.messageHandlers.vergenceColor.postMessage(t);
post(out.join('\n'));
if(out.length&&out[0][0]==='t')return;
setTimeout(()=>post('r'),800);
if(!window.__vergenceColor){window.__vergenceColor=1;let k=0;
addEventListener('scroll',()=>{clearTimeout(k);k=setTimeout(()=>post('r'),300)},{capture:true,passive:true})}
}catch(e){}})()"#;

/// The script for a page: its theme-color read when `site` (a site's own
/// color counts), else never, so the colors in view alone give its color.
pub fn script(site: bool) -> String {
    SCRIPT.replacen("if(SITE)", if site { "if(1)" } else { "if(0)" }, 1)
}

/// What the script posted with its theme-color left out.
pub fn without_theme(text: &str) -> String {
    text.lines().filter(|l| !l.starts_with("t ")).collect::<Vec<_>>().join("\n")
}

/// Whether the script's text asks only for another look at the frame.
pub fn again(text: &str) -> bool {
    text.trim() == "r"
}

/// The frame `shown` holds, shrunk to GRID_W x GRID_H (RGBA, rows from the
/// top); None with no frame of its page yet (the last page's would give the
/// last page's color), or where the GPU cannot read its own.
pub fn sample(shown: &mut crate::host::Shown) -> Option<Vec<u8>> {
    sample_at(shown, |_, _| (GRID_W, GRID_H)).map(|(_, _, rgba)| rgba)
}

/// The frame `shown` holds shrunk to the size `size` gives for the frame's
/// own (width, height), RGBA rows from the top, with that size; None as for
/// [`sample`].
pub fn sample_at(shown: &mut crate::host::Shown, size: impl Fn(u32, u32) -> (u32, u32)) -> Option<(u32, u32, Vec<u8>)> {
    if !shown.fresh {
        return None;
    }
    if let Some(k) = &shown.gpu {
        use std::os::fd::AsFd;
        return GPU.with(|g| {
            let mut g = g.borrow_mut();
            let gpu = g.get_or_insert_with(|| vergence_render::Gpu::new().ok()).as_mut()?;
            let planes: Vec<_> = k.planes.iter().map(|(fd, offset, stride)| (fd.as_fd(), *offset, *stride)).collect();
            let (ow, oh) = size(k.width, k.height);
            match gpu.sample_dmabuf(&planes, k.width, k.height, k.format, k.modifier, ow, oh) {
                Ok(p) => Some((ow, oh, p.data)),
                Err(e) => {
                    eprintln!("vergence-web: a page's colors: {e}");
                    None
                }
            }
        });
    }
    let (shm, w, h) = shown.picture.as_mut()?;
    let (ow, oh) = size(*w, *h);
    Some((ow, oh, shrink_to(shm.bytes(), *w, *h, ow, oh)))
}

thread_local! {
    /// A renderer of our own for looking at frames, made at the first look
    /// (None: there is no GPU to look with, and it is not tried again).
    static GPU: std::cell::RefCell<Option<Option<vergence_render::Gpu>>> = const { std::cell::RefCell::new(None) };
}

/// A processor frame (B, G, R, A bytes a pixel, `w` x `h`, rows packed)
/// shrunk to GRID_W x GRID_H RGBA, each the mean of up to 8 x 8 of its
/// pixels (as the GPU's look takes).
pub fn shrink(bgra: &[u8], w: u32, h: u32) -> Vec<u8> {
    shrink_to(bgra, w, h, GRID_W, GRID_H)
}

/// The same, to `gw` x `gh`.
pub fn shrink_to(bgra: &[u8], w: u32, h: u32, gw: u32, gh: u32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let (gw, gh) = (gw as usize, gh as usize);
    let mut out = vec![255u8; gw * gh * 4];
    if w == 0 || h == 0 || bgra.len() < w * h * 4 {
        return out;
    }
    for gy in 0..gh {
        for gx in 0..gw {
            let mut sum = [0u32; 3];
            let mut n = 0u32;
            for j in 0..8 {
                let y = ((gy * 8 + j) * h + h / 2) / (gh * 8);
                for i in 0..8 {
                    let x = ((gx * 8 + i) * w + w / 2) / (gw * 8);
                    let p = (y.min(h - 1) * w + x.min(w - 1)) * 4;
                    sum[0] += bgra[p + 2] as u32;
                    sum[1] += bgra[p + 1] as u32;
                    sum[2] += bgra[p] as u32;
                    n += 1;
                }
            }
            let o = (gy * gw + gx) * 4;
            for c in 0..3 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// A shrunk frame (GRID_W x GRID_H RGBA) as an analysis. AlbumWall's look
/// at the colored part alone (the white and black around a picture are the
/// page, not its color), its saturation as far as that part covers the
/// view; under LEAST_COVER_CONTENT, no color.
pub fn content_analysis(rgba: &[u8]) -> Option<PageColor> {
    let n = (GRID_W * GRID_H) as usize;
    if rgba.len() < n * 4 {
        return None;
    }
    let all = &rgba[..n * 4];
    let colored: Vec<u8> = all.as_chunks::<4>().0.iter().filter(|p| has_color(p)).flatten().copied().collect();
    let share = colored.len() as f64 / all.len() as f64;
    if share < LEAST_COVER_CONTENT {
        let mut a = analyze(&Sample { width: GRID_W as usize, height: GRID_H as usize, rgba: all });
        a.saturation = 0.0;
        return Some(PageColor { analysis: a, theme: false });
    }
    let mut a = analyze(&Sample { width: colored.len() / 4, height: 1, rgba: &colored });
    a.saturation *= (share / FULL_COVER_CONTENT).min(1.0);
    // Its middle lightness, not its brightest quarter's: shrunk, a
    // picture's edge is mixed with the white around it, and those paler
    // points would make every picture's tone pale.
    let mut l: Vec<f64> =
        colored.as_chunks::<4>().0.iter().map(|p| vergence_look::palette::to_hsl(Rgb(p[0], p[1], p[2])).2).collect();
    l.sort_by(f64::total_cmp);
    a.highlight = l[l.len() / 2];
    Some(PageColor { analysis: a, theme: false })
}

/// A pixel with a color of its own (not white, gray or black).
fn has_color(p: &[u8; 4]) -> bool {
    let (_, s, l) = vergence_look::palette::to_hsl(Rgb(p[0], p[1], p[2]));
    s * (1.0 - (2.0 * l - 1.0).abs()) > 0.05
}

/// The share of RGBA pixels with a color of their own.
fn colored_share(rgba: &[u8]) -> f64 {
    let px = rgba.as_chunks::<4>().0;
    px.iter().filter(|p| has_color(p)).count() as f64 / px.len().max(1) as f64
}

/// What a page's color comes to: the analysis, and whether it was the
/// page's theme-color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageColor {
    pub analysis: Analysis,
    pub theme: bool,
}

/// The script's lines as an analysis; None if they hold no color at all.
/// The text is the page's (untrusted): anything not three numbers is skipped.
pub fn analysis(text: &str) -> Option<PageColor> {
    let mut theme = None;
    let mut band: Vec<u8> = Vec::with_capacity(ACROSS * ROWS * 4);
    for line in text.lines().take(1 + ACROSS * ROWS) {
        let mut parts = line.split(' ');
        let kind = parts.next();
        let rgb: Vec<u8> =
            parts.filter_map(|p| p.parse::<f64>().ok()).map(|v| v.round().clamp(0.0, 255.0) as u8).collect();
        let [r, g, b] = rgb[..] else { continue };
        match kind {
            Some("t") if theme.is_none() => theme = Some(Rgb(r, g, b)),
            Some("s") if band.len() < ACROSS * ROWS * 4 => band.extend_from_slice(&[r, g, b, 255]),
            _ => {}
        }
    }
    if let Some(c) = theme {
        let px = [c.0, c.1, c.2, 255];
        return Some(PageColor { analysis: analyze(&Sample { width: 1, height: 1, rgba: &px }), theme: true });
    }
    let n = band.len() / 4;
    if n == 0 {
        return None;
    }
    let mut a = analyze(&Sample { width: ACROSS.min(n), height: n.div_ceil(ACROSS), rgba: &band });
    // Only as much color as covers the band.
    a.saturation *= (colored_share(&band) / FULL_COVER).min(1.0);
    Some(PageColor { analysis: a, theme: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(rows: [&str; 3]) -> String {
        rows.iter().flat_map(|c| std::iter::repeat_n(format!("s {c}"), ACROSS)).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_theme_color_left_out_leaves_the_band() {
        let text = "t 196 85 47\ns 255 255 255\ns 0 0 0";
        assert_eq!(without_theme(text), "s 255 255 255\ns 0 0 0");
        assert!(analysis(&without_theme(text)).is_some_and(|c| !c.theme));
        assert!(analysis(text).is_some_and(|c| c.theme));
    }

    #[test]
    fn the_theme_color_is_read_only_when_a_site_color_counts() {
        assert!(script(true).contains("if(1)for(const m of document.querySelectorAll('meta[name=\"theme-color\""));
        assert!(script(false).contains("if(0)for(const m of document.querySelectorAll('meta[name=\"theme-color\""));
        assert!(!script(true).contains("SITE") && !script(false).contains("SITE"));
    }

    #[test]
    fn the_theme_color_wins() {
        let text = format!("t 196 85 47\n{}", band(["255 255 255"; 3]));
        let c = analysis(&text).unwrap();
        assert!(c.theme);
        assert!((c.analysis.hue - 15.0).abs() < 2.0, "{}", c.analysis.hue);
        assert!(c.analysis.saturation > 0.5);
    }

    #[test]
    fn a_white_page_has_no_color() {
        let c = analysis(&band(["255 255 255"; 3])).unwrap();
        assert!(!c.theme);
        assert!(c.analysis.saturation <= 0.02);
    }

    #[test]
    fn a_colored_header_counts_and_one_button_does_not() {
        let header = analysis(&band(["31 92 90", "31 92 90", "255 255 255"])).unwrap();
        assert!(header.analysis.saturation > 0.3, "{}", header.analysis.saturation);
        assert!((header.analysis.hue - 179.0).abs() < 3.0, "{}", header.analysis.hue);
        let mut lines: Vec<String> = band(["255 255 255"; 3]).lines().map(String::from).collect();
        lines[3] = "s 29 95 180".into();
        let button = analysis(&lines.join("\n")).unwrap();
        assert!(button.analysis.saturation < 0.1, "{}", button.analysis.saturation);
    }

    /// A frame of `w` x `h` BGRA: `top` rows of one color, white below.
    fn frame(w: u32, h: u32, top: u32, bgr: [u8; 3]) -> Vec<u8> {
        let mut f = Vec::new();
        for y in 0..h {
            for _ in 0..w {
                f.extend_from_slice(&if y < top { [bgr[0], bgr[1], bgr[2], 255] } else { [255, 255, 255, 255] });
            }
        }
        f
    }

    #[test]
    fn a_frame_shrinks_the_right_way_up() {
        // A teal top fifth (B, G, R in the frame's bytes).
        let s = shrink(&frame(480, 320, 64, [90, 92, 31]), 480, 320);
        assert_eq!(s.len(), (GRID_W * GRID_H * 4) as usize);
        assert_eq!(&s[..3], &[31, 92, 90]);
        let last = s.len() - 4;
        assert_eq!(&s[last..last + 3], &[255, 255, 255]);
        // Nothing to look at: white, not a fault.
        assert!(shrink(&[], 0, 0).iter().all(|&v| v == 255));
        assert!(shrink(&[1, 2, 3], 480, 320).iter().all(|&v| v == 255));
    }

    #[test]
    fn a_photo_in_view_colors_the_page_and_text_does_not() {
        // A fifth of the view a deep blue photo: the page's color, fully.
        let photo = content_analysis(&shrink(&frame(480, 320, 64, [160, 70, 20]), 480, 320)).unwrap();
        assert!(!photo.theme);
        assert!(photo.analysis.saturation > 0.4, "{}", photo.analysis.saturation);
        assert!((photo.analysis.hue - 218.6).abs() < 3.0, "{}", photo.analysis.hue);
        // Black lines of text on white: no color.
        let mut text = frame(480, 320, 0, [0, 0, 0]);
        for y in (0..320).step_by(6) {
            for x in 40..440 {
                let p = (y * 480 + x) * 4;
                text[p..p + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let t = content_analysis(&shrink(&text, 480, 320)).unwrap();
        assert!(t.analysis.saturation <= 0.02, "{}", t.analysis.saturation);
        assert!(content_analysis(&[0; 12]).is_none());
        // One small green mark on white (an icon): no color.
        let mut mark = frame(480, 320, 0, [0, 0, 0]);
        for y in 100..120 {
            for x in 0..20 {
                let p = (y * 480 + x) * 4;
                mark[p..p + 3].copy_from_slice(&[0, 255, 0]);
            }
        }
        let m = content_analysis(&shrink(&mark, 480, 320)).unwrap();
        assert_eq!(m.analysis.saturation, 0.0);
        // A tenth of the view teal: teal, as strong as two thirds of full.
        let band = content_analysis(&shrink(&frame(480, 320, 32, [90, 92, 31]), 480, 320)).unwrap();
        assert!((band.analysis.hue - 179.0).abs() < 3.0, "{}", band.analysis.hue);
        assert!(band.analysis.saturation > 0.3, "{}", band.analysis.saturation);
        assert!(again("r") && again(" r\n") && !again("t 1 2 3"));
    }

    #[test]
    fn what_a_page_posts_is_bounded_and_checked() {
        assert_eq!(analysis(""), None);
        assert_eq!(analysis("t red\ns 1 2\nx 1 2 3"), None);
        let c = analysis("s 300 -4 12.6").unwrap();
        assert_eq!(c.analysis.highlight, vergence_look::palette::to_hsl(Rgb(255, 0, 13)).2);
        let flood = "s 10 200 30\n".repeat(100_000);
        assert!(analysis(&flood).is_some());
    }
}
