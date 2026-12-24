//! Window surfaces. In a web page the device's context is the canvas's, and `present` copies the
//! frame to it. Elsewhere the device's context belongs to no display, so each surface has its own
//! context on the window's display: a frame is rendered in the device's context, and `present`
//! reads it back and draws it into the window.

use std::any::Any;
use std::sync::Arc;

use g1_core::Mutex;

use super::{Current, Shared, Texture, TextureName, gl, texel_format};
use crate::backend::Acquired;
use crate::error::{Error, Result};
use crate::resource::{SurfaceOptions, TextureOptions};
use crate::sys::GlContext;
use crate::types::{Format, TextureUsage};
use crate::window::NativeWindow;

pub(super) const FORMAT: Format = Format::Rgba8Unorm;

pub(super) fn new_texture(
    shared: &Arc<Shared>,
    current: &Current<'_>,
    desc: &TextureOptions,
) -> Texture {
    let (internal, format, kind) = texel_format(desc.format);
    let mut name = 0;
    // SAFETY: the context is current and the texture is the one just created.
    unsafe {
        (current.gen_textures)(1, &mut name);
        (current.bind_texture)(gl::TEXTURE_2D, name);
        if let Some(compute) = current.compute {
            (compute.tex_storage_2d)(
                gl::TEXTURE_2D,
                desc.mip_levels as i32,
                internal,
                desc.width as i32,
                desc.height as i32,
            );
        } else {
            for mip in 0..desc.mip_levels {
                (current.tex_image_2d)(
                    gl::TEXTURE_2D,
                    mip as i32,
                    internal as i32,
                    (desc.width >> mip).max(1) as i32,
                    (desc.height >> mip).max(1) as i32,
                    0,
                    format,
                    kind,
                    std::ptr::null(),
                );
            }
            (current.tex_parameteri)(
                gl::TEXTURE_2D,
                gl::TEXTURE_MAX_LEVEL,
                desc.mip_levels as i32 - 1,
            );
        }
        // Reads without a sampler need a texture that is complete on its own.
        for (parameter, value) in [
            (gl::TEXTURE_MIN_FILTER, gl::NEAREST_MIPMAP_NEAREST),
            (gl::TEXTURE_MAG_FILTER, gl::NEAREST),
        ] {
            (current.tex_parameteri)(gl::TEXTURE_2D, parameter, value as i32);
        }
    }
    Texture {
        object: Arc::new(TextureName {
            shared: shared.clone(),
            name,
        }),
        format: desc.format,
        width: desc.width,
        height: desc.height,
    }
}

/// The context of a window and the texture a frame is uploaded to.
struct Presenter {
    context: GlContext,
    gl: gl::Gl,
    /// A texture and a framebuffer reading it, with their size.
    image: Option<(u32, u32, (u32, u32))>,
}

pub(super) struct Surface {
    shared: Arc<Shared>,
    presenter: Mutex<Presenter>,
    frame: Mutex<Option<Texture>>,
    vsync: bool,
    _keep_alive: Arc<dyn Any + Send + Sync>,
}

fn window_error(message: String) -> Error {
    Error::Window { message }
}

impl Surface {
    pub(super) fn new(
        shared: &Arc<Shared>,
        window: &NativeWindow,
        options: &SurfaceOptions,
    ) -> Result<Surface> {
        let context = GlContext::for_window(window).map_err(window_error)?;
        if !context.make_current() {
            return Err(Error::SurfaceLost);
        }
        context.set_vsync(options.vsync);
        let gl = gl::Gl::load(&|name| context.symbol(name));
        context.release();
        let gl = gl.map_err(|missing| window_error(format!("the driver lacks {missing}")))?;
        Ok(Surface {
            shared: shared.clone(),
            presenter: Mutex::new(Presenter {
                context,
                gl,
                image: None,
            }),
            frame: Mutex::new(None),
            vsync: options.vsync,
            _keep_alive: window.keep_alive.clone(),
        })
    }

    pub(super) fn resize(&self, width: u32, height: u32) {
        self.presenter.lock().context.resize(width, height);
    }

    pub(super) fn acquire(&self) -> Result<Acquired> {
        let (width, height) = self.presenter.lock().context.size();
        let desc = TextureOptions {
            width,
            height,
            mip_levels: 1,
            format: FORMAT,
            usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
        };
        let mut frame = self.frame.lock();
        let texture = match &*frame {
            Some(texture) if (texture.width, texture.height) == (width, height) => texture.clone(),
            _ => {
                let current = self.shared.current()?;
                let texture = new_texture(&self.shared, &current, &desc);
                current.check("texture allocation")?;
                *frame = Some(texture.clone());
                texture
            }
        };
        Ok(Acquired {
            texture: Box::new(texture),
            texture_desc: desc,
        })
    }

