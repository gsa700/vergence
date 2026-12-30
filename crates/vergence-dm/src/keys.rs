//! The saved passwords' service (vergence-keys), as vdm and the server see it:
//! the private channel vdm hands a typed password down, and the socket the
//! person's programs connect to. The service itself is in crates/vergence-keys,
//! the one place that calls libsodium.
//!
//! Two rules hold here. **Nobody waits for the service**: its owner can stop it
//! (SIGSTOP), its queue then fills, and a send that waited would stop vdm for
//! everyone, or the lock; so a send goes at once or fails. **A failure means
//! the store stays closed**, never that a login or an unlock fails.
//!
//! The channel keeps messages whole (SOCK_SEQPACKET). The first byte of each is
//! [CHANNEL]: an update can leave an older vdm beside a newer service.
//!
//! What the Passwords window says to the service is in [window]. A secret it asks
//! for takes vdm's yes, each time: the service sends a [Want], vdm asks the
//! person, and sends the number back. Making a store, and changing its password,
//! have a line of their own between the check's process and the service
//! ([Message::Talk]), so vdm itself never holds what was typed nor the recovery key.

use crate::secret::{self, Secret};
use crate::sys::LockedPage;
use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use vergence_protocol::sock;
use window::Part;

pub mod run;
pub mod window;

/// The socket's version for a display server's words and the state.
pub const VERSION: u8 = 1;
/// The private channel's. Apart from the socket's: a display server from before
/// an update still has to be heard when it says that it locked.
const CHANNEL: u8 = 3;

/// Where each person's socket is, by uid: root's folder, so nobody can put
/// another in its place.
#[cfg(target_os = "linux")]
pub const DIR: &str = "/run/vdm/keys";
#[cfg(not(target_os = "linux"))]
pub const DIR: &str = "/var/run/vdm/keys";

pub fn socket(uid: u32) -> PathBuf {
    std::path::Path::new(DIR).join(uid.to_string())
}

/// The descriptors the service is started with.
pub const LISTENER_FD: RawFd = 3;
pub const CHANNEL_FD: RawFd = 4;

pub const ACCOUNT_KEY: usize = 32;
/// PAM may ask for more than the password; which was it is not said.
pub const ANSWERS: usize = 3;

