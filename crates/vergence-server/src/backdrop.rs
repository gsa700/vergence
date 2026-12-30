// The frost over what is behind something the server draws (look milestone
// 1, step 5): the dock now; Wayland and X11 windows' bars and the menus next.
//
// A framebuffer effect, as Smithay names it: before the element is drawn,
// the renderer has already painted everything behind it this frame (Smithay
// widens the damage to the whole area behind a framebuffer effect whenever
// what is there changed, and then calls `capture_framebuffer`). The capture
// copies that region of the framebuffer into a texture of our own; drawing
// runs vergence-render's frost over it (blur, tint, the tint raised where
// what stands on it needs). Which way up the copy comes depends on the
// frame: drawing to the screen, the framebuffer's rows run from the bottom
// (the copy is drawn flipped); drawing into a texture (a screenshot), the
// frame is flipped already and its rows run from the top (copied the other
// way, the top of the screen was frosted into a dock at the bottom).
//
// The blur is made small (vergence-render's `shrink`): the capture shrinks the
// region to a quarter each way on the GPU and frosts that; drawing stretches
// it back. At full size, 24 samples for each of a large window's pixels took
// longer than a frame on integrated graphics whenever something moved behind
// it, and again for each frosted window over another. A title bar's strip
// (`level`) stays at full size: letters are read through it.
//
// The textures are made by the scene builder (which has the renderer) and kept
// while the size stays the same; the element only draws into them.

use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, surface::WaylandSurfaceRenderElement},
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformValue, ffi},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

/// What a backdrop frost is made with: the tint (sRGB, 0 to 1) and the
/// frost's own strength, the ink that stands on it and the contrast to keep,
/// the blur's reach and the corners' radius in pixels, and whether the bottom
/// corners are rounded too (a dock, a menu; a bar rounds its top ones only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub tint: [f32; 3],
    pub strength: f32,
    pub ink: [f32; 3],
    pub need: f32,
    pub radius: f32,
    pub corner: f32,
    pub bottom: bool,
    /// No lighter than the tint (a light bar's frost; decor.rs).
    pub cap: bool,
    /// A dark bar over a bright page brought down as a whole, so what is
    /// written there still shows (vergence-render blur.rs).
    pub level: bool,
}

pub struct Backdrop {
    id: Id,
    commit: CommitCounter,
    dst: Rectangle<i32, Physical>,
    texture: GlesTexture,
    program: GlesTexProgram,
    uniforms: Vec<Uniform<'static>>,
    small: Option<Small>,
}

/// A frost made small: what the region is shrunk into on the way (the last is
/// what is frosted, into the Backdrop's own texture), with what.
struct Small {
    steps: Vec<GlesTexture>,
    programs: Programs,
    look: Look,
    /// The reach in the small picture's pixels.
    radius: f32,
}

/// Our own GL program that frosts the small picture, and Smithay's that
/// stretches it over its place.
#[derive(Clone)]
struct Programs {
    frost: ffi::types::GLuint,
    glass: GlesTexProgram,
}

/// The corners of a picture, for the one quad that covers it.
static QUAD: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];

const QUAD_SHADER: &str = "#version 100
attribute vec2 at;
varying vec2 v_coords;
void main() {
    v_coords = at;
    gl_Position = vec4(at * 2.0 - 1.0, 0.0, 1.0);
}
";

