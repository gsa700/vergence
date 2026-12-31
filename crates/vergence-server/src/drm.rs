// Based on Smithay's anvil udev backend (MIT; see LICENSE-smithay.txt), cut down for
// Vergence: server milestone 1, stage 2 (the real monitors).
//
// Every GPU with connectors, every connected monitor, libinput, a libseat session
// (seatd on FreeBSD). The seat's primary GPU draws every screen; a screen on another
// GPU (an HDMI port on a second, NVIDIA card) is drawn by the primary into a linear
// buffer allocated on the GPU that shows it (GPUs milestone 1, step 3: "drawn here,
// shown there"; both GPUs render and import linear XRGB, gpus.rs).
// Each monitor's scale comes from its own EDID (read from DRM, parsed by
// vergence-edid, derived by vergence-profile), so every app draws natively at each
// panel's calculated scale (Mode B). Left to right as
// VERGENCE_LEFT_TO_RIGHT says (connector names), else in the order the screens
// were connected. Ctrl+Alt+Backspace quits; Ctrl+Alt+Fn
// switches consoles (input.rs).

use crate::wake::InsertMarked;
use std::{collections::HashMap, path::Path, time::Duration};

use smithay::{
    backend::{
        allocator::{
            Fourcc,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
            compositor::FrameFlags,
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
        },
        egl::{EGLContext, EGLDisplay},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            ImportDma, ImportMemWl,
            element::{memory::MemoryRenderBufferRenderElement, surface::WaylandSurfaceRenderElement},
            gles::GlesRenderer,
        },
        session::{Event as SessionEvent, Session, libseat::LibSeatSession},
        udev::{UdevBackend, all_gpus, primary_gpu},
    },
    output::{Mode as WlMode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{
            EventLoop,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{Device as ControlDevice, ModeTypeFlags, connector, crtc, property},
        input::Libinput,
        rustix::fs::OFlags,
    },
    utils::{DeviceFd, Logical, Point, Rectangle, Transform},
    wayland::fractional_scale::with_fractional_scale,
};
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanner};

use crate::Server;

smithay::backend::renderer::element::render_elements! {
    /// A screen on another GPU: the frame the primary drew, as a texture there.
    pub RelayElements<=GlesRenderer>;
    Texture = smithay::backend::renderer::element::texture::TextureRenderElement<smithay::backend::renderer::gles::GlesTexture>,
}

smithay::backend::renderer::element::render_elements! {
    pub OutputElements<=GlesRenderer>;
    Scene = crate::decor::SceneElement,
    PointerTheme = MemoryRenderBufferRenderElement<GlesRenderer>,
    PointerSurface = WaylandSurfaceRenderElement<GlesRenderer>,
    /// Through the magnifier (zoom.rs).
    Zoomed = crate::zoom::Zoomed,
}

/// A screen's elements, front first: the pointer (unless a finger pointed
/// last, touch.rs) and the scene.
fn screen_elements(
    state: &mut Server,
    renderer: &mut GlesRenderer,
    output: &Output,
    geo: Rectangle<i32, Logical>,
    scale: f64,
    pointer_at: Point<f64, Logical>,
) -> Vec<crate::zoom::Inner> {
    let mut elements = Vec::new();
    // Behind Vergence Remote's curtain the desk's monitors draw no pointer: it
    // is the remote person's, moving, and the desk would see where they work.
    let curtained = state.lock.curtain && !state.remote.drawing;
    if geo.to_f64().contains(pointer_at) && !state.touch.fingers_last && !curtained {
        let at = (pointer_at - geo.loc.to_f64()).to_physical(smithay::utils::Scale::from(scale));
        let time = state.start_time.elapsed();
        for d in state.pointer_image.elements(renderer, at, scale, time) {
            elements.push(match d {
                crate::cursor::Drawn::Theme(e) => crate::zoom::Inner::PointerTheme(e),
                crate::cursor::Drawn::Surface(e) => crate::zoom::Inner::PointerSurface(e),
            });
        }
        // An animated pointer changes by itself at its next frame (wake.rs).
        if let Some(next) = state.pointer_image.next_frame {
            state.redraw_at(std::time::Instant::now() + next);
        }
    }
    // Super+Shift+4's picker, over everything but the pointer, and the last
    // screenshot's thumbnail (capture.rs). Never over the lock: a thumbnail is
    // a picture of the session.
    if !state.lock_drawn() {
        elements.extend(state.capture_camera_element(renderer, geo, scale).map(crate::zoom::Inner::Scene));
        elements.extend(state.capture_pick_element(renderer, geo, scale).map(crate::zoom::Inner::Scene));
        elements.extend(state.shot_element(renderer, geo, scale).map(crate::zoom::Inner::Scene));
        elements.extend(state.bar_element(renderer, geo, scale).map(crate::zoom::Inner::Scene));
    }
    elements.extend(state.scene(renderer, output, scale).into_iter().map(crate::zoom::Inner::Scene));
    elements
}

type Manager = DrmOutputManager<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
type Out = DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

/// A screen: which GPU shows it (an index into Backend::devices) and its CRTC
/// there (CRTC handles are per GPU).
type Key = (usize, crtc::Handle);

/// A GPU that shows screens: its outputs and its connector scanner.
struct Device {
    manager: Manager,
    scanner: DrmScanner,
    /// A GPU other than the primary: its own renderer, which copies the frame
    /// the primary drew into its own scan-out buffer (nouveau scans out of its
    /// video memory only, and the Intel GPU cannot draw there: EGL BAD_ALLOC).
    renderer: Option<GlesRenderer>,
    /// Its device node's path, for the log.
    path: String,
    /// A thread is probing its connectors (probe_gpu): one at a time.
    probing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

struct Surface {
    /// The next frame is drawn in full (redraw_in_full): asked through that
    /// frame's own damage, see render_with.
    full_due: bool,
    /// Where its frames' time goes (VERGENCE_FRAME_TIMES).
    times: FrameTimes,
    output: Output,
    /// How its frames get out: to a monitor's connector, or (headless
    /// milestone 1) nowhere but memory.
    present: Present,
    connector: String,
    /// When this monitor was last drawn (the watchdog, below).
    last: std::time::Instant,
    scale: f64,
    /// For working the scale out again (displays.rs): the monitor's id, its
    /// mode in pixels and its size in millimeters.
    id: String,
    px: (u32, u32),
    mm: Option<(u32, u32)>,
    /// The monitor's EDID (or its connector name when it has none): its identity.
    edid: Vec<u8>,
    /// Its wl_output global, removed when the monitor goes.
    global: smithay::reexports::wayland_server::backend::GlobalId,
    /// On another GPU: the buffers the primary draws into (system memory,
    /// linear), and the hidden scale-1 output the copy is shown through.
    relay: Option<Relay>,
    /// The monitor's modes (each once) and the one running, for the bus.
    modes: Vec<vergence_protocol::bus::ModeInfo>,
    mode: u32,
    /// When it was connected, in order: screens a setup has no places for
    /// are laid out in this order, so a new one goes on the right.
    since: u64,
    /// Variable refresh (FreeSync, Adaptive-Sync): whether the monitor and
    /// its GPU can change the refresh without a modeset, the choice for it
    /// (desktop.toml), and whether it is on (None: not set by us yet).
    vrr_capable: bool,
    vrr: crate::displays::Vrr,
    vrr_on: Option<bool>,
    /// Its colors corrected by its profile (color.rs).
    colors: crate::color::Colors,
    /// Drawing on change (wake.rs): the last look found nothing new and no
    /// frame or timer is coming by itself; drawn again when something happens.
    idle: bool,
    /// Draws begun, so a look arranged for an idle screen is dropped if the
    /// screen was drawn meanwhile.
    renders: u64,
    /// This draw is the watchdog's once-a-second look at an idle screen, and
    /// when such a look last found a change no event announced (logged).
    by_watchdog: bool,
    unannounced_logged: Option<std::time::Instant>,
    /// Its frames refused in a row, and when the next is tried.
    refusals: Refusals,
}

/// How a screen's frames get out (headless milestone 1, step 1).
enum Present {
    /// A monitor: Smithay's DRM output on its CRTC, and its connector (to set
    /// it up again in another mode).
    Drm { out: Out, handle: connector::Handle },
    /// A screen in memory (`vctl screen add`, headless milestone 1, step 2):
    /// drawn into an offscreen texture of the primary's renderer (no GBM, so
    /// a machine with no GPU has them too), at its refresh by a timer.
    Memory(MemoryScreen),
}

struct MemoryScreen {
    tex: smithay::backend::renderer::gles::GlesTexture,
    damage: smithay::backend::renderer::damage::OutputDamageTracker,
    /// A frame's time, standing in for the monitor's VBlank.
    interval: Duration,
}

/// The "GPU" of screens in memory, in their Key (no CRTC: a number of ours).
const MEMORY: usize = usize::MAX;
static MEMORY_SCREENS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

impl Surface {
    /// The monitor's DRM output; None for a screen that is not a monitor.
    fn drm(&mut self) -> Option<&mut Out> {
        match &mut self.present {
            Present::Drm { out, .. } => Some(out),
            Present::Memory(_) => None,
        }
    }

    fn handle(&self) -> Option<connector::Handle> {
        match &self.present {
            Present::Drm { handle, .. } => Some(*handle),
            Present::Memory(_) => None,
        }
    }

    /// The frame queued last is on the screen (its VBlank, or the watchdog).
    fn frame_submitted(&mut self) {
        if let Some(out) = self.drm() {
            let _ = out.frame_submitted();
        }
    }

    /// One frame of this screen's running mode: how long to wait before
    /// looking for changes again when nothing changed (no VBlank comes
    /// without a frame, so a timer stands in for it). A fixed 16 ms here made
    /// a 144 Hz monitor start drawing up to two refreshes late after a quiet
    /// stretch.
    fn frame_interval(&self) -> Duration {
        if let Present::Memory(m) = &self.present {
            return m.interval;
        }
        let mhz = self.modes.get(self.mode as usize).map_or(60_000, |m| m.refresh_mhz).clamp(1_000, 500_000);
        Duration::from_micros(1_000_000_000 / mhz as u64)
    }

    /// Variable refresh on or off for the frames from now on, as the choice
    /// says: `fullscreen` when a full-screen window covers this screen.
    fn follow_vrr(&mut self, fullscreen: bool) {
        if !self.vrr_capable {
            return;
        }
        let want = match self.vrr {
            crate::displays::Vrr::Off => false,
            crate::displays::Vrr::Fullscreen => fullscreen,
            crate::displays::Vrr::Always => true,
        };
        if self.vrr_on == Some(want) {
            return;
        }
        let name = self.connector.clone();
        let Some(out) = self.drm() else { return };
        match out.with_compositor(|c| c.use_vrr(want)) {
            Ok(()) => {
                tracing::info!("{name}: variable refresh {}", if want { "on" } else { "off" });
                self.vrr_on = Some(want);
            }
            Err(e) => {
                // Not asked again every frame: the screen is taken as unable.
                tracing::warn!("{name}: variable refresh {}: {e:?}", if want { "on" } else { "off" });
                self.vrr_capable = false;
            }
        }
    }

    /// Draw it in full next time: something changed that no element of the
    /// scene tells of. The scan-out buffers stay. Dropping them (reset_buffers)
    /// also draws in full, but each new buffer's first frame costs the driver
    /// its mapping: about 20 ms for a 5K buffer on integrated graphics, the
    /// server held meanwhile, and this is asked for at every step of a drag.
    fn redraw_in_full(&mut self) {
        if self.drm().is_some() {
            self.full_due = true;
        }
    }

    /// The scan-out buffers let go, made anew as frames need them: only where
    /// the ones held may no longer be good (a VBlank lost, the displays or
    /// the renderer set up again). Drawn in full after, as any new buffer is.
    fn reset_buffers(&mut self) {
        if let Some(out) = self.drm() {
            out.reset_buffers();
        }
        self.relay_again();
    }

    /// On another GPU: what its screen shows is no longer known to be the
    /// relay's buffer (a copy or its flip failed, the screen was off or
    /// another console's), so the next frame is drawn and copied whole.
    /// Without this a screen where nothing changed since got no frame at all:
    /// the primary found no damage, and the copy was never reached. Drawn
    /// again, not copied again: the buffer may hold what must not be seen
    /// now (the session, on a screen locked since).
    fn relay_again(&mut self) {
        if let Some(r) = self.relay.as_mut() {
            r.turn.again();
            r.buf.sync = None;
        }
    }
}

/// The order screens were connected in (Surface::since).
static CONNECTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// "Drawn here, shown there" (GPUs milestone 1, step 3): the primary draws
/// the screen into one linear buffer in its own memory, and the showing GPU
/// takes it in as a texture and copies **only what changed** into its own
/// scan-out buffers (its compositor's damage tracking, fed the primary's
/// damage). A full 4K copy takes nouveau 60 to 77 ms (reading system memory
/// over PCIe), so copying whole frames could not keep up and the screen
/// flipped to half-copied ones. The two steps take
/// turns on the one buffer: the primary draws, the showing GPU copies once the
/// primary's fence has signaled (checked, never waited on), and finishes its
/// copy before the flip and before the primary draws again.
struct Relay {
    buf: RelayBuf,
    /// The buffer as a texture on the showing GPU, with the damage of each
    /// draw recorded on it (imported at the first copy).
    shown: Option<
        smithay::backend::renderer::element::texture::TextureRenderBuffer<
            smithay::backend::renderer::gles::GlesTexture,
        >,
    >,
    turn: RelayTurn,
    /// The area the last draw changed, in pixels (for the log).
    last_damage_px: i64,
    damage: smithay::backend::renderer::damage::OutputDamageTracker,
    /// The output the showing GPU's frame goes through: the screen's mode at scale 1.
    _plain: Output,
}

/// Where a relay is: what its buffer holds and whether that is still to be copied.
#[derive(Default)]
struct RelayTurn {
    /// The buffer holds the newest frame, for the next to be drawn over.
    drawn: bool,
    /// A frame is drawn and not copied yet.
    pending: bool,
    /// How often the session had locked when it was drawn (lock.rs `times`).
    locks: u64,
    /// It shows a private window, or the password prompt: no picture is made of it.
    secret: bool,
}

impl RelayTurn {
    /// The buffer's age, for the damage tracker. The one buffer always
    /// holds the newest frame (the last call drew into it, or nothing had
    /// changed), so its age is 1; 0 draws all of it. (Counting calls since it
    /// was drawn ran past the few frames the tracker keeps, and every frame
    /// was drawn and copied whole: 8.3 million pixels, 40 to 65 ms on nouveau.)
    fn age(&self) -> usize {
        usize::from(self.drawn)
    }

    /// A turn begins, the session having locked `locks` times: a frame drawn
    /// before the last lock is never copied after it (it shows the session,
    /// and would count as the lock's own frame). Colors for a meter are
    /// counted in with them (measure.rs), for the same reason.
    fn begin(&mut self, locks: u64) {
        if self.locks != locks {
            self.again();
            self.locks = locks;
        }
    }

    /// The primary drew a frame into the buffer.
    fn drew(&mut self) {
        self.drawn = true;
        self.pending = true;
    }

    /// The next frame drawn and copied whole, whatever changed.
    fn again(&mut self) {
        (self.drawn, self.pending) = (false, false);
    }
}

struct RelayBuf {
    dmabuf: smithay::backend::allocator::dmabuf::Dmabuf,
    /// Its drawing's fence, until copied.
    sync: Option<smithay::backend::renderer::sync::SyncPoint>,
}

/// What a relay turn did.
enum Relayed {
    /// A frame went to the screen (a VBlank follows).
    Shown,
    /// Nothing changed.
    Nothing,
    /// A frame is drawn but its fence has not signaled: look again soon.
    Waiting,
    /// A screen in memory whose viewers can take no frame yet: look again at
    /// its next frame.
    Held,
}

pub struct Backend {
    renderer: GlesRenderer,
    /// The renderer a GPU reset replaced (renew_renderer), kept until the
    /// next reset: a recording's readbacks already handed to its worker
    /// thread map that renderer's memory, which dropping it would unmap
    /// under them.
    retired: Option<GlesRenderer>,
    /// The primary GPU's buffers, for the frames of screens on other GPUs
    /// (None headless: no monitors, so no relays).
    gbm: Option<GbmDevice<DrmDeviceFd>>,
    /// `devices[0]` is the primary GPU, the one that draws.
    devices: Vec<Device>,
    surfaces: HashMap<Key, Surface>,
    /// The seat is another console's (a VT switch away, the login screen):
    /// nothing is drawn until it comes back (drawing anyway failed ten frames
    /// a second, 10,000 log lines, while the login screen had the seat).
    paused: bool,
    /// Monitors that came back while the screens were off (energy.rs), set up by
    /// screens_on. Setting one up turns it on, and a monitor that drops off in
    /// standby (some do) then woke and dropped again.
    waiting: Vec<(usize, connector::Handle, crtc::Handle)>,
    /// GPUs other than the primary with connectors but no screen on them yet:
    /// not opened, so they sleep (wake_gpus opens one when a screen comes).
    sleeping: Vec<String>,
    /// Tells the main loop that a thread has woken another GPU and probed its
    /// connectors (screens_on), so its scan is quick.
    probed: smithay::reexports::calloop::channel::Sender<usize>,
    /// Remote views (remote milestone 1, step 1): screens drawn again at a
    /// viewer's size and scale, for Vergence Remote.
    remotes: Vec<RemoteView>,
}

/// A report every 2 s per screen of where its frames' time goes (building
/// the scene, rendering it), how many elements, and whether the pointer rode
/// the cursor plane; for measuring on slow GPUs. On with VERGENCE_FRAME_TIMES,
/// or while `$XDG_RUNTIME_DIR/vergence-frame-times` exists (looked for once a
/// second), so a running session can be measured.
pub fn frame_times_on() -> bool {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static FILE: AtomicBool = AtomicBool::new(false);
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    if *ENV.get_or_init(|| std::env::var_os("VERGENCE_FRAME_TIMES").is_some()) {
        return true;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if LOOKED.swap(now, Ordering::Relaxed) != now {
        let on = std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|d| std::path::Path::new(&d).join("vergence-frame-times").exists());
        FILE.store(on, Ordering::Relaxed);
    }
    FILE.load(Ordering::Relaxed)
}

/// A screen's frame times since its last report.
#[derive(Default)]
struct FrameTimes {
    since: Option<std::time::Instant>,
    frames: u32,
    shown: u32,
    build_us: u64,
    build_max_us: u64,
    render_us: u64,
    render_max_us: u64,
    elements: usize,
    cursor_plane: u32,
    cursor_drawn: u32,
    /// When the frame on its way to the screen was handed over, and how many
    /// came more than half a refresh after the one they were meant for: the
    /// GPU was not done in time. The other times are the CPU's.
    queued: Option<std::time::Instant>,
    late: u32,
    /// The GPU's time as of the last report ([`gpu_used`]).
    gpu: std::collections::BTreeMap<u64, u64>,
}

/// The time each of this process's GPU contexts has kept the GPU's drawing
/// engine busy, in ns by the kernel's number for it (i915 and amdgpu count
/// it in fdinfo): the screens' and the windows' scenes' are two of them.
fn gpu_used() -> std::collections::BTreeMap<u64, u64> {
    let mut used = std::collections::BTreeMap::new();
    for f in std::fs::read_dir("/proc/self/fdinfo").into_iter().flatten().flatten() {
        let Ok(text) = std::fs::read_to_string(f.path()) else { continue };
        let number =
            |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
        if let (Some(id), Some(ns)) =
            (number("drm-client-id:"), number("drm-engine-render:").or_else(|| number("drm-engine-gfx:")))
        {
            used.insert(id, ns);
        }
    }
    used
}

impl FrameTimes {
    fn add(&mut self, build: Duration, render: Duration, elements: usize, cursor_plane: Option<bool>, shown: bool) {
        let (b, r) = (build.as_micros() as u64, render.as_micros() as u64);
        self.since.get_or_insert_with(std::time::Instant::now);
        self.frames += 1;
        self.shown += u32::from(shown);
        self.build_us += b;
        self.build_max_us = self.build_max_us.max(b);
        self.render_us += r;
        self.render_max_us = self.render_max_us.max(r);
        self.elements = self.elements.max(elements);
        match cursor_plane {
            Some(true) => self.cursor_plane += 1,
            Some(false) => self.cursor_drawn += 1,
            None => {}
        }
    }

    /// The frame handed over is on the screen, whose refresh takes `interval`.
    fn on_screen(&mut self, interval: Duration) {
        self.late += u32::from(self.queued.take().is_some_and(|q| q.elapsed() > interval * 3 / 2));
    }

    fn report(&mut self, name: &str) {
        let Some(since) = self.since else { return };
        if since.elapsed() < Duration::from_secs(2) || self.frames == 0 {
            return;
        }
        let n = self.frames as u64;
        let used = gpu_used();
        let gpu: Vec<String> = used
            .iter()
            .filter_map(|(id, ns)| {
                let ms = ns.saturating_sub(*self.gpu.get(id)?) as f64 / 1e6;
                (ms >= 0.1).then(|| format!("context {id} {ms:.0} ms"))
            })
            .collect();
        tracing::info!(
            "frames {name}: {} looked, {} shown, {} late in {:.1} s; build avg {:.1} max {:.1} ms; render avg {:.1} max {:.1} ms; \
             up to {} elements; pointer on the cursor plane {} of {}; GPU busy: {}",
            self.frames,
            self.shown,
            self.late,
            since.elapsed().as_secs_f64(),
            self.build_us as f64 / n as f64 / 1000.0,
            self.build_max_us as f64 / 1000.0,
            self.render_us as f64 / n as f64 / 1000.0,
            self.render_max_us as f64 / 1000.0,
            self.elements,
            self.cursor_plane,
            self.cursor_plane + self.cursor_drawn,
            if gpu.is_empty() { "not known".into() } else { gpu.join(", ") },
        );
        *self = FrameTimes { gpu: used, queued: self.queued, ..FrameTimes::default() };
    }
}

/// A screen's frames refused in a row before its GPU's displays are set up
/// again; tried that often every RETRY_FIRST, then less and less often, down
/// to every RETRY_LAST.
const FLIPS_REFUSED: u32 = 5;
const RETRY_FIRST: Duration = Duration::from_millis(100);
const RETRY_LAST: Duration = Duration::from_secs(3);
/// Set up again, and its frames still refused: once more after this.
const RESET_AGAIN: Duration = Duration::from_secs(30);
/// But no more than this often in a run while another screen of the GPU takes
/// its frames: it goes dark each time, and this one is not helped.
const RESETS_SPARING: u32 = 3;

/// A screen's run of refused frames (its drawing, copy or page flip failed);
/// a good frame ends the run. Each try costs a whole frame on a second GPU,
/// and setting the displays up again turns every monitor of the GPU dark, so
/// a screen that keeps failing is tried seldom and that is done at long
/// intervals. Where setting them up failed too (a GPU still resetting), it is
/// done again at every try: nothing else brings the screens back.
#[derive(Default)]
struct Refusals {
    run: u32,
    until: Option<std::time::Instant>,
    /// How setting the displays up went last in this run, and when it may be
    /// done again after it worked.
    reset: Option<bool>,
    reset_after: Option<std::time::Instant>,
    /// How often it worked in this run, and did not help.
    resets: u32,
}

/// What to do about a refused frame.
#[derive(Debug, PartialEq)]
struct Refused {
    /// The first of its run: logged.
    first: bool,
    /// Set the GPU's displays up again.
    reset: bool,
    /// Try again after this.
    wait: Duration,
}

impl Refusals {
    /// `may_reset`: a failure that setting the displays up again may mend
    /// (any may, once that failed: the GPU was left switched off).
    /// `others`: another screen of its GPU takes its frames.
    fn refused(&mut self, may_reset: bool, others: bool, now: std::time::Instant) -> Refused {
        self.run = self.run.saturating_add(1);
        let failed = self.reset == Some(false);
        let reset = (may_reset || failed)
            && (failed || !others || self.resets < RESETS_SPARING)
            && self.run >= FLIPS_REFUSED
            && self.reset_after.is_none_or(|t| now >= t);
        let wait = (RETRY_FIRST * (1 << self.run.saturating_sub(FLIPS_REFUSED).min(5))).min(RETRY_LAST);
        self.until = Some(now + wait);
        Refused { first: self.run == 1, reset, wait }
    }

