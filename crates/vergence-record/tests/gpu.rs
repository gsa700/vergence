//! The GPU path (recording milestone 2, step 3) as the server uses it: the
//! helper offers its device and formats in Ready; a ring of four GBM
//! buffers in the first format it named goes to it on descriptor 5; it
//! says Imported(Ok); pictures painted into the buffers become a whole
//! file. Skipped where the helper offers no GPU path (no postproc on the
//! encoder's device, as on some laptop chips) or GBM is not installed.

use std::ffi::{c_char, c_int, c_uint, c_void};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use vergence_record::proto::{self, Ask, Buffers, Formats, Plane, Sound, Told};

unsafe extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn dup2(old: c_int, new: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn sendmsg(fd: c_int, msg: *const MsgHdr, flags: c_int) -> isize;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
}
const F_SETFD: c_int = 2;
const O_RDWR: c_int = 2;
const GBM_BO_USE_RENDERING: u32 = 1 << 2;
const GBM_BO_TRANSFER_WRITE: u32 = 1 << 1;

#[repr(C)]
struct IoVec {
    base: *const c_void,
    len: usize,
}
#[repr(C)]
struct MsgHdr {
    name: *mut c_void,
    namelen: u32,
    iov: *const IoVec,
    iovlen: usize,
    control: *const c_void,
    controllen: usize,
    flags: c_int,
}

type P = *mut c_void;
struct Gbm {
    create_device: unsafe extern "C" fn(c_int) -> P,
    bo_create_with_modifiers: unsafe extern "C" fn(P, u32, u32, u32, *const u64, c_uint) -> P,
    bo_create: unsafe extern "C" fn(P, u32, u32, u32, u32) -> P,
    bo_get_fd: unsafe extern "C" fn(P) -> c_int,
    bo_get_stride: unsafe extern "C" fn(P) -> u32,
    bo_get_offset: unsafe extern "C" fn(P, c_int) -> u32,
    bo_map: unsafe extern "C" fn(P, u32, u32, u32, u32, u32, *mut u32, *mut P) -> P,
    bo_unmap: unsafe extern "C" fn(P, P),
}

#[allow(clippy::missing_transmute_annotations)]
fn gbm() -> Option<Gbm> {
    let h = unsafe { dlopen(c"libgbm.so.1".as_ptr(), 2) };
    if h.is_null() {
        return None;
    }
    let s = |n: &std::ffi::CStr| {
        let p = unsafe { dlsym(h, n.as_ptr()) };
        (!p.is_null()).then_some(p)
    };
    // SAFETY: each symbol is the C function of that name with that signature.
    unsafe {
        Some(Gbm {
            create_device: std::mem::transmute::<P, _>(s(c"gbm_create_device")?),
            bo_create_with_modifiers: std::mem::transmute::<P, _>(s(c"gbm_bo_create_with_modifiers")?),
            bo_create: std::mem::transmute::<P, _>(s(c"gbm_bo_create")?),
            bo_get_fd: std::mem::transmute::<P, _>(s(c"gbm_bo_get_fd")?),
            bo_get_stride: std::mem::transmute::<P, _>(s(c"gbm_bo_get_stride")?),
            bo_get_offset: std::mem::transmute::<P, _>(s(c"gbm_bo_get_offset")?),
            bo_map: std::mem::transmute::<P, _>(s(c"gbm_bo_map")?),
            bo_unmap: std::mem::transmute::<P, _>(s(c"gbm_bo_unmap")?),
        })
    }
}

fn told(out: &mut impl Read) -> Option<Told> {
    let (k, body) = proto::read_frame(out).ok()??;
    Told::decode(k, &body)
}

