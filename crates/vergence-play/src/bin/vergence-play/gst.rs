//! The C calls the helper makes into GStreamer, found at run time in
//! libgstreamer-1.0.so.0 (which brings GLib and GObject with it),
//! libgstapp-1.0.so.0 and, where it is installed, libgstpbutils-1.0.so.0.
//!
//! Our own small binding, as vergence-web's is for WebKit: only the calls
//! used, each a function pointer read with dlsym. Of GStreamer's structures
//! only those whose layouts are part of its ABI are written out below, and
//! only as far as they are read: GstMapInfo, GstAppSinkCallbacks, the head
//! of GstMessage (its type is read by a macro in C, so every program built
//! against GStreamer depends on where it is), and GLib's GError.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};

pub type P = *mut c_void;
pub type Gboolean = c_int;

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *const c_char,
}

/// GstMapInfo (gstmemory.h).
#[repr(C)]
pub struct MapInfo {
    pub memory: P,
    pub flags: c_int,
    pub data: *const u8,
    pub size: usize,
    pub maxsize: usize,
    pub user_data: [P; 4],
    pub reserved: [P; 4],
}

impl MapInfo {
    /// The mapped bytes. An empty buffer may be mapped with no data at all
    /// (a null pointer), which no slice may be made from: none then.
    ///
    /// # Safety
    /// `self` filled by a successful gst_buffer_map and not unmapped yet.
    pub unsafe fn bytes(&self) -> &[u8] {
        if self.data.is_null() || self.size == 0 {
            return &[];
        }
        // SAFETY: GStreamer's mapping, `size` bytes at `data`, alive until unmapped.
        unsafe { std::slice::from_raw_parts(self.data, self.size) }
    }

    pub fn empty() -> MapInfo {
        MapInfo {
            memory: std::ptr::null_mut(),
            flags: 0,
            data: std::ptr::null(),
            size: 0,
            maxsize: 0,
            user_data: [std::ptr::null_mut(); 4],
            reserved: [std::ptr::null_mut(); 4],
        }
    }
}

/// GstAppSinkCallbacks (gstappsink.h): the first three are as old as the
/// structure; the calls added since took places from its padding, so seven
/// pointers in all in every version.
#[repr(C)]
pub struct AppSinkCallbacks {
    pub eos: Option<unsafe extern "C" fn(sink: P, data: P)>,
    pub new_preroll: Option<unsafe extern "C" fn(sink: P, data: P) -> c_int>,
    pub new_sample: Option<unsafe extern "C" fn(sink: P, data: P) -> c_int>,
    pub later: [P; 4],
}

/// GstMiniObject (gstminiobject.h), which every message begins with.
#[repr(C)]
pub struct MiniObject {
    pub type_: usize,
    pub refcount: c_int,
    pub lockstate: c_int,
    pub flags: c_uint,
    pub copy: P,
    pub dispose: P,
    pub free: P,
    pub priv_uint: c_uint,
    pub priv_pointer: P,
}

/// The head of GstMessage (gstmessage.h): as far as its type.
#[repr(C)]
pub struct Message {
    pub mini_object: MiniObject,
    pub type_: c_uint,
}

/// GstState.
pub const STATE_NULL: c_int = 1;
pub const STATE_PAUSED: c_int = 3;
pub const STATE_PLAYING: c_int = 4;
/// GstFormat's time (nanoseconds).
pub const FORMAT_TIME: c_int = 3;
/// GstSeekFlags.
pub const SEEK_FLUSH: c_uint = 1;
pub const SEEK_ACCURATE: c_uint = 2;
pub const SEEK_KEY_UNIT: c_uint = 4;
/// GstTagScope's global: tags of the whole file, not of one stream in it.
pub const TAG_SCOPE_GLOBAL: c_int = 1;
/// GstPlayFlags' text: subtitles are shown.
pub const PLAY_FLAG_TEXT: c_uint = 1 << 2;
/// GstMapFlags' read.
pub const MAP_READ: c_int = 1;
/// GstFlowReturn's OK.
pub const FLOW_OK: c_int = 0;
/// GstMessageType, the ones heeded.
pub const MESSAGE_EOS: c_uint = 1 << 0;
pub const MESSAGE_ERROR: c_uint = 1 << 1;
pub const MESSAGE_TAG: c_uint = 1 << 4;
pub const MESSAGE_ELEMENT: c_uint = 1 << 15;
pub const MESSAGE_DURATION_CHANGED: c_uint = 1 << 18;
pub const MESSAGE_ASYNC_DONE: c_uint = 1 << 21;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

