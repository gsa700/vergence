//! vergence-web: the session's web service (web milestone 2, step 2).
//!
//! One process per session, started by the first program that wants a web
//! view (vergence_protocol::web::Connection::open) and gone a while after the
//! last view closes. It listens on an owner-only socket in the runtime
//! directory for programs speaking the web protocol; each view a program
//! opens is a WebKitWebView on our WPE platform that fills a region of the
//! program's window: vergence-web presents the region's token to the server
//! (`EmbedJoin`) on its own connection, attaches the view's frames there and
//! takes the input over the region from the server. What the page asks
//! (a new window, a select list, a permission, its own dialogs, a download's
//! destination) is told to the program, which answers; what waits for an
//! answer gets a safe default if the program never gives one. The program never holds
//! the page's pixels, and WebKit never runs in the program. Pages run in
//! WebKit's own web processes, one per site, as WebKit does (web milestone 2, question 4).
//!
//! Installed in libexec/vergence. `VERGENCE_WEB_LINGER=S` keeps it S seconds
//! after the last view and program are gone (30 by default);
//! `VERGENCE_WEB_DEBUG=1` traces requests and frames on stderr, with times.
//!
//! Rule: never call into WebKit while the server connection is borrowed:
//! WebKit may hand over a frame from inside the call, and the view's host
//! sends it on that connection.
//!
//! Start reading: `main`, then `Service::request` (a program's requests) and
//! `Service::server_event` (the server's).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_protocol::{
    Client,
    bus::{ClientMsg, ServerMsg},
    sock,
    web::{self, Security, WebEvent, WebRequest},
    window::{WinEvent, WinRequest},
    wire::FrameReader,
};
use vergence_web::{
    Change, Platform, WebView,
    host::{ServerHost, handle_event},
    page::{Dialog, Download, OptionMenu, Permission},
};

/// A program connected to the service.
struct Program {
    stream: UnixStream,
    reader: FrameReader,
    app_id: String,
    /// Said hello and agreed a version.
    welcomed: bool,
}

/// What a view last told its program, to send only what changed.
#[derive(Default, PartialEq)]
struct Told {
    title: String,
    uri: String,
    progress: Option<(f64, bool)>,
    history: Option<(bool, bool)>,
    hover: String,
    security: Option<Security>,
}

/// A question the page asked that waits for the program's answer.
enum Ask {
    Permission(Permission),
    Dialog(Dialog),
}

struct View {
    program: u64,
    /// The program's own number for it.
    number: u32,
    web: WebView,
    /// Filled its region (the server answered the join).
    joined: bool,
    told: Told,
    /// Some of this page came over plain HTTP.
    mixed: bool,
    /// The select list open, waiting for Choose.
    menu: Option<OptionMenu>,
    /// Permission requests and dialogs waiting for Answer, by their number.
    asks: HashMap<u32, Ask>,
    next_ask: u32,
}

/// A download, told to the program whose view it came from.
struct Saving {
    number: u32,
    program: u64,
    download: Download,
}

struct Service {
    platform: Platform,
    server: Rc<RefCell<Client>>,
    programs: HashMap<u64, Program>,
    /// The views, by the window number this connection gave their regions.
    views: HashMap<u32, View>,
    /// Joins asked of the server and not yet answered: serial to window.
    joining: HashMap<u32, u32>,
    /// Downloads, by WebKit's id for them.
    downloads: HashMap<usize, Saving>,
    next_download: u32,
    /// Said once: this WebKit lacks the inset patch.
    no_inset_said: bool,
    next_program: u64,
    next_window: u32,
    idle_since: Option<Instant>,
}

