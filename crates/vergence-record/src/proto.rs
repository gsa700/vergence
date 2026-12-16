//! What goes between the server and the recording helper on its pipes: a
//! kind byte, a big-endian u32 length, the body (as the playing helper
//! speaks). The server asks ([`Ask`], to the helper's standard input); the
//! helper tells ([`Told`], on its standard output). Numbers in a body are
//! little-endian; times are nanoseconds on the server's clock, counted from
//! the moment the server reads [`Told::Ready`]: the helper's pipeline (and
//! so its sound) starts just before it says Ready, which keeps the sound
//! and the pictures in step.
//!
//! Descriptors given at the start:
//!
//! - **3: the file written**, opened by the server (the helper opens no
//!   file of the person's): `Screen Recording <date> at <h.m.s>.part`
//!   beside where it goes; the server names it at the end, with the
//!   extension [`Told::Ready`] said.
//! - **4: the frames**, one shared-memory file of [`SLOTS`] pictures, each
//!   `width * height * 4` bytes, XRGB8888 (as the bus's SHM_XRGB8888),
//!   rows packed (stride = width * 4), slot n at `n * width * height * 4`.
//!   It may be empty at the start: the helper maps it at the first picture
//!   sent through it, so the server sizes it only when the pictures go
//!   that way (not when they go as GPU buffers).
//! - **5: the GPU buffers' socket** (recording milestone 2, step 3), a Unix
//!   stream socket: the server sends one [`Buffers`] message on it, its
//!   dmabufs attached (SCM_RIGHTS, with the message's first bytes), when
//!   the helper's [`Told::Ready`] offers [`Gpu`] import and the server can
//!   make buffers it takes. Framed as the pipes are. May be absent (an
//!   older server): then everything goes through descriptor 4.
//!
//! Which way the pictures go is settled after Ready: either the server
//! sends [`Buffers`] on descriptor 5 and the helper answers
//! [`Told::Imported`] (`Ok`: from then [`Ask::Frame`]'s slot names a
//! buffer of the ring; `Err`: shared memory, as before), or it sends no
//! Buffers and the pictures go through descriptor 4. Taken frees a buffer
//! as it frees a slot.
//!
//! A recording goes: [`Ask::Start`]; the helper builds its pipeline and
//! answers [`Told::Ready`] (or [`Told::Failed`]); then [`Ask::Frame`] for
//! each picture that changed (a still screen sends none: the last stays on
//! screen in the file until the next), the slot then the helper's until
//! [`Told::Taken`]; [`Ask::Stop`] with the end's time, then
//! [`Told::Done`] once the file is whole. A slot is written whole: the
//! picture as it was at that time, not only what changed (the server keeps
//! a slot current by copying what changed since that slot was last
//! written). The size is the recording's for its life: a screen that
//! changes mode ends the recording (the server stops it).

use std::io::{Read, Write};

/// The largest body either side takes: words, never pictures.
pub const MAX_BODY: usize = 64 << 10;

/// The pictures in the shared-memory file: the helper keeps the newest
/// until a newer comes, and the encoder may hold another, so with four the
/// server always has one to write while the helper works.
pub const SLOTS: u8 = 4;

/// The most buffers in a [`Buffers`] ring, and planes in a buffer.
pub const MAX_BUFFERS: usize = 8;
pub const MAX_PLANES: usize = 4;

/// DRM's fourcc for XRGB8888 ("XR24"), the ring's usual format.
pub const DRM_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
/// DRM's linear modifier: rows in order, as any device reads them.
pub const MODIFIER_LINEAR: u64 = 0;

/// What the helper's encoder can take straight from the graphics chip:
/// its render node ("/dev/dri/renderD129": the server's buffers must be
/// that device's, or linear and shareable) and the (fourcc, modifier)
/// pairs it imports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub node: String,
    pub formats: Vec<(u32, u64)>,
}

/// One plane of a buffer: where it starts in its dmabuf, its row length in
/// bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plane {
    pub offset: u32,
    pub stride: u32,
}

/// The ring of GPU buffers, sent once on descriptor 5 (server to helper).
/// Every buffer is `width` x `height`, `fourcc` with `modifier`; the
/// dmabufs come with the message, one a plane, buffer by buffer
/// ([`Buffers::fds`] of them), in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buffers {
    pub width: u32,
    pub height: u32,
    pub fourcc: u32,
    pub modifier: u64,
    /// Each buffer's planes.
    pub buffers: Vec<Vec<Plane>>,
}

/// Which formats may be used (decided 2026-12-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formats {
    /// HEVC in MP4 where the graphics chip encodes it, else VP9 in WebM
    /// where it does, else H.264 in MP4.
    Best,
    /// H.264 in MP4 always.
    Compatible,
}

/// What sound goes with the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    None,
    /// What the computer plays (the output's monitor).
    Computer,
    /// The default input.
    Microphone,
    Both,
}