fn open(name: &str) -> Result<*mut c_void, String> {
    let n = CString::new(name).expect("name");
    // SAFETY: dlopen with a C string; the result is checked.
    let h = unsafe { dlopen(n.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    if h.is_null() {
        // SAFETY: dlerror's string, read at once.
        let why = unsafe {
            let e = dlerror();
            if e.is_null() { String::new() } else { CStr::from_ptr(e).to_string_lossy().into_owned() }
        };
        return Err(format!("{name}: {why}"));
    }
    Ok(h)
}

macro_rules! calls {
    ($lib:ident from $what:literal { $($name:ident : $ty:ty;)* }) => {
        #[allow(non_snake_case)]
        pub struct $lib {
            $(pub $name: $ty,)*
        }

        impl $lib {
            fn resolve(handle: *mut c_void) -> Result<$lib, String> {
                Ok($lib {
                    $($name: {
                        let n = CString::new(stringify!($name)).expect("name");
                        // SAFETY: dlsym with a live handle and a C string.
                        let p = unsafe { dlsym(handle, n.as_ptr()) };
                        if p.is_null() {
                            return Err(format!("{} not found in {}", stringify!($name), $what));
                        }
                        // SAFETY: the symbol is the C function of that name, whose
                        // signature is the one written here.
                        unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
                    },)*
                })
            }
        }
    };
}

calls! { Core from "GStreamer" {
    gst_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char, *mut *mut GError) -> Gboolean;
    gst_element_factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> P;
    gst_plugin_load_by_name: unsafe extern "C" fn(*const c_char) -> P;
    gst_parse_bin_from_description: unsafe extern "C" fn(*const c_char, Gboolean, *mut *mut GError) -> P;
    gst_bin_get_by_name: unsafe extern "C" fn(P, *const c_char) -> P;
    gst_element_set_state: unsafe extern "C" fn(P, c_int) -> c_int;
    gst_element_get_bus: unsafe extern "C" fn(P) -> P;
    gst_bus_pop: unsafe extern "C" fn(P) -> P;
    gst_message_parse_error: unsafe extern "C" fn(P, *mut *mut GError, *mut *mut c_char);
    gst_message_parse_tag: unsafe extern "C" fn(P, *mut P);
    gst_mini_object_unref: unsafe extern "C" fn(P);
    gst_object_unref: unsafe extern "C" fn(P);
    gst_element_query_position: unsafe extern "C" fn(P, c_int, *mut i64) -> Gboolean;
    gst_element_query_duration: unsafe extern "C" fn(P, c_int, *mut i64) -> Gboolean;
    gst_element_seek_simple: unsafe extern "C" fn(P, c_int, c_uint, i64) -> Gboolean;
    gst_caps_from_string: unsafe extern "C" fn(*const c_char) -> P;
    gst_caps_get_structure: unsafe extern "C" fn(P, c_uint) -> P;
    gst_structure_get_int: unsafe extern "C" fn(P, *const c_char, *mut c_int) -> Gboolean;
    gst_sample_get_buffer: unsafe extern "C" fn(P) -> P;
    gst_sample_get_caps: unsafe extern "C" fn(P) -> P;
    gst_buffer_map: unsafe extern "C" fn(P, *mut MapInfo, c_int) -> Gboolean;
    gst_buffer_unmap: unsafe extern "C" fn(P, *mut MapInfo);
    gst_tag_list_get_scope: unsafe extern "C" fn(P) -> c_int;
    gst_tag_list_get_string: unsafe extern "C" fn(P, *const c_char, *mut *mut c_char) -> Gboolean;
    gst_tag_list_get_sample_index: unsafe extern "C" fn(P, *const c_char, c_uint, *mut P) -> Gboolean;
    g_object_set: unsafe extern "C" fn(P, *const c_char, ...);
    g_object_get: unsafe extern "C" fn(P, *const c_char, ...);
    g_signal_connect_data: unsafe extern "C" fn(P, *const c_char, P, P, P, c_int) -> std::ffi::c_ulong;
    g_type_name_from_instance: unsafe extern "C" fn(P) -> *const c_char;
    g_free: unsafe extern "C" fn(P);
    g_error_free: unsafe extern "C" fn(*mut GError);
    gst_resource_error_quark: unsafe extern "C" fn() -> u32;
}}

calls! { App from "GStreamer's app library" {
    gst_app_sink_set_callbacks: unsafe extern "C" fn(P, *const AppSinkCallbacks, P, Option<unsafe extern "C" fn(P)>);
    gst_app_sink_pull_sample: unsafe extern "C" fn(P) -> P;
    gst_app_sink_pull_preroll: unsafe extern "C" fn(P) -> P;
}}

calls! { Pbutils from "GStreamer's pbutils library" {
    gst_is_missing_plugin_message: unsafe extern "C" fn(P) -> Gboolean;
    gst_missing_plugin_message_get_description: unsafe extern "C" fn(P) -> *mut c_char;
}}

/// GStreamer, loaded and started.
pub struct Gst {
    pub core: Core,
    pub app: App,
    /// What names a missing decoder in words; not every system has it.
    pub pbutils: Option<Pbutils>,
}

// SAFETY: function pointers into libraries that stay loaded; GStreamer's
// calls are made from any thread by design.
unsafe impl Send for Gst {}
unsafe impl Sync for Gst {}

impl Gst {
    /// Loads the libraries and starts GStreamer; the words say what is
    /// missing, for the window to show.
    pub fn load() -> Result<Gst, String> {
        let missing = |e: String| format!("GStreamer is not installed ({e})");
        let core = Core::resolve(open("libgstreamer-1.0.so.0").map_err(missing)?)?;
        let app = App::resolve(open("libgstapp-1.0.so.0").map_err(missing)?)?;
        let pbutils = open("libgstpbutils-1.0.so.0").ok().and_then(|h| Pbutils::resolve(h).ok());
        // The helpers' own registry (confine.rs registry_dir), the only one
        // they may write: never the person's, which other programs trust.
        let (home, cache) = crate::confine::home_and_cache();
        if let Some(dir) = crate::confine::registry_dir(home, cache) {
            let _ = std::fs::create_dir_all(&dir);
            // SAFETY: the helper's first step, before GStreamer or anything
            // else has started a thread that could read the environment.
            unsafe { std::env::set_var("GST_REGISTRY", dir.join(format!("registry.{}.bin", std::env::consts::ARCH))) };
        }
        let mut err: *mut GError = std::ptr::null_mut();
        // SAFETY: no arguments to take; the error is read and freed below.
        if unsafe { (core.gst_init_check)(std::ptr::null_mut(), std::ptr::null_mut(), &mut err) } == 0 {
            let why = take_error(&core, err);
            return Err(format!("GStreamer could not start: {why}"));
        }
        Ok(Gst { core, app, pbutils })
    }

    /// Loads these plugins now, those installed. Some find their devices as
    /// they load, and a device search can reach past the helper's file rules
    /// (GStreamer's va plugin asks udev, whose library opens the root folder
    /// to read): without them the plugin finds no device and offers nothing.
    /// So before [`crate::confine::files`].
    pub fn load_plugins(&self, names: &[&str]) {
        for name in names {
            let Ok(n) = CString::new(*name) else { continue };
            // SAFETY: a C string; the plugin given back, if any, is unreferenced at once.
            let p = unsafe { (self.core.gst_plugin_load_by_name)(n.as_ptr()) };
            if !p.is_null() {
                unsafe { (self.core.gst_object_unref)(p) };
            }
        }
    }

    /// A string GLib allocated, copied and freed.
    pub fn take_string(&self, s: *mut c_char) -> Option<String> {
        if s.is_null() {
            return None;
        }
        // SAFETY: a C string GLib gave us to own; freed once, here.
        let out = unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned();
        unsafe { (self.core.g_free)(s as P) };
        Some(out)
    }

    pub fn take_error(&self, e: *mut GError) -> String {
        take_error(&self.core, e)
    }

    /// An error a playing pipeline met, in a person's words where GStreamer's
    /// own say nothing to one ("Could not read from resource." for a file
    /// whose disk was pulled), and its domain and code for the log.
    pub fn take_error_words(&self, e: *mut GError) -> (String, String) {
        if e.is_null() {
            return ("no reason given".into(), String::new());
        }
        // SAFETY: a GError GLib gave us; read before take_error frees it.
        let (domain, code) = unsafe { ((*e).domain, (*e).code) };
        // SAFETY: a GStreamer call with no arguments.
        let resource = domain == unsafe { (self.core.gst_resource_error_quark)() };
        let theirs = take_error(&self.core, e);
        let words = match (resource, code) {
            // GstResourceError (gsterror.h): NOT_FOUND 3, OPEN_READ 5, READ 9,
            // SEEK 11, NOT_AUTHORIZED 15.
            (true, 3) => "It is not there any more.".to_string(),
            (true, 5 | 9 | 11) => {
                "It could not be read: the disk it is on may have been removed, or be failing.".to_string()
            }
            (true, 15) => "You may not read it.".to_string(),
            _ => theirs.clone(),
        };
        (words, format!("{theirs} [resource: {resource}, code {code}]"))
    }
}

fn take_error(core: &Core, e: *mut GError) -> String {
    if e.is_null() {
        return "no reason given".into();
    }
    // SAFETY: a GError GLib gave us to own: its message read, then freed once.
    unsafe {
        let m = (*e).message;
        let out = if m.is_null() { String::new() } else { CStr::from_ptr(m).to_string_lossy().into_owned() };
        (core.g_error_free)(e);
        out
    }
}

/// A C string for a call's argument.
pub fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("no NUL")
}
