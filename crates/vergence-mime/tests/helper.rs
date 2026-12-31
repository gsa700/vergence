//! The real, confined helper, and the reader of its answers. The helper must say exactly what reading in this
//! process says, for sound messages and damaged ones; and whatever a helper
//! says, taken over or broken, the reader of its answer holds.
//!
//! `FUZZ_ITERS` lengthens the answer's fuzzing and `FUZZ_HELPER_ITERS` the
//! helper's: `FUZZ_ITERS=2000000 FUZZ_HELPER_ITERS=200000 cargo test
//! --release -p vergence-mime --test helper`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};
use vergence_mime::helper::{Error, Reader};
use vergence_mime::{Limits, Message, Part, parse, wire};

const HELPER: &str = env!("CARGO_BIN_EXE_vergence-mime");

fn reader() -> Reader {
    Reader::with(PathBuf::from(HELPER))
}

fn helper_iters() -> usize {
    std::env::var("FUZZ_HELPER_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000)
}

const SAMPLES: [&[u8]; 3] = [
    b"From: Ada Lovelace <ada@example.org>\r\nTo: a@example.org, \"B, C\" <c@example.org> (see)\r\n\
Subject: =?utf-8?B?Q2Fmw6k=?= and more\r\nDate: Tue, 1 Dec 2026 14:05:09 -0600\r\n\
Message-ID: <1@example.org>\r\nReferences: <0@example.org> <00@example.org>\r\nList-Id: A list <list.example.org>\r\n\r\n\
It weaves algebraic patterns.\r\n",
    b"Content-Type: multipart/mixed; boundary=\"outer\"\r\n\r\n--outer\r\n\
Content-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\n\
Content-Type: text/plain; charset=iso-8859-15\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCaf=E9 =A4 5\r\n\
--inner\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>x</p>\r\n--inner--\r\n--outer\r\n\
Content-Type: application/octet-stream\r\nContent-ID: <part@example.org>\r\n\
Content-Disposition: attachment; filename*=utf-8''caf%C3%A9.bin\r\nContent-Transfer-Encoding: base64\r\n\r\nAAECAwQF\r\nBgc=\r\n\
--outer--\r\n",
    b"Content-Type: multipart/digest; boundary=d\n\n--d\nContent-Type: message/rfc822\n\n\
From: x@example.org\nContent-Type: multipart/mixed; boundary=e\n\n--e\n\ninner\n--e--\n--d--\n",
];

fn parts<'a>(p: &'a Part, out: &mut Vec<&'a Part>) {
    out.push(p);
    for c in &p.children {
        parts(c, out);
    }
}

#[test]
fn the_helper_is_confined() {
    let status = std::process::Command::new(HELPER).arg("--check-confined").status().unwrap();
    // Killed by the filter at the open (Linux), or refused (FreeBSD: 4).
    assert!(!status.success(), "the helper could open a file after confining itself");
}

#[test]
fn the_helper_says_what_reading_here_says() {
    let mut r = reader();
    for raw in SAMPLES {
        let here = parse(raw, &Limits::MAIL);
        let there = r.read(raw, 40).unwrap();
        assert_eq!(there.message, here);
        assert_eq!(there.preview, here.preview(raw, 40));
        let mut all = Vec::new();
        parts(&here.root, &mut all);
        for p in all {
            assert_eq!(r.contents(raw, p, 1 << 20).unwrap(), p.decoded(raw, 1 << 20));
            assert_eq!(r.contents(raw, p, 3).unwrap(), p.decoded(raw, 3));
            if let Some(text) = p.text(raw, 1 << 20) {
                assert_eq!(r.text(raw, p, 1 << 20).unwrap(), text);
            }
        }
    }
}

#[test]
fn damaged_messages_through_the_helper() {
    let mut rng = Rng::new(0x68656c70);
    let mut r = reader();
    for i in 0..helper_iters() {
        let raw = mutate(&mut rng, SAMPLES[i % SAMPLES.len()]);
        trying("damaged_messages_through_the_helper", &raw);
        let there = r.read(&raw, 60).unwrap_or_else(|e| panic!("try {i}: {e}"));
        assert_eq!(there.message, parse(&raw, &Limits::MAIL), "try {i}");
    }
}

#[test]
fn every_message_can_have_a_helper_of_its_own() {
    let mut one_each = reader().replaced_after(1);
    let mut shared = reader().replaced_after(7);
    for i in 0..40 {
        let raw = SAMPLES[i % SAMPLES.len()];
        assert_eq!(one_each.read(raw, 10).unwrap(), shared.read(raw, 10).unwrap());
    }
}

#[test]
fn a_large_message_and_one_too_large() {
    let mut r = reader();
    let mut raw = b"Subject: large\r\nContent-Type: text/plain\r\n\r\n".to_vec();
    raw.resize(8 << 20, b'x');
    let start = Instant::now();
    let there = r.read(&raw, 10).unwrap();
    assert_eq!(there.message.summary.subject, "large");
    assert_eq!(there.preview, "xxxxxxxxxx");
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    assert_eq!(r.text(&raw, &there.message.root, 5).unwrap(), "xxxxx");

    let huge = vec![b'x'; wire::MOST_MESSAGE + 1];
    assert!(matches!(r.read(&huge, 10), Err(Error::TooLarge)));
    // And the reader goes on.
    assert!(r.read(SAMPLES[0], 10).is_ok());
}

