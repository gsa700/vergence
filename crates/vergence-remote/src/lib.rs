//! Vergence Remote (remote milestone 1): using a
//! Vergence machine from another as if sitting at it, over SSH.
//!
//! This crate is the protocol both sides speak (proto.rs) and the
//! compression of frames' rectangles (lz.rs, our own, in LZ4's published
//! block format). It has no platform code, so every viewer (on Vergence,
//! the Mac, Windows) and the host's program share it. The host's server
//! draws each frame at the viewer's size and scale and sends only what
//! changed ("Frames, not display lists" in the plan).
//!
//! Start reading: proto.rs's module comment (the stream), then
//! [`proto::Frame::apply`] (where the viewer meets untrusted input).

pub mod age;
pub mod chain;
pub mod client;
pub mod clip;
pub mod ear;
pub mod files;
pub mod lz;
pub mod proto;
pub mod sound;

/// The host's socket for Vergence Remote, beside the session's bus: the
/// server listens on it, `vergence-remote` connects to it.
pub fn socket_for(runtime: &std::path::Path, session: &str) -> std::path::PathBuf {
    runtime.join(format!("vergence-remote-{session}"))
}

/// The running session's remote socket, for `vergence-remote` run over SSH
/// (where neither VERGENCE_BUS nor, often, XDG_RUNTIME_DIR is set): in
/// `$XDG_RUNTIME_DIR`, or the usual runtime folders for this user, the
/// `vergence-remote-*` sockets something answers on. More than one (two
/// sessions) is an error the person sees.
pub fn find_socket() -> Result<std::path::PathBuf, String> {
    let mut live = live_sockets();
    match live.len() {
        0 => Err("no Vergence session is running for this user here".into()),
        1 => Ok(live.remove(0)),
        _ => Err("more than one Vergence session is running for this user here".into()),
    }
}

/// A desktop's size as a person chooses it and `--desktop` carries it,
/// "1920x1080"; None for anything else, or a size no session is made at.
pub fn desktop_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.trim().split_once('x')?;
    let px = (w.parse().ok()?, h.parse().ok()?);
    ((640..=8192).contains(&px.0) && (400..=8192).contains(&px.1)).then_some(px)
}

/// The screen, in pixels and its scale, on which a desktop with the room of
/// `size` fills a viewer's window of `window` pixels. Never drawn smaller than
/// at scale 1 (the view is, for a smaller window), nor with more pixels than a
/// view may have. The scale is in 120ths, as every screen's is: one between
/// would be rounded there, and the room with it. So the window may be up to a
/// hundredth larger, which the viewer leaves empty.
pub fn looks_like(size: (u32, u32), window: (u32, u32)) -> ((u32, u32), f64) {
    const MOST: f64 = 25_000_000.0;
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let fits = (window.0 as f64 / w).min(window.1 as f64 / h);
    let scale = fits.min((MOST / (w * h)).sqrt()).min(8192.0 / w.max(h)).clamp(1.0, 8.0);
    let steps = (scale * 120.0 + 1e-6).floor();
    // Down: a screen's points are its pixels at the scale, rounded up, so a
    // part of a pixel more here would be a point more there.
    let px = |side: f64| (side * steps / 120.0 + 1e-6).floor() as u32;
    ((px(w), px(h)), steps / 120.0)
}

