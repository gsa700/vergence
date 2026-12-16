//! The GStreamer calls the recording helper needs beyond the playing
//! helper's binding (gst.rs, shared): found with dlsym in the libraries
//! gst.rs loaded already (they are loaded globally), so nothing is opened
//! twice. Also the one structure head written into (GstBuffer's times) and
//! the C library's mmap.

use std::ffi::{CString, c_char, c_int, c_uint, c_void};

use crate::gst::{GError, MiniObject, P};

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    pub fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
}

pub const PROT_READ: c_int = 1;
pub const MAP_SHARED: c_int = 1;
pub const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

/// GstMemoryFlags' read-only (GST_MINI_OBJECT_FLAG_LOCK_READONLY).
pub const MEMORY_FLAG_READONLY: c_uint = 1 << 1;

/// The head of GstBuffer (gstbuffer.h), as far as its times: part of its ABI
/// (GST_BUFFER_PTS is a macro over it).
#[repr(C)]
pub struct BufferHead {
    pub mini_object: MiniObject,
    pub pool: P,
    pub pts: u64,
    pub dts: u64,
    pub duration: u64,
}

pub type Notify = Option<unsafe extern "C" fn(*mut c_void)>;
type WrappedFull = unsafe extern "C" fn(c_uint, *mut c_void, usize, usize, usize, *mut c_void, Notify) -> P;
type PushBuffer = unsafe extern "C" fn(P, P) -> c_int;
type EndOfStream = unsafe extern "C" fn(P) -> c_int;
type TimedPopFiltered = unsafe extern "C" fn(P, u64, c_uint) -> P;
type ParseLaunch = unsafe extern "C" fn(*const c_char, *mut *mut GError) -> P;
type SendEvent = unsafe extern "C" fn(P, P) -> c_int;
type NewEos = unsafe extern "C" fn() -> P;

pub struct More {
    pub gst_buffer_new_wrapped_full: WrappedFull,
    pub gst_app_src_push_buffer: PushBuffer,
    pub gst_app_src_end_of_stream: EndOfStream,
    pub gst_bus_timed_pop_filtered: TimedPopFiltered,
    pub gst_parse_launch: ParseLaunch,
    pub gst_element_send_event: SendEvent,
    pub gst_event_new_eos: NewEos,
}

// SAFETY: function pointers into libraries that stay loaded.
unsafe impl Send for More {}
unsafe impl Sync for More {}

fn find(name: &str) -> Result<*mut c_void, String> {
    let n = CString::new(name).expect("name");
    // SAFETY: dlsym over every loaded library (RTLD_DEFAULT is null) with a
    // C string; the result is checked.
    let p = unsafe { dlsym(std::ptr::null_mut(), n.as_ptr()) };
    if p.is_null() { Err(format!("{name} not found in GStreamer")) } else { Ok(p) }
}

/// A call by its C name, as the type written for it.
macro_rules! call {
    ($name:literal as $ty:ty) => {
        // SAFETY: the symbol is the C function of that name, whose signature
        // is the one written in its type.
        unsafe { std::mem::transmute::<*mut c_void, $ty>(find($name)?) }
    };
}

impl More {
    /// After `Gst::load`, which loads the libraries these are in.
    pub fn find() -> Result<More, String> {
        Ok(More {
            gst_buffer_new_wrapped_full: call!("gst_buffer_new_wrapped_full" as WrappedFull),
            gst_app_src_push_buffer: call!("gst_app_src_push_buffer" as PushBuffer),
            gst_app_src_end_of_stream: call!("gst_app_src_end_of_stream" as EndOfStream),
            gst_bus_timed_pop_filtered: call!("gst_bus_timed_pop_filtered" as TimedPopFiltered),
            gst_parse_launch: call!("gst_parse_launch" as ParseLaunch),
            gst_element_send_event: call!("gst_element_send_event" as SendEvent),
            gst_event_new_eos: call!("gst_event_new_eos" as NewEos),
        })
    }
}
