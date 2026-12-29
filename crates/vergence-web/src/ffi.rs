//! The C calls vergence-web makes into GLib, GObject, WPE Platform and WebKit,
//! found at run time in libWPEWebKit-2.0.so.1 (which brings GLib with it).
//!
//! Our own small binding (web milestone 1, question 6: Rust, nothing more
//! borrowed): only the calls used, each a function pointer read with dlsym.
//! The structures GObject needs from us (GTypeInfo, GTypeQuery, GError) are
//! written out here; WPE's class structures are not, since their sizes are
//! asked of GObject (`g_type_query`) and only the offsets of the virtual
//! functions we fill are computed (platform.rs checks them against GObject's
//! sizes, so a WebKit with a different layout is refused, not corrupted).

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};

pub type GType = usize;
pub type Gboolean = c_int;
pub type GPointer = *mut c_void;

#[repr(C)]
pub struct GTypeQuery {
    pub type_: GType,
    pub type_name: *const c_char,
    pub class_size: c_uint,
    pub instance_size: c_uint,
}

pub type ClassInit = unsafe extern "C" fn(class: GPointer, data: GPointer);

#[repr(C)]
pub struct GTypeInfo {
    pub class_size: u16,
    pub base_init: Option<unsafe extern "C" fn(GPointer)>,
    pub base_finalize: Option<unsafe extern "C" fn(GPointer)>,
    pub class_init: Option<ClassInit>,
    pub class_finalize: Option<unsafe extern "C" fn(GPointer, GPointer)>,
    pub class_data: *const c_void,
    pub instance_size: u16,
    pub n_preallocs: u16,
    pub instance_init: Option<unsafe extern "C" fn(GPointer, GPointer)>,
    pub value_table: *const c_void,
}

/// GLib's doubly linked list (the website data manager's lists).
#[repr(C)]
pub struct GList {
    pub data: GPointer,
    pub next: *mut GList,
    pub prev: *mut GList,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *const c_char,
}

/// WPE's enumerations, as numbers (WPEEvent.h, WPEToplevel.h).
pub mod wpe_enum {
    pub const EVENT_POINTER_DOWN: u32 = 1;
    pub const EVENT_POINTER_UP: u32 = 2;
    pub const EVENT_POINTER_MOVE: u32 = 3;
    pub const EVENT_POINTER_ENTER: u32 = 4;
    pub const EVENT_POINTER_LEAVE: u32 = 5;
    pub const EVENT_KEYBOARD_KEY_DOWN: u32 = 7;
    pub const EVENT_KEYBOARD_KEY_UP: u32 = 8;
    pub const INPUT_SOURCE_MOUSE: u32 = 0;
    pub const INPUT_SOURCE_KEYBOARD: u32 = 2;
    pub const INPUT_SOURCE_TOUCHPAD: u32 = 4;
    pub const MODIFIER_CONTROL: u32 = 1 << 0;
    pub const MODIFIER_SHIFT: u32 = 1 << 1;
    pub const MODIFIER_ALT: u32 = 1 << 2;
    pub const MODIFIER_META: u32 = 1 << 3;
    pub const MODIFIER_CAPS_LOCK: u32 = 1 << 4;
    pub const MODIFIER_BUTTON1: u32 = 1 << 8;
    pub const AVAILABLE_INPUT_DEVICE_MOUSE: u32 = 1 << 0;
    pub const AVAILABLE_INPUT_DEVICE_KEYBOARD: u32 = 1 << 1;
    pub const TOPLEVEL_STATE_FULLSCREEN: u32 = 1 << 0;
    pub const TOPLEVEL_STATE_ACTIVE: u32 = 1 << 2;
}

/// WebKit's WebKitWebsiteDataTypes: every kind (WEBKIT_WEBSITE_DATA_ALL).
pub const WEBSITE_DATA_ALL: c_uint = (1 << 12) - 1;
/// WebKitAutoplayPolicy's ALLOW and ALLOW_WITHOUT_SOUND.
pub const AUTOPLAY_ALLOW: c_uint = 0;
pub const AUTOPLAY_ALLOW_WITHOUT_SOUND: c_uint = 1;
/// WebKitUserContentInjectedFrames' ALL_FRAMES; WebKitUserScriptInjectionTime's
/// AT_DOCUMENT_START.
pub const USER_CONTENT_INJECT_ALL_FRAMES: c_uint = 0;
/// WebKitUserStyleLevel's USER: the person's own sheet, over the page's.
pub const USER_STYLE_LEVEL_USER: c_uint = 0;
pub const USER_SCRIPT_INJECT_AT_DOCUMENT_START: c_uint = 0;
/// WebKitUserContentInjectedFrames' TOP_FRAME; WebKitUserScriptInjectionTime's
/// AT_DOCUMENT_END.
pub const USER_CONTENT_INJECT_TOP_FRAME: c_uint = 1;
pub const USER_SCRIPT_INJECT_AT_DOCUMENT_END: c_uint = 1;

/// WebKitPolicyDecisionType's NAVIGATION_ACTION.
pub const POLICY_DECISION_NAVIGATION: c_uint = 0;
pub const POLICY_DECISION_RESPONSE: c_uint = 2;
/// WebKitNavigationType: a link clicked.
pub const NAVIGATION_TYPE_LINK_CLICKED: c_uint = 0;

