//! A colorimeter of the i1Display Pro family (X-Rite's, and Calibrite's
//! Display Pro HL): a USB meter that hangs on a screen and says how much
//! light comes from it. The first part of screen calibration.
//!
//! [`protocol`] is its messages, with no device in them; [`hid`] finds the
//! meter and carries them; [`Meter`] asks it things; [`sensors`] makes
//! colors of its readings. No dependencies.
//!
//! The maker publishes no description. The messages here are written from
//! the facts in Wireshark's description of them (its "i1d3" protocol),
//! none of its code, and from what a meter answered when asked. The meter starts **locked**: it answers who it is, but
//! measures nothing until a program has answered its challenge with a key of
//! the maker's. Vergence has no such key and does not ship one: a locked
//! meter is [`MeterError::Locked`]. Unlocked by another program (Argyll's
//! spotread: [`unlock`]), it stays so until it is unplugged.
//!
//! Rule: what the meter sends is not trusted: every reply is checked for its
//! length, its result and the command it answers.

pub mod hid;
pub mod lights;
pub mod observer;
pub mod protocol;
pub mod sensors;
pub mod unlock;

use std::time::Duration;

use protocol::{Command, PACKET, Reply};

#[derive(Debug)]
pub enum MeterError {
    Io(std::io::Error),
    /// No answer in time.
    Silent,
    /// It refused the command (its code).
    Refused(u8),
    /// An answer to something else, or one that makes no sense.
    Garbled(&'static str),
    /// It measures nothing until it is unlocked.
    Locked,
}

impl std::fmt::Display for MeterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeterError::Io(e) => write!(f, "the meter cannot be reached: {e}"),
            MeterError::Silent => write!(f, "the meter does not answer"),
            MeterError::Refused(code) => write!(f, "the meter refused (code {code})"),
            MeterError::Garbled(what) => write!(f, "the meter's answer makes no sense: {what}"),
            MeterError::Locked => write!(f, "the meter is locked"),
        }
    }
}

impl std::error::Error for MeterError {}

impl From<std::io::Error> for MeterError {
    fn from(e: std::io::Error) -> Self {
        MeterError::Io(e)
    }
}

/// What carries a message to the meter and its answer back.
pub trait Link {
    fn exchange(&mut self, message: &[u8; PACKET], wait: Duration) -> Result<[u8; PACKET], MeterError>;
}

/// Who the meter says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub kind: u16,
    pub firmware: String,
    pub firmware_date: String,
}

/// The pulses a second from its three sensors, which stand behind reddish,
/// greenish and bluish filters: in step with the light, but no color yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Raw(pub [f64; 3]);

/// An ordinary answer comes at once.
const SOON: Duration = Duration::from_secs(1);
/// The first count: long enough for a lit screen, and to tell how dim a dark one is.
const FIRST: f64 = 0.2;
/// The longest a dim color is timed for. The meter's clock tells far finer
/// than its pulses come: longer adds next to nothing.
const LONGEST: f64 = 1.5;
/// Edges too few to go by.
const FEW: u32 = 20;
/// Edges enough that one more or less is no matter (a part in a thousand).
const ENOUGH: u32 = 1000;

pub struct Meter<L: Link> {
    link: L,
}

impl<L: Link> Meter<L> {
    pub fn new(link: L) -> Self {
        Self { link }
    }

    fn ask(&mut self, command: Command, wait: Duration) -> Result<Reply, MeterError> {
        let answer = self.link.exchange(&command.message(), wait)?;
        Reply::check(&command, answer)
    }

    pub fn identity(&mut self) -> Result<Identity, MeterError> {
        Ok(Identity {
            name: self.ask(Command::Name, SOON)?.text(),
            kind: self.ask(Command::Kind, SOON)?.kind(),
            firmware: self.ask(Command::Firmware, SOON)?.text(),
            firmware_date: self.ask(Command::FirmwareDate, SOON)?.text(),
        })
    }

    pub fn locked(&mut self) -> Result<bool, MeterError> {
        Ok(self.ask(Command::Locked, SOON)?.locked())
    }

    /// Whether the white dome is over the sensor (it then reads the room's
    /// light, not a screen's).
    pub fn dome_over(&mut self) -> Result<bool, MeterError> {
        self.ask(Command::Dome, SOON)?.dome_over()
    }

    /// All of what it remembers: its own small memory, then the large one,
    /// where the maker put how this very meter sees.
    pub fn memory(&mut self) -> Result<(Vec<u8>, Vec<u8>), MeterError> {
        let mut read = |outer: bool, size: u16| -> Result<Vec<u8>, MeterError> {
            let mut all = Vec::with_capacity(size.into());
            while all.len() < size.into() {
                let from = all.len() as u16;
                let len = (size - from).min(protocol::MEMORY_STEP.into()) as u8;
                let command = if outer {
                    Command::OuterMemory { from, len }
                } else {
                    Command::InnerMemory { from: from as u8, len }
                };
                all.extend_from_slice(self.ask(command, SOON)?.memory(outer, len));
            }
            Ok(all)
        };
        Ok((read(false, protocol::INNER_MEMORY)?, read(true, protocol::OUTER_MEMORY)?))
    }

    /// A quick look, to tell whether the light still changes: pulses in a fifth
    /// of a second. Too coarse for a color where it is dim.
    pub fn glance(&mut self) -> Result<[u32; 3], MeterError> {
        let clocks = (FIRST * protocol::CLOCK) as u32;
        Ok(self.ask(Command::Count { clocks }, SOON + Duration::from_secs_f64(FIRST))?.three())
    }