/// The programs on this renderer's context, made the first time. None where
/// they cannot be (OpenGL ES 2 cannot shrink a framebuffer): the frost is made
/// at full size there.
fn programs(renderer: &mut GlesRenderer) -> Option<Programs> {
    thread_local! {
        static MADE: std::cell::RefCell<Vec<(Ctx, Option<Programs>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let now = ctx(renderer);
    if let Some(p) = MADE.with_borrow(|m| m.iter().find(|(c, _)| *c == now).map(|(_, p)| p.clone())) {
        return p;
    }
    let made = make_programs(renderer).inspect_err(|e| tracing::warn!("frost: made at full size: {e}")).ok();
    MADE.with_borrow_mut(|m| {
        // A context lost to a GPU hang never comes back.
        if m.len() >= 8 {
            m.remove(0);
        }
        m.push((now, made.clone()));
    });
    made
}

fn make_programs(renderer: &mut GlesRenderer) -> Result<Programs, String> {
    use smithay::backend::renderer::gles::{UniformName, UniformType};
    let frost = renderer
        .with_context(|gl| {
            // SAFETY: GL calls in the current context, on objects made here;
            // the strings outlive the calls they are given to.
            unsafe {
                let mut major = 0;
                gl.GetIntegerv(ffi::MAJOR_VERSION, &mut major);
                // ES 2 does not know the question.
                while gl.GetError() != ffi::NO_ERROR {}
                if major < 3 {
                    return Err("this is OpenGL ES 2".to_string());
                }
                let program = gl.CreateProgram();
                let mut good = 1;
                for (kind, text) in
                    [(ffi::VERTEX_SHADER, QUAD_SHADER), (ffi::FRAGMENT_SHADER, vergence_render::blur::FROST_SHADER)]
                {
                    let shader = gl.CreateShader(kind);
                    gl.ShaderSource(shader, 1, &text.as_ptr().cast(), &(text.len() as i32));
                    gl.CompileShader(shader);
                    let mut one = 0;
                    gl.GetShaderiv(shader, ffi::COMPILE_STATUS, &mut one);
                    good &= one;
                    gl.AttachShader(program, shader);
                    gl.DeleteShader(shader);
                }
                gl.BindAttribLocation(program, 0, c"at".as_ptr());
                gl.LinkProgram(program);
                let mut linked = 0;
                gl.GetProgramiv(program, ffi::LINK_STATUS, &mut linked);
                if good & linked == 0 {
                    gl.DeleteProgram(program);
                    return Err("the shader did not compile".to_string());
                }
                Ok(program)
            }
        })
        .map_err(|e| e.to_string())??;
    let glass = renderer
        .compile_custom_texture_shader(
            vergence_render::blur::GLASS_SHADER,
            &[
                UniformName::new("texel", UniformType::_2f),
                UniformName::new("corner", UniformType::_1f),
                UniformName::new("bottom", UniformType::_1f),
            ],
        )
        .map_err(|e| e.to_string())?;
    Ok(Programs { frost, glass })
}

impl Small {
    /// The region `from` (x, y, width, height in the framebuffer's own rows)
    /// shrunk through the steps, and the last frosted into `into`.
    ///
    /// # Safety
    /// In the context the textures and the program were made on, with the
    /// framebuffer to read bound.
    unsafe fn make(&self, gl: &ffi::Gles2, from: [i32; 4], into: &GlesTexture) {
        use smithay::backend::renderer::Texture;
        // SAFETY: as the caller promises; what Smithay counts on (the
        // framebuffers, the viewport, scissor, blending) is put back after.
        unsafe {
            let (mut draw, mut read, mut viewport) = (0, 0, [0i32; 4]);
            gl.GetIntegerv(ffi::DRAW_FRAMEBUFFER_BINDING, &mut draw);
            gl.GetIntegerv(ffi::READ_FRAMEBUFFER_BINDING, &mut read);
            gl.GetIntegerv(ffi::VIEWPORT, viewport.as_mut_ptr());
            let (scissor, blend) = (gl.IsEnabled(ffi::SCISSOR_TEST), gl.IsEnabled(ffi::BLEND));
            gl.Disable(ffi::SCISSOR_TEST);
            gl.Disable(ffi::BLEND);
            let mut buffers = [0; 2];
            gl.GenFramebuffers(2, buffers.as_mut_ptr());
            let attach = |to: u32, t: &GlesTexture| {
                gl.FramebufferTexture2D(to, ffi::COLOR_ATTACHMENT0, ffi::TEXTURE_2D, t.tex_id(), 0)
            };
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, draw as u32);
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, buffers[0]);
            let [x, y, w, h] = from;
            let mut size = [x, y, x + w, y + h];
            for (i, step) in self.steps.iter().enumerate() {
                attach(ffi::DRAW_FRAMEBUFFER, step);
                // What is past the screen's edge is not copied: clear, which
                // the frost shows as its tint.
                gl.ClearColor(0.0, 0.0, 0.0, 0.0);
                gl.Clear(ffi::COLOR_BUFFER_BIT);
                let (sw, sh) = (step.width() as i32, step.height() as i32);
                // Half each way: each pixel is the four it covers.
                gl.BlitFramebuffer(
                    size[0],
                    size[1],
                    size[2],
                    size[3],
                    0,
                    0,
                    sw,
                    sh,
                    ffi::COLOR_BUFFER_BIT,
                    ffi::LINEAR,
                );
                size = [0, 0, sw, sh];
                if i + 1 < self.steps.len() {
                    gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, buffers[1]);
                    attach(ffi::READ_FRAMEBUFFER, step);
                }
            }
            if let Some(last) = self.steps.last() {
                attach(ffi::DRAW_FRAMEBUFFER, into);
                gl.Viewport(0, 0, size[2], size[3]);
                gl.UseProgram(self.programs.frost);
                gl.ActiveTexture(ffi::TEXTURE0);
                gl.BindTexture(ffi::TEXTURE_2D, last.tex_id());
                for (what, how) in [
                    (ffi::TEXTURE_MIN_FILTER, ffi::LINEAR),
                    (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR),
                    // Past its edge what is inside again, mirrored: a line of
                    // text cut by the edge is not smeared along it.
                    (ffi::TEXTURE_WRAP_S, ffi::MIRRORED_REPEAT),
                    (ffi::TEXTURE_WRAP_T, ffi::MIRRORED_REPEAT),
                ] {
                    gl.TexParameteri(ffi::TEXTURE_2D, what, how as i32);
                }
                let at = |name: &std::ffi::CStr| gl.GetUniformLocation(self.programs.frost, name.as_ptr());
                let l = &self.look;
                gl.Uniform1i(at(c"tex"), 0);
                gl.Uniform1f(at(c"alpha"), 1.0);
                gl.Uniform2f(at(c"texel"), 1.0 / size[2] as f32, 1.0 / size[3] as f32);
                gl.Uniform1f(at(c"radius"), self.radius);
                gl.Uniform4f(at(c"tint"), l.tint[0], l.tint[1], l.tint[2], l.strength);
                gl.Uniform3f(at(c"ink"), l.ink[0], l.ink[1], l.ink[2]);
                gl.Uniform1f(at(c"need"), l.need);
                gl.Uniform1f(at(c"cap"), if l.cap { 1.0 } else { 0.0 });
                // The others (corner, invert, split, clear, level) stay 0: this
                // program is used for nothing else.
                gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
                gl.EnableVertexAttribArray(0);
                gl.VertexAttribDivisor(0, 0);
                gl.VertexAttribPointer(0, 2, ffi::FLOAT, ffi::FALSE, 0, QUAD.as_ptr().cast());
                gl.DrawArrays(ffi::TRIANGLE_STRIP, 0, 4);
                gl.DisableVertexAttribArray(0);
                gl.BindTexture(ffi::TEXTURE_2D, into.tex_id());
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE as i32);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE as i32);
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            }
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, draw as u32);
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, read as u32);
            gl.DeleteFramebuffers(2, buffers.as_ptr());
            gl.Viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            if scissor == ffi::TRUE {
                gl.Enable(ffi::SCISSOR_TEST);
            }
            if blend == ffi::TRUE {
                gl.Enable(ffi::BLEND);
            }
        }
    }
}

