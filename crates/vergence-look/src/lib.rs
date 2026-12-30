//! The look of the desktop's own drawing, in one place, so it is consistent throughout.
//!
//! See look milestone 1. The server draws title bars and borders; the toolkit draws
//! window bars, tabs, buttons, menus and scrollbars. They are to look like one thing, so the
//! numbers both draw with live here, and neither keeps a copy: a change here changes both.
//! Lengths are in reference units (points at 96 to the inch, whitepaper Contract 1); colors are
//! sRGB. Used by vergence-server, vergence-bar, vergence-ui, vergence-widgets, vergence-shell
//! and the apps that draw on their own (the terminal, the calculator, the settings app). No
//! dependencies.
//!
//! Bars and borders come in a dark and a light style ([`BarLook`]); the rest are the defaults of
//! a dark desktop so far. What the user's settings choose (the accent, light or dark, contrast)
//! is applied by whoever draws; this crate knows nothing of settings.
//!
//! Start reading: [`BarLook`], then [`Palette`] and [`ShelfLook`].
//!
//! Rule: a size or color the server and the toolkit both draw is defined here once; never copy
//! it into either.

pub mod palette;

/// A color, sRGB, opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// A color written as hex ("#1D1D1F" or "1D1D1F"); black if it is not one.
    pub fn hex(s: &str) -> Rgb {
        let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
        Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    /// Red, green, blue and an opaque alpha, each from 0 to 1.
    pub const fn floats(self) -> [f32; 4] {
        [self.0 as f32 / 255.0, self.1 as f32 / 255.0, self.2 as f32 / 255.0, 1.0]
    }

    /// Red, green and blue, each from 0 to 1.
    pub const fn floats3(self) -> [f32; 3] {
        [self.0 as f32 / 255.0, self.1 as f32 / 255.0, self.2 as f32 / 255.0]
    }
}

/// **The one corner radius**: of a button's shape, a tab's top corners, a
/// label, a scrollbar's ends as far as its width
/// allows, and a window's own corners when the server rounds them.
pub const RADIUS: f32 = 5.0;

/// How far one notch of a mouse wheel moves what is under it, in points, at
/// the three lines a notch that Settings > Mouse starts from: about three
/// lines of text. The toolkit's scroll areas and Navigate's pages both.
pub const WHEEL_NOTCH: f32 = 60.0;

/// A text size on a screen with text factor `factor` (the server's
/// `Configure::text`): larger or smaller by it, to half a unit.
pub fn text_size(size: f32, factor: f32) -> f32 {
    if !(factor.is_finite() && factor > 0.0) {
        return size;
    }
    ((size * factor * 2.0).round() / 2.0).max(1.0)
}

/// **Menus** (the mock-up's black rounded design, a standard for every
/// right-click menu, light where the look is light; menus milestone 1): the server's
/// (the desktop's, the dock's, a title bar's, an app's own) and the
/// toolkit's in a window (a field's, a choice's list) alike. Their colors
/// are [`ShelfLook`]'s `menu`, `edge`, `separator`, `hover` and inks. The
/// panel's corners, a line's (its highlight), the room inside the panel, a
/// line's height, a separator's height and how far its rule stays from the
/// sides, and the text size.
pub const MENU_RADIUS: f32 = 10.0;
pub const MENU_ROW_RADIUS: f32 = 6.0;
pub const MENU_PAD: f32 = 6.0;
/// A program's menu panel's width (the app menu, right-click menus): a
/// program lines a menu up with a button's right edge by it.
pub const MENU_W: f32 = 280.0;
pub const MENU_ROW: f32 = 28.0;
pub const MENU_SEP: f32 = 9.0;
pub const MENU_SEP_INSET: f32 = 8.0;
pub const MENU_TEXT: f32 = 13.5;

/// The height of the title bar the server draws over a window that has none.
pub const TITLE_H: f32 = 24.0;
/// The height of the bar a toolkit window draws for itself (room for tabs),
/// and of the tabs and buttons that stand on its bottom edge.
pub const BAR_H: f32 = 36.0;
pub const BAR_ITEM_H: f32 = 30.0;
/// The border line around a window, and the band around it that resizes.
pub const EDGE: f32 = 1.0;
pub const RESIZE_BAND: f32 = 6.0;

/// The scroll bar's numbers, shared by the toolkit's part
/// (vergence_widgets::scrollbar) and what the server draws itself (the app
/// menu's panels), so the two can't drift apart: its width at rest and once
/// the pointer has come for it, how near its edge the pointer has come for
/// it, the shortest thumb, the gap to the edge, and how long the pointer
/// stays before it widens, in milliseconds.
pub const SCROLL_BAR_W: f32 = 6.0;
pub const SCROLL_BAR_WIDE: f32 = 11.0;
pub const SCROLL_BAR_NEAR: f32 = 18.0;
pub const SCROLL_BAR_MIN_THUMB: f32 = 24.0;
pub const SCROLL_BAR_INSET: f32 = 2.0;
pub const SCROLL_BAR_SETTLE_MS: u64 = 120;

/// How long a bar its window asked to hide (bus v66) stays after the pointer
/// has left its strip or its menu has closed, in milliseconds: long enough
/// that a pointer passing out and back in, or across to a menu, never sees it
/// flicker away.
pub const BAR_HIDE_MS: u64 = 600;

/// How long the pointer rests at the very top of the screen before a bar that
/// comes only there does (a whole-screen window that does not draw under its
/// bar), in milliseconds: a pointer thrown to the top for something the window
/// itself shows there has pressed it by then.
pub const BAR_EDGE_MS: u64 = 350;

/// Everything a window's bar and border are drawn with, in one style: its
/// ground, what is written and drawn on it, the tab in front when the
/// program gives no page color of its own, the border line, and the shapes
/// on it (a tab behind, a button, +), each for the window that has the
/// keyboard and for the others. Look milestone 1, step 2: the
/// server's bars follow Settings > Appearance > Style; until then they were
/// dark only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarLook {
    pub ground: Rgb,
    pub ground_off: Rgb,
    pub ink: Rgb,
    pub ink_off: Rgb,
    pub front: Rgb,
    pub front_off: Rgb,
    pub edge: Rgb,
    pub edge_off: Rgb,
    /// The color shapes are laid in, and how much of it (of 255): a
    /// window button at rest (only while its window has the keyboard: the
    /// buttons of the others are their marks alone), a tab behind or +, and
    /// anything under the pointer.
    pub shape: Rgb,
    pub shape_rest: u8,
    pub tab_rest: u8,
    pub shape_hover: u8,
    /// A tab whose program runs as the superuser (its title white on it),
    /// and the bar's ground while such a tab is in front, focused or not.
    pub alert: Rgb,
    pub alert_ground: Rgb,
    pub alert_ground_off: Rgb,
    /// A tab with edits not saved: a stripe along its top, and a tint on
    /// it when it is not the one in front (editor milestone 1).
    pub edited: Rgb,
}

