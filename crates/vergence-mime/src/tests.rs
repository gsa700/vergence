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
    assert_eq!(t("=?koi8-r?Q?abc?=", &mut n), "abc");
    assert_eq!(t("=?koi8-r?B?8NLJ18XU?=", &mut n).chars().count(), 6);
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