impl Backdrop {
    /// A backdrop frost over `dst` (physical pixels of the output), drawn
    /// with `program` (the frost's) into `texture` (dst's size).
    pub fn new(
        id: Id,
        commit: CommitCounter,
        dst: Rectangle<i32, Physical>,
        texture: GlesTexture,
        program: GlesTexProgram,
        look: &Look,
    ) -> Backdrop {
        let (w, h) = (dst.size.w.max(1) as f32, dst.size.h.max(1) as f32);
        let uniforms = vec![
            Uniform::new("texel", UniformValue::_2f(1.0 / w, 1.0 / h)),
            Uniform::new("radius", UniformValue::_1f(look.radius)),
            Uniform::new("tint", UniformValue::_4f(look.tint[0], look.tint[1], look.tint[2], look.strength)),
            Uniform::new("ink", UniformValue::_3f(look.ink[0], look.ink[1], look.ink[2])),
            Uniform::new("need", UniformValue::_1f(look.need)),
            Uniform::new("corner", UniformValue::_1f(look.corner)),
            Uniform::new("bottom", UniformValue::_1f(if look.bottom { 1.0 } else { 0.0 })),
            // Said every time: a program's uniforms keep their last value, and a
            // native bar may have inverted (decor.rs).
            Uniform::new("invert", UniformValue::_1f(0.0)),
            Uniform::new("cap", UniformValue::_1f(if look.cap { 1.0 } else { 0.0 })),
            // Set every time: a program keeps the last value given (a sidebar
            // window's split or a glass strip's clear would carry over).
            Uniform::new("split", UniformValue::_1f(0.0)),
            Uniform::new("clear", UniformValue::_1f(0.0)),
            Uniform::new("level", UniformValue::_1f(if look.level { 1.0 } else { 0.0 })),
        ];
        Backdrop { id, commit, dst, texture, program, uniforms, small: None }
    }

    /// The same made small, into `texture` (the last of `steps`' size).
    fn small(mut self, steps: Vec<GlesTexture>, programs: Programs, look: &Look, shrink: i32) -> Backdrop {
        self.uniforms.retain(|u| matches!(&*u.name, "texel" | "corner" | "bottom"));
        self.program = programs.glass.clone();
        self.small = Some(Small { steps, programs, look: *look, radius: look.radius / shrink as f32 });
        self
    }
}

