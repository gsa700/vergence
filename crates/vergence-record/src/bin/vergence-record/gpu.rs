//! Pictures straight from the graphics chip (recording milestone 2,
//! step 3): the server's ring of dmabufs taken as GStreamer DMA memory and
//! converted on the chip (the va plugin's postproc) on their way to its
//! encoder, so a picture never crosses the processor.
//!
//! - [`offer`]: what the chosen encoder's device imports, read from its
//!   postproc's input caps at run time (an Intel chip's takes RGB only in
//!   its own tiled layout, not linear), for Ready. None where there is no
//!   postproc (some laptop chips have none): the pictures then go through
//!   shared memory as before.
//! - [`receive`]: the Buffers message on descriptor 5, its dmabufs with it
//!   (SCM_RIGHTS).
//! - [`Ring::import`]: each buffer wrapped once, then one picture tried
//!   through the postproc before Imported(Ok) is said.
//! - [`Ring::buffer`]: a GStreamer buffer for a ring buffer, at a time,
//!   its release told as a slot's is.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use crate::gst::{GError, Gst, P, c};
use vergence_record::proto::{self, Buffers, Gpu, Plane};

/// The descriptor the server gives for the Buffers message.
const RING_FD: RawFd = 5;
/// Where it is kept once claimed: high, out of the way of the descriptors
/// GStreamer and its plugins open (the sound server's socket took 5 when
/// it was left open, and the ring's thread read the sound's messages).
const RING_KEPT: RawFd = 100;

/// Descriptor 5 moved aside, if the server gave a socket there.
static RING_SOCK: std::sync::OnceLock<Option<OwnedFd>> = std::sync::OnceLock::new();

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn recvmsg(fd: c_int, msg: *mut MsgHdr, flags: c_int) -> isize;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;
const SEEK_END: c_int = 2;
const F_DUPFD_CLOEXEC: c_int = 1030;
const SOL_SOCKET: c_int = 1;
const SCM_RIGHTS: c_int = 1;
const MSG_CMSG_CLOEXEC: c_int = 0x4000_0000;
/// GstFdMemoryFlags' don't-close: the ring's descriptors are ours.
const FD_MEMORY_FLAG_DONT_CLOSE: c_uint = 1 << 2;

#[repr(C)]
struct IoVec {
    base: *mut c_void,
    len: usize,
}

/// struct msghdr on Linux (glibc and musl, 64-bit).
#[repr(C)]
struct MsgHdr {
    name: *mut c_void,
    namelen: u32,
    iov: *mut IoVec,
    iovlen: usize,
    control: *mut c_void,
    controllen: usize,
    flags: c_int,
}

type Notify = Option<unsafe extern "C" fn(*mut c_void, P)>;
type AllocatorNew = unsafe extern "C" fn() -> P;
type AllocWithFlags = unsafe extern "C" fn(P, c_int, usize, c_uint) -> P;
type FormatFromString = unsafe extern "C" fn(*const c_char) -> c_int;
type AddVideoMetaFull = unsafe extern "C" fn(P, c_uint, c_int, c_uint, c_uint, c_uint, *const usize, *const c_int) -> P;
type BufferNew = unsafe extern "C" fn() -> P;
type AppendMemory = unsafe extern "C" fn(P, P);
type MiniRef = unsafe extern "C" fn(P) -> P;
type WeakRef = unsafe extern "C" fn(P, Notify, *mut c_void);
type StaticPad = unsafe extern "C" fn(P, *const c_char) -> P;
type QueryCaps = unsafe extern "C" fn(P, P) -> P;
type CapsToString = unsafe extern "C" fn(P) -> *mut c_char;

/// The calls beyond gst.rs's and more.rs's: GStreamer's allocators and
/// video libraries (loaded here), and a few of core's.
pub struct Calls {
    dmabuf_allocator_new: AllocatorNew,
    dmabuf_allocator_alloc_with_flags: AllocWithFlags,
    video_format_from_string: FormatFromString,
    buffer_add_video_meta_full: AddVideoMetaFull,
    buffer_new: BufferNew,
    buffer_append_memory: AppendMemory,
    mini_object_ref: MiniRef,
    mini_object_weak_ref: WeakRef,
    element_get_static_pad: StaticPad,
    pad_query_caps: QueryCaps,
    caps_to_string: CapsToString,
}

