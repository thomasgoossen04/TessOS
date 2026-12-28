//! `decoration.screen_shader`: a fragment shader of the owner that every finished picture goes
//! through, as Hyprland runs it. It reads the picture from `tex` at `v_texcoord`, whose origin is at
//! the top left.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use smithay::backend::renderer::gles::{GlesError, GlesRenderer, ffi};

use crate::blur::Level;

const VERTEX: &str = "in vec2 pos;
out vec2 v_texcoord;
void main() {
    v_texcoord = pos;
    gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
}
";
/// For shaders in the older language, which has other words for the same.
const OLD_VERTEX: &str = "attribute vec2 pos;
varying vec2 v_texcoord;
void main() {
    v_texcoord = pos;
    gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
}
";

/// One triangle that covers the whole picture.
const CORNERS: [f32; 6] = [0., 0., 2., 0., 0., 2.];

/// A shader that compiled.
#[derive(Debug)]
pub(crate) struct Filter {
    program: u32,
    vertices: u32,
    corners: u32,
    time: i32,
    output: i32,
    sizes: [i32; 3],
}

/// The filter over one picture.
#[derive(Debug, Clone)]
pub(crate) struct Filtered {
    pub(crate) filter: Rc<Filter>,
    pub(crate) picture: Rc<RefCell<Option<Level>>>,
    pub(crate) output: i32,
    pub(crate) time: f32,
}

/// The version line of a shader, and whether it is of the older language.
fn version(code: &str) -> (&str, bool) {
    let line = code.lines().map(str::trim);
    let own = line.into_iter().find(|line| line.starts_with("#version"));
    let old = own.is_none_or(|line| line.split_whitespace().nth(1) == Some("100"));
    (own.unwrap_or("#version 100"), old)
}

impl Filter {
    pub(crate) fn read(renderer: &mut GlesRenderer, path: &str) -> Result<Filter, String> {
        let file = match path.strip_prefix("~/") {
            Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
            None => path.into(),
        };
        let code = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
        // The version has to be the first line.
        let code = code.trim_start();
        let (version, old) = version(code);
        let vertex = format!("{version}\n{}", if old { OLD_VERTEX } else { VERTEX });
        let made = renderer.with_context(|gl| {
            // SAFETY: the context is current, and what is made here is deleted by `drop_from`.
            unsafe {
                let program = crate::blur::link(gl, &vertex, code)?;
                let at =
                    |name: &std::ffi::CStr| gl.GetUniformLocation(program, name.as_ptr().cast());
                let (mut vertices, mut corners) = (0, 0);
                gl.GenVertexArrays(1, &raw mut vertices);
                gl.GenBuffers(1, &raw mut corners);
                gl.BindVertexArray(vertices);
                gl.BindBuffer(ffi::ARRAY_BUFFER, corners);
                gl.BufferData(
                    ffi::ARRAY_BUFFER,
                    size_of_val(&CORNERS) as isize,
                    CORNERS.as_ptr().cast(),
                    ffi::STATIC_DRAW,
                );
                // Linking gave `pos` this place.
                gl.EnableVertexAttribArray(0);
                gl.VertexAttribPointer(0, 2, ffi::FLOAT, ffi::FALSE, 0, std::ptr::null());
                gl.BindVertexArray(0);
                gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
                Ok(Filter {
                    program,
                    vertices,
                    corners,
                    time: at(c"time"),
                    output: at(c"wl_output"),
                    sizes: [at(c"screen_size"), at(c"screenSize"), at(c"fullSize")],
                })
            }
        });
        let made: Result<Filter, String> = made.map_err(|e: GlesError| e.to_string())?;
        made.map_err(|problem| format!("{path}: {problem}"))
    }

    /// Whether the picture changes by itself.
    pub(crate) fn moves(&self) -> bool {
        self.time >= 0
    }

    pub(crate) fn drop_from(&self, renderer: &mut GlesRenderer) {
        let _ = renderer.with_context(|gl| {
            // SAFETY: these are ours, and no frame is being drawn.
            unsafe {
                gl.DeleteProgram(self.program);
                gl.DeleteVertexArrays(1, &raw const self.vertices);
                gl.DeleteBuffers(1, &raw const self.corners);
            }
        });
    }
}

impl Filtered {
    /// Draws the picture that is there again, through the shader.
    pub(crate) fn paint(&self, gl: &ffi::Gles2) {
        let picture = self.picture.borrow();
        let Some(copy) = picture.as_ref() else {
            return;
        };
        let (w, h) = copy.size;
        let filter = &self.filter;
        // SAFETY: the context is current, everything bound is ours, and what Smithay counts on is
        // put back at the end.
        unsafe {
            let mut target = 0;
            gl.GetIntegerv(ffi::FRAMEBUFFER_BINDING, &raw mut target);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.Disable(ffi::BLEND);
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, target as u32);
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, copy.target);
            let (bits, how) = (ffi::COLOR_BUFFER_BIT, ffi::NEAREST);
            gl.BlitFramebuffer(0, 0, w, h, 0, 0, w, h, bits, how);
            gl.BindFramebuffer(ffi::FRAMEBUFFER, target as u32);
            gl.Viewport(0, 0, w, h);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, copy.texture.tex_id());
            gl.UseProgram(filter.program);
            gl.Uniform1f(filter.time, self.time);
            gl.Uniform1i(filter.output, self.output);
            for size in filter.sizes {
                gl.Uniform2f(size, w as f32, h as f32);
            }
            gl.BindVertexArray(filter.vertices);
            gl.DrawArrays(ffi::TRIANGLES, 0, 3);
            gl.BindVertexArray(0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.Enable(ffi::SCISSOR_TEST);
            gl.Enable(ffi::BLEND);
            gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn shaders_say_which_language_they_are_in() {
        assert_eq!(version("#version 300 es\nvoid"), ("#version 300 es", false));
        assert_eq!(version("#version 100\n"), ("#version 100", true));
        assert_eq!(version("precision mediump float;"), ("#version 100", true));
    }
}