impl Element for Backdrop {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.dst
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        use smithay::backend::renderer::Texture;
        Rectangle::from_size((self.texture.width() as f64, self.texture.height() as f64).into())
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        1.0
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl RenderElement<GlesRenderer> for Backdrop {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let turn = if rows_from_top(frame) { Transform::Normal } else { Transform::Flipped180 };
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            turn,
            1.0,
            Some(&self.program),
            &self.uniforms,
        )
    }

    fn capture_framebuffer(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        _cache: &UserDataMap,
    ) -> Result<(), GlesError> {
        let texture = self.texture.tex_id();
        let from_top = rows_from_top(frame);
        frame.with_context(|gl| {
            // SAFETY: GL calls in the frame's own context on a texture we made
            // of dst's size; the binding is put back to none after.
            unsafe {
                let mut viewport = [0i32; 4];
                gl.GetIntegerv(ffi::VIEWPORT, viewport.as_mut_ptr());
                let top = viewport[1] + viewport[3];
                let y = if from_top { viewport[1] + dst.loc.y } else { top - dst.loc.y - dst.size.h };
                if let Some(small) = &self.small {
                    small.make(gl, [dst.loc.x, y, dst.size.w, dst.size.h], &self.texture);
                    return;
                }
                gl.BindTexture(ffi::TEXTURE_2D, texture);
                // Past its edge what is inside again, not the other side's colors.
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_S, ffi::MIRRORED_REPEAT as i32);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_T, ffi::MIRRORED_REPEAT as i32);
                gl.CopyTexSubImage2D(ffi::TEXTURE_2D, 0, 0, 0, dst.loc.x, y, dst.size.w, dst.size.h);
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            }
        })
    }
}

/// Whether this frame's framebuffer rows run from the output's top (into a
/// texture, as a screenshot is drawn) rather than from its bottom (the
/// screen): read from the frame's projection, whose vertical scale is
/// negative when the output's top is the framebuffer's last row. (The
/// frame's transformation says Normal either way.)
fn rows_from_top(frame: &GlesFrame<'_, '_>) -> bool {
    frame.projection()[4] > 0.0
}

/// A surface's frost texture, kept while its size holds: the element's id,
/// the texture its capture goes into, and its commit, moved on whenever the
/// texture is new. (Smithay captures what is behind a framebuffer effect when
/// that changed, or when the element reports damage of its own; a menu that
/// opens over a still desktop changes nothing behind it, so without the new
/// commit its texture stayed empty: a menu and a Wayland
/// bar frosted only their tint.)
/// The element's id, its texture, its commit, and the look it was last
/// drawn with: a new look (the dock's opacity, the Frost step, light or
/// dark) is a new commit, or the screen kept the old frost until something
/// behind it changed (the dock's opacity slider seemed to do nothing).
pub type Slot = Option<(Id, Textures, CommitCounter, Look, Ctx)>;

/// The region's size and how much smaller its frost is made, the texture that
/// is drawn, and those it is shrunk through.
pub struct Textures {
    size: (i32, i32),
    shrink: i32,
    drawn: GlesTexture,
    steps: Vec<GlesTexture>,
}

impl Textures {
    fn new(renderer: &mut GlesRenderer, size: (i32, i32), shrink: i32) -> Result<Textures, GlesError> {
        use smithay::backend::{allocator::Fourcc, renderer::Offscreen};
        let mut make = |by: i32| {
            let size = ((size.0 + by - 1) / by, (size.1 + by - 1) / by);
            Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, size.into())
        };
        let drawn = make(shrink)?;
        let steps = [2, 4].into_iter().filter(|by| *by <= shrink).map(make).collect::<Result<_, _>>()?;
        Ok(Textures { size, shrink, drawn, steps })
    }
}

/// The GL context a texture or program was made on. After a GPU hang the
/// server draws with a new context (drm.rs renew_renderer); everything made on
/// the old one is dead there (textures warn "from different renderer context",
/// programs fail glUseProgram), so each cache keeps the context its things were
/// made on and makes them again when it differs (without it: windows
/// flashing and the desktop's icons gone after a hang).
pub type Ctx = smithay::backend::renderer::ContextId<GlesTexture>;

/// The renderer's context now.
pub fn ctx(renderer: &GlesRenderer) -> Ctx {
    use smithay::backend::renderer::Renderer;
    renderer.context_id()
}

/// The backdrop frost over `dst` for a surface whose texture is kept in
/// `slot` (made or remade here when the size changed). None if the texture
/// cannot be made.
pub fn element(
    renderer: &mut GlesRenderer,
    slot: &mut Slot,
    dst: Rectangle<i32, Physical>,
    program: GlesTexProgram,
    look: &Look,
) -> Option<Backdrop> {
    let programs = if look.level { None } else { programs(renderer) };
    element_by(renderer, slot, dst, program, look, programs)
}

