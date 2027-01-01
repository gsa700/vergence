use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

use vergence_mime::Limits;

use super::*;

/// The reader without its helper: these tests are of the store, on mail
/// made up here. `the_real_reader` uses the confined one.
struct InProcess;

impl Summarize for InProcess {
    fn summarize(&mut self, raw: &[u8]) -> Option<Reading> {
        let message = vergence_mime::parse(raw, &Limits::MAIL);
        let preview = message.preview(raw, PREVIEW);
        Some(Reading { message, preview })
    }
}

/// A reader that can read nothing.
struct Blind;

impl Summarize for Blind {
    fn summarize(&mut self, _: &[u8]) -> Option<Reading> {
        None
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("vergence-mailstore-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn account(&self) -> PathBuf {
        self.0.join("account")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &Path) -> Store {
    Store::open(dir, Box::new(InProcess)).unwrap()
}

fn mail(n: u32) -> Vec<u8> {
    format!(
        "From: Ada Example <ada@example.org>\r\nTo: Bob <bob@example.net>, carol@example.com\r\n\
         Subject: Message {n}\r\nDate: Thu, 01 Jan 2026 00:00:00 +0000\r\nMessage-ID: <{n}@example.org>\r\n\r\n\
         The body of message {n}.\r\n"
    )
    .into_bytes()
}

/// The numbering every test folder starts with.
const V: u32 = 100;

fn n(uid: u32) -> Number {
    Number { validity: V, uid }
}

fn at(folder: FolderId, uid: u32) -> Arrival<'static> {
    Arrival {
        folder,
        number: Some(n(uid)),
        flags: Flags::default(),
        keywords: "",
        internal_date: 1_000_000 + uid as i64,
    }
}

/// A folder whose numbering the server has said.
fn folder(store: &mut Store, name: &str, role: Role) -> FolderId {
    let id = store.folder_named(name, "/", role).unwrap();
    store.numbering(id, V, None, None).unwrap();
    id
}

fn put(store: &mut Store, raw: &[u8], arrival: &Arrival) -> Result<MessageId> {
    let mut incoming = store.incoming()?;
    incoming.write_all(raw)?;
    store.keep(incoming, arrival)
}

/// The message files and the staging files under an account.
fn on_disk(dir: &Path) -> (usize, usize) {
    let mut other = Vec::new();
    let kept = files::all_kept(dir, &mut other).unwrap().len() + other.len();
    (kept, std::fs::read_dir(dir.join(files::STAGING)).unwrap().count())
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_message_is_kept_listed_and_read_back() {
    let s = Scratch::new("kept");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let raw = mail(1);
    let flags = Flags { flagged: true, ..Flags::default() };
    let id = put(&mut store, &raw, &Arrival { flags, keywords: "$Forwarded", ..at(inbox, 7) }).unwrap();

    let row = store.row(id).unwrap();
    assert_eq!((row.folder, row.uid, row.has_body, row.size), (inbox, Some(7), true, raw.len() as u64));
    assert_eq!((row.flags, row.keywords.as_str(), row.readable), (flags, "$Forwarded", true));
    assert_eq!((row.from_name.as_str(), row.from_address.as_str()), ("Ada Example", "ada@example.org"));
    assert_eq!(row.recipients, "Bob, carol@example.com");
    assert_eq!((row.subject.as_str(), row.message_id.as_deref()), ("Message 1", Some("1@example.org")));
    assert_eq!(row.date, Some(1_767_225_600));
    assert!(row.preview.contains("The body of message 1."), "{:?}", row.preview);
    assert_eq!(store.read(id).unwrap().as_deref(), Some(&raw[..]));
    assert_eq!(std::fs::read(store.path(id).unwrap().unwrap()).unwrap(), raw);
    assert_eq!(store.list(inbox, 0, 10).unwrap(), vec![row]);
    assert_eq!(store.counts(inbox).unwrap(), (1, 1));
    assert_eq!(store.by_uid(inbox, 7).unwrap(), Some(id));
    assert_eq!(on_disk(&s.account()), (1, 0));
    assert!(store.check().unwrap().is_clean());

    // Everything is the person's alone.
    let path = store.path(id).unwrap().unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    for (name, want) in [("", 0o700), ("messages", 0o700), ("staging", 0o700), ("account.db", 0o600), ("lock", 0o600)] {
        assert_eq!(mode(&s.account().join(name)), want, "{name}");
    }

    // And all of it is there for the next run.
    drop(store);
    let store = open(&s.account());
    assert_eq!(store.read(id).unwrap().as_deref(), Some(&raw[..]));
    assert_eq!(store.folders().unwrap()[0].role, Role::Inbox);
}

#[test]
fn asking_twice_changes_nothing() {
    let s = Scratch::new("twice");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    assert_eq!(store.folder_named("INBOX", ".", Role::Inbox).unwrap(), inbox);
    assert_eq!(store.folder(inbox).unwrap().delimiter, ".");
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    assert_eq!(put(&mut store, &mail(1), &at(inbox, 1)).unwrap(), id);
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (1, (1, 0)));
    // The same bytes under another number are another message.
    assert_ne!(put(&mut store, &mail(1), &at(inbox, 2)).unwrap(), id);
    assert_eq!(on_disk(&s.account()), (2, 0));
    // One only here, twice: two messages.
    let local = Arrival { number: None, ..at(inbox, 0) };
    assert_ne!(put(&mut store, &mail(3), &local).unwrap(), put(&mut store, &mail(3), &local).unwrap());
    assert_eq!(store.unnumbered(inbox).unwrap().len(), 2);
}

#[test]
fn an_arrival_given_up_leaves_nothing() {
    let s = Scratch::new("given-up");
    let store = open(&s.account());
    let mut incoming = store.incoming().unwrap();
    incoming.write_all(b"half a mess").unwrap();
    assert_eq!((incoming.len(), on_disk(&s.account())), (11, (0, 1)));
    drop(incoming);
    assert_eq!(on_disk(&s.account()), (0, 0));
}

#[test]
fn headers_first_and_the_contents_later() {
    let s = Scratch::new("headers");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let raw = mail(5);
    let head = &raw[..raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4];
    let id = store.expect(&at(inbox, 5), raw.len() as u64, head).unwrap();
    assert_eq!(store.expect(&at(inbox, 5), raw.len() as u64, head).unwrap(), id);
    let row = store.row(id).unwrap();
    assert_eq!((row.has_body, row.subject.as_str(), row.size), (false, "Message 5", raw.len() as u64));
    assert_eq!((store.read(id).unwrap(), store.path(id).unwrap()), (None, None));
    assert_eq!(store.awaited(inbox, 10).unwrap(), vec![(id, 5)]);
    assert!(store.check().unwrap().is_clean());

    assert_eq!(put(&mut store, &raw, &at(inbox, 5)).unwrap(), id);
    let row = store.row(id).unwrap();
    assert!(row.has_body && row.preview.contains("body of message 5"));
    assert_eq!(store.read(id).unwrap().as_deref(), Some(&raw[..]));
    assert!(store.awaited(inbox, 10).unwrap().is_empty());
}

#[test]
fn flags_moves_and_references_that_last() {
    let s = Scratch::new("moves");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let archive = folder(&mut store, "Archive", Role::Archive);
    let a = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    let b = put(&mut store, &mail(2), &at(inbox, 2)).unwrap();
    let path = store.path(a).unwrap();

    store.set_flags(a, Flags { seen: true, answered: true, ..Flags::default() }, "work").unwrap();
    assert_eq!(store.counts(inbox).unwrap(), (2, 1));
    store.moved(a, archive, None).unwrap();
    assert_eq!((store.counts(inbox).unwrap().0, store.unnumbered(archive).unwrap()), (1, vec![a]));
    store.numbered(a, n(40)).unwrap();
    let row = store.row(a).unwrap();
    assert_eq!((row.folder, row.uid, row.flags.answered, row.keywords.as_str()), (archive, Some(40), true, "work"));
    assert_eq!(store.path(a).unwrap(), path);

    // A removed message's reference is never another's.
    store.remove(&[b]).unwrap();
    assert!(matches!(store.row(b), Err(Error::NotFound)));
    assert!(matches!(store.set_flags(b, Flags::default(), ""), Err(Error::NotFound)));
    assert_eq!(on_disk(&s.account()), (1, 0));
    let c = put(&mut store, &mail(3), &at(inbox, 3)).unwrap();
    assert!(c.0 > b.0);
    drop(store);
    let mut store = open(&s.account());
    store.remove(&[c]).unwrap();
    assert!(put(&mut store, &mail(4), &at(inbox, 4)).unwrap().0 > c.0);

    // A folder goes with what was in it; one that still has mail cannot go
    // by the database alone.
    assert!(store.db.run("DELETE FROM folder WHERE id = ?", &[archive.0.into()]).unwrap_err().is_refused());
    store.remove_folder(archive).unwrap();
    assert_eq!((store.folders().unwrap().len(), on_disk(&s.account())), (1, (1, 0)));
    assert!(store.check().unwrap().is_clean());
}

#[test]
fn a_folder_renumbered_forgets_its_numbers_and_keeps_its_mail() {
    let s = Scratch::new("renumbered");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let other = folder(&mut store, "Other", Role::Plain);
    let ids: Vec<_> = (1..=5).map(|n| put(&mut store, &mail(n), &at(inbox, n)).unwrap()).collect();
    let elsewhere = put(&mut store, &mail(9), &at(other, 9)).unwrap();
    assert!(!store.numbering(inbox, V, Some(6), Some(77)).unwrap());
    let f = store.folder(inbox).unwrap();
    assert_eq!((f.uidvalidity, f.uidnext, f.highestmodseq), (Some(V), Some(6), Some(77)));
    assert_eq!(store.numbers(inbox).unwrap().len(), 5);

    // An arrival begun under the old numbering, kept after the new one was
    // said: its number means something else now, and is refused.
    let mut late = store.incoming().unwrap();
    late.write_all(&mail(7)).unwrap();
    assert!(store.numbering(inbox, 101, Some(1), None).unwrap());
    assert!(matches!(store.keep(late, &at(inbox, 7)), Err(Error::Renumbered)));
    assert_eq!(on_disk(&s.account()), (6, 0));
    assert!(matches!(store.expect(&at(inbox, 8), 10, b"Subject: x\r\n\r\n"), Err(Error::Renumbered)));
    assert!(matches!(store.numbered(ids[0], n(1)), Err(Error::Renumbered)));
    assert!(matches!(store.moved(elsewhere, inbox, Some(n(9))), Err(Error::Renumbered)));

    assert!(store.numbers(inbox).unwrap().is_empty());
    assert_eq!(store.unnumbered(inbox).unwrap(), ids);
    assert_eq!(store.by_uid(inbox, 3).unwrap(), None);
    assert_eq!(store.row(elsewhere).unwrap().uid, Some(9));
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(store.read(*id).unwrap(), Some(mail(i as u32 + 1)));
    }
    // Under the new numbering, an old number names whatever the server
    // gave it to; and a message matched again has its number back.
    let now = |uid| Number { validity: 101, uid };
    let new = put(&mut store, &mail(50), &Arrival { number: Some(now(3)), ..at(inbox, 3) }).unwrap();
    assert!(!ids.contains(&new));
    store.numbered(ids[0], now(1)).unwrap();
    assert_eq!(store.by_uid(inbox, 1).unwrap(), Some(ids[0]));
    assert!(matches!(store.numbering(FolderId(999), 1, None, None), Err(Error::NotFound)));

