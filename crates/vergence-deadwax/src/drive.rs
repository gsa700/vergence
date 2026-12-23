//! The Linux reader: open a drive and read its table of contents.
//!
//! The Mac and Windows transports stay in the Avalonia program. CD-Text and
//! the Q subchannel came from cdrdao and stay out of this crate; they get
//! their own GPL-2.0-or-later crate when a read needs them.
//!
//! What a command sends is separate from how Linux carries it, so a later
//! read of audio can use the same SG_IO call.

mod full_toc;

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod linux;

pub use full_toc::parse;

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub use linux::{Drive, DriveIdentity, default_device, found_device, identity};

/// Why a read of the drive failed, or why its answer was not a table of contents.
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
