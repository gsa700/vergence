//! The meter's messages: 64 bytes each way, one answer to each. The first
//! byte of a message is its command; where that is 0, the second is. An
//! answer begins with its result (0: done) and the command's first byte.

use crate::MeterError;

pub const PACKET: usize = 64;
/// The ticks a second it times with.
pub const CLOCK: f64 = 12e6;
/// The sizes of its two memories, and the most one answer carries of them.
pub const INNER_MEMORY: u16 = 256;
pub const OUTER_MEMORY: u16 = 8192;
pub const MEMORY_STEP: u8 = 59;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Name,
    Kind,
    Firmware,
    FirmwareDate,
    Locked,
    Dome,
    /// Count each sensor's edges for so many ticks.
    Count {
        clocks: u32,
    },
    /// Time so many edges of each sensor (none: not that one).
    Time {
        edges: [u16; 3],
    },
    InnerMemory {
        from: u8,
        len: u8,
    },
    OuterMemory {
        from: u16,
        len: u8,
    },
}

impl Command {
    fn code(&self) -> [u8; 2] {
        match self {
            Command::Name => [0, 0x10],
            Command::Kind => [0, 0x11],
            Command::Firmware => [0, 0x12],
            Command::FirmwareDate => [0, 0x13],
            Command::Locked => [0, 0x20],
            Command::Count { .. } => [0x01, 0],
            Command::Time { .. } => [0x02, 0],
            Command::InnerMemory { .. } => [0x08, 0],
            Command::OuterMemory { .. } => [0x12, 0],
            Command::Dome => [0x94, 0],
        }
    }

    pub fn message(&self) -> [u8; PACKET] {
        let mut m = [0; PACKET];
        m[..2].copy_from_slice(&self.code());
        match self {
            Command::Count { clocks } => m[1..5].copy_from_slice(&clocks.to_le_bytes()),
            Command::Time { edges } => {
                for (i, n) in edges.iter().enumerate() {
                    m[1 + i * 2..3 + i * 2].copy_from_slice(&n.to_le_bytes());
                    // Which to time, a bit each. One it is told to time and
                    // whose edges do not come holds it for eleven seconds.
                    m[7] |= u8::from(*n > 0) << i;
                }
            }
            Command::InnerMemory { from, len } => m[1..3].copy_from_slice(&[*from, *len]),
            Command::OuterMemory { from, len } => {
                m[1..3].copy_from_slice(&from.to_be_bytes());
                m[3] = *len;
            }
            _ => {}
        }
        m
    }
}

/// An answer that said done, to the command it was asked for.
#[derive(Debug)]
pub struct Reply([u8; PACKET]);

impl Reply {
    pub fn check(command: &Command, answer: [u8; PACKET]) -> Result<Self, MeterError> {
        if answer[0] != 0 {
            return Err(MeterError::Refused(answer[0]));
        }
        // The dome's answer has its place where the others have the command.
        if *command != Command::Dome && answer[1] != command.code()[0] {
            return Err(MeterError::Garbled("it is to another command"));
        }
        Ok(Self(answer))
    }

    /// Letters to the first zero; anything but plain ones as a question mark.
    pub fn text(&self) -> String {
        let plain = |b: &u8| if (0x20..0x7f).contains(b) { *b as char } else { '?' };
        self.0[2..].iter().take_while(|b| **b != 0).map(plain).collect::<String>().trim().to_string()
    }

    pub fn kind(&self) -> u16 {
        u16::from_be_bytes([self.0[3], self.0[4]])
    }

    pub fn locked(&self) -> bool {
        self.0[2] == 0 && self.0[3] != 0
    }

    pub fn dome_over(&self) -> Result<bool, MeterError> {
        match self.0[1] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(MeterError::Garbled("the dome is nowhere it can be")),
        }
    }

    /// The three sensors' numbers.
    pub fn three(&self) -> [u32; 3] {
        [2, 6, 10].map(|i| u32::from_le_bytes([self.0[i], self.0[i + 1], self.0[i + 2], self.0[i + 3]]))
    }

    pub fn memory(&self, outer: bool, len: u8) -> &[u8] {
        let from = if outer { 5 } else { 4 };
        &self.0[from..from + usize::from(len.min(MEMORY_STEP))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_laid_out_as_the_meter_reads_them() {
        assert_eq!(Command::Locked.message()[..3], [0, 0x20, 0]);
        assert_eq!(Command::Count { clocks: 2_400_000 }.message()[..6], [1, 0, 0x9f, 0x24, 0, 0]);
        assert_eq!(Command::Time { edges: [2, 0, 0x102] }.message()[..9], [2, 2, 0, 0, 0, 2, 1, 5, 0]);
        assert_eq!(Command::OuterMemory { from: 0x1234, len: 59 }.message()[..5], [0x12, 0x12, 0x34, 59, 0]);
    }

    #[test]
    fn an_answer_is_checked() {
        let mut a = [0; PACKET];
        a[1] = 1;
        assert!(Reply::check(&Command::Count { clocks: 1 }, a).is_ok());
        assert!(matches!(Reply::check(&Command::Locked, a), Err(MeterError::Garbled(_))));
        a[0] = 0x83;
        assert!(matches!(Reply::check(&Command::Locked, a), Err(MeterError::Refused(0x83))));
        // No zero at the end, and letters that are none.
        let r = Reply([0xff; PACKET]);
        assert_eq!(r.text(), "?".repeat(62));
        assert_eq!(r.memory(true, 255).len(), 59);
        assert!(r.dome_over().is_err());
    }
}