/// WebKitCookieAcceptPolicy's ACCEPT_NO_THIRD_PARTY.
pub const COOKIE_POLICY_NO_THIRD_PARTY: c_uint = 2;

/// GIOCondition's G_IO_IN, G_IO_HUP, G_IO_ERR.
pub const G_IO_IN: c_uint = 1;
pub const G_IO_ERR: c_uint = 8;
pub const G_IO_HUP: c_uint = 16;

pub type FdFunc = unsafe extern "C" fn(fd: c_int, condition: c_uint, data: GPointer) -> Gboolean;
pub type SourceFunc = unsafe extern "C" fn(data: GPointer) -> Gboolean;
pub type DestroyNotify = unsafe extern "C" fn(data: GPointer);
pub type Callback = unsafe extern "C" fn();
/// GAsyncReadyCallback: the source object, the GAsyncResult, the data.
pub type AsyncReady = unsafe extern "C" fn(source: GPointer, result: GPointer, data: GPointer);

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

macro_rules! calls {
    ($($name:ident : $ty:ty;)*) => {
        /// The calls, read once from the library.
        #[allow(non_snake_case)]
        pub struct Lib {
            $(pub $name: $ty,)*
            /// Calls a WebKit may lack (our patch's, or newer ones).
            pub optional: Optional,
        }

        impl Lib {
            fn resolve(handle: *mut c_void) -> Result<Lib, String> {
                Ok(Lib {
                    optional: Optional::resolve(handle),
                    $($name: {
                        let n = CString::new(stringify!($name)).expect("name");
                        // SAFETY: dlsym with a live handle and a C string.
                        let p = unsafe { dlsym(handle, n.as_ptr()) };
                        if p.is_null() {
                            return Err(format!("{} not found in WebKit", stringify!($name)));
                        }
                        // SAFETY: the symbol is the C function of that name, whose
                        // signature is the one written here (from WebKit's headers).
                        unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
                    },)*
                })
            }
        }
    };
}

macro_rules! optional_calls {
    ($($name:ident : $ty:ty;)*) => {
        /// Calls read if the library has them.
        #[allow(non_snake_case)]
        pub struct Optional {
            $(pub $name: Option<$ty>,)*
        }

        impl Optional {
            fn resolve(handle: *mut c_void) -> Optional {
                Optional {
                    $($name: {
                        let n = CString::new(stringify!($name)).expect("name");
                        // SAFETY: dlsym with a live handle and a C string.
                        let p = unsafe { dlsym(handle, n.as_ptr()) };
                        // SAFETY: as in `calls!`: the C function of that name and signature.
                        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, $ty>(p) })
                    },)*
                }
            }
        }
    };
}

