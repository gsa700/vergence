//! A WPE platform of our own (web milestone 1, step 2): WPE's display, view
//! and toplevel subclassed in Rust, so WebKit hands its frames to us and we
//! hand them to Vergence's server, and takes input from us, with no Wayland
//! in between.
//!
//! Registered in code, not as a module in WebKit's folders (web milestone 1's
//! research): our display is given to each web view through WebKitWebView's
//! construct-only `display` property.
//!
//! The contract is WPE's headless platform's (WPEViewHeadless.cpp): WebKit
//! calls `render_buffer` with a finished frame; when the server says that
//! frame is on the screen we tell WebKit the frame before it is released and
//! this one rendered, and only then does it draw the next. On a GPU (an EGL
//! display on a GBM device, as WPE's headless platform makes) WebKit draws
//! into GPU buffers (WPEBufferDMABuf), attached to the window as they are;
//! without one (or with VERGENCE_WEB_CPU=1) it draws on the processor into
//! shared memory (WPEBufferSHM), which the server copies.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::OnceLock;

use crate::ffi::{
    G_IO_ERR, G_IO_HUP, G_IO_IN, GError, GPointer, GType, GTypeInfo, GTypeQuery, Gboolean, Lib, wpe_enum,
};

/// GObjectClass's size on a 64-bit machine; WPE's classes start with one.
const GOBJECT_CLASS_SIZE: usize = 136;
/// Each WPE class's virtual functions (WPEDisplay.h, WPEView.h,
/// WPEToplevel.h, 2.54), then 32 pointers of padding.
const DISPLAY_VFUNCS: usize = 13;
const VIEW_VFUNCS: usize = 9;
const TOPLEVEL_VFUNCS: usize = 7;
const PADDING: usize = 32;
const PTR: usize = std::mem::size_of::<usize>();

/// The size a WPE class must have for our offsets to be right.
pub(crate) const fn class_size(vfuncs: usize) -> usize {
    GOBJECT_CLASS_SIZE + (vfuncs + PADDING) * PTR
}

/// Where virtual function `index` of a WPE class sits in it.
pub const fn vfunc_offset(index: usize) -> usize {
    GOBJECT_CLASS_SIZE + index * PTR
}

// The virtual functions we fill, by their place in each class.
const DISPLAY_CONNECT: usize = 0;
const DISPLAY_CREATE_VIEW: usize = 1;
const DISPLAY_GET_EGL_DISPLAY: usize = 2;
const DISPLAY_GET_KEYMAP: usize = 3;
const DISPLAY_GET_CLIPBOARD: usize = 4;
const DISPLAY_GET_DRM_DEVICE: usize = 8;
const DISPLAY_USE_EXPLICIT_SYNC: usize = 9;
const DISPLAY_CREATE_TOPLEVEL: usize = 11;
const VIEW_RENDER_BUFFER: usize = 1;
const VIEW_SET_CURSOR_FROM_NAME: usize = 4;
const TOPLEVEL_SET_TITLE: usize = 0;
const TOPLEVEL_RESIZE: usize = 2;
const TOPLEVEL_SET_FULLSCREEN: usize = 3;
const TOPLEVEL_GET_SCREEN: usize = 1;
const DISPLAY_GET_N_SCREENS: usize = 6;
const DISPLAY_GET_SCREEN: usize = 7;
const SCREEN_GET_SYNC_OBSERVER: usize = 1;
/// WPEScreen's virtual functions (invalidate, get_sync_observer), then 8
/// pointers of padding (its own, not the 32 of the others).
const SCREEN_CLASS_SIZE: usize = GOBJECT_CLASS_SIZE + (2 + 8) * PTR;

/// A finished frame from WebKit, in its pixels (premultiplied ARGB, the
/// native protocol's SHM_ARGB8888), and the rectangles that changed.
pub struct Frame<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub damage: Vec<(i32, i32, i32, i32)>,
}

/// A finished frame from WebKit in GPU memory (linux-dmabuf's terms): its
/// planes (descriptor, offset, stride), owned by WebKit's buffer and valid
/// until the server has shown a later frame, and the rectangles that changed.
pub struct GpuFrame {
    pub planes: Vec<(std::os::fd::RawFd, u32, u32)>,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub modifier: u64,
    pub damage: Vec<(i32, i32, i32, i32)>,
}

/// Whoever shows a web view: a window of its own (vergence-web-view) or
/// a region of a program's window (the service). One per view.
pub trait Host {
    fn frame(&mut self, frame: Frame);
    /// A GPU frame: attached as it is, no copy.
    fn gpu_frame(&mut self, frame: GpuFrame);
    /// The pointer's shape, by its CSS name ("pointer", "text", ...).
    fn cursor(&mut self, name: &str);
    /// A plain page in place of the last one's picture, `width` by `height`
    /// pixels: a new page has committed but not drawn (blank_late). Not the
    /// new page's first frame: whoever waits for that waits on.
    fn blank(&mut self, _width: u32, _height: u32) {}
}

struct Types {
    display: GType,
    view: GType,
    toplevel: GType,
}

static LIB: OnceLock<Lib> = OnceLock::new();
static TYPES: OnceLock<Result<Types, String>> = OnceLock::new();

/// One view's host and its frames: the one WebKit gave last (shown at the
/// next frame callback) and the one on the screen now, each holding a
/// reference until released.
pub(crate) struct Slot {
    host: Box<dyn Host>,
    pending: GPointer,
    shown: GPointer,
    /// The frame the GPU has yet to finish, not yet the host's.
    unfinished: Option<Unfinished>,
    /// The size of WebKit's last frame (the view's, in pixels).
    size: (u32, u32),
    /// Counts the commits; blank_late's timer knows its own by it.
    commits: u32,
    /// WebKit has drawn since the last commit.
    drawn: bool,
}

/// A frame whose fence is not signaled yet: its number (its fence's watch
/// knows it by that), WebKit's buffer (a reference held), what changed, and
/// the commit it came after.
struct Unfinished {
    number: u64,
    buffer: GPointer,
    damage: Vec<(i32, i32, i32, i32)>,
    commits: u32,
}

/// How long the last page's picture may stand once a new page has committed
/// without drawing (the "previous website"): long enough that a quick page
/// replaces it with no flash between, as other browsers hold it.
pub const BLANK_AFTER: std::time::Duration = std::time::Duration::from_millis(150);