unsafe extern "C" {
    fn socketpair(domain: c_int, kind: c_int, protocol: c_int, fds: *mut [c_int; 2]) -> c_int;
    fn send(fd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn clock_gettime(clock: c_int, ts: *mut [i64; 2]) -> c_int;
}

const AF_UNIX: c_int = 1;
const SOCK_SEQPACKET: c_int = 5;
#[cfg(target_os = "linux")]
mod n {
    use std::ffi::c_int;
    pub const SOCK_CLOEXEC: c_int = 0o2000000;
    pub const SOCK_NONBLOCK: c_int = 0o4000;
    pub const MSG_NOSIGNAL: c_int = 0x4000;
    pub const CLOCK_BOOTTIME: c_int = 7;
}
#[cfg(not(target_os = "linux"))]
mod n {
    use std::ffi::c_int;
    pub const SOCK_CLOEXEC: c_int = 0x1000_0000;
    pub const SOCK_NONBLOCK: c_int = 0x2000_0000;
    pub const MSG_NOSIGNAL: c_int = 0x2_0000;
    pub const CLOCK_BOOTTIME: c_int = 5;
}

/// Nanoseconds on the clock that runs through sleep, the same in every process.
pub fn now() -> u64 {
    let mut ts = [0i64; 2];
    // SAFETY: a struct timespec (two 64-bit fields) we own.
    if unsafe { clock_gettime(n::CLOCK_BOOTTIME, &mut ts) } != 0 {
        return 0;
    }
    ts[0].max(0) as u64 * 1_000_000_000 + ts[1].max(0) as u64
}

/// The two ends of a new channel, both closed when another program is run.
/// Neither ever waits.
pub fn channel() -> io::Result<(Channel, Channel)> {
    let mut fds = [0; 2];
    // SAFETY: an array of two we own.
    if unsafe { socketpair(AF_UNIX, SOCK_SEQPACKET | n::SOCK_CLOEXEC | n::SOCK_NONBLOCK, 0, &mut fds) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: two new descriptors nobody else has.
    Ok(unsafe { (Channel(OwnedFd::from_raw_fd(fds[0])), Channel(OwnedFd::from_raw_fd(fds[1]))) })
}

/// One end of the channel.
#[derive(Debug)]
pub struct Channel(OwnedFd);

impl AsRawFd for Channel {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

impl From<OwnedFd> for Channel {
    fn from(fd: OwnedFd) -> Channel {
        Channel(fd)
    }
}

mod kind {
    pub const YES: u8 = 1;
    pub const DESK: u8 = 2;
    pub const DESK_GONE: u8 = 3;
    pub const CLOSE: u8 = 4;
    pub const LOOKED: u8 = 5;
    pub const GRANTED: u8 = 6;
    pub const REFUSED: u8 = 7;
    pub const TALK: u8 = 8;
    pub const READY: u8 = 16;
    pub const CLOSED: u8 = 17;
    pub const LOOK: u8 = 18;
    pub const WANT: u8 = 19;
    pub const DROP: u8 = 20;
    pub const TYPED: u8 = 32;
    pub const PAPER: u8 = 33;
    pub const OLD: u8 = 34;
    pub const AGAIN: u8 = 35;
    pub const MADE: u8 = 36;
    pub const FAILED: u8 = 37;
    pub const NAME: u8 = 38;
}

/// What a person's yes is asked for. The number is the message's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Purpose {
    Show = 1,
    Copy = 2,
    /// A store made.
    Make = 3,
    /// The store opened with the new login password from now on.
    Change = 4,
    /// An entry under another name, address or user name, with the secrets it has. Asked,
    /// or a secret would soon be asked for under a name that is not its own.
    Alter = 5,
    /// The store from another machine opened with the recovery key, and this
    /// one's from now on.
    Recover = 6,
    /// An older version in the store's place.
    Back = 7,
    /// Another recovery key.
    NewKey = 8,
    /// A backup in the store's place, or where there is none.
    Restore = 9,
    /// What the open store lacks, from a backup.
    AddMissing = 10,
    /// Every entry with its secrets, in a plain file.
    Export = 11,
    /// A store made where there is one that nothing opens; its files are put away.
    StartAgain = 12,
}

impl Purpose {
    pub fn from_byte(b: u8) -> Option<Purpose> {
        use Purpose::*;
        [Show, Copy, Make, Change, Alter, Recover, Back, NewKey, Restore, AddMissing, Export, StartAgain]
            .into_iter()
            .find(|p| *p as u8 == b)
    }

    /// Set up in the prompt itself, over a line of its own.
    pub fn sets_up(self) -> bool {
        use Purpose::*;
        matches!(self, Make | Change | Recover | Back | NewKey | Restore | AddMissing | StartAgain)
    }

    /// For a file that mostly opens with what was typed already, or with the
    /// open store's key: nothing more is asked for before that was tried.
    pub fn tries_first(self) -> bool {
        matches!(self, Purpose::Back | Purpose::Restore | Purpose::AddMissing)
    }
}

/// One request for the person's yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub number: u64,
    pub purpose: Purpose,
    /// The process at the other end of the connection that asked.
    pub process: u32,
    pub about: About,
}

/// Which entry a [Want] is about, for the words of the prompt. Nothing where a
/// store is made or changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub part: Part,
    pub name: String,
    /// Where the prompt would show another entry by the same name: the user
    /// name, or the address if that is the same too.
    pub user: Option<String>,
    /// For [Purpose::Alter]: the name, address and user name it is to have
    /// from now on, each where it is another than now.
    pub new: [Option<String>; 3],
    /// When that version or backup was saved, in seconds since 1970.
    pub at: u64,
    /// For [Purpose::Export]: how many entries.
    pub count: u32,
}