optional_calls! {
    // A frame's fence (signaled once the GPU has drawn it), for us to wait on.
    wpe_buffer_take_rendering_fence: unsafe extern "C" fn(GPointer) -> c_int;
    // Our patch (packaging/void/srcpkgs/wpewebkit/patches): the page laid out
    // below a program's glass and scrolling up under it.
    webkit_web_view_set_obscured_content_insets: unsafe extern "C" fn(GPointer, f64, f64, f64, f64);
    // And each load a content blocker blocked, for the shield's count.
    webkit_web_view_set_content_blocked_callback:
        unsafe extern "C" fn(GPointer, Option<unsafe extern "C" fn(GPointer, *const c_char, GPointer)>, GPointer);
    webkit_user_media_permission_is_for_display_device: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_clipboard_permission_request_get_type: unsafe extern "C" fn() -> GType;
    // WebKit's features by name (2.42 and later).
    webkit_settings_get_all_features: unsafe extern "C" fn() -> GPointer;
    webkit_feature_list_get_length: unsafe extern "C" fn(GPointer) -> usize;
    webkit_feature_list_get: unsafe extern "C" fn(GPointer, usize) -> GPointer;
    webkit_feature_list_unref: unsafe extern "C" fn(GPointer);
    webkit_feature_get_identifier: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_settings_set_feature_enabled: unsafe extern "C" fn(GPointer, GPointer, Gboolean);
    // Pages' console messages on stdout (VERGENCE_WEB_DEBUG=1).
    webkit_settings_set_enable_write_console_messages_to_stdout: unsafe extern "C" fn(GPointer, Gboolean);
    // The user agent: WebKit's own unless a lab says (VERGENCE_WEB_USER_AGENT).
    webkit_settings_set_user_agent: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_settings_get_user_agent: unsafe extern "C" fn(GPointer) -> *const c_char;
    // A download's bytes so far, and how many its site said there are.
    webkit_download_get_received_data_length: unsafe extern "C" fn(GPointer) -> u64;
    webkit_download_get_response: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_uri_response_get_content_length: unsafe extern "C" fn(GPointer) -> u64;
    // What came for a page's own address and cannot be shown (an archive, a
    // program, any type WebKit has no way to draw) is a file to save.
    webkit_response_policy_decision_is_mime_type_supported: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_response_policy_decision_is_main_frame_main_resource: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_policy_decision_download: unsafe extern "C" fn(GPointer);
    // A request's method: a page that came by a form sent is not loaded
    // again unasked (waiting.rs).
    webkit_uri_request_get_http_method: unsafe extern "C" fn(GPointer) -> *const c_char;
    // Each page process's memory: caches dropped as it grows, ended past a
    // limit (navigate memory milestone 1); given to a web context of ours,
    // the property being construct-only.
    webkit_web_context_get_type: unsafe extern "C" fn() -> GType;
    // The cache model (set to a web browser's), and looking up a site's
    // address ahead of a visit (toolbar bookmarks; a hovered link where
    // Protection is off).
    webkit_web_context_get_default: unsafe extern "C" fn() -> GPointer;
    webkit_web_context_get_cache_model: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_web_context_set_cache_model: unsafe extern "C" fn(GPointer, c_uint);
    webkit_network_session_prefetch_dns: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_memory_pressure_settings_new: unsafe extern "C" fn() -> GPointer;
    webkit_memory_pressure_settings_free: unsafe extern "C" fn(GPointer);
    webkit_memory_pressure_settings_set_memory_limit: unsafe extern "C" fn(GPointer, c_uint);
    webkit_memory_pressure_settings_set_conservative_threshold: unsafe extern "C" fn(GPointer, f64);
    webkit_memory_pressure_settings_set_strict_threshold: unsafe extern "C" fn(GPointer, f64);
    webkit_memory_pressure_settings_set_kill_threshold: unsafe extern "C" fn(GPointer, f64);
    webkit_memory_pressure_settings_set_poll_interval: unsafe extern "C" fn(GPointer, f64);
    // Protection's address table, looked up in each page process by our
    // extension (vergence-web-extension), told the policy by message.
    webkit_web_context_set_web_process_extensions_directory: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_web_context_set_web_process_extensions_initialization_user_data: unsafe extern "C" fn(GPointer, GPointer);
    webkit_web_context_send_message_to_all_extensions: unsafe extern "C" fn(GPointer, GPointer);
    webkit_web_context_add_path_to_sandbox: unsafe extern "C" fn(GPointer, *const c_char, Gboolean);
    webkit_user_message_new: unsafe extern "C" fn(*const c_char, GPointer) -> GPointer;
    webkit_user_message_get_name: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_user_message_get_parameters: unsafe extern "C" fn(GPointer) -> GPointer;
    g_variant_new_string: unsafe extern "C" fn(*const c_char) -> GPointer;
    g_variant_get_string: unsafe extern "C" fn(GPointer, *mut usize) -> *const c_char;
    g_variant_is_of_type: unsafe extern "C" fn(GPointer, *const c_char) -> Gboolean;
    g_variant_ref_sink: unsafe extern "C" fn(GPointer) -> GPointer;
    g_variant_unref: unsafe extern "C" fn(GPointer);
    // What a person can point and type with (WPE 2.46 and later): told to
    // pages through (pointer: fine), (hover: hover) and the like.
    wpe_display_set_available_input_devices: unsafe extern "C" fn(GPointer, c_uint);
    // WPE's settings (2.48 and later): the pages' dark style.
    wpe_display_get_primary: unsafe extern "C" fn() -> GPointer;
    wpe_display_get_settings: unsafe extern "C" fn(GPointer) -> GPointer;
    wpe_settings_set_boolean: unsafe extern "C" fn(GPointer, *const c_char, Gboolean, c_uint, *mut *mut GError) -> Gboolean;
    // A certificate's names and end (GLib 2.70 and later): shown on the
    // warning page, else left out.
    g_tls_certificate_get_subject_name: unsafe extern "C" fn(GPointer) -> *mut c_char;
    g_tls_certificate_get_issuer_name: unsafe extern "C" fn(GPointer) -> *mut c_char;
    g_tls_certificate_get_not_valid_after: unsafe extern "C" fn(GPointer) -> GPointer;
    g_date_time_to_unix: unsafe extern "C" fn(GPointer) -> i64;
    g_date_time_unref: unsafe extern "C" fn(GPointer);
    // The screen a page is on (window.screen, and media queries on it).
    wpe_screen_get_type: unsafe extern "C" fn() -> GType;
    wpe_screen_set_size: unsafe extern "C" fn(GPointer, c_int, c_int);
    wpe_screen_set_position: unsafe extern "C" fn(GPointer, c_int, c_int);
    wpe_screen_set_scale: unsafe extern "C" fn(GPointer, f64);
    wpe_screen_set_refresh_rate: unsafe extern "C" fn(GPointer, c_int);
    wpe_screen_set_physical_size: unsafe extern "C" fn(GPointer, c_int, c_int);
    // When pages draw (refresh.rs).
    wpe_screen_sync_observer_get_type: unsafe extern "C" fn() -> GType;
}