    // A folder whose numbering was never said takes no number at all, and
    // a message with none.
    let fresh = store.folder_named("Fresh", "/", Role::Plain).unwrap();
    assert!(matches!(put(&mut store, &mail(1), &at(fresh, 1)), Err(Error::Renumbered)));
    put(&mut store, &mail(1), &Arrival { number: None, ..at(fresh, 0) }).unwrap();
    assert!(matches!(store.expect(&Arrival { number: None, ..at(inbox, 0) }, 1, b""), Err(Error::Unnumbered)));
}

#[test]
fn a_number_the_folder_already_has() {
    let s = Scratch::new("already");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let archive = folder(&mut store, "Archive", Role::Archive);
    let moved = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    // The target folder's list was read first, and the message kept there.
    let there = put(&mut store, &mail(1), &at(archive, 40)).unwrap();
    assert!(matches!(store.moved(moved, archive, Some(n(40))), Err(Error::AlreadyThere(id)) if id == there));
    assert_eq!(store.row(moved).unwrap().folder, inbox);
    let local = put(&mut store, &mail(2), &Arrival { number: None, ..at(archive, 0) }).unwrap();
    assert!(matches!(store.numbered(local, n(40)), Err(Error::AlreadyThere(id)) if id == there));
    // Said twice of the same message: nothing to refuse.
    store.numbered(there, n(40)).unwrap();
    store.moved(there, archive, Some(n(40))).unwrap();
    assert!(matches!(store.numbered(MessageId(999), n(1)), Err(Error::NotFound)));
}