/// The longest text of an entry in a [Want], in bytes: the prompt shows less.
pub const WANT_NAME: usize = 256;

impl About {
    fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.part as u8];
        b.extend(self.at.to_le_bytes());
        b.extend(self.count.to_le_bytes());
        for t in [Some(&self.name), self.user.as_ref()].into_iter().chain(self.new.iter().map(Option::as_ref)) {
            b.push(u8::from(t.is_some()));
            let t = cut(t.map_or("", String::as_str), WANT_NAME);
            b.extend((t.len() as u16).to_le_bytes());
            b.extend(t.as_bytes());
        }
        b
    }

    fn parse(b: &[u8]) -> Option<About> {
        let (part, rest) = b.split_first()?;
        let (at, rest) = rest.split_first_chunk::<8>()?;
        let (count, mut rest) = rest.split_first_chunk::<4>()?;
        let mut next = || {
            let ([there, a, b], tail) = rest.split_first_chunk::<3>()?;
            let (t, tail) = tail.split_at_checked(u16::from_le_bytes([*a, *b]).into())?;
            rest = tail;
            let t = std::str::from_utf8(t).ok().filter(|t| t.len() <= WANT_NAME)?;
            Some((*there == 1).then(|| t.to_string()))
        };
        let about = About {
            part: Part::from_byte(*part)?,
            name: next()??,
            user: next()?,
            new: [next()?, next()?, next()?],
            at: u64::from_le_bytes(*at),
            count: u32::from_le_bytes(*count),
        };
        rest.is_empty().then_some(about)
    }
}

/// Why something was not done, as the window is told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    Declined = 1,
    /// Nobody answered the prompt.
    NoAnswer = 2,
    /// After a wrong password or a declined prompt: so many seconds more.
    Wait = 3,
    /// Another request is waiting for its answer.
    Busy = 4,
    /// Not the installed window, or not at this machine.
    NotHere = 5,
    /// The login asked for no password.
    NoPassword = 6,
    /// The store is closed, or was closed meanwhile.
    Closed = 7,
    /// There is a store already.
    Exists = 8,
    /// It could not be written.
    NotSaved = 9,
    /// The entry is not there, or is not the one it was.
    Gone = 10,
    /// This version can only read the store.
    ReadOnly = 11,
    TooBig = 12,
    /// It could not be done for another reason, which is in the log.
    Trouble = 13,
    /// The file is damaged.
    Damaged = 14,
    /// A newer version wrote the file.
    TooNew = 15,
    /// The prompt could not say all of it.
    TooLong = 16,
    /// The disk did not answer in time: it was written, or it was not.
    NotKnown = 17,
}

impl Refusal {
    pub fn from_byte(b: u8) -> Option<Refusal> {
        use Refusal::*;
        let all = [
            Declined, NoAnswer, Wait, Busy, NotHere, NoPassword, Closed, Exists, NotSaved, Gone, ReadOnly, TooBig,
            Trouble, Damaged, TooNew, TooLong, NotKnown,
        ];
        all.into_iter().find(|r| *r as u8 == b)
    }
}