/// The dark style (the desktop's first look), and the light one. Their
/// contrast is a test (below): titles 4.5:1 on everything they stand on
/// while the window has the keyboard, 3:1 when it has not (WCAG excuses
/// inactive controls; these stay readable).
pub const BAR_DARK: BarLook = BarLook {
    // Plain grays: the window with the keyboard the lighter, the others a
    // step toward black, as the light style's others go toward white.
    ground: Rgb(56, 56, 56),
    ground_off: Rgb(40, 40, 40),
    ink: Rgb(235, 235, 235),
    ink_off: Rgb(172, 172, 172),
    front: Rgb(100, 100, 100),
    front_off: Rgb(60, 60, 60),
    edge: Rgb(118, 118, 118),
    edge_off: Rgb(70, 70, 70),
    shape: Rgb(255, 255, 255),
    shape_rest: 20,
    tab_rest: 26,
    shape_hover: 41,
    alert: Rgb(128, 26, 26),
    alert_ground: Rgb(56, 12, 14),
    alert_ground_off: Rgb(60, 32, 34),
    edited: Rgb(232, 168, 56),
};

/// The light bar's grounds a shade darker (228 and 240 before) so a white bar
/// does not wash out the tabs: the white tab in front stands out at about
/// 1.35:1, the focused bar still darker than the others.
pub const BAR_LIGHT: BarLook = BarLook {
    ground: Rgb(216, 219, 226),
    ground_off: Rgb(230, 230, 232),
    ink: Rgb(29, 29, 31),
    // 112 before the shade: a little darker, to read on the darker steps.
    ink_off: Rgb(96, 96, 100),
    front: Rgb(250, 250, 251),
    front_off: Rgb(232, 232, 233),
    edge: Rgb(170, 174, 184),
    edge_off: Rgb(205, 205, 208),
    shape: Rgb(0, 0, 0),
    shape_rest: 16,
    tab_rest: 22,
    shape_hover: 30,
    alert: Rgb(148, 30, 28),
    alert_ground: Rgb(244, 212, 208),
    alert_ground_off: Rgb(246, 234, 232),
    edited: Rgb(214, 140, 20),
};

/// The bar look for light or dark.
pub const fn bar_look(light: bool) -> &'static BarLook {
    if light { &BAR_LIGHT } else { &BAR_DARK }
}

/// Settings > Appearance > Title bar shade: steps lighter
/// (below 0) or darker (above), desktop.toml `[appearance] bar-shade`. Each
/// step lays black (or white) at SHADE_STEP of 255 on the bar's grounds; the
/// tabs behind and the shapes follow, being laid on the ground, and the tab
/// in front and the titles stay. The range is what keeps every title at the
/// bar's contrast rule (the test below): one step lighter (the light bar
/// only) to three darker.
pub const BAR_SHADE_MIN: i32 = -1;
pub const BAR_SHADE_MAX: i32 = 3;
const SHADE_STEP: i32 = 7;

/// The bar look for light or dark at a shade step.
pub fn bar_look_shaded(light: bool, shade: i32) -> BarLook {
    let mut l = *bar_look(light);
    // The dark bar goes no lighter: a step lighter leaves an unfocused title
    // under the pointer below 3:1.
    let s = shade.clamp(if light { BAR_SHADE_MIN } else { 0 }, BAR_SHADE_MAX);
    if s != 0 {
        let (toward, a) = if s > 0 { (Rgb(0, 0, 0), s * SHADE_STEP) } else { (Rgb(255, 255, 255), -s * SHADE_STEP) };
        let a = a as u8;
        l.ground = over(l.ground, toward, a);
        l.ground_off = over(l.ground_off, toward, a);
        l.alert_ground = over(l.alert_ground, toward, a);
        l.alert_ground_off = over(l.alert_ground_off, toward, a);
    }
    l
}

/// The bar look on a color of the person's own (Settings > Appearance >
/// Title bar color, desktop.toml `[appearance] bar-color`), at a shade step.
/// The style under it is the one whose ink reads on the color: a dark
/// color takes the dark style's light titles and shapes, a light one the
/// light style's. The bars' contrast rule holds whatever is chosen: a color
/// its titles would not read on (the middle tones) is taken darker, or
/// lighter, step by step until they do, so the bar is the nearest readable
/// color to the one asked for. The bar of a window without the keyboard is
/// the same color drawn halfway back to gray; the tab in front a step toward
/// white; the alarm colors stay the style's.
pub fn bar_look_colored(color: Rgb, shade: i32) -> BarLook {
    let light = ink_on(color) == BAR_LIGHT.ink;
    let mut l = *bar_look(light);
    let s = shade.clamp(if light { BAR_SHADE_MIN } else { 0 }, BAR_SHADE_MAX);
    let mut ground = match s {
        0 => color,
        s if s > 0 => over(color, Rgb(0, 0, 0), (s * SHADE_STEP) as u8),
        s => over(color, Rgb(255, 255, 255), (-s * SHADE_STEP) as u8),
    };
    // Toward the style's own end until the titles read on the ground, on a
    // tab behind and under the pointer (the rule's 4.5:1, a little over).
    let toward = if light { Rgb(255, 255, 255) } else { Rgb(0, 0, 0) };
    let reads = |g: Rgb, ink: Rgb, need: f32| {
        [g, over(g, l.shape, l.tab_rest), over(g, l.shape, l.shape_hover)].iter().all(|x| contrast(ink, *x) >= need)
    };
    for _ in 0..64 {
        if reads(ground, l.ink, 4.6) {
            break;
        }
        ground = over(ground, toward, 12);
    }
    l.ground = ground;
    // The tab in front: a step toward white, as far as the title still reads.
    let mut front = over(ground, Rgb(255, 255, 255), if light { 170 } else { 36 });
    for _ in 0..12 {
        if contrast(l.ink, front) >= 4.6 {
            break;
        }
        front = over(front, ground, 96);
    }
    l.front = front;
    l.edge = over(ground, l.ink, 72);
    // Without the keyboard: halfway back to the gray of its own lightness.
    let y = (luminance(ground).powf(1.0 / 2.2) * 255.0).round() as u8;
    let mut off = over(ground, Rgb(y, y, y), 128);
    for _ in 0..64 {
        if reads(off, l.ink_off, 3.1) {
            break;
        }
        off = over(off, toward, 12);
    }
    l.ground_off = off;
    let mut front_off = over(off, Rgb(255, 255, 255), if light { 150 } else { 24 });
    for _ in 0..12 {
        if contrast(l.ink_off, front_off) >= 3.1 {
            break;
        }
        front_off = over(front_off, off, 96);
    }
    l.front_off = front_off;
    l.edge_off = over(off, l.ink_off, 48);
    l
}

