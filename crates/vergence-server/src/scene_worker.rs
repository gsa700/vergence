// Windows' scenes drawn on a thread of their own (performance milestone 1,
// step 2), so a window being drawn never holds up the compositor: the
// pointer, input and every other window go on while it draws, and its new
// picture is shown when it is done (the old one until then).
//
// The thread owns its own GPU context (vergence-render's), its own fonts,
// each window's three buffers and what each buffer is owed since it was last
// drawn (only what changed is drawn again: scenes.rs's comment). The server
// sends it a window's scene and scale; it answers with the buffer to show
// and what changed, or the pixels when it draws on the CPU. The server keeps
// the rest: the cost budget, slow draws counted against a window, attaching
// the picture, and asking for the next scene only once the last is drawn.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel;
use vergence_render::{Cpu, Gpu, GpuBuffer, GpuError, GpuTimes, Pixmap};
use vergence_scene::changed::{Changed, around, changed};
use vergence_scene::{Color, Rect, Scene};

/// How many buffers a window takes in turn (one shown, one waiting, one drawn).
const BUFFERS: usize = 3;

/// A window, by its bus client and its number.
pub type Key = (u32, u32);

pub enum Job {
    Draw {
        key: Key,
        scene: Arc<Scene>,
        scale: f32,
    },
    /// The window is gone or its scenes are off: its buffers let go.
    Forget(Key),
    /// After a GPU hang: a new context, every buffer let go.
    Renew,
}

/// A GPU buffer to show: a copy of its descriptor and its layout.
pub struct Shown {
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub modifier: u64,
}

pub enum Done {
    /// Drawn on the GPU: the buffer, what changed since the window's last
    /// picture (pixel rectangles; None: all of it), how long it took.
    Gpu {
        key: Key,
        shown: Shown,
        damage: Option<Vec<[i32; 4]>>,
        /// Nothing behind the window shows through it ([`solid`]).
        solid: bool,
        took: Duration,
        times: GpuTimes,
    },
    /// Nothing changed: the picture shown last, shown again.
    Same {
        key: Key,
        shown: Shown,
        solid: bool,
    },
    /// Drawn on the CPU (no GPU renderer, or it failed).
    Cpu {
        key: Key,
        pixels: Pixmap,
        took: Duration,
    },
    Failed {
        key: Key,
        why: String,
    },
}

/// The thread's end the server holds.
pub struct Worker {
    jobs: std::sync::mpsc::Sender<Job>,
}

impl Worker {
    /// Starts the thread; `done` is where its answers go (the event loop).
    pub fn start(done: channel::Sender<Done>, cpu_only: bool) -> Option<Worker> {
        let (jobs, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("scenes".into())
            .spawn(move || Drawer::new(cpu_only).run(rx, done))
            .map_err(|e| tracing::warn!("scenes: no thread to draw on ({e}): drawn as they come"))
            .ok()?;
        Some(Worker { jobs })
    }

    /// False if the thread is gone.
    pub fn send(&self, job: Job) -> bool {
        self.jobs.send(job).is_ok()
    }
}

/// A window's buffers, the next one to draw, its last scene, scale and text
/// weight, and what each buffer is owed since it was last drawn (None: all
/// of it).
struct Window {
    bufs: Vec<GpuBuffer>,
    next: usize,
    scene: Option<Arc<Scene>>,
    scale: f32,
    /// The text weight it was drawn at: a new one changes every glyph, though
    /// the scene may not change at all (its glyphs and places are the same in
    /// a monospace font), so all of it is drawn again.
    weight: vergence_text::weight::Weight,
    owed: [Option<Vec<Rect>>; BUFFERS],
    /// The buffer last given to show.
    shown: usize,
}

impl Window {
    /// Its next scene drawn whole, into every buffer.
    fn start_over(&mut self) {
        self.scene = None;
        self.owed = [None, None, None];
    }

    fn owe(&mut self, change: &Changed) {
        for o in self.owed.iter_mut() {
            match (o.as_mut(), change) {
                (_, Changed::Nothing) | (None, _) => {}
                (Some(_), Changed::All) => *o = None,
                (Some(v), Changed::Regions(r)) => v.extend(r.iter().copied()),
            }
        }
    }
}

struct Drawer {
    gpu: Option<Gpu>,
    /// Drawn on the CPU from now on: the GPU context failed, or the CPU was
    /// asked for (cpu_only, which a renewed GPU does not undo).
    no_gpu: bool,
    cpu_only: bool,
    /// Why single scenes were drawn on the CPU, each logged once.
    said: Vec<String>,
    cpu: Cpu,
    fonts: vergence_text::Fonts,
    windows: HashMap<Key, Window>,
}

impl Drawer {
    fn new(cpu_only: bool) -> Drawer {
        Drawer {
            gpu: None,
            no_gpu: cpu_only,
            cpu_only,
            said: Vec::new(),
            cpu: Cpu::default(),
            fonts: vergence_text::Fonts::system(),
            windows: HashMap::new(),
        }
    }

