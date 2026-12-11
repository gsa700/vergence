//! The window drawn: each frame's scene (the bar we draw ourselves, the
//! panes, the lines between them, our own menu) and one terminal's cells,
//! selection, cursor and scrollbar. The window itself is in main.rs.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Instant;

use vergence_scene::{CELL_GLYPH, CELL_UNDERLINE, Cell as SceneCell, Color, Glyph, Point, Rect, Scene};
use vergence_text::{FaceId, Fonts};
use vergence_ui::Frame;
use vergence_ui::bar::{self, BAR_H, Layout};

use crate::grid::{Color as CellColor, CursorStyle, Underline};
use crate::palette::{Palette, readable_cached};
use crate::session::{NEWS_DRAW, Screen, Tab, lock};
use crate::settings::CursorShape;
use crate::{EDGE_TICK, Held, PAD, RIGHT_GUTTER, Terminal, scrollbar};

/// Text metrics, known once the fonts have been asked.
pub(crate) struct Metrics {
    regular: FaceId,
    bold: FaceId,
    /// Italic and bold italic (the regular and bold faces where the font has none).
    italic: FaceId,
    bold_italic: FaceId,
    /// The bar's font, if the machine has one.
    ui: Option<FaceId>,
    pub(crate) cell_w: f32,
    pub(crate) cell_h: f32,
    baseline: f32,
}

