//! What a page asks of the program and what it says (web milestone 2, step
//! 3): new windows, close, the right click, select lists, permissions, a
//! page's own dialogs, load failures, mixed content, find's matches and
//! downloads, from WebKit's signals; and what the program asks of a view
//! beyond loading: editing commands, find, the top inset under its glass,
//! how the page came.
//!
//! Each signal is turned into a [`Change`] at once (what it needs read while
//! WebKit's objects are alive) and handed over from GLib's idle time
//! (lib.rs). What waits for the program's answer (a select list, a
//! permission request, a dialog, a download's destination) is held by a
//! wrapper here that keeps WebKit's object alive and gives it a safe default
//! if dropped unanswered: the list closed, the permission denied, the dialog
//! dismissed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_uint};

use vergence_protocol::web::{DialogKind, EditCommand, SelectItem};

use crate::ffi::{self, GError, GPointer, Gboolean, WebKitRectangle};
use crate::platform::lib;
use crate::{Change, WebView, c_string, connect, push_change};

/// What a right click is on.
#[derive(Debug, Clone, Default)]
pub struct Hit {
    pub link: String,
    pub image: String,
    pub media: String,
    pub editable: bool,
    pub selection: bool,
    /// The frame clicked in (an iframe's page): its address and title, both
    /// empty for the page's own.
    pub frame: String,
    pub frame_title: String,
    /// The text selected where the click was (its frame's), if any.
    pub selected: String,
}

