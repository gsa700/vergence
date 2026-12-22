//! `vergence-screencast` (libexec): the screen's pictures, handed over by
//! the server, published as a PipeWire video node for a program that shares
//! the screen (the desktop portal's ScreenCast; recording milestone 1,
//! step 6).
//!
//! The server starts the helper with the shared pictures as descriptor 3,
//! asks on our standard input and is told on our standard output
//! (vergence_screencast::proto). The node is a driver: it sends a picture
//! when the server hands a new one over, and the newest again each second
//! while the screen is still (a reader that hears nothing for long may take
//! the share for ended). The pictures are copied into PipeWire's buffers,
//! shared memory the reader maps.
//!
//! The system's libpipewire is loaded at run time, never linked. The helper
//! is confined before it is loaded, as the playing helper is (its
//! confine.rs, shared): no person's files, no network but the local socket
//! PipeWire listens on, no program started.

#[path = "../../../../vergence-play/src/bin/vergence-play/confine.rs"]
mod confine;
mod pw;

use std::ffi::{c_int, c_void};
use std::io::Write;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Duration;

use vergence_screencast::pod;
use vergence_screencast::proto::{self, Ask, Told};

/// The descriptor the server gives: the shared pictures.
const FRAMES_FD: c_int = 3;
/// A still screen's picture is sent again this often.
const AGAIN: Duration = Duration::from_secs(1);

/// What the stream's callbacks (on PipeWire's thread, under its lock) and
/// the main thread share.
struct Shared {
    pw: &'static pw::Pw,
    stream: *mut c_void,
    width: u32,
    height: u32,
    slots: *const u8,
    /// The newest picture handed over.
    newest: Option<u8>,
    ready: bool,
}

/// The largest side taken (twice an 8K screen's width).
const MAX_SIDE: u32 = 16384;

/// Standard output, told from the main thread and PipeWire's.
static OUT: Mutex<()> = Mutex::new(());

fn tell(t: &Told) {
    let _g = OUT.lock().unwrap_or_else(|e| e.into_inner());
    let _ = proto::write(&mut std::io::stdout().lock(), &t.encode());
}

fn main() {
    // Confined before anything of PipeWire's is loaded.
    match confine::files() {
        Ok(confine::Files::None) => {
            eprintln!("vergence-screencast: no Landlock on this kernel: the files are not shut off")
        }
        Ok(_) => {}
        Err(e) => {
            tell(&Told::Failed(format!("confinement: {e}")));
            std::process::exit(1);
        }
    }
    let mut stdin = std::io::stdin();
    let (width, height) = match proto::read_frame(&mut stdin) {
        Ok(Some((k, body))) => match Ask::decode(k, &body) {
            // Within what a screen can be: the sizes below (the buffers', the
            // stride PipeWire is told as an i32) then cannot overflow.
            Some(Ask::Start { width, height })
                if (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height) =>
            {
                (width, height)
            }
            _ => std::process::exit(2),
        },
        _ => std::process::exit(0),
    };
    let len = proto::slot_len(width, height) * proto::SLOTS as usize;
    // SAFETY: the server's shared memory of `len` bytes, mapped read-only.
    let slots = unsafe { pw::map(FRAMES_FD, len) };
    if slots.is_null() {
        tell(&Told::Failed("the shared pictures could not be mapped".into()));
        std::process::exit(1);
    }
    let pw = match pw::Pw::load() {
        Ok(p) => p,
        Err(e) => {
            tell(&Told::Missing(e));
            std::process::exit(1);
        }
    };
    let pw: &'static pw::Pw = Box::leak(Box::new(pw));
    // Shared with PipeWire's callbacks, which make their own `&mut` of it
    // under the loop's lock: so this thread keeps only the pointer, and
    // touches it in short steps under the same lock, never holding a
    // reference while a callback may run.
    let shared: *mut Shared = Box::into_raw(Box::new(Shared {
        pw,
        stream: std::ptr::null_mut(),
        width,
        height,
        slots,
        newest: None,
        ready: false,
    }));
    let data = shared as *mut c_void;
    // SAFETY: the library was loaded whole; `data` lives for the process.
    let tl = match unsafe {
        pw::start(
            pw,
            data,
            &EVENTS,
            &pod::video_format(width, height),
            pw::SOURCE,
            pw::DIRECTION_OUTPUT,
            pw::FLAG_DRIVER | pw::FLAG_MAP_BUFFERS,
            pw::ID_ANY,
        )
    } {
        Ok((tl, stream)) => {
            // SAFETY: no callback runs before the loop does (pw::run, next).
            unsafe { (*shared).stream = stream };
            // SAFETY: the loop start made; the stream is in Shared first.
            if let Err(e) = unsafe { pw::run(pw, tl) } {
                tell(&Told::Failed(e));
                std::process::exit(1);
            }
            tl
        }
        Err(e) => {
            tell(&Told::Missing(e));
            std::process::exit(1);
        }
    };
    if let Err(e) = confine::calls() {
        tell(&Told::Failed(format!("confinement: {e}")));
        std::process::exit(1);
    }

    // The server's asks, read on a thread of their own.
    let (tx, rx) = mpsc::channel::<Option<Ask>>();
    std::thread::spawn(move || {
        loop {
            match proto::read_frame(&mut stdin) {
                Ok(Some((k, body))) => {
                    let _ = tx.send(Ask::decode(k, &body));
                }
                _ => {
                    let _ = tx.send(None);
                    return;
                }
            }
        }
    });
    loop {
        match rx.recv_timeout(AGAIN) {
            Ok(Some(Ask::Frame { slot })) if slot < proto::SLOTS => {
                // SAFETY: the loop's lock held while the callbacks' data changes.
                let older = unsafe {
                    pw.lock(tl);
                    let older = (*shared).newest.replace(slot);
                    (pw.trigger)((*shared).stream);
                    pw.unlock(tl);
                    older
                };
                // Once the lock is ours no copy of the older one is under way.
                if let Some(o) = older.filter(|&o| o != slot) {
                    tell(&Told::Taken { slot: o });
                }
            }
            Ok(Some(Ask::Quit)) | Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // SAFETY: as above.
                unsafe {
                    pw.lock(tl);
                    if (*shared).newest.is_some() {
                        (pw.trigger)((*shared).stream);
                    }
                    pw.unlock(tl);
                }
            }
        }
    }
    let _ = std::io::stdout().flush();
    // The node goes with the process.
    std::process::exit(0);
}

