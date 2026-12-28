//! Calibrating a screen with a meter (color milestone 1).
//!
//! The server fills a screen with an exact color (its measure mode), the
//! meter in front of it says what light came out ([`vergence_meter`]), and
//! the monitor's own controls are turned until white is the white and the
//! brightness wanted ([`adjust`]). What is done in the monitor costs none of
//! the picture's levels, so it comes before any correction of the picture.
//!
//! Then the screen is measured in some hundred colors ([`patches`]), which say
//! what it is ([`screen`]): kept as a color profile ([`icc`]) and told in
//! words ([`report`]).
//!
//! Which screen the meter is on is found by lighting each in turn ([`find`]).
//!
//! The thinking is here, against [`Desk`], so it is tested on pretend
//! screens; the program (src/main.rs) has the real one.

pub mod adjust;
pub mod color;
pub mod drift;
pub mod find;
pub mod first;
pub mod icc;
pub mod patches;
pub mod report;
pub mod screen;

use vergence_dm::monitor::{At, Knob};
use vergence_meter::sensors::Xyz;

/// A color as a screen is sent it: red, green, blue, 0 to 65535.
pub type Rgb = [u16; 3];

pub const BLACK: Rgb = [0; 3];
pub const WHITE: Rgb = [u16::MAX; 3];

/// Why the work stopped: words for people. Everything stops on one.
pub type Stop = String;

/// A screen being looked at, and its monitor's controls.
pub trait Desk {
    /// Fills the screen and measures it, once it has settled.
    fn look(&mut self, color: Rgb) -> Result<Xyz, Stop>;
    /// What the monitor lets be set, as it is now. None at all: nothing.
    fn knobs(&mut self) -> Result<Vec<At>, Stop>;
    fn turn(&mut self, knob: Knob, value: u16) -> Result<(), Stop>;
}
