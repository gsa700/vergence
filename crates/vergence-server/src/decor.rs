// Title bars drawn by the server (server milestone 1; the bar
// itself from vergence-bar since bar milestone 1).
//
// X11 windows that do not decorate themselves, Wayland windows that ask for
// server-side decorations (xdg-decoration) and native windows that leave their
// frame to the server get a title bar TITLE_H points tall above their content,
// and an invisible band BORDER points wide around the whole frame for resizing.
// The bar is vergence-bar's, the one the toolkit draws: its buttons where the
// desktop's layout puts them (Gtk/DecorationLayout, the settings app's Windows
// page, followed live), drawn into a picture at each monitor's scale and laid
// out and hit-tested by the same code, so what is drawn and what is pressed
// cannot disagree. Sizes are in points like everything else, so the bar is the
// same physical height on every monitor. Edges are rounded from logical to
// physical the same way as the window's own position, so bar and content meet
// without a seam.
//
// Every window that draws no frame of its own (native windows, whose bars the
// server draws, and server-decorated Wayland and X11 ones) also gets an EDGE-point
// border line and the same resize band: a small border makes resizing easier,
// and a window looks wrong without one. A window whose
// bounding box is larger than its geometry is drawing its own frame and shadow
// (GTK's client-side decorations) and is left alone. One whose picture may be
// see-through at the corners keeps the band but gets no line (Server::outlined).
//
// The scene is built here, front to back, window by window, so a title bar is
// stacked with its window (behind the windows above it).

use crate::win::Win;
use smithay::backend::allocator::Fourcc;
use smithay::{
    backend::renderer::{
        element::{
            AsRenderElements, Id, Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            solid::SolidColorRenderElement,
            surface::WaylandSurfaceRenderElement,
        },
        gles::GlesRenderer,
        utils::{CommitCounter, with_renderer_surface_state},
    },
    desktop::WindowSurfaceType,
    output::Output,
    reexports::{
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode, shell::server::xdg_toplevel,
        },
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::{Server, dispatch::ResizeEdge};

// The sizes and colors are the desktop's one look (vergence-look), which the
// toolkit's own bars are drawn with too: neither keeps a copy.
/// The title bar's height, in points: the one bar's (vergence-bar), the
/// toolkit's too (it was 24 for the server's own before bar milestone 1).
pub const TITLE_H: i32 = vergence_bar::BAR_H as i32;
/// The resize band around a decorated window, in points.
pub const BORDER: i32 = vergence_look::RESIZE_BAND as i32;
/// The border line around a window, in points.
pub const EDGE: i32 = vergence_look::EDGE as i32;

smithay::backend::renderer::element::render_elements! {
    pub SceneElement<=GlesRenderer>;
    Surface = WaylandSurfaceRenderElement<GlesRenderer>,
    Solid = SolidColorRenderElement,
    Memory = MemoryRenderBufferRenderElement<GlesRenderer>,
    Moving = crate::shelf::Moving,
    /// A native window's GPU picture (native.rs).
    Texture = smithay::backend::renderer::element::texture::TextureRenderElement<smithay::backend::renderer::gles::GlesTexture>,
    Shaded = crate::backdrop::Shaded,
    Shade = crate::backdrop::Shade,
    Backdrop = crate::backdrop::Backdrop,
    /// A window's picture (thumbs.rs): the dock's picker, Alt+Tab, the overview.
    Thumb = crate::thumbs::ThumbElement,
    /// A window's own elements scaled into its place in the overview (overview.rs).
    Placed = crate::overview::Placed,
}

/// What is under a point of the desktop.
pub enum Hit {
    Surface(Win, WlSurface, Point<f64, Logical>),
    Title(Win),
    Close(Win),
    Maximize(Win),
    Minimize(Win),
    Edge(Win, ResizeEdge),
    /// A tab of a native window's bar the server draws (its place in the
    /// row), a tab's close button, the + (bar milestone 1).
    Tab(Win, usize),
    CloseTab(Win, usize),
    /// A tab's speaker (bus v54).
    TabSound(Win, usize),
    Plus(Win),
    /// The tab row's arrows (back -1, on +1) and its list, while more tabs
    /// are open than fit.
    TabScroll(Win, i32),
    TabList(Win),
    /// One of a native window's own bar buttons, by its place.
    Tool(Win, usize),
    /// A window's app button (app settings milestone 1).
    AppMenu(Win),
    /// The body of a native window (native.rs): its input comes in step 4.
    Native(Win),
    /// The shelf's strip (shelf.rs): in front of every window.
    Shelf,
    Nothing,
}

/// The ids of one window's bar parts, for damage tracking, and its title rasters.
pub struct Decor {
    ids: [Id; 12],
    commit: CommitCounter,
    active: bool,
    /// The style it was last drawn in (its border's color follows it).
    light: bool,
    /// One bar picture per output scale (key: the scale's bits).
    bars: std::collections::HashMap<u64, BarPicture>,
    /// The border's four rounded corners per output scale, with the color
    /// they were drawn in (its own pictures: an element appears once a frame).
    corners: std::collections::HashMap<u64, ([u8; 3], [MemoryRenderBuffer; 4])>,
    /// The frost behind a Wayland or X11 window's bar (look milestone 1, step 5).
    backdrop: crate::backdrop::Slot,
    /// The frost of a glass window's band below its bar (web milestone 2, bus v50).
    band: crate::backdrop::Slot,
    /// The frost of its own top strip, and its picture with rounded corners.
    frost: crate::backdrop::ShadedSlot,
    round: crate::backdrop::ShadedSlot,
    /// The line showing where a dragged tab would land in this bar.
    mark: Id,
    /// White under each of a glass window's regions (one id a region).
    ground: Vec<Id>,
    /// The shade over a parent a modal dialog blocks (dialogs.rs).
    dim: Id,
    /// The outline a modal dialog flashes when its parent is pressed, and its
    /// rounded corners per output scale, as `corners`.
    flash: [Id; 4],
    flash_corners: std::collections::HashMap<u64, ([u8; 3], [MemoryRenderBuffer; 4])>,
    /// The ghost of a tab dragged out of this bar: what it shows (title, size,
    /// scale's bits, light) and its pixels.
    ghost: Option<((String, i32, i32, u64, bool), MemoryRenderBuffer, (i32, i32))>,
    /// Whether its program runs as the superuser, once asked ([`Server::runs_as_root`]).
    root: Option<bool>,
    /// When its bar, which the program asked to hide, last had to be shown
    /// (the pointer in its strip, one of its menus open): it stays a moment
    /// after ([`Server::bar_hidden_now`]).
    bar_seen: Option<std::time::Instant>,
    /// Its bar was left out of the last picture drawn (`vctl bar` says so).
    bar_left_out: bool,
    /// Its program has asked its bar row hidden (bus v66) at least once: in
    /// the whole screen it keeps that bar over its picture ([`Server::bar_over`]).
    hides: bool,
    /// For a bar that comes only from the screen's top edge
    /// ([`Server::bar_at_edge`]): since when the pointer rests there, and
    /// whether the bar has come.
    edge_since: Option<std::time::Instant>,
    bar_out: bool,
}

/// A bar drawn for one scale: what it shows, and the pixels.
struct BarPicture {
    /// What it shows: title, width, focused, hover, button layout, tabs, the
    /// one in front, accent; then light, frosted, alerts, frosted front tab, rounded, edited tabs, root.
    key: (
        String,
        i32,
        bool,
        Option<vergence_bar::Part>,
        String,
        Vec<String>,
        usize,
        Option<u32>,
        (bool, bool, Vec<bool>, bool, bool, Option<usize>, Vec<bool>, bool),
    ),
    buffer: MemoryRenderBuffer,
    /// Its pixels' width and height (the scale's, not the bar's points).
    px: (i32, i32),
}

/// A native window's tabs as the server draws them: titles, the one in
/// front, its accent, and each tab's id (what the program calls it).
struct Tabs {
    titles: Vec<String>,
    /// Which tabs run as the superuser (look milestone 1).
    alerts: Vec<bool>,
    /// Which tabs have edits not saved (bus v14).
    edited: Vec<bool>,
    /// Which tabs play sound: Some(false) playing, Some(true) muted (bus v54).
    sounds: Vec<Option<bool>>,
    /// Which tabs ask to be looked at (bus v58: a terminal's bell).
    attention: Vec<bool>,
    /// Which tabs an agent holds a grant for (the server's own record, never
    /// the program's word: terminal agent milestone 1).
    grants: Vec<Option<vergence_bar::TabGrant>>,
    shown: usize,
    accent: Option<u32>,
    ids: Vec<u32>,
    /// The first tab in the row, while more are open than fit (None: the
    /// row placed so the front one is in it).
    first: Option<usize>,
    /// Each tab can be closed (a close button on it), and a + follows them.
    closable: Vec<bool>,
    plus: bool,
}

impl Decor {
    fn new() -> Self {
        Decor {
            ids: std::array::from_fn(|_| Id::new()),
            commit: CommitCounter::default(),
            active: false,
            light: false,
            bars: Default::default(),
            corners: Default::default(),
            backdrop: None,
            band: None,
            frost: Default::default(),
            round: Default::default(),
            mark: Id::new(),
            ground: Vec::new(),
            dim: Id::new(),
            flash: std::array::from_fn(|_| Id::new()),
            flash_corners: Default::default(),
            ghost: None,
            root: None,
            bar_seen: None,
            bar_left_out: false,
            hides: false,
            edge_since: None,
            bar_out: false,
        }
    }
}

/// A decorated window's parts, in logical space: its content and its bar,
/// laid out by vergence-bar.
struct Frame {
    content: Rectangle<i32, Logical>,
    title: Rectangle<i32, Logical>,
    layout: vergence_bar::Layout,
    /// A native window's tabs, if it described any (else a plain bar).
    tabs: Option<Tabs>,
}

impl Frame {
    fn of(
        content: Rectangle<i32, Logical>,
        buttons: &(Vec<vergence_bar::WinButton>, Vec<vergence_bar::WinButton>),
        tabs: Option<Tabs>,
        tools: Option<(f32, Vec<Option<f32>>)>,
        row: Option<RowParts>,
        named: Option<&NamedBar>,
        z: vergence_bar::Sizes,
    ) -> Frame {
        let h = z.bar_h as i32;
        let title = Rectangle::new((content.loc.x, content.loc.y - h).into(), (content.size.w, h).into());
        let width = content.size.w as f32;
        let layout = match (&tabs, tools, row) {
            // The program's name, words beside it (bus v72).
            (_, _, Some((from, lead, None, trail, gaps))) if named.is_some() => vergence_bar::Layout::row_named(
                width,
                &buttons.0,
                &buttons.1,
                z,
                from,
                &lead,
                &trail,
                &gaps,
                named.map(NamedBar::parts).unwrap_or_default(),
            ),
            // A row the program described: its buttons each side of its middle.
            // Its tools centered, no title (bus v68).
            (_, _, Some((from, lead, Some(middle), trail, gaps))) => vergence_bar::Layout::row_centered(
                width, &buttons.0, &buttons.1, z, from, &lead, &middle, &trail, &gaps,
            ),
            (_, _, Some((from, lead, None, trail, gaps))) => {
                let shape = tabs.as_ref().map(|t| vergence_bar::RowTabs {
                    count: t.titles.len(),
                    shown: t.shown,
                    first: t.first,
                    plus: t.plus,
                });
                let mut l = vergence_bar::Layout::row_spaced(
                    width, &buttons.0, &buttons.1, z, from, &lead, &trail, &gaps, shape,
                );
                if let Some(t) = &tabs {
                    l.mark_sounds(&t.sounds.iter().map(Option::is_some).collect::<Vec<_>>());
                    l.mark_closable(&t.closable);
                }
                l
            }
            (Some(t), _, None) => {
                let (count, b) = (t.titles.len(), buttons);
                let mut l = vergence_bar::Layout::scrolled_with(width, count, t.shown, t.first, t.plus, &b.0, &b.1, z);
                l.mark_sounds(&t.sounds.iter().map(Option::is_some).collect::<Vec<_>>());
                l.mark_closable(&t.closable);
                l
            }
            (None, Some((from, widths)), None) => {
                vergence_bar::Layout::tools_sized(width, &buttons.0, &buttons.1, z, from, &widths)
            }
            (None, None, None) => vergence_bar::Layout::plain_sized(width, &buttons.0, &buttons.1, z),
        };
        Frame { content, title, layout, tabs }
    }

    /// What of the bar is at `pos`, if anything.
    fn part_at(&self, pos: Point<f64, Logical>) -> Option<vergence_bar::Part> {
        if !self.title.to_f64().contains(pos) {
            return None;
        }
        self.layout.at((pos.x - self.title.loc.x as f64) as f32, (pos.y - self.title.loc.y as f64) as f32)
    }

    /// Title bar and content (a bar kept over a whole-screen window's
    /// picture adds nothing to it).
    fn whole(&self) -> Rectangle<i32, Logical> {
        if self.title.loc.y >= self.content.loc.y {
            return self.content;
        }
        Rectangle::new(self.title.loc, (self.content.size.w, self.content.size.h + self.title.size.h).into())
    }
}

/// A logical rectangle on an output, in its physical pixels, corners rounded like
/// window positions are.
/// A color channel from 0-255 to 0.0-1.0.
fn unit(c: u8) -> f32 {
    c as f32 / 255.0
}

/// `rect` in pieces that stay clear of a window's round corners (`rounded`: its
/// body, and whether its top corners are round too): a strip as wide as it
/// where it meets the body's top or bottom corner rows, cut in by `radius` at
/// each side there. Without round corners, `rect` whole.
fn inside_corners(
    rect: Rectangle<i32, Physical>,
    rounded: Option<(Rectangle<i32, Physical>, bool)>,
    radius: i32,
) -> Vec<Rectangle<i32, Physical>> {
    let Some((body, round_top)) = rounded else { return vec![rect] };
    let (x0, x1, y0, y1) = (rect.loc.x, rect.loc.x + rect.size.w, rect.loc.y, rect.loc.y + rect.size.h);
    let (bx0, bx1) = (body.loc.x + radius, body.loc.x + body.size.w - radius);
    // The rows where the body's corners are round, as far as `rect` reaches them.
    let top_band = if round_top { body.loc.y + radius } else { i32::MIN };
    let bottom_band = body.loc.y + body.size.h - radius;
    let mut out = Vec::new();
    let mut push = |xa: i32, xb: i32, ya: i32, yb: i32| {
        if xb > xa && yb > ya {
            out.push(Rectangle::new((xa, ya).into(), (xb - xa, yb - ya).into()));
        }
    };
    let mid_top = y0.max(top_band);
    let mid_bottom = y1.min(bottom_band);
    // The corner rows: only between the corners.
    push(x0.max(bx0), x1.min(bx1), y0, mid_top.min(y1));
    // The middle: whole width.
    push(x0, x1, mid_top, mid_bottom);
    push(x0.max(bx0), x1.min(bx1), mid_bottom.max(y0), y1);
    out
}

/// Whether all four corners of a picture this size are in what its program
/// says is opaque.
fn corners_covered(size: Size<i32, Logical>, opaque: &[Rectangle<i32, Logical>]) -> bool {
    let (right, bottom) = (size.w - 1, size.h - 1);
    [(0, 0), (right, 0), (0, bottom), (right, bottom)]
        .into_iter()
        .all(|(x, y)| opaque.iter().any(|r| r.contains(Point::from((x, y)))))
}

fn physical(r: Rectangle<f64, Logical>, output_loc: Point<i32, Logical>, scale: f64) -> Rectangle<i32, Physical> {
    let a = (r.loc - output_loc.to_f64()).to_physical(scale).to_i32_round::<i32>();
    let b = (r.loc + r.size.to_point() - output_loc.to_f64()).to_physical(scale).to_i32_round::<i32>();
    Rectangle::new(a, (b.x - a.x, b.y - a.y).into())
}

/// The border's four corner arcs (top left, top right, bottom left, bottom
/// right) for one scale and color: each RADIUS + EDGE points square, the
/// line EDGE wide on the circle concentric with the window's own corner.
fn corner_pictures(fonts: &mut vergence_text::Fonts, scale: f64, rgb: [u8; 3]) -> Option<[MemoryRenderBuffer; 4]> {
    corner_arcs(fonts, scale, rgb, vergence_look::RADIUS, vergence_look::EDGE)
}

/// The four corners of a rounded outline `e` points wide whose inside is
/// rounded by `radius`: each a square `radius + e` on a side.
fn corner_arcs(
    fonts: &mut vergence_text::Fonts,
    scale: f64,
    rgb: [u8; 3],
    radius: f32,
    e: f32,
) -> Option<[MemoryRenderBuffer; 4]> {
    let s = radius + e;
    let color = vergence_scene::Color::rgb(rgb[0], rgb[1], rgb[2]);
    let mut out = Vec::with_capacity(4);
    for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut scene = vergence_scene::Scene::new(s, s);
        let at = |far: bool| if far { s - e / 2.0 - 2.0 * s } else { e / 2.0 };
        scene.stroke(vergence_scene::Rect::new(at(right), at(bottom), 2.0 * s, 2.0 * s), radius + e / 2.0, e, color);
        let p = vergence_render::Cpu::new()
            .render(&scene, fonts, scale as f32, vergence_scene::Color::rgba(0, 0, 0, 0))
            .ok()?;
        out.push(MemoryRenderBuffer::from_slice(
            &p.data,
            Fourcc::Abgr8888,
            (p.width as i32, p.height as i32),
            1,
            Transform::Normal,
            None,
        ));
    }
    out.try_into().ok()
}

