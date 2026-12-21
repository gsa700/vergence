//! Navigate's web process extension: Protection's address table
//! (vergence_filter::table) and its network rules (vergence_filter::rules,
//! carried in the table's file) consulted for every request a page makes,
//! the request canceled when they block it and the block told to the web
//! service (the shield's count, the empty boxes collapsed). The rules need
//! the request's type and party: its Sec-Fetch headers, which WebKit has
//! set by the time send-request runs.
//!
//! WebKit loads it into each page process from the directory vergence-web
//! names, with the policy as initialization data; the service sends the
//! policy again whenever it or the table changes. The policy is lines: the
//! table's path, "1" or "0" (Protection on or off), then the sites
//! Protection is off for, and, each after a "!", the hosts that are not
//! answering: a request to one of those is refused at once, Protection on
//! or not, so a page does not wait minutes for a connection nobody takes
//! (the service finds them, and forgets them after a while). The table is mapped read-only and shared by every
//! page process; a new one is written beside it and renamed over it, so a
//! process still reading the old one reads it whole.

#![allow(clippy::missing_safety_doc)]

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::os::fd::AsRawFd;

type GPointer = *mut c_void;
type Gboolean = c_int;

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

/// The message names, shared with vergence-web.
pub const POLICY: &str = "vergence-protection-policy";
pub const BLOCKED: &str = "vergence-protection-blocked";
pub const BLOCKED_PAGE: &str = "vergence-protection-blocked-page";
/// A request refused because its host is not answering (the policy's list):
/// the request's address.
pub const LEFT_OUT: &str = "vergence-host-left-out";
/// The page's document is parsed (what it still loads no longer holds it up).
pub const DOCUMENT_LOADED: &str = "vergence-document-loaded";

macro_rules! calls {
    ($($name:ident : $ty:ty;)*) => {
        /// The calls of WebKit and GLib used here, found in the page process.
        #[allow(non_snake_case)]
        struct Calls {
            $($name: $ty,)*
        }

        /// The calls, or None where the process lacks one.
        fn calls() -> Option<Calls> {
            Some(Calls {
                $($name: {
                    let n = concat!(stringify!($name), "\0");
                    // SAFETY: dlsym over the whole process (RTLD_DEFAULT, null) with a C string.
                    let p = unsafe { dlsym(std::ptr::null_mut(), n.as_ptr().cast()) };
                    if p.is_null() {
                        return None;
                    }
                    // SAFETY: the C function of that name, with the signature written
                    // here (from WebKit's and GLib's headers).
                    unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
                },)*
            })
        }
    };
}

calls! {
    g_signal_connect_data: unsafe extern "C" fn(GPointer, *const c_char, GPointer, GPointer, GPointer, c_uint) -> u64;
    g_variant_get_string: unsafe extern "C" fn(GPointer, *mut usize) -> *const c_char;
    webkit_uri_request_get_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_web_page_get_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_user_message_get_name: unsafe extern "C" fn(GPointer) -> *const c_char;
    g_variant_new_string: unsafe extern "C" fn(*const c_char) -> GPointer;
    g_variant_is_of_type: unsafe extern "C" fn(GPointer, *const c_char) -> Gboolean;
    webkit_web_page_send_message_to_view: unsafe extern "C" fn(GPointer, GPointer, GPointer, GPointer, GPointer);
    webkit_user_message_new: unsafe extern "C" fn(*const c_char, GPointer) -> GPointer;
    webkit_user_message_get_parameters: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_uri_request_get_http_headers: unsafe extern "C" fn(GPointer) -> GPointer;
    soup_message_headers_foreach: unsafe extern "C" fn(GPointer, GPointer, GPointer);
    soup_message_headers_get_one: unsafe extern "C" fn(GPointer, *const c_char) -> *const c_char;
}

/// The table, mapped.
struct Map {
    ptr: *mut c_void,
    len: usize,
    /// The file it was (device, inode, size, modified): mapped again when it changes.
    id: (u64, u64, u64, i64),
}

