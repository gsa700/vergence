//! The wall on screen (steps 4 and 5): its tiles in the toolkit's grid
//! (only the rows in view built), each cover from the cache, fading in on
//! its placeholder color when it first comes; the title and artist under
//! it; the open album's tile ringed in its accent and turned over to its
//! back, its panel under its row (panelview.rs); the bottom bar with the
//! status line, the counts and the library picker. The wall's ground and
//! the bars take the library's hue (colors.rs).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vergence_albumwall::colors::{Ground, Palette, Rgb};
use vergence_albumwall::covers::{self, Covers};
use vergence_albumwall::library::Album;
use vergence_albumwall::wall;
use vergence_scene::Color;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Theme, button, column, drawing, field, grid, label, panel, picture,
    row, scroll, space, stack,
};

use crate::Msg;

pub fn color(c: Rgb) -> Color {
    Color::rgb(c.0, c.1, c.2)
}

/// The bottom bar's height (AlbumWall's 44).
pub const BAR: f32 = 44.0;
/// A cover fades in over this when it first comes, its placeholder under it.
pub const FADE: Duration = Duration::from_millis(220);

/// When each cover first came, for its fade-in, and the latest (the window
/// animates while one is fading).
#[derive(Default)]
pub struct Fades {
    first: RefCell<HashMap<covers::Key, Instant>>,
    last: Cell<Option<Instant>>,
    pub reduced: Cell<bool>,
}

