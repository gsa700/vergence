//! A WireGuard interface's keys and peers, set and read: WireGuard's own generic netlink
//! family (what `wg set` and `wg show` speak).
//!
//! Start reading: [`set`], then [`get`] and [`Status`].

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, SystemTime};

use crate::conf::{Key, Net};
use crate::netlink::{self, ACK, DUMP, Message, Socket};

const CTRL: u16 = 16;
const CTRL_GETFAMILY: u8 = 3;
const CTRL_FAMILY_ID: u16 = 1;
const CTRL_FAMILY_NAME: u16 = 2;

const GET_DEVICE: u8 = 0;
const SET_DEVICE: u8 = 1;
const VERSION: u8 = 1;

const DEVICE_IFINDEX: u16 = 1;
const DEVICE_PRIVATE_KEY: u16 = 3;
const DEVICE_PUBLIC_KEY: u16 = 4;
const DEVICE_FLAGS: u16 = 5;
const DEVICE_LISTEN_PORT: u16 = 6;
const DEVICE_FWMARK: u16 = 7;
const DEVICE_PEERS: u16 = 8;
const DEVICE_REPLACE_PEERS: u32 = 1;

const PEER_PUBLIC_KEY: u16 = 1;
const PEER_PRESHARED_KEY: u16 = 2;
const PEER_FLAGS: u16 = 3;
const PEER_ENDPOINT: u16 = 4;
const PEER_KEEPALIVE: u16 = 5;
const PEER_LAST_HANDSHAKE: u16 = 6;
const PEER_RX_BYTES: u16 = 7;
const PEER_TX_BYTES: u16 = 8;
const PEER_ALLOWEDIPS: u16 = 9;
const PEER_REPLACE_ALLOWEDIPS: u32 = 2;

const ALLOWEDIP_FAMILY: u16 = 1;
const ALLOWEDIP_ADDR: u16 = 2;
const ALLOWEDIP_MASK: u16 = 3;

const AF_INET: u16 = 2;
const AF_INET6: u16 = 10;

/// A peer as the kernel is told of it: where it is has been looked up already.
#[derive(Clone, PartialEq, Eq)]
pub struct PeerSet {
    pub public_key: Key,
    pub preshared_key: Option<Key>,
    pub endpoint: Option<SocketAddr>,
    pub keepalive: Option<u16>,
    pub allowed: Vec<Net>,
}

/// A peer as the kernel has it now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeerStatus {
    pub public_key: Key,
    pub endpoint: Option<SocketAddr>,
    /// When the two last agreed on keys; None: never yet.
    pub last_handshake: Option<SystemTime>,
    pub received: u64,
    pub sent: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub public_key: Option<Key>,
    pub listen_port: u16,
    /// The mark its own packets carry (0: none): set for a tunnel that carries everything.
    pub fwmark: u32,
    pub peers: Vec<PeerStatus>,
}

/// struct genlmsghdr: command, version, two reserved bytes.
fn header(cmd: u8, version: u8) -> [u8; 4] {
    [cmd, version, 0, 0]
}

/// The number the kernel gave WireGuard's family at this boot; an error (ENOENT) when the
/// kernel has no WireGuard.
pub fn family(s: &mut Socket) -> io::Result<u16> {
    let mut m = Message::new(CTRL, ACK, &header(CTRL_GETFAMILY, 1));
    m.attr_str(CTRL_FAMILY_NAME, "wireguard");
    let replies = s.request(m)?;
    replies
        .first()
        .and_then(|r| netlink::as_u16(netlink::attr(r.body.get(4..)?, CTRL_FAMILY_ID)?))
        .ok_or_else(|| io::Error::other("the kernel did not say where WireGuard is"))
}

/// struct sockaddr_in or sockaddr_in6, as the kernel takes an endpoint.
fn sockaddr(a: &SocketAddr) -> Vec<u8> {
    match a {
        SocketAddr::V4(a) => {
            let mut b = AF_INET.to_ne_bytes().to_vec();
            b.extend_from_slice(&a.port().to_be_bytes());
            b.extend_from_slice(&a.ip().octets());
            b.extend_from_slice(&[0u8; 8]);
            b
        }
        SocketAddr::V6(a) => {
            let mut b = AF_INET6.to_ne_bytes().to_vec();
            b.extend_from_slice(&a.port().to_be_bytes());
            b.extend_from_slice(&a.flowinfo().to_be_bytes());
            b.extend_from_slice(&a.ip().octets());
            b.extend_from_slice(&a.scope_id().to_ne_bytes());
            b
        }
    }
}

fn sockaddr_back(b: &[u8]) -> Option<SocketAddr> {
    let fam = u16::from_ne_bytes(b.get(..2)?.try_into().ok()?);
    let port = u16::from_be_bytes(b.get(2..4)?.try_into().ok()?);
    match fam {
        AF_INET => {
            let ip: [u8; 4] = b.get(4..8)?.try_into().ok()?;
            Some(SocketAddr::new(IpAddr::from(ip), port))
        }
        AF_INET6 => {
            let ip: [u8; 16] = b.get(8..24)?.try_into().ok()?;
            Some(SocketAddr::new(IpAddr::from(ip), port))
        }
        _ => None,
    }
}

