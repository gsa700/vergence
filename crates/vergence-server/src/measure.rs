//! Screens filled with one color, for a meter to read (color milestone 1).
//!
//! A program calibrating the screens asks for a color on one of them
//! (`ClientMsg::Measure`) and is answered once a frame with it is on the
//! screen. Only the server can promise that what the meter sees is what was
//! asked: the color is the only thing drawn there, with no pointer, no
//! magnifier and nothing done to it, and the refresh is kept steady.
//!
//! The screens stay on meanwhile. Presses, scrolling and touches on a filled
//! screen go nowhere (what they would land on is not to be seen, and a meter
//! leaning on a touchscreen touches it). So do keys while the window that
//! has the keyboard is behind one; Escape then gives every screen back. The
//! lock does too, as does the screen or the program going.

use std::collections::{BTreeMap, HashSet};

use smithay::backend::renderer::element::{Id, Kind, solid::SolidColorRenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};
use vergence_protocol::bus::{ErrorCode, ServerMsg};

use crate::Server;
use crate::energy::{Hold, Holder};

#[derive(Default)]
pub struct Measure {
    /// The filled screens, by connector.
    screens: BTreeMap<String, Filled>,
    /// Counts every change, for a screen on another GPU: a frame drawn before
    /// one is not shown after it (drm.rs, RelayTurn).
    pub times: u64,
    /// Keys and buttons whose press went nowhere: their release does too,
    /// even once the screens are back.
    eaten: HashSet<u32>,
}

struct Filled {
    client: u32,
    color: [f32; 4],
    id: Id,
    commit: CommitCounter,
    /// The request to answer, and whether a frame with its color is on its way.
    asked: Option<(u32, bool)>,
}

impl Measure {
    pub fn on(&self, screen: &str) -> bool {
        self.screens.contains_key(screen)
    }

    /// Fills `screen` for `client`. The request this one overtakes, if one
    /// was still waiting.
    fn fill(&mut self, client: u32, serial: u32, screen: &str, color: [u16; 3]) -> Option<u32> {
        let [r, g, b] = color.map(|v| f32::from(v) / 65535.0);
        let f = self.screens.entry(screen.to_string()).or_insert_with(|| Filled {
            client,
            color: [0.0; 4],
            id: Id::new(),
            commit: CommitCounter::default(),
            asked: None,
        });
        f.color = [r, g, b, 1.0];
        // Counted as a change even where the color is the same: there is
        // always a frame to answer at.
        f.commit.increment();
        self.times += 1;
        f.asked.replace((serial, false)).map(|(s, _)| s)
    }

    /// A frame with the color as it is now goes to the screen.
    fn queued(&mut self, screen: &str) {
        if let Some((_, queued)) = self.screens.get_mut(screen).and_then(|f| f.asked.as_mut()) {
            *queued = true;
        }
    }

    /// A frame is on the screen: whom to answer, if it is the one waited for.
    fn shown(&mut self, screen: &str) -> Option<(u32, u32)> {
        let f = self.screens.get_mut(screen)?;
        let (serial, _) = f.asked.take_if(|(_, queued)| *queued)?;
        Some((f.client, serial))
    }

    /// The screens `which` says are given back.
    fn take(&mut self, mut which: impl FnMut(&str, u32) -> bool) -> Vec<(String, Filled)> {
        let names: Vec<String> =
            self.screens.iter().filter(|(n, f)| which(n, f.client)).map(|(n, _)| n.clone()).collect();
        self.times += names.len() as u64;
        names.into_iter().filter_map(|n| self.screens.remove_entry(&n)).collect()
    }
}

impl Server {
    /// `ClientMsg::Measure`.
    pub fn measure_asked(&mut self, client: u32, serial: u32, screen: String, color: Option<[u16; 3]>) {
        let Some(color) = color else {
            let mine = self.measure.take(|n, c| n == screen && c == client);
            self.measure_give_back(mine, None);
            return self.bus_send(client, ServerMsg::Done { serial });
        };
        let refused = if self.session_locked() || crate::greeter() {
            Some((ErrorCode::Denied, "the screen is locked"))
        } else if self.backend.is_none() || !self.space.outputs().any(|o| o.name() == screen) {
            Some((ErrorCode::Failed, "there is no such screen"))
        } else if self.measure.screens.get(&screen).is_some_and(|f| f.client != client) {
            Some((ErrorCode::Denied, "another program is measuring that screen"))
        } else {
            None
        };
        if let Some((code, message)) = refused {
            return self.bus_send(client, ServerMsg::Error { serial, code, message: message.into() });
        }
        if !self.measure.on(&screen) {
            tracing::info!("measure: {screen} is client {client}'s");
        }
        // Screens that went off by themselves come back; then they stay on.
        self.energy_activity();
        let hold =
            Hold { screens: true, app: "Calibration".into(), why: "measuring a screen".into(), app_pids: vec![] };
        self.energy.holds.set(Holder::Measure { client }, Some(hold));
        self.holds_changed();
        if let Some(serial) = self.measure.fill(client, serial, &screen, color) {
            let message = "another color was asked for first".into();
            self.bus_send(client, ServerMsg::Error { serial, code: ErrorCode::Failed, message });
        }
        self.redraw_all();
    }

