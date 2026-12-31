//! Any bytes at all through the reader. A message
//! comes from whoever chose to send it, so this damages sound messages at
//! random, and makes up others from the pieces that messages are built of,
//! and holds whatever comes: no panic, nothing that points outside the
//! message, nothing larger than the limits allow, and no time that grows
//! faster than the message does.
//!
//! Deterministic; `FUZZ_ITERS=2000000 cargo test --release -p vergence-mime --test fuzz`.

use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};
use vergence_mime::{Limits, Message, Part, parse};

const SAMPLES: [&[u8]; 4] = [
    b"From: Ada Lovelace <ada@example.org>\r\nTo: a@example.org, \"B, C\" <c@example.org> (see)\r\n\
Subject: =?utf-8?B?Q2Fmw6k=?= =?iso-8859-1?Q?=E9?=\r\nDate: Tue, 1 Dec 2026 14:05:09 -0600 (CST)\r\n\
Message-ID: <1@example.org>\r\nReferences: <0@example.org>\r\n <00@example.org>\r\n\r\nIt weaves.\r\n",
    b"Content-Type: multipart/mixed; boundary=\"outer\"\r\n\r\npreamble\r\n--outer\r\n\
Content-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\n\
Content-Type: text/plain; charset=iso-8859-15\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCaf=E9 =\r\nmore\r\n\
--inner\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>x</p>\r\n--inner--\r\n--outer\r\n\
Content-Type: application/octet-stream; name*0*=utf-8''caf%C3%A9; name*1=\".bin\"\r\n\
Content-Disposition: attachment; filename=\"../a\\\\b.bin\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAECAwQF\r\nBgc=\r\n\
--outer--\r\nepilogue\r\n",
    b"Content-Type: multipart/digest; boundary=d\n\n--d\nContent-Type: message/rfc822\n\n\
From: x@example.org\nContent-Type: multipart/mixed; boundary=e\n\n--e\n\ninner\n--e--\n--d--\n",
    b"From nobody Thu Jan  1 00:00:00 1970\nReceived: by a\n\twith b;\n\t1 Jan 1970 00:00:00 +0000\n\
Content-Type: TEXT/PLAIN; CHARSET=US-ASCII (plain)\nContent-ID: <c@example.org>\n\nbody",
];

/// The pieces messages are made of: a made-up message is these in any order.
const PIECES: [&[u8]; 40] = [
    b"\r\n",
    b"\n",
    b"\r",
    b" ",
    b"\t",
    b":",
    b";",
    b",",
    b"<",
    b">",
    b"(",
    b")",
    b"\"",
    b"\\",
    b"=",
    b"?",
    b"--",
    b"@",
    b"=?utf-8?B?",
    b"=?x?Q?",
    b"?=",
    b"Content-Type: ",
    b"multipart/mixed",
    b"message/rfc822",
    b"boundary=",
    b"b",
    b"--b",
    b"--b--",
    b"charset=",
    b"name*0*=",
    b"utf-8''",
    b"%C3",
    b"Content-Transfer-Encoding: ",
    b"base64",
    b"quoted-printable",
    b"From: ",
    b"Date: ",
    b"1 Jan 1970 00:00:00 +0000",
    b"\xc3",
    b"\xff",
];

fn made_up(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..rng.below(120) {
        if rng.one_in(10) {
            let n = 1 + rng.below(6);
            out.extend(rng.bytes(n));
        } else {
            out.extend_from_slice(PIECES[rng.below(PIECES.len())]);
        }
    }
    out
}