/// A native window's picture as a GPU texture, with its size in pixels and
/// in points: imported the first time it is asked for, on whichever monitor
/// that is. None for a picture in shared memory or one that failed to import.
pub(crate) fn native_texture(
    renderer: &mut GlesRenderer,
    w: &Win,
) -> Option<(
    smithay::backend::renderer::element::texture::TextureBuffer<smithay::backend::renderer::gles::GlesTexture>,
    smithay::backend::renderer::gles::GlesTexture,
    smithay::utils::Size<i32, smithay::utils::Buffer>,
    smithay::utils::Size<i32, Logical>,
)> {
    let n = w.native()?;
    let p = n.picture()?;
    let crate::native::Content::Gpu(g) = &p.content else { return None };
    let mut g = g.lock().unwrap();
    let now = crate::backdrop::ctx(renderer);
    if g.ctx.as_ref().is_some_and(|c| *c != now) {
        // Imported on a context gone since (a GPU hang): import again.
        (g.texture, g.gles, g.failed, g.ctx) = (None, None, false, None);
    }
    if g.texture.is_none() && !g.failed {
        use smithay::backend::renderer::ImportDma;
        match renderer.import_dmabuf(&g.dmabuf, None) {
            Ok(t) => {
                g.gles = Some(t.clone());
                g.ctx = Some(now.clone());
                g.texture = Some(smithay::backend::renderer::element::texture::TextureBuffer::from_texture(
                    renderer,
                    t,
                    1,
                    Transform::Normal,
                    // A maximized window's: its corners are square (a rounded one is backdrop.rs's Shaded).
                    p.solid.then(|| {
                        vec![Rectangle::new((2, 2).into(), ((p.px.w - 4).max(0), (p.px.h - 4).max(0)).into())]
                    }),
                ));
            }
            Err(e) => {
                g.failed = true;
                tracing::warn!("native window GPU picture: {e:?}");
            }
        }
    }
    Some((g.texture.clone()?, g.gles.clone()?, p.px, p.logical))
}

/// The part of a picture drawn into `points` at `scale`: its pixels one for
/// one, as many as the points cover (rounded), never more than it has. A
/// toolkit rounds its pixels up, so a picture at a fractional scale has up to
/// one pixel more than its points cover: cropped, not squeezed, so the body
/// and its bar end on the same pixel and the text stays sharp.
pub(crate) fn shown_px(px: (i32, i32), cover: smithay::utils::Size<i32, Physical>) -> Rectangle<f64, Logical> {
    Rectangle::from_size((px.0.min(cover.w).max(1) as f64, px.1.min(cover.h).max(1) as f64).into())
}

/// The pixels a rectangle of points covers at `scale`, each edge rounded on
/// its own, as Smithay places its elements: two rectangles that meet in
/// points meet on the same pixel, wherever they are.
pub(crate) fn edges_px(
    at: Point<i32, Logical>,
    size: smithay::utils::Size<i32, Logical>,
    scale: f64,
) -> Rectangle<i32, Physical> {
    let a = at.to_f64().to_physical(scale);
    let b = (at + size.to_point()).to_f64().to_physical(scale);
    Rectangle::from_extremities(a.to_i32_round(), b.to_i32_round())
}

/// A native window's own picture alone, at its pixels from the corner, for
/// `vctl picture`: the elements and the size to draw them at scale 1.
pub fn picture_elements(
    renderer: &mut GlesRenderer,
    w: &Win,
) -> Option<(Vec<SceneElement>, smithay::utils::Size<i32, Physical>)> {
    let p = w.native()?.picture()?;
    let size = smithay::utils::Size::<i32, Physical>::from((p.px.w, p.px.h));
    let e = match &p.content {
        crate::native::Content::Memory(buffer) => SceneElement::Memory(
            MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (0.0, 0.0),
                buffer,
                None,
                None,
                None,
                Kind::Unspecified,
            )
            .ok()?,
        ),
        crate::native::Content::Gpu(_) => {
            let (t, _, _, _) = native_texture(renderer, w)?;
            SceneElement::Texture(
                smithay::backend::renderer::element::texture::TextureRenderElement::from_texture_buffer(
                    (0.0, 0.0),
                    &t,
                    None,
                    None,
                    None,
                    Kind::Unspecified,
                ),
            )
        }
    };
    Some((vec![e], size))
}

/// The pictures of the windows filling a native window's regions (web
/// milestone 2), front to back (the last region made in front), each drawn
/// one pixel for one into its rectangle; `top` is the host picture's top
/// left corner, from the screen's. A picture larger than its region (drawn
/// before a resize reached it) is cropped, never squeezed: to the region's
/// size at the scale it was drawn for, which is not `scale` where the window is
/// drawn smaller or larger than on its own screen (a remote view, another
/// screen, its small picture): cropped at `scale`, the page lost its right and
/// bottom there and showed the rest too large.
/// A host window's corners for its regions: the rounding program, the
/// window's picture in the screen's pixels, and whether its top corners are
/// its own (drawn under its bar) as well as its bottom ones.
pub(crate) struct Corners<'a> {
    pub program: smithay::backend::renderer::gles::GlesTexProgram,
    pub body: Rectangle<i32, Physical>,
    pub top: bool,
    pub decor: &'a mut std::collections::HashMap<Win, Decor>,
}

pub(crate) fn embed_elements(
    renderer: &mut GlesRenderer,
    host: &crate::native::NativeWindow,
    top: Point<i32, Logical>,
    scale: f64,
    mut corners: Option<Corners<'_>>,
) -> Vec<SceneElement> {
    let mut out = Vec::new();
    // What fills a private window's regions is as private: its mask covers them.
    if host.masked() {
        return out;
    }
    for r in host.regions().iter().rev() {
        let Some(w) = r.joined.as_ref() else { continue };
        if r.rect.size.w <= 0 || r.rect.size.h <= 0 {
            continue;
        }
        let Some((p, drawn_at)) = w.native().and_then(|e| Some((e.picture()?, e.scale()))) else { continue };
        let at = top + r.rect.loc;
        let at_f = at.to_f64().to_physical(scale);
        let cover = edges_px(at, r.rect.size, scale);
        let mut src = shown_px((p.px.w, p.px.h), edges_px(at, r.rect.size, drawn_at).size);
        // Shrunk or enlarged, its outermost pixels would be mixed with the ones
        // past its edge, which are its other side's: taken from their middles.
        if (drawn_at - scale).abs() > 1e-3 && src.size.w > 1.0 && src.size.h > 1.0 {
            src = Rectangle::new((0.5, 0.5).into(), (src.size.w - 1.0, src.size.h - 1.0).into());
        }
        match &p.content {
            crate::native::Content::Memory(buffer) => {
                match MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    at_f,
                    buffer,
                    None,
                    Some(src),
                    Some(r.rect.size),
                    Kind::Unspecified,
                ) {
                    Ok(e) => out.push(SceneElement::Memory(e)),
                    Err(e) => tracing::warn!("embedded picture: {e:?}"),
                }
            }
            crate::native::Content::Gpu(_) => {
                // A region reaching the window's corners (a page filling it) is cut
                // there as the window's own picture is, or its square corners show
                // past the window's round ones.
                if let (Some(c), Some((_, gles, _, _))) = (corners.as_mut(), native_texture(renderer, w)) {
                    use smithay::backend::renderer::gles::{Uniform, UniformValue};
                    let from = (cover.loc.x - c.body.loc.x, cover.loc.y - c.body.loc.y);
                    // The corners are reckoned in the picture's own pixels.
                    let k = (drawn_at / scale) as f32;
                    let uniforms = vec![
                        Uniform::new("size", UniformValue::_2f(p.px.w as f32, p.px.h as f32)),
                        Uniform::new("radius", UniformValue::_1f(vergence_look::RADIUS * drawn_at as f32)),
                        Uniform::new("top", UniformValue::_1f(if c.top { 1.0 } else { 0.0 })),
                        Uniform::new("whole", UniformValue::_2f(c.body.size.w as f32 * k, c.body.size.h as f32 * k)),
                        Uniform::new("from", UniformValue::_2f(from.0 as f32 * k, from.1 as f32 * k)),
                    ];
                    let src_buf = Rectangle::<f64, smithay::utils::Buffer>::new(
                        (src.loc.x, src.loc.y).into(),
                        (src.size.w, src.size.h).into(),
                    );
                    let slot = &mut c.decor.entry(w.clone()).or_insert_with(Decor::new).round;
                    out.push(SceneElement::Shaded(crate::backdrop::Shaded::new(
                        slot,
                        cover,
                        src_buf,
                        gles,
                        native_serial(w),
                        c.program.clone(),
                        uniforms,
                    )));
                } else if let Some((t, _, _, _)) = native_texture(renderer, w) {
                    out.push(SceneElement::Texture(
                        smithay::backend::renderer::element::texture::TextureRenderElement::from_texture_buffer(
                            at_f,
                            &t,
                            None,
                            Some(src),
                            Some(r.rect.size),
                            Kind::Unspecified,
                        ),
                    ));
                }
            }
        }
    }
    out
}

/// The serial of a native window's GPU picture (GpuPicture::serial), 0 for
/// any other.
fn native_serial(w: &Win) -> u64 {
    let Some(p) = w.native().and_then(|n| n.picture()) else { return 0 };
    match &p.content {
        crate::native::Content::Gpu(g) => g.lock().unwrap().serial,
        _ => 0,
    }
}

impl Server {
    /// Does the server draw this window's title bar?
    pub fn has_title(&self, w: &Win) -> bool {
        // Every native window's bar is the server's (bar milestone 1, step 8),
        // but the desktop's icons have none (desktop.rs).
        if w.native().is_some() {
            return !self.is_desktop(w) && !self.fullscreen.contains_key(w);
        }
        if let Some(x) = w.x11_surface() {
            return !x.is_override_redirect() && !x.is_decorated() && !x.is_fullscreen();
        }
        w.toplevel().is_some_and(|t| {
            // Given back: gone at once, not when the program next draws. Behind
            // a dialog of its own it may not draw for a long while.
            if self.decorations.draws_own_frame(t) {
                return false;
            }
            let check = |s: &smithay::wayland::shell::xdg::ToplevelState| {
                s.decoration_mode == Some(DecorationMode::ServerSide)
                    && !s.states.contains(xdg_toplevel::State::Fullscreen)
            };
            // What the app has acknowledged; before its first commit, what we offered.
            t.with_committed_state(|c| c.map(check)).unwrap_or_else(|| t.with_pending_state(|p| check(p)))
        })
    }

    fn frame_of(&self, w: &Win) -> Option<Frame> {
        let mut buttons = self.button_layout();
        // A dialog or palette has close only, on the side the controls are on, and no tabs.
        if matches!(self.window_style(w).kind, crate::style::Kind::Dialog | crate::style::Kind::Palette) {
            let left = buttons.0.contains(&vergence_bar::WinButton::Close) || buttons.1.is_empty();
            buttons = if left {
                (vec![vergence_bar::WinButton::Close], vec![])
            } else {
                (vec![], vec![vergence_bar::WinButton::Close])
            };
            let z = self.bar_sizes(w);
            // A dialog's own buttons too (preview milestone 1: a preview's "Open with").
            return self
                .has_title(w)
                .then(|| {
                    self.space
                        .element_geometry(w)
                        .map(|g| Frame::of(g, &buttons, None, tool_widths(w), row_of(w), named_of(w).as_ref(), z))
                })
                .flatten();
        }
        // Every other window has the app button (app settings milestone 1).
        buttons = vergence_bar::with_app_menu(buttons);
        // A whole-screen window that hides its bar keeps it, over its picture's top.
        let over = self.bar_over(w);
        // No maximize button where the window cannot be maximized (style.rs).
        if !self.maximizable(w) && !over {
            buttons.0.retain(|b| *b != vergence_bar::WinButton::Maximize);
            buttons.1.retain(|b| *b != vergence_bar::WinButton::Maximize);
        }
        let z = self.bar_sizes(w);
        let mut tabs = tabs_of(w).map(|t| self.agent_marked(w, t));
        let named = named_of(w);
        let geo = self.space.element_geometry(w);
        // The row scrolled as it was; when the front tab changed, so that the
        // new one is in it (kept with the window).
        // Views are few, and never scroll.
        if let (Some(t), Some(g), Some(n), None) = (tabs.as_mut(), geo, w.native(), &named) {
            let count = t.titles.len();
            let (width, b, plus) = (g.size.w as f32, &buttons, t.plus);
            let fit = match row_of(w) {
                // A row's tabs have the room its buttons leave.
                Some((from, lead, _, trail, gaps)) => {
                    let shape = vergence_bar::RowTabs { count, shown: 0, first: Some(0), plus };
                    vergence_bar::Layout::row_spaced(width, &b.0, &b.1, z, from, &lead, &trail, &gaps, Some(shape))
                        .visible
                }
                None => vergence_bar::Layout::scrolled_with(width, count, 0, Some(0), plus, &b.0, &b.1, z).visible,
            }
            .max(1);
            let front = t.ids.get(t.shown).copied().unwrap_or(0);
            let (stored, seen, held) = n.tab_scroll();
            let mut first = stored.unwrap_or_else(|| t.shown.saturating_sub(fit - 1));
            // A new front tab, or a row that holds a different number (the
            // window resized): the front tab into it. Scrolled by hand
            // otherwise, the row stays where it was put.
            if seen != front || held != fit {
                if t.shown < first {
                    first = t.shown;
                } else if t.shown >= first + fit {
                    first = t.shown + 1 - fit;
                }
            }
            first = first.min(count.saturating_sub(fit));
            if (Some(first), front, fit) != (stored, seen, held) {
                n.set_tab_scroll(first, front, fit);
            }
            t.first = Some(first);
        }
        // There, Maximize's place is Leave whole screen's, for a program told
        // when it leaves (bus v68); else no Maximize, whole screen being left
        // as it was entered.
        if over {
            let leave = self.leaves_whole_screen(w);
            for side in [&mut buttons.0, &mut buttons.1] {
                if leave {
                    for b in side.iter_mut().filter(|b| **b == vergence_bar::WinButton::Maximize) {
                        *b = vergence_bar::WinButton::LeaveWholeScreen;
                    }
                } else {
                    side.retain(|b| *b != vergence_bar::WinButton::Maximize);
                }
            }
        }
        let frame = (self.has_title(w) || over)
            .then(|| geo.map(|g| Frame::of(g, &buttons, tabs, tool_widths(w), row_of(w), named.as_ref(), z)))
            .flatten();
        frame.map(|mut f| {
            if over {
                f.title.loc.y = f.content.loc.y;
            }
            f
        })
    }

    /// Whether a whole-screen window keeps its bar, drawn over the top of its
    /// picture: a native one whose program has asked its bar row hidden (bus
    /// v66), as a player or a viewer does while its controls are away. Its
    /// bar comes when the pointer reaches the screen's top, as a hidden bar
    /// does in a window, so its tools, its menus and Close stay in reach;
    /// the window keeps the whole screen. Any other whole-screen window (a
    /// video's, a game's, a Wayland or X11 one) has no bar there, as before.
    /// The window has asked its bar hidden (bus v66): kept for its life.
    pub fn decor_hides(&mut self, w: &Win) {
        self.decor.entry(w.clone()).or_insert_with(Decor::new).hides = true;
    }

    /// Whether a whole-screen window's bar offers Leave whole screen in
    /// Maximize's place: its program is told of it (bus v68).
    pub fn leaves_whole_screen(&self, w: &Win) -> bool {
        self.bar_over(w) && w.native().is_some_and(|n| self.client_speaks(n.client, 68))
    }

    pub fn bar_over(&self, w: &Win) -> bool {
        self.fullscreen.contains_key(w)
            && !self.is_desktop(w)
            && w.native().is_some_and(|n| !n.frosted() && n.bar().is_some())
            && self.decor.get(w).is_some_and(|d| d.hides)
    }

    /// Whether a whole-screen window's bar comes only when the pointer rests at
    /// the screen's very top: its program asked it hidden and does not draw
    /// under it (Vergence Remote). What such a window shows is not laid out for
    /// a bar over it: another desktop's title bars and tabs are right there, and
    /// must get their presses.
    fn bar_at_edge(&self, w: &Win) -> bool {
        self.bar_over(w) && w.native().is_some_and(|n| !n.under_bar() && n.bar().is_some_and(|b| b.hidden()))
    }

    /// Such a bar has not come: its strip is the window's.
    fn bar_away(&self, w: &Win) -> bool {
        self.bar_at_edge(w) && !self.decor.get(w).is_some_and(|d| d.bar_out)
    }