/// "#rrggbb" as a color.
pub fn parse_hex_color(s: &str) -> Option<Rgb> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Rgb(c(0)?, c(2)?, c(4)?))
}

/// `top` laid over `base` at `alpha` of 255, as a renderer blends it.
pub const fn over(base: Rgb, top: Rgb, alpha: u8) -> Rgb {
    const fn mix(b: u8, t: u8, a: u8) -> u8 {
        ((b as u32 * (255 - a as u32) + t as u32 * a as u32 + 127) / 255) as u8
    }
    Rgb(mix(base.0, top.0, alpha), mix(base.1, top.1, alpha), mix(base.2, top.2, alpha))
}

/// A color's relative luminance (WCAG 2), 0 for black to 1 for white.
pub fn luminance(c: Rgb) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// The contrast ratio of two colors (WCAG 2), from 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The ink for text on a ground the program chose (a terminal's page color
/// on the tab in front): whichever of the two styles' inks reads better.
pub fn ink_on(ground: Rgb) -> Rgb {
    if contrast(BAR_DARK.ink, ground) >= contrast(BAR_LIGHT.ink, ground) { BAR_DARK.ink } else { BAR_LIGHT.ink }
}

/// The dark style's colors under their first names (what still asks for
/// them by name draws in the dark style).
pub const BAR_FOCUSED: Rgb = BAR_DARK.ground;
pub const BAR_UNFOCUSED: Rgb = BAR_DARK.ground_off;
pub const INK_FOCUSED: Rgb = BAR_DARK.ink;
pub const INK_UNFOCUSED: Rgb = BAR_DARK.ink_off;
pub const TAB_FRONT_FOCUSED: Rgb = BAR_DARK.front;
pub const TAB_FRONT_UNFOCUSED: Rgb = BAR_DARK.front_off;
pub const EDGE_FOCUSED: Rgb = BAR_DARK.edge;
pub const EDGE_UNFOCUSED: Rgb = BAR_DARK.edge_off;
/// The close button under the pointer (its mark white on it), and the
/// server's own close button.
pub const CLOSE: Rgb = Rgb(199, 77, 71);
/// The server's other title-bar buttons.
pub const BUTTON: Rgb = Rgb(184, 184, 184);
pub const SHAPE_REST: u8 = BAR_DARK.shape_rest;
pub const SHAPE_HOVER: u8 = BAR_DARK.shape_hover;
pub const SHELF: Rgb = SHELF_DARK.dock;
pub const SHELF_EDGE: Rgb = SHELF_DARK.dock_edge;
pub const SHELF_TILE: Rgb = SHELF_DARK.tile;
pub const MENU: Rgb = SHELF_DARK.menu;
pub const MENU_INK: Rgb = SHELF_DARK.menu_ink;
pub const MENU_INK_OFF: Rgb = SHELF_DARK.menu_ink_off;

/// The frost under a bar (look milestone 1, step 3): its own strength (the
/// Frost setting's Standard, of 1).
pub const FROST_STRENGTH: f32 = 0.5;
/// The Frost setting's steps (Clear, Standard, Heavy): the frost's own
/// strength; the contrast floor raises it wherever reading needs more.
pub const fn frost_strength(step: u32) -> f32 {
    match step {
        0 => 0.3,
        2 => 0.75,
        _ => FROST_STRENGTH,
    }
}
/// The tab in front when the Tab in front setting is Frosted: a veil of
/// white laid on the bar (of 255; in dark kept to what leaves every title at
/// 4.5:1 over any frost the floor allows, checked over a grid of colors).
pub const fn front_veil(light: bool) -> u8 {
    if light { 200 } else { 40 }
}
/// The blur's reach in points at Standard. The blur's weights fall off as
/// exp(-2r²) over the reach, so its spread (a CSS blur's px) is half of it:
/// 12 is the mock-up's 6 px, the blur at which the frost first shows clearly
/// (see look milestone 1); 14 was there before the steps took the blur too.
pub const FROST_RADIUS: f32 = 12.0;
/// The Frost setting's steps (Clear, Standard, Heavy): the blur's reach in
/// points (spread 4, 6 and 10 px), stepped with the strength.
pub const fn frost_radius(step: u32) -> f32 {
    match step {
        0 => 8.0,
        2 => 20.0,
        _ => FROST_RADIUS,
    }
}

/// The contrast the bar's ink must keep over the bare frost so that it keeps
/// the bar's rule (4.5:1 focused, 3:1 not) on the shapes laid on the frost
/// too (a tab behind, a button, anything under the pointer). Worked out over
/// a grid of colors; the test below checks it. (A light bar over a dark
/// window frosts what is under it inverted, so its ground is never the dark
/// that made the focused bar look dimmer than the unfocused one; 14:1 for
/// the focused bar fixed that but washed out everything under the bar.)
/// The gentler floor the desktop may choose instead (Settings > Appearance,
/// "Under the bar: show more of the window"; the frost all but hid a
/// terminal's text under a dark bar): the bare frost
/// keeps the bar's ink at the usual minimum, 4.5:1 focused and 3:1 not, so
/// more of what is under the bar shows; a shape laid on the frost may then
/// read a little below it.
pub const fn frost_need_more(focused: bool) -> f32 {
    if focused { 4.5 } else { 3.0 }
}

pub const fn frost_need(light: bool, focused: bool) -> f32 {
    match (light, focused) {
        (false, true) => 7.0,
        (false, false) => 5.1,
        (true, true) => 5.85,
        (true, false) => 4.05,
    }
}

/// How far a window button's drawn shape stands in from its press area, at
/// the sides and at the top and bottom (look milestone 1: the buttons float
/// on the tabs' line, the tabs stay joined to the window below; the press
/// area stays the whole box).
pub const BUTTON_INSET_X: f32 = 2.0;
pub const BUTTON_INSET_Y: f32 = 3.0;