#[test]
fn a_helper_that_is_not_one() {
    // Ends at once; never answers; answers nonsense; answers with a length no answer has.
    for (program, args, want) in [
        ("/bin/true", &[][..], "crashed"),
        ("/bin/sh", &["-c", "cat > /dev/null"][..], "timed out"),
        ("/bin/sh", &["-c", "printf '\\004\\000\\000\\000abcd'; cat > /dev/null"][..], "refused"),
        ("/bin/sh", &["-c", "printf '\\377\\377\\377\\377'; cat > /dev/null"][..], "refused"),
    ] {
        let dir = std::env::temp_dir().join(format!("vergence-mime-test-{}-{want}-{}", std::process::id(), args.len()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("helper");
        let line = std::iter::once(program.to_string())
            .chain(args.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))))
            .collect::<Vec<_>>()
            .join(" ");
        std::fs::write(&script, format!("#!/bin/sh\nexec {line}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut r = Reader::with(script).given(Duration::from_millis(400));
        let got = match r.read(SAMPLES[0], 10) {
            Err(Error::Crashed) | Err(Error::Io(_)) => "crashed",
            Err(Error::TimedOut) => "timed out",
            Err(Error::Refused(_)) => "refused",
            other => panic!("{program} {args:?}: {other:?}"),
        };
        assert_eq!(got, want, "{program} {args:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(matches!(Reader::with(PathBuf::from("/nonexistent/helper")).read(b"x", 1), Err(Error::Io(_))));
}

/// What the answer's reader must give for any bytes: an error, or a message
/// that holds as one read here would.
fn holds(m: &Message, len: usize, limits: &Limits) {
    fn part(p: &Part, inside: &std::ops::Range<usize>, depth: usize, limits: &Limits, count: &mut usize) {
        *count += 1;
        assert!(p.body.start <= p.body.end && p.body.start >= inside.start && p.body.end <= inside.end);
        assert!(depth <= limits.depth);
        if let Some(n) = &p.name {
            assert!(!n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\']) && n.len() <= 200);
            assert!(!n.chars().any(char::is_control));
        }
        for c in &p.children {
            part(c, &p.body, depth + 1, limits, count);
        }
    }
    let mut count = 0;
    part(&m.root, &(0..len), 0, limits, &mut count);
    assert!(count <= limits.parts + 1 && m.fields.len() <= limits.fields);
    for f in &m.fields {
        assert!(f.value.start <= f.value.end && f.value.end <= len);
    }
    let s = &m.summary;
    for list in [&s.from, &s.sender, &s.reply_to, &s.to, &s.cc, &s.bcc] {
        assert!(list.len() <= limits.addresses);
        for a in list {
            assert!(!a.name.chars().any(char::is_control) && !a.mailbox.contains(char::is_whitespace));
        }
    }
    assert!(!s.subject.chars().any(char::is_control));
}

#[test]
fn any_answer_is_read_safely() {
    // Sound answers, as the helper writes them, by asking it.
    let mut r = reader();
    let mut answers: Vec<(Vec<u8>, usize)> = Vec::new();
    for raw in SAMPLES {
        let m = r.read(raw, 30).unwrap();
        answers.push((wire::written(&m.message, &m.preview), raw.len()));
        // What is written reads back the same.
        assert_eq!(wire::message(&answers.last().unwrap().0, raw.len(), &Limits::MAIL, 30).unwrap().0, m.message);
    }
    let mut rng = Rng::new(0x77697265);
    let small = Limits { header_bytes: 300, fields: 6, depth: 2, parts: 4, addresses: 2 };
    let mut read = 0;
    for i in 0..iters(200_000) {
        let (sample, len) = &answers[i % answers.len()];
        let answer = mutate(&mut rng, sample);
        trying("any_answer_is_read_safely", &answer);
        // A message shorter than the one the answer was for: its places
        // must be refused, not followed.
        for (len, limits) in [(*len, &Limits::MAIL), (len / 2, &Limits::MAIL), (*len, &small)] {
            if let Ok((m, preview)) = wire::message(&answer, len, limits, 30) {
                holds(&m, len, limits);
                assert!(preview.chars().count() <= 30);
                read += 1;
            }
        }
    }
    // Most damage is refused; some reads as another sound message.
    assert!(read > 0);
}

/// The largest message there may be, all of it one header line of
/// identifiers, or of addresses: read well inside the time a helper has,
/// and its answer small.
#[test]
fn the_largest_message_of_one_line() {
    for (field, piece) in [("References", " <0123456789@example.org>"), ("To", "\u{80}\u{80} <a@example.org>, ")] {
        let mut raw = format!("{field}:").into_bytes();
        while raw.len() < vergence_mime::wire::MOST_MESSAGE - 64 {
            raw.extend_from_slice(piece.as_bytes());
        }
        let start = std::time::Instant::now();
        let got = reader().read(&raw, 200).unwrap();
        assert!(start.elapsed() < vergence_mime::helper::TIMEOUT / 4, "{field}: {:?}", start.elapsed());
        assert!(got.message.notes.contains(&vergence_mime::Note::HeadersCut), "{field}");
        assert_eq!(got.message, parse(&raw, &Limits::MAIL), "{field}");
    }
}