/// What the server asks of the helper.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Build the pipeline for pictures this size, in pixels. `rate`: the
    /// pictures a second the file is at, evenly (the last picture repeated
    /// while the screen is still, extras dropped); 0 = each picture at its
    /// own time, unevenly. The server takes about that many a second.
    Start { width: u32, height: u32, formats: Formats, sound: Sound, rate: u32 },
    /// The slot holds the picture as it was at `ns`. Times only grow.
    Frame { slot: u8, ns: u64 },
    /// The recording ends at `ns` (the last picture lasts until then).
    Stop { ns: u64 },
    /// Leave at once: the file is not finished (the server removes it).
    Quit,
}

/// What the helper tells the server.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// The pipeline is built: the encoder's GStreamer name
    /// ("vah265lpenc"), what it makes ("HEVC"), whether it runs on the
    /// graphics chip, and the file's extension ("mp4", "webm"). `gpu`:
    /// buffers it would take straight from the graphics chip (None: shared
    /// memory only; an older helper never says).
    Ready { encoder: String, codec: String, hardware: bool, extension: String, gpu: Option<Gpu> },
    /// The [`Buffers`] sent on descriptor 5: taken (the pictures come as
    /// buffers of that ring from now), or why not (they come through
    /// shared memory, descriptor 4, as before).
    Imported(Result<(), String>),
    /// The slot may be written again.
    Taken { slot: u8 },
    /// The file is whole: its length in time and in bytes.
    Done { ns: u64, bytes: u64 },
    /// Something is not on this system: what, in words. Before
    /// [`Told::Ready`] it is a part the recording goes on without (the
    /// sound: say so to the person); with no Ready after it, GStreamer
    /// itself is missing and nothing can be recorded.
    Missing(String),
    /// It cannot record (or went wrong part way): why.
    Failed(String),
}

fn put(out: &mut Vec<u8>, kind: u8, body: &[u8]) {
    out.push(kind);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
}

/// A reader over a body: each take fails (None) past its end.
struct Body<'a>(&'a [u8]);

impl<'a> Body<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

impl Formats {
    fn byte(self) -> u8 {
        match self {
            Formats::Best => 0,
            Formats::Compatible => 1,
        }
    }
    fn from_byte(b: u8) -> Option<Formats> {
        Some(match b {
            0 => Formats::Best,
            1 => Formats::Compatible,
            _ => return None,
        })
    }
}

impl Sound {
    fn byte(self) -> u8 {
        match self {
            Sound::None => 0,
            Sound::Computer => 1,
            Sound::Microphone => 2,
            Sound::Both => 3,
        }
    }
    fn from_byte(b: u8) -> Option<Sound> {
        Some(match b {
            0 => Sound::None,
            1 => Sound::Computer,
            2 => Sound::Microphone,
            3 => Sound::Both,
            _ => return None,
        })
    }
}