    /// Its GPU's displays were set up again, or could not be. True when that
    /// is news in this run: logged.
    fn was_reset(&mut self, worked: bool, now: std::time::Instant) -> bool {
        if worked {
            self.resets += 1;
            self.reset_after = Some(now + RESET_AGAIN);
            // Dark until its next frame, which may well be taken now.
            self.until = Some(now + RETRY_FIRST);
        }
        self.reset.replace(worked) != Some(worked)
    }

    fn good(&mut self) {
        *self = Refusals::default();
    }

    /// Not to be drawn yet, whatever asks: the try arranged is the next.
    fn holds(&self, now: std::time::Instant) -> bool {
        self.until.is_some_and(|t| now < t)
    }

    /// A new start: drawn when asked, and a new run if that is refused (the
    /// screens or the session came back, or the session locks). That the GPU was
    /// left switched off is kept: only setting its displays up mends it.
    fn at_once(&mut self) {
        *self = Refusals { reset: self.reset.filter(|worked| !worked), ..Refusals::default() };
    }
}

pub fn run(event_loop: &mut EventLoop<Server>, state: &mut Server) -> Result<(), Box<dyn std::error::Error>> {
    let (session, notifier) = LibSeatSession::new()?;
    let seat = session.seat();
    tracing::info!("seat {seat}");

    // The boot GPU, unless it has no display connectors at all (a render-only
    // GPU: with no boot GPU the lookup falls back to the first, on a
    // Raspberry Pi its v3d); then the GPU the screens hang off.
    let path = primary_gpu(&seat)?
        .filter(|p| has_connectors(p))
        .or_else(|| display_gpu(all_gpus(&seat).ok()?))
        .ok_or("no GPU")?;
    let node = DrmNode::from_path(&path)?;
    tracing::info!("GPU {} ({:?}, render node {:?})", path.display(), node.ty(), node.node_with_type(NodeType::Render));

    let mut session_handle = session.clone();
    let fd = session_handle.open(&path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, drm_notifier) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;
    // The pointer fits the cursor plane, so moving it needs no frame.
    let (cw, ch) = drm.cursor_size().into();
    crate::cursor::set_max_cursor_px(cw.min(ch));
    tracing::info!("pointer: the cursor plane takes up to {cw}x{ch} px");

    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new(&display)?;
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    let name = gl_renderer(&mut renderer);
    tracing::info!("gpu: {} draws with {name}", path.display());
    let render_formats: FormatSet = renderer.egl_context().dmabuf_render_formats().iter().copied().collect();
    // Every GPU on the seat, probed and logged (GPUs milestone 1, step 1).
    let formats = crate::gpus::formats_of(renderer.egl_context());
    state.gpus = crate::gpus::probe(&mut session_handle, &seat, &path, drm.device_fd(), &formats);
    state.shm_formats_from(&renderer);

    // GPU buffers from apps (linux-dmabuf v4): Xwayland's glamor and GL apps draw on
    // the GPU and hand their buffers over without a copy. Without it Xwayland fell
    // back to software and AlbumWall managed ~4 frames a second at 3.28.
    // The feedback names the render node: Mesa opens the device by its number.
    // A display-only chip (a Raspberry Pi's vc4, most ARM boards') has no
    // render node: apps draw on the GPU that renders for it (Mesa pairs the
    // two for our own drawing), the seat's other render node.
    let render_node = node
        .node_with_type(NodeType::Render)
        .and_then(|r| r.ok())
        .or_else(|| other_render_node(&seat, &path))
        .unwrap_or(node);
    match smithay::wayland::dmabuf::DmabufFeedbackBuilder::new(render_node.dev_id(), renderer.dmabuf_formats()).build()
    {
        Ok(feedback) => {
            let mut dmabuf_state = smithay::wayland::dmabuf::DmabufState::new();
            let global = dmabuf_state.create_global_with_default_feedback::<Server>(&state.display_handle, &feedback);
            state.dmabuf = Some((dmabuf_state, global));
            tracing::info!("linux-dmabuf on {render_node:?}");
        }
        Err(e) => tracing::warn!("linux-dmabuf: {e:?}"),
    }
    session_render_node(render_node);

    let primary_gbm = gbm.clone();
    let manager = DrmOutputManager::new(
        drm,
        GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT),
        GbmFramebufferExporter::new(gbm.clone(), Some(node).into()),
        Some(gbm),
        [Fourcc::Abgr8888, Fourcc::Argb8888],
        render_formats.clone(),
    );

    let mut devices = vec![Device {
        manager,
        scanner: DrmScanner::new(),
        renderer: None,
        path: path.display().to_string(),
        probing: Default::default(),
    }];
    // The other GPUs with connectors: the primary draws their screens into
    // linear buffers in its own memory, and each copies the frame into its
    // own scan-out buffer with its own renderer (step 3). Their VBlank sources below.
    let mut notifiers = Vec::new();
    let mut sleeping = Vec::new();
    let others: Vec<String> =
        state.gpus.iter().filter(|g| !g.primary && !g.connectors.is_empty()).map(|g| g.path.clone()).collect();
    for other in others {
        // No screen on it: left asleep, opened when one is plugged in (the
        // udev source below, wake_gpus). Opening it, or making its copier,
        // wakes a sleeping card (1.8 s for a laptop's NVIDIA card).
        if crate::gpus::has_screen(&other) == Some(false) {
            tracing::info!("gpu: {other}: no screen on it; left asleep until one is plugged in");
            sleeping.push(other);
            continue;
        }
        match open_other(&mut session_handle, &other) {
            Ok((dev, notifier)) => {
                tracing::info!(
                    "gpu: {other} shows screens: drawn by {}, copied there by its own renderer",
                    path.display()
                );
                notifiers.push((devices.len(), notifier));
                devices.push(dev);
            }
            Err(e) => tracing::warn!("gpu: {other}: cannot show screens on it: {e}"),
        }
    }
    // The other GPUs' connectors after a thread woke them (screens_on): scanned
    // here, now quickly, as the card is awake.
    let (probed, probed_rx) = smithay::reexports::calloop::channel::channel::<usize>();
    event_loop.handle().insert_marked(probed_rx, |event, _, state| {
        if let smithay::reexports::calloop::channel::Event::Msg(gpu) = event {
            let anchors = state.window_anchors();
            if scan_gpu(state, gpu, false) {
                setup_changed(state, anchors);
            }
        }
    })?;
    state.backend = Some(Backend {
        renderer,
        gbm: Some(primary_gbm),
        devices,
        surfaces: HashMap::new(),
        paused: false,
        waiting: Vec::new(),
        sleeping,
        probed,
        remotes: Vec::new(),
        retired: None,
    });
    state.session = Some(session.clone());

    // Input from every device on the seat.
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(&seat).map_err(|_| "libinput: cannot assign seat")?;
    let libinput_for_session = libinput.clone();
    event_loop.handle().insert_marked(LibinputInputBackend::new(libinput), |event, _, state| {
        // Mice and touchpads are kept, to be given their settings (pointer.rs).
        match &event {
            smithay::backend::input::InputEvent::DeviceAdded { device } => state.pointer_device_added(device.clone()),
            smithay::backend::input::InputEvent::DeviceRemoved { device } => state.pointer_device_removed(device),
            _ => {}
        }
        state.process_input_event(event)
    })?;

    // VBlank: the frame is on screen; draw the next one. One source per GPU.
    for (gpu, notifier) in std::iter::once((0usize, drm_notifier)).chain(notifiers) {
        watch_vblanks(&state.loop_handle, gpu, notifier)?;
    }

    watchdog(event_loop)?;
    #[cfg(not(target_os = "freebsd"))]
    watch_unplugs(event_loop)?;

    // Console switches.
    let mut libinput = libinput_for_session;
    event_loop.handle().insert_marked(notifier, move |event, _, state| match event {
        SessionEvent::PauseSession => {
            tracing::info!("session paused");
            state.passwords_tell();
            libinput.suspend();
            if let Some(b) = state.backend.as_mut() {
                b.paused = true;
                for d in &mut b.devices {
                    d.manager.pause();
                }
            }
        }
        SessionEvent::ActivateSession => {
            tracing::info!("session active");
            // Away past the idle time: locked before anything is drawn (lock.rs).
            state.lock_if_idle();
            state.passwords_tell();
            let _ = libinput.resume();
            let crtcs: Vec<Key> = state
                .backend
                .as_mut()
                .map(|b| {
                    b.paused = false;
                    for d in &mut b.devices {
                        let _ = d.manager.lock().activate(false);
                    }
                    // The other console drew on these screens too. Drawn in
                    // full: a driver that copies only what a frame says has
                    // changed (virtual machines' graphics) would leave the
                    // console's text everywhere else.
                    for s in b.surfaces.values_mut() {
                        s.redraw_in_full();
                        s.relay_again();
                        s.refusals.at_once();
                        s.colors.unknown();
                    }
                    b.surfaces.keys().copied().collect()
                })
                .unwrap_or_default();
            for c in crtcs {
                render(state, c);
            }
        }
    })?;

    // The monitors: scanned now, then again whenever udev says the GPU changed, and
    // every 2 s as well, in case FreeBSD's udev emulation does not pass on DRM
    // hotplug events (devd's "DRM HOTPLUG").
    let udev = UdevBackend::new(&seat)?;
    event_loop.handle().insert_marked(udev, |event, _, state| {
        if let smithay::backend::udev::UdevEvent::Changed { .. } = event {
            wake_gpus(state);
            scan(state, false);
        }
    })?;
    // FreeBSD: libudev-devd passes input devices, not DRM hotplug, and every way of
    // asking DRM for connector state probes the monitors (EDID over DDC: 327 ms with
    // the server blocked; polling every 2 s froze dragged windows). The
    // kernel tells devd, so a thread reads devd's pipe (as vergd does) and the
    // scan, with its probe, runs only when a monitor really came or went.
    #[cfg(target_os = "freebsd")]
    {
        let (tx, rx) = smithay::reexports::calloop::channel::channel::<()>();
        std::thread::spawn(move || devd_hotplug(tx));
        event_loop.handle().insert_marked(rx, |event, _, state| {
            if let smithay::reexports::calloop::channel::Event::Msg(()) = event
                && state.session.as_ref().is_some_and(|s| s.is_active())
            {
                scan(state, false);
            }
        })?;
    }
    scan(state, true);
    let crtcs: Vec<Key> = state.backend.as_ref().map(|b| b.surfaces.keys().copied().collect()).unwrap_or_default();
    for c in crtcs {
        render(state, c);
    }
    Ok(())
}

/// A GPU's VBlank events: the frame is on screen; draw the next one.
fn watch_vblanks(
    handle: &smithay::reexports::calloop::LoopHandle<'static, Server>,
    gpu: usize,
    notifier: smithay::backend::drm::DrmDeviceNotifier,
) -> Result<(), Box<dyn std::error::Error>> {
    handle.insert_source(notifier, move |event, _, state| match event {
        DrmEvent::VBlank(crtc) => {
            let key = (gpu, crtc);
            let mut shown = None;
            if let Some(b) = state.backend.as_mut()
                && let Some(s) = b.surfaces.get_mut(&key)
            {
                s.frame_submitted();
                let frame = s.frame_interval();
                s.times.on_screen(frame);
                shown = Some((s.connector.clone(), b.surfaces.len(), frame));
            }
            // The lock's frame is on this screen now (lock.rs, before sleep).
            if let Some((name, screens, frame)) = shown {
                state.lock_frame_shown(&name, screens);
                state.measure_frame_shown(&name);
                // The answers drawn into it are on the screen (latency.rs).
                state.latency.shown(&name, frame);
            }
            render(state, key);
        }
        DrmEvent::Error(e) => tracing::error!("drm (gpu {gpu}): {e:?}"),
    })?;
    Ok(())
}

/// A screen was plugged into a sleeping GPU (udev): it is opened now and
/// its notifier watched, before the scan sets the screen up.
fn wake_gpus(state: &mut Server) {
    let Some(b) = state.backend.as_ref() else { return };
    let now: Vec<String> = b.sleeping.iter().filter(|p| crate::gpus::has_screen(p) == Some(true)).cloned().collect();
    for other in now {
        let Some(session) = state.session.as_mut() else { return };
        let opened = open_other(session, &other);
        let Some(b) = state.backend.as_mut() else { return };
        b.sleeping.retain(|p| *p != other);
        match opened {
            Ok((dev, notifier)) => {
                let gpu = b.devices.len();
                b.devices.push(dev);
                tracing::info!("gpu: {other}: a screen was plugged in; it shows screens now (gpu {gpu})");
                if let Err(e) = watch_vblanks(&state.loop_handle, gpu, notifier) {
                    tracing::warn!("gpu: {other}: its VBlanks: {e}");
                }
            }
            Err(e) => tracing::warn!("gpu: {other}: cannot show screens on it: {e}"),
        }
    }
}

/// Probe a GPU's connectors on a thread of its own (a forced probe reads
/// each monitor's EDID and can take half a second), then have the main loop
/// scan it (Backend::probed). One probe at a time per GPU.
fn probe_gpu(b: &Backend, gpu: usize) {
    let dev = &b.devices[gpu];
    if dev.probing.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let fd = dev.manager.device().device_fd().clone();
    let (tx, busy) = (b.probed.clone(), dev.probing.clone());
    let spawned = std::thread::Builder::new().name("gpu-probe".into()).spawn(move || {
        if let Ok(res) = fd.resource_handles() {
            for c in res.connectors() {
                let _ = fd.get_connector(*c, true);
            }
        }
        busy.store(false, std::sync::atomic::Ordering::Release);
        let _ = tx.send(gpu);
    });
    if let Err(e) = spawned {
        dev.probing.store(false, std::sync::atomic::Ordering::Release);
        tracing::warn!("gpu: cannot probe {}: {e}", dev.path);
    }
}

/// While another GPU shows a screen, its connectors are probed every 2 s:
/// nouveau did not tell an unplugged monitor (no hotplug event; the kernel
/// noticed only when the screen was next drawn, a minute later), and the
/// desktop kept a screen nobody could see. The card is awake while it shows
/// a screen, so this wakes nothing. FreeBSD's devd tells of unplugs itself.
#[cfg(not(target_os = "freebsd"))]
fn watch_unplugs(event_loop: &mut EventLoop<Server>) -> Result<(), Box<dyn std::error::Error>> {
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_secs(2)), |_, _, state| {
        if let Some(b) = state.backend.as_ref()
            && !b.paused
            && !state.energy.screens_off
        {
            for gpu in 1..b.devices.len() {
                if b.surfaces.keys().any(|k| k.0 == gpu) {
                    probe_gpu(b, gpu);
                }
            }
        }
        TimeoutAction::ToDuration(Duration::from_secs(2))
    })?;
    Ok(())
}

/// Open a GPU other than the primary to show screens: its DRM device, and
/// its own renderer, which copies the frames the primary draws into its
/// scan-out buffers. Wakes the card: only when a screen is on it.
fn open_other(
    session: &mut LibSeatSession,
    other: &str,
) -> Result<(Device, smithay::backend::drm::DrmDeviceNotifier), Box<dyn std::error::Error>> {
    let p = Path::new(&other);
    let fd = session.open(p, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, notifier) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;
    let node = DrmNode::from_path(p)?;
    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let context = EGLContext::new(&display)?;
    let mut copier = unsafe { GlesRenderer::new(context)? };
    // Which driver really draws there: Mesa falls back to software
    // (llvmpipe) when the GPU's own GL driver is missing. On an NVIDIA
    // card Mesa 26 runs nouveau's GL through Zink, which needs NVK, and
    // without it the "GPU copy" of a screen's frames was the CPU's
    // (40 to 77 ms a 4K frame).
    let name = gl_renderer(&mut copier);
    if is_software(&name) {
        tracing::warn!(
            "gpu: {other}: its GL is {name}, software on the CPU: screens on it will be slow. Its own GL driver is missing (nouveau: Mesa's Vulkan driver NVK and the Vulkan loader, for Zink)"
        );
    } else {
        tracing::info!("gpu: {other} copies with {name}");
    }
    let formats: FormatSet = copier.egl_context().dmabuf_render_formats().iter().copied().collect();
    let manager = DrmOutputManager::new(
        drm,
        GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT),
        GbmFramebufferExporter::new(gbm.clone(), Some(node).into()),
        Some(gbm),
        [Fourcc::Xrgb8888, Fourcc::Argb8888],
        formats,
    );
    Ok((
        Device {
            manager,
            scanner: DrmScanner::new(),
            renderer: Some(copier),
            path: other.to_string(),
            probing: Default::default(),
        },
        notifier,
    ))
}

/// The connected monitors: an output each, at its EDID's scale, laid out left to right.
/// At start-up every monitor at once; afterwards (hotplug) a new monitor is set up a
/// second later from a fresh forced probe: FreeBSD's first look after a hotplug can
/// see only the kernel's fallback modes (800x600).
fn scan(state: &mut Server, startup: bool) {
    let count = state.backend.as_ref().map_or(0, |b| b.devices.len());
    let anchors = state.window_anchors();
    let mut changed = false;
    for gpu in 0..count {
        changed |= scan_gpu(state, gpu, startup);
    }
    if changed {
        setup_changed(state, anchors);
    }
}

/// One GPU's connectors; true if screens came or went at once.
fn scan_gpu(state: &mut Server, gpu: usize, startup: bool) -> bool {
    let Some(b) = state.backend.as_mut() else { return false };
    let d = &mut b.devices[gpu];
    let events = match d.scanner.scan_connectors(d.manager.device()) {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("connector scan ({}): {e:?}", d.path);
            return false;
        }
    };
    let mut changed = false;
    for event in events {
        match event {
            DrmScanEvent::Connected { connector, crtc: Some(crtc) } if startup => {
                connect(state, gpu, connector, crtc);
                changed = true;
            }
            DrmScanEvent::Connected { connector, crtc: Some(crtc) } => {
                let handle = connector.handle();
                // While the screens are off, a monitor in standby may come and go every
                // few seconds (one did every 10 s, all night): debug only.
                if state.energy.screens_off {
                    tracing::debug!(
                        "hotplug: {}-{} connected",
                        connector.interface().as_str(),
                        connector.interface_id()
                    );
                } else {
                    tracing::info!(
                        "hotplug: {}-{} connected; setting up in 1 s",
                        connector.interface().as_str(),
                        connector.interface_id()
                    );
                }
                let _ =
                    state.loop_handle.insert_marked(Timer::from_duration(Duration::from_secs(1)), move |_, _, st| {
                        if st.energy.screens_off {
                            if let Some(b) = st.backend.as_mut() {
                                if !b.waiting.contains(&(gpu, handle, crtc)) {
                                    tracing::info!("hotplug: screens are off; setting it up when they come on");
                                    b.waiting.push((gpu, handle, crtc));
                                }
                            }
                            return TimeoutAction::Drop;
                        }
                        let anchors = st.window_anchors();
                        if connect_if_there(st, gpu, handle, crtc) {
                            setup_changed(st, anchors);
                            render(st, (gpu, crtc));
                        }
                        TimeoutAction::Drop
                    });
            }
            DrmScanEvent::Disconnected { connector, crtc: Some(crtc) } => {
                if state.energy.screens_off {
                    tracing::debug!(
                        "hotplug: {}-{} disconnected",
                        connector.interface().as_str(),
                        connector.interface_id()
                    );
                } else {
                    tracing::info!(
                        "hotplug: {}-{} disconnected",
                        connector.interface().as_str(),
                        connector.interface_id()
                    );
                }
                disconnect(state, (gpu, crtc));
                changed = true;
            }
            DrmScanEvent::Changed { connector, crtc: Some(crtc) } => {
                // New modes on a monitor that stayed connected (a late probe): set it up
                // again, but only if the mode we would pick differs from the one running.
                // (The scanner reports the ASUS as changed on every scan, mode list
                // unchanged in substance; reconnecting each time blanked it.)
                let want = connector
                    .modes()
                    .iter()
                    .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
                    .or(connector.modes().first())
                    .map(|m| m.size());
                let running = state
                    .backend
                    .as_ref()
                    .and_then(|b| b.surfaces.get(&(gpu, crtc)))
                    .and_then(|s| s.output.current_mode())
                    .map(|m| (m.size.w as u16, m.size.h as u16));
                if want.is_none() || want == running {
                    continue;
                }
                tracing::info!(
                    "hotplug: {}-{} modes changed ({running:?} -> {want:?})",
                    connector.interface().as_str(),
                    connector.interface_id()
                );
                disconnect(state, (gpu, crtc));
                changed = true;
                if state.energy.screens_off {
                    if let Some(b) = state.backend.as_mut() {
                        b.waiting.push((gpu, connector.handle(), crtc));
                    }
                    continue;
                }
                connect(state, gpu, connector, crtc);
                render(state, (gpu, crtc));
            }
            _ => {}
        }
    }
    changed
}

