//! A page's color (navigate look milestone 1, step 6): what Navigate's
//! toolbar takes, as AlbumWall's play bar takes a cover's.
//!
//! Once a page has loaded, [`SCRIPT`] runs in our own world (it sees the
//! page's elements, not its scripts) and posts what it found to our handler:
//! the page's theme-color if it sets one (and its media query matches), and
//! the background colors at points across the top of the page as laid out
//! (each element's own background, laid over those behind it, down to the
//! page's ground). No pixels are read back and nothing runs per frame: one
//! look per load (the battery).
//!
//! [`analysis`] turns what was posted into vergence-look's palette analysis
//! (hue, saturation, highlight). The theme-color, when there is one, is the
//! page's own word for its color and wins. The sampled colors count toward a
//! hue only as far as they cover the band: a white page with one blue button
//! is a white page, not a blue one.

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

/// Posts lines "t r g b" (the theme-color, if any) and "s r g b" (each point
/// of the band, top row first). Errors are swallowed: a page that breaks the
/// look simply gets no color.
pub const SCRIPT: &str = r#"(()=>{try{
const parse=s=>{const m=/rgba?\(([^)]+)\)/.exec(s||'');if(!m)return null;
const p=m[1].split(/[\s,\/]+/).filter(Boolean).map(Number);return [p[0],p[1],p[2],p.length>3?p[3]:1]};
const probe=c=>{const d=document.createElement('i');d.style.color='rgba(0,0,0,0)';d.style.color=c;
(document.body||document.documentElement).appendChild(d);const v=parse(getComputedStyle(d).color);d.remove();return v};
const out=[];
for(const m of document.querySelectorAll('meta[name="theme-color" i]')){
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
window.webkit.messageHandlers.vergenceColor.postMessage(out.join('\n'))}catch(e){}})()"#;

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
    let colored = band
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let (_, s, l) = vergence_look::palette::to_hsl(Rgb(p[0], p[1], p[2]));
            s * (1.0 - (2.0 * l - 1.0).abs()) > 0.05
        })
        .count();
    a.saturation *= (colored as f64 / n as f64 / FULL_COVER).min(1.0);
    Some(PageColor { analysis: a, theme: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(rows: [&str; 3]) -> String {
        rows.iter().flat_map(|c| std::iter::repeat_n(format!("s {c}"), ACROSS)).collect::<Vec<_>>().join("\n")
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