impl Map {
    fn open(path: &str) -> Option<Map> {
        use std::os::unix::fs::MetadataExt;
        let f = std::fs::File::open(path).ok()?;
        let m = f.metadata().ok()?;
        let len = m.len() as usize;
        if len == 0 {
            return None;
        }
        const PROT_READ: c_int = 1;
        const MAP_SHARED: c_int = 1;
        // SAFETY: a read-only shared mapping of a whole open file; the file is
        // only ever replaced (renamed over), never written in place.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_SHARED, f.as_raw_fd(), 0) };
        if ptr as isize == -1 {
            return None;
        }
        Some(Map { ptr, len, id: (m.dev(), m.ino(), m.size(), m.mtime()) })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: our mapping, alive while self is.
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: our mapping.
        unsafe { munmap(self.ptr, self.len) };
    }
}

/// Protection's policy as the service tells it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub table: String,
    pub on: bool,
    pub sites_off: Vec<String>,
    /// Hosts that are not answering: requests to them are refused.
    pub silent: Vec<String>,
}

impl Policy {
    pub fn parse(text: &str) -> Policy {
        let mut lines = text.lines();
        let (table, on) = (lines.next().unwrap_or("").to_string(), lines.next() == Some("1"));
        let (silent, sites_off): (Vec<&str>, Vec<&str>) =
            lines.filter(|l| !l.is_empty()).partition(|l| l.starts_with('!'));
        Policy {
            table,
            on,
            sites_off: sites_off.into_iter().map(str::to_ascii_lowercase).collect(),
            silent: silent.into_iter().map(|l| l[1..].to_ascii_lowercase()).filter(|h| !h.is_empty()).collect(),
        }
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("{}\n{}\n", self.table, if self.on { 1 } else { 0 });
        for site in &self.sites_off {
            s.push_str(site);
            s.push('\n');
        }
        for host in &self.silent {
            s.push('!');
            s.push_str(host);
            s.push('\n');
        }
        s
    }

    /// Whether the table is used on a page at `page` (as Settings::applies).
    pub fn applies(&self, page: &str) -> bool {
        if !self.on {
            return false;
        }
        let host = host_of(page);
        !self.sites_off.iter().any(|s| host == *s || host.ends_with(&format!(".{s}")))
    }

    /// Whether a request to `url` is refused because its host is not
    /// answering: that very host, not the ones under it.
    pub fn left_out(&self, url: &str) -> bool {
        if self.silent.is_empty() {
            return false;
        }
        let host = host_of(url);
        !host.is_empty() && self.silent.contains(&host)
    }
}