/// devd's DRM connector hotplug events (FreeBSD), one message each, for as long as
/// devd runs: `!system=DRM subsystem=CONNECTOR type=HOTPLUG cdev=dri/card0 ...`.
#[cfg(target_os = "freebsd")]
fn devd_hotplug(tx: smithay::reexports::calloop::channel::Sender<()>) {
    use std::io::BufRead;
    const PIPE: &str = "/var/run/devd.pipe";
    loop {
        match std::os::unix::net::UnixStream::connect(PIPE) {
            Ok(stream) => {
                for line in std::io::BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    if is_drm_hotplug(&line) {
                        tracing::info!("devd: {line}");
                        if tx.send(()).is_err() {
                            return;
                        }
                    }
                }
            }
            Err(e) => tracing::warn!("{PIPE}: {e}"),
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

#[cfg_attr(not(target_os = "freebsd"), allow(dead_code))]
fn is_drm_hotplug(line: &str) -> bool {
    line.strip_prefix('!').is_some_and(|rest| {
        let mut w = rest.split_whitespace();
        rest.contains("system=DRM") && w.any(|x| x == "type=HOTPLUG")
    })
}

#[cfg(test)]
mod spec_tests {
    #[test]
    fn software_renderers_are_known() {
        assert!(super::is_software("llvmpipe (LLVM 22.1.8, 256 bits)"));
        assert!(!super::is_software("Mesa Intel(R) UHD Graphics (CML GT2)"));
        assert!(!super::is_software("zink Vulkan 1.4(NVIDIA GeForce GTX 1650 (NVK TU117))"));
    }

    #[test]
    fn devd_drm_hotplug() {
        assert!(super::is_drm_hotplug("!system=DRM subsystem=CONNECTOR type=HOTPLUG cdev=dri/card0 connector=115"));
        assert!(!super::is_drm_hotplug("!system=USB subsystem=DEVICE type=ATTACH"));
        assert!(!super::is_drm_hotplug("+uhid0 at bus=0"));
    }
}

/// The monitor at `crtc` is gone: its output leaves the desktop and the clients.
/// Set up a monitor the scanner reported, if it is still connected and not
/// set up already: a link that bounces is reported again while the first
/// report still waits its second, as are modes that come late.
fn connect_if_there(state: &mut Server, gpu: usize, handle: connector::Handle, crtc: crtc::Handle) -> bool {
    if state.backend.as_ref().is_some_and(|b| b.surfaces.contains_key(&(gpu, crtc))) {
        return false;
    }
    let info =
        state.backend.as_ref().and_then(|b| b.devices.get(gpu)?.manager.device().get_connector(handle, true).ok());
    match info.filter(|i| i.state() == connector::State::Connected) {
        Some(info) => {
            connect(state, gpu, info, crtc);
            true
        }
        None => false,
    }
}

fn disconnect(state: &mut Server, key: Key) {
    let Some(b) = state.backend.as_mut() else { return };
    let Some(s) = b.surfaces.remove(&key) else { return };
    state.space.unmap_output(&s.output);
    state.display_handle.remove_global::<Server>(s.global);
    tracing::info!("{} removed", s.connector);
    state.measure_screen_gone(&s.connector);
    state.bus_outputs_changed();
}

/// After monitors came or went: lay them out, find the setup, put windows back.
fn setup_changed(
    state: &mut Server,
    anchors: Vec<(crate::win::Win, String, smithay::utils::Point<i32, smithay::utils::Logical>)>,
) {
    // The setup first: the arrangement is kept per setup.
    let edids: Vec<Vec<u8>> =
        state.backend.as_ref().map(|b| b.surfaces.values().map(|s| s.edid.clone()).collect()).unwrap_or_default();
    state.set_setup(&edids);
    // A setup with a screen in memory is a test's, never saved (memory.rs),
    // unless it is Remote's desktop, a person's.
    if !crate::monitorless() && state.backend.as_ref().is_some_and(|b| b.surfaces.keys().any(|k| k.0 == MEMORY)) {
        state.memory.mark_test_setup();
    }
    lay_out(state);
    state.rearrange_windows(anchors);
}

/// desktop.toml's `[displays]` changed (the settings app): work every scale out
/// again and lay the screens out again; windows go with their screens.
pub fn displays_changed(state: &mut Server) {
    let mut cfg = crate::displays::load();
    // Test scales (vctl scale) over what is chosen, never saved.
    if let Some(b) = state.backend.as_ref() {
        for s in b.surfaces.values() {
            if let Some(v) = state.scale_test.get(&s.connector) {
                cfg.set_scale(&s.id, *v);
            }
        }
    }
    let anchors = state.window_anchors();
    // A screen whose chosen mode is not the one running (or that lost its
    // choice) is set up again in it (settings milestone 2).
    let redo: Vec<(Key, connector::Handle)> = state
        .backend
        .as_ref()
        .map(|b| {
            b.surfaces
                .iter()
                .filter(|(_, s)| {
                    let running = s.modes.get(s.mode as usize).map(|m| (m.width, m.height, m.refresh_mhz));
                    let preferred = s
                        .modes
                        .iter()
                        .find(|m| m.preferred)
                        .or(s.modes.first())
                        .map(|m| (m.width, m.height, m.refresh_mhz));
                    let want = cfg
                        .mode_for(&s.id)
                        .filter(|w| {
                            s.modes.iter().any(|m| {
                                m.width == w.0 && m.height == w.1 && (m.refresh_mhz as i64 - w.2 as i64).abs() <= 50
                            })
                        })
                        .or(preferred);
                    match (want, running) {
                        (Some(w), Some(r)) => !(w.0 == r.0 && w.1 == r.1 && (w.2 as i64 - r.2 as i64).abs() <= 50),
                        _ => false,
                    }
                })
                .filter_map(|(k, s)| Some((*k, s.handle()?)))
                .collect()
        })
        .unwrap_or_default();
    if !redo.is_empty() {
        for (key, handle) in &redo {
            tracing::info!("displays: a new mode chosen; setting the screen up again");
            disconnect(state, *key);
            connect_if_there(state, key.0, *handle, key.1);
        }
        setup_changed(state, anchors.clone());
        for (key, _) in &redo {
            render(state, *key);
        }
    }
    let mut notes = Vec::new();
    let Some(b) = state.backend.as_mut() else { return };
    for s in b.surfaces.values_mut() {
        let scales = cfg.scale_for(&s.id, &s.connector, s.px, s.mm);
        if scales.shown != s.scale {
            tracing::info!("{}: scale {:.4} -> {:.4}, {}", s.connector, s.scale, scales.shown, scales.how);
            s.scale = scales.shown;
            s.output.change_current_state(None, None, Some(Scale::Fractional(scales.shown)), None);
        }
        s.vrr = cfg.vrr_for(&s.id);
        s.colors.switched(cfg.correct_for(&s.id));
        notes.push((s.connector.clone(), scales));
    }
    b.redraw_all();
    state.scale_notes.extend(notes);
    lay_out(state);
    state.rearrange_windows(anchors);
}

fn connect(state: &mut Server, gpu: usize, conn: connector::Info, crtc: crtc::Handle) {
    let dh = state.display_handle.clone();
    let Some(b) = state.backend.as_mut() else { return };
    let mut name = format!("{}-{}", conn.interface().as_str(), conn.interface_id());
    // Two GPUs may both have an HDMI-A-1: the other GPU's gets its card's name too.
    if gpu > 0 && b.surfaces.values().any(|s| s.connector == name) {
        name = format!("{name}@{}", b.devices[gpu].path.rsplit('/').next().unwrap_or("gpu"));
    }
    // The monitor's identity first: a mode chosen for it in the settings app
    // (desktop.toml, by its EDID id) decides the mode; else the preferred one.
    let edid = edid_of(b.devices[gpu].manager.device(), conn.handle());
    // The same monitor on another of its inputs keeps its identity (monitors.rs).
    let others: Vec<Vec<u8>> = b.surfaces.values().map(|s| s.edid.clone()).collect();
    let identity =
        edid.as_deref().map(|e| crate::monitors::identity(e, &others)).unwrap_or_else(|| name.clone().into_bytes());
    let id = vergence_profile::monitor_id(&identity);
    let preferred = conn.modes().iter().position(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).unwrap_or(0);
    let wanted = crate::displays::load().mode_for(&id);
    // Only a mode the monitor itself offers: never one taken on trust.
    let chosen = wanted.and_then(|(ww, wh, wr)| {
        conn.modes().iter().position(|m| {
            let i = mode_info(m);
            i.width == ww && i.height == wh && (i.refresh_mhz as i64 - wr as i64).abs() <= 50
        })
    });
    if let (Some((ww, wh, wr)), None) = (wanted, chosen) {
        tracing::warn!(
            "{name}: {ww}x{wh} at {:.2} Hz is not one of its modes; its preferred mode instead",
            wr as f64 / 1000.0
        );
    }
    let mode_id = chosen.unwrap_or(preferred);
    let Some(&drm_mode) = conn.modes().get(mode_id) else { return };
    // Every mode the monitor offers, each once, for the settings app (bus v9).
    let mut modes: Vec<vergence_protocol::bus::ModeInfo> = Vec::new();
    for m in conn.modes() {
        let info = mode_info(m);
        if !modes.iter().any(|x| (x.width, x.height, x.refresh_mhz) == (info.width, info.height, info.refresh_mhz)) {
            modes.push(info);
        }
    }
    let running = mode_info(&drm_mode);
    let mode_index = modes
        .iter()
        .position(|x| (x.width, x.height, x.refresh_mhz) == (running.width, running.height, running.refresh_mhz))
        .map_or(u32::MAX, |i| i as u32);
    let wl_mode = WlMode::from(drm_mode);
    let (w, h) = drm_mode.size();

    // The panel's size from its EDID (the connector's mm are only the base block's).
    let parsed = edid.as_deref().and_then(|e| vergence_edid::Edid::parse(e).ok());
    let mm =
        parsed.as_ref().and_then(|e| e.physical_size_mm()).map(|(a, c)| (a as u32, c as u32)).or_else(|| conn.size());
    // Calculated from the EDID, the screen's viewing distance and the size
    // preference, or set by hand (displays.rs). In 120ths, as wp-fractional-scale-v1
    // tells it to apps: the output at exactly the scale the apps draw at, so their
    // buffers are shown 1:1, not resampled (the ASUS's 1.0703 drawn at 128/120 and
    // shown at 1.0703 was soft).
    let scales = crate::displays::load().scale_for(&id, &name, (w as u32, h as u32), mm);
    let (scale, how) = (scales.shown, scales.how.clone());
    let label = parsed.as_ref().and_then(|e| e.name.clone()).unwrap_or_else(|| name.clone());
    tracing::info!(
        "{name}: {label:?} {w}x{h} at {} Hz {:?} mm -> scale {:.4} ({}/120), {how}",
        drm_mode.vrefresh(),
        mm,
        scale,
        (scale * 120.0).round()
    );
    state.scale_notes.insert(name.clone(), scales);
    let Some(b) = state.backend.as_mut() else { return };

    let output = Output::new(
        name.clone(),
        PhysicalProperties {
            size: mm.map(|(a, c)| (a as i32, c as i32)).unwrap_or((0, 0)).into(),
            subpixel: Subpixel::Unknown,
            make: "Vergence".into(),
            model: label,
            serial_number: String::new(),
        },
    );
    output.user_data().insert_if_missing(|| crate::memory::MonitorId(vergence_profile::monitor_id(&identity)));
    output.set_preferred(wl_mode);
    output.change_current_state(Some(wl_mode), Some(Transform::Normal), Some(Scale::Fractional(scale)), None);

    let planes = b.devices[gpu].manager.device().planes(&crtc).ok();
    let mut relay = None;
    let initialized = if gpu == 0 {
        b.devices[0].manager.lock().initialize_output::<_, OutputElements>(
            crtc,
            drm_mode,
            &[conn.handle()],
            &output,
            planes,
            &mut b.renderer,
            &DrmOutputRenderElements::default(),
        )
    } else {
        // The showing GPU's frame goes through a hidden output at scale 1, so the
        // copy is pixel for pixel; the real output keeps the screen's own scale.
        let plain = Output::new(
            format!("{name} (copy)"),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Vergence".into(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        plain.change_current_state(Some(wl_mode), Some(Transform::Normal), Some(Scale::Integer(1)), None);
        let Some(gbm) = b.gbm.as_ref() else { return };
        let buf = match relay_buffer(gbm, w as u32, h as u32) {
            Ok(v) => v,
            Err(e) => return tracing::warn!("{name}: no buffer to draw it in: {e}"),
        };
        let size = smithay::utils::Size::<i32, smithay::utils::Physical>::from((w as i32, h as i32));
        let damage = smithay::backend::renderer::damage::OutputDamageTracker::new(size, scale, Transform::Normal);
        let dev = &mut b.devices[gpu];
        let Some(copier) = dev.renderer.as_mut() else { return };
        let r = dev.manager.lock().initialize_output::<_, RelayElements>(
            crtc,
            drm_mode,
            &[conn.handle()],
            &plain,
            planes,
            copier,
            &DrmOutputRenderElements::default(),
        );
        relay = Some(Relay { buf, shown: None, turn: RelayTurn::default(), last_damage_px: 0, damage, _plain: plain });
        r
    };
    let drm_output = match initialized {
        Ok(o) => o,
        Err(e) => return tracing::warn!("{name}: cannot initialize: {e:?}"),
    };
    if gpu > 0 {
        tracing::info!("{name}: shown by {}, drawn by {} and copied there", b.devices[gpu].path, b.devices[0].path);
    }
    // Only where it can be turned on and off without a modeset: one each
    // time a full-screen window came and went would blank the screen.
    let vrr_capable = matches!(
        drm_output.with_compositor(|c| c.vrr_supported(conn.handle())),
        Ok(smithay::backend::drm::VrrSupport::Supported)
    );
    if vrr_capable {
        tracing::info!("{name}: variable refresh available");
    }
    let chosen = crate::displays::load();
    let vrr = chosen.vrr_for(&id);
    let mut colors = crate::color::Colors::of(&id, &name);
    colors.switched(chosen.correct_for(&id));
    // Told to the clients only now that it is up: a setup that failed above
    // left them a monitor nothing would ever take away.
    let global = output.create_global::<Server>(&dh);
    b.surfaces.insert(
        (gpu, crtc),
        Surface {
            full_due: false,
            output,
            present: Present::Drm { out: drm_output, handle: conn.handle() },
            connector: name,
            last: std::time::Instant::now(),
            scale,
            id,
            px: (w as u32, h as u32),
            mm,
            edid: identity,
            global,
            relay,
            modes,
            mode: mode_index,
            since: CONNECTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vrr_capable,
            vrr,
            vrr_on: None,
            colors,
            idle: false,
            renders: 0,
            times: FrameTimes::default(),
            by_watchdog: false,
            refusals: Refusals::default(),
            unannounced_logged: None,
        },
    );
}

/// The GL renderer's name ("Mesa Intel(R) UHD Graphics (CML GT2)", "llvmpipe ...").
fn gl_renderer(r: &mut GlesRenderer) -> String {
    use smithay::backend::renderer::gles::ffi;
    r.with_context(|gl| unsafe {
        let p = gl.GetString(ffi::RENDERER);
        if p.is_null() {
            String::from("an unknown renderer")
        } else {
            std::ffi::CStr::from_ptr(p as *const std::ffi::c_char).to_string_lossy().into_owned()
        }
    })
    .unwrap_or_else(|_| "an unknown renderer".into())
}

/// Whether a GL renderer is Mesa's software rendering on the CPU.
fn is_software(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["llvmpipe", "softpipe", "swrast", "software"].iter().any(|s| n.contains(s))
}

/// A DRM mode as the bus says it: pixels, refresh in millihertz (from the
/// pixel clock and the totals, so 59.94 and 60 stay apart), preferred or not.
fn mode_info(m: &smithay::reexports::drm::control::Mode) -> vergence_protocol::bus::ModeInfo {
    let (w, h) = m.size();
    let (_, _, htotal) = m.hsync();
    let (_, _, vtotal) = m.vsync();
    let total = htotal as u64 * vtotal as u64;
    let refresh_mhz = if total > 0 { (m.clock() as u64 * 1_000_000 / total) as u32 } else { m.vrefresh() * 1000 };
    vergence_protocol::bus::ModeInfo {
        width: w as u32,
        height: h as u32,
        refresh_mhz,
        preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
    }
}

/// A linear XRGB8888 buffer in the primary GPU's memory, the size of a screen
/// on another GPU (the format both GPUs render and import: gpus.rs).
fn relay_buffer(gbm: &GbmDevice<DrmDeviceFd>, w: u32, h: u32) -> Result<RelayBuf, String> {
    use smithay::backend::allocator::{Allocator, Modifier, dmabuf::AsDmabuf};
    let mut alloc = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING);
    let bo = alloc.create_buffer(w, h, Fourcc::Xrgb8888, &[Modifier::Linear]).map_err(|e| format!("{e:?}"))?;
    let dmabuf = bo.export().map_err(|e| format!("{e:?}"))?;
    Ok(RelayBuf { dmabuf, sync: None })
}

/// The EDID blob DRM keeps for a connector.
fn edid_of(dev: &DrmDevice, conn: connector::Handle) -> Option<Vec<u8>> {
    let props = dev.get_properties(conn).ok()?;
    let (handles, values) = props.as_props_and_values();
    handles.iter().zip(values).find_map(|(h, v)| {
        let info = dev.get_property(*h).ok()?;
        if info.name().to_str() != Ok("EDID") {
            return None;
        }
        match info.value_type().convert_value(*v) {
            property::Value::Blob(id) => dev.get_property_blob(id).ok(),
            _ => None,
        }
    })
}

/// Where the arrangement for this setup puts each screen (displays.rs), else
/// left to right in connector order, tops aligned.
fn lay_out(state: &mut Server) {
    let Some(b) = state.backend.as_ref() else { return };
    // Screens the arrangement has no place for go on the right in the order
    // they were connected: a screen plugged in joins at the right and moves
    // nothing (a fixed connector order put a newly plugged screen on the left
    // and pushed the others over).
    // VERGENCE_LEFT_TO_RIGHT="DP-1,HDMI-A-1" still puts connectors first by hand.
    let order = std::env::var("VERGENCE_LEFT_TO_RIGHT").unwrap_or_default();
    let rank = |c: &str| order.split(',').position(|o| !o.trim().is_empty() && o.trim() == c).unwrap_or(usize::MAX);
    let mut list: Vec<&Surface> = b.surfaces.values().filter(|s| s.output.current_mode().is_some()).collect();
    list.sort_by_key(|s| (rank(&s.connector), s.since));
    let sizes: Vec<(String, i32, i32)> = list
        .iter()
        .map(|s| {
            let m = s.output.current_mode().unwrap().size;
            (s.id.clone(), (m.w as f64 / s.scale).round() as i32, (m.h as f64 / s.scale).round() as i32)
        })
        .collect();
    let places = crate::displays::lay_out(&crate::displays::load(), &state.memory.setup, &sizes);
    let mut placed = Vec::new();
    for ((s, (x, y)), (_, w, _)) in list.iter().zip(places).zip(&sizes) {
        s.output.change_current_state(None, None, None, Some((x, y).into()));
        placed.push((s.output.clone(), (x, y)));
        tracing::info!("{} at {x},{y}, {w} points wide", s.connector);
    }
    for (o, p) in placed {
        state.space.map_output(&o, p);
    }
    state.bus_outputs_changed();
    if crate::greeter() {
        state.greeter_start_screen();
    }
}

fn render(state: &mut Server, crtc: Key) {
    // The backend is taken out of the state for the frame, so the scene can be
    // built from the state with the backend's renderer.
    let now = std::time::Instant::now();
    if state.backend.as_ref().is_some_and(|b| b.paused || b.surfaces.get(&crtc).is_some_and(|s| s.refusals.holds(now)))
    {
        return;
    }
    let Some(mut backend) = state.backend.take() else { return };
    // Whatever this draw finds, it arranges what comes next (or idles again).
    if let Some(s) = backend.surfaces.get_mut(&crtc) {
        s.idle = false;
        s.renders += 1;
    }
    // A recording of this screen takes its pictures on its frames.
    let recorded =
        if state.recording.now.is_some() { backend.surfaces.get(&crtc).map(|s| s.connector.clone()) } else { None };
    let t = std::time::Instant::now();
    render_with(state, &mut backend, crtc);
    let ms = t.elapsed().as_millis();
    if ms > 20 {
        let name = backend.surfaces.get(&crtc).map(|s| s.connector.as_str()).unwrap_or("?");
        tracing::warn!("slow: frame {ms} ms ({name})");
    }
    // A frame that blocks for seconds was waiting on a GPU hang (the kernel resets
    // the engine after ~7 s). The reset leaves this GL context drawing nothing but
    // black (on screen) or white (offscreen) for good, while every call succeeds
    // (seen on an Intel UHD 630), and Smithay's context is not robust, so it
    // cannot ask. Start over with a new context; textures are cached per context
    // and upload again.
    if ms > 2000 {
        tracing::warn!("GPU hang suspected (frame blocked {ms} ms)");
        renew_renderer(&mut backend);
        state.scenes_renew();
        // And the displays set up again from scratch: after three hangs in a
        // row (Intel UHD 630, FreeBSD) the new context
        // drew and its page flips were taken, the server saw nothing wrong for
        // six minutes, and the monitor kept showing the frame before the hang,
        // pointer and all, until the session was ended. Only a modeset (as a
        // console switch does) brings such a display back, and nothing tells
        // the server it is needed, so it is done after every hang.
        reset_displays(&mut backend);
    }
    state.backend = Some(backend);
    if let Some(name) = recorded {
        state.recording_drawn(&name);
    }
}

impl Server {
    /// The control socket's `renew-gpu`: what a GPU hang does to the drawing, on purpose
    /// (tests of renew_renderer: every window, the frost, the corners and the screen
    /// itself drawn again on a new context, none of the old one's textures kept).
    pub fn renew_gpu(&mut self) -> String {
        let Some(mut b) = self.backend.take() else { return "renew-gpu: only with --drm".into() };
        renew_renderer(&mut b);
        self.backend = Some(b);
        self.scenes_renew();
        "renew-gpu: drawing with a new GL context".into()
    }

    /// The control socket's `reset-displays`: the displays set up again from
    /// scratch, as after a GPU hang (tests of reset_displays: each screen goes
    /// dark for a moment and comes back drawing).
    pub fn reset_displays_now(&mut self) -> String {
        let Some(mut b) = self.backend.take() else { return "reset-displays: only with --drm".into() };
        let crtcs: Vec<Key> = b.surfaces.keys().copied().filter(|k| k.0 != MEMORY).collect();
        reset_displays(&mut b);
        self.backend = Some(b);
        for c in crtcs {
            render(self, c);
        }
        "reset-displays: every display set up again".into()
    }
}

/// Set every display up again from scratch, as coming back from another
/// console does, but with every connector and plane turned off first, so the
/// next frame of each screen is a full modeset (Smithay's activate(true)),
/// not a page flip onto whatever state the kernel kept: what brings back a
/// monitor left showing an old frame after a GPU reset. The screens go dark
/// for a moment.
fn reset_displays(b: &mut Backend) {
    for gpu in 0..b.devices.len() {
        let done = reset_gpu(b, gpu);
        let now = std::time::Instant::now();
        for (_, s) in b.surfaces.iter_mut().filter(|(k, _)| k.0 == gpu) {
            s.refusals.was_reset(done.is_ok(), now);
        }
        if let Err(e) = done {
            tracing::error!("displays: {e}");
        }
    }
    b.reset_buffers();
    tracing::warn!("displays: set up again from scratch (modeset)");
}

/// `reset_displays` for one GPU's displays; why not, if they could not be.
fn reset_gpu(b: &mut Backend, gpu: usize) -> Result<(), String> {
    let Some(d) = b.devices.get_mut(gpu) else { return Err(format!("no GPU {gpu}")) };
    d.manager.pause();
    let done = d.manager.lock().activate(true).map_err(|e| format!("{} could not be set up again: {e:?}", d.path));
    for (_, s) in b.surfaces.iter_mut().filter(|(k, _)| k.0 == gpu) {
        s.reset_buffers();
        s.colors.unknown();
    }
    done
}

/// Screen `key`'s frame was refused: tried again, for no VBlank comes without
/// a frame and drawing would stop for good; and past FLIPS_REFUSED its GPU's
/// displays set up again (EBUSY after a GPU reset, a CRTC the kernel left in a
/// state of its own; how often: Refusals). The GPU's other screens are drawn
/// with it then: they went dark too.
fn frame_refused(state: &mut Server, b: &mut Backend, key: Key, why: &str, may_reset: bool) {
    let others = b.surfaces.iter().any(|(k, s)| k.0 == key.0 && *k != key && s.refusals.run == 0);
    let Some(s) = b.surfaces.get_mut(&key) else { return };
    s.relay_again();
    let next = s.refusals.refused(may_reset, others, std::time::Instant::now());
    if next.first {
        tracing::warn!("{}: {why}; tried again until it is taken", s.connector);
    } else {
        tracing::debug!("{}: {why}", s.connector);
    }
    let (mut again, mut wait) = (vec![key], next.wait);
    if next.reset {
        let done = reset_gpu(b, key.0);
        let now = std::time::Instant::now();
        // Counted for each of the GPU's screens: two that fail do not take
        // turns at it.
        for (k, s) in b.surfaces.iter_mut().filter(|(k, _)| k.0 == key.0) {
            let news = s.refusals.was_reset(done.is_ok(), now);
            if *k != key {
                again.push(*k);
            } else if news {
                match &done {
                    Ok(()) => tracing::warn!("{}: frames refused; its GPU's displays set up again", s.connector),
                    Err(e) => tracing::error!("{}: frames refused, and {e}; tried again", s.connector),
                }
            }
        }
        if done.is_ok() {
            wait = RETRY_FIRST;
        }
    }
    let _ = state.loop_handle.insert_source(Timer::from_duration(wait), move |_, _, st| {
        for k in &again {
            render(st, *k);
        }
        TimeoutAction::Drop
    });
}

/// Replace the renderer with one on a new EGL context, and draw every monitor in full.
/// What the backend itself made on the old context is made again here; the caches
/// elsewhere each notice the new context themselves (backdrop.rs Ctx).
fn renew_renderer(b: &mut Backend) {
    let display = b.renderer.egl_context().display().clone();
    let context = match EGLContext::new(&display) {
        Ok(c) => c,
        Err(e) => return tracing::error!("GPU hang: cannot make a new EGL context: {e:?}"),
    };
    match unsafe { GlesRenderer::new(context) } {
        Ok(r) => {
            // A recording's readbacks not taken yet are the old renderer's:
            // let go of them while it still lives (the next ones are read
            // whole by the new one), and keep the old one for what the
            // worker may still be reading.
            for v in &mut b.remotes {
                v.reads.clear();
            }
            b.retired = Some(std::mem::replace(&mut b.renderer, r));
            // Remote views make their texture again at their next frame.
            for r in &mut b.remotes {
                (r.tex, r.damage) = (None, None);
            }
            // Screens kept in memory (virtual screens) draw into a texture of the renderer's.
            use smithay::backend::renderer::Offscreen;
            for s in b.surfaces.values_mut() {
                let Present::Memory(m) = &mut s.present else { continue };
                match b.renderer.create_buffer(Fourcc::Abgr8888, (s.px.0 as i32, s.px.1 as i32).into()) {
                    Ok(t) => {
                        m.tex = t;
                        m.damage = smithay::backend::renderer::damage::OutputDamageTracker::from_output(&s.output);
                    }
                    Err(e) => tracing::error!("GPU renewed: {} has no texture to draw in: {e}", s.connector),
                }
            }
            b.reset_buffers();
            tracing::warn!("GPU renewed: drawing with a new GL context");
        }
        Err(e) => tracing::error!("GPU hang: cannot make a new renderer: {e:?}"),
    }
}

fn render_with(state: &mut Server, b: &mut Backend, crtc: Key) {
    // Screens off (energy.rs): nothing is drawn, so no VBlank comes and the
    // redraw chain stops; screens_on starts it again.
    if state.energy.screens_off {
        return;
    }
    let pointer_at = state.seat.get_pointer().map(|p| p.current_location()).unwrap_or_default();
    let Some(s) = b.surfaces.get_mut(&crtc) else { return };
    s.last = std::time::Instant::now();
    let output = s.output.clone();
    let Some(geo) = state.space.output_geometry(&output) else { return };
    let scale = s.scale;
    // The magnifier follows the pointer that moved (zoom.rs).
    state.zoom_pointer(pointer_at);
    let t_build = std::time::Instant::now();
    // A screen in memory that is being viewed: only its views are drawn, as
    // nobody sees the screen itself. Its texture and its damage tracker stay
    // as they were, so its next own frame draws all that changed since. Drawn
    // as ever while locked or behind the curtain (the lock waits for a frame on
    // every screen), and its scene built for a `shot`.
    let views_only =
        crtc.0 == MEMORY && !state.lock.on && !crate::greeter() && b.remotes.iter().any(|r| r.source == s.connector);
    let unseen = views_only && !state.shot_pending.contains(&s.connector);
    // Filled for a meter (measure.rs): the color is all there is.
    let measured = state.measure_element(&s.connector, (s.px.0 as i32, s.px.1 as i32).into());
    let front = if let Some(e) = measured.filter(|_| !unseen) {
        vec![crate::zoom::Inner::Scene(e)]
    } else if unseen {
        Vec::new()
    } else {
        screen_elements(state, &mut b.renderer, &output, geo, scale, pointer_at)
    };
    let measuring = state.measure.on(&s.connector);
    let elements: Vec<OutputElements> = match state.zoom_here(geo).filter(|_| !unseen && !measuring) {
        None => front
            .into_iter()
            .map(|e| match e {
                crate::zoom::Inner::Scene(e) => OutputElements::Scene(e),
                crate::zoom::Inner::PointerTheme(e) => OutputElements::PointerTheme(e),
                crate::zoom::Inner::PointerSurface(e) => OutputElements::PointerSurface(e),
            })
            .collect(),
        Some(lens) => {
            let back = if lens {
                screen_elements(state, &mut b.renderer, &output, geo, scale, pointer_at)
            } else {
                Vec::new()
            };
            let ground = state.background_color(&s.connector);
            state.zoom_frame(front, back, geo, scale, ground).into_iter().map(OutputElements::Zoomed).collect()
        }
    };

    // A frame asked to be drawn in full (redraw_in_full): said through its
    // own damage, by an element no frame has had before, over the whole
    // screen, above the scene and under the pointer. It is see-through and
    // in this one frame only; the damage tracking counts where it came, and
    // in the next frame where it went, so that frame is drawn in full too
    // (once more than asked, and nothing to what a dropped buffer cost).
    let mut elements = elements;
    if std::mem::take(&mut s.full_due) {
        use smithay::backend::renderer::element::{Id, Kind, solid::SolidColorRenderElement};
        let under_pointer = elements
            .iter()
            .position(|e| !matches!(e, OutputElements::PointerTheme(_) | OutputElements::PointerSurface(_)))
            .unwrap_or(elements.len());
        // Square on the longer side: the whole screen whichever way it is turned.
        let side = s.px.0.max(s.px.1) as i32;
        elements.insert(
            under_pointer,
            OutputElements::Scene(crate::decor::SceneElement::Solid(SolidColorRenderElement::new(
                Id::new(),
                Rectangle::from_size((side, side).into()),
                smithay::backend::renderer::utils::CommitCounter::default(),
                [0.0, 0.0, 0.0, 0.0],
                Kind::Unspecified,
            ))),
        );
    }

    // The control socket's `shot`: this monitor's frame, rendered once more
    // offscreen; for a screen on another GPU, the very buffer copied to it last
    // (what is on the screen, glitches and all).
    if let Some(i) = state.shot_pending.iter().position(|n| *n == s.connector) {
        state.shot_pending.remove(i);
        let size = output.current_mode().map(|m| m.size).unwrap_or_default();
        // With a private window there it is drawn anew, without what that shows.
        // And so without the prompt, which may show a recovery key.
        let taken = if (crate::native::any_private() || state.elevating()) && !state.lock.on {
            let _masking = crate::native::Masking::when(true);
            let was = std::mem::replace(&mut state.capturing, true);
            let taken = screen_pixels(state, &mut b.renderer, &output, pointer_at).map(|(_, _, _, rgba)| rgba);
            state.capturing = was;
            taken
        } else {
            let locks = state.lock.times + state.measure.times;
            let shown = s
                .relay
                .as_mut()
                .filter(|r| r.turn.drawn && !r.turn.secret && r.turn.locks == locks)
                .map(|r| read_back(&mut b.renderer, &mut r.buf.dmabuf, size));
            shown.unwrap_or_else(|| {
                capture(&mut b.renderer, &elements, size, s.scale, state.background_color(&s.connector))
            })
        };
        match taken {
            Ok(rgba) => crate::control::save_png(s.connector.clone(), size.w as u32, size.h as u32, rgba),
            Err(e) => tracing::warn!("shot {}: {e}", s.connector),
        }
    }

    // Screenshots asked for (capture.rs).
    run_captures(state, &mut b.renderer, pointer_at);

    // The control socket's `picture`: windows' own pictures, alone, at scale 1.
    for (w, name) in std::mem::take(&mut state.picture_pending) {
        let _masking = crate::native::Masking::when(true);
        match crate::decor::picture_elements(&mut b.renderer, &w) {
            Some((els, size)) => {
                let els: Vec<OutputElements> = els.into_iter().map(OutputElements::Scene).collect();
                match capture(&mut b.renderer, &els, size, 1.0, [0.0, 0.0, 0.0, 0.0]) {
                    Ok(rgba) => crate::control::save_png(name, size.w as u32, size.h as u32, rgba),
                    Err(e) => tracing::warn!("picture {name}: {e}"),
                }
            }
            None => tracing::warn!("picture {name}: the window has no picture now"),
        }
    }

    // The control socket's `thumb`: windows' pictures as the pickers show them.
    for (w, side, name) in std::mem::take(&mut state.thumb_pending) {
        match state.thumb(&mut b.renderer, &w, (side, side).into()) {
            Some((mut texture, px)) => match read_texture(&mut b.renderer, &mut texture, px) {
                Ok(rgba) => crate::control::save_png(name, px.w as u32, px.h as u32, rgba),
                Err(e) => tracing::warn!("thumb {name}: {e}"),
            },
            None => tracing::warn!("thumb {name}: the window has nothing to show"),
        }
    }
    state.thumbs_prune();

    let clear = state.background_color(&s.connector);
    // Remote views of this screen: drawn again at each viewer's scale.
    let mut views = Relayed::Nothing;
    if b.remotes.iter().any(|r| r.source == s.connector) {
        views = remote_frames(state, &mut b.renderer, &mut b.remotes, &output, &s.connector, geo, pointer_at, clear);
    }
    if s.vrr_capable {
        // A refresh that wanders changes how bright some panels are.
        s.follow_vrr(state.fullscreen_on(geo) && !measuring);
    }
    if crtc.0 != MEMORY {
        let gpu = b.devices[crtc.0].manager.device();
        s.colors.follow(gpu, crtc.1, measuring, &s.connector);
    }
    let built = t_build.elapsed();
    let t_render = std::time::Instant::now();
    let mut on_cursor_plane = None;
    let outcome = if views_only {
        Ok(views)
    } else if crtc.0 == MEMORY {
        memory_frame(&mut b.renderer, s, &elements, clear)
    } else if crtc.0 == 0 {
        match s.drm() {
            Some(out) => out
                .render_frame(&mut b.renderer, &elements, clear, scanout_flags())
                .map(|r| {
                    wait_drawn(&r);
                    on_cursor_plane = Some(r.cursor_element.is_some());
                    if r.is_empty { Relayed::Nothing } else { Relayed::Shown }
                })
                .map_err(|e| format!("{e:?}")),
            None => Err("not a monitor".to_string()),
        }
    } else {
        relay_frame(
            &mut b.renderer,
            b.devices[crtc.0].renderer.as_mut(),
            s,
            &elements,
            clear,
            (state.lock.times + state.measure.times, crate::native::any_private() || state.elevating()),
        )
    };
    if frame_times_on() {
        s.times.add(built, t_render.elapsed(), elements.len(), on_cursor_plane, matches!(outcome, Ok(Relayed::Shown)));
        s.times.report(&s.connector);
    }
    // A relay turn that only looked whether the copy may start is no frame:
    // windows are not asked for their next one then (asking on every 3 ms look
    // had glmark2 drawing ~110 frames a second for a 60 Hz screen).
    let paced = !matches!(outcome, Ok(Relayed::Waiting));
    // The watchdog's look at an idle screen found something new: a change
    // that woke nothing (wake.rs). Logged so its source can be marked.
    if std::mem::take(&mut s.by_watchdog)
        && matches!(outcome, Ok(Relayed::Shown))
        && s.unannounced_logged.is_none_or(|t| t.elapsed() > Duration::from_secs(60))
    {
        s.unannounced_logged = Some(std::time::Instant::now());
        tracing::info!("{}: a change no event announced, drawn by the watchdog's look (wake.rs)", s.connector);
    }
    match outcome {
        Ok(Relayed::Waiting) => {
            // The primary is still drawing it: look again in 3 ms, not a frame.
            let _ = state.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(3)), move |_, _, st| {
                render(st, crtc);
                TimeoutAction::Drop
            });
        }
        Ok(Relayed::Shown) if crtc.0 == MEMORY => {
            // In memory it is "on the screen" at once; the next frame comes
            // after a frame's time, as a VBlank would.
            let name = s.connector.clone();
            let (interval, drawn) = (s.frame_interval(), s.renders);
            s.refusals.good();
            let screens = b.surfaces.len();
            state.lock_frame_queued(name.clone());
            state.lock_frame_shown(&name, screens);
            state.measure_frame_queued(&name);
            state.measure_frame_shown(&name);
            // Drawn is shown, in memory: the answers in it are timed now (latency.rs).
            let on = state.natives_on(&output);
            state.latency.drawn(&name, &on);
            state.latency.shown(&name, interval);
            memory_next(state, crtc, interval, drawn);
        }
        Ok(Relayed::Held) => memory_next(state, crtc, s.frame_interval(), s.renders),
        Ok(Relayed::Shown) => {
            let queued = s.drm().map_or(Ok(()), |out| out.queue_frame(()).map_err(|e| format!("{e:?}")));
            if queued.is_ok() {
                s.times.queued = Some(std::time::Instant::now());
                let name = s.connector.clone();
                // The answers in it are timed at its VBlank (latency.rs).
                let on = state.natives_on(&output);
                state.latency.drawn(&name, &on);
                state.measure_frame_queued(&name);
                state.lock_frame_queued(name);
                s.refusals.good();
            }
            if let Err(e) = queued {
                frame_refused(state, b, crtc, &format!("queue frame: {e}"), true);
            }
        }
        Ok(Relayed::Nothing) => {
            // Nothing changed: idle until something happens (wake.rs, wake_idle).
            s.idle = true;
        }
        Err(e) => {
            // On the primary the drawing failed, not the display: no modeset
            // mends that.
            frame_refused(state, b, crtc, &format!("render: {e}"), crtc.0 != 0 && crtc.0 != MEMORY);
        }
    }

    // Each window draws at the scale of the output most of it is on; frame callbacks.
    let start = state.start_time.elapsed();
    let outputs: Vec<(Output, f64)> = b.surfaces.values().map(|s| (s.output.clone(), s.scale)).collect();
    for window in state.space.elements() {
        let Some(wgeo) = state.space.element_geometry(window) else { continue };
        let main = outputs
            .iter()
            .filter_map(|(o, sc)| {
                let og = state.space.output_geometry(o)?;
                let i = og.intersection(wgeo)?;
                Some((i.size.w as i64 * i.size.h as i64, o, *sc))
            })
            .max_by_key(|(a, _, _)| *a);
        if let Some((_, o, sc)) = main {
            window.with_surfaces(|_, states| with_fractional_scale(states, |fs| fs.set_preferred_scale(sc)));
            if *o == output && paced {
                window.send_frame(o, start, Some(Duration::ZERO), |_, _| Some(o.clone()));
            }
        }
    }
    // A client's own cursor surface (animated ones wait for this).
    if let smithay::input::pointer::CursorImageStatus::Surface(cs) = &state.pointer_image.status
        && geo.to_f64().contains(pointer_at)
        && paced
    {
        smithay::desktop::utils::send_frames_surface_tree(cs, &output, start, Some(Duration::ZERO), |_, _| {
            Some(output.clone())
        });
    }
    // Native windows on this monitor that wait for a frame, and scale changes
    // (native.rs). Which windows are on it brought up to date first: a window
    // placed since the last refresh was drawn in this frame but not yet
    // counted on the monitor, and heard of its first frame one frame late.
    if paced {
        state.space.refresh();
        state.native_frames(&output);
    }
    state.space.refresh();
    state.popups.cleanup();
    let _ = state.display_handle.flush_clients();
}

