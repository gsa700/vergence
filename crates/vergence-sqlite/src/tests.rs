use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;

/// A folder of the test's own, removed when it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("vergence-sqlite-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_new_database_is_private_and_logged_ahead() {
    let s = Scratch::new("private");
    let path = s.file("a.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (n INTEGER)").unwrap();
    db.run("INSERT INTO t VALUES (?)", &[1.into()]).unwrap();
    assert_eq!(mode(&path), 0o600);
    // The log and its index take the database's permissions.
    for beside in ["a.db-wal", "a.db-shm"] {
        assert_eq!(mode(&s.file(beside)), 0o600, "{beside}");
    }
    assert_eq!(db.one_text("PRAGMA journal_mode").unwrap(), "wal");
    // 2: FULL.
    assert_eq!(db.one_int("PRAGMA synchronous", &[]).unwrap(), Some(2));
    assert_eq!(db.one_int("PRAGMA foreign_keys", &[]).unwrap(), Some(1));
    // One that was there, readable by others, is opened as it is: its
    // permissions are its owner's business.
    drop(db);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    Db::open(&path).unwrap();
    assert_eq!(mode(&path), 0o640);
}

#[test]
fn values_come_back_as_they_went_in() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, a, b, c, d, e)").unwrap();
    let blob = [0u8, 255, 1, 0];
    let text = "caf\u{e9} \u{1F600} with a \0 in it";
    let none: Option<i64> = None;
    let values = [i64::MIN.into(), Value::Real(1.5), text.into(), blob[..].into(), none.into()];
    assert_eq!(db.run("INSERT INTO t (a, b, c, d, e) VALUES (?, ?, ?, ?, ?)", &values).unwrap(), 1);
    assert_eq!(db.last_insert_rowid(), 1);
    let mut s = db.prepare("SELECT a, b, c, d, e FROM t").unwrap();
    // Nothing to read before a step, or beside the row.
    assert_eq!((s.int(0), s.has_row()), (None, false));
    assert!(s.step().unwrap());
    assert_eq!(s.int(0), Some(i64::MIN));
    assert_eq!(s.real(1), Some(1.5));
    assert_eq!(s.text(2).as_deref(), Some(text));
    assert_eq!(s.blob(3).as_deref(), Some(&blob[..]));
    assert_eq!((s.int(4), s.text(4), s.blob(4)), (None, None, None));
    assert_eq!((s.int(5), s.text(99)), (None, None));
    // A number read as text is written out.
    assert_eq!(s.text(0), Some(i64::MIN.to_string()));
    assert!(!s.step().unwrap());
    assert_eq!(s.int(0), None);

    // Empty text and an empty blob are not null.
    db.run("INSERT INTO t (c, d) VALUES (?, ?)", &["".into(), (&[][..]).into()]).unwrap();
    let mut s = db.prepare("SELECT c, d, c IS NULL, d IS NULL FROM t WHERE id = ?").unwrap();
    s.bind(&[2.into()]).unwrap();
    assert!(s.step().unwrap());
    assert_eq!(
        (s.text(0).as_deref(), s.blob(1).as_deref(), s.int(2), s.int(3)),
        (Some(""), Some(&[][..]), Some(0), Some(0))
    );
    // Text that is not UTF-8, put there as a blob cast to text, still reads.
    let mut s = db.prepare("SELECT CAST(? AS TEXT)").unwrap();
    s.bind(&[(&[b'a', 0xff][..]).into()]).unwrap();
    assert!(s.step().unwrap());
    assert_eq!(s.text(0).as_deref(), Some("a\u{fffd}"));
}

#[test]
fn a_statement_is_used_again() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (n INTEGER)").unwrap();
    let mut put = db.prepare("INSERT INTO t VALUES (?)").unwrap();
    for n in 0..100 {
        put.bind(&[n.into()]).unwrap();
        assert!(!put.step().unwrap());
    }
    let mut ask = db.prepare("SELECT n FROM t WHERE n >= ? ORDER BY n").unwrap();
    for from in [98, 99] {
        ask.bind(&[from.into()]).unwrap();
        let mut got = Vec::new();
        while ask.step().unwrap() {
            got.push(ask.int(0).unwrap());
        }
        assert_eq!(got, (from..100).collect::<Vec<_>>());
    }
    assert_eq!(db.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(100));
    assert_eq!(db.one_int("SELECT n FROM t WHERE n > ?", &[1000.into()]).unwrap(), None);
}

