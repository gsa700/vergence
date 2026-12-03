//! Real bus frames, recorded for the compatibility test (app packages
//! milestone 1, step 3).
//!
//! With `VERGENCE_BUS_RECORD=<folder>` the server keeps a few frames of each
//! kind it reads from clients and sends to them, in `bus-<VERSION>.frames`
//! there (at most [`EACH`] of a kind, counted across runs, so a whole display
//! suite can run with it). At a release the file goes into this crate's
//! `tests/fixtures/`, and `tests/compat.rs` replays every file from the bus's
//! floor up: each frame must still decode, and encode again to the bytes it
//! was, with at most new fields after them. That is what a program built for
//! that version needs of a newer server (the protocol grows by addition).
//! Frames that carry descriptors (pictures, pipes) are not kept: they cannot
//! be replayed from a file.
//!
//! The file: frames one after another, each a direction byte (0 from a
//! client, 1 to one), the opcode (u16), the payload's length (u32) and the
//! payload, little-endian.

use std::collections::HashMap;
use std::io::Write;

use crate::wire::Frame;

/// How many frames of one kind (direction and opcode) a file keeps.
pub const EACH: u32 = 3;

/// The longest payload kept (a frame larger than this is skipped).
const LONGEST: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    FromClient = 0,
    ToClient = 1,
}

/// The frames in a recording, in order.
pub fn read(bytes: &[u8]) -> Vec<(Dir, Frame)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 7 <= bytes.len() {
        let dir = match bytes[at] {
            0 => Dir::FromClient,
            1 => Dir::ToClient,
            _ => break,
        };
        let opcode = u16::from_le_bytes([bytes[at + 1], bytes[at + 2]]);
        let len = u32::from_le_bytes([bytes[at + 3], bytes[at + 4], bytes[at + 5], bytes[at + 6]]) as usize;
        let Some(payload) = bytes.get(at + 7..at + 7 + len) else { break };
        out.push((dir, Frame { opcode, payload: payload.to_vec() }));
        at += 7 + len;
    }
    out
}

/// The server's recorder, when `VERGENCE_BUS_RECORD` names a folder.
pub struct Recorder {
    path: std::path::PathBuf,
    counts: HashMap<(Dir, u16), u32>,
}

impl Recorder {
    pub fn from_env() -> Option<Recorder> {
        let dir = std::env::var_os("VERGENCE_BUS_RECORD")?;
        let path = std::path::Path::new(&dir).join(format!("bus-{}.frames", crate::bus::VERSION));
        let mut counts = HashMap::new();
        if let Ok(bytes) = std::fs::read(&path) {
            for (d, f) in read(&bytes) {
                *counts.entry((d, f.opcode)).or_insert(0) += 1;
            }
        }
        Some(Recorder { path, counts })
    }

    /// One frame, if fewer than [`EACH`] of its kind are kept.
    pub fn record(&mut self, dir: Dir, opcode: u16, payload: &[u8]) {
        if payload.len() > LONGEST {
            return;
        }
        let n = self.counts.entry((dir, opcode)).or_insert(0);
        if *n >= EACH {
            return;
        }
        *n += 1;
        let mut rec = Vec::with_capacity(7 + payload.len());
        rec.push(dir as u8);
        rec.extend_from_slice(&opcode.to_le_bytes());
        rec.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        rec.extend_from_slice(payload);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = f.write_all(&rec);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_read_back_and_kinds_are_capped() {
        let dir = std::env::temp_dir().join(format!("vergence-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Recorder { path: dir.join("t.frames"), counts: HashMap::new() };
        for i in 0..5u8 {
            r.record(Dir::FromClient, 7, &[i]);
        }
        r.record(Dir::ToClient, 7, b"hi");
        let frames = read(&std::fs::read(dir.join("t.frames")).unwrap());
        assert_eq!(frames.len(), EACH as usize + 1);
        assert_eq!(frames[0], (Dir::FromClient, Frame { opcode: 7, payload: vec![0] }));
        assert_eq!(frames[EACH as usize], (Dir::ToClient, Frame { opcode: 7, payload: b"hi".to_vec() }));
        // A cut file: whole frames only.
        let bytes = std::fs::read(dir.join("t.frames")).unwrap();
        assert_eq!(read(&bytes[..bytes.len() - 1]).len(), EACH as usize);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
