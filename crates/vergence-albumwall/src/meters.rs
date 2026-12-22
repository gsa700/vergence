//! The play bar's meters: one of four at a time in a strip of one fixed
//! size, changed by a click (the Avalonia app's Meters.cs): the VU pair,
//! LED bars, a 31-band analyzer, and the blue output meters. The style's
//! name shows for a moment as it changes, so a click does not look like a
//! fault; the width is the VU pair's, so nothing beside the strip moves.
//!
//! The window steps the shown style toward the levels being heard
//! (Meters::step) and puts what to draw in a Readout the strip's drawing
//! reads as it draws: the tick redraws without building the view again.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_albumwall::colors::{self, Palette, Rgb};
use vergence_albumwall::player::Levels;
use vergence_albumwall::settings::MeterStyle;
use vergence_albumwall::spectrum::BANDS;
use vergence_scene::{Color, Point, Rect, Scene};
use vergence_text::Fonts;
use vergence_widgets::{ButtonLook, Element, Length, button, drawing};

use crate::wallview::color;
use crate::{Msg, outputmeter, vumeter};

/// How long the style's name shows, and its fade at the end.
const FLASH: Duration = Duration::from_millis(1100);
const FADE: f32 = 0.18;

/// LED bars: 32 segments a side reading the PEAK, -30 dBFS at the first and
/// +3 past the last (a level after ReplayGain can pass 0); amber from the
/// 24th (about -6), red from the 30th (0 dBFS: the top of the record).
const SEGMENTS: usize = 32;
const LED_FLOOR: f64 = -30.0;
const LED_TOP: f64 = 3.0;
const AMBER_FROM: usize = 23;
const RED_FROM: usize = 29;
/// Segments a second down; how long a peak holds, then falls.
const LED_RELEASE: f64 = 20.0;
const LED_HOLD: f64 = 0.9;
const LED_PEAK_FALL: f64 = 12.5;

/// The analyzer's scale in dB of a band (a full-scale sine reads 0): music
/// spreads its energy over many bands, so each sits well below the whole
/// (the busy ones -17 to -40, the bottom octave and the top -60 to -80);
/// -60 to -6 shows both ends with the loudest band near the top.
const RTA_FLOOR: f64 = -60.0;
const RTA_TOP: f64 = -6.0;
/// The bar's whole height a second down; the cap's hold and fall.
const RTA_RELEASE: f64 = 1.0;
const RTA_HOLD: f64 = 0.6;
const RTA_PEAK_FALL: f64 = 0.55;
/// Frequencies marked under the bars: their bands and words.
const RTA_MARKS: [(usize, &str); 4] = [(0, "20"), (7, "100"), (17, "1k"), (27, "10k")];

/// A bar that rises at once and falls at a rate, with a held peak above it
/// that waits, then falls: an LED side (in segments) or an analyzer band
/// (in its height, 0 to 1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bar {
    pub level: f64,
    pub peak: f64,
    held: f64,
}

impl Bar {
    fn step(&mut self, target: f64, seconds: f64, release: f64, hold: f64, fall: f64) {
        self.level = if target > self.level { target } else { target.max(self.level - release * seconds) };
        if self.level >= self.peak {
            self.peak = self.level;
            self.held = 0.0;
        } else {
            self.held += seconds;
            if self.held > hold {
                self.peak = self.level.max(self.peak - fall * seconds);
            }
        }
    }

    fn resting(&self) -> bool {
        self.level <= 0.0 && self.peak <= 0.0
    }
}

/// What the strip draws: the style, each style's state, the name showing.
#[derive(Debug, Clone, PartialEq)]
pub struct Readout {
    pub style: MeterStyle,
    pub vu: [f32; 2],
    pub output: [f32; 2],
    pub led: [Bar; 2],
    pub rta: [Bar; BANDS],
    pub peak_hold: bool,
    pub flash: Option<Instant>,
}

impl Default for Readout {
    fn default() -> Readout {
        Readout {
            style: MeterStyle::Vu,
            vu: [0.0; 2],
            output: [0.0; 2],
            led: [Bar::default(); 2],
            rta: [Bar::default(); BANDS],
            peak_hold: true,
            flash: None,
        }
    }
}

pub type Shared = Rc<RefCell<Readout>>;

/// Every style's state; only the one shown is stepped (a style shown again
/// carries on from where it was left).
#[derive(Debug, Clone, Default)]
pub struct Meters {
    vu: [vumeter::Needle; 2],
    output: [outputmeter::Needle; 2],
    led: [Bar; 2],
    rta: [Bar; BANDS],
    flash: Option<Instant>,
}

