//! Vergence's WireGuard: tunnels brought up and down by asking the kernel directly.
//!
//! WireGuard itself is in the kernel. What `wg-quick` and the `wg` and `ip` programs do around
//! it is done here in our own code, for two reasons: a settings file's `PostUp` and its like
//! are shell commands `wg-quick` runs as root, and here nothing a file says is ever run
//! ([`conf`] refuses such a file); and nothing more need be installed.
//!
//! - [`conf`]: the settings file, read strictly into a [`Config`].
//! - [`netlink`]: the kernel's messages, built and read.
//! - [`link`]: the interface, its addresses, routes and rules.
//! - [`device`]: the interface's keys and peers, and what it has sent and received.
//! - [`up`], [`down`], [`status`]: a whole tunnel, from those.
//!
//! A tunnel that carries only some networks (the usual way into a home or an office) gets a
//! route to each through its interface, and nothing else changes; a network the machine is on
//! itself keeps its own, better route ([`link::METRIC`]), so a tunnel to home left on at home
//! takes nothing away. One that carries everything
//! (`AllowedIPs = 0.0.0.0/0`) cannot simply become the default route: its own encrypted
//! packets must still leave by the real one. So, as `wg-quick` does: the tunnel's packets
//! carry a mark ([`MARK`]); a table of their own ([`TABLE`]) holds the route into the tunnel;
//! and two rules send everything not marked there, after the main table has been asked for
//! anything more exact than its default route (so the LAN stays reachable). The real default
//! route is never touched, and comes back by itself when the rules go.
//!
//! Needs root (or the network's capability in a network namespace of one's own, as the
//! tests have). Linux only.
//!
//! Start reading: [`up`].
//!
//! Not here yet: the settings file's `DNS`; IPv6 kept from going around a tunnel that
//! carries only IPv4's everything.

pub mod conf;
#[cfg(target_os = "linux")]
pub mod device;
#[cfg(target_os = "linux")]
pub mod link;
#[cfg(target_os = "linux")]
pub mod netlink;

pub use conf::{Config, Key, Net};

/// The mark on a carry-everything tunnel's own packets, and the table its route is in: the
/// number `wg-quick` starts from, so the two are not both up at once by mistake.
pub const MARK: u32 = 51820;
pub const TABLE: u32 = 51820;
/// Where the two rules sit: just before the main table's own (32766).
const RULE_MAIN_FIRST: u32 = 32764;
const RULE_NOT_MARKED: u32 = 32765;

#[cfg(target_os = "linux")]
mod tunnel {
    use super::*;
    use crate::device::{PeerSet, Status};
    use crate::link::Rule;
    use crate::netlink::{GENERIC, ROUTE, Socket};
    use std::io;
    use std::net::{SocketAddr, ToSocketAddrs};

    /// Where a peer is: an address as it is, a name looked up now (the first answer).
    fn resolve(e: &conf::Endpoint) -> Result<SocketAddr, String> {
        (e.host.as_str(), e.port)
            .to_socket_addrs()
            .map_err(|err| format!("the server {} could not be found ({err})", e.host))?
            .next()
            .ok_or_else(|| format!("the server {} has no address", e.host))
    }

    fn said(what: &str, e: io::Error) -> String {
        match e.raw_os_error() {
            // EPERM, EACCES
            Some(1 | 13) => format!("{what}: not allowed (this needs the administrator)"),
            // EOPNOTSUPP, ENOENT for the family, EPROTONOSUPPORT
            Some(95 | 93) => format!("{what}: this system's kernel has no WireGuard"),
            _ => format!("{what}: {e}"),
        }
    }

