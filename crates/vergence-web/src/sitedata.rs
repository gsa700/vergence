//! Cookies and site data (Protection milestone 1, step 6): what WebKit keeps
//! for each site in the default network session, read and removed by site,
//! and its tracking prevention turned on with Protection.
//!
//! WebKit names each site's data by its registrable domain (`example.co.uk`
//! for `www.example.co.uk`), so a site's data is found without a public
//! suffix list of our own: whatever WebKit groups under a name is that
//! site's. What to forget, and when, is decided in protection.rs; this
//! module only reads and removes.
//!
//! Every call here runs on the thread that runs GLib's main loop, and the
//! answers come back on it.

use std::ffi::CStr;

use crate::ffi::{self, GList, GPointer};
use crate::platform::lib;

/// One site's data as WebKit holds it (a reference of ours).
pub struct Record {
    data: GPointer,
    /// The registrable domain WebKit names it by.
    pub name: String,
}

impl Drop for Record {
    fn drop(&mut self) {
        // SAFETY: the reference fetch_finish gave us, dropped once.
        unsafe { (lib().webkit_website_data_unref)(self.data) }
    }
}

fn website_data_manager() -> GPointer {
    let lib = lib();
    // SAFETY: the default session lives as long as the process; its manager with it.
    unsafe {
        let session = (lib.webkit_network_session_get_default)();
        if session.is_null() { session } else { (lib.webkit_network_session_get_website_data_manager)(session) }
    }
}

/// Cookies kept on disk, in `path` (SQLite, the person's own): without it
/// WebKit holds them in memory only, and every sign-in was gone when the
/// service ended; Keep, Until Quit and Forget then decide what goes and when.
pub fn keep_cookies(path: &std::path::Path) {
    let Ok(p) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else { return };
    let lib = lib();
    // SAFETY: the default session and its cookie manager, alive for the
    // process; WebKit copies the path. SQLite storage is 1.
    unsafe {
        let session = (lib.webkit_network_session_get_default)();
        if session.is_null() {
            return;
        }
        let cookies = (lib.webkit_network_session_get_cookie_manager)(session);
        if !cookies.is_null() {
            (lib.webkit_cookie_manager_set_persistent_storage)(cookies, p.as_ptr(), 1);
        }
    }
}

/// Third-party cookies refused always (WebKit's own default, said so it stays
/// so); tracking prevention (WebKit's ITP) on while Protection is.
pub fn set_tracking_prevention(on: bool) {
    let lib = lib();
    // SAFETY: the default session and its cookie manager, alive for the process.
    unsafe {
        let session = (lib.webkit_network_session_get_default)();
        if session.is_null() {
            return;
        }
        (lib.webkit_network_session_set_itp_enabled)(session, on as ffi::Gboolean);
        let cookies = (lib.webkit_network_session_get_cookie_manager)(session);
        if !cookies.is_null() {
            (lib.webkit_cookie_manager_set_accept_policy)(cookies, ffi::COOKIE_POLICY_NO_THIRD_PARTY);
        }
    }
}

type Fetched = Box<dyn FnOnce(Vec<Record>)>;

unsafe extern "C" fn fetched(source: GPointer, result: GPointer, data: GPointer) {
    // SAFETY: the box fetch made, given back once.
    let done = unsafe { Box::from_raw(data as *mut Fetched) };
    let lib = lib();
    let mut error = std::ptr::null_mut();
    let mut records = Vec::new();
    // SAFETY: the manager and result WebKit passes; the list is ours (its
    // items each hold a reference we keep in a Record), freed after.
    unsafe {
        let list = (lib.webkit_website_data_manager_fetch_finish)(source, result, &mut error);
        if list.is_null() && !error.is_null() {
            eprintln!("vergence-web: site data could not be read: {}", lib.take_error(error));
        }
        let mut item = list;
        while !item.is_null() {
            let data = (*item).data;
            if !data.is_null() {
                let name = (lib.webkit_website_data_get_name)(data);
                let name =
                    if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() };
                records.push(Record { data, name });
            }
            item = (*item).next;
        }
        if !list.is_null() {
            (lib.g_list_free)(list);
        }
    }
    done(records);
}

/// Every site's data of every kind, handed to `done` later, from GLib's
/// main loop (none if it cannot be read; never called without a session).
pub fn fetch(done: impl FnOnce(Vec<Record>) + 'static) {
    let manager = website_data_manager();
    // No session: nothing kept, so nothing to hand over (and never called
    // back from inside the caller, which may hold the service).
    if manager.is_null() {
        return;
    }
    let data = Box::into_raw(Box::new(Box::new(done) as Fetched)) as GPointer;
    // SAFETY: the manager, no cancellable; the box is the callback's.
    unsafe {
        (lib().webkit_website_data_manager_fetch)(manager, ffi::WEBSITE_DATA_ALL, std::ptr::null_mut(), fetched, data)
    }
}

/// What a removal holds until WebKit is done: the records (their references)
/// and the list made of them.
struct Removing {
    records: Vec<Record>,
    list: *mut GList,
}

unsafe extern "C" fn removed(source: GPointer, result: GPointer, data: GPointer) {
    // SAFETY: the box remove made, given back once.
    let r = unsafe { Box::from_raw(data as *mut Removing) };
    let lib = lib();
    let mut error = std::ptr::null_mut();
    // SAFETY: the manager and result WebKit passes; the list is ours to free
    // (its items are the records', dropped after).
    unsafe {
        if (lib.webkit_website_data_manager_remove_finish)(source, result, &mut error) == 0 && !error.is_null() {
            eprintln!("vergence-web: site data could not be removed: {}", lib.take_error(error));
        }
        (lib.g_list_free)(r.list);
    }
    let names: Vec<&str> = r.records.iter().map(|x| x.name.as_str()).collect();
    crate::debug(&format!("forgot the data of {}", names.join(", ")));
}

/// Every kind of data of these sites removed.
pub fn remove(records: Vec<Record>) {
    let manager = website_data_manager();
    if manager.is_null() || records.is_empty() {
        return;
    }
    let lib = lib();
    let mut list: *mut GList = std::ptr::null_mut();
    for r in &records {
        // SAFETY: prepending to a list of our own; the data stays referenced by its record.
        list = unsafe { (lib.g_list_prepend)(list, r.data) };
    }
    let data = Box::into_raw(Box::new(Removing { records, list })) as GPointer;
    // SAFETY: the manager, the list (alive until removed frees it), no cancellable.
    unsafe {
        (lib.webkit_website_data_manager_remove)(
            manager,
            ffi::WEBSITE_DATA_ALL,
            list,
            std::ptr::null_mut(),
            removed,
            data,
        )
    }
}
