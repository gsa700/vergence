//! One bar row a program describes (title bar milestone 1, `Bar::Row`):
//! its own buttons before and after the middle (its title, its name, or
//! its tabs). The server lays it out and draws it, with the window's
//! buttons and room to take hold of the window; a press on one of the
//! program's buttons comes back as its id (the toolkit's
//! `Program::bar_button`), one on a tab as a tab event.
//!
//! ```ignore
//! fn bar_row(&self) -> Option<BarRow> {
//!     Some(BarRow::title().lead(BarRow::icon(1, BarIcon::Back, "Back")).trail(BarRow::label(2, "Lyrics")))
//! }
//! ```

use crate::{Bar, BarButton, BarIcon, BarMenuEntry, BarMiddle, BarTab, BarWord, BrandLook};
use vergence_protocol::window::ToolIcon;

/// A bar row, built up: [`BarRow::title`], [`BarRow::brand`] or
/// [`BarRow::tabs`], then its buttons.
#[derive(Debug, Clone, PartialEq)]
pub struct BarRow {
    lead: Vec<BarButton>,
    middle: BarMiddle,
    trail: Vec<BarButton>,
    from: f64,
    look: Option<BrandLook>,
    hidden: bool,
    height: u8,
}

impl BarRow {
    /// The [`BarRow::height`] of a bar with the window's own tools in it, in
    /// points: more than the desktop's, so that they have room.
    pub const WITH_TOOLS: u8 = 44;

    fn with(middle: BarMiddle) -> BarRow {
        BarRow { lead: Vec::new(), middle, trail: Vec::new(), from: 0.0, look: None, hidden: false, height: 0 }
    }

    /// The window's title in the middle.
    pub fn title() -> BarRow {
        BarRow::with(BarMiddle::Title)
    }

    /// The window's title as the program's name, bold and larger.
    pub fn brand() -> BarRow {
        BarRow::with(BarMiddle::Brand)
    }

    /// Tools centered on the window, as one group, and no title in the bar
    /// (bus v68: a viewer's tools; the window keeps its title for the dock
    /// and the window switcher). An older server shows them after the lead,
    /// beside the title.
    pub fn centered(tools: Vec<BarButton>) -> BarRow {
        BarRow::with(BarMiddle::Tools(tools))
    }

    /// Tabs in the middle, `front` the id of the one in front, with a + that
    /// asks for a new one.
    pub fn tabs(tabs: Vec<BarTab>, front: u32) -> BarRow {
        BarRow::with(BarMiddle::Tabs { tabs, front, plus: true, accent: None, menu: Vec::new() })
    }

    /// The program's name in bold (bus v72), for [`BarRow::views`] or
    /// [`BarRow::steps`] beside it and a [`BarRow::note`] at the far end.
    pub fn named(name: &str) -> BarRow {
        BarRow::with(BarMiddle::Named {
            name: name.into(),
            words: Vec::new(),
            front: 0,
            views: false,
            note: String::new(),
        })
    }

    /// The program's few fixed views as words beside its name, a line under
    /// the one in `front`: a press is [`crate::TabEvent::Chosen`]. Not for
    /// documents, which are [`BarRow::tabs`]. An older server shows them as
    /// tabs that cannot be closed.
    pub fn views(self, views: &[(u32, &str)], front: u32) -> BarRow {
        self.words(views, front, true)
    }

    /// How far the program has come, as words beside its name, the current
    /// one boxed (0: none yet). Only shown: nothing is pressed, so say the
    /// step in the window too, where a screen reader finds it. An older server
    /// shows the window's title.
    pub fn steps(self, steps: &[(u32, &str)], current: u32) -> BarRow {
        self.words(steps, current, false)
    }

    fn words(mut self, list: &[(u32, &str)], at: u32, press: bool) -> BarRow {
        if let BarMiddle::Named { words, front, views, .. } = &mut self.middle {
            *words = list.iter().map(|(id, title)| BarWord { id: *id, title: (*title).into() }).collect();
            (*front, *views) = (at, press);
        }
        self
    }

    /// Quiet text at the bar's far end, after a [`BarRow::named`] row's words
    /// (the drive in use): the first thing to give way in a narrow window.
    pub fn note(mut self, text: &str) -> BarRow {
        if let BarMiddle::Named { note, .. } = &mut self.middle {
            *note = text.into();
        }
        self
    }

    /// No + after the tabs (a fixed set of views).
    pub fn no_plus(mut self) -> BarRow {
        if let BarMiddle::Tabs { plus, .. } = &mut self.middle {
            *plus = false;
        }
        self
    }

    /// The program's own entries in a tab's menu, after the server's.
    pub fn tab_menu(mut self, entries: Vec<BarMenuEntry>) -> BarRow {
        if let BarMiddle::Tabs { menu, .. } = &mut self.middle {
            *menu = entries;
        }
        self
    }

    /// A color (0xRRGGBB) the tab in front may wear.
    pub fn accent(mut self, color: u32) -> BarRow {
        if let BarMiddle::Tabs { accent, .. } = &mut self.middle {
            *accent = Some(color);
        }
        self
    }

