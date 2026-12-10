//! The tunnel's network interface, its addresses and the routes to what it carries: the
//! kernel's route netlink (what `ip link`, `ip addr`, `ip route` and `ip rule` speak).
//!
//! Start reading: [`create`], [`add_address`], [`add_route`], then [`add_rule`] and
//! [`Rule`] (only a tunnel that carries everything needs rules: lib.rs says why).

use std::io;
use std::net::IpAddr;

use crate::conf::Net;
use crate::netlink::{self, ACK, CREATE, DUMP, EXCL, Message, REPLACE, Socket};

const NEWLINK: u16 = 16;
const DELLINK: u16 = 17;
const GETLINK: u16 = 18;
const NEWADDR: u16 = 20;
const NEWROUTE: u16 = 24;
const NEWRULE: u16 = 32;
const DELRULE: u16 = 33;

const IFLA_IFNAME: u16 = 3;
const IFLA_MTU: u16 = 4;
const IFLA_LINKINFO: u16 = 18;
const IFLA_INFO_KIND: u16 = 1;
const IFF_UP: u32 = 1;

const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;

const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;
const RTA_PRIORITY: u16 = 6;
const RTA_TABLE: u16 = 15;
const TABLE_MAIN: u32 = 254;
/// Who made a route: "static", set by an administrator's program.
const PROTO_STATIC: u8 = 4;
const SCOPE_LINK: u8 = 253;
const UNICAST: u8 = 1;

const FRA_PRIORITY: u16 = 6;
const FRA_FWMARK: u16 = 10;
const FRA_SUPPRESS_PREFIXLEN: u16 = 14;
const FRA_TABLE: u16 = 15;
const RULE_INVERT: u32 = 2;
const RULE_TO_TABLE: u8 = 1;

const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;

/// The interface's kind, as the kernel names it.
pub const KIND: &str = "wireguard";

/// A name an interface of ours may have: `wg` or `vg` and so on are the caller's choice, but
/// only letters, digits, `-` and `_`, at most 15 (the kernel's limit).
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !name.starts_with('-')
}

fn family(addr: &IpAddr) -> u8 {
    if addr.is_ipv4() { AF_INET } else { AF_INET6 }
}

fn bytes(addr: &IpAddr) -> Vec<u8> {
    match addr {
        IpAddr::V4(a) => a.octets().to_vec(),
        IpAddr::V6(a) => a.octets().to_vec(),
    }
}

/// struct ifinfomsg: family, pad, type, index, flags, the flags that change.
fn ifinfo(index: u32, flags: u32, change: u32) -> Vec<u8> {
    let mut b = vec![0u8; 4];
    b.extend_from_slice(&(index as i32).to_ne_bytes());
    b.extend_from_slice(&flags.to_ne_bytes());
    b.extend_from_slice(&change.to_ne_bytes());
    b
}

