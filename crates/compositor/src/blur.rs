//! Blurs what is behind translucent windows and panels, in the "dual Kawase" way: the picture is
//! made smaller and larger again a few times, with a few samples each time.

use std::cell::RefCell;
use std::rc::Rc;

use smithay::backend::renderer::gles::{GlesError, GlesRenderer, GlesTexture, ffi};
use smithay::utils::{Buffer, Size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    /// How far apart the samples are, in pixels.
    pub(crate) size: f32,
    pub(crate) passes: usize,
    pub(crate) noise: f32,
    pub(crate) contrast: f32,
    pub(crate) brightness: f32,
    pub(crate) vibrancy: f32,
}

impl Settings {
    /// How far away something can still color a pixel visibly.
    pub(crate) fn reach(&self) -> i32 {
        (self.size.max(1.) * ((1 << self.passes) - 1) as f32) as i32
    }
}

/// Programs of our own, since Smithay has none for more than one input.
#[derive(Debug)]
pub(crate) struct Programs {
    down: Program,
    up: Program,
    vertices: u32,
}

#[derive(Debug)]
struct Program {
    id: u32,
    pixel: i32,
    spread: i32,
    contrast: i32,
    vibrancy: i32,
}

/// The blurred picture behind one thing. It is made again only when what is behind changes.
#[derive(Debug, Default)]
pub(crate) struct Frost {
    levels: Vec<Level>,
    /// What the picture was made from.
    pub(crate) of: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct Level {
    pub(crate) texture: GlesTexture,
    pub(crate) target: u32,
    pub(crate) size: (i32, i32),
}

thread_local! {
    /// Framebuffers whose glass is gone. They can be deleted only while the GPU is ours.
    static LEFT: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

impl Drop for Level {
    fn drop(&mut self) {
        LEFT.with_borrow_mut(|all| all.push(self.target));
    }
}

/// Deletes what glass that is gone left behind.
pub(crate) fn clean(renderer: &mut GlesRenderer) {
    let left = LEFT.with_borrow_mut(std::mem::take);
    if !left.is_empty() {
        let _ = renderer.with_context(|gl| {
            // SAFETY: these are ours and nothing draws into them any more.
            unsafe { gl.DeleteFramebuffers(left.len() as i32, left.as_ptr()) }
        });
    }
}

pub(crate) type SharedFrost = Rc<RefCell<Frost>>;

impl Programs {
    /// `None` when the GPU is too old for it. Windows are clear then.
    pub(crate) fn new(renderer: &mut GlesRenderer) -> Option<Programs> {
        let made = renderer.with_context(|gl| {
            // SAFETY: the context is current; the programs live as long as it does.
            unsafe {
                let mut major = 0;
                gl.GetIntegerv(ffi::MAJOR_VERSION, &raw mut major);
                if gl.GetError() != ffi::NO_ERROR || major < 3 {
                    return Err("it has no OpenGL ES 3".to_owned());
                }
                let mut vertices = 0;
                gl.GenVertexArrays(1, &raw mut vertices);
                Ok(Programs {
                    down: program(gl, include_str!("shaders/down.frag"))?,
                    up: program(gl, include_str!("shaders/up.frag"))?,
                    vertices,
                })
            }
        });
        match made {
            Ok(Ok(programs)) => Some(programs),
            Ok(Err(problem)) => {
                tracing::warn!("nothing is blurred on this GPU: {problem}");
                None
            }
            Err(problem) => {
                tracing::warn!("nothing is blurred: {problem}");
                None
            }
        }
    }
}

/// Compiles and links a program. An attribute `pos` gets the first place.
///
/// # Safety
/// The context of `gl` has to be current.
pub(crate) unsafe fn link(gl: &ffi::Gles2, vertex: &str, fragment: &str) -> Result<u32, String> {
    // SAFETY: as the caller promises; every text is passed with its length.
    unsafe {
        let id = gl.CreateProgram();
        for (kind, text) in [
            (ffi::VERTEX_SHADER, vertex),
            (ffi::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.CreateShader(kind);
            let len = text.len() as i32;
            gl.ShaderSource(shader, 1, &text.as_ptr().cast(), &raw const len);
            gl.CompileShader(shader);
            let mut ok = 0;
            gl.GetShaderiv(shader, ffi::COMPILE_STATUS, &raw mut ok);
            if ok == 0 {
                let mut log = vec![0u8; 1024];
                let mut len = 0;
                gl.GetShaderInfoLog(shader, 1024, &raw mut len, log.as_mut_ptr().cast());
                log.truncate(len.max(0) as usize);
                gl.DeleteShader(shader);
                gl.DeleteProgram(id);
                return Err(String::from_utf8_lossy(&log).into_owned());
            }
            gl.AttachShader(id, shader);
            gl.DeleteShader(shader);
        }
        gl.BindAttribLocation(id, 0, c"pos".as_ptr().cast());
        gl.LinkProgram(id);
        let mut ok = 0;
        gl.GetProgramiv(id, ffi::LINK_STATUS, &raw mut ok);
        if ok == 0 {
            gl.DeleteProgram(id);
            return Err("the shader doesn't link".into());
        }
        Ok(id)
    }
}

/// # Safety
/// The context of `gl` has to be current.
unsafe fn program(gl: &ffi::Gles2, fragment: &str) -> Result<Program, String> {
    // SAFETY: as the caller promises.
    unsafe {
        let id = link(gl, include_str!("shaders/full.vert"), fragment)?;
        let at = |name: &std::ffi::CStr| gl.GetUniformLocation(id, name.as_ptr().cast());
        Ok(Program {
            id,
            pixel: at(c"pixel"),
            spread: at(c"spread"),
            contrast: at(c"contrast"),
            vibrancy: at(c"vibrancy"),
        })
    }
}

impl Level {
    /// A picture that can be drawn into.
    pub(crate) fn new(renderer: &mut GlesRenderer, size: (i32, i32)) -> Result<Level, GlesError> {
        let (texture, target) = renderer.with_context(|gl| {
            // SAFETY: the context is current, and what is made goes with the `Level`.
            unsafe {
                let (mut texture, mut target, mut before) = (0, 0, 0);
                gl.GetIntegerv(ffi::FRAMEBUFFER_BINDING, &raw mut before);
                gl.GenTextures(1, &raw mut texture);
                gl.BindTexture(ffi::TEXTURE_2D, texture);
                gl.TexStorage2D(ffi::TEXTURE_2D, 1, ffi::RGBA8, size.0, size.1);
                for (what, to) in [
                    (ffi::TEXTURE_MIN_FILTER, ffi::LINEAR),
                    (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR),
                    (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE),
                    (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE),
                ] {
                    gl.TexParameteri(ffi::TEXTURE_2D, what, to as i32);
                }
                gl.BindTexture(ffi::TEXTURE_2D, 0);
                gl.GenFramebuffers(1, &raw mut target);
                gl.BindFramebuffer(ffi::FRAMEBUFFER, target);
                gl.FramebufferTexture2D(
                    ffi::FRAMEBUFFER,
                    ffi::COLOR_ATTACHMENT0,
                    ffi::TEXTURE_2D,
                    texture,
                    0,
                );
                gl.BindFramebuffer(ffi::FRAMEBUFFER, before as u32);
                (texture, target)
            }
        })?;
        let area = Size::<i32, Buffer>::from(size);
        // SAFETY: the texture was made in this context, and only Smithay deletes it now.
        let texture =
            unsafe { GlesTexture::from_raw(renderer, Some(ffi::RGBA8), true, texture, area) };
        Ok(Level {
            texture,
            target,
            size,
        })
    }
}

impl Frost {
    pub(crate) fn texture(&self) -> Option<&GlesTexture> {
        self.levels.first().map(|level| &level.texture)
    }

    /// Makes textures for an area of this size in pixels, if the ones there don't fit.
    pub(crate) fn fit(
        &mut self,
        renderer: &mut GlesRenderer,
        size: (i32, i32),
        passes: usize,
    ) -> Result<(), GlesError> {
        let wanted: Vec<(i32, i32)> = (1..=passes)
            .map(|level| ((size.0 >> level).max(1), (size.1 >> level).max(1)))
            .collect();
        if self
            .levels
            .iter()
            .map(|l| l.size)
            .eq(wanted.iter().copied())
        {
            return Ok(());
        }
        *self = Frost::default();
        for size in wanted {
            self.levels.push(Level::new(renderer, size)?);
        }
        Ok(())
    }

    /// Blurs `from` (x, y, width, height) of the picture that is being drawn.
    pub(crate) fn make(
        &mut self,
        gl: &ffi::Gles2,
        programs: &Programs,
        settings: Settings,
        from: (i32, i32, i32, i32),
        whole: (i32, i32),
    ) {
        let Some(first) = self.levels.first() else {
            return;
        };
        // SAFETY: the context is current, everything bound is ours, and what Smithay counts on is
        // put back at the end.
        unsafe {
            let mut target = 0;
            gl.GetIntegerv(ffi::FRAMEBUFFER_BINDING, &raw mut target);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.Disable(ffi::BLEND);
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, target as u32);
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, first.target);
            gl.BlitFramebuffer(
                from.0,
                from.1,
                from.0 + from.2,
                from.1 + from.3,
                0,
                0,
                first.size.0,
                first.size.1,
                ffi::COLOR_BUFFER_BIT,
                ffi::LINEAR,
            );
            gl.BindVertexArray(programs.vertices);
            gl.ActiveTexture(ffi::TEXTURE0);
            let passes = self.levels.len();
            let step = |program: &Program, from: usize, to: usize| {
                let (source, into) = (&self.levels[from], &self.levels[to]);
                gl.BindFramebuffer(ffi::FRAMEBUFFER, into.target);
                gl.Viewport(0, 0, into.size.0, into.size.1);
                gl.BindTexture(ffi::TEXTURE_2D, source.texture.tex_id());
                gl.UseProgram(program.id);
                // Half a pixel of the smaller picture on the way down, of the larger one back up.
                gl.Uniform2f(
                    program.pixel,
                    0.5 / into.size.0 as f32,
                    0.5 / into.size.1 as f32,
                );
                gl.Uniform1f(program.spread, settings.size.max(1.));
                gl.Uniform1f(
                    program.contrast,
                    if from == 0 { settings.contrast } else { 1. },
                );
                gl.Uniform1f(program.vibrancy, settings.vibrancy / passes as f32);
                gl.DrawArrays(ffi::TRIANGLES, 0, 3);
            };
            for level in 1..passes {
                step(&programs.down, level - 1, level);
            }
            for level in (1..passes).rev() {
                step(&programs.up, level, level - 1);
            }
            gl.BindVertexArray(0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, target as u32);
            gl.Viewport(0, 0, whole.0, whole.1);
            gl.Enable(ffi::SCISSOR_TEST);
            gl.Enable(ffi::BLEND);
            gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
        }
    }
}