/// A screen on another GPU, one turn: a frame drawn and not yet copied is
/// copied once its fence has signaled, only its damage; otherwise the
/// primary draws any change and records its damage for the copy.
fn relay_frame(
    primary: &mut GlesRenderer,
    copier: Option<&mut GlesRenderer>,
    s: &mut Surface,
    elements: &[OutputElements],
    clear: [f32; 4],
    (locks, secret): (u64, bool),
) -> Result<Relayed, String> {
    use smithay::backend::renderer::{
        Bind, ImportDma,
        element::{
            Kind,
            texture::{TextureRenderBuffer, TextureRenderElement},
        },
    };
    use smithay::utils::{Buffer, Rectangle};
    let copier = copier.ok_or("no renderer on the showing GPU")?;
    let relay = s.relay.as_mut().ok_or("no relay buffer")?;
    let t0 = std::time::Instant::now();
    relay.turn.begin(locks);
    if !relay.turn.pending {
        // Draw any change; its damage goes to the copy.
        let age = relay.turn.age();
        relay.turn.secret = secret;
        let drawn = {
            let mut fb = primary.bind(&mut relay.buf.dmabuf).map_err(|e| format!("bind: {e}"))?;
            let r = relay
                .damage
                .render_output(primary, &mut fb, age, elements, clear)
                .map_err(|e| format!("draw: {e:?}"))?;
            r.damage.map(|d| {
                (
                    d.iter()
                        .map(|r| Rectangle::<i32, Buffer>::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into()))
                        .collect::<Vec<_>>(),
                    r.sync.clone(),
                )
            })
        };
        let Some((rects, sync)) = drawn else { return Ok(Relayed::Nothing) };
        relay.turn.drew();
        relay.buf.sync = Some(sync);
        relay.last_damage_px = rects.iter().map(|r| r.size.w as i64 * r.size.h as i64).sum();
        if let Some(shown) = relay.shown.as_mut() {
            let _ = shown.render().draw(|_| Ok::<_, ()>(rects));
        }
    }
    if !relay.buf.sync.as_ref().is_none_or(|sy| sy.is_reached()) {
        return Ok(Relayed::Waiting);
    }
    // Copy what changed onto the showing GPU's scan-out buffer.
    let t1 = std::time::Instant::now();
    relay.turn.pending = false;
    relay.buf.sync = None;
    if relay.shown.is_none() {
        let tex =
            copier.import_dmabuf(&relay.buf.dmabuf, None).map_err(|e| format!("import on the showing GPU: {e}"))?;
        relay.shown = Some(TextureRenderBuffer::from_texture(copier, tex, 1, Transform::Normal, None));
    }
    let shown = relay.shown.as_ref().ok_or("no texture")?;
    let el = TextureRenderElement::from_texture_render_buffer((0.0, 0.0), shown, None, None, None, Kind::Unspecified);
    let els = [RelayElements::Texture(el)];
    // The field itself, not drm(): `relay` holds a borrow of the surface.
    let out = match &mut s.present {
        Present::Drm { out, .. } => out,
        Present::Memory(_) => return Err("copy: not a monitor".into()),
    };
    let empty =
        out.render_frame(copier, &els, clear, FrameFlags::DEFAULT).map_err(|e| format!("copy: {e:?}"))?.is_empty;
    let damage_px = relay.last_damage_px;
    let tr = std::time::Instant::now();
    // The copy must be finished before the screen flips to it and before the
    // primary draws into the buffer again: nouveau's EGL gives no fence the
    // kernel can wait on.
    let _ = copier.with_context(|gl| unsafe { gl.Finish() });
    let t2 = std::time::Instant::now();
    if std::env::var_os("VERGENCE_RELAY_TIMES").is_some() || (t2 - t0).as_millis() > 20 {
        tracing::info!(
            "relay {}: draw {:.1} ms, copy submitted {:.1} ms, finished {:.1} ms, {} px copied",
            s.connector,
            (t1 - t0).as_secs_f64() * 1e3,
            (tr - t1).as_secs_f64() * 1e3,
            (t2 - tr).as_secs_f64() * 1e3,
            damage_px
        );
    }
    Ok(if empty { Relayed::Nothing } else { Relayed::Shown })
}