/// The shelf (whitepaper §6.9): the strip's width and its icons' size, its
/// ground, and the line along the side that faces the windows.
pub const SHELF_W: f32 = 48.0;
/// The room between the shelf and the screen's edge, and between it and
/// the windows' work area, unless the settings say another: the shelf
/// floats, like a dock, a hair off its edge: 1 point (see
/// shelf milestone 1).
pub const SHELF_GAP: f32 = 1.0;
/// How far the apps popup and an icon's menu stand off the dock.
pub const SHELF_POPUP_GAP: f32 = 6.0;
pub const SHELF_ICON: f32 = 32.0;
/// The accent, where the user's settings name none: the cursor's blue.
pub const ACCENT: Rgb = Rgb(114, 159, 207);

/// What the dock, the apps popup, the name beside a dock icon and the
/// server's menus are drawn with, in one style (look milestone 1, step 2;
/// dark only until then): the dock's ground and its line, the
/// tile behind the letter of an application with no icon and that letter,
/// the marks (the apps button's dots, a running application's mark), a
/// menu's ground, text, text for what cannot be chosen (and hints), the line
/// around a menu or popup, a menu's separators, and the popup's search field.
/// (The row under the pointer: [`menu_hover`].)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShelfLook {
    pub dock: Rgb,
    pub dock_edge: Rgb,
    pub tile: Rgb,
    pub tile_ink: Rgb,
    pub mark: Rgb,
    pub menu: Rgb,
    pub menu_ink: Rgb,
    pub menu_ink_off: Rgb,
    pub edge: Rgb,
    pub separator: Rgb,
    pub field: Rgb,
}

pub const SHELF_DARK: ShelfLook = ShelfLook {
    dock: Rgb(32, 35, 44),
    dock_edge: Rgb(64, 68, 80),
    tile: Rgb(70, 78, 98),
    tile_ink: Rgb(235, 235, 235),
    mark: BAR_DARK.ink_off,
    // Near black, hardly blue (the menus' standard, menus milestone 1).
    menu: Rgb(42, 44, 51),
    menu_ink: Rgb(235, 235, 235),
    menu_ink_off: Rgb(128, 128, 134),
    edge: Rgb(64, 68, 80),
    separator: Rgb(77, 79, 87),
    field: Rgb(32, 35, 44),
};

pub const SHELF_LIGHT: ShelfLook = ShelfLook {
    dock: Rgb(238, 239, 243),
    dock_edge: Rgb(196, 199, 208),
    tile: Rgb(208, 214, 228),
    tile_ink: Rgb(29, 29, 31),
    // The light style's ink, not its mid grey: a mid grey keeps 3:1 over
    // neither a dark nor a bright backdrop well, so the frost's floor kept a
    // light dock over a red and black wallpaper about 80% tinted whatever its
    // opacity; this ink needs 30-45% there.
    mark: BAR_LIGHT.ink,
    menu: Rgb(250, 250, 251),
    menu_ink: Rgb(29, 29, 31),
    menu_ink_off: Rgb(128, 128, 134),
    edge: Rgb(200, 202, 210),
    separator: Rgb(222, 223, 228),
    field: Rgb(238, 239, 243),
};

/// The accent's hue as a highlight of saturation `s` and lightness `l`. No
/// more saturated than the accent looks, so a gray one gives gray: by the
/// distance between its strongest and weakest part, for near white and near
/// black the saturation itself says nothing. The default accent keeps nearly all of `s`.
fn tinted(accent: Rgb, s: f64, l: f64) -> (f64, f64, f64) {
    let (hue, ..) = palette::to_hsl(accent);
    let most = accent.0.max(accent.1).max(accent.2) - accent.0.min(accent.1).min(accent.2);
    (hue, s.min(most as f64 / 255.0 * 1.9), l)
}

/// The row under the pointer in a menu, and all that is lit as it is: the
/// accent, at a lightness every menu's text reads on (4.5:1) and, in the light
/// style, that is told from the menu's ground (yellow and green are the pale ones).
pub fn menu_hover(light: bool, accent: Rgb) -> Rgb {
    let (s, l) = if light { (0.71, 0.89) } else { (0.51, 0.41) };
    let (h, s, l) = tinted(accent, s, l);
    if light {
        return palette::floor(palette::from_hsl(h, s, l), SHELF_LIGHT.menu, 1.22);
    }
    palette::from_hsl(h, s, l.min(palette::max_ground_lightness(SHELF_DARK.menu_ink, h, s, 4.5)))
}

/// The same laid on the launcher's frost: the color and how much it covers.
pub fn launcher_hover(light: bool, accent: Rgb) -> (Rgb, u8) {
    let (s, l, cover) = if light { (0.60, 0.42, 40) } else { (0.60, 0.62, 85) };
    let (h, s, l) = tinted(accent, s, l);
    (palette::from_hsl(h, s, l), cover)
}

/// The launcher's chosen chip and what is written on it: the accent, moved a
/// little where neither of the two inks reads on it (some middling ones).
pub fn launcher_chosen(accent: Rgb) -> (Rgb, Rgb) {
    let ink = ink_on(accent);
    (palette::floor(accent, ink, 4.5), ink)
}

/// The launcher's look (the panel the dock's orb opens): the menus' ground
/// frosted. What is chosen in it is in the accent ([`launcher_hover`]).
/// Each pair is a color and how much it covers (of 255), laid on the frost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LauncherLook {
    pub ground: Rgb,
    /// How much of the ground the frost has at the Standard step.
    pub strength: f32,
    pub ink: Rgb,
    pub ink_off: Rgb,
    pub edge: (Rgb, u8),
    pub line: (Rgb, u8),
    pub field: (Rgb, u8),
    pub chip: (Rgb, u8),
    pub bar: (Rgb, u8),
}

pub const LAUNCHER_DARK: LauncherLook = LauncherLook {
    ground: SHELF_DARK.menu,
    strength: 0.85,
    ink: SHELF_DARK.menu_ink,
    ink_off: Rgb(166, 166, 174),
    edge: (Rgb(255, 255, 255), 46),
    line: (Rgb(255, 255, 255), 31),
    field: (Rgb(18, 19, 26), 115),
    chip: (Rgb(255, 255, 255), 20),
    bar: (Rgb(166, 166, 174), 140),
};

pub const LAUNCHER_LIGHT: LauncherLook = LauncherLook {
    ground: SHELF_LIGHT.menu,
    strength: 0.83,
    ink: SHELF_LIGHT.menu_ink,
    ink_off: Rgb(101, 101, 108),
    edge: (SHELF_LIGHT.edge, 255),
    line: (Rgb(29, 29, 31), 31),
    field: (Rgb(255, 255, 255), 153),
    chip: (Rgb(255, 255, 255), 128),
    bar: (Rgb(101, 101, 108), 140),
};

