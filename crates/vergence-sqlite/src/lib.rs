//! The system's SQLite, through a small interface of our own, for what a
//! mail store keeps: a database opened private and durable, statements
//! with values bound to them, and transactions that are taken back unless
//! they finish.
//!
//! SQLite is the system's library, linked and not shipped (docs/
//! borrowed-review.md). The calls are declared by hand in ffi.rs, and this
//! file is the only place that makes them: everything it gives out is safe
//! to call. What it does not have, a program does not need yet.
//!
//! A database is opened the way a store that must not lose things wants it
//! ([`Db::open`]): its file the person's alone, changes written ahead in a
//! log (WAL) and flushed at each commit, a wait when another connection is
//! writing, references between tables enforced, and nothing a database
//! file's own schema names trusted to reach outside it.
//!
//! Start reading: [`Db::open`], [`Db::prepare`] and [`Statement`], then
//! [`Db::transaction`].
//!
//! Rule: SQL here is always the program's own text with values bound to its
//! question marks ([`Value`]); never text built from something a message, a
//! server or a person supplied.

mod ffi;

use std::ffi::{CStr, CString, c_int};
use std::marker::PhantomData;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// What went wrong, as SQLite said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// SQLite's extended result code; its lowest byte is the kind.
    pub code: i32,
    pub message: String,
}

impl Error {
    fn kind(&self) -> i32 {
        self.code & 0xff
    }

    /// Another connection held the database for longer than the wait.
    pub fn is_busy(&self) -> bool {
        matches!(self.kind(), 5 | 6)
    }

    /// The disk is full (or a quota is).
    pub fn is_full(&self) -> bool {
        self.kind() == 13
    }

    /// The file is damaged, or is not a database.
    pub fn is_damaged(&self) -> bool {
        matches!(self.kind(), 11 | 26)
    }

    /// A rule of the schema refused the change (unique, not null, a
    /// reference to a row that is not there).
    pub fn is_refused(&self) -> bool {
        self.kind() == 19
    }

    /// The disk or the file system failed under it.
    pub fn is_io(&self) -> bool {
        matches!(self.kind(), 10 | 14)
    }

    /// The database is opened, or stands, where it cannot be written.
    pub fn is_read_only(&self) -> bool {
        self.kind() == 8
    }

    fn ours(message: &str) -> Error {
        // SQLITE_MISUSE: the caller's mistake, found before SQLite was asked.
        Error { code: 21, message: message.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (SQLite {})", self.message, self.code)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// A value bound to a statement's question mark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Null,
    Int(i64),
    Real(f64),
    Text(&'a str),
    Blob(&'a [u8]),
}

impl From<i64> for Value<'_> {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}

impl From<bool> for Value<'_> {
    fn from(v: bool) -> Self {
        Value::Int(v as i64)
    }
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(v: &'a str) -> Self {
        Value::Text(v)
    }
}

impl<'a> From<&'a [u8]> for Value<'a> {
    fn from(v: &'a [u8]) -> Self {
        Value::Blob(v)
    }
}

impl<'a, T: Into<Value<'a>>> From<Option<T>> for Value<'a> {
    fn from(v: Option<T>) -> Self {
        v.map_or(Value::Null, Into::into)
    }
}

/// The oldest SQLite used: 3.31.0, the first that can refuse a link and
/// distrust a schema.
const OLDEST: i32 = 3_031_000;

/// `path` with its folder's links followed, and its own name as it is. A
/// home folder, or the data folder in it, may well be a link to another
/// disk; the database file itself is never opened through one, and that is
/// all SQLite is then asked to refuse (it refuses a link anywhere in what
/// it is given). The answer is a whole path from the root, so it cannot be
/// read as anything but a file's name.
fn resolved(path: &Path) -> Result<std::path::PathBuf> {
    let name = path.file_name().ok_or_else(|| Error::ours("a database needs a file's name"))?;
    let folder = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    match folder.canonicalize() {
        Ok(folder) => Ok(folder.join(name)),
        Err(e) => Err(Error { code: 14, message: format!("{}: {e}", folder.display()) }),
    }
}

/// An empty file for its owner alone at `path`, unless something is there.
fn make_private(path: &Path) -> Result<()> {
    match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(Error { code: 14, message: format!("{}: {e}", path.display()) }),
    }
}