    fn run(mut self, jobs: std::sync::mpsc::Receiver<Job>, done: channel::Sender<Done>) {
        // The GPU context made as the thread starts (with the server), not at
        // the first window's first scene, which waited for it.
        self.warm();
        while let Ok(job) = jobs.recv() {
            let answer = match job {
                Job::Draw { key, scene, scale } => self.draw(key, scene, scale),
                Job::Forget(key) => {
                    if let (Some(w), Some(gpu)) = (self.windows.remove(&key), self.gpu.as_mut()) {
                        for b in w.bufs {
                            gpu.release(b);
                        }
                    }
                    continue;
                }
                Job::Renew => {
                    self.renew();
                    continue;
                }
            };
            if done.send(answer).is_err() {
                return;
            }
        }
    }

    /// A new context at the next draw, also after one that failed: what broke
    /// it (the GPU hang this follows) is over.
    fn renew(&mut self) {
        self.drop_gpu();
        self.no_gpu = self.cpu_only;
    }

    /// Every buffer let go and the GPU context with them (a new one at the next draw).
    fn drop_gpu(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            for (_, w) in self.windows.drain() {
                for b in w.bufs {
                    gpu.release(b);
                }
            }
        }
        self.windows.clear();
        self.gpu = None;
    }

    /// The GPU context, made if there is none and the GPU is to be used (a
    /// context let go at Renew is made again at the next draw).
    fn warm(&mut self) {
        if !self.no_gpu && self.gpu.is_none() {
            match Gpu::new() {
                Ok(g) => self.gpu = Some(g),
                Err(e) => {
                    tracing::warn!("scenes: no GPU renderer ({e:?}): scenes drawn on the CPU");
                    self.no_gpu = true;
                }
            }
        }
    }

    fn draw(&mut self, key: Key, scene: Arc<Scene>, scale: f32) -> Done {
        let now = Instant::now();
        let (pw, ph) = match vergence_render::pixel_size(&scene, scale) {
            Ok(s) => s,
            Err(e) => return Done::Failed { key, why: e.to_string() },
        };
        self.warm();
        if let Some(gpu) = self.gpu.as_mut() {
            match draw_gpu(gpu, &mut self.fonts, &mut self.windows, key, &scene, scale, (pw, ph), now) {
                Ok(done) => return done,
                // This scene alone: every other window, and this one's next
                // scene, go on being drawn on the GPU.
                Err(NotDrawn::Scene(why)) => {
                    // What its buffers hold is no longer the picture before.
                    if let Some(w) = self.windows.get_mut(&key) {
                        w.start_over();
                    }
                    if !self.said.contains(&why) {
                        tracing::warn!("scenes: a scene of window {key:?} drawn on the CPU: {why}");
                        self.said.push(why);
                    }
                }
                Err(NotDrawn::Gpu(e)) => {
                    tracing::warn!(
                        "scenes: the GPU renderer failed on window {key:?} ({e}): scenes drawn on the CPU from now"
                    );
                    self.drop_gpu();
                    self.no_gpu = true;
                }
            }
        }
        match self.cpu.render(&scene, &mut self.fonts, scale, Color::rgba(0, 0, 0, 0)) {
            Ok(pixels) => Done::Cpu { key, pixels, took: now.elapsed() },
            Err(e) => Done::Failed { key, why: e.to_string() },
        }
    }
}

/// Whether nothing behind a window shows through its scene: its first fill
/// is a ground that is not see-through over all of it, as the toolkit sends a
/// window's own. What is drawn over that leaves it so.
fn solid(scene: &Scene) -> bool {
    matches!(
        scene.commands.first(),
        Some(vergence_scene::Command::Fill { rect, radius, color })
            if color.a == 255
                && *radius <= 0.0
                && rect.x <= 0.0
                && rect.y <= 0.0
                && rect.x + rect.w >= scene.width
                && rect.y + rect.h >= scene.height
    )
}

/// Why the GPU did not draw a scene.
#[derive(Debug, PartialEq)]
enum NotDrawn {
    /// Something about this scene, or a passing want (memory for a buffer, a
    /// descriptor): the renderer is as good as before.
    Scene(String),
    /// The renderer itself: nothing more is drawn with it.
    Gpu(String),
}

/// A draw that failed: the renderer refuses some scenes (a shape in the
/// corners of three rounded clips, glyphs its atlas has no room for) and
/// draws the next as well as ever.
fn not_drawn(e: GpuError) -> NotDrawn {
    match e {
        GpuError::Unsupported(_) | GpuError::Render(_) => NotDrawn::Scene(e.to_string()),
        _ => NotDrawn::Gpu(e.to_string()),
    }
}

/// A buffer's descriptor copied, for the server to show.
fn shown(b: &GpuBuffer) -> Result<Shown, NotDrawn> {
    Ok(Shown {
        fd: b.fd.try_clone().map_err(|e| NotDrawn::Scene(e.to_string()))?,
        offset: b.offset,
        stride: b.stride,
        width: b.width,
        height: b.height,
        format: b.format,
        modifier: b.modifier,
    })
}