impl Meters {
    /// The shown style moved on toward `levels` (and the analyzer's `bands`,
    /// when they were read) by `seconds`; true while anything still moves.
    pub fn step(&mut self, style: MeterStyle, levels: Levels, bands: Option<&[f32; BANDS]>, seconds: f64) -> bool {
        let moving = match style {
            MeterStyle::Vu => {
                for (n, d) in self.vu.iter_mut().zip(levels.rms) {
                    n.level(d);
                    n.step(seconds);
                }
                self.vu.iter().any(|n| !n.resting())
            }
            MeterStyle::Output => {
                for (n, d) in self.output.iter_mut().zip(levels.peak) {
                    n.level(d);
                    n.step(seconds);
                }
                self.output.iter().any(|n| !n.resting())
            }
            MeterStyle::Led => {
                for (b, d) in self.led.iter_mut().zip(levels.peak) {
                    let target = if d.is_finite() {
                        ((d - LED_FLOOR) / (LED_TOP - LED_FLOOR) * SEGMENTS as f64).clamp(0.0, SEGMENTS as f64)
                    } else {
                        0.0
                    };
                    b.step(target, seconds, LED_RELEASE, LED_HOLD, LED_PEAK_FALL);
                }
                self.led.iter().any(|b| !b.resting())
            }
            MeterStyle::Rta => {
                for (i, b) in self.rta.iter_mut().enumerate() {
                    let db = bands.map_or(f64::NEG_INFINITY, |x| x[i] as f64);
                    let target =
                        if db.is_finite() { ((db - RTA_FLOOR) / (RTA_TOP - RTA_FLOOR)).clamp(0.0, 1.0) } else { 0.0 };
                    b.step(target, seconds, RTA_RELEASE, RTA_HOLD, RTA_PEAK_FALL);
                }
                self.rta.iter().any(|b| !b.resting())
            }
        };
        if self.flash.is_some_and(|f| f.elapsed() >= FLASH) {
            self.flash = None;
        }
        moving || self.flash.is_some()
    }

    /// Whether the shown style is still (nothing to tick for).
    pub fn resting(&self, style: MeterStyle) -> bool {
        self.flash.is_none()
            && match style {
                MeterStyle::Vu => self.vu.iter().all(|n| n.resting()),
                MeterStyle::Output => self.output.iter().all(|n| n.resting()),
                MeterStyle::Led => self.led.iter().all(|b| b.resting()),
                MeterStyle::Rta => self.rta.iter().all(|b| b.resting()),
            }
    }

    /// A style a person chose: its name shows for a moment.
    pub fn flash(&mut self) {
        self.flash = Some(Instant::now());
    }

    pub fn readout(&self, style: MeterStyle, peak_hold: bool) -> Readout {
        Readout {
            style,
            vu: [self.vu[0].x as f32, self.vu[1].x as f32],
            output: [self.output[0].x as f32, self.output[1].x as f32],
            led: self.led,
            rta: self.rta,
            peak_hold,
            flash: self.flash,
        }
    }
}

/// What the LED bars and the analyzer are drawn in on the play bar's light
/// tone: the bar's own dark text, its unlit segments the same ink faint,
/// amber and red at the top, and the analyzer's green, from the wall's hue.
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub lit: Color,
    pub unlit: Color,
    pub amber: Color,
    pub red: Color,
    pub label: Color,
    pub green: Color,
}

impl Ink {
    pub fn on_light(p: &Palette, hue: f64) -> Ink {
        let Rgb(r, g, b) = p.on_light;
        Ink {
            lit: color(p.on_light),
            unlit: Color::rgba(r, g, b, 0x24),
            amber: Color::rgb(0xA3, 0x5F, 0x00),
            red: Color::rgb(0xB0, 0x30, 0x2A),
            label: color(p.on_light_dim),
            green: color(meter_green(hue)),
        }
    }
}

/// The analyzer's green: a green nudged a third of the way toward the
/// wall's hue (at most 25 degrees), dark enough for the light bar.
pub fn meter_green(wall_hue: f64) -> Rgb {
    const GREEN: f64 = 130.0;
    let delta = ((wall_hue - GREEN) % 360.0 + 540.0) % 360.0 - 180.0;
    colors::from_hsl(GREEN + (delta / 3.0).clamp(-25.0, 25.0), 0.60, 0.30)
}