/// How long a statement waits for another connection that is writing.
const WAIT_MS: c_int = 5000;

/// One connection to a database.
pub struct Db {
    raw: *mut ffi::Sqlite3,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Db")
    }
}

impl std::fmt::Debug for Statement<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Statement")
    }
}

// SAFETY: the connection is opened with SQLITE_OPEN_FULLMUTEX, so SQLite
// itself lets one thread at a time into it; nothing here is tied to the
// thread that opened it. Not Sync: a statement's row belongs to whoever
// stepped it.
unsafe impl Send for Db {}

impl Drop for Db {
    fn drop(&mut self) {
        // SAFETY: a connection from sqlite3_open_v2, closed once. Every
        // statement borrows the Db, so all are finalized by now.
        unsafe { ffi::sqlite3_close(self.raw) };
    }
}

impl Db {
    /// The database in this file, made if it is not there, for reading and
    /// writing: private to its owner, logged ahead and flushed at each
    /// commit.
    pub fn open(path: &Path) -> Result<Db> {
        let path = &resolved(path)?;
        // Made here first, so that it is never anyone else's to read: SQLite
        // would make it by the process's umask, and gives its log and
        // shared-memory files the database's own permissions.
        // Only if it is not there: making it this way follows no link, and
        // one that is there is SQLite's to open (which follows none either).
        make_private(path)?;
        let db = Db::raw_open(path.as_os_str().as_bytes(), ffi::OPEN_READWRITE | ffi::OPEN_NOFOLLOW)?;
        db.settle()?;
        // WAL: readers are not held by a writer, and a commit is one
        // append. FULL: a commit is on the disk when it returns, as a store
        // that is the only record of something has to be.
        let mode = db.one_text("PRAGMA journal_mode=WAL")?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error { code: 14, message: format!("the database could not be logged ahead ({mode})") });
        }
        db.exec("PRAGMA synchronous=FULL")?;
        Ok(db)
    }

    /// The database in this file for reading only; it must be there.
    pub fn open_read_only(path: &Path) -> Result<Db> {
        let path = &resolved(path)?;
        let db = Db::raw_open(path.as_os_str().as_bytes(), ffi::OPEN_READONLY | ffi::OPEN_NOFOLLOW)?;
        db.settle()?;
        Ok(db)
    }

    /// A database in memory, gone when this is dropped: for tests, and for
    /// work that needs tables and no file.
    pub fn in_memory() -> Result<Db> {
        let db = Db::raw_open(b":memory:", ffi::OPEN_READWRITE | ffi::OPEN_CREATE | ffi::OPEN_MEMORY)?;
        db.settle()?;
        Ok(db)
    }

    fn raw_open(name: &[u8], flags: c_int) -> Result<Db> {
        let name = CString::new(name).map_err(|_| Error::ours("a file name with a zero byte in it"))?;
        // Older than this, the flag that keeps a link from being followed is
        // taken and ignored. Built without threads, the library has no
        // mutexes, and a connection could not be handed to another thread.
        // SAFETY: takes nothing.
        if version() < OLDEST || unsafe { ffi::sqlite3_threadsafe() } == 0 {
            return Err(Error::ours("the system's SQLite is too old, or was built without threads"));
        }
        let mut raw = std::ptr::null_mut();
        // SAFETY: a NUL-terminated name, a place for the connection, flags
        // from sqlite3.h and the default file system layer.
        let code =
            unsafe { ffi::sqlite3_open_v2(name.as_ptr(), &mut raw, flags | ffi::OPEN_FULLMUTEX, std::ptr::null()) };
        if raw.is_null() {
            return Err(Error { code: 7, message: "no memory for a database connection".into() });
        }
        // Owned from here: a failed open still has to be closed.
        let db = Db { raw };
        if code != ffi::OK {
            return Err(db.error(code));
        }
        Ok(db)
    }

    /// What every connection is given, however it was opened.
    fn settle(&self) -> Result<()> {
        // SAFETY (the block): a live connection; plain numbers; db_config's
        // two calls take an int and a place for the resulting setting, which
        // may be null.
        unsafe {
            ffi::sqlite3_extended_result_codes(self.raw, 1);
            ffi::sqlite3_busy_timeout(self.raw, WAIT_MS);
            let none: *mut c_int = std::ptr::null_mut();
            for (op, on) in [(ffi::DBCONFIG_DEFENSIVE, 1 as c_int), (ffi::DBCONFIG_TRUSTED_SCHEMA, 0)] {
                let code = ffi::sqlite3_db_config(self.raw, op, on, none);
                if code != ffi::OK {
                    return Err(self.error(code));
                }
            }
        }
        self.exec("PRAGMA foreign_keys=ON")
    }

    fn error(&self, code: c_int) -> Error {
        // SAFETY: a live connection; the message is SQLite's own
        // NUL-terminated text, copied at once.
        let message = unsafe { CStr::from_ptr(ffi::sqlite3_errmsg(self.raw)) }.to_string_lossy().into_owned();
        Error { code, message }
    }

    /// Runs SQL that gives no rows: one statement or several, as a schema
    /// is. Never with anything from outside the program in it.
    pub fn exec(&self, sql: &str) -> Result<()> {
        let sql = CString::new(sql).map_err(|_| Error::ours("SQL with a zero byte in it"))?;
        // SAFETY: a live connection and NUL-terminated SQL; no callback, and
        // no place for a message (it is read from the connection).
        let code = unsafe {
            ffi::sqlite3_exec(self.raw, sql.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut())
        };
        if code == ffi::OK { Ok(()) } else { Err(self.error(code)) }
    }

    /// One statement, ready for its values.
    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        let len = c_int::try_from(sql.len()).map_err(|_| Error::ours("SQL too long"))?;
        let mut raw = std::ptr::null_mut();
        let mut tail = std::ptr::null();
        // SAFETY: a live connection; the SQL's bytes with their length (it
        // need not end in NUL then); places for the statement and for where
        // SQLite stopped reading, which lies inside `sql`.
        let code = unsafe { ffi::sqlite3_prepare_v2(self.raw, sql.as_ptr().cast(), len, &mut raw, &mut tail) };
        if code != ffi::OK {
            return Err(self.error(code));
        }
        // Owned from here, so that every way out below finalizes it.
        let mut statement = Statement {
            raw,
            db: self,
            columns: 0,
            on_row: false,
            bound: false,
            params: 0,
            done: false,
            _not_send: PhantomData,
        };
        if raw.is_null() {
            return Err(Error::ours("no statement in the SQL"));
        }
        let read = tail as usize - sql.as_ptr() as usize;
        if !sql.as_bytes().get(read..).unwrap_or_default().iter().all(|b| b.is_ascii_whitespace() || *b == b';') {
            return Err(Error::ours("more than one statement in the SQL"));
        }
        // SAFETY (both): a live statement.
        statement.columns = unsafe { ffi::sqlite3_column_count(raw) };
        statement.params = unsafe { ffi::sqlite3_bind_parameter_count(raw) };
        Ok(statement)
    }

    /// A statement run once with these values, for a change that gives no
    /// rows: how many rows were changed while it ran. That is its own, and
    /// with them those of triggers it set off and of rows a reference took
    /// along; a statement that changes no rows (CREATE TABLE) gives 0.
    pub fn run(&self, sql: &str, values: &[Value]) -> Result<usize> {
        let mut s = self.prepare(sql)?;
        s.bind(values)?;
        // SAFETY (both): a live connection.
        let before = unsafe { ffi::sqlite3_total_changes(self.raw) };
        while s.step()? {}
        let after = unsafe { ffi::sqlite3_total_changes(self.raw) };
        Ok(after.wrapping_sub(before).max(0) as usize)
    }

    /// The first column of the first row, as a number: None when there is
    /// no row or it is null.
    pub fn one_int(&self, sql: &str, values: &[Value]) -> Result<Option<i64>> {
        let mut s = self.prepare(sql)?;
        s.bind(values)?;
        Ok(if s.step()? { s.int(0) } else { None })
    }

    fn one_text(&self, sql: &str) -> Result<String> {
        let mut s = self.prepare(sql)?;
        Ok(if s.step()? { s.text(0).unwrap_or_default() } else { String::new() })
    }

    /// Another wait for a connection that is writing than five seconds.
    pub fn wait_for(&self, wait: std::time::Duration) {
        let ms = c_int::try_from(wait.as_millis()).unwrap_or(c_int::MAX);
        // SAFETY: a live connection and a plain number.
        unsafe { ffi::sqlite3_busy_timeout(self.raw, ms) };
    }

    /// The row number of the last row this connection put in.
    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: a live connection.
        unsafe { ffi::sqlite3_last_insert_rowid(self.raw) }
    }

    /// Rows changed by the last INSERT, UPDATE or DELETE that ran: not reset
    /// by a statement of another kind after it ([`Db::run`] gives a
    /// statement's own count).
    pub fn changes(&self) -> usize {
        // SAFETY: a live connection.
        unsafe { ffi::sqlite3_changes(self.raw) }.max(0) as usize
    }

    /// Whether a transaction is open on this connection.
    pub fn in_transaction(&self) -> bool {
        // SAFETY: a live connection.
        unsafe { ffi::sqlite3_get_autocommit(self.raw) == 0 }
    }

    /// Everything `work` does, or none of it. The write lock is taken at
    /// the start, so nothing read inside can be changed under it by another
    /// connection. An error from `work`, or a panic in it, takes back what
    /// it did; so does a commit that fails. `&mut`: one at a time on a
    /// connection.
    pub fn transaction<T, E: From<Error>>(
        &mut self,
        work: impl FnOnce(&Db) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.exec("BEGIN IMMEDIATE")?;
        /// Takes the transaction back unless it was finished.
        struct Open<'a>(&'a Db);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                if self.0.in_transaction() {
                    let _ = self.0.exec("ROLLBACK");
                }
            }
        }
        let open = Open(self);
        let out = work(open.0)?;
        open.0.exec("COMMIT")?;
        Ok(out)
    }

    /// Whether the database's pages hold together ("ok" from SQLite's own
    /// quick check): asked after an unclean end, before anything is trusted.
    pub fn is_whole(&self) -> Result<bool> {
        match self.one_text("PRAGMA quick_check(1)") {
            Ok(answer) => Ok(answer == "ok"),
            Err(e) if e.is_damaged() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Moves the log's contents into the database file and empties the log,
    /// at a clean end. While another connection is reading or writing it
    /// cannot be done, and that is an error ([`Error::is_busy`]): the log
    /// then still holds what the file lacks.
    ///
    /// Not a way to make the files safe to copy: use [`Db::copy_to`]. A
    /// program that copies a database it has open, by hand, also drops
    /// SQLite's locks on it when its own copy of the file is closed.
    pub fn fold_log(&self) -> Result<()> {
        // The answer is a row (busy, pages in the log, pages moved), not an
        // error, when it could not be done.
        let mut s = self.prepare("PRAGMA wal_checkpoint(TRUNCATE)")?;
        if s.step()? && s.int(0) != Some(0) {
            return Err(Error { code: 5, message: "the log could not be folded in: the database is in use".into() });
        }
        Ok(())
    }

    /// A whole, sound copy of the database as it is now, in a new file for
    /// its owner alone: for a backup. Made by SQLite itself, so it is right
    /// while this and other connections go on working; nothing may be at
    /// `to` yet. Not inside a transaction.
    pub fn copy_to(&self, to: &Path) -> Result<()> {
        let to = resolved(to)?;
        // Asked first: nothing is made for a name that cannot be used.
        let name = to.to_str().ok_or_else(|| Error::ours("a file name that is not text"))?;
        // Made here and empty, which SQLite takes: it would make it by the
        // process's umask. Anything already there is an error.
        let io = |e: std::io::Error| Error { code: 14, message: format!("{}: {e}", to.display()) };
        let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&to).map_err(io)?;
        // On the disk before it is called a backup, the file and its name:
        // whatever SQLite itself flushes of a copy, this does not rest on it.
        let done = self.run("VACUUM INTO ?", &[name.into()]).map(drop).and_then(|()| {
            file.sync_all().map_err(io)?;
            let folder = to.parent().unwrap_or(Path::new("/"));
            std::fs::File::open(folder).and_then(|f| f.sync_all()).map_err(io)
        });
        if done.is_err() {
            let _ = std::fs::remove_file(&to);
        }
        done
    }
}

