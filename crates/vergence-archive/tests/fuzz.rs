//! Damaged archives through the real, confined helper, and the two readers
//! on this side of it (hostile input milestone 1, step 3). tests/unpack.rs
//! has the crafted cases one by one (names that climb out, links, size
//! lies); this damages sound archives at random and holds, whatever comes:
//! nothing made outside the folder, no link that leads out of it, nothing
//! writable by others or setuid, and a failure leaves only the archive.
//! The name cleaner and the helper's answer (a helper taken over by a
//! crafted archive says whatever it likes) are fuzzed in this process.
//!
//! Deterministic; FUZZ_ITERS lengthens the in-process runs and
//! FUZZ_HELPER_ITERS the helper's:
//! `FUZZ_ITERS=2000000 FUZZ_HELPER_ITERS=3000 cargo test --release -p vergence-archive --test fuzz`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use vergence_archive::make::{self, Format, Raw};
use vergence_archive::stream::{self, Message};
use vergence_archive::unpack::{self, Progress};
use vergence_fuzz::{Rng, iters, mutate, trying};

const HELPER: &str = env!("CARGO_BIN_EXE_vergence-unpack");

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vergence-archive-fuzz-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn helper_iters() -> usize {
    std::env::var("FUZZ_HELPER_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(150)
}

fn samples(dir: &Path) -> Vec<Vec<u8>> {
    let file = |n: &str, d: &[u8]| Raw { name: n.into(), perm: 0o644, data: d.to_vec(), ..Default::default() };
    let entries = vec![
        Raw { name: "top".into(), kind: 0o040000, perm: 0o755, ..Default::default() },
        file("top/one.txt", b"one"),
        file("top/sub/two.bin", &[7u8; 3000]),
        Raw {
            name: "top/link".into(),
            kind: 0o120000,
            perm: 0o777,
            symlink: Some("one.txt".into()),
            ..Default::default()
        },
        file("top/é漢.txt", b"names"),
        file("top/zeros", &[0u8; 70_000]),
    ];
    let mut out = Vec::new();
    for (i, format) in [Format::TarGz, Format::Zip].into_iter().enumerate() {
        let a = dir.join(format!("sample{i}"));
        make::write_raw(&a, format, &entries).unwrap();
        out.push(fs::read(&a).unwrap());
    }
    out
}

/// Every path under `root`, links not followed.
fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            out.push(p.clone());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&p, out);
            }
        }
    }
}

/// What must hold in `d` after any extraction, whatever the archive said.
fn nothing_escaped(d: &Path, i: usize) {
    let root = d.canonicalize().unwrap();
    let mut all = Vec::new();
    walk(d, &mut all);
    for p in all {
        let m = fs::symlink_metadata(&p).unwrap();
        if !m.file_type().is_symlink() {
            let mode = m.permissions().mode();
            assert_eq!(mode & 0o002, 0, "iteration {i}: {p:?} writable by others");
            assert_eq!(mode & 0o6000, 0, "iteration {i}: {p:?} setuid or setgid");
        } else {
            // Followed as far as it goes, a link stays inside.
            if let Ok(real) = p.canonicalize() {
                assert!(real.starts_with(&root), "iteration {i}: {p:?} leads to {real:?}");
            }
            let target = fs::read_link(&p).unwrap();
            assert!(!target.is_absolute(), "iteration {i}: {p:?} -> {target:?}");
        }
    }
}

#[test]
fn damaged_archives_through_the_helper_stay_inside() {
    let base = scratch("helper");
    let samples = samples(&base);
    let mut rng = Rng::new(40);
    let stop = Arc::new(AtomicBool::new(false));
    for i in 0..helper_iters() {
        let d = base.join(format!("{i}"));
        fs::create_dir_all(&d).unwrap();
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("archive-through-helper", &data);
        let a = d.join(if k == 0 { "a.tar.gz" } else { "a.zip" });
        fs::write(&a, &data).unwrap();
        let t = Instant::now();
        let r = unpack::list_with(Path::new(HELPER), &a, &stop)
            .and_then(|l| unpack::extract_with(Path::new(HELPER), &a, &d, &l, &Progress::default()));
        assert!(t.elapsed() < Duration::from_secs(20), "iteration {i}: {:?}", t.elapsed());
        nothing_escaped(&d, i);
        // And nothing beside the folder it was told to use.
        let mut beside: Vec<String> =
            fs::read_dir(&base).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        beside.sort();
        let mut want = vec![i.to_string(), "sample0".to_string(), "sample1".to_string()];
        want.sort();
        assert_eq!(beside, want, "iteration {i}: made beside the folder");
        if r.is_err() {
            // A failure leaves only the archive.
            let left: Vec<_> = fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left.len(), 1, "iteration {i}: left {left:?} after {r:?}");
        }
        fs::remove_dir_all(&d).unwrap();
    }
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn any_name_is_cleaned_or_refused() {
    let mut rng = Rng::new(41);
    let pieces: [&[u8]; 10] = [b"..", b".", b"/", b"\\", b"a", b"C:", b"\0", "é".as_bytes(), b"", b"x/y"];
    for i in 0..iters(200_000) {
        let mut name = Vec::new();
        for _ in 0..rng.below(8) {
            if rng.one_in(3) {
                let k = 1 + rng.below(4);
                name.extend(rng.bytes(k));
            } else {
                name.extend(pieces[rng.below(pieces.len())]);
            }
        }
        if let Some(parts) = unpack::clean(&name) {
            assert!(!parts.is_empty(), "iteration {i}");
            for p in &parts {
                assert!(!p.is_empty() && p != b".." && p != b".", "iteration {i}: {name:?} -> {parts:?}");
                assert!(!p.contains(&b'/') && !p.contains(&b'\\') && !p.contains(&0), "iteration {i}: {p:?}");
            }
            let drive = parts[0].len() == 2 && parts[0][1] == b':' && parts[0][0].is_ascii_alphabetic();
            assert!(!drive, "iteration {i}: a drive {name:?}");
        }
    }
}

#[test]
fn a_damaged_answer_from_the_helper_is_refused() {
    let mut sample = Vec::new();
    let h = stream::Header {
        kind: stream::Kind::File,
        perm: 0o644,
        mtime: 1_700_000_000,
        size: Some(5),
        name: b"a/b.txt".to_vec(),
        link: Vec::new(),
    };
    stream::write_entry(&mut sample, &h).unwrap();
    stream::write_data(&mut sample, b"hello").unwrap();
    stream::write_entry(&mut sample, &stream::Header { kind: stream::Kind::Symlink, link: b"b.txt".to_vec(), ..h })
        .unwrap();
    stream::write_failed(&mut sample, "a reason").unwrap();
    stream::write_end(&mut sample).unwrap();
    let mut rng = Rng::new(42);
    for i in 0..iters(100_000) {
        let data = mutate(&mut rng, &sample);
        trying("archive-answer", &data);
        let mut r = data.as_slice();
        let mut n = 0;
        while let Ok(m) = stream::read_message(&mut r) {
            n += 1;
            assert!(n <= data.len(), "iteration {i}");
            match m {
                Message::Entry(h) => assert!(h.name.len() <= stream::MAX_NAME && h.link.len() <= stream::MAX_NAME),
                Message::Data(d) => assert!(d.len() <= stream::MAX_CHUNK),
                Message::End => break,
                _ => {}
            }
        }
    }
}