thread_local! {
    /// The views, by their WPE view's address.
    static VIEWS: RefCell<HashMap<usize, Slot>> = RefCell::new(HashMap::new());
    static KEYMAP: RefCell<GPointer> = const { RefCell::new(std::ptr::null_mut()) };
    /// The GPU WebKit draws on (None: the processor), found once.
    static GPU: std::cell::OnceCell<Option<crate::ffi::Gpu>> = const { std::cell::OnceCell::new() };
    static DRM_DEVICE: RefCell<GPointer> = const { RefCell::new(std::ptr::null_mut()) };
}

/// The GPU, unless `VERGENCE_WEB_CPU=1` asks for drawing on the processor.
fn with_gpu<R>(f: impl FnOnce(Option<&crate::ffi::Gpu>) -> R) -> R {
    GPU.with(|g| {
        let g = g.get_or_init(|| {
            if std::env::var("VERGENCE_WEB_CPU").is_ok_and(|v| v == "1") { None } else { crate::ffi::Gpu::open() }
        });
        f(g.as_ref())
    })
}

/// Whether frames come from the GPU.
pub fn on_gpu() -> bool {
    with_gpu(|g| g.is_some())
}

pub(crate) fn lib() -> &'static Lib {
    LIB.get().expect("WebKit opened")
}

/// WebKit opened, if it can be (without the platform: the filter store's
/// own use, and its test).
pub(crate) fn open_lib() -> Result<&'static Lib, String> {
    if LIB.get().is_none() {
        let lib = Lib::open()?;
        let _ = LIB.set(lib);
    }
    Ok(lib())
}

fn cstr(s: &str) -> CString {
    CString::new(s).expect("no NUL")
}

/// Writes `f` into the class at virtual function `index`.
///
/// # Safety
/// `class` is a class structure of the size checked at registration, and
/// `f` is a function pointer of the C signature that slot declares.
pub(crate) unsafe fn set_vfunc(class: GPointer, index: usize, f: *const ()) {
    // SAFETY: per the function's contract; the slot is pointer-aligned.
    unsafe { *((class as *mut u8).add(vfunc_offset(index)) as *mut *const ()) = f };
}

unsafe extern "C" fn display_class_init(class: GPointer, _: GPointer) {
    // SAFETY: GObject calls this with our display class.
    unsafe {
        set_vfunc(class, DISPLAY_CONNECT, display_connect as *const ());
        set_vfunc(class, DISPLAY_CREATE_VIEW, display_create_view as *const ());
        set_vfunc(class, DISPLAY_GET_KEYMAP, display_get_keymap as *const ());
        set_vfunc(class, DISPLAY_GET_CLIPBOARD, crate::clipboard::display_get_clipboard as *const ());
        set_vfunc(class, DISPLAY_GET_EGL_DISPLAY, display_get_egl_display as *const ());
        set_vfunc(class, DISPLAY_GET_DRM_DEVICE, display_get_drm_device as *const ());
        set_vfunc(class, DISPLAY_USE_EXPLICIT_SYNC, display_use_explicit_sync as *const ());
        set_vfunc(class, DISPLAY_CREATE_TOPLEVEL, display_create_toplevel as *const ());
        set_vfunc(class, DISPLAY_GET_N_SCREENS, display_get_n_screens as *const ());
        set_vfunc(class, DISPLAY_GET_SCREEN, display_get_screen as *const ());
    }
}

/// Frames come to us with their fence, and we wait on it (view_render_buffer).
/// Left to WebKit (2.54, 2.55), a page swapped for another site's while its
/// last frame was still being drawn left its fence behind, and the next
/// page's first frame then failed a check of WebKit's that ends the whole
/// service, every tab's page with it.
unsafe extern "C" fn display_use_explicit_sync(_: GPointer) -> Gboolean {
    lib().optional.wpe_buffer_take_rendering_fence.is_some() as Gboolean
}