thread_local! {
    /// The frame each view's last right click was in, as its watcher told
    /// it just before WebKit's menu signal, and when.
    static FRAME_AT: std::cell::RefCell<std::collections::HashMap<usize, (String, String, std::time::Instant)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// The text selected at each view's last right click, as its watcher
    /// told it just before WebKit's menu signal, and when.
    static SELECTED_AT: std::cell::RefCell<std::collections::HashMap<usize, (String, std::time::Instant)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A select list the page opened, held until the program chooses.
pub struct OptionMenu {
    menu: GPointer,
    closed: bool,
}

impl OptionMenu {
    /// The line chosen (the page's own index), or none (-1): the list closes.
    pub fn choose(mut self, index: i32) {
        let lib = lib();
        // SAFETY: the menu we hold a reference to, not yet closed.
        unsafe {
            if index >= 0 && (index as c_uint) < (lib.webkit_option_menu_get_n_items)(self.menu) {
                (lib.webkit_option_menu_activate_item)(self.menu, index as c_uint);
            }
            (lib.webkit_option_menu_close)(self.menu);
        }
        self.closed = true;
    }
}

impl Drop for OptionMenu {
    fn drop(&mut self) {
        let lib = lib();
        // SAFETY: our reference, taken in on_option_menu.
        unsafe {
            if !self.closed {
                (lib.webkit_option_menu_close)(self.menu);
            }
            (lib.g_object_unref)(self.menu);
        }
    }
}

/// A permission the page asked for, held until the program answers; denied
/// if it never does.
pub struct Permission {
    request: GPointer,
    answered: bool,
}

impl Permission {
    pub fn answer(mut self, allow: bool) {
        let lib = lib();
        // SAFETY: the request we hold a reference to, not yet answered.
        unsafe {
            if allow {
                (lib.webkit_permission_request_allow)(self.request)
            } else {
                (lib.webkit_permission_request_deny)(self.request)
            }
        }
        self.answered = true;
    }
}

impl Drop for Permission {
    fn drop(&mut self) {
        let lib = lib();
        // SAFETY: our reference, taken in on_permission.
        unsafe {
            if !self.answered {
                (lib.webkit_permission_request_deny)(self.request);
            }
            (lib.g_object_unref)(self.request);
        }
    }
}

/// A page's own dialog, held until the program answers; dismissed (Cancel)
/// if it never does.
pub struct Dialog {
    dialog: GPointer,
    pub kind: DialogKind,
    pub message: String,
    /// A prompt's text to start from.
    pub text: String,
    answered: bool,
}

impl Dialog {
    pub fn answer(mut self, yes: bool, text: &str) {
        let lib = lib();
        // SAFETY: the dialog we hold a reference to, not yet closed.
        unsafe {
            match self.kind {
                DialogKind::Confirm | DialogKind::BeforeUnload => {
                    (lib.webkit_script_dialog_confirm_set_confirmed)(self.dialog, yes as Gboolean)
                }
                DialogKind::Prompt if yes => {
                    if let Ok(t) = CString::new(text) {
                        (lib.webkit_script_dialog_prompt_set_text)(self.dialog, t.as_ptr());
                    }
                }
                _ => {}
            }
            (lib.webkit_script_dialog_close)(self.dialog);
        }
        self.answered = true;
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        let lib = lib();
        // SAFETY: our reference, taken in on_script_dialog.
        unsafe {
            if !self.answered {
                (lib.webkit_script_dialog_close)(self.dialog);
            }
            (lib.webkit_script_dialog_unref)(self.dialog);
        }
    }
}

/// A download waiting for a destination, or running.
pub struct Download {
    download: GPointer,
    /// The name the site suggests.
    pub name: String,
    /// The address the program asked for it by ([`WebView::download`]), as
    /// asked, wherever it led, and its mark; None: the page's own doing.
    pub asked: Option<(String, u32)>,
}

/// A download we began ourselves, of no page's: WebKit asks where it goes
/// once the site answered ([`Change::Download`], under this number).
pub struct Fetch(GPointer);

impl Fetch {
    pub fn begin(uri: &str) -> Option<Fetch> {
        let u = CString::new(uri).ok()?;
        // SAFETY: the session every page has; WebKit copies the address; the
        // download handed back is ours to let go of.
        let d = unsafe {
            let session = (lib().webkit_network_session_get_default)();
            if session.is_null() {
                return None;
            }
            (lib().webkit_network_session_download_uri)(session, u.as_ptr())
        };
        (!d.is_null()).then_some(Fetch(d))
    }

    pub fn id(&self) -> usize {
        self.0 as usize
    }

    pub fn cancel(&self) {
        // SAFETY: the download we hold.
        unsafe { (lib().webkit_download_cancel)(self.0) }
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        // SAFETY: our reference, from the call that began it.
        unsafe { (lib().g_object_unref)(self.0) }
    }
}

impl Download {
    /// The number later changes name it by.
    pub fn id(&self) -> usize {
        self.download as usize
    }

    /// The view it came from ([`WebView::id`]), if any.
    pub fn view(&self) -> Option<usize> {
        // SAFETY: the download we hold.
        let v = unsafe { (lib().webkit_download_get_web_view)(self.download) };
        (!v.is_null()).then_some(v as usize)
    }

    pub fn uri(&self) -> String {
        let lib = lib();
        // SAFETY: the download's own request and string, read at once.
        unsafe {
            let r = (lib.webkit_download_get_request)(self.download);
            if r.is_null() { String::new() } else { c_string((lib.webkit_uri_request_get_uri)(r)) }
        }
    }

    /// How long the site says it is (0: it does not, or this WebKit has no way
    /// to ask).
    pub fn length(&self) -> u64 {
        let o = &lib().optional;
        let (Some(response), Some(length)) = (o.webkit_download_get_response, o.webkit_uri_response_get_content_length)
        else {
            return 0;
        };
        // SAFETY: the download we hold; its response is WebKit's, or null.
        unsafe {
            let r = response(self.download);
            if r.is_null() { 0 } else { length(r) }
        }
    }

    /// Saved at `path` (a full path): the download goes on.
    pub fn save(&self, path: &str) {
        let Ok(p) = CString::new(path) else { return self.cancel() };
        // SAFETY: the download we hold.
        unsafe { (lib().webkit_download_set_destination)(self.download, p.as_ptr()) }
    }

    pub fn cancel(&self) {
        // SAFETY: the download we hold.
        unsafe { (lib().webkit_download_cancel)(self.download) }
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        // SAFETY: our reference, taken in on_decide_destination.
        unsafe { (lib().g_object_unref)(self.download) };
    }
}

thread_local! {
    /// Why a download failed, kept for its `finished`.
    static DOWNLOAD_ERRORS: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
    /// The downloads the program asked for, not yet asked where they go, and
    /// the address and mark of each as asked.
    static ASKED_FOR: RefCell<HashMap<usize, (String, u32)>> = RefCell::new(HashMap::new());
}

/// `download` is the program's, asked for by `uri` with `mark`.
pub(crate) fn asked_for(download: GPointer, uri: &str, mark: u32) {
    ASKED_FOR.with(|a| a.borrow_mut().insert(download as usize, (uri.to_string(), mark)));
}

/// The GError's message, if it is not one of the failures that are not
/// failures: a load stopped for another, or turned into a download.
///
/// # Safety
/// `e` is null or a GError alive for this call.
unsafe fn real_error(e: *const GError) -> Option<String> {
    if e.is_null() {
        return Some(String::new());
    }
    let lib = lib();
    // SAFETY: per the contract; quark functions take nothing.
    unsafe {
        let (domain, code) = ((*e).domain, (*e).code);
        if (domain == (lib.webkit_network_error_quark)() && code == 302)
            || (domain == (lib.webkit_policy_error_quark)() && code == 102)
        {
            return None;
        }
        Some(c_string((*e).message))
    }
}

unsafe extern "C" fn on_create(web: GPointer, action: GPointer, _: GPointer) -> GPointer {
    let lib = lib();
    // SAFETY: the navigation action WebKit passes, alive for this call.
    let (uri, user) = unsafe {
        let r = (lib.webkit_navigation_action_get_request)(action);
        let uri = if r.is_null() { String::new() } else { c_string((lib.webkit_uri_request_get_uri)(r)) };
        (uri, (lib.webkit_navigation_action_is_user_gesture)(action) != 0)
    };
    // A pop-up Protection blocks ($popup): never asked of the program.
    // SAFETY: our view, alive for this call.
    let opener = unsafe { c_string((lib.webkit_web_view_get_uri)(web)) };
    if crate::protection::popup_blocked(&uri, &opener) {
        crate::debug(&format!("blocked the pop-up {uri}"));
        push_change(Change::Blocked(web as usize, String::new()));
        return std::ptr::null_mut();
    }
    push_change(Change::NewView(web as usize, uri, user));
    // No view made here: the program opens one of its own and loads the address.
    std::ptr::null_mut()
}

unsafe extern "C" fn on_close(web: GPointer, _: GPointer) {
    push_change(Change::CloseRequested(web as usize));
}

unsafe extern "C" fn on_context_menu(web: GPointer, _menu: GPointer, hit: GPointer, _: GPointer) -> Gboolean {
    let lib = lib();
    // SAFETY: the hit test result WebKit passes, alive for this call.
    let h = unsafe {
        if hit.is_null() {
            Hit::default()
        } else {
            let link = if (lib.webkit_hit_test_result_context_is_link)(hit) != 0 {
                c_string((lib.webkit_hit_test_result_get_link_uri)(hit))
            } else {
                String::new()
            };
            let image = if (lib.webkit_hit_test_result_context_is_image)(hit) != 0 {
                c_string((lib.webkit_hit_test_result_get_image_uri)(hit))
            } else {
                String::new()
            };
            let media = if (lib.webkit_hit_test_result_context_is_media)(hit) != 0 {
                c_string((lib.webkit_hit_test_result_get_media_uri)(hit))
            } else {
                String::new()
            };
            Hit {
                link,
                image,
                media,
                editable: (lib.webkit_hit_test_result_context_is_editable)(hit) != 0,
                selection: (lib.webkit_hit_test_result_context_is_selection)(hit) != 0,
                ..Hit::default()
            }
        }
    };
    // The frame the click was in, if its word came just now (a stale one
    // would name a frame the page has since dropped).
    let mut h = h;
    if let Some((frame, title, at)) = FRAME_AT.with(|f| f.borrow_mut().remove(&(web as usize)))
        && at.elapsed() < std::time::Duration::from_secs(2)
    {
        (h.frame, h.frame_title) = (frame, title);
    }
    if let Some((text, at)) = SELECTED_AT.with(|s| s.borrow_mut().remove(&(web as usize)))
        && at.elapsed() < std::time::Duration::from_secs(2)
        && h.selection
    {
        h.selected = text;
    }
    push_change(Change::ContextMenu(web as usize, h));
    // WebKit's own menu never shows: the program draws its own.
    1
}

unsafe extern "C" fn on_option_menu(
    web: GPointer,
    menu: GPointer,
    rect: *const WebKitRectangle,
    _: GPointer,
) -> Gboolean {
    let lib = lib();
    // SAFETY: the menu and rectangle WebKit passes; the menu kept by our reference.
    let (items, r) = unsafe {
        (lib.g_object_ref)(menu);
        let n = ((lib.webkit_option_menu_get_n_items)(menu) as usize).min(vergence_protocol::web::MAX_SELECT_ITEMS);
        let items: Vec<SelectItem> = (0..n)
            .map(|i| {
                let it = (lib.webkit_option_menu_get_item)(menu, i as c_uint);
                SelectItem {
                    label: c_string((lib.webkit_option_menu_item_get_label)(it)),
                    enabled: (lib.webkit_option_menu_item_is_enabled)(it) != 0,
                    selected: (lib.webkit_option_menu_item_is_selected)(it) != 0,
                    group_label: (lib.webkit_option_menu_item_is_group_label)(it) != 0,
                    group_child: (lib.webkit_option_menu_item_is_group_child)(it) != 0,
                }
            })
            .collect();
        let r = if rect.is_null() {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            ((*rect).x as f64, (*rect).y as f64, (*rect).width as f64, (*rect).height as f64)
        };
        (items, r)
    };
    push_change(Change::SelectList(web as usize, OptionMenu { menu, closed: false }, r, items));
    1
}

/// What a permission request asks for, by its type.
///
/// # Safety
/// `request` is a live WebKitPermissionRequest.
unsafe fn permission_kind(request: GPointer) -> &'static str {
    let lib = lib();
    // SAFETY: per the contract; get_type functions take nothing.
    unsafe {
        let is = |t: ffi::GType| (lib.g_type_check_instance_is_a)(request, t) != 0;
        if is((lib.webkit_geolocation_permission_request_get_type)()) {
            return "geolocation";
        }
        if is((lib.webkit_notification_permission_request_get_type)()) {
            return "notifications";
        }
        if is((lib.webkit_user_media_permission_request_get_type)()) {
            if lib.optional.webkit_user_media_permission_is_for_display_device.is_some_and(|f| f(request) != 0) {
                return "screen";
            }
            if (lib.webkit_user_media_permission_is_for_video_device)(request) != 0 {
                return "camera";
            }
            if (lib.webkit_user_media_permission_is_for_audio_device)(request) != 0 {
                return "microphone";
            }
        }
        if lib.optional.webkit_clipboard_permission_request_get_type.is_some_and(|t| is(t())) {
            return "clipboard";
        }
    }
    "other"
}