/// What comes down the channel, the service's answers and what it asks, and
/// what goes over a [Message::Talk]'s line.
#[derive(Debug)]
pub enum Message {
    /// PAM said yes.
    Yes(Yes),
    /// This process is a display server of the person's at the machine.
    Desk(u32),
    DeskGone(u32),
    /// Wipe the key, and say [Message::Closed].
    Close,
    /// Whether that process is the installed window at this machine.
    Looked {
        number: u64,
        window: bool,
    },
    /// The person said yes to the request, once.
    Granted(u64),
    Refused {
        number: u64,
        why: Refusal,
        wait: u16,
    },
    /// The person answered the prompt of a request that is set up there: the
    /// line to the check's process. Its first word, once PAM has agreed, is a
    /// [Message::Yes] with the login password alone, or with all that was typed
    /// where the purpose [tries first](Purpose::tries_first). Its end is the end of it.
    Talk {
        number: u64,
        line: Channel,
    },
    Ready,
    Closed,
    /// Whether this process, which connected, is the installed window.
    Look {
        number: u64,
        process: u32,
    },
    Want(Want),
    /// Nobody waits for that request any more. It is still answered.
    Drop(u64),
    /// On the line, to the service: what the person typed.
    Typed(Shown),
    /// From the service: show this recovery key, and have it typed back.
    Paper(Shown),
    /// Ask for the old login password, or the recovery key.
    Old,
    /// Ask for the login password by name: another [Message::Yes], with it alone.
    Name,
    /// What was typed is not right; the same once more.
    Again,
    Made,
    Failed(Refusal),
}

/// A [Secret] in a message, which says nothing of it when printed.
pub struct Shown(pub Secret);

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Shown {
    pub fn new(bytes: &[u8]) -> Option<Shown> {
        let mut s = Secret::new()?;
        s.push(bytes).then_some(Shown(s))
    }
}

/// What was typed for a check PAM said yes to, with the account's key: in one
/// locked page, wiped when dropped, as it is sent.
pub struct Yes {
    page: LockedPage,
    len: usize,
}

impl std::fmt::Debug for Yes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Yes({} answers)", self.page.bytes()[COUNT])
    }
}

// Where things are in it: version, kind, whether the password was changed, how
// many answers, when the first answer came, the account's key, the answers.
const CHANGED: usize = 2;
const COUNT: usize = 3;
const BEGAN: usize = 4;
const ACCOUNT: usize = 12;
const FIRST: usize = ACCOUNT + ACCOUNT_KEY;

impl Yes {
    /// For what was typed then ([now] at the first answer, not at the yes: a yes
    /// that comes after the store was closed must not open it).
    pub fn new(began: u64) -> Option<Yes> {
        let mut page = LockedPage::new()?;
        let b = page.bytes_mut();
        b[0] = CHANNEL;
        b[1] = kind::YES;
        b[BEGAN..ACCOUNT].copy_from_slice(&began.to_le_bytes());
        Some(Yes { page, len: FIRST })
    }

    /// Room for the account's key, to read it into.
    pub fn account_mut(&mut self) -> &mut [u8] {
        &mut self.page.bytes_mut()[ACCOUNT..FIRST]
    }

    pub fn account(&self) -> &[u8] {
        &self.page.bytes()[ACCOUNT..FIRST]
    }

    /// PAM changed the password in this login: the answers hold the old and the new.
    pub fn set_changed(&mut self) {
        self.page.bytes_mut()[CHANGED] = 1;
    }

    pub fn changed(&self) -> bool {
        self.page.bytes()[CHANGED] == 1
    }

    /// One more hidden answer. The first ones are kept when there are too many.
    pub fn push(&mut self, answer: &[u8]) {
        let (at, end) = (self.len, self.len + 2 + answer.len());
        let b = self.page.bytes_mut();
        if usize::from(b[COUNT]) == ANSWERS || answer.is_empty() || answer.len() > crate::secret::MAX {
            return;
        }
        b[at..at + 2].copy_from_slice(&(answer.len() as u16).to_le_bytes());
        b[at + 2..end].copy_from_slice(answer);
        b[COUNT] += 1;
        self.len = end;
    }

    pub fn began(&self) -> u64 {
        u64::from_le_bytes(self.page.bytes()[BEGAN..ACCOUNT].try_into().expect("8 bytes"))
    }

    pub fn answers(&self) -> impl Iterator<Item = &[u8]> {
        let mut rest = &self.page.bytes()[FIRST..self.len];
        std::iter::from_fn(move || {
            let (len, tail) = rest.split_first_chunk::<2>()?;
            let (answer, tail) = tail.split_at_checked(u16::from_le_bytes(*len).into())?;
            rest = tail;
            Some(answer)
        })
    }