thread_local! {
    /// The screen pages are told they are on (none until the server says).
    static SCREEN: std::cell::Cell<GPointer> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

unsafe extern "C" fn screen_class_init(class: GPointer, _: GPointer) {
    // SAFETY: GObject calls this with our screen class.
    unsafe { set_vfunc(class, SCREEN_GET_SYNC_OBSERVER, screen_get_sync_observer as *const ()) };
}

unsafe extern "C" fn screen_get_sync_observer(_: GPointer) -> GPointer {
    crate::refresh::observer()
}

/// The screen pages are told they are on: its place and size in points, its
/// scale, the refresh pages draw at (millihertz) and its physical size (millimeters, 0:
/// unknown). Without one, a page saw a screen the size of its window, as an
/// automated browser shows, and some sites' checks for real people treat
/// that as a robot.
pub fn set_screen(x: i32, y: i32, width: i32, height: i32, scale: f64, refresh_mhz: i32, mm: (i32, i32)) {
    let lib = lib();
    let o = &lib.optional;
    let (Some(get_type), Some(size), Some(position), Some(set_scale), Some(refresh)) = (
        o.wpe_screen_get_type,
        o.wpe_screen_set_size,
        o.wpe_screen_set_position,
        o.wpe_screen_set_scale,
        o.wpe_screen_set_refresh_rate,
    ) else {
        return;
    };
    let mut screen = SCREEN.with(|s| s.get());
    if screen.is_null() {
        static TYPE: OnceLock<Option<GType>> = OnceLock::new();
        // SAFETY: WPE's get_type takes nothing.
        let parent = unsafe { get_type() };
        let t =
            *TYPE.get_or_init(|| register(lib, parent, "VergenceWebScreen", SCREEN_CLASS_SIZE, screen_class_init).ok());
        let Some(t) = t else { return };
        let id = cstr("id");
        // SAFETY: our screen type with its id property (a guint), NULL-terminated.
        screen = unsafe { (lib.g_object_new)(t, id.as_ptr(), 1 as c_uint, std::ptr::null::<c_char>()) };
        if screen.is_null() {
            return;
        }
        SCREEN.with(|s| s.set(screen));
    }
    // SAFETY: our screen, alive for the process.
    unsafe {
        position(screen, x, y);
        size(screen, width.max(1), height.max(1));
        set_scale(screen, if scale > 0.0 { scale } else { 1.0 });
        crate::refresh::set_rate(refresh_mhz);
        if refresh_mhz > 0 {
            // WebKit keeps whole hertz and cuts the rest: 59.997 as 60, not 59.
            refresh(screen, refresh_mhz.saturating_add(500) / 1000 * 1000);
        }
        if let (Some(physical), true) = (o.wpe_screen_set_physical_size, mm.0 > 0 && mm.1 > 0) {
            physical(screen, mm.0, mm.1);
        }
    }
}

unsafe extern "C" fn display_get_n_screens(_: GPointer) -> c_uint {
    SCREEN.with(|s| !s.get().is_null()) as c_uint
}

unsafe extern "C" fn display_get_screen(_: GPointer, index: c_uint) -> GPointer {
    if index == 0 { SCREEN.with(|s| s.get()) } else { std::ptr::null_mut() }
}

unsafe extern "C" fn toplevel_get_screen(_: GPointer) -> GPointer {
    SCREEN.with(|s| s.get())
}

unsafe extern "C" fn view_class_init(class: GPointer, _: GPointer) {
    // SAFETY: GObject calls this with our view class.
    unsafe {
        set_vfunc(class, VIEW_RENDER_BUFFER, view_render_buffer as *const ());
        set_vfunc(class, VIEW_SET_CURSOR_FROM_NAME, view_set_cursor_from_name as *const ());
    }
}

unsafe extern "C" fn toplevel_class_init(class: GPointer, _: GPointer) {
    // SAFETY: GObject calls this with our toplevel class.
    unsafe {
        set_vfunc(class, TOPLEVEL_SET_TITLE, toplevel_set_title as *const ());
        set_vfunc(class, TOPLEVEL_RESIZE, toplevel_resize as *const ());
        set_vfunc(class, TOPLEVEL_SET_FULLSCREEN, toplevel_set_fullscreen as *const ());
        set_vfunc(class, TOPLEVEL_GET_SCREEN, toplevel_get_screen as *const ());
    }
}

/// Registers a subclass of `parent` named `name`, after checking the
/// parent's class is the size our offsets assume.
pub(crate) fn register(
    lib: &Lib,
    parent: GType,
    name: &str,
    want: usize,
    init: crate::ffi::ClassInit,
) -> Result<GType, String> {
    let mut q = GTypeQuery { type_: 0, type_name: std::ptr::null(), class_size: 0, instance_size: 0 };
    // SAFETY: a valid GType and a query to fill.
    unsafe { (lib.g_type_query)(parent, &mut q) };
    if q.class_size as usize != want {
        return Err(format!(
            "this WebKit's {} class is {} bytes, vergence-web expects {want}: a WebKit version it was not written for",
            name, q.class_size
        ));
    }
    let info = GTypeInfo {
        class_size: q.class_size as u16,
        base_init: None,
        base_finalize: None,
        class_init: Some(init),
        class_finalize: None,
        class_data: std::ptr::null(),
        instance_size: q.instance_size as u16,
        n_preallocs: 0,
        instance_init: None,
        value_table: std::ptr::null(),
    };
    let n = cstr(name);
    // SAFETY: a parent type, a C name and a filled GTypeInfo (copied by GObject).
    let t = unsafe { (lib.g_type_register_static)(parent, n.as_ptr(), &info, 0) };
    if t == 0 { Err(format!("could not register {name}")) } else { Ok(t) }
}

fn types() -> Result<&'static Types, String> {
    TYPES
        .get_or_init(|| {
            let lib = lib();
            // SAFETY: WPE's get_type functions take nothing.
            let (d, v, t) =
                unsafe { ((lib.wpe_display_get_type)(), (lib.wpe_view_get_type)(), (lib.wpe_toplevel_get_type)()) };
            Ok(Types {
                display: register(lib, d, "VergenceWebDisplay", class_size(DISPLAY_VFUNCS), display_class_init)?,
                view: register(lib, v, "VergenceWebView", class_size(VIEW_VFUNCS), view_class_init)?,
                toplevel: register(lib, t, "VergenceWebToplevel", class_size(TOPLEVEL_VFUNCS), toplevel_class_init)?,
            })
        })
        .as_ref()
        .map_err(|e| e.clone())
}

unsafe extern "C" fn display_connect(_: GPointer, _: *mut *mut GError) -> Gboolean {
    1
}

unsafe extern "C" fn display_create_view(display: GPointer) -> GPointer {
    let lib = lib();
    let Ok(t) = types() else { return std::ptr::null_mut() };
    let key = cstr("display");
    // SAFETY: g_object_new with one property, NULL-terminated.
    let view = unsafe { (lib.g_object_new)(t.view, key.as_ptr(), display, std::ptr::null::<c_char>()) };
    // As WPE's headless view: once in a toplevel, the view takes its size and
    // is mapped. Focus waits for the window's (keyboard enter).
    let sig = cstr("notify::toplevel");
    // SAFETY: a signal of the view's, our handler of GObject's notify signature.
    unsafe {
        (lib.g_signal_connect_data)(
            view,
            sig.as_ptr(),
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), crate::ffi::Callback>(
                view_toplevel_changed,
            ),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    view
}

unsafe extern "C" fn view_toplevel_changed(view: GPointer, _: GPointer, _: GPointer) {
    let lib = lib();
    // SAFETY: the view the signal came from.
    unsafe {
        let top = (lib.wpe_view_get_toplevel)(view);
        if top.is_null() {
            return;
        }
        let (mut w, mut h) = (0, 0);
        (lib.wpe_toplevel_get_size)(top, &mut w, &mut h);
        if w > 0 && h > 0 {
            (lib.wpe_view_resized)(view, w, h);
        }
        (lib.wpe_view_map)(view);
        // Hidden before it was mapped (a tab opened in back): WebKit was not
        // yet listening, so it is said again now that it is.
        if (lib.wpe_view_get_visible)(view) == 0 {
            (lib.wpe_view_set_visible)(view, 1);
            (lib.wpe_view_set_visible)(view, 0);
        }
    }
}

unsafe extern "C" fn display_get_keymap(_: GPointer) -> GPointer {
    KEYMAP.with(|k| {
        let mut k = k.borrow_mut();
        if k.is_null() {
            // SAFETY: takes nothing; the display keeps the keymap for good.
            *k = unsafe { (lib().wpe_keymap_xkb_new)() };
        }
        *k
    })
}

unsafe extern "C" fn display_get_egl_display(_: GPointer, error: *mut *mut GError) -> GPointer {
    match with_gpu(|g| g.map(|g| g.egl_display)) {
        Some(d) => d,
        None => {
            // No GPU (or VERGENCE_WEB_CPU=1): WebKit draws into shared memory.
            let lib = lib();
            let (domain, msg) = (cstr("vergence-web"), cstr("no GPU: drawing on the processor"));
            // SAFETY: GLib's error setter with C strings; `error` is WebKit's.
            unsafe {
                (lib.g_set_error_literal)(error, (lib.g_quark_from_static_string)(domain.as_ptr()), 0, msg.as_ptr())
            };
            std::ptr::null_mut()
        }
    }
}

unsafe extern "C" fn display_get_drm_device(_: GPointer) -> GPointer {
    DRM_DEVICE.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_null() {
            *d = with_gpu(|g| match g {
                // SAFETY: C strings for the nodes; the display keeps the device.
                Some(g) => unsafe {
                    (lib().wpe_drm_device_new)(
                        g.primary_node.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                        g.render_node.as_ptr(),
                    )
                },
                None => std::ptr::null_mut(),
            });
        }
        *d
    })
}