#[test]
fn the_callers_mistakes_are_errors() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (n INTEGER)").unwrap();
    assert!(db.prepare("SELEKT 1").unwrap_err().message.contains("syntax"));
    assert!(db.prepare("SELECT 1; SELECT 2").is_err());
    assert!(db.prepare("SELECT 1; ").is_ok());
    assert!(db.prepare("").is_err());
    assert!(db.prepare("  -- nothing\n").is_err());
    assert!(db.exec("SELECT \0").is_err());
    let mut s = db.prepare("INSERT INTO t VALUES (?)").unwrap();
    assert!(s.bind(&[]).is_err());
    assert!(s.bind(&[1.into(), 2.into()]).is_err());
    assert!(Db::open(Path::new("/nonexistent-folder/x.db")).unwrap_err().is_io());
    assert!(Db::open_read_only(Path::new("/nonexistent-folder/x.db")).is_err());
    assert!(Db::open(Path::new("a\0b")).is_err());
}

#[test]
fn a_transaction_is_all_or_nothing() {
    let mut db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (n INTEGER UNIQUE)").unwrap();
    let count = |db: &Db| db.one_int("SELECT count(*) FROM t", &[]).unwrap().unwrap();

    let got: Result<i64> = db.transaction(|db| {
        db.run("INSERT INTO t VALUES (1)", &[])?;
        db.run("INSERT INTO t VALUES (2)", &[])?;
        assert!(db.in_transaction());
        Ok(7)
    });
    assert_eq!((got.unwrap(), count(&db), db.in_transaction()), (7, 2, false));

    // An error of SQLite's inside it.
    let got: Result<()> = db.transaction(|db| {
        db.run("INSERT INTO t VALUES (3)", &[])?;
        db.run("INSERT INTO t VALUES (1)", &[])?;
        Ok(())
    });
    assert!(got.unwrap_err().is_refused());
    assert_eq!((count(&db), db.in_transaction()), (2, false));

    // An error of the caller's own.
    #[derive(Debug, PartialEq)]
    enum Mine {
        Sql,
        Stop,
    }
    impl From<Error> for Mine {
        fn from(_: Error) -> Mine {
            Mine::Sql
        }
    }
    let got: std::result::Result<(), Mine> = db.transaction(|db| {
        db.run("INSERT INTO t VALUES (4)", &[])?;
        Err(Mine::Stop)
    });
    assert_eq!((got, count(&db)), (Err(Mine::Stop), 2));

    // A panic.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<()> = db.transaction(|db| {
            db.run("INSERT INTO t VALUES (5)", &[])?;
            panic!("in the middle");
        });
    }));
    assert!(panicked.is_err());
    assert_eq!((count(&db), db.in_transaction()), (2, false));
    // And the connection goes on.
    let _: Result<()> = db.transaction(|db| db.run("INSERT INTO t VALUES (6)", &[]).map(|_| ()));
    assert_eq!(count(&db), 3);
}

#[test]
fn the_schemas_rules_are_kept() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE a (id INTEGER PRIMARY KEY); CREATE TABLE b (a INTEGER NOT NULL REFERENCES a(id))").unwrap();
    // No such row to refer to: refused, because references are enforced.
    assert!(db.run("INSERT INTO b VALUES (?)", &[1.into()]).unwrap_err().is_refused());
    db.run("INSERT INTO a VALUES (1)", &[]).unwrap();
    db.run("INSERT INTO b VALUES (?)", &[1.into()]).unwrap();
    assert!(db.run("DELETE FROM a", &[]).unwrap_err().is_refused());
    // The schema's own table is not changed by SQL.
    db.exec("PRAGMA writable_schema=ON").unwrap();
    assert!(db.exec("UPDATE sqlite_master SET sql = 'x'").is_err());
    assert!(db.exec("DELETE FROM sqlite_master").is_err());
}