    /// A page as it came, checked whole.
    fn parse(page: LockedPage, len: usize) -> Option<Yes> {
        let b = page.bytes();
        let count = usize::from(b[COUNT]);
        if len < FIRST || b[CHANGED] > 1 || count > ANSWERS {
            return None;
        }
        let yes = Yes { page, len };
        let used: usize = yes.answers().map(|a| 2 + a.len()).sum();
        let fits = yes.answers().all(|a| !a.is_empty() && a.len() <= crate::secret::MAX);
        (fits && yes.answers().count() == count && FIRST + used == len).then_some(yes)
    }
}

impl Channel {
    /// Sends now or not at all.
    pub fn send(&self, m: &Message) -> io::Result<()> {
        let one = |kind: u8, rest: &[&[u8]]| self.send_bytes(&[&[CHANNEL, kind], &rest.concat()[..]].concat());
        match m {
            Message::Yes(y) => self.send_bytes(&y.page.bytes()[..y.len]),
            Message::Desk(p) => one(kind::DESK, &[&p.to_le_bytes()]),
            Message::DeskGone(p) => one(kind::DESK_GONE, &[&p.to_le_bytes()]),
            Message::Close => one(kind::CLOSE, &[]),
            Message::Looked { number, window } => one(kind::LOOKED, &[&number.to_le_bytes(), &[u8::from(*window)]]),
            Message::Granted(n) => one(kind::GRANTED, &[&n.to_le_bytes()]),
            Message::Refused { number, why, wait } => {
                one(kind::REFUSED, &[&number.to_le_bytes(), &[*why as u8], &wait.to_le_bytes()])
            }
            Message::Talk { number, line } => {
                let b = [&[CHANNEL, kind::TALK][..], &number.to_le_bytes()].concat();
                let sent = sock::send_with_fds(&self.stream(), &b, &[line.as_raw_fd()])?;
                if sent == b.len() { Ok(()) } else { Err(io::Error::other("cut short")) }
            }
            Message::Ready => one(kind::READY, &[]),
            Message::Closed => one(kind::CLOSED, &[]),
            Message::Look { number, process } => one(kind::LOOK, &[&number.to_le_bytes(), &process.to_le_bytes()]),
            Message::Want(w) => {
                let (number, process) = (w.number.to_le_bytes(), w.process.to_le_bytes());
                one(kind::WANT, &[&number, &process, &[w.purpose as u8], &w.about.to_bytes()])
            }
            Message::Drop(n) => one(kind::DROP, &[&n.to_le_bytes()]),
            Message::Typed(s) => self.send_secret(kind::TYPED, s),
            Message::Paper(s) => self.send_secret(kind::PAPER, s),
            Message::Old => one(kind::OLD, &[]),
            Message::Name => one(kind::NAME, &[]),
            Message::Again => one(kind::AGAIN, &[]),
            Message::Made => one(kind::MADE, &[]),
            Message::Failed(why) => one(kind::FAILED, &[&[*why as u8]]),
        }
    }

    fn send_secret(&self, kind: u8, s: &Shown) -> io::Result<()> {
        let mut page = LockedPage::new().ok_or_else(|| io::Error::other("no memory"))?;
        let (b, len) = (page.bytes_mut(), 2 + s.0.len());
        b[..2].copy_from_slice(&[CHANNEL, kind]);
        b[2..len].copy_from_slice(s.0.as_bytes());
        self.send_bytes(&page.bytes()[..len])
    }

    fn send_bytes(&self, b: &[u8]) -> io::Result<()> {
        // SAFETY: the slice with its own length.
        let n = unsafe { send(self.as_raw_fd(), b.as_ptr().cast(), b.len(), n::MSG_NOSIGNAL) };
        match n {
            n if n < 0 => Err(io::Error::last_os_error()),
            n if n as usize != b.len() => Err(io::Error::other("cut short")),
            _ => Ok(()),
        }
    }

