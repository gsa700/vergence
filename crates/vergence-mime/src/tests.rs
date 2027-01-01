use super::*;

const L: Limits = Limits::MAIL;

fn addr(name: &str, mailbox: &str) -> Address {
    Address { name: name.into(), mailbox: mailbox.into() }
}

#[test]
fn a_plain_message() {
    let raw = b"From: Ada Lovelace <ada@example.org>\r\nTo: charles@example.org\r\nSubject: The engine\r\n\
Date: Tue, 1 Dec 2026 14:05:09 -0600\r\nMessage-ID: <1@example.org>\r\n\r\nIt weaves.\r\n";
    let m = parse(raw, &L);
    assert_eq!(m.summary.from, [addr("Ada Lovelace", "ada@example.org")]);
    assert_eq!(m.summary.to, [addr("", "charles@example.org")]);
    assert_eq!(m.summary.subject, "The engine");
    assert_eq!(m.summary.message_id.as_deref(), Some("1@example.org"));
    // 2026-12-01 20:05:09 UTC.
    assert_eq!(m.summary.date, Some(Date { secs: 1_796_155_509, offset: -360 }));
    assert!(m.root.is("text", "plain") && m.root.children.is_empty());
    assert_eq!(m.root.text(raw, 1000).as_deref(), Some("It weaves.\n"));
    assert_eq!(m.preview(raw, 100), "It weaves.");
    assert!(m.notes.is_empty() && m.attachments().is_empty());
}

#[test]
fn lines_that_end_with_a_line_feed_alone() {
    let raw = b"Subject: one\n two\nFrom: a@b\n\nbody\n";
    let m = parse(raw, &L);
    assert_eq!(m.summary.subject, "one two");
    assert_eq!(m.root.text(raw, 100).as_deref(), Some("body\n"));
}

#[test]
fn anything_is_a_message() {
    for raw in [&b""[..], b"\n", b"no header here", b":", b"\r\n\r\n", b"a: b", b" folded first\nX: y\n\nz"] {
        let m = parse(raw, &L);
        assert!(m.root.body.end <= raw.len() && m.root.body.start <= m.root.body.end);
        let _ = m.root.text(raw, 100);
    }
    // No empty line, then something that is no field: the contents.
    let raw = b"Subject: s\nthis is the text\n";
    let m = parse(raw, &L);
    assert_eq!(m.summary.subject, "s");
    assert_eq!(m.root.text(raw, 100).as_deref(), Some("this is the text\n"));
}

#[test]
fn only_the_first_of_a_field_counts() {
    let m = parse(b"From: real@example.org\nFrom: other@example.org\nSubject: a\nSubject: b\n\n", &L);
    assert_eq!(m.summary.from, [addr("", "real@example.org")]);
    assert_eq!(m.summary.subject, "a");
}

#[test]
fn encoded_words() {
    let mut n = Vec::new();
    let t = |s: &str, n: &mut Vec<Note>| words::text(s.as_bytes(), n);
    assert_eq!(t("=?utf-8?B?Q2Fmw6k=?=", &mut n), "Café");
    assert_eq!(t("=?ISO-8859-1?Q?Caf=E9_au_lait?=", &mut n), "Café au lait");
    // The space between two words is theirs; beside plain text it stays.
    assert_eq!(t("=?utf-8?Q?a?= =?utf-8?Q?b?=", &mut n), "ab");
    assert_eq!(t("=?utf-8?Q?a?=\r\n =?utf-8?Q?b?=", &mut n), "ab");
    assert_eq!(t("Re: =?utf-8?Q?a?= b", &mut n), "Re: a b");
    assert_eq!(t("=?utf-8*en?q?x?=", &mut n), "x");
    // Not encoded words: left as written.
    assert_eq!(t("=?utf-8?X?abc?=", &mut n), "=?utf-8?X?abc?=");
    assert_eq!(t("a=?utf-8?Q?b?=", &mut n), "a=?utf-8?Q?b?=");
    assert_eq!(t("=?utf-8?Q?no end", &mut n), "=?utf-8?Q?no end");
    assert!(n.is_empty());
    // A set this cannot read is said, and its plain letters still show.
    assert_eq!(t("=?shift_jis?Q?abc?=", &mut n), "abc");
    assert_eq!(t("=?shift_jis?B?k/qWew==?=", &mut n).chars().count(), 4);
    assert_eq!(n, [Note::UnknownCharset]);
    // Bytes that should have been encoded: UTF-8, else Windows-1252.
    assert_eq!(words::text("Caf\u{e9}".as_bytes(), &mut Vec::new()), "Café");
    assert_eq!(words::text(b"Caf\xe9 \x93x\x94", &mut Vec::new()), "Café \u{201C}x\u{201D}");
}

