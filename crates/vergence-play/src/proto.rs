//! What goes between a program and the playing helper on its pipes: a kind
//! byte, a big-endian u32 length, the body (as Hymie's helper and the PDF
//! helper speak). The program asks ([`Ask`], to the helper's standard
//! input); the helper tells ([`Told`], from its standard output) as things
//! happen, unasked. Numbers in a body are little-endian; times are
//! nanoseconds, as GStreamer counts them.

use std::io::{Read, Write};

/// The largest body either side takes: a cover's bytes at most.
pub const MAX_BODY: usize = 32 << 20;

/// What a program asks of the helper.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Fill the window's region this token is for (the server's one-time
    /// token, `EmbedToken`): the pictures go there from now on.
    Join(String),
    Play,
    Pause,
    /// Go to this time. `exact`: to the very picture (slower); otherwise the
    /// nearest one that decodes alone, for a slider being dragged.
    Seek {
        ns: u64,
        exact: bool,
    },
    /// 0 to 1.
    Volume(f32),
    Mute(bool),
    /// Show the subtitles, or not.
    Subtitles(bool),
    Quit,
}

/// What the helper tells the program.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// The file is open and its first picture decoded: how long it is (when
    /// that is known), its pictures' size as shown (none: sound alone),
    /// whether it can be gone through, and whether it has subtitles (its
    /// own, or a file's beside it).
    Info { duration: Option<u64>, video: Option<(u32, u32)>, seekable: bool, subtitles: bool },
    /// The file's own words; empty where it has none.
    Tags { title: String, artist: String, album: String },
    /// A cover picture's bytes as the file keeps them (JPEG, PNG): for the
    /// picture helper to decode, never read here.
    Cover(Vec<u8>),
    /// Where it is, whether it plays, and how many pictures it has shown.
    At { ns: u64, playing: bool, pictures: u64 },
    /// The end was reached; it stays there, paused.
    Ended,
    /// The region is filled (true) or the server refused the token.
    Joined(bool),
    /// The system has no decoder for something in the file: what, in
    /// GStreamer's words ("H.265 decoder").
    Missing(String),
    /// It cannot play: why.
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

/// "Not known" for a time.
const UNKNOWN: u64 = u64::MAX;

impl Ask {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Ask::Join(token) => put(&mut out, b'J', token.as_bytes()),
            Ask::Play => put(&mut out, b'P', &[]),
            Ask::Pause => put(&mut out, b'U', &[]),
            Ask::Seek { ns, exact } => {
                let mut b = ns.to_le_bytes().to_vec();
                b.push(*exact as u8);
                put(&mut out, b'S', &b);
            }
            Ask::Volume(v) => put(&mut out, b'V', &v.to_le_bytes()),
            Ask::Mute(on) => put(&mut out, b'M', &[*on as u8]),
            Ask::Subtitles(on) => put(&mut out, b'T', &[*on as u8]),
            Ask::Quit => put(&mut out, b'Q', &[]),
        }
        out
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Ask> {
        let mut b = Body(body);
        Some(match kind {
            b'J' => Ask::Join(String::from_utf8_lossy(body).into_owned()),
            b'P' => Ask::Play,
            b'U' => Ask::Pause,
            b'S' => Ask::Seek { ns: b.u64()?, exact: b.u8()? != 0 },
            b'V' => Ask::Volume(f32::from_le_bytes(b.take(4)?.try_into().ok()?)),
            b'M' => Ask::Mute(b.u8()? != 0),
            b'T' => Ask::Subtitles(b.u8()? != 0),
            b'Q' => Ask::Quit,
            _ => return None,
        })
    }
}