/// A URI's host, lowercase ("" for one with none).
fn host_of(uri: &str) -> String {
    let Some(i) = uri.find("://") else { return String::new() };
    let after = &uri[i + 3..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let a = &after[..end];
    let a = a.rsplit('@').next().unwrap_or(a);
    let h = if a.starts_with('[') { a.split(']').next().unwrap_or(a) } else { a.split(':').next().unwrap_or(a) };
    h.trim_end_matches('.').to_ascii_lowercase()
}

/// A line on stderr with VERGENCE_WEB_DEBUG=1 (as vergence-web's own).
fn debug(what: &str) {
    if std::env::var_os("VERGENCE_WEB_DEBUG").is_some_and(|v| v == "1") {
        eprintln!("vergence-web-extension {}: {what}", std::process::id());
    }
}

struct State {
    calls: Calls,
    policy: Policy,
    map: Option<Map>,
    /// The rules in the mapped table, made ready (again when it changes).
    rules: Option<vergence_filter::rules::Matcher>,
}

thread_local! {
    /// WebKit calls on its main thread only.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

impl State {
    fn set_policy(&mut self, text: &str) {
        self.policy = Policy::parse(text);
        self.reopen();
    }

    /// The table mapped again if the file is another now.
    fn reopen(&mut self) {
        use std::os::unix::fs::MetadataExt;
        let now = std::fs::metadata(&self.policy.table).ok().map(|m| (m.dev(), m.ino(), m.size(), m.mtime()));
        if now.is_none() {
            self.map = None;
            self.rules = None;
        } else if self.map.as_ref().map(|m| m.id) != now {
            self.map = Map::open(&self.policy.table);
            let started = std::time::Instant::now();
            self.rules = self.map.as_ref().and_then(|m| vergence_filter::table::View::new(m.bytes())).map(|v| {
                let list = vergence_filter::parse(v.rules_text());
                vergence_filter::rules::Matcher::build(&[&list])
            });
            debug(&format!(
                "rules {:?} (blocks, exceptions) ready in {} ms",
                self.rules.as_ref().map(|r| r.len()),
                started.elapsed().as_millis()
            ));
        }
        debug(&format!(
            "policy on={} sites off {}, table {} {}",
            self.policy.on,
            self.policy.sites_off.len(),
            self.policy.table,
            self.map.as_ref().map_or("not readable".to_string(), |m| format!("{} bytes", m.len))
        ));
    }
}

/// A C string as a str ("" for null or not UTF-8).
unsafe fn text<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: per the contract, a C string alive for 'a.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("")
}

/// A GVariant's string ("" if it holds none).
unsafe fn variant_text<'a>(c: &Calls, v: GPointer) -> &'a str {
    // SAFETY: a GVariant (or null), alive while the caller holds it.
    unsafe {
        if v.is_null() || (c.g_variant_is_of_type)(v, c"s".as_ptr()) == 0 {
            return "";
        }
        text((c.g_variant_get_string)(v, std::ptr::null_mut()))
    }
}

/// A lab hook: with VERGENCE_WEB_DEBUG_HEADERS=1, every request's headers
/// as send-request sees them, one REQHDR line each on stderr (how the
/// request's type was found to be there, Protection milestone 4).
fn headers_wanted() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var_os("VERGENCE_WEB_DEBUG_HEADERS").is_some_and(|v| v == "1"))
}

unsafe extern "C" fn one_header(name: *const c_char, value: *const c_char, out: GPointer) {
    // SAFETY: soup's name and value for this call; out is the String handed below.
    unsafe {
        let out = &mut *out.cast::<String>();
        out.push_str(&shown_header(&text(name), &text(value)));
    }
}

/// One header as the debug line shows it: what signs a person in (cookies,
/// credentials) is never printed, only its length, so a log kept or shared
/// gives no one their session.
fn shown_header(name: &str, value: &str) -> String {
    const SECRET: [&str; 3] = ["cookie", "authorization", "proxy-authorization"];
    if SECRET.iter().any(|s| name.eq_ignore_ascii_case(s)) {
        format!("\t{name}=(left out, {} bytes)", value.len())
    } else {
        format!("\t{name}={value}")
    }
}

unsafe fn dump_headers(c: &Calls, page: GPointer, request: GPointer) {
    // SAFETY: WebKit's page and request, alive for this call.
    unsafe {
        let url = text((c.webkit_uri_request_get_uri)(request));
        let page_uri = text((c.webkit_web_page_get_uri)(page));
        let h = (c.webkit_uri_request_get_http_headers)(request);
        let mut out = String::new();
        if h.is_null() {
            out.push_str("\t(no headers)");
        } else {
            (c.soup_message_headers_foreach)(h, one_header as *const () as GPointer, (&mut out as *mut String).cast());
        }
        eprintln!("REQHDR {url}\tpage={page_uri}{out}");
    }
}

/// A request's Sec-Fetch-Dest, Sec-Fetch-Mode and Sec-Fetch-Site ("" for
/// one it lacks).
unsafe fn fetch_headers<'a>(c: &Calls, request: GPointer) -> (&'a str, &'a str, &'a str) {
    // SAFETY: WebKit's request, alive for the caller's call; soup's header
    // values live as long as the request's headers.
    unsafe {
        let h = (c.webkit_uri_request_get_http_headers)(request);
        if h.is_null() {
            return ("", "", "");
        }
        let get = |name: &CStr| text((c.soup_message_headers_get_one)(h, name.as_ptr()));
        (get(c"Sec-Fetch-Dest"), get(c"Sec-Fetch-Mode"), get(c"Sec-Fetch-Site"))
    }
}

