//! One partition's bytes, written through the whole disk.

use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};

/// `len` bytes of `inner` from `start`, as a medium of its own: position 0 is
/// `start`, and nothing outside is written or read.
pub struct Within<'a, W> {
    inner: &'a mut W,
    start: u64,
    len: u64,
    at: u64,
}

impl<'a, W> Within<'a, W> {
    pub fn new(inner: &'a mut W, start: u64, len: u64) -> Self {
        Within { inner, start, len, at: 0 }
    }

    /// How much of `n` bytes there is room for from here.
    fn room(&self, n: usize) -> usize {
        usize::try_from(self.len.saturating_sub(self.at)).map_or(n, |r| r.min(n))
    }
}

impl<W: Write + Seek> Write for Within<'_, W> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        if self.room(buf.len()) < buf.len() {
            return Err(Error::new(ErrorKind::InvalidInput, "past the partition's end"));
        }
        self.inner.seek(SeekFrom::Start(self.start + self.at))?;
        let n = self.inner.write(buf)?;
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> Result<()> {
        self.inner.flush()
    }
}

impl<W: Read + Seek> Read for Within<'_, W> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = self.room(buf.len());
        self.inner.seek(SeekFrom::Start(self.start + self.at))?;
        let n = self.inner.read(&mut buf[..n])?;
        self.at += n as u64;
        Ok(n)
    }
}

impl<W> Seek for Within<'_, W> {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        };
        self.at = to.ok_or_else(|| Error::new(ErrorKind::InvalidInput, "before the partition's start"))?;
        Ok(self.at)
    }
}
