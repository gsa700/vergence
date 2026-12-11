//! What WebKit draws into for a view shown by Vergence's server: a native
//! window of its own (vergence-web-view) or a program's region joined as one
//! (the service, bus v49). Each frame WebKit finishes is attached with the
//! rectangles that changed: a GPU buffer as it is, or copied into shared
//! memory when WebKit draws on the processor; the pointer's shape follows the
//! page's.

use std::cell::RefCell;
use std::rc::Rc;

use vergence_protocol::{
    Client,
    bus::ClientMsg,
    shm::ShmFile,
    window::{Buffer, Damage, Fd, Plane, SHM_ARGB8888, WinEvent, WinRequest},
};

use crate::{Frame, GpuFrame, Host, WebView};

/// Escape's key, as the server sends keys (evdev's code).
const KEY_ESCAPE: u32 = 1;

/// The frame a view shows now, kept for a look at its colors (color.rs:
/// Navigate's page color, from the page as shown): the picture in shared
/// memory WebKit's processor frames are copied into, or its GPU frame's
/// planes (each a descriptor of our own, its offset and stride; the
/// compression's planes beside the picture's), size, format and modifier.
/// Only the last: nothing piles up.
#[derive(Default)]
pub struct Shown {
    pub picture: Option<(ShmFile, u32, u32)>,
    pub gpu: Option<KeptFrame>,
    /// A frame has come since its page took the last one's place: until
    /// then what is kept is the last page's, not this one's.
    pub fresh: bool,
    /// The page (WebKit's view) whose first frame is waited for, to be told
    /// when it comes.
    pub awaited: Option<usize>,
}

pub struct KeptFrame {
    pub planes: Vec<(std::os::fd::OwnedFd, u32, u32)>,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub modifier: u64,
}

/// A native window (or a region joined as one) WebKit draws into: its
/// picture, and the connection to send it on.
pub struct ServerHost {
    client: Rc<RefCell<Client>>,
    window: u32,
    shown: Rc<RefCell<Shown>>,
    /// What the pointer last looked like over the page (cursor-shape numbers).
    cursor: u16,
}

/// A CSS cursor name as the cursor-shape protocol's number (default 1).
fn cursor_shape(name: &str) -> u16 {
    match name {
        "pointer" => 4,
        "progress" => 5,
        "wait" => 6,
        "crosshair" => 8,
        "text" => 9,
        "vertical-text" => 10,
        "copy" => 12,
        "move" => 13,
        "no-drop" => 14,
        "not-allowed" => 15,
        "grab" => 16,
        "grabbing" => 17,
        "e-resize" => 18,
        "n-resize" => 19,
        "ne-resize" => 20,
        "nw-resize" => 21,
        "s-resize" => 22,
        "se-resize" => 23,
        "sw-resize" => 24,
        "w-resize" => 25,
        "ew-resize" => 26,
        "ns-resize" => 27,
        "col-resize" => 30,
        "row-resize" => 31,
        "help" => 3,
        "context-menu" => 2,
        "cell" => 7,
        _ => 1,
    }
}

/// What a view nobody sees draws into: nothing (a watched page read in the
/// background, watches.rs).
pub struct NoHost;

impl Host for NoHost {
    fn frame(&mut self, _: Frame) {}
    fn gpu_frame(&mut self, _: GpuFrame) {}
    fn cursor(&mut self, _: &str) {}
}

/// What a watched page read in the background draws into: nothing is shown,
/// but its last frame is kept, for the picture of it the start page shows
/// beside its watch (watches.rs).
pub struct KeepHost {
    shown: Rc<RefCell<Shown>>,
}

impl KeepHost {
    /// Its frames kept in `shown` (shared with whoever looks at them).
    pub fn new(shown: Rc<RefCell<Shown>>) -> KeepHost {
        KeepHost { shown }
    }
}