    /// The pointer moved: whether it rests at the top edge of a window whose
    /// bar comes from there. Not with a button held (a window dragged up there
    /// inside it).
    pub fn bar_edge_hover(&mut self, pos: Point<f64, Logical>) {
        if self.fullscreen.is_empty() {
            return;
        }
        let at = match self.hit(pos) {
            Hit::Native(w) if !self.input.seat.buttons_held() && self.bar_away(&w) => {
                let top = self.space.element_geometry(&w).map(|g| g.loc.y as f64);
                top.is_some_and(|y| pos.y < y + 1.0).then_some(w)
            }
            _ => None,
        };
        let mut began = false;
        for (w, d) in self.decor.iter_mut() {
            if at.as_ref() != Some(w) {
                d.edge_since = None;
            } else if d.edge_since.is_none() {
                d.edge_since = Some(std::time::Instant::now());
                began = true;
            }
        }
        if began {
            self.redraw_all();
        }
    }

    /// The bars whose edge the pointer has rested at long enough come now.
    fn bars_from_the_edge(&mut self) {
        if self.fullscreen.is_empty() {
            return;
        }
        let (now, held) = (std::time::Instant::now(), self.input.seat.buttons_held());
        let rest = std::time::Duration::from_millis(vergence_look::BAR_EDGE_MS);
        let mut next = None;
        for d in self.decor.values_mut() {
            let Some(since) = d.edge_since else { continue };
            if held {
                d.edge_since = None;
            } else if now.duration_since(since) >= rest {
                (d.edge_since, d.bar_out) = (None, true);
            } else {
                next = Some(since + rest);
            }
        }
        if let Some(at) = next {
            self.redraw_at(at);
        }
    }

    /// The row of a window's tabs scrolled `step` tabs on (back if less than
    /// none), within its ends.
    pub fn scroll_tabs(&mut self, w: &Win, step: i32) {
        let (Some(n), Some(t)) = (w.native(), tabs_of(w)) else { return };
        let Some((_, layout)) = self.bar_of(w) else { return };
        if layout.list.is_none() {
            return;
        }
        let most = t.titles.len().saturating_sub(layout.visible);
        let first = (layout.first as i64 + step as i64).clamp(0, most as i64) as usize;
        let front = t.ids.get(t.shown).copied().unwrap_or(0);
        n.set_tab_scroll(first, front, layout.visible);
        self.redraw_all();
    }

    /// A shell-access window's tabs with the agents' grants marked: each
    /// granted tab in its agent's color, its title starting with the agent's
    /// name; no other tab. The tab a grant is for is found through the
    /// window's tree (a tab node saying "bar:<id>", the id its bar knows).
    fn agent_marked(&self, w: &Win, mut tabs: Tabs) -> Tabs {
        let Some(n) = w.native() else { return tabs };
        let marks = self.agent_tab_marks(n.client, n.id);
        if marks.is_empty() {
            return tabs;
        }
        let Some((_, _, nodes)) = n.meaning() else { return tabs };
        for (node, names, color, typing) in marks {
            let Some(bar_id) = nodes
                .iter()
                .find(|m| m.id == node)
                .and_then(|m| m.states.iter().find_map(|s| s.strip_prefix("bar:")?.parse::<u32>().ok()))
            else {
                continue;
            };
            let Some(i) = tabs.ids.iter().position(|id| *id == bar_id) else { continue };
            tabs.grants[i] = Some(vergence_bar::TabGrant { color, typing });
            tabs.titles[i] = format!("{names} \u{b7} {}", tabs.titles[i]);
        }
        tabs
    }

    /// The size of controls for a screen (look milestone 1, step 8): its own
    /// setting (desktop.toml `[[displays.screen]] controls`), else, on
    /// Automatic, Large where a touch panel is on it and the desktop's
    /// choice (Settings > Appearance) elsewhere.
    pub fn bar_sizes_on(&self, o: &smithay::output::Output) -> vergence_bar::Sizes {
        let mut z = self.bar_sizes_unsnapped(o);
        // A bar on whole pixels, as the windows under it (grid.rs).
        z.bar_h =
            crate::grid::snap_len(z.bar_h as i32, crate::grid::step_of(o.current_scale().fractional_scale())) as f32;
        z
    }

    fn bar_sizes_unsnapped(&self, o: &smithay::output::Output) -> vergence_bar::Sizes {
        let desktop = self.look_setting("size");
        let Some(id) = crate::memory::monitor_id_of(o) else { return vergence_bar::Sizes::of(desktop) };
        match self.settings.current.get(&(crate::settings::LOOK.to_string(), format!("size:{id}"))) {
            Some(vergence_protocol::bus::SettingValue::U32(step)) if *step <= 2 => vergence_bar::Sizes::of(*step),
            _ if self.touch_panels.iter().any(|p| self.touch_screen_id(p).as_deref() == Some(id.as_str())) => {
                vergence_bar::LARGE
            }
            _ => vergence_bar::Sizes::of(desktop),
        }
    }

    /// The size of controls for the screen a point is on (the first screen
    /// when it is on none).
    pub fn bar_sizes_at(&self, p: Point<i32, Logical>) -> vergence_bar::Sizes {
        let on = self
            .space
            .outputs()
            .find(|o| self.space.output_geometry(o).is_some_and(|g| g.contains(p)))
            .or_else(|| self.space.outputs().next());
        on.map_or_else(|| vergence_bar::Sizes::of(self.look_setting("size")), |o| self.bar_sizes_on(o))
    }

    /// A window's size of controls: the screen its center is on (window
    /// memory's rule).
    pub fn bar_sizes(&self, w: &Win) -> vergence_bar::Sizes {
        let at = match self.space.element_geometry(w) {
            Some(g) => (g.loc.x + g.size.w / 2, g.loc.y + g.size.h / 2).into(),
            None => self.pointer_location().to_i32_round(),
        };
        let z = self.bar_sizes_at(at);
        // A program's own bar height (Bar::Brand's look), given at the Standard
        // size of controls and scaled with the setting; never shorter than the
        // desktop's, so the buttons keep their room.
        if own_height(w) > 0 {
            let bar_h = self.branded_bar_h(w, z.bar_h as i32, at) as f32;
            return vergence_bar::Sizes { bar_h, ..z };
        }
        // A dialog's bar is slim, a palette's thin (window styles milestone 1):
        // the screen's proportions, scaled to 28 and 22 of the standard 36.
        let k = match self.window_style(w).kind {
            crate::style::Kind::Dialog => 28.0 / 36.0,
            crate::style::Kind::Palette => 22.0 / 36.0,
            _ => return z,
        };
        let bar_h = crate::grid::snap_len((z.bar_h * k).round() as i32, self.grid_step_at(at)) as f32;
        vergence_bar::Sizes {
            bar_h,
            item_h: (z.item_h * k).round(),
            button_w: (z.button_w * k).round(),
            plus_w: 0.0,
            side: z.side,
            gap: z.gap,
        }
    }

    /// A bar `screen_h` tall on its screen, as a program's own height (Bar::Brand's
    /// look) makes it: that height, given at the Standard size of controls,
    /// scaled with the setting and never shorter than the desktop's.
    fn branded_bar_h(&self, w: &Win, screen_h: i32, at: Point<i32, Logical>) -> i32 {
        match Some(own_height(w)).filter(|h| *h > 0) {
            Some(h) => {
                let want = (h as f32 * screen_h as f32 / vergence_bar::STANDARD.bar_h).round() as i32;
                crate::grid::snap_len(want.max(screen_h), self.grid_step_at(at))
            }
            None => screen_h,
        }
    }

    /// The height of a window's bar on the screen that holds `area`, 0 for a
    /// window without one: where it is placed, maximized or snapped there, so a
    /// taller bar of its own (Bar::Brand) is not pushed off the screen's top.
    pub fn title_h_in(&self, w: &Win, area: Rectangle<i32, Logical>) -> i32 {
        if !self.has_title(w) {
            return 0;
        }
        let mid = (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 2).into();
        self.branded_bar_h(w, self.bar_h_in(area), mid)
    }

    /// A window's bar height in points.
    pub fn bar_h(&self, w: &Win) -> i32 {
        self.bar_sizes(w).bar_h as i32
    }

    /// Whether a window's bar is left out of the picture now: its program
    /// asked to hide it (bus v66, `Bar::Row`'s `hidden`), it draws under its
    /// bar so its own picture fills the strip, and the bar is not `wanted` (the
    /// pointer in its strip, one of its menus open) nor was a moment ago
    /// ([`vergence_look::BAR_HIDE_MS`]). A frosted window keeps its bar: its
    /// bar's frost and its body's are one. Only the drawing changes: the strip
    /// still takes the pointer as the bar, so a pointer coming for the bar's
    /// buttons finds them, and an app can never hide its way out of them. (A
    /// bar that comes from the screen's edge has its strip only while it is
    /// there: [`Server::bar_at_edge`].)
    fn bar_hidden_now(&mut self, w: &Win, wanted: bool) -> bool {
        let hidden = w.native().is_some_and(|n| !n.frosted() && n.bar().is_some_and(|b| b.hidden()));
        let under = w.native().is_some_and(|n| n.inset() > 0);
        if hidden {
            // Once asked, kept for the window's life: a player asks only while
            // its controls are away, and its whole screen keeps one bar.
            self.decor.entry(w.clone()).or_insert_with(Decor::new).hides = true;
        }
        let asks = hidden && (under || self.bar_over(w));
        let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
        let now = std::time::Instant::now();
        if !asks || wanted {
            d.bar_seen = asks.then_some(now);
            return false;
        }
        let stay = std::time::Duration::from_millis(vergence_look::BAR_HIDE_MS);
        match d.bar_seen {
            Some(seen) if now.duration_since(seen) < stay => {
                self.redraw_at(seen + stay);
                false
            }
            _ => {
                d.bar_out = false;
                true
            }
        }
    }

    /// Whether the window's bar was left out of the last picture drawn.
    pub fn bar_left_out(&self, w: &Win) -> bool {
        self.decor.get(w).is_some_and(|d| d.bar_left_out)
    }

    /// The bar height on the screen that holds `area` (its middle).
    pub fn bar_h_in(&self, area: Rectangle<i32, Logical>) -> i32 {
        self.bar_sizes_at((area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 2).into()).bar_h as i32
    }

    /// A window's bar: where it is on the desktop, and how it is laid out
    /// (tab drags and the tab menu, dispatch.rs).
    /// The line where a dragged tab would land, in the accent (dispatch.rs, tab_mark).
    fn tab_mark_element(&mut self, out: Rectangle<i32, Logical>, scale: f64) -> Option<SceneElement> {
        let (w, before) = self.tab_mark()?;
        let (bar, layout) = self.bar_of(&w)?;
        let x = vergence_bar::gap_x(&layout, before)?;
        let t = layout.tabs.first()?;
        let r = Rectangle::<f64, Logical>::new(
            (bar.loc.x as f64 + (x - vergence_bar::GAP_LINE / 2.0) as f64, bar.loc.y as f64 + t.y as f64 + 2.0).into(),
            (vergence_bar::GAP_LINE as f64, t.h as f64 - 4.0).into(),
        );
        if !r.overlaps(out.to_f64()) {
            return None;
        }
        let a = self.accent();
        let d = self.decor.entry(w).or_insert_with(Decor::new);
        let c = [unit(a.r), unit(a.g), unit(a.b), 1.0];
        Some(SceneElement::Solid(SolidColorRenderElement::new(
            d.mark.clone(),
            physical(r, out.loc, scale),
            d.commit,
            c,
            Kind::Unspecified,
        )))
    }

