//! vdm's side of a VPN for real: a settings file checked and kept, the tunnel brought up through
//! the kernel until its server answers, listed, taken down and forgotten.
//!
//! Needs to be root over a network and over vdm's state folder, so it runs only where it is
//! given namespaces of its own (`tools/linux/wireguard-check.sh`: no real root, the machine's
//! network and its real state folder never seen); anywhere else it says so and passes.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};
use vergence_dm::vpn::{self, Wanted};
use vergence_wireguard::netlink::{GENERIC, ROUTE, Socket};
use vergence_wireguard::{conf, device, link};

fn key_pair(route: &mut Socket, generic: &mut Socket, private: u8) -> (conf::Key, conf::Key) {
    let key = [private; 32];
    let index = link::create(route, "keys0", None).unwrap();
    let family = device::family(generic).unwrap();
    device::set(generic, family, index, &key, None, 0, &[]).unwrap();
    let public = device::get(generic, family, index).unwrap().public_key.unwrap();
    link::delete(route, index).unwrap();
    (key, public)
}

#[test]
fn a_vpn_kept_turned_on_listed_and_removed() {
    if std::env::var_os("VERGENCE_WIREGUARD_TEST_NAMESPACE").is_none() {
        eprintln!("skipped: run by tools/linux/wireguard-check.sh, in namespaces of its own");
        return;
    }
    let mut route = Socket::open(ROUTE).unwrap();
    let mut generic = Socket::open(GENERIC).unwrap();
    let (lo, _) = link::find(&mut route, "lo").unwrap().unwrap();
    link::set_up(&mut route, lo, true).unwrap();
    let (laptop, laptop_public) = key_pair(&mut route, &mut generic, 0x61);
    let (server, server_public) = key_pair(&mut route, &mut generic, 0x62);
    // The server, by itself: the other end of what vdm keeps.
    let there = conf::parse(&format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.8.1.1/24\nListenPort = 51041\n[Peer]\nPublicKey = {}\nAllowedIPs = 10.8.0.2/32\n",
        conf::encode(&server),
        conf::encode(&laptop_public)
    ))
    .unwrap();
    vergence_wireguard::up("server0", &there).unwrap();

    // The file as a person has it, checked as vdm checks it before its prompt.
    let text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = {}\nAllowedIPs = 10.8.1.0/24\nEndpoint = 127.0.0.1:51041\nPersistentKeepalive = 1\n",
        conf::encode(&laptop),
        conf::encode(&server_public)
    );
    assert!(vpn::saved().is_empty());
    let read = vpn::read("/home/someone/Downloads/Lab WG.conf", text.as_bytes()).unwrap();
    assert_eq!(read.name, "Lab-WG");
    vpn::save(&read).unwrap();
    assert_eq!(vpn::saved(), vec!["Lab-WG".to_string()]);
    // Root's alone: the folder and the file.
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(vpn::dir()).unwrap().permissions().mode() & 0o777, 0o700);
    let kept = vpn::dir().join("Lab-WG.conf");
    assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);

    // Kept, and off. The list never holds a key.
    let listed = vpn::answer(&Wanted::List);
    assert!(listed.starts_with("ok Lab-WG|down|some|-|0|0|127.0.0.1:51041|10.8.1.0/24"), "{listed}");
    assert!(!listed.contains(&conf::encode(&laptop)));

    // On: as the power socket's `vpn-up Lab-WG` is answered.
    assert_eq!(vpn::answer(&Wanted::from_line("vpn-up Lab-WG").unwrap()), "ok");
    assert!(link::find(&mut route, &vpn::interface("Lab-WG")).unwrap().is_some());
    let began = Instant::now();
    let entry = loop {
        let all = vpn::entries_from(vpn::answer(&Wanted::List).strip_prefix("ok ").unwrap());
        assert_eq!(all.len(), 1);
        if all[0].connected() {
            break all[0].clone();
        }
        assert!(all[0].up);
        assert!(began.elapsed() < Duration::from_secs(15), "no answer from the server in 15 s: {:?}", all[0]);
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(entry.sent > 0 && !entry.everything);
    // On again while on: still one tunnel, still fine.
    assert_eq!(vpn::answer(&Wanted::Up("Lab-WG".into())), "ok");

    // One that is not kept; then off, and forgotten.
    assert!(vpn::answer(&Wanted::Up("Nowhere".into())).starts_with("no: no VPN named Nowhere"));
    assert_eq!(vpn::answer(&Wanted::Down("Lab-WG".into())), "ok");
    assert_eq!(link::find(&mut route, &vpn::interface("Lab-WG")).unwrap(), None);
    assert_eq!(vpn::answer(&Wanted::Up("Lab-WG".into())), "ok");
    vpn::remove("Lab-WG").unwrap();
    assert_eq!(link::find(&mut route, &vpn::interface("Lab-WG")).unwrap(), None, "removed while on: taken down first");
    assert!(vpn::saved().is_empty() && !kept.exists());
    assert_eq!(vpn::answer(&Wanted::List), "ok ");
    vergence_wireguard::down("server0").unwrap();
}
