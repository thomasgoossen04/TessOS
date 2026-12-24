# Drawing to images

`ImageRenderer` draws a view into an `Image` of RGBA pixels, for window decorations handed to a
compositor, thumbnails or icons made from elements.

```rust,no_run
use g1_ui::{Cx, Element, ImageRenderer, Size, Theme, Ui, View, button, row};

struct Close;

impl View for Close {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        row().padding(4.0).child(button("Close"))
    }
}

let mut renderer = ImageRenderer::new()?;
let mut ui = Ui::new(Theme::dark());
let image = renderer.render(&mut ui, &mut Close, Size::new(80.0, 40.0), 2.0)?;
assert_eq!((image.width(), image.height()), (160, 80));
let rgba: &[u8] = image.pixels();
# assert_eq!(rgba.len(), 160 * 80 * 4);
# Ok::<(), g1_ui::Error>(())
```

## Size, scale and transparency

The view is laid out in `size` logical pixels and the image is `size * scale` pixels, the same as a
window of that size on a monitor of that scale. Pixels are straight (not premultiplied) alpha, row
by row from the top left. Multiply color by alpha where a consumer wants premultiplied pixels.

`ImageRenderer::background` takes the place of the theme's background and is transparent unless
set. `draw` takes a `DrawList` as it is, over the list's own background. A translucent background
costs two GPU passes: the frame is drawn over black and over white, and the difference is its
alpha, which holds for every kind of shape, custom shaders and backdrop blur included. A blur
blurs what the image itself holds behind it, not what the image is later composited over.

## Settling and states

`render` runs frames until the view stops animating, so springs and elements that fade in are
drawn in their final state; a view that never settles is drawn after four seconds of animation.
The `Ui` keeps focus, scroll positions and hover from one call to the next. To draw a hovered or
pressed state, render once, push the pointer events and render again:

```rust,no_run
# use g1_ui::{Cx, Element, ImageRenderer, InputEvent, Point, Size, Theme, Ui, View, button};
# struct Close;
# impl View for Close {
#     fn render(&mut self, _cx: &mut Cx) -> Element { button("Close") }
# }
# let mut renderer = ImageRenderer::new()?;
# let mut ui = Ui::new(Theme::dark());
let size = Size::new(80.0, 32.0);
let normal = renderer.render(&mut ui, &mut Close, size, 1.0)?;
ui.push_event(InputEvent::MouseMoved(Point::new(40.0, 16.0)));
let hovered = renderer.render(&mut ui, &mut Close, size, 1.0)?;
# assert_ne!(normal.pixels(), hovered.pixels());
# Ok::<(), g1_ui::Error>(())
```

## Where it works

No window and no display server are needed: Vulkan renders without one, and OpenGL uses a
headless EGL context. `ImageRenderer::new` picks the GPU as `Device::open` does;
`with_device` takes a chosen one, such as an OpenGL device. A machine with no usable GPU backend
gets `Error::Gpu`.