// SAFETY: function pointers into libraries that stay loaded.
unsafe impl Send for Calls {}
unsafe impl Sync for Calls {}

fn sym(name: &str) -> Result<*mut c_void, String> {
    let n = CString::new(name).expect("name");
    // SAFETY: dlsym over every loaded library with a C string; checked.
    let p = unsafe { dlsym(std::ptr::null_mut(), n.as_ptr()) };
    if p.is_null() { Err(format!("{name} not found")) } else { Ok(p) }
}

macro_rules! call {
    ($name:literal as $ty:ty) => {
        // SAFETY: the symbol is the C function of that name, whose signature
        // is the type written for it.
        unsafe { std::mem::transmute::<*mut c_void, $ty>(sym($name)?) }
    };
}

impl Calls {
    /// After Gst::load: the allocators and video libraries opened here.
    pub fn find() -> Result<Calls, String> {
        for lib in ["libgstallocators-1.0.so.0", "libgstvideo-1.0.so.0"] {
            let n = c(lib);
            // SAFETY: dlopen with a C string; checked.
            if unsafe { dlopen(n.as_ptr(), RTLD_NOW | RTLD_GLOBAL) }.is_null() {
                return Err(format!("{lib} is not installed"));
            }
        }
        Ok(Calls {
            dmabuf_allocator_new: call!("gst_dmabuf_allocator_new" as AllocatorNew),
            dmabuf_allocator_alloc_with_flags: call!("gst_dmabuf_allocator_alloc_with_flags" as AllocWithFlags),
            video_format_from_string: call!("gst_video_format_from_string" as FormatFromString),
            buffer_add_video_meta_full: call!("gst_buffer_add_video_meta_full" as AddVideoMetaFull),
            buffer_new: call!("gst_buffer_new" as BufferNew),
            buffer_append_memory: call!("gst_buffer_append_memory" as AppendMemory),
            mini_object_ref: call!("gst_mini_object_ref" as MiniRef),
            mini_object_weak_ref: call!("gst_mini_object_weak_ref" as WeakRef),
            element_get_static_pad: call!("gst_element_get_static_pad" as StaticPad),
            pad_query_caps: call!("gst_pad_query_caps" as QueryCaps),
            caps_to_string: call!("gst_caps_to_string" as CapsToString),
        })
    }
}

/// The postproc element on the encoder's device: the va plugin names the
/// first device's elements "va…" and another's "varenderD129…".
pub fn postproc_for(encoder: &str) -> Option<String> {
    let rest = encoder.strip_prefix("va")?;
    if let Some(after) = rest.strip_prefix("renderD") {
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        return Some(format!("varenderD{digits}postproc"));
    }
    Some("vapostproc".into())
}

/// The DRM fourccs of four-byte RGB, in the order offered: the server's
/// own XRGB8888 and its alpha twin first, the red-first pair after.
const RGB32: [&str; 4] = ["XR24", "AR24", "XB24", "AB24"];

/// From an element's input caps, as GStreamer writes them, the four-byte
/// RGB `drm-format` entries: (fourcc, modifier); no modifier is linear.
pub fn rgb32_formats(caps: &str) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    for part in caps.split(|c: char| c == ',' || c == '{' || c == '}' || c.is_whitespace()) {
        let part = part.trim().trim_start_matches("(string)").trim_matches('"');
        let part = part.strip_prefix("drm-format=").unwrap_or(part);
        let (name, modifier) = match part.split_once(':') {
            Some((n, m)) => match u64::from_str_radix(m.trim_start_matches("0x"), 16) {
                Ok(m) => (n, m),
                Err(_) => continue,
            },
            None => (part, proto::MODIFIER_LINEAR),
        };
        if RGB32.contains(&name) {
            let fourcc = u32::from_le_bytes(name.as_bytes().try_into().unwrap_or([0; 4]));
            if !out.contains(&(fourcc, modifier)) {
                out.push((fourcc, modifier));
            }
        }
    }
    let rank = |f: &(u32, u64)| {
        RGB32.iter().position(|n| u32::from_le_bytes(n.as_bytes().try_into().unwrap_or([0; 4])) == f.0)
    };
    out.sort_by_key(rank);
    out
}

