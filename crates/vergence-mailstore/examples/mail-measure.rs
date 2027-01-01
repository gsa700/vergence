//! What reading and keeping mail costs on this computer: made-up messages read by the confined helper, one helper for
//! each message against one for many, and kept in a store in the folder
//! given, which should be on the disk mail will live on.
//!
//!   cargo run --release -p vergence-mailstore --example mail-measure -- DIR [COUNT]
//!
//! Build vergence-mime first: its helper is looked for beside this program.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use vergence_mailstore::{Arrival, Flags, Number, PREVIEW, Role, Store};
use vergence_mime::helper::Reader;

/// A message of about `kib` KiB: two texts and an attachment in base64.
fn mail(n: usize, kib: usize) -> Vec<u8> {
    let mut m = format!(
        "From: Ada Example <ada@example.org>\r\nTo: Bob <bob@example.net>\r\nSubject: =?utf-8?q?Measured_message_{n}?=\r\n\
         Date: Thu, 01 Jan 2026 00:00:00 +0000\r\nMessage-ID: <{n}@example.org>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=outer\r\n\r\n--outer\r\n\
         Content-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Transfer-Encoding: quoted-printable\r\n\r\nGood morning. This is message {n}, written to be measured.=\r\n\
         \r\n--inner\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Good morning. This is message {n}.</p>\r\n\
         --inner--\r\n--outer\r\nContent-Type: application/octet-stream; name=\"data.bin\"\r\n\
         Content-Disposition: attachment; filename=\"data.bin\"\r\nContent-Transfer-Encoding: base64\r\n\r\n"
    )
    .into_bytes();
    while m.len() < kib * 1024 {
        m.extend_from_slice(b"QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIzNDU2Nzg5QUJDREVGR0hJSktMTU5PUFFSU1RVVldY\r\n");
    }
    m.extend_from_slice(b"--outer--\r\n");
    m
}

fn per(name: &str, took: Duration, count: usize) {
    println!(
        "{name:<46} {:>9.3} ms each {:>9.0} a second",
        took.as_secs_f64() * 1000.0 / count as f64,
        count as f64 / took.as_secs_f64()
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("usage: mail-measure DIR [COUNT]");
        std::process::exit(2);
    };
    let count: usize = args.next().and_then(|c| c.parse().ok()).unwrap_or(2000);
    let dir = Path::new(&dir).join(format!("mail-measure-{}", std::process::id()));

    for kib in [4, 64, 1024] {
        let count = if kib == 1024 { count / 20 } else { count }.max(1);
        let messages: Vec<Vec<u8>> = (0..count).map(|n| mail(n, kib)).collect();
        println!("-- {count} messages of {kib} KiB");

        let start = Instant::now();
        for raw in &messages {
            let m = vergence_mime::parse(raw, &vergence_mime::Limits::MAIL);
            std::hint::black_box(m.preview(raw, PREVIEW));
        }
        per("read in this process (for comparison only)", start.elapsed(), count);

        for (name, each) in [("one helper for each message", 1), ("one helper for 500 messages", Reader::EACH)] {
            let mut reader = Reader::new().expect("the vergence-mime helper").replaced_after(each);
            let start = Instant::now();
            for raw in &messages {
                reader.read(raw, PREVIEW).expect("a reading");
            }
            per(name, start.elapsed(), count);
        }

        // Kept one by one, and together in batches of several sizes: each
        // in an account of its own, so that none finds the last one's mail.
        let mut last = None;
        for together in [1, 3, 16, 100, 500] {
            if together > count {
                continue;
            }
            let reader = Reader::new().expect("the vergence-mime helper");
            let account = dir.join(format!("{kib}k-{together}"));
            let mut store = Store::open(&account, Box::new(reader)).expect("a store");
            let inbox = store.folder_named("INBOX", "/", Role::Inbox).expect("a folder");
            store.numbering(inbox, 1, None, None).expect("its numbering");
            let start = Instant::now();
            for (b, some) in messages.chunks(together).enumerate() {
                let mut arrivals = Vec::new();
                for (i, raw) in some.iter().enumerate() {
                    let n = b * together + i;
                    let mut incoming = store.incoming().expect("a place to write");
                    incoming.write_all(raw).expect("written");
                    let number = Some(Number { validity: 1, uid: n as u32 + 1 });
                    arrivals.push((
                        incoming,
                        Arrival {
                            folder: inbox,
                            number,
                            flags: Flags::default(),
                            keywords: "",
                            internal_date: n as i64,
                        },
                    ));
                }
                store.keep_all(arrivals).expect("kept");
            }
            per(&format!("kept in a store, {together} at a time"), start.elapsed(), count);
            last = Some((store, inbox));
        }
        let (mut store, inbox) = last.expect("a store");
        let start = Instant::now();
        for page in 0..20 {
            std::hint::black_box(store.list(inbox, page * 50, 50).expect("a list"));
        }
        per("a page of 50 listed", start.elapsed(), 20);
        let start = Instant::now();
        assert!(store.check().expect("checked").is_clean());
        per("checked (every file read)", start.elapsed(), count);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
