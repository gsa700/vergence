//! The open album on screen (step 5): its panel under its row, in its own
//! colors: the arrow pointing at its tile, the body fading into the wall
//! at its foot, the title, artist and header line, the track list in two
//! columns (a track pressed plays from it, step 6), the 260-point sleeve
//! that is the play button (a translucent play overlay under the pointer).

use std::rc::Rc;
use std::sync::Arc;

use vergence_albumwall::lyrics::Lyrics;

use vergence_albumwall::colors::{Palette, Rgb};
use vergence_albumwall::covers::{self, Covers};
use vergence_albumwall::library::Album;
use vergence_albumwall::panel::{self, Line};
use vergence_albumwall::wall;
use vergence_scene::{Color, Point, Rect};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, button, column, drawing, label, panel as boxed, picture, row, space,
    stack,
};

use crate::Msg;
use crate::lyricsview;
use crate::wallview::color;

/// The playing song's words, for the open album that is playing: the Show
/// Lyrics button in the kept row, and the view in place of the tracks when on.
#[derive(Clone)]
pub struct Words {
    pub lyrics: Arc<Lyrics>,
    pub on: bool,
    pub seconds: f64,
    pub length: f64,
    pub motion: Rc<lyricsview::Motion>,
    pub reduced: bool,
    /// How opaque the title and tracks are behind the words: 0.22 while the
    /// words show, 1 without, easing between over 250 ms (the Avalonia app's
    /// DockPanel.tracks.behind), blurred by up to 7 points with it.
    pub behind: f32,
}

/// The Lyrics button under the sleeve (the Avalonia app's Button.panel
/// onwall): "Show Lyrics" / "Hide Lyrics", a clock face when the words are timed.
fn lyrics_button(w: &Words, text: f32) -> Element<Msg> {
    let ink = Color::rgb(0xF3, 0xEE, 0xE6);
    let words = if w.on { "Hide Lyrics" } else { "Show Lyrics" };
    let mut parts: Vec<Element<Msg>> = Vec::new();
    if w.lyrics.timed {
        let side = (12.0 * text).round();
        parts.push(
            drawing(move |scene, _, r: Rect, _| {
                let d = r.w.min(r.h);
                let k = d / 14.0;
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                scene.stroke(Rect::new(cx - 6.0 * k, cy - 6.0 * k, 12.0 * k, 12.0 * k), 6.0 * k, 1.4 * k.max(0.8), ink);
                scene.line(Point::new(cx, cy - 3.5 * k), Point::new(cx, cy), 1.4 * k.max(0.8), ink);
                scene.line(Point::new(cx, cy), Point::new(cx + 2.5 * k, cy + 1.5 * k), 1.4 * k.max(0.8), ink);
            })
            .width(Length::Fixed(side))
            .height(Length::Fixed(side)),
        );
    }
    parts.push(label(words).size(12.0).color(ink));
    button(row(parts).spacing(7.0).align(Align::Center))
        .look(ButtonLook::Custom {
            fill: Some(Color::rgba(255, 255, 255, 0x26)),
            edge: Some((Color::rgba(255, 255, 255, 0x33), 1.0)),
            radius: 4.0,
        })
        .padding(Padding::hv(6.0, 15.0))
        .on_press(Msg::Lyrics)
        .name(words)
}

fn alpha(c: Rgb, a: u8) -> Color {
    Color::rgba(c.0, c.1, c.2, a)
}

