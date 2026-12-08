//! Netlink: the kernel's own way to be asked about links, addresses, routes and (through generic
//! netlink) a WireGuard device. Messages built and read here, byte by byte; no library.
//!
//! A message is a 16-byte header (length, type, flags, sequence, port), a fixed body for its
//! kind, then attributes: each a 4-byte header (length, type) and a value, padded to four
//! bytes. A request with [`ACK`] is answered by an error message whose code is 0 when it was
//! done; a [`DUMP`] by one message for each thing and then "done".
//!
//! Everything read back is the kernel's, but still checked: a length that runs past the buffer
//! ends the reading, never the program.
//!
//! Start reading: [`Message`] (building), [`Socket::request`], then [`attrs`] (reading).

use std::io;

pub const ROUTE: i32 = 0;
pub const GENERIC: i32 = 16;

pub const REQUEST: u16 = 0x1;
pub const ACK: u16 = 0x4;
pub const DUMP: u16 = 0x300;
/// For a "new" request: replace what is there; fail if it is there; make it if it is not.
pub const REPLACE: u16 = 0x100;
pub const EXCL: u16 = 0x200;
pub const CREATE: u16 = 0x400;

const ERROR: u16 = 2;
const DONE: u16 = 3;
/// On an attribute's type: its value is attributes.
pub const NESTED: u16 = 0x8000;
const TYPE_MASK: u16 = 0x3fff;

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;

unsafe extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const SockaddrNl, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn close(fd: i32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
}

#[repr(C)]
struct SockaddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

/// A message being built: its header, then what is pushed.
pub struct Message {
    buf: Vec<u8>,
}

impl Message {
    /// A message of this type and flags ([`REQUEST`] is added) with `body` after the header.
    pub fn new(kind: u16, flags: u16, body: &[u8]) -> Message {
        let mut buf = Vec::with_capacity(256);
        buf.extend_from_slice(&0u32.to_ne_bytes());
        buf.extend_from_slice(&kind.to_ne_bytes());
        buf.extend_from_slice(&(flags | REQUEST).to_ne_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(body);
        buf.resize(pad4(buf.len()), 0);
        Message { buf }
    }

    /// An attribute with this value.
    pub fn attr(&mut self, kind: u16, value: &[u8]) -> &mut Message {
        let len = 4 + value.len();
        self.buf.extend_from_slice(&(len as u16).to_ne_bytes());
        self.buf.extend_from_slice(&kind.to_ne_bytes());
        self.buf.extend_from_slice(value);
        self.buf.resize(pad4(self.buf.len()), 0);
        self
    }

    pub fn attr_u8(&mut self, kind: u16, v: u8) -> &mut Message {
        self.attr(kind, &[v])
    }

    pub fn attr_u16(&mut self, kind: u16, v: u16) -> &mut Message {
        self.attr(kind, &v.to_ne_bytes())
    }

    pub fn attr_u32(&mut self, kind: u16, v: u32) -> &mut Message {
        self.attr(kind, &v.to_ne_bytes())
    }

    /// Text, with the zero the kernel expects after it.
    pub fn attr_str(&mut self, kind: u16, v: &str) -> &mut Message {
        let mut bytes = v.as_bytes().to_vec();
        bytes.push(0);
        self.attr(kind, &bytes)
    }

    /// An attribute whose value is the attributes `inside` pushes.
    pub fn nest(&mut self, kind: u16, inside: impl FnOnce(&mut Message)) -> &mut Message {
        let at = self.buf.len();
        self.buf.extend_from_slice(&0u16.to_ne_bytes());
        self.buf.extend_from_slice(&(kind | NESTED).to_ne_bytes());
        inside(self);
        let len = (self.buf.len() - at) as u16;
        self.buf[at..at + 2].copy_from_slice(&len.to_ne_bytes());
        self
    }

    /// How long the message is now: an attribute's value may be at most 65531 bytes, and a
    /// caller that nests many things looks here before it nests more.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.len() <= 16
    }

    fn finish(&mut self, seq: u32) -> &[u8] {
        let len = self.buf.len() as u32;
        self.buf[0..4].copy_from_slice(&len.to_ne_bytes());
        self.buf[8..12].copy_from_slice(&seq.to_ne_bytes());
        &self.buf
    }
}

/// One message of an answer: its type and what follows its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub kind: u16,
    pub body: Vec<u8>,
}

/// The attributes in `bytes`: (type without its flags, value), until the bytes end or stop
/// making sense.
pub fn attrs(bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 4 <= bytes.len() {
        let len = u16::from_ne_bytes([bytes[at], bytes[at + 1]]) as usize;
        let kind = u16::from_ne_bytes([bytes[at + 2], bytes[at + 3]]) & TYPE_MASK;
        if len < 4 || at + len > bytes.len() {
            break;
        }
        out.push((kind, &bytes[at + 4..at + len]));
        at += pad4(len);
    }
    out
}

/// The value of the first attribute of this type.
pub fn attr(bytes: &[u8], kind: u16) -> Option<&[u8]> {
    attrs(bytes).into_iter().find(|(k, _)| *k == kind).map(|(_, v)| v)
}

pub fn as_u16(v: &[u8]) -> Option<u16> {
    Some(u16::from_ne_bytes(v.get(..2)?.try_into().ok()?))
}

pub fn as_u32(v: &[u8]) -> Option<u32> {
    Some(u32::from_ne_bytes(v.get(..4)?.try_into().ok()?))
}

pub fn as_u64(v: &[u8]) -> Option<u64> {
    Some(u64::from_ne_bytes(v.get(..8)?.try_into().ok()?))
}