    /// The ghost of a tab being dragged, under the pointer where it was
    /// taken hold of: the tab in the bar's front color, a little see-through.
    fn tab_ghost_element(
        &mut self,
        renderer: &mut GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
        light: bool,
    ) -> Option<SceneElement> {
        let (w, index, at) = self.tab_ghost()?;
        let (_, layout) = self.bar_of(&w)?;
        let tab = *layout.tabs.get(index)?;
        let r = Rectangle::<f64, Logical>::new(at, (tab.w as f64, tab.h as f64).into());
        if !r.overlaps(out.to_f64()) {
            return None;
        }
        let title = tabs_of(&w).and_then(|t| t.titles.get(index).cloned()).unwrap_or_default();
        let style = vergence_look::bar_look(light);
        let key = (title.clone(), tab.w as i32, tab.h as i32, scale.to_bits(), light);
        let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
        let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
        if d.ghost.as_ref().is_none_or(|(k, ..)| *k != key) {
            let face = fonts.face("sans-serif", 400, false);
            let mut scene = vergence_scene::Scene::new(tab.w, tab.h);
            let (f, i) = (style.front, style.ink);
            vergence_bar::draw_ghost(
                &mut scene,
                fonts,
                tab.w,
                tab.h,
                &title,
                face,
                vergence_bar::FONT_SIZE,
                vergence_scene::Color::rgba(f.0, f.1, f.2, 215),
                vergence_scene::Color::rgb(i.0, i.1, i.2),
            );
            match vergence_render::Cpu::new().render(
                &scene,
                fonts,
                scale as f32,
                vergence_scene::Color::rgba(0, 0, 0, 0),
            ) {
                Ok(p) => {
                    let buffer = MemoryRenderBuffer::from_slice(
                        &p.data,
                        Fourcc::Abgr8888,
                        (p.width as i32, p.height as i32),
                        1,
                        Transform::Normal,
                        None,
                    );
                    d.ghost = Some((key, buffer, (p.width as i32, p.height as i32)));
                }
                Err(e) => {
                    tracing::warn!("tab ghost: {e}");
                    return None;
                }
            }
        }
        let (_, buffer, px) = d.ghost.as_ref()?;
        let whole = Rectangle::<f64, Logical>::from_size((px.0 as f64, px.1 as f64).into());
        let loc = (at - out.loc.to_f64()).to_physical(scale).to_i32_round::<i32>();
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            loc.to_f64(),
            buffer,
            None,
            Some(whole),
            Some((tab.w.round() as i32, tab.h.round() as i32).into()),
            Kind::Unspecified,
        )
        .ok()
        .map(SceneElement::Memory)
    }

    pub fn bar_of(&self, w: &Win) -> Option<(Rectangle<i32, Logical>, vergence_bar::Layout)> {
        self.frame_of(w).map(|f| (f.title, f.layout))
    }

    /// The id a native window gave the tab at `index` of its bar.
    pub fn tab_id(&self, w: &Win, index: usize) -> Option<u32> {
        tabs_of(w).and_then(|t| t.ids.get(index).copied())
    }

    /// The window buttons, left and right, as the settings say
    /// (Gtk/DecorationLayout; vergence-bar's default, on the left, if unset).
    pub fn button_layout(&self) -> (Vec<vergence_bar::WinButton>, Vec<vergence_bar::WinButton>) {
        vergence_bar::decoration_layout(&self.button_layout_text())
    }

    /// The shade over a window that draws its own frame, its margin or corners
    /// see-through (dialogs.rs): by its picture's shape. None for any other, and
    /// for one made of several surfaces, which would be shaded twice where they
    /// overlap: those take a rectangle.
    fn shade_by_shape(
        &mut self,
        renderer: &mut GlesRenderer,
        w: &Win,
        out: Rectangle<i32, Logical>,
        scale: f64,
        dark: f32,
    ) -> Option<crate::backdrop::Shade> {
        if self.frame_of(w).is_some() || self.has_title(w) || (self.border_of(w).is_some() && self.outlined(w)) {
            return None;
        }
        use smithay::wayland::seat::WaylandFocus;
        let program = self.shade_program(renderer)?;
        let at = (self.space.element_location(w)? - w.geometry().loc - out.loc).to_f64().to_physical(scale);
        let surface = w.wl_surface()?.into_owned();
        let mut parts: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                renderer,
                &surface,
                at.to_i32_round::<i32>(),
                scale,
                dark,
                Kind::Unspecified,
            );
        let part = parts.pop().filter(|_| parts.is_empty())?;
        Some(crate::backdrop::Shade::new(part, program))
    }

    /// The shade's program, compiled on first use.
    fn shade_program(
        &mut self,
        renderer: &mut GlesRenderer,
    ) -> Option<smithay::backend::renderer::gles::GlesTexProgram> {
        let now = crate::backdrop::ctx(renderer);
        if self.shade.as_ref().is_some_and(|(c, _)| *c != now) {
            self.shade = None;
        }
        self.shade
            .get_or_insert_with(|| {
                let p = renderer.compile_custom_texture_shader(crate::backdrop::SHADE_SHADER, &[]);
                (now, p.inspect_err(|e| tracing::warn!("shade: the shader did not compile: {e:?}")).ok())
            })
            .1
            .clone()
    }

    /// The rounded corners' program, compiled on first use; None if it would
    /// not compile (windows are then square).
    fn round_program(
        &mut self,
        renderer: &mut GlesRenderer,
    ) -> Option<smithay::backend::renderer::gles::GlesTexProgram> {
        let now = crate::backdrop::ctx(renderer);
        if self.round.as_ref().is_some_and(|(c, _)| *c != now) {
            self.round = None;
        }
        self.round
            .get_or_insert_with(|| {
                use smithay::backend::renderer::gles::{UniformName, UniformType};
                let uniforms = [
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("radius", UniformType::_1f),
                    UniformName::new("top", UniformType::_1f),
                    UniformName::new("whole", UniformType::_2f),
                    UniformName::new("from", UniformType::_2f),
                ];
                let p = match renderer.compile_custom_texture_shader(vergence_render::round::ROUND_SHADER, &uniforms) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        tracing::warn!("corners: the shader did not compile, windows stay square: {e:?}");
                        None
                    }
                };
                (now, p)
            })
            .1
            .clone()
    }

    /// The frost's program, compiled on first use; None where bars are solid:
    /// Reduce transparency or High contrast on, a software renderer
    /// (llvmpipe, softpipe: the blur would cost more than it gives), or a
    /// shader that would not compile. Only windows that draw under their bar
    /// are frosted (their picture's top is what lies under it); the others
    /// keep a solid bar.
    pub fn frost_program(
        &mut self,
        renderer: &mut GlesRenderer,
    ) -> Option<smithay::backend::renderer::gles::GlesTexProgram> {
        if self.reduce_transparency() {
            return None;
        }
        let high_contrast =
            self.settings.current.get(&(crate::settings::APPEARANCE.to_string(), "contrast".to_string()))
                == Some(&vergence_protocol::bus::SettingValue::U32(1));
        if high_contrast {
            return None;
        }
        let now = crate::backdrop::ctx(renderer);
        if self.frost.as_ref().is_some_and(|(c, _)| *c != now) {
            self.frost = None;
        }
        self.frost
            .get_or_insert_with(|| {
                use smithay::backend::renderer::gles::{UniformName, UniformType, ffi};
                let name = renderer
                    .with_context(|gl| unsafe {
                        let p = gl.GetString(ffi::RENDERER);
                        if p.is_null() {
                            String::new()
                        } else {
                            std::ffi::CStr::from_ptr(p as *const std::ffi::c_char).to_string_lossy().into_owned()
                        }
                    })
                    .unwrap_or_default();
                if name.contains("llvmpipe") || name.contains("softpipe") {
                    tracing::info!("frost: off, drawing in software ({name})");
                    return (now, None);
                }
                let uniforms = [
                    UniformName::new("texel", UniformType::_2f),
                    UniformName::new("radius", UniformType::_1f),
                    UniformName::new("tint", UniformType::_4f),
                    UniformName::new("ink", UniformType::_3f),
                    UniformName::new("need", UniformType::_1f),
                    UniformName::new("corner", UniformType::_1f),
                    UniformName::new("bottom", UniformType::_1f),
                    UniformName::new("invert", UniformType::_1f),
                    UniformName::new("split", UniformType::_1f),
                    UniformName::new("cap", UniformType::_1f),
                    UniformName::new("clear", UniformType::_1f),
                    UniformName::new("level", UniformType::_1f),
                ];
                let p = match renderer.compile_custom_texture_shader(vergence_render::blur::FROST_SHADER, &uniforms) {
                    Ok(p) => {
                        tracing::info!("frost: on ({name})");
                        Some(p)
                    }
                    Err(e) => {
                        tracing::warn!("frost: the shader did not compile, bars stay solid: {e:?}");
                        None
                    }
                };
                (now, p)
            })
            .1
            .clone()
    }

    /// Reduce transparency (Settings > Appearance; look milestone 1): bars,
    /// the dock and menus solid.
    pub fn reduce_transparency(&self) -> bool {
        self.settings.current.get(&(crate::settings::LOOK.to_string(), "reduce-transparency".to_string()))
            == Some(&vergence_protocol::bus::SettingValue::Bool(true))
    }

    /// A number of the desktop's own look (org.vergence.look), or 0.
    pub fn look_setting(&self, key: &str) -> u32 {
        match self.settings.current.get(&(crate::settings::LOOK.to_string(), key.to_string())) {
            Some(vergence_protocol::bus::SettingValue::U32(v)) => *v,
            // Standard Frost and Standard size when unset.
            _ => {
                if key == "frost" || key == "size" {
                    1
                } else {
                    0
                }
            }
        }
    }

    /// The title bars' shade step (Settings > Appearance > Title bar shade,
    /// vergence-look bar_look_shaded); 0 when unset.
    pub fn bar_shade(&self) -> i32 {
        match self.look_setting("bar-shade") {
            0 => 0,
            v => v as i32 - 100,
        }
    }

    /// The title bars' color of the person's own (Settings > Appearance >
    /// Title bar color), if one is set.
    pub fn bar_color(&self) -> Option<vergence_look::Rgb> {
        match self.look_setting("bar-color") {
            0 => None,
            v => Some(vergence_look::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
        }
    }

    /// Whether the desktop is in its light style (org.freedesktop.appearance
    /// color-scheme 2, from desktop.toml's `color-scheme = "light"`), which
    /// the bars, borders and notification cards follow.
    pub fn light_style(&self) -> bool {
        self.settings.current.get(&(crate::settings::APPEARANCE.to_string(), "color-scheme".to_string()))
            == Some(&vergence_protocol::bus::SettingValue::U32(2))
    }

    /// The style a window's bar is drawn in (app settings milestone 1): the
    /// one its app asked for (`BarStyle`: its own setting, or under "App
    /// default" its built-in choice, which the toolkit works out), else the
    /// desktop's. An app's own choice wins over the desktop's Dark or Light
    /// (app settings milestone 1).
    pub fn bar_light(&self, w: &Win, desktop_light: bool) -> bool {
        match w.native().map(|n| n.bar_style()) {
            Some(vergence_protocol::window::BarStyle::Light) => true,
            Some(vergence_protocol::window::BarStyle::Dark) => false,
            Some(_) => desktop_light,
            // An app not ours: its `[app."<id>"] bar-style`, while the desktop's
            // Style is App default (Dark or Light forces every app).
            None if self.app_default_style() => {
                self.foreign_app_key(w).and_then(|k| self.app_bars.get(&k).copied()).unwrap_or(desktop_light)
            }
            None => desktop_light,
        }
    }

    /// The desktop's Style is "App default": each app as it chooses.
    fn app_default_style(&self) -> bool {
        matches!(
            self.settings.current.get(&(crate::settings::APPEARANCE.to_string(), "color-scheme".to_string())),
            None | Some(vergence_protocol::bus::SettingValue::U32(0))
        )
    }

    /// The name an app not ours goes by in desktop.toml's `[app."<id>"]`:
    /// its windows' class (Wayland app id, X11 class), lower case.
    fn foreign_app_key(&self, w: &Win) -> Option<String> {
        let id = match (w.toplevel(), w.x11_surface()) {
            (Some(t), _) => smithay::wayland::compositor::with_states(t.wl_surface(), |s| {
                s.data_map
                    .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                    .and_then(|d| d.lock().ok()?.app_id.clone())
            }),
            (None, Some(x)) => Some(x.class()),
            _ => None,
        }?;
        (!id.is_empty()).then(|| id.to_lowercase())
    }

    fn button_layout_text(&self) -> String {
        match self.settings.current.get(&(crate::settings::WM.to_string(), "button-layout".to_string())) {
            Some(vergence_protocol::bus::SettingValue::Str(layout)) => layout.clone(),
            _ => vergence_bar::DEFAULT_LAYOUT.to_string(),
        }
    }

    /// The rectangle the server outlines and surrounds with a resize band: the
    /// whole frame of a decorated window, or the geometry of a window that draws
    /// no frame of its own. None for fullscreen, override-redirect and
    /// client-decorated windows.
    pub fn border_of(&self, w: &Win) -> Option<Rectangle<i32, Logical>> {
        // The whole screen has no edge to outline or take hold of, a bar over
        // it or not (a native window's picture no longer stands above it
        // there, which was all that kept it from the last rule below).
        if self.is_desktop(w) || self.fullscreen.contains_key(w) {
            return None;
        }
        if let Some(f) = self.frame_of(w) {
            return Some(f.whole());
        }
        if let Some(x) = w.x11_surface() {
            if x.is_override_redirect() || x.is_fullscreen() {
                return None;
            }
        } else if w.toplevel().is_some_and(|t| {
            t.with_committed_state(|c| c.is_some_and(|s| s.states.contains(xdg_toplevel::State::Fullscreen)))
        }) {
            return None;
        }
        // A program that gave our decoration back draws its whole frame, a
        // see-through margin round it too: a line there would outline nothing.
        if w.toplevel().is_some_and(|t| self.decorations.draws_own_frame(t)) {
            return None;
        }
        let geo = self.space.element_geometry(w)?;
        let bbox = self.space.element_bbox(w)?;
        (bbox == geo).then_some(geo)
    }

    /// Whether a line is drawn at the window's edge (border_of). A program that
    /// draws its own frame may round it without a word to us, its picture
    /// see-through at the corners: a line would run square round that.
    fn outlined(&self, w: &Win) -> bool {
        if self.frame_of(w).is_some() {
            return true;
        }
        let (Some(t), Some(geo)) = (w.toplevel(), self.space.element_geometry(w)) else { return true };
        // In the surface's own units; border_of has seen that its picture and
        // its geometry are the same rectangle.
        with_renderer_surface_state(t.wl_surface(), |s| {
            s.opaque_regions().is_some_and(|r| corners_covered(geo.size, r))
        })
        .unwrap_or(true)
    }

    /// The top-most thing under `pos`: a title bar part, a resize band, or a surface.

    pub fn hit(&self, pos: Point<f64, Logical>) -> Hit {
        if self.shelf_at(pos) {
            return Hit::Shelf;
        }
        for w in self.space.elements().rev() {
            if let Some(f) = self.frame_of(w).filter(|_| !self.bar_away(w)) {
                use vergence_bar::{Part, WinButton};
                match f.part_at(pos) {
                    Some(Part::Button(WinButton::Close)) => return Hit::Close(w.clone()),
                    // Leave whole screen is in Maximize's place, and does its work
                    // there (dispatch.rs, Out::Maximize).
                    Some(Part::Button(WinButton::Maximize | WinButton::LeaveWholeScreen)) => {
                        return Hit::Maximize(w.clone());
                    }
                    Some(Part::Button(WinButton::Minimize)) => return Hit::Minimize(w.clone()),
                    Some(Part::Button(WinButton::AppMenu)) => return Hit::AppMenu(w.clone()),
                    Some(Part::Tab(i)) => return Hit::Tab(w.clone(), i),
                    Some(Part::CloseTab(i)) => return Hit::CloseTab(w.clone(), i),
                    Some(Part::TabSound(i)) => return Hit::TabSound(w.clone(), i),
                    Some(Part::Plus) => return Hit::Plus(w.clone()),
                    Some(Part::ScrollBack) => return Hit::TabScroll(w.clone(), -1),
                    Some(Part::ScrollOn) => return Hit::TabScroll(w.clone(), 1),
                    Some(Part::TabList) => return Hit::TabList(w.clone()),
                    Some(Part::Tool(i)) => return Hit::Tool(w.clone(), i),
                    Some(_) => return Hit::Title(w.clone()),
                    None => {}
                }
            }
            // A window of a fixed size has no resize band (style.rs).
            if let Some(b) = self.border_of(w).filter(|_| self.resizable(w)) {
                let whole = b.to_f64();
                let outer = Rectangle::new(
                    (b.loc.x - BORDER, b.loc.y - BORDER).into(),
                    (b.size.w + 2 * BORDER, b.size.h + 2 * BORDER).into(),
                );
                if outer.to_f64().contains(pos) && !whole.contains(pos) {
                    let mut e = ResizeEdge::empty();
                    if pos.x < whole.loc.x {
                        e |= ResizeEdge::LEFT;
                    } else if pos.x >= whole.loc.x + whole.size.w {
                        e |= ResizeEdge::RIGHT;
                    }
                    if pos.y < whole.loc.y {
                        e |= ResizeEdge::TOP;
                    } else if pos.y >= whole.loc.y + whole.size.h {
                        e |= ResizeEdge::BOTTOM;
                    }
                    return Hit::Edge(w.clone(), e);
                }
            }
            let Some(bbox) = self.space.element_bbox(w) else { continue };
            if !bbox.to_f64().contains(pos) {
                continue;
            }
            let Some(loc) = self.space.element_location(w) else { continue };
            if w.native().is_some() {
                // No surfaces: the window's own rectangle (what covers it is above).
                return Hit::Native(w.clone());
            }
            let render_loc = loc - w.geometry().loc;
            if let Some((s, p)) = w.surface_under(pos - render_loc.to_f64(), WindowSurfaceType::ALL) {
                return Hit::Surface(w.clone(), s, (p + render_loc).to_f64());
            }
        }
        Hit::Nothing
    }

    /// Everything on `output`, front to back: each window with its title bar.
    pub fn scene(&mut self, renderer: &mut GlesRenderer, output: &Output, scale: f64) -> Vec<SceneElement> {
        let Some(out) = self.space.output_geometry(output) else { return Vec::new() };
        // Locked: the lock and the wallpaper, nothing of the session (lock.rs).
        if self.lock_drawn() {
            return self.lock_elements(renderer, output, out, scale);
        }
        // The login screen: its dialog and the wallpaper, nothing else (greeter.rs).
        if crate::greeter() {
            return self.greeter_elements(renderer, output, out, scale);
        }
        let focused = self.keyboard_window();
        // What of a bar the pointer is over, for its hover look (the scene is
        // built again whenever the pointer moves).
        let hovered: Option<(Win, vergence_bar::Part)> = {
            use vergence_bar::{Part, WinButton};
            match self.hit(self.pointer_location()) {
                Hit::Close(w) => Some((w, Part::Button(WinButton::Close))),
                Hit::Maximize(w) => {
                    let b =
                        if self.leaves_whole_screen(&w) { WinButton::LeaveWholeScreen } else { WinButton::Maximize };
                    Some((w, Part::Button(b)))
                }
                Hit::Minimize(w) => Some((w, Part::Button(WinButton::Minimize))),
                Hit::Tab(w, i) => Some((w, Part::Tab(i))),
                Hit::CloseTab(w, i) => Some((w, Part::CloseTab(i))),
                Hit::TabSound(w, i) => Some((w, Part::TabSound(i))),
                Hit::Plus(w) => Some((w, Part::Plus)),
                Hit::TabScroll(w, s) => Some((w, if s < 0 { Part::ScrollBack } else { Part::ScrollOn })),
                Hit::TabList(w) => Some((w, Part::TabList)),
                Hit::Tool(w, i) => Some((w, Part::Tool(i))),
                Hit::AppMenu(w) => Some((w, Part::Button(WinButton::AppMenu))),
                _ => None,
            }
        };
        self.bars_from_the_edge();
        // The window whose bar the pointer is on, its grab space included (a
        // bar its program hid shows while the pointer is there).
        let bar_pointer: Option<Win> = match self.hit(self.pointer_location()) {
            Hit::Title(w)
            | Hit::Close(w)
            | Hit::Maximize(w)
            | Hit::Minimize(w)
            | Hit::Tab(w, _)
            | Hit::CloseTab(w, _)
            | Hit::TabSound(w, _)
            | Hit::Plus(w)
            | Hit::TabScroll(w, _)
            | Hit::TabList(w)
            | Hit::Tool(w, _)
            | Hit::AppMenu(w) => Some(w),
            _ => None,
        };
        let layout_text = self.button_layout_text();
        // Light or dark (Settings > Appearance > Style; look milestone 1).
        let light = self.light_style();
        let frost = self.frost_program(renderer);
        let round = self.round_program(renderer);
        let mut reinset: Vec<Win> = Vec::new();
        // The frost's contrast floor: the titles first, or more of the window
        // shown: then also half the base tint and the Clear step's shorter blur
        // (the floor alone changes nothing over dark text, which the blur and
        // the base tint hide before the floor ever adds any). The floor still
        // adds tint wherever the titles need it.
        let show_more = self.look_setting("under-bar") == 1;
        let strength = vergence_look::frost_strength(self.look_setting("frost")) * if show_more { 0.5 } else { 1.0 };
        let frost_r = if show_more {
            vergence_look::frost_radius(self.look_setting("frost")).min(vergence_look::frost_radius(0))
        } else {
            vergence_look::frost_radius(self.look_setting("frost"))
        };
        let (glass_strength, glass_r) = glass_bar_frost(self.look_setting("frost"), show_more);
        let need_of = |light: bool, active: bool| {
            if show_more { vergence_look::frost_need_more(active) } else { vergence_look::frost_need(light, active) }
        };
        let front_frosted = self.look_setting("front-tab") == 1;
        self.decor.retain(|w, _| w.alive());
        // A window on its way back from the dock is put in its place when it arrives.
        self.shelf_motions_end();
        let windows: Vec<Win> = self.space.elements().rev().cloned().collect();
        // Each window's app icon, for its app button (app settings milestone 1): the dock's.
        let icon_names: Vec<(Win, String)> = self
            .shelf_items()
            .into_iter()
            .flat_map(|(item, ws)| ws.into_iter().map(move |w| (w, item.icon.clone())))
            .collect();
        let menu_win = self.app_menu_window().cloned();
        // A maximize button rested on opens its layouts (snap.rs).
        self.layouts_tick();
        // Dialogs go where their parents went (dialogs.rs).
        self.dialogs_follow();
        // Native windows told the wallpaper's color behind them (tint.rs).
        self.tint_tick();
        // In front of everything: a window's app menu (appmenu.rs), then the
        // desktop menu, if open (menu.rs).
        let mut elements = self.app_menu_elements(renderer, out, scale);
        elements.extend(self.menu_elements(renderer, out, scale));
        // Then notifications, in front of every window (notify.rs).
        elements.extend(self.notify_elements(renderer, out, scale));
        // Then the dock's window picker (picker.rs) and a tile's card beside the dock (tiles.rs).
        elements.extend(self.picker_elements(renderer, out, scale));
        elements.extend(self.card_elements(renderer, out, scale));
        // Behind the card, the drawer, with a tile being dragged in front of all (drawer.rs).
        elements.extend(self.drawer_elements(renderer, out, scale));
        // Then the launcher, if open (launcher.rs).
        elements.extend(self.launcher_elements(renderer, out, scale));
        // Then Alt+Tab's list, once Alt has been held a moment (switch.rs).
        elements.extend(self.switcher_elements(renderer, out, scale));
        // Then the shelf's strip, which no window covers (shelf.rs).
        elements.extend(self.shelf_elements(renderer, out, scale));
        // Then windows on their way into the dock or out of it.
        elements.extend(self.shelf_motion_elements(renderer, out, scale));
        // Then the overview over every window, the dock left in front (overview.rs).
        elements.extend(self.overview_elements(renderer, out, scale));
        // Then a dragged tab's ghost, over every window (dispatch.rs, tab_ghost).
        elements.extend(self.native_drag_ghost(renderer, out, scale, light));
        elements.extend(self.tab_ghost_element(renderer, out, scale, light));
        // And the line showing where it would land: over every window too, since
        // a window moved by its only tab covers the bar it is let go on.
        elements.extend(self.tab_mark_element(out, scale));
        // Where a dragged window will go if let go now (snap.rs).
        elements.extend(self.snap_preview_element(renderer, out, scale, light));
        // Where each window's elements start (the overview lifts them out).
        let loop_start = elements.len();
        let mut spans: Vec<(Win, usize)> = Vec::new();
        for w in windows {
            spans.push((w.clone(), elements.len()));
            // A frosted window's frost (its look, its bar's place in pixels, its
            // ground for when there is no frost), drawn behind its picture.
            let mut body_frost: Option<(crate::backdrop::Look, Rectangle<i32, Physical>, vergence_look::Rgb)> = None;
            // A window whose glass is its own, under its bar: the picture's own sharp
            // strip is left out (the glass strip shows it blurred where the frost can).
            let mut glass_cut = false;
            // A glass window's bar look (web milestone 2): its band below the bar
            // is frosted the same.
            let mut bar_look: Option<crate::backdrop::Look> = None;
            // This window's own bar style (bar_light).
            let light = self.bar_light(&w, light);
            // A color of the person's own for the bars, else the style's.
            let shaded = match self.bar_color() {
                Some(c) => vergence_look::bar_look_colored(c, self.bar_shade()),
                None => vergence_look::bar_look_shaded(light, self.bar_shade()),
            };
            // A program's own bar (Bar::Brand's look): its ground and ink.
            let brand = brand_look(&w);
            let branded = brand.as_ref().map(|l| brand_style(&shaded, l));
            let style = branded.as_ref().unwrap_or(&shaded);
            // A parent a modal dialog blocks is dimmed, in front of its own bar
            // and content and behind the dialog (dialogs.rs).
            if self.modal_of(&w).is_some()
                && let Some(r) = self.border_of(&w).or_else(|| self.space.element_geometry(&w))
                && self.space.element_bbox(&w).is_some_and(|b| b.merge(r).overlaps(out))
            {
                let dark = if light { 0.18 } else { 0.35 };
                if let Some(shade) = self.shade_by_shape(renderer, &w, out, scale, dark) {
                    elements.push(SceneElement::Shade(shade));
                } else {
                    // A frame's whole already has its bar; a window without one
                    // gets the bar added above it.
                    let top = if self.frame_of(&w).is_none() && self.has_title(&w) { self.bar_h(&w) } else { 0 };
                    let all = Rectangle::<f64, Logical>::new(
                        (r.loc.x as f64, (r.loc.y - top) as f64).into(),
                        (r.size.w as f64, (r.size.h + top) as f64).into(),
                    );
                    let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
                    elements.push(SceneElement::Solid(SolidColorRenderElement::new(
                        d.dim.clone(),
                        physical(all, out.loc, scale),
                        d.commit,
                        [0.0, 0.0, 0.0, dark],
                        Kind::Unspecified,
                    )));
                }
            }
            let frame = self.frame_of(&w);
            let app_icon = icon_names
                .iter()
                .find(|(iw, _)| *iw == w)
                .map(|(_, n)| n.clone())
                .filter(|n| !n.is_empty())
                .and_then(|n| self.shelf_icon(&n, (20.0 * scale).round() as u32));
            let menu_open = menu_win.as_ref() == Some(&w);
            let border = self.border_of(&w);
            let outlined = self.outlined(&w);
            let reach = border
                .map(|b| {
                    Rectangle::new(
                        (b.loc.x - EDGE, b.loc.y - EDGE).into(),
                        (b.size.w + 2 * EDGE, b.size.h + 2 * EDGE).into(),
                    )
                })
                .or_else(|| self.space.element_bbox(&w));
            if !reach.is_some_and(|r| r.overlaps(out)) {
                continue;
            }
            if frame.is_some() || border.is_some() {
                // A sidebar window's bar carries no title: its page shows its own
                // name, so a heading over the page would say it twice (see
                // settings milestone 1).
                let title = if self.window_style(&w).kind == crate::style::Kind::Sidebar {
                    String::new()
                } else {
                    self.window_title(&w)
                };
                let active = focused.as_ref() == Some(&w);
                let preview = self.tab_preview(&w);
                let root = self.runs_as_root(&w);
                let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
                if d.active != active || d.light != light {
                    d.active = active;
                    d.light = light;
                    d.commit.increment();
                }
                // Rounded corners (look milestone 1, step 7): a native window whose
                // picture is on the GPU and that is not maximized; the others stay
                // square until their pictures can be cut too.
                let rounded = round.is_some()
                    && frame.is_some()
                    && !self.restore.contains_key(&w)
                    && native_texture(renderer, &w).is_some();
                // A modal dialog whose parent was pressed flashes its border in the accent (dialogs.rs).
                let flash_rgb = self.flashing(&w).then(|| {
                    let a = self.accent();
                    [a.r, a.g, a.b]
                });
                let flash = flash_rgb.map(|a| [a[0] as f32 / 255.0, a[1] as f32 / 255.0, a[2] as f32 / 255.0, 1.0]);
                let d = self.decor.get_mut(&w).unwrap();
                let solid = |i: usize, r: Rectangle<f64, Logical>, c: [f32; 4]| {
                    SceneElement::Solid(SolidColorRenderElement::new(
                        d.ids[i].clone(),
                        physical(r, out.loc, scale),
                        d.commit,
                        c,
                        Kind::Unspecified,
                    ))
                };
                // The border line, just outside the window (ids 6-9). A flash
                // shows on a window that has none, too.
                if let Some(b) = border.filter(|_| outlined || flash.is_some()) {
                    let (r, e) = (b.to_f64(), EDGE as f64);
                    let edge = if active { style.edge } else { style.edge_off };
                    // A modal dialog whose parent was pressed flashes its border in the accent.
                    let c = flash.unwrap_or_else(|| edge.floats());
                    // Rounded: the straight lines stop short of the corners, where
                    // four small arcs (drawn once per scale and color) carry the line round.
                    let s = if rounded { vergence_look::RADIUS as f64 + e } else { 0.0 };
                    let (ox, oy, ow, oh) = (r.loc.x - e, r.loc.y - e, r.size.w + 2.0 * e, r.size.h + 2.0 * e);
                    // Its flash: a bolder outline in the accent just outside the border
                    // (3 points), in front of everything of the window's.
                    let mut flash_arcs = None;
                    if let (Some(fc), Some(frgb)) = (flash, flash_rgb) {
                        let k = 3.0;
                        let (fx, fy, fw, fh) = (ox - k, oy - k, ow + 2.0 * k, oh + 2.0 * k);
                        // Rounded as the window is: the bars stop short of the
                        // corners, where arcs carry the outline round.
                        let fs = if rounded { s + k } else { k };
                        let sides = [
                            Rectangle::<f64, Logical>::new((fx + fs - k, fy).into(), (fw - 2.0 * (fs - k), k).into()),
                            Rectangle::new((fx + fs - k, fy + fh - k).into(), (fw - 2.0 * (fs - k), k).into()),
                            Rectangle::new((fx, fy + fs).into(), (k, fh - 2.0 * fs).into()),
                            Rectangle::new((fx + fw - k, fy + fs).into(), (k, fh - 2.0 * fs).into()),
                        ];
                        for (i, r) in sides.into_iter().enumerate() {
                            elements.push(SceneElement::Solid(SolidColorRenderElement::new(
                                d.flash[i].clone(),
                                physical(r, out.loc, scale),
                                d.commit,
                                fc,
                                Kind::Unspecified,
                            )));
                        }
                        if rounded {
                            flash_arcs = Some((fx, fy, fw, fh, fs, k, frgb));
                        }
                    }
                    elements.push(solid(6, Rectangle::new((ox + s, oy).into(), (ow - 2.0 * s, e).into()), c));
                    elements.push(solid(7, Rectangle::new((ox + s, oy + oh - e).into(), (ow - 2.0 * s, e).into()), c));
                    elements.push(solid(8, Rectangle::new((ox, oy + s).into(), (e, oh - 2.0 * s).into()), c));
                    elements.push(solid(9, Rectangle::new((ox + ow - e, oy + s).into(), (e, oh - 2.0 * s).into()), c));
                    if rounded {
                        let rgb = flash_rgb.unwrap_or([edge.0, edge.1, edge.2]);
                        let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
                        let d = self.decor.get_mut(&w).unwrap();
                        let fresh = d.corners.get(&scale.to_bits()).is_none_or(|(c, _)| *c != rgb);
                        if fresh && let Some(set) = corner_pictures(fonts, scale, rgb) {
                            d.corners.insert(scale.to_bits(), (rgb, set));
                        }
                        if let Some((_, set)) = d.corners.get(&scale.to_bits()) {
                            let side = s.round() as i32;
                            let px = (side as f64 * scale).round() as i32;
                            let whole = Rectangle::<f64, Logical>::from_size((px as f64, px as f64).into());
                            let places = [(ox, oy), (ox + ow - s, oy), (ox, oy + oh - s), (ox + ow - s, oy + oh - s)];
                            for (buffer, (x, y)) in set.iter().zip(places) {
                                let at = (Point::<f64, Logical>::from((x, y)) - out.loc.to_f64()).to_physical(scale);
                                if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(
                                    renderer,
                                    at,
                                    buffer,
                                    None,
                                    Some(whole),
                                    Some((side, side).into()),
                                    Kind::Unspecified,
                                ) {
                                    elements.push(SceneElement::Memory(e));
                                }
                            }
                        }
                    }
                    if let Some((fx, fy, fw, fh, fs, k, frgb)) = flash_arcs {
                        let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
                        let d = self.decor.get_mut(&w).unwrap();
                        let fresh = d.flash_corners.get(&scale.to_bits()).is_none_or(|(c, _)| *c != frgb);
                        if fresh
                            && let Some(set) =
                                corner_arcs(fonts, scale, frgb, vergence_look::RADIUS + e as f32, k as f32)
                        {
                            d.flash_corners.insert(scale.to_bits(), (frgb, set));
                        }
                        if let Some((_, set)) = d.flash_corners.get(&scale.to_bits()) {
                            let side = fs.round() as i32;
                            let px = (side as f64 * scale).round() as i32;
                            let whole = Rectangle::<f64, Logical>::from_size((px as f64, px as f64).into());
                            let places =
                                [(fx, fy), (fx + fw - fs, fy), (fx, fy + fh - fs), (fx + fw - fs, fy + fh - fs)];
                            for (buffer, (x, y)) in set.iter().zip(places) {
                                let at = (Point::<f64, Logical>::from((x, y)) - out.loc.to_f64()).to_physical(scale);
                                if let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(
                                    renderer,
                                    at,
                                    buffer,
                                    None,
                                    Some(whole),
                                    Some((side, side).into()),
                                    Kind::Unspecified,
                                ) {
                                    elements.push(SceneElement::Memory(el));
                                }
                            }
                        }
                    }
                }
                // A window that draws under its bar and moved to a screen with another
                // size of controls: told its new inset after this frame.
                if let (Some(n), Some(f)) = (w.native(), frame.as_ref())
                    && n.inset() > 0
                    && n.inset() != f.title.size.h
                {
                    reinset.push(w.clone());
                }
                // A bell's dot on a tab is in the desktop's accent.
                let desktop_accent = self.accent();
                // A bar its program hid (bus v66): none of it drawn, its frost
                // neither, the window's own picture shown in the strip.
                let wanted = bar_pointer.as_ref() == Some(&w) || menu_open || self.menu_of(&w);
                let bar_hidden = self.bar_hidden_now(&w, wanted);
                let over = self.bar_over(&w);
                let d = self.decor.get_mut(&w).unwrap();
                d.bar_left_out = bar_hidden;
                // A native window with a frosted ground (bus v36; preview milestone
                // 1, step 6b, to look like the Mac's; preview milestone 1): one frost of what is
                // behind it under its bar and its whole body, as Quick Look's.
                let ground_frosted = w.native().is_some_and(|n| n.frosted());
                // A window whose picture's top is glass (bus v50, web milestone 2: a
                // browser's tabs and toolbar over the page): its bar is frosted over
                // what is behind it, as a Wayland window's, since its regions show
                // there; the band below the bar is frosted after its picture.
                let glass_band = w.native().map_or(0, |n| n.glass());
                // A frosted window whose bar is of the other style than its page
                // (FileView's dark bar over its light frame): the bar is no part of
                // the glass, and is drawn as over a solid window.
                let bar_apart = ground_frosted
                    && w.native().is_some_and(|n| n.inset() > 0)
                    && frame
                        .as_ref()
                        .and_then(|f| f.tabs.as_ref().and_then(|t| t.accent))
                        .is_some_and(|c| page_light(c) != light);
                // A native window that draws under its bar, with its picture on the
                // GPU: the strip at the picture's top is frosted into the bar (not a
                // frosted window's: its strip is clear, the frost behind shows).
                let under = frost
                    .as_ref()
                    .filter(|_| {
                        (!ground_frosted || bar_apart)
                            && glass_band == 0
                            && (w.native().is_some_and(|n| n.inset() > 0) || over)
                    })
                    .and_then(|_| native_texture(renderer, &w));
                // A frosted window whose glass is its own (the terminal's, frost
                // milestone 1), with its picture on the GPU: the strip at the picture's
                // top blurred and kept as see-through as it is, so its text runs up
                // under the glass bar as under every other bar.
                let glass = frost
                    .as_ref()
                    .filter(|_| ground_frosted && !bar_apart && w.native().is_some_and(|n| n.inset() > 0))
                    .and_then(|_| native_texture(renderer, &w));
                // A Wayland or X11 window's bar: frosted over what is behind it.
                let behind = frost.is_some() && (w.native().is_none() || glass_band > 0);
                if let Some(f) = frame.filter(|_| !bar_hidden) {
                    // A program's own ground is solid, as its own bar was.
                    let frosted = brand.is_none() && (under.is_some() || behind || (ground_frosted && frost.is_some()));
                    // The bar, vergence-bar's, drawn once per scale and again when what it shows changes.
                    let hover = hovered.as_ref().filter(|(hw, _)| *hw == w).map(|(_, p)| *p);
                    let width = f.title.size.w;
                    let (titles, shown, accent) =
                        f.tabs.as_ref().map(|t| (t.titles.clone(), t.shown, t.accent)).unwrap_or_default();
                    let alerts = f.tabs.as_ref().map(|t| t.alerts.clone()).unwrap_or_default();
                    let edited = f.tabs.as_ref().map(|t| t.edited.clone()).unwrap_or_default();
                    let sounds = f.tabs.as_ref().map(|t| t.sounds.clone()).unwrap_or_default();
                    let attention = f.tabs.as_ref().map(|t| t.attention.clone()).unwrap_or_default();
                    let grants = f.tabs.as_ref().map(|t| t.grants.clone()).unwrap_or_default();
                    // A tab being dragged (dispatch.rs): left in its place, faint; its
                    // ghost follows the pointer and a line shows where it would land
                    // (bar milestone 1). The row is not reordered under the drag: a
                    // row drawn with fewer titles than its layout had a blank tab.
                    let dragged = preview.map(|(from, _)| from).filter(|&i| i < titles.len());
                    // The program's own buttons (icons, pressable): part of what the picture shows.
                    let tools: Vec<(vergence_bar::ToolIcon, bool)> =
                        tools_of(&w).map(|(_, t)| t.iter().map(|(i, e, _, _)| (*i, *e)).collect()).unwrap_or_default();
                    let tool_names: Vec<String> =
                        tools_of(&w).map(|(_, t)| t.into_iter().map(|(_, _, _, n)| n).collect()).unwrap_or_default();
                    let tools_on = tools_on_of(&w);
                    let named = named_of(&w);
                    // The bar's height is part of it too (with a touch panel
                    // unplugged the bars got shorter but kept the touch size's wide
                    // buttons, the old picture squeezed).
                    let key = (
                        title.clone(),
                        width,
                        active,
                        hover,
                        format!(
                            "{layout_text}{tools:?}{tools_on:?}{tool_names:?}{menu_open}{} h{}{grants:?}{}{brand:?}{attention:?}{desktop_accent:?}{named:?}",
                            app_icon.is_some(),
                            f.title.size.h,
                            brand_of(&w)
                        ),
                        titles.clone(),
                        shown,
                        accent,
                        (light, frosted, alerts.clone(), front_frosted, rounded, dragged, edited.clone(), root),
                    );
                    let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
                    // (A picture that leaves the window out has a bar of its own, or
                    // each would be made anew after the other, for ever.)
                    let picture =
                        d.bars.entry(scale.to_bits() ^ crate::native::masks() as u64).or_insert_with(|| BarPicture {
                            key: (
                                String::new(),
                                -1,
                                false,
                                None,
                                String::new(),
                                Vec::new(),
                                0,
                                None,
                                (false, false, Vec::new(), false, false, None, Vec::new(), false),
                            ),
                            buffer: MemoryRenderBuffer::new(Fourcc::Abgr8888, (1, 1), 1, Transform::Normal, None),
                            px: (1, 1),
                        });
                    if picture.key != key && width > 0 {
                        let face = fonts.face("sans-serif", 400, false);
                        let mut scene = vergence_scene::Scene::new(width as f32, f.title.size.h as f32);
                        // The tab in front: the program's page color (the terminal's
                        // ground: look milestone 1, "front tab should be page color"),
                        // with whichever ink reads on it; else the style's.
                        let (front, ink) = match accent {
                            Some(c) => {
                                let page = vergence_look::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
                                (page, vergence_look::ink_on(page))
                            }
                            None if active => (style.front, style.ink),
                            None => (style.front_off, style.ink_off),
                        };
                        // Tab in front: Frosted (the setting) is a white veil on the bar, its ink the bar's.
                        let (pane, ink) = if front_frosted {
                            (
                                vergence_scene::Color::rgba(255, 255, 255, vergence_look::front_veil(light)),
                                if active { style.ink } else { style.ink_off },
                            )
                        } else {
                            (vergence_scene::Color::rgb(front.0, front.1, front.2), ink)
                        };
                        let look = vergence_bar::Look {
                            bar: style,
                            frosted,
                            focused: active,
                            pane,
                            pane_ink: vergence_scene::Color::rgb(ink.0, ink.1, ink.2),
                            font: face,
                            font_size: vergence_bar::FONT_SIZE,
                            titles: &titles,
                            alerts: &alerts,
                            edited: &edited,
                            sounds: &sounds,
                            attention: &attention,
                            accent: desktop_accent,
                            grants: &grants,
                            // A program's lettering in place of its title (the title is still what is read).
                            title: brand.as_ref().map(|l| l.mark.as_str()).filter(|m| !m.is_empty()).unwrap_or(&title),
                            shown,
                            hover,
                            dragged,
                            tools: &tools,
                            tool_names: &tool_names,
                            tools_on: &tools_on,
                            app_icon: app_icon.as_ref().map(|i| {
                                std::sync::Arc::new(vergence_scene::Image {
                                    width: i.width,
                                    height: i.height,
                                    rgba: i.rgba.clone(),
                                })
                            }),
                            menu_open,
                            root,
                            brand: brand_of(&w)
                                .then(|| {
                                    fonts
                                        .face("sans-serif", 700, false)
                                        .or_else(|| fonts.face("sans-serif", 600, false))
                                })
                                .flatten(),
                            lead: brand
                                .as_ref()
                                .and_then(|l| l.lead)
                                .map(|c| vergence_scene::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)),
                            named: named.as_ref().map(|n| vergence_bar::NamedLook {
                                name: &n.name,
                                words: &n.words,
                                at: n.at,
                                note: &n.note,
                                bold: fonts.face("sans-serif", 700, false),
                                semibold: fonts.face("sans-serif", 600, false),
                            }),
                        };
                        // Rounded: the bar's top corners cut to the one radius (its bottom goes on into the window).
                        if rounded {
                            scene.push_clip(
                                vergence_scene::Rect::new(
                                    0.0,
                                    0.0,
                                    width as f32,
                                    f.title.size.h as f32 + vergence_look::RADIUS,
                                ),
                                vergence_look::RADIUS,
                            );
                        }
                        vergence_bar::draw(&mut scene, fonts, &f.layout, &look);
                        // A program's own bar keeps its rule along the bottom (not
                        // on a superuser's red).
                        if let Some(l) = brand.as_ref().filter(|_| !root) {
                            let c = l.rule;
                            scene.fill(
                                vergence_scene::Rect::new(0.0, f.title.size.h as f32 - 1.0, width as f32, 1.0),
                                vergence_scene::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8),
                            );
                        }
                        if rounded {
                            scene.pop_clip();
                        }
                        match vergence_render::Cpu::new().render(
                            &scene,
                            fonts,
                            scale as f32,
                            vergence_scene::Color::rgba(0, 0, 0, 0),
                        ) {
                            Ok(p) => {
                                picture.buffer = MemoryRenderBuffer::from_slice(
                                    &p.data,
                                    Fourcc::Abgr8888,
                                    (p.width as i32, p.height as i32),
                                    1,
                                    Transform::Normal,
                                    None,
                                );
                                picture.px = (p.width as i32, p.height as i32);
                                picture.key = key;
                            }
                            Err(e) => tracing::warn!("title bar: {e}"),
                        }
                    }
                    // Where the bar is, not rounded: Smithay rounds both its edges
                    // (edges_px), so it meets the body below on the same pixel
                    // wherever the window is (at 133⅓% a gap came and went while
                    // the window moved).
                    let at_f = (f.title.loc - out.loc).to_f64().to_physical(scale);
                    let bar_px = edges_px(f.title.loc - out.loc, f.title.size, scale);
                    // All of the picture's pixels (drawn for this scale) into the bar's points:
                    // drawn 1:1 (left out, it was taken as points and shown magnified at
                    // scale 2).
                    let whole = shown_px((picture.px.0, picture.px.1), bar_px.size);
                    match MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        at_f,
                        &picture.buffer,
                        None,
                        Some(whole),
                        Some(f.title.size),
                        Kind::Unspecified,
                    ) {
                        Ok(e) => elements.push(SceneElement::Memory(e)),
                        Err(e) => tracing::warn!("title bar: {e:?}"),
                    }
                    // Behind it, the frost: the top of the window's own picture, blurred
                    // and tinted (vergence_render::blur), the tint raised where the
                    // bar's ink needs it.
                    // A frosted window: the bar's frost and the body's are one, drawn
                    // behind its picture (below), rounded at all four corners; here
                    // only its look and the bar's place are kept. Without the frost
                    // (Reduce transparency, high contrast, software drawing) its
                    // ground is the bar's, solid, so its content still has one.
                    if ground_frosted {
                        let front_alert = root || alerts.get(shown).copied().unwrap_or(false);
                        let (ground, ink) = match (front_alert, active) {
                            (true, true) => (style.alert_ground, style.ink),
                            (true, false) => (style.alert_ground_off, style.ink_off),
                            (false, true) => (style.ground, style.ink),
                            (false, false) => (style.ground_off, style.ink_off),
                        };
                        // A frosted window that also draws under its bar (the terminal's
                        // frosted glass; frost milestone 1) paints its own ground over the
                        // glass, its bar's strip too: the frost is the blur alone, so the
                        // window's color and opacity are the glass's, bar and body alike.
                        // Without a strip (the preview) the bar's tint makes the glass.
                        let own_glass = w.native().is_some_and(|n| n.inset() > 0);
                        let look = crate::backdrop::Look {
                            tint: crate::backdrop::unit(ground),
                            strength: if own_glass { 0.0 } else { strength },
                            ink: crate::backdrop::unit(ink),
                            need: if own_glass { 0.0 } else { need_of(light, active) },
                            radius: frost_r * scale as f32,
                            corner: if rounded { vergence_look::RADIUS * scale as f32 } else { 0.0 },
                            bottom: true,
                            cap: light && !own_glass,
                            // The whole window's frost, not a strip's: a
                            // title bar's finer blur over all of it takes
                            // longer than a frame on a large screen.
                            level: false,
                        };
                        body_frost = Some((look, bar_px, ground));
                    }
                    if behind && let Some(program) = frost.clone() {
                        let front_alert = root || alerts.get(shown).copied().unwrap_or(false);
                        let (ground, ink) = match (front_alert, active) {
                            (true, true) => (style.alert_ground, style.ink),
                            (true, false) => (style.alert_ground_off, style.ink_off),
                            (false, true) => (style.ground, style.ink),
                            (false, false) => (style.ground_off, style.ink_off),
                        };
                        let look = crate::backdrop::Look {
                            tint: crate::backdrop::unit(ground),
                            // A glass window's bar (a browser's: the page scrolls
                            // beneath it) a step heavier than the desktop's frost.
                            strength: if glass_band > 0 { glass_strength } else { strength },
                            ink: crate::backdrop::unit(ink),
                            need: need_of(light, active),
                            radius: if glass_band > 0 { glass_r } else { frost_r } * scale as f32,
                            // Its top corners the window's (a glass window's page
                            // shows through them otherwise, square past the border).
                            corner: if rounded { vergence_look::RADIUS * scale as f32 } else { 0.0 },
                            bottom: false,
                            // As a native bar's: a light bar no lighter than its shade.
                            cap: light,
                            level: true,
                        };
                        let dst = bar_px;
                        bar_look = Some(look);
                        if let Some(e) = crate::backdrop::element(renderer, &mut d.backdrop, dst, program, &look) {
                            elements.push(SceneElement::Backdrop(e));
                        }
                    }
                    if let (Some(program), Some((_, texture, px, logical))) = (frost.as_ref(), under.as_ref()) {
                        use smithay::backend::renderer::gles::{Uniform, UniformValue};
                        let per_point = px.w as f64 / logical.w.max(1) as f64;
                        // A bar kept over a whole-screen window lies over the picture
                        // below the strip the window still draws for a bar above it
                        // (off the screen's top): what is under it starts there.
                        let skip = if over {
                            (w.native().map_or(0, |n| n.inset()) as f64 * per_point).round().min(px.h as f64)
                        } else {
                            0.0
                        };
                        let rows = (f.title.size.h as f64 * per_point).round().min(px.h as f64 - skip);
                        // As wide as the bar covers, one pixel for one (shown_px).
                        let cols = shown_px((px.w, px.h), bar_px.size).size.w;
                        let strip =
                            Rectangle::<f64, smithay::utils::Buffer>::new((0.0, skip).into(), (cols, rows).into());
                        let dst = bar_px;
                        // The frost's tint: the bar's ground, the alarm's while a superuser's tab
                        // is in front or the window's program is the superuser's.
                        let front_alert = root || alerts.get(shown).copied().unwrap_or(false);
                        let (ground, ink) = match (front_alert, active) {
                            (true, true) => (style.alert_ground, style.ink),
                            (true, false) => (style.alert_ground_off, style.ink_off),
                            (false, true) => (style.ground, style.ink),
                            (false, false) => (style.ground_off, style.ink_off),
                        };
                        let unit = |c: vergence_look::Rgb| (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
                        let (gr, gg, gb) = unit(ground);
                        let (ir, ig, ib) = unit(ink);
                        let uniforms = vec![
                            Uniform::new(
                                "texel",
                                UniformValue::_2f(1.0 / px.w.max(1) as f32, 1.0 / px.h.max(1) as f32),
                            ),
                            Uniform::new("radius", UniformValue::_1f(frost_r * per_point as f32)),
                            Uniform::new("tint", UniformValue::_4f(gr, gg, gb, strength)),
                            Uniform::new("ink", UniformValue::_3f(ir, ig, ib)),
                            Uniform::new("need", UniformValue::_1f(need_of(light, active))),
                            Uniform::new(
                                "corner",
                                UniformValue::_1f(if rounded { vergence_look::RADIUS * per_point as f32 } else { 0.0 }),
                            ),
                            Uniform::new("bottom", UniformValue::_1f(0.0)),
                            // A bar of the other style than its window's ground (the
                            // terminal's page color): what shows through, inverted, so
                            // light text under a light bar is a dark shadow on it, not a
                            // pale smudge.
                            Uniform::new(
                                "invert",
                                UniformValue::_1f(if accent.is_some_and(|c| page_light(c) != light) {
                                    1.0
                                } else {
                                    0.0
                                }),
                            ),
                            // A sidebar window's sidebar ends where its bar's title would
                            // start: the frost does not blur across that edge.
                            Uniform::new(
                                "split",
                                UniformValue::_1f(tools_of(&w).map_or(0.0, |(from, _)| {
                                    ((from as f64 - 1.0) * per_point / px.w.max(1) as f64) as f32
                                })),
                            ),
                            // A light bar is never washed out past its shade by a white
                            // page under it.
                            Uniform::new("cap", UniformValue::_1f(if light { 1.0 } else { 0.0 })),
                            Uniform::new("clear", UniformValue::_1f(0.0)),
                            Uniform::new("level", UniformValue::_1f(1.0)),
                        ];
                        elements.push(SceneElement::Shaded(crate::backdrop::Shaded::new(
                            &mut d.frost,
                            dst,
                            strip,
                            texture.clone(),
                            native_serial(&w),
                            program.clone(),
                            uniforms,
                        )));
                    }
                    // The glass strip: in front of the window's frost (drawn behind its
                    // picture) and behind the bar; the blur alone (the shader's `clear`),
                    // so the text is softened and the glass stays see-through. It takes
                    // the under-bar strip's slot: a window has one or the other.
                    if let (Some(program), Some((_, texture, px, logical))) = (frost.as_ref(), glass.as_ref()) {
                        use smithay::backend::renderer::gles::{Uniform, UniformValue};
                        let per_point = px.w as f64 / logical.w.max(1) as f64;
                        let rows = (f.title.size.h as f64 * per_point).round().min(px.h as f64);
                        let cols = shown_px((px.w, px.h), bar_px.size).size.w;
                        let strip = Rectangle::<f64, smithay::utils::Buffer>::from_size((cols, rows).into());
                        let uniforms = vec![
                            Uniform::new(
                                "texel",
                                UniformValue::_2f(1.0 / px.w.max(1) as f32, 1.0 / px.h.max(1) as f32),
                            ),
                            Uniform::new("radius", UniformValue::_1f(frost_r * per_point as f32)),
                            // The text toward the window's own ground (its page color, or
                            // its bar's), by the desktop's frost strength, as under other bars.
                            Uniform::new("tint", {
                                let (r, g, b) = match accent {
                                    Some(c) => ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff),
                                    None => {
                                        let g = style.ground;
                                        (g.0 as u32, g.1 as u32, g.2 as u32)
                                    }
                                };
                                UniformValue::_4f(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, strength)
                            }),
                            Uniform::new("ink", UniformValue::_3f(0.0, 0.0, 0.0)),
                            Uniform::new("need", UniformValue::_1f(0.0)),
                            Uniform::new(
                                "corner",
                                UniformValue::_1f(if rounded { vergence_look::RADIUS * per_point as f32 } else { 0.0 }),
                            ),
                            Uniform::new("bottom", UniformValue::_1f(0.0)),
                            Uniform::new("invert", UniformValue::_1f(0.0)),
                            Uniform::new(
                                "split",
                                UniformValue::_1f(tools_of(&w).map_or(0.0, |(from, _)| {
                                    ((from as f64 - 1.0) * per_point / px.w.max(1) as f64) as f32
                                })),
                            ),
                            Uniform::new("cap", UniformValue::_1f(0.0)),
                            Uniform::new("clear", UniformValue::_1f(1.0)),
                            Uniform::new("level", UniformValue::_1f(0.0)),
                        ];
                        elements.push(SceneElement::Shaded(crate::backdrop::Shaded::new(
                            &mut d.frost,
                            bar_px,
                            strip,
                            texture.clone(),
                            native_serial(&w),
                            program.clone(),
                            uniforms,
                        )));
                    }
                    // Cut whether or not the strip could be blurred: without the frost
                    // (Reduce transparency, high contrast, software drawing, the
                    // session's CPU scenes) the bar is solid or clear, and sharp lines
                    // behind the tabs are what the empty strip used to prevent.
                    glass_cut = ground_frosted && w.native().is_some_and(|n| n.inset() > 0);
                }
            }
            let Some(loc) = self.space.element_location(&w) else { continue };
            // A native window's picture (native.rs), drawn 1:1 at the scale it was
            // drawn for, from the window's top left corner; the server's focus
            // ring just in front of it (zoom.rs, step 8).
            if let Some(n) = w.native() {
                elements.extend(self.focus_ring_elements(&w, out, scale));
                // On a screen of another scale than its own, a window with a
                // scene drawn again from it at this screen's (scenes.rs, step 4);
                // on a magnified screen, at its density times the level, so
                // the magnifier enlarges a sharp picture (step 5).
                let sharp = self.zoom_sharp(out).unwrap_or(1.0);
                let density = scale * sharp;
                let alt = if (density - n.scale()).abs() > 1e-3 { self.scene_alt(renderer, n, density) } else { None };
                // Its regions' windows (web milestone 2), in front of its own
                // picture, each in its rectangle of the picture's points.
                // With glass (bus v50) they go behind its picture, under the band's
                // frost, the program having left them clear.
                let top = Point::<i32, Logical>::from((loc.x, loc.y - n.inset()));
                // Its corners, as its picture's below: cut unless maximized.
                // (Kept for the white under its regions, below: square, it must
                // stay inside the round corners.)
                let rounded: Option<(Rectangle<i32, Physical>, bool)> = match (&round, n.picture()) {
                    (Some(_), Some(p)) if !self.restore.contains_key(&w) && self.frame_of(&w).is_some() => {
                        Some((edges_px(top - out.loc, p.logical, scale), n.inset() > 0))
                    }
                    _ => None,
                };
                let corners = match (round.clone(), n.picture()) {
                    (Some(program), Some(p)) if !self.restore.contains_key(&w) && self.frame_of(&w).is_some() => {
                        Some(Corners {
                            program,
                            body: edges_px(top - out.loc, p.logical, scale),
                            top: n.inset() > 0,
                            decor: &mut self.decor,
                        })
                    }
                    _ => None,
                };
                let embeds = embed_elements(renderer, n, top - out.loc, scale, corners);
                let glass_h = n.glass();
                let mut behind_picture = Vec::new();
                if glass_h > 0 {
                    behind_picture = embeds;
                    // White under its regions, behind their pictures: a page not
                    // drawn yet (a tab just opened, the start page just left: Navigate
                    // shows WebKit's pages this way) shows white, not the desktop
                    // through the window.
                    // Where the window's corners are round, the white steps in from
                    // them (square, it would show past the rounding).
                    let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
                    let sized = n.regions().into_iter().filter(|r| r.rect.size.w > 0 && r.rect.size.h > 0);
                    let radius = (vergence_look::RADIUS as f64 * scale).ceil() as i32;
                    let mut k = 0;
                    for r in sized {
                        let rect =
                            physical(Rectangle::new((top + r.rect.loc).to_f64(), r.rect.size.to_f64()), out.loc, scale);
                        for piece in inside_corners(rect, rounded, radius) {
                            if d.ground.len() <= k {
                                d.ground.push(Id::new());
                            }
                            behind_picture.push(SceneElement::Solid(SolidColorRenderElement::new(
                                d.ground[k].clone(),
                                piece,
                                d.commit,
                                [1.0, 1.0, 1.0, 1.0],
                                Kind::Unspecified,
                            )));
                            k += 1;
                        }
                    }
                } else {
                    elements.extend(embeds);
                }
                if let Some(p) = n.picture() {
                    // A window that draws under its bar starts that much higher.
                    let top = Point::<i32, Logical>::from((loc.x, loc.y - n.inset()));
                    let at_f = (top - out.loc).to_f64().to_physical(scale);
                    let body_px = edges_px(top - out.loc, p.logical, scale);
                    let px = alt.as_ref().map_or(p.px, |a| a.px);
                    // The window's size in the picture's own pixels: the copy's
                    // density (this screen's, times the magnifier's level), else
                    // the scale its window drew it at, which on another screen
                    // is not this one's. Measured in this screen's pixels, a
                    // picture denser than the screen was cut to its top left
                    // part and shown at its own size instead of shrunk.
                    let drawn_at = if alt.is_some() { density } else { n.scale() };
                    let whole = shown_px((px.w, px.h), edges_px(top - out.loc, p.logical, drawn_at).size);
                    // A window whose glass is its own: the picture's own strip under the
                    // bar left out (glass_cut), `cut` pixels from its top.
                    let below = edges_px(loc - out.loc, (p.logical.w, (p.logical.h - n.inset()).max(1)).into(), scale);
                    let cut = if glass_cut {
                        ((below.loc.y - body_px.loc.y).max(0) as f64).min(whole.size.h - 1.0)
                    } else {
                        0.0
                    };
                    // The cut in the picture's pixels, which on another screen
                    // or magnified are not this screen's.
                    let cut_src = (cut * whole.size.h / body_px.size.h.max(1) as f64).min(whole.size.h - 1.0);
                    let src_cut = Rectangle::<f64, smithay::utils::Buffer>::new(
                        (0.0, cut_src).into(),
                        (whole.size.w, whole.size.h - cut_src).into(),
                    );
                    let at_cut = Point::<f64, Physical>::from((at_f.x, at_f.y + cut));
                    let size_cut = if cut > 0.0 {
                        smithay::utils::Size::<i32, Logical>::from((p.logical.w, (p.logical.h - n.inset()).max(1)))
                    } else {
                        p.logical
                    };
                    let src_logical = Rectangle::<f64, Logical>::new(
                        (src_cut.loc.x, src_cut.loc.y).into(),
                        (src_cut.size.w, src_cut.size.h).into(),
                    );
                    match &p.content {
                        crate::native::Content::Memory(buffer) if alt.is_none() => {
                            match MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                at_cut,
                                buffer,
                                None,
                                Some(src_logical),
                                Some(size_cut),
                                Kind::Unspecified,
                            ) {
                                Ok(e) => elements.push(SceneElement::Memory(e)),
                                Err(e) => tracing::warn!("native window picture: {e:?}"),
                            }
                        }
                        _ => {
                            let picked = match alt.clone() {
                                Some(a) => Some((a.texture, a.gles, a.serial)),
                                None => native_texture(renderer, &w).map(|(t, g, _, _)| (t, g, native_serial(&w))),
                            };
                            if let Some((t, gles, serial)) = picked {
                                // Its bottom corners cut to the one radius, unless maximized.
                                match round
                                    .as_ref()
                                    .filter(|_| !self.restore.contains_key(&w) && self.frame_of(&w).is_some())
                                {
                                    Some(program) => {
                                        use smithay::backend::renderer::gles::{Uniform, UniformValue};
                                        let per_point = whole.size.w as f32 / p.logical.w.max(1) as f32;
                                        let uniforms = vec![
                                            Uniform::new(
                                                "size",
                                                UniformValue::_2f(whole.size.w as f32, whole.size.h as f32),
                                            ),
                                            Uniform::new(
                                                "radius",
                                                UniformValue::_1f(vergence_look::RADIUS * per_point),
                                            ),
                                            // Drawn under its bar: its own top corners are there too
                                            // (not with its strip cut: the glass strip has them).
                                            Uniform::new(
                                                "top",
                                                UniformValue::_1f(if n.inset() > 0 && cut == 0.0 { 1.0 } else { 0.0 }),
                                            ),
                                            Uniform::new(
                                                "whole",
                                                UniformValue::_2f(whole.size.w as f32, whole.size.h as f32),
                                            ),
                                            Uniform::new("from", UniformValue::_2f(0.0, 0.0)),
                                        ];
                                        let dst = if cut > 0.0 {
                                            Rectangle::from_extremities(
                                                (body_px.loc.x, body_px.loc.y + cut as i32),
                                                (body_px.loc.x + body_px.size.w, body_px.loc.y + body_px.size.h),
                                            )
                                        } else {
                                            body_px
                                        };
                                        let src = src_cut;
                                        let slot = &mut self.decor.entry(w.clone()).or_insert_with(Decor::new).round;
                                        // Only what changed in its picture drawn again, where known.
                                        let e = crate::backdrop::Shaded::new_damaged(
                                            slot,
                                            dst,
                                            src,
                                            gles,
                                            serial,
                                            |since| n.picture_damage_since(since),
                                            program.clone(),
                                            uniforms,
                                        );
                                        // What a solid picture hides is not drawn (at 5K, a
                                        // frosted window behind one cost every frame of it).
                                        let e = if p.solid && alt.is_none() {
                                            e.solid((vergence_look::RADIUS as f64 * scale).ceil() as i32 + 1)
                                        } else {
                                            e
                                        };
                                        elements.push(SceneElement::Shaded(e));
                                    }
                                    None => {
                                        let e = smithay::backend::renderer::element::texture::TextureRenderElement::from_texture_buffer(at_cut, &t, None, Some(src_logical), Some(size_cut), Kind::Unspecified);
                                        elements.push(SceneElement::Texture(e));
                                    }
                                }
                            }
                        }
                    }
                    // A glass window's band below its bar (bus v50): behind its picture
                    // (whose controls stand on it) and in front of its regions, frosted
                    // as its bar is, or the bar's ground where there is no frost. None in
                    // the whole screen: no bar stands above the picture there (one that
                    // comes back lies over it, frosted as it is), and a glass asked there
                    // only puts the regions behind the picture (Navigate's notice, 1 point).
                    if glass_h > n.inset() && !self.fullscreen.contains_key(&w) {
                        let band = edges_px(
                            Point::from((top.x, top.y + n.inset())) - out.loc,
                            (p.logical.w, (glass_h - n.inset()).min(p.logical.h)).into(),
                            scale,
                        );
                        let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
                        match (frost.clone(), bar_look) {
                            (Some(program), Some(look)) => {
                                // The bar's frost, but square: the band starts under the
                                // bar, where the window has no corners (with the bar's
                                // radius it showed a notch at each end of the seam).
                                let look = crate::backdrop::Look { corner: 0.0, bottom: false, ..look };
                                if let Some(e) = crate::backdrop::element(renderer, &mut d.band, band, program, &look) {
                                    elements.push(SceneElement::Backdrop(e));
                                }
                            }
                            _ => {
                                let g = style.ground;
                                let c = [g.0 as f32 / 255.0, g.1 as f32 / 255.0, g.2 as f32 / 255.0, 1.0];
                                elements.push(SceneElement::Solid(SolidColorRenderElement::new(
                                    d.ids[11].clone(),
                                    band,
                                    d.commit,
                                    c,
                                    Kind::Unspecified,
                                )));
                            }
                        }
                    }
                    elements.extend(behind_picture.drain(..));
                    // Behind the picture (elements run front to back) and in front of
                    // whatever is behind the window: a frosted window's frost, over its
                    // bar and its body as one surface (preview milestone 1, step 6b).
                    // A framebuffer effect, as the dock's: Smithay draws it again
                    // whenever what is behind it changes (backdrop.rs).
                    if let Some((look, bar_px, ground)) = body_frost.take() {
                        let dst = bar_px.merge(body_px);
                        let d = self.decor.entry(w.clone()).or_insert_with(Decor::new);
                        match frost.clone() {
                            Some(program) => {
                                if let Some(e) =
                                    crate::backdrop::element(renderer, &mut d.backdrop, dst, program, &look)
                                {
                                    elements.push(SceneElement::Backdrop(e));
                                }
                            }
                            None => {
                                let c =
                                    [ground.0 as f32 / 255.0, ground.1 as f32 / 255.0, ground.2 as f32 / 255.0, 1.0];
                                elements.push(SceneElement::Solid(SolidColorRenderElement::new(
                                    d.ids[10].clone(),
                                    dst,
                                    d.commit,
                                    c,
                                    Kind::Unspecified,
                                )));
                            }
                        }
                    }
                }
                continue;
            }
            let render_loc = (loc - w.geometry().loc - out.loc).to_f64().to_physical(scale).to_i32_round();
            let surfaces: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                w.render_elements(renderer, render_loc, scale.into(), 1.0);
            elements.extend(surfaces.into_iter().map(SceneElement::Surface));
        }
        for w in reinset {
            if let Some(n) = w.native() {
                self.native_send_configure(n);
            }
        }
        // A window taken alone (capture.rs): its elements only.
        if let Some(only) = self.capture_only.clone() {
            let mut windows_part = elements.split_off(loop_start);
            let len = windows_part.len();
            return match spans.iter().position(|(w, _)| *w == only) {
                Some(i) => {
                    let end = spans.get(i + 1).map_or(len, |n| n.1 - loop_start);
                    windows_part.drain(spans[i].1 - loop_start..end).collect()
                }
                None => Vec::new(),
            };
        }
        // The overview: its windows themselves, scaled into their places, in
        // front of the screen dimmed (overview.rs).
        if self.overview.is_some() {
            let windows_part = elements.split_off(loop_start);
            let spans: Vec<(Win, usize, usize)> = spans
                .iter()
                .enumerate()
                .map(|(i, (w, a))| {
                    (w.clone(), a - loop_start, spans.get(i + 1).map_or(windows_part.len(), |n| n.1 - loop_start))
                })
                .collect();
            let (placed, rest) = self.overview_place(windows_part, &spans, out, scale);
            elements.extend(placed);
            elements.extend(self.overview_dim(out, scale));
            elements.extend(rest);
        }
        // Behind everything: the wallpaper, at this output's own pixels (wallpaper.rs).
        if let Some(mode) = output.current_mode()
            && let Some(e) = self.wallpaper_element(renderer, &output.name(), mode.size, out.size)
        {
            elements.push(SceneElement::Memory(e));
        }
        // Rings where agents act, in front of the windows (agents.rs).
        let rings = self.agent_ring_elements(renderer, out, scale);
        let elements = if rings.is_empty() {
            elements
        } else {
            let mut front = rings;
            front.extend(elements);
            front
        };
        // The elevation prompt, over all of it (elevate.rs).
        if self.elevating() && !self.capturing {
            let mut front = self.elevate_elements(renderer, out, scale);
            front.extend(elements);
            return front;
        }
        // An agent's question, over all of it (agents.rs).
        if self.agents_asking() {
            let mut front = self.agent_dialog_elements(renderer, out, scale);
            front.extend(elements);
            return front;
        }
        // A program's screenshot question, over all of it (portal_shot.rs).
        if self.portal_asking() {
            let mut front = self.portal_ask_elements(renderer, out, scale);
            front.extend(elements);
            return front;
        }
        // The log out dialog, over all of it (session_dialog.rs).
        if self.session_dialog.open {
            let mut front = self.session_dialog_elements(renderer, out, scale);
            front.extend(elements);
            return front;
        }
        elements
    }

    /// A window's title, as its app set it.
    /// Whether a window's program runs as the superuser (a server-drawn mark on
    /// windows of root clients; look milestone 1): its bar
    /// goes the alarm red. Asked once per window and kept with its decor.
    fn runs_as_root(&mut self, w: &Win) -> bool {
        if let Some(root) = self.decor.get(w).and_then(|d| d.root) {
            return root;
        }
        let uid = self.window_uid(w);
        let root = uid == Some(0);
        if root {
            tracing::info!("window {:?} runs as the superuser: its bar is marked", self.window_title(w));
        }
        self.decor.entry(w.clone()).or_insert_with(Decor::new).root = Some(root);
        root
    }

    /// The effective user behind a window, if known. A native window's is the
    /// session's own: the bus refuses every other user (bus.rs), so a program
    /// of ours run by root opens its window over Wayland. A Wayland client's
    /// is in its socket's credentials (the effective user when it connected);
    /// an X11 window's is that of the process its _NET_WM_PID names, which
    /// the program sets itself (none set, none known).
    fn window_uid(&self, w: &Win) -> Option<u32> {
        if w.native().is_some() {
            return Some(crate::control::our_uid());
        }
        if let Some(x) = w.x11_surface() {
            return x.pid().and_then(vergence_sysinfo::euid_of);
        }
        let t = w.toplevel()?;
        let client = smithay::reexports::wayland_server::Resource::client(t.wl_surface())?;
        crate::state::client_peer(&client).map(|p| p.uid)
    }

    pub fn window_title(&self, w: &Win) -> String {
        if let Some(n) = w.native() {
            return n.title();
        }
        if let Some(x) = w.x11_surface() {
            return x.title();
        }
        let Some(t) = w.toplevel() else { return String::new() };
        smithay::wayland::compositor::with_states(t.wl_surface(), |s| {
            s.data_map
                .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                .and_then(|d| d.lock().unwrap().title.clone())
                .unwrap_or_default()
        })
    }

    /// Close a window as its app is asked to.
    pub fn close_window(&mut self, w: &Win) {
        if let Some(n) = w.native() {
            return self.native_close(n);
        }
        if let Some(x) = w.x11_surface() {
            let _ = x.close();
        } else if let Some(t) = w.toplevel() {
            t.send_close();
        }
    }

    /// Fill the monitor the window is mostly on (title bar included), or restore.
    pub fn toggle_maximize(&mut self, w: &Win) {
        // Whole screen is left the way it was entered (its program's): a
        // double-click on the bar kept over it does nothing.
        if self.fullscreen.contains_key(w) {
            return;
        }
        if let Some(old) = self.restore.remove(w) {
            self.set_window_rect(w, old, false);
            // By where it is going: its picture is still the maximized one.
            self.remember_at(w, Some(old));
            return;
        }
        // A window whose largest size is smaller than its screen stays as it is
        // (style.rs): no button, and a double-click on its bar does nothing.
        if !self.maximizable(w) {
            return;
        }
        let Some(mut geo) = self.space.element_geometry(w) else { return };
        // A snapped window maximized goes back, later, to where it was before
        // it was snapped (snap.rs).
        if let Some(before) = self.unsnap(w) {
            geo = before;
        }
        // A size it was given and has not drawn yet is its size (one too large
        // for the screen asks to be maximized as it opens).
        if let Some(t) = w.toplevel()
            && let Some(given) = t.with_pending_state(|s| s.size)
            && t.with_committed_state(|c| c.and_then(|s| s.size)) != Some(given)
        {
            geo.size = given;
        }
        let drawn = geo.size.w > 0 && geo.size.h > 0;
        let out = self
            .space
            .outputs()
            .filter_map(|o| {
                let g = self.space.output_geometry(o)?;
                let i = g.intersection(geo)?;
                Some((i.size.w as i64 * i.size.h as i64, g))
            })
            .max_by_key(|(a, _)| *a)
            .map(|(_, g)| g)
            // Not drawn yet: where it would have opened (place.rs).
            .filter(|_| drawn)
            .or_else(|| self.output_at_pointer());
        let Some(out) = out else { return };
        // A screen with the shelf is filled as far as the strip (shelf.rs).
        let out = self.work_area(out);
        let top = self.title_h_in(w, out);
        let rect = Rectangle::new((out.loc.x, out.loc.y + top).into(), (out.size.w, out.size.h - top).into());
        // Opened maximized, it has no size of its own to go back to, or one as
        // large as this: it goes back to most of the screen.
        if !drawn || (geo.size.w >= rect.size.w && geo.size.h >= rect.size.h) {
            let size = self.within_limits(w, crate::place::most_of(rect.size));
            geo = Rectangle::new(crate::place::center(rect, size), size);
        }
        self.restore.insert(w.clone(), geo);
        self.set_window_rect(w, rect, true);
        self.remember(w);
    }

    /// Maximize a window that has just been given another place, `before`: that
    /// is where it goes back to, though its picture is not of that size yet.
    pub fn maximize_from(&mut self, w: &Win, before: Rectangle<i32, Logical>) {
        if !self.restore.contains_key(w) {
            self.toggle_maximize(w);
        }
        if let Some(r) = self.restore.get_mut(w) {
            *r = before;
            self.remember(w);
        }
    }

    pub(crate) fn set_window_rect(&mut self, w: &Win, rect: Rectangle<i32, Logical>, maximized: bool) {
        if let Win::Native(n) = w {
            self.native_configure(n, rect.size, maximized);
        } else if let Some(x) = w.x11_surface() {
            let _ = x.set_maximized(maximized);
            self.x11_configure(w, rect);
        } else if let Some(t) = w.toplevel() {
            t.with_pending_state(|s| {
                if maximized {
                    s.states.set(xdg_toplevel::State::Maximized);
                } else {
                    s.states.unset(xdg_toplevel::State::Maximized);
                }
                s.size = Some(rect.size);
            });
            t.send_pending_configure();
        }
        self.put(w.clone(), rect.loc, true);
    }
}