/// Waits until a frame is drawn, where the kernel cannot wait for it itself:
/// software drawing (llvmpipe) gives no fence, and a frame handed over before
/// its threads are done is shown half drawn. The drivers of virtual machines'
/// cards copy it at once, so what was late stayed missing until it changed again.
fn wait_drawn<B, F, E>(frame: &smithay::backend::drm::compositor::RenderFrameResult<'_, B, F, E>)
where
    B: smithay::backend::allocator::Buffer,
    F: smithay::backend::drm::Framebuffer,
{
    if frame.needs_sync()
        && let smithay::backend::drm::compositor::PrimaryPlaneElement::Swapchain(drawn) = &frame.primary_element
    {
        let _ = drawn.sync.wait();
    }
}

/// A relay buffer's pixels as the screen got them (R, G, B, A bytes, top row first).
fn read_back(
    renderer: &mut GlesRenderer,
    dmabuf: &mut smithay::backend::allocator::dmabuf::Dmabuf,
    size: smithay::utils::Size<i32, smithay::utils::Physical>,
) -> Result<Vec<u8>, String> {
    use smithay::backend::renderer::{Bind, ExportMem};
    let buf = smithay::utils::Size::<i32, smithay::utils::Buffer>::from((size.w, size.h));
    let fb = renderer.bind(dmabuf).map_err(|e| e.to_string())?;
    let mapping = renderer
        .copy_framebuffer(&fb, smithay::utils::Rectangle::from_size(buf), Fourcc::Abgr8888)
        .map_err(|e| e.to_string())?;
    drop(fb);
    let bytes = renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

/// Render `elements` into an offscreen buffer the size of the monitor and read it back
/// (R, G, B, A bytes, top row first).
/// `--headless` (headless milestone 1, step 3): no seat, no DRM master, no
/// input devices; the GPU through EGL's device platform (its render node,
/// any user's), or Mesa's software device on a machine with none;
/// every screen in memory (`--screen WxH MMxMM[@HZ]`, again and again, or
/// `vctl screen add`). Input comes only from vctl. Run it with its own HOME
/// and runtime directory (tools/vergence-session --headless): it is a whole
/// session, with its own settings, window memory and session restore.
pub fn run_headless(
    event_loop: &mut EventLoop<Server>,
    state: &mut Server,
    screens: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    use smithay::backend::egl::EGLDevice;
    // The GPU: VERGENCE_HEADLESS_GPU (a render node's path) if given, else the
    // lowest-numbered render node (renderD128, the main GPU as a rule: a laptop's
    // Intel before its NVIDIA, which zink drew on at first), else Mesa's
    // software device (no GPU).
    let mut all: Vec<(Option<smithay::backend::drm::DrmNode>, EGLDevice)> =
        EGLDevice::enumerate()?.map(|d| (d.try_get_render_node().ok().flatten(), d)).collect();
    all.sort_by_key(|(n, d)| (d.is_software(), n.map_or(u64::MAX, |n| n.minor() as u64)));
    let wanted =
        std::env::var("VERGENCE_HEADLESS_GPU").ok().and_then(|p| smithay::backend::drm::DrmNode::from_path(p).ok());
    let pick = match wanted {
        Some(w) => all
            .iter()
            .find(|(n, _)| n.is_some_and(|n| n.dev_id() == w.dev_id()))
            .ok_or("VERGENCE_HEADLESS_GPU: no such render node")?,
        None => all.first().ok_or("no EGL device, not even a software one")?,
    };
    let device = pick.1.clone();
    let node = device.try_get_render_node().ok().flatten();
    let display = unsafe { EGLDisplay::new(device)? };
    let context = EGLContext::new(&display)?;
    let mut renderer = unsafe { GlesRenderer::new(context)? };
    let name = gl_renderer(&mut renderer);
    tracing::info!(
        "headless: drawing with {name} ({})",
        node.map_or("no render node: software".to_string(), |n| format!("{n:?}"))
    );
    state.shm_formats_from(&renderer);
    if let Some(node) = node {
        match smithay::wayland::dmabuf::DmabufFeedbackBuilder::new(node.dev_id(), renderer.dmabuf_formats()).build() {
            Ok(feedback) => {
                let mut dmabuf_state = smithay::wayland::dmabuf::DmabufState::new();
                let global =
                    dmabuf_state.create_global_with_default_feedback::<Server>(&state.display_handle, &feedback);
                state.dmabuf = Some((dmabuf_state, global));
            }
            Err(e) => tracing::warn!("linux-dmabuf: {e:?}"),
        }
        session_render_node(node);
    }
    let (probed, _probed_rx) = smithay::reexports::calloop::channel::channel::<usize>();
    state.backend = Some(Backend {
        renderer,
        gbm: None,
        devices: Vec::new(),
        surfaces: HashMap::new(),
        paused: false,
        waiting: Vec::new(),
        sleeping: Vec::new(),
        probed,
        remotes: Vec::new(),
        retired: None,
    });
    state.session = None;
    watchdog(event_loop)?;
    for spec in screens {
        // `scale=S` sets the screen's scale outright (a session with no
        // monitors, at its viewer's scale).
        let scale = spec.split(' ').find_map(|w| w.strip_prefix("scale=")).and_then(|v| v.parse::<f64>().ok());
        let rest: String = spec.split(' ').filter(|w| !w.starts_with("scale=")).collect::<Vec<_>>().join(" ");
        let parsed = parse_screen_spec(&rest)
            .ok_or_else(|| format!("--screen {spec}: WxH MMxMM[@HZ] [scale=S], as 2560x1440 597x336@60"))?;
        let (px, mm, hz) = parsed;
        let edid = fake_screen_edid(px, mm, &format!("HL{}x{}", px.0, px.1));
        if let Some(s) = scale.filter(|s| (0.5..=4.0).contains(s)) {
            // As a test scale is: for this run, not saved in the settings.
            let next = MEMORY_SCREENS.load(std::sync::atomic::Ordering::Relaxed);
            state.scale_test.insert(format!("MEM-{next}"), s);
        }
        add_memory_screen(state, edid, px, hz, None)?;
    }
    Ok(())
}

/// Who the screen of a session with no monitors is, whatever size it starts
/// at: were it a new one for each size, windows would have no places at the
/// next login from a viewer whose window differs by a pixel. Kept as it is:
/// places are remembered under it.
const REMOTE_SCREEN: ((u32, u32), (u32, u32), &str) = ((1920, 1080), (531, 299), "REMOTE");

/// A screen in memory: its mode in pixels, its size in mm, its rate in mHz.
pub type ScreenSpec = ((u32, u32), (u32, u32), u32);

/// "2560x1440 597x336@60": a screen's mode, its size in mm, and its rate
/// (60 Hz unless given); the rate may follow either part.
pub fn parse_screen_spec(spec: &str) -> Option<ScreenSpec> {
    let pair = |v: &str| -> Option<(u32, u32)> {
        let (a, b) = v.split_once('x')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    };
    let mut hz = 60_000;
    let mut parts = Vec::new();
    for word in spec.split([' ', ',']).filter(|w| !w.is_empty()) {
        let size = match word.split_once('@') {
            Some((size, rate)) => {
                hz = (rate.parse::<f64>().ok()? * 1000.0).round() as u32;
                size
            }
            None => word,
        };
        parts.push(pair(size)?);
    }
    match parts.as_slice() {
        [px, mm] => Some((*px, *mm, hz)),
        _ => None,
    }
}

/// A fake monitor's EDID for a screen in memory: the same mode, size and
/// name give the same monitor (window memory per setup).
pub fn fake_screen_edid(px: (u32, u32), mm: (u32, u32), name: &str) -> Vec<u8> {
    let serial =
        (px.0.wrapping_mul(31).wrapping_add(px.1)).wrapping_mul(2654435761).wrapping_add(mm.0 * 7 + mm.1) % 100_000_000;
    vergence_edid::fake::build(&vergence_edid::fake::Spec {
        name,
        product: 0x9a00,
        serial,
        timing: vergence_edid::fake::FHD_60,
        size_mm: (mm.0.min(4095) as u16, mm.1.min(4095) as u16),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_frame_drawn_before_the_lock_is_never_copied_after_it() {
        let mut t = RelayTurn::default();
        t.begin(3);
        t.drew();
        // Still waiting for its fence, nothing locked: it goes on.
        t.begin(3);
        assert!(t.pending && t.drawn);
        // The session locks: drawn again, whole.
        t.begin(4);
        assert!(!t.pending);
        assert_eq!(t.age(), 0);
        // The lock's own frame is copied, and the next drawn over it.
        t.drew();
        t.begin(4);
        assert!(t.pending);
        t.pending = false;
        t.begin(4);
        assert_eq!(t.age(), 1);
    }

    /// Refused `n` times, each when the last one's wait has passed; resets go
    /// as `works` says. When each came, in ms from `t`, and the time after.
    fn refuse(
        r: &mut Refusals,
        t: std::time::Instant,
        mut at: Duration,
        n: usize,
        works: bool,
    ) -> (Vec<u128>, Vec<u128>, Duration) {
        let (mut tries, mut resets) = (Vec::new(), Vec::new());
        for _ in 0..n {
            assert!(!r.holds(t + at));
            tries.push(at.as_millis());
            let next = r.refused(true, false, t + at);
            let mut wait = next.wait;
            if next.reset {
                resets.push(at.as_millis());
                r.was_reset(works, t + at);
                if works {
                    wait = RETRY_FIRST;
                }
            }
            assert!(r.holds(t + at + wait - Duration::from_millis(1)));
            at += wait;
        }
        (tries, resets, at)
    }

    #[test]
    fn a_screen_that_keeps_refusing_frames_is_tried_seldom_and_reset_at_long_intervals() {
        let t = std::time::Instant::now();
        let mut r = Refusals::default();
        let (tries, resets, _) = refuse(&mut r, t, Duration::ZERO, 32, true);
        assert_eq!(tries[..11], [0, 100, 200, 300, 400, 500, 700, 1100, 1900, 3500, 6500]);
        // Set up after five, and not again for 30 s.
        assert_eq!(resets[0], 400);
        assert_eq!(resets.len(), 3);
        assert!(resets.windows(2).all(|w| (30_000..=33_000).contains(&(w[1] - w[0]))), "{resets:?}");
        // A good frame ends the run: the next starts from the beginning.
        r.good();
        assert_eq!(r.refused(true, false, t), Refused { first: true, reset: false, wait: RETRY_FIRST });
        // A failure no modeset mends asks for none, however long.
        let mut r = Refusals::default();
        assert!((0..40).all(|_| !r.refused(false, false, t).reset));
    }

    #[test]
    fn displays_that_could_not_be_set_up_are_tried_again_with_every_frame() {
        let t = std::time::Instant::now();
        let mut r = Refusals::default();
        let (_, resets, at) = refuse(&mut r, t, Duration::ZERO, 11, false);
        assert_eq!(resets, [400, 500, 700, 1100, 1900, 3500, 6500]);
        // The GPU was left off: a drawing that fails for it asks too.
        assert!(r.refused(false, false, t + at).reset);
        // Then it works: news, and the next only after a long time.
        assert!(!r.was_reset(false, t + at));
        assert!(r.was_reset(true, t + at));
        let (_, resets, _) = refuse(&mut r, t, at + RETRY_FIRST, 9, true);
        assert!(resets.is_empty(), "{resets:?}");
    }

    #[test]
    fn resets_that_do_not_help_stop_after_three_while_another_screen_works() {
        let t = std::time::Instant::now();
        // Tried every 3 s for ten minutes; each reset works, none helps.
        let resets = |r: &mut Refusals, others: bool| {
            (0..200)
                .map(|i| t + RETRY_LAST * i)
                .filter(|at| {
                    let reset = r.refused(true, others, *at).reset;
                    if reset {
                        r.was_reset(true, *at);
                    }
                    reset
                })
                .count()
        };
        let mut r = Refusals::default();
        assert_eq!(resets(&mut r, true), 3);
        // The other screen is refused too now: they go on.
        assert!(r.refused(true, false, t + RETRY_LAST * 200).reset);
        assert!(resets(&mut Refusals::default(), false) > 15);
        // One that failed is always made again.
        r.was_reset(false, t);
        assert!(r.refused(true, true, t + RETRY_LAST * 300).reset);
        // A good frame ends the count.
        r.good();
        assert_eq!(resets(&mut r, true), 3);
    }

    #[test]
    fn a_lock_does_not_forget_that_the_gpu_was_left_switched_off() {
        let t = std::time::Instant::now();
        let mut r = Refusals::default();
        r.was_reset(false, t);
        r.at_once();
        r.at_once();
        // Even for a failed drawing, which no modeset mends otherwise.
        let asked: Vec<bool> = (0..6).map(|_| r.refused(false, true, t).reset).collect();
        assert_eq!(asked, [false, false, false, false, true, true]);
        // Once it worked there is nothing to remember.
        r.was_reset(true, t);
        r.at_once();
        assert!((0..40).all(|_| !r.refused(false, true, t).reset));
    }

    #[test]
    fn a_console_switch_or_a_lock_starts_the_tries_from_the_beginning() {
        let t = std::time::Instant::now();
        let mut r = Refusals::default();
        let (_, _, at) = refuse(&mut r, t, Duration::ZERO, 12, true);
        r.refused(true, false, t + at);
        assert!(r.holds(t + at));
        r.at_once();
        assert!(!r.holds(t + at));
        let (tries, resets, _) = refuse(&mut r, t + at, Duration::ZERO, 6, true);
        assert_eq!(tries, [0, 100, 200, 300, 400, 500]);
        assert_eq!(resets, [400]);
    }

    #[test]
    fn a_screen_is_unplugged_only_once_gone_ten_seconds_with_the_screens_on() {
        const A: (u32, u32) = (1280, 800);
        let t = std::time::Instant::now();
        let at = |s: f64| t + Duration::from_secs_f64(s);
        // A link that bounces: every wait is its own.
        let mut a = Away::new(A);
        assert_eq!(a.look(Some(A), false, at(0.0)), Look::Here);
        assert_eq!(a.look(None, false, at(1.0)), Look::WaitBegins);
        assert_eq!(a.look(None, false, at(2.2)), Look::Waiting);
        assert_eq!(a.look(Some(A), false, at(2.3)), Look::Here);
        assert_eq!(a.look(None, false, at(9.0)), Look::WaitBegins);
        assert_eq!(a.look(None, false, at(18.9)), Look::Waiting);
        assert_eq!(a.look(None, false, at(19.0)), Look::Unplugged);
        // Dropped off in standby, all night; the screens come on, and it is
        // back a moment later.
        let mut a = Away::new(A);
        assert_eq!(a.look(None, true, at(0.0)), Look::Waiting);
        assert_eq!(a.look(None, true, at(30_000.0)), Look::Waiting);
        assert_eq!(a.look(None, false, at(30_001.0)), Look::WaitBegins);
        assert_eq!(a.look(None, false, at(30_009.0)), Look::Waiting);
        assert_eq!(a.look(Some(A), false, at(30_010.0)), Look::Here);
        // Gone just before the screens went off: counted afresh from when they
        // come on, and then really unplugged.
        let mut a = Away::new(A);
        assert_eq!(a.look(None, false, at(0.0)), Look::WaitBegins);
        assert_eq!(a.look(None, true, at(9.0)), Look::Waiting);
        assert_eq!(a.look(None, false, at(60.0)), Look::WaitBegins);
        assert_eq!(a.look(None, false, at(69.9)), Look::Waiting);
        assert_eq!(a.look(None, false, at(70.0)), Look::Unplugged);
    }

    #[test]
    fn a_share_ends_only_when_the_screen_went_and_came_back_with_other_pixels() {
        const A: (u32, u32) = (1280, 800);
        const B: (u32, u32) = (1920, 1200);
        let t = std::time::Instant::now();
        let mut a = Away::new(A);
        // Another mode while it stays, then gone and back in that one.
        a.look(Some(B), false, t);
        a.look(None, false, t);
        a.look(Some(B), false, t);
        assert!(!a.other);
        // Back with other pixels, also while the screens were off; it stays so.
        a.look(None, true, t);
        a.look(Some(A), false, t);
        assert!(a.other);
        a.look(Some(A), false, t);
        assert!(a.other);
    }

    #[test]
    fn a_ring_is_made_in_the_first_layout_of_the_offer_this_chip_draws() {
        use smithay::backend::allocator::Modifier;
        const Y: u64 = 0x0100_0000_0000_0002;
        let (xr, ar, xb) = (Fourcc::Xrgb8888 as u32, Fourcc::Argb8888 as u32, Fourcc::Xbgr8888 as u32);
        // An Intel chip: the encoder offers no XR24 and nothing linear.
        let intel = [(ar, Y), (xb, Y), (Fourcc::Abgr8888 as u32, Y)];
        let draws = [
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Argb8888, Modifier::from(Y)),
            (Fourcc::Xbgr8888, Modifier::from(Y)),
        ];
        assert_eq!(
            ring_choices(&intel, &draws, true),
            vec![(Fourcc::Argb8888, Modifier::from(Y)), (Fourcc::Xbgr8888, Modifier::from(Y))]
        );
        // The offer's order wins over the chip's.
        assert_eq!(ring_choices(&[(xb, Y), (ar, Y)], &draws, true)[0], (Fourcc::Xbgr8888, Modifier::from(Y)));
        // Another chip: only linear; the Intel offer then has nothing.
        assert!(ring_choices(&intel, &draws, false).is_empty());
        assert_eq!(ring_choices(&[(xr, 0), (ar, Y)], &draws, false), vec![(Fourcc::Xrgb8888, Modifier::Linear)]);
        // Not drawable, unknown layouts, Invalid, other formats: skipped.
        assert!(
            ring_choices(&[(xr, Y), (u32::from_le_bytes(*b"NV12"), 0), (ar, 0x00ff_ffff_ffff_ffff)], &draws, true)
                .is_empty()
        );
        assert!(ring_choices(&[], &draws, true).is_empty());
        assert_eq!(offer_words(&intel[..2]), "AR24:0x100000000000002, XB24:0x100000000000002");
        assert_eq!(offer_words(&[]), "nothing");
    }

    #[test]
    fn a_relay_begun_again_draws_and_copies_all_of_it() {
        let mut t = RelayTurn::default();
        assert_eq!(t.age(), 0, "never drawn: all of it");
        t.drew();
        assert!(t.pending);
        t.pending = false;
        assert_eq!(t.age(), 1, "copied: only what changes");
        // The copy's flip refused, or the screen off meanwhile: whole.
        t.again();
        assert_eq!(t.age(), 0);
        // With a frame drawn and not copied: that one is let go, not shown.
        t.drew();
        t.again();
        assert!(!t.pending);
        assert_eq!(t.age(), 0);
    }

    #[test]
    fn screen_specs() {
        assert_eq!(parse_screen_spec("2560x1440 597x336"), Some(((2560, 1440), (597, 336), 60_000)));
        assert_eq!(parse_screen_spec("3840x2160@30 310x174"), Some(((3840, 2160), (310, 174), 30_000)));
        assert_eq!(parse_screen_spec("1920x1080,531x299@59.94"), Some(((1920, 1080), (531, 299), 59_940)));
        assert_eq!(parse_screen_spec("1920x1080"), None);
        assert_eq!(fake_screen_edid((2560, 1440), (597, 336), "A"), fake_screen_edid((2560, 1440), (597, 336), "A"));
        assert_ne!(fake_screen_edid((2560, 1440), (597, 336), "A"), fake_screen_edid((1920, 1080), (597, 336), "A"));
    }
}

fn watchdog(event_loop: &mut EventLoop<Server>) -> Result<(), Box<dyn std::error::Error>> {
    // THE WATCHDOG (without it the whole desktop froze, pointer and all, with
    // the server idle and nothing logged): drawing is driven by VBlank events,
    // so a lost one, or a frame that ended without arranging the next, stops a
    // monitor for good. Any monitor not drawn for 2 s while the session is
    // active is drawn again, and it is logged.
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, state| {
        let stalled: Vec<(Key, String, u128)> = state
            .backend
            .as_ref()
            .filter(|_| state.session.as_ref().is_none_or(|s| s.is_active()) && !state.energy.screens_off)
            .map(|b| {
                b.surfaces
                    .iter()
                    .filter(|(_, s)| !s.idle && s.last.elapsed() > Duration::from_secs(2))
                    // Its frames are refused, and the next try is arranged.
                    .filter(|(_, s)| s.refusals.until.is_none_or(|t| t.elapsed() > Duration::from_secs(1)))
                    .map(|(c, s)| (*c, s.connector.clone(), s.last.elapsed().as_millis()))
                    .collect()
            })
            .unwrap_or_default();
        // Idle screens: looked at once a second, so a change that woke
        // nothing is drawn within a second, and logged (wake.rs). Not when a
        // change is marked already (a timer in this same turn of the loop, such
        // as the clock's): wake_idle draws them right after, and a look here
        // would call that change unannounced.
        let idle: Vec<Key> = state
            .backend
            .as_mut()
            .filter(|_| {
                !state.changed && state.session.as_ref().is_none_or(|s| s.is_active()) && !state.energy.screens_off
            })
            .map(|b| {
                b.surfaces
                    .iter_mut()
                    .filter(|(_, s)| s.idle && s.last.elapsed() >= Duration::from_secs(1))
                    .map(|(k, s)| {
                        s.by_watchdog = true;
                        *k
                    })
                    .collect()
            })
            .unwrap_or_default();
        for key in idle {
            render(state, key);
        }
        for (key, name, ms) in stalled {
            tracing::warn!("watchdog: {name} not drawn for {ms} ms (VBlank lost?); drawing it again");
            if let Some(b) = state.backend.as_mut()
                && let Some(s) = b.surfaces.get_mut(&key)
            {
                s.frame_submitted();
                s.reset_buffers();
            }
            render(state, key);
        }
        TimeoutAction::ToDuration(Duration::from_secs(1))
    })?;
    Ok(())
}

/// Whether a GPU has display connectors at all (plugged or not): sysfs's
/// `cardN-<connector>` entries. A render-only GPU has none.
fn has_connectors(p: &std::path::Path) -> bool {
    let Some(card) = p.file_name().and_then(|n| n.to_str()) else { return false };
    std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_str().is_some_and(|n| n.strip_prefix(card).is_some_and(|rest| rest.starts_with('-'))))
}

/// The GPU the screens hang off when the boot GPU can't be it (ARM boards):
/// the first with display connectors.
fn display_gpu(paths: Vec<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    paths.iter().find(|p| has_connectors(p)).or(paths.first()).cloned()
}

/// Another GPU's render node on the seat, for a display GPU without one.
fn other_render_node(seat: &str, display: &std::path::Path) -> Option<smithay::backend::drm::DrmNode> {
    all_gpus(seat)
        .ok()?
        .into_iter()
        .filter(|p| p != display)
        .filter_map(|p| DrmNode::from_path(&p).ok())
        .find_map(|n| n.node_with_type(NodeType::Render).and_then(|r| r.ok()))
}

/// The render node the screens are drawn with, told to everything the session
/// starts (vergence_protocol::RENDER_NODE_ENV): our apps and the web view drew
/// on the first GPU listed, a laptop's NVIDIA card before its Intel GPU, and
/// their pictures showed empty on screens the Intel GPU draws.
fn session_render_node(node: smithay::backend::drm::DrmNode) {
    let Some(path) = node.dev_path() else { return };
    tracing::info!("apps draw on {}", path.display());
    // SAFETY: set while the session starts, as the bus's address is (bus.rs),
    // before any program is started.
    unsafe { std::env::set_var(vergence_protocol::RENDER_NODE_ENV, &path) };
}

/// After each turn of the event loop (main.rs): an idle screen is looked at
/// when something happened since (`Server::changed`, wake.rs) or when
/// something drawn from the clock changes now (`Server::redraw_at`); no sooner
/// than one of its frames after its last draw, so it is never drawn faster
/// than its monitor shows.
pub fn wake_idle(state: &mut Server) {
    let now = std::time::Instant::now();
    if let Some(t) = state.redraw_at {
        if t <= now {
            state.redraw_at = None;
            state.changed = true;
        } else if state.redraw_armed.is_none_or(|a| a > t) {
            // Nothing else may wake the loop then: a timer does (and ends the turn).
            state.redraw_armed = Some(t);
            let _ = state.loop_handle.insert_source(Timer::from_deadline(t), move |_, _, st| {
                if st.redraw_armed == Some(t) {
                    st.redraw_armed = None;
                }
                TimeoutAction::Drop
            });
        }
    }
    if !state.changed {
        return;
    }
    state.changed = false;
    if state.energy.screens_off {
        return;
    }
    let Some(b) = state.backend.as_mut() else { return };
    if b.paused {
        return;
    }
    for (key, s) in b.surfaces.iter_mut().filter(|(_, s)| s.idle) {
        s.idle = false;
        let (key, drawn) = (*key, s.renders);
        let wait = s.frame_interval().saturating_sub(s.last.elapsed());
        let _ = state.loop_handle.insert_source(Timer::from_duration(wait), move |_, _, st| {
            // Drawn meanwhile (a VBlank, a direct draw): that draw arranged the next.
            if st.backend.as_ref().and_then(|b| b.surfaces.get(&key)).is_some_and(|s| s.renders == drawn) {
                render(st, key);
            }
            TimeoutAction::Drop
        });
    }
}

/// A screen in memory drawn again after `wait`, unless something else drew it
/// meanwhile (`drawn`: its count of draws now): that draw arranged the next.
fn memory_next(state: &Server, key: Key, wait: Duration, drawn: u64) {
    let _ = state.loop_handle.insert_source(Timer::from_duration(wait), move |_, _, st| {
        if st.backend.as_ref().and_then(|b| b.surfaces.get(&key)).is_some_and(|s| s.renders == drawn) {
            render(st, key);
        }
        TimeoutAction::Drop
    });
}

/// A screen in memory, one frame: drawn into its texture (what changed).
fn memory_frame(
    renderer: &mut GlesRenderer,
    s: &mut Surface,
    elements: &[OutputElements],
    clear: [f32; 4],
) -> Result<Relayed, String> {
    use smithay::backend::renderer::Bind;
    let Present::Memory(m) = &mut s.present else { return Err("not in memory".into()) };
    let mut fb = renderer.bind(&mut m.tex).map_err(|e| e.to_string())?;
    // One texture, kept: what was drawn last is still in it (age 1).
    let r = m.damage.render_output(renderer, &mut fb, 1, elements, clear).map_err(|e| format!("{e:?}"))?;
    Ok(if r.damage.is_some_and(|d| !d.is_empty()) { Relayed::Shown } else { Relayed::Nothing })
}

/// A screen in memory beside the monitors (`vctl screen add`): `edid` its
/// identity (a fake's, vergence_edid::fake), `px` its mode, `refresh_mhz` its
/// rate. Laid out, scaled and remembered like a monitor, except that its
/// setups are never saved (memory.rs). Its name, `MEM-<n>`: the next, or
/// `again`, one that was taken away (a monitor plugged in again keeps its
/// connector's name).
pub fn add_memory_screen(
    state: &mut Server,
    edid: Vec<u8>,
    px: (u32, u32),
    refresh_mhz: u32,
    again: Option<&str>,
) -> Result<String, String> {
    use smithay::backend::renderer::Offscreen;
    if !(1..=8192).contains(&px.0) || !(1..=8192).contains(&px.1) || !(1_000..=500_000).contains(&refresh_mhz) {
        return Err("a screen from 1x1 to 8192x8192 pixels, 1 to 500 Hz".into());
    }
    let next = MEMORY_SCREENS.load(std::sync::atomic::Ordering::Relaxed);
    let n = match again {
        Some(name) => {
            let had = name.strip_prefix("MEM-").and_then(|n| n.parse().ok()).filter(|n| (1..next).contains(n));
            had.ok_or_else(|| format!("no screen was ever named {name}"))?
        }
        None => MEMORY_SCREENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    };
    let name = format!("MEM-{n}");
    if memory_screens(state).contains(&name) {
        return Err(format!("{name} is there already"));
    }
    let crtc: crtc::Handle = smithay::reexports::drm::control::from_u32(n).ok_or("no number for it")?;
    let dh = state.display_handle.clone();
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let others: Vec<Vec<u8>> = b.surfaces.values().map(|s| s.edid.clone()).collect();
    let identity = if crate::monitorless() {
        let (px, mm, name) = REMOTE_SCREEN;
        crate::monitors::identity(&fake_screen_edid(px, mm, name), &others)
    } else {
        crate::monitors::identity(&edid, &others)
    };
    let id = vergence_profile::monitor_id(&identity);
    let parsed = vergence_edid::Edid::parse(&edid).ok();
    let mm = parsed.as_ref().and_then(|e| e.physical_size_mm()).map(|(a, c)| (a as u32, c as u32));
    let label = parsed.as_ref().and_then(|e| e.name.clone()).unwrap_or_else(|| name.clone());
    let mut cfg = crate::displays::load();
    if let Some(v) = state.scale_test.get(&name) {
        cfg.set_scale(&id, *v);
    }
    let scales = cfg.scale_for(&id, &name, px, mm);
    let scale = scales.shown;
    tracing::info!(
        "{name}: in memory, {label:?} {}x{} at {:.2} Hz {mm:?} mm -> scale {scale:.4}, {}",
        px.0,
        px.1,
        refresh_mhz as f64 / 1000.0,
        scales.how
    );
    state.scale_notes.insert(name.clone(), scales);
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let wl_mode = WlMode { size: (px.0 as i32, px.1 as i32).into(), refresh: refresh_mhz as i32 };
    let output = Output::new(
        name.clone(),
        PhysicalProperties {
            size: mm.map(|(a, c)| (a as i32, c as i32)).unwrap_or((0, 0)).into(),
            subpixel: Subpixel::Unknown,
            make: "Vergence".into(),
            model: label,
            serial_number: String::new(),
        },
    );
    let global = output.create_global::<Server>(&dh);
    output.user_data().insert_if_missing(|| crate::memory::MonitorId(id.clone()));
    output.set_preferred(wl_mode);
    output.change_current_state(Some(wl_mode), Some(Transform::Normal), Some(Scale::Fractional(scale)), None);
    let tex = b
        .renderer
        .create_buffer(Fourcc::Abgr8888, (px.0 as i32, px.1 as i32).into())
        .map_err(|e| format!("{name}: no texture to draw it in: {e}"))?;
    // From the output, so a scale changed later (vctl scale, the settings app) is followed.
    let damage = smithay::backend::renderer::damage::OutputDamageTracker::from_output(&output);
    let interval = Duration::from_micros(1_000_000_000 / refresh_mhz as u64);
    let modes = vec![vergence_protocol::bus::ModeInfo { width: px.0, height: px.1, refresh_mhz, preferred: true }];
    b.surfaces.insert(
        (MEMORY, crtc),
        Surface {
            full_due: false,
            output,
            present: Present::Memory(MemoryScreen { tex, damage, interval }),
            connector: name.clone(),
            last: std::time::Instant::now(),
            scale,
            id,
            px,
            mm,
            edid: identity,
            global,
            relay: None,
            modes,
            mode: 0,
            since: CONNECTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vrr_capable: false,
            vrr: crate::displays::Vrr::Off,
            vrr_on: None,
            colors: Default::default(),
            idle: false,
            renders: 0,
            times: FrameTimes::default(),
            by_watchdog: false,
            refusals: Refusals::default(),
            unannounced_logged: None,
        },
    );
    let anchors = state.window_anchors();
    setup_changed(state, anchors);
    state.bus_outputs_changed();
    render(state, (MEMORY, crtc));
    Ok(name)
}

/// A screen in memory given a new size, as a monitor's mode changed (a
/// session with no monitors following its viewer's window, remote milestone
/// 1, step 6): its scale kept, windows laid out again.
pub fn resize_memory_screen(state: &mut Server, name: &str, px: (u32, u32)) -> Result<(), String> {
    use smithay::backend::renderer::Offscreen;
    if !(1..=8192).contains(&px.0) || !(1..=8192).contains(&px.1) {
        return Err("a screen from 1x1 to 8192x8192 pixels".into());
    }
    let anchors = state.window_anchors();
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let Some((key, s)) = b.surfaces.iter_mut().find(|(k, s)| k.0 == MEMORY && s.connector == name) else {
        return Err(format!("no screen {name} in memory"));
    };
    let key = *key;
    if s.px == px {
        return Ok(());
    }
    let Present::Memory(m) = &mut s.present else { return Err(format!("{name} is not in memory")) };
    let refresh = (1_000_000_000 / m.interval.as_micros().max(1)) as i32;
    let tex = b
        .renderer
        .create_buffer(Fourcc::Abgr8888, (px.0 as i32, px.1 as i32).into())
        .map_err(|e| format!("{name}: no texture to draw it in: {e}"))?;
    let wl_mode = WlMode { size: (px.0 as i32, px.1 as i32).into(), refresh };
    s.output.set_preferred(wl_mode);
    s.output.change_current_state(Some(wl_mode), None, None, None);
    m.tex = tex;
    m.damage = smithay::backend::renderer::damage::OutputDamageTracker::from_output(&s.output);
    tracing::info!("{name}: now {}x{} (was {}x{})", px.0, px.1, s.px.0, s.px.1);
    s.px = px;
    s.modes = vec![vergence_protocol::bus::ModeInfo {
        width: px.0,
        height: px.1,
        refresh_mhz: refresh as u32,
        preferred: true,
    }];
    s.mode = 0;
    setup_changed(state, anchors);
    state.bus_outputs_changed();
    render(state, key);
    Ok(())
}

/// A screen in memory of `px` pixels at `scale` from now on.
pub fn memory_screen_as(state: &mut Server, name: &str, px: (u32, u32), scale: f64) -> Result<(), String> {
    // As at its start (run_headless): its scale is given, not worked out.
    if state.scale_test.insert(name.to_string(), scale) != Some(scale) {
        displays_changed(state);
    }
    resize_memory_screen(state, name, px)
}

/// Take a screen in memory away, as a monitor unplugged.
pub fn remove_memory_screen(state: &mut Server, name: &str) -> Result<(), String> {
    let key = state
        .backend
        .as_ref()
        .and_then(|b| b.surfaces.iter().find(|(k, s)| k.0 == MEMORY && s.connector == name).map(|(k, _)| *k))
        .ok_or_else(|| format!("no screen {name} in memory"))?;
    let anchors = state.window_anchors();
    disconnect(state, key);
    state.scale_notes.remove(name);
    state.scale_test.remove(name);
    setup_changed(state, anchors);
    Ok(())
}

/// The screens in memory, by name.
pub fn memory_screens(state: &Server) -> Vec<String> {
    let mut v: Vec<String> = state
        .backend
        .as_ref()
        .map(|b| b.surfaces.iter().filter(|(k, _)| k.0 == MEMORY).map(|(_, s)| s.connector.clone()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// A texture's pixels, RGBA.
fn read_texture(
    renderer: &mut GlesRenderer,
    tex: &mut smithay::backend::renderer::gles::GlesTexture,
    size: smithay::utils::Size<i32, smithay::utils::Physical>,
) -> Result<Vec<u8>, String> {
    use smithay::backend::renderer::{Bind, ExportMem};
    let buf = smithay::utils::Size::<i32, smithay::utils::Buffer>::from((size.w, size.h));
    let fb = renderer.bind(tex).map_err(|e| e.to_string())?;
    let mapping = renderer
        .copy_framebuffer(&fb, smithay::utils::Rectangle::from_size(buf), Fourcc::Abgr8888)
        .map_err(|e| e.to_string())?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

fn capture(
    renderer: &mut GlesRenderer,
    elements: &[OutputElements],
    size: smithay::utils::Size<i32, smithay::utils::Physical>,
    scale: f64,
    clear: [f32; 4],
) -> Result<Vec<u8>, String> {
    use smithay::backend::renderer::{Bind, ExportMem, Offscreen, damage::OutputDamageTracker, gles::GlesTexture};
    let buf = smithay::utils::Size::<i32, smithay::utils::Buffer>::from((size.w, size.h));
    let mut tex: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buf).map_err(|e| e.to_string())?;
    let mut fb = renderer.bind(&mut tex).map_err(|e| e.to_string())?;
    let mut damage = OutputDamageTracker::new(size, scale, Transform::Normal);
    damage.render_output(renderer, &mut fb, 0, elements, clear).map_err(|e| format!("{e:?}"))?;
    let mapping = renderer
        .copy_framebuffer(&fb, smithay::utils::Rectangle::from_size(buf), Fourcc::Abgr8888)
        .map_err(|e| e.to_string())?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

fn to_output(e: crate::zoom::Inner) -> OutputElements {
    match e {
        crate::zoom::Inner::Scene(e) => OutputElements::Scene(e),
        crate::zoom::Inner::PointerTheme(e) => OutputElements::PointerTheme(e),
        crate::zoom::Inner::PointerSurface(e) => OutputElements::PointerSurface(e),
    }
}

/// A screen as it shows (unmagnified), the pointer at `pointer_at` (far
/// away to leave it out): its size in pixels, its scale, its pixels.
fn screen_pixels(
    state: &mut Server,
    renderer: &mut GlesRenderer,
    output: &Output,
    pointer_at: Point<f64, Logical>,
) -> Result<(usize, usize, f64, Vec<u8>), String> {
    let geo = state.space.output_geometry(output).ok_or("a screen without a place")?;
    let scale = output.current_scale().fractional_scale();
    let size = output.current_mode().map(|m| m.size).ok_or("a screen without a mode")?;
    // Behind Vergence Remote's curtain a screenshot is the remote person's
    // (theirs are the only hands on the session): the session, as their view
    // draws it, not the desk's lock.
    state.remote.drawing = state.lock.curtain;
    let elements: Vec<OutputElements> =
        screen_elements(state, renderer, output, geo, scale, pointer_at).into_iter().map(to_output).collect();
    state.remote.drawing = false;
    let clear = state.background_color(&output.name());
    let rgba = capture(renderer, &elements, size, scale, clear)?;
    Ok((size.w as usize, size.h as usize, scale, rgba))
}

/// A picture's width and height in pixels and its RGBA pixels.
type Pixels = (usize, usize, Vec<u8>);

/// Screenshots asked for (capture.rs), taken from what the screens show now.
fn run_captures(state: &mut Server, renderer: &mut GlesRenderer, pointer_at: Point<f64, Logical>) {
    use crate::capture::{Taken, What};
    if state.capture_pending.is_empty() {
        return;
    }
    let asked = std::mem::take(&mut state.capture_pending);
    state.capturing = true;
    let _masking = crate::native::Masking::when(true);
    let outputs: Vec<Output> = state.space.outputs().cloned().collect();
    let geo_of = |state: &Server, o: &Output| state.space.output_geometry(o).unwrap_or_default();
    for (req, paths) in asked {
        let p_at = if req.pointer { pointer_at } else { Point::from((-1.0e9, -1.0e9)) };
        let mut taken: Vec<Result<Pixels, String>> = Vec::new();
        match &req.what {
            What::Screen(name) => {
                let o = match name {
                    Some(n) => outputs.iter().find(|o| o.name() == *n),
                    None => outputs.iter().find(|o| geo_of(state, o).to_f64().contains(pointer_at)).or(outputs.first()),
                };
                taken.push(match o {
                    Some(o) => screen_pixels(state, renderer, o, p_at).map(|(w, h, _, px)| (w, h, px)),
                    None => Err("no such screen".into()),
                });
            }
            What::Screens => {
                for o in &outputs {
                    taken.push(screen_pixels(state, renderer, o, p_at).map(|(w, h, _, px)| (w, h, px)));
                }
            }
            What::Area(r) => {
                // Each screen's part as it shows, at the densest scale touched.
                let touched: Vec<&Output> = outputs.iter().filter(|o| geo_of(state, o).overlaps(*r)).collect();
                let d = touched.iter().map(|o| o.current_scale().fractional_scale()).fold(0.0f64, f64::max);
                if touched.is_empty() || r.size.w <= 0 || r.size.h <= 0 {
                    taken.push(Err("the area is on no screen".into()));
                } else {
                    let (cw, ch) = ((r.size.w as f64 * d).round() as usize, (r.size.h as f64 * d).round() as usize);
                    let mut canvas = vec![0u8; cw * ch * 4];
                    let mut failed = None;
                    for o in touched {
                        let geo = geo_of(state, o);
                        let Some(inter) = geo.intersection(*r) else { continue };
                        match screen_pixels(state, renderer, o, p_at) {
                            Ok((sw, sh, s, px)) => {
                                let x0 = (((inter.loc.x - geo.loc.x) as f64) * s).round() as usize;
                                let y0 = (((inter.loc.y - geo.loc.y) as f64) * s).round() as usize;
                                let w = ((inter.size.w as f64 * s).round() as usize).min(sw.saturating_sub(x0));
                                let h = ((inter.size.h as f64 * s).round() as usize).min(sh.saturating_sub(y0));
                                let mut part = Vec::with_capacity(w * h * 4);
                                for y in y0..y0 + h {
                                    part.extend_from_slice(&px[(y * sw + x0) * 4..(y * sw + x0 + w) * 4]);
                                }
                                let at = ((inter.loc.x - r.loc.x) as f64 * d).round() as i64;
                                let bt = ((inter.loc.y - r.loc.y) as f64 * d).round() as i64;
                                crate::capture::paste(&mut canvas, cw, ch, &part, w, h, at, bt, d / s);
                            }
                            Err(e) => failed = Some(e),
                        }
                    }
                    taken.push(match failed {
                        Some(e) => Err(e),
                        None => Ok((cw, ch, canvas)),
                    });
                }
            }
            What::Window(w) => taken.push(window_pixels(state, renderer, &outputs, w, req.shadow)),
        }
        // For a program that asked through the portal (portal_shot.rs).
        if let crate::capture::Dest::Portal(a) = &req.dest {
            let first = match taken.into_iter().next() {
                Some(Ok(p)) => Some(p),
                Some(Err(e)) => {
                    tracing::warn!("portal: the capture for {} failed: {e}", a.name);
                    None
                }
                None => None,
            };
            state.portal_shot_done(a, first);
            continue;
        }
        if matches!(req.dest, crate::capture::Dest::Clipboard) {
            match taken.into_iter().next() {
                // Made PNG on a thread, put on the clipboard on the main loop.
                Some(Ok((w, h, rgba))) => {
                    let (tx, rx) = smithay::reexports::calloop::channel::channel::<(Vec<u8>, Pixels, f64)>();
                    let _ = state.loop_handle.insert_marked(rx, |ev, _, st| {
                        if let smithay::reexports::calloop::channel::Event::Msg((png, (tw, th, thumb), s)) = ev {
                            tracing::info!("screenshot: to the clipboard ({} KB)", png.len() >> 10);
                            st.server_copy_picture(png);
                            st.shot_show(None, tw, th, thumb, s);
                        }
                    });
                    let s = state.shot_screen().map_or(1.0, |(_, s)| s);
                    std::thread::spawn(move || match crate::capture::png_bytes(w as u32, h as u32, &rgba) {
                        Ok(png) => {
                            let thumb = crate::capture::thumb_pixels(w, h, &rgba, s);
                            let _ = tx.send((png, thumb, s));
                        }
                        Err(e) => tracing::warn!("screenshot to the clipboard: {e}"),
                    });
                }
                Some(Err(e)) => tracing::warn!("screenshot to the clipboard: {e}"),
                None => {}
            }
            continue;
        }
        // The first file's thumbnail floats once it is written (vctl's own
        // files, --to, have none).
        let s = state.shot_screen().map_or(1.0, |(_, s)| s);
        let thumbs = matches!(req.dest, crate::capture::Dest::Folder);
        for (i, (t, path)) in taken.into_iter().zip(paths).enumerate() {
            match t {
                Ok((w, h, rgba)) => {
                    let thumb = (thumbs && i == 0).then(|| crate::capture::thumb_pixels(w, h, &rgba, s));
                    let (tx, rx) = smithay::reexports::calloop::channel::channel::<(std::path::PathBuf, Pixels)>();
                    let _ = state.loop_handle.insert_marked(rx, move |ev, _, st| {
                        if let smithay::reexports::calloop::channel::Event::Msg((p, (tw, th, px))) = ev {
                            st.shot_show(Some(p), tw, th, px, s);
                        }
                    });
                    crate::capture::save(Taken { w: w as u32, h: h as u32, rgba, path }, move |r| match r {
                        Ok(p) => {
                            tracing::info!("screenshot: {}", p.display());
                            if let Some(t) = thumb {
                                let _ = tx.send((p, t));
                            }
                        }
                        Err(e) => tracing::warn!("screenshot not saved: {e}"),
                    })
                }
                Err(e) => tracing::warn!("screenshot {}: {e}", path.display()),
            }
        }
    }
    state.capturing = false;
}

/// A window alone (its bar, border, corners and content) on a clear
/// ground, at the densest scale of the screens it is on; a soft shadow
/// around it if asked.
fn window_pixels(
    state: &mut Server,
    renderer: &mut GlesRenderer,
    outputs: &[Output],
    w: &crate::win::Win,
    shadow: bool,
) -> Result<Pixels, String> {
    use crate::{decor::SceneElement, overview::WinParts};
    use smithay::backend::renderer::element::{
        Element,
        utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
    };
    let wgeo = state.space.element_geometry(w).ok_or("the window is not on a screen")?;
    let on: Vec<(&Output, i32)> = outputs
        .iter()
        .filter_map(|o| {
            state.space.output_geometry(o).and_then(|g| g.intersection(wgeo)).map(|i| (o, i.size.w * i.size.h))
        })
        .collect();
    let main = on.iter().max_by_key(|(_, a)| *a).map(|(o, _)| (*o).clone()).ok_or("the window is on no screen")?;
    let d = on.iter().map(|(o, _)| o.current_scale().fractional_scale()).fold(1.0f64, f64::max);
    state.capture_only = Some(w.clone());
    let els = state.scene(renderer, &main, d);
    state.capture_only = None;
    let k = smithay::utils::Scale::from(d);
    let bx = els
        .iter()
        .map(|e| e.geometry(k))
        .reduce(|a, b| a.merge(b))
        .filter(|b| b.size.w > 0 && b.size.h > 0)
        .ok_or("the window has nothing drawn")?;
    let placed: Vec<OutputElements> = els
        .into_iter()
        .filter_map(|e| {
            let part = match e {
                SceneElement::Surface(x) => WinParts::Surface(x),
                SceneElement::Solid(x) => WinParts::Solid(x),
                SceneElement::Memory(x) => WinParts::Memory(x),
                SceneElement::Texture(x) => WinParts::Texture(x),
                SceneElement::Shaded(x) => WinParts::Shaded(x),
                SceneElement::Backdrop(x) => WinParts::Backdrop(x),
                _ => return None,
            };
            Some(OutputElements::Scene(SceneElement::Placed(RelocateRenderElement::from_element(
                RescaleRenderElement::from_element(part, bx.loc, 1.0),
                Point::from((0, 0)) - bx.loc,
                Relocate::Relative,
            ))))
        })
        .collect();
    let rgba = capture(renderer, &placed, bx.size, d, [0.0, 0.0, 0.0, 0.0])?;
    let (cw, ch) = (bx.size.w as usize, bx.size.h as usize);
    Ok(if shadow { crate::capture::with_shadow(cw, ch, &rgba, (24.0 * d).round() as usize) } else { (cw, ch, rgba) })
}

/// Energy (energy.rs): every monitor off. The CRTC is disabled (DPMS off) and its
/// planes cleared; the monitor shows nothing and the GPU idles until screens_on.
pub fn screens_off(state: &mut Server) {
    state.meter.screens_off();
    let Some(b) = state.backend.as_mut() else { return };
    for s in b.surfaces.values_mut() {
        let name = s.connector.clone();
        if let Some(out) = s.drm()
            && let Err(e) = out.with_compositor(|c| c.clear())
        {
            tracing::warn!("{name}: cannot turn off: {e:?}");
        }
    }
}

/// Energy (energy.rs): every monitor back on, each with a full frame (the first
/// queued frame after a clear enables the CRTC again).
pub fn screens_on(state: &mut Server) {
    state.meter.screens_on();
    // The other GPUs' connectors, probed again: with the screens off such a GPU
    // has nothing to do and sleeps, and a sleeping GPU sees no cable come or go
    // (an NVIDIA card kept a monitor "connected" after it was unplugged with
    // the screens off). A forced probe wakes it, which takes
    // about half a second (the server stalled 0.45 s doing it here), so a thread
    // probes and the main loop scans once the card is awake.
    if let Some(b) = state.backend.as_ref() {
        for gpu in 1..b.devices.len() {
            probe_gpu(b, gpu);
        }
    }
    let waiting = state.backend.as_mut().map(|b| std::mem::take(&mut b.waiting)).unwrap_or_default();
    if !waiting.is_empty() {
        let anchors = state.window_anchors();
        let mut changed = false;
        for (gpu, handle, crtc) in waiting {
            let up = state.backend.as_ref().is_some_and(|b| b.surfaces.contains_key(&(gpu, crtc)));
            if !up {
                changed |= connect_if_there(state, gpu, handle, crtc);
            }
        }
        if changed {
            setup_changed(state, anchors);
        }
    }
    let crtcs: Vec<Key> = state
        .backend
        .as_mut()
        .map(|b| {
            b.reset_buffers();
            b.surfaces.keys().copied().collect()
        })
        .unwrap_or_default();
    for c in crtcs {
        render(state, c);
    }
}

impl Backend {
    /// A screen's colors corrected or not, from now on (color.rs).
    pub fn correct(&mut self, screen: &str, on: bool, filled: bool, measuring: bool) -> Result<(), String> {
        let found = self.surfaces.iter_mut().find(|(_, s)| s.connector == screen);
        let (key, s) = found.ok_or("there is no such screen")?;
        if key.0 == MEMORY {
            return Err("it is a screen in memory: there is nothing to correct".into());
        }
        if self.paused {
            return Err("another console has the screens".into());
        }
        s.colors.ask(&s.id, on, filled)?;
        s.colors.follow(self.devices[key.0].manager.device(), key.1, measuring, screen);
        if s.colors.refused() { Err("this screen's graphics chip cannot correct its colors".into()) } else { Ok(()) }
    }

    /// A screen's modes and the index of the one running (u32::MAX: unknown).
    /// The screen can change its refresh to meet the frames (bus `OutputInfo::vrr`).
    pub fn vrr_capable(&self, connector: &str) -> bool {
        self.surfaces.values().any(|s| s.connector == connector && s.vrr_capable)
    }

    pub fn modes_of(&self, connector: &str) -> (Vec<vergence_protocol::bus::ModeInfo>, u32) {
        self.surfaces
            .values()
            .find(|s| s.connector == connector)
            .map_or((Vec::new(), u32::MAX), |s| (s.modes.clone(), s.mode))
    }

    /// The device path of the GPU that shows (or, `drawn`, draws) a screen.
    pub fn gpu_path(&self, connector: &str, drawn: bool) -> Option<String> {
        let (key, _) = self.surfaces.iter().find(|(_, s)| s.connector == connector)?;
        let gpu = if drawn { 0 } else { key.0 };
        self.devices.get(gpu).map(|d| d.path.clone())
    }

    /// Draw every monitor in full on its next frame (wallpaper or settings changed).
    pub fn redraw_all(&mut self) {
        for s in self.surfaces.values_mut() {
            s.redraw_in_full();
        }
    }

    /// The session locks: a screen whose frames were refused, and which waits
    /// for its next try, is drawn as soon as an idle one (wake_idle), so what
    /// it shows of the session goes. A screen in memory is drawn in full: one
    /// that was only viewed since the last lock may still hold that lock's
    /// picture, and no change would be no frame, which the lock waits for.
    pub fn lock_begins(&mut self) {
        let now = std::time::Instant::now();
        for s in self.surfaces.values_mut() {
            s.idle |= s.refusals.holds(now);
            s.refusals.at_once();
            if let Present::Memory(m) = &mut s.present {
                m.damage = smithay::backend::renderer::damage::OutputDamageTracker::from_output(&s.output);
            }
        }
    }

    /// Every monitor's scan-out buffers let go (Surface::reset_buffers).
    fn reset_buffers(&mut self) {
        for s in self.surfaces.values_mut() {
            s.reset_buffers();
            s.refusals.at_once();
        }
    }

    /// Can the renderer use this app buffer? (linux-dmabuf import check)
    pub fn import_dmabuf(&mut self, dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf) -> bool {
        self.renderer.import_dmabuf(dmabuf, None).is_ok()
    }
}

impl Server {
    fn shm_formats_from(&mut self, renderer: &GlesRenderer) {
        self.shm_state.update_formats(renderer.shm_formats());
        let _ = renderer.dmabuf_formats();
    }
}

#[allow(dead_code)]
fn _unused(_: &Path) {}

// ---------------------------------------------------------------------------
// Remote views (remote milestone 1, step 1, "Frames,
// not display lists"). A remote view is a screen drawn again at a viewer's size
// and scale, each time the screen itself is drawn: its elements built afresh at
// the viewer's scale (so text is rendered at the viewer's resolution, and native
// windows are drawn again from their scenes at it, as for a window across two
// screens), into a texture of the view's own, with a damage tracker of its own.
// What changed is kept until the front end pulls it (the pull is the flow
// control: a slow viewer gets fewer, larger updates, never a queue). A view is
// no output: no wl_output, no place in the layout, never in window memory.

/// The most changed rectangles kept before they become one (the whole view).
const REMOTE_RECTS: usize = 64;

struct RemoteView {
    id: u32,
    /// Who is viewing, as the Dockworker's tile names them ("laptop"), and since when.
    who: String,
    since: std::time::Instant,
    /// The screen it shows (its connector name).
    source: String,
    /// The viewer's size in pixels: the view fits the screen into it.
    want: (u32, u32),
    /// The scale it is drawn at, and its size in pixels (the screen's
    /// logical size times the scale); the texture is made at the first frame
    /// and again when either changes.
    scale: f64,
    px: smithay::utils::Size<i32, smithay::utils::Physical>,
    tex: Option<smithay::backend::renderer::gles::GlesTexture>,
    damage: Option<smithay::backend::renderer::damage::OutputDamageTracker>,
    /// Changed since the last pull; `whole` when everything is to be sent.
    pending: Vec<Rectangle<i32, smithay::utils::Physical>>,
    whole: bool,
    frames: u64,
    /// Its viewer can take no frame now (remote_hold), so it is not drawn;
    /// `stale`: it would have been since; and when it last was.
    hold: bool,
    stale: bool,
    drawn: Option<std::time::Instant>,
    /// Never drawn larger than its screen: the viewer enlarges it.
    no_larger: bool,
    /// What the viewer has (RGBA, the view's size): a pull sends only what
    /// differs from it, so damage that changed no pixel (the dock's tiles
    /// redrawn every frame) costs nothing on the network.
    sent: Vec<u8>,
    /// A screen recording's view (recording.rs), not a viewer's: at the
    /// screen's own pixels, the password prompt left out, never drawn while
    /// locked, and none of Remote's (its count, tile and End skip it).
    record: bool,
    /// The pointer left out of it (a recording's choice; viewers' views
    /// draw it).
    no_pointer: bool,
    /// Its viewer's own pointer shows the shape (remote_own_pointer): this one
    /// is left out while it is where that viewer last put it (`put`), and
    /// drawn once something else moves it.
    own_pointer: bool,
    put: Option<Point<f64, Logical>>,
    /// Whether its screen is there, and how long it has not been; `gone`: it
    /// was unplugged, and what shows it ends.
    away: Away,
    gone: bool,
    /// The screen's pixels when it began.
    screen_px: (u32, u32),
    /// A recording's readbacks issued and not yet taken (record_issue,
    /// record_take): the GPU copies into memory of its own while the next
    /// frames draw, and nothing waits for it.
    reads: Vec<(
        Rectangle<i32, smithay::utils::Physical>,
        smithay::backend::renderer::gles::GlesMapping,
        std::time::Instant,
    )>,
    /// A recording's ring (record_ring): buffers in graphics memory the
    /// helper's encoder reads itself; the view is copied into one on the
    /// GPU instead of read back. Empty: read back (shared memory).
    ring: Vec<smithay::backend::allocator::dmabuf::Dmabuf>,
}

/// How long a screen is gone, without a break, before what shows it (a remote
/// view, a recording, a share) ends: a link that bounces or a monitor slow to
/// wake is back well within it.
const UNPLUGGED_AFTER: Duration = Duration::from_secs(10);

/// Whether a view's screen is there, and what came of it when it was not.
struct Away {
    /// Gone since, while that is counted.
    since: Option<std::time::Instant>,
    /// It was not there at the last look.
    missed: bool,
    /// Its pixels when last there; `other`: it came back with others.
    px: (u32, u32),
    other: bool,
}

#[derive(Debug, PartialEq)]
enum Look {
    Here,
    /// Gone, and the wait for it begins with this look.
    WaitBegins,
    Waiting,
    Unplugged,
}

impl Away {
    fn new(px: (u32, u32)) -> Away {
        Away { since: None, missed: false, px, other: false }
    }

    /// A look at the screen: its pixels if it is `there`. While the screens are off, or
    /// the seat is another console's (`dark`), gone is not unplugged: some
    /// monitors drop their link in standby, and one that comes back is set up
    /// only when the screens come on. The wait begins afresh after.
    fn look(&mut self, there: Option<(u32, u32)>, dark: bool, now: std::time::Instant) -> Look {
        if let Some(px) = there {
            self.other |= self.missed && px != self.px;
            (self.since, self.missed, self.px) = (None, false, px);
            return Look::Here;
        }
        self.missed = true;
        if dark {
            self.since = None;
            return Look::Waiting;
        }
        match self.since {
            None => {
                self.since = Some(now);
                Look::WaitBegins
            }
            Some(since) if now.saturating_duration_since(since) >= UNPLUGGED_AFTER => Look::Unplugged,
            Some(_) => Look::Waiting,
        }
    }
}

static REMOTE_IDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// The scale that fits a screen of logical size `geo` into `want` pixels.
fn remote_fit(geo: smithay::utils::Size<i32, Logical>, want: (u32, u32)) -> f64 {
    let (gw, gh) = (geo.w.max(1) as f64, geo.h.max(1) as f64);
    (want.0 as f64 / gw).min(want.1 as f64 / gh).clamp(0.25, 8.0)
}

/// The views of the screen `connector` drawn again, each at its scale;
/// whether anything in any of them changed. One whose viewer can take no
/// frame yet is left as it is (`Held`, for a while: a link that stands still
/// is not waited for at every frame), and drawn when it can (remote_hold).
#[allow(clippy::too_many_arguments)]
fn remote_frames(
    state: &mut Server,
    renderer: &mut GlesRenderer,
    remotes: &mut [RemoteView],
    output: &Output,
    connector: &str,
    geo: Rectangle<i32, Logical>,
    pointer_at: Point<f64, Logical>,
    clear: [f32; 4],
) -> Relayed {
    use smithay::backend::renderer::{Bind, Offscreen};
    let mut did = Relayed::Nothing;
    // A recording takes nothing of the lock (it stops when the screen locks).
    let locked = state.session_locked() || crate::greeter();
    for r in remotes.iter_mut().filter(|r| r.source == connector && !(r.record && locked)) {
        if r.hold {
            r.stale = true;
            if matches!(did, Relayed::Nothing) && r.drawn.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                did = Relayed::Held;
            }
            continue;
        }
        r.stale = false;
        r.drawn = Some(std::time::Instant::now());
        let mut scale = remote_fit(geo.size, r.want);
        if r.no_larger {
            scale = scale.min(output.current_scale().fractional_scale());
        }
        let px = smithay::utils::Size::<i32, smithay::utils::Physical>::from((
            (geo.size.w as f64 * scale).round() as i32,
            (geo.size.h as f64 * scale).round() as i32,
        ));
        if r.tex.is_none() || px != r.px || (scale - r.scale).abs() > 1e-9 {
            let buf = smithay::utils::Size::<i32, smithay::utils::Buffer>::from((px.w, px.h));
            match renderer.create_buffer(Fourcc::Abgr8888, buf) {
                Ok(t) => r.tex = Some(t),
                Err(e) => {
                    tracing::warn!("remote view {}: no texture: {e}", r.id);
                    continue;
                }
            }
            r.damage = Some(smithay::backend::renderer::damage::OutputDamageTracker::new(px, scale, Transform::Normal));
            r.scale = scale;
            r.px = px;
            r.whole = true;
            r.pending.clear();
            r.sent = Vec::new();
        }
        // Behind the curtain a remote view draws the session (decor.rs); a
        // recording leaves the password prompt out, as a screenshot does.
        state.remote.drawing = !r.record;
        let was_capturing = state.capturing;
        state.capturing = was_capturing || r.record;
        let masking = crate::native::Masking::when(r.record || crate::native::veiled());
        // Far away: no pointer drawn (as a screenshot leaves it out).
        // One that is a program's own picture is drawn: it has no shape to tell.
        let named = matches!(state.pointer_image.status, smithay::input::pointer::CursorImageStatus::Named(_));
        let there = r.put.is_some_and(|p| (p.x - pointer_at.x).abs() < 1.0 && (p.y - pointer_at.y).abs() < 1.0);
        let left_out = r.no_pointer || (r.own_pointer && named && there);
        let p_at = if left_out { Point::from((-1.0e9, -1.0e9)) } else { pointer_at };
        let elements: Vec<OutputElements> =
            screen_elements(state, renderer, output, geo, scale, p_at).into_iter().map(to_output).collect();
        drop(masking);
        state.remote.drawing = false;
        state.capturing = was_capturing;
        let (Some(tex), Some(damage)) = (r.tex.as_mut(), r.damage.as_mut()) else { continue };
        let mut fb = match renderer.bind(tex) {
            Ok(fb) => fb,
            Err(e) => {
                tracing::warn!("remote view {}: {e}", r.id);
                continue;
            }
        };
        match damage.render_output(renderer, &mut fb, 1, &elements, clear) {
            Ok(res) => {
                if let Some(d) = res.damage
                    && !d.is_empty()
                {
                    r.frames += 1;
                    did = Relayed::Shown;
                    if !r.whole {
                        for rect in d.iter() {
                            remote_add(&mut r.pending, *rect);
                        }
                        let area: i64 = r.pending.iter().map(|p| p.size.w as i64 * p.size.h as i64).sum();
                        if r.pending.len() > REMOTE_RECTS || area * 2 > r.px.w as i64 * r.px.h as i64 {
                            r.whole = true;
                            r.pending.clear();
                        }
                    }
                }
            }
            Err(e) => tracing::warn!("remote view {}: {e:?}", r.id),
        }
    }
    did
}

/// A changed rectangle added to those kept: nothing if one already covers
/// it; joined with any it overlaps (again, until none overlap), so a region
/// that changes every frame stays one rectangle, not one a frame.
fn remote_add(
    pending: &mut Vec<Rectangle<i32, smithay::utils::Physical>>,
    rect: Rectangle<i32, smithay::utils::Physical>,
) {
    if rect.size.w <= 0 || rect.size.h <= 0 || pending.iter().any(|p| p.contains_rect(rect)) {
        return;
    }
    let mut rect = rect;
    loop {
        let before = pending.len();
        pending.retain(|p| {
            if p.overlaps(rect) || rect.contains_rect(*p) {
                rect = rect.merge(*p);
                false
            } else {
                true
            }
        });
        if pending.len() == before {
            break;
        }
    }
    pending.push(rect);
}

/// The part of `rect` (its pixels `px`) that differs from what was sent,
/// trimmed to the rows and columns that changed, and `sent` brought up to
/// date; None when nothing in it changed.
fn remote_changed(
    sent: &mut [u8],
    stride: usize,
    rect: Rectangle<i32, smithay::utils::Physical>,
    px: &[u8],
) -> Option<RemoteRect> {
    let (x0, y0, w, h) = (rect.loc.x as usize, rect.loc.y as usize, rect.size.w as usize, rect.size.h as usize);
    let row_of = |y: usize| -> std::ops::Range<usize> {
        let at = (y0 + y) * stride + x0 * 4;
        at..at + w * 4
    };
    // The rows that changed, then the columns within them.
    let changed_row = |y: usize| sent[row_of(y)] != px[y * w * 4..(y + 1) * w * 4];
    let top = (0..h).find(|&y| changed_row(y))?;
    let bottom = (0..h).rev().find(|&y| changed_row(y)).unwrap_or(top);
    let mut left = w;
    let mut right = 0;
    for y in top..=bottom {
        let old = &sent[row_of(y)];
        let new = &px[y * w * 4..(y + 1) * w * 4];
        if let Some(l) = (0..w).find(|&x| old[x * 4..x * 4 + 4] != new[x * 4..x * 4 + 4]) {
            left = left.min(l);
            let r = (0..w).rev().find(|&x| old[x * 4..x * 4 + 4] != new[x * 4..x * 4 + 4]).unwrap_or(l);
            right = right.max(r);
        }
    }
    let (cw, ch) = (right + 1 - left, bottom + 1 - top);
    let mut part = Vec::with_capacity(cw * ch * 4);
    for y in top..=bottom {
        let src = &px[y * w * 4 + left * 4..y * w * 4 + (right + 1) * 4];
        part.extend_from_slice(src);
        let at = (y0 + y) * stride + (x0 + left) * 4;
        sent[at..at + cw * 4].copy_from_slice(src);
    }
    Some(((x0 + left) as u32, (y0 + top) as u32, cw as u32, ch as u32, part))
}

/// What a pull hands the front end: the view's size, and each changed
/// rectangle (x, y, width, height in the view's pixels) with its RGBA pixels.
pub struct RemoteFrame {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub rects: Vec<RemoteRect>,
}

/// A changed rectangle: x, y, width, height in the view's pixels, and its RGBA pixels.
pub type RemoteRect = (u32, u32, u32, u32, Vec<u8>);

/// A remote view of the screen `source` for a viewer of `want` pixels, for
/// `who` (named on the Dockworker's tile), drawn at most at the screen's own
/// size if `no_larger`; its id.
pub fn remote_start(
    state: &mut Server,
    source: &str,
    want: (u32, u32),
    who: &str,
    no_larger: bool,
) -> Result<u32, String> {
    // A whole picture must fit one message uncompressed on the local leg
    // (vergence-remote's protocol caps messages at 128 MiB): 25 megapixels,
    // a 6K screen; larger viewers get a view that fits.
    if !(16..=16384).contains(&want.0) || !(16..=16384).contains(&want.1) {
        return Err("a viewer from 16x16 to 16384x16384 pixels".into());
    }
    let want = if want.0 as u64 * want.1 as u64 > 25_000_000 {
        let k = (25_000_000.0 / (want.0 as f64 * want.1 as f64)).sqrt();
        ((want.0 as f64 * k) as u32, (want.1 as f64 * k) as u32)
    } else {
        want
    };
    if state.backend.as_ref().is_some_and(|b| b.surfaces.values().any(|s| s.connector == source)) {
        state.private_put_away();
    }
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let Some((key, s)) = b.surfaces.iter().find(|(_, s)| s.connector == source) else {
        return Err(format!("no screen named {source}"));
    };
    let (key, screen_px) = (*key, s.px);
    let id = REMOTE_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let who: String = who.chars().filter(|c| !c.is_control()).take(40).collect();
    let who = if who.trim().is_empty() { "A remote viewer".to_string() } else { who.trim().to_string() };
    b.remotes.push(RemoteView {
        id,
        who,
        since: std::time::Instant::now(),
        source: source.to_string(),
        want,
        scale: 0.0,
        px: (0, 0).into(),
        tex: None,
        damage: None,
        pending: Vec::new(),
        whole: true,
        frames: 0,
        hold: false,
        stale: false,
        drawn: None,
        no_larger,
        sent: Vec::new(),
        record: false,
        no_pointer: false,
        own_pointer: false,
        put: None,
        away: Away::new(screen_px),
        gone: false,
        screen_px,
        reads: Vec::new(),
        ring: Vec::new(),
    });
    tracing::info!("remote view {id}: {source} for a viewer of {}x{}", want.0, want.1);
    let first = b.remotes.len() == 1;
    remote_tile(state);
    render(state, key);
    if first {
        remote_clock(state);
    }
    Ok(id)
}

/// A recording's view of the screen `source` at its own pixels (recording.rs);
/// its id and its size in pixels.
pub fn record_view_start(
    state: &mut Server,
    source: &str,
    pointer: bool,
    whole: bool,
) -> Result<(u32, (u32, u32)), String> {
    let Some(output) = state.space.outputs().find(|o| o.name() == source).cloned() else {
        return Err(format!("no screen named {source}"));
    };
    let geo = state.space.output_geometry(&output).ok_or("the screen has no place")?;
    let scale = output.current_scale().fractional_scale();
    let (want, _) = record_px_whole(geo.size, scale, whole);
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let Some((key, s)) = b.surfaces.iter().find(|(_, s)| s.connector == source) else {
        return Err(format!("no screen named {source}"));
    };
    let (key, screen_px) = (*key, s.px);
    let id = REMOTE_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    b.remotes.push(RemoteView {
        id,
        who: "recording".into(),
        since: std::time::Instant::now(),
        source: source.to_string(),
        want,
        scale: 0.0,
        px: (0, 0).into(),
        tex: None,
        damage: None,
        pending: Vec::new(),
        whole: true,
        frames: 0,
        hold: false,
        stale: false,
        drawn: None,
        no_larger: false,
        sent: Vec::new(),
        record: true,
        no_pointer: !pointer,
        own_pointer: false,
        put: None,
        away: Away::new(screen_px),
        gone: false,
        screen_px,
        reads: Vec::new(),
        ring: Vec::new(),
    });
    tracing::info!("recording view {id}: {source} at {}x{}", want.0, want.1);
    let first = b.remotes.len() == 1;
    render(state, key);
    if first {
        remote_clock(state);
    }
    Ok((id, want))
}

/// H.264's largest picture, in 16 x 16 macroblocks (level 5.2: 4096 x
/// 2304). openh264 refuses a larger one, and graphics chips' encoders
/// mostly do too; a 5K screen is larger.
const RECORD_MACROBLOCKS: u64 = 36_864;

/// The size in pixels a recording or a share of a screen (`geo` logical, at
/// `scale`) is drawn at, and the scale that gives it: the screen's own
/// pixels, or fewer, its shape kept, where those pass
/// [`RECORD_MACROBLOCKS`]. The size is the one its view draws (remote_fit,
/// rounded as remote_frames rounds), so a recording never sees it change.
pub fn record_px(geo: smithay::utils::Size<i32, Logical>, scale: f64) -> ((u32, u32), f64) {
    let (gw, gh) = (geo.w.max(1) as f64, geo.h.max(1) as f64);
    let blocks = |(w, h): (u32, u32)| u64::from(w.div_ceil(16)) * u64::from(h.div_ceil(16));
    let mut want = ((gw * scale).round() as u32, (gh * scale).round() as u32);
    loop {
        let fit = remote_fit(geo, want);
        let px = ((gw * fit).round() as u32, (gh * fit).round() as u32);
        if blocks(px) <= RECORD_MACROBLOCKS || px.0 <= 64 || px.1 <= 64 {
            return (px, fit);
        }
        let f = (RECORD_MACROBLOCKS as f64 * 256.0 / (px.0 as f64 * px.1 as f64)).sqrt().min(0.9999);
        want = ((px.0 as f64 * f).floor() as u32, (px.1 as f64 * f).floor() as u32);
    }
}

/// The size a recording draws: the screen's own pixels when `whole` (its
/// encoder takes them: recording.rs asks the helper, `--fit`), else
/// [`record_px`]'s, at most H.264's. Shares keep record_px (PipeWire's
/// readers are H.264 more often than not).
pub fn record_px_whole(geo: smithay::utils::Size<i32, Logical>, scale: f64, whole: bool) -> ((u32, u32), f64) {
    if !whole {
        return record_px(geo, scale);
    }
    let (gw, gh) = (geo.w.max(1) as f64, geo.h.max(1) as f64);
    let fit = remote_fit(geo, ((gw * scale).round() as u32, (gh * scale).round() as u32));
    (((gw * fit).round() as u32, (gh * fit).round() as u32), fit)
}

/// A recorded picture's piece, read back from the GPU and mapped: `rect`
/// in the view's pixels, its bytes XRGB8888 (BGRA in memory) row after
/// row, and when it was drawn. It stays mapped while this lives; dropped
/// (on any thread), the renderer lets it go at its next cleanup.
pub struct RecordRead {
    pub rect: (u32, u32, u32, u32),
    pub at: std::time::Instant,
    ptr: *const u8,
    len: usize,
    _mapping: smithay::backend::renderer::gles::GlesMapping,
}

// SAFETY: the bytes are the mapping's, which this value owns and nothing
// unmaps while it lives (the renderer unmaps a mapping only once it is
// dropped, and a renderer a GPU reset replaced is kept, Backend::retired,
// until the next reset); they are only read.
unsafe impl Send for RecordRead {}

impl RecordRead {
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: see the Send impl: mapped, `len` long, for as long as self.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

/// A recording's readbacks issued at the last tick, mapped now (the GPU has
/// had a tick to finish them, so this does not wait); `keep` false drops
/// them and has the next read the whole view (before the helper is ready).
pub fn record_take(state: &mut Server, id: u32, keep: bool) -> Vec<RecordRead> {
    use smithay::backend::renderer::ExportMem;
    let Some(b) = state.backend.as_mut() else { return Vec::new() };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return Vec::new() };
    let reads = std::mem::take(&mut r.reads);
    if !keep {
        r.whole = true;
        r.pending.clear();
        return Vec::new();
    }
    let mut out = Vec::with_capacity(reads.len());
    for (rect, mapping, at) in reads {
        match b.renderer.map_texture(&mapping) {
            Ok(bytes) => {
                let (ptr, len) = (bytes.as_ptr(), bytes.len());
                let rect = (rect.loc.x as u32, rect.loc.y as u32, rect.size.w as u32, rect.size.h as u32);
                out.push(RecordRead { rect, at, ptr, len, _mapping: mapping });
            }
            Err(e) => {
                tracing::warn!("recording view {id}: a picture could not be read: {e}");
                r.whole = true;
            }
        }
    }
    out
}

/// What a recording's view drew since the last issue, read back into memory
/// of the GPU's own, asynchronously, in the helper's byte order (BGRA:
/// XRGB8888); taken at the next tick. Whole where most of it changed. True
/// if anything was issued.
pub fn record_issue(state: &mut Server, id: u32) -> bool {
    use smithay::backend::renderer::{Bind, ExportMem};
    let Some(b) = state.backend.as_mut() else { return false };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return false };
    let Some(tex) = r.tex.as_mut() else { return false };
    let bounds = Rectangle::<i32, smithay::utils::Physical>::from_size(r.px);
    let rects: Vec<_> = if r.whole { vec![bounds] } else { std::mem::take(&mut r.pending) };
    r.whole = false;
    r.pending.clear();
    if rects.is_empty() {
        return false;
    }
    let at = std::time::Instant::now();
    let fb = match b.renderer.bind(tex) {
        Ok(fb) => fb,
        Err(e) => {
            tracing::warn!("recording view {id}: {e}");
            r.whole = true;
            return false;
        }
    };
    let mut issued = Vec::new();
    for rect in rects {
        let Some(rect) = rect.intersection(bounds) else { continue };
        if rect.size.w <= 0 || rect.size.h <= 0 {
            continue;
        }
        let region = Rectangle::<i32, smithay::utils::Buffer>::new(
            (rect.loc.x, rect.loc.y).into(),
            (rect.size.w, rect.size.h).into(),
        );
        match b.renderer.copy_framebuffer(&fb, region, Fourcc::Argb8888) {
            Ok(m) => issued.push((rect, m, at)),
            Err(e) => {
                tracing::warn!("recording view {id}: {e}");
                drop(fb);
                r.whole = true;
                return false;
            }
        }
    }
    drop(fb);
    let any = !issued.is_empty();
    r.reads.extend(issued);
    any
}

/// The 32-bit RGB layouts a recording's ring may be made in: the ones the
/// helper offers (vergence-record sorts its offer in this order).
const RING_FOURCCS: [Fourcc; 4] = [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Xbgr8888, Fourcc::Abgr8888];

/// What a recording's ring may be made in, best first: the encoder's offer
/// (`takes`, fourcc and modifier, in its order) where this graphics chip can
/// draw into it (`drawable`). An encoder on another chip (`same` false)
/// reads only linear buffers, so only the offer's linear ones are kept.
/// Nothing in common: empty (the pictures go through shared memory).
fn ring_choices(
    takes: &[(u32, u64)],
    drawable: &[(Fourcc, smithay::backend::allocator::Modifier)],
    same: bool,
) -> Vec<(Fourcc, smithay::backend::allocator::Modifier)> {
    use smithay::backend::allocator::Modifier;
    let mut out = Vec::new();
    for &(code, m) in takes {
        let Ok(code) = Fourcc::try_from(code) else { continue };
        let m = Modifier::from(m);
        let ok = RING_FOURCCS.contains(&code)
            && m != Modifier::Invalid
            && (same || m == Modifier::Linear)
            && drawable.contains(&(code, m))
            && !out.contains(&(code, m));
        if ok {
            out.push((code, m));
        }
    }
    out
}

/// The encoder's offer in words, for the log and `vctl record`
/// ("AR24:0x0100000000000002, XB24:0x0").
fn offer_words(takes: &[(u32, u64)]) -> String {
    let words: Vec<String> = takes.iter().map(|&(code, m)| format!("{}:{m:#x}", fourcc_word(code))).collect();
    if words.is_empty() { "nothing".into() } else { words.join(", ") }
}

/// A layout's four letters as DRM spells them ("XR24").
fn fourcc_word(code: u32) -> String {
    String::from_utf8_lossy(&code.to_le_bytes()).into_owned()
}

/// A recording's ring: `count` buffers of the recorded part's size (`w`,
/// `h`) in graphics memory, for the helper's encoder to read where it is.
/// Made on the device the server draws with, in the first layout of the
/// encoder's offer (`takes`) this chip draws into and can make (see
/// [`ring_choices`]; `same`: the encoder is on this device). None of the
/// offer: an error, and the pictures go through shared memory.
pub fn record_ring(
    state: &mut Server,
    id: u32,
    count: usize,
    (w, h): (u32, u32),
    same: bool,
    takes: &[(u32, u64)],
) -> Result<Vec<smithay::backend::allocator::dmabuf::Dmabuf>, String> {
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return Err("no such view".into()) };
    let drawable: Vec<_> =
        b.renderer.egl_context().dmabuf_render_formats().iter().map(|f| (f.code, f.modifier)).collect();
    let choices = ring_choices(takes, &drawable, same);
    if choices.is_empty() {
        return Err(if same {
            format!(
                "the encoder takes none of the layouts this graphics chip draws into (it takes {})",
                offer_words(takes)
            )
        } else {
            format!(
                "the encoder is on another graphics chip and takes no linear buffer (it takes {})",
                offer_words(takes)
            )
        });
    }
    let made = match b.gbm.as_ref() {
        Some(gbm) => ring_first(gbm, &choices, count, w, h),
        None => {
            // A headless session draws through EGL alone: its render node
            // opened for GBM here.
            let path = std::env::var_os(vergence_protocol::RENDER_NODE_ENV).ok_or("no render node")?;
            let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).map_err(|e| e.to_string())?;
            let gbm = GbmDevice::new(std::sync::Arc::new(file)).map_err(|e| e.to_string())?;
            ring_first(&gbm, &choices, count, w, h)
        }
    };
    let (ring, code, m) = made?;
    r.ring = ring.clone();
    r.whole = true;
    tracing::info!(
        "recording view {id}: a ring of {count} {w}x{h} buffers in graphics memory ({}:{:#x})",
        fourcc_word(code as u32),
        u64::from(m)
    );
    Ok(ring)
}

/// The ring made in the first of `choices` that this device makes.
#[allow(clippy::type_complexity)]
fn ring_first<T: std::os::fd::AsFd + Clone + 'static>(
    gbm: &GbmDevice<T>,
    choices: &[(Fourcc, smithay::backend::allocator::Modifier)],
    count: usize,
    w: u32,
    h: u32,
) -> Result<(Vec<smithay::backend::allocator::dmabuf::Dmabuf>, Fourcc, smithay::backend::allocator::Modifier), String> {
    let mut failed = Vec::new();
    for &(code, m) in choices {
        match ring_on(gbm, count, w, h, code, m) {
            Ok(ring) => return Ok((ring, code, m)),
            Err(e) => failed.push(format!("{}:{:#x}: {e}", fourcc_word(code as u32), u64::from(m))),
        }
    }
    Err(format!("none of the encoder's layouts could be made ({})", failed.join("; ")))
}