#[test]
fn one_store_has_an_account() {
    let s = Scratch::new("lock");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let mut arriving = store.incoming().unwrap();
    arriving.write_all(&mail(1)).unwrap();
    assert!(matches!(Store::open(&s.account(), Box::new(InProcess)), Err(Error::InUse)));
    // Neither the refused open nor a check has touched the arrival.
    assert!(store.check().unwrap().is_clean());
    assert_eq!(on_disk(&s.account()), (0, 1));
    store.keep(arriving, &at(inbox, 1)).unwrap();
    drop(store);
    assert_eq!(open(&s.account()).counts(inbox).unwrap().0, 1);
}

#[test]
fn a_folder_that_was_there_is_made_private() {
    let s = Scratch::new("open-folder");
    std::fs::create_dir_all(s.account()).unwrap();
    std::fs::set_permissions(s.account(), std::fs::Permissions::from_mode(0o755)).unwrap();
    drop(open(&s.account()));
    assert_eq!(mode(&s.account()), 0o700);
}

#[test]
fn a_message_the_reader_cannot_read_is_kept_all_the_same() {
    let s = Scratch::new("blind");
    let mut store = Store::open(&s.account(), Box::new(Blind)).unwrap();
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let raw = mail(1);
    let id = put(&mut store, &raw, &at(inbox, 1)).unwrap();
    let row = store.row(id).unwrap();
    assert_eq!((row.readable, row.subject.as_str(), row.has_body), (false, "", true));
    assert_eq!(store.read(id).unwrap(), Some(raw));
    // When the reader can, the list is filled in from the files.
    drop(store);
    let mut store = open(&s.account());
    assert_eq!(store.reindex().unwrap(), 1);
    let row = store.row(id).unwrap();
    assert_eq!((row.readable, row.subject.as_str()), (true, "Message 1"));
}