    /// The same socket, for the calls that pass a descriptor; not closed by it.
    fn stream(&self) -> std::mem::ManuallyDrop<UnixStream> {
        // SAFETY: an open socket of ours, which outlives the borrow and is not closed twice.
        std::mem::ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(self.as_raw_fd()) })
    }

    /// The next message, or None when there is none now. The other end gone, a
    /// message cut short or not understood: an error, and the channel is done.
    pub fn receive(&self) -> io::Result<Option<Message>> {
        let mut page = LockedPage::new().ok_or_else(|| io::Error::other("no memory"))?;
        let mut beside = VecDeque::new();
        let len = match sock::recv_with_fds(&self.stream(), page.bytes_mut(), &mut beside, 1) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        if len == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a message of this version");
        // One that fills the page may have been longer.
        if len < 2 || len >= page.bytes().len() || page.bytes()[0] != CHANNEL {
            return Err(bad());
        }
        if page.bytes()[1] == kind::YES {
            return Yes::parse(page, len).map(|y| Some(Message::Yes(y))).ok_or_else(bad);
        }
        let (kind, body) = (page.bytes()[1], &page.bytes()[2..len]);
        parse(kind, body, beside.pop_front()).map(Some).ok_or_else(bad)
    }

    /// The next message, waited for that long: None when none came.
    pub fn wait(&self, most: std::time::Duration) -> io::Result<Option<Message>> {
        sock::poll_readable(&[Some(self.as_raw_fd())], Some(most))?;
        self.receive()
    }
}

fn parse(kind: u8, body: &[u8], beside: Option<OwnedFd>) -> Option<Message> {
    let process = || body.try_into().ok().map(u32::from_le_bytes);
    let number = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
    let secret = || (body.len() <= secret::MAX).then(|| Shown::new(body))?;
    match (kind, body) {
        (kind::DESK, _) => process().map(Message::Desk),
        (kind::DESK_GONE, _) => process().map(Message::DeskGone),
        (kind::CLOSE, []) => Some(Message::Close),
        (kind::LOOKED, [n @ .., window @ (0 | 1)]) => {
            Some(Message::Looked { number: number(n)?, window: *window == 1 })
        }
        (kind::GRANTED, n) => number(n).map(Message::Granted),
        (kind::REFUSED, [n @ .., why, a, b]) => Some(Message::Refused {
            number: number(n)?,
            why: Refusal::from_byte(*why)?,
            wait: u16::from_le_bytes([*a, *b]),
        }),
        (kind::TALK, n) => Some(Message::Talk { number: number(n)?, line: Channel(beside?) }),
        (kind::READY, []) => Some(Message::Ready),
        (kind::CLOSED, []) => Some(Message::Closed),
        (kind::LOOK, b) if b.len() == 12 => {
            Some(Message::Look { number: number(&b[..8])?, process: u32::from_le_bytes(b[8..].try_into().ok()?) })
        }
        (kind::WANT, b) if b.len() > 13 => Some(Message::Want(Want {
            number: number(&b[..8])?,
            process: u32::from_le_bytes(b[8..12].try_into().ok()?),
            purpose: Purpose::from_byte(b[12])?,
            about: About::parse(&b[13..])?,
        })),
        (kind::DROP, n) => number(n).map(Message::Drop),
        (kind::TYPED, _) => secret().map(Message::Typed),
        (kind::PAPER, _) => secret().map(Message::Paper),
        (kind::OLD, []) => Some(Message::Old),
        (kind::NAME, []) => Some(Message::Name),
        (kind::AGAIN, []) => Some(Message::Again),
        (kind::MADE, []) => Some(Message::Made),
        (kind::FAILED, [why]) => Refusal::from_byte(*why).map(Message::Failed),
        _ => None,
    }
}