/// Text up to its zero.
pub fn as_str(v: &[u8]) -> Option<&str> {
    let end = v.iter().position(|b| *b == 0).unwrap_or(v.len());
    std::str::from_utf8(&v[..end]).ok()
}

/// The messages in what one read returned: (type, flags, sequence, what follows the header).
fn split(bytes: &[u8]) -> Vec<(u16, u16, u32, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 16 <= bytes.len() {
        let len = u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        if len < 16 || at + len > bytes.len() {
            break;
        }
        let kind = u16::from_ne_bytes([bytes[at + 4], bytes[at + 5]]);
        let flags = u16::from_ne_bytes([bytes[at + 6], bytes[at + 7]]);
        let seq = u32::from_ne_bytes([bytes[at + 8], bytes[at + 9], bytes[at + 10], bytes[at + 11]]);
        out.push((kind, flags, seq, &bytes[at + 16..at + len]));
        at += pad4(len);
    }
    out
}

/// A netlink socket of one family ([`ROUTE`] or [`GENERIC`]).
pub struct Socket {
    fd: i32,
    seq: u32,
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: a descriptor this owns, closed once.
        unsafe { close(self.fd) };
    }
}

impl Socket {
    pub fn open(family: i32) -> io::Result<Socket> {
        // SAFETY: plain system calls; the address is a struct of ours of the size we pass.
        unsafe {
            let fd = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, family);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let s = Socket { fd, seq: 0 };
            let addr = SockaddrNl { family: AF_NETLINK as u16, pad: 0, pid: 0, groups: 0 };
            if bind(fd, &addr, std::mem::size_of::<SockaddrNl>() as u32) < 0 {
                return Err(io::Error::last_os_error());
            }
            // Ten seconds for an answer: the kernel answers at once or not at all
            // (SOL_SOCKET 1, SO_RCVTIMEO 20: a timeval of two 64-bit numbers).
            let wait = [10i64.to_ne_bytes(), 0i64.to_ne_bytes()].concat();
            setsockopt(fd, 1, 20, wait.as_ptr(), wait.len() as u32);
            Ok(s)
        }
    }

    /// Sends `m` and gathers its answer: every message of it but the closing one. An error
    /// the kernel reports is returned as that error (EEXIST, EPERM, ENODEV...).
    pub fn request(&mut self, mut m: Message) -> io::Result<Vec<Reply>> {
        self.seq = self.seq.wrapping_add(1).max(1);
        let seq = self.seq;
        let flags = u16::from_ne_bytes([m.buf[6], m.buf[7]]);
        let dump = flags & DUMP == DUMP;
        let acked = flags & ACK != 0;
        let bytes = m.finish(seq);
        // SAFETY: the buffer and its own length.
        if unsafe { send(self.fd, bytes.as_ptr(), bytes.len(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut out = Vec::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            // SAFETY: a buffer we own, of the length we pass.
            let n = unsafe { recv(self.fd, buf.as_mut_ptr(), buf.len(), 0) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            let mut any = false;
            for (kind, _, got, body) in split(&buf[..n as usize]) {
                if got != seq {
                    continue;
                }
                any = true;
                match kind {
                    ERROR => {
                        let code = body.get(..4).map_or(-5, |b| i32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
                        if code != 0 {
                            return Err(io::Error::from_raw_os_error(-code));
                        }
                        return Ok(out);
                    }
                    DONE => return Ok(out),
                    kind => out.push(Reply { kind, body: body.to_vec() }),
                }
            }
            // One answer and no more is coming: a request that asked for neither an
            // acknowledgment nor a list.
            if any && !dump && !acked {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_as_the_kernel_reads_it() {
        let mut m = Message::new(16, ACK | CREATE, &[1, 2, 3, 4, 5]);
        m.attr_str(3, "wg0").attr_u32(4, 1420).nest(18, |m| {
            m.attr_str(1, "wireguard");
        });
        let bytes = m.finish(7).to_vec();
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(u32::from_ne_bytes(bytes[0..4].try_into().unwrap()) as usize, bytes.len());
        let all = split(&bytes);
        assert_eq!(all.len(), 1);
        let (kind, flags, seq, body) = all[0];
        assert_eq!((kind, flags, seq), (16, ACK | CREATE | REQUEST, 7));
        // The body was padded to four bytes before the attributes.
        assert_eq!(&body[..5], &[1, 2, 3, 4, 5]);
        let a = attrs(&body[8..]);
        assert_eq!(a.len(), 3);
        assert_eq!((a[0].0, as_str(a[0].1)), (3, Some("wg0")));
        assert_eq!((a[1].0, as_u32(a[1].1)), (4, Some(1420)));
        // The nest's type comes back without its flag, its value attributes again.
        assert_eq!(a[2].0, 18);
        assert_eq!(as_str(attr(a[2].1, 1).unwrap()), Some("wireguard"));
    }

    #[test]
    fn what_does_not_add_up_ends_the_reading() {
        // An attribute that says it is longer than what is left; one shorter than its own header.
        assert!(attrs(&[12, 0, 1, 0, 9, 9]).is_empty());
        assert!(attrs(&[2, 0, 1, 0, 9, 9, 9, 9]).is_empty());
        assert!(attrs(&[]).is_empty());
        let good_then_bad = [5, 0, 1, 0, 7, 0, 0, 0, 200, 0, 2, 0];
        assert_eq!(attrs(&good_then_bad), vec![(1, &[7u8][..])]);
        assert!(split(&[20, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_empty());
        assert_eq!(as_u16(&[1]), None);
        assert_eq!(as_u64(&[1, 0, 0, 0, 0, 0, 0, 0, 9]), Some(1));
    }
}