/// WebKitRectangle (WPE): a rectangle in the view's points.
#[repr(C)]
pub struct WebKitRectangle {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

calls! {
    // GObject's type system.
    g_type_query: unsafe extern "C" fn(GType, *mut GTypeQuery);
    g_type_register_static: unsafe extern "C" fn(GType, *const c_char, *const GTypeInfo, c_uint) -> GType;
    g_type_check_instance_is_a: unsafe extern "C" fn(GPointer, GType) -> Gboolean;
    g_object_new: unsafe extern "C" fn(GType, *const c_char, ...) -> GPointer;
    g_object_ref: unsafe extern "C" fn(GPointer) -> GPointer;
    g_object_unref: unsafe extern "C" fn(GPointer);
    g_signal_connect_data: unsafe extern "C" fn(GPointer, *const c_char, Callback, GPointer, GPointer, c_uint) -> u64;
    g_error_free: unsafe extern "C" fn(*mut GError);
    g_quark_from_static_string: unsafe extern "C" fn(*const c_char) -> u32;
    g_set_error_literal: unsafe extern "C" fn(*mut *mut GError, u32, c_int, *const c_char);
    // GLib's main loop.
    g_main_loop_new: unsafe extern "C" fn(GPointer, Gboolean) -> GPointer;
    g_main_loop_run: unsafe extern "C" fn(GPointer);
    g_main_loop_quit: unsafe extern "C" fn(GPointer);
    g_unix_fd_add_full: unsafe extern "C" fn(c_int, c_int, c_uint, FdFunc, GPointer, DestroyNotify) -> c_uint;
    g_timeout_add_full: unsafe extern "C" fn(c_int, c_uint, SourceFunc, GPointer, DestroyNotify) -> c_uint;
    g_idle_add_full: unsafe extern "C" fn(c_int, SourceFunc, GPointer, Option<DestroyNotify>) -> c_uint;
    g_bytes_get_data: unsafe extern "C" fn(GPointer, *mut usize) -> *const u8;
    // WPE Platform.
    wpe_display_get_type: unsafe extern "C" fn() -> GType;
    wpe_view_get_type: unsafe extern "C" fn() -> GType;
    wpe_toplevel_get_type: unsafe extern "C" fn() -> GType;
    wpe_buffer_shm_get_type: unsafe extern "C" fn() -> GType;
    wpe_buffer_dma_buf_get_type: unsafe extern "C" fn() -> GType;
    wpe_buffer_dma_buf_get_n_planes: unsafe extern "C" fn(GPointer) -> u32;
    wpe_buffer_dma_buf_get_fd: unsafe extern "C" fn(GPointer, u32) -> c_int;
    wpe_buffer_dma_buf_get_offset: unsafe extern "C" fn(GPointer, u32) -> u32;
    wpe_buffer_dma_buf_get_stride: unsafe extern "C" fn(GPointer, u32) -> u32;
    wpe_buffer_dma_buf_get_format: unsafe extern "C" fn(GPointer) -> u32;
    wpe_buffer_dma_buf_get_modifier: unsafe extern "C" fn(GPointer) -> u64;
    wpe_drm_device_new: unsafe extern "C" fn(*const c_char, *const c_char) -> GPointer;
    wpe_display_connect: unsafe extern "C" fn(GPointer, *mut *mut GError) -> Gboolean;
    wpe_buffer_get_width: unsafe extern "C" fn(GPointer) -> c_int;
    wpe_buffer_get_height: unsafe extern "C" fn(GPointer) -> c_int;
    wpe_buffer_shm_get_data: unsafe extern "C" fn(GPointer) -> GPointer;
    wpe_buffer_shm_get_stride: unsafe extern "C" fn(GPointer) -> c_uint;
    wpe_view_get_toplevel: unsafe extern "C" fn(GPointer) -> GPointer;
    wpe_view_resized: unsafe extern "C" fn(GPointer, c_int, c_int);
    wpe_view_map: unsafe extern "C" fn(GPointer);
    wpe_view_set_visible: unsafe extern "C" fn(GPointer, Gboolean);
    wpe_view_get_visible: unsafe extern "C" fn(GPointer) -> Gboolean;
    wpe_view_focus_in: unsafe extern "C" fn(GPointer);
    wpe_view_focus_out: unsafe extern "C" fn(GPointer);
    wpe_view_buffer_rendered: unsafe extern "C" fn(GPointer, GPointer);
    wpe_view_buffer_released: unsafe extern "C" fn(GPointer, GPointer);
    wpe_view_event: unsafe extern "C" fn(GPointer, GPointer);
    wpe_toplevel_resized: unsafe extern "C" fn(GPointer, c_int, c_int);
    wpe_toplevel_scale_changed: unsafe extern "C" fn(GPointer, f64);
    wpe_toplevel_state_changed: unsafe extern "C" fn(GPointer, c_uint);
    wpe_toplevel_get_size: unsafe extern "C" fn(GPointer, *mut c_int, *mut c_int);
    wpe_keymap_xkb_new: unsafe extern "C" fn() -> GPointer;
    wpe_keymap_translate_keyboard_state:
        unsafe extern "C" fn(GPointer, c_uint, c_uint, c_int, *mut c_uint, *mut c_int, *mut c_int, *mut c_uint) -> Gboolean;
    wpe_event_pointer_move_new: unsafe extern "C" fn(c_uint, GPointer, c_uint, u32, c_uint, f64, f64, f64, f64) -> GPointer;
    wpe_event_pointer_button_new:
        unsafe extern "C" fn(c_uint, GPointer, c_uint, u32, c_uint, c_uint, f64, f64, c_uint) -> GPointer;
    wpe_event_scroll_new:
        unsafe extern "C" fn(GPointer, c_uint, u32, c_uint, f64, f64, Gboolean, Gboolean, f64, f64) -> GPointer;
    wpe_event_keyboard_new: unsafe extern "C" fn(c_uint, GPointer, c_uint, u32, c_uint, c_uint, c_uint) -> GPointer;
    wpe_event_unref: unsafe extern "C" fn(GPointer);
    // WebKit.
    webkit_web_view_get_type: unsafe extern "C" fn() -> GType;
    webkit_web_view_load_uri: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_web_view_get_wpe_view: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_get_settings: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_get_title: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_settings_set_enable_smooth_scrolling: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_settings_set_enable_javascript: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_web_view_get_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    // Certificates a person accepted (certs.rs): read, kept as PEM, made
    // again from it, compared, allowed for their host.
    g_object_get: unsafe extern "C" fn(GPointer, *const c_char, ...);
    g_tls_certificate_new_from_pem: unsafe extern "C" fn(*const c_char, isize, *mut *mut GError) -> GPointer;
    g_tls_certificate_is_same: unsafe extern "C" fn(GPointer, GPointer) -> Gboolean;
    g_base64_decode: unsafe extern "C" fn(*const c_char, *mut usize) -> *mut u8;
    g_compute_checksum_for_data: unsafe extern "C" fn(c_uint, *const u8, usize) -> *mut c_char;
    webkit_network_session_allow_tls_certificate_for_host: unsafe extern "C" fn(GPointer, GPointer, *const c_char);
    // A download of an address, as a link's (Save Link As, View Source).
    webkit_web_view_download_uri: unsafe extern "C" fn(GPointer, *const c_char) -> GPointer;
    webkit_network_session_download_uri: unsafe extern "C" fn(GPointer, *const c_char) -> GPointer;
    webkit_web_view_get_back_forward_list: unsafe extern "C" fn(GPointer) -> GPointer;
    // A page's history both ways and the place in each of its pages, kept
    // when its tab is let go of and given back when it comes again.
    webkit_web_view_get_session_state: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_session_state_serialize: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_session_state_new: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_session_state_unref: unsafe extern "C" fn(GPointer);
    webkit_web_view_restore_session_state: unsafe extern "C" fn(GPointer, GPointer);
    webkit_back_forward_list_get_current_item: unsafe extern "C" fn(GPointer) -> GPointer;
    // The list under Back and Forward: the entry so many on (less than 0:
    // back), and what it says of itself.
    webkit_back_forward_list_get_nth_item: unsafe extern "C" fn(GPointer, c_int) -> GPointer;
    webkit_back_forward_list_item_get_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_back_forward_list_item_get_title: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_web_view_go_to_back_forward_list_item: unsafe extern "C" fn(GPointer, GPointer);
    webkit_web_view_get_estimated_load_progress: unsafe extern "C" fn(GPointer) -> f64;
    webkit_web_view_is_loading: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_web_view_can_go_back: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_web_view_can_go_forward: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_web_view_go_back: unsafe extern "C" fn(GPointer);
    webkit_web_view_go_forward: unsafe extern "C" fn(GPointer);
    webkit_web_view_reload: unsafe extern "C" fn(GPointer);
    webkit_web_view_evaluate_javascript: unsafe extern "C" fn(
        GPointer,
        *const c_char,
        isize,
        *const c_char,
        *const c_char,
        GPointer,
        Option<AsyncReady>,
        GPointer,
    );
    // A script's answer read back (the debug trace's page timing).
    webkit_web_view_evaluate_javascript_finish: unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> GPointer;
    webkit_web_view_stop_loading: unsafe extern "C" fn(GPointer);
    webkit_web_view_load_html: unsafe extern "C" fn(GPointer, *const c_char, *const c_char);
    webkit_web_view_set_zoom_level: unsafe extern "C" fn(GPointer, f64);
    webkit_hit_test_result_context_is_link: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_hit_test_result_get_link_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_hit_test_result_context_is_image: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_hit_test_result_context_is_media: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_hit_test_result_context_is_editable: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_hit_test_result_context_is_selection: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_hit_test_result_get_image_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_hit_test_result_get_media_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_navigation_action_get_request: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_navigation_action_is_user_gesture: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_navigation_action_get_navigation_type: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_navigation_action_get_modifiers: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_navigation_action_get_mouse_button: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_policy_decision_ignore: unsafe extern "C" fn(GPointer);
    webkit_settings_set_zoom_text_only: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_uri_request_get_uri: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_web_view_execute_editing_command: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_web_view_get_tls_info: unsafe extern "C" fn(GPointer, *mut GPointer, *mut c_uint) -> Gboolean;
    webkit_web_view_get_find_controller: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_find_controller_search: unsafe extern "C" fn(GPointer, *const c_char, u32, c_uint);
    webkit_find_controller_search_next: unsafe extern "C" fn(GPointer);
    webkit_find_controller_search_previous: unsafe extern "C" fn(GPointer);
    webkit_find_controller_search_finish: unsafe extern "C" fn(GPointer);
    webkit_option_menu_get_n_items: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_option_menu_get_item: unsafe extern "C" fn(GPointer, c_uint) -> GPointer;
    webkit_option_menu_activate_item: unsafe extern "C" fn(GPointer, c_uint);
    webkit_option_menu_close: unsafe extern "C" fn(GPointer);
    webkit_option_menu_item_get_label: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_option_menu_item_is_group_label: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_option_menu_item_is_group_child: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_option_menu_item_is_enabled: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_option_menu_item_is_selected: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_permission_request_allow: unsafe extern "C" fn(GPointer);
    webkit_permission_request_deny: unsafe extern "C" fn(GPointer);
    webkit_geolocation_permission_request_get_type: unsafe extern "C" fn() -> GType;
    webkit_notification_permission_request_get_type: unsafe extern "C" fn() -> GType;
    webkit_user_media_permission_request_get_type: unsafe extern "C" fn() -> GType;
    webkit_user_media_permission_is_for_audio_device: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_user_media_permission_is_for_video_device: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_script_dialog_get_dialog_type: unsafe extern "C" fn(GPointer) -> c_uint;
    webkit_script_dialog_get_message: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_script_dialog_prompt_get_default_text: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_script_dialog_prompt_set_text: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_script_dialog_confirm_set_confirmed: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_script_dialog_close: unsafe extern "C" fn(GPointer);
    webkit_script_dialog_ref: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_script_dialog_unref: unsafe extern "C" fn(GPointer);
    webkit_network_session_get_default: unsafe extern "C" fn() -> GPointer;
    webkit_download_get_request: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_download_get_web_view: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_download_set_destination: unsafe extern "C" fn(GPointer, *const c_char);
    webkit_download_get_destination: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_download_cancel: unsafe extern "C" fn(GPointer);
    webkit_download_get_estimated_progress: unsafe extern "C" fn(GPointer) -> f64;
    webkit_network_error_quark: unsafe extern "C" fn() -> u32;
    g_type_class_peek_parent: unsafe extern "C" fn(GPointer) -> GPointer;
    g_ptr_array_new_null_terminated: unsafe extern "C" fn(c_uint, Option<DestroyNotify>, Gboolean) -> GPointer;
    g_ptr_array_add: unsafe extern "C" fn(GPointer, GPointer);
    g_ptr_array_unref: unsafe extern "C" fn(GPointer);
    g_intern_string: unsafe extern "C" fn(*const c_char) -> *const c_char;
    wpe_display_set_primary: unsafe extern "C" fn(GPointer);
    g_bytes_new: unsafe extern "C" fn(*const u8, usize) -> GPointer;
    wpe_clipboard_get_type: unsafe extern "C" fn() -> GType;
    wpe_clipboard_get_content: unsafe extern "C" fn(GPointer) -> GPointer;
    wpe_clipboard_content_get_text: unsafe extern "C" fn(GPointer) -> *const c_char;
    wpe_clipboard_content_get_bytes: unsafe extern "C" fn(GPointer, *const c_char) -> GPointer;
    webkit_policy_error_quark: unsafe extern "C" fn() -> u32;
    g_bytes_unref: unsafe extern "C" fn(GPointer);
    // Content blockers (Protection): compiled into a store on disk, added
    // to a view's content manager.
    webkit_user_content_filter_store_new: unsafe extern "C" fn(*const c_char) -> GPointer;
    webkit_user_content_filter_store_save:
        unsafe extern "C" fn(GPointer, *const c_char, GPointer, GPointer, AsyncReady, GPointer);
    webkit_user_content_filter_store_save_finish: unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> GPointer;
    webkit_user_content_filter_store_load: unsafe extern "C" fn(GPointer, *const c_char, GPointer, AsyncReady, GPointer);
    webkit_user_content_filter_store_load_finish: unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> GPointer;
    webkit_user_content_filter_store_remove: unsafe extern "C" fn(GPointer, *const c_char, GPointer, AsyncReady, GPointer);
    webkit_user_content_filter_store_remove_finish:
        unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> Gboolean;
    webkit_user_content_filter_unref: unsafe extern "C" fn(GPointer);
    webkit_user_content_manager_new: unsafe extern "C" fn() -> GPointer;
    webkit_user_content_manager_add_filter: unsafe extern "C" fn(GPointer, GPointer);
    webkit_user_content_manager_remove_filter: unsafe extern "C" fn(GPointer, GPointer);
    webkit_user_content_manager_remove_all_filters: unsafe extern "C" fn(GPointer);
    // Cookies and site data (Protection's step 6): the default network
    // session's managers, its tracking prevention, and its data by site.
    webkit_network_session_get_website_data_manager: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_network_session_get_cookie_manager: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_network_session_set_itp_enabled: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_cookie_manager_set_accept_policy: unsafe extern "C" fn(GPointer, c_uint);
    webkit_cookie_manager_set_persistent_storage: unsafe extern "C" fn(GPointer, *const c_char, c_uint);
    webkit_website_data_manager_fetch: unsafe extern "C" fn(GPointer, c_uint, GPointer, AsyncReady, GPointer);
    webkit_website_data_manager_fetch_finish: unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> *mut GList;
    webkit_website_data_manager_remove:
        unsafe extern "C" fn(GPointer, c_uint, *mut GList, GPointer, AsyncReady, GPointer);
    webkit_website_data_manager_remove_finish: unsafe extern "C" fn(GPointer, GPointer, *mut *mut GError) -> Gboolean;
    webkit_website_data_get_name: unsafe extern "C" fn(GPointer) -> *const c_char;
    webkit_website_data_unref: unsafe extern "C" fn(GPointer);
    g_list_prepend: unsafe extern "C" fn(*mut GList, GPointer) -> *mut GList;
    // Media (media milestone 1): autoplay per page load, sound and mute.
    webkit_website_policies_new_with_policies: unsafe extern "C" fn(*const c_char, ...) -> GPointer;
    webkit_policy_decision_use_with_policies: unsafe extern "C" fn(GPointer, GPointer);
    webkit_navigation_policy_decision_get_navigation_action: unsafe extern "C" fn(GPointer) -> GPointer;
    webkit_web_view_is_playing_audio: unsafe extern "C" fn(GPointer) -> Gboolean;
    webkit_web_view_set_is_muted: unsafe extern "C" fn(GPointer, Gboolean);
    webkit_web_view_get_is_muted: unsafe extern "C" fn(GPointer) -> Gboolean;
    g_list_free: unsafe extern "C" fn(*mut GList);
    // Scriptlets (Protection milestone 2): user scripts in the page's world.
    webkit_user_script_new: unsafe extern "C" fn(
        *const c_char,
        c_uint,
        c_uint,
        *const *const c_char,
        *const *const c_char,
    ) -> GPointer;
    webkit_user_script_unref: unsafe extern "C" fn(GPointer);
    webkit_user_content_manager_add_script: unsafe extern "C" fn(GPointer, GPointer);
    webkit_user_content_manager_remove_all_scripts: unsafe extern "C" fn(GPointer);
    // Protection's element hiding for named sites (vergence_filter::styles).
    webkit_user_style_sheet_new: unsafe extern "C" fn(
        *const c_char,
        c_uint,
        c_uint,
        *const *const c_char,
        *const *const c_char,
    ) -> GPointer;
    webkit_user_style_sheet_unref: unsafe extern "C" fn(GPointer);
    webkit_user_content_manager_add_style_sheet: unsafe extern "C" fn(GPointer, GPointer);
    webkit_user_content_manager_remove_all_style_sheets: unsafe extern "C" fn(GPointer);
    // Media that cannot play (media milestone 1, step 6): our watcher, in a
    // world of its own, posts to a handler there.
    webkit_user_script_new_for_world: unsafe extern "C" fn(
        *const c_char,
        c_uint,
        c_uint,
        *const c_char,
        *const *const c_char,
        *const *const c_char,
    ) -> GPointer;
    webkit_user_content_manager_register_script_message_handler:
        unsafe extern "C" fn(GPointer, *const c_char, *const c_char) -> Gboolean;
    jsc_value_to_string: unsafe extern "C" fn(GPointer) -> *mut c_char;
    g_free: unsafe extern "C" fn(GPointer);
}

/// The library's name; `VERGENCE_WEBKIT_LIB` names another (a lab build).
pub const LIB_NAME: &str = "libWPEWebKit-2.0.so.1";

impl Lib {
    /// Opens WebKit and reads every call, or says what is missing.
    pub fn open() -> Result<Lib, String> {
        let name = std::env::var("VERGENCE_WEBKIT_LIB").unwrap_or_else(|_| LIB_NAME.to_string());
        let c = CString::new(name.clone()).map_err(|_| "bad library name".to_string())?;
        // RTLD_GLOBAL: WebKit's own helpers resolve GLib's symbols through it.
        // SAFETY: dlopen with a C string.
        let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
        if handle.is_null() {
            // SAFETY: dlerror returns a C string or null after a failed dlopen.
            let why = unsafe { dlerror() };
            let why = if why.is_null() {
                String::new()
            } else {
                // SAFETY: non-null, from dlerror.
                unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned()
            };
            return Err(format!("WebKit is not installed ({name}: {why}); the wpewebkit package provides it"));
        }
        Lib::resolve(handle)
    }