/// As [`element`], made small with `programs`, or at full size.
fn element_by(
    renderer: &mut GlesRenderer,
    slot: &mut Slot,
    dst: Rectangle<i32, Physical>,
    program: GlesTexProgram,
    look: &Look,
    programs: Option<Programs>,
) -> Option<Backdrop> {
    // A picture that leaves a private window out has textures of its own: the
    // screen's hold that window blurred, and would be left holding its mask.
    let mut apart = None;
    let slot = if crate::native::masks() { &mut apart } else { slot };
    let shrink = if programs.is_some() { vergence_render::blur::shrink(look.radius) } else { 1 };
    if dst.size.w <= 0 || dst.size.h <= 0 {
        return None;
    }
    let now = ctx(renderer);
    let fresh = slot
        .as_ref()
        .is_none_or(|(_, t, _, _, c)| t.size != (dst.size.w, dst.size.h) || t.shrink != shrink || *c != now);
    if fresh {
        match Textures::new(renderer, (dst.size.w, dst.size.h), shrink) {
            Ok(t) => {
                let (id, mut commit) =
                    slot.take().map_or_else(|| (Id::new(), CommitCounter::default()), |(id, _, c, ..)| (id, c));
                commit.increment();
                *slot = Some((id, t, commit, *look, now));
            }
            Err(e) => {
                tracing::warn!("frost: no texture for {dst:?}: {e:?}");
                return None;
            }
        }
    }
    if let Some((_, _, commit, was, _)) = slot.as_mut()
        && *was != *look
    {
        commit.increment();
        *was = *look;
    }
    let (id, t, commit, ..) = slot.as_ref()?;
    let e = Backdrop::new(id.clone(), *commit, dst, t.drawn.clone(), program, look);
    Some(match programs {
        Some(p) if shrink > 1 => e.small(t.steps.clone(), p, look, shrink),
        _ => e,
    })
}

/// sRGB 0-255 as 0-1, for a look.
pub fn unit(c: vergence_look::Rgb) -> [f32; 3] {
    [c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0]
}

/// The shade over a window a dialog blocks, for one that draws its own frame:
/// black wherever its picture is, as much as the picture is there. A shadow or
/// round corners in the picture keep their shape (a plain rectangle showed as
/// a dark box round the window).
pub const SHADE_SHADER: &str = r#"#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision mediump float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
varying vec2 v_coords;

void main() {
#if defined(NO_ALPHA)
    float there = 1.0;
#else
    float there = texture2D(tex, v_coords).a;
#endif
    gl_FragColor = vec4(0.0, 0.0, 0.0, there * alpha);
}
"#;

/// A window's surface drawn as its shade (SHADE_SHADER), as dark as the
/// surface element's own alpha.
pub struct Shade {
    id: Id,
    surface: WaylandSurfaceRenderElement<GlesRenderer>,
    program: GlesTexProgram,
}

impl Shade {
    pub fn new(surface: WaylandSurfaceRenderElement<GlesRenderer>, program: GlesTexProgram) -> Shade {
        // Its own id: the surface itself is drawn too, behind it.
        Shade { id: surface.id().namespaced(1), surface, program }
    }
}

impl Element for Shade {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.surface.current_commit()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.surface.geometry(scale)
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.surface.src()
    }

    fn transform(&self) -> Transform {
        self.surface.transform()
    }

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        self.surface.damage_since(scale, commit)
    }
}

impl RenderElement<GlesRenderer> for Shade {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        frame.override_default_tex_program(self.program.clone(), Vec::new());
        let drawn = RenderElement::<GlesRenderer>::draw(&self.surface, frame, src, dst, damage, &[], cache);
        frame.clear_tex_program_override();
        drawn
    }
}

/// A texture drawn through one of our shader programs (the frost of a
/// window's own top strip, a picture with rounded corners), with an id that
/// stays the window's and a commit that moves only when the picture, its
/// place or the shader's numbers change. Smithay's own TextureShaderElement
/// takes a new id each time it is made: every frame looked new, so the
/// screen was drawn again at every refresh (25% of a core while idle).
/// A commit and what it changed in the element's pixels (None: all of it).
type Changed = (CommitCounter, Option<Vec<Rectangle<i32, Physical>>>);

pub struct Shaded {
    id: Id,
    commit: CommitCounter,
    /// What each recent commit changed, in the element's own pixels (None:
    /// all of it); older commits than these: all of it.
    history: Vec<Changed>,
    dst: Rectangle<i32, Physical>,
    src: Rectangle<f64, BufferCoords>,
    texture: GlesTexture,
    program: GlesTexProgram,
    uniforms: Vec<Uniform<'static>>,
    solid: Vec<Rectangle<i32, Physical>>,
}

/// What a window keeps for one Shaded element: its id, its commit, and what
/// it was last made of (to know when to move the commit).
#[derive(Default)]
pub struct ShadedSlot {
    id: Option<Id>,
    commit: CommitCounter,
    last: u64,
    /// The same without the picture's serial: whether only the picture changed.
    place: u64,
    /// The picture serial last made of.
    content: u64,
    history: std::collections::VecDeque<Changed>,
}