unsafe extern "C" fn on_permission(web: GPointer, request: GPointer, _: GPointer) -> Gboolean {
    // SAFETY: the request WebKit passes; kept by our reference.
    let kind = unsafe {
        (lib().g_object_ref)(request);
        permission_kind(request)
    };
    push_change(Change::Permission(web as usize, Permission { request, answered: false }, kind.to_string()));
    1
}

unsafe extern "C" fn on_script_dialog(web: GPointer, dialog: GPointer, _: GPointer) -> Gboolean {
    let lib = lib();
    // SAFETY: the dialog WebKit passes; kept by our reference.
    let d = unsafe {
        (lib.webkit_script_dialog_ref)(dialog);
        let kind = match (lib.webkit_script_dialog_get_dialog_type)(dialog) {
            1 => DialogKind::Confirm,
            2 => DialogKind::Prompt,
            3 => DialogKind::BeforeUnload,
            _ => DialogKind::Alert,
        };
        let text = if kind == DialogKind::Prompt {
            c_string((lib.webkit_script_dialog_prompt_get_default_text)(dialog))
        } else {
            String::new()
        };
        Dialog {
            dialog,
            kind,
            message: c_string((lib.webkit_script_dialog_get_message)(dialog)),
            text,
            answered: false,
        }
    };
    push_change(Change::Dialog(web as usize, d));
    1
}

unsafe extern "C" fn on_load_failed(
    web: GPointer,
    _event: c_uint,
    uri: *const c_char,
    error: *const GError,
    _: GPointer,
) -> Gboolean {
    // SAFETY: WebKit's strings and error, alive for this call.
    if let Some(message) = unsafe { real_error(error) } {
        push_change(Change::LoadFailed(web as usize, unsafe { c_string(uri) }, message));
    }
    // WebKit's own error page shows until the program shows its own.
    0
}

/// A page refused for its certificate: the program shows why, and the
/// person may accept that certificate (certs.rs). Handled here, so WebKit
/// shows no page of its own and tells no load-failed.
unsafe extern "C" fn on_tls_errors(
    web: GPointer,
    uri: *const c_char,
    certificate: GPointer,
    errors: c_uint,
    _: GPointer,
) -> Gboolean {
    if certificate.is_null() {
        return 0;
    }
    // SAFETY: WebKit's address and certificate, alive for this call; the
    // certificate gets a reference of ours.
    let (uri, cert) = unsafe { (c_string(uri), crate::certs::Cert::hold(certificate)) };
    push_change(Change::TlsError(web as usize, uri, cert, errors));
    1
}

unsafe extern "C" fn on_load_changed(web: GPointer, event: c_uint, _: GPointer) {
    let came_to_nothing = crate::loads::changed(web as usize, event);
    // VERGENCE_WEB_DEBUG=1: each load step, and the page's own timing
    // (Navigation and Paint Timing, epoch ms), for tools/lab/navi-timing.py.
    if crate::platform::debugging() {
        // SAFETY: the view WebKit passes; its address read at once.
        let uri = unsafe { c_string((lib().webkit_web_view_get_uri)(web)) };
        let step = ["started", "redirected", "committed", "finished"].get(event as usize).copied().unwrap_or("?");
        crate::platform::debug(&format!("load {step} view {:x} {uri}", web as usize));
        // 8 s after committing (some pages' loads never end: slashdot's, in
        // Firefox too), the page's own timing read back and traced.
        if event == 2 {
            unsafe extern "C" fn unref(web: GPointer) {
                // SAFETY: the reference taken below.
                unsafe { (lib().g_object_unref)(web) };
            }
            // SAFETY: a timer on the main loop, holding a reference to the
            // view until it is done (a tab closed meanwhile is still safe).
            unsafe {
                (lib().g_object_ref)(web);
                (lib().g_timeout_add_full)(0, 8000, navt_timer, web, unref);
            }
            if eval_script().is_some() {
                let t = Box::into_raw(Box::new(EvalTimer { web, ticks: 0 }));
                // SAFETY: a timer on the main loop owning the box and a
                // reference to the view, both let go in eval_end.
                unsafe {
                    (lib().g_object_ref)(web);
                    (lib().g_timeout_add_full)(0, 2000, eval_tick, t as GPointer, eval_end);
                }
            }
        }
    }
    if event == 1 || event == 3 {
        // SAFETY: the view WebKit passes; its address read at once.
        let uri = unsafe { c_string((lib().webkit_web_view_get_uri)(web)) };
        if event == 1 {
            crate::scriptlets::ahead_of(web as usize, &uri);
        } else {
            crate::scriptlets::loaded(web as usize, &uri);
        }
    }
    if event == 0 {
        push_change(Change::LoadStarted(web as usize));
    }
    if event == 3 {
        push_change(Change::LoadEnded(web as usize, came_to_nothing));
    }
    if event == 2 {
        crate::scriptlets::committed(web as usize);
        // SAFETY: the view WebKit passes; its WPE view, owned by it.
        crate::platform::committed(unsafe { (lib().webkit_web_view_get_wpe_view)(web) });
        push_change(Change::Committed(web as usize));
    }
    push_change(Change::State(web as usize));
}

