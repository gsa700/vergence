//! Long jobs on files, as the bus tells them (version 78): copies, moves,
//! archives, downloads. Each program does its own work and reports it here;
//! the server keeps one list for the session and, for each drive that people
//! pull out, whose turn it is to write to it (two at once make a stick many
//! times slower). Programs that show the list pass on what the person asks.
//!
//! A job here is words and numbers: nothing in it is a path to act on. The
//! server alone keeps where a job's file is, to open it for the person.

use crate::wire::{Decoder, Encoder, WireError};

/// The bus version that brought them.
pub const TRANSFERS: u32 = 78;

/// The bus version that brought what a download needs: a second stage
/// ([`Say::Stage`]), and the file it leaves ([`Say::File`]).
pub const DOWNLOADS: u32 = 79;

/// The bus version in which one that failed can be tried again ([`Say::Again`]).
pub const AGAIN: u32 = 80;

/// The most bytes of the path of a file a job leaves.
pub const MAX_PATH: usize = 4096;

/// The most jobs one list has, and the most bytes of each of a job's words:
/// what is longer is cut, so that a list fits in a frame.
pub const MAX_JOBS: usize = 40;
pub const MAX_WORDS: usize = 240;
/// The most drives one job writes to.
pub const MAX_ONTO: usize = 4;

/// `s` cut to [`MAX_WORDS`], between two letters.
pub fn clipped(s: &str) -> String {
    if s.len() <= MAX_WORDS {
        return s.to_string();
    }
    let mut end = MAX_WORDS - '…'.len_utf8();
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// How a job stands. Values are fixed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    /// For its turn at a drive.
    Waiting,
    Paused,
    /// Over, and everything is where it was to go.
    Done,
    Failed,
    Canceled,
}

impl State {
    pub fn over(self) -> bool {
        matches!(self, State::Done | State::Failed | State::Canceled)
    }

    fn to_wire(self) -> u8 {
        match self {
            State::Running => 1,
            State::Waiting => 2,
            State::Paused => 3,
            State::Done => 4,
            State::Failed => 5,
            State::Canceled => 6,
        }
    }

    fn from_wire(v: u8) -> Result<State, WireError> {
        Ok(match v {
            1 => State::Running,
            2 => State::Waiting,
            3 => State::Paused,
            4 => State::Done,
            5 => State::Failed,
            6 => State::Canceled,
            _ => return Err(WireError::BadValue("job state")),
        })
    }
}

/// What a program says of a job of its own, by a number it chose.
#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    /// It is to begin. The answer is an [`Ask::Go`], at once or after an
    /// [`Ask::Wait`]: nothing is written before it.
    Begin(Begin),
    /// How far it is, a few times a second at most.
    At(At),
    /// It is over (Done, Failed or Canceled), and why if it failed.
    End { how: State, why: String, notice: String },
    /// Its first stage is over, and from now on it writes to these drives:
    /// answered as Begin is, and nothing is written to them before the Go
    /// (version 79). What was said of how far it is counts for the first.
    Stage { way: String, onto: Vec<String>, drive: String },
    /// The file it leaves, said before its end: the person can open it from
    /// the list, or only see where it is (version 79). The job then stays in
    /// the list until it is cleared.
    File { path: String, opens: bool },
    /// It can be tried again if it fails, said before its end (version 80).
    /// The program then stays connected: asked to ([`Ask::Again`]), it begins
    /// the job anew under the same number. It takes the offer back by an end
    /// with Canceled.
    Again,
}

/// A job as its program announces it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Begin {
    /// What: a file's name, "11 items".
    pub title: String,
    /// "Copying from Downloads to USB".
    pub way: String,
    /// The drives it writes to that people pull out, as the system names the
    /// whole disk ("sdb"); one job at a time writes to each.
    pub onto: Vec<String>,
    /// That drive's name for people, for "Waiting for USB".
    pub drive: String,
    /// It can be paused.
    pub pauses: bool,
    /// The window that shows jobs opens for it by itself.
    pub opens: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct At {
    /// Bytes where they are to go, and in all (0: not known).
    pub done: u64,
    pub total: u64,
    /// What it is at now, and how many are left after it (0: not counted).
    pub now: String,
    pub left: u32,
    /// All is copied, and the drive is still writing.
    pub finishing: bool,
}