impl Shaded {
    /// `texture` drawn from `src` (its pixels) to `dst` (the output's).
    /// `content` changes with what the texture holds (a native window's
    /// picture serial): the texture's own number may be the same for a new
    /// picture, GL reusing a freed one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        slot: &mut ShadedSlot,
        dst: Rectangle<i32, Physical>,
        src: Rectangle<f64, BufferCoords>,
        texture: GlesTexture,
        content: u64,
        program: GlesTexProgram,
        uniforms: Vec<Uniform<'static>>,
    ) -> Shaded {
        Shaded::new_damaged(slot, dst, src, texture, content, |_| None, program, uniforms)
    }

    /// As [`Shaded::new`], with what changed in the picture since an
    /// earlier one: `since(serial)` gives the picture's pixel rectangles
    /// changed since the picture with that serial (None: unknown, all of it).
    /// When only the picture changed, just that is drawn again.
    #[allow(clippy::too_many_arguments)]
    pub fn new_damaged(
        slot: &mut ShadedSlot,
        dst: Rectangle<i32, Physical>,
        src: Rectangle<f64, BufferCoords>,
        texture: GlesTexture,
        content: u64,
        since: impl FnOnce(u64) -> Option<Vec<[i32; 4]>>,
        program: GlesTexProgram,
        uniforms: Vec<Uniform<'static>>,
    ) -> Shaded {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            dst.loc.x,
            dst.loc.y,
            dst.size.w,
            dst.size.h,
            src.loc.x.to_bits(),
            src.loc.y.to_bits(),
            src.size.w.to_bits(),
            src.size.h.to_bits(),
        )
            .hash(&mut h);
        for u in &uniforms {
            u.name.hash(&mut h);
            format!("{:?}", u.value).hash(&mut h);
        }
        let place = h.finish();
        (texture.tex_id(), content).hash(&mut h);
        let made = h.finish();
        if slot.last != made {
            // Only the picture changed, and what changed in it is known: that
            // part, in the element's pixels; anything else: all of it.
            let damage = (slot.place == place && slot.content != 0 && content != 0)
                .then(|| since(slot.content))
                .flatten()
                .map(|rects| {
                    let (sx, sy) = (dst.size.w as f64 / src.size.w.max(1.0), dst.size.h as f64 / src.size.h.max(1.0));
                    rects
                        .iter()
                        .filter_map(|[x, y, w, h]| {
                            let x0 = ((*x as f64 - src.loc.x) * sx).floor() as i32;
                            let y0 = ((*y as f64 - src.loc.y) * sy).floor() as i32;
                            let x1 = (((*x + *w) as f64 - src.loc.x) * sx).ceil() as i32;
                            let y1 = (((*y + *h) as f64 - src.loc.y) * sy).ceil() as i32;
                            let (x0, y0) = (x0.max(0), y0.max(0));
                            let (x1, y1) = (x1.min(dst.size.w), y1.min(dst.size.h));
                            (x1 > x0 && y1 > y0).then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
                        })
                        .collect::<Vec<_>>()
                });
            slot.last = made;
            slot.place = place;
            slot.content = content;
            slot.commit.increment();
            slot.history.push_back((slot.commit, damage));
            while slot.history.len() > 8 {
                slot.history.pop_front();
            }
        }
        let id = slot.id.get_or_insert_with(Id::new).clone();
        Shaded {
            id,
            commit: slot.commit,
            history: slot.history.iter().cloned().collect(),
            dst,
            src,
            texture,
            program,
            uniforms,
            solid: Vec::new(),
        }
    }

    /// Nothing behind it shows through but at its edges (a pixel there may be
    /// part covered) and in its corners, `corner` pixels round: the renderer
    /// draws nothing behind the rest.
    pub fn solid(mut self, corner: i32) -> Shaded {
        self.solid = solid_parts(self.dst.size, corner);
        self
    }
}

/// The parts of a picture of `size` pixels with corners `corner` round that
/// cover whatever is behind them ([`Shaded::solid`]), from its own corner.
fn solid_parts(size: smithay::utils::Size<i32, Physical>, corner: i32) -> Vec<Rectangle<i32, Physical>> {
    const EDGE: i32 = 2;
    let c = corner.max(EDGE);
    let part = |x: i32, y0: i32, y1: i32| {
        (size.w > 2 * x && y1 > y0).then(|| Rectangle::new((x, y0).into(), (size.w - 2 * x, y1 - y0).into()))
    };
    if size.h <= 2 * c {
        return Vec::new();
    }
    [part(c, EDGE, c), part(EDGE, c, size.h - c), part(c, size.h - c, size.h - EDGE)].into_iter().flatten().collect()
}

