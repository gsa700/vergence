//! The bus's compatibility test (app packages milestone 1, step 3): frames
//! recorded from real sessions (`vergence_protocol::record`, kept in
//! `tests/fixtures/bus-<version>.frames` at releases) must still decode, and
//! encode again to the bytes they were, with at most new fields after them.
//! That is what a program built for that version needs of today's server and
//! today's programs need of an older peer: the protocol grows by addition.
//! A recording older than the floor is skipped (the floor moved past it).

use vergence_protocol::bus::{ClientMsg, FLOOR, ServerMsg};
use vergence_protocol::record::{self, Dir};

fn recordings() -> Vec<(u32, std::path::PathBuf)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(v) = name.strip_prefix("bus-").and_then(|n| n.strip_suffix(".frames")).and_then(|v| v.parse().ok())
        {
            out.push((v, e.path()));
        }
    }
    out.sort();
    out
}

#[test]
fn recorded_frames_still_read_and_write_the_same() {
    let mut checked = 0;
    let mut failed = Vec::new();
    for (version, path) in recordings() {
        if version < FLOOR {
            continue;
        }
        for (dir, frame) in record::read(&std::fs::read(&path).unwrap()) {
            let again = match dir {
                Dir::FromClient => ClientMsg::decode(&frame)
                    .map_err(|u| u.error.to_string())
                    .and_then(|m| m.encode_with_fds().map(|(b, _)| b).map_err(|e| e.to_string())),
                Dir::ToClient => ServerMsg::decode(&frame)
                    .map_err(|e| e.to_string())
                    .and_then(|m| m.encode_with_fds().map(|(b, _)| b).map_err(|e| e.to_string())),
            };
            let what = format!("bus {version}, {dir:?} opcode {}", frame.opcode);
            match again {
                Err(e) => failed.push(format!("{what}: no longer reads: {e}")),
                Ok(bytes) if !bytes.get(6..).is_some_and(|p| p.starts_with(&frame.payload)) => {
                    failed.push(format!("{what}: writes differently (a field changed, not added at the end)"))
                }
                Ok(_) => checked += 1,
            }
        }
    }
    assert!(failed.is_empty(), "{} of {} frames:\n{}", failed.len(), checked + failed.len(), failed.join("\n"));
    eprintln!("{checked} recorded frames still read and write the same");
}