/// The pointer shape for a resize band.
pub fn edge_icon(e: ResizeEdge) -> smithay::input::pointer::CursorIcon {
    use smithay::input::pointer::CursorIcon as C;
    match e {
        ResizeEdge::TOP_LEFT => C::NwResize,
        ResizeEdge::TOP_RIGHT => C::NeResize,
        ResizeEdge::BOTTOM_LEFT => C::SwResize,
        ResizeEdge::BOTTOM_RIGHT => C::SeResize,
        ResizeEdge::TOP => C::NResize,
        ResizeEdge::BOTTOM => C::SResize,
        ResizeEdge::LEFT => C::WResize,
        _ => C::EResize,
    }
}

/// A native window's tabs, if it described them (bar milestone 1).
fn tabs_of(w: &Win) -> Option<Tabs> {
    let bar = w.native()?.bar()?;
    // Views beside the program's name are chosen as tabs are, and are nothing
    // else a tab is.
    if let Some(n) = named_of(w) {
        let count = n.words.len();
        return (n.views && count > 0).then(|| Tabs {
            shown: n.at.unwrap_or(0),
            titles: n.words,
            alerts: vec![false; count],
            edited: vec![false; count],
            sounds: vec![None; count],
            attention: vec![false; count],
            grants: vec![None; count],
            ids: n.ids,
            accent: None,
            first: None,
            closable: vec![false; count],
            plus: false,
        });
    }
    let vergence_protocol::window::TabRow { tabs, front, accent, plus, .. } = bar.tab_row()?;
    Some(Tabs {
        shown: tabs.iter().position(|t| t.id == front).unwrap_or(0),
        titles: tabs.iter().map(|t| t.title.clone()).collect(),
        alerts: tabs.iter().map(|t| t.alert).collect(),
        edited: tabs.iter().map(|t| t.edited).collect(),
        sounds: tabs.iter().map(|t| t.sound).collect(),
        attention: tabs.iter().map(|t| t.attention).collect(),
        grants: vec![None; tabs.len()],
        ids: tabs.iter().map(|t| t.id).collect(),
        accent,
        first: None,
        closable: tabs.iter().map(|t| t.closable).collect(),
        plus,
    })
}