unsafe extern "C" fn on_send_request(page: GPointer, request: GPointer, _redirect: GPointer, _: GPointer) -> Gboolean {
    STATE.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else { return 0 };
        if headers_wanted() {
            // SAFETY: as below.
            unsafe { dump_headers(&s.calls, page, request) };
        }
        // SAFETY: WebKit's page and request, alive for this call.
        let (url, page_uri, (dest, mode, site)) = unsafe {
            (
                text((s.calls.webkit_uri_request_get_uri)(request)),
                text((s.calls.webkit_web_page_get_uri)(page)),
                fetch_headers(&s.calls, request),
            )
        };
        let kind = vergence_filter::rules::request_type(dest, mode);
        // A page's own load is judged on its own site (the page's address
        // may still be the one it leaves).
        let own = kind == Some(vergence_filter::Types::DOCUMENT);
        // A host that is not answering: what a page takes from it is
        // refused at once. A page of its own is still tried: the person
        // asked for it, and is told in the ordinary way if it cannot load.
        if !own && s.policy.left_out(url) {
            debug(&format!("left out {url} (its host is not answering)"));
            // SAFETY: WebKit's page, alive for this call.
            unsafe { tell_view(&s.calls, page, LEFT_OUT, url) };
            return 1;
        }
        let Some(map) = &s.map else { return 0 };
        let page_uri = if own { url } else { page_uri };
        if !s.policy.applies(page_uri) {
            return 0;
        }
        let Some(view) = vergence_filter::table::View::new(map.bytes()) else { return 0 };
        let blocked = view.blocks(url, page_uri)
            || s.rules.as_ref().is_some_and(|rules| {
                let req = vergence_filter::rules::Request {
                    url,
                    page: page_uri,
                    kind,
                    third_party: match site {
                        "cross-site" => Some(true),
                        "same-origin" | "same-site" => Some(false),
                        _ => None,
                    },
                };
                rules.blocks(&req, view.let_be(page_uri))
            });
        if !blocked {
            return 0;
        }
        debug(&format!("blocked {url}{}", if own { " (the page itself)" } else { "" }));
        // The page itself blocked: the service shows why in its place.
        // SAFETY: WebKit's page, alive for this call.
        unsafe { tell_view(&s.calls, page, if own { BLOCKED_PAGE } else { BLOCKED }, url) };
        1
    })
}

/// A message to the page's view in the service: its name and one string.
unsafe fn tell_view(c: &Calls, page: GPointer, name: &str, what: &str) {
    let (Ok(name), Ok(what)) = (CString::new(name), CString::new(what)) else { return };
    // SAFETY: a new message (its floating parameter taken by it, it
    // floating and taken by the send), to the page's view; no reply.
    unsafe {
        let m = (c.webkit_user_message_new)(name.as_ptr(), (c.g_variant_new_string)(what.as_ptr()));
        (c.webkit_web_page_send_message_to_view)(
            page,
            m,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
}

/// The page's document is parsed: told to the service, which no longer
/// takes the page for held up by what it still loads.
unsafe extern "C" fn on_document_loaded(page: GPointer, _: GPointer) {
    STATE.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else { return };
        // SAFETY: WebKit's page, alive for this call.
        unsafe {
            let uri = text((s.calls.webkit_web_page_get_uri)(page));
            tell_view(&s.calls, page, DOCUMENT_LOADED, uri);
        }
    });
}

unsafe extern "C" fn on_page_created(_ext: GPointer, page: GPointer, _: GPointer) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return };
        s.reopen();
        let name = c"send-request";
        // SAFETY: the page, alive while its handlers are; ours fits the signal
        // (page, request, redirected response, data) -> gboolean.
        unsafe {
            (s.calls.g_signal_connect_data)(
                page,
                name.as_ptr(),
                on_send_request as *const () as GPointer,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            );
            // (page, data), when the document is parsed.
            (s.calls.g_signal_connect_data)(
                page,
                c"document-loaded".as_ptr(),
                on_document_loaded as *const () as GPointer,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
    });
}

