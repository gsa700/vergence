//! One player (media player milestone 1, as Close-Up's hand.rs): the first
//! `vergence-player` listens on a socket of its own (owner-only, in the
//! runtime directory); starting it again hands its files to that one, which
//! plays them in place of what played (or after it, `--queue`), and exits.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The most files one request names, and the longest path.
const MAX_FILES: usize = 256;
const MAX_PATH: usize = 4096;

fn socket_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    Some(dir.join("vergence-player.sock"))
}

/// What another start hands over: whether its files go after what plays
/// (true) or take its place, and the files.
pub type Handed = (bool, Vec<PathBuf>);

/// A second start's files, as one line: "open" or "queue", then each path, tab-separated.
pub fn encode(queue: bool, files: &[PathBuf]) -> String {
    let mut fields = vec![if queue { "queue" } else { "open" }.to_string()];
    fields.extend(files.iter().map(|f| f.to_string_lossy().replace(['\t', '\n'], " ")));
    fields.join("\t") + "\n"
}

pub fn decode(line: &str) -> Option<Handed> {
    let mut f = line.trim_end_matches('\n').split('\t');
    let queue = match f.next()? {
        "open" => false,
        "queue" => true,
        _ => return None,
    };
    Some((queue, f.filter(|p| !p.is_empty() && p.len() <= MAX_PATH).take(MAX_FILES).map(PathBuf::from).collect()))
}

/// Asks a running player to open `files` (none: to come forward). True if one said yes.
pub fn hand_over(queue: bool, files: &[PathBuf]) -> bool {
    let Some(path) = socket_path() else { return false };
    let Ok(mut s) = UnixStream::connect(&path) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    if s.write_all(encode(queue, files).as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Becomes the player others hand over to: each request's files go to
/// `inbox` and `wake` is called. False if the socket could not be made.
pub fn listen(inbox: Arc<Mutex<Vec<Handed>>>, wake: impl Fn() + Send + 'static) -> bool {
    let Some(path) = socket_path() else { return false };
    // A socket nobody answers on is left from one that went away.
    if UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(listener) = UnixListener::bind(&path) else { return false };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::Builder::new()
        .name("handover".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                if BufReader::new(&stream).read_line(&mut line).is_ok()
                    && line.len() <= MAX_FILES * (MAX_PATH + 1) + 8
                    && let Some(files) = decode(&line)
                {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(files);
                    let _ = (&stream).write_all(b"ok\n");
                    wake();
                }
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_survives_the_line() {
        let files = vec![PathBuf::from("/home/a/one.mkv"), PathBuf::from("/tmp/with space.flac")];
        assert_eq!(decode(&encode(false, &files)), Some((false, files.clone())));
        assert_eq!(decode(&encode(true, &files)), Some((true, files)));
        assert_eq!(decode(&encode(false, &[])), Some((false, vec![])));
        assert_eq!(decode("close\t/x\n"), None);
    }
}