/// VERGENCE_WEB_DEBUG=1: asks view `web` for its Navigation and Paint Timing
/// (epoch ms); the answer is traced by `navt_done`.
unsafe extern "C" fn navt_timer(web: GPointer) -> Gboolean {
    let js = c"(function(){var n=performance.getEntriesByType('navigation')[0]||{};var p={};performance.getEntriesByType('paint').forEach(function(e){p[e.name]=e.startTime;});return JSON.stringify({url:location.href,origin:performance.timeOrigin,dns:[n.domainLookupStart,n.domainLookupEnd],connect:[n.connectStart,n.secureConnectionStart,n.connectEnd],request:n.requestStart,response:[n.responseStart,n.responseEnd],dom:[n.domInteractive,n.domContentLoadedEventEnd],load:n.loadEventEnd,paint:p,protocol:n.nextHopProtocol,size:n.transferSize,early:(function(){var f=0;performance.getEntriesByType('paint').forEach(function(e){if(e.name=='first-contentful-paint')f=e.startTime;});return performance.getEntriesByType('resource').filter(function(r){return f&&r.responseEnd<=f+20;}).map(function(r){return [r.initiatorType,Math.round(r.startTime),Math.round(r.responseEnd),r.transferSize||0,r.nextHopProtocol||'',r.name.slice(0,90)];});})(),resources:performance.getEntriesByType('resource').length});})()";
    // SAFETY: the view the timer was given; a constant script; the answer read in navt_done.
    unsafe {
        (lib().webkit_web_view_evaluate_javascript)(
            web,
            js.as_ptr(),
            -1,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            Some(navt_done),
            std::ptr::null_mut(),
        );
    }
    0
}

unsafe extern "C" fn navt_done(web: GPointer, result: GPointer, _: GPointer) {
    let lib = lib();
    let mut error: *mut GError = std::ptr::null_mut();
    // SAFETY: the view and result WebKit passes; the string is ours to free.
    unsafe {
        let value = (lib.webkit_web_view_evaluate_javascript_finish)(web, result, &mut error);
        if value.is_null() {
            // The error is ours to free (take_error does).
            crate::platform::debug(&format!("NAVTIMING error: {}", lib.take_error(error)));
            return;
        }
        let p = (lib.jsc_value_to_string)(value);
        if !p.is_null() {
            crate::platform::debug(&format!("NAVTIMING {}", c_string(p)));
            (lib.g_free)(p as GPointer);
        }
        (lib.g_object_unref)(value);
    }
}

/// Lab only (VERGENCE_WEB_DEBUG=1 with VERGENCE_WEB_DEBUG_EVAL=<file>): the
/// file's script, run in each page every 2 s from its commit for half an
/// hour, each answer that is not empty and not the view's last traced as
/// `PAGEEVAL <answer>`. A
/// benchmark on someone else's site reports its score this way
/// (tools/display-suite/live-navi-speedometer.sh).
fn eval_script() -> Option<&'static CString> {
    static SCRIPT: std::sync::OnceLock<Option<CString>> = std::sync::OnceLock::new();
    SCRIPT
        .get_or_init(|| {
            if !crate::platform::debugging() {
                return None;
            }
            let path = std::env::var_os("VERGENCE_WEB_DEBUG_EVAL")?;
            CString::new(std::fs::read(path).ok()?).ok()
        })
        .as_ref()
}

struct EvalTimer {
    web: GPointer,
    ticks: u32,
}

unsafe extern "C" fn eval_tick(data: GPointer) -> Gboolean {
    // SAFETY: the timer's own box, alive until eval_end.
    let t = unsafe { &mut *(data as *mut EvalTimer) };
    let Some(js) = eval_script() else { return 0 };
    t.ticks += 1;
    // SAFETY: the view the timer holds a reference to; the lab's script; the
    // answer read in eval_done.
    unsafe {
        (lib().webkit_web_view_evaluate_javascript)(
            t.web,
            js.as_ptr(),
            -1,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            Some(eval_done),
            std::ptr::null_mut(),
        );
    }
    (t.ticks < 900) as Gboolean
}

unsafe extern "C" fn eval_end(data: GPointer) {
    // SAFETY: the box made when the timer was added, and its view reference.
    let t = unsafe { Box::from_raw(data as *mut EvalTimer) };
    unsafe { (lib().g_object_unref)(t.web) };
}

unsafe extern "C" fn eval_done(web: GPointer, result: GPointer, _: GPointer) {
    let lib = lib();
    let mut error: *mut GError = std::ptr::null_mut();
    // SAFETY: the view and result WebKit passes; the string is ours to free.
    unsafe {
        let value = (lib.webkit_web_view_evaluate_javascript_finish)(web, result, &mut error);
        if value.is_null() {
            // The error is ours to free (take_error does).
            crate::platform::debug(&format!("PAGEEVAL error: {}", lib.take_error(error)));
            return;
        }
        let p = (lib.jsc_value_to_string)(value);
        if !p.is_null() {
            let answer = c_string(p);
            static LAST: std::sync::Mutex<Option<HashMap<usize, String>>> = std::sync::Mutex::new(None);
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            let seen = last.get_or_insert_with(HashMap::new).insert(web as usize, answer.clone());
            if !answer.is_empty() && answer != "undefined" && answer != "null" && seen.as_deref() != Some(&answer) {
                crate::platform::debug(&format!("PAGEEVAL {answer}"));
            }
            (lib.g_free)(p as GPointer);
        }
        (lib.g_object_unref)(value);
    }
}

unsafe extern "C" fn on_insecure_content(web: GPointer, _event: c_uint, _: GPointer) {
    push_change(Change::Mixed(web as usize));
}

unsafe extern "C" fn on_found(_finder: GPointer, count: c_uint, web: GPointer) {
    push_change(Change::Found(web as usize, count));
}

unsafe extern "C" fn on_not_found(_finder: GPointer, web: GPointer) {
    push_change(Change::Found(web as usize, 0));
}

unsafe extern "C" fn on_blocked(web: GPointer, uri: *const c_char, _: GPointer) {
    // What was blocked, for finding a rule that blocks too much (VERGENCE_WEB_DEBUG=1).
    // SAFETY: WebKit's string, alive for this call (or null).
    let uri = unsafe { c_string(uri) };
    crate::debug(&format!("blocked {uri}"));
    push_change(Change::Blocked(web as usize, uri));
}

/// A message from our extension in the page's process: what Protection
/// blocked there, counted and collapsed as WebKit's own blocks are; the
/// page itself, shown why in its place.
unsafe extern "C" fn on_user_message(web: GPointer, message: GPointer, _: GPointer) -> Gboolean {
    let o = &lib().optional;
    let (Some(name), Some(params), Some(is), Some(get)) = (
        o.webkit_user_message_get_name,
        o.webkit_user_message_get_parameters,
        o.g_variant_is_of_type,
        o.g_variant_get_string,
    ) else {
        return 0;
    };
    // SAFETY: WebKit's message, alive for this call; its parameters a
    // GVariant (or null) it holds.
    unsafe {
        let name = c_string(name(message));
        let page = name == vergence_web_extension::BLOCKED_PAGE;
        let left_out = name == vergence_web_extension::LEFT_OUT;
        if name == vergence_web_extension::DOCUMENT_LOADED {
            push_change(Change::Parsed(web as usize));
            return 1;
        }
        if name != vergence_web_extension::BLOCKED && !page && !left_out {
            return 0;
        }
        let p = params(message);
        if p.is_null() || is(p, c"s".as_ptr()) == 0 {
            return 1;
        }
        if left_out {
            let uri = c_string(get(p, std::ptr::null_mut()));
            crate::debug(&format!("left out {uri} (its host is not answering)"));
            push_change(Change::LeftOut(web as usize, uri));
        } else if page {
            let uri = c_string(get(p, std::ptr::null_mut()));
            crate::debug(&format!("blocked the page {uri}"));
            push_change(Change::BlockedPage(web as usize, uri));
        } else {
            on_blocked(web, get(p, std::ptr::null_mut()), std::ptr::null_mut());
        }
    }
    1
}

