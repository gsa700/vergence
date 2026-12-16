// A trackpad's gestures (gestures milestone 1, steps 1 and 2): libinput's
// pinch, swipe and hold, or vctl's played ones, to the window the pointer
// was on when the gesture began, till it ends; as a drag keeps its window.
// A native window is told over the bus (WinEvent::Gesture, bus v69), a
// Wayland one by the pointer-gestures protocol through Smithay, so outside
// apps pinch as they do elsewhere. Swipes (libinput's have three fingers or
// more; two are scrolling) are kept from every window: the desktop's own
// (gestures milestone 2):
//
// - three fingers up: the Overview opens; down while it is open: it closes;
// - three sideways: the windows by order of use, as Alt+Tab: the switcher
//   while the fingers are down, a step every STEP points of travel (right
//   the way Alt+Tab goes, left back; sliding back steps back), the window
//   stepped to brought forward when they lift, nothing changed if cancelled;
// - four down: Show Desktop; four up: the windows back.
//
// A swipe takes its direction once it has gone DECIDE points and keeps it.
// Settings > Mouse > Touchpad turns them off ([touchpad] desktop-swipes).

use smithay::{
    backend::input::InputTime,
    input::pointer::{
        GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent,
    },
    utils::SERIAL_COUNTER,
};
use vergence_protocol::{
    bus::ServerMsg,
    window::{GestureKind, GesturePhase, WinEvent},
};
use vergence_seat::Target;

use crate::{Server, win::Win};

/// A gesture's step, as libinput gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Begin {
        fingers: u32,
    },
    /// The fingers' middle slid (dx, dy, in points); `scale` their spread
    /// against the start (a pinch's); `turn` this step's, in degrees.
    Update {
        dx: f64,
        dy: f64,
        scale: f64,
        turn: f64,
    },
    End {
        cancelled: bool,
    },
}

/// Where the gesture under way goes.
#[derive(Clone, Debug, PartialEq)]
enum Route {
    /// No one: a swipe, or nothing that takes one was under the pointer.
    Nowhere,
    /// The Wayland surface with the pointer (Smithay's pointer focus).
    Wayland,
    /// A native window (or the region window under the pointer), with the
    /// gesture's center in its points.
    Native { client: u32, window: u32, x: f64, y: f64 },
}

/// A swipe's travel (points) before it takes a direction, and after that
/// each step of the switcher's.
const DECIDE: f64 = 40.0;
const STEP: f64 = 80.0;

/// Which way a swipe went.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// The swipe under way: its fingers, how far it has gone, its way once
/// taken, and the switcher's steps it has made after the first.
#[derive(Clone, Debug, Default)]
struct Swipe {
    fingers: u8,
    travel: (f64, f64),
    way: Option<Way>,
    steps: i64,
    /// Switching windows began with it (three sideways).
    switching: bool,
}

/// The gesture under way, and what the last one did (`vctl gesture`).
#[derive(Default)]
pub struct Gestures {
    now: Option<(GestureKind, u8, Route)>,
    /// The pinch's scale at its last step, told again at its end.
    scale: f64,
    swipe: Option<Swipe>,
    last: String,
}

/// The way a swipe has gone, once it is DECIDE along its longer axis.
fn way_of((dx, dy): (f64, f64)) -> Option<Way> {
    if dx.abs().max(dy.abs()) < DECIDE {
        return None;
    }
    Some(if dy.abs() > dx.abs() {
        if dy < 0.0 { Way::Up } else { Way::Down }
    } else if dx < 0.0 {
        Way::Left
    } else {
        Way::Right
    })
}

/// The switcher's steps after the first that `along` points of travel the
/// swipe's way make: one every STEP past DECIDE, none below.
fn steps_for(along: f64) -> i64 {
    ((along - DECIDE) / STEP).floor().max(0.0) as i64
}