    /// One change at a time: what is looked at first must still hold after.
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Brings a tunnel up as the interface `name` ([`link::name_ok`]): made, given its keys
    /// and peers, its addresses, brought up, and routed. An interface of ours with that name
    /// is replaced; anything else with that name is an error. If any step fails the
    /// interface is removed again, so a tunnel is up whole or not at all.
    pub fn up(name: &str, c: &Config) -> Result<(), String> {
        let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        if !link::name_ok(name) {
            return Err("not a name for an interface".into());
        }
        // Looked up before anything is made: a server that cannot be found changes nothing.
        let mut peers = Vec::with_capacity(c.peers.len());
        for p in &c.peers {
            peers.push(PeerSet {
                public_key: p.public_key,
                preshared_key: p.preshared_key,
                endpoint: p.endpoint.as_ref().map(resolve).transpose()?,
                keepalive: p.keepalive,
                allowed: p.allowed.clone(),
            });
        }
        let mut route = Socket::open(ROUTE).map_err(|e| said("the kernel's network settings", e))?;
        let mut generic = Socket::open(GENERIC).map_err(|e| said("the kernel's network settings", e))?;
        let everything = c.takes_everything();
        // One at a time: its rules and its table are the same for any tunnel,
        // so a second one would take them from the first, or on failing take
        // them away, and all would go out unprotected.
        if everything && other_for_everything(&mut route, &mut generic, name)? {
            return Err("another tunnel already carries all of this computer's traffic".to_string());
        }
        match link::find(&mut route, name).map_err(|e| said("looking for the interface", e))? {
            Some((index, kind)) if kind == link::KIND => {
                take_down(&mut route, &mut generic, index);
            }
            Some(_) => return Err(format!("another network interface is already named {name}")),
            None => {}
        }
        let index = link::create(&mut route, name, c.mtu).map_err(|e| said("making the tunnel's interface", e))?;
        if everything {
            // None carries everything, so any such rule was left by one that is gone.
            remove_rules(&mut route);
        }
        let rest = (|| -> Result<(), String> {
            let family = device::family(&mut generic).map_err(|e| said("WireGuard", e))?;
            let mark = if everything { MARK } else { 0 };
            device::set(&mut generic, family, index, &c.private_key, c.listen_port, mark, &peers)
                .map_err(|e| said("giving the tunnel its keys and peers", e))?;
            for a in &c.addresses {
                link::add_address(&mut route, index, a).map_err(|e| said(&format!("the address {a}"), e))?;
            }
            link::set_up(&mut route, index, true).map_err(|e| said("bringing the tunnel up", e))?;
            for net in c.peers.iter().flat_map(|p| p.allowed.iter()) {
                let table = net.is_all().then_some(TABLE);
                link::add_route(&mut route, index, net, table).map_err(|e| said(&format!("the route to {net}"), e))?;
                if net.is_all() {
                    let v6 = net.addr.is_ipv6();
                    // A packet's mark must count when its way back is checked, or the
                    // tunnel's own answers are dropped as arriving the wrong way.
                    if !v6 {
                        let _ = std::fs::write("/proc/sys/net/ipv4/conf/all/src_valid_mark", "1\n");
                    }
                    link::add_rule(&mut route, v6, Rule::NotMarked { mark: MARK, table: TABLE }, RULE_NOT_MARKED)
                        .and_then(|()| link::add_rule(&mut route, v6, Rule::MainWithoutDefault, RULE_MAIN_FIRST))
                        .map_err(|e| said("the rules that send everything through the tunnel", e))?;
                }
            }
            Ok(())
        })();
        if rest.is_err() {
            if everything {
                remove_rules(&mut route);
            }
            let _ = link::delete(&mut route, index);
        }
        rest
    }

    /// Whether a tunnel other than `name` carries everything (its mark says).
    fn other_for_everything(route: &mut Socket, generic: &mut Socket, name: &str) -> Result<bool, String> {
        let tunnels = link::list(route, link::KIND).map_err(|e| said("looking for other tunnels", e))?;
        if tunnels.iter().all(|(_, n)| n == name) {
            return Ok(false);
        }
        let family = device::family(generic).map_err(|e| said("WireGuard", e))?;
        for (index, _) in tunnels.iter().filter(|(_, n)| n != name) {
            // One gone since it was listed carries nothing.
            if device::get(generic, family, *index).is_ok_and(|s| s.fwmark == MARK) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn remove_rules(route: &mut Socket) {
        for v6 in [false, true] {
            let _ = link::delete_rule(route, v6, Rule::NotMarked { mark: MARK, table: TABLE }, RULE_NOT_MARKED);
            let _ = link::delete_rule(route, v6, Rule::MainWithoutDefault, RULE_MAIN_FIRST);
        }
    }

    /// The rules first, if this tunnel is the one that set them (its mark says), then the
    /// interface; its addresses and routes go with it.
    fn take_down(route: &mut Socket, generic: &mut Socket, index: u32) {
        let marked =
            device::family(generic).and_then(|f| device::get(generic, f, index)).is_ok_and(|s| s.fwmark == MARK);
        if marked {
            remove_rules(route);
        }
        let _ = link::delete(route, index);
    }

    /// Takes the tunnel `name` down. Ok(false) when it was not up; an interface of another
    /// kind with that name is never touched.
    pub fn down(name: &str) -> Result<bool, String> {
        let _one = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        let mut route = Socket::open(ROUTE).map_err(|e| said("the kernel's network settings", e))?;
        let mut generic = Socket::open(GENERIC).map_err(|e| said("the kernel's network settings", e))?;
        match link::find(&mut route, name).map_err(|e| said("looking for the interface", e))? {
            Some((index, kind)) if kind == link::KIND => {
                take_down(&mut route, &mut generic, index);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The tunnel `name` as the kernel has it; None when it is not up.
    pub fn status(name: &str) -> Result<Option<Status>, String> {
        let mut route = Socket::open(ROUTE).map_err(|e| said("the kernel's network settings", e))?;
        let Some((index, kind)) = link::find(&mut route, name).map_err(|e| said("looking for the interface", e))?
        else {
            return Ok(None);
        };
        if kind != link::KIND {
            return Ok(None);
        }
        let mut generic = Socket::open(GENERIC).map_err(|e| said("the kernel's network settings", e))?;
        let family = device::family(&mut generic).map_err(|e| said("WireGuard", e))?;
        device::get(&mut generic, family, index).map(Some).map_err(|e| said("reading the tunnel", e))
    }
}

#[cfg(target_os = "linux")]
pub use device::{PeerStatus, Status};
#[cfg(target_os = "linux")]
pub use tunnel::{down, status, up};