/// A resource of the page begins (waiting.rs keeps what has begun and not
/// ended): told, and its end listened for. The view goes as each handler's
/// data: its number only, never looked into.
unsafe extern "C" fn on_resource_started(web: GPointer, resource: GPointer, request: GPointer, _: GPointer) {
    type C = ffi::Callback;
    // SAFETY: WebKit's resource and request, alive for this call; the
    // handlers have their signals' signatures (WebKitWebResource.h).
    unsafe {
        let uri = c_string((lib().webkit_uri_request_get_uri)(request));
        let form = lib()
            .optional
            .webkit_uri_request_get_http_method
            .is_some_and(|method| c_string(method(request)).eq_ignore_ascii_case("POST"));
        push_change(Change::ResourceBegan(web as usize, resource as usize, uri, form));
        connect(
            resource,
            "finished",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), C>(on_resource_finished),
            web,
        );
        connect(
            resource,
            "failed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, *const GError, GPointer), C>(on_resource_failed),
            web,
        );
        connect(
            resource,
            "failed-with-tls-errors",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, c_uint, GPointer), C>(on_resource_tls),
            web,
        );
    }
}

unsafe extern "C" fn on_resource_finished(resource: GPointer, web: GPointer) {
    push_change(Change::ResourceEnded(web as usize, resource as usize));
}

unsafe extern "C" fn on_resource_failed(resource: GPointer, _error: *const GError, web: GPointer) {
    push_change(Change::ResourceEnded(web as usize, resource as usize));
}

unsafe extern "C" fn on_resource_tls(resource: GPointer, _certificate: GPointer, _errors: c_uint, web: GPointer) {
    push_change(Change::ResourceEnded(web as usize, resource as usize));
}

