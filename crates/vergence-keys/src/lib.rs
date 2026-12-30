//! The store of saved passwords: the file, and the cryptography that seals it.
//!
//! - [`crypto`]: the few libsodium calls used, and [`Locked`] memory. Nothing
//!   else calls libsodium.
//! - `header`, `body`: the file's bytes, read as hostile input.
//! - [`recovery`]: the recovery key as it stands on paper.
//! - `disk`: the files, replaced so that a whole store is there at every moment.
//! - [`store`]: a store made, opened, changed and saved.
//! - [`rules`]: when the open store may be used.
//! - [`requests`]: what waits for the person's yes.
//! - [`sheet`]: every entry as a plain file for other programs.
//!
//! The file opens with the login password **and** a key the machine keeps, or
//! with the recovery key alone. A copied file by itself therefore tests no guess
//! at the password.

mod body;
pub mod crypto;
mod disk;
mod header;
pub mod recovery;
pub mod requests;
pub mod rules;
pub mod sheet;
pub mod store;

#[cfg(test)]
mod against_openssl;

pub use body::{Entry, Field, Id, kind, tag};
pub use crypto::{Key, Locked};
pub use disk::{Dir, Waits, look};
pub use header::Hardening;
pub use recovery::RecoveryKey;
pub use store::{Added, Blank, Fresh, Older, Paper, Save, Store, Unlock};

/// Why something could not be done. The words for the person are the caller's.
#[derive(Debug)]
pub enum Error {
    /// libsodium did not start, or gave a wrong answer to a known question.
    Library(&'static str),
    /// Memory for a key could not be kept out of swap.
    NotLocked,
    /// Not enough memory (hardening takes a lot of it).
    NoMemory,
    /// The wrong password, or a changed file: the two cannot be told apart.
    WrongPassword,
    /// The store was made with another machine's key; the recovery key opens it.
    OtherMachine,
    /// Not this store's recovery key, or a changed file.
    WrongRecoveryKey,
    /// What was typed is not a recovery key (a letter wrong, too short).
    Mistyped,
    /// The file is damaged.
    Damaged(&'static str),
    /// Made by a newer version.
    TooNew,
    /// There is no store.
    Missing,
    /// There is no store, but an older version of one: never start a new one over it.
    OnlyOlder,
    /// There is a store already.
    Exists,
    /// Another program has the store open.
    Busy,
    /// More than the format holds.
    TooBig(&'static str),
    /// Holds something this version must understand and does not: reading only.
    ReadOnly,
    /// An older version was opened and has not taken the store's place yet:
    /// save first.
    NotSaved,
    /// The file or its folder is not the person's alone.
    NotPrivate(&'static str),
    /// The disk does not answer, and nothing was changed on it.
    Hangs,
    /// It does not answer, and what was being written is there or is not.
    NotKnown,
    Io(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Library(what) => write!(f, "libsodium cannot be trusted here: {what}"),
            Error::NotLocked => f.write_str("memory for a key could not be locked"),
            Error::NoMemory => f.write_str("not enough memory"),
            Error::WrongPassword => f.write_str("wrong password, or the file was changed"),
            Error::OtherMachine => f.write_str("made with another machine's key"),
            Error::WrongRecoveryKey => f.write_str("not this store's recovery key, or the file was changed"),
            Error::Mistyped => f.write_str("not a recovery key"),
            Error::Damaged(what) => write!(f, "the file is damaged: {what}"),
            Error::TooNew => f.write_str("made by a newer version"),
            Error::Missing => f.write_str("there is no store"),
            Error::OnlyOlder => f.write_str("the store is missing, an older version is there"),
            Error::Exists => f.write_str("there is a store already"),
            Error::Busy => f.write_str("the store is open elsewhere"),
            Error::TooBig(what) => write!(f, "too big: {what}"),
            Error::ReadOnly => f.write_str("this version can only read the store"),
            Error::NotSaved => f.write_str("the older version has to be saved first"),
            Error::NotPrivate(what) => write!(f, "not private: {what}"),
            Error::Hangs => f.write_str("the disk does not answer"),
            Error::NotKnown => f.write_str("the disk does not answer: what was being written may be there"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}