unsafe extern "C" fn on_message(_ext: GPointer, message: GPointer, _: GPointer) -> Gboolean {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return 0 };
        // SAFETY: WebKit's message, alive for this call.
        let (name, policy) = unsafe {
            let name = text((s.calls.webkit_user_message_get_name)(message));
            (name, variant_text(&s.calls, (s.calls.webkit_user_message_get_parameters)(message)).to_string())
        };
        if name != POLICY {
            return 0;
        }
        s.set_policy(&policy);
        1
    })
}

/// WebKit's entry: the extension made, with the service's policy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn webkit_web_process_extension_initialize_with_user_data(ext: GPointer, data: GPointer) {
    let Some(calls) = calls() else { return };
    // SAFETY: WebKit's initialization data (a string GVariant, or none).
    let policy = unsafe { variant_text(&calls, data) }.to_string();
    let connect = calls.g_signal_connect_data;
    let mut state = State { calls, policy: Policy::default(), map: None, rules: None };
    state.set_policy(&policy);
    STATE.with(|s| *s.borrow_mut() = Some(state));
    // SAFETY: the extension, alive for the process; handlers fitting
    // page-created (ext, page, data) and user-message-received (ext, message, data) -> gboolean.
    unsafe {
        connect(
            ext,
            c"page-created".as_ptr(),
            on_page_created as *const () as GPointer,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        );
        connect(
            ext,
            c"user-message-received".as_ptr(),
            on_message as *const () as GPointer,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn debug_headers_leave_out_what_signs_in() {
        assert_eq!(super::shown_header("Accept", "text/html"), "\tAccept=text/html");
        assert_eq!(super::shown_header("Cookie", "sid=abc123"), "\tCookie=(left out, 10 bytes)");
        assert_eq!(super::shown_header("authorization", "Bearer x"), "\tauthorization=(left out, 8 bytes)");
        assert!(!super::shown_header("Proxy-Authorization", "Basic c2VjcmV0").contains("c2VjcmV0"));
    }

    use super::*;

    #[test]
    fn the_policy_round_trips_and_decides_by_the_pages_host() {
        let p = Policy { table: "/x/table".into(), on: true, sites_off: vec!["claude.ai".into()], silent: vec![] };
        assert_eq!(Policy::parse(&p.to_text()), p);
        assert!(p.applies("https://news.example/"));
        assert!(!p.applies("https://claude.ai/chat"));
        assert!(!p.applies("https://www.claude.ai:443/"));
        assert!(p.applies("https://notclaude.ai/"));
        assert!(!Policy { on: false, ..Policy::default() }.applies("https://news.example/"));
        assert_eq!(Policy::parse(""), Policy::default());
    }

    #[test]
    fn hosts_not_answering_are_left_out_whatever_protection_says() {
        let p = Policy {
            table: "/x/table".into(),
            on: false,
            sites_off: vec!["claude.ai".into()],
            silent: vec!["cdn.consent.example".into()],
        };
        assert_eq!(p.to_text(), "/x/table\n0\nclaude.ai\n!cdn.consent.example\n");
        assert_eq!(Policy::parse(&p.to_text()), p);
        assert!(p.left_out("https://cdn.consent.example/consent/a.js"));
        assert!(p.left_out("https://CDN.consent.example:443/a.js"));
        assert!(!p.left_out("https://consent.example/a.js"), "that very host, not the one above it");
        assert!(!p.left_out("https://x.cdn.consent.example/a.js"), "nor the ones under it");
        assert!(!p.left_out("about:blank") && !Policy::default().left_out("https://cdn.consent.example/"));
        // A line of only "!" names nobody.
        assert!(Policy::parse("/t\n1\n!\n").silent.is_empty());
    }
}