/// The launcher's corners.
pub const LAUNCHER_RADIUS: f32 = 18.0;

pub const fn launcher_look(light: bool) -> &'static LauncherLook {
    if light { &LAUNCHER_LIGHT } else { &LAUNCHER_DARK }
}

/// The dock and menu look for light or dark.
pub const fn shelf_look(light: bool) -> &'static ShelfLook {
    if light { &SHELF_LIGHT } else { &SHELF_DARK }
}

/// The grounds and inks of a window built of widgets (the settings app's,
/// first; moved here so every tool of ours shares them). `hover`
/// is laid over what the pointer is on, at `hover_alpha` (0 to 255).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The side list of pages.
    pub sidebar: Rgb,
    /// A page's ground.
    pub page: Rgb,
    /// A group of settings on a page.
    pub card: Rgb,
    /// Edges and dividing lines.
    pub line: Rgb,
    /// Text that explains.
    pub dim: Rgb,
    pub text: Rgb,
    pub hover: Rgb,
    pub hover_alpha: u8,
}

pub const PALETTE_DARK: Palette = Palette {
    sidebar: Rgb(0x26, 0x26, 0x28),
    page: Rgb(0x1c, 0x1c, 0x1e),
    card: Rgb(0x2c, 0x2c, 0x2e),
    line: Rgb(0x3a, 0x3a, 0x3c),
    dim: Rgb(0xa1, 0xa1, 0xa6),
    text: Rgb(0xf2, 0xf2, 0xf2),
    hover: Rgb(255, 255, 255),
    hover_alpha: 20,
};

pub const PALETTE_LIGHT: Palette = Palette {
    sidebar: Rgb(0xe7, 0xe5, 0xe2),
    page: Rgb(0xf7, 0xf7, 0xf6),
    card: Rgb(0xec, 0xeb, 0xea),
    line: Rgb(0xd9, 0xd8, 0xd6),
    dim: Rgb(0x6e, 0x6e, 0x73),
    text: Rgb(0x1d, 0x1d, 0x1f),
    hover: Rgb(0, 0, 0),
    hover_alpha: 15,
};

/// Syntax colors for code in a text area (Edit syntax milestone 1), one per
/// kind of piece (vergence-syntax `Kind`; the text area maps the kinds onto
/// these). Muted, to sit with the desktop's grays, and each readable on its
/// style's page (4.5:1 or more, tested). Kinds not named here (emphasis,
/// strong, plain text) keep the text's own color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub keyword: Rgb,
    pub type_name: Rgb,
    pub builtin: Rgb,
    pub function: Rgb,
    pub constant: Rgb,
    pub variable: Rgb,
    pub string: Rgb,
    pub escape: Rgb,
    pub number: Rgb,
    pub comment: Rgb,
    pub doc_comment: Rgb,
    pub operator: Rgb,
    pub meta: Rgb,
    pub tag: Rgb,
    pub attribute: Rgb,
    pub heading: Rgb,
    pub link: Rgb,
    pub list_marker: Rgb,
}

pub const SYNTAX_DARK: SyntaxPalette = SyntaxPalette {
    keyword: Rgb(0xc9, 0xa2, 0xe8),
    type_name: Rgb(0x7f, 0xc8, 0xd2),
    builtin: Rgb(0x8f, 0xb4, 0xe3),
    function: Rgb(0xe3, 0xc0, 0x80),
    constant: Rgb(0xe6, 0xa0, 0x72),
    variable: Rgb(0xe0, 0x9c, 0xa6),
    string: Rgb(0xa9, 0xc9, 0x8c),
    escape: Rgb(0xd8, 0xc2, 0x8c),
    number: Rgb(0xe6, 0xa0, 0x72),
    comment: Rgb(0x8c, 0x90, 0x98),
    doc_comment: Rgb(0x9c, 0xa5, 0x8c),
    operator: Rgb(0xb4, 0xb8, 0xc0),
    meta: Rgb(0xd5, 0xa4, 0xc6),
    tag: Rgb(0xe0, 0x9c, 0xa6),
    attribute: Rgb(0xe3, 0xc0, 0x80),
    heading: Rgb(0x8f, 0xb4, 0xe3),
    link: Rgb(0x7f, 0xc8, 0xd2),
    list_marker: Rgb(0xe6, 0xa0, 0x72),
};

pub const SYNTAX_LIGHT: SyntaxPalette = SyntaxPalette {
    keyword: Rgb(0x86, 0x3c, 0xb0),
    type_name: Rgb(0x10, 0x6c, 0x7a),
    builtin: Rgb(0x2a, 0x5c, 0xa4),
    function: Rgb(0x85, 0x5c, 0x00),
    constant: Rgb(0xa8, 0x48, 0x12),
    variable: Rgb(0xa8, 0x30, 0x48),
    string: Rgb(0x3a, 0x74, 0x1c),
    escape: Rgb(0x85, 0x5c, 0x00),
    number: Rgb(0xa8, 0x48, 0x12),
    comment: Rgb(0x66, 0x6b, 0x73),
    doc_comment: Rgb(0x58, 0x66, 0x48),
    operator: Rgb(0x50, 0x54, 0x5c),
    meta: Rgb(0x8c, 0x3c, 0x78),
    tag: Rgb(0xa8, 0x30, 0x48),
    attribute: Rgb(0x85, 0x5c, 0x00),
    heading: Rgb(0x2a, 0x5c, 0xa4),
    link: Rgb(0x10, 0x6c, 0x7a),
    list_marker: Rgb(0xa8, 0x48, 0x12),
};

/// The syntax colors for the dark or the light style.
pub const fn syntax_palette(dark: bool) -> &'static SyntaxPalette {
    if dark { &SYNTAX_DARK } else { &SYNTAX_LIGHT }
}

/// A terminal's colors, as 0xrrggbb: its ground, its text, the cursor and
/// highlights, and the 16 named colors. Terminal draws with them, and
/// Settings shows a prompt in them (Settings > Shell), so both read one copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermColors {
    pub bg: u32,
    pub fg: u32,
    pub accent: u32,
    pub ansi: [u32; 16],
    /// A light ground: the 16 colors, tuned on black, need darkening to read.
    pub light: bool,
}

/// Tango: GNOME Terminal's palette, the look 16-color programs were tuned against.
pub const TERM_TANGO: TermColors = TermColors {
    bg: 0x2e3436,
    fg: 0xd3d7cf,
    accent: 0x729fcf,
    ansi: [
        0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, 0x555753, 0xef2929, 0x8ae234,
        0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec,
    ],
    light: false,
};