#[test]
fn the_real_reader() {
    // The confined helper is another crate's program: built by a run of the
    // whole workspace's tests, not by this crate's alone.
    let Ok(reader) = vergence_mime::helper::Reader::new() else {
        eprintln!("skipped: no vergence-mime helper beside the tests (build vergence-mime first)");
        return;
    };
    let s = Scratch::new("real");
    let mut store = Store::open(&s.account(), Box::new(reader)).unwrap();
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    let row = store.row(id).unwrap();
    assert_eq!((row.readable, row.subject.as_str(), row.from_address.as_str()), (true, "Message 1", "ada@example.org"));
    assert!(row.preview.contains("body of message 1"));
}

#[test]
fn a_file_damaged_or_gone_is_found() {
    let s = Scratch::new("damaged");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let ids: Vec<_> = (1..=3).map(|n| put(&mut store, &mail(n), &at(inbox, n)).unwrap()).collect();
    let local = put(&mut store, &mail(4), &Arrival { number: None, ..at(inbox, 0) }).unwrap();
    let damaged = store.path(ids[0]).unwrap().unwrap();
    let mut bytes = std::fs::read(&damaged).unwrap();
    bytes[10] ^= 1;
    std::fs::write(&damaged, &bytes).unwrap();
    let gone = store.path(ids[1]).unwrap().unwrap();
    let aside = s.0.join("aside");
    std::fs::rename(&gone, &aside).unwrap();
    let local_file = store.path(local).unwrap().unwrap();
    std::fs::rename(&local_file, s.0.join("aside-local")).unwrap();
    let stray = s.account().join("messages/notes.txt");
    std::fs::write(&stray, b"someone's").unwrap();

    assert!(matches!(store.read(ids[0]), Err(Error::Damaged(id)) if id == ids[0]));
    assert!(matches!(store.read(ids[1]), Err(Error::Io(_))));
    let report = store.check().unwrap();
    assert_eq!((&report.damaged, &report.missing), (&vec![ids[0]], &vec![ids[1], local]));
    // A file a row names is not an unknown one, damaged or not: there is
    // nothing here for adopt() to take in a second time.
    assert!(report.unknown.is_empty() && report.restored.is_empty() && report.not_read.is_empty());
    assert_eq!(report.other, vec![stray.clone()]);
    assert!(damaged.exists() && stray.exists());
    let rows: Vec<_> = ids.iter().map(|id| store.row(*id).unwrap().state).collect();
    assert_eq!(rows, [State::Damaged, State::Missing, State::Here]);
    assert_eq!(store.row(ids[0]).unwrap().subject, "Message 1");
    assert_eq!((store.path(ids[0]).unwrap(), store.what_is_left(ids[0]).unwrap()), (None, Some(damaged.clone())));
    assert_eq!((store.read(ids[1]).unwrap(), store.what_is_left(ids[1]).unwrap()), (None, None));
    // Those the server can give again are asked for; the one only here is
    // not, and is not forgotten either.
    let mut awaited: Vec<_> = store.awaited(inbox, 10).unwrap().into_iter().map(|(id, _)| id).collect();
    awaited.sort();
    assert_eq!(awaited, [ids[0], ids[1]]);
    assert_eq!(store.row(local).unwrap().state, State::Missing);

    // The files come back (a restore in two parts): the next check puts
    // the messages back, as they were.
    std::fs::rename(&aside, &gone).unwrap();
    std::fs::rename(s.0.join("aside-local"), &local_file).unwrap();
    assert_eq!(store.read(ids[1]).unwrap(), Some(mail(2)), "readable even before the check");
    let report = store.check().unwrap();
    assert_eq!((&report.restored, &report.damaged, report.missing.len()), (&vec![ids[1], local], &vec![ids[0]], 0));
    assert_eq!((store.row(local).unwrap().state, store.read(local).unwrap()), (State::Here, Some(mail(4))));

    // The damaged one, given again by the server, without any check
    // between: the sound copy takes its place under the same reference.
    assert_eq!(put(&mut store, &mail(1), &at(inbox, 1)).unwrap(), ids[0]);
    assert_eq!((store.read(ids[0]).unwrap(), store.row(ids[0]).unwrap().state), (Some(mail(1)), State::Here));
    assert!(store.awaited(inbox, 10).unwrap().is_empty());
    // What is left of the damaged file is now a file no row names.
    let report = store.check().unwrap();
    assert_eq!((report.unknown.len(), report.damaged.len()), (1, 0));
    assert!(damaged.exists());
}