/// The drm-format caps value for a fourcc and modifier ("AR24:0x0100000000000002",
/// or "XR24" alone when linear).
pub fn drm_format(fourcc: u32, modifier: u64) -> String {
    let name = String::from_utf8_lossy(&fourcc.to_le_bytes()).into_owned();
    if modifier == proto::MODIFIER_LINEAR { name } else { format!("{name}:0x{modifier:016x}") }
}

/// A ring in a format and layout the offer named, or why not, in words
/// that say what would do (a chip that reads RGB only in its own tiled
/// layout otherwise fails with GStreamer's "Internal data stream error").
pub fn in_offer(ring: &Buffers, offered: &[(u32, u64)]) -> Result<(), String> {
    if offered.contains(&(ring.fourcc, ring.modifier)) {
        return Ok(());
    }
    let said = |f: u32, m: u64| {
        if m == proto::MODIFIER_LINEAR { format!("{} linear", drm_format(f, m)) } else { drm_format(f, m) }
    };
    let takes: Vec<String> = offered.iter().map(|&(f, m)| said(f, m)).collect();
    Err(format!(
        "the ring is {}, which the graphics chip does not read; it takes {}",
        said(ring.fourcc, ring.modifier),
        takes.join(", ")
    ))
}

/// What the encoder `encoder` (a va one) would take as GPU buffers: its
/// device and the RGB formats its postproc imports. None if any part is
/// missing (no postproc, no DMA input, no device path).
pub fn offer(gst: &Gst, calls: &Calls, encoder: &str) -> Option<(Gpu, String)> {
    let pp = postproc_for(encoder)?;
    let make = |name: &str| {
        let n = c(name);
        // SAFETY: a C string; the element is ours, unreferenced below.
        unsafe { (gst.core.gst_element_factory_make)(n.as_ptr(), std::ptr::null()) }
    };
    let post = make(&pp);
    if post.is_null() {
        return None;
    }
    let sink = c("sink");
    // SAFETY: a live element and pad; the caps' string is GLib's, freed.
    let formats = unsafe {
        let pad = (calls.element_get_static_pad)(post, sink.as_ptr());
        let caps = if pad.is_null() { std::ptr::null_mut() } else { (calls.pad_query_caps)(pad, std::ptr::null_mut()) };
        let text = if caps.is_null() { None } else { gst.take_string((calls.caps_to_string)(caps)) };
        if !caps.is_null() {
            (gst.core.gst_mini_object_unref)(caps);
        }
        if !pad.is_null() {
            (gst.core.gst_object_unref)(pad);
        }
        text.map(|t| rgb32_formats(&t)).unwrap_or_default()
    };
    // The device: the postproc's own (the encoder's, the va plugin naming
    // both for it).
    let mut path: *mut c_char = std::ptr::null_mut();
    let key = c("device-path");
    // SAFETY: a string property, ours to free.
    unsafe { (gst.core.g_object_get)(post, key.as_ptr(), &mut path as *mut *mut c_char, std::ptr::null::<c_char>()) };
    let node = gst.take_string(path);
    unsafe { (gst.core.gst_object_unref)(post) };
    let node = node.filter(|n| n.starts_with("/dev/dri/"))?;
    if formats.is_empty() {
        return None;
    }
    Some((Gpu { node, formats }, pp))
}

/// Whether the server gave a descriptor 5 at all (an older one does not).
pub fn ring_fd_open() -> bool {
    ring_fd().is_some()
}

fn ring_fd() -> Option<RawFd> {
    RING_SOCK.get().and_then(|f| f.as_ref()).map(|f| f.as_raw_fd())
}