impl Host for KeepHost {
    fn frame(&mut self, f: Frame) {
        let size = f.width as usize * f.height as usize * 4;
        let mut shown = self.shown.borrow_mut();
        shown.gpu = None;
        shown.fresh = true;
        if shown.picture.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (f.width, f.height)) {
            match ShmFile::new(size) {
                Ok(shm) => shown.picture = Some((shm, f.width, f.height)),
                Err(_) => return,
            }
        }
        let Some((shm, w, h)) = shown.picture.as_mut() else { return };
        let row = *w as usize * 4;
        let dst = shm.bytes();
        for y in 0..*h as usize {
            let s = y * f.stride as usize;
            if s + row > f.pixels.len() {
                break;
            }
            dst[y * row..(y + 1) * row].copy_from_slice(&f.pixels[s..s + row]);
        }
    }

    fn gpu_frame(&mut self, f: GpuFrame) {
        use std::os::fd::BorrowedFd;
        // Descriptors of our own: WebKit's live only as long as its buffer.
        let kept: Option<Vec<_>> = f
            .planes
            .iter()
            .map(|(fd, offset, stride)| {
                // SAFETY: WebKit's descriptor, open for this call.
                unsafe { BorrowedFd::borrow_raw(*fd) }.try_clone_to_owned().ok().map(|own| (own, *offset, *stride))
            })
            .collect();
        let kept = kept.map(|planes| KeptFrame {
            planes,
            width: f.width,
            height: f.height,
            format: f.format,
            modifier: f.modifier,
        });
        *self.shown.borrow_mut() = Shown { picture: None, gpu: kept, fresh: true, awaited: None };
    }

    fn cursor(&mut self, _: &str) {}
}

impl ServerHost {
    pub fn new(client: Rc<RefCell<Client>>, window: u32) -> ServerHost {
        ServerHost { client, window, shown: Rc::default(), cursor: 1 }
    }

    /// Its frames kept in `shown` (shared with whoever looks at them).
    pub fn with_shown(mut self, shown: Rc<RefCell<Shown>>) -> ServerHost {
        self.shown = shown;
        self
    }
}

impl Host for ServerHost {
    fn frame(&mut self, f: Frame) {
        let size = f.width as usize * f.height as usize * 4;
        let mut shown = self.shown.borrow_mut();
        shown.gpu = None;
        shown.fresh = true;
        if let Some(page) = shown.awaited.take() {
            crate::push_change(crate::Change::Painted(page));
        }
        if shown.picture.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (f.width, f.height)) {
            match ShmFile::new(size) {
                Ok(shm) => shown.picture = Some((shm, f.width, f.height)),
                Err(e) => {
                    eprintln!("vergence-web: shared memory: {e}");
                    return;
                }
            }
        }
        let Some((shm, w, h)) = shown.picture.as_mut() else { return };
        let row = *w as usize * 4;
        let dst = shm.bytes();
        for y in 0..*h as usize {
            let s = y * f.stride as usize;
            dst[y * row..(y + 1) * row].copy_from_slice(&f.pixels[s..s + row]);
        }
        let damage = f.damage.iter().map(|&(x, y, w, h)| Damage { x, y, w, h }).collect();
        // The server copies shared memory when it reads the message.
        let fd = {
            use std::os::fd::BorrowedFd;
            // SAFETY: the ShmFile's descriptor, open while the picture lives.
            match unsafe { BorrowedFd::borrow_raw(shm.fd()) }.try_clone_to_owned() {
                Ok(fd) => Fd(std::sync::Arc::new(fd)),
                Err(_) => return,
            }
        };
        let buffer = Buffer::Shm { fd, width: *w, height: *h, stride: *w * 4, format: SHM_ARGB8888 };
        let _ = self.client.borrow_mut().send(&ClientMsg::Window(WinRequest::Attach {
            window: self.window,
            buffer,
            damage,
        }));
    }

    fn gpu_frame(&mut self, f: GpuFrame) {
        use std::os::fd::BorrowedFd;
        let mut planes = Vec::new();
        for (fd, offset, stride) in f.planes {
            // SAFETY: WebKit's descriptor, open while its buffer lives; the
            // message carries a copy of its own.
            let Ok(own) = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned() else { return };
            planes.push(Plane { fd: Fd(std::sync::Arc::new(own)), offset, stride });
        }
        // The picture is the GPU buffer itself: no shared memory now. It is
        // kept for a look at its colors (descriptors of our own: the
        // message's go with the message).
        let kept: Option<Vec<_>> =
            planes.iter().map(|p| p.fd.0.try_clone().ok().map(|fd| (fd, p.offset, p.stride))).collect();
        let kept = kept.map(|planes| KeptFrame {
            planes,
            width: f.width,
            height: f.height,
            format: f.format,
            modifier: f.modifier,
        });
        let awaited = self.shown.borrow_mut().awaited.take();
        *self.shown.borrow_mut() = Shown { picture: None, gpu: kept, fresh: true, awaited: None };
        if let Some(page) = awaited {
            crate::push_change(crate::Change::Painted(page));
        }
        let damage = f.damage.iter().map(|&(x, y, w, h)| Damage { x, y, w, h }).collect();
        let buffer =
            Buffer::Dmabuf { planes, width: f.width, height: f.height, format: f.format, modifier: f.modifier };
        let _ = self.client.borrow_mut().send(&ClientMsg::Window(WinRequest::Attach {
            window: self.window,
            buffer,
            damage,
        }));
    }

    fn blank(&mut self, width: u32, height: u32) {
        // White, WebKit's own page color; shared memory of its own, so the
        // last page's picture (color.rs reads it) is left as it was.
        let Ok(mut shm) = ShmFile::new(width as usize * height as usize * 4) else { return };
        shm.bytes().fill(0xff);
        let fd = {
            use std::os::fd::BorrowedFd;
            // SAFETY: the ShmFile's descriptor, open while it lives; the
            // server copies the memory when it reads the message.
            match unsafe { BorrowedFd::borrow_raw(shm.fd()) }.try_clone_to_owned() {
                Ok(fd) => Fd(std::sync::Arc::new(fd)),
                Err(_) => return,
            }
        };
        let buffer = Buffer::Shm { fd, width, height, stride: width * 4, format: SHM_ARGB8888 };
        let damage = vec![Damage { x: 0, y: 0, w: width as i32, h: height as i32 }];
        let _ = self.client.borrow_mut().send(&ClientMsg::Window(WinRequest::Attach {
            window: self.window,
            buffer,
            damage,
        }));
    }

    fn cursor(&mut self, name: &str) {
        let shape = cursor_shape(name);
        if shape != self.cursor {
            self.cursor = shape;
            let _ =
                self.client.borrow_mut().send(&ClientMsg::Window(WinRequest::Cursor { window: self.window, shape }));
        }
    }
}

