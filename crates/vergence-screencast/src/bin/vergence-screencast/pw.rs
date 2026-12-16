//! The few parts of libpipewire the helper uses, each a function pointer
//! read with dlsym from the system's library (never linked), and the
//! structures it hands us, as pipewire/stream.h and spa/buffer/buffer.h
//! lay them out.

use std::ffi::{CString, c_char, c_int, c_void};

pub const STATE_ERROR: c_int = -1;
pub const STATE_PAUSED: c_int = 2;
pub const STATE_STREAMING: c_int = 3;
pub const ID_ANY: u32 = 0xffff_ffff;
/// spa_direction: a node that takes (the checks' reader, pw-watch), or gives.
#[allow(dead_code)]
pub const DIRECTION_INPUT: u32 = 0;
pub const DIRECTION_OUTPUT: u32 = 1;
// pw_stream_flags
pub const FLAG_MAP_BUFFERS: u32 = 1 << 2;
pub const FLAG_DRIVER: u32 = 1 << 3;

#[repr(C)]
pub struct Chunk {
    pub offset: u32,
    pub size: u32,
    pub stride: i32,
    pub flags: i32,
}

#[repr(C)]
pub struct Data {
    pub kind: u32,
    pub flags: u32,
    pub fd: i64,
    pub mapoffset: u32,
    pub maxsize: u32,
    pub data: *mut c_void,
    pub chunk: *mut Chunk,
}

#[repr(C)]
pub struct SpaBuffer {
    pub n_metas: u32,
    pub n_datas: u32,
    pub metas: *mut c_void,
    pub datas: *mut Data,
}

/// pw_buffer: only its first field is read.
#[repr(C)]
pub struct Buffer {
    pub buffer: *mut SpaBuffer,
}

type Cb<A> = Option<A>;

/// pw_stream_events, version 2.
#[repr(C)]
pub struct StreamEvents {
    pub version: u32,
    pub destroy: Cb<unsafe extern "C" fn(*mut c_void)>,
    pub state_changed: Cb<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    pub control_info: Cb<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    pub io_changed: Cb<unsafe extern "C" fn(*mut c_void, u32, *mut c_void, u32)>,
    pub param_changed: Cb<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    pub add_buffer: Cb<unsafe extern "C" fn(*mut c_void, *mut Buffer)>,
    pub remove_buffer: Cb<unsafe extern "C" fn(*mut c_void, *mut Buffer)>,
    pub process: Cb<unsafe extern "C" fn(*mut c_void)>,
    pub drained: Cb<unsafe extern "C" fn(*mut c_void)>,
    pub command: Cb<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    pub trigger_done: Cb<unsafe extern "C" fn(*mut c_void)>,
}

// SAFETY: a table of function pointers, never changed.
unsafe impl Sync for StreamEvents {}

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;
const PROT_READ: c_int = 1;
const MAP_SHARED: c_int = 1;

/// The shared pictures, mapped to read; null if they cannot be.
///
/// # Safety
/// `fd` is a descriptor of at least `len` bytes.
pub unsafe fn map(fd: c_int, len: usize) -> *const u8 {
    // SAFETY: as the caller says.
    let p = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_SHARED, fd, 0) };
    if p as isize == -1 { std::ptr::null() } else { p as *const u8 }
}

pub struct Pw {
    init: unsafe extern "C" fn(*mut c_int, *mut c_void),
    loop_new: unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void,
    loop_get_loop: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    loop_start: unsafe extern "C" fn(*mut c_void) -> c_int,
    loop_lock: unsafe extern "C" fn(*mut c_void),
    loop_unlock: unsafe extern "C" fn(*mut c_void),
    properties_new_string: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    stream_new_simple:
        unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *const StreamEvents, *mut c_void) -> *mut c_void,
    connect: unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const *const c_void, u32) -> c_int,
    pub update_params: unsafe extern "C" fn(*mut c_void, *const *const c_void, u32) -> c_int,
    pub node_id: unsafe extern "C" fn(*mut c_void) -> u32,
    pub dequeue: unsafe extern "C" fn(*mut c_void) -> *mut Buffer,
    pub queue: unsafe extern "C" fn(*mut c_void, *mut Buffer) -> c_int,
    pub trigger: unsafe extern "C" fn(*mut c_void) -> c_int,
}

// SAFETY: function pointers into a library loaded for the process's life.
unsafe impl Send for Pw {}