#[test]
fn a_damaged_message_is_fetched_again_without_a_check() {
    let s = Scratch::new("refetch");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    let file = store.path(id).unwrap().unwrap();
    std::fs::write(&file, b"not what was written").unwrap();
    assert!(matches!(store.read(id), Err(Error::Damaged(_))));
    assert_eq!(put(&mut store, &mail(1), &at(inbox, 1)).unwrap(), id);
    assert_eq!(store.read(id).unwrap(), Some(mail(1)));
    assert_ne!(store.path(id).unwrap().unwrap(), file);
    // And one whose file is simply gone.
    std::fs::remove_file(store.path(id).unwrap().unwrap()).unwrap();
    assert_eq!(put(&mut store, &mail(1), &at(inbox, 1)).unwrap(), id);
    assert_eq!(store.read(id).unwrap(), Some(mail(1)));
}

#[test]
fn a_file_that_cannot_be_read_just_now_changes_nothing() {
    let s = Scratch::new("not-read");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    let file = store.path(id).unwrap().unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&file).is_ok() {
        eprintln!("skipped: this user reads any file (root)");
        return;
    }
    let report = store.check().unwrap();
    assert_eq!((&report.not_read, report.missing.len(), report.damaged.len()), (&vec![id], 0, 0));
    assert!(!report.is_clean() && report.unknown.is_empty());
    assert_eq!(store.row(id).unwrap().state, State::Here);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(store.check().unwrap().is_clean());
    assert_eq!(store.read(id).unwrap(), Some(mail(1)));
}

#[test]
fn the_database_lost_the_mail_is_not() {
    let s = Scratch::new("lost");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    for n in 1..=50 {
        put(&mut store, &mail(n), &at(inbox, n)).unwrap();
    }
    drop(store);
    for name in ["account.db", "account.db-wal", "account.db-shm"] {
        let _ = std::fs::remove_file(s.account().join(name));
    }

    let mut store = open(&s.account());
    assert!(store.folders().unwrap().is_empty());
    let report = store.check().unwrap();
    assert_eq!((report.unknown.len(), report.missing.len(), on_disk(&s.account())), (50, 0, (50, 0)));
    let found = store.folder_named("Recovered", "", Role::Plain).unwrap();
    assert_eq!(store.adopt(&report.unknown, found).unwrap(), 50);
    assert_eq!(store.adopt(&report.unknown, found).unwrap(), 0);
    // Names that are not ours are no paths.
    assert_eq!(store.adopt(&["../../../etc/passwd".into(), "zz".into()], found).unwrap(), 0);
    let rows = store.list(found, 0, 100).unwrap();
    assert_eq!(rows.len(), 50);
    let mut subjects: Vec<_> = rows.iter().map(|r| r.subject.clone()).collect();
    subjects.sort();
    let mut want: Vec<_> = (1..=50).map(|n| format!("Message {n}")).collect();
    want.sort();
    assert_eq!(subjects, want);
    assert!(rows.iter().all(|r| r.uid.is_none() && r.flags.seen && r.has_body && r.internal_date == 1_767_225_600));
    assert!(store.check().unwrap().is_clean());
}

#[test]
fn an_account_from_a_newer_vergence_is_left_alone() {
    let s = Scratch::new("newer");
    drop(open(&s.account()));
    let db = Db::open(&s.account().join("account.db")).unwrap();
    db.exec("PRAGMA user_version = 99").unwrap();
    drop(db);
    assert!(matches!(Store::open(&s.account(), Box::new(InProcess)), Err(Error::Newer)));
}

#[test]
fn a_name_in_the_database_that_is_no_name_is_no_path() {
    let s = Scratch::new("name");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    store.db.run("UPDATE message SET file = '../../account' WHERE id = ?", &[id.0.into()]).unwrap();
    assert_eq!((store.path(id).unwrap(), store.read(id).unwrap()), (None, None));
    assert_eq!(store.check().unwrap().missing, vec![id]);
    store.remove(&[id]).unwrap();
    assert!(s.account().join("account.db").exists());
}