#[test]
fn a_second_connection_waits_then_says_busy() {
    let s = Scratch::new("busy");
    let path = s.file("a.db");
    let first = Db::open(&path).unwrap();
    first.exec("CREATE TABLE t (n INTEGER)").unwrap();
    let second = Db::open(&path).unwrap();
    second.wait_for(Duration::from_millis(200));
    first.exec("BEGIN IMMEDIATE; INSERT INTO t VALUES (1)").unwrap();
    // Reading goes on beside a writer, and sees what was committed.
    assert_eq!(second.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(0));
    let start = Instant::now();
    assert!(second.run("INSERT INTO t VALUES (2)", &[]).unwrap_err().is_busy());
    assert!(start.elapsed() >= Duration::from_millis(150), "it did not wait: {:?}", start.elapsed());
    first.exec("COMMIT").unwrap();
    second.run("INSERT INTO t VALUES (2)", &[]).unwrap();
    assert_eq!(first.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(2));
}

#[test]
fn reading_only() {
    let s = Scratch::new("readonly");
    let path = s.file("a.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (1)").unwrap();
    let ro = Db::open_read_only(&path).unwrap();
    assert_eq!(ro.one_int("SELECT n FROM t", &[]).unwrap(), Some(1));
    assert!(ro.run("INSERT INTO t VALUES (2)", &[]).unwrap_err().is_read_only());
}

#[test]
fn a_link_is_not_followed() {
    let s = Scratch::new("link");
    let real = s.file("real.db");
    Db::open(&real).unwrap().exec("CREATE TABLE t (n INTEGER)").unwrap();
    let link = s.file("link.db");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(Db::open_read_only(&link).is_err());
    assert!(Db::open(&link).is_err());
    // Nor is a database made through a link that leads nowhere yet.
    let nowhere = s.file("nowhere.db");
    let dangling = s.file("dangling.db");
    std::os::unix::fs::symlink(&nowhere, &dangling).unwrap();
    assert!(Db::open(&dangling).is_err());
    assert!(!nowhere.exists());
}

#[test]
fn a_file_that_is_no_database_is_said_to_be_damaged() {
    let s = Scratch::new("damaged");
    let path = s.file("a.db");
    std::fs::write(&path, vec![0x5au8; 8192]).unwrap();
    // Found at the open, or at the first thing asked of it.
    match Db::open(&path) {
        Err(e) => assert!(e.is_damaged(), "{e}"),
        Ok(db) => assert!(!db.is_whole().unwrap()),
    }
    // A sound one with its middle overwritten.
    let path = s.file("b.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (x)").unwrap();
    let mut put = db.prepare("INSERT INTO t VALUES (?)").unwrap();
    for _ in 0..2000 {
        put.bind(&["some text to fill the pages with".into()]).unwrap();
        put.step().unwrap();
    }
    drop(put);
    assert!(db.is_whole().unwrap());
    db.fold_log().unwrap();
    drop(db);
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() > 20_000);
    for b in &mut bytes[4096..12_288] {
        *b = 0xff;
    }
    std::fs::write(&path, bytes).unwrap();
    match Db::open(&path) {
        Err(e) => assert!(e.is_damaged(), "{e}"),
        Ok(db) => assert!(!db.is_whole().unwrap()),
    }
}

#[test]
fn the_log_is_folded_in() {
    let s = Scratch::new("fold");
    let path = s.file("a.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (1)").unwrap();
    assert!(std::fs::metadata(s.file("a.db-wal")).unwrap().len() > 0);
    db.fold_log().unwrap();
    assert_eq!(std::fs::metadata(s.file("a.db-wal")).unwrap().len(), 0);

    // With another connection standing on a row it cannot be done, and
    // says so: the log still holds what the file lacks.
    db.run("INSERT INTO t VALUES (2)", &[]).unwrap();
    let other = Db::open(&path).unwrap();
    let mut reading = other.prepare("SELECT n FROM t").unwrap();
    assert!(reading.step().unwrap());
    db.wait_for(Duration::from_millis(50));
    db.run("INSERT INTO t VALUES (3)", &[]).unwrap();
    assert!(db.fold_log().unwrap_err().is_busy());
    assert!(std::fs::metadata(s.file("a.db-wal")).unwrap().len() > 0);
    drop(reading);
    db.fold_log().unwrap();
    assert_eq!(std::fs::metadata(s.file("a.db-wal")).unwrap().len(), 0);
}

