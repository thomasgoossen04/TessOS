//! `ImageRenderer` on every GPU backend this machine has.

use g1_gpu::{BackendKind, Device, DeviceOptions};
use g1_ui::{Color, Cx, Element, ImageRenderer, Size, Theme, Ui, View, column, div, row};

struct Shapes;

impl View for Shapes {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let block = |color| div().size(10.0, 10.0).background(color);
        column().child(
            row()
                .child(block(Color::hex(0xff0000)))
                .child(block(Color::rgba(0.0, 0.0, 1.0, 0.5))),
        )
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn draws_color_and_alpha_on_each_backend() {
    for backend in [BackendKind::Vulkan, BackendKind::OpenGl] {
        let device = match Device::open(DeviceOptions {
            backend,
            validation: true,
            ..Default::default()
        }) {
            Ok(device) => device,
            Err(g1_gpu::Error::NoBackend { reason }) => {
                eprintln!("skipped {backend:?}: {reason}");
                continue;
            }
            Err(error) => panic!("{backend:?}: {error}"),
        };
        let mut renderer = ImageRenderer::with_device(&device).expect("renderer");
        let mut ui = Ui::new(Theme::dark());
        let image = renderer
            .render(&mut ui, &mut Shapes, Size::new(30.0, 20.0), 2.0)
            .expect("renders");
        assert_eq!((image.width(), image.height()), (60, 40));
        let at = |x: usize, y: usize| {
            let start = (y * 60 + x) * 4;
            <[u8; 4]>::try_from(&image.pixels()[start..start + 4]).expect("four bytes")
        };
        assert_eq!(at(10, 10), [255, 0, 0, 255], "{backend:?}");
        let half = at(30, 10);
        assert!(half[2] == 255 && half[3].abs_diff(128) <= 1, "{half:?}");
        assert_eq!(
            at(10, 30),
            [0, 0, 0, 0],
            "{backend:?} draws the top row first"
        );
        assert_eq!(device.validation_messages(), Vec::<String>::new());
    }
}

struct FullBox(Color);

impl View for FullBox {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        div().grow(1.0).background(self.0)
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn draws_different_sizes_with_one_renderer() {
    for backend in [
        BackendKind::Vulkan,
        BackendKind::OpenGl,
        BackendKind::OpenGlCompat,
    ] {
        let device = match Device::open(DeviceOptions {
            backend,
            validation: true,
            ..Default::default()
        }) {
            Ok(device) => device,
            Err(g1_gpu::Error::NoBackend { reason }) => {
                eprintln!("skipped {backend:?}: {reason}");
                continue;
            }
            Err(error) => panic!("{backend:?}: {error}"),
        };
        let mut renderer = ImageRenderer::with_device(&device).expect("renderer");
        let mut ui = Ui::new(Theme::dark());
        for (size, color, expected) in [
            (
                Size::new(20.0, 15.0),
                Color::hex(0xff0000),
                [255, 0, 0, 255],
            ),
            (
                Size::new(80.0, 40.0),
                Color::hex(0x00ff00),
                [0, 255, 0, 255],
            ),
            (Size::new(1.0, 1.0), Color::hex(0xff0000), [255, 0, 0, 255]),
            (
                Size::new(30.0, 20.0),
                Color::hex(0x0000ff),
                [0, 0, 255, 255],
            ),
        ] {
            let image = renderer
                .render(&mut ui, &mut FullBox(color), size, 1.0)
                .expect("renders");
            let (w, h) = (size.width as usize, size.height as usize);
            assert_eq!((image.width() as usize, image.height() as usize), (w, h));
            let at = |x: usize, y: usize| {
                let start = (y * w + x) * 4;
                <[u8; 4]>::try_from(&image.pixels()[start..start + 4]).expect("four bytes")
            };
            assert_eq!(at(w / 2, h / 2), expected, "{backend:?} {w}x{h} middle");
            assert_eq!(
                at(w.saturating_sub(2), h.saturating_sub(2)),
                expected,
                "{backend:?} {w}x{h} bottom-right"
            );
        }
        assert_eq!(device.validation_messages(), Vec::<String>::new());
    }
}

struct Circle;

impl View for Circle {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        div()
            .size(18.0, 18.0)
            .rounded(9.0)
            .background(Color::hex(0xff0000))
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn keeps_a_smaller_image_whole_after_a_taller_one() {
    for backend in [
        BackendKind::Vulkan,
        BackendKind::OpenGl,
        BackendKind::OpenGlCompat,
    ] {
        let device = match Device::open(DeviceOptions {
            backend,
            validation: true,
            ..Default::default()
        }) {
            Ok(device) => device,
            Err(g1_gpu::Error::NoBackend { reason }) => {
                eprintln!("skipped {backend:?}: {reason}");
                continue;
            }
            Err(error) => panic!("{backend:?}: {error}"),
        };
        let mut renderer = ImageRenderer::with_device(&device).expect("renderer");
        let mut ui = Ui::new(Theme::dark());
        renderer
            .render(
                &mut ui,
                &mut FullBox(Color::hex(0x0000ff)),
                Size::new(4.0, 29.0),
                2.0,
            )
            .expect("renders");
        let image = renderer
            .render(&mut ui, &mut Circle, Size::new(18.0, 18.0), 2.0)
            .expect("renders");
        assert_eq!((image.width(), image.height()), (36, 36));
        let alpha = |x: usize, y: usize| image.pixels()[(y * 36 + x) * 4 + 3];
        for y in 0..18 {
            for x in 0..36 {
                assert!(
                    alpha(x, y).abs_diff(alpha(x, 35 - y)) <= 2,
                    "{backend:?} at {x},{y}: {} above, {} below",
                    alpha(x, y),
                    alpha(x, 35 - y)
                );
            }
        }
        assert_eq!(alpha(18, 30), 255, "{backend:?}");
        assert_eq!(device.validation_messages(), Vec::<String>::new());
    }
}