#[test]
fn two_thousand_messages() {
    let s = Scratch::new("many");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    for n in 1..=2000u32 {
        // Flushing each to the disk is what a real arrival does; here it is
        // what the test spends its time on.
        let flags = Flags { seen: n % 4 == 0, ..Flags::default() };
        put(&mut store, &mail(n), &Arrival { flags, ..at(inbox, n) }).unwrap();
    }
    assert_eq!(store.counts(inbox).unwrap(), (2000, 1500));
    let page = store.list(inbox, 0, 50).unwrap();
    assert_eq!((page.len(), page[0].subject.as_str(), page[49].uid), (50, "Message 2000", Some(1951)));
    let last = store.list(inbox, 1990, 50).unwrap();
    assert_eq!((last.len(), last[9].uid), (10, Some(1)));
    let numbers = store.numbers(inbox).unwrap();
    assert_eq!((numbers.len(), numbers[0].0, numbers[1999].0, numbers[3].2.seen), (2000, 1, 2000, true));
    assert_eq!(on_disk(&s.account()), (2000, 0));
    assert!(store.check().unwrap().is_clean());
    store.settle().unwrap();
    assert_eq!(std::fs::metadata(s.account().join("account.db-wal")).unwrap().len(), 0);
    // A backup's copy of the database, taken while the store is open.
    let copy = s.0.join("backup.db");
    store.copy_database(&copy).unwrap();
    let back = Db::open_read_only(&copy).unwrap();
    assert_eq!(back.one_int("SELECT count(*) FROM message", &[]).unwrap(), Some(2000));
}

// ---- stopped dead in the middle ----

/// Run in a process of its own by the tests below: keeps two messages,
/// then does the thing it is to be stopped in.
#[test]
#[ignore = "run by the tests that stop a write"]
fn child_stopped_at() {
    let (Some(dir), Ok(point)) =
        (std::env::var_os("VERGENCE_MAILSTORE_TEST_DIR"), std::env::var("VERGENCE_MAILSTORE_TEST_POINT"))
    else {
        return;
    };
    let mut store = open(Path::new(&dir));
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    let second = put(&mut store, &mail(2), &at(inbox, 2)).unwrap();
    *STOP_AT.lock().unwrap() = Some(point);
    if std::env::var_os("VERGENCE_MAILSTORE_TEST_BATCH").is_some() {
        store.keep_all(batch(&store, inbox, 3..9)).unwrap();
    }
    put(&mut store, &mail(3), &at(inbox, 3)).unwrap();
    store.remove(&[second]).unwrap();
    unreachable!("it was to be stopped");
}

/// Messages `uids` of a folder, written and waiting to be kept together.
fn batch(store: &Store, folder: FolderId, uids: std::ops::Range<u32>) -> Vec<(Incoming, Arrival<'static>)> {
    uids.map(|uid| {
        let mut incoming = store.incoming().unwrap();
        incoming.write_all(&mail(uid)).unwrap();
        (incoming, at(folder, uid))
    })
    .collect()
}

/// The account as a run stopped at `point` left it, opened again.
fn stopped_at(point: &str) -> (Scratch, Store, FolderId) {
    stopped(point, false)
}

fn stopped(point: &str, in_a_batch: bool) -> (Scratch, Store, FolderId) {
    let s = Scratch::new(&format!("{point}-{in_a_batch}"));
    let mut child = Command::new(std::env::current_exe().unwrap());
    if in_a_batch {
        child.env("VERGENCE_MAILSTORE_TEST_BATCH", "1");
    }
    let status = child
        .args(["--exact", "tests::child_stopped_at", "--ignored", "--nocapture"])
        .env("VERGENCE_MAILSTORE_TEST_DIR", s.account())
        .env("VERGENCE_MAILSTORE_TEST_POINT", point)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    // Aborted, by a signal: not an exit of its own, and not a failed assert.
    assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(6), "{point}: {status:?}");
    let store = open(&s.account());
    let inbox = store.folders().unwrap()[0].id;
    (s, store, inbox)
}

#[test]
fn stopped_before_the_message_had_its_name() {
    let (s, mut store, inbox) = stopped_at("written");
    // The half-arrived one is gone, as if it had never started.
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (2, (2, 0)));
    assert!(store.check().unwrap().is_clean());
    assert_eq!(store.by_uid(inbox, 3).unwrap(), None);
    assert_eq!(store.read(store.by_uid(inbox, 2).unwrap().unwrap()).unwrap(), Some(mail(2)));
    // And it arrives when it is asked for again.
    put(&mut store, &mail(3), &at(inbox, 3)).unwrap();
    assert_eq!(on_disk(&s.account()), (3, 0));
}

