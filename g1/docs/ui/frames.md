# Frames

`Ui` makes frames for one view without knowing where they are shown. It takes input events in
logical pixels and returns a `DrawList`, the list of shapes to draw. `run` drives a `Ui` in a desktop
window; tests drive one directly.

```rust
use g1_ui::{Cx, DrawCommand, Element, Size, Theme, Ui, View, label};

struct Hello;

impl View for Hello {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        label("Hello").padding(8.0)
    }
}

let mut ui = Ui::new(Theme::dark());
let list = ui.frame(&mut Hello, Size::new(200.0, 100.0), 2.0, 1.0 / 60.0);
let glyphs = list.commands.iter().filter(|c| matches!(c, DrawCommand::Glyph { .. })).count();
assert_eq!(glyphs, 5);
assert_eq!(list.scale, 2.0);
assert!(!ui.needs_frame());
```

## One frame

`Ui::frame(view, size, scale, dt)`:

1. Applies the queued `InputEvent`s against the previous frame's layout: what is under the mouse,
   presses, clicks, focus, wheel scrolling, typed keys and text, shortcuts.
2. Gives queued actions to `View::on_action`, then calls `View::render`, then hands over actions
   sent during `render`.
3. Lays the tree out in `size` logical pixels and paints it into the `DrawList`, recording what the
   next frame's input needs: the regions that take input, every element's rectangle (`rect_of`),
   shortcuts and scroll ranges.

While `render` and `on_action` run, the `Ui`'s state is lent to a thread-local, which is how
`button()` and the other element functions reach it without a context argument. Elements made
outside a frame work, but report no input. `needs_frame` says whether another frame is due without
new input (an animation, a redraw request), and `wake_in` how long until a requested timer.

## DrawList

A `DrawList` is plain data in logical pixels: `Rect` (rounded rectangle with a border), `Shadow`, `InsetShadow`,
`Glyph` (a font, glyph and size with its pen position on the baseline), `Shape` (a piece of a line,
area, ring or polygon) and `Image`, each with the
rectangle it is clipped to, in paint order. `PushClip` and `PopClip` bracket the content of a
rounded clipping element so its corners cut what is inside; the desktop renderer applies this to
rectangles, shadows, shapes and images. `scale` converts logical pixels to the target's pixels.
A renderer for another target reads the same list.

## The desktop driver