    /// A button before the middle (back and forward, a sidebar button).
    pub fn lead(mut self, b: BarButton) -> BarRow {
        self.lead.push(b);
        self
    }

    /// A button after the middle, before the window's buttons at the far end.
    pub fn trail(mut self, b: BarButton) -> BarRow {
        self.trail.push(b);
        self
    }

    /// The lead starts `x` points in from the window's left (a sidebar's
    /// width), or after the window's buttons if they reach further.
    pub fn from(mut self, x: f32) -> BarRow {
        self.from = x as f64;
        self
    }

    /// The program's own bar under its name (its ground, rule, ink, height).
    pub fn look(mut self, look: BrandLook) -> BarRow {
        self.look = Some(look);
        self
    }

    /// The row `points` tall at the Standard size of controls (bus v68), in
    /// the desktop's look: a viewer's tools given room. Never shorter than the
    /// desktop's bar, at most [`BrandLook::MAX_HEIGHT`]; an older server draws
    /// the desktop's height. A window under its bar finds its top there.
    pub fn height(mut self, points: u8) -> BarRow {
        self.height = points.min(BrandLook::MAX_HEIGHT);
        self
    }

    /// No bar over the window's picture now, for a window that draws under its
    /// bar (a player whose own controls have faded): the server still shows it
    /// while the pointer is in its strip or one of its menus is open. For one
    /// that does not, it counts in the whole screen: the bar comes over the
    /// picture's top once the pointer rests at the screen's edge, and until
    /// then the window has every press up there.
    pub fn hidden(mut self, hidden: bool) -> BarRow {
        self.hidden = hidden;
        self
    }

    /// An icon button: its id (unique in the row, not 0), what it shows and
    /// its name, which a screen reader says.
    pub fn icon(id: u32, icon: BarIcon, name: &str) -> BarButton {
        BarButton { id, icon, name: name.into(), enabled: true, on: false, gap: false }
    }

    /// One of the toolbar's icons (bus v67): the same picture the app's
    /// toolbar would show, so a tool looks the same in the bar.
    pub fn tool(id: u32, icon: ToolIcon, name: &str) -> BarButton {
        BarRow::icon(id, BarIcon::Tool(icon), name)
    }

    /// A tool that is on or off (Fit, Crop): shown as a toolbar's chosen
    /// tool while on.
    pub fn toggle(id: u32, icon: ToolIcon, name: &str, on: bool) -> BarButton {
        BarButton { on, ..BarRow::tool(id, icon, name) }
    }

    /// A button before the middle that starts a group of tools, set apart
    /// from the one before it.
    pub fn lead_group(self, b: BarButton) -> BarRow {
        self.lead(BarButton { gap: true, ..b })
    }

    /// A button after the middle that starts a group of tools.
    pub fn trail_group(self, b: BarButton) -> BarRow {
        self.trail(BarButton { gap: true, ..b })
    }

    /// A button showing its name.
    pub fn label(id: u32, name: &str) -> BarButton {
        BarRow::icon(id, BarIcon::Label, name)
    }

    /// The protocol's description, which the toolkit sends.
    pub fn into_bar(self) -> Bar {
        Bar::Row {
            lead: self.lead,
            middle: self.middle,
            trail: self.trail,
            from: self.from,
            look: self.look,
            hidden: self.hidden,
            height: self.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_built_as_described() {
        let tab = |id| BarTab {
            id,
            title: format!("Tab {id}"),
            closable: false,
            alert: false,
            edited: false,
            sound: None,
            attention: false,
        };
        let bar = BarRow::tabs(vec![tab(1), tab(2)], 2)
            .no_plus()
            .lead(BarRow::icon(7, BarIcon::Back, "Back"))
            .trail(BarRow::label(8, "Lyrics"))
            .from(200.0)
            .into_bar();
        let Bar::Row { lead, middle, trail, from, look, hidden, .. } = bar else { panic!("a row") };
        assert_eq!((lead[0].id, trail[0].id, from, look, hidden), (7, 8, 200.0, None, false));
        assert!(BarRow::title().hidden(true).into_bar().hidden());
        assert!(matches!(middle, BarMiddle::Tabs { front: 2, plus: false, .. }));
        assert!(matches!(BarRow::title().no_plus().into_bar(), Bar::Row { middle: BarMiddle::Title, .. }));
        let named = BarRow::named("Deadwax").steps(&[(1, "Disc"), (2, "Rip")], 2).note("a drive").into_bar();
        let Bar::Row { middle: BarMiddle::Named { name, words, front, views, note }, .. } = named else {
            panic!("a named row")
        };
        assert_eq!((name.as_str(), words.len(), front, views, note.as_str()), ("Deadwax", 2, 2, false, "a drive"));
        let tools = BarRow::centered(vec![BarRow::tool(3, ToolIcon::ZoomIn, "Zoom in")]).height(200).into_bar();
        assert!(
            matches!(tools, Bar::Row { middle: BarMiddle::Tools(t), height: BrandLook::MAX_HEIGHT, .. } if t.len() == 1)
        );
    }
}