    pub(super) fn present(&self, frame: &Texture) -> Result<()> {
        if GlContext::WEB {
            return self.show(frame);
        }
        let (width, height) = (frame.width, frame.height);
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        {
            let current = self.shared.current()?;
            // SAFETY: `pixels` holds the whole image with tightly packed rows.
            unsafe {
                (current.bind_texture)(gl::TEXTURE_2D, frame.object.name);
                (current.get_tex_image)(
                    gl::TEXTURE_2D,
                    0,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    pixels.as_mut_ptr().cast(),
                );
            }
            current.check("glGetTexImage")?;
        }
        let mut presenter = self.presenter.lock();
        if !presenter.context.make_current() {
            return Err(Error::SurfaceLost);
        }
        presenter.context.set_vsync(self.vsync);
        let shown = presenter.draw(&pixels, (width, height));
        presenter.context.release();
        if shown {
            Ok(())
        } else {
            Err(Error::SurfaceLost)
        }
    }
}

impl Surface {
    /// Copies the frame to the window of the device's own context.
    fn show(&self, frame: &Texture) -> Result<()> {
        let window = self.presenter.lock().context.size();
        let gl = self.shared.current()?;
        let mut framebuffer = 0;
        // SAFETY: the context is current, and the framebuffer is made and deleted here.
        unsafe {
            (gl.gen_framebuffers)(1, &mut framebuffer);
            (gl.bind_framebuffer)(gl::READ_FRAMEBUFFER, framebuffer);
            (gl.framebuffer_texture)(
                gl::READ_FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                frame.object.name,
                0,
            );
            (gl.bind_framebuffer)(gl::DRAW_FRAMEBUFFER, 0);
            (gl.disable)(gl::SCISSOR_TEST);
            blit_flipped(&gl, (frame.width, frame.height), window);
            (gl.bind_framebuffer)(gl::READ_FRAMEBUFFER, 0);
            (gl.delete_framebuffers)(1, &framebuffer);
        }
        gl.check("present")
    }
}

/// Copies the read framebuffer to a window, whose first row is its bottom one.
///
/// # Safety
/// The context of `gl` is current with both framebuffers bound.
unsafe fn blit_flipped(gl: &gl::Gl, image: (u32, u32), window: (u32, u32)) {
    // SAFETY: as the caller promises.
    unsafe {
        (gl.blit_framebuffer)(
            0,
            0,
            image.0 as i32,
            image.1 as i32,
            0,
            window.1 as i32,
            window.0 as i32,
            0,
            gl::COLOR_BUFFER_BIT,
            gl::NEAREST,
        );
    }
}

impl Presenter {
    /// Draws the image into the window and shows it; the context is current.
    fn draw(&mut self, pixels: &[u8], size: (u32, u32)) -> bool {
        let gl = &self.gl;
        let (width, height) = (size.0 as i32, size.1 as i32);
        // SAFETY: the presenter's context is current and owns these objects; `pixels` holds the
        // whole image, tightly packed.
        unsafe {
            if self.image.is_some_and(|(.., old)| old != size)
                && let Some((texture, framebuffer, _)) = self.image.take()
            {
                (gl.delete_framebuffers)(1, &framebuffer);
                (gl.delete_textures)(1, &texture);
            }
            let (texture, framebuffer, _) = *self.image.get_or_insert_with(|| {
                let (mut texture, mut framebuffer) = (0, 0);
                (gl.gen_textures)(1, &mut texture);
                (gl.bind_texture)(gl::TEXTURE_2D, texture);
                (gl.tex_image_2d)(
                    gl::TEXTURE_2D,
                    0,
                    gl::RGBA8 as i32,
                    width,
                    height,
                    0,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    std::ptr::null(),
                );
                (gl.gen_framebuffers)(1, &mut framebuffer);
                (gl.bind_framebuffer)(gl::READ_FRAMEBUFFER, framebuffer);
                (gl.framebuffer_texture)(gl::READ_FRAMEBUFFER, gl::COLOR_ATTACHMENT0, texture, 0);
                (texture, framebuffer, size)
            });
            (gl.bind_texture)(gl::TEXTURE_2D, texture);
            (gl.tex_sub_image_2d)(
                gl::TEXTURE_2D,
                0,
                0,
                0,
                width,
                height,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                pixels.as_ptr().cast(),
            );
            (gl.bind_framebuffer)(gl::READ_FRAMEBUFFER, framebuffer);
            blit_flipped(gl, size, self.context.size());
        }
        self.context.swap()
    }
}