/// The width of text in `face` at `size` (drawn nowhere).
fn measure(scene: &mut Scene, fonts: &mut Fonts, face: vergence_text::FaceId, size: f32, s: &str) -> f32 {
    vergence_render::text(scene, fonts, face, size, Color::rgba(0, 0, 0, 0), Point::new(-1e5, -1e5), s)
}

fn led(scene: &mut Scene, fonts: &mut Fonts, r: Rect, bars: &[Bar; 2], hold: bool, ink: &Ink, mono: &str) {
    let (row_h, row_gap, label_w, size) = (12.0, 8.0, 12.0, 10.0);
    let top = r.y + (r.h - 2.0 * row_h - row_gap) / 2.0;
    let face = fonts.face(mono, 500, false);
    for (i, (bar, name)) in bars.iter().zip(["L", "R"]).enumerate() {
        let y = top + i as f32 * (row_h + row_gap);
        if let Some(face) = face {
            vergence_render::text(
                scene,
                fonts,
                face,
                size,
                ink.label,
                Point::new(r.x, y + row_h / 2.0 + size * 0.35),
                name,
            );
        }
        let gap = 1.0;
        let x0 = r.x + label_w;
        let w = (r.w - label_w - (SEGMENTS - 1) as f32 * gap) / SEGMENTS as f32;
        let lit = bar.level.round() as usize;
        let peak = (bar.peak.round() as usize).checked_sub(1);
        for s in 0..SEGMENTS {
            let on = s < lit || (hold && Some(s) == peak);
            let c = if !on {
                ink.unlit
            } else if s >= RED_FROM {
                ink.red
            } else if s >= AMBER_FROM {
                ink.amber
            } else {
                ink.lit
            };
            scene.fill(Rect::new(x0 + s as f32 * (w + gap), y, w, row_h), c);
        }
    }
}

fn rta(scene: &mut Scene, fonts: &mut Fonts, r: Rect, bars: &[Bar; BANDS], hold: bool, ink: &Ink, mono: &str) {
    let (label_h, size, gap, cap) = (12.0, 9.0, 2.0, 2.0);
    let w = (r.w - (BANDS - 1) as f32 * gap) / BANDS as f32;
    let floor = r.y + r.h - label_h;
    let room = floor - r.y - cap - 1.0;
    for (b, bar) in bars.iter().enumerate() {
        let x = r.x + b as f32 * (w + gap);
        scene.fill(Rect::new(x, floor - 1.0, w, 1.0), ink.unlit);
        let h = (bar.level as f32 * room).round();
        if h > 0.0 {
            scene.fill(Rect::new(x, floor - h, w, h), ink.green);
        }
        let p = (bar.peak as f32 * room).round();
        if p > 0.0 && hold {
            scene.fill(Rect::new(x, floor - p - cap, w, cap), if bar.peak > 0.92 { ink.red } else { ink.amber });
        }
    }
    if let Some(face) = fonts.face(mono, 500, false) {
        for (band, text) in RTA_MARKS {
            let tw = measure(scene, fonts, face, size, text);
            let x = (r.x + band as f32 * (w + gap)).min(r.x + r.w - tw);
            vergence_render::text(
                scene,
                fonts,
                face,
                size,
                ink.label,
                Point::new(x, floor + label_h / 2.0 + size * 0.45),
                text,
            );
        }
    }
}

/// The style's name over the strip, fading out at the end.
fn flash(scene: &mut Scene, fonts: &mut Fonts, r: Rect, name: &str, since: Duration, mono: &str) {
    let left = 1.0 - since.as_secs_f32() / FLASH.as_secs_f32();
    if left <= 0.0 {
        return;
    }
    let alpha = (left / FADE).min(1.0);
    let Some(face) = fonts.face(mono, 500, false) else { return };
    let size = 11.0;
    let tw = measure(scene, fonts, face, size, name);
    let (w, h) = (tw + 16.0, size + 8.0);
    let b = Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h);
    scene.fill_rounded(b, 4.0, Color::rgba(0x15, 0x12, 0x0D, (0xCC as f32 * alpha) as u8));
    let text = Color::rgba(0xF3, 0xEE, 0xE6, (255.0 * alpha) as u8);
    vergence_render::text(scene, fonts, face, size, text, Point::new(b.x + 8.0, b.y + 4.0 + size * 0.8), name);
}