thread_local! {
    /// The serial of the last key or button the server sent (the clipboard's
    /// Copy names the input it answers).
    static LAST_INPUT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The serial of the last key or button press or release heard.
pub fn last_input_serial() -> u32 {
    LAST_INPUT.with(|l| l.get())
}

/// One event from the server for the view's window (`window`): its size,
/// its frame callback, input. False: the server closed it.
pub fn handle_event(client: &Rc<RefCell<Client>>, window: u32, view: &mut WebView, ev: WinEvent) -> bool {
    match ev {
        WinEvent::Configure { serial, width, height, scale, .. } => {
            let _ = client.borrow_mut().send(&ClientMsg::Window(WinRequest::AckConfigure { window, serial }));
            view.configure(width, height, scale);
        }
        WinEvent::Frame { .. } => view.frame_done(),
        WinEvent::Close { .. } => return false,
        WinEvent::PointerEnter { x, y, .. } => view.pointer_enter(0, x, y),
        WinEvent::PointerLeave { .. } => view.pointer_leave(0),
        WinEvent::PointerMotion { time_ms, x, y, .. } => view.pointer_motion(time_ms, x, y),
        WinEvent::PointerButton { serial, time_ms, button, pressed, .. } => {
            LAST_INPUT.with(|l| l.set(serial));
            view.pointer_button(time_ms, button, pressed)
        }
        WinEvent::PointerAxis { time_ms, source, dx, dy, v120x, v120y, .. } => {
            view.scroll(time_ms, source, dx, dy, v120x, v120y)
        }
        WinEvent::KeyboardEnter { .. } => view.focus(true),
        WinEvent::KeyboardLeave { .. } => view.focus(false),
        WinEvent::Modifiers { depressed, locked, .. } => view.modifiers(depressed, locked),
        WinEvent::Key { serial, time_ms, key, pressed, .. } => {
            LAST_INPUT.with(|l| l.set(serial));
            // Escape stops a page still loading, as the Stop button does
            // (a browser's way); the page has the key too, for its own use.
            if key == KEY_ESCAPE && pressed && view.progress().1 {
                view.stop();
            }
            view.key(time_ms, key, pressed)
        }
        _ => {}
    }
    true
}