/// What the server asks of a job's program. A value from a newer server is
/// `Other`, to be passed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Its turn: begin, or go on.
    Go,
    /// Not yet; Go follows.
    Wait,
    Pause,
    Cancel,
    /// One that failed is to begin anew, as offered ([`Say::Again`]).
    Again,
    /// Nobody wants that any more: it is out of the list.
    Over,
    Other(u8),
}

impl Ask {
    fn to_wire(self) -> u8 {
        match self {
            Ask::Go => 1,
            Ask::Wait => 2,
            Ask::Pause => 3,
            Ask::Cancel => 4,
            Ask::Again => 5,
            Ask::Over => 6,
            Ask::Other(v) => v,
        }
    }

    fn from_wire(v: u8) -> Ask {
        match v {
            1 => Ask::Go,
            2 => Ask::Wait,
            3 => Ask::Pause,
            4 => Ask::Cancel,
            5 => Ask::Again,
            6 => Ask::Over,
            v => Ask::Other(v),
        }
    }
}

/// What a person asks of the list, through a program that shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Pause,
    GoOn,
    Cancel,
    /// Out of the list, one that is over; with no job named, all of those.
    Clear,
    /// The window that shows the list brought forward, if one is open.
    Show,
    /// The file a job left opened, or shown in FileView (version 79).
    Open,
    Reveal,
    /// One that failed tried again (version 80).
    Again,
}

impl Act {
    fn to_wire(self) -> u8 {
        match self {
            Act::Pause => 1,
            Act::GoOn => 2,
            Act::Cancel => 3,
            Act::Clear => 4,
            Act::Show => 5,
            Act::Open => 6,
            Act::Reveal => 7,
            Act::Again => 8,
        }
    }

    fn from_wire(v: u8) -> Result<Act, WireError> {
        Ok(match v {
            1 => Act::Pause,
            2 => Act::GoOn,
            3 => Act::Cancel,
            4 => Act::Clear,
            5 => Act::Show,
            6 => Act::Open,
            7 => Act::Reveal,
            8 => Act::Again,
            _ => return Err(WireError::BadValue("job action")),
        })
    }
}

/// That a job left a file, and whether it can be opened from the list (a
/// program is only shown where it is).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaves {
    pub id: u32,
    pub opens: bool,
}

/// A job in the server's list.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// Its number in the list.
    pub id: u32,
    pub title: String,
    pub way: String,
    pub drive: String,
    pub pauses: bool,
    pub state: State,
    pub at: At,
    /// Bytes a second of late, and the seconds left at that (0: not known).
    pub speed: u64,
    pub left: u32,
    pub why: String,
    /// When it ended (seconds since 1970; 0: it has not).
    pub ended: u64,
}

impl Act {
    pub(crate) fn since(self) -> u32 {
        match self {
            Act::Again => AGAIN,
            Act::Open | Act::Reveal => DOWNLOADS,
            _ => TRANSFERS,
        }
    }
}

fn put_onto(e: &mut Encoder, onto: &[String]) {
    e.count(onto.len());
    for d in onto {
        e.str(d);
    }
}

fn get_onto(d: &mut Decoder) -> Result<Vec<String>, WireError> {
    let n = d.count(4)?;
    if n > MAX_ONTO {
        return Err(WireError::BadValue("a job's drives"));
    }
    (0..n).map(|_| d.str()).collect()
}

impl Say {
    pub(crate) fn since(&self) -> u32 {
        match self {
            Say::Again => AGAIN,
            Say::Stage { .. } | Say::File { .. } => DOWNLOADS,
            _ => TRANSFERS,
        }
    }

    pub(crate) fn encode(&self, e: &mut Encoder) {
        match self {
            Say::Begin(b) => {
                e.u8(1).str(&b.title).str(&b.way);
                put_onto(e, &b.onto);
                e.str(&b.drive).bool(b.pauses).bool(b.opens);
            }
            Say::At(at) => {
                e.u8(2);
                at.encode(e);
            }
            Say::End { how, why, notice } => {
                e.u8(3).u8(how.to_wire()).str(why).str(notice);
            }
            Say::Stage { way, onto, drive } => {
                e.u8(4).str(way);
                put_onto(e, onto);
                e.str(drive);
            }
            Say::File { path, opens } => {
                e.u8(5).str(path).bool(*opens);
            }
            Say::Again => {
                e.u8(6);
            }
        }
    }