`run(view, AppOptions)` opens a `g1-gpu` window and device (on
[the compositor's GPU](../gpu/devices-and-resources.md#the-compositors-gpu)) and draws each frame's list with one
pipeline: every command is an instanced quad, and a single shader draws rounded rectangles,
borders, shadows, glyphs, images and curves by signed distance, so edges are anti-aliased without
multisampling. Images are uploaded on first use and freed when unused for a while.

The renderer rounds each glyph's horizontal position to the nearest quarter of a physical pixel
and keeps its baseline on a whole pixel. It rasterizes the offset into the glyph outline and
slightly increases edge contrast before caching the bitmap in the atlas. Each bitmap draws at
one texel per pixel, preserving fractional spacing without filtering the glyph a second time.

At small sizes the renderer uses the tops of the font’s `x` and `H` as guides for aligning
lowercase and capital letters to pixel rows. This vertical hinting helps thin strokes stay
distinct without changing line breaks or caret positions. It fades out between 18 and 24
physical pixels and skips fonts without suitable reference glyphs.

The renderer also gives partially covered pixels more weight so thin strokes remain visible.
Fixed-pitch fonts get a stronger adjustment to help code and punctuation stand out. The
adjustment is strongest through 14 physical pixels and fades to zero at 24. Font metrics,
fully covered pixels and empty pixels stay unchanged.

With vsync, the driver starts a frame once the compositor has shown the one before, so waiting for
the display never blocks the program. While the window can't be seen, on another workspace or behind
others, no frames are drawn, but the view is still built: up to ten times a second when there is input,
a wake or a redraw request, and once a second for a timer or an animation. A download that finishes or a request to close is handled there too.

The middle of a large box is one color, so the renderer draws it without the work its rounded and
bordered edges need, and leaves out what is invisible. Backdrop blurs filter a copy of the frame at
an eighth of its size. Both matter on integrated GPUs driving large monitors.

The driver sleeps until window input arrives or the `Ui` wants a frame, so an idle window uses no
CPU. It compares each frame's list with the one the window shows and doesn't draw or present an equal
one, which spares the GPU and the compositor when the pointer moves over a window without changing
it. Text carets rest too: see [`Cx::caret_shown`](input-and-actions.md#animation-and-redraws). `AppOptions` holds the `WindowOptions` (including `min_size`, a hint in logical pixels that a
tiling compositor may still ignore), the `Theme`, the scale (window pixels per logical pixel;
`0.0` takes `G1_UI_SCALE` from the environment, or the window's monitor scale), vsync, and a frame limit that draws
continuously and closes after that many frames, for smoke tests.

A view can magnify itself with `Cx::set_zoom`, on top of that scale: `Ui` divides the viewport and
pointer positions by the zoom and multiplies the `DrawList`'s scale, so nothing in the view changes.
The desktop renderer puts rectangle and image edges on whole pixels, which keeps them sharp at
fractional scales.

`AppOptions::window.linux.layer` shows the view as a layer-shell surface, such as a bar or a
launcher, instead of a window: see [layer-shell surfaces](../gpu/windows.md#layer-shell-surfaces).
The view fills the surface, and `Cx::close` closes it. `LayerOptions::monitor` chooses the monitor
from [`Monitors`](../gpu/windows.md#monitors); `run` blocks, so a surface per monitor is a thread
per monitor, as in `examples/ui`.

A menu or popover is a transparent layer over the monitor with `FocusGrab::CloseOnClick`, which draws
its panel anywhere and passes the panel's place to `Cx::set_input_region`. `View::on_close` runs when
a click elsewhere ends the grab, so the view can animate out before calling `Cx::close`. It also
closes itself when something around the panel is clicked, for compositors without a focus grab.

The window comes from `g1-gpu`, so `run` works where `g1-gpu` windows do: on Linux (Wayland or X11).
On other systems it returns the window error `g1-gpu` reports.
In a web page `run` is [another driver](web.md).

## Transparent windows

With `WindowOptions::transparent`, the desktop shows wherever the view draws nothing, such as around
rounded corners and between controls, and through translucent colors. It works for windows and layer
surfaces alike. The driver starts each frame clear, whatever `Theme::background` says, so a panel
that should have a backdrop draws it itself.

```rust,no_run
use g1_ui::{AppOptions, Color, Cx, Element, View, WindowOptions, column, label};

struct Clock;

impl View for Clock {
    fn render(&mut self, _: &mut Cx) -> Element {
        let card = column()
            .padding(16.0)
            .rounded(20.0)
            .background(Color::rgba(0.1, 0.1, 0.12, 0.8))
            .child(label("12:00"));
        column().padding(12.0).child(card)
    }
}

let options = AppOptions {
    window: WindowOptions {
        transparent: true,
        ..WindowOptions::default()
    },
    ..AppOptions::default()
};
g1_ui::run(&mut Clock, options).expect("runs");
```

- `backdrop_blur` blurs what the window itself draws behind the element, such as the page under a
  menu, and stays as see-through as that and its tint are. Over nothing but the desktop or an even
  fill it draws its tint alone and costs no more than a rectangle: what is behind the window belongs
  to the compositor. `WindowOptions::blur_behind` asks the compositor to blur it, over the whole window,
  and `Cx::set_blur_behind` switches that from the view, such as when the theme changes. It works on
  [KDE Plasma's Wayland session](../gpu/windows.md#blur-behind-the-window); elsewhere use the
  compositor's own rules, such as Hyprland's `layerrule = blur`.
- Clicks on clear parts still go to the window.
- Opening fails with an error where the surface can't carry alpha. X11 also needs a compositing
  window manager, without which clear parts are black.
- A window's decorations, when the compositor draws them, stay as they are.

## Drawing without a GPU

`SoftwareRenderer` draws a `DrawList` on the CPU into `0x00RRGGBB` pixels, for places with no GPU
driver such as an initramfs (see [boot](../boot/index.md)). `image` returns an `Image` instead.

```rust
use g1_ui::{Cx, Element, Size, SoftwareRenderer, Theme, Ui, View, label};

struct Hello;

impl View for Hello {
    fn render(&mut self, _: &mut Cx) -> Element {
        label("Hello")
    }
}

let mut ui = Ui::new(Theme::dark());
let list = ui.frame(&mut Hello, Size::new(200.0, 100.0), 1.0, 0.0);
let mut pixels = vec![0; 200 * 100];
SoftwareRenderer::new().draw(list, 200, 100, &mut pixels);
```

It draws the shapes, curves, text, images, shadows, rounded clips and backdrop blurs of the desktop renderer.
Its limits:

- A custom shader draws only when `Shader::with_software` gave it a CPU form; the theme backdrops of
  `g1-uic` have one. Without it the element is left out.
- `ShaderParams::time` is 0, so animated shaders stand still.
- Colors blend in sRGB space.
- Everything runs on the calling thread except shader fills, which use every core.
- A renderer kept from frame to frame reuses shader fills while their parameters don't change, and
  a backdrop blur while its shape and the pixels behind it don't.
