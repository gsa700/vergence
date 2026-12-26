//! Two real tunnels shaking hands, through the kernel's WireGuard.
//!
//! Needs the right to change the network, so it runs only where it is given a network
//! namespace of its own (`tools/linux/wireguard-check.sh` does: `unshare -Urn`, no root, the
//! machine's own network never seen); anywhere else every test here says so and passes.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};
use vergence_wireguard::netlink::{GENERIC, ROUTE, Socket};
use vergence_wireguard::{conf, device, link};

/// Whether this process is alone in a network namespace it may change: asked for by name, so
/// a test run as root on a real machine never touches that machine's network.
fn namespace() -> bool {
    std::env::var_os("VERGENCE_WIREGUARD_TEST_NAMESPACE").is_some()
}

/// The namespace as each test wants it: its loopback up (it is down as the namespace is
/// made), and nothing left of a test before this one that failed halfway.
fn prepare(route: &mut Socket) {
    let (lo, _) = link::find(route, "lo").unwrap().unwrap();
    link::set_up(route, lo, true).unwrap();
    for (index, _) in link::list(route, link::KIND).unwrap() {
        link::delete(route, index).unwrap();
    }
}

/// A key pair the kernel makes: an interface given the private key says the public one.
fn keys(route: &mut Socket, generic: &mut Socket, private: u8) -> (conf::Key, conf::Key) {
    let key = [private; 32];
    let index = link::create(route, "keys0", None).unwrap();
    let family = device::family(generic).unwrap();
    device::set(generic, family, index, &key, None, 0, &[]).unwrap();
    let public = device::get(generic, family, index).unwrap().public_key.unwrap();
    link::delete(route, index).unwrap();
    (key, public)
}

fn settings(private: &conf::Key, address: &str, port: u16, peer: &conf::Key, allowed: &str, to: Option<u16>) -> String {
    let endpoint = to.map(|p| format!("Endpoint = 127.0.0.1:{p}\nPersistentKeepalive = 1\n")).unwrap_or_default();
    format!(
        "[Interface]\nPrivateKey = {}\nAddress = {address}\nListenPort = {port}\nMTU = 1380\n[Peer]\nPublicKey = {}\nAllowedIPs = {allowed}\n{endpoint}",
        conf::encode(private),
        conf::encode(peer)
    )
}