impl Service {
    fn send(&mut self, program: u64, e: &WebEvent) {
        let Some(p) = self.programs.get(&program) else { return };
        let Ok(bytes) = e.encode() else { return };
        if sock::send_all(&p.stream, &bytes, &[]).is_err() {
            // Gone or stuck: dropped with its views (on the next read it hangs up).
            let _ = p.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    fn window_of(&self, program: u64, number: u32) -> Option<u32> {
        self.views.iter().find(|(_, v)| v.program == program && v.number == number).map(|(w, _)| *w)
    }

    /// One request from a program. False: it broke the protocol and goes.
    fn request(&mut self, program: u64, r: WebRequest) -> bool {
        let welcomed = self.programs.get(&program).is_some_and(|p| p.welcomed);
        if let WebRequest::Hello { min, max, app_id } = r {
            if welcomed {
                return false;
            }
            return match web::agree(min, max) {
                Some(version) => {
                    if let Some(p) = self.programs.get_mut(&program) {
                        p.welcomed = true;
                        p.app_id = app_id;
                    }
                    self.send(program, &WebEvent::Welcome { version });
                    true
                }
                None => {
                    self.send(program, &WebEvent::Refused { view: 0, reason: format!("versions {min}-{max}") });
                    false
                }
            };
        }
        if !welcomed {
            return false;
        }
        if let WebRequest::Open { view: number, token, policy } = r {
            if self.window_of(program, number).is_some() {
                self.send(program, &WebEvent::Refused { view: number, reason: "that view is open".into() });
                return true;
            }
            self.next_window = self.next_window.wrapping_add(1).max(1);
            let window = self.next_window;
            let web = self.platform.web_view(Box::new(ServerHost::new(self.server.clone(), window)));
            web.set_scripts(policy.scripts);
            self.views.insert(
                window,
                View {
                    program,
                    number,
                    web,
                    joined: false,
                    told: Told::default(),
                    mixed: false,
                    menu: None,
                    asks: HashMap::new(),
                    next_ask: 0,
                },
            );
            let serial = {
                let mut s = self.server.borrow_mut();
                let serial = s.next_serial();
                let _ = s.send(&ClientMsg::Window(WinRequest::EmbedJoin { serial, window, token }));
                serial
            };
            self.joining.insert(serial, window);
            return true;
        }
        if let WebRequest::SaveDownload { download, path } = r {
            self.save_download(program, download, &path);
            return true;
        }
        let number = match &r {
            WebRequest::TopInset { view, .. }
            | WebRequest::Edit { view, .. }
            | WebRequest::Find { view, .. }
            | WebRequest::Choose { view, .. }
            | WebRequest::Answer { view, .. } => *view,
            WebRequest::Load { view, .. }
            | WebRequest::LoadHtml { view, .. }
            | WebRequest::Back { view }
            | WebRequest::Forward { view }
            | WebRequest::Reload { view }
            | WebRequest::Stop { view }
            | WebRequest::Zoom { view, .. }
            | WebRequest::Close { view } => *view,
            WebRequest::Hello { .. } | WebRequest::Open { .. } | WebRequest::SaveDownload { .. } => {
                unreachable!("handled above")
            }
        };
        let Some(window) = self.window_of(program, number) else {
            self.send(program, &WebEvent::Refused { view: number, reason: "no such view".into() });
            return true;
        };
        if let WebRequest::Close { .. } = r {
            self.close(window, true);
            return true;
        }
        let Some(v) = self.views.get_mut(&window) else { return true };
        match r {
            WebRequest::Load { uri, .. } => v.web.load(&uri),
            WebRequest::LoadHtml { html, base, .. } => v.web.load_html(&html, &base),
            WebRequest::Back { .. } => v.web.back(),
            WebRequest::Forward { .. } => v.web.forward(),
            WebRequest::Reload { .. } => v.web.reload(),
            WebRequest::Stop { .. } => v.web.stop(),
            WebRequest::Zoom { level, .. } => v.web.set_zoom(level),
            WebRequest::TopInset { points, .. } => {
                if !v.web.set_top_inset(points) && !self.no_inset_said {
                    eprintln!(
                        "vergence-web: this WebKit lacks the inset patch: pages are not laid out below the glass"
                    );
                    self.no_inset_said = true;
                }
            }
            WebRequest::Edit { command, .. } => v.web.edit(command),
            WebRequest::Find { text, case_sensitive, backwards, .. } => v.web.find(&text, case_sensitive, backwards),
            WebRequest::Choose { index, .. } => {
                if let Some(m) = v.menu.take() {
                    m.choose(index);
                }
            }
            WebRequest::Answer { ask, yes, text, .. } => match v.asks.remove(&ask) {
                Some(Ask::Permission(p)) => p.answer(yes),
                Some(Ask::Dialog(d)) => d.answer(yes, &text),
                None => {}
            },
            WebRequest::Close { .. }
            | WebRequest::Hello { .. }
            | WebRequest::Open { .. }
            | WebRequest::SaveDownload { .. } => {}
        }
        true
    }

    /// The program's answer to a download: saved at `path`, or canceled
    /// (empty, or not a full path).
    fn save_download(&mut self, program: u64, number: u32, path: &str) {
        let Some(s) = self.downloads.values().find(|s| s.program == program && s.number == number) else { return };
        if path.starts_with('/') {
            s.download.save(path);
        } else {
            s.download.cancel();
        }
    }

    /// The view is gone; `ours`: we end its region's window (else the
    /// server already has). Its program is told.
    fn close(&mut self, window: u32, ours: bool) {
        let Some(v) = self.views.remove(&window) else { return };
        if ours && v.joined {
            let _ = self.server.borrow_mut().send(&ClientMsg::Window(WinRequest::Destroy { window }));
        }
        let (program, number) = (v.program, v.number);
        drop(v);
        self.send(program, &WebEvent::Closed { view: number });
    }

    /// The program went away: its views with it.
    fn drop_program(&mut self, program: u64) {
        if let Some(p) = self.programs.remove(&program) {
            eprintln!("vergence-web: {} left", if p.app_id.is_empty() { "a program" } else { &p.app_id });
        }
        let windows: Vec<u32> = self.views.iter().filter(|(_, v)| v.program == program).map(|(w, _)| *w).collect();
        for w in windows {
            self.close(w, true);
        }
        // Nobody left to say where they go, or to show them.
        for s in self.downloads.values().filter(|s| s.program == program) {
            s.download.cancel();
        }
    }

    /// One message from the server. False: it ended the session for us.
    fn server_event(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::Window(WinEvent::Created { serial, window, .. }) => {
                if self.joining.remove(&serial).is_some()
                    && let Some(v) = self.views.get_mut(&window)
                {
                    v.joined = true;
                    let (program, number) = (v.program, v.number);
                    self.send(program, &WebEvent::Opened { view: number });
                }
            }
            ServerMsg::Error { serial, message, .. } => {
                if let Some(window) = self.joining.remove(&serial)
                    && let Some(v) = self.views.remove(&window)
                {
                    let (program, number) = (v.program, v.number);
                    drop(v);
                    self.send(program, &WebEvent::Refused { view: number, reason: message });
                } else {
                    eprintln!("vergence-web: the server refused something: {message}");
                }
            }
            // The clipboard: another program copied; another program pastes
            // what a page here copied.
            ServerMsg::Window(WinEvent::ClipboardOffer { kinds }) => vergence_web::clipboard::offered(&kinds),
            ServerMsg::Window(WinEvent::ClipboardSend { kind, fd }) => {
                use std::io::Write;
                if let Some(bytes) = vergence_web::clipboard::local_bytes(&kind)
                    && let Ok(own) = std::sync::Arc::try_unwrap(fd.0)
                {
                    let mut f = std::fs::File::from(own);
                    let _ = f.write_all(&bytes);
                }
            }
            ServerMsg::Window(WinEvent::Modifiers { depressed, locked, .. }) => {
                // The keyboard's, not a window's: every view keeps them.
                for v in self.views.values_mut() {
                    v.web.modifiers(depressed, locked);
                }
            }
            ServerMsg::Window(ev) => {
                let Some(window) = window_of_event(&ev) else { return };
                let Some(v) = self.views.get_mut(&window) else { return };
                if !handle_event(&self.server, window, &mut v.web, ev) {
                    // The region went away (its window closed, or removed).
                    self.close(window, false);
                }
            }
            _ => {}
        }
    }

    /// What WebKit said changed or asks, told to the views' programs.
    fn changes(&mut self, changes: Vec<Change>) {
        let mut out = Vec::new();
        for c in changes {
            let id = match &c {
                // Downloads are the programs', not a view's, once begun.
                Change::Download(d) => {
                    let Some(view) = d.view() else {
                        d.cancel();
                        continue;
                    };
                    view
                }
                Change::DownloadProgress(d, fraction) => {
                    if let Some(s) = self.downloads.get(d) {
                        out.push((s.program, WebEvent::DownloadProgress { download: s.number, fraction: *fraction }));
                    }
                    continue;
                }
                Change::DownloadDone(d, path, error) => {
                    if let Some(s) = self.downloads.remove(d) {
                        out.push((
                            s.program,
                            WebEvent::DownloadDone { download: s.number, path: path.clone(), error: error.clone() },
                        ));
                    }
                    continue;
                }
                Change::State(id)
                | Change::Hover(id, _)
                | Change::Crashed(id)
                | Change::LoadStarted(id)
                | Change::Mixed(id)
                | Change::LoadFailed(id, ..)
                | Change::NewView(id, ..)
                | Change::CloseRequested(id)
                | Change::ContextMenu(id, _)
                | Change::SelectList(id, ..)
                | Change::Permission(id, ..)
                | Change::Dialog(id, _)
                | Change::Found(id, _) => *id,
            };
            let Some(v) = self.views.values_mut().find(|v| v.web.id() == id) else { continue };
            let (program, view) = (v.program, v.number);
            match c {
                Change::State(_) | Change::Mixed(_) => {
                    if matches!(c, Change::Mixed(_)) {
                        v.mixed = true;
                    }
                    let title = v.web.title().unwrap_or_default();
                    if title != v.told.title {
                        out.push((program, WebEvent::Title { view, title: title.clone() }));
                        v.told.title = title;
                    }
                    let uri = v.web.uri();
                    if uri != v.told.uri {
                        out.push((program, WebEvent::Address { view, uri: uri.clone() }));
                        v.told.uri = uri;
                    }
                    let progress = v.web.progress();
                    if v.told.progress != Some(progress) {
                        out.push((program, WebEvent::Progress { view, fraction: progress.0, loading: progress.1 }));
                        v.told.progress = Some(progress);
                    }
                    let history = v.web.history();
                    if v.told.history != Some(history) {
                        out.push((program, WebEvent::History { view, back: history.0, forward: history.1 }));
                        v.told.history = Some(history);
                    }
                    if let Some(level) = v.web.security(v.mixed)
                        && v.told.security != Some(level)
                    {
                        out.push((program, WebEvent::Security { view, level }));
                        v.told.security = Some(level);
                    }
                }
                Change::LoadStarted(_) => v.mixed = false,
                Change::Hover(_, uri) => {
                    if uri != v.told.hover {
                        out.push((program, WebEvent::HoveredLink { view, uri: uri.clone() }));
                        v.told.hover = uri;
                    }
                }
                Change::Crashed(_) => out.push((program, WebEvent::Crashed { view })),
                Change::LoadFailed(_, uri, message) => out.push((program, WebEvent::LoadFailed { view, uri, message })),
                Change::NewView(_, uri, user) => out.push((program, WebEvent::NewViewRequested { view, uri, user })),
                Change::CloseRequested(_) => out.push((program, WebEvent::CloseRequested { view })),
                Change::ContextMenu(_, hit) => {
                    let (x, y) = v.web.pointer();
                    out.push((
                        program,
                        WebEvent::ContextMenu {
                            view,
                            x,
                            y,
                            link: hit.link,
                            image: hit.image,
                            media: hit.media,
                            editable: hit.editable,
                            selection: hit.selection,
                        },
                    ));
                }
                Change::SelectList(_, menu, (x, y, width, height), items) => {
                    // A list still open is closed first (the page opened another).
                    v.menu = Some(menu);
                    out.push((program, WebEvent::SelectList { view, x, y, width, height, items }));
                }
                Change::Permission(_, request, kind) => {
                    v.next_ask = v.next_ask.wrapping_add(1).max(1);
                    let ask = v.next_ask;
                    v.asks.insert(ask, Ask::Permission(request));
                    let origin = vergence_web::page::origin(&v.web.uri());
                    out.push((program, WebEvent::PermissionRequested { view, ask, kind, origin }));
                }
                Change::Dialog(_, dialog) => {
                    v.next_ask = v.next_ask.wrapping_add(1).max(1);
                    let ask = v.next_ask;
                    let (kind, message, text) = (dialog.kind, dialog.message.clone(), dialog.text.clone());
                    v.asks.insert(ask, Ask::Dialog(dialog));
                    out.push((program, WebEvent::ScriptDialog { view, ask, kind, message, text }));
                }
                Change::Found(_, matches) => out.push((program, WebEvent::Found { view, matches })),
                Change::Download(d) => {
                    self.next_download = self.next_download.wrapping_add(1).max(1);
                    let number = self.next_download;
                    out.push((
                        program,
                        WebEvent::Download { view, download: number, uri: d.uri(), name: d.name.clone() },
                    ));
                    self.downloads.insert(d.id(), Saving { number, program, download: d });
                }
                Change::DownloadProgress(..) | Change::DownloadDone(..) => {}
            }
        }
        for (program, e) in out {
            self.send(program, &e);
        }
    }
}

/// The window a server event is for (None: one that names no window).
fn window_of_event(ev: &WinEvent) -> Option<u32> {
    Some(match ev {
        WinEvent::Configure { window, .. }
        | WinEvent::Frame { window, .. }
        | WinEvent::Close { window }
        | WinEvent::PointerEnter { window, .. }
        | WinEvent::PointerLeave { window, .. }
        | WinEvent::PointerMotion { window, .. }
        | WinEvent::PointerButton { window, .. }
        | WinEvent::PointerAxis { window, .. }
        | WinEvent::KeyboardEnter { window, .. }
        | WinEvent::KeyboardLeave { window, .. }
        | WinEvent::Key { window, .. } => *window,
        _ => return None,
    })
}

unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

/// The service's socket, if this process is the one: a lock beside it decides
/// (two programs may start the service at once), then a socket left by one
/// that went away is replaced.
fn listen() -> Result<(UnixListener, std::fs::File), String> {
    let path = web::socket_path().ok_or("no XDG_RUNTIME_DIR")?;
    let lock_path = path.with_extension("lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    let _ = std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o600));
    // SAFETY: flock on a descriptor we own.
    if unsafe { flock(lock.as_raw_fd(), LOCK_EX | LOCK_NB) } != 0 {
        return Err("another vergence-web runs".into());
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    Ok((listener, lock))
}

/// Reads what a program sent; false: it hung up or broke the protocol.
fn read_program(service: &Rc<RefCell<Service>>, program: u64) -> bool {
    let mut requests = Vec::new();
    {
        let mut s = service.borrow_mut();
        let Some(p) = s.programs.get_mut(&program) else { return false };
        let mut buf = [0u8; 16384];
        loop {
            match (&p.stream).read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => p.reader.push(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }
        loop {
            match p.reader.next_frame() {
                Ok(Some(f)) => match WebRequest::decode(&f) {
                    Ok(r) => requests.push(r),
                    Err(_) => return false,
                },
                Ok(None) => break,
                Err(_) => return false,
            }
        }
    }
    for r in requests {
        vergence_web::debug(&format!("request {r:?}"));
        if !service.borrow_mut().request(program, r) {
            return false;
        }
    }
    true
}

/// Every message read from the server and not yet handled; false if the
/// connection broke (the service ends).
fn drain(service: &Rc<RefCell<Service>>, server: &Rc<RefCell<Client>>) -> bool {
    loop {
        // The connection's borrow ends with this statement.
        let m = server.borrow_mut().try_event();
        match m {
            Ok(Some(m)) => service.borrow_mut().server_event(m),
            Ok(None) => return true,
            Err(_) => {
                eprintln!("vergence-web: lost the server");
                vergence_web::quit();
                return false;
            }
        }
    }
}

/// The server's clipboard for WPE's (vergence_web::clipboard).
struct ServerClipboard {
    server: Rc<RefCell<Client>>,
    service: Rc<RefCell<Service>>,
}

impl vergence_web::clipboard::Backend for ServerClipboard {
    /// Asked of the server and waited for (WPE reads at once); what came in
    /// meanwhile is handled from GLib's next turn.
    fn read(&mut self, format: &str) -> Option<Vec<u8>> {
        let reply = {
            let mut c = self.server.try_borrow_mut().ok()?;
            c.request(|serial| ClientMsg::Window(WinRequest::Paste { serial, kind: format.into() })).ok()?
        };
        let (service, server) = (self.service.clone(), self.server.clone());
        vergence_web::every(
            1,
            Box::new(move || {
                drain(&service, &server);
                false
            }),
        );
        let ServerMsg::Window(WinEvent::ClipboardData { fd, .. }) = reply else { return None };
        read_pipe(fd)
    }

    fn offer(&mut self, formats: Vec<String>) {
        if formats.is_empty() {
            return;
        }
        let input_serial = vergence_web::host::last_input_serial();
        if let Ok(mut c) = self.server.try_borrow_mut() {
            let _ = c.send(&ClientMsg::Window(WinRequest::Copy { input_serial, kinds: formats }));
        }
    }
}

/// All a pipe holds, up to 16 MiB, giving up after 2 s of nothing.
fn read_pipe(fd: vergence_protocol::window::Fd) -> Option<Vec<u8>> {
    use std::io::Read;
    let own = std::sync::Arc::try_unwrap(fd.0).ok()?;
    let mut f = std::fs::File::from(own);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        let raw = f.as_raw_fd();
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() || !sock::poll_readable(&[Some(raw)], Some(wait)).ok()?.first().copied().unwrap_or(false) {
            return None;
        }
        match f.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > 16 << 20 {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Ends the service before it served: said, and its socket taken away.
fn fail(e: String) -> ! {
    eprintln!("vergence-web: {e}");
    if let Some(p) = web::socket_path() {
        let _ = std::fs::remove_file(p);
    }
    std::process::exit(1);
}

fn main() {
    let (listener, _lock) = match listen() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("vergence-web: {e}");
            std::process::exit(if e.starts_with("another") { 0 } else { 1 });
        }
    };
    let socket = web::socket_path();
    let server = match Client::connect("vergence-web") {
        Ok(c) => Rc::new(RefCell::new(c)),
        Err(e) => fail(format!("no Vergence session: {e:?}")),
    };
    let platform = match Platform::new() {
        Ok(p) => p,
        Err(e) => fail(e),
    };
    eprintln!(
        "vergence-web: serving, drawing on the {}",
        if vergence_web::on_gpu() { "GPU (dmabuf)" } else { "processor (shared memory)" }
    );
    let linger =
        Duration::from_secs(std::env::var("VERGENCE_WEB_LINGER").ok().and_then(|v| v.parse().ok()).unwrap_or(30));
    let service = Rc::new(RefCell::new(Service {
        platform,
        server: server.clone(),
        programs: HashMap::new(),
        views: HashMap::new(),
        joining: HashMap::new(),
        downloads: HashMap::new(),
        next_download: 0,
        no_inset_said: false,
        next_program: 0,
        next_window: 0,
        idle_since: None,
    }));

    // What WebKit says changed.
    {
        let service = service.clone();
        vergence_web::on_changes(Box::new(move |c| service.borrow_mut().changes(c)));
    }

    // The clipboard between pages and other programs: the server's.
    vergence_web::clipboard::set_backend(Box::new(ServerClipboard {
        server: server.clone(),
        service: service.clone(),
    }));

    // The server: its events for our regions' windows.
    {
        let service = service.clone();
        let fd = server.borrow().raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |ok| {
                let alive = ok && matches!(server.borrow_mut().read_ready(), Ok(true));
                if !drain(&service, &server) {
                    return false;
                }
                if !alive {
                    eprintln!("vergence-web: the session ended");
                    vergence_web::quit();
                }
                alive
            }),
        );
    }

    // Programs connecting.
    {
        let service = service.clone();
        let fd = listener.as_raw_fd();
        vergence_web::watch(
            fd,
            Box::new(move |ok| {
                if !ok {
                    return false;
                }
                let Ok((stream, _)) = listener.accept() else { return true };
                if stream.set_nonblocking(true).is_err() {
                    return true;
                }
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let program = {
                    let mut s = service.borrow_mut();
                    s.next_program += 1;
                    let id = s.next_program;
                    let pfd = stream.as_raw_fd();
                    s.programs.insert(
                        id,
                        Program { stream, reader: FrameReader::new(), app_id: String::new(), welcomed: false },
                    );
                    (id, pfd)
                };
                let (id, pfd) = program;
                let service = service.clone();
                vergence_web::watch(
                    pfd,
                    Box::new(move |ok| {
                        if ok && read_program(&service, id) {
                            return true;
                        }
                        service.borrow_mut().drop_program(id);
                        false
                    }),
                );
                true
            }),
        );
    }

    // Gone a while after the last view and program.
    {
        let service = service.clone();
        vergence_web::every(
            1000,
            Box::new(move || {
                let mut s = service.borrow_mut();
                if !s.programs.is_empty() || !s.views.is_empty() || !s.downloads.is_empty() {
                    s.idle_since = None;
                    return true;
                }
                let since = *s.idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= linger {
                    vergence_web::quit();
                    return false;
                }
                true
            }),
        );
    }

    vergence_web::run_loop();
    // Views first (WebKit's), then the socket; the lock goes with the process.
    service.borrow_mut().views.clear();
    if let Some(p) = &socket {
        let _ = std::fs::remove_file(p);
    }
}
