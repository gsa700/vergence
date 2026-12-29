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
//! [VERSION]: an update can leave an older vdm beside a newer service.

use crate::sys::LockedPage;
use std::ffi::{c_int, c_void};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub mod run;

pub const VERSION: u8 = 1;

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
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn clock_gettime(clock: c_int, ts: *mut [i64; 2]) -> c_int;
}

const AF_UNIX: c_int = 1;
const SOCK_SEQPACKET: c_int = 5;
#[cfg(target_os = "linux")]
mod n {
    use std::ffi::c_int;
    pub const SOCK_CLOEXEC: c_int = 0o2000000;
    pub const MSG_DONTWAIT: c_int = 0x40;
    pub const MSG_NOSIGNAL: c_int = 0x4000;
    pub const MSG_TRUNC: c_int = 0x20;
    pub const CLOCK_BOOTTIME: c_int = 7;
}
#[cfg(not(target_os = "linux"))]
mod n {
    use std::ffi::c_int;
    pub const SOCK_CLOEXEC: c_int = 0x1000_0000;
    pub const MSG_DONTWAIT: c_int = 0x80;
    pub const MSG_NOSIGNAL: c_int = 0x2_0000;
    /// Not a flag for recv here: a message that fills the page is refused instead.
    pub const MSG_TRUNC: c_int = 0;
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
pub fn channel() -> io::Result<(Channel, Channel)> {
    let mut fds = [0; 2];
    // SAFETY: an array of two we own.
    if unsafe { socketpair(AF_UNIX, SOCK_SEQPACKET | n::SOCK_CLOEXEC, 0, &mut fds) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: two new descriptors nobody else has.
    Ok(unsafe { (Channel(OwnedFd::from_raw_fd(fds[0])), Channel(OwnedFd::from_raw_fd(fds[1]))) })
}

/// One end of the channel.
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
    pub const READY: u8 = 16;
    pub const CLOSED: u8 = 17;
}

/// What comes down the channel, and the service's two answers.
#[derive(Debug)]
pub enum Message {
    /// PAM said yes.
    Yes(Yes),
    /// This process is a display server of the person's at the machine.
    Desk(u32),
    DeskGone(u32),
    /// Wipe the key, and say [Message::Closed].
    Close,
    Ready,
    Closed,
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
        b[0] = VERSION;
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
        let with = |kind: u8, process: u32| {
            let p = process.to_le_bytes();
            [VERSION, kind, p[0], p[1], p[2], p[3]]
        };
        match m {
            Message::Yes(y) => self.send_bytes(&y.page.bytes()[..y.len]),
            Message::Desk(p) => self.send_bytes(&with(kind::DESK, *p)),
            Message::DeskGone(p) => self.send_bytes(&with(kind::DESK_GONE, *p)),
            Message::Close => self.send_bytes(&[VERSION, kind::CLOSE]),
            Message::Ready => self.send_bytes(&[VERSION, kind::READY]),
            Message::Closed => self.send_bytes(&[VERSION, kind::CLOSED]),
        }
    }

    fn send_bytes(&self, b: &[u8]) -> io::Result<()> {
        // SAFETY: the slice with its own length.
        let n = unsafe { send(self.as_raw_fd(), b.as_ptr().cast(), b.len(), n::MSG_DONTWAIT | n::MSG_NOSIGNAL) };
        match n {
            n if n < 0 => Err(io::Error::last_os_error()),
            n if n as usize != b.len() => Err(io::Error::other("cut short")),
            _ => Ok(()),
        }
    }

    /// The next message, or None when there is none now. The other end gone, a
    /// message cut short or not understood: an error, and the channel is done.
    pub fn receive(&self) -> io::Result<Option<Message>> {
        let mut page = LockedPage::new().ok_or_else(|| io::Error::other("no memory"))?;
        let room = page.bytes_mut();
        let most = room.len();
        // SAFETY: a page we own, with its length.
        let got = unsafe { recv(self.as_raw_fd(), room.as_mut_ptr().cast(), most, n::MSG_DONTWAIT | n::MSG_TRUNC) };
        if got < 0 {
            let e = io::Error::last_os_error();
            return match e.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => Ok(None),
                _ => Err(e),
            };
        }
        let len = got as usize;
        if len == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a message of this version");
        if len >= most || page.bytes()[0] != VERSION {
            return Err(bad());
        }
        let b = page.bytes();
        let process = || (len == 6).then(|| u32::from_le_bytes([b[2], b[3], b[4], b[5]]));
        let m = match b[1] {
            kind::YES => return Yes::parse(page, len).map(|y| Some(Message::Yes(y))).ok_or_else(bad),
            kind::DESK => process().map(Message::Desk),
            kind::DESK_GONE => process().map(Message::DeskGone),
            kind::CLOSE if len == 2 => Some(Message::Close),
            kind::READY if len == 2 => Some(Message::Ready),
            kind::CLOSED if len == 2 => Some(Message::Closed),
            _ => None,
        };
        m.map(Some).ok_or_else(bad)
    }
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
/// version and the kind; entries come with a later version.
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
        a.send_bytes(&[VERSION; 5000]).unwrap();
        assert!(b.receive().is_err());
    }
}