fn ring_on<T: std::os::fd::AsFd + Clone + 'static>(
    gbm: &GbmDevice<T>,
    count: usize,
    w: u32,
    h: u32,
    code: Fourcc,
    m: smithay::backend::allocator::Modifier,
) -> Result<Vec<smithay::backend::allocator::dmabuf::Dmabuf>, String> {
    use smithay::backend::allocator::{Allocator, Buffer, dmabuf::AsDmabuf};
    let mut alloc = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING);
    (0..count)
        .map(|_| {
            let bo = alloc.create_buffer(w, h, code, &[m]).map_err(|e| format!("{e:?}"))?;
            // GBM may pick another modifier than asked when given one it
            // cannot use: such a buffer is not what the encoder took.
            if bo.format().modifier != m {
                return Err(format!("made as {:#x}", u64::from(bo.format().modifier)));
            }
            bo.export().map_err(|e| format!("{e:?}"))
        })
        .collect()
}

/// The recording's ring let go (the helper reads shared memory instead).
pub fn record_ring_clear(state: &mut Server, id: u32) {
    let Some(b) = state.backend.as_mut() else { return };
    if let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) {
        r.ring.clear();
    }
}

/// Whether a recording's view drew anything since this was last asked.
pub fn record_dirty(state: &mut Server, id: u32) -> bool {
    let Some(b) = state.backend.as_mut() else { return false };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return false };
    let dirty = r.whole || !r.pending.is_empty();
    r.whole = false;
    r.pending.clear();
    dirty
}