impl Terminal {
    pub(crate) fn on_scene(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        (self.width, self.height) = (frame.width, frame.height);
        // For measuring (VTERM_FRAMES=1): the count of frames every thirtieth, and
        // for a tab that was asked for, how many frames and how long it took to be drawn.
        if self.measuring {
            if frame.number % 30 == 0 {
                eprintln!("frame {}", frame.number);
            }
            if let Some((tab, after, when)) = self.asked.take() {
                eprintln!(
                    "tab {tab} asked after frame {after}, drawn in frame {}, {:.1} ms later",
                    frame.number,
                    when.elapsed().as_secs_f64() * 1000.0
                );
            }
            self.frame_now = frame.number;
        }
        let mut scene = Scene::new(frame.width, frame.height);
        // Room for as much as the last frame held, so the list is not grown step by step.
        scene.commands.reserve(self.last_commands);
        // The ground is the window's background; drawn again here only when
        // nothing is to show through it.
        if self.opacity >= 1.0 {
            scene.fill(Rect::new(0.0, 0.0, frame.width, frame.height), self.palette.bg);
        }
        // As large on this screen as on any (Frame::text): new cells when it changes.
        if (frame.text - self.text).abs() > 1e-4 {
            self.text = frame.text;
            self.metrics = None;
        }
        let size = vergence_look::text_size(self.settings.mono_size * self.zoom, self.text);
        if self.metrics.is_none() {
            // The settings' fonts, or the machine's own if it does not have them.
            let mono = &self.settings.mono_family;
            self.metrics =
                fonts.face(mono, 400, false).or_else(|| fonts.face("monospace", 400, false)).map(|regular| {
                    let bold =
                        fonts.face(mono, 700, false).or_else(|| fonts.face("monospace", 700, false)).unwrap_or(regular);
                    let italic =
                        fonts.face(mono, 400, true).or_else(|| fonts.face("monospace", 400, true)).unwrap_or(regular);
                    let bold_italic =
                        fonts.face(mono, 700, true).or_else(|| fonts.face("monospace", 700, true)).unwrap_or(bold);
                    let ui = fonts
                        .face(&self.settings.ui_family, 400, false)
                        .or_else(|| fonts.face("sans-serif", 400, false));
                    let m = fonts.metrics(regular, size);
                    let (face, glyph) = fonts.glyph(regular, 'M');
                    Metrics {
                        regular,
                        bold,
                        italic,
                        bold_italic,
                        ui,
                        cell_w: fonts.advance(face, glyph, size),
                        cell_h: (m.ascent + m.descent + m.line_gap).ceil(),
                        baseline: m.ascent.round(),
                    }
                });
        }
        let (panes, dividers) = self.areas();
        // A selection held past the top or bottom edge: the view moves a line at a time and
        // the selection's end goes with the edge row.
        let scroll_edge = self.edge.filter(|_| self.edge_tick.elapsed() >= EDGE_TICK);
        if scroll_edge.is_some() {
            self.edge_tick = Instant::now();
        }
        let p = &self.palette;
        let Some(mt) = &self.metrics else { return scene };
        let (cw, ch) = (mt.cell_w, mt.cell_h);
        // The grid that fits a room: the whole of it for a new tab, a pane's for its terminal.
        // Columns stop short of the scrollbar at the right edge, so text never
        // runs under it, always, so a terminal's width
        // does not change when its first line scrolls away.
        let fit = |w: f32, h: f32| {
            (
                (((w - PAD - RIGHT_GUTTER) / cw).floor().max(2.0) as usize).min(2000),
                (((h - 2.0 * PAD) / ch).floor().max(1.0) as usize).min(1000),
            )
        };
        // The server draws the bar on the native road: the room starts at the top
        // then, or below the strip we draw under its bar.
        self.own_bar = !frame.bar_by_server;
        self.bar_h = if frame.bar_by_server { frame.top } else { BAR_H };
        self.fits = fit(frame.width, frame.height - self.bar_h);
        // The tabs behind are fitted as well, whenever the window's or the cells'
        // size changes: a program in a tab nobody is looking at is told its real
        // size all the same (it was left at the size it started with until shown).
        // A cell in the monitor's pixels, for programs that ask (size reports, TIOCGWINSZ).
        self.px_scale = frame.scale;
        let cell_px = ((cw * frame.scale).round() as u16, (ch * frame.scale).round() as u16);
        let fitted = (frame.width, frame.height, cw, ch);
        if self.fitted != fitted {
            self.fitted = fitted;
            let room = self.room();
            for (_, tab) in self.tabs.iter().enumerate().filter(|(index, _)| *index != self.shown) {
                for (id, area) in tab.tree.layout(room).0 {
                    if let Some(session) = tab.session(id) {
                        let (cols, rows) = fit(area.w, area.h);
                        session.fit(&mut lock(&session.screen), cols, rows, cell_px);
                    }
                }
            }
        }

        if !frame.bar_by_server {
            let titles: Vec<String> = self.tabs.iter().map(Tab::label).collect();
            let alerts: Vec<bool> = self.tabs.iter().map(Tab::as_root).collect();
            let bells: Vec<bool> = self.tabs.iter().map(|t| t.bell).collect();
            let layout =
                Layout::new(frame.width, self.tabs.len(), self.shown, &self.settings.left, &self.settings.right);
            bar::draw(
                &mut scene,
                fonts,
                &layout,
                &bar::Look {
                    bar: vergence_look::bar_look(self.settings.light),
                    frosted: false,
                    focused: self.focused,
                    pane: p.bg,
                    pane_ink: p.fg,
                    font: mt.ui,
                    font_size: self.settings.ui_size,
                    titles: &titles,
                    alerts: &alerts,
                    edited: &[],
                    sounds: &[],
                    attention: &bells,
                    accent: p.accent,
                    grants: &[],
                    title: "",
                    shown: self.shown,
                    hover: self.hover,
                    dragged: None,
                    tools: &[],
                    tool_names: &[],
                    app_icon: None,
                    menu_open: false,
                    root: false,
                    brand: None,
                    lead: None,
                },
            );
        }

        let Some(tab) = self.tabs.get(self.shown) else { return scene };
        // Scene font numbers for the faces used in this frame.
        let mut numbers: HashMap<FaceId, u32> = HashMap::new();
        for (id, area) in &panes {
            let Some(session) = tab.session(*id) else { continue };
            let active = *id == tab.active;
            // What is drawn now is drawn: output after this asks for a frame again.
            session.news.fetch_and(!NEWS_DRAW, Ordering::SeqCst);
            let mut guard = lock(&session.screen);
            let s = &mut *guard;
            // The terminal's grid follows its room, and its program is told.
            let (cols, rows) = fit(area.w, area.h);
            session.fit(s, cols, rows, cell_px);
            if active && let Some((up, col)) = scroll_edge {
                s.scroll_by(if up { 1 } else { -1 });
                let row = s.top_line() + if up { 0 } else { s.grid.rows - 1 };
                s.drag_selection((col, row));
            }
            // A pane along the top of a window that draws under its bar fills the strip above it,
            // frosted glass or not: the server blurs that strip into the bar (the glass one kept
            // see-through, frost milestone 1), so the lines run up under every bar alike.
            let above = if !self.own_bar && area.y <= self.bar_h + 0.5 { self.bar_h } else { 0.0 };
            let look = PaneLook {
                palette: p,
                metrics: mt,
                size,
                keyboard: active && self.focused,
                thumb_held: active && matches!(self.held, Some(Held::Thumb(_))),
                bar_near: self.bar_near == Some(*id),
                above,
                cursor: self.cursor_shape,
                cursor_on: !self.blink || self.blink_on,
                text_blink_on: self.text_blink_on || self.reduced_motion,
                link: self.link.as_ref().filter(|(pane, _)| pane == id).map(|(_, l)| l),
                ctrl: self.ctrl,
            };
            self.text_blink_seen |= draw_pane(&mut scene, fonts, &mut numbers, s, *area, &look) && !self.reduced_motion;
        }
        // Suggestions as you type, by the cursor of the pane with the keys (suggest.rs).
        self.suggest.drawn = None;
        if let Some((id, area)) = panes.iter().find(|(id, _)| *id == tab.active)
            && let Some(session) = tab.session(*id)
        {
            let s = lock(&session.screen);
            let plugins = s.grid.shell_plugins.as_ref().is_some_and(|p| !p.is_empty());
            let on = self.focused && self.suggest_setting.unwrap_or(!plugins) && s.scroll == 0 && s.selection.is_none();
            let typed = if on { s.grid.typed_line().map(|(line, cursor, _)| (line, cursor)) } else { None };
            let (cx, cy) = (s.grid.cx, s.grid.cy);
            // The shell's folder, for file names: this machine's only.
            let folder = s
                .grid
                .folder
                .as_ref()
                .and_then(|(host, path)| crate::program::local_folder(host, path, &crate::program::hostname()))
                .map(std::path::PathBuf::from);
            drop(s);
            let waker = self.waker.clone();
            self.suggest.follow(typed, folder.as_deref(), move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
            if self.suggest.visible() {
                let at = (area.x + PAD + cx as f32 * cw, area.y + PAD + cy as f32 * ch);
                self.suggest.drawn = Some(draw_suggestions(&mut scene, fonts, &self.suggest, p, mt, size, at, *area));
            }
        }
        // The lines between panes, the toolkit's line and grip in the
        // terminal's colors; the one held, in the accent.
        for d in &dividers {
            let held = matches!(&self.held, Some(Held::Divider(path)) if *path == d.path);
            let (line, grip) = if held {
                (p.accent, p.accent)
            } else {
                (Color::rgba(p.fg.r, p.fg.g, p.fg.b, 56), Color::rgba(p.fg.r, p.fg.g, p.fg.b, 70))
            };
            vergence_widgets::divider::draw(&mut scene, d.place(), d.axis.toolkit(), line, grip);
        }
        if let Some(menu) = &self.menu {
            menu.draw(
                &mut scene,
                fonts,
                mt.ui,
                vergence_look::text_size(self.settings.ui_size, self.text),
                p.accent,
                self.menu_hover,
            );
        }
        // An agent typing in the tab in front: its mark at the top right,
        // a click on which stops it (agent.rs).
        self.agents.mark = None;
        if let Some((tab, agent)) = self.agent_typing_in_front()
            && let Some((_, area)) = panes.first()
        {
            let size = vergence_look::text_size(self.settings.ui_size, self.text);
            let words = format!("{agent} is typing \u{b7} stop");
            let w = fonts.layout(mt.ui.unwrap_or(mt.regular), size, &words).1 + 20.0;
            let h = (size * 1.8).round();
            let r = vergence_scene::Rect::new(area.x + area.w - w - 12.0, area.y + 8.0, w, h);
            scene.fill_rounded(r, h / 2.0, Color::rgba(p.accent.r, p.accent.g, p.accent.b, 235));
            vergence_render::text(
                &mut scene,
                fonts,
                mt.ui.unwrap_or(mt.regular),
                size,
                Color::rgb(255, 255, 255),
                vergence_scene::Point::new(r.x + 10.0, (r.y + h / 2.0 + size * 0.35).round()),
                &words,
            );
            self.agents.mark = Some((r, tab));
        }
        self.last_commands = scene.commands.len();
        // Blinking text on the screen: the window is woken to set its timer.
        if self.text_blink_seen
            && !self.text_blink_set
            && let Some(w) = &self.waker
        {
            w.wake();
        }
        scene
    }
}

/// A color a share of the way from `a` to `b`.
fn mix(a: Color, b: Color, share: f32) -> Color {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * share).round() as u8;
    Color::rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// The suggestion popup: under the cursor's cell, its left edge at the word
/// being typed, above the cursor where there's no room below; each row an
/// option's spellings, its argument dim, and what it does dimmer; under the
/// rows, a dim line saying which keys take them (the popup's keys are held
/// with Alt, which nothing else would tell). Returns where its rows are, for
/// clicks: (left, top, row height, width).
#[allow(clippy::too_many_arguments)]
fn draw_suggestions(
    scene: &mut Scene,
    fonts: &mut Fonts,
    sg: &crate::suggest::Suggest,
    p: &Palette,
    mt: &Metrics,
    size: f32,
    cursor: (f32, f32),
    area: Rect,
) -> (f32, f32, f32, f32) {
    let (cw, ch) = (mt.cell_w, mt.cell_h);
    let rows: Vec<&crate::suggest::Item> = sg.items.iter().skip(sg.first).take(crate::suggest::ROWS).collect();
    let row_h = (ch * 1.3).round();
    let pad = (cw * 0.8).round();
    // Columns in cells (the terminal's font is monospaced): the label and its
    // argument, then what it does, cut to fit.
    let label_of =
        |i: &crate::suggest::Item| if i.arg.is_empty() { i.label.clone() } else { format!("{} {}", i.label, i.arg) };
    let label_cells = rows.iter().map(|i| label_of(i).chars().count()).max().unwrap_or(0).min(40);
    let most = (((area.w - 2.0 * PAD) / cw).floor() as usize).saturating_sub(4).max(20);
    let about_cells = rows
        .iter()
        .map(|i| i.about.chars().count())
        .max()
        .unwrap_or(0)
        .min(most.saturating_sub(label_cells + 3))
        .min(60);
    let hint = "Alt+Enter to use \u{b7} Alt+\u{2191}\u{2193} to choose";
    let cells = (label_cells + if about_cells > 0 { 3 + about_cells } else { 0 }).max(hint.chars().count());
    let w = cells as f32 * cw + 2.0 * pad;
    let h = (rows.len() + 1) as f32 * row_h + pad;
    let typed = sg.context.as_ref().map(|c| c.word.chars().count()).unwrap_or(0);
    let x = (cursor.0 - typed as f32 * cw - pad).clamp(area.x, (area.x + area.w - w).max(area.x));
    let below = cursor.1 + ch + 2.0;
    let y = if below + h <= area.y + area.h { below } else { (cursor.1 - h - 2.0).max(area.y) };
    let ground = mix(p.bg, p.fg, 0.08);
    scene.fill_rounded(Rect::new(x, y, w, h), 6.0, ground);
    scene.stroke(Rect::new(x, y, w, h), 6.0, 1.0, Color::rgba(p.fg.r, p.fg.g, p.fg.b, 60));
    let dim = mix(ground, p.fg, 0.55);
    let top = y + pad / 2.0;
    for (n, item) in rows.iter().enumerate() {
        let ry = top + n as f32 * row_h;
        if sg.first + n == sg.chosen {
            scene.fill_rounded(
                Rect::new(x + 3.0, ry, w - 6.0, row_h),
                4.0,
                Color::rgba(p.accent.r, p.accent.g, p.accent.b, 90),
            );
        }
        let base = (ry + (row_h - ch) / 2.0 + mt.baseline).round();
        let cut = |t: &str, n: usize| {
            if t.chars().count() > n {
                format!("{}…", t.chars().take(n.saturating_sub(1)).collect::<String>())
            } else {
                t.to_string()
            }
        };
        let label = cut(&item.label, label_cells);
        vergence_render::text(scene, fonts, mt.regular, size, p.fg, Point::new(x + pad, base), &label);
        if !item.arg.is_empty() && label.chars().count() < label_cells {
            let ax = x + pad + (label.chars().count() + 1) as f32 * cw;
            let arg = cut(&item.arg, label_cells - label.chars().count() - 1);
            vergence_render::text(scene, fonts, mt.italic, size, dim, Point::new(ax, base), &arg);
        }
        if about_cells > 0 {
            let ax = x + pad + (label_cells + 3) as f32 * cw;
            vergence_render::text(
                scene,
                fonts,
                mt.regular,
                size,
                dim,
                Point::new(ax, base),
                &cut(&item.about, about_cells),
            );
        }
    }
    // The keys, at the foot, smaller and dimmer than the rows.
    let hy = top + rows.len() as f32 * row_h;
    scene.fill(Rect::new(x + pad / 2.0, hy, w - pad, 1.0), Color::rgba(p.fg.r, p.fg.g, p.fg.b, 30));
    let hint_dim = mix(ground, p.fg, 0.42);
    let hbase = (hy + (row_h - ch) / 2.0 + mt.baseline).round();
    vergence_render::text(scene, fonts, mt.regular, (size * 0.9).round(), hint_dim, Point::new(x + pad, hbase), hint);
    (x, top, row_h, w)
}

/// The scene's number for a face, given once in a frame.
fn font_number(scene: &mut Scene, fonts: &Fonts, numbers: &mut HashMap<FaceId, u32>, face: FaceId) -> u32 {
    *numbers.entry(face).or_insert_with(|| {
        let n = fonts.name(face);
        scene.font(&n.family, n.weight, n.italic)
    })
}

/// How a pane is drawn.
struct PaneLook<'a> {
    palette: &'a Palette,
    metrics: &'a Metrics,
    size: f32,
    /// The keys go to this pane, and the window has the keyboard.
    keyboard: bool,
    /// The scrollbar's thumb is held.
    thumb_held: bool,
    /// The pointer is over this pane's scroll bar: drawn wide.
    bar_near: bool,
    /// How much room above the pane lies under the window's bar: filled with
    /// the lines before the top row (none on the alternate screen).
    above: f32,
    /// The cursor's shape, and whether it shows now (it blinks).
    cursor: CursorShape,
    cursor_on: bool,
    /// Blinking text shows now (always, under Reduce motion).
    text_blink_on: bool,
    /// The link under the pointer in this pane, and whether Ctrl is held
    /// (Ctrl+click opens it).
    link: Option<&'a crate::links::Link>,
    ctrl: bool,
}