#[test]
fn stopped_before_the_message_was_recorded() {
    for point in ["linked", "named"] {
        let (s, mut store, inbox) = stopped_at(point);
        assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (2, (3, 0)), "{point}");
        // Whole on the disk, unknown to the database: reported, not removed.
        let report = store.check().unwrap();
        assert_eq!((report.unknown.len(), report.missing.len(), report.damaged.len()), (1, 0, 0), "{point}");
        assert_eq!(std::fs::read(files::kept(&s.account(), &report.unknown[0])).unwrap(), mail(3));
        assert_eq!(on_disk(&s.account()), (3, 0));
        put(&mut store, &mail(3), &at(inbox, 3)).unwrap();
        assert_eq!(store.counts(inbox).unwrap().0, 3);
    }
}

#[test]
fn stopped_after_the_message_was_recorded() {
    let (s, mut store, inbox) = stopped_at("recorded");
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (3, (3, 0)));
    assert!(store.check().unwrap().is_clean());
    let id = store.by_uid(inbox, 3).unwrap().unwrap();
    assert_eq!(store.read(id).unwrap(), Some(mail(3)));
    assert_eq!(store.row(id).unwrap().subject, "Message 3");
}

#[test]
fn stopped_between_a_row_removed_and_its_file() {
    let (s, mut store, inbox) = stopped_at("unrecorded");
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (2, (3, 0)));
    assert_eq!(store.by_uid(inbox, 2).unwrap(), None);
    let report = store.check().unwrap();
    assert_eq!(report.unknown.len(), 1);
    assert_eq!(std::fs::read(files::kept(&s.account(), &report.unknown[0])).unwrap(), mail(2));
}

#[test]
fn a_batch_stopped_is_all_or_nothing() {
    // Six messages together, after two kept one by one.
    let (s, mut store, inbox) = stopped("written", true);
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (2, (2, 0)));
    assert!(store.check().unwrap().is_clean());
    for point in ["linked", "named"] {
        let (s, mut store, inbox) = stopped(point, true);
        // Every file whole under its name, none of them recorded.
        assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (2, (8, 0)), "{point}");
        let report = store.check().unwrap();
        assert_eq!((report.unknown.len(), report.missing.len(), report.damaged.len()), (6, 0, 0), "{point}");
        // Asked of the server again, they arrive.
        store.keep_all(batch(&store, inbox, 3..9)).unwrap();
        assert_eq!(store.counts(inbox).unwrap().0, 8);
    }
    let (s, mut store, inbox) = stopped("recorded", true);
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (8, (8, 0)));
    assert!(store.check().unwrap().is_clean());
    for uid in 3..9 {
        assert_eq!(store.read(store.by_uid(inbox, uid).unwrap().unwrap()).unwrap(), Some(mail(uid)));
    }
}

#[test]
fn many_kept_as_one() {
    let s = Scratch::new("batch");
    let mut store = open(&s.account());
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    // What the batch will meet: one whole already, one known by its
    // headers, one whose file is gone.
    let whole = put(&mut store, &mail(2), &at(inbox, 2)).unwrap();
    let raw = mail(3);
    let headed = store.expect(&at(inbox, 3), raw.len() as u64, &raw[..40]).unwrap();
    let gone = put(&mut store, &mail(4), &at(inbox, 4)).unwrap();
    std::fs::remove_file(store.path(gone).unwrap().unwrap()).unwrap();

    let mut arrivals = batch(&store, inbox, 1..11);
    // The same number twice in one batch, and one with no number.
    arrivals.extend(batch(&store, inbox, 10..11));
    let mut local = store.incoming().unwrap();
    local.write_all(&mail(99)).unwrap();
    arrivals.push((local, Arrival { number: None, ..at(inbox, 0) }));
    let ids = store.keep_all(arrivals).unwrap();
    assert_eq!(ids.len(), 12);
    assert_eq!((ids[1], ids[2], ids[3]), (whole, headed, gone));
    assert_eq!(ids[9], ids[10], "the second of a number finds the first");
    assert_eq!(store.counts(inbox).unwrap().0, 11);
    for uid in 1..11 {
        let id = store.by_uid(inbox, uid).unwrap().unwrap();
        assert_eq!((store.read(id).unwrap(), store.row(id).unwrap().state), (Some(mail(uid)), State::Here), "{uid}");
    }
    assert_eq!(store.read(ids[11]).unwrap(), Some(mail(99)));
    // A file for each message and none over: the copies not needed are gone.
    assert_eq!(on_disk(&s.account()), (11, 0));
    assert!(store.check().unwrap().is_clean());
    assert_eq!(store.keep_all(Vec::new()).unwrap(), Vec::new());

    // One that cannot be recorded: none of them is, and nothing is left.
    let other = store.folder_named("Unnumbered", "/", Role::Plain).unwrap();
    let mut arrivals = batch(&store, inbox, 20..26);
    arrivals.extend(batch(&store, other, 1..2));
    assert!(matches!(store.keep_all(arrivals), Err(Error::Renumbered)));
    assert_eq!((store.counts(inbox).unwrap().0, on_disk(&s.account())), (11, (11, 0)));
    assert_eq!(store.by_uid(inbox, 20).unwrap(), None);
}