/// First thing in main, before GStreamer opens anything: descriptor 5, if
/// it is a socket (the server's), moved high and 5 closed. Anything else
/// there is left alone and no ring is offered.
pub fn claim_ring_fd() {
    use std::os::unix::fs::FileTypeExt;
    // /proc's link stats the descriptor itself (a socket's shows as one).
    let socket = std::fs::metadata(format!("/proc/self/fd/{RING_FD}")).is_ok_and(|m| m.file_type().is_socket());
    let kept = if socket {
        // SAFETY: duplicates a descriptor we were given, then closes the
        // original; the copy is owned from here.
        unsafe {
            let fd = fcntl(RING_FD, F_DUPFD_CLOEXEC, RING_KEPT);
            close(RING_FD);
            (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
        }
    } else {
        None
    };
    let _ = RING_SOCK.set(kept);
}

/// The Buffers message from descriptor 5 and its dmabufs; None when the
/// server closed it without sending one (it chose shared memory).
pub fn receive() -> Result<Option<(Buffers, Vec<OwnedFd>)>, String> {
    let mut head = [0u8; 5];
    // Room for 32 descriptors' worth of SCM_RIGHTS (16-byte header, 4 each).
    let mut control = [0u64; 24];
    let mut iov = IoVec { base: head.as_mut_ptr() as *mut c_void, len: head.len() };
    let mut msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: control.as_mut_ptr() as *mut c_void,
        controllen: std::mem::size_of_val(&control),
        flags: 0,
    };
    // SAFETY: a valid msghdr whose buffers live through the call.
    let fd = ring_fd().ok_or("no ring socket")?;
    let n = unsafe { recvmsg(fd, &mut msg, MSG_CMSG_CLOEXEC) };
    if n == 0 {
        return Ok(None);
    }
    if n < 0 {
        return Err(format!("the ring's socket: {}", std::io::Error::last_os_error()));
    }
    // The descriptors, from the control messages.
    let mut fds = Vec::new();
    let mut at = 0usize;
    let bytes = msg.controllen;
    let base = control.as_ptr() as *const u8;
    while at + 16 <= bytes {
        // SAFETY: within the control buffer the kernel filled.
        let (len, level, kind) = unsafe {
            (
                std::ptr::read_unaligned(base.add(at) as *const usize),
                std::ptr::read_unaligned(base.add(at + 8) as *const c_int),
                std::ptr::read_unaligned(base.add(at + 12) as *const c_int),
            )
        };
        if len < 16 || at + len > bytes {
            break;
        }
        if level == SOL_SOCKET && kind == SCM_RIGHTS {
            for i in 0..(len - 16) / 4 {
                // SAFETY: a descriptor the kernel gave us, owned from here.
                let fd = unsafe { std::ptr::read_unaligned(base.add(at + 16 + 4 * i) as *const c_int) };
                fds.push(unsafe { OwnedFd::from_raw_fd(fd) });
            }
        }
        at += (len + 7) & !7;
    }
    // The rest of the head, then the body, by plain reads.
    let mut got = n as usize;
    while got < head.len() {
        got += read_some(&mut head[got..])?;
    }
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > proto::MAX_BODY {
        return Err("the ring's message is too long".into());
    }
    let mut body = vec![0u8; len];
    let mut got = 0;
    while got < len {
        got += read_some(&mut body[got..])?;
    }
    let ring = Buffers::decode(head[0], &body).ok_or("the ring's message is not understood")?;
    if fds.len() != ring.fds() {
        return Err(format!("the ring came with {} descriptors, not {}", fds.len(), ring.fds()));
    }
    Ok(Some((ring, fds)))
}

fn read_some(buf: &mut [u8]) -> Result<usize, String> {
    // SAFETY: a buffer of that length.
    let Some(fd) = ring_fd() else { return Err("no ring socket".into()) };
    let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
    if n <= 0 {
        return Err("the ring's socket closed part way".into());
    }
    Ok(n as usize)
}