/// Whether the system's SQLite was built with full-text search (FTS5).
pub fn has_full_text_search() -> bool {
    // SAFETY: a NUL-terminated name.
    unsafe { ffi::sqlite3_compileoption_used(c"ENABLE_FTS5".as_ptr()) != 0 }
}

/// The system's SQLite: 3055000 for 3.55.0.
pub fn version() -> i32 {
    // SAFETY: takes nothing.
    unsafe { ffi::sqlite3_libversion_number() }
}

/// One statement of a connection: bound, stepped row by row, and used again.
pub struct Statement<'db> {
    raw: *mut ffi::Stmt,
    db: &'db Db,
    columns: c_int,
    /// The last step gave a row, which the column readers may read.
    on_row: bool,
    /// How many question marks it has.
    params: c_int,
    /// Every one of them has its value.
    bound: bool,
    /// It ran to its end, or to an error, since its values were bound.
    done: bool,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: a statement from sqlite3_prepare_v2 (or null, which
        // finalize takes), finalized once.
        unsafe { ffi::sqlite3_finalize(self.raw) };
    }
}

impl<'db> Statement<'db> {
    /// Made ready to run again, with these values at its question marks, in
    /// order: as many as it has.
    pub fn bind(&mut self, values: &[Value]) -> Result<()> {
        self.on_row = false;
        // Until every value is in: one that failed halfway is not stepped
        // with nulls where the rest should be.
        self.bound = false;
        // SAFETY (the block): a live statement; each bind is given a place
        // from 1 to the count checked here, and its data with its length,
        // which SQLite copies before the call returns (TRANSIENT).
        unsafe {
            ffi::sqlite3_reset(self.raw);
            ffi::sqlite3_clear_bindings(self.raw);
            if self.params as usize != values.len() {
                return Err(Error::ours("not as many values as the statement has question marks"));
            }
            for (i, v) in values.iter().enumerate() {
                let at = i as c_int + 1;
                let code = match *v {
                    Value::Null => ffi::sqlite3_bind_null(self.raw, at),
                    Value::Int(n) => ffi::sqlite3_bind_int64(self.raw, at, n),
                    Value::Real(x) => ffi::sqlite3_bind_double(self.raw, at, x),
                    Value::Text(t) => ffi::sqlite3_bind_text64(
                        self.raw,
                        at,
                        t.as_ptr().cast(),
                        t.len() as u64,
                        ffi::TRANSIENT,
                        ffi::UTF8,
                    ),
                    // An empty slice's pointer is not null, so SQLite takes
                    // it as an empty blob and not as a null.
                    Value::Blob(b) => {
                        ffi::sqlite3_bind_blob64(self.raw, at, b.as_ptr().cast(), b.len() as u64, ffi::TRANSIENT)
                    }
                };
                if code != ffi::OK {
                    return Err(self.db.error(code));
                }
            }
        }
        self.bound = true;
        self.done = false;
        Ok(())
    }