impl Ask {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Ask::Start { width, height, formats, sound, rate } => {
                let mut b = width.to_le_bytes().to_vec();
                b.extend_from_slice(&height.to_le_bytes());
                b.push(formats.byte());
                b.push(sound.byte());
                b.extend_from_slice(&rate.to_le_bytes());
                put(&mut out, b'S', &b);
            }
            Ask::Frame { slot, ns } => {
                let mut b = vec![*slot];
                b.extend_from_slice(&ns.to_le_bytes());
                put(&mut out, b'F', &b);
            }
            Ask::Stop { ns } => put(&mut out, b'E', &ns.to_le_bytes()),
            Ask::Quit => put(&mut out, b'Q', &[]),
        }
        out
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Ask> {
        let mut b = Body(body);
        Some(match kind {
            b'S' => Ask::Start {
                width: b.u32()?,
                height: b.u32()?,
                formats: Formats::from_byte(b.u8()?)?,
                sound: Sound::from_byte(b.u8()?)?,
                // Added later: a Start without it is at each picture's time.
                rate: b.u32().unwrap_or(0),
            },
            b'F' => Ask::Frame { slot: b.u8()?, ns: b.u64()? },
            b'E' => Ask::Stop { ns: b.u64()? },
            b'Q' => Ask::Quit,
            _ => return None,
        })
    }
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Told::Ready { encoder, codec, hardware, extension, gpu } => {
                let mut b = Vec::new();
                text(&mut b, encoder);
                text(&mut b, codec);
                b.push(*hardware as u8);
                text(&mut b, extension);
                // The GPU part, trailing: an older reader stops before it.
                match gpu {
                    None => b.push(0),
                    Some(g) => {
                        b.push(1);
                        text(&mut b, &g.node);
                        b.extend_from_slice(&(g.formats.len() as u32).to_le_bytes());
                        for (fourcc, modifier) in &g.formats {
                            b.extend_from_slice(&fourcc.to_le_bytes());
                            b.extend_from_slice(&modifier.to_le_bytes());
                        }
                    }
                }
                put(&mut out, b'R', &b);
            }
            Told::Imported(r) => {
                let mut b = vec![r.is_ok() as u8];
                if let Err(why) = r {
                    b.extend_from_slice(why.as_bytes());
                }
                put(&mut out, b'I', &b);
            }
            Told::Taken { slot } => put(&mut out, b'T', &[*slot]),
            Told::Done { ns, bytes } => {
                let mut b = ns.to_le_bytes().to_vec();
                b.extend_from_slice(&bytes.to_le_bytes());
                put(&mut out, b'D', &b);
            }
            Told::Missing(what) => put(&mut out, b'N', what.as_bytes()),
            Told::Failed(why) => put(&mut out, b'X', why.as_bytes()),
        }
        out
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Told> {
        let mut b = Body(body);
        Some(match kind {
            b'R' => {
                let (encoder, codec, hardware, extension) = (b.text()?, b.text()?, b.u8()? != 0, b.text()?);
                // An older helper's Ready ends here: shared memory only.
                let gpu = match b.u8() {
                    Some(1) => {
                        let node = b.text()?;
                        let n = b.u32()? as usize;
                        if n > 256 {
                            return None;
                        }
                        let mut formats = Vec::with_capacity(n);
                        for _ in 0..n {
                            formats.push((b.u32()?, b.u64()?));
                        }
                        Some(Gpu { node, formats })
                    }
                    _ => None,
                };
                Told::Ready { encoder, codec, hardware, extension, gpu }
            }
            b'I' => match b.u8()? {
                1 => Told::Imported(Ok(())),
                _ => Told::Imported(Err(String::from_utf8_lossy(&body[1..]).into_owned())),
            },
            b'T' => Told::Taken { slot: b.u8()? },
            b'D' => Told::Done { ns: b.u64()?, bytes: b.u64()? },
            b'N' => Told::Missing(String::from_utf8_lossy(body).into_owned()),
            b'X' => Told::Failed(String::from_utf8_lossy(body).into_owned()),
            _ => return None,
        })
    }
}

impl Buffers {
    /// The dmabufs that come with the message: one a plane.
    pub fn fds(&self) -> usize {
        self.buffers.iter().map(Vec::len).sum()
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        for v in [self.width, self.height, self.fourcc] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&self.modifier.to_le_bytes());
        b.push(self.buffers.len() as u8);
        for planes in &self.buffers {
            b.push(planes.len() as u8);
            for p in planes {
                b.extend_from_slice(&p.offset.to_le_bytes());
                b.extend_from_slice(&p.stride.to_le_bytes());
            }
        }
        let mut out = Vec::new();
        put(&mut out, b'B', &b);
        out
    }

    /// None for anything but a well-formed ring within the limits.
    pub fn decode(kind: u8, body: &[u8]) -> Option<Buffers> {
        if kind != b'B' {
            return None;
        }
        let mut b = Body(body);
        let (width, height, fourcc, modifier) = (b.u32()?, b.u32()?, b.u32()?, b.u64()?);
        let count = b.u8()? as usize;
        if count == 0 || count > MAX_BUFFERS || width == 0 || height == 0 {
            return None;
        }
        let mut buffers = Vec::with_capacity(count);
        for _ in 0..count {
            let n = b.u8()? as usize;
            if n == 0 || n > MAX_PLANES {
                return None;
            }
            let mut planes = Vec::with_capacity(n);
            for _ in 0..n {
                planes.push(Plane { offset: b.u32()?, stride: b.u32()? });
            }
            buffers.push(planes);
        }
        Some(Buffers { width, height, fourcc, modifier, buffers })
    }
}

/// One message read whole: its kind and body; None at the pipe's end.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 5];
    match r.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let n = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if n > MAX_BODY {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a body past the limit"));
    }
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    Ok(Some((head[0], body)))
}

