// A trackpad's gestures (gestures milestone 1, steps 1 and 2): libinput's
// pinch, swipe and hold, or vctl's played ones, to the window the pointer
// was on when the gesture began, till it ends; as a drag keeps its window.
// A native window is told over the bus (WinEvent::Gesture, bus v69), a
// Wayland one by the pointer-gestures protocol through Smithay, so outside
// apps pinch as they do elsewhere. Swipes (libinput's have three fingers or
// more; two are scrolling) are kept from every window: the desktop's own,
// for a later milestone to give meaning without taking anything back.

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

/// The gesture under way, and what the last one did (`vctl gesture`).
#[derive(Default)]
pub struct Gestures {
    now: Option<(GestureKind, u8, Route)>,
    /// The pinch's scale at its last step, told again at its end.
    scale: f64,
    last: String,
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
        let Some((kind, fingers, route)) = self.gestures.now.take() else { return };
        let phase = if cancelled { GesturePhase::Cancel } else { GesturePhase::End };
        let scale = self.gestures.scale;
        self.gesture_send(kind, phase, fingers, &route, (0.0, 0.0, scale, 0.0), time);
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