/// Catppuccin Mocha.
pub const TERM_CATPPUCCIN: TermColors = TermColors {
    bg: 0x1e1e2e,
    fg: 0xcdd6f4,
    accent: 0x89b4fa,
    ansi: [
        0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de, 0x585b70, 0xf38ba8, 0xa6e3a1,
        0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
    ],
    light: false,
};

/// Tango on white, for the light desktop.
pub const TERM_TANGO_LIGHT: TermColors =
    TermColors { bg: 0xffffff, fg: 0x2e3436, accent: 0x3465a4, ansi: TERM_TANGO.ansi, light: true };

/// Catppuccin Latte, the light one.
pub const TERM_LATTE: TermColors = TermColors {
    bg: 0xeff1f5,
    fg: 0x4c4f69,
    accent: 0x1e66f5,
    ansi: [
        0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be, 0x6c6f85, 0xd20f39, 0x40a02b,
        0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc,
    ],
    light: true,
};

/// Slate: a dark gray with a little blue. Its colors are halfway between the
/// Mac terminal's Clear Dark, muted, and Tango's, strong: the first alone
/// was too dark and pale, the second too harsh.
pub const TERM_SLATE: TermColors = TermColors {
    bg: 0x282e35,
    fg: 0xdddfdb,
    accent: 0x6daade,
    ansi: [
        0x323b41, 0xc02b24, 0x5da23c, 0xc4a631, 0x517eac, 0x9966a4, 0x41b2b4, 0xd9dedd, 0x4e5a60, 0xe74b42, 0x82d059,
        0xf1d961, 0x6daade, 0xc084c7, 0x5ce0e1, 0xeaeff1,
    ],
    light: false,
};

/// Slate on white, those of its Clear Light.
pub const TERM_SLATE_LIGHT: TermColors = TermColors {
    bg: 0xffffff,
    fg: 0x3a4851,
    accent: 0x49a2e1,
    ansi: [
        0x2d3840, 0xb45648, 0x6caa71, 0xc4ac62, 0x5685a8, 0xad64be, 0x69c6c9, 0xc1c8cc, 0x506573, 0xdf6c5a, 0x79be7e,
        0xe5c872, 0x49a2e1, 0xd389e5, 0x77e1e5, 0xd8e1e7,
    ],
    light: true,
};

/// A choice of terminal colors: its name (the settings file has it in small
/// letters), and its dark and its light side.
pub struct TermScheme {
    pub name: &'static str,
    pub dark: TermColors,
    pub light: TermColors,
}

/// Every choice, as Settings and Terminal's own settings list them.
pub const TERM_SCHEMES: [TermScheme; 3] = [
    TermScheme { name: "Catppuccin", dark: TERM_CATPPUCCIN, light: TERM_LATTE },
    TermScheme { name: "Slate", dark: TERM_SLATE, light: TERM_SLATE_LIGHT },
    TermScheme { name: "Tango", dark: TERM_TANGO, light: TERM_TANGO_LIGHT },
];

/// The choices in a sentence, for the settings' help.
pub const TERM_SCHEMES_HELP: &str = "Slate is a dark gray with calm colors, between Tango and the Mac's terminal; Tango is \
                                     the classic set mc, htop and vim were tuned for; Catppuccin is softer.";

/// The choice where nobody made one.
pub fn term_default() -> &'static TermScheme {
    const SLATE: &TermScheme = &TERM_SCHEMES[1];
    SLATE
}

/// The choice a settings file names; None for a name that is none of them.
pub fn term_scheme(name: &str) -> Option<&'static TermScheme> {
    const ALL: &[TermScheme] = &TERM_SCHEMES;
    ALL.iter().find(|s| s.name.eq_ignore_ascii_case(name.trim()))
}

/// The terminal colors desktop.toml asks for: `[terminal] scheme` chooses
/// one of TERM_SCHEMES, else `[appearance] terminal-colors`, else
/// term_default; `light` (the terminal's style, which the caller works out)
/// the light one of the pair; `[appearance] contrast = "high"` the text on
/// pure black or white; `accent = "#rrggbb"` the cursor's and highlights' color.
pub fn term_colors(desktop_toml: &str, light: bool) -> TermColors {
    let (mut desktop, mut own, mut high, mut accent) = (None, None, false, None);
    let mut section = "";
    for line in desktop_toml.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"');
        match (section, key.trim()) {
            ("[terminal]", "scheme") => own = term_scheme(value),
            ("[appearance]", "terminal-colors") => desktop = term_scheme(value),
            ("[appearance]", "contrast") => high = value == "high",
            ("[appearance]", "accent") => accent = parse_rgb_hex(value),
            _ => {}
        }
    }
    let scheme = own.or(desktop).unwrap_or_else(term_default);
    let mut c = if light { scheme.light } else { scheme.dark };
    if high {
        (c.bg, c.fg) = if light { (0xffffff, 0x000000) } else { (0x000000, 0xffffff) };
    }
    if let Some(a) = accent {
        c.accent = a;
    }
    c
}

/// The least contrast a light terminal's text keeps against its ground
/// (WCAG's for body text): the 16 colors were tuned on black, and Tango's
/// whites and brights all but vanish on white.
pub const TERM_LIGHT_FLOOR: f32 = 4.5;

/// `ink` made to keep `floor` against `ground`: as it is if it does, else
/// mixed toward black on a light ground (white on a dark one), the least
/// that reaches it. 0 keeps every color as it is.
pub fn readable(ink: Rgb, ground: Rgb, floor: f32) -> Rgb {
    if floor <= 0.0 || ink == ground || contrast(ink, ground) >= floor {
        return ink;
    }
    let to = if luminance(ground) > 0.18 { 0.0 } else { 255.0 };
    let mix = |v: u8, t: f32| (v as f32 + (to - v as f32) * t).round() as u8;
    for step in 1..=20 {
        let t = step as f32 / 20.0;
        let c = Rgb(mix(ink.0, t), mix(ink.1, t), mix(ink.2, t));
        if contrast(c, ground) >= floor {
            return c;
        }
    }
    Rgb(to as u8, to as u8, to as u8)
}

/// "#rrggbb" -> 0xrrggbb.
fn parse_rgb_hex(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(h, 16).unwrap_or(0))
}