/// A line drawn over a run of cells: an underline that is not the plain
/// one in the text's color, a strikethrough, an overline. The renderer
/// draws only the plain underline; these are drawn as shapes.
#[derive(Clone, Copy, PartialEq)]
enum Line {
    Under(Underline),
    Strike,
    Over,
}

/// Draws one terminal in its room.
fn draw_pane(
    scene: &mut Scene,
    fonts: &mut Fonts,
    numbers: &mut HashMap<FaceId, u32>,
    s: &Screen,
    area: Rect,
    look: &PaneLook,
) -> bool {
    let (p, mt, size) = (look.palette, look.metrics, look.size);
    let (cw, ch) = (mt.cell_w, mt.cell_h);
    let (left, first) = (area.x + PAD, area.y + PAD);
    let (selection, top_line) = (s.selection, s.top_line());
    // The font and glyph of each plain character, regular and bold, found once
    // a frame: a screen of text asks for the same hundred some thousands of times.
    let mut plain: [[Option<(u32, u32)>; 128]; 4] = [[None; 128]; 4];
    // A cell's whole text, when it may be an emoji.
    let mut cluster = String::new();
    // Lines drawn as shapes after the cells: row, first and last column, what, color.
    let mut lines: Vec<(usize, usize, usize, Line, Color)> = Vec::new();
    let mut blinking = false;
    // Under the window's bar, above the top row: the lines before it, as many
    // as reach into the strip (look milestone 1). The alternate screen has none.
    let extra =
        if s.grid.alt || look.above <= 0.0 { 0 } else { (((look.above + PAD) / ch).ceil() as usize).min(top_line) };
    scene.push_clip(area, 0.0);
    // The screen is one grid of cells ([`vergence_scene::Command::Cells`]): each
    // cell its ground (none where it is the terminal's own), its ink, its glyph.
    let columns = s.grid.cols;
    let mut cells: Vec<SceneCell> = Vec::with_capacity(columns * (s.grid.rows + extra));
    // Combining marks are few, and drawn over the grid as glyph runs of their own.
    let mut marks: Vec<(usize, u32, Color, Point, Glyph)> = Vec::new();
    let mut floor_memo = ((p.fg, p.fg), p.fg);
    let floor_bits = p.floor.to_bits();
    for r in 0..s.grid.rows + extra {
        let line = if r < extra { s.grid.abs_line(top_line - (extra - r)).unwrap_or(&[]) } else { s.shown(r - extra) };
        let top = first + (r as f32 - extra as f32) * ch;
        for (col, cell) in line.iter().take(columns).enumerate() {
            let st = cell.style;
            let (mut ink, mut ground) = (p.resolve(st.fg, p.fg, st.bold), p.resolve(st.bg, p.bg, false));
            if st.inverse {
                // The text takes the ground's color as it is, not its bright form.
                (ink, ground) = (ground, ink);
            }
            // The palette's floor (light ones): runs of one color pair are the
            // rule, so the last pair's answer is kept.
            if p.floor > 0.0 {
                if floor_memo.0 != (ink, ground) {
                    floor_memo = ((ink, ground), readable_cached(ink, ground, p.floor, floor_bits));
                }
                ink = floor_memo.1;
            }
            if st.dim {
                ink.a = 153;
            }
            // The plain underline in the text's color is the renderer's; any
            // other is drawn as a shape, with strikethrough and overline.
            let plain_line = st.underline == Underline::Single && st.underline_color == CellColor::Default;
            let mut out = SceneCell {
                ground: if ground == p.bg { Color::rgba(0, 0, 0, 0) } else { ground },
                ink,
                glyph: 0,
                font: 0,
                flags: if plain_line { CELL_UNDERLINE } else { 0 },
            };
            let mut add_line = |what: Line, color: Color| match lines.last_mut() {
                Some(last) if last.0 == r && last.2 + 1 == col && last.3 == what && last.4 == color => last.2 = col,
                _ => lines.push((r, col, col, what, color)),
            };
            if st.underline != Underline::None && !plain_line {
                let color = match st.underline_color {
                    CellColor::Default => ink,
                    c => p.resolve(c, ink, false),
                };
                add_line(Line::Under(st.underline), color);
            }
            if st.strike {
                add_line(Line::Strike, ink);
            }
            if st.overline {
                add_line(Line::Over, ink);
            }
            blinking |= st.blink;
            let hidden = st.conceal || (st.blink && !look.text_blink_on);
            // An emoji (in color, its whole cluster one glyph): the emoji font's.
            let more = s.grid.more(cell);
            let emoji = (!more.is_empty() || !cell.c.is_ascii()) && {
                cluster.clear();
                s.grid.push_cell(cell, &mut cluster);
                vergence_text::unicode::shown_as_emoji(&cluster)
            };
            if emoji && cell.width != 0 && !hidden {
                let variant = st.bold as usize | (st.italic as usize) << 1;
                let own = [mt.regular, mt.bold, mt.italic, mt.bold_italic][variant];
                let (face, glyph) = fonts.emoji(own, &cluster);
                let font = font_number(scene, fonts, numbers, face);
                (out.glyph, out.font, out.flags) = (glyph, font as u16, out.flags | CELL_GLYPH);
            } else if cell.width != 0 && cell.c != ' ' && !hidden {
                let variant = st.bold as usize | (st.italic as usize) << 1;
                let own = [mt.regular, mt.bold, mt.italic, mt.bold_italic][variant];
                let (font, glyph) = match plain[variant].get_mut(cell.c as usize) {
                    Some(Some(known)) => *known,
                    slot => {
                        let (face, glyph) = fonts.glyph(own, cell.c);
                        let found = (font_number(scene, fonts, numbers, face), glyph);
                        if let Some(slot) = slot {
                            *slot = Some(found);
                        }
                        found
                    }
                };
                (out.glyph, out.font, out.flags) = (glyph, font as u16, out.flags | CELL_GLYPH);
                // Fonts make marks one of two ways: with no advance, drawn back over
                // what came before the pen (so the pen goes after the character), or as
                // wide as a cell, drawn in place (so it goes where the character's did).
                for mark in more.chars().filter(|m| vergence_text::unicode::mark(*m)) {
                    let (face, glyph) = fonts.glyph(own, mark);
                    let font = font_number(scene, fonts, numbers, face);
                    let after = fonts.advance(face, glyph, size) < cw * 0.5;
                    marks.push((
                        r,
                        font,
                        ink,
                        Point::new(left, top + mt.baseline),
                        Glyph {
                            id: glyph,
                            x: (col + if after { cell.width.max(1) as usize } else { 0 }) as f32 * cw,
                            y: 0.0,
                        },
                    ));
                }
            }
            cells.push(out);
        }
        // A line shorter than the screen is wide (kept from a narrower one) ends in nothing.
        cells.resize((r + 1) * columns, SceneCell::default());
    }
    // The lines before the top row only in the strip under the bar, cut at
    // its edge: none of them shows in the pane's own room.
    let below = cells.split_off(extra * columns);
    if extra > 0 {
        scene.pop_clip();
        scene.push_clip(Rect::new(area.x, area.y - look.above, area.w, look.above), 0.0);
        scene.cells(Point::new(left, first - extra as f32 * ch), cw, ch, mt.baseline, size, columns as u32, cells);
        for (_, font, ink, origin, glyph) in marks.iter().filter(|m| m.0 < extra) {
            scene.glyphs(*font, size, *ink, *origin, vec![*glyph]);
        }
        scene.pop_clip();
        scene.push_clip(area, 0.0);
    }
    scene.cells(Point::new(left, first), cw, ch, mt.baseline, size, columns as u32, below);
    for (_, font, ink, origin, glyph) in marks.into_iter().filter(|m| m.0 >= extra) {
        scene.glyphs(font, size, ink, origin, vec![glyph]);
    }
    // The lines drawn as shapes, a point thick, in each run's color.
    for (r, a, b, what, color) in lines {
        if r < extra {
            continue;
        }
        let top = first + (r - extra) as f32 * ch;
        let (x0, x1) = (left + a as f32 * cw, left + (b + 1) as f32 * cw);
        // A piece cut to nothing at a run's end is left out: the server
        // refuses a scene with an empty or backward rectangle.
        let mut bar = |y: f32, from: f32, to: f32| {
            if to > from {
                scene.fill(Rect::new(from, top + y, to - from, 1.0), color);
            }
        };
        match what {
            Line::Strike => bar((mt.baseline * 0.68).round(), x0, x1),
            Line::Over => bar(0.0, x0, x1),
            Line::Under(Underline::Double) => {
                bar(ch - 3.0, x0, x1);
                bar(ch - 1.0, x0, x1);
            }
            Line::Under(Underline::Dotted) => {
                // A dot every two points, counted from the pane's edge so runs line up.
                let mut x = left + ((x0 - left) / 2.0).ceil() * 2.0;
                while x < x1 {
                    bar(ch - 2.0, x, (x + 1.0).min(x1));
                    x += 2.0;
                }
            }
            Line::Under(Underline::Dashed) => {
                let mut x = left + ((x0 - left) / 6.0).floor() * 6.0;
                while x < x1 {
                    bar(ch - 2.0, x.max(x0), (x + 4.0).min(x1));
                    x += 6.0;
                }
            }
            Line::Under(Underline::Curly) => {
                // A wave a cell wide, as steps a point long.
                let mut x = x0;
                while x < x1 {
                    let phase = (x - left) / cw * std::f32::consts::TAU;
                    bar(ch - 2.5 + 1.25 * phase.sin(), x, (x + 1.0).min(x1));
                    x += 1.0;
                }
            }
            Line::Under(_) => bar(ch - 2.0, x0, x1),
        }
    }
    // The link under the pointer: underlined in the accent, solid while
    // Ctrl is held (a click opens it), dotted for a marked link before that.
    // A marked link's address is shown at the foot of the pane, since its
    // text may say something else.
    if let Some(link) = look.link {
        for &(line, a, b) in &link.spans {
            let Some(r) = line.checked_sub(top_line).filter(|r| *r < s.grid.rows) else { continue };
            let top = first + r as f32 * ch;
            let (x0, x1) = (left + a as f32 * cw, left + (b + 1) as f32 * cw);
            if look.ctrl {
                scene.fill(Rect::new(x0, top + ch - 2.0, x1 - x0, 1.0), p.accent);
            } else {
                let mut x = left + ((x0 - left) / 2.0).ceil() * 2.0;
                while x < x1 {
                    scene.fill(Rect::new(x, top + ch - 2.0, (x + 1.0).min(x1) - x, 1.0), p.accent);
                    x += 2.0;
                }
            }
        }
        if link.marked {
            let words: String = link.url.chars().take(160).collect();
            let width = (words.chars().count() as f32 * cw + 16.0).min(area.w - 2.0 * PAD);
            let at = Rect::new(area.x + PAD, area.y + area.h - ch - 8.0 - PAD, width, ch + 4.0);
            scene.fill_rounded(at, bar::RADIUS, Color::rgba(p.accent.r, p.accent.g, p.accent.b, 235));
            let font = font_number(scene, fonts, numbers, mt.regular);
            scene.push_clip(at, bar::RADIUS);
            let glyphs = words
                .chars()
                .enumerate()
                .map(|(i, c)| Glyph { id: fonts.glyph(mt.regular, c).1, x: i as f32 * cw, y: 0.0 })
                .collect();
            scene.glyphs(font, size, p.bg, Point::new(at.x + 8.0, at.y + 2.0 + mt.baseline), glyphs);
            scene.pop_clip();
        }
    }
    // What is selected, tinted over its text.
    for r in 0..s.grid.rows {
        if let Some((a, b)) = selection.and_then(|sel| sel.span(top_line + r, s.grid.cols)) {
            scene.fill(
                Rect::new(left + a as f32 * cw, first + r as f32 * ch, (b + 1 - a) as f32 * cw, ch),
                Color::rgba(p.accent.r, p.accent.g, p.accent.b, 89),
            );
        }
    }
    // The cursor: a block where the keys go, an outline elsewhere. It moves down with the
    // screen while scrolled back, out of sight past the bottom.
    // While a program holds the screen (synchronized output), where it was.
    let (cx, cy, cursor_visible) =
        if s.scroll == 0 { s.grid.view_cursor() } else { (s.grid.cx, s.grid.cy, s.grid.cursor_visible) };
    let cursor_row = cy + s.scroll;
    if cursor_visible && cursor_row < s.grid.rows {
        let at = Rect::new(left + cx as f32 * cw, first + cursor_row as f32 * ch, cw, ch);
        // Its shape as the settings say, or as the program asked (DECSCUSR): a
        // block, a bar before the cell, a line under it. A steady one asked for
        // never blinks; a blinking one blinks where the setting lets it.
        let (kind, on) = match s.grid.cursor_style {
            Some((style, blinks)) => (
                match style {
                    CursorStyle::Block => CursorShape::Block,
                    CursorStyle::Underline => CursorShape::Underline,
                    CursorStyle::Bar => CursorShape::Bar,
                },
                !blinks || look.cursor_on,
            ),
            None => (look.cursor, look.cursor_on),
        };
        let shape = match kind {
            CursorShape::Block => at,
            CursorShape::Bar => Rect::new(at.x, at.y, 2.0, at.h),
            CursorShape::Underline => Rect::new(at.x, at.y + at.h - 2.0, at.w, 2.0),
        };
        if look.keyboard {
            if on {
                scene.fill(
                    shape,
                    Color::rgba(p.accent.r, p.accent.g, p.accent.b, if kind == CursorShape::Block { 178 } else { 230 }),
                );
            }
        } else if kind == CursorShape::Block {
            scene.stroke(at, 0.0, 1.0, p.accent);
        } else {
            scene.fill(shape, Color::rgba(p.accent.r, p.accent.g, p.accent.b, 140));
        }
    }
    // The scrollbar: faint at the live screen, clearer while scrolled back or held.
    if let Some(mut bar) = s.scrollbar(area) {
        // Under the pointer or held, wider (toward the text) and easier to catch.
        if look.thumb_held || look.bar_near {
            let grow = scrollbar::WIDE - scrollbar::WIDTH;
            for r in [&mut bar.track, &mut bar.thumb] {
                r.x -= grow;
                r.w += grow;
            }
        }
        // Its ends: the window's one radius, as far as a bar this narrow can take it.
        let radius = vergence_look::RADIUS.min(bar.thumb.w / 2.0);
        scene.fill_rounded(bar.track, radius, Color::rgba(p.fg.r, p.fg.g, p.fg.b, 15));
        let alpha = if look.thumb_held {
            166
        } else if s.scroll > 0 {
            128
        } else {
            64
        };
        scene.fill_rounded(bar.thumb, radius, Color::rgba(p.fg.r, p.fg.g, p.fg.b, alpha));
    }
    // Scrolled back: how far, in the top right corner (left of the scrollbar).
    if s.scroll > 0 {
        let label = if s.scroll == 1 { "1 line back".to_string() } else { format!("{} lines back", s.scroll) };
        let width = label.chars().count() as f32 * cw + 16.0;
        let at = Rect::new(area.x + area.w - width - PAD - scrollbar::GRAB, first, width, ch + 4.0);
        scene.fill_rounded(at, bar::RADIUS, Color::rgba(p.accent.r, p.accent.g, p.accent.b, 235));
        let font = font_number(scene, fonts, numbers, mt.regular);
        let glyphs = label
            .chars()
            .enumerate()
            .map(|(i, c)| Glyph { id: fonts.glyph(mt.regular, c).1, x: i as f32 * cw, y: 0.0 })
            .collect();
        scene.glyphs(font, size, p.bg, Point::new(at.x + 8.0, at.y + 2.0 + mt.baseline), glyphs);
    }
    scene.pop_clip();
    blinking
}
