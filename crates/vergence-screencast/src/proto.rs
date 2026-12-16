//! What goes between the server and the screen sharing helper on its pipes,
//! framed as the recording helper's (vergence_record::proto::read_frame and
//! write: a kind byte, a big-endian u32 length, little-endian numbers).
//!
//! Descriptor 3 is the shared pictures: [`SLOTS`] of them, each
//! `width * height * 4` bytes, XRGB8888 (BGRx in memory), rows packed, as
//! the recording helper's. The server asks [`Ask::Start`] with the size;
//! the helper publishes its node and tells [`Told::Ready`] with its id (the
//! program reads that node). Then [`Ask::Frame`] each time the screen
//! changes: the slot is the helper's until it says [`Told::Taken`] (it
//! keeps the newest, to send again while the screen is still). The size is
//! the share's for its life.

pub use vergence_record::proto::{read_frame, slot_len, slot_offset, write};

pub const SLOTS: u8 = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Start {
        width: u32,
        height: u32,
    },
    Frame {
        slot: u8,
    },
    /// Leave: the node goes with the helper.
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// The node is published: its id in PipeWire.
    Ready {
        node: u32,
    },
    Taken {
        slot: u8,
    },
    /// What this system lacks ("libpipewire", "a PipeWire running").
    Missing(String),
    Failed(String),
}

fn put(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Ask {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Ask::Start { width, height } => {
                let mut b = width.to_le_bytes().to_vec();
                b.extend_from_slice(&height.to_le_bytes());
                put(b'S', &b)
            }
            Ask::Frame { slot } => put(b'F', &[*slot]),
            Ask::Quit => put(b'Q', &[]),
        }
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Ask> {
        Some(match kind {
            b'S' => Ask::Start { width: u32_at(body, 0)?, height: u32_at(body, 4)? },
            b'F' => Ask::Frame { slot: *body.first()? },
            b'Q' => Ask::Quit,
            _ => return None,
        })
    }
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Told::Ready { node } => put(b'R', &node.to_le_bytes()),
            Told::Taken { slot } => put(b'T', &[*slot]),
            Told::Missing(w) => put(b'N', w.as_bytes()),
            Told::Failed(w) => put(b'X', w.as_bytes()),
        }
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Told> {
        Some(match kind {
            b'R' => Told::Ready { node: u32_at(body, 0)? },
            b'T' => Told::Taken { slot: *body.first()? },
            b'N' => Told::Missing(String::from_utf8_lossy(body).into_owned()),
            b'X' => Told::Failed(String::from_utf8_lossy(body).into_owned()),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_goes_and_comes_back() {
        for a in [Ask::Start { width: 2560, height: 1440 }, Ask::Frame { slot: 1 }, Ask::Quit] {
            let bytes = a.encode();
            let (k, body) = read_frame(&mut &bytes[..]).unwrap().unwrap();
            assert_eq!(Ask::decode(k, &body), Some(a));
        }
        for t in
            [Told::Ready { node: 77 }, Told::Taken { slot: 0 }, Told::Missing("x".into()), Told::Failed("y".into())]
        {
            let bytes = t.encode();
            let (k, body) = read_frame(&mut &bytes[..]).unwrap().unwrap();
            assert_eq!(Told::decode(k, &body), Some(t));
        }
        assert_eq!(Ask::decode(b'S', &[1, 0, 0]), None);
    }
}