/// The text's first bytes, whole characters.
pub(crate) fn cut(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// How the store is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// The person has none yet.
    None = 0,
    Closed = 1,
    /// Open, and its entries may be asked for.
    Open = 2,
    /// Made with another machine's key: the recovery key opens it.
    OtherMachine = 3,
    Damaged = 4,
    TooNew = 5,
    /// The login password does not open it (it was changed elsewhere).
    OtherPassword = 6,
    /// It could not be opened for another reason (no memory, a full disk).
    Trouble = 7,
}

impl State {
    pub fn from_byte(b: u8) -> Option<State> {
        use State::*;
        [None, Closed, Open, OtherMachine, Damaged, TooNew, OtherPassword, Trouble].into_iter().find(|s| *s as u8 == b)
    }
}

/// What a program of the person's asks on the socket. Each is two bytes, the
/// version and the kind. The window's own words begin with another byte ([window::MARK]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Ask {
    State = 1,
    /// A display server's desk: locked, or not.
    Locked = 2,
    Unlocked = 3,
    Close = 4,
}

impl Ask {
    pub fn from_bytes(b: [u8; 2]) -> Option<Ask> {
        let all = [Ask::State, Ask::Locked, Ask::Unlocked, Ask::Close];
        (b[0] == VERSION).then(|| all.into_iter().find(|a| *a as u8 == b[1]))?
    }
}

/// How the store of the account is, or None where there is no service.
pub fn state(socket: &std::path::Path) -> Option<State> {
    let mut s = UnixStream::connect(socket).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
    ask(&s, Ask::State).ok()?;
    let mut b = [0; 2];
    s.read_exact(&mut b).ok()?;
    (b[0] == VERSION).then(|| State::from_byte(b[1]))?
}