/// The index of the interface with this name and its kind ("wireguard", "veth", "" for a
/// plain one); None when there is none.
pub fn find(s: &mut Socket, name: &str) -> io::Result<Option<(u32, String)>> {
    let mut m = Message::new(GETLINK, ACK, &ifinfo(0, 0, 0));
    m.attr_str(IFLA_IFNAME, name);
    match s.request(m) {
        Ok(replies) => Ok(replies.first().and_then(|r| {
            let index = u32::from_ne_bytes(r.body.get(4..8)?.try_into().ok()?);
            let kind = netlink::attr(r.body.get(16..)?, IFLA_LINKINFO)
                .and_then(|info| netlink::attr(info, IFLA_INFO_KIND))
                .and_then(netlink::as_str)
                .unwrap_or_default()
                .to_string();
            Some((index, kind))
        })),
        // ENODEV: no such interface.
        Err(e) if e.raw_os_error() == Some(19) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Every interface of this kind: (index, name).
pub fn list(s: &mut Socket, kind: &str) -> io::Result<Vec<(u32, String)>> {
    let replies = s.request(Message::new(GETLINK, DUMP, &ifinfo(0, 0, 0)))?;
    Ok(replies
        .iter()
        .filter_map(|r| {
            let index = u32::from_ne_bytes(r.body.get(4..8)?.try_into().ok()?);
            let attrs = r.body.get(16..)?;
            let is = netlink::attr(attrs, IFLA_LINKINFO)
                .and_then(|info| netlink::attr(info, IFLA_INFO_KIND))
                .and_then(netlink::as_str)
                == Some(kind);
            let name = netlink::as_str(netlink::attr(attrs, IFLA_IFNAME)?)?.to_string();
            is.then_some((index, name))
        })
        .collect())
}

/// Makes a WireGuard interface (down, with no keys yet); its index. Fails if the name is taken.
pub fn create(s: &mut Socket, name: &str, mtu: Option<u16>) -> io::Result<u32> {
    if !name_ok(name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a name for an interface"));
    }
    let mut m = Message::new(NEWLINK, ACK | CREATE | EXCL, &ifinfo(0, 0, 0));
    m.attr_str(IFLA_IFNAME, name);
    if let Some(mtu) = mtu {
        m.attr_u32(IFLA_MTU, mtu as u32);
    }
    m.nest(IFLA_LINKINFO, |m| {
        m.attr_str(IFLA_INFO_KIND, KIND);
    });
    s.request(m)?;
    find(s, name)?.map(|(i, _)| i).ok_or_else(|| io::Error::other("the interface was made and is not there"))
}

/// Brings an interface up or takes it down.
pub fn set_up(s: &mut Socket, index: u32, up: bool) -> io::Result<()> {
    s.request(Message::new(NEWLINK, ACK, &ifinfo(index, if up { IFF_UP } else { 0 }, IFF_UP))).map(|_| ())
}

/// Removes an interface, and with it its addresses and the routes through it.
pub fn delete(s: &mut Socket, index: u32) -> io::Result<()> {
    s.request(Message::new(DELLINK, ACK, &ifinfo(index, 0, 0))).map(|_| ())
}

/// Gives an interface an address.
pub fn add_address(s: &mut Socket, index: u32, a: &Net) -> io::Result<()> {
    // struct ifaddrmsg: family, prefix length, flags, scope, index.
    let mut body = vec![family(&a.addr), a.prefix, 0, 0];
    body.extend_from_slice(&index.to_ne_bytes());
    let mut m = Message::new(NEWADDR, ACK | CREATE | REPLACE, &body);
    m.attr(IFA_LOCAL, &bytes(&a.addr)).attr(IFA_ADDRESS, &bytes(&a.addr));
    s.request(m).map(|_| ())
}

/// struct rtmsg (and struct fib_rule_hdr, which is laid out the same): family, destination
/// length, source length, tos, table, protocol, scope, type (a rule's action), flags.
fn rtmsg(fam: u8, dst_len: u8, table: u32, protocol: u8, scope: u8, kind: u8, flags: u32) -> Vec<u8> {
    let mut b = vec![fam, dst_len, 0, 0, if table < 256 { table as u8 } else { 0 }, protocol, scope, kind];
    b.extend_from_slice(&flags.to_ne_bytes());
    b
}

/// How far down a route of ours stands among routes to the same network (a larger number
/// loses): below any the machine has for a network it is on itself (the kernel's own stand
/// at 0, a DHCP client's in the low thousands). At home, with a tunnel to home turned on, the
/// home network is reached directly as before, and its route is neither replaced nor lost
/// when the tunnel goes; away, ours is the only one.
pub const METRIC: u32 = 20_000;

/// A route to `to` through the interface, in the main table or the one named.
pub fn add_route(s: &mut Socket, index: u32, to: &Net, table: Option<u32>) -> io::Result<()> {
    let to = to.network();
    let table = table.unwrap_or(TABLE_MAIN);
    let mut m = Message::new(
        NEWROUTE,
        ACK | CREATE | REPLACE,
        &rtmsg(family(&to.addr), to.prefix, table, PROTO_STATIC, SCOPE_LINK, UNICAST, 0),
    );
    m.attr(RTA_DST, &bytes(&to.addr)).attr_u32(RTA_OIF, index).attr_u32(RTA_TABLE, table);
    m.attr_u32(RTA_PRIORITY, METRIC);
    s.request(m).map(|_| ())
}

/// A routing rule of ours, of the two a tunnel that carries everything needs (lib.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Packets not marked `mark` (everything but the tunnel's own, encrypted ones) look in
    /// `table`, where the only route is the tunnel.
    NotMarked { mark: u32, table: u32 },
    /// The main table is asked first, but its default route does not count: routes to
    /// networks the machine is on directly (the LAN, the tunnel's own) still win.
    MainWithoutDefault,
}

fn rule_message(kind: u16, flags: u16, v6: bool, rule: Rule, priority: u32) -> Message {
    let fam = if v6 { AF_INET6 } else { AF_INET };
    match rule {
        Rule::NotMarked { mark, table } => {
            let mut m = Message::new(kind, flags, &rtmsg(fam, 0, table, 0, 0, RULE_TO_TABLE, RULE_INVERT));
            m.attr_u32(FRA_FWMARK, mark).attr_u32(FRA_TABLE, table).attr_u32(FRA_PRIORITY, priority);
            m
        }
        Rule::MainWithoutDefault => {
            let mut m = Message::new(kind, flags, &rtmsg(fam, 0, TABLE_MAIN, 0, 0, RULE_TO_TABLE, 0));
            m.attr_u32(FRA_TABLE, TABLE_MAIN).attr_u32(FRA_SUPPRESS_PREFIXLEN, 0).attr_u32(FRA_PRIORITY, priority);
            m
        }
    }
}

pub fn add_rule(s: &mut Socket, v6: bool, rule: Rule, priority: u32) -> io::Result<()> {
    s.request(rule_message(NEWRULE, ACK | CREATE | EXCL, v6, rule, priority)).map(|_| ())
}

/// Removes a rule added with the same words. Ok when it was not there.
pub fn delete_rule(s: &mut Socket, v6: bool, rule: Rule, priority: u32) -> io::Result<()> {
    match s.request(rule_message(DELRULE, ACK, v6, rule, priority)) {
        // ENOENT: no such rule.
        Err(e) if e.raw_os_error() == Some(2) => Ok(()),
        other => other.map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_an_interface_may_have() {
        for good in ["wg0", "vergence-vpn0", "lab_1", "a"] {
            assert!(name_ok(good), "{good}");
        }
        for bad in ["", "sixteen-letters-x", "wg 0", "wg/0", "../x", "-wg", "wg0\n", "wg.0", "wg:0"] {
            assert!(!name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_fixed_parts_are_the_kernels_sizes() {
        assert_eq!(ifinfo(7, IFF_UP, IFF_UP).len(), 16);
        let r = rtmsg(AF_INET, 24, TABLE_MAIN, PROTO_STATIC, SCOPE_LINK, UNICAST, 0);
        assert_eq!(r.len(), 12);
        assert_eq!(&r[..8], &[2, 24, 0, 0, 254, 4, 253, 1]);
        // A table past 255 does not fit the old one-byte field: it goes in the attribute alone.
        assert_eq!(rtmsg(AF_INET6, 0, 51820, 0, 0, RULE_TO_TABLE, RULE_INVERT)[4], 0);
    }
}