/// The display's keymap (WPE's xkb one), made on first use.
///
/// # Safety
/// Called on GLib's thread after the platform is made.
pub(crate) unsafe fn display_keymap() -> GPointer {
    // SAFETY: display_get_keymap ignores its display argument.
    unsafe { display_get_keymap(std::ptr::null_mut()) }
}

unsafe extern "C" fn display_create_toplevel(display: GPointer, _max_views: c_uint) -> GPointer {
    let lib = lib();
    let Ok(t) = types() else { return std::ptr::null_mut() };
    let key = cstr("display");
    // SAFETY: as in display_create_view.
    let top = unsafe { (lib.g_object_new)(t.toplevel, key.as_ptr(), display, std::ptr::null::<c_char>()) };
    // SAFETY: a toplevel just made.
    unsafe { (lib.wpe_toplevel_state_changed)(top, wpe_enum::TOPLEVEL_STATE_ACTIVE) };
    top
}

/// Calls `f` with the host of WPE view `view`, if it has one.
fn with_slot<R>(view: GPointer, f: impl FnOnce(&mut Slot) -> R) -> Option<R> {
    VIEWS.with(|v| v.borrow_mut().get_mut(&(view as usize)).map(f))
}

/// Whether VERGENCE_WEB_DEBUG=1.
pub fn debugging() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("VERGENCE_WEB_DEBUG").is_ok_and(|v| v == "1"))
}

/// VERGENCE_WEB_DEBUG=1: each frame's way through, on stderr, with times.
pub fn debug(what: &str) {
    if debugging() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        eprintln!("vergence-web {:.3}: {what}", t.as_secs_f64());
    }
}

unsafe extern "C" fn view_render_buffer(
    view: GPointer,
    buffer: GPointer,
    rects: *const [c_int; 4],
    n_rects: c_uint,
    _error: *mut *mut GError,
) -> Gboolean {
    debug(&format!("render_buffer view {view:?} buffer {buffer:?}"));
    // SAFETY: `n_rects` rectangles from WebKit, alive for this call.
    let damage: Vec<(i32, i32, i32, i32)> = (0..n_rects as usize)
        .map(|i| {
            let r = unsafe { *rects.add(i) };
            (r[0], r[1], r[2], r[3])
        })
        .collect();
    // A newer frame, or another page's first: the one still waited for is let go.
    drop_unfinished(view);
    // SAFETY: the buffer WebKit hands us; its fence is ours once taken.
    let fence = lib().optional.wpe_buffer_take_rendering_fence.and_then(|take| unsafe {
        let fd = take(buffer);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
    });
    match fence {
        Some(fence) if !readable(&fence) => wait_for(view, buffer, damage, fence) as Gboolean,
        // SAFETY: the buffer WebKit hands us, alive for this call.
        _ => unsafe { show(view, buffer, damage, None) },
    }
}

/// Whether `fence` is signaled (or cannot be waited on).
fn readable(fence: &OwnedFd) -> bool {
    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: std::ffi::c_short,
        revents: std::ffi::c_short,
    }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, timeout: c_int) -> c_int;
    }
    let mut p = PollFd { fd: fence.as_raw_fd(), events: G_IO_IN as std::ffi::c_short, revents: 0 };
    // SAFETY: one pollfd of ours, and no waiting.
    unsafe { poll(&mut p, 1, 0) != 0 }
}

/// Keeps `buffer` until `fence` says the GPU has drawn it, then shows it,
/// unless a newer frame came first. False: no such view.
fn wait_for(view: GPointer, buffer: GPointer, damage: Vec<(i32, i32, i32, i32)>, fence: OwnedFd) -> bool {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let known = with_slot(view, |slot| {
        // SAFETY: WebKit's buffer; the reference goes in drawn or drop_unfinished.
        unsafe { (lib().g_object_ref)(buffer) };
        slot.unfinished = Some(Unfinished { number, buffer, damage, commits: slot.commits });
    })
    .is_some();
    if !known {
        return false;
    }
    unsafe extern "C" fn drawn(_: c_int, _: c_uint, data: GPointer) -> Gboolean {
        // SAFETY: what is boxed below, alive until `free`.
        let (view, number, _) = unsafe { &*(data as *const (usize, u64, OwnedFd)) };
        // The view by its address, never dereferenced unless it is known and
        // waits for this very frame.
        let view = *view as GPointer;
        let frame = with_slot(view, |slot| slot.unfinished.take_if(|u| u.number == *number)).flatten();
        if let Some(u) = frame {
            // SAFETY: a buffer we hold a reference to, let go once shown (hold
            // took its own).
            unsafe {
                show(view, u.buffer, u.damage, Some(u.commits));
                (lib().g_object_unref)(u.buffer);
            }
        }
        0
    }
    unsafe extern "C" fn free(data: GPointer) {
        // SAFETY: the box made below, freed once; the fence closes with it.
        drop(unsafe { Box::from_raw(data as *mut (usize, u64, OwnedFd)) });
    }
    let fd = fence.as_raw_fd();
    let data = Box::into_raw(Box::new((view as usize, number, fence))) as GPointer;
    // SAFETY: a watch on this thread's main loop; the descriptor lives as long
    // as the watch, which ends at its first word.
    unsafe { (lib().g_unix_fd_add_full)(0, fd, G_IO_IN | G_IO_ERR | G_IO_HUP, drawn, data, free) };
    true
}