/// The panel's ground: the arrow over the tile at `item`'s column (worked
/// out from the width the grid gives it, as the grid does), the body in
/// the album's color, solid to 72% of its height, then fading to nothing.
/// `down`: the panel sits above its album's row (an album in the row under
/// an open panel took it over in place: WallRows.PointsDown) and everything
/// is mirrored: the arrow at its foot pointing down, the fade at its head.
fn ground(item: usize, p: &Palette, down: bool) -> Element<Msg> {
    let c = p.panel;
    drawing(move |scene, _, r: Rect, _| {
        let (cols, cover) = wall::columns(r.w);
        let col = item % cols.max(1);
        let cx = r.x + col as f32 * (cover + wall::GAP) + cover / 2.0;
        // The arrow, a triangle pointing at the album, as thin bands.
        let bands = 22;
        for k in 0..bands {
            let t = (k as f32 + 0.5) / bands as f32;
            let (half, y) = if down {
                (panel::ARROW_W / 2.0 * (1.0 - t), r.y + r.h - panel::MARGIN + t * panel::ARROW_H)
            } else {
                (panel::ARROW_W / 2.0 * t, r.y + panel::MARGIN - panel::ARROW_H + t * panel::ARROW_H)
            };
            scene.fill(Rect::new(cx - half, y, half * 2.0, panel::ARROW_H / bands as f32 + 0.1), color(c));
        }
        // The body: solid, fading to the wall over its last 28% (its first,
        // pointing down).
        let h = (r.h - panel::MARGIN).max(0.0);
        let top = if down { r.y } else { r.y + panel::MARGIN };
        let solid = h * 0.72;
        let fade = h - solid;
        let steps = 24;
        // Rounded at the outer end alone: rounded where the fade starts too,
        // it left a notch at each side. Drawn longer and cut there.
        let (y, long) = if down { (top + fade, top + fade - 12.0) } else { (top, top) };
        scene.push_clip(Rect::new(r.x, y, r.w, solid), 0.0);
        scene.fill_rounded(Rect::new(r.x, long, r.w, solid + 12.0), 6.0, color(c));
        scene.pop_clip();
        for k in 0..steps {
            let f = (k as f32 + 0.5) / steps as f32;
            let (a, y) = if down {
                ((255.0 * f) as u8, top + fade * k as f32 / steps as f32)
            } else {
                ((255.0 * (1.0 - f)) as u8, top + solid + fade * k as f32 / steps as f32)
            };
            scene.fill(Rect::new(r.x, y, r.w, fade / steps as f32 + 0.1), alpha(c, a));
        }
    })
    .width(Length::FILL)
    .height(Length::FILL)
}

/// One line of the track list.
#[allow(clippy::too_many_arguments)]
fn line(
    album_index: usize,
    album: &Album,
    l: &Line,
    p: &Palette,
    text: f32,
    playing: Option<usize>,
    cursor: Option<usize>,
    still: bool,
) -> Element<Msg> {
    match l {
        Line::Disc(words) => boxed(label(words.clone()).size(11.0).weight(700).color(color(p.accent)))
            .padding(Padding { top: 14.0, right: 0.0, bottom: 5.0, left: 0.0 })
            .radius(0.0),
        Line::Track(i) => {
            let t = &album.tracks[*i];
            let number = if t.number > 0 { t.number.to_string() } else { String::new() };
            let num_w = (panel::NUMBER * text).ceil() - 10.0;
            // The track coming out of the speakers: a ▶ where its number was,
            // breathing slowly, and its title in semibold. The Avalonia app's
            // (MainWindow.Pulse): in the words' color, from full to 35% and
            // back over 2.2 s, stepped twelve times a second (main.rs, the
            // PULSE timer, only while it plays with the album open). With
            // motion reduced it holds still ("the marker holds still", the
            // Avalonia app's Accessibility page). It holds still too while the
            // tracks are faded and blurred behind the lyrics: unseen there,
            // and a mark changing every frame would make the server blur the
            // whole tall column again every frame instead of reusing it.
            let here = playing == Some(*i);
            let mark: Element<Msg> = if here {
                let c = color(p.text);
                row(vec![
                    space().width(Length::FILL),
                    drawing(move |scene, _, r: Rect, theme| {
                        let pulse = if still || theme.reduced_motion {
                            1.0
                        } else {
                            let s = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0.0, |d| d.as_secs_f64());
                            (0.675 + 0.325 * (s / 2.2 * std::f64::consts::TAU).cos()) as f32
                        };
                        let (h, w) = (9.0, 8.0);
                        let cy = r.y + r.h / 2.0;
                        for k in 0..18 {
                            let t = (k as f32 + 0.5) / 18.0;
                            let len = w * (1.0 - (2.0 * t - 1.0).abs());
                            scene.fill(
                                Rect::new(r.x + r.w - w, cy - h / 2.0 + t * h, len, h / 18.0 + 0.05),
                                Color::rgba(c.r, c.g, c.b, (255.0 * pulse) as u8),
                            );
                        }
                    })
                    .width(Length::Fixed(10.0))
                    .height(Length::Fixed(12.0)),
                ])
                .width(Length::Fixed(num_w))
            } else {
                label(number).size(12.0).color(color(p.text_dim)).align(Align::End).width(Length::Fixed(num_w))
            };
            button(
                row(vec![
                    mark,
                    space().width(Length::Fixed(10.0)),
                    label(t.title.clone())
                        .size(14.0)
                        .weight(if here { 600 } else { 400 })
                        .color(color(p.text))
                        .elide()
                        .width(Length::FILL),
                    label(panel::duration(t.millis)).size(12.0).color(color(p.text_dim)),
                ])
                .align(Align::Center)
                .width(Length::FILL)
                .height(Length::Fixed((panel::LINE * text).ceil())),
            )
            // The keyboard's track: a wash of the panel's text color (the
            // pointer's hover, held where the arrows put it). The playing
            // track's: a white wash, which shows on every album's color, held
            // as the Avalonia app holds it (Button.track.playing).
            .look(if cursor == Some(*i) {
                ButtonLook::Custom { fill: Some(alpha(p.text, 38)), edge: Some((alpha(p.text, 110), 1.0)), radius: 3.0 }
            } else if here {
                ButtonLook::Custom { fill: Some(Color::rgba(255, 255, 255, 0x1F)), edge: None, radius: 3.0 }
            } else {
                ButtonLook::Plain
            })
            .padding(Padding::hv(0.0, panel::LINE_PAD))
            .width(Length::FILL)
            .on_press(Msg::Play(album_index, *i))
            .on_menu(Msg::Menu(vergence_albumwall::itemmenu::Target::Track(album_index, *i)))
        }
    }
}