// ---- a disk that goes wrong (tools/fault-place.sh) ----

fn fault_place() -> Option<PathBuf> {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fault-place.sh");
    let works = Command::new("sh").arg(&tool).arg("--check").stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !works.is_ok_and(|s| s.success()) {
        eprintln!("skipped: tools/fault-place.sh cannot make its place here (no unprivileged user namespaces?)");
        return None;
    }
    Some(tool)
}

/// One of the children below, run where the disk goes wrong; its own
/// asserts are the test.
fn in_fault_place(tool: &Path, place: &Path, child: &str) {
    let out = Command::new("sh")
        .arg(tool)
        .arg(place)
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", child, "--ignored", "--nocapture"])
        .env("VERGENCE_MAILSTORE_TEST_DIR", place)
        .env("FAULT_FULL_SIZE", "2m")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

#[test]
#[ignore = "run by a_full_disk_loses_nothing"]
fn child_on_a_full_disk() {
    let Some(place) = std::env::var_os("VERGENCE_MAILSTORE_TEST_DIR").map(PathBuf::from) else { return };
    let dir = place.join("full/account");
    let mut store = open(&dir);
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let big = |n: u32| {
        let mut raw = mail(n);
        raw.resize(48 * 1024, b'x');
        raw
    };
    let mut kept = Vec::new();
    let error = loop {
        let n = kept.len() as u32 + 1;
        assert!(n < 200, "the disk never filled");
        match put(&mut store, &big(n), &at(inbox, n)) {
            Ok(id) => kept.push(id),
            Err(e) => break e,
        }
    };
    assert!(error.is_full(), "{error}");
    assert!(kept.len() > 10, "{}", kept.len());
    // Nothing half done: every message that was kept is whole, and there is
    // no file the database does not know.
    assert_eq!(on_disk(&dir), (kept.len(), 0));
    for (i, id) in kept.iter().enumerate() {
        assert_eq!(store.read(*id).unwrap(), Some(big(i as u32 + 1)));
    }
    assert!(store.check().unwrap().is_clean());
    // Still full; then room is made, and mail arrives again.
    assert!(put(&mut store, &big(900), &at(inbox, 900)).unwrap_err().is_full());
    store.remove(&kept[..4]).unwrap();
    put(&mut store, &big(901), &at(inbox, 901)).unwrap();
    drop(store);
    let mut store = open(&dir);
    assert_eq!(store.counts(inbox).unwrap().0, kept.len() - 3);
    assert!(store.check().unwrap().is_clean());
}

#[test]
fn a_full_disk_loses_nothing() {
    let Some(tool) = fault_place() else { return };
    let s = Scratch::new("full");
    in_fault_place(&tool, &s.0, "tests::child_on_a_full_disk");
}

#[test]
#[ignore = "run by a_read_only_disk_is_an_error_and_no_more"]
fn child_on_a_read_only_disk() {
    let Some(place) = std::env::var_os("VERGENCE_MAILSTORE_TEST_DIR").map(PathBuf::from) else { return };
    // An account that was there before the disk turned read-only.
    match Store::open(&place.join("readonly/account"), Box::new(InProcess)) {
        Err(Error::Io(_) | Error::Db(_)) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("opened for writing where nothing can be written"),
    }
    // And one that was not.
    assert!(matches!(Store::open(&place.join("readonly/new"), Box::new(InProcess)), Err(Error::Io(_))));
}

#[test]
fn a_read_only_disk_is_an_error_and_no_more() {
    let Some(tool) = fault_place() else { return };
    let s = Scratch::new("readonly");
    let dir = s.0.join("readonly/account");
    let mut store = open(&dir);
    let inbox = folder(&mut store, "INBOX", Role::Inbox);
    let id = put(&mut store, &mail(1), &at(inbox, 1)).unwrap();
    store.settle().unwrap();
    drop(store);
    in_fault_place(&tool, &s.0, "tests::child_on_a_read_only_disk");
    // As it was, afterwards.
    let mut store = open(&dir);
    assert_eq!(store.read(id).unwrap(), Some(mail(1)));
    assert!(store.check().unwrap().is_clean());
}