impl Fades {
    /// How opaque the cover for `key` is now.
    fn opacity(&self, key: &covers::Key, now: Instant) -> f32 {
        if self.reduced.get() {
            return 1.0;
        }
        let mut first = self.first.borrow_mut();
        let at = *first.entry(key.clone()).or_insert_with(|| {
            self.last.set(Some(now));
            now
        });
        (now.saturating_duration_since(at).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// A cover is fading in (and a moment past, so the last frame is whole).
    pub fn fading(&self, now: Instant) -> bool {
        self.last.get().is_some_and(|t| now.saturating_duration_since(t) < FADE + Duration::from_millis(60))
    }
}

/// The open album as the wall shows it this frame.
#[derive(Clone)]
pub struct OpenView {
    pub index: usize,
    /// The panel's height now (it unfolds from nothing, or folds away).
    pub height: f32,
    /// How opaque its contents are (0 while it moves, then fading in).
    pub shown: f32,
    pub palette: Palette,
    /// How far its tile has turned over toward its back, 0 to 1.
    pub turn: f32,
    /// The track of it playing, if it is the album playing.
    pub playing: Option<usize>,
    /// The keyboard's track in it (the arrows), if the keyboard is in its tracks.
    pub cursor: Option<usize>,
    /// It sits above its album's row and points down at it (an album in the
    /// row under an open panel took it over in place); then `after` is a
    /// place in the row above, the row the panel goes under.
    pub down: bool,
    pub after: Option<usize>,
    /// The playing song's words, if this is the album playing and it has any.
    pub words: Option<crate::panelview::Words>,
}

/// One tile: the cover (or its placeholder), the title and the artist.
#[allow(clippy::too_many_arguments)]
fn tile(
    album: &Album,
    i: usize,
    w: f32,
    covers: Option<&Covers>,
    scale: f32,
    g: &Ground,
    open: Option<&OpenView>,
    fades: &Fades,
    keyed: bool,
) -> Element<Msg> {
    let now = Instant::now();
    let ph = color(wall::placeholder(&album.album_artist, &album.title));
    let px = (w * scale).ceil();
    // The open album's tile turns over to its back (back.jpg) and stays so
    // while it is open: a turn about its upright axis, the whole card (its
    // color and its picture) narrowing to nothing and widening again with
    // the other face, a little darker as it goes edge-on (the Avalonia
    // tile's 3D turn, drawn flat).
    let turn = open.filter(|o| o.index == i && album.back.is_some()).map_or(0.0, |o| o.turn);
    let art = if turn >= 0.5 { album.back.as_ref() } else { album.front.as_ref() };
    let squeeze = (std::f32::consts::PI * turn).cos().abs();
    let face_w = (w * squeeze).max(1.0);
    let key = art.map(|a| covers::Key::of(a, covers::bucket(px)));
    let cover = key.as_ref().and_then(|k| covers?.get(k));
    let centered = |e: Element<Msg>| {
        row(vec![space().width(Length::FILL), e, space().width(Length::FILL)]).width(Length::Fixed(w))
    };
    let ground = centered(panel(space()).color(ph).radius(2.0).width(Length::Fixed(face_w)).height(Length::Fixed(w)));
    let mut face = match cover {
        // The cover, as the Avalonia app shows it (AlbumVm.CoverStretch and
        // GroundOpacity): one square to within 6% fills the tile (shown whole
        // it would grow a stripe of color down each side); a properly oblong
        // one is shown whole, on the bare wall: the color is a stand-in for a
        // cover and leaves as the cover fades in (transparency
        // instead of colored borders).
        Some(c) => {
            let o = key.as_ref().map_or(1.0, |k| fades.opacity(k, now));
            let (iw, ih) = (c.image.width.max(1) as f32, c.image.height.max(1) as f32);
            let square = (iw - ih).abs() <= 0.06 * iw.max(ih);
            // Fitted, then squeezed across by the turn.
            let (fw, fh) = if square {
                ((w * squeeze).max(1.0), w)
            } else {
                let k = (w / iw).min(w / ih);
                ((iw * k * squeeze).max(1.0), ih * k)
            };
            // Filled: cropped a hair when still, stretched by the turn while turning.
            let fit =
                if square && squeeze >= 0.999 { vergence_widgets::Fit::Cover } else { vergence_widgets::Fit::Stretch };
            stack(vec![
                ground.opacity(1.0 - o),
                panel(
                    picture(c.image).fit(fit).radius(2.0).opacity(o).width(Length::Fixed(fw)).height(Length::Fixed(fh)),
                )
                .align(Align::Center)
                .radius(0.0)
                .width(Length::Fixed(w))
                .height(Length::Fixed(w)),
            ])
        }
        // No art at all: the tile is its own sleeve; until a cover comes, its color alone.
        None if album.front.is_none() => stack(vec![
            ground,
            panel(
                column(vec![
                    space().height(Length::FILL),
                    label(album.title.clone()).size(14.0).weight(700).color(Color::rgba(255, 255, 255, 242)).wrap(),
                    label(album.album_artist.clone()).size(11.0).color(Color::rgba(255, 255, 255, 179)).wrap(),
                ])
                .spacing(3.0)
                .width(Length::FILL)
                .height(Length::FILL),
            )
            .padding(Padding { top: 0.0, right: 14.0, bottom: 14.0, left: 14.0 })
            .width(Length::Fixed(w))
            .height(Length::Fixed(w)),
        ]),
        None => ground,
    };
    // Turning: darker as it goes edge-on.
    if squeeze < 0.999 {
        let shade = ((1.0 - squeeze) * 110.0).round() as u8;
        face = stack(vec![
            face,
            centered(
                panel(space())
                    .color(Color::rgba(0, 0, 0, shade))
                    .radius(2.0)
                    .width(Length::Fixed(face_w))
                    .height(Length::Fixed(w)),
            ),
        ]);
    }
    // The open album's tile wears a ring in the album's own accent (turning
    // with it).
    if let Some(o) = open.filter(|o| o.index == i) {
        face = stack(vec![
            face,
            centered(
                panel(space())
                    .edge(color(o.palette.accent), 3.0)
                    .radius(2.0)
                    .width(Length::Fixed(face_w))
                    .height(Length::Fixed(w)),
            ),
        ]);
    }
    // The keyboard's album: a light ring with a dark rim inside it, so it
    // shows on any cover (the Avalonia app's key ring).
    if keyed {
        face = stack(vec![
            face,
            panel(space())
                .edge(Color::rgba(0, 0, 0, 150), 4.0)
                .radius(3.0)
                .width(Length::Fixed(w))
                .height(Length::Fixed(w)),
            panel(space())
                .edge(Color::rgba(255, 255, 255, 235), 2.0)
                .radius(3.0)
                .width(Length::Fixed(w))
                .height(Length::Fixed(w)),
        ]);
    }
    let body = column(vec![
        face,
        label(album.title.clone()).size(wall::TITLE).weight(500).elide().width(Length::Fixed(w)).color(color(g.text)),
        label(album.album_artist.clone()).size(wall::ARTIST).elide().width(Length::Fixed(w)).color(color(g.text_dim)),
    ])
    .spacing(wall::UNDER_GAP);
    // Named for a screen reader, the album and who made it.
    button(body)
        .look(ButtonLook::Plain)
        .padding(0.0)
        .on_press(Msg::Open(i))
        .on_menu(Msg::Menu(vergence_albumwall::itemmenu::Target::Album(i)))
        .key(i as u64)
        .name(format!("{}, {}", album.title, album.album_artist))
}

/// The wall: every album's tile, the rows in view built; the open album's
/// panel under its row.
#[allow(clippy::too_many_arguments)]
pub fn wall(
    albums: Rc<Vec<Album>>,
    order: Rc<Vec<usize>>,
    keyed: Option<usize>,
    covers: Option<Arc<Covers>>,
    scale: f32,
    t: &Theme,
    g: Ground,
    open: Option<OpenView>,
    fades: Rc<Fades>,
    extra_foot: f32,
    width: f32,
) -> Element<Msg> {
    let text = t.text_factor;
    let count = order.len();
    // The open album's place on the wall as searched (none: not found).
    let open_at = open.as_ref().and_then(|o| order.iter().position(|&i| i == o.index));
    let mut open = open;
    let words = open.as_mut().and_then(|o| o.words.take());
    let panel_el =
        open.as_ref().zip(open_at).filter(|(o, _)| o.index < albums.len() && o.height > 0.5).map(|(o, at)| {
            let el = crate::panelview::open(
                o.index,
                at,
                o.cursor,
                &albums[o.index],
                &o.palette,
                covers.clone(),
                scale,
                text,
                o.shown,
                o.playing,
                o.down,
                words,
            );
            (if o.down { o.after.unwrap_or(at) } else { at }, o.height, el)
        });
    let mut tiles = grid(
        count,
        move |w| {
            let (cols, cover) = wall::columns(w);
            (cols, cover, wall::tile_height(cover, text))
        },
        wall::GAP,
        wall::GAP,
        move |at, w| {
            let i = order[at];
            tile(&albums[i], i, w, covers.as_deref(), scale, &g, open.as_ref(), &fades, keyed == Some(i))
        },
    );
    // Under its album's row, or pointing down: under the row above it.
    if let Some((after, h, el)) = panel_el {
        tiles = tiles.after_item(after, h, el);
    }
    // Only panels and buttons take padding: the wall's margins are a panel's.
    scroll(
        panel(tiles)
            .padding(Padding {
                top: wall::PAD_TOP,
                right: wall::PAD_SIDE,
                // The play bar floats over the wall's foot: room under the last row for it.
                bottom: wall::PAD_TOP + extra_foot,
                left: wall::PAD_SIDE,
            })
            .radius(0.0)
            // The window's width, said outright: a child that fills a scroll is
            // narrowed for its bar, which left the right margin wider than the left.
            .width(Length::Fixed(width)),
    )
    .name("wall")
}

/// The bottom bar: the status line on the left, the library picker and its
/// counts on the right.
/// The bottom bar: the status line, the search box (320 points, as in the
/// Avalonia app), the library picker and the counts.
pub fn bar(
    status: String,
    query: &str,
    counts: String,
    libraries: Vec<String>,
    current: usize,
    g: &Ground,
) -> Element<Msg> {
    // The library picker in front of the counts, which are about the library
    // it names (the Avalonia app's LibraryLink): its name
    // in semibold and a small ▾, the libraries in a menu that opens from it.
    let mut right: Vec<Element<Msg>> = Vec::new();
    if let Some(name) = libraries.get(current) {
        let ink = color(g.text);
        right.push(
            button(
                row(vec![
                    label(name.clone()).size(13.0).weight(600).color(ink),
                    drawing(move |scene, _, r: vergence_scene::Rect, _| {
                        // A triangle 7 wide and 4 tall, pointing down.
                        let (x0, y0) = (r.x + (r.w - 7.0) / 2.0, r.y + (r.h - 4.0) / 2.0);
                        for k in 0..8 {
                            let t = k as f32 / 8.0;
                            let half = 3.5 * (1.0 - t);
                            scene.fill(vergence_scene::Rect::new(x0 + 3.5 - half, y0 + t * 4.0, half * 2.0, 0.55), ink);
                        }
                    })
                    .width(Length::Fixed(7.0))
                    .height(Length::Fixed(8.0)),
                ])
                .spacing(5.0)
                .align(Align::Center),
            )
            .look(ButtonLook::Plain)
            .padding(0.0)
            .on_press(Msg::LibraryMenu)
            .name(format!("Library: {name}")),
        );
        if !counts.is_empty() {
            right.push(label("·").size(11.0).color(color(g.text_dim)));
        }
    }
    right.push(label(counts).size(11.0).color(color(g.text_dim)));
    panel(
        row(vec![
            label(status).size(11.0).color(color(g.text_dim)).elide().width(Length::FILL),
            field(query, Msg::Search)
                .placeholder("Search artist or album…")
                .search()
                .name("search")
                .width(Length::Fixed(320.0)),
            row(vec![space().width(Length::FILL), row(right).spacing(14.0).align(Align::Center)])
                .align(Align::Center)
                .width(Length::FILL),
        ])
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::FILL)
        .height(Length::FILL),
    )
    .padding(Padding::hv(0.0, wall::PAD_SIDE))
    .height(Length::Fixed(BAR))
    .color(color(g.bar))
    .radius(0.0)
    .width(Length::FILL)
}