/// The imported ring: each buffer's planes as GStreamer memory, kept with
/// their descriptors for the recording's life.
pub struct Ring {
    calls: &'static Calls,
    /// GStreamer's unref for the memories, given back when the ring goes.
    unref: unsafe extern "C" fn(P),
    /// Per buffer: its planes' memories (one reference each, the ring's).
    memories: Vec<Vec<P>>,
    planes: Vec<Vec<Plane>>,
    width: u32,
    height: u32,
    format: c_int,
    /// The appsrc caps for it.
    pub caps: String,
    _fds: Vec<OwnedFd>,
}

// SAFETY: GstMemory is reference counted and made to cross threads; the
// ring is handed from the thread that imports it to the one that pushes.
unsafe impl Send for Ring {}

impl Ring {
    /// Each buffer wrapped, then one picture tried through `postproc` into
    /// NV12 on the chip: a ring its device cannot read is refused here, not
    /// in the middle of a recording.
    pub fn import(
        gst: &Gst,
        more: &crate::more::More,
        calls: &'static Calls,
        postproc: &str,
        ring: Buffers,
        fds: Vec<OwnedFd>,
    ) -> Result<Ring, String> {
        let dma = c("DMA_DRM");
        // SAFETY: a C string.
        let format = unsafe { (calls.video_format_from_string)(dma.as_ptr()) };
        if format <= 0 {
            return Err("this GStreamer has no DMA_DRM format (1.24 or later is needed)".into());
        }
        /// The allocator, given back on every way out.
        struct Allocator(P, unsafe extern "C" fn(P));
        impl Drop for Allocator {
            fn drop(&mut self) {
                // SAFETY: our allocator's reference, given back once.
                unsafe { (self.1)(self.0) };
            }
        }
        // SAFETY: a new allocator, ours.
        let allocator = unsafe { (calls.dmabuf_allocator_new)() };
        if allocator.is_null() {
            return Err("no dmabuf allocator".into());
        }
        let allocator = Allocator(allocator, gst.core.gst_object_unref);
        // Filled as the buffers are wrapped: a refusal part way gives back
        // what was wrapped (Ring's drop) instead of leaving it.
        let mut r = Ring {
            calls,
            unref: gst.core.gst_mini_object_unref,
            memories: Vec::new(),
            planes: ring.buffers.clone(),
            width: ring.width,
            height: ring.height,
            format,
            caps: String::new(),
            _fds: Vec::new(),
        };
        let mut next = fds.iter();
        for planes in &ring.buffers {
            r.memories.push(Vec::new());
            for p in planes {
                let fd = next.next().ok_or("too few descriptors")?;
                // SAFETY: the dmabuf's size by seeking its end (dmabufs allow it).
                let size = unsafe { lseek(fd.as_raw_fd(), 0, SEEK_END) };
                if size <= 0 {
                    return Err("a buffer of no size".into());
                }
                // The encoder's device reads each plane where its offset says:
                // it must lie inside its buffer (a linear picture's every row).
                if !plane_fits(p, size as u64, ring.width, ring.height, ring.modifier, planes.len()) {
                    return Err("a plane outside its buffer".into());
                }
                // SAFETY: wraps the descriptor without taking it (DONT_CLOSE:
                // the ring keeps it); the memory is ours.
                let mem = unsafe {
                    (calls.dmabuf_allocator_alloc_with_flags)(
                        allocator.0,
                        fd.as_raw_fd(),
                        size as usize,
                        FD_MEMORY_FLAG_DONT_CLOSE,
                    )
                };
                if mem.is_null() {
                    return Err("a buffer could not be wrapped".into());
                }
                if let Some(last) = r.memories.last_mut() {
                    last.push(mem);
                }
            }
        }
        drop(allocator);
        r.caps = format!(
            "video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format={},width={},height={},framerate=60/1",
            drm_format(ring.fourcc, ring.modifier),
            ring.width,
            ring.height
        );
        r._fds = fds;
        r.trial(gst, more, postproc)?;
        Ok(r)
    }