/// A window's scene drawn into its next buffer, only where that buffer is
/// owed anything (all of it if new or resized).
#[allow(clippy::too_many_arguments)]
fn draw_gpu(
    gpu: &mut Gpu,
    fonts: &mut vergence_text::Fonts,
    windows: &mut HashMap<Key, Window>,
    key: Key,
    scene: &Arc<Scene>,
    scale: f32,
    (pw, ph): (u32, u32),
    now: Instant,
) -> Result<Done, NotDrawn> {
    let w = windows.entry(key).or_insert_with(|| Window {
        bufs: Vec::new(),
        next: 0,
        scene: None,
        scale,
        weight: vergence_text::weight::now(),
        owed: [None, None, None],
        shown: 0,
    });
    if w.bufs.first().is_some_and(|b| (b.width, b.height) != (pw, ph)) {
        // Resized: the old buffers given back, not just dropped.
        for b in w.bufs.drain(..) {
            gpu.release(b);
        }
        (w.next, w.scene, w.owed) = (0, None, [None, None, None]);
    }
    while w.bufs.len() < BUFFERS {
        let made = gpu.buffer(pw, ph);
        w.bufs.push(made.map_err(|e| {
            // A software GL never makes one; a GPU may the next time.
            if gpu.shares_buffers() { NotDrawn::Scene(e.to_string()) } else { NotDrawn::Gpu(e.to_string()) }
        })?);
    }
    // What changed since the last scene drawn.
    let weight = vergence_text::weight::now();
    let change = match &w.scene {
        Some(last) if w.scale == scale && w.weight == weight => changed(last, scene),
        _ => Changed::All,
    };
    if change == Changed::Nothing {
        return Ok(Done::Same { key, shown: shown(&w.bufs[w.shown])?, solid: solid(scene) });
    }
    w.owe(&change);
    let next = w.next;
    let region = w.owed[next].as_ref().and_then(|rs| vergence_render::region_pixels(around(rs), scale, pw, ph));
    let b = &w.bufs[next];
    match region {
        Some(r) => gpu.draw_region_into(b, scene, fonts, scale, Color::rgba(0, 0, 0, 0), r),
        // All of it owed (or nothing: a buffer already up to date is drawn whole).
        None => gpu.draw_into(b, scene, fonts, scale, Color::rgba(0, 0, 0, 0)),
    }
    .map_err(not_drawn)?;
    // That buffer is up to date; the picture says what changed.
    w.owed[next] = Some(Vec::new());
    w.scene = Some(scene.clone());
    w.scale = scale;
    w.weight = weight;
    w.shown = next;
    w.next = (next + 1) % BUFFERS;
    let damage = match &change {
        Changed::Regions(rs) => {
            Some(rs.iter().filter_map(|r| vergence_render::region_pixels(*r, scale, pw, ph)).collect())
        }
        _ => None,
    };
    Ok(Done::Gpu { key, shown: shown(b)?, damage, solid: solid(scene), took: now.elapsed(), times: gpu.last_times })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_scene::{Color, Rect};

    #[test]
    fn a_scene_the_gpu_refuses_leaves_it_drawing_the_others() {
        use vergence_render::RenderError;
        for e in [GpuError::Unsupported("atlas full"), GpuError::Render(RenderError::TooLarge)] {
            assert!(matches!(not_drawn(e), NotDrawn::Scene(_)));
        }
        for e in [GpuError::Gl(0x505), GpuError::Egl("eglMakeCurrent", 0x300e), GpuError::Program(String::new())] {
            assert!(matches!(not_drawn(e), NotDrawn::Gpu(_)));
        }
    }

    #[test]
    fn a_renewed_gpu_is_used_again_unless_the_cpu_was_asked_for() {
        let mut d = Drawer::new(false);
        d.no_gpu = true;
        d.renew();
        assert!(!d.no_gpu, "the context failed around the hang: tried again");
        let mut d = Drawer::new(true);
        d.renew();
        assert!(d.no_gpu, "VERGENCE_SCENES_CPU=1");
    }

    #[test]
    fn only_a_whole_ground_that_is_not_see_through_is_solid() {
        let ground = |r: Rect, radius: f32, a: u8| {
            let mut s = Scene::new(200.0, 100.0);
            s.fill_rounded(r, radius, Color::rgba(40, 40, 40, a));
            s
        };
        let whole = Rect::new(0.0, 0.0, 200.0, 100.0);
        assert!(solid(&ground(whole, 0.0, 255)));
        assert!(!solid(&ground(whole, 0.0, 254)), "frosted");
        assert!(!solid(&ground(whole, 5.0, 255)), "round corners");
        assert!(!solid(&ground(Rect::new(0.0, 0.0, 200.0, 99.0), 0.0, 255)), "not all of it");
        assert!(!solid(&Scene::new(200.0, 100.0)), "nothing drawn");
        // Something see-through over a solid ground leaves it solid.
        let mut s = ground(whole, 0.0, 255);
        s.fill(whole, Color::rgba(255, 255, 255, 20));
        assert!(solid(&s));
    }
}