impl Server {
    /// A step of a trackpad's gesture.
    pub fn gesture(&mut self, kind: GestureKind, step: Step, time: InputTime) {
        match step {
            Step::Begin { fingers } => {
                // One at a time: a begin while another is under way gives that one up.
                if self.gestures.now.is_some() {
                    self.gesture_end(time, true);
                }
                let route = self.gesture_route(kind);
                self.gestures.last = format!("{kind:?} {fingers} to {}", route_words(&route));
                tracing::debug!("gesture: {}", self.gestures.last);
                let fingers = fingers.min(u8::MAX as u32) as u8;
                self.gestures.now = Some((kind, fingers, route.clone()));
                self.gestures.scale = 1.0;
                self.gestures.swipe = (kind == GestureKind::Swipe).then(|| Swipe { fingers, ..Swipe::default() });
                self.gesture_send(kind, GesturePhase::Begin, fingers, &route, (0.0, 0.0, 1.0, 0.0), time);
            }
            Step::Update { dx, dy, scale, turn } => {
                let Some((kind_now, fingers, mut route)) = self.gestures.now.clone() else { return };
                if kind_now != kind {
                    return;
                }
                // The center follows the fingers' middle.
                if let Route::Native { x, y, .. } = &mut route {
                    *x += dx;
                    *y += dy;
                }
                self.gestures.now = Some((kind, fingers, route.clone()));
                self.gestures.scale = scale;
                if kind == GestureKind::Swipe {
                    self.swipe_moved(dx, dy);
                }
                self.gesture_send(kind, GesturePhase::Update, fingers, &route, (dx, dy, scale, turn), time);
            }
            Step::End { cancelled } => {
                if self.gestures.now.as_ref().is_some_and(|(k, _, _)| *k == kind) {
                    self.gesture_end(time, cancelled);
                }
            }
        }
    }

    /// What the last gesture's begin did, for `vctl gesture`.
    pub fn gesture_report(&self) -> String {
        if self.gestures.last.is_empty() { "no gesture yet".into() } else { self.gestures.last.clone() }
    }

    fn gesture_end(&mut self, time: InputTime, cancelled: bool) {
        if let Some(sw) = self.gestures.swipe.take()
            && sw.switching
        {
            use vergence_seat::keyboard::Switch;
            self.switch_key(if cancelled { Switch::Cancel } else { Switch::Choose });
        }
        let Some((kind, fingers, route)) = self.gestures.now.take() else { return };
        let phase = if cancelled { GesturePhase::Cancel } else { GesturePhase::End };
        let scale = self.gestures.scale;
        self.gesture_send(kind, phase, fingers, &route, (0.0, 0.0, scale, 0.0), time);
    }

    /// A swipe's fingers slid: its way taken once it has gone far enough,
    /// and what that way does; three sideways steps the switcher on.
    fn swipe_moved(&mut self, dx: f64, dy: f64) {
        let Some(sw) = self.gestures.swipe.as_mut() else { return };
        sw.travel.0 += dx;
        sw.travel.1 += dy;
        let (fingers, travel) = (sw.fingers, sw.travel);
        match sw.way {
            None => {
                let Some(way) = way_of(travel) else { return };
                sw.way = Some(way);
                if !self.desktop_swipes() {
                    return;
                }
                let did = self.swipe_took(fingers, way);
                if !did.is_empty() {
                    self.gestures.last.push_str(&format!("; {did}"));
                    tracing::info!("gesture: {fingers} fingers {way:?}: {did}");
                }
                self.swipe_steps();
            }
            Some(_) => self.swipe_steps(),
        }
    }

    /// What a swipe does as it takes its way (words for the report; none: nothing).
    fn swipe_took(&mut self, fingers: u8, way: Way) -> String {
        use vergence_seat::keyboard::Switch;
        match (fingers, way) {
            (3, Way::Up) if !self.overview_is_open() => {
                self.overview_toggle();
                "the Overview".into()
            }
            (3, Way::Down) if self.overview_is_open() => {
                self.overview_close();
                "the Overview closed".into()
            }
            (3, Way::Left | Way::Right) if self.input.switching.is_none() && !self.overview_is_open() => {
                self.switch_key(Switch::Begin { app: false, back: way == Way::Left });
                if self.input.switching.is_none() {
                    return String::new();
                }
                if let Some(sw) = self.gestures.swipe.as_mut() {
                    sw.switching = true;
                }
                "switching windows".into()
            }
            (4, Way::Down) if self.desktop_hidden.is_empty() => {
                self.show_desktop();
                "the desktop".into()
            }
            (4, Way::Up) if !self.desktop_hidden.is_empty() => {
                self.show_desktop();
                "the windows back".into()
            }
            _ => String::new(),
        }
    }

    /// Three sideways: the switcher stepped to where the travel says, on
    /// as the fingers go on, back as they come back.
    fn swipe_steps(&mut self) {
        use vergence_seat::keyboard::Switch;
        let Some(sw) = self.gestures.swipe.as_ref() else { return };
        if !sw.switching {
            return;
        }
        let back = sw.way == Some(Way::Left);
        let along = if back { -sw.travel.0 } else { sw.travel.0 };
        let (wanted, mut steps) = (steps_for(along), sw.steps);
        while steps != wanted {
            let on = steps < wanted;
            self.switch_key(Switch::Step { back: back == on });
            steps += if on { 1 } else { -1 };
        }
        if let Some(sw) = self.gestures.swipe.as_mut() {
            sw.steps = steps;
        }
    }