#[test]
fn text_that_would_mislead_is_taken_out() {
    // A right-to-left override, a zero-width space, a control character.
    assert_eq!(words::clean("a\u{202E}b\u{200B}c\u{7}d  e\t\n f "), "abcd e f");
    // Joiners stay: emoji and some scripts need them.
    assert_eq!(words::clean("\u{1F468}\u{200D}\u{1F469}"), "\u{1F468}\u{200D}\u{1F469}");
}

#[test]
fn addresses() {
    let l = |s: &str| address::list(s.as_bytes(), 100, &mut Vec::new());
    assert_eq!(l("a@b"), [addr("", "a@b")]);
    assert_eq!(l("<a@b>"), [addr("", "a@b")]);
    assert_eq!(l("Ada <a@b>, \"Babbage, Charles\" <c@d>"), [addr("Ada", "a@b"), addr("Babbage, Charles", "c@d")]);
    assert_eq!(l("a@b (Ada L.)"), [addr("Ada L.", "a@b")]);
    assert_eq!(l("\"A \\\"quoted\\\" name\" <a@b>"), [addr("A \"quoted\" name", "a@b")]);
    assert_eq!(l("=?utf-8?Q?Andr=C3=A9?= <a@b>"), [addr("André", "a@b")]);
    assert_eq!(l("friends: a@b, C <c@d>;, e@f"), [addr("", "a@b"), addr("C", "c@d"), addr("", "e@f")]);
    assert_eq!(l("a@b; c@d"), [addr("", "a@b"), addr("", "c@d")]);
    assert_eq!(l("undisclosed-recipients:;"), []);
    assert_eq!(l("Ada < a @ b >"), [addr("Ada", "a@b")]);
    assert_eq!(l("<@x,@y:a@b>"), [addr("", "a@b")]);
    assert_eq!(l("a@[IPv6:2001:db8::1]"), [addr("", "a@[IPv6:2001:db8::1]")]);
    assert_eq!(l("Just A Name"), [addr("Just A Name", "")]);
    // A name that poses as an address stays a name: the mailbox is what
    // stood in the brackets.
    assert_eq!(l("\"boss@example.org\" <x@evil.example>"), [addr("boss@example.org", "x@evil.example")]);
    assert_eq!(l(", ,,"), []);
    assert_eq!(l("a@b,\r\n c@d"), [addr("", "a@b"), addr("", "c@d")]);
    // Never closed: read to the end.
    assert_eq!(l("\"open <a@b>"), [addr("open <a@b>", "")]);
    assert_eq!(l("A (open <a@b>"), [addr("A", "")]);

    let mut notes = Vec::new();
    assert_eq!(address::list(b"a@b, c@d, e@f", 2, &mut notes).len(), 2);
    assert_eq!(notes, [Note::AddressesCut]);
}

#[test]
fn dates() {
    let d = |s: &str| date::parse(s.as_bytes());
    assert_eq!(d("Thu, 1 Jan 1970 00:00:00 +0000"), Some(Date { secs: 0, offset: 0 }));
    assert_eq!(d("1 Jan 1970 00:00 GMT"), Some(Date { secs: 0, offset: 0 }));
    assert_eq!(d("Thu, 01 Jan 1970 01:00:00 +0100 (CET)"), Some(Date { secs: 0, offset: 60 }));
    assert_eq!(d("31 Dec 1969 19:00:00 EST"), Some(Date { secs: 0, offset: -300 }));
    assert_eq!(d("29 Feb 2024 12:00:00 +0000").map(|d| d.secs), Some(1_709_208_000));
    assert_eq!(d("Mon,  9 Mar 26 08:00:00 -0500").map(|d| d.secs), Some(1_773_061_200));
    assert_eq!(d("5 November 99 00:00:00 Z").map(|d| d.secs), Some(941_760_000));
    // A zone that says nothing is UTC.
    assert_eq!(d("1 Jan 1970 00:00:00 XYZ"), Some(Date { secs: 0, offset: 0 }));
    for bad in [
        "",
        "yesterday",
        "30 Feb 2024 00:00:00 +0000",
        "29 Feb 2023 00:00 +0000",
        "1 Jan 1970 24:00:00 +0000",
        "1 Jan 1970 00:60 +0000",
        "0 Jan 1970 00:00 +0000",
        "1 Jan 99999 00:00 +0000",
        "1 Foo 1970 00:00 +0000",
        "-1 Jan 1970 00:00 +0000",
        "1 Jan 1970 -1:00 +0000",
        "1 Jan 1970",
    ] {
        assert_eq!(d(bad), None, "{bad}");
    }
    assert_eq!(d("1 Jan 1970 00:00:00 +9999"), Some(Date { secs: 0, offset: 0 }));
}

