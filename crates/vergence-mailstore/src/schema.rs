//! The account database's tables, and how an older one is brought up to
//! date: one step per version, each whole or not at all.

use vergence_sqlite::Db;

use crate::{Error, Result};

/// Each step takes the database from the version of its place in the list
/// to the next. A step once released is never changed: a later one mends it.
const STEPS: [&str; 1] = [
    // 1: folders, and messages with what a list shows of them.
    "CREATE TABLE folder (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        delimiter TEXT NOT NULL DEFAULT '',
        role INTEGER NOT NULL DEFAULT 0,
        uidvalidity INTEGER,
        uidnext INTEGER,
        highestmodseq INTEGER
    );
    -- AUTOINCREMENT: a row's number is a message's lasting reference, and
    -- is never given to another message after this one is removed.
    CREATE TABLE message (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        folder INTEGER NOT NULL REFERENCES folder (id),
        uid INTEGER,
        file TEXT UNIQUE,
        -- 0 here, 1 awaited, 2 missing, 3 damaged: lib.rs's State.
        state INTEGER NOT NULL DEFAULT 1,
        size INTEGER NOT NULL DEFAULT 0,
        sha256 BLOB,
        internal_date INTEGER NOT NULL DEFAULT 0,
        flags INTEGER NOT NULL DEFAULT 0,
        keywords TEXT NOT NULL DEFAULT '',
        readable INTEGER NOT NULL DEFAULT 1,
        from_name TEXT NOT NULL DEFAULT '',
        from_address TEXT NOT NULL DEFAULT '',
        recipients TEXT NOT NULL DEFAULT '',
        subject TEXT NOT NULL DEFAULT '',
        date INTEGER,
        message_id TEXT,
        in_reply_to TEXT NOT NULL DEFAULT '',
        refs TEXT NOT NULL DEFAULT '',
        preview TEXT NOT NULL DEFAULT '',
        attachments INTEGER NOT NULL DEFAULT 0
    );
    CREATE UNIQUE INDEX message_number ON message (folder, uid) WHERE uid IS NOT NULL;
    CREATE INDEX message_list ON message (folder, internal_date DESC, id DESC);
    CREATE INDEX message_by_its_id ON message (message_id) WHERE message_id IS NOT NULL;",
];

/// The database at the newest version, whatever it was (a new one is at 0).
pub(crate) fn bring_up_to_date(db: &mut Db) -> Result<()> {
    // SQLite's own number for the application's schema, kept in the file's
    // header: there before any table is.
    let at = db.one_int("PRAGMA user_version", &[])?.unwrap_or(0);
    if at < 0 || at as usize > STEPS.len() {
        return Err(Error::Newer);
    }
    for (i, step) in STEPS.iter().enumerate().skip(at as usize) {
        db.transaction(|db| -> Result<()> {
            db.exec(step)?;
            // A number written into the SQL: it is ours, and PRAGMA takes
            // no bound value.
            db.exec(&format!("PRAGMA user_version = {}", i + 1))?;
            Ok(())
        })?;
    }
    Ok(())
}