#[test]
fn a_copy_made_while_the_database_is_in_use() {
    let s = Scratch::new("copy");
    let path = s.file("a.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (1); INSERT INTO t VALUES (2)").unwrap();
    let other = Db::open(&path).unwrap();
    let mut reading = other.prepare("SELECT n FROM t").unwrap();
    assert!(reading.step().unwrap());
    let copy = s.file("copy.db");
    db.copy_to(&copy).unwrap();
    assert_eq!(mode(&copy), 0o600);
    let back = Db::open_read_only(&copy).unwrap();
    assert!(back.is_whole().unwrap());
    assert_eq!(back.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(2));
    // A name that is not text: refused, and nothing is left in its place.
    let odd = s.0.join(std::ffi::OsStr::from_bytes(b"c\xff.db"));
    assert!(db.copy_to(&odd).is_err());
    assert!(!odd.exists());
    // Never over something that is there; and the first copy is as it was.
    assert!(db.copy_to(&copy).is_err());
    assert_eq!(back.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(2));
    // The locks still hold after it: a second writer waits, then is told.
    other.wait_for(Duration::from_millis(50));
    drop(reading);
    db.exec("BEGIN IMMEDIATE").unwrap();
    assert!(other.run("INSERT INTO t VALUES (3)", &[]).unwrap_err().is_busy());
    db.exec("COMMIT").unwrap();
}

#[test]
fn a_statement_runs_once_for_each_bind() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (n INTEGER UNIQUE)").unwrap();
    let count = || db.one_int("SELECT count(*) FROM t", &[]).unwrap().unwrap();
    // Stepped past its end: nothing more, where SQLite would run it again.
    let mut put = db.prepare("INSERT INTO t VALUES (?)").unwrap();
    assert!(put.step().is_err(), "never bound");
    assert_eq!(count(), 0);
    put.bind(&[1.into()]).unwrap();
    assert!(!put.step().unwrap());
    assert!(!put.step().unwrap() && !put.step().unwrap());
    assert_eq!(count(), 1);
    // A bind that failed leaves nothing to step with.
    assert!(put.bind(&[]).is_err());
    assert!(put.step().is_err());
    assert_eq!(count(), 1);
    // After an error likewise, until it is bound again.
    put.bind(&[1.into()]).unwrap();
    assert!(put.step().unwrap_err().is_refused());
    assert!(!put.step().unwrap());
    put.bind(&[2.into()]).unwrap();
    assert!(!put.step().unwrap());
    assert_eq!(count(), 2);
    // One without question marks runs once, and again when asked to.
    let mut all = db.prepare("INSERT INTO t SELECT max(n) + 1 FROM t").unwrap();
    assert!(!all.step().unwrap() && !all.step().unwrap());
    assert_eq!(count(), 3);
    all.bind(&[]).unwrap();
    assert!(!all.step().unwrap());
    assert_eq!(count(), 4);
    let mut ask = db.prepare("SELECT n FROM t ORDER BY n").unwrap();
    let mut rows = 0;
    while ask.step().unwrap() {
        rows += 1;
    }
    assert_eq!((rows, ask.step().unwrap(), ask.int(0)), (4, false, None));
}

#[test]
fn a_statements_own_count() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE a (id INTEGER PRIMARY KEY); CREATE TABLE b (a INTEGER REFERENCES a(id) ON DELETE CASCADE)")
        .unwrap();
    assert_eq!(db.run("INSERT INTO a VALUES (1), (2), (3)", &[]).unwrap(), 3);
    assert_eq!(db.run("CREATE TABLE c (x)", &[]).unwrap(), 0);
    assert_eq!(db.run("UPDATE a SET id = id WHERE id > ?", &[100.into()]).unwrap(), 0);
    assert_eq!(db.run("INSERT INTO b VALUES (1), (1)", &[]).unwrap(), 2);
    // The rows a reference took along are counted with its own.
    assert_eq!(db.run("DELETE FROM a WHERE id = ?", &[1.into()]).unwrap(), 3);
}