#[test]
fn parameters() {
    let p = |s: &str| params::parse(s.as_bytes(), &mut Vec::new());
    let (main, ps) = p("Text/Plain; Charset=\"UTF-8\"; format=flowed (a comment)");
    assert_eq!(main, "text/plain");
    assert_eq!(ps, [("charset".into(), "UTF-8".into()), ("format".into(), "flowed".into())]);
    // A semicolon inside quotes is not the end of the value.
    assert_eq!(p("a/b; name=\"x; y.txt\"").1, [("name".into(), "x; y.txt".into())]);
    // Written in a set, in pieces, and both.
    assert_eq!(p("a/b; name*=utf-8''caf%C3%A9.txt").1, [("name".into(), "café.txt".into())]);
    assert_eq!(p("a/b; name*1=\"two\"; name*0=\"one \"").1, [("name".into(), "one two".into())]);
    assert_eq!(
        p("a/b; name*0*=iso-8859-1'en'caf%E9; name*1*=%20au; name*2=\" lait\"").1,
        [("name".into(), "café au lait".into())]
    );
    // An encoded word in quotes: against the standard, and everywhere.
    assert_eq!(p("a/b; name=\"=?utf-8?B?Y2Fmw6kudHh0?=\"").1, [("name".into(), "café.txt".into())]);
    // The first of a name counts.
    assert_eq!(p("a/b; x=1; x=2").1, [("x".into(), "1".into())]);
    assert_eq!(p("").0, "");
    assert_eq!(p(";;;=;*=;x").1, []);
}

#[test]
fn transfer_encodings() {
    assert_eq!(transfer::base64(b"SGVsbG8s\r\nIHdvcmxk", 100), b"Hello, world");
    assert_eq!(transfer::base64(b"SGk=", 100), b"Hi");
    assert_eq!(transfer::base64(b"SGk", 100), b"Hi");
    assert_eq!(transfer::base64(b"S G*k=ignored", 100), b"Hi");
    assert_eq!(transfer::base64(b"SGVsbG8sIHdvcmxk", 5), b"Hello");
    assert_eq!(transfer::base64(b"", 5), b"");
    let q = |s: &[u8]| transfer::quoted_printable(s, false, 100);
    assert_eq!(q(b"caf=C3=A9"), "café".as_bytes());
    assert_eq!(q(b"one=\r\ntwo=\nthree= \t\r\nfour"), b"onetwothreefour");
    assert_eq!(q(b"a=zzb=4"), b"a=zzb=4");
    assert_eq!(q(b"end="), b"end");
    assert_eq!(q(b"a_b"), b"a_b");
    assert_eq!(transfer::quoted_printable(b"a_b=20c", true, 100), b"a b c");
    assert_eq!(transfer::quoted_printable(b"abcdef", false, 3), b"abc");
}

const MIXED: &[u8] = b"From: a@example.org\r\nSubject: parts\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"outer\"\r\n\r\n\
for old readers\r\n\
--outer\r\n\
Content-Type: multipart/alternative; boundary=inner\r\n\r\n\
--inner\r\n\
Content-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
Caf=E9 for   two\r\n\
--inner\r\n\
Content-Type: text/html; charset=utf-8\r\n\r\n\
<p>Caf\xc3\xa9</p>\r\n\
--inner--\r\n\
--outer\r\n\
Content-Type: image/png\r\nContent-ID: <logo@example.org>\r\nContent-Transfer-Encoding: base64\r\n\r\n\
iVBORw0KGgo=\r\n\
--outer\r\n\
Content-Type: application/pdf; name=\"report.pdf\"\r\nContent-Disposition: attachment; filename=\"../../etc/re\tport.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\n\
JVBERi0x\r\n\
--outer--\r\n\
after the end\r\n";