    /// These screens show the desktop again. `why`, unless their program
    /// asked for it: it is told.
    fn measure_give_back(&mut self, gone: Vec<(String, Filled)>, why: Option<&str>) {
        if gone.is_empty() {
            return;
        }
        for (screen, f) in gone {
            tracing::info!("measure: {screen} is given back{}", why.map(|w| format!(": {w}")).unwrap_or_default());
            if let Some((serial, _)) = f.asked {
                let message = why.unwrap_or("the screen was given back").into();
                self.bus_send(f.client, ServerMsg::Error { serial, code: ErrorCode::Failed, message });
            }
            if let Some(why) = why {
                self.bus_send(f.client, ServerMsg::MeasureEnded { screen, why: why.into() });
            }
            if !self.measure.screens.values().any(|o| o.client == f.client) {
                self.energy.holds.set(Holder::Measure { client: f.client }, None);
            }
        }
        self.holds_changed();
        self.redraw_all();
    }

    /// Every screen given back (Escape, the lock).
    pub fn measure_end(&mut self, why: &str) {
        let all = self.measure.take(|_, _| true);
        self.measure_give_back(all, Some(why));
    }

    /// A screen went.
    pub fn measure_screen_gone(&mut self, screen: &str) {
        let gone = self.measure.take(|n, _| n == screen);
        self.measure_give_back(gone, Some("the screen was unplugged"));
    }

    /// A program's connection ended (bus.rs).
    pub fn measure_forget(&mut self, client: u32) {
        let gone = self.measure.take(|_, c| c == client);
        self.measure_give_back(gone, None);
    }

    /// What a filled screen shows, and all it shows.
    pub fn measure_element(&self, screen: &str, px: Size<i32, Physical>) -> Option<crate::decor::SceneElement> {
        let f = self.measure.screens.get(screen).filter(|_| !self.lock.on)?;
        Some(crate::decor::SceneElement::Solid(SolidColorRenderElement::new(
            f.id.clone(),
            Rectangle::from_size(px),
            f.commit,
            f.color,
            Kind::Unspecified,
        )))
    }

    pub fn measure_frame_queued(&mut self, screen: &str) {
        self.measure.queued(screen);
    }

    pub fn measure_frame_shown(&mut self, screen: &str) {
        if let Some((client, serial)) = self.measure.shown(screen) {
            self.bus_send(client, ServerMsg::Done { serial });
        }
    }

    /// Whether a point is on a filled screen.
    pub fn measure_at(&self, at: Point<f64, Logical>) -> bool {
        !self.measure.screens.is_empty()
            && self.space.outputs().any(|o| {
                self.measure.on(&o.name()) && self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(at))
            })
    }

    /// Whether a press of a key or button (`code`, evdev's numbers) goes
    /// nowhere, `here` being where it would land; and so its release.
    pub fn measure_eats(&mut self, code: u32, pressed: bool, here: bool) -> bool {
        if !pressed {
            return self.measure.eaten.remove(&code);
        }
        if here {
            self.measure.eaten.insert(code);
        }
        here
    }

    /// Whether keys go nowhere: what would hear them is behind a filled screen.
    pub fn measure_has_keys(&self) -> bool {
        if self.measure.screens.is_empty() || self.session_locked() {
            return false;
        }
        let Some(g) = self.keyboard_window().and_then(|w| self.space.element_geometry(&w)) else { return true };
        self.measure_at((g.loc + g.size.downscale(2).to_point()).to_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answered_only_by_a_frame_drawn_since_it_was_asked() {
        let mut m = Measure::default();
        assert_eq!(m.fill(7, 1, "DP-1", [65535, 0, 0]), None);
        assert_eq!(m.shown("DP-1"), None, "a frame from before it");
        m.queued("DP-1");
        assert_eq!(m.shown("DP-2"), None);
        assert_eq!(m.shown("DP-1"), Some((7, 1)));
        assert_eq!(m.shown("DP-1"), None, "once");
        // The next color, asked for while the last frame is still out.
        assert_eq!(m.fill(7, 2, "DP-1", [0, 0, 0]), None);
        assert_eq!(m.shown("DP-1"), None);
        assert_eq!(m.fill(7, 3, "DP-1", [0, 0, 0]), Some(2), "overtaken");
        m.queued("DP-1");
        assert_eq!(m.shown("DP-1"), Some((7, 3)));
    }

    #[test]
    fn a_color_is_exact_in_eight_bits() {
        let mut m = Measure::default();
        for v in 0..=255u16 {
            m.fill(1, 1, "DP-1", [v * 257; 3]);
            let c = m.screens["DP-1"].color[0];
            assert_eq!((c * 255.0).round() as u16, v);
            assert!((c * 255.0 - f32::from(v)).abs() < 0.001);
        }
    }

    #[test]
    fn a_programs_screens_go_with_it_and_another_programs_stay() {
        let mut m = Measure::default();
        m.fill(1, 1, "DP-1", [0; 3]);
        m.fill(1, 1, "DP-2", [0; 3]);
        m.fill(2, 1, "DP-3", [0; 3]);
        let before = m.times;
        assert_eq!(m.take(|_, c| c == 1).len(), 2);
        assert!(!m.on("DP-1") && !m.on("DP-2") && m.on("DP-3"));
        assert_ne!(m.times, before);
    }
}