impl Element for Shaded {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.dst
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.src
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        let all = || DamageSet::from_slice(&[Rectangle::from_size(self.geometry(scale).size)]);
        let Some(since) = commit else { return all() };
        if since == self.commit {
            return DamageSet::default();
        }
        // Every commit after `since` must be in the history, each with its
        // part known; otherwise all of it.
        let after: Vec<_> = self.history.iter().filter(|(c, _)| *c > since).collect();
        if after.is_empty() || self.commit.distance(Some(since)) != Some(after.len()) {
            return all();
        }
        let mut out = Vec::new();
        for (_, d) in after {
            match d {
                Some(rects) => out.extend(rects.iter().copied()),
                None => return all(),
            }
        }
        DamageSet::from_slice(&out)
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&self.solid)
    }

    fn alpha(&self) -> f32 {
        1.0
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for Shaded {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
            Some(&self.program),
            &self.uniforms,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer};

    /// A renderer on this machine's GPU; None without one.
    fn renderer() -> Option<GlesRenderer> {
        use smithay::backend::{allocator::gbm::GbmDevice, egl};
        let card = std::fs::File::options().read(true).write(true).open("/dev/dri/renderD128").ok()?;
        let gbm = GbmDevice::new(card).ok()?;
        // SAFETY: the display and the context are this test's alone.
        unsafe {
            let display = egl::EGLDisplay::new(gbm).ok()?;
            GlesRenderer::new(egl::EGLContext::new(&display).ok()?).ok()
        }
    }

    fn frost_program(r: &mut GlesRenderer) -> GlesTexProgram {
        use smithay::backend::renderer::gles::{UniformName, UniformType};
        let mut names = vec![
            UniformName::new("texel", UniformType::_2f),
            UniformName::new("tint", UniformType::_4f),
            UniformName::new("ink", UniformType::_3f),
        ];
        for n in ["radius", "need", "corner", "bottom", "invert", "split", "cap", "clear", "level"] {
            names.push(UniformName::new(n, UniformType::_1f));
        }
        r.compile_custom_texture_shader(vergence_render::blur::FROST_SHADER, &names).expect("the frost shader")
    }

    fn look(radius: f32, need: f32) -> Look {
        Look {
            tint: [0.2, 0.22, 0.25],
            strength: if need > 0.0 { 0.5 } else { 0.0 },
            ink: [0.92, 0.92, 0.92],
            need,
            radius,
            corner: 16.0,
            bottom: true,
            cap: false,
            level: false,
        }
    }

    /// A page of lines and words, reddish at the top and bluish at the foot,
    /// under the frosts of `over`, small or not: its pixels, from the top.
    fn drawn(
        r: &mut GlesRenderer,
        size: (i32, i32),
        turn: Transform,
        over: &[(Rectangle<i32, Physical>, Look)],
        small: bool,
    ) -> Vec<u8> {
        let program = frost_program(r);
        let small = small.then(|| programs(r).expect("OpenGL ES 3"));
        let mut slots: Vec<Slot> = over.iter().map(|_| None).collect();
        let glass: Vec<Backdrop> = over
            .iter()
            .zip(&mut slots)
            .map(|((dst, l), s)| element_by(r, s, *dst, program.clone(), l, small.clone()).unwrap())
            .collect();
        let mut into: GlesTexture =
            r.create_buffer(smithay::backend::allocator::Fourcc::Abgr8888, (size.0, size.1).into()).unwrap();
        let mut target = r.bind(&mut into).unwrap();
        let mut frame = r.render(&mut target, size.into(), turn).unwrap();
        let whole = Rectangle::from_size(size.into());
        frame.clear(Color32F::new(0.9, 0.9, 0.88, 1.0), &[whole]).unwrap();
        for y in (0..size.1).step_by(20) {
            for x in (0..size.0).step_by(45) {
                let c =
                    if y < size.1 / 2 { Color32F::new(0.7, 0.1, 0.1, 1.0) } else { Color32F::new(0.1, 0.1, 0.7, 1.0) };
                let word = Rectangle::new((x, y).into(), (10 + (x * 7 + y) % 30, 9).into());
                frame.draw_solid(word, &[Rectangle::from_size(word.size)], c).unwrap();
            }
        }
        for g in &glass {
            g.capture_framebuffer(&mut frame, g.src(), g.dst, &UserDataMap::new()).unwrap();
            g.draw(&mut frame, g.src(), g.dst, &[Rectangle::from_size(g.dst.size)], &[], None).unwrap();
        }
        let from_top = rows_from_top(&frame);
        let mut px = vec![0u8; (size.0 * size.1 * 4) as usize];
        frame
            // SAFETY: the buffer holds the whole framebuffer.
            .with_context(|gl| unsafe {
                gl.ReadPixels(0, 0, size.0, size.1, ffi::RGBA, ffi::UNSIGNED_BYTE, px.as_mut_ptr().cast());
                assert_eq!(gl.GetError(), ffi::NO_ERROR);
            })
            .unwrap();
        let _ = frame.finish().unwrap();
        if !from_top {
            px = px.chunks_exact((size.0 * 4) as usize).rev().flatten().copied().collect();
        }
        px
    }

    /// Made small, the frost looks as it does made at full size, whichever way
    /// up the framebuffer is, one over another, and past the screen's edge.
    #[test]
    fn a_frost_made_small_looks_the_same() {
        let Some(mut r) = renderer() else { return };
        if programs(&mut r).is_none() {
            return;
        }
        let size = (801, 603);
        for (turn, radius, need) in [
            (Transform::Normal, 20.0, 0.0),
            (Transform::Flipped180, 20.0, 0.0),
            (Transform::Normal, 12.0, 7.0),
            (Transform::Flipped180, 7.0, 7.0),
        ] {
            let l = look(radius, need);
            let over = [
                (Rectangle::new((40, 50).into(), (500, 480).into()), l),
                (Rectangle::new((301, 203).into(), (450, 390).into()), l),
            ];
            let (full, small) = (drawn(&mut r, size, turn, &over, false), drawn(&mut r, size, turn, &over, true));
            let far: Vec<u8> = full.iter().zip(&small).map(|(a, b)| a.abs_diff(*b)).collect();
            let mean = far.iter().map(|d| *d as f64).sum::<f64>() / far.len() as f64;
            let (at, worst) = far.iter().enumerate().max_by_key(|(_, d)| **d).unwrap();
            let at = (at as i32 / 4 % size.0, at as i32 / 4 / size.0);
            println!("{turn:?} reach {radius} need {need}: mean {mean:.2}, worst {worst} at {at:?}");
            // Up to a few steps apart all over: at full size the few samples leave a speckle.
            assert!(mean < 3.5 && *worst < 60, "{turn:?} reach {radius} need {need}: mean {mean:.2}, worst {worst}");
            // And it is a frost at all: not the page as it was.
            let bare = drawn(&mut r, size, turn, &[], true);
            let changed = bare.iter().zip(&small).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / far.len() as f64;
            assert!(changed > 10.0, "{turn:?}: {changed:.1}");
        }
        let past = [(Rectangle::new((-60, 500).into(), (400, 300).into()), look(20.0, 0.0))];
        drawn(&mut r, size, Transform::Normal, &past, true);
    }

    /// What frosted windows over a moving page cost this GPU, at full size and
    /// small: `cargo test -p vergence-server --release -- --ignored --nocapture what_the_frost_costs`.
    #[test]
    #[ignore = "a measurement"]
    fn what_the_frost_costs() {
        let Some(mut r) = renderer() else { return };
        let program = frost_program(&mut r);
        let small = programs(&mut r);
        let at = |x: i32, y: i32, w: i32, h: i32| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        let (little, big, term) = (at(900, 700, 1940, 1470), at(900, 100, 2485, 2590), at(300, 60, 2410, 2770));
        let size = (5120, 2880);
        let mut into: GlesTexture =
            r.create_buffer(smithay::backend::allocator::Fourcc::Abgr8888, size.into()).unwrap();
        for (what, over) in [
            ("no glass", vec![]),
            ("1940x1470", vec![little]),
            ("2485x2590", vec![big]),
            ("the whole screen", vec![at(0, 0, 5120, 2880)]),
            ("2410x2770 and 1940x1470 over it", vec![term, little]),
            ("2410x2770 and 2485x2590 over it", vec![term, big]),
        ] {
            for (how, p) in [("full", None), ("small", small.clone())] {
                let mut slots: Vec<Slot> = over.iter().map(|_| None).collect();
                let mut times = Vec::new();
                for i in 0..80 {
                    let glass: Vec<Backdrop> = over
                        .iter()
                        .zip(&mut slots)
                        .map(|(dst, s)| {
                            element_by(&mut r, s, *dst, program.clone(), &look(20.0, 0.0), p.clone()).unwrap()
                        })
                        .collect();
                    let mut target = r.bind(&mut into).unwrap();
                    let began = std::time::Instant::now();
                    let mut frame = r.render(&mut target, size.into(), Transform::Normal).unwrap();
                    let c = (i % 10) as f32 / 10.0;
                    frame.clear(Color32F::new(c, 0.5, 0.5, 1.0), &[Rectangle::from_size(size.into())]).unwrap();
                    for g in &glass {
                        g.capture_framebuffer(&mut frame, g.src(), g.dst, &UserDataMap::new()).unwrap();
                        g.draw(&mut frame, g.src(), g.dst, &[Rectangle::from_size(g.dst.size)], &[], None).unwrap();
                    }
                    // SAFETY: waits for what was drawn.
                    frame.with_context(|gl| unsafe { gl.Finish() }).unwrap();
                    let _ = frame.finish().unwrap();
                    times.push(began.elapsed().as_secs_f64() * 1000.0);
                }
                times.sort_by(f64::total_cmp);
                println!("{what}, {how}: {:.2} ms (middle of 80), {:.2} at best", times[40], times[0]);
            }
        }
    }

    #[test]
    fn a_solid_picture_leaves_out_its_edges_and_corners() {
        let parts = solid_parts((100, 80).into(), 10);
        let covered = |x: i32, y: i32| parts.iter().filter(|r| r.contains((x, y))).count();
        for (x, y) in [(0, 40), (1, 40), (98, 40), (50, 1), (50, 78), (9, 9), (90, 9), (9, 70), (90, 70)] {
            assert_eq!(covered(x, y), 0, "{x} {y}");
        }
        for (x, y) in [(2, 10), (97, 69), (10, 2), (89, 77), (50, 40)] {
            assert_eq!(covered(x, y), 1, "{x} {y}");
        }
        assert!(solid_parts((100, 20).into(), 10).is_empty());
        assert_eq!(solid_parts((10, 10).into(), 0).len(), 1);
    }
}