/// The frame still waited for, if any, given back to WebKit unshown.
fn drop_unfinished(view: GPointer) {
    if let Some(u) = with_slot(view, |slot| slot.unfinished.take()).flatten() {
        // SAFETY: this view's buffer, and the reference taken in wait_for.
        unsafe {
            (lib().wpe_view_buffer_released)(view, u.buffer);
            (lib().g_object_unref)(u.buffer);
        }
    }
}

/// Hands a finished frame to the view's host. `commits`: the commit it was
/// drawn after, if it waited (a page committed since has not drawn by it).
///
/// # Safety
/// `buffer` is a WPEBuffer of this view, alive for the call.
unsafe fn show(view: GPointer, buffer: GPointer, damage: Vec<(i32, i32, i32, i32)>, commits: Option<u32>) -> Gboolean {
    let lib = lib();
    // SAFETY: per the contract; the type check comes before any SHM call.
    unsafe {
        if (lib.g_type_check_instance_is_a)(buffer, (lib.wpe_buffer_dma_buf_get_type)()) != 0 {
            let n = (lib.wpe_buffer_dma_buf_get_n_planes)(buffer);
            let planes = (0..n)
                .map(|p| {
                    (
                        (lib.wpe_buffer_dma_buf_get_fd)(buffer, p),
                        (lib.wpe_buffer_dma_buf_get_offset)(buffer, p),
                        (lib.wpe_buffer_dma_buf_get_stride)(buffer, p),
                    )
                })
                .collect();
            let frame = GpuFrame {
                planes,
                width: (lib.wpe_buffer_get_width)(buffer).max(0) as u32,
                height: (lib.wpe_buffer_get_height)(buffer).max(0) as u32,
                format: (lib.wpe_buffer_dma_buf_get_format)(buffer),
                modifier: (lib.wpe_buffer_dma_buf_get_modifier)(buffer),
                damage,
            };
            return with_slot(view, |slot| {
                slot.drawn |= commits.is_none_or(|c| c == slot.commits);
                slot.size = (frame.width, frame.height);
                slot.host.gpu_frame(frame);
                hold(slot, buffer);
            })
            .is_some() as Gboolean;
        }
        if (lib.g_type_check_instance_is_a)(buffer, (lib.wpe_buffer_shm_get_type)()) == 0 {
            return 0;
        }
        let bytes = (lib.wpe_buffer_shm_get_data)(buffer);
        let mut len = 0usize;
        let data = (lib.g_bytes_get_data)(bytes, &mut len);
        let (w, h) = ((lib.wpe_buffer_get_width)(buffer), (lib.wpe_buffer_get_height)(buffer));
        let stride = (lib.wpe_buffer_shm_get_stride)(buffer);
        if data.is_null() || w <= 0 || h <= 0 || (stride as usize) * (h as usize) > len {
            return 0;
        }
        let frame =
            Frame { pixels: std::slice::from_raw_parts(data, len), width: w as u32, height: h as u32, stride, damage };
        with_slot(view, |slot| {
            slot.drawn |= commits.is_none_or(|c| c == slot.commits);
            slot.size = (frame.width, frame.height);
            slot.host.frame(frame);
            hold(slot, buffer);
        })
        .is_some() as Gboolean
    }
}

/// Keeps WebKit's buffer until the server has shown it (frame_done).
///
/// # Safety
/// `buffer` is the WPEBuffer WebKit just handed us for this slot's view.
unsafe fn hold(slot: &mut Slot, buffer: GPointer) {
    let lib = lib();
    // SAFETY: per the contract; references balanced in frame_done and forget.
    unsafe { (lib.g_object_ref)(buffer) };
    if !slot.pending.is_null() {
        // A newer frame before the last was shown: dropped unshown, as
        // WPE's headless view drops its pending one.
        // SAFETY: the reference taken when it was held.
        unsafe { (lib.g_object_unref)(slot.pending) };
    }
    slot.pending = buffer;
}

unsafe extern "C" fn view_set_cursor_from_name(view: GPointer, name: *const c_char) {
    if name.is_null() {
        return;
    }
    // SAFETY: a C string from WebKit.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    with_slot(view, |slot| slot.host.cursor(&name));
}

unsafe extern "C" fn toplevel_set_title(_: GPointer, _: *const c_char) {}

/// A page going fullscreen (or back): granted at once. The view's program
/// is told (the view's enter-fullscreen signal) and shows the view alone;
/// the size follows from its window.
unsafe extern "C" fn toplevel_set_fullscreen(top: GPointer, fullscreen: Gboolean) -> Gboolean {
    let state = wpe_enum::TOPLEVEL_STATE_ACTIVE | if fullscreen != 0 { wpe_enum::TOPLEVEL_STATE_FULLSCREEN } else { 0 };
    // SAFETY: our toplevel, which WebKit called this on.
    unsafe { (lib().wpe_toplevel_state_changed)(top, state) };
    1
}

unsafe extern "C" fn toplevel_resize(_: GPointer, _: c_int, _: c_int) -> Gboolean {
    // A page asking to resize its window: Vergence's server decides sizes.
    0
}

/// The platform: WebKit opened, our types registered, our display connected.
pub struct Platform {
    display: GPointer,
    /// The web context every view is made in: ours, with each page
    /// process's memory limits, or null (an older WebKit: its default).
    context: GPointer,
    /// The context of views without Protection (a program's choice): like
    /// `context` but without our extension; null when `context` has none.
    plain: GPointer,
    /// Our extension is in `context`'s page processes, looking up
    /// Protection's address table at this path.
    table: Option<std::path::PathBuf>,
}

/// Where our web process extension is: beside vergence-web as installed
/// (`web-extension/`), or (a build's target directory) its library beside
/// it, given a directory of its own in the session's runtime folder (WebKit
/// loads every library in the directory it is told).
fn extension_dir() -> Option<std::path::PathBuf> {
    const LIB: &str = "libvergence_web_extension.so";
    if let Some(d) = std::env::var_os("VERGENCE_WEB_EXTENSION_DIR") {
        return Some(d.into());
    }
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    let installed = here.join("web-extension");
    if installed.join(LIB).is_file() {
        return Some(installed);
    }
    let built = here.join(LIB);
    if !built.is_file() {
        return None;
    }
    let dir = runtime_dir()?.join("vergence-web-extension");
    std::fs::create_dir_all(&dir).ok()?;
    // A copy, not a link: the page processes' sandbox has this folder, not
    // the build's.
    let copy = dir.join(LIB);
    let _ = std::fs::remove_file(&copy);
    std::fs::copy(&built, &copy).ok()?;
    Some(dir)
}

