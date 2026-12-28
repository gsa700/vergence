//! Writers for a partition table (GPT, or an MBR for older devices) and for
//! FAT32 and exFAT volumes.
//!
//! Each writer is given something that can write and seek, the size of that
//! medium in bytes, and the sector size (512 or 4096). It never opens a
//! device and never takes a path. Sizes are checked before anything is
//! written: a medium that is too small, a sector size that is not one of
//! those two, or a label the format does not allow is an error, not a panic.
//!
//! The layouts follow the published specifications: UEFI for GPT, Microsoft's
//! FAT specification for FAT32, and Microsoft's exFAT specification.

mod crc32;
mod exfat;
mod fat32;
mod gpt;
mod mbr;
mod within;

pub use exfat::write_exfat;
pub use fat32::write_fat32;
pub use gpt::{Partition, write_gpt};
pub use mbr::{MBR_EXFAT, MBR_FAT32, write_mbr};
pub use within::Within;

/// Why a write did not happen, or could not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Sector size is not 512 or 4096, or the byte size is not a whole number of sectors.
    BadSectorSize,
    /// The medium is too small for the structures the format needs.
    TooSmall,
    /// A size or offset does not fit the format's fields.
    Overflow,
    /// The label is longer than the format allows, or has a character it refuses.
    BadLabel,
    /// A partition is empty, outside the usable area, overlapping, or badly named.
    BadPartition,
    /// A GUID is missing or not of the form 8-4-4-4-12 hex.
    BadGuid,
    /// The underlying writer failed: the kind of failure, and the system's number for it.
    Io(std::io::ErrorKind, Option<i32>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::BadSectorSize => "sector size must be 512 or 4096, and the size a whole number of sectors",
            Error::TooSmall => "the medium is too small",
            Error::Overflow => "a size does not fit",
            Error::BadLabel => "the label is not allowed",
            Error::BadPartition => "a partition is not allowed",
            Error::BadGuid => "a GUID is not allowed",
            Error::Io(..) => "the write failed",
        })
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.kind(), e.raw_os_error())
    }
}

pub(crate) fn check_sector(bytes: u64, sector_size: u32) -> Result<u64, Error> {
    if sector_size != 512 && sector_size != 4096 {
        return Err(Error::BadSectorSize);
    }
    if bytes == 0 || !bytes.is_multiple_of(u64::from(sector_size)) {
        return Err(Error::BadSectorSize);
    }
    Ok(bytes / u64::from(sector_size))
}

pub(crate) fn write_at<W: std::io::Write + std::io::Seek>(w: &mut W, at: u64, buf: &[u8]) -> Result<(), Error> {
    w.seek(std::io::SeekFrom::Start(at))?;
    w.write_all(buf)?;
    Ok(())
}

/// Write `len` zero bytes, in pieces of at most 1 MiB. A large FAT must not
/// be built as one buffer: the caller may be a root process.
pub(crate) fn write_zeros<W: std::io::Write + std::io::Seek>(w: &mut W, at: u64, len: u64) -> Result<(), Error> {
    const CHUNK: usize = 1024 * 1024;
    let zeros = vec![0u8; CHUNK];
    let mut off = at;
    let mut left = len;
    while left > 0 {
        let n = (left as usize).min(CHUNK);
        write_at(w, off, &zeros[..n])?;
        off += n as u64;
        left -= n as u64;
    }
    Ok(())
}

pub(crate) fn put_u16(buf: &mut [u8], at: usize, v: u16) {
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn put_u32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

pub(crate) fn put_u64(buf: &mut [u8], at: usize, v: u64) {
    buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// A GUID in the text form, as 16 bytes in RFC 4122 order.
pub fn parse_guid(text: &str) -> Result<[u8; 16], Error> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::BadGuid);
    }
    if text.len() == 36 {
        let b = text.as_bytes();
        if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
            return Err(Error::BadGuid);
        }
    } else if text.len() != 32 {
        return Err(Error::BadGuid);
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| Error::BadGuid)?;
    }
    if out == [0; 16] {
        return Err(Error::BadGuid);
    }
    Ok(out)
}

/// RFC 4122 bytes to the mixed-endian form GPT stores.
pub(crate) fn guid_on_disk(g: &[u8; 16]) -> [u8; 16] {
    let mut o = *g;
    o[0..4].reverse();
    o[4..6].reverse();
    o[6..8].reverse();
    o
}

#[cfg(test)]
mod tests;