    /// A GError's message, freed.
    pub fn take_error(&self, e: *mut GError) -> String {
        if e.is_null() {
            return "unknown error".into();
        }
        // SAFETY: a GError GLib gave us; read, then freed once.
        unsafe {
            let m = if (*e).message.is_null() {
                String::new()
            } else {
                CStr::from_ptr((*e).message).to_string_lossy().into_owned()
            };
            (self.g_error_free)(e);
            m
        }
    }
}

/// The GPU side WebKit needs from a platform: a GBM device on a render node
/// and an EGL display on it (as WPE's headless platform makes), from the
/// system's libgbm and libEGL, loaded at run time like WebKit itself.
pub struct Gpu {
    pub egl_display: GPointer,
    pub render_node: CString,
    pub primary_node: Option<CString>,
}

const EGL_PLATFORM_GBM_KHR: u32 = 0x31D7;
/// gbm.h: 'AR24', and a buffer to render into.
const GBM_FORMAT_ARGB8888: u32 = 0x3432_5241;
const GBM_BO_USE_RENDERING: u32 = 1 << 2;

fn open_lib(name: &str) -> Option<*mut c_void> {
    let c = CString::new(name).ok()?;
    // SAFETY: dlopen with a C string.
    let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    (!h.is_null()).then_some(h)
}

fn sym(handle: *mut c_void, name: &str) -> Option<*mut c_void> {
    let c = CString::new(name).ok()?;
    // SAFETY: dlsym with a live handle and a C string.
    let p = unsafe { dlsym(handle, c.as_ptr()) };
    (!p.is_null()).then_some(p)
}

/// The card (primary node) a render node belongs to: from sysfs on Linux;
/// where there is no sysfs (FreeBSD), by DRM's numbering, a GPU's render node
/// 128 above its card (renderD128 is card0's), as drm-kmod numbers them.
/// WebKit's DRM device needs both nodes: without the card it asserts and
/// pages get no GPU.
fn primary_for(render: u32) -> Option<CString> {
    if let Ok(dir) = std::fs::read_dir(format!("/sys/class/drm/renderD{render}/device/drm")) {
        return dir
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|n| n.starts_with("card"))
            .and_then(|n| CString::new(format!("/dev/dri/{n}")).ok());
    }
    let card = format!("/dev/dri/card{}", render.checked_sub(128)?);
    std::path::Path::new(&card).exists().then(|| CString::new(card).ok()).flatten()
}