/// The folder the page processes read Protection's table from: the
/// session's runtime folder (made at start, so the sandbox has it whatever
/// Protection does later; the kept table is copied in).
fn table_dir() -> Option<std::path::PathBuf> {
    Some(runtime_dir()?.join("vergence-web-table"))
}

/// The session's runtime folder, the only place the extension and its table
/// go: none, and there is no extension (Protection off). Never a shared
/// folder such as /tmp, where another user could make the folder first and
/// put a library of their own in it for the page processes to load.
fn runtime_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(std::path::PathBuf::from);
    if dir.is_none() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| eprintln!("vergence-web: no XDG_RUNTIME_DIR: pages without our extension (Protection off)"));
    }
    dir
}

/// Our extension given to `context`, with the table's folder let through
/// the page processes' sandbox. The table's path, if it was.
fn with_extension(context: GPointer) -> Option<std::path::PathBuf> {
    let o = &lib().optional;
    let (Some(dir_set), Some(sandbox), Some(_), Some(_)) = (
        o.webkit_web_context_set_web_process_extensions_directory,
        o.webkit_web_context_add_path_to_sandbox,
        o.webkit_web_context_send_message_to_all_extensions,
        o.webkit_web_context_set_web_process_extensions_initialization_user_data,
    ) else {
        return None;
    };
    let dir = extension_dir()?;
    let tables = table_dir()?;
    std::fs::create_dir_all(&tables).ok()?;
    let (Ok(d), Ok(t)) =
        (CString::new(dir.as_os_str().as_encoded_bytes()), CString::new(tables.as_os_str().as_encoded_bytes()))
    else {
        return None;
    };
    debug(&format!("Protection's table looked up by the extension in {}", dir.display()));
    // SAFETY: our context, before any page process is started; C strings.
    unsafe {
        dir_set(context, d.as_ptr());
        sandbox(context, t.as_ptr(), 1);
    }
    Some(tables.join("table"))
}

/// A web context whose page processes keep to memory.rs's page_limits:
/// caches dropped as one grows, ended past a quarter of the machine. Null
/// where this WebKit has no memory pressure settings (its default context
/// then serves).
fn memory_context() -> GPointer {
    let o = &lib().optional;
    let (Some(get_type), Some(new), Some(free), Some(limit), Some(conservative), Some(strict), Some(kill), Some(poll)) = (
        o.webkit_web_context_get_type,
        o.webkit_memory_pressure_settings_new,
        o.webkit_memory_pressure_settings_free,
        o.webkit_memory_pressure_settings_set_memory_limit,
        o.webkit_memory_pressure_settings_set_conservative_threshold,
        o.webkit_memory_pressure_settings_set_strict_threshold,
        o.webkit_memory_pressure_settings_set_kill_threshold,
        o.webkit_memory_pressure_settings_set_poll_interval,
    ) else {
        return std::ptr::null_mut();
    };
    let mut l = crate::memory::page_limits(crate::memory::machine().total);
    // Tests: a small limit (a runaway page on any machine).
    if let Some(mb) = std::env::var("VERGENCE_WEB_PAGE_LIMIT_MB").ok().and_then(|v| v.parse::<u32>().ok()) {
        l.limit_mb = mb.max(1);
    }
    let key = cstr("memory-pressure-settings");
    // SAFETY: settings made and set here (thresholds in WebKit's order:
    // conservative < strict < kill), given to the construct-only property
    // (the context copies them), then freed.
    unsafe {
        let s = new();
        limit(s, l.limit_mb as c_uint);
        conservative(s, l.conservative);
        strict(s, l.strict);
        kill(s, l.kill);
        poll(s, 5.0);
        let context = (lib().g_object_new)(get_type(), key.as_ptr(), s, std::ptr::null::<c_char>());
        free(s);
        context
    }
}

/// WebKit's caches sized for a web browser (WEBKIT_CACHE_MODEL_WEB_BROWSER):
/// pages kept for Back and resources in memory and on disk, as a browser
/// wants. WebKit's default for a new context already, set so it is not left
/// to a default.
fn browser_cache(context: GPointer) {
    const WEB_BROWSER: c_uint = 1;
    let o = &lib().optional;
    let (Some(default), Some(get), Some(set)) =
        (o.webkit_web_context_get_default, o.webkit_web_context_get_cache_model, o.webkit_web_context_set_cache_model)
    else {
        return;
    };
    // SAFETY: our context, or WebKit's default one, alive for the process.
    unsafe {
        let context = if context.is_null() { default() } else { context };
        if context.is_null() {
            return;
        }
        debug(&format!("cache model was {}, now {WEB_BROWSER} (web browser)", get(context)));
        set(context, WEB_BROWSER);
    }
}

/// Pages in the dark style or the light one (prefers-color-scheme: what a
/// site that has both shows): WPE's dark-mode setting on the primary display,
/// ours, which WebKit follows in every view as it changes. Nothing where this
/// WPE has no settings (before 2.48).
pub fn set_pages_dark(dark: bool) {
    let style = if dark { "dark" } else { "light" };
    let o = &lib().optional;
    let (Some(primary), Some(settings_of), Some(set)) =
        (o.wpe_display_get_primary, o.wpe_display_get_settings, o.wpe_settings_set_boolean)
    else {
        eprintln!("vergence-web: pages {style}: this WPE has no settings");
        return;
    };
    // SAFETY: WPE's primary display (ours, set when it connected) and its
    // own settings object; a C string; no error asked for.
    let done = unsafe {
        let display = primary();
        let settings = if display.is_null() { std::ptr::null_mut() } else { settings_of(display) };
        !settings.is_null()
            && set(
                settings,
                c"/wpe-platform/dark-mode".as_ptr(),
                dark as Gboolean,
                WPE_SETTINGS_SOURCE_APPLICATION,
                std::ptr::null_mut(),
            ) != 0
    };
    eprintln!("vergence-web: pages {style}{}", if done { "" } else { ": not set" });
}