    /// A GStreamer buffer for ring buffer `index` at `ns`; its release
    /// (the encoder done with it) calls `released` with the index.
    pub fn buffer(&self, index: usize, ns: u64, released: Option<unsafe extern "C" fn(*mut c_void, P)>) -> Option<P> {
        let mems = self.memories.get(index)?;
        let planes = self.planes.get(index)?;
        let c = self.calls;
        // SAFETY: a new buffer, ours; each memory referenced again for it.
        unsafe {
            let b = (c.buffer_new)();
            if b.is_null() {
                return None;
            }
            for &m in mems {
                (c.buffer_append_memory)(b, (c.mini_object_ref)(m));
            }
            let mut offsets = [0usize; 4];
            let mut strides: [c_int; 4] = [0; 4];
            for (i, p) in planes.iter().take(4).enumerate() {
                offsets[i] = p.offset as usize;
                strides[i] = p.stride as c_int;
            }
            (c.buffer_add_video_meta_full)(
                b,
                0,
                self.format,
                self.width,
                self.height,
                planes.len() as c_uint,
                offsets.as_ptr(),
                strides.as_ptr(),
            );
            (*(b as *mut crate::more::BufferHead)).pts = ns;
            if released.is_some() {
                (c.mini_object_weak_ref)(b, released, index as *mut c_void);
            }
            Some(b)
        }
    }

    /// One picture of the ring through the postproc to NV12 on the chip.
    fn trial(&self, gst: &Gst, more: &crate::more::More, postproc: &str) -> Result<(), String> {
        let desc = c(&format!(
            "appsrc name=src is-live=true format=time caps=\"{}\" ! {postproc} ! video/x-raw(memory:VAMemory),format=NV12 ! fakesink",
            self.caps
        ));
        let mut err: *mut GError = std::ptr::null_mut();
        // SAFETY: a C string and an error slot.
        let pipeline = unsafe { (more.gst_parse_launch)(desc.as_ptr(), &mut err) };
        if pipeline.is_null() || !err.is_null() {
            let why = gst.take_error(err);
            if !pipeline.is_null() {
                unsafe { (gst.core.gst_object_unref)(pipeline) };
            }
            return Err(format!("the postproc pipeline: {why}"));
        }
        let name = c("src");
        let src = unsafe { (gst.core.gst_bin_get_by_name)(pipeline, name.as_ptr()) };
        let ok = !src.is_null()
            && unsafe { (gst.core.gst_element_set_state)(pipeline, crate::gst::STATE_PLAYING) } != 0
            && self
                .buffer(0, 0, None)
                .is_some_and(|b| unsafe { (more.gst_app_src_push_buffer)(src, b) } == crate::gst::FLOW_OK)
            && unsafe { (more.gst_app_src_end_of_stream)(src) } == crate::gst::FLOW_OK;
        let r = if ok {
            crate::wait_end(gst, more, pipeline, 10_000_000_000)
        } else {
            Err("the trial did not start".into())
        };
        unsafe {
            (gst.core.gst_element_set_state)(pipeline, crate::gst::STATE_NULL);
            if !src.is_null() {
                (gst.core.gst_object_unref)(src);
            }
            (gst.core.gst_object_unref)(pipeline);
        }
        r.map_err(|why| format!("the graphics chip would not read the ring: {why}"))
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        for &m in self.memories.iter().flatten() {
            // SAFETY: the ring's own reference to each memory, given back once;
            // buffers made of them hold their own.
            unsafe { (self.unref)(m) };
        }
    }
}

/// Whether `p`, one of a buffer's `planes`, lies inside the buffer's `size`
/// bytes. A linear one-plane picture (the ring's 32-bit formats) is checked
/// row by row; a tiled one's layout is the driver's, so its start alone.
fn plane_fits(p: &Plane, size: u64, width: u32, height: u32, modifier: u64, planes: usize) -> bool {
    let start = p.offset as u64;
    if start >= size {
        return false;
    }
    if modifier != proto::MODIFIER_LINEAR || planes != 1 || height == 0 {
        return true;
    }
    let row = width as u64 * 4;
    if (p.stride as u64) < row {
        return false;
    }
    (p.stride as u64)
        .checked_mul(height as u64 - 1)
        .and_then(|rows| rows.checked_add(start))
        .and_then(|end| end.checked_add(row))
        .is_some_and(|end| end <= size)
}