impl Gpu {
    /// The first render node that gives a GBM device and an EGL display, the
    /// session's own GPU first (vergence_protocol::RENDER_NODE_ENV), as the
    /// toolkit's GPU renderer chooses (vergence-render's open_display), so web
    /// frames come from the GPU the server draws the screens with.
    /// None: no GPU, and WebKit draws on the processor.
    pub fn open() -> Option<Gpu> {
        use std::os::fd::{FromRawFd, IntoRawFd};
        let gbm = open_lib("libgbm.so.1")?;
        let egl = open_lib("libEGL.so.1")?;
        // SAFETY: the C functions of these names (gbm.h, EGL 1.5).
        let create_device: unsafe extern "C" fn(c_int) -> GPointer =
            unsafe { std::mem::transmute(sym(gbm, "gbm_create_device")?) };
        let get_platform_display: unsafe extern "C" fn(u32, GPointer, *const isize) -> GPointer =
            unsafe { std::mem::transmute(sym(egl, "eglGetPlatformDisplay")?) };
        let destroy_device: unsafe extern "C" fn(GPointer) =
            unsafe { std::mem::transmute(sym(gbm, "gbm_device_destroy")?) };
        let bo_create: unsafe extern "C" fn(GPointer, u32, u32, u32, u32) -> GPointer =
            unsafe { std::mem::transmute(sym(gbm, "gbm_bo_create")?) };
        let bo_destroy: unsafe extern "C" fn(GPointer) = unsafe { std::mem::transmute(sym(gbm, "gbm_bo_destroy")?) };
        for n in vergence_protocol::render_nodes() {
            let path = format!("/dev/dri/renderD{n}");
            let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(&path) else { continue };
            // The device keeps the descriptor for as long as the process lives.
            let fd = file.into_raw_fd();
            // SAFETY: a descriptor we own; results checked.
            let device = unsafe { create_device(fd) };
            if device.is_null() {
                // SAFETY: ours, given to nothing.
                drop(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) });
                continue;
            }
            // SAFETY: a GBM device just made.
            let display = unsafe { get_platform_display(EGL_PLATFORM_GBM_KHR, device, std::ptr::null()) };
            // A node can open and still not make buffers: a virtual GPU
            // without 3D (virtio-gpu without virgl), where Mesa falls back to
            // a software driver that needs dumb buffers on the card, which a
            // session isn't allowed. WebKit would then draw nothing at all,
            // so one small buffer of the kind its frames use is tried first.
            // SAFETY: the device just made; the buffer, if made, let go at once.
            let makes_buffers = !display.is_null()
                && unsafe {
                    let bo = bo_create(device, 64, 64, GBM_FORMAT_ARGB8888, GBM_BO_USE_RENDERING);
                    if bo.is_null() {
                        false
                    } else {
                        bo_destroy(bo);
                        true
                    }
                };
            if !display.is_null() && !makes_buffers {
                eprintln!("vergence-web: {path}: the GPU can't make buffers; not drawing with it");
            }
            if makes_buffers {
                return Some(Gpu {
                    egl_display: display,
                    render_node: CString::new(path).ok()?,
                    primary_node: primary_for(n),
                });
            }
            // No display or no buffers on this node: its device and descriptor let go
            // before the next is tried.
            // SAFETY: the device just made, then the descriptor it was given.
            unsafe {
                destroy_device(device);
                drop(std::os::fd::OwnedFd::from_raw_fd(fd));
            }
        }
        None
    }
}