/// WPESettingsSource's value for a setting the application makes.
const WPE_SETTINGS_SOURCE_APPLICATION: c_uint = 1;

/// Looks up `host`'s address ahead of a visit, into WebKit's own cache.
pub fn prefetch_dns(host: &str) {
    let Some(prefetch) = lib().optional.webkit_network_session_prefetch_dns else { return };
    let Ok(h) = CString::new(host) else { return };
    // SAFETY: WebKit's default session, alive for the process; a C string.
    unsafe {
        let session = (lib().webkit_network_session_get_default)();
        if !session.is_null() {
            prefetch(session, h.as_ptr());
        }
    }
}

impl Platform {
    pub fn new() -> Result<Platform, String> {
        if LIB.get().is_none() {
            let lib = Lib::open()?;
            let _ = LIB.set(lib);
        }
        let t = types()?;
        let lib = lib();
        // SAFETY: our display type, no properties.
        let display = unsafe { (lib.g_object_new)(t.display, std::ptr::null::<c_char>()) };
        let mut err: *mut GError = std::ptr::null_mut();
        // SAFETY: a display just made.
        if unsafe { (lib.wpe_display_connect)(display, &mut err) } == 0 {
            return Err(lib.take_error(err));
        }
        // WebKit's pasteboard reads the primary display's clipboard: ours.
        // SAFETY: a display just connected; WPE keeps its own reference.
        unsafe { (lib.wpe_display_set_primary)(display) };
        // A mouse and a keyboard: with none told, pages saw (pointer: fine)
        // and (hover: hover) false, as on a machine nobody sits at, and some
        // sites' checks for real people treat that as a robot.
        if let Some(set) = lib.optional.wpe_display_set_available_input_devices {
            // SAFETY: our display, just connected.
            unsafe { set(display, wpe_enum::AVAILABLE_INPUT_DEVICE_MOUSE | wpe_enum::AVAILABLE_INPUT_DEVICE_KEYBOARD) };
        }
        crate::page::watch_downloads();
        let context = memory_context();
        browser_cache(context);
        let table = (!context.is_null() && std::env::var_os("VERGENCE_WEB_NO_TABLE").is_none())
            .then(|| with_extension(context))
            .flatten();
        let plain = if table.is_some() { memory_context() } else { std::ptr::null_mut() };
        browser_cache(plain);
        Ok(Platform { display, context, plain, table })
    }

    /// Where the page processes read Protection's address table (None: they
    /// do not, and its addresses are WebKit's content rules too).
    pub fn table(&self) -> Option<&std::path::Path> {
        self.table.as_deref()
    }

    /// Protection's policy (vergence_web_extension::Policy's text) to every
    /// page process, and to those started from now on.
    pub fn set_protection_policy(&self, policy: &str) {
        let o = &lib().optional;
        let (true, Some(init), Some(send), Some(message), Some(string), Some(sink), Some(unref)) = (
            self.table.is_some(),
            o.webkit_web_context_set_web_process_extensions_initialization_user_data,
            o.webkit_web_context_send_message_to_all_extensions,
            o.webkit_user_message_new,
            o.g_variant_new_string,
            o.g_variant_ref_sink,
            o.g_variant_unref,
        ) else {
            return;
        };
        let (Ok(text), name) = (CString::new(policy), cstr(vergence_web_extension::POLICY)) else { return };
        // SAFETY: our context; a GVariant we hold (sunk) while the context
        // takes its own reference, then a floating one the message takes, and
        // the floating message the send takes.
        unsafe {
            let v = sink(string(text.as_ptr()));
            init(self.context, v);
            unref(v);
            send(self.context, message(name.as_ptr(), string(text.as_ptr())));
        }
    }

    /// A web view on our display, its wheel as the person chose,
    /// shown by `host`; its content manager `manager` (Protection's filters
    /// go there), or WebKit's own for it.
    pub fn web_view(&self, host: Box<dyn Host>, manager: Option<&crate::filters::Manager>) -> crate::WebView {
        let lib = lib();
        let key = cstr("display");
        let mkey = cstr("user-content-manager");
        // A view in our web context when there is one (its page processes
        // kept to their memory limits); the property list ends at the first
        // null name, so without one the context is left out.
        let ckey = cstr("web-context");
        let context = if manager.is_none() && !self.plain.is_null() { self.plain } else { self.context };
        let (ckey, context) =
            if context.is_null() { (std::ptr::null(), std::ptr::null_mut()) } else { (ckey.as_ptr(), context) };
        // SAFETY: WebKitWebView with its construct-only display, content
        // manager (the view keeps its own reference to it) and web context,
        // NULL-terminated.
        let web = unsafe {
            match manager {
                Some(m) => (lib.g_object_new)(
                    (lib.webkit_web_view_get_type)(),
                    key.as_ptr(),
                    self.display,
                    mkey.as_ptr(),
                    m.raw(),
                    ckey,
                    context,
                    std::ptr::null::<c_char>(),
                ),
                None => (lib.g_object_new)(
                    (lib.webkit_web_view_get_type)(),
                    key.as_ptr(),
                    self.display,
                    ckey,
                    context,
                    std::ptr::null::<c_char>(),
                ),
            }
        };
        // Every frame composited whole: with only the damaged parts redrawn,
        // what WebKit never paints (the band above the document under a
        // program's glass) keeps whatever a reused buffer last held (stale
        // rows). The rectangles that changed are still
        // told to the server.
        set_feature(web, "UseDamagingInformationForCompositing", false);
        // Pages at the screen's rate (refresh.rs), not the nearest to 60 that
        // divides it.
        set_feature(web, "PreferPageRenderingUpdatesNear60FPS", false);
        // Lab only: another user agent (VERGENCE_WEB_USER_AGENT), to see how a
        // site treats it; and in debugging, WebKit's own one noted.
        // SAFETY: the view's own settings object; WebKit copies the string.
        unsafe {
            let settings = (lib.webkit_web_view_get_settings)(web);
            if let (Ok(ua), Some(set)) =
                (std::env::var("VERGENCE_WEB_USER_AGENT"), lib.optional.webkit_settings_set_user_agent)
                && let Ok(c) = CString::new(ua)
            {
                set(settings, c.as_ptr());
            }
            if debugging()
                && let Some(get) = lib.optional.webkit_settings_get_user_agent
            {
                let ua = get(settings);
                if !ua.is_null() {
                    debug(&format!("user agent: {}", CStr::from_ptr(ua).to_string_lossy()));
                }
            }
        }
        // Debugging: the page's console (and the scriptlets' notes) on stdout.
        if debugging()
            && let Some(f) = lib.optional.webkit_settings_set_enable_write_console_messages_to_stdout
        {
            // SAFETY: the view's own settings object.
            unsafe { f((lib.webkit_web_view_get_settings)(web), 1) };
        }
        let view = crate::WebView::new(web);
        // Before it has a page: see set_smooth.
        view.set_smooth(smooth_scrolling());
        VIEWS.with(|v| {
            v.borrow_mut().insert(
                view.wpe_view() as usize,
                Slot {
                    host,
                    pending: std::ptr::null_mut(),
                    shown: std::ptr::null_mut(),
                    unfinished: None,
                    size: (0, 0),
                    commits: 0,
                    drawn: true,
                },
            )
        });
        view
    }
}