#[test]
fn a_folder_reached_through_a_link() {
    let s = Scratch::new("folder-link");
    std::fs::create_dir(s.file("real")).unwrap();
    std::os::unix::fs::symlink(s.file("real"), s.file("home")).unwrap();
    let path = s.file("home").join("a.db");
    let db = Db::open(&path).unwrap();
    db.exec("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (1)").unwrap();
    assert_eq!(mode(&s.file("real/a.db")), 0o600);
    assert_eq!(Db::open_read_only(&path).unwrap().one_int("SELECT n FROM t", &[]).unwrap(), Some(1));
    db.copy_to(&s.file("home").join("copy.db")).unwrap();
    assert!(s.file("real/copy.db").exists());
    // The file's own name is still never followed, and a refused open
    // leaves nothing behind.
    std::os::unix::fs::symlink(s.file("real/a.db"), s.file("home").join("link.db")).unwrap();
    assert!(Db::open(&s.file("home").join("link.db")).is_err());
    assert!(Db::open(&s.file("nowhere").join("a.db")).unwrap_err().is_io());
    assert!(!s.file("nowhere").exists());
    assert!(Db::open(Path::new("/")).is_err());
    // A name alone is a file in the folder the program stands in.
    assert!(resolved(Path::new("a.db")).unwrap().is_absolute());
}

#[test]
fn a_connection_moves_to_another_thread() {
    let db = Db::in_memory().unwrap();
    db.exec("CREATE TABLE t (n INTEGER)").unwrap();
    let db = std::thread::spawn(move || {
        db.run("INSERT INTO t VALUES (1)", &[]).unwrap();
        db
    })
    .join()
    .unwrap();
    assert_eq!(db.one_int("SELECT n FROM t", &[]).unwrap(), Some(1));
}

#[test]
fn the_systems_sqlite() {
    assert!(version() >= OLDEST, "{}", version());
    if has_full_text_search() {
        let db = Db::in_memory().unwrap();
        db.exec("CREATE VIRTUAL TABLE f USING fts5(body)").unwrap();
        db.run("INSERT INTO f VALUES (?)", &["the engine weaves patterns".into()]).unwrap();
        assert_eq!(db.one_int("SELECT count(*) FROM f WHERE f MATCH ?", &["weaves".into()]).unwrap(), Some(1));
    }
}

/// Not a test of its own: what `killed_while_writing` runs in another
/// process. Commits rows, says so, then writes without committing until it
/// is killed.
#[test]
#[ignore = "run by killed_while_writing"]
fn child_that_writes_until_killed() {
    let Some(dir) = std::env::var_os("VERGENCE_SQLITE_TEST_DIR").map(PathBuf::from) else { return };
    let db = Db::open(&dir.join("a.db")).unwrap();
    db.exec("CREATE TABLE t (n INTEGER)").unwrap();
    for n in 0..500 {
        db.run("INSERT INTO t VALUES (?)", &[n.into()]).unwrap();
    }
    db.exec("BEGIN IMMEDIATE").unwrap();
    for n in 0..5000 {
        db.run("INSERT INTO t VALUES (?)", &[(1_000_000 + n).into()]).unwrap();
    }
    std::fs::write(dir.join("ready"), b"").unwrap();
    loop {
        db.run("INSERT INTO t VALUES (?)", &[2_000_000.into()]).unwrap();
    }
}

#[test]
fn killed_while_writing() {
    let s = Scratch::new("killed");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::child_that_writes_until_killed", "--ignored", "--nocapture"])
        .env("VERGENCE_SQLITE_TEST_DIR", &s.0)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !s.file("ready").exists() {
        assert!(start.elapsed() < Duration::from_secs(60), "the child never got there");
        assert!(child.try_wait().unwrap().is_none(), "the child ended by itself");
        std::thread::sleep(Duration::from_millis(20));
    }
    // SIGKILL: no chance to finish or to tidy.
    child.kill().unwrap();
    child.wait().unwrap();
    let db = Db::open(&s.file("a.db")).unwrap();
    assert!(db.is_whole().unwrap());
    // Every committed row, and none of the transaction that never ended.
    assert_eq!(db.one_int("SELECT count(*) FROM t", &[]).unwrap(), Some(500));
    assert_eq!(db.one_int("SELECT max(n) FROM t", &[]).unwrap(), Some(499));
    db.run("INSERT INTO t VALUES (500)", &[]).unwrap();
}