#[test]
fn a_ring_of_gpu_buffers_makes_a_whole_file() {
    let (w, h) = (640u32, 400u32);
    let dir = std::env::temp_dir().join(format!("vergence-record-gpu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.part");
    let file = std::fs::File::create(&path).unwrap();
    // Descriptor 4 empty: the pictures are to come as GPU buffers.
    let mem = unsafe { memfd_create(c"frames".as_ptr(), 0) };
    let shared = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(mem) });
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (file_fd, mem_fd, sock_fd) = (file.as_raw_fd(), shared.as_raw_fd(), theirs.as_raw_fd());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vergence-record"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    unsafe {
        cmd.pre_exec(move || {
            for (from, to) in [(file_fd, 3), (mem_fd, 4), (sock_fd, 5)] {
                if dup2(from, to) < 0 || fcntl(to, F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    drop(theirs);
    let mut input = child.stdin.take().unwrap();
    let mut out = child.stdout.take().unwrap();
    proto::write(
        &mut input,
        &Ask::Start { width: w, height: h, formats: Formats::Best, sound: Sound::None, rate: 0 }.encode(),
    )
    .unwrap();
    let ready = loop {
        match told(&mut out) {
            Some(Told::Missing(_)) => continue,
            Some(t) => break t,
            None => {
                let _ = child.wait();
                eprintln!("skipped: the helper said nothing");
                return;
            }
        }
    };
    let Told::Ready { gpu: Some(gpu), encoder, .. } = ready else {
        eprintln!("skipped: no GPU offer here ({ready:?})");
        drop(input);
        let _ = child.wait();
        return;
    };
    eprintln!("offer: {encoder} on {} {:?}", gpu.node, gpu.formats);
    let Some(g) = gbm() else {
        eprintln!("skipped: no libgbm");
        return;
    };
    let node = std::ffi::CString::new(gpu.node.clone()).unwrap();
    let dev_fd = unsafe { open(node.as_ptr(), O_RDWR) };
    assert!(dev_fd >= 0, "open {}", gpu.node);
    let dev = unsafe { (g.create_device)(dev_fd) };
    assert!(!dev.is_null());
    let (fourcc, modifier) = gpu.formats[0];
    // Orange (red 200, green 120, blue a step a buffer), its bytes in the
    // format's order: blue first for XR24/AR24, red first for XB24/AB24.
    let red_first = matches!(&fourcc.to_le_bytes(), b"XB24" | b"AB24");
    // Four buffers, painted a different shade each (a still picture whose
    // shade steps as they go round).
    let mut fds = Vec::new();
    let mut planes = Vec::new();
    for i in 0..4u32 {
        let bo = unsafe {
            if modifier == proto::MODIFIER_LINEAR {
                (g.bo_create)(dev, w, h, fourcc, GBM_BO_USE_RENDERING | (1 << 4))
            } else {
                (g.bo_create_with_modifiers)(dev, w, h, fourcc, &modifier, 1)
            }
        };
        assert!(!bo.is_null(), "gbm buffer {i}");
        let mut stride = 0u32;
        let mut data: P = std::ptr::null_mut();
        let map = unsafe { (g.bo_map)(bo, 0, 0, w, h, GBM_BO_TRANSFER_WRITE, &mut stride, &mut data) };
        if !map.is_null() {
            for y in 0..h as usize {
                let row = unsafe { (map as *mut u8).add(y * stride as usize) };
                for x in 0..w as usize {
                    let px = unsafe { row.add(x * 4) };
                    let (first, third) = if red_first { (200, (40 * i) as u8) } else { ((40 * i) as u8, 200) };
                    unsafe {
                        *px = first;
                        *px.add(1) = 120;
                        *px.add(2) = third;
                        *px.add(3) = 255
                    };
                }
            }
            unsafe { (g.bo_unmap)(bo, data) };
        }
        fds.push(unsafe { (g.bo_get_fd)(bo) });
        planes.push(vec![Plane {
            offset: unsafe { (g.bo_get_offset)(bo, 0) },
            stride: unsafe { (g.bo_get_stride)(bo) },
        }]);
    }
    let ring = Buffers { width: w, height: h, fourcc, modifier, buffers: planes };
    let bytes = ring.encode();
    // The message with its descriptors (SCM_RIGHTS).
    let mut control = vec![0u8; 16 + 4 * fds.len()];
    control[..8].copy_from_slice(&(16 + 4 * fds.len()).to_ne_bytes());
    control[8..12].copy_from_slice(&1i32.to_ne_bytes());
    control[12..16].copy_from_slice(&1i32.to_ne_bytes());
    for (i, fd) in fds.iter().enumerate() {
        control[16 + 4 * i..20 + 4 * i].copy_from_slice(&fd.to_ne_bytes());
    }
    let control_len = (control.len() + 7) & !7;
    control.resize(control_len, 0);
    let iov = IoVec { base: bytes.as_ptr() as *const c_void, len: bytes.len() };
    let msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &iov,
        iovlen: 1,
        control: control.as_ptr() as *const c_void,
        controllen: control.len(),
        flags: 0,
    };
    let sent = unsafe { sendmsg(ours.as_raw_fd(), &msg, 0) };
    assert_eq!(sent as usize, bytes.len(), "the ring sent");
    let imported = told(&mut out);
    assert_eq!(imported, Some(Told::Imported(Ok(()))), "the helper took the ring");
    // Pictures from the ring: 1/30 s apart, each buffer once Taken.
    let mut free = [true; 4];
    for n in 0..60u64 {
        let slot = (n % 4) as u8;
        while !free[slot as usize] {
            match told(&mut out) {
                Some(Told::Taken { slot: s }) => free[s as usize] = true,
                other => panic!("waiting for a buffer: {other:?}"),
            }
        }
        free[slot as usize] = false;
        proto::write(&mut input, &Ask::Frame { slot, ns: n * 33_333_333 }.encode()).unwrap();
    }
    proto::write(&mut input, &Ask::Stop { ns: 2_000_000_000 }.encode()).unwrap();
    let done = loop {
        match told(&mut out) {
            Some(Told::Taken { .. }) => continue,
            Some(t) => break t,
            None => panic!("the helper ended without a word"),
        }
    };
    drop(input);
    assert!(child.wait().unwrap().success());
    let file_bytes = std::fs::read(&path).unwrap();
    if std::env::var_os("VERGENCE_RECORD_KEEP").is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        eprintln!("kept {}", path.display());
    }
    assert!(matches!(done, Told::Done { ns: 2_000_000_000, .. }), "{done:?}");
    assert!(file_bytes.len() > 1000);
    assert!(file_bytes.windows(4).any(|w| w == b"ftyp"), "an MP4 (or WebM: {:?})", &file_bytes[..4]);
}