/// The sleeve: the cover at 260 points, the play button; under the pointer
/// a translucent wash, a disc and a triangle.
fn sleeve(album_index: usize, album: &Album, covers: Option<&Covers>, scale: f32) -> Element<Msg> {
    let s = panel::SLEEVE;
    let ph = color(wall::placeholder(&album.album_artist, &album.title));
    let px = (s * scale).ceil();
    let cover = album.front.as_ref().and_then(|art| covers?.get(&covers::Key::of(art, covers::bucket(px))));
    // As a tile's (the Avalonia sleeve's Album.CoverStretch and GroundOpacity):
    // the color only while there is no cover; one square to within 6% fills
    // the sleeve, an oblong one sits whole on the panel.
    let mut layers = Vec::new();
    match cover {
        Some(c) => {
            let (iw, ih) = (c.image.width.max(1) as f32, c.image.height.max(1) as f32);
            let fit = if (iw - ih).abs() <= 0.06 * iw.max(ih) {
                vergence_widgets::Fit::Cover
            } else {
                vergence_widgets::Fit::Contain
            };
            layers.push(picture(c.image).fit(fit).radius(3.0).width(Length::Fixed(s)).height(Length::Fixed(s)));
        }
        None => layers.push(boxed(space()).color(ph).radius(3.0).width(Length::Fixed(s)).height(Length::Fixed(s))),
    }
    layers.push(
        drawing(move |scene, _, r: Rect, _| {
            scene.fill_rounded(r, 3.0, Color::rgba(0, 0, 0, 46));
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            scene.fill_rounded(Rect::new(cx - 44.0, cy - 44.0, 88.0, 88.0), 44.0, Color::rgba(0, 0, 0, 89));
            // The triangle, 27 wide and 32 tall, nudged right as the eye expects.
            let bands = 32;
            for k in 0..bands {
                let y = cy - 16.0 + k as f32;
                let t = 1.0 - ((k as f32 + 0.5) - 16.0).abs() / 16.0;
                scene.fill(Rect::new(cx - 13.5 + 3.5, y, 27.0 * t, 1.05), Color::rgba(255, 255, 255, 232));
            }
            let _ = Point::new(0.0, 0.0);
        })
        .width(Length::Fixed(s))
        .height(Length::Fixed(s))
        .shown_on_hover(),
    );
    button(stack(layers))
        .look(ButtonLook::Plain)
        .padding(0.0)
        .on_press(Msg::Play(album_index, 0))
        .name(format!("Play {}", album.title))
}