/// The strip, `w` x `h`: a click moves the style on.
pub fn strip(shown: Shared, ink: Ink, w: f32, h: f32) -> Element<Msg> {
    let name = format!("Meters: {}. Click to change their style", spoken(shown.borrow().style));
    let face = drawing(move |scene, fonts, r: Rect, theme| {
        let s = shown.borrow();
        let (mono, sans) = (&theme.mono, &theme.font);
        let gap = 8.0;
        let each = (r.w - gap) / 2.0;
        let halves = [Rect::new(r.x, r.y, each, r.h), Rect::new(r.x + each + gap, r.y, each, r.h)];
        match s.style {
            MeterStyle::Vu => {
                for (half, x) in halves.into_iter().zip(s.vu) {
                    vumeter::draw(scene, fonts, half, x, mono, sans);
                }
            }
            MeterStyle::Output => {
                for (half, x) in halves.into_iter().zip(s.output) {
                    outputmeter::draw(scene, fonts, half, x, mono, sans);
                }
            }
            MeterStyle::Led => led(scene, fonts, r, &s.led, s.peak_hold, &ink, mono),
            MeterStyle::Rta => rta(scene, fonts, r, &s.rta, s.peak_hold, &ink, mono),
        }
        if let Some(at) = s.flash {
            flash(scene, fonts, r, s.style.name(), at.elapsed(), mono);
        }
    })
    .width(Length::Fixed(w))
    .height(Length::Fixed(h));
    button(face).look(ButtonLook::Plain).padding(0.0).on_press(Msg::CycleMeters).name(name)
}

/// The style as a screen reader says it.
fn spoken(style: MeterStyle) -> &'static str {
    match style {
        MeterStyle::Vu => "VU",
        MeterStyle::Led => "LED bars",
        MeterStyle::Rta => "31-band analyzer",
        MeterStyle::Output => "output meters",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(rms: f64, peak: f64) -> Levels {
        Levels { rms: [rms; 2], peak: [peak; 2] }
    }

    #[test]
    fn only_the_shown_style_moves() {
        let mut m = Meters::default();
        assert!(m.step(MeterStyle::Led, levels(-12.0, -3.0), None, 1.0 / 30.0));
        let r = m.readout(MeterStyle::Led, true);
        assert!(r.led[0].level > 20.0, "LED lit to {}", r.led[0].level);
        assert_eq!(r.vu, [0.0; 2], "the VU did not move");
        assert!(m.resting(MeterStyle::Vu) && !m.resting(MeterStyle::Led));
    }

    #[test]
    fn the_led_peak_holds_then_falls() {
        let mut b = Bar::default();
        b.step(30.0, 0.033, LED_RELEASE, LED_HOLD, LED_PEAK_FALL);
        for _ in 0..20 {
            b.step(0.0, 0.033, LED_RELEASE, LED_HOLD, LED_PEAK_FALL);
        }
        // 0.66 s: the bar fell 20 segments a second, the peak held.
        assert!((b.level - (30.0 - 20.0 * 0.66)).abs() < 0.01, "{}", b.level);
        assert_eq!(b.peak, 30.0);
        for _ in 0..200 {
            b.step(0.0, 0.033, LED_RELEASE, LED_HOLD, LED_PEAK_FALL);
        }
        assert!(b.resting());
    }

    #[test]
    fn the_analyzer_falls_to_rest_without_readings() {
        let mut m = Meters::default();
        let mut bands = [-80.0f32; BANDS];
        bands[17] = -10.0;
        m.step(MeterStyle::Rta, Levels::SILENT, Some(&bands), 0.033);
        assert!(m.readout(MeterStyle::Rta, true).rta[17].level > 0.9);
        for _ in 0..200 {
            m.step(MeterStyle::Rta, Levels::SILENT, None, 0.033);
        }
        assert!(m.resting(MeterStyle::Rta));
    }

    #[test]
    fn a_flash_keeps_the_tick_going_then_ends() {
        let mut m = Meters::default();
        m.flash();
        assert!(!m.resting(MeterStyle::Vu));
        assert!(m.step(MeterStyle::Vu, Levels::SILENT, None, 0.033));
        m.flash = Some(Instant::now() - FLASH);
        assert!(!m.step(MeterStyle::Vu, Levels::SILENT, None, 0.033));
        assert!(m.resting(MeterStyle::Vu));
    }

    #[test]
    fn the_analyzers_green_leans_toward_the_wall() {
        let base = meter_green(130.0);
        assert_eq!(base, colors::from_hsl(130.0, 0.60, 0.30));
        // A blue wall pulls it at most 25 degrees, the short way round.
        assert_eq!(meter_green(250.0), colors::from_hsl(155.0, 0.60, 0.30));
        assert_eq!(meter_green(20.0), colors::from_hsl(105.0, 0.60, 0.30));
    }
}