/// Whether a wheel's notch glides in pages (WebKit's own smooth scrolling)
/// or moves them at once, as desktop.toml's `[mouse]` `smooth-scroll` says;
/// never with reduced motion (vergence_widgets::motion has the same rule).
pub fn smooth_scrolling() -> bool {
    let desktop = vergence_config::effective();
    let on =
        |table: &str, key: &str| desktop.get(table).and_then(|t| t.get(key)).and_then(|v| v.as_bool()).unwrap_or(false);
    on("mouse", "smooth-scroll") && !on("appearance", "reduced-motion")
}

/// Turns one of WebKit's features (by its identifier) on or off for `web`;
/// nothing if this WebKit lacks the feature or the calls.
fn set_feature(web: GPointer, identifier: &str, on: bool) {
    let o = &lib().optional;
    let (Some(all), Some(len), Some(get), Some(unref), Some(id), Some(set)) = (
        o.webkit_settings_get_all_features,
        o.webkit_feature_list_get_length,
        o.webkit_feature_list_get,
        o.webkit_feature_list_unref,
        o.webkit_feature_get_identifier,
        o.webkit_settings_set_feature_enabled,
    ) else {
        return;
    };
    // SAFETY: WebKit's feature list, read and let go; the view's settings.
    unsafe {
        let list = all();
        if list.is_null() {
            return;
        }
        for i in 0..len(list) {
            let f = get(list, i);
            let name = id(f);
            if !name.is_null() && CStr::from_ptr(name).to_bytes() == identifier.as_bytes() {
                set((lib().webkit_web_view_get_settings)(web), f, on as Gboolean);
                break;
            }
        }
        unref(list);
    }
}

/// A new page committed in WPE view `view`: unless it draws within
/// BLANK_AFTER, the last page's picture gives way to a plain page.
pub(crate) fn committed(view: GPointer) {
    let Some(commits) = with_slot(view, |slot| {
        slot.commits = slot.commits.wrapping_add(1);
        slot.drawn = false;
        slot.commits
    }) else {
        return;
    };
    unsafe extern "C" fn due(data: GPointer) -> Gboolean {
        // SAFETY: the pair boxed below, alive until `free`.
        let &(view, commits) = unsafe { &*(data as *const (usize, u32)) };
        // The view by its address, never dereferenced: gone (or another in
        // its place, whose count differs), nothing is done.
        let size = with_slot(view as GPointer, |slot| {
            (slot.commits == commits && !slot.drawn && slot.size.0 > 0).then(|| {
                slot.drawn = true;
                slot.size
            })
        });
        if let Some(Some((w, h))) = size {
            debug(&format!("blank view {view:#x}: no frame {} ms after commit", BLANK_AFTER.as_millis()));
            with_slot(view as GPointer, |slot| slot.host.blank(w, h));
        }
        0
    }
    unsafe extern "C" fn free(data: GPointer) {
        // SAFETY: the box made below, freed once.
        drop(unsafe { Box::from_raw(data as *mut (usize, u32)) });
    }
    let data = Box::into_raw(Box::new((view as usize, commits))) as GPointer;
    // SAFETY: a timer on this thread's main loop; `free` lets the pair go.
    unsafe { (lib().g_timeout_add_full)(0, BLANK_AFTER.as_millis() as c_uint, due, data, free) };
}

/// The view is going: its host and the frames held for it are let go.
pub(crate) fn forget(view: GPointer) {
    let Some(slot) = VIEWS.with(|v| v.borrow_mut().remove(&(view as usize))) else { return };
    let lib = lib();
    for b in [slot.pending, slot.shown, slot.unfinished.map_or(std::ptr::null_mut(), |u| u.buffer)] {
        if !b.is_null() {
            // SAFETY: references taken in hold and wait_for.
            unsafe { (lib.g_object_unref)(b) };
        }
    }
}

/// The server showed the last frame: the one before it is released, this one
/// rendered, and WebKit may draw the next.
pub(crate) fn frame_done(view: GPointer) {
    debug(&format!("frame_done view {view:?}"));
    let lib = lib();
    // Taken out of the slot first: WebKit may draw again from inside these calls.
    let Some((released, rendered)) = with_slot(view, |slot| {
        if slot.pending.is_null() {
            return None;
        }
        let released = std::mem::replace(&mut slot.shown, slot.pending);
        slot.pending = std::ptr::null_mut();
        Some((released, slot.shown))
    })
    .flatten() else {
        return;
    };
    // SAFETY: buffers of this view; `released` loses the reference hold took
    // (`rendered` keeps its own, now as the one shown).
    unsafe {
        if !released.is_null() {
            (lib.wpe_view_buffer_released)(view, released);
            (lib.g_object_unref)(released);
        }
        (lib.wpe_view_buffer_rendered)(view, rendered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_sizes_match_wpe_2_54() {
        // WPE 2.54's headers; registration checks them against g_type_query.
        assert_eq!(class_size(DISPLAY_VFUNCS), 496);
        assert_eq!(class_size(VIEW_VFUNCS), 464);
        assert_eq!(class_size(TOPLEVEL_VFUNCS), 448);
    }

    #[test]
    fn vfunc_offsets() {
        assert_eq!(vfunc_offset(0), 136);
        assert_eq!(vfunc_offset(DISPLAY_CREATE_TOPLEVEL), 136 + 11 * 8);
    }
}