thread_local! {
    /// The sites allowed to play sound by themselves, as the service's
    /// settings say (a copy: WebKit asks while the service may be busy
    /// calling into it).
    static AUTOPLAY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The sites allowed to play sound by themselves, from now on.
pub fn set_autoplay_sites(sites: Vec<String>) {
    AUTOPLAY.with(|a| *a.borrow_mut() = sites);
}

/// WebKit's autoplay rules for a page at `uri`: sound by itself only where
/// allowed, muted media always. A new reference, for use_with_policies.
pub(crate) fn autoplay_policies(uri: &str) -> GPointer {
    let host = crate::protection::host_of(uri);
    let allow = AUTOPLAY.with(|a| a.borrow().iter().any(|s| crate::protection::under(&host, s)));
    let policy = if allow { ffi::AUTOPLAY_ALLOW } else { ffi::AUTOPLAY_ALLOW_WITHOUT_SOUND };
    // SAFETY: the variadic constructor with one name and value, NULL-terminated.
    unsafe {
        (lib().webkit_website_policies_new_with_policies)(c"autoplay".as_ptr(), policy, std::ptr::null::<c_char>())
    }
}

unsafe extern "C" fn on_decide_policy(web: GPointer, decision: GPointer, kind: c_uint, _: GPointer) -> Gboolean {
    // What came in answer, before it is shown: a type WebKit cannot show,
    // come for the page's own address (a link to an archive, a disk image, a
    // program), is a download. WebKit makes one by itself only of what the
    // site marks as an attachment; left to it, any other file's link did
    // nothing at all. A frame's is left as it is (a page's embedded thing it
    // cannot show is not a file the person asked for).
    if kind == ffi::POLICY_DECISION_RESPONSE {
        let o = &lib().optional;
        if let (Some(supported), Some(main), Some(download)) = (
            o.webkit_response_policy_decision_is_mime_type_supported,
            o.webkit_response_policy_decision_is_main_frame_main_resource,
            o.webkit_policy_decision_download,
        ) {
            // SAFETY: the decision WebKit passes, alive for this call.
            unsafe {
                if main(decision) != 0 && supported(decision) == 0 {
                    download(decision);
                    return 1;
                }
            }
        }
        return 0;
    }
    // Only a page's own loads carry autoplay rules; the rest as WebKit would.
    if kind != ffi::POLICY_DECISION_NAVIGATION {
        return 0;
    }
    let lib = lib();
    // SAFETY: the decision WebKit passes, alive for this call; the policies
    // made here are let go after the decision takes its own reference.
    unsafe {
        let action = (lib.webkit_navigation_policy_decision_get_navigation_action)(decision);
        let request = if action.is_null() { action } else { (lib.webkit_navigation_action_get_request)(action) };
        let uri = if request.is_null() { String::new() } else { c_string((lib.webkit_uri_request_get_uri)(request)) };
        // A link clicked with Ctrl or Shift held, or the middle button: not
        // followed here, but asked of the program as a new view (a new tab),
        // behind unless Shift was held. Only a person's click (WebKit's gesture,
        // or a button a person pressed in this view a moment ago: WebKit marks
        // a middle click as none): a page's script making such clicks would
        // otherwise open tabs without end, past WebKit's own popup blocker (it
        // is followed here, as a plain click).
        if !action.is_null()
            && !uri.is_empty()
            && (lib.webkit_navigation_action_get_navigation_type)(action) == ffi::NAVIGATION_TYPE_LINK_CLICKED
            && ((lib.webkit_navigation_action_is_user_gesture)(action) != 0 || crate::pressed_lately(web as usize))
        {
            let keys = (lib.webkit_navigation_action_get_modifiers)(action);
            let middle = (lib.webkit_navigation_action_get_mouse_button)(action) == 2;
            let shift = keys & ffi::wpe_enum::MODIFIER_SHIFT != 0;
            if middle || shift || keys & ffi::wpe_enum::MODIFIER_CONTROL != 0 {
                (lib.webkit_policy_decision_ignore)(decision);
                push_change(Change::OpenLink(web as usize, uri, !shift));
                return 1;
            }
        }
        // The site's scriptlets in place before a page process is chosen.
        crate::scriptlets::ahead_of(web as usize, &uri);
        let policies = autoplay_policies(&uri);
        if policies.is_null() {
            return 0;
        }
        (lib.webkit_policy_decision_use_with_policies)(decision, policies);
        (lib.g_object_unref)(policies);
    }
    1
}

/// The longest address of a link dragged out of a page (a drag carries it
/// three times, within the server's bound).
const MAX_DRAGGED: usize = 8192;

/// A message from our media watcher (`type\nplayable\nsrc`), for view `web` (the data).
unsafe extern "C" fn on_media_message(_manager: GPointer, value: GPointer, web: GPointer) {
    let lib = lib();
    // SAFETY: the value WebKit passes, alive for this call; the string is ours to free.
    let text = unsafe {
        let p = (lib.jsc_value_to_string)(value);
        if p.is_null() {
            return;
        }
        let t = c_string(p);
        (lib.g_free)(p as GPointer);
        t
    };
    if let Some(rest) = text.strip_prefix("\u{1}selected\n") {
        let keep: String = rest.chars().take(vergence_protocol::web::SELECTED_MAX).collect();
        SELECTED_AT.with(|s| s.borrow_mut().insert(web as usize, (keep, std::time::Instant::now())));
        return;
    }
    if let Some(rest) = text.strip_prefix("\u{1}drag\n") {
        let (uri, words) = rest.split_once('\n').unwrap_or((rest, ""));
        // Too long to keep whole is not dragged: cut, it leads elsewhere.
        if uri.len() <= MAX_DRAGGED && (uri.starts_with("http://") || uri.starts_with("https://")) {
            let words = words.chars().filter(|c| !c.is_control()).take(200).collect();
            push_change(Change::LinkDrag(web as usize, uri.to_string(), words));
        }
        return;
    }
    if let Some(rest) = text.strip_prefix("\u{1}media\n") {
        let (frame, now) = rest.split_once('\n').unwrap_or((rest, "00"));
        let frame: String = frame.chars().take(32).collect();
        let mut bits = now.chars();
        let (video, sound) = (bits.next() == Some('1'), bits.next() == Some('1'));
        push_change(Change::Media(web as usize, frame, video, sound));
        return;
    }
    if let Some(rest) = text.strip_prefix("\u{1}frame\n") {
        let (frame, title) = rest.split_once('\n').unwrap_or((rest, ""));
        let keep = |s: &str| s.chars().take(4096).collect::<String>();
        let at = (keep(frame), keep(title), std::time::Instant::now());
        FRAME_AT.with(|f| f.borrow_mut().insert(web as usize, at));
        return;
    }
    let mut parts = text.splitn(3, '\n');
    let (kind, playable, src) = (parts.next().unwrap_or(""), parts.next() == Some("1"), parts.next().unwrap_or(""));
    let cut = |s: &str| s.chars().take(2048).collect::<String>();
    push_change(Change::MediaUnsupported(web as usize, cut(kind), cut(src), playable));
}

/// A message from our watcher (watches.rs), for view `web` (the data).
unsafe extern "C" fn on_watch_message(_manager: GPointer, value: GPointer, web: GPointer) {
    let lib = lib();
    // SAFETY: the value WebKit passes, alive for this call; the string is ours to free.
    let text = unsafe {
        let p = (lib.jsc_value_to_string)(value);
        if p.is_null() {
            return;
        }
        let t = c_string(p);
        (lib.g_free)(p as GPointer);
        t
    };
    // A page's text is cut where it is kept; this only bounds what is held.
    let text: String = text.chars().take(4 * crate::watches::MAX_TEXT).collect();
    push_change(Change::WatchText(web as usize, text));
}

unsafe extern "C" fn on_color_message(_manager: GPointer, value: GPointer, web: GPointer) {
    let lib = lib();
    // SAFETY: the value WebKit passes, alive for this call; the string is ours to free.
    let text = unsafe {
        let p = (lib.jsc_value_to_string)(value);
        if p.is_null() {
            return;
        }
        let t = c_string(p);
        (lib.g_free)(p as GPointer);
        t
    };
    // What color.rs reads is a few dozen short lines; this only bounds what is held.
    let text: String = text.chars().take(4096).collect();
    push_change(Change::PageColor(web as usize, text));
}

/// The page-color handler (`name`, in `world`) on content manager
/// `manager`, its messages told as Change::PageColor for view `web`.
pub(crate) fn watch_color(manager: GPointer, web: usize, name: &str, world: &str) {
    let (Ok(n), Ok(w), Ok(signal)) =
        (CString::new(name), CString::new(world), CString::new(format!("script-message-received::{name}")))
    else {
        return;
    };
    let lib = lib();
    // SAFETY: as watch_media's.
    unsafe {
        (lib.webkit_user_content_manager_register_script_message_handler)(manager, n.as_ptr(), w.as_ptr());
        (lib.g_signal_connect_data)(
            manager,
            signal.as_ptr(),
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(on_color_message),
            web as GPointer,
            std::ptr::null_mut(),
            0,
        );
    }
}

/// Our watcher's handler (`name`, in `world`) on content manager `manager`,
/// its messages told as Change::WatchText for view `web`.
pub(crate) fn watch_text(manager: GPointer, web: usize, name: &str, world: &str) {
    let (Ok(n), Ok(w), Ok(signal)) =
        (CString::new(name), CString::new(world), CString::new(format!("script-message-received::{name}")))
    else {
        return;
    };
    let lib = lib();
    // SAFETY: as watch_media's.
    unsafe {
        (lib.webkit_user_content_manager_register_script_message_handler)(manager, n.as_ptr(), w.as_ptr());
        (lib.g_signal_connect_data)(
            manager,
            signal.as_ptr(),
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(on_watch_message),
            web as GPointer,
            std::ptr::null_mut(),
            0,
        );
    }
}

/// The names watcher's handler (`name`, in `world`) on content manager
/// `manager`, for view `web`: generic hiding by a page's class and id names.
pub(crate) fn watch_names(manager: GPointer, web: usize, name: &str, world: &str) {
    let (Ok(n), Ok(w), Ok(signal)) =
        (CString::new(name), CString::new(world), CString::new(format!("script-message-received::{name}")))
    else {
        return;
    };
    let lib = lib();
    // SAFETY: as watch_media's.
    unsafe {
        (lib.webkit_user_content_manager_register_script_message_handler)(manager, n.as_ptr(), w.as_ptr());
        (lib.g_signal_connect_data)(
            manager,
            signal.as_ptr(),
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(on_names_message),
            web as GPointer,
            std::ptr::null_mut(),
            0,
        );
    }
}

/// A frame's site, then its class and id names, a line each (scriptlets.rs's
/// names watcher). Read within bounds: it comes from a page's elements.
unsafe extern "C" fn on_names_message(_manager: GPointer, value: GPointer, web: GPointer) {
    let lib = lib();
    // SAFETY: the value WebKit passes, alive for this call; the string is ours to free.
    let text = unsafe {
        let p = (lib.jsc_value_to_string)(value);
        if p.is_null() {
            return;
        }
        let t = c_string(p);
        (lib.g_free)(p as GPointer);
        t
    };
    let mut lines = text.lines();
    let Some(host) = lines.next().filter(|h| h.len() <= 253) else { return };
    let names: Vec<&str> = lines.take(4096).filter(|n| n.len() <= 129).collect();
    crate::scriptlets::names(web as usize, &host.to_ascii_lowercase(), &names);
}

/// Our media watcher's handler (`name`, in `world`) on content manager
/// `manager`, its messages told for view `web`.
pub(crate) fn watch_media(manager: GPointer, web: usize, name: &str, world: &str) {
    let (Ok(n), Ok(w), Ok(signal)) =
        (CString::new(name), CString::new(world), CString::new(format!("script-message-received::{name}")))
    else {
        return;
    };
    let lib = lib();
    // SAFETY: a live manager; the handler has the signal's signature (the
    // manager, the JSCValue, the data); `web` is only carried as a number.
    unsafe {
        (lib.webkit_user_content_manager_register_script_message_handler)(manager, n.as_ptr(), w.as_ptr());
        (lib.g_signal_connect_data)(
            manager,
            signal.as_ptr(),
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(on_media_message),
            web as GPointer,
            std::ptr::null_mut(),
            0,
        );
    }
}

unsafe extern "C" fn on_enter_fullscreen(web: GPointer, _: GPointer) -> Gboolean {
    push_change(Change::Fullscreen(web as usize, true));
    0
}

unsafe extern "C" fn on_leave_fullscreen(web: GPointer, _: GPointer) -> Gboolean {
    push_change(Change::Fullscreen(web as usize, false));
    0
}

/// The page's signals for `web` (called once, when the view is made).
///
/// # Safety
/// `web` is a WebKitWebView just made; each handler has its signal's
/// signature (WebKitWebView.h, WebKitFindController.h, 2.54).
pub(crate) unsafe fn connect_page(web: GPointer) {
    type C = ffi::Callback;
    let null = std::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        connect(
            web,
            "decide-policy",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, c_uint, GPointer) -> Gboolean, C>(
                on_decide_policy,
            ),
            null,
        );
        connect(
            web,
            "enter-fullscreen",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer) -> Gboolean, C>(on_enter_fullscreen),
            null,
        );
        connect(
            web,
            "leave-fullscreen",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer) -> Gboolean, C>(on_leave_fullscreen),
            null,
        );
        connect(
            web,
            "create",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> GPointer, C>(on_create),
            null,
        );
        connect(web, "close", std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), C>(on_close), null);
        connect(
            web,
            "user-message-received",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> Gboolean, C>(on_user_message),
            null,
        );
        connect(
            web,
            "context-menu",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer, GPointer) -> Gboolean, C>(
                on_context_menu,
            ),
            null,
        );
        connect(
            web,
            "show-option-menu",
            std::mem::transmute::<
                unsafe extern "C" fn(GPointer, GPointer, *const WebKitRectangle, GPointer) -> Gboolean,
                C,
            >(on_option_menu),
            null,
        );
        connect(
            web,
            "permission-request",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> Gboolean, C>(on_permission),
            null,
        );
        connect(
            web,
            "script-dialog",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> Gboolean, C>(on_script_dialog),
            null,
        );
        connect(
            web,
            "load-failed",
            std::mem::transmute::<
                unsafe extern "C" fn(GPointer, c_uint, *const c_char, *const GError, GPointer) -> Gboolean,
                C,
            >(on_load_failed),
            null,
        );
        connect(
            web,
            "load-failed-with-tls-errors",
            std::mem::transmute::<
                unsafe extern "C" fn(GPointer, *const c_char, GPointer, c_uint, GPointer) -> Gboolean,
                C,
            >(on_tls_errors),
            null,
        );
        connect(
            web,
            "load-changed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, c_uint, GPointer), C>(on_load_changed),
            null,
        );
        connect(
            web,
            "resource-load-started",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer, GPointer), C>(on_resource_started),
            null,
        );
        connect(
            web,
            "insecure-content-detected",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, c_uint, GPointer), C>(on_insecure_content),
            null,
        );
        // What Protection blocked, where our package's patch tells it.
        if let Some(f) = lib().optional.webkit_web_view_set_content_blocked_callback {
            f(web, Some(on_blocked), null);
        }
        let finder = (lib().webkit_web_view_get_find_controller)(web);
        connect(
            finder,
            "found-text",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, c_uint, GPointer), C>(on_found),
            web,
        );
        connect(
            finder,
            "failed-to-find-text",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), C>(on_not_found),
            web,
        );
    }
}

