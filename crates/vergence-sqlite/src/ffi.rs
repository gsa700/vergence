//! The SQLite calls used, declared by hand (no bindings crate). Signatures
//! from sqlite3.h, version 3.31 and later (lib.rs refuses an older one); the library is the system's.

use std::ffi::{c_char, c_double, c_int, c_void};

#[repr(C)]
pub struct Sqlite3 {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Stmt {
    _private: [u8; 0],
}

pub const OK: c_int = 0;
pub const ROW: c_int = 100;
pub const DONE: c_int = 101;

pub const OPEN_READONLY: c_int = 0x1;
pub const OPEN_READWRITE: c_int = 0x2;
pub const OPEN_CREATE: c_int = 0x4;
pub const OPEN_MEMORY: c_int = 0x80;
/// Calls on one connection from several threads wait for each other.
pub const OPEN_FULLMUTEX: c_int = 0x10000;
/// The file is not opened through a link. From 3.31; an older library
/// would take the flag and do nothing.
pub const OPEN_NOFOLLOW: c_int = 0x0100_0000;

pub const INTEGER: c_int = 1;
pub const FLOAT: c_int = 2;
pub const NULL: c_int = 5;

/// sqlite3_db_config: no change to the schema's own tables, no writing to
/// shadow tables, by SQL.
pub const DBCONFIG_DEFENSIVE: c_int = 1010;
/// sqlite3_db_config: what a schema names (views, triggers) is not trusted
/// with functions that reach outside the database.
pub const DBCONFIG_TRUSTED_SCHEMA: c_int = 1017;

/// "Copy this now": the value given to a bind may go away after the call.
/// sqlite3.h writes it as a function pointer of the value -1; a pointer and
/// an isize are passed the same way on every processor Vergence runs on.
pub const TRANSIENT: isize = -1;

#[link(name = "sqlite3")]
unsafe extern "C" {
    pub fn sqlite3_open_v2(name: *const c_char, db: *mut *mut Sqlite3, flags: c_int, vfs: *const c_char) -> c_int;
    pub fn sqlite3_close(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_extended_result_codes(db: *mut Sqlite3, on: c_int) -> c_int;
    pub fn sqlite3_busy_timeout(db: *mut Sqlite3, ms: c_int) -> c_int;
    pub fn sqlite3_db_config(db: *mut Sqlite3, op: c_int, ...) -> c_int;
    pub fn sqlite3_errmsg(db: *mut Sqlite3) -> *const c_char;
    pub fn sqlite3_exec(
        db: *mut Sqlite3,
        sql: *const c_char,
        callback: *const c_void,
        arg: *mut c_void,
        errmsg: *mut *mut c_char,
    ) -> c_int;
    pub fn sqlite3_last_insert_rowid(db: *mut Sqlite3) -> i64;
    pub fn sqlite3_changes(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_total_changes(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_threadsafe() -> c_int;
    pub fn sqlite3_get_autocommit(db: *mut Sqlite3) -> c_int;
    pub fn sqlite3_compileoption_used(name: *const c_char) -> c_int;
    pub fn sqlite3_libversion_number() -> c_int;

    pub fn sqlite3_prepare_v2(
        db: *mut Sqlite3,
        sql: *const c_char,
        bytes: c_int,
        stmt: *mut *mut Stmt,
        tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_finalize(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_step(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_reset(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_clear_bindings(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_bind_parameter_count(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_bind_null(stmt: *mut Stmt, at: c_int) -> c_int;
    pub fn sqlite3_bind_int64(stmt: *mut Stmt, at: c_int, value: i64) -> c_int;
    pub fn sqlite3_bind_double(stmt: *mut Stmt, at: c_int, value: c_double) -> c_int;
    pub fn sqlite3_bind_text64(
        stmt: *mut Stmt,
        at: c_int,
        text: *const c_char,
        bytes: u64,
        free: isize,
        enc: u8,
    ) -> c_int;
    pub fn sqlite3_bind_blob64(stmt: *mut Stmt, at: c_int, data: *const c_void, bytes: u64, free: isize) -> c_int;
    pub fn sqlite3_column_count(stmt: *mut Stmt) -> c_int;
    pub fn sqlite3_column_type(stmt: *mut Stmt, column: c_int) -> c_int;
    pub fn sqlite3_column_int64(stmt: *mut Stmt, column: c_int) -> i64;
    pub fn sqlite3_column_double(stmt: *mut Stmt, column: c_int) -> c_double;
    pub fn sqlite3_column_blob(stmt: *mut Stmt, column: c_int) -> *const c_void;
    pub fn sqlite3_column_bytes(stmt: *mut Stmt, column: c_int) -> c_int;
}

/// sqlite3_bind_text64's encoding: UTF-8.
pub const UTF8: u8 = 1;
