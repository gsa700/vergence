//! The far computer's sound: a stream beside the picture's, on an SSH
//! connection of its own (`ssh HOST vergence-remote --sound`). One
//! connection sends in order, so on the picture's the sound would wait behind
//! every large frame.
//!
//! Each side begins with the 4 bytes `VRMS` and the version (u32,
//! big-endian). A host from before there was sound answers with the picture's
//! opening instead: [`Error::NoSound`]. Then messages as the picture's: a type
//! byte, a length (u32, big-endian), that many bytes. The sound is 48 kHz
//! stereo, 16-bit little-endian, in blocks of 10 ms; nothing is sent while
//! the far computer is silent. The viewer says which blocks have come, and
//! the host leaves sound out rather than let more than half a second be on
//! its way: late sound is worse than a gap.
//!
//! Everything from the other side is untrusted, as in proto.rs.

use std::collections::VecDeque;
use std::io::{self, Read, Write};

pub const MAGIC: &[u8; 4] = b"VRMS";
pub const VERSION: u32 = 1;
pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Frames in a block: 10 ms.
pub const BLOCK: usize = 480;
/// The longest message either side accepts (a block is 1,924 bytes).
const MAX_MESSAGE: usize = 64 << 10;
/// The most blocks on their way: half a second.
pub const FLIGHT: u32 = 50;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Bad(&'static str),
    /// The host is a Vergence from before there was sound.
    NoSound,
    Version(u32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Bad(why) => write!(f, "the other side broke the sound protocol: {why}"),
            Error::NoSound => write!(f, "the Vergence there is an older one, which sends no sound"),
            Error::Version(v) => write!(f, "the other side's sound is version {v}, this one's {VERSION}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

/// What the host sends.
#[derive(Debug, Clone, PartialEq)]
pub enum FromHost {
    /// Interleaved samples, a whole number of frames; `seq` counts up.
    Block {
        seq: u32,
        samples: Vec<i16>,
    },
    /// Silence from here to the next block.
    Quiet,
    Bye {
        reason: String,
    },
}

/// What the viewer sends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FromViewer {
    /// Every block up to `seq` has come.
    Heard { seq: u32 },
}

pub fn write_opening(w: &mut impl Write) -> io::Result<()> {
    w.write_all(MAGIC)?;
    w.write_all(&VERSION.to_be_bytes())?;
    w.flush()
}

pub fn read_opening(r: &mut impl Read) -> Result<(), Error> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    if &b[..4] == crate::proto::MAGIC {
        return Err(Error::NoSound);
    }
    if &b[..4] != MAGIC {
        return Err(Error::Bad("not Vergence Remote's sound"));
    }
    match u32::from_be_bytes([b[4], b[5], b[6], b[7]]) {
        VERSION => Ok(()),
        v => Err(Error::Version(v)),
    }
}

/// One write for the whole message: each goes out at once, unbuffered.
fn message_out(w: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    let mut b = Vec::with_capacity(5 + body.len());
    b.push(kind);
    b.extend((body.len() as u32).to_be_bytes());
    b.extend(body);
    w.write_all(&b)?;
    w.flush()
}

fn message_in(r: &mut impl Read) -> Result<(u8, Vec<u8>), Error> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_MESSAGE {
        return Err(Error::Bad("a message too long"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok((head[0], body))
}

fn seq_of(b: &[u8]) -> Result<u32, Error> {
    b.try_into().map(u32::from_be_bytes).map_err(|_| Error::Bad("a message of the wrong length"))
}

impl FromHost {
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        match self {
            FromHost::Block { seq, samples } => {
                let mut b = seq.to_be_bytes().to_vec();
                b.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
                message_out(w, 1, &b)
            }
            FromHost::Quiet => message_out(w, 2, &[]),
            FromHost::Bye { reason } => message_out(w, 3, reason.as_bytes()),
        }
    }

    pub fn read(r: &mut impl Read) -> Result<FromHost, Error> {
        let (kind, body) = message_in(r)?;
        match kind {
            1 => {
                let Some((seq, sound)) = body.split_at_checked(4) else {
                    return Err(Error::Bad("a block without its number"));
                };
                if !sound.len().is_multiple_of(2 * CHANNELS) {
                    return Err(Error::Bad("a block that is not whole frames"));
                }
                let samples = sound.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                Ok(FromHost::Block { seq: seq_of(seq)?, samples })
            }
            2 if body.is_empty() => Ok(FromHost::Quiet),
            3 => match String::from_utf8(body) {
                Ok(reason) => Ok(FromHost::Bye { reason }),
                Err(_) => Err(Error::Bad("text that is not UTF-8")),
            },
            _ => Err(Error::Bad("an unknown message")),
        }
    }
}

impl FromViewer {
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        let FromViewer::Heard { seq } = self;
        message_out(w, 1, &seq.to_be_bytes())
    }

    pub fn read(r: &mut impl Read) -> Result<FromViewer, Error> {
        match message_in(r)? {
            (1, body) => Ok(FromViewer::Heard { seq: seq_of(&body)? }),
            _ => Err(Error::Bad("an unknown message")),
        }
    }
}

const fn ms(n: usize) -> usize {
    RATE as usize / 1000 * n
}

/// Sound that has come and is not yet played: held a moment, so that a block
/// a little late is no gap, and no longer than that. Counted in frames.
///
/// The two computers' clocks differ a little, so what is held would slowly
/// grow or run out: a block is then played one frame shorter or longer.
#[derive(Debug)]
pub struct Held {
    q: VecDeque<i16>,
    /// What to hold while playing. More after each time it ran dry.
    target: usize,
    /// What the output itself buffers, filled first when playing begins.
    output: usize,
    playing: bool,
    quiet: bool,
    /// What is held after each block taken, smoothed.
    level: f32,
    /// Times it ran dry, and frames thrown away for being late.
    pub dry: u32,
    pub late: u64,
}

impl Held {
    const FIRST: usize = ms(30);
    const MOST: usize = ms(150);
    /// Held beyond what is wanted before the oldest is thrown away.
    const SPARE: usize = ms(100);
    /// How far from the target before blocks are made shorter or longer.
    const SLACK: f32 = ms(5) as f32;

    pub fn new(output: std::time::Duration) -> Held {
        let output = (output.as_secs_f64() * RATE as f64) as usize;
        Held {
            q: VecDeque::new(),
            target: Held::FIRST,
            output,
            playing: false,
            quiet: true,
            level: Held::FIRST as f32,
            dry: 0,
            late: 0,
        }
    }

    pub fn frames(&self) -> usize {
        self.q.len() / CHANNELS
    }

    /// A block that came.
    pub fn put(&mut self, samples: &[i16]) {
        self.quiet = false;
        self.q.extend(samples);
        let want = if self.playing { self.target } else { self.target + self.output };
        if self.frames() > want + Held::SPARE {
            let late = self.frames() - want;
            self.q.drain(..late * CHANNELS);
            self.late += late as u64;
            self.level = self.target as f32;
        }
    }

    /// The far computer went silent: what is held is played to its end.
    pub fn quiet(&mut self) {
        self.quiet = true;
    }

    /// The next block to play; None when there is none yet.
    pub fn take(&mut self) -> Option<Vec<i16>> {
        let have = self.frames();
        if !self.playing {
            if have < self.target + self.output && !(self.quiet && have > 0) {
                return None;
            }
            self.playing = true;
            self.level = self.target as f32;
        }
        if have <= BLOCK {
            self.playing = false;
            if !self.quiet {
                self.dry += 1;
                self.target = (self.target + ms(10)).min(Held::MOST);
                return None;
            }
            // The end of the sound, out to a whole block.
            let mut last: Vec<i16> = self.q.drain(..).collect();
            last.resize(BLOCK * CHANNELS, 0);
            return (have > 0).then_some(last);
        }
        let over = self.level - self.target as f32;
        let n = match over {
            _ if self.quiet => BLOCK,
            o if o > Held::SLACK => BLOCK + 1,
            o if o < -Held::SLACK => BLOCK - 1,
            _ => BLOCK,
        };
        let block: Vec<i16> = self.q.drain(..n * CHANNELS).collect();
        self.level += (self.frames() as f32 - self.level) * 0.02;
        Some(stretched(&block, BLOCK))
    }
}

/// `samples` as `to` frames, its first and last kept and the ones between
/// put where they fall.
pub fn stretched(samples: &[i16], to: usize) -> Vec<i16> {
    let from = samples.len() / CHANNELS;
    if from == to || from == 0 || to == 0 {
        return samples.to_vec();
    }
    let step = if to > 1 { (from - 1) as f64 / (to - 1) as f64 } else { 0.0 };
    let mut out = Vec::with_capacity(to * CHANNELS);
    for i in 0..to {
        let at = i as f64 * step;
        let a = (at as usize).min(from - 1);
        let b = (a + 1).min(from - 1);
        for c in 0..CHANNELS {
            let (x, y) = (samples[a * CHANNELS + c] as f64, samples[b * CHANNELS + c] as f64);
            out.push((x + (y - x) * (at - a as f64)).round() as i16);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const OUT: Duration = Duration::from_millis(30);

    fn block(v: i16) -> Vec<i16> {
        vec![v; BLOCK * CHANNELS]
    }

    #[test]
    fn messages_go_and_come_back() {
        let all = [
            FromHost::Block { seq: 7, samples: vec![1, -2, i16::MAX, i16::MIN] },
            FromHost::Quiet,
            FromHost::Bye { reason: "over".into() },
        ];
        let mut b = Vec::new();
        all.iter().for_each(|m| m.write(&mut b).unwrap());
        let mut r = b.as_slice();
        all.iter().for_each(|m| assert_eq!(&FromHost::read(&mut r).unwrap(), m));
        let mut b = Vec::new();
        FromViewer::Heard { seq: 9 }.write(&mut b).unwrap();
        assert_eq!(FromViewer::read(&mut b.as_slice()).unwrap(), FromViewer::Heard { seq: 9 });
    }

    #[test]
    fn what_is_not_the_protocol_is_refused() {
        let mut old = Vec::new();
        crate::proto::write_opening(&mut old).unwrap();
        assert!(matches!(read_opening(&mut old.as_slice()), Err(Error::NoSound)));
        assert!(matches!(read_opening(&mut b"VRMS\0\0\0\x09".as_slice()), Err(Error::Version(9))));
        for bad in [&b"\x01\0\0\0\x02ab"[..], b"\x01\0\0\0\x05abcde", b"\x09\0\0\0\0", b"\x01\xff\xff\xff\xff"] {
            assert!(matches!(FromHost::read(&mut &bad[..]), Err(Error::Bad(_))), "{bad:?}");
        }
        assert!(matches!(FromViewer::read(&mut b"\x01\0\0\0\x01a".as_slice()), Err(Error::Bad(_))));
    }

    #[test]
    fn held_a_moment_then_played_in_order() {
        let mut h = Held::new(OUT);
        for i in 0..5 {
            h.put(&block(i));
            assert_eq!(h.take(), None, "not before enough is held");
        }
        h.put(&block(5));
        for i in 0..5 {
            assert_eq!(h.take().unwrap(), block(i));
        }
    }

    #[test]
    fn running_dry_holds_more_from_then_on_but_silence_does_not() {
        let mut h = Held::new(OUT);
        (0..6).for_each(|_| h.put(&block(1)));
        while h.take().is_some() {}
        assert_eq!((h.dry, h.target), (1, Held::FIRST + ms(10)));
        let mut h = Held::new(OUT);
        (0..6).for_each(|_| h.put(&block(1)));
        h.quiet();
        let mut n = 0;
        while h.take().is_some() {
            n += 1;
        }
        assert_eq!((n, h.dry, h.target, h.frames()), (6, 0, Held::FIRST, 0), "played to its end");
    }

    #[test]
    fn late_sound_is_thrown_away() {
        let mut h = Held::new(OUT);
        (0..100).for_each(|_| h.put(&block(1)));
        assert!(h.frames() <= h.target + h.output + Held::SPARE);
        assert!(h.late > 0);
    }

    #[test]
    fn another_clock_is_kept_up_with() {
        // The far clock 0.05% fast, then as slow, for ten minutes each.
        for every in [2000i64, -2000] {
            let mut h = Held::new(OUT);
            (0..6).for_each(|_| h.put(&block(1)));
            (0..3).for_each(|_| assert!(h.take().is_some()));
            for i in 1..60_000i64 {
                match i % every.abs() == 0 {
                    true if every > 0 => (0..2).for_each(|_| h.put(&block(1))),
                    true => {}
                    false => h.put(&block(1)),
                }
                assert!(h.take().is_some(), "dry at {i}");
            }
            assert_eq!((h.dry, h.late), (0, 0));
        }
    }

    #[test]
    fn stretching_keeps_the_ends() {
        let ramp: Vec<i16> = (0..481).flat_map(|i| [i, -i]).collect();
        let s = stretched(&ramp, 480);
        assert_eq!((s.len(), s[0], s[958], s[959]), (960, 0, 480, -480));
        assert_eq!(stretched(&ramp[..958], 480).len(), 960);
    }
}