unsafe extern "C" fn on_decide_destination(download: GPointer, suggested: *const c_char, _: GPointer) -> Gboolean {
    // SAFETY: the download WebKit passes, kept by our reference; its string.
    let name = unsafe {
        (lib().g_object_ref)(download);
        c_string(suggested)
    };
    // (Changed in place: a second Download made from this one would let go
    // of WebKit's object twice.)
    let asked = ASKED_FOR.with(|a| a.borrow_mut().remove(&(download as usize)));
    let mut d = Download { download, name, asked };
    d.name = crate::download_name(&d.name, &d.uri());
    push_change(Change::Download(d));
    // The destination comes later, from the program's answer.
    1
}

unsafe extern "C" fn on_download_progress(download: GPointer, _: GPointer, _: GPointer) {
    // SAFETY: the download the signal came from.
    let f = unsafe { (lib().webkit_download_get_estimated_progress)(download) };
    // Its bytes, where this WebKit says them: so far, and in all (0: the
    // site gave no length).
    let o = &lib().optional;
    let bytes = match (
        o.webkit_download_get_received_data_length,
        o.webkit_download_get_response,
        o.webkit_uri_response_get_content_length,
    ) {
        // SAFETY: the download the signal came from; its response, WebKit's
        // (or null before one came).
        (Some(received), Some(response), Some(length)) => unsafe {
            let r = response(download);
            Some((received(download), if r.is_null() { 0 } else { length(r) }))
        },
        _ => None,
    };
    push_change(Change::DownloadProgress(download as usize, f, bytes));
}

unsafe extern "C" fn on_download_failed(download: GPointer, error: *const GError, _: GPointer) {
    // SAFETY: WebKit's error, alive for this call.
    let why = unsafe { if error.is_null() { String::new() } else { c_string((*error).message) } };
    // A cancel is a failure to WebKit; to the program it is no error.
    // SAFETY: as above.
    let canceled = unsafe { !error.is_null() && (*error).code == 400 };
    DOWNLOAD_ERRORS.with(|e| e.borrow_mut().insert(download as usize, if canceled { String::new() } else { why }));
}

