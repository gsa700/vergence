//! The clipboard between pages and every other program (web milestone 2):
//! WPE's clipboard (WPEClipboard) subclassed so it is Vergence's, not one of
//! WebKit's own in memory.
//!
//! A page copies: WPE calls `changed` with the content (`is_local`); the
//! parent keeps it, and the program (the service) is told the formats to
//! offer on the server's clipboard, answering `ClipboardSend` from
//! [`local_bytes`]. Another program copies: the server's offer is told to WPE
//! ([`offered`]) as formats it does not hold. A page pastes something it does
//! not hold: WPE calls `read`, and the program fetches it from the server
//! ([`Backend::read`]).

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_uint};
use std::sync::OnceLock;

use crate::ffi::{GPointer, GType, Gboolean};
use crate::platform::{lib, register, set_vfunc};

/// What the program does with the clipboard (the service: the server's).
pub trait Backend {
    /// The clipboard's data in `format`, from whoever holds it.
    fn read(&mut self, format: &str) -> Option<Vec<u8>>;
    /// A page copied: offer these formats on the system clipboard.
    fn offer(&mut self, formats: Vec<String>);
}

/// WPEClipboardClass: GObjectClass, `read` and `changed`, 8 pointers of padding.
const CLASS_SIZE: usize = 136 + (2 + 8) * 8;
const READ: usize = 0;
const CHANGED: usize = 1;

type ChangedFn = unsafe extern "C" fn(GPointer, GPointer, Gboolean, GPointer);

static TYPE: OnceLock<Result<GType, String>> = OnceLock::new();
/// The parent's `changed`, which keeps the formats and the content.
static PARENT_CHANGED: OnceLock<usize> = OnceLock::new();