    /// Settings > Mouse > Touchpad: the desktop's swipes on (the default).
    fn desktop_swipes(&self) -> bool {
        self.pointer_flag(crate::settings::TOUCHPAD, "desktop-swipes", true)
    }

    /// Who has a gesture beginning now (the seat decides; vergence-seat).
    fn gesture_route(&mut self, kind: GestureKind) -> Route {
        if kind == GestureKind::Swipe {
            return Route::Nowhere;
        }
        self.dispatch_sync();
        let pos = self.pointer_location();
        let under = self.target_at(pos);
        match self.input.seat.gesture_target(under) {
            Some(Target::Surface(..)) => Route::Wayland,
            Some(Target::Native(id)) => match self.input.wins.get(&id).cloned() {
                Some(w @ Win::Native(_)) => match self.native_gesture_at(&w, pos) {
                    Some((client, window, x, y)) => Route::Native { client, window, x, y },
                    None => Route::Nowhere,
                },
                _ => Route::Nowhere,
            },
            _ => Route::Nowhere,
        }
    }

    fn gesture_send(
        &mut self,
        kind: GestureKind,
        phase: GesturePhase,
        fingers: u8,
        route: &Route,
        (dx, dy, scale, turn): (f64, f64, f64, f64),
        time: InputTime,
    ) {
        match route {
            Route::Nowhere => {}
            Route::Native { client, window, x, y } => {
                let ev = WinEvent::Gesture {
                    window: *window,
                    time_ms: time.millis(),
                    kind,
                    phase,
                    fingers,
                    x: *x,
                    y: *y,
                    dx,
                    dy,
                    scale,
                    turn,
                };
                self.bus_send(*client, ServerMsg::Window(ev));
            }
            Route::Wayland => {
                let Some(pointer) = self.seat.get_pointer() else { return };
                let serial = SERIAL_COUNTER.next_serial();
                let cancelled = phase == GesturePhase::Cancel;
                let fingers = fingers as u32;
                match (kind, phase) {
                    (GestureKind::Pinch, GesturePhase::Begin) => {
                        pointer.gesture_pinch_begin(self, &GesturePinchBeginEvent { serial, time, fingers })
                    }
                    (GestureKind::Pinch, GesturePhase::Update) => pointer.gesture_pinch_update(
                        self,
                        &GesturePinchUpdateEvent { time, delta: (dx, dy).into(), scale, rotation: turn },
                    ),
                    (GestureKind::Pinch, _) => {
                        pointer.gesture_pinch_end(self, &GesturePinchEndEvent { serial, time, cancelled })
                    }
                    (GestureKind::Hold, GesturePhase::Begin) => {
                        pointer.gesture_hold_begin(self, &GestureHoldBeginEvent { serial, time, fingers })
                    }
                    (GestureKind::Hold, GesturePhase::Update) => {}
                    (GestureKind::Hold, _) => {
                        pointer.gesture_hold_end(self, &GestureHoldEndEvent { serial, time, cancelled })
                    }
                    // Swipes never reach a window (above).
                    (GestureKind::Swipe, _) => {}
                }
            }
        }
    }
}

fn route_words(route: &Route) -> String {
    match route {
        Route::Nowhere => "no one".into(),
        Route::Wayland => "a Wayland window".into(),
        Route::Native { client, window, x, y } => format!("native window {client}/{window} at {x:.0},{y:.0}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_takes_its_way_once_it_has_gone_far_enough_along_its_longer_axis() {
        assert_eq!(way_of((10.0, -30.0)), None);
        assert_eq!(way_of((10.0, -40.0)), Some(Way::Up));
        assert_eq!(way_of((-30.0, 45.0)), Some(Way::Down));
        assert_eq!(way_of((-50.0, 20.0)), Some(Way::Left));
        assert_eq!(way_of((60.0, -59.0)), Some(Way::Right));
    }

    #[test]
    fn the_switcher_steps_once_every_step_past_the_first() {
        assert_eq!(steps_for(40.0), 0);
        assert_eq!(steps_for(119.0), 0);
        assert_eq!(steps_for(120.0), 1);
        assert_eq!(steps_for(300.0), 3);
        assert_eq!(steps_for(-100.0), 0, "slid back past where it began: no steps, never fewer");
    }
}