#[test]
fn a_tree_of_parts() {
    let m = parse(MIXED, &L);
    assert!(m.notes.is_empty(), "{:?}", m.notes);
    assert!(m.root.is("multipart", "mixed"));
    assert_eq!(m.root.children.len(), 3);
    let alt = &m.root.children[0];
    assert!(alt.is("multipart", "alternative") && alt.children.len() == 2);
    let plain = &alt.children[0];
    assert_eq!(plain.charset.as_deref(), Some("iso-8859-1"));
    assert_eq!(plain.text(MIXED, 1000).as_deref(), Some("Café for   two"));
    assert_eq!(alt.children[1].text(MIXED, 1000).as_deref(), Some("<p>Café</p>"));
    let image = &m.root.children[1];
    assert_eq!(image.content_id.as_deref(), Some("logo@example.org"));
    assert_eq!(image.decoded(MIXED, 1000), b"\x89PNG\r\n\x1a\n");
    // Shown by the HTML part, by its Content-ID: not an attachment.
    assert!(!image.is_attachment());
    let pdf = &m.root.children[2];
    // Its name is never a path, and a tab in it is a space.
    assert_eq!(pdf.name.as_deref(), Some("re port.pdf"));
    assert_eq!(pdf.decoded(MIXED, 1000), b"%PDF-1");
    assert_eq!(m.attachments().len(), 1);
    assert_eq!(m.leaves().len(), 4);
    assert_eq!(m.preview(MIXED, 8), "Café for");
    assert_eq!(m.preview(MIXED, 100), "Café for two");
    assert_eq!(m.field(MIXED, "mime-version").as_deref(), Some("1.0"));
}