thread_local! {
    static BACKEND: RefCell<Option<Box<dyn Backend>>> = RefCell::new(None);
    /// The display's one clipboard, made on first use.
    static CLIPBOARD: std::cell::Cell<GPointer> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    /// The formats offered last came from a page here (so a read is answered
    /// from what WPE holds, never by asking the server, which would ask us).
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What a page here offered last (the server's offer that follows is our own, echoed).
    static OFFERED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Our offer's echo from the server is still to come: taken once, while
    /// the clipboard stays ours (other programs paste it from here).
    static ECHO_DUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// An offer heard before the clipboard was made, told it when it is.
    static EARLY: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Who serves the clipboard (the service; nothing: WPE's own, in memory).
pub fn set_backend(b: Box<dyn Backend>) {
    BACKEND.with(|x| *x.borrow_mut() = Some(b));
}

unsafe extern "C" fn class_init(class: GPointer, _: GPointer) {
    let lib = lib();
    // SAFETY: GObject calls this with our class; its parent's changed is read
    // before ours replaces it in our own copy of the class.
    unsafe {
        let parent = (lib.g_type_class_peek_parent)(class);
        let f = *((parent as *const u8).add(crate::platform::vfunc_offset(CHANGED)) as *const usize);
        let _ = PARENT_CHANGED.set(f);
        set_vfunc(class, READ, read as *const ());
        set_vfunc(class, CHANGED, changed as *const ());
    }
}

fn clipboard_type() -> Option<GType> {
    TYPE.get_or_init(|| {
        let lib = lib();
        // SAFETY: WPE's get_type takes nothing.
        let parent = unsafe { (lib.wpe_clipboard_get_type)() };
        register(lib, parent, "VergenceWebClipboard", CLASS_SIZE, class_init)
    })
    .as_ref()
    .ok()
    .copied()
}

/// The display's clipboard (WPEDisplay's get_clipboard): ours, made once.
pub(crate) unsafe extern "C" fn display_get_clipboard(display: GPointer) -> GPointer {
    let now = CLIPBOARD.with(|c| c.get());
    if !now.is_null() {
        return now;
    }
    let Some(t) = clipboard_type() else {
        crate::debug(&format!("clipboard type: {:?}", TYPE.get()));
        return std::ptr::null_mut();
    };
    crate::debug("clipboard made");
    let key = CString::new("display").expect("no NUL");
    // SAFETY: our type with its construct property, NULL-terminated; kept for
    // the process's life.
    let c = unsafe { (lib().g_object_new)(t, key.as_ptr(), display, std::ptr::null::<c_char>()) };
    CLIPBOARD.with(|x| x.set(c));
    if let Some(kinds) = EARLY.with(|e| e.borrow_mut().take()) {
        offered(&kinds);
    }
    c
}

/// A page pastes a format WPE does not hold: the system clipboard's.
unsafe extern "C" fn read(_clipboard: GPointer, format: *const c_char) -> GPointer {
    if format.is_null() || OURS.with(|o| o.get()) {
        return std::ptr::null_mut();
    }
    // SAFETY: WPE's C string.
    let format = unsafe { CStr::from_ptr(format) }.to_string_lossy().into_owned();
    let data = BACKEND.with(|b| b.borrow_mut().as_mut().and_then(|b| b.read(&format)));
    crate::debug(&format!("clipboard read {format}: {:?} bytes", data.as_ref().map(|d| d.len())));
    match data {
        // SAFETY: GLib copies the bytes into its own GBytes.
        Some(d) => unsafe { (lib().g_bytes_new)(d.as_ptr(), d.len()) },
        None => std::ptr::null_mut(),
    }
}

/// The formats or content changed: the parent keeps them; a page's copy is
/// offered on the system clipboard.
unsafe extern "C" fn changed(clipboard: GPointer, formats: GPointer, is_local: Gboolean, content: GPointer) {
    if let Some(&f) = PARENT_CHANGED.get() {
        // SAFETY: the parent class's own changed, of this signature.
        let parent: ChangedFn = unsafe { std::mem::transmute::<usize, ChangedFn>(f) };
        unsafe { parent(clipboard, formats, is_local, content) };
    }
    // SAFETY: the GPtrArray of C strings WPE passes, alive for this call.
    let list = unsafe { strings(formats) };
    crate::debug(&format!("clipboard changed local={is_local} {list:?}"));
    if is_local == 0 {
        return;
    }
    OURS.with(|o| o.set(true));
    ECHO_DUE.with(|e| e.set(true));
    OFFERED.with(|o| *o.borrow_mut() = list.clone());
    BACKEND.with(|b| {
        if let Some(b) = b.borrow_mut().as_mut() {
            b.offer(list);
        }
    });
}

/// A GPtrArray of C strings as Strings.
///
/// # Safety
/// `array` is null or a live GPtrArray whose items are C strings.
unsafe fn strings(array: GPointer) -> Vec<String> {
    if array.is_null() {
        return Vec::new();
    }
    // SAFETY: GPtrArray's public layout: pdata, then len.
    unsafe {
        let pdata = *(array as *const *const *const c_char);
        let len = *((array as *const u8).add(std::mem::size_of::<usize>()) as *const u32);
        (0..len as usize)
            .filter_map(|i| {
                let p = *pdata.add(i);
                (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
            })
            .collect()
    }
}

/// Another program copied: WPE is told the formats it may now read.
pub fn offered(kinds: &[String]) {
    crate::debug(&format!("clipboard offered {kinds:?}"));
    let c = CLIPBOARD.with(|c| c.get());
    if c.is_null() {
        EARLY.with(|e| *e.borrow_mut() = Some(kinds.to_vec()));
        return;
    }
    // The server tells everyone, the one that copied too: our own offer
    // coming back changes nothing, and the clipboard stays ours (it was
    // marked not ours here once, so nothing a page copied could be pasted in
    // another program). Taken as the echo once: another program's copy in the
    // same formats after it is a new copy, not ours again.
    if OURS.with(|o| o.get()) && ECHO_DUE.with(|e| e.get()) && OFFERED.with(|o| *o.borrow() == kinds) {
        ECHO_DUE.with(|e| e.set(false));
        return;
    }
    OURS.with(|o| o.set(false));
    ECHO_DUE.with(|e| e.set(false));
    let Some(&f) = PARENT_CHANGED.get() else { return };
    let lib = lib();
    // SAFETY: a NULL-terminated GPtrArray of GLib's interned strings (WPE
    // finds a format by its interned pointer, interned strings are never
    // freed; wpe_clipboard_get_formats hands the array's data on as a
    // NULL-terminated list, walked to its NULL, as WPE's own arrays are
    // made); the parent's changed with no content (not local).
    unsafe {
        let array = (lib.g_ptr_array_new_null_terminated)(kinds.len() as c_uint, None, 1);
        for k in kinds {
            if let Ok(s) = CString::new(k.as_str()) {
                (lib.g_ptr_array_add)(array, (lib.g_intern_string)(s.as_ptr()) as GPointer);
            }
        }
        let parent: ChangedFn = std::mem::transmute::<usize, ChangedFn>(f);
        parent(c, array, 0, std::ptr::null_mut());
        (lib.g_ptr_array_unref)(array);
    }
}

/// What a page here copied, in `kind` (to answer another program's paste).
pub fn local_bytes(kind: &str) -> Option<Vec<u8>> {
    if kind.is_empty() {
        return None;
    }
    let c = CLIPBOARD.with(|c| c.get());
    if c.is_null() || !OURS.with(|o| o.get()) {
        return None;
    }
    let lib = lib();
    // SAFETY: the clipboard's content (owned by it) and its data, copied out.
    unsafe {
        let content = (lib.wpe_clipboard_get_content)(c);
        if content.is_null() {
            return None;
        }
        let k = CString::new(kind).ok()?;
        let bytes = (lib.wpe_clipboard_content_get_bytes)(content, k.as_ptr());
        if !bytes.is_null() {
            let mut len = 0usize;
            let data = (lib.g_bytes_get_data)(bytes, &mut len);
            return (!data.is_null()).then(|| std::slice::from_raw_parts(data, len).to_vec());
        }
        if kind.starts_with("text/plain") || kind == "UTF8_STRING" || kind == "STRING" || kind == "TEXT" {
            let t = (lib.wpe_clipboard_content_get_text)(content);
            if !t.is_null() {
                return Some(CStr::from_ptr(t).to_bytes().to_vec());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn class_size_matches_wpe_2_54() {
        // WPEClipboard.h, 2.54: GObjectClass (136), read, changed, padding[8].
        assert_eq!(super::CLASS_SIZE, 216);
    }
}
