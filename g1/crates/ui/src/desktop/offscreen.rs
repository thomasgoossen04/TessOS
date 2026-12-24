//! `ImageRenderer`: draws frames into images instead of windows. Each frame is drawn by the window
//! renderer into a texture and read back. A translucent background takes two passes, over black and
//! over white: what differs between them is what shows through.

use g1_gpu::{Device, DeviceOptions, Format, Texture, TextureOptions, TextureUsage};

use super::renderer::Renderer;
use crate::Error;
use crate::color::Color;
use crate::geom::Size;
use crate::image::Image;
use crate::paint::DrawList;
use crate::ui::{Ui, View};

/// Frames after which a view that keeps animating is drawn as it is.
const SETTLE_LIMIT: u32 = 240;
const FRAME_SECONDS: f32 = 1.0 / 60.0;
const FORMAT: Format = Format::Rgba8Unorm;

/// Draws views and draw lists into images, without a window or a display server.
pub struct ImageRenderer {
    /// What `render` draws behind the view, in place of the theme's background.
    pub background: Color,
    device: Device,
    renderer: Renderer,
    target: Option<Texture>,
}

impl ImageRenderer {
    /// A renderer on the GPU `Device::open` picks, with a transparent background.
    pub fn new() -> Result<ImageRenderer, Error> {
        ImageRenderer::with_device(&Device::open(DeviceOptions::default())?)
    }

    /// A renderer on a device the caller chose.
    pub fn with_device(device: &Device) -> Result<ImageRenderer, Error> {
        Ok(ImageRenderer {
            background: Color::TRANSPARENT,
            device: device.clone(),
            renderer: Renderer::new(device, FORMAT)?,
            target: None,
        })
    }

    /// Runs frames of `view` until nothing animates, for at most four seconds of animation, and
    /// draws the last one. The image is `size * scale` pixels. Events queued on `ui` apply to the
    /// layout of its previous frame, so render once before pushing a pointer position.
    pub fn render(
        &mut self,
        ui: &mut Ui,
        view: &mut dyn View,
        size: Size,
        scale: f32,
    ) -> Result<Image, Error> {
        for frame in 1..=SETTLE_LIMIT {
            ui.frame(view, size, scale, FRAME_SECONDS);
            // A zoom the view sets takes effect in the frame after it.
            if frame >= 2 && !ui.needs_frame() {
                break;
            }
        }
        let mut list = ui.draw_list().clone();
        list.background = self.background;
        self.draw(&list)
    }

    /// Draws one frame over `list.background`, at the list's size times its scale.
    pub fn draw(&mut self, list: &DrawList) -> Result<Image, Error> {
        let width = ((list.size.width * list.scale).round() as u32).max(1);
        let height = ((list.size.height * list.scale).round() as u32).max(1);
        let bg = list.background;
        if bg.a >= 1.0 {
            let pixels = self.pass(list, bg, width, height)?;
            return Ok(Image::from_rgba(width, height, pixels));
        }
        let over = |base: f32| {
            let mix = |c: f32| c * bg.a + base * (1.0 - bg.a);
            Color {
                r: mix(bg.r),
                g: mix(bg.g),
                b: mix(bg.b),
                a: 1.0,
            }
        };
        let black = self.pass(list, over(0.0), width, height)?;
        let white = self.pass(list, over(1.0), width, height)?;
        Ok(Image::from_rgba(width, height, unblend(black, &white)))
    }

    fn pass(
        &mut self,
        list: &DrawList,
        background: Color,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, Error> {
        let target = match &self.target {
            Some(target) if target.width() == width && target.height() == height => target.clone(),
            _ => {
                let target = self.device.create_texture(TextureOptions {
                    width,
                    height,
                    format: FORMAT,
                    usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                    ..Default::default()
                })?;
                self.target = Some(target.clone());
                target
            }
        };
        self.renderer.draw_over(list, background, &target)?;
        let mut pixels = vec![0; width as usize * height as usize * 4];
        target.read(0, &mut pixels)?;
        Ok(pixels)
    }
}

/// Straight-alpha pixels from the same frame drawn over black and over white.
fn unblend(mut black: Vec<u8>, white: &[u8]) -> Vec<u8> {
    let black_pixels = black.as_chunks_mut::<4>().0;
    for (b, w) in black_pixels.iter_mut().zip(white.as_chunks::<4>().0) {
        let through: u32 = (0..3).map(|i| u32::from(w[i].saturating_sub(b[i]))).sum();
        let alpha = 255 - (through + 1) / 3;
        for channel in &mut b[..3] {
            let straight = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha);
            *channel = straight.unwrap_or(0).min(255) as u8;
        }
        b[3] = alpha as u8;
    }
    black
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unblending_recovers_color_and_alpha() {
        // Nothing, half-transparent red and opaque blue, over black then over white.
        let black = vec![0, 0, 0, 255, 128, 0, 0, 255, 0, 0, 255, 255];
        let white = [255, 255, 255, 255, 255, 127, 127, 255, 0, 0, 255, 255];
        let pixels = unblend(black, &white);
        assert_eq!(pixels, [0, 0, 0, 0, 255, 0, 0, 128, 0, 0, 255, 255]);
    }
}