/// A C string's text, for tests.
#[allow(dead_code)]
fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_postproc_is_the_encoders_devices() {
        assert_eq!(postproc_for("vah265lpenc").as_deref(), Some("vapostproc"));
        assert_eq!(postproc_for("varenderD129h264lpenc").as_deref(), Some("varenderD129postproc"));
        assert_eq!(postproc_for("openh264enc"), None);
    }

    #[test]
    fn rgb32_entries_are_read_from_the_caps() {
        // As an Intel chip's vapostproc writes its DMABuf input.
        let caps = "video/x-raw(memory:DMABuf), format=(string)DMA_DRM, drm-format=(string){ NV12:0x0100000000000002, YU12, AB24:0x0100000000000002, AR24:0x0100000000000002, XB24:0x0100000000000002, P010:0x0100000000000002 }";
        let f = rgb32_formats(caps);
        let ar24 = u32::from_le_bytes(*b"AR24");
        assert!(f.contains(&(ar24, 0x0100_0000_0000_0002)), "{f:?}");
        assert_eq!(f.len(), 3, "AB24, AR24, XB24: {f:?}");
        assert_eq!(f[0].0, ar24, "the server's byte order first: {f:?}");
        assert!(rgb32_formats("video/x-raw, format=(string)BGRx").is_empty());
        let linear = rgb32_formats("drm-format=(string){ XR24, NV12 }");
        assert_eq!(linear, vec![(proto::DRM_XRGB8888, proto::MODIFIER_LINEAR)]);
    }

    #[test]
    fn a_ring_outside_the_offer_is_refused_saying_what_would_do() {
        let ar24 = u32::from_le_bytes(*b"AR24");
        let tiled = 0x0100_0000_0000_0002;
        let ring = |fourcc, modifier| Buffers {
            width: 64,
            height: 64,
            fourcc,
            modifier,
            buffers: vec![vec![Plane { offset: 0, stride: 256 }]],
        };
        let offered = [(ar24, tiled)];
        assert!(in_offer(&ring(ar24, tiled), &offered).is_ok());
        let why = in_offer(&ring(proto::DRM_XRGB8888, proto::MODIFIER_LINEAR), &offered).unwrap_err();
        assert_eq!(
            why,
            "the ring is XR24 linear, which the graphics chip does not read; it takes AR24:0x0100000000000002"
        );
    }

    #[test]
    fn planes_must_lie_inside_their_buffer() {
        let lin = proto::MODIFIER_LINEAR;
        let p = |offset, stride| Plane { offset, stride };
        // 64x64 at 4 bytes, rows 256 apart: 16384 bytes exactly.
        assert!(plane_fits(&p(0, 256), 16384, 64, 64, lin, 1));
        assert!(!plane_fits(&p(0, 256), 16383, 64, 64, lin, 1), "the last row short");
        assert!(!plane_fits(&p(256, 256), 16384, 64, 64, lin, 1), "pushed past the end");
        assert!(!plane_fits(&p(0, 128), 1 << 20, 64, 64, lin, 1), "rows narrower than the picture");
        assert!(!plane_fits(&p(16384, 256), 16384, 64, 64, 0x0100_0000_0000_0002, 1), "tiled: its start outside");
        assert!(plane_fits(&p(0, 256), 4096, 64, 64, 0x0100_0000_0000_0002, 1), "tiled: the driver's layout");
        // The largest numbers a ring can say: answered, no overflow.
        let _ = plane_fits(&p(u32::MAX - 1, u32::MAX), u64::MAX, u32::MAX, u32::MAX, lin, 1);
    }

    #[test]
    fn a_drm_format_is_written_as_gstreamer_reads_it() {
        assert_eq!(drm_format(proto::DRM_XRGB8888, proto::MODIFIER_LINEAR), "XR24");
        assert_eq!(drm_format(u32::from_le_bytes(*b"AR24"), 0x0100_0000_0000_0002), "AR24:0x0100000000000002");
    }
}
