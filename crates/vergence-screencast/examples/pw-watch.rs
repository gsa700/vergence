//! Reads a PipeWire video node as a program sharing the screen would, for
//! the screen sharing checks: `pw-watch <seconds>` makes a video reader
//! named vergence-watch (linked by hand, `pw-link`, where no session
//! manager runs), then prints how many pictures came, their size and
//! stride, and the first picture's middle pixel (blue, green, red).

#[path = "../src/bin/vergence-screencast/pw.rs"]
#[allow(dead_code)]
mod pw;

use std::ffi::c_void;
use std::sync::Mutex;

struct Seen {
    pictures: u32,
    size: u32,
    stride: i32,
    middle: Option<[u8; 3]>,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { pictures: 0, size: 0, stride: 0, middle: None });
static mut PW: Option<pw::Pw> = None;
static mut STREAM: *mut c_void = std::ptr::null_mut();

static EVENTS: pw::StreamEvents = pw::StreamEvents {
    version: 2,
    destroy: None,
    state_changed: None,
    control_info: None,
    io_changed: None,
    param_changed: None,
    add_buffer: None,
    remove_buffer: None,
    process: Some(on_process),
    drained: None,
    command: None,
    trigger_done: None,
};

unsafe extern "C" fn on_process(_: *mut c_void) {
    // SAFETY: set before the loop started; read on PipeWire's thread only.
    unsafe {
        let Some(pw) = (*std::ptr::addr_of!(PW)).as_ref() else { return };
        let stream = STREAM;
        let b = (pw.dequeue)(stream);
        if b.is_null() {
            return;
        }
        let sb = (*b).buffer;
        if !sb.is_null() && (*sb).n_datas >= 1 {
            let d = &*(*sb).datas;
            if !d.chunk.is_null() && (*d.chunk).size > 0 {
                let mut s = SEEN.lock().unwrap();
                s.pictures += 1;
                s.size = (*d.chunk).size;
                s.stride = (*d.chunk).stride;
                if s.middle.is_none() && !d.data.is_null() && s.stride > 0 {
                    let rows = s.size as usize / s.stride as usize;
                    let at = (rows / 2) * s.stride as usize + (s.stride as usize / 2 / 4) * 4;
                    let p = (d.data as *const u8).add((*d.chunk).offset as usize + at);
                    s.middle = Some([*p, *p.add(1), *p.add(2)]);
                }
            }
        }
        (pw.queue)(stream, b);
    }
}

fn main() {
    let secs: f64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(3.0);
    let pw = pw::Pw::load().expect("libpipewire");
    // Any raw BGRx picture: the helper's one format.
    let format = vergence_screencast::pod::any_video();
    // SAFETY: PW and STREAM are set before the loop starts and only read after.
    unsafe {
        PW = Some(pw);
        let pw = (*std::ptr::addr_of!(PW)).as_ref().unwrap();
        let props = "media.class=Stream/Input/Video media.type=Video node.name=vergence-watch";
        let (tl, stream) = pw::start(
            pw,
            std::ptr::null_mut(),
            &EVENTS,
            &format,
            props,
            pw::DIRECTION_INPUT,
            pw::FLAG_MAP_BUFFERS,
            pw::ID_ANY,
        )
        .expect("a reader");
        STREAM = stream;
        pw::run(pw, tl).expect("PipeWire's thread");
    }
    std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    let s = SEEN.lock().unwrap();
    let m = s.middle.map(|m| format!("{},{},{}", m[0], m[1], m[2])).unwrap_or_else(|| "-".into());
    println!("pictures {} size {} stride {} middle {m}", s.pictures, s.size, s.stride);
}