/// The panel's contents: the header, the track list, the sleeve.
#[allow(clippy::too_many_arguments)]
fn contents(
    i: usize,
    album: &Album,
    p: &Palette,
    covers: Option<&Covers>,
    scale: f32,
    text: f32,
    playing: Option<usize>,
    cursor: Option<usize>,
    down: bool,
    words: Option<Words>,
) -> Element<Msg> {
    let (left, right) = panel::columns(album);
    let behind = words.as_ref().map_or(1.0, |w| w.behind);
    let full = *p;
    let col = |lines: &[Line]| -> Element<Msg> {
        column(lines.iter().map(|l| line(i, album, l, p, text, playing, cursor, behind < 1.0)).collect())
            .width(Length::FILL)
    };
    let words_col = column(vec![
        label(album.title.clone()).size(21.0).weight(700).color(color(p.text)).elide().width(Length::FILL),
        label(album.album_artist.clone()).size(14.0).color(color(p.text_dim)).elide().width(Length::FILL),
        boxed(label(panel::header_line(album)).size(11.0).color(color(p.text_dim)).elide().width(Length::FILL))
            .padding(Padding { top: 4.0, right: 0.0, bottom: 0.0, left: 0.0 })
            .radius(0.0)
            .width(Length::FILL),
        space().height(Length::Fixed(panel::BUTTON_GAP + (panel::BUTTON_ROW * text).round())),
        boxed(row(vec![col(&left), col(&right)]).spacing(panel::COLUMN_GAP).width(Length::FILL))
            .padding(Padding { top: panel::LIST_GAP, right: 0.0, bottom: 0.0, left: 0.0 })
            .radius(0.0)
            .width(Length::FILL),
    ])
    .spacing(3.0)
    .width(Length::FILL);
    // The words over the whole of the album's side, title and tracks
    // together, faded behind them while they show (the Avalonia app's panel).
    // Behind the words: faded to 22% and blurred by 7 points (the Avalonia
    // app's DockPanel.tracks.behind), easing in and out with the fade.
    let words_col = if behind < 1.0 {
        let shown = ((1.0 - behind) / 0.78).clamp(0.0, 1.0);
        words_col.opacity(behind).blur(7.0 * shown)
    } else {
        words_col
    };
    let mut side = vec![words_col];
    if let Some(w) = words.as_ref().filter(|w| w.on) {
        side.push(lyricsview::view(
            lyricsview::Shown {
                lyrics: w.lyrics.clone(),
                seconds: w.seconds,
                length: w.length,
                bright: full.text,
                dim: full.text_dim,
                text,
                height: panel::words_height(album, text),
            },
            w.motion.clone(),
            w.reduced,
        ));
    }
    let left_side = stack(side).width(Length::FILL);
    // The sleeve, and under it Lyrics while the song playing has words.
    let mut right_side = vec![sleeve(i, album, covers, scale)];
    if let Some(w) = &words {
        right_side.push(
            row(vec![space().width(Length::FILL), lyrics_button(w, text), space().width(Length::FILL)])
                .width(Length::Fixed(panel::SLEEVE)),
        );
    }
    let right_side = column(right_side).spacing(panel::LYRICS_GAP).width(Length::Fixed(panel::SLEEVE));
    boxed(row(vec![left_side, right_side]).spacing(panel::GAP).width(Length::FILL))
        .padding(if down {
            Padding { top: panel::FOOT, right: panel::PAD, bottom: panel::MARGIN + panel::PAD, left: panel::PAD }
        } else {
            Padding { top: panel::MARGIN + panel::PAD, right: panel::PAD, bottom: panel::FOOT, left: panel::PAD }
        })
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
}

/// The open album's panel: its ground always, its contents at `shown`
/// opacity (0 while it unfolds, then fading in; and while contents swap).
#[allow(clippy::too_many_arguments)]
pub fn open(
    i: usize,
    at: usize,
    cursor: Option<usize>,
    album: &Album,
    p: &Palette,
    covers: Option<Arc<Covers>>,
    scale: f32,
    text: f32,
    shown: f32,
    playing: Option<usize>,
    down: bool,
    words: Option<Words>,
) -> Element<Msg> {
    // The arrow points at the album's place on the wall as searched.
    let mut layers = vec![ground(at, p, down)];
    if shown > 0.0 {
        layers.push(contents(i, album, p, covers.as_deref(), scale, text, playing, cursor, down, words).opacity(shown));
    }
    stack(layers)
        .width(Length::FILL)
        .height(Length::FILL)
        .on_menu(Msg::Menu(vergence_albumwall::itemmenu::Target::Album(i)))
}