#[cfg(test)]
mod size_tests {
    #[test]
    fn a_desktop_keeps_its_room_in_any_window() {
        use super::looks_like;
        assert_eq!(looks_like((1280, 720), (2560, 1440)), ((2560, 1440), 2.0));
        let (px, scale) = looks_like((1920, 1080), (2870, 1945));
        assert_eq!(px, (2864, 1611), "as wide as the window, but for a hundredth");
        assert_eq!(scale, 179.0 / 120.0);
        for w in 1280..4000 {
            let (px, scale) = looks_like((1600, 900), (w, 3000));
            assert!(px.0 <= w.max(1600), "{w}: {px:?}");
            for (side, room) in [(px.0, 1600.0), (px.1, 900.0)] {
                assert_eq!((side as f64 / scale - 1e-6).ceil(), room, "in a window {w} wide");
            }
        }
        assert_eq!(looks_like((1920, 1080), (960, 540)), ((1920, 1080), 1.0), "a smaller window");
        let (px, _) = looks_like((1280, 720), (16384, 16384));
        assert!(px.0 <= 8192 && px.0 as u64 * px.1 as u64 <= 25_010_000, "{px:?}");
        assert_eq!(looks_like((8192, 8192), (8192, 8192)), ((8192, 8192), 1.0));
    }
}

/// This account's user id.
pub fn uid() -> u32 {
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid cannot fail.
    unsafe { getuid() }
}

/// The runtime directory of a session with no monitors that `vergence-remote`
/// started (remote milestone 1, step 6): its own, not the SSH login's (which
/// goes when that login does, and the session stays), and apart from a desk
/// session's. VERGENCE_MONITORLESS_DIR for the tests.
pub fn monitorless_dir() -> std::path::PathBuf {
    match std::env::var_os("VERGENCE_MONITORLESS_DIR").filter(|d| !d.is_empty()) {
        Some(d) => d.into(),
        None => format!("/tmp/vergence-monitorless-{}", uid()).into(),
    }
}

/// Every live remote socket of this user's sessions: in XDG_RUNTIME_DIR when
/// it is set, else the usual places; and a session with no monitors' own
/// directory always.
pub fn live_sockets() -> Vec<std::path::PathBuf> {
    let uid = uid();
    let mut dirs: Vec<std::path::PathBuf> = match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => vec![d.into()],
        None => {
            let mut v: Vec<std::path::PathBuf> =
                vec![format!("/run/user/{uid}").into(), format!("/tmp/xdg-{uid}").into()];
            if let Ok(user) = std::env::var("USER") {
                v.push(format!("/var/run/xdg/{user}").into());
            }
            v
        }
    };
    dirs.push(monitorless_dir());
    let mut live = Vec::new();
    for d in dirs {
        for p in live_in(&d, uid) {
            if !live.contains(&p) {
                live.push(p);
            }
        }
    }
    live
}

/// The live remote sockets in `dir`; none unless it is a real folder (not a
/// link) of `us`, closed to everyone else, as the server requires of the one
/// it listens in. The usual places are partly in /tmp, where any account can
/// make a folder of that name first: a socket in one would be handed
/// everything the viewer types.
fn live_in(dir: &std::path::Path, us: u32) -> Vec<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == us && m.mode() & 0o077 == 0) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("vergence-remote-"))
        .map(|e| e.path())
        .filter(|p| connect(p).is_ok())
        .collect()
}

/// A connection to the session's remote socket at `path`, refused unless a
/// program of this account answers there.
pub fn connect(path: &std::path::Path) -> std::io::Result<std::os::unix::net::UnixStream> {
    let s = std::os::unix::net::UnixStream::connect(path)?;
    if !vergence_protocol::sock::same_user(&s) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "another account's program answers there",
        ));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn sockets_only_in_a_folder_of_our_own() {
        let base = std::env::temp_dir().join(format!("vergence-remote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("run");
        std::fs::create_dir_all(&dir).unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        let socket = dir.join("vergence-remote-x");
        let _listening = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        mode(0o700);
        assert_eq!(live_in(&dir, uid()), std::slice::from_ref(&socket));
        assert!(live_in(&dir, uid() + 1).is_empty(), "another account's folder");
        for open in [0o755, 0o777, 0o770] {
            mode(open);
            assert!(live_in(&dir, uid()).is_empty(), "open to others ({open:o})");
        }
        mode(0o700);
        let link = base.join("link");
        symlink(&dir, &link).unwrap();
        assert!(live_in(&link, uid()).is_empty(), "a link");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