/// What must hold of any part, whatever the message said.
fn holds(p: &Part, raw: &[u8], depth: usize, limits: &Limits, count: &mut usize) {
    *count += 1;
    assert!(p.body.start <= p.body.end && p.body.end <= raw.len(), "a part outside the message: {:?}", p.body);
    assert!(depth <= limits.depth, "deeper than the limit");
    assert!(!p.kind.is_empty() && !p.sub.is_empty());
    if let Some(n) = &p.name {
        assert!(!n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\\']), "a name that is a path: {n:?}");
        assert!(!n.chars().any(char::is_control) && n.len() <= 200);
    }
    assert!(p.decoded(raw, 64).len() <= 64);
    if let Some(t) = p.text(raw, 64) {
        assert!(t.len() <= 4 * 64, "text longer than what it was made of");
    }
    for c in &p.children {
        assert!(c.body.start >= p.body.start && c.body.end <= p.body.end, "a part outside the part it is in");
        holds(c, raw, depth + 1, limits, count);
    }
}

fn check(test: &str, raw: &[u8], limits: &Limits) -> Message {
    trying(test, raw);
    let m = parse(raw, limits);
    let mut count = 0;
    holds(&m.root, raw, 0, limits, &mut count);
    assert!(count <= limits.parts + 1, "more parts than the limit: {count}");
    assert!(m.fields.len() <= limits.fields);
    for f in &m.fields {
        assert!(f.value.start <= f.value.end && f.value.end <= raw.len());
        assert!(!f.name.is_empty() && !f.name.contains(char::is_whitespace));
    }
    let s = &m.summary;
    for list in [&s.from, &s.sender, &s.reply_to, &s.to, &s.cc, &s.bcc] {
        assert!(list.len() <= limits.addresses);
        for a in list {
            // The only white space an address has is a plain space inside
            // its own quotes.
            let mut quoted = false;
            for c in a.mailbox.chars() {
                quoted ^= c == '"';
                assert!(!c.is_whitespace() || (c == ' ' && quoted), "{:?}", a.mailbox);
                assert!(!c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'));
            }
            assert!(a.mailbox.chars().count() <= 320 && !a.name.chars().any(char::is_control));
        }
    }
    assert!(!s.subject.chars().any(char::is_control));
    assert!(m.preview(raw, 80).chars().count() <= 80);
    let _ = (m.leaves(), m.attachments(), m.field(raw, "subject"));
    m
}

#[test]
fn damaged_messages() {
    let mut rng = Rng::new(0x6d61_696c);
    for i in 0..iters(30_000) {
        let raw = mutate(&mut rng, SAMPLES[i % SAMPLES.len()]);
        check("damaged_messages", &raw, &Limits::MAIL);
    }
}

#[test]
fn made_up_messages() {
    let mut rng = Rng::new(0x6d69_6d65);
    let small = Limits { header_bytes: 300, fields: 6, depth: 3, parts: 8, addresses: 4 };
    for i in 0..iters(30_000) {
        let raw = made_up(&mut rng);
        check("made_up_messages", &raw, if i % 2 == 0 { &Limits::MAIL } else { &small });
    }
}

#[test]
fn a_message_read_twice_reads_the_same() {
    let mut rng = Rng::new(7);
    for i in 0..iters(2_000) {
        let raw = mutate(&mut rng, SAMPLES[i % SAMPLES.len()]);
        assert_eq!(parse(&raw, &Limits::MAIL), parse(&raw, &Limits::MAIL));
    }
}

/// Messages built to cost more than their size: each is a megabyte, and
/// reading it must take a time that goes with its length, not its square.
#[test]
fn nothing_takes_long() {
    let n = 1 << 20;
    let repeat = |piece: &[u8]| piece.iter().copied().cycle().take(n).collect::<Vec<u8>>();
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("encoded words with no end", [b"Subject: ".to_vec(), repeat(b"=?utf-8?B?")].concat()),
        ("encoded words", [b"Subject: ".to_vec(), repeat(b"=?utf-8?B?QQ==?= ")].concat()),
        ("open brackets", [b"To: ".to_vec(), repeat(b"<")].concat()),
        ("open comments", [b"To: ".to_vec(), repeat(b"(")].concat()),
        ("commas", [b"To: ".to_vec(), repeat(b"a@b,")].concat()),
        ("identifiers", [b"References: ".to_vec(), repeat(b"<a>")].concat()),
        ("parameters", [b"Content-Type: a/b".to_vec(), repeat(b";x*0=y")].concat()),
        ("one parameter in pieces", [b"Content-Type: a/b".to_vec(), repeat(b";x*1*=%41")].concat()),
        ("fields", repeat(b"X: y\n")),
        ("folded lines", [b"X: y\n".to_vec(), repeat(b" z\n")].concat()),
        ("boundaries", [b"Content-Type: multipart/mixed; boundary=b\n\n".to_vec(), repeat(b"--b\n")].concat()),
        (
            "near boundaries",
            [b"Content-Type: multipart/mixed; boundary=bbbb\n\n".to_vec(), repeat(b"--bbb\n")].concat(),
        ),
        ("line ends", repeat(b"\r")),
    ];
    // Parts inside parts as deep as the bytes allow.
    let mut nested = Vec::new();
    let mut i = 0;
    while nested.len() < n {
        nested.extend(format!("Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n").into_bytes());
        i += 1;
    }
    cases.push(("parts inside parts", nested));
    // Every level's boundary found again at every level.
    let mut same = Vec::new();
    while same.len() < n {
        same.extend_from_slice(b"Content-Type: multipart/mixed; boundary=b\n\n--b\n");
    }
    cases.push(("one boundary at every level", same));

    // Generous for a debug build on a busy machine; a square would be hours.
    let most = Duration::from_secs(20);
    for (name, raw) in &cases {
        let start = Instant::now();
        let m = check("nothing_takes_long", raw, &Limits::MAIL);
        let _ = m.preview(raw, 200);
        assert!(start.elapsed() < most, "{name}: {:?}", start.elapsed());
    }
}