#[test]
fn two_tunnels_shake_hands_and_come_down() {
    if !namespace() {
        eprintln!("skipped: run by tools/linux/wireguard-check.sh, in a network namespace of its own");
        return;
    }
    let mut route = Socket::open(ROUTE).unwrap();
    let mut generic = Socket::open(GENERIC).unwrap();
    prepare(&mut route);
    let (a_private, a_public) = keys(&mut route, &mut generic, 0x11);
    let (b_private, b_public) = keys(&mut route, &mut generic, 0x22);
    assert_ne!(a_public, b_public);

    // A is the laptop: it knows where B is and keeps the path open. B is the server.
    let a = conf::parse(&settings(&a_private, "10.9.0.2/32", 51001, &b_public, "10.9.1.7/24", Some(51002))).unwrap();
    let b = conf::parse(&settings(&b_private, "10.9.1.1/24", 51002, &a_public, "10.9.0.2/32", None)).unwrap();
    vergence_wireguard::up("vgb", &b).unwrap();
    vergence_wireguard::up("vga", &a).unwrap();
    assert_eq!(link::list(&mut route, link::KIND).unwrap().len(), 2);

    // The keepalive starts the handshake by itself; a second or two.
    let began = Instant::now();
    let shook = loop {
        let s = vergence_wireguard::status("vga").unwrap().unwrap();
        if s.peers[0].last_handshake.is_some() {
            break s;
        }
        assert!(began.elapsed() < Duration::from_secs(15), "no handshake in 15 s: {s:?}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(shook.public_key, Some(a_public));
    assert_eq!(shook.listen_port, 51001);
    assert_eq!(shook.fwmark, 0);
    assert_eq!(shook.peers[0].public_key, b_public);
    assert_eq!(shook.peers[0].endpoint, Some("127.0.0.1:51002".parse().unwrap()));
    assert!(shook.peers[0].sent > 0);
    // The server learned where the laptop is from the handshake itself.
    let server = vergence_wireguard::status("vgb").unwrap().unwrap();
    assert!(server.peers[0].last_handshake.is_some() && server.peers[0].received > 0);
    assert_eq!(server.peers[0].endpoint, Some("127.0.0.1:51001".parse().unwrap()));

    // Up again over itself: replaced, not doubled.
    vergence_wireguard::up("vga", &a).unwrap();
    assert_eq!(link::list(&mut route, link::KIND).unwrap().len(), 2);

    assert_eq!(vergence_wireguard::down("vga"), Ok(true));
    assert_eq!(vergence_wireguard::down("vga"), Ok(false));
    assert_eq!(vergence_wireguard::status("vga"), Ok(None));
    assert_eq!(vergence_wireguard::down("vgb"), Ok(true));
    assert!(link::list(&mut route, link::KIND).unwrap().is_empty());
}

#[test]
fn a_tunnel_for_everything_sets_its_rules_and_takes_them_away() {
    if !namespace() {
        eprintln!("skipped: run by tools/linux/wireguard-check.sh, in a network namespace of its own");
        return;
    }
    let mut route = Socket::open(ROUTE).unwrap();
    let mut generic = Socket::open(GENERIC).unwrap();
    prepare(&mut route);
    let rules = || {
        std::process::Command::new("ip")
            .args(["rule", "show"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let (private, _) = keys(&mut route, &mut generic, 0x33);
    let (_, peer) = keys(&mut route, &mut generic, 0x44);
    let all =
        conf::parse(&settings(&private, "10.9.2.2/32, fd00:9::2/128", 51003, &peer, "0.0.0.0/0, ::/0", Some(51004)))
            .unwrap();
    assert!(all.takes_everything());
    vergence_wireguard::up("vgall", &all).unwrap();
    let s = vergence_wireguard::status("vgall").unwrap().unwrap();
    assert_eq!(s.fwmark, vergence_wireguard::MARK);
    if let Ok(text) = rules() {
        assert!(text.contains("not from all fwmark 0xca6c lookup 51820"), "{text}");
        assert!(text.contains("suppress_prefixlength 0"), "{text}");
    }
    let routes = || {
        std::process::Command::new("ip")
            .args(["route", "show", "table", "51820"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let before = (rules().ok(), routes().ok());
    // A second one for everything is refused, and leaves the first as it was:
    // its rules and its route too, or all would go out past it.
    let second = conf::parse(&settings(&private, "10.9.2.3/32", 51006, &peer, "0.0.0.0/0", Some(51004))).unwrap();
    let why = vergence_wireguard::up("vgall2", &second).unwrap_err();
    assert!(why.contains("already carries all"), "{why}");
    assert_eq!(
        link::list(&mut route, link::KIND).unwrap(),
        vec![(link::find(&mut route, "vgall").unwrap().unwrap().0, "vgall".to_string())]
    );
    assert_eq!(vergence_wireguard::status("vgall").unwrap().unwrap().fwmark, vergence_wireguard::MARK);
    assert_eq!((rules().ok(), routes().ok()), before);
    if let Some(text) = &before.1 {
        assert!(text.contains("dev vgall"), "{text}");
    }

    // The first one again, over itself, is no second one.
    vergence_wireguard::up("vgall", &all).unwrap();
    assert_eq!((rules().ok(), routes().ok()), before);

    assert_eq!(vergence_wireguard::down("vgall"), Ok(true));
    if let Ok(text) = rules() {
        assert!(!text.contains("51820") && !text.contains("suppress_prefixlength"), "{text}");
    }
}

#[test]
fn what_is_not_ours_is_left_alone() {
    if !namespace() {
        eprintln!("skipped: run by tools/linux/wireguard-check.sh, in a network namespace of its own");
        return;
    }
    let mut route = Socket::open(ROUTE).unwrap();
    let mut generic = Socket::open(GENERIC).unwrap();
    prepare(&mut route);
    let (private, public) = keys(&mut route, &mut generic, 0x55);
    let c = conf::parse(&settings(&private, "10.9.3.2/32", 51005, &public, "10.9.4.0/24", None)).unwrap();
    // The loopback is an interface of another kind: never replaced, never taken down.
    assert!(vergence_wireguard::up("lo", &c).unwrap_err().contains("already named lo"));
    assert_eq!(vergence_wireguard::down("lo"), Ok(false));
    assert_eq!(vergence_wireguard::status("lo"), Ok(None));
    assert!(link::find(&mut route, "lo").unwrap().is_some());
    // A server that cannot be found: nothing is made.
    let lost = conf::parse(
        &settings(&private, "10.9.3.2/32", 51005, &public, "10.9.4.0/24", None)
            .replace("AllowedIPs", "Endpoint = no-such-host.invalid:51820\nAllowedIPs"),
    )
    .unwrap();
    assert!(vergence_wireguard::up("vglost", &lost).unwrap_err().contains("could not be found"));
    assert_eq!(link::find(&mut route, "vglost").unwrap(), None);
}

#[test]
fn a_network_the_machine_is_on_keeps_its_own_route() {
    if !namespace() {
        eprintln!("skipped: run by tools/linux/wireguard-check.sh, in a network namespace of its own");
        return;
    }
    let ip = |args: &str| {
        std::process::Command::new("ip")
            .args(args.split(char::is_whitespace))
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if ip("-V").is_err() {
        eprintln!("skipped: no `ip` to make the home network with");
        return;
    }
    let mut route = Socket::open(ROUTE).unwrap();
    let mut generic = Socket::open(GENERIC).unwrap();
    prepare(&mut route);
    // "Home": a network this machine is on directly, its route as a DHCP client leaves it.
    ip("link add home0 type veth peer name home1").unwrap();
    ip("link set home0 up").unwrap();
    ip("link set home1 up").unwrap();
    ip("addr add 10.9.5.14/24 dev home0 noprefixroute").unwrap();
    ip("route add 10.9.5.0/24 dev home0 metric 3003").unwrap();
    let before = ip("route show 10.9.5.0/24").unwrap();
    assert!(before.contains("dev home0") && before.contains("metric 3003"), "{before}");
    // A tunnel to that same network, turned on while at home.
    let (private, public) = keys(&mut route, &mut generic, 0x66);
    let c = conf::parse(&settings(&private, "10.9.6.4/32", 51007, &public, "10.9.5.0/24, 10.9.6.0/24", None)).unwrap();
    vergence_wireguard::up("vghome", &c).unwrap();
    let both = ip("route show 10.9.5.0/24").unwrap();
    assert!(both.contains("dev home0") && both.contains("dev vghome"), "{both}");
    // Home is still reached directly; what only the tunnel carries goes through it.
    let home = ip("route get 10.9.5.7").unwrap();
    assert!(home.contains("dev home0") && !home.contains("vghome"), "{home}");
    assert!(ip("route get 10.9.6.1").unwrap().contains("dev vghome"));
    // Up again over itself, then down: home's route is as it was.
    vergence_wireguard::up("vghome", &c).unwrap();
    assert_eq!(vergence_wireguard::down("vghome"), Ok(true));
    assert_eq!(ip("route show 10.9.5.0/24").unwrap(), before);
    ip("link del home0").unwrap();
}