    /// The light now. Counted for a fifth of a second; a sensor that saw too
    /// little for a good number is then timed over a number of its edges, for
    /// a second or two at most, twice that near the dark.
    pub fn raw(&mut self) -> Result<Raw, MeterError> {
        if self.locked()? {
            return Err(MeterError::Locked);
        }
        let counts = self.glance()?;
        let mut rate = counts.map(|edges| f64::from(edges) / FIRST);
        // Near the dark a fifth of a second holds an edge or none, which says
        // next to nothing: those are counted again for longer.
        let dark = counts.map(|n| n < FEW);
        if dark.contains(&true) {
            let clocks = (LONGEST * protocol::CLOCK) as u32;
            let again = self.ask(Command::Count { clocks }, SOON + Duration::from_secs_f64(LONGEST))?.three();
            for i in (0..3).filter(|i| dark[*i]) {
                rate[i] = f64::from(again[i]) / LONGEST;
            }
        }
        let mut hz = rate.map(|r| r / 2.0);
        // How many edges to wait for: as many as should come in the longest
        // time, but no more than is enough. A sensor that saw one or none in
        // all that while is left as it was: its edges might never come.
        let edges = [0, 1, 2].map(|i| {
            let come = rate[i] * LONGEST;
            if counts[i] >= ENOUGH || come < 2.0 {
                return 0u16;
            }
            // Even, so that whole pulses are timed.
            (come.min(f64::from(ENOUGH)) as u16) & !1
        });
        if edges != [0; 3] {
            let wait = SOON + Duration::from_secs_f64(LONGEST * 2.0);
            let took = self.ask(Command::Time { edges }, wait)?.three();
            for i in 0..3 {
                if edges[i] > 0 && took[i] > 0 {
                    hz[i] = f64::from(edges[i]) / 2.0 * protocol::CLOCK / f64::from(took[i]);
                }
            }
        }
        Ok(Raw(hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter of numbers: the edges a second its sensors give.
    struct Pretend {
        locked: bool,
        rate: [f64; 3],
        timed: u32,
    }

    impl Link for Pretend {
        fn exchange(&mut self, m: &[u8; PACKET], _: Duration) -> Result<[u8; PACKET], MeterError> {
            let mut a = [0u8; PACKET];
            a[1] = m[0];
            let mut put =
                |v: [u32; 3]| (0..3).for_each(|i| a[2 + i * 4..6 + i * 4].copy_from_slice(&v[i].to_le_bytes()));
            match (m[0], m[1]) {
                (0, 0x20) => a[3] = self.locked.into(),
                (0, 0x10) => a[2..12].copy_from_slice(b"i1Display3"),
                (0, 0x11) => a[4] = 2,
                (0, 0x12) => a[2..7].copy_from_slice(b"v2.28"),
                (0, 0x13) => a[2..9].copy_from_slice(b"11Jan22"),
                (1, _) => {
                    let secs = f64::from(u32::from_le_bytes([m[1], m[2], m[3], m[4]])) / protocol::CLOCK;
                    put(self.rate.map(|r| (r * secs) as u32));
                }
                (2, _) => {
                    self.timed += 1;
                    let mut took = [0; 3];
                    for i in 0..3 {
                        let edges = f64::from(u16::from_le_bytes([m[1 + i * 2], m[2 + i * 2]]));
                        took[i] = (edges / self.rate[i].max(1.0) * protocol::CLOCK) as u32;
                    }
                    put(took);
                }
                (0x08, _) => a[4..4 + m[2] as usize].fill(m[1]),
                (0x12, _) => a[5..5 + m[3] as usize].fill(m[1]),
                (0x94, _) => a[1] = 1,
                _ => a[0] = 0x83,
            }
            Ok(a)
        }
    }

    fn pretend(rate: [f64; 3]) -> Meter<Pretend> {
        Meter::new(Pretend { locked: false, rate, timed: 0 })
    }

    #[test]
    fn it_says_who_it_is() {
        let id = pretend([0.0; 3]).identity().unwrap();
        assert_eq!((id.name.as_str(), id.kind, id.firmware.as_str()), ("i1Display3", 2, "v2.28"));
        assert_eq!(id.firmware_date, "11Jan22");
        assert!(pretend([0.0; 3]).dome_over().unwrap());
    }

    #[test]
    fn locked_it_measures_nothing() {
        let mut m = Meter::new(Pretend { locked: true, rate: [9000.0; 3], timed: 0 });
        assert!(matches!(m.raw(), Err(MeterError::Locked)));
    }

    #[test]
    fn a_bright_light_is_counted_and_a_dim_one_timed() {
        let mut m = pretend([20000.0; 3]);
        assert_eq!(m.raw().unwrap(), Raw([10000.0; 3]));
        assert_eq!(m.link.timed, 0);
        // 4.3 edges a second: none in the first count.
        let mut m = pretend([20000.0, 4.3, 0.0]);
        let Raw(hz) = m.raw().unwrap();
        assert_eq!(m.link.timed, 1);
        assert!((hz[1] - 2.15).abs() < 0.001, "{hz:?}");
        assert_eq!((hz[0], hz[2]), (10000.0, 0.0), "the others as they were");
    }

    #[test]
    fn its_memory_is_read_whole() {
        let (inner, outer) = pretend([0.0; 3]).memory().unwrap();
        assert_eq!((inner.len(), outer.len()), (256, 8192));
        // Each step's bytes say where it began (here the high byte of it).
        assert_eq!((outer[0], outer[8191]), (0, 31));
    }
}