impl Pw {
    /// The system's libpipewire, or what is missing.
    // Each transmute's target is its field's type, which spells out the C
    // signature once; annotating each call would say it twice.
    #[allow(clippy::missing_transmute_annotations)]
    pub fn load() -> Result<Pw, String> {
        let name = CString::new("libpipewire-0.3.so.0").unwrap();
        // SAFETY: a C string; the library's constructors are PipeWire's own.
        let h = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        if h.is_null() {
            return Err("libpipewire (PipeWire's library)".into());
        }
        let sym = |n: &str| -> Result<*mut c_void, String> {
            let c = CString::new(n).unwrap();
            // SAFETY: a live handle and a C string.
            let p = unsafe { dlsym(h, c.as_ptr()) };
            if p.is_null() { Err(format!("libpipewire without {n}")) } else { Ok(p) }
        };
        // SAFETY: each pointer is the function of that name, whose C
        // signature the field's type gives (pipewire/*.h).
        unsafe {
            Ok(Pw {
                init: std::mem::transmute::<*mut c_void, _>(sym("pw_init")?),
                loop_new: std::mem::transmute::<*mut c_void, _>(sym("pw_thread_loop_new")?),
                loop_get_loop: std::mem::transmute::<*mut c_void, _>(sym("pw_thread_loop_get_loop")?),
                loop_start: std::mem::transmute::<*mut c_void, _>(sym("pw_thread_loop_start")?),
                loop_lock: std::mem::transmute::<*mut c_void, _>(sym("pw_thread_loop_lock")?),
                loop_unlock: std::mem::transmute::<*mut c_void, _>(sym("pw_thread_loop_unlock")?),
                properties_new_string: std::mem::transmute::<*mut c_void, _>(sym("pw_properties_new_string")?),
                stream_new_simple: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_new_simple")?),
                connect: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_connect")?),
                update_params: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_update_params")?),
                node_id: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_get_node_id")?),
                dequeue: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_dequeue_buffer")?),
                queue: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_queue_buffer")?),
                trigger: std::mem::transmute::<*mut c_void, _>(sym("pw_stream_trigger_process")?),
            })
        }
    }

    /// # Safety
    /// `tl` is a started thread loop.
    pub unsafe fn lock(&self, tl: *mut c_void) {
        // SAFETY: as the caller says.
        unsafe { (self.loop_lock)(tl) }
    }

    /// # Safety
    /// `tl` is a thread loop this thread has locked.
    pub unsafe fn unlock(&self, tl: *mut c_void) {
        // SAFETY: as the caller says.
        unsafe { (self.loop_unlock)(tl) }
    }
}

/// The helper's node: a video source a reader can be linked to, named as
/// tools show it.
pub const SOURCE: &str =
    "media.class=Video/Source media.role=Screen node.name=vergence-screencast node.description=\"Vergence screen\"";

/// A stream made and connected (`direction`, `flags`), offering `format`,
/// on a thread loop not yet started ([`run`]): the loop and the stream.
///
/// # Safety
/// `data` is what the callbacks in `events` take, alive for the process.
#[allow(clippy::too_many_arguments)]
pub unsafe fn start(
    pw: &Pw,
    data: *mut c_void,
    events: &'static StreamEvents,
    format: &[u8],
    props: &str,
    direction: u32,
    flags: u32,
    target: u32,
) -> Result<(*mut c_void, *mut c_void), String> {
    let name = CString::new("vergence-screencast").unwrap();
    let props = CString::new(props).map_err(|e| e.to_string())?;
    // SAFETY: the library's documented sequence: init, a thread loop, a
    // stream on its loop, connected under its lock, then the loop started.
    unsafe {
        (pw.init)(std::ptr::null_mut(), std::ptr::null_mut());
        let tl = (pw.loop_new)(name.as_ptr(), std::ptr::null());
        if tl.is_null() {
            return Err("a PipeWire thread loop".into());
        }
        let lp = (pw.loop_get_loop)(tl);
        let p = (pw.properties_new_string)(props.as_ptr());
        let stream = (pw.stream_new_simple)(lp, name.as_ptr(), p, events, data);
        if stream.is_null() {
            return Err("a PipeWire stream".into());
        }
        // The callbacks read `stream` from Shared, set by the caller after
        // this returns: none runs before the loop starts below.
        let params = [format.as_ptr() as *const c_void];
        let r = (pw.connect)(stream, direction, target, flags, params.as_ptr(), 1);
        if r < 0 {
            return Err(format!("a PipeWire running for this session (error {r})"));
        }
        Ok((tl, stream))
    }
}

/// The loop started: callbacks begin. Separate from [`start`] so the
/// stream is in Shared first.
///
/// # Safety
/// `tl` is the thread loop [`start`] made.
pub unsafe fn run(pw: &Pw, tl: *mut c_void) -> Result<(), String> {
    // SAFETY: as the caller says.
    if unsafe { (pw.loop_start)(tl) } < 0 { Err("PipeWire's thread".into()) } else { Ok(()) }
}