static EVENTS: pw::StreamEvents = pw::StreamEvents {
    version: 2,
    destroy: None,
    state_changed: Some(on_state),
    control_info: None,
    io_changed: None,
    param_changed: Some(on_param),
    add_buffer: None,
    remove_buffer: None,
    process: Some(on_process),
    drained: None,
    command: None,
    trigger_done: None,
};

/// Paused (published, no reader yet) or streaming: the node's id, once.
unsafe extern "C" fn on_state(data: *mut c_void, _old: c_int, state: c_int, error: *const std::ffi::c_char) {
    // SAFETY: `data` is the leaked Shared; called under the loop's lock.
    let s = unsafe { &mut *(data as *mut Shared) };
    match state {
        pw::STATE_ERROR => {
            let why = if error.is_null() {
                "PipeWire stopped the stream".to_string()
            } else {
                // SAFETY: PipeWire's message, a C string.
                unsafe { std::ffi::CStr::from_ptr(error) }.to_string_lossy().into_owned()
            };
            tell(&Told::Failed(why));
            std::process::exit(1);
        }
        pw::STATE_PAUSED | pw::STATE_STREAMING if !s.ready => {
            // SAFETY: the stream is live.
            let node = unsafe { (s.pw.node_id)(s.stream) };
            if node != pw::ID_ANY {
                s.ready = true;
                tell(&Told::Ready { node });
            }
            if state == pw::STATE_STREAMING && s.newest.is_some() {
                // SAFETY: as above, on PipeWire's thread.
                unsafe { (s.pw.trigger)(s.stream) };
            }
        }
        // A reader linked (its buffers agreed): the screen as it is now,
        // not at the next change or a second from now.
        pw::STATE_STREAMING if s.newest.is_some() => {
            // SAFETY: as above.
            unsafe { (s.pw.trigger)(s.stream) };
        }
        _ => {}
    }
}

/// The reader agreed to the format: the buffers it is to have.
unsafe extern "C" fn on_param(data: *mut c_void, id: u32, param: *const c_void) {
    if id != pod::PARAM_FORMAT || param.is_null() {
        return;
    }
    // SAFETY: as in on_state.
    let s = unsafe { &mut *(data as *mut Shared) };
    let b = pod::buffers(s.width, s.height);
    let params = [b.as_ptr() as *const c_void];
    // SAFETY: a well-formed pod, alive for the call (PipeWire copies it).
    unsafe { (s.pw.update_params)(s.stream, params.as_ptr(), 1) };
}

/// A picture wanted: the newest copied into a free buffer.
unsafe extern "C" fn on_process(data: *mut c_void) {
    // SAFETY: as in on_state.
    let s = unsafe { &mut *(data as *mut Shared) };
    let Some(slot) = s.newest else { return };
    // SAFETY: the stream is live; a buffer dequeued is ours until queued.
    unsafe {
        let b = (s.pw.dequeue)(s.stream);
        if b.is_null() {
            return;
        }
        let sb = (*b).buffer;
        if !sb.is_null() && (*sb).n_datas >= 1 {
            let d = &mut *(*sb).datas;
            let len = proto::slot_len(s.width, s.height);
            if !d.data.is_null() && d.maxsize as usize >= len && !d.chunk.is_null() {
                let from = s.slots.add(proto::slot_offset(s.width, s.height, slot));
                std::ptr::copy_nonoverlapping(from, d.data as *mut u8, len);
                (*d.chunk).offset = 0;
                (*d.chunk).size = len as u32;
                (*d.chunk).stride = (s.width * 4) as i32;
                (*d.chunk).flags = 0;
            } else if !d.chunk.is_null() {
                (*d.chunk).size = 0;
            }
        }
        (s.pw.queue)(s.stream, b);
    }
}