/// The recorded part (`x, y, w, h` in the view's pixels) as it is now,
/// copied into ring buffer `slot` on the GPU: the returned fence is passed
/// when the copy is done (waited on the recording's own thread, not here).
pub fn record_blit(
    state: &mut Server,
    id: u32,
    slot: usize,
    (x, y, w, h): (u32, u32, u32, u32),
) -> Result<smithay::backend::renderer::sync::SyncPoint, String> {
    use smithay::backend::renderer::{Bind, Blit, TextureFilter};
    let Some(b) = state.backend.as_mut() else { return Err("no backend".into()) };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return Err("no such view".into()) };
    let src = Rectangle::<i32, smithay::utils::Physical>::new((x as i32, y as i32).into(), (w as i32, h as i32).into());
    let dst = Rectangle::<i32, smithay::utils::Physical>::from_size((w as i32, h as i32).into());
    let (Some(tex), Some(buf)) = (r.tex.as_mut(), r.ring.get_mut(slot)) else { return Err("no such buffer".into()) };
    let from = b.renderer.bind(tex).map_err(|e| e.to_string())?;
    let mut to = b.renderer.bind(buf).map_err(|e| e.to_string())?;
    b.renderer.blit(&from, &mut to, src, dst, TextureFilter::Nearest).map_err(|e| e.to_string())
}