/// Sends one request; not for a thread that must not wait, unless the socket
/// does not block.
pub fn ask(mut s: &UnixStream, a: Ask) -> io::Result<()> {
    s.write_all(&[VERSION, a as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Yes {
        let mut y = Yes::new(77).unwrap();
        y.account_mut().fill(9);
        y.push(b"first");
        y.push(b"");
        y.push(&[7; crate::secret::MAX]);
        y.push(&[7; crate::secret::MAX + 1]);
        y.push(&[8; crate::secret::MAX]);
        y.push(b"one too many");
        y
    }

    #[test]
    fn messages_come_whole() {
        let (a, b) = channel().unwrap();
        assert!(b.receive().unwrap().is_none(), "nothing yet, and no waiting");
        let mut y = sample();
        y.set_changed();
        a.send(&Message::Yes(y)).unwrap();
        a.send(&Message::Desk(70_000)).unwrap();
        a.send(&Message::Close).unwrap();
        let Some(Message::Yes(y)) = b.receive().unwrap() else { panic!() };
        assert_eq!((y.began(), y.changed(), y.account()), (77, true, &[9; 32][..]));
        assert_eq!(y.answers().map(<[u8]>::len).collect::<Vec<_>>(), [5, 1024, 1024]);
        assert!(matches!(b.receive(), Ok(Some(Message::Desk(70_000)))));
        assert!(matches!(b.receive(), Ok(Some(Message::Close))));
        // What was sent before the end is still read; then the end is said.
        a.send(&Message::DeskGone(1)).unwrap();
        drop(a);
        assert!(matches!(b.receive(), Ok(Some(Message::DeskGone(1)))));
        ended(&b);
    }

    /// The other end is gone. A program another test starts just then has it for a moment.
    fn ended(c: &Channel) {
        let start = std::time::Instant::now();
        while c.receive().is_ok() {
            assert!(start.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn requests_and_a_line_of_their_own() {
        let (a, b) = channel().unwrap();
        let said = |m: Message| {
            let before = format!("{m:?}");
            a.send(&m).unwrap();
            assert_eq!(format!("{:?}", b.receive().unwrap().unwrap()), before);
        };
        for number in [0, u64::MAX] {
            said(Message::Look { number, process: 70_000 });
            said(Message::Looked { number, window: true });
            said(Message::Granted(number));
            said(Message::Drop(number));
            said(Message::Refused { number, why: Refusal::Wait, wait: 300 });
            for purpose in (1..=11).map(|b| Purpose::from_byte(b).unwrap()) {
                let part = if purpose == Purpose::Show { Part::Both } else { Part::Password };
                let mut about = About { part, name: "Example Shop é".into(), count: 212, ..About::default() };
                said(Message::Want(Want { number, purpose, process: 7, about: about.clone() }));
                (about.user, about.at) = (Some(String::new()), u64::MAX);
                about.new = [Some("a".into()), None, Some(String::new())];
                said(Message::Want(Want { number, purpose, process: 7, about }));
            }
        }
        [Message::Name, Message::Old, Message::Again, Message::Made, Message::Failed(Refusal::Damaged)]
            .into_iter()
            .for_each(said);
        // A long name is cut at a character.
        let name = "é".repeat(WANT_NAME);
        let new = [(); 3].map(|()| Some(name.clone()));
        let about = About { part: Part::Note, name: name.clone(), new, ..About::default() };
        let whole = about.to_bytes();
        a.send(&Message::Want(Want { number: 1, purpose: Purpose::Alter, process: 1, about })).unwrap();
        let Ok(Some(Message::Want(w))) = b.receive() else { panic!() };
        let short = "é".repeat(WANT_NAME / 2);
        assert!(w.about.name == short && w.about.new.iter().all(|t| t.as_ref() == Some(&short)));
        assert!((0..whole.len()).all(|n| About::parse(&whole[..n]).is_none()), "cut short");
        assert!(About::parse(&[&whole[..], &[0]].concat()).is_none());
        // The line that goes with a yes works from the other side.
        let (ours, theirs) = channel().unwrap();
        a.send(&Message::Talk { number: 9, line: theirs }).unwrap();
        let Some(Message::Talk { number: 9, line }) = b.receive().unwrap() else { panic!() };
        ours.send(&Message::Typed(Shown::new(b"typed").unwrap())).unwrap();
        assert!(matches!(line.receive(), Ok(Some(Message::Typed(s))) if s.0.as_bytes() == b"typed"));
        assert!(line.receive().unwrap().is_none());
        drop(ours);
        ended(&line);
        // One without its line is not one.
        a.send_bytes(&[&[CHANNEL, kind::TALK][..], &[0; 8]].concat()).unwrap();
        assert!(b.receive().is_err());
    }

    /// Nobody reads: the sender is told, at once.
    #[test]
    fn a_full_queue_never_waits() {
        let (a, _b) = channel().unwrap();
        let start = std::time::Instant::now();
        let sent = (0..1_000_000).take_while(|_| a.send(&Message::Desk(1)).is_ok()).count();
        assert!((1..1_000_000).contains(&sent), "{sent}");
        assert!(a.send(&Message::Yes(sample())).is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn fuzz_channel() {
        let mut rng = vergence_fuzz::Rng::new(0x6368_616e);
        let (a, b) = channel().unwrap();
        let y = sample();
        let good = y.page.bytes()[..y.len].to_vec();
        for _ in 0..vergence_fuzz::iters(20_000) {
            let len = if rng.one_in(3) { good.len() } else { rng.below(80) + 1 };
            let mut data = good[..len.min(good.len())].to_vec();
            if rng.one_in(2) {
                data[1.min(len - 1)] = rng.below(40) as u8;
            }
            for _ in 0..rng.below(4) {
                vergence_fuzz::mutate_once(&mut rng, &mut data);
            }
            if data.is_empty() {
                continue;
            }
            vergence_fuzz::trying("keys-channel", &data);
            a.send_bytes(&data).unwrap();
            if let Ok(Some(Message::Yes(y))) = b.receive() {
                assert!(y.answers().count() <= ANSWERS && y.answers().all(|a| a.len() <= crate::secret::MAX));
            }
        }
        // Longer than a page: refused, not cut.
        a.send_bytes(&[CHANNEL; 5000]).unwrap();
        assert!(b.receive().is_err());
    }
}