fn push_peer(m: &mut Message, i: u16, p: &PeerSet) {
    m.nest(i, |m| {
        m.attr(PEER_PUBLIC_KEY, &p.public_key);
        if let Some(k) = &p.preshared_key {
            m.attr(PEER_PRESHARED_KEY, k);
        }
        m.attr_u32(PEER_FLAGS, PEER_REPLACE_ALLOWEDIPS);
        if let Some(e) = &p.endpoint {
            m.attr(PEER_ENDPOINT, &sockaddr(e));
        }
        m.attr_u16(PEER_KEEPALIVE, p.keepalive.unwrap_or(0));
        m.nest(PEER_ALLOWEDIPS, |m| {
            for (j, a) in p.allowed.iter().enumerate() {
                let a = a.network();
                m.nest(j as u16, |m| {
                    match a.addr {
                        IpAddr::V4(v) => m.attr_u16(ALLOWEDIP_FAMILY, AF_INET).attr(ALLOWEDIP_ADDR, &v.octets()),
                        IpAddr::V6(v) => m.attr_u16(ALLOWEDIP_FAMILY, AF_INET6).attr(ALLOWEDIP_ADDR, &v.octets()),
                    };
                    m.attr_u8(ALLOWEDIP_MASK, a.prefix);
                });
            }
        });
    });
}

/// Sets an interface's own key, its port (None: the kernel chooses), its mark (0: none) and
/// its peers, in place of any it had. conf.rs's limits keep it all within one message.
pub fn set(
    s: &mut Socket,
    family: u16,
    index: u32,
    private_key: &Key,
    listen_port: Option<u16>,
    fwmark: u32,
    peers: &[PeerSet],
) -> io::Result<()> {
    let mut m = Message::new(family, ACK, &header(SET_DEVICE, VERSION));
    m.attr_u32(DEVICE_IFINDEX, index).attr(DEVICE_PRIVATE_KEY, private_key);
    m.attr_u32(DEVICE_FLAGS, DEVICE_REPLACE_PEERS).attr_u32(DEVICE_FWMARK, fwmark);
    if let Some(port) = listen_port {
        m.attr_u16(DEVICE_LISTEN_PORT, port);
    }
    // A first message with the device's own and as many peers as fit, then more of peers
    // only: a nest's length is 16 bits, and the kernel takes a device's peers in parts.
    let mut i = 0;
    loop {
        let before = i;
        m.nest(DEVICE_PEERS, |m| {
            while i < peers.len() && (i == before || m.len() < 40_000) {
                push_peer(m, (i - before) as u16, &peers[i]);
                i += 1;
            }
        });
        s.request(m)?;
        if i >= peers.len() {
            break;
        }
        m = Message::new(family, ACK, &header(SET_DEVICE, VERSION));
        m.attr_u32(DEVICE_IFINDEX, index);
    }
    Ok(())
}

/// An interface's public key, port and peers as the kernel has them. Never its private key:
/// the kernel gives that to root, and nothing here asks to keep it.
pub fn get(s: &mut Socket, family: u16, index: u32) -> io::Result<Status> {
    let mut m = Message::new(family, DUMP, &header(GET_DEVICE, VERSION));
    m.attr_u32(DEVICE_IFINDEX, index);
    let mut status = Status::default();
    for r in s.request(m)? {
        let Some(attrs) = r.body.get(4..) else { continue };
        for (kind, value) in netlink::attrs(attrs) {
            match kind {
                DEVICE_PUBLIC_KEY => status.public_key = value.try_into().ok(),
                DEVICE_LISTEN_PORT => status.listen_port = netlink::as_u16(value).unwrap_or(0),
                DEVICE_FWMARK => status.fwmark = netlink::as_u32(value).unwrap_or(0),
                DEVICE_PEERS => {
                    for (_, peer) in netlink::attrs(value) {
                        let Some(key) = netlink::attr(peer, PEER_PUBLIC_KEY).and_then(|k| Key::try_from(k).ok()) else {
                            continue;
                        };
                        // A peer with many networks comes in several parts: the same key again.
                        if status.peers.iter().any(|p| p.public_key == key) {
                            continue;
                        }
                        let number = |kind| netlink::attr(peer, kind).and_then(netlink::as_u64).unwrap_or(0);
                        // struct __kernel_timespec: seconds and nanoseconds, 64 bits each; zero: never.
                        let last_handshake = netlink::attr(peer, PEER_LAST_HANDSHAKE)
                            .and_then(netlink::as_u64)
                            .filter(|secs| *secs > 0)
                            .map(|secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
                        status.peers.push(PeerStatus {
                            public_key: key,
                            endpoint: netlink::attr(peer, PEER_ENDPOINT).and_then(sockaddr_back),
                            last_handshake,
                            received: number(PEER_RX_BYTES),
                            sent: number(PEER_TX_BYTES),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_as_the_kernel_takes_it_and_back() {
        let v4: SocketAddr = "192.0.2.7:51820".parse().unwrap();
        let b = sockaddr(&v4);
        assert_eq!(b.len(), 16);
        assert_eq!(&b[2..8], &[0xca, 0x6c, 192, 0, 2, 7]);
        assert_eq!(sockaddr_back(&b), Some(v4));
        let v6: SocketAddr = "[2001:db8::1]:443".parse().unwrap();
        let b = sockaddr(&v6);
        assert_eq!(b.len(), 28);
        assert_eq!(sockaddr_back(&b), Some(v6));
        assert_eq!(sockaddr_back(&[2, 0, 1]), None);
        assert_eq!(sockaddr_back(&[9, 0, 0, 1, 1, 2, 3, 4]), None);
    }
}