/// The program's name in its bar with words beside it (bus v72).
#[derive(Debug)]
struct NamedBar {
    name: String,
    words: Vec<String>,
    ids: Vec<u32>,
    at: Option<usize>,
    views: bool,
    note: String,
}

impl NamedBar {
    fn parts(&self) -> vergence_bar::NamedParts<'_> {
        vergence_bar::NamedParts { name: &self.name, words: &self.words, views: self.views, note: &self.note }
    }
}

fn named_of(w: &Win) -> Option<NamedBar> {
    use vergence_protocol::window::{Bar, Middle};
    let Bar::Row { middle: Middle::Named { name, words, front, views, note }, .. } = w.native()?.bar()? else {
        return None;
    };
    Some(NamedBar {
        name,
        at: words.iter().position(|w| w.id == front),
        ids: words.iter().map(|w| w.id).collect(),
        words: words.into_iter().map(|w| w.title).collect(),
        views,
        note,
    })
}

/// Whether the bar's tabs are documents' tabs, which can be dragged; views
/// beside the program's name are only chosen.
pub(crate) fn tabs_drag(w: &Win) -> bool {
    named_of(w).is_none()
}

/// Whether the tab at `index` of a window's bar can be closed (a row of
/// fixed views has tabs that cannot).
pub(crate) fn tab_closable(w: &Win, index: usize) -> bool {
    tabs_of(w).is_none_or(|t| t.closable.get(index).copied().unwrap_or(true))
}