unsafe extern "C" fn on_download_finished(download: GPointer, _: GPointer) {
    let error = DOWNLOAD_ERRORS.with(|e| e.borrow_mut().remove(&(download as usize)));
    // One that failed before it was asked where it goes: the program, which
    // waits for it, is told (and its number may be another's next).
    if let Some((_, mark)) = ASKED_FOR.with(|a| a.borrow_mut().remove(&(download as usize))) {
        // SAFETY: the download the signal came from.
        let web = unsafe { (lib().webkit_download_get_web_view)(download) };
        push_change(Change::DownloadFailed(web as usize, mark, error.clone().unwrap_or_default()));
    }
    // SAFETY: the download the signal came from; its string read at once.
    let path = match &error {
        Some(_) => String::new(),
        None => unsafe { c_string((lib().webkit_download_get_destination)(download)) },
    };
    push_change(Change::DownloadDone(download as usize, path, error.unwrap_or_default()));
}

unsafe extern "C" fn on_download_started(_session: GPointer, download: GPointer, _: GPointer) {
    type C = ffi::Callback;
    let null = std::ptr::null_mut();
    // SAFETY: the download WebKit passes; each handler has its signal's
    // signature (WebKitDownload.h).
    unsafe {
        connect(
            download,
            "decide-destination",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, *const c_char, GPointer) -> Gboolean, C>(
                on_decide_destination,
            ),
            null,
        );
        connect(
            download,
            "notify::estimated-progress",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), C>(on_download_progress),
            null,
        );
        connect(
            download,
            "failed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, *const GError, GPointer), C>(on_download_failed),
            null,
        );
        connect(
            download,
            "finished",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), C>(on_download_finished),
            null,
        );
    }
}

/// Downloads from every view (the default network session's), once.
pub(crate) fn watch_downloads() {
    // SAFETY: the default session lives as long as the process; the handler
    // has download-started's signature.
    unsafe {
        let session = (lib().webkit_network_session_get_default)();
        if !session.is_null() {
            connect(
                session,
                "download-started",
                std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), ffi::Callback>(
                    on_download_started,
                ),
                std::ptr::null_mut(),
            );
        }
    }
}

impl WebView {
    /// Cut, copy, paste and the like.
    pub fn edit(&self, command: EditCommand) {
        let name = match command {
            EditCommand::Cut => "Cut",
            EditCommand::Copy => "Copy",
            EditCommand::Paste => "Paste",
            EditCommand::SelectAll => "SelectAll",
            EditCommand::Undo => "Undo",
            EditCommand::Redo => "Redo",
        };
        let c = CString::new(name).expect("no NUL");
        // SAFETY: our view and a C string.
        unsafe { (lib().webkit_web_view_execute_editing_command)(self.web, c.as_ptr()) }
    }

    /// Finds `text`: again with the same text, the next match (or the one
    /// before); empty text ends finding. Matches are told as `Found`.
    pub fn find(&mut self, text: &str, case_sensitive: bool, backwards: bool) {
        let lib = lib();
        // SAFETY: our view's own find controller.
        let finder = unsafe { (lib.webkit_web_view_get_find_controller)(self.web) };
        if text.is_empty() {
            // SAFETY: as above.
            unsafe { (lib.webkit_find_controller_search_finish)(finder) };
            self.find_text.clear();
            return;
        }
        if text == self.find_text {
            // SAFETY: as above.
            unsafe {
                if backwards {
                    (lib.webkit_find_controller_search_previous)(finder)
                } else {
                    (lib.webkit_find_controller_search_next)(finder)
                }
            }
            return;
        }
        const CASE_INSENSITIVE: u32 = 1 << 0;
        const BACKWARDS: u32 = 1 << 3;
        const WRAP_AROUND: u32 = 1 << 4;
        let mut options = WRAP_AROUND;
        if !case_sensitive {
            options |= CASE_INSENSITIVE;
        }
        if backwards {
            options |= BACKWARDS;
        }
        let Ok(t) = CString::new(text) else { return };
        // SAFETY: as above, with a C string.
        unsafe { (lib.webkit_find_controller_search)(finder, t.as_ptr(), options, 1000) };
        self.find_text = text.to_string();
    }

    /// The top `points` are under the program's glass: the page is laid out
    /// below them and scrolls under them. False: this WebKit lacks our patch.
    pub fn set_top_inset(&self, points: f64) -> bool {
        let Some(f) = lib().optional.webkit_web_view_set_obscured_content_insets else { return false };
        // SAFETY: our view; the patch's function. (The band above the
        // document is cleared with the page's background each frame: our
        // package's clear-every-frame patch, with whole frames composited.)
        unsafe { f(self.web, points.max(0.0), 0.0, 0.0, 0.0) };
        true
    }

    /// How the page came, `mixed` if some of it came over plain HTTP; None
    /// while an HTTPS page has no certificate yet to judge.
    pub fn security(&self, mixed: bool) -> Option<vergence_protocol::web::Security> {
        use vergence_protocol::web::Security;
        // The certificate is still the last page's: judged once this one is there.
        if crate::loads::coming(self.id()) == Some(true) && self.progress().1 {
            return None;
        }
        let uri = self.uri();
        let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
        match scheme.as_str() {
            "https" | "wss" => {
                let (mut cert, mut errors): (GPointer, c_uint) = (std::ptr::null_mut(), 0);
                // SAFETY: our view and out-pointers (the certificate is the view's own).
                let has = unsafe { (lib().webkit_web_view_get_tls_info)(self.web, &mut cert, &mut errors) } != 0;
                if !has || cert.is_null() {
                    None
                } else if errors != 0 {
                    Some(Security::Broken)
                } else if mixed {
                    Some(Security::Mixed)
                } else {
                    Some(Security::Secure)
                }
            }
            "http" | "ws" => Some(Security::Insecure),
            _ => Some(Security::Local),
        }
    }

    /// The page's certificate's words, for an HTTPS page that has one (the
    /// site panel; navigate look milestone 1).
    pub fn certificate(&self) -> Option<crate::certs::Info> {
        let (mut cert, mut errors): (GPointer, c_uint) = (std::ptr::null_mut(), 0);
        // SAFETY: our view and out-pointers (the certificate is the view's own).
        let has = unsafe { (lib().webkit_web_view_get_tls_info)(self.web, &mut cert, &mut errors) } != 0;
        if !has || cert.is_null() {
            return None;
        }
        // SAFETY: a live GTlsCertificate the view holds; we take our own reference.
        Some(unsafe { crate::certs::Cert::hold(cert) }.info())
    }

    /// Where the pointer last was over the view, in its points.
    pub fn pointer(&self) -> (f64, f64) {
        self.pointer
    }
}

/// The origin (scheme, host, port) of an address, as a permission question
/// names the site: "https://maps.example", "http://localhost:8080".
pub fn origin(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else { return uri.split(':').next().unwrap_or("").to_string() };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Credentials are never part of a site's name.
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::origin;

    #[test]
    fn origins() {
        assert_eq!(origin("https://Maps.Example/a/b?c#d"), "https://maps.example");
        assert_eq!(origin("http://user:pw@localhost:8080/x"), "http://localhost:8080");
        assert_eq!(origin("file:///home/u/a.html"), "file://");
        assert_eq!(origin("about:blank"), "about");
    }
}