/// The recording's view as it is now, read back whole (XRGB8888 in memory
/// order BGRA, as the helper's pictures): the thumbnail of a recording that
/// went through the ring, and its size (view_size has none once the screen
/// is unplugged). Waits for the GPU: once, at the end.
pub fn record_picture(state: &mut Server, id: u32) -> Option<((u32, u32), Vec<u8>)> {
    use smithay::backend::renderer::{Bind, ExportMem};
    let b = state.backend.as_mut()?;
    let r = b.remotes.iter_mut().find(|r| r.id == id)?;
    let buf = smithay::utils::Size::<i32, smithay::utils::Buffer>::from((r.px.w, r.px.h));
    let size = (r.px.w.max(0) as u32, r.px.h.max(0) as u32);
    let tex = r.tex.as_mut()?;
    let fb = b.renderer.bind(tex).ok()?;
    let mapping = b.renderer.copy_framebuffer(&fb, smithay::utils::Rectangle::from_size(buf), Fourcc::Argb8888).ok()?;
    drop(fb);
    b.renderer.map_texture(&mapping).ok().map(|px| (size, px.to_vec()))
}

/// A view's size in pixels now (0x0 before its first frame); None if it is
/// gone, or its screen was unplugged (`Away`).
pub fn view_size(state: &Server, id: u32) -> Option<(u32, u32)> {
    let r = state.backend.as_ref()?.remotes.iter().find(|r| r.id == id)?;
    (!r.gone).then_some((r.px.w.max(0) as u32, r.px.h.max(0) as u32))
}

/// Whether view `id`'s screen went and came back with other pixels: a share
/// ends then (its size need not tell: one of the same shape fits it, scaled).
pub fn screen_replaced(state: &Server, id: u32) -> bool {
    state.backend.as_ref().is_some_and(|b| b.remotes.iter().any(|r| r.id == id && r.away.other))
}

/// Whether view `id`'s screen has other pixels than when it began: a
/// recording ends then (a part of the screen is a part of those pixels).
pub fn screen_resized(state: &Server, id: u32) -> bool {
    state.backend.as_ref().is_some_and(|b| {
        b.remotes
            .iter()
            .filter(|r| r.id == id)
            .any(|r| b.surfaces.values().any(|s| s.connector == r.source && s.px != r.screen_px))
    })
}

/// Whether view `id`'s screen is there now (its picture stands still if not).
pub fn view_live(state: &Server, id: u32) -> bool {
    state
        .backend
        .as_ref()
        .is_some_and(|b| b.remotes.iter().any(|r| r.id == id && b.surfaces.values().any(|s| s.connector == r.source)))
}

/// Each view's screen looked for: a viewer is told when the wait for one that
/// went begins, and let go when it was unplugged; recordings and shares see it
/// in `view_size`.
fn remote_unplugged(state: &mut Server) {
    let off = state.energy.screens_off;
    let Some(b) = state.backend.as_mut() else { return };
    let dark = off || b.paused;
    let now = std::time::Instant::now();
    let (mut away, mut gone) = (Vec::new(), Vec::new());
    for r in &mut b.remotes {
        let there = b.surfaces.values().find(|s| s.connector == r.source).map(|s| s.px);
        let look = r.away.look(there, dark, now);
        r.gone = look == Look::Unplugged;
        match look {
            Look::WaitBegins if !r.record => away.push(r.id),
            Look::Unplugged if !r.record => gone.push(r.id),
            _ => {}
        }
    }
    for id in away {
        state.remote_screen_away(id);
    }
    for id in gone {
        state.remote_screen_gone(id);
    }
}

/// Whether the screen a new viewer asks for (`name`; empty: any) is not there,
/// and one that came back while the screens were off waits for them to come on.
pub fn screen_waits(state: &Server, name: &str) -> bool {
    state.energy.screens_off
        && state.backend.as_ref().is_some_and(|b| {
            !b.waiting.is_empty() && !b.surfaces.values().any(|s| name.is_empty() || s.connector == name)
        })
}

/// While there are remote views, every 16 ms: a view whose screen is not
/// being drawn (its monitor off, energy.rs, or blanked; or nothing changed
/// on it for a while) is drawn by itself, so the viewer never freezes with
/// the desk. Drawing a view alone presents nothing on the monitor. Stops
/// with the last view; not while the seat is another console's.
fn remote_clock(state: &mut Server) {
    let _ = state.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, st| {
        let Some(b) = st.backend.as_ref() else { return TimeoutAction::Drop };
        if b.remotes.is_empty() {
            return TimeoutAction::Drop;
        }
        if b.paused {
            remote_unplugged(st);
        } else {
            let off = st.energy.screens_off;
            let idle: Vec<Key> = b
                .surfaces
                .iter()
                .filter(|(_, s)| b.remotes.iter().any(|r| r.source == s.connector))
                .filter(|(_, s)| off || s.last.elapsed() > Duration::from_millis(48))
                .map(|(k, _)| *k)
                .collect();
            for key in idle {
                remote_alone(st, key);
            }
            // A session with no monitors: its screen to the viewer's window,
            // once the window has kept a size for a moment (not at every step
            // of a drag).
            st.remote_follow_window();
            remote_unplugged(st);
            // Frames to the viewers that may take one (remote.rs).
            st.remote_service();
            // And to a recording's helper, when it has a slot free (recording.rs).
            st.recording_service();
            // And to each program sharing a screen (screencast.rs).
            st.screencast_service();
        }
        TimeoutAction::ToDuration(Duration::from_millis(16))
    });
}

/// The remote views of screen `key` drawn without the screen itself.
fn remote_alone(state: &mut Server, key: Key) {
    let Some(mut b) = state.backend.take() else { return };
    if let Some(s) = b.surfaces.get(&key) {
        let output = s.output.clone();
        let connector = s.connector.clone();
        if let Some(geo) = state.space.output_geometry(&output) {
            let pointer_at = state.seat.get_pointer().map(|p| p.current_location()).unwrap_or_default();
            let clear = state.background_color(&connector);
            remote_frames(state, &mut b.renderer, &mut b.remotes, &output, &connector, geo, pointer_at, clear);
            state.backend = Some(b);
            state.recording_drawn(&connector);
            return;
        }
    }
    state.backend = Some(b);
}

/// Whether view `id`'s viewer can take no frame now (remote.rs). Let go, what
/// changed meanwhile is drawn at once.
pub fn remote_hold(state: &mut Server, id: u32, hold: bool) {
    let Some(b) = state.backend.as_mut() else { return };
    let Some(r) = b.remotes.iter_mut().find(|r| r.id == id) else { return };
    r.hold = hold;
    if hold || !r.stale || b.paused {
        return;
    }
    let source = r.source.clone();
    let Some(key) = b.surfaces.iter().find(|(_, s)| s.connector == source).map(|(k, _)| *k) else { return };
    remote_alone(state, key);
    // Its screen may have gone idle on a link that stood still.
    state.changed = true;
}

/// The view `id` resized for a viewer of `want` pixels.
pub fn remote_resize(state: &mut Server, id: u32, want: (u32, u32)) -> bool {
    let Some(b) = state.backend.as_mut() else { return false };
    match b.remotes.iter_mut().find(|r| r.id == id) {
        Some(r) => {
            r.want = want;
            true
        }
        None => false,
    }
}

pub fn remote_stop(state: &mut Server, id: u32) -> bool {
    let Some(b) = state.backend.as_mut() else { return false };
    let before = b.remotes.len();
    b.remotes.retain(|r| r.id != id);
    let stopped = b.remotes.len() != before;
    if stopped {
        tracing::info!("remote view {id}: stopped");
        remote_tile(state);
        // A viewer whose view this was is told (remote.rs).
        state.remote_service();
    }
    stopped
}

/// Every remote view ended (the Dockworker tile's End, from whoever is at
/// the desk).
pub fn remote_end_all(state: &mut Server) {
    let Some(b) = state.backend.as_mut() else { return };
    let n = b.remotes.iter().filter(|r| !r.record).count();
    if n == 0 {
        return;
    }
    b.remotes.retain(|r| r.record);
    tracing::info!("remote views: {n} ended from the desk");
    remote_tile(state);
    // Their viewers told now: the views' clock stops with the last view.
    state.remote_service();
}

/// The Dockworker's tile while anyone views this computer (principle 8: who
/// is watching, and the desk can end it): who, which screens, since when,
/// and End. Taken down when the last view stops. Kept up to date by the
/// dock's tick. A session with no monitors has no desk to tell, and its one
/// viewer is the person using it: there is none until a second one looks.
pub fn remote_tile(state: &mut Server) {
    use vergence_protocol::tile::{Card, Control, ControlKind, Tile, TileState};
    let views: Vec<(String, String, u64)> = state
        .backend
        .as_ref()
        .map(|b| {
            b.remotes
                .iter()
                .filter(|r| !r.record)
                .map(|r| (r.who.clone(), r.source.clone(), r.since.elapsed().as_secs()))
                .collect()
        })
        .unwrap_or_default();
    let alone = crate::monitorless() && views.len() == 1;
    let Some((who, _, secs)) = views.first().filter(|_| !alone).cloned() else {
        state.tile_remove(crate::tiles::Owner::Desktop, "remote");
        return;
    };
    let mut screens: Vec<String> = views.iter().map(|v| v.1.clone()).collect();
    screens.dedup();
    let mins = secs / 60;
    let long = if mins == 0 {
        "just now".to_string()
    } else if mins < 60 {
        format!("{mins} min")
    } else {
        format!("{} h {} min", mins / 60, mins % 60)
    };
    let others = views.iter().filter(|v| v.0 != who).count();
    let title = if others > 0 {
        format!("{who} and {others} more are viewing this computer")
    } else {
        format!("{who} is viewing this computer")
    };
    state.tile_set(
        crate::tiles::Owner::Desktop,
        Tile {
            id: "remote".into(),
            value: viewer_name(&who).into(),
            label: "viewing".into(),
            state: TileState::Warning,
            group: "System".into(),
            icon: String::new(),
            badge: None,
            card: Card {
                title,
                big: String::new(),
                rows: vec![("Screens".into(), screens.join(", ")), ("Since".into(), long)],
                chart: Vec::new(),
                controls: vec![Control { id: "end".into(), label: "End".into(), kind: ControlKind::Button }],
                note: "Vergence Remote, over SSH. End stops it at once.".into(),
                picture: None,
            },
            page: String::new(),
        },
    );
}

/// The viewer's name alone, for its tile: where it came from, in brackets after
/// it, would leave no room for the name there. The card says both.
fn viewer_name(who: &str) -> &str {
    who.rsplit_once(" (").map_or(who, |(name, _)| name)
}

/// A place in view `id` (its pixels) as a place on its screen (logical),
/// kept on the screen.
pub fn remote_to_logical(state: &Server, id: u32, x: f32, y: f32) -> Option<Point<f64, Logical>> {
    let b = state.backend.as_ref()?;
    let r = b.remotes.iter().find(|r| r.id == id)?;
    if r.scale <= 0.0 {
        return None;
    }
    let output = state.space.outputs().find(|o| o.name() == r.source)?;
    let geo = state.space.output_geometry(output)?;
    let lx = (x as f64 / r.scale).clamp(0.0, (geo.size.w - 1).max(0) as f64);
    let ly = (y as f64 / r.scale).clamp(0.0, (geo.size.h - 1).max(0) as f64);
    Some(Point::from((geo.loc.x as f64 + lx, geo.loc.y as f64 + ly)))
}

/// View `id`'s viewer shows the pointer's shape itself from now on.
pub fn remote_own_pointer(state: &mut Server, id: u32) {
    if let Some(r) = state.backend.as_mut().and_then(|b| b.remotes.iter_mut().find(|r| r.id == id)) {
        r.own_pointer = true;
    }
}

/// View `id`'s viewer put the pointer at `at`.
pub fn remote_put(state: &mut Server, id: u32, at: Point<f64, Logical>) {
    if let Some(r) = state.backend.as_mut().and_then(|b| b.remotes.iter_mut().find(|r| r.id == id)) {
        r.put = Some(at);
    }
}

/// The remote views' ids.
pub fn remote_ids(state: &Server) -> Vec<u32> {
    state.backend.as_ref().map(|b| b.remotes.iter().filter(|r| !r.record).map(|r| r.id).collect()).unwrap_or_default()
}

/// How many remote views there are.
pub fn remote_count(state: &Server) -> usize {
    state.backend.as_ref().map_or(0, |b| b.remotes.iter().filter(|r| !r.record).count())
}

/// How many screens there are besides a laptop's own panel (energy.rs: with
/// one, the lid may be shut and the machine stay awake).
pub fn other_screens(state: &Server) -> usize {
    state
        .backend
        .as_ref()
        .map_or(0, |b| b.surfaces.values().filter(|s| !crate::displays::is_builtin(&s.connector)).count())
}

/// Each view: its id, screen, size, scale and frames drawn.
pub fn remote_list(state: &Server) -> Vec<String> {
    state
        .backend
        .as_ref()
        .map(|b| {
            b.remotes
                .iter()
                .filter(|r| !r.record)
                .map(|r| {
                    format!("{} {} {}x{} scale {:.3} frames {}", r.id, r.source, r.px.w, r.px.h, r.scale, r.frames)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What changed in view `id` since the last pull, read back from its
/// texture; None for no such view, an empty list when nothing changed.
pub fn remote_pull(state: &mut Server, id: u32) -> Option<Result<RemoteFrame, String>> {
    let b = state.backend.as_mut()?;
    let r = b.remotes.iter_mut().find(|r| r.id == id)?;
    let Some(tex) = r.tex.as_mut() else {
        return Some(Ok(RemoteFrame { width: 0, height: 0, scale: r.scale, rects: Vec::new() }));
    };
    let rects: Vec<Rectangle<i32, smithay::utils::Physical>> =
        if r.whole { vec![Rectangle::from_size(r.px)] } else { std::mem::take(&mut r.pending) };
    r.whole = false;
    r.pending.clear();
    let bounds = Rectangle::<i32, smithay::utils::Physical>::from_size(r.px);
    let stride = r.px.w as usize * 4;
    if r.sent.len() != stride * r.px.h as usize {
        // Nothing sent yet at this size: everything differs.
        r.sent = vec![0; stride * r.px.h as usize];
    }
    let mut out = Vec::new();
    for rect in rects {
        let Some(rect) = rect.intersection(bounds) else { continue };
        if rect.size.w <= 0 || rect.size.h <= 0 {
            continue;
        }
        let px = match read_region(&mut b.renderer, tex, rect) {
            Ok(px) => px,
            Err(e) => return Some(Err(e)),
        };
        if let Some(changed) = remote_changed(&mut r.sent, stride, rect, &px) {
            out.push(changed);
        }
    }
    Some(Ok(RemoteFrame { width: r.px.w as u32, height: r.px.h as u32, scale: r.scale, rects: out }))
}

/// The view `id`'s whole picture (for the tests: a pull's rectangles must
/// match it).
pub fn remote_picture(state: &mut Server, id: u32) -> Option<Result<Pixels32, String>> {
    let b = state.backend.as_mut()?;
    let r = b.remotes.iter_mut().find(|r| r.id == id)?;
    let px = r.px;
    let tex = r.tex.as_mut()?;
    Some(read_texture(&mut b.renderer, tex, px).map(|v| (px.w as u32, px.h as u32, v)))
}

/// A picture's width and height and its RGBA pixels.
pub type Pixels32 = (u32, u32, Vec<u8>);

/// A rectangle of a texture's pixels, RGBA, rows from the top.
fn read_region(
    renderer: &mut GlesRenderer,
    tex: &mut smithay::backend::renderer::gles::GlesTexture,
    rect: Rectangle<i32, smithay::utils::Physical>,
) -> Result<Vec<u8>, String> {
    use smithay::backend::renderer::{Bind, ExportMem};
    let region = Rectangle::<i32, smithay::utils::Buffer>::new(
        (rect.loc.x, rect.loc.y).into(),
        (rect.size.w, rect.size.h).into(),
    );
    let fb = renderer.bind(tex).map_err(|e| e.to_string())?;
    let mapping = renderer.copy_framebuffer(&fb, region, Fourcc::Abgr8888).map_err(|e| e.to_string())?;
    let bytes = renderer.map_texture(&mapping).map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

/// What the display hardware may show by itself, without composing it:
/// a window filling the screen (primary plane) and the pointer (cursor
/// plane), but not overlay planes. A web page's video frames (GPU buffers)
/// went to an overlay under a hole in the composed image, where the pointer
/// once drawn into that image stayed as a still copy over the video until
/// something else redrew the spot.
fn scanout_flags() -> FrameFlags {
    FrameFlags::DEFAULT & !FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT
}

#[cfg(test)]
mod record_px_tests {
    use super::record_px;

    #[test]
    fn a_recording_is_the_screens_pixels_unless_h264_cannot_take_them() {
        let size = |w, h, s| record_px((w, h).into(), s).0;
        assert_eq!(size(1280, 800, 1.0), (1280, 800));
        assert_eq!(size(1920, 1080, 2.0), (3840, 2160));
        assert_eq!(size(2048, 1152, 2.0), (4096, 2304));
        // A 5K screen at 2x and at 1x: 4096 x 2304, its shape kept.
        assert_eq!(size(2560, 1440, 2.0), (4096, 2304));
        assert_eq!(size(5120, 2880, 1.0), (4096, 2304));
        // At a fractional scale too, and on screens of other shapes.
        for (w, h, s) in
            [(3413, 1920, 1.5), (2194, 1234, 2.333), (1440, 2560, 3.0), (3440, 1440, 2.0), (2256, 1504, 1.25)]
        {
            let (px, fit) = record_px((w, h).into(), s);
            assert!(px.0.div_ceil(16) as u64 * px.1.div_ceil(16) as u64 <= 36_864, "{w}x{h}@{s} -> {px:?}");
            assert_eq!(px, ((w as f64 * fit).round() as u32, (h as f64 * fit).round() as u32));
            assert!(((px.0 as f64 / px.1 as f64) - (w as f64 / h as f64)).abs() < 0.01);
        }
    }
}