impl Told {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Told::Info { duration, video, seekable, subtitles } => {
                let mut b = duration.unwrap_or(UNKNOWN).to_le_bytes().to_vec();
                let (w, h) = video.unwrap_or((0, 0));
                b.extend_from_slice(&w.to_le_bytes());
                b.extend_from_slice(&h.to_le_bytes());
                b.push(*seekable as u8);
                b.push(*subtitles as u8);
                put(&mut out, b'I', &b);
            }
            Told::Tags { title, artist, album } => {
                let mut b = Vec::new();
                for s in [title, artist, album] {
                    text(&mut b, s);
                }
                put(&mut out, b'G', &b);
            }
            Told::Cover(bytes) => put(&mut out, b'C', bytes),
            Told::At { ns, playing, pictures } => {
                let mut b = ns.to_le_bytes().to_vec();
                b.push(*playing as u8);
                b.extend_from_slice(&pictures.to_le_bytes());
                put(&mut out, b'A', &b);
            }
            Told::Ended => put(&mut out, b'Z', &[]),
            Told::Joined(ok) => put(&mut out, b'J', &[*ok as u8]),
            Told::Missing(what) => put(&mut out, b'N', what.as_bytes()),
            Told::Failed(why) => put(&mut out, b'E', why.as_bytes()),
        }
        out
    }

    pub fn decode(kind: u8, body: &[u8]) -> Option<Told> {
        let mut b = Body(body);
        Some(match kind {
            b'I' => {
                let duration = Some(b.u64()?).filter(|d| *d != UNKNOWN);
                let (w, h) = (b.u32()?, b.u32()?);
                let (seekable, subtitles) = (b.u8()? != 0, b.u8()? != 0);
                Told::Info { duration, video: (w > 0 && h > 0).then_some((w, h)), seekable, subtitles }
            }
            b'G' => Told::Tags { title: b.text()?, artist: b.text()?, album: b.text()? },
            b'C' => Told::Cover(body.to_vec()),
            b'A' => Told::At { ns: b.u64()?, playing: b.u8()? != 0, pictures: b.u64()? },
            b'Z' => Told::Ended,
            b'J' => Told::Joined(b.u8()? != 0),
            b'N' => Told::Missing(String::from_utf8_lossy(body).into_owned()),
            b'E' => Told::Failed(String::from_utf8_lossy(body).into_owned()),
            _ => return None,
        })
    }
}

/// One frame read whole: its kind and body; None at the pipe's end.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 5];
    match r.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_BODY {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a frame too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some((head[0], body)))
}

/// A frame longer than [`MAX_BODY`] was announced: nothing after it can be read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooLong;

/// Frames taken from bytes as they come (the helper reads its input when
/// poll says so, a piece at a time).
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame, taken out; Err: one longer than [`MAX_BODY`].
    pub fn take(&mut self) -> Result<Option<(u8, Vec<u8>)>, TooLong> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        let len = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > MAX_BODY {
            return Err(TooLong);
        }
        if self.buf.len() < 5 + len {
            return Ok(None);
        }
        let kind = self.buf[0];
        let body = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        Ok(Some((kind, body)))
    }
}

pub fn write(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_and_tellings_come_back_as_sent() {
        let asks = [
            Ask::Join("token-1".into()),
            Ask::Play,
            Ask::Pause,
            Ask::Seek { ns: 90_000_000_000, exact: true },
            Ask::Volume(0.5),
            Ask::Mute(true),
            Ask::Subtitles(false),
            Ask::Quit,
        ];
        let mut frames = Frames::default();
        for a in &asks {
            // A byte at a time: a frame is whole only when all of it is here.
            for b in a.encode() {
                frames.push(&[b]);
            }
        }
        for a in &asks {
            let (kind, body) = frames.take().unwrap().expect("a frame");
            assert_eq!(Ask::decode(kind, &body).as_ref(), Some(a));
        }
        assert_eq!(frames.take(), Ok(None));

        let told = [
            Told::Info { duration: Some(5_000_000_000), video: Some((1920, 1080)), seekable: true, subtitles: true },
            Told::Info { duration: None, video: None, seekable: false, subtitles: false },
            Told::Tags { title: "Río".into(), artist: String::new(), album: "B".into() },
            Told::Cover(vec![1, 2, 3]),
            Told::At { ns: 7, playing: true, pictures: 12 },
            Told::Ended,
            Told::Joined(true),
            Told::Missing("H.265 decoder".into()),
            Told::Failed("no".into()),
        ];
        let mut bytes = Vec::new();
        for t in &told {
            bytes.extend(t.encode());
        }
        let mut r = &bytes[..];
        for t in &told {
            let (kind, body) = read_frame(&mut r).unwrap().expect("a frame");
            assert_eq!(Told::decode(kind, &body).as_ref(), Some(t));
        }
        assert!(read_frame(&mut r).unwrap().is_none());
    }

    #[test]
    fn a_frame_too_long_or_cut_short_is_refused() {
        let mut frames = Frames::default();
        frames.push(&[b'C', 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(frames.take(), Err(TooLong));
        assert_eq!(Ask::decode(b'S', &[1, 2]), None);
        assert_eq!(Told::decode(b'I', &[0; 8]), None);
        assert_eq!(Told::decode(b'?', &[]), None);
    }
}
