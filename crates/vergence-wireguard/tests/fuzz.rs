//! Damaged and crafted tunnel files (hostile input milestone 1, step 3).
//! A .conf comes from somewhere else and what it says is carried out by
//! root, so the reader is strict; this holds it to that under damage: any
//! text read or refused with words, never a panic; what is taken stays
//! within the limits and has sound values; a file with a command line
//! (PreUp, PostUp, PreDown, PostDown) is never taken, however it is
//! spelled; a key reads back as written or not at all.
//!
//! Deterministic; FUZZ_ITERS lengthens it:
//! `FUZZ_ITERS=2000000 cargo test --release -p vergence-wireguard --test fuzz`.

use vergence_fuzz::{Rng, iters, mutate, trying};
use vergence_wireguard::conf::{self, ADDRESSES_MOST, ALLOWED_MOST, FILE_MOST, PEERS_MOST};

const PRIVATE: &str = "YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";
const PUBLIC: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";
const SHARED: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PUBLIC2: &str = "BAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn sample() -> String {
    format!(
        "# A provider's file\n[Interface]\nPrivateKey = {PRIVATE}\nAddress = 10.6.210.2/24, fd00:6:210::2/64\nDNS = 10.0.1.1\nMTU = 1420\nListenPort = 51820\n\n[Peer]\nPublicKey = {PUBLIC}\nPresharedKey = {SHARED}\nAllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = vpn.example.net:51820\nPersistentKeepalive = 25\n\n[Peer]\nPublicKey = {PUBLIC2}\nAllowedIPs = 10.0.1.7/24\nEndpoint = [2001:db8::1]:443\n"
    )
}

/// Line-level changes a hand-edited or crafted file has: lines repeated,
/// dropped, swapped, a command line added in some spelling.
fn mutate_lines(rng: &mut Rng, text: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for _ in 0..1 + rng.below(3) {
        let n = lines.len().max(1);
        match rng.below(6) {
            0 => {
                let l = lines.get(rng.below(n)).cloned().unwrap_or_default();
                let at = rng.below(lines.len() + 1);
                lines.insert(at, l);
            }
            1 if !lines.is_empty() => {
                lines.remove(rng.below(n));
            }
            2 if lines.len() > 1 => {
                let (a, b) = (rng.below(n), rng.below(n));
                lines.swap(a, b);
            }
            3 => {
                let key = ["PostUp", "postup", "POSTUP", " PreUp", "PreDown\t", "PostDown"][rng.below(6)];
                let at = rng.below(lines.len() + 1);
                lines.insert(at, format!("{key} = iptables -A FORWARD -j ACCEPT"));
            }
            4 => {
                // A peer's networks many times over: the limits must hold.
                let at = rng.below(lines.len() + 1);
                let nets: Vec<String> =
                    (0..rng.below(400)).map(|i| format!("10.{}.{}.0/24", i / 256, i % 256)).collect();
                lines.insert(at, format!("AllowedIPs = {}", nets.join(", ")));
            }
            _ => {
                let at = rng.below(lines.len() + 1);
                lines.insert(at, "[Peer]".into());
            }
        }
    }
    lines.join("\n")
}

/// Whether `text` has a command line the reader must refuse: what parse
/// would read as a key, compared as it compares keys.
fn has_command(text: &str) -> bool {
    text.lines().any(|raw| {
        let line = raw.split('#').next().unwrap_or_default().trim();
        line.split_once('=').is_some_and(|(k, _)| {
            matches!(k.trim().to_ascii_lowercase().as_str(), "preup" | "postup" | "predown" | "postdown")
        })
    })
}

fn check(text: &str, i: usize) {
    match conf::parse(text) {
        Ok(c) => {
            assert!(text.len() <= FILE_MOST, "iteration {i}: a file past the limit taken");
            assert!(!has_command(text), "iteration {i}: a file with a command taken");
            assert!(c.addresses.len() <= ADDRESSES_MOST && c.peers.len() <= PEERS_MOST, "iteration {i}");
            assert!(!c.peers.is_empty(), "iteration {i}: a tunnel to no one");
            for n in c.addresses.iter().chain(c.peers.iter().flat_map(|p| p.allowed.iter())) {
                let most = if n.addr.is_ipv4() { 32 } else { 128 };
                assert!(n.prefix <= most, "iteration {i}: {n:?}");
            }
            for p in &c.peers {
                assert!(p.allowed.len() <= ALLOWED_MOST, "iteration {i}");
                if let Some(e) = &p.endpoint {
                    assert!(!e.host.is_empty() && e.port > 0, "iteration {i}: {e:?}");
                }
            }
            // What was taken says itself without its keys.
            let said = format!("{c:?}") + &c.summary();
            assert!(!said.contains(PRIVATE) && !said.contains(SHARED), "iteration {i}: a key printed");
        }
        Err(why) => assert!(!why.is_empty(), "iteration {i}: refused without a word"),
    }
}

#[test]
fn damaged_files_are_read_strictly_or_refused() {
    let base = sample();
    assert!(conf::parse(&base).is_ok());
    let mut rng = Rng::new(50);
    for i in 0..iters(30_000) {
        let text = if rng.one_in(2) {
            mutate_lines(&mut rng, &base)
        } else {
            String::from_utf8_lossy(&mutate(&mut rng, base.as_bytes())).into_owned()
        };
        trying("wireguard-file", text.as_bytes());
        check(&text, i);
    }
}

#[test]
fn a_key_reads_back_as_written_or_not_at_all() {
    let mut rng = Rng::new(51);
    for i in 0..iters(100_000) {
        let key: [u8; 32] = std::array::from_fn(|_| rng.next_u64() as u8);
        let text = conf::encode(&key);
        assert_eq!(conf::decode(&text), Some(key), "iteration {i}");
        let damaged = String::from_utf8_lossy(&mutate(&mut rng, text.as_bytes())).into_owned();
        trying("wireguard-key", damaged.as_bytes());
        if let Some(k) = conf::decode(&damaged) {
            assert_eq!(conf::encode(&k), damaged, "iteration {i}: two spellings of one key");
        }
    }
}
