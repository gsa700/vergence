//! The Linux reader: open a drive, read its table of contents, and read a track.
//! Whether the drive gives C2 flags is remembered until it is closed.
//! Only a refusal settles a drive that has none. A failed C2 read leaves
//! the question open.
//! Several reads of one track are voted into one. A sample offset is measured
//! from one read of a middle track and the AccurateRip blocks the caller has.
//! The cores check the offsets together, and the measurement can be stopped.
//!
//! The Mac and Windows transports stay in the Avalonia program, and so do its
//! CD-Text and subchannel readers, which came from cdrdao. What this crate
//! reads of the subchannel is written from the MMC standard.
//!
//! What a command sends is separate from how Linux carries it. The table of
//! contents and the audio share one SG_IO call.

mod best;
mod codes;
mod full_toc;
mod offset;
mod read;

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod linux;

pub use best::{Vote, vote};
pub use codes::DiscCodes;
pub use full_toc::{PRE_EMPHASIS, parse};
pub use offset::{
    MeasureHooks, OFFSET_RANGE, OffsetCandidate, OffsetRead, OffsetSearch, measure_offset, offset_key, offset_read,
    read_offset, write_offset,
};
pub use read::{ReadHooks, ReadReport, ReadWindow, RetryStatus, SECTOR_BYTES, SectorState};

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub use linux::{Drive, DriveIdentity, default_device, found_device, identity};

/// Why a read of the drive failed, or why its answer could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveError {
    message: String,
}

impl DriveError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl std::fmt::Display for DriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DriveError {}