    /// The next row: true when there is one to read, false at the end. A
    /// statement that changes things is done when this says false. After
    /// the end, or an error, it says false until [`Statement::bind`] makes
    /// it ready again: SQLite itself would run the statement once more. One
    /// with question marks is an error to step before its values are bound.
    pub fn step(&mut self) -> Result<bool> {
        if self.params > 0 && !self.bound {
            self.on_row = false;
            return Err(Error::ours("a statement stepped before its values were bound"));
        }
        if self.done {
            return Ok(false);
        }
        // SAFETY: a live statement.
        let code = unsafe { ffi::sqlite3_step(self.raw) };
        self.on_row = code == ffi::ROW;
        if code == ffi::ROW {
            return Ok(true);
        }
        let ended = if code == ffi::DONE { Ok(false) } else { Err(self.db.error(code)) };
        self.done = true;
        // SAFETY: a live statement; reset so that it holds no lock on.
        unsafe { ffi::sqlite3_reset(self.raw) };
        ended
    }

    /// The kind of value in a column of the current row; None when there is
    /// no row, no such column, or a null.
    fn kind(&self, column: usize) -> Option<c_int> {
        if !self.on_row || column >= self.columns as usize {
            return None;
        }
        // SAFETY: a live statement on a row, and a column it has.
        let kind = unsafe { ffi::sqlite3_column_type(self.raw, column as c_int) };
        (kind != ffi::NULL).then_some(kind)
    }