/// Write one message and flush it.
pub fn write(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

/// A slot's place in the shared-memory file, in bytes.
pub fn slot_offset(width: u32, height: u32, slot: u8) -> usize {
    slot as usize * slot_len(width, height)
}

/// One picture's bytes.
pub fn slot_len(width: u32, height: u32) -> usize {
    width as usize * height as usize * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask_round(a: Ask) {
        let bytes = a.encode();
        let (k, body) = read_frame(&mut &bytes[..]).unwrap().unwrap();
        assert_eq!(Ask::decode(k, &body), Some(a));
    }

    fn told_round(t: Told) {
        let bytes = t.encode();
        let (k, body) = read_frame(&mut &bytes[..]).unwrap().unwrap();
        assert_eq!(Told::decode(k, &body), Some(t));
    }

    #[test]
    fn every_message_goes_and_comes_back() {
        ask_round(Ask::Start { width: 2560, height: 1600, formats: Formats::Best, sound: Sound::Both, rate: 30 });
        ask_round(Ask::Start { width: 1, height: 1, formats: Formats::Compatible, sound: Sound::None, rate: 0 });
        ask_round(Ask::Frame { slot: 1, ns: 16_666_667 });
        ask_round(Ask::Stop { ns: u64::MAX - 1 });
        ask_round(Ask::Quit);
        told_round(Told::Ready {
            encoder: "vah265lpenc".into(),
            codec: "HEVC".into(),
            hardware: true,
            extension: "mp4".into(),
            gpu: None,
        });
        told_round(Told::Taken { slot: 0 });
        told_round(Told::Done { ns: 5_000_000_000, bytes: 44_879_498 });
        told_round(Told::Missing("pulsesrc".into()));
        told_round(Told::Failed("no encoder".into()));
    }

    #[test]
    fn the_gpu_offer_and_its_answer_go_and_come_back() {
        let gpu = Gpu {
            node: "/dev/dri/renderD129".into(),
            formats: vec![(DRM_XRGB8888, MODIFIER_LINEAR), (DRM_XRGB8888, 0x0100_0000_0000_0004)],
        };
        told_round(Told::Ready {
            encoder: "vah265lpenc".into(),
            codec: "HEVC".into(),
            hardware: true,
            extension: "mp4".into(),
            gpu: Some(gpu),
        });
        told_round(Told::Imported(Ok(())));
        told_round(Told::Imported(Err("vapostproc is not here".into())));
        assert_eq!(&DRM_XRGB8888.to_le_bytes(), b"XR24");
    }

    #[test]
    fn an_older_helpers_ready_offers_no_gpu() {
        // Ready as step 1's helper wrote it: nothing after the extension.
        let mut b = Vec::new();
        text(&mut b, "openh264enc");
        text(&mut b, "H.264");
        b.push(0);
        text(&mut b, "mp4");
        let t = Told::decode(b'R', &b).unwrap();
        assert!(matches!(t, Told::Ready { gpu: None, .. }), "{t:?}");
    }

    #[test]
    fn a_ring_goes_and_comes_back_and_a_strange_one_is_refused() {
        let ring = Buffers {
            width: 5120,
            height: 2880,
            fourcc: DRM_XRGB8888,
            modifier: MODIFIER_LINEAR,
            buffers: (0..4).map(|_| vec![Plane { offset: 0, stride: 5120 * 4 }]).collect(),
        };
        assert_eq!(ring.fds(), 4);
        let bytes = ring.encode();
        let (k, body) = read_frame(&mut &bytes[..]).unwrap().unwrap();
        assert_eq!(Buffers::decode(k, &body), Some(ring.clone()));
        let none = Buffers { buffers: vec![], ..ring.clone() }.encode();
        let (k, body) = read_frame(&mut &none[..]).unwrap().unwrap();
        assert_eq!(Buffers::decode(k, &body), None, "no buffers");
        let many =
            Buffers { buffers: vec![vec![Plane { offset: 0, stride: 4 }]; MAX_BUFFERS + 1], ..ring.clone() }.encode();
        let (k, body) = read_frame(&mut &many[..]).unwrap().unwrap();
        assert_eq!(Buffers::decode(k, &body), None, "too many");
        assert_eq!(Buffers::decode(b'R', &body), None, "not a ring");
    }

    #[test]
    fn a_start_from_before_the_rate_is_at_each_pictures_time() {
        let old = [0x00, 0x0a, 0, 0, 0xa0, 0x05, 0, 0, 0, 3];
        assert_eq!(
            Ask::decode(b'S', &old),
            Some(Ask::Start { width: 2560, height: 1440, formats: Formats::Best, sound: Sound::Both, rate: 0 })
        );
    }

    #[test]
    fn a_short_or_strange_body_is_refused() {
        assert_eq!(Ask::decode(b'S', &[0; 9]), None);
        assert_eq!(Ask::decode(b'S', &[1, 0, 0, 0, 1, 0, 0, 0, 7, 0]), None, "no such formats");
        assert_eq!(Ask::decode(b'F', &[0]), None);
        assert_eq!(Ask::decode(b'?', &[]), None);
        assert_eq!(Told::decode(b'R', &[200, 0, 0, 0]), None);
        let mut long = vec![b'F'];
        long.extend_from_slice(&((MAX_BODY + 1) as u32).to_be_bytes());
        assert!(read_frame(&mut &long[..]).is_err());
    }

    #[test]
    fn slots_follow_each_other() {
        assert_eq!(slot_len(2560, 1600), 16_384_000);
        assert_eq!(slot_offset(2560, 1600, 1), 16_384_000);
        assert_eq!(slot_offset(2560, 1600, 0), 0);
    }
}