/// A described row's parts for the layout (`Bar::Row`, title bar milestone
/// 1): where its lead starts, and each lead and trail button's width (None
/// an icon's, a text button's from its name).
/// and (title bar milestone 3) where a group of tools starts, lead then trail.
/// A row's parts for its layout: where its lead starts, the lead's widths,
/// its centered tools' (bus v68), the trail's, and where groups start (lead,
/// centered, trail).
type RowParts = (f32, Vec<Option<f32>>, Option<Vec<Option<f32>>>, Vec<Option<f32>>, Vec<bool>);

fn row_of(w: &Win) -> Option<RowParts> {
    let widths = |b: &[vergence_protocol::window::BarButton]| {
        b.iter()
            .map(|b| (b.icon == vergence_protocol::window::BarIcon::Label).then(|| vergence_bar::label_width(&b.name)))
            .collect()
    };
    match w.native()?.bar()? {
        vergence_protocol::window::Bar::Row { lead, middle, trail, from, .. } => {
            let centered = centered_of(&middle);
            let gaps = lead.iter().chain(centered).chain(&trail).map(|b| b.gap).collect();
            let middle = match middle {
                vergence_protocol::window::Middle::Tools(t) => Some(widths(&t)),
                _ => None,
            };
            Some((from as f32, widths(&lead), middle, widths(&trail), gaps))
        }
        _ => None,
    }
}