#[test]
fn boundaries() {
    let with = |body: &str| format!("Content-Type: multipart/mixed; boundary=b\n\n{body}");
    let texts = |raw: &str| {
        let m = parse(raw.as_bytes(), &L);
        m.root.children.iter().map(|p| p.text(raw.as_bytes(), 100).unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(texts(&with("--b\n\none\n--b\n\ntwo\n--b--\n")), ["one", "two"]);
    // Never closed: the last part runs to the end.
    assert_eq!(texts(&with("--b\n\none\n--b\n\ntwo\n")), ["one", "two\n"]);
    // Spaces after a boundary are allowed; a longer word is another one.
    assert_eq!(texts(&with("--b  \n\none\n--bb\n--b--  \n")), ["one\n--bb"]);
    // An empty part, and the text before and after the parts left out.
    assert_eq!(texts(&with("before\n--b\n--b\n\nx\n--b--\nafter\n--b\n\nnot a part\n")), ["", "x"]);

    // No boundary named, or never found: the contents as text, and said.
    for raw in ["Content-Type: multipart/mixed\n\nhello", "Content-Type: multipart/mixed; boundary=b\n\nhello"] {
        let m = parse(raw.as_bytes(), &L);
        assert!(m.root.is("text", "plain") && m.root.children.is_empty());
        assert_eq!(m.notes, [Note::NoBoundary]);
        assert_eq!(m.root.text(raw.as_bytes(), 100).as_deref(), Some("hello"));
    }
}

#[test]
fn a_message_inside_a_message() {
    let raw = b"Subject: outer\nContent-Type: multipart/mixed; boundary=b\n\n--b\n\nsee below\n--b\n\
Content-Type: message/rfc822\n\nSubject: inner\nContent-Type: text/html\n\n<b>hi</b>\n--b--\n";
    let m = parse(raw, &L);
    assert_eq!(m.summary.subject, "outer");
    let carried = &m.root.children[1];
    assert!(carried.is("message", "rfc822") && carried.children.len() == 1);
    assert!(carried.children[0].is("text", "html"));
    assert_eq!(carried.children[0].text(raw, 100).as_deref(), Some("<b>hi</b>"));
    // Not marked as a file: its parts are the message's.
    assert_eq!(m.leaves().len(), 2);
}

#[test]
fn limits_hold() {
    // Deeper than allowed: found, not looked into.
    let mut raw = String::new();
    for i in 0..40 {
        raw.push_str(&format!("Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n"));
    }
    raw.push_str("\ndeep\n");
    let m = parse(raw.as_bytes(), &L);
    assert_eq!(m.notes, [Note::TooDeep]);
    let mut depth = 0;
    let mut p = &m.root;
    while let Some(c) = p.children.first() {
        depth += 1;
        p = c;
    }
    assert_eq!(depth, L.depth);

    // More parts than allowed.
    let mut raw = String::from("Content-Type: multipart/mixed; boundary=b\n\n");
    for _ in 0..50 {
        raw.push_str("--b\n\nx\n");
    }
    let small = Limits { parts: 10, ..L };
    let m = parse(raw.as_bytes(), &small);
    assert_eq!(m.root.children.len(), 10);
    assert_eq!(m.notes, [Note::PartsCut]);

    // More fields, and a longer header block.
    let mut raw = String::new();
    for i in 0..30 {
        raw.push_str(&format!("X-{i}: v\n"));
    }
    raw.push_str("\nbody");
    let m = parse(raw.as_bytes(), &Limits { fields: 5, ..L });
    assert_eq!((m.fields.len(), m.notes.as_slice()), (5, &[Note::FieldsCut][..]));
    assert_eq!(m.root.text(raw.as_bytes(), 100).as_deref(), Some("body"));
    let m = parse(raw.as_bytes(), &Limits { header_bytes: 20, ..L });
    assert_eq!(m.notes, [Note::HeadersCut]);
    assert!(m.fields.len() < 30);
}

#[test]
fn file_names_are_names() {
    let name = |given: &str| {
        let raw = format!("Content-Disposition: attachment; filename=\"{given}\"\n\n");
        parse(raw.as_bytes(), &L).root.name
    };
    assert_eq!(name("a.txt").as_deref(), Some("a.txt"));
    assert_eq!(name("/etc/passwd").as_deref(), Some("passwd"));
    assert_eq!(name("..\\\\..\\\\x.exe").as_deref(), Some("x.exe"));
    assert_eq!(name("dir/").as_deref(), None);
    assert_eq!(name("..").as_deref(), None);
    assert_eq!(name(" . ").as_deref(), None);
    assert_eq!(name("invoice\u{202E}fdp.exe").as_deref(), Some("invoicefdp.exe"));
    assert!(name(&"x".repeat(5000)).unwrap().len() <= 200);
}

#[test]
fn text_is_cut_between_letters() {
    let raw = "Content-Type: text/plain; charset=utf-8\n\nééé".as_bytes();
    let m = parse(raw, &L);
    assert_eq!(m.root.text(raw, 3).as_deref(), Some("é"));
    assert_eq!(m.root.text(raw, 4).as_deref(), Some("éé"));
    assert_eq!(m.root.text(raw, 0).as_deref(), Some(""));
}

#[test]
fn a_range_from_elsewhere_is_checked() {
    assert_eq!(within(&(2..5), 5), 2..5);
    assert_eq!(within(&(2..6), 5), 0..0);
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 5..2;
    assert_eq!(within(&backwards, 9), 0..0);
    // A part read from one message and asked of a shorter one.
    let m = parse(b"Subject: x\n\nlong enough contents", &L);
    assert_eq!(m.root.decoded(b"short", 100), b"");
}

fn read(raw: &[u8]) -> Message {
    parse(raw, &Limits::MAIL)
}

#[test]
fn an_address_cannot_read_backward() {
    let m = read("From: Bank <\u{202E}moc.knab@x.example>\r\nTo: a\u{200D}b\u{200B}@example.org\r\n\r\n".as_bytes());
    assert_eq!(m.summary.from[0].mailbox, "moc.knab@x.example");
    assert_eq!(m.summary.to[0].mailbox, "ab@example.org");
    // Nor when a helper says so.
    assert_eq!(words::mailbox("\u{202E}a b\u{200C}@example.org\u{7}"), "ab@example.org");
    assert_eq!(words::mailbox(&"a".repeat(5000)).len(), words::MAILBOX);
}

#[test]
fn a_quoted_mailbox_is_an_address() {
    let m = read(b"From: \"john doe\"@example.org\r\nTo: <\"jane  doe\"@example.org>, \"Ann Example\" <\"a b\"@example.org>, \"Only A Name\"\r\n\r\n");
    assert_eq!(m.summary.from, vec![addr("", "\"john doe\"@example.org")]);
    assert_eq!(
        m.summary.to,
        vec![
            addr("", "\"jane  doe\"@example.org"),
            addr("Ann Example", "\"a b\"@example.org"),
            addr("Only A Name", "")
        ]
    );
}

#[test]
fn a_letter_cut_between_two_encoded_words() {
    let m = read(b"Subject: =?utf-8?B?Y2Fmww==?= =?utf-8?B?qSBvaw==?=\r\n\r\n");
    assert_eq!(m.summary.subject, "caf\u{e9} ok");
    // B and Q of one set join; another set, or text between, does not.
    let m = read(b"Subject: =?UTF-8?Q?caf=C3?= =?utf-8?B?qQ==?= =?iso-8859-1?Q?=E9?= x =?utf-8?Q?=C3=A9?=\r\n\r\n");
    assert_eq!(m.summary.subject, "caf\u{e9}\u{e9} x \u{e9}");
    assert!(m.notes.is_empty(), "{:?}", m.notes);
}

#[test]
fn one_bad_byte_does_not_spoil_a_text() {
    let mut raw = b"Content-Type: text/plain; charset=utf-8\r\n\r\n".to_vec();
    raw.extend_from_slice("привет ".as_bytes());
    raw.push(0xff);
    raw.extend_from_slice(" мир".as_bytes());
    let m = read(&raw);
    assert_eq!(m.root.text(&raw, 1000).unwrap(), "привет \u{fffd} мир");
    // No sound letter of several bytes: an older set under a wrong name.
    let raw = b"Content-Type: text/plain; charset=utf-8\r\n\r\ncaf\xe9 \x93ok\x94";
    assert_eq!(read(raw).root.text(raw, 1000).unwrap(), "caf\u{e9} \u{201c}ok\u{201d}");
    let m = read("Subject: привет \u{0}".replace('\0', "").as_bytes());
    assert_eq!(m.summary.subject, "привет");
}

#[test]
fn a_multipart_is_opened_whatever_encoding_it_names() {
    for encoding in ["quoted-printable", "7-bit", "7bit (x)", "base64", "x-unheard-of"] {
        let raw = format!(
            "Content-Type: multipart/mixed; boundary=b\r\nContent-Transfer-Encoding: {encoding}\r\n\r\n\
             --b\r\n\r\none\r\n--b\r\nContent-Transfer-Encoding: 7bit (really)\r\n\r\ntwo\r\n--b--\r\n"
        );
        let m = read(raw.as_bytes());
        assert_eq!((m.root.children.len(), m.root.encoding), (2, Encoding::Plain), "{encoding}");
        assert!(!m.notes.contains(&Note::NoBoundary), "{encoding}");
        assert_eq!(m.root.children[1].encoding, Encoding::Plain);
        assert_eq!(m.root.children[1].text(raw.as_bytes(), 100).unwrap(), "two");
    }
    // One with nothing to divide it by is still shown as what it says.
    let raw = b"Content-Type: multipart/mixed\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n";
    let m = read(raw);
    assert_eq!((m.root.encoding, m.root.text(raw, 100).as_deref()), (Encoding::Base64, Some("hello")));
}

#[test]
fn one_endless_header_line_is_cut_like_many() {
    let limits = Limits { header_bytes: 1000, ..Limits::MAIL };
    let mut raw = b"Subject: s\r\nTo: ".to_vec();
    for i in 0..500 {
        raw.extend_from_slice(format!("p{i}@example.org, ").as_bytes());
    }
    raw.extend_from_slice(b"\r\n\r\nbody");
    let m = parse(&raw, &limits);
    assert!(m.notes.contains(&Note::HeadersCut));
    assert_eq!((m.fields.len(), m.fields[1].value.end, m.root.body.start), (2, 1000, 1000));
    assert!(m.summary.to.len() < 70, "{}", m.summary.to.len());
    // Exactly at the limit, and just under it: nothing is cut.
    let raw = b"Subject: abc\r\n\r\nbody";
    for (bytes, cut) in [(raw.len(), false), (16, false), (13, true), (3, true), (0, true)] {
        let m = parse(raw, &Limits { header_bytes: bytes, ..Limits::MAIL });
        assert_eq!(m.notes.contains(&Note::HeadersCut), cut, "{bytes}");
    }
}

#[test]
fn many_identifiers_are_not_all_looked_at() {
    let mut raw = b"References:".to_vec();
    for i in 0..300_000 {
        raw.extend_from_slice(format!(" <{i}@example.org>").as_bytes());
    }
    raw.extend_from_slice(b"\r\n\r\n");
    let limits = Limits { header_bytes: usize::MAX, ..Limits::MAIL };
    let start = std::time::Instant::now();
    let m = parse(&raw, &limits);
    assert_eq!(m.summary.references.len(), 1000);
    assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
}

#[test]
fn an_identifier_without_its_brackets() {
    assert_eq!(read(b"Message-ID: abc@example.org \r\n\r\n").summary.message_id.as_deref(), Some("abc@example.org"));
    assert_eq!(read(b"Message-ID: <a@example.org> junk\r\n\r\n").summary.message_id.as_deref(), Some("a@example.org"));
    assert_eq!(read(b"Message-ID: two words\r\n\r\n").summary.message_id, None);
    assert_eq!(read(b"Message-ID: \r\n\r\n").summary.message_id, None);
}

#[test]
fn the_single_byte_sets() {
    // Each by a name mail gives it, bytes as another program wrote them.
    for (name, bytes, text) in [
        ("koi8-r", &b"\xd0\xd2\xc9\xd7\xc5\xd4"[..], "\u{43f}\u{440}\u{438}\u{432}\u{435}\u{442}"),
        ("KOI8-U", &b"\xa7\xd6\xc1\xcb"[..], "\u{457}\u{436}\u{430}\u{43a}"),
        ("windows-1251", &b"\xcf\xf0\xe8\xe2\xe5\xf2"[..], "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}"),
        ("cp866", &b"\x8f\xe0\xa8\xa2\xa5\xe2"[..], "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}"),
        ("ISO-8859-5", &b"\xbf\xe0\xd8\xd2\xd5\xe2"[..], "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}"),
        (
            "iso-8859-2",
            &b"Za\xbf\xf3\xb3\xe6 g\xea\xb6l\xb1 ja\xbc\xf1"[..],
            "Za\u{17c}\u{f3}\u{142}\u{107} g\u{119}\u{15b}l\u{105} ja\u{17a}\u{144}",
        ),
        (
            "windows-1250",
            &b"P\xf8\xedli\x9a \x9elu\x9dou\xe8k\xfd"[..],
            "P\u{159}\u{ed}li\u{161} \u{17e}lu\u{165}ou\u{10d}k\u{fd}",
        ),
        ("iso-8859-7", &b"\xc5\xeb\xeb\xdc\xe4\xe1"[..], "\u{395}\u{3bb}\u{3bb}\u{3ac}\u{3b4}\u{3b1}"),
        ("windows-1253", &b"\xc5\xeb\xeb\xdc\xe4\xe1"[..], "\u{395}\u{3bb}\u{3bb}\u{3ac}\u{3b4}\u{3b1}"),
        ("windows-1255", &b"\xf9\xec\xe5\xed"[..], "\u{5e9}\u{5dc}\u{5d5}\u{5dd}"),
        ("iso-8859-8-i", &b"\xf9\xec\xe5\xed"[..], "\u{5e9}\u{5dc}\u{5d5}\u{5dd}"),
        ("windows-1256", &b"\xd3\xe1\xc7\xe3"[..], "\u{633}\u{644}\u{627}\u{645}"),
        ("tis-620", &b"\xe4\xb7\xc2"[..], "\u{e44}\u{e17}\u{e22}"),
        ("iso-8859-9", &b"\xddstanbul"[..], "\u{130}stanbul"),
        ("windows-1257", &b"A\xe8i\xfb"[..], "A\u{10d}i\u{16b}"),
        ("windows-1258", &b"\xd0\xe0"[..], "\u{110}\u{e0}"),
        ("iso-8859-15", &b"5 \xa4 \xbcuvre"[..], "5 \u{20ac} \u{152}uvre"),
        ("latin1", &b"5 \x80 \x8cuvre"[..], "5 \u{20ac} \u{152}uvre"),
        ("macintosh", &b"Caf\x8e"[..], "Caf\u{e9}"),
        ("ISO-8859-4", &b"A\xe8i\xfe"[..], "A\u{10d}i\u{16b}"),
        ("iso-8859-13", &b"A\xe8i\xfb"[..], "A\u{10d}i\u{16b}"),
        ("iso-8859-16", &b"\xaatiin\xfee"[..], "\u{218}tiin\u{21b}e"),
        ("iso-8859-10", &b"\xde\xf3r"[..], "\u{de}\u{f3}r"),
        ("iso-8859-14", &b"\xd0y"[..], "\u{174}y"),
        ("iso-8859-3", &b"\xd8is"[..], "\u{11c}is"),
    ] {
        assert_eq!(crate::charset::decode(bytes, Some(name)), (text.to_string(), true), "{name}");
    }
    // A byte a set has nothing at is marked, and said.
    assert_eq!(crate::charset::decode(b"a\xaeb", Some("iso-8859-7")), ("a\u{fffd}b".to_string(), false));
    // Plain letters are the same in all of them, and every name is one only.
    let mut names = std::collections::BTreeSet::new();
    for t in &crate::charset::tables::TABLES {
        for l in t.labels {
            assert!(names.insert(*l) && *l == l.to_ascii_lowercase(), "{l}");
            assert_eq!(crate::charset::decode(b"Plain 123 ~", Some(l)), ("Plain 123 ~".to_string(), true));
        }
    }
    // Cut anywhere, a letter is whole: nothing more is taken off, as it is
    // where a UTF-8 letter was cut in two.
    let raw = b"Content-Type: text/plain; charset=koi8-r\r\n\r\n\xd0\xd2\xc9\xd7\xc5\xd4";
    assert_eq!(read(raw).root.text(raw, 4).as_deref(), Some("\u{43f}\u{440}\u{438}\u{432}"));
    let raw = "Content-Type: text/plain; charset=utf-8\r\n\r\n\u{43f}\u{440}\u{438}".as_bytes();
    assert_eq!(read(raw).root.text(raw, 3).as_deref(), Some("\u{43f}"));
    // Japanese written in plain letters after an escape is not read, and
    // is said: its bytes alone do not show it.
    let mut notes = Vec::new();
    let subject = words::text(b"=?iso-2022-jp?B?GyRCRnxLXBsoQg==?=", &mut notes);
    assert_eq!((subject.contains("$BF|K"), notes), (true, vec![Note::UnknownCharset]));
    assert!(!crate::charset::decode(b"\x1b$BF|K\\\x1b(B", Some("iso-2022-jp")).1);
    assert!(crate::charset::decode(b"plain", Some("iso-2022-jp")).1);
    // The sets of more than one byte are still not read.
    for name in ["shift_jis", "gbk", "big5", "euc-kr", "iso-2022-jp", "utf-16"] {
        assert!(!crate::charset::known(name), "{name}");
    }
}

#[test]
fn a_body_in_a_set_not_read_here_is_said() {
    let raw = b"Content-Type: text/plain; charset=shift_jis\r\n\r\n\x93\xfa\x96\x7b";
    let m = read(raw);
    assert_eq!(m.notes, vec![Note::UnknownCharset]);
    assert!(!m.root.charset_is_read());
    let raw =
        b"Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\nx\r\n\
                --b\r\nContent-Type: application/pdf; charset=koi8-r\r\n\r\nx\r\n--b--\r\n";
    let m = read(raw);
    assert!(m.notes.is_empty() && m.root.children[0].charset_is_read());
}

#[test]
fn the_largest_answer_fits() {
    // Everything an answer carries comes from header blocks, so the most
    // hostile message is all headers: the message's own full of names that
    // grow when made text, and a thousand parts each with the longest name,
    // identifier and type a part may have.
    let mut raw = Vec::new();
    for field in ["From", "Sender", "Reply-To", "To", "Cc", "Bcc"] {
        raw.extend_from_slice(format!("{field}: ").as_bytes());
        for _ in 0..200 {
            raw.extend_from_slice(&[0x80; 100]);
            raw.extend_from_slice(b" <a@example.org>, ");
        }
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(b"Subject: ");
    raw.extend_from_slice(&vec![0x80; 40_000]);
    raw.extend_from_slice(b"\r\nReferences:");
    while raw.len() < 250_000 {
        raw.extend_from_slice(format!(" <{}@example.org>", raw.len()).as_bytes());
    }
    raw.extend_from_slice(b"\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n");
    for i in 0..1100 {
        raw.extend_from_slice(
            format!(
                "--b\r\nContent-Type: {t}/{t}; charset={c}; name=\"{n}\"\r\nContent-ID: <{i}{id}>\r\n\r\nx\r\n",
                t = "t".repeat(80),
                c = "c".repeat(40),
                n = "\u{20AC}".repeat(100),
                id = "i".repeat(990)
            )
            .as_bytes(),
        );
    }
    raw.extend_from_slice(b"--b--\r\n");
    let m = read(&raw);
    assert!(m.summary.to.len() == 200 && m.root.children.len() == 1000 && m.summary.references.len() > 100);
    let answer = wire::written(&m, &m.preview(&raw, 2000));
    assert!(answer.len() < wire::MOST_ANSWER / 2, "{}", answer.len());
    let back = wire::message(&answer, raw.len(), &Limits::MAIL, 2000).unwrap().0;
    assert_eq!(back.notes, m.notes);
    assert_eq!(back.fields, m.fields);
    assert_eq!(back.summary.subject.len(), m.summary.subject.len());
    assert_eq!(back.summary.references, m.summary.references);
    assert_eq!(back.summary.to, m.summary.to);
    assert_eq!(back.root.children.len(), m.root.children.len());
    assert_eq!(back.root.children[0], m.root.children[0]);
    assert!(back == m);
}