    /// A column of the current row as a number. None for a null, and where
    /// there is no row or no such column.
    pub fn int(&self, column: usize) -> Option<i64> {
        self.kind(column)?;
        // SAFETY: checked by kind(): a live statement on a row, a column it has.
        Some(unsafe { ffi::sqlite3_column_int64(self.raw, column as c_int) })
    }

    pub fn real(&self, column: usize) -> Option<f64> {
        self.kind(column)?;
        // SAFETY: as in int().
        Some(unsafe { ffi::sqlite3_column_double(self.raw, column as c_int) })
    }

    /// A column's bytes, as they are kept.
    pub fn blob(&self, column: usize) -> Option<Vec<u8>> {
        let kind = self.kind(column)?;
        // A number asked for as bytes or text: written out here, so that
        // SQLite converts nothing in place.
        match kind {
            ffi::INTEGER => return self.int(column).map(|n| n.to_string().into_bytes()),
            ffi::FLOAT => return self.real(column).map(|x| x.to_string().into_bytes()),
            _ => {}
        }
        // SAFETY: checked by kind(). The pointer is asked for before the
        // length, as SQLite wants, with no conversion between (the column
        // is a blob or a text, read as bytes); it stays good until the next
        // step, reset or finalize, and is copied at once. Null means empty.
        unsafe {
            let data = ffi::sqlite3_column_blob(self.raw, column as c_int);
            let len = ffi::sqlite3_column_bytes(self.raw, column as c_int).max(0) as usize;
            if data.is_null() || len == 0 {
                return Some(Vec::new());
            }
            Some(std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec())
        }
    }

    /// A column as text; bytes that are not UTF-8 are shown as such.
    pub fn text(&self, column: usize) -> Option<String> {
        self.blob(column)
            .map(|b| String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }

    /// Whether the last step gave a row.
    pub fn has_row(&self) -> bool {
        self.on_row
    }
}

#[cfg(test)]
mod tests;