/// A terminal color by its number, 0 to 255: the 16 named, then xterm's
/// 6x6x6 cube and 24 grays.
pub fn term_indexed(c: &TermColors, i: u8) -> u32 {
    match i {
        0..=15 => c.ansi[i as usize],
        16..=231 => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0u32 } else { 55 + v as u32 * 40 };
            level(n / 36) << 16 | level((n / 6) % 6) << 8 | level(n % 6)
        }
        _ => {
            let g = 8 + (i as u32 - 232) * 10;
            g << 16 | g << 8 | g
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Frost steps go from clear to heavy in the blur and the strength
    /// both; Standard is the mock-up's 6 px blur (see look milestone 1).
    #[test]
    fn frost_steps_blur_and_tint_together() {
        assert!(frost_radius(0) < frost_radius(1) && frost_radius(1) < frost_radius(2));
        assert!(frost_strength(0) < frost_strength(1) && frost_strength(1) < frost_strength(2));
        assert_eq!(frost_radius(1) / 2.0, 6.0, "Standard spreads 6 px, as the mock-up's CSS blur(6px)");
        assert_eq!(frost_radius(9), FROST_RADIUS);
    }

    /// Look milestone 1's contrast rule for the bars, both styles: titles
    /// 4.5:1 on all they stand on while the window has the keyboard, 3:1
    /// when it has not; the buttons' marks 3:1 on their shapes; the close
    /// button's white mark on its red.
    /// The same rule on any color a person may choose for the bars, at
    /// every shade step: the color is moved until it holds.
    #[test]
    fn bar_text_is_readable_on_a_color_of_ones_own() {
        let mut moved = 0;
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(17) {
                for b in (0..=255).step_by(51) {
                    let color = Rgb(r as u8, g as u8, b as u8);
                    for shade in [BAR_SHADE_MIN, 0, BAR_SHADE_MAX] {
                        let l = bar_look_colored(color, shade);
                        for focused in [true, false] {
                            let (ground, ink, front) = if focused {
                                (l.ground, l.ink, l.front)
                            } else {
                                (l.ground_off, l.ink_off, l.front_off)
                            };
                            let need = if focused { 4.5 } else { 3.0 };
                            for (what, x) in [
                                ("ground", ground),
                                ("tab behind", over(ground, l.shape, l.tab_rest)),
                                ("under the pointer", over(ground, l.shape, l.shape_hover)),
                                ("tab in front", front),
                            ] {
                                let c = contrast(ink, x);
                                assert!(
                                    c >= need,
                                    "{color:?} shade {shade}, focused {focused}: title on {what} {c:.2}"
                                );
                            }
                        }
                        if shade == 0 && l.ground != color {
                            moved += 1;
                        }
                    }
                }
            }
        }
        // A dark color and a light one are taken as they are; the middle is moved.
        assert_eq!(bar_look_colored(Rgb(30, 40, 60), 0).ground, Rgb(30, 40, 60));
        assert_eq!(bar_look_colored(Rgb(240, 236, 220), 0).ground, Rgb(240, 236, 220));
        assert_ne!(bar_look_colored(Rgb(128, 128, 128), 0).ground, Rgb(128, 128, 128));
        assert!(moved > 0);
        // Darker steps darken it; its style follows the color, not the desktop's.
        assert!(luminance(bar_look_colored(Rgb(30, 40, 60), 3).ground) < luminance(Rgb(30, 40, 60)));
        assert_eq!(bar_look_colored(Rgb(30, 40, 60), 0).ink, BAR_DARK.ink);
        assert_eq!(bar_look_colored(Rgb(240, 236, 220), 0).ink, BAR_LIGHT.ink);
        assert_eq!(parse_hex_color(" #1E283c "), Some(Rgb(30, 40, 60)));
        assert_eq!(parse_hex_color("1e283c"), None);
        assert_eq!(parse_hex_color("#1e283"), None);
        assert_eq!(parse_hex_color("#1e283g"), None);
    }

    #[test]
    fn bar_text_is_readable_in_both_styles() {
        let looks: Vec<(String, BarLook)> = (BAR_SHADE_MIN..=BAR_SHADE_MAX)
            .flat_map(|s| {
                [
                    (format!("dark, shade {s}"), bar_look_shaded(false, s)),
                    (format!("light, shade {s}"), bar_look_shaded(true, s)),
                ]
            })
            .collect();
        for (name, l) in &looks {
            for focused in [true, false] {
                let (ground, ink, front) =
                    if focused { (l.ground, l.ink, l.front) } else { (l.ground_off, l.ink_off, l.front_off) };
                let need = if focused { 4.5 } else { 3.0 };
                let grounds = [
                    ("ground", ground),
                    ("tab behind", over(ground, l.shape, l.tab_rest)),
                    ("under the pointer", over(ground, l.shape, l.shape_hover)),
                    ("tab in front", front),
                ];
                for (what, g) in grounds {
                    let c = contrast(ink, g);
                    assert!(c >= need, "{name}, focused {focused}: title on {what} {c:.2} < {need}");
                }
                let button = over(ground, l.shape, l.shape_rest);
                assert!(contrast(ink, button) >= 3.0, "{name}: button mark {:.2}", contrast(ink, button));
                // While a superuser's tab is in front: the same on the alarm ground.
                let alarm = if focused { l.alert_ground } else { l.alert_ground_off };
                for (what, g) in [
                    ("alarm ground", alarm),
                    ("tab behind on it", over(alarm, l.shape, l.tab_rest)),
                    ("under the pointer on it", over(alarm, l.shape, l.shape_hover)),
                ] {
                    let c = contrast(ink, g);
                    assert!(c >= need, "{name}, focused {focused}: title on {what} {c:.2} < {need}");
                }
            }
            // The superuser's tab: its white title on its red, alone and under the pointer.
            for g in [l.alert, over(l.alert, l.shape, l.shape_hover)] {
                let c = contrast(Rgb(255, 255, 255), g);
                assert!(c >= 4.5, "{name}: white on the alarm tab {c:.2}");
            }
        }
        assert!(contrast(Rgb(255, 255, 255), CLOSE) >= 4.5);
    }

    /// The light bar's tab in front stands out from the ground (it washed
    /// out at 1.2:1), more with each darker step.
    #[test]
    fn the_light_front_tab_stands_out() {
        let at = |s| contrast(bar_look_shaded(true, s).front, bar_look_shaded(true, s).ground);
        assert!(at(0) >= 1.3, "default {:.2}", at(0));
        for s in BAR_SHADE_MIN..BAR_SHADE_MAX {
            assert!(at(s + 1) > at(s));
        }
        assert_eq!(bar_look_shaded(true, 0), BAR_LIGHT);
        assert_eq!(bar_look_shaded(false, 99), bar_look_shaded(false, BAR_SHADE_MAX));
    }

    /// The dock's and menus' text and marks, both styles: text 4.5:1 on a
    /// menu, the row under the pointer, the search field and a letter tile;
    /// hints and what cannot be chosen 3:1; the dock's marks 3:1.
    #[test]
    fn dock_and_menu_text_is_readable_in_both_styles() {
        for (name, l) in [("dark", &SHELF_DARK), ("light", &SHELF_LIGHT)] {
            for (what, ink, ground, need) in [
                ("menu", l.menu_ink, l.menu, 4.5),
                ("search field", l.menu_ink, l.field, 4.5),
                ("letter tile", l.tile_ink, l.tile, 4.5),
                ("hint on the menu", l.menu_ink_off, l.menu, 3.0),
                ("hint in the field", l.menu_ink_off, l.field, 3.0),
                ("dock mark", l.mark, l.dock, 3.0),
            ] {
                let c = contrast(ink, ground);
                assert!(c >= need, "{name}: {what} {c:.2} < {need}");
            }
        }
    }

    /// Whatever the accent, text reads on what it lights, and that is seen on
    /// the menu's ground; a gray accent lights gray.
    #[test]
    fn what_the_accent_lights_is_readable_in_both_styles() {
        for light in [false, true] {
            let (menu, launcher) = (shelf_look(light), launcher_look(light));
            for r in (0..=255).step_by(17) {
                for g in (0..=255).step_by(17) {
                    for b in (0..=255).step_by(17) {
                        let accent = Rgb(r as u8, g as u8, b as u8);
                        let hover = menu_hover(light, accent);
                        let c = contrast(menu.menu_ink, hover);
                        assert!(c >= 4.5, "{accent:?}, light {light}: a menu's text {c:.2}");
                        let c = contrast(menu.menu, hover);
                        assert!(c >= 1.2, "{accent:?}, light {light}: lit on the menu {c:.2}");
                        let (color, cover) = launcher_hover(light, accent);
                        let c = contrast(launcher.ink, over(launcher.ground, color, cover));
                        assert!(c >= 4.5, "{accent:?}, light {light}: the launcher's text {c:.2}");
                        let (chip, ink) = launcher_chosen(accent);
                        let c = contrast(ink, chip);
                        assert!(c >= 4.49, "{accent:?}: the chosen chip's text {c:.2}");
                    }
                }
            }
            let Rgb(r, g, b) = menu_hover(light, Rgb(128, 128, 128));
            assert!(r == g && g == b);
        }
    }

    /// A frost that keeps frost_need keeps the bar's rule with every shape
    /// laid on it, over a grid of colors.
    #[test]
    fn the_frost_floor_covers_the_shapes_on_it() {
        for light in [false, true] {
            let l = bar_look(light);
            for focused in [true, false] {
                let (ink, rule) = if focused { (l.ink, 4.5) } else { (l.ink_off, 3.0) };
                let need = frost_need(light, focused);
                let shapes = [l.shape_rest, l.tab_rest, l.shape_hover];
                for r in (0..=255).step_by(15) {
                    for g in (0..=255).step_by(15) {
                        for b in (0..=255).step_by(15) {
                            let ground = Rgb(r as u8, g as u8, b as u8);
                            if contrast(ink, ground) < need {
                                continue;
                            }
                            for a in shapes {
                                let c = contrast(ink, over(ground, l.shape, a));
                                assert!(
                                    c >= rule,
                                    "light {light} focused {focused}: {ground:?} with shape {a}: {c:.2}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The frosted tab in front keeps the bar's rule over any frost that
    /// keeps the floor (and over the solid grounds).
    #[test]
    fn the_frosted_front_tab_keeps_titles_readable() {
        for light in [false, true] {
            let l = bar_look(light);
            let veil = front_veil(light);
            let white = Rgb(255, 255, 255);
            for r in (0..=255).step_by(15) {
                for g in (0..=255).step_by(15) {
                    for b in (0..=255).step_by(15) {
                        let ground = Rgb(r as u8, g as u8, b as u8);
                        if contrast(l.ink, ground) >= frost_need(light, true) {
                            let c = contrast(l.ink, over(ground, white, veil));
                            assert!(c >= 4.5, "light {light}: {ground:?} {c:.2}");
                        }
                    }
                }
            }
            for ground in [l.ground, l.alert_ground] {
                assert!(contrast(l.ink, over(ground, white, veil)) >= 4.5, "light {light}: solid {ground:?}");
            }
        }
    }

    #[test]
    fn syntax_colors_read_on_their_page() {
        for (p, page) in [(&SYNTAX_DARK, PALETTE_DARK.page), (&SYNTAX_LIGHT, PALETTE_LIGHT.page)] {
            let all = [
                p.keyword,
                p.type_name,
                p.builtin,
                p.function,
                p.constant,
                p.variable,
                p.string,
                p.escape,
                p.number,
                p.comment,
                p.doc_comment,
                p.operator,
                p.meta,
                p.tag,
                p.attribute,
                p.heading,
                p.link,
                p.list_marker,
            ];
            for c in all {
                assert!(contrast(c, page) >= 4.5, "{c:?} on {page:?}: {:.2}", contrast(c, page));
            }
        }
    }

    #[test]
    fn ink_on_a_page_color_reads() {
        for page in [
            Rgb(0x1e, 0x1e, 0x2e),
            Rgb(0xff, 0xff, 0xff),
            Rgb(0xef, 0xf1, 0xf5),
            Rgb(0x30, 0x0a, 0x24),
            Rgb(0x28, 0x2a, 0x36),
        ] {
            assert!(contrast(ink_on(page), page) >= 4.5, "{page:?}");
        }
        assert_eq!(over(Rgb(0, 0, 0), Rgb(255, 255, 255), 255), Rgb(255, 255, 255));
        assert_eq!(over(Rgb(10, 20, 30), Rgb(255, 255, 255), 0), Rgb(10, 20, 30));
    }

    #[test]
    fn colors_as_fractions() {
        assert_eq!(Rgb(255, 0, 51).floats(), [1.0, 0.0, 0.2, 1.0]);
        assert_eq!(Rgb(0, 255, 0).floats3(), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn the_bar_holds_its_items() {
        // Tabs and buttons stand on the bar's bottom edge with a margin above them.
        assert!(BAR_ITEM_H < BAR_H && RADIUS * 2.0 < BAR_ITEM_H && TITLE_H < BAR_H);
    }
}