/// A native window's own bar buttons (window styles milestone 1): where the
/// title starts, and each button's icon, whether it can be pressed, id and name.
fn tools_of(w: &Win) -> Option<(f32, Vec<(vergence_bar::ToolIcon, bool, u32, String)>)> {
    let own = |buttons: &[vergence_protocol::window::BarButton]| {
        buttons
            .iter()
            .map(|b| {
                let icon = match b.icon {
                    vergence_protocol::window::BarIcon::Back => vergence_bar::ToolIcon::Back,
                    vergence_protocol::window::BarIcon::Forward => vergence_bar::ToolIcon::Forward,
                    vergence_protocol::window::BarIcon::Label => vergence_bar::ToolIcon::Label,
                    vergence_protocol::window::BarIcon::Tool(i) => vergence_bar::ToolIcon::Tool(i),
                };
                (icon, b.enabled, b.id, b.name.clone())
            })
            .collect()
    };
    match w.native()?.bar()? {
        vergence_protocol::window::Bar::Tools { buttons, from } => Some((from as f32, own(&buttons))),
        // A brand bar's title starts after the window's buttons, its own buttons as Tools'.
        vergence_protocol::window::Bar::Brand { buttons, .. } => Some((0.0, own(&buttons))),
        // A row's: lead, centered (bus v68) then trail, as its layout counts them.
        vergence_protocol::window::Bar::Row { lead, middle, trail, from, .. } => Some((
            from as f32,
            own(&lead.iter().chain(centered_of(&middle)).chain(&trail).cloned().collect::<Vec<_>>()),
        )),
        _ => None,
    }
}

/// A row's tools centered on the window (bus v68), none for another middle.
fn centered_of(middle: &vergence_protocol::window::Middle) -> &[vergence_protocol::window::BarButton] {
    match middle {
        vergence_protocol::window::Middle::Tools(t) => t,
        _ => &[],
    }
}

/// Which of a row's buttons are on (a tool that is on: Fit, Crop), lead then
/// trail; none for a bar of another kind.
fn tools_on_of(w: &Win) -> Vec<bool> {
    match w.native().and_then(|n| n.bar()) {
        Some(vergence_protocol::window::Bar::Row { lead, middle, trail, .. }) => {
            lead.iter().chain(centered_of(&middle)).chain(&trail).map(|b| b.on).collect()
        }
        _ => Vec::new(),
    }
}

/// The window names itself in its bar (Bar::Brand): its title bold and larger.
fn brand_of(w: &Win) -> bool {
    matches!(
        w.native().and_then(|n| n.bar()),
        Some(
            vergence_protocol::window::Bar::Brand { .. }
                | vergence_protocol::window::Bar::Row { middle: vergence_protocol::window::Middle::Brand, .. }
        )
    )
}

/// The height a program asked of its bar, in points at the Standard size of
/// controls (0: the desktop's): its own bar's (`BrandLook`), else its row's
/// in the desktop's look (bus v68).
fn own_height(w: &Win) -> u8 {
    match w.native().and_then(|n| n.bar()) {
        Some(
            vergence_protocol::window::Bar::Row { look: Some(l), .. }
            | vergence_protocol::window::Bar::Brand { look: Some(l), .. },
        ) if l.height > 0 => l.height,
        Some(vergence_protocol::window::Bar::Row { height, .. }) => {
            height.min(vergence_protocol::window::BrandLook::MAX_HEIGHT)
        }
        _ => 0,
    }
}

/// The program's own bar under its name (Bar::Brand's look), if it asked for one.
pub(crate) fn brand_look(w: &Win) -> Option<vergence_protocol::window::BrandLook> {
    match w.native()?.bar()? {
        vergence_protocol::window::Bar::Brand { look, .. } | vergence_protocol::window::Bar::Row { look, .. } => look,
        _ => None,
    }
}

/// A bar style on a program's own ground: the dark style's shapes (its
/// grounds are dark, AlbumWall's), the program's ground focused or not, its
/// ink, dimmed while the window is not the one with the keyboard. The alarm
/// colors stay the desktop's: no program chooses how a superuser's bar looks.
fn brand_style(base: &vergence_look::BarLook, l: &vergence_protocol::window::BrandLook) -> vergence_look::BarLook {
    let rgb = |c: u32| vergence_look::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    let (ground, ink) = (rgb(l.ground), rgb(l.ink));
    let mix = |a: u8, b: u8| ((a as u16 * 3 + b as u16 * 2) / 5) as u8;
    let mut s = *vergence_look::bar_look(vergence_look::ink_on(ground) == vergence_look::BAR_LIGHT.ink);
    s.ground = ground;
    s.ground_off = ground;
    s.ink = ink;
    s.ink_off = vergence_look::Rgb(mix(ink.0, ground.0), mix(ink.1, ground.1), mix(ink.2, ground.2));
    s.alert = base.alert;
    s.alert_ground = base.alert_ground;
    s.alert_ground_off = base.alert_ground_off;
    s
}

/// Where the title starts and each own button's width for the layout: None
/// an icon button's, a text button's from its name.
fn tool_widths(w: &Win) -> Option<(f32, Vec<Option<f32>>)> {
    // A row lays its buttons out by side ([`row_of`]).
    if row_of(w).is_some() {
        return None;
    }
    tools_of(w).map(|(from, t)| {
        (
            from,
            t.iter()
                .map(|(icon, _, _, name)| {
                    (*icon == vergence_bar::ToolIcon::Label).then(|| vergence_bar::label_width(name))
                })
                .collect(),
        )
    })
}

impl Server {
    /// The id of a native window's own bar button at `index`, if it can be pressed.
    pub fn bar_tool_id(&self, w: &Win, index: usize) -> Option<u32> {
        tools_of(w).and_then(|(_, t)| t.get(index).filter(|(_, enabled, _, _)| *enabled).map(|(_, _, id, _)| *id))
    }
}

/// desktop.toml's `[app."<id>"] bar-style` for each app not ours that has
/// one (app settings milestone 1): id (lower case) to light.
pub fn app_bars() -> std::collections::HashMap<String, bool> {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let table = text.parse::<toml::Table>().unwrap_or_default();
    let mut out = std::collections::HashMap::new();
    if let Some(apps) = table.get("app").and_then(|a| a.as_table()) {
        for (id, t) in apps {
            match t.get("bar-style").and_then(|v| v.as_str()) {
                Some("light") => {
                    out.insert(id.to_lowercase(), true);
                }
                Some("dark") => {
                    out.insert(id.to_lowercase(), false);
                }
                _ => {}
            }
        }
    }
    out
}

/// Whether a window's ground color (0xRRGGBB) is light: its luminance above
/// the middle one.
fn page_light(c: u32) -> bool {
    let ch = |v: u32| {
        let c = (v & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c >> 16) + 0.7152 * ch(c >> 8) + 0.0722 * ch(c) > 0.18
}

/// A glass window's bar frost (a browser's: any page at all scrolls beneath
/// it), its strength and reach: a step heavier than the desktop's Frost
/// setting. Large type and pictures under the bar keep shapes the size of the
/// title's letters at the step that suits an app's own small text, which the
/// heavier one all but hides. With more of the window shown under the bars,
/// the reach is the Clear step's as every bar's, and only the strength is
/// raised, halfway to Heavy's.
fn glass_bar_frost(desktop: u32, show_more: bool) -> (f32, f32) {
    if show_more {
        let base = vergence_look::frost_strength(desktop) * 0.5;
        return ((base + vergence_look::frost_strength(2)) / 2.0, vergence_look::frost_radius(0));
    }
    let step = (desktop + 1).min(2);
    (vergence_look::frost_strength(step), vergence_look::frost_radius(step))
}

#[cfg(test)]
mod outline_tests {
    use super::{Logical, Rectangle, corners_covered};

    /// A line goes round a picture that is opaque at its corners, and round no other.
    #[test]
    fn a_line_needs_opaque_corners() {
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle::<i32, Logical>::new((x, y).into(), (w, h).into());
        let size = (100, 80).into();
        assert!(corners_covered(size, &[r(0, 0, 100, 80)]));
        assert!(corners_covered(size, &[r(0, 0, 100, 40), r(0, 40, 100, 40)]), "in two pieces");
        assert!(!corners_covered(size, &[]), "nothing said");
        // All but the corners, as a rounded frame says it.
        assert!(!corners_covered(size, &[r(12, 0, 76, 80), r(0, 12, 100, 56)]));
        assert!(!corners_covered(size, &[r(0, 0, 100, 79)]), "the bottom row left out");
    }
}

#[cfg(test)]
mod glass_bar_tests {
    use super::{Physical, Rectangle, inside_corners};

    /// The white under a glass window's regions never reaches past its round corners.
    #[test]
    fn white_stays_inside_round_corners() {
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        let body = r(0, 0, 100, 80);
        // A page filling the window below its toolbar: cut in at the bottom corners only.
        let pieces = inside_corners(r(0, 20, 100, 60), Some((body, false)), 10);
        assert_eq!(pieces, vec![r(0, 20, 100, 50), r(10, 70, 80, 10)]);
        // Round top corners too (drawn under its bar): cut in at both ends.
        let pieces = inside_corners(r(0, 0, 100, 80), Some((body, true)), 10);
        assert_eq!(pieces, vec![r(10, 0, 80, 10), r(0, 10, 100, 60), r(10, 70, 80, 10)]);
        // Maximized (square corners): whole.
        assert_eq!(inside_corners(r(0, 20, 100, 60), None, 10), vec![r(0, 20, 100, 60)]);
        // No piece covers a corner pixel.
        for p in inside_corners(r(0, 0, 100, 80), Some((body, true)), 10) {
            for (cx, cy) in [(0, 0), (99, 0), (0, 79), (99, 79)] {
                assert!(!p.contains((cx, cy)), "{p:?} covers corner ({cx}, {cy})");
            }
        }
    }

    #[test]
    fn a_glass_bar_is_a_step_heavier() {
        use vergence_look::{frost_radius, frost_strength};
        let at = |step| (frost_strength(step), frost_radius(step));
        assert_eq!(super::glass_bar_frost(0, false), at(1), "Clear: Standard");
        assert_eq!(super::glass_bar_frost(1, false), at(2), "Standard: Heavy");
        assert_eq!(super::glass_bar_frost(2, false), at(2), "Heavy stays Heavy");
        for step in 0..3 {
            let (strength, radius) = super::glass_bar_frost(step, true);
            assert!(strength > frost_strength(step) * 0.5, "more shown: still heavier than the desktop's");
            assert_eq!(radius, frost_radius(0));
        }
    }
}