    pub(crate) fn decode(d: &mut Decoder) -> Result<Say, WireError> {
        Ok(match d.u8()? {
            1 => {
                let (title, way, onto) = (d.str()?, d.str()?, get_onto(d)?);
                Say::Begin(Begin { title, way, onto, drive: d.str()?, pauses: d.bool()?, opens: d.bool()? })
            }
            2 => Say::At(At::decode(d)?),
            3 => {
                let how = State::from_wire(d.u8()?)?;
                if !how.over() {
                    return Err(WireError::BadValue("a job's end"));
                }
                Say::End { how, why: d.str()?, notice: d.str()? }
            }
            4 => Say::Stage { way: d.str()?, onto: get_onto(d)?, drive: d.str()? },
            5 => Say::File { path: d.str()?, opens: d.bool()? },
            6 => Say::Again,
            _ => return Err(WireError::BadValue("what a job says")),
        })
    }
}

impl At {
    fn encode(&self, e: &mut Encoder) {
        e.u64(self.done).u64(self.total).str(&self.now).u32(self.left).bool(self.finishing);
    }

    fn decode(d: &mut Decoder) -> Result<At, WireError> {
        Ok(At { done: d.u64()?, total: d.u64()?, now: d.str()?, left: d.u32()?, finishing: d.bool()? })
    }
}

impl Job {
    /// The fewest bytes one takes: five strings, and the numbers.
    pub(crate) const LEAST: usize = 5 * 4 + 47;

    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.u32(self.id).str(&self.title).str(&self.way).str(&self.drive).bool(self.pauses).u8(self.state.to_wire());
        self.at.encode(e);
        e.u64(self.speed).u32(self.left).str(&self.why).u64(self.ended);
    }

    pub(crate) fn decode(d: &mut Decoder) -> Result<Job, WireError> {
        Ok(Job {
            id: d.u32()?,
            title: d.str()?,
            way: d.str()?,
            drive: d.str()?,
            pauses: d.bool()?,
            state: State::from_wire(d.u8()?)?,
            at: At::decode(d)?,
            speed: d.u64()?,
            left: d.u32()?,
            why: d.str()?,
            ended: d.u64()?,
        })
    }
}

pub(crate) fn put_leaves(e: &mut Encoder, files: &[Leaves]) {
    e.count(files.len());
    for f in files {
        e.u32(f.id).bool(f.opens);
    }
}

/// None from a server older than they are.
pub(crate) fn get_leaves(d: &mut Decoder) -> Result<Vec<Leaves>, WireError> {
    if d.at_end() {
        return Ok(Vec::new());
    }
    let n = d.count(5)?;
    (0..n).map(|_| Ok(Leaves { id: d.u32()?, opens: d.bool()? })).collect()
}

pub(crate) fn put_ids(e: &mut Encoder, ids: &[u32]) {
    e.count(ids.len());
    for id in ids {
        e.u32(*id);
    }
}

/// None from a server older than they are.
pub(crate) fn get_ids(d: &mut Decoder) -> Result<Vec<u32>, WireError> {
    if d.at_end() {
        return Ok(Vec::new());
    }
    let n = d.count(4)?;
    (0..n).map(|_| d.u32()).collect()
}

pub(crate) fn put_ask(e: &mut Encoder, a: Ask) {
    e.u8(a.to_wire());
}

pub(crate) fn get_ask(d: &mut Decoder) -> Result<Ask, WireError> {
    Ok(Ask::from_wire(d.u8()?))
}

pub(crate) fn put_act(e: &mut Encoder, a: Act) {
    e.u8(a.to_wire());
}

pub(crate) fn get_act(d: &mut Decoder) -> Result<Act, WireError> {
    Act::from_wire(d.u8()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::ServerMsg;

    #[test]
    fn the_longest_list_fits_a_frame() {
        let long = clipped(&"é".repeat(400));
        assert!(long.len() <= MAX_WORDS && long.ends_with('…'));
        assert_eq!(clipped("short"), "short");
        let at = At { done: u64::MAX, total: u64::MAX, now: long.clone(), left: u32::MAX, finishing: true };
        let job = Job {
            id: 1,
            title: long.clone(),
            way: long.clone(),
            drive: long.clone(),
            pauses: true,
            state: State::Failed,
            at,
            speed: u64::MAX,
            left: u32::MAX,
            why: long,
            ended: u64::MAX,
        };
        let m = ServerMsg::Transfers {
            serial: 0,
            jobs: vec![job; MAX_JOBS],
            files: vec![Leaves { id: 1, opens: true }; MAX_JOBS],
            again: vec![1; MAX_JOBS],
        };
        assert!(m.encode().is_ok());
    }
}
