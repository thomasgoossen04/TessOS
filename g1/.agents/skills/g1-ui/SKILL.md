---
name: g1-ui
description: Working with g1-ui - the UI framework on g1-gpu - View/Cx, Element trees rebuilt every frame with builder styling, flex layout, controls (button, checkbox, switch, slider, tabs, progress, text_input/TextField), actions and shortcuts, themes, fonts (hand-written TrueType reader and rasterizer, Inter built in), Ui and DrawList, the desktop driver run/AppOptions and its instanced-quad renderer, and native file, folder and save dialogs (feature `dialog`, FileDialog, Cx::open_dialog). Use when using g1::ui or changing anything in crates/ui.
---

# g1-ui

User-facing docs live in `docs/ui/` (start at `index.md`); this skill is for changing the block.

## What's in it

| Item | For | File | Docs |
|---|---|---|---|
| `View`, `Ui` | a view's `render`/`on_action`/`on_close`; running frames: events in, `DrawList` out | `src/ui.rs` | `frames.md` |
| `Cx`, `with_cx` | the frame handle (and scoped ambient access for custom controls): theme, dispatch, redraw, animate, focus, rects, persistent scalar state, typed inputs, scroll offsets, time, scale, close | `src/cx.rs` | `input-and-actions.md` |
| `Element`, `div` `row` `column` `label` `canvas` `canvas_with` `spacer` `scroll_y` `scroll_x` `scroll_rows` `image` `shader` `shader_static` | the tree, builder styling (incl. `backdrop_blur`, `overlay`), input queries | `src/element.rs` | `elements-and-layout.md` |
| `Style`, `TextStyle`, `Length`, `Align`, `Justify`, `Direction`, `Overflow`, `Position`, `Side`, `OverlayOptions`, `Shadow`, `Visual` | plain style and overlay data | `src/style.rs` | `elements-and-layout.md` |
| controls, `TextField` | `button`, `primary_button`, `checkbox`, `switch`, `slider`, `progress`, `tabs`, `text_input`, `divider` | `src/controls.rs` | `controls.md` |
| `Cursor`, `Drag` | the pointer over an element (`Element::cursor`), and a mouse drag of one (`Cx::drag`) | `src/event.rs` | `input-and-actions.md` |
| `Action`, `ElementId`, `InputEvent`, `Key`, `KeyPress`, `Modifiers`, `MouseButton`, `Shortcut` | input and identity | `src/event.rs` | `input-and-actions.md` |
| `Color`, `Theme`, `Point` `Size` `Rect` `Edges`, `Image`, `Font` | values (`Font::load_system` resolves OS TrueType fonts, loading each file once) | `color.rs`, `theme.rs`, `geom.rs`, `image.rs`, `text/mod.rs` | |
| `Shader`, `ShaderParams` | custom GPU shader handles (`Shader::register`) and 80-byte push-constant layout | `src/shader.rs` | |
| `store` (`Store`, `Scope`, `local`, `session`) | app-scoped persistent (`g1-store`) and in-memory key-value storage | `src/store.rs`, `src/sys/mod.rs` | |
| `Waker` | wakes a sleeping app from another thread | `src/cx.rs` | `input-and-actions.md` |
| `FileDialog`, `FileDialogKind`, `FileFilter`, `FileDialogHandle`, `DialogError` | the desktop's dialogs for files, folders and saving, with the feature `dialog`; opened with `Cx::open_dialog` | `src/dialog.rs`, `src/sys/portal.rs` | `dialogs.md` |
| `DrawList`, `DrawCommand` | the backend-neutral frame | `src/paint.rs` | `frames.md` |
| `Shape` | pieces of lines, areas, rings and polygons for `DrawCommand::Shape`; `Shape::polyline`, `Shape::disc` | `src/shape.rs` | `elements-and-layout.md` |
| `run`, `AppOptions` (+ re-exported `WindowOptions` with `min_size`, `LinuxOptions`, `LayerOptions` and its types; layer-shell and `Monitors` are in g1-gpu and re-exported) | the drivers: a desktop window or a web page | `src/desktop/mod.rs`, `src/sys/window.rs`, `src/sys/web.rs`, `web/g1.js` | `frames.md`, `web.md` |
| `SoftwareRenderer`, `SoftwareShader`, `Shader::with_software` | a `DrawList` into pixels on the CPU (the early-boot backend, `g1-boot`) | `src/software.rs` | `frames.md` |
| `ImageRenderer` | a view or `DrawList` into an RGBA `Image`, no window (window decorations, icons) | `src/desktop/offscreen.rs` | `images.md` |
| `run_lock`, `LockOptions` | a lock screen on every monitor | `src/desktop/locker.rs` | `lock-screen.md` |
| `Error` | `Gpu { source }`, `Font` | `src/lib.rs` | |

## When to use what

- Read a click inside `render` with `el.clicked()`; use `on_click(Action)` / `shortcut` when the
  handling belongs in `on_action` or the element is built far from the state it changes.
- Move or resize something with the mouse through `Cx::drag`, from `Drag::from` and `moved()`; adding
  up per-frame steps drifts away from the mouse at a limit.
- Give elements `.id("...")` when the tree changes shape between frames; never re-id a stateful
  control after making it (see below).
- Curves and other line art are `Shape`s in a `canvas_with`, which learns its size and scale while
  painting. Its closure runs with `State` borrowed by the painter, so it must not use `Cx`.
- To let the user pick a path, use `Cx::open_dialog` instead of starting `zenity` or a toolkit, and
  fall back to a `TextField` on `DialogError::Unavailable` and `DialogError::Unsupported`.
- A list that can get long is a `scroll_rows`, not a `scroll_y` with a child per item.
- Tests of views drive `Ui` directly (`crates/ui/tests/ui.rs` has a small harness): push
  `InputEvent`s, call `frame`, read `rect_of` and the view's state. No window or GPU needed.

## How it's built

- **Layers.** `element`/`layout`/`paint`/`cx`/`ui`/`controls`/`text` are platform-free and never
  name `g1_gpu`; only `desktop/` and `sys/window.rs` do (and `lib.rs` re-exports window options).
  `sys/` picks what `run` does and locates system fonts and user data directories.
- **Web driver** (`sys/web.rs`, `web/g1.js`): the two files are one unit; change the exports, the
  `g1_ui` imports and the constants in both. `run` leaves through a JavaScript exception, which keeps
  the stack `view` lives on: never call `main` a second time or let `start` return. The page must not
  call an export while another runs (`APP` is a `RefCell`), so imports only record what they are asked
  and call back later. Memory can grow in any call: make views of it after the call, never before.
  Code that runs in a page can't use `std::thread::spawn`, `Instant::now` or `SystemTime::now`; they
  compile and panic. `Output` is what draws: the window `Renderer`, the `SoftwareRenderer` without
  WebGL 2, or nothing until the browser gives a lost GPU back, when everything is made anew. Browser names of keys are in `sys/web_input.rs`, which is tested on the host.
- **State lending** (`cx.rs`). `Ui` owns a `Box<State>`; `cx::lend` moves it into a thread-local
  `RefCell<Option<Box<State>>>` while `on_action`/`render` run and a drop guard moves it back (also
  on panic). Everything reaches it through `cx::with(|s| ...)`, whose closures never call user code,
  so the `RefCell` is never borrowed twice. `Cx` is a `!Send` zero-sized handle; its methods call
  `with`. Element constructors outside a frame get no id and report no input (`with` returns None).
- **Ids and input.** `State::next_id` hashes a per-frame counter, so the same build order gives
  the same ids. Each element copies `FrameIds` (hovered/pressed/just_pressed/clicked/right_clicked/
  focused) at creation; queries compare against its *current* `id`, so `.id()` after creation still
  works for plain elements. Controls that act during construction (toggles, slider, tabs, text
  input) fix their id first: labeled ones via `State::named_id` (label hash + per-frame occurrence),
  others from an argument or the `TextField`'s id.
- **Frame order** (`Ui::frame`): `begin_frame` → apply queued events against last frame's `hits`
  → `after_input` (hovered from mouse; `redraw = false`) → lend: deliver actions, `render`, deliver
  actions queued during render (then request a redraw) → `layout` → `paint` (rebuilds `hits`, `rects`,
  `shortcuts`, writes clamped scroll offsets) → `end_frame` clears one-frame input (clicked, typed
  input). Clicks are recorded on mouse-up against the hit under the mouse.
- **Remembered state** (`kept.rs`): springs, `get_state`/`set_state` values and scroll offsets are
  `Kept` maps that note the frame of each use and drop the longest unused half past `LIMIT`. Use one
  for anything new that is stored by id; a plain map grows with every id an app ever had.
- **Row scopes**: `scroll_rows` wraps each row in `enter_scope`/`leave_scope`, which restart
  `next_id` and `named_id` from the row's id. Without it, ids would shift as rows scroll. Its range
  assumes the list is at most as high as the window (or last frame's height), as the size is known
  only after layout.
- **Hit regions** only come from elements that are `interactive` (set by `interactive`,
  `focusable`, `on_click`, `hover`, `active`) or scroll containers; topmost = last pushed in paint
  order. Hit rects are clipped by ancestors' clips.
- **Wheel**: each hit records its nearest ancestor in the hit list; the wheel scrolls the first
  scroller up that chain from the topmost hit, so an overlay keeps it from what it covers.
- **Scrollbars**: `Painter::scrollbar` pushes a hit for the thumb after the container's children,
  wider than the drawn bar. Pressing it starts `State::thumb_drag` instead of a normal press (focus
  stays); mouse moves then set the container's scroll offset through the hit's `Thumb` ratio.
- **Drags and cursors**: `State::drag` starts in `mouse_down` for an enabled hit and is dropped by
  `end_frame` after the release, so that frame still sees the final position. `State::cursor` reads the
  new frame's hits: the held one, or the topmost and its ancestors. The thumb of a scrollbar sets
  `Default` so it doesn't take that of a text field around it. `run` passes changes to the window.
- **Overlays**: `Element::overlay(anchor, OverlayOptions)` marks a node for the top layer. `layout`
  skips overlays during the main pass and calls `place_overlays` afterwards using a map of
  current-frame rects (supporting nested overlays, flipping between `Side::Below` and
  `Side::Above`, `match_width`, and clamping to `viewport_margin`). `paint` collects overlays and
  paints them after the normal tree with `clip = viewport`, `opacity = 1.0`, and
  `scroll_parent = None`, so they are unclipped, topmost for hits, and isolate the scroll wheel.
- **Paint**: radii are cut to half a box's shorter side. A clipping element clips inside its border,
  and a rounded one with children brackets them in `PushClip`/`PopClip`. The renderer applies the
  innermost such clip to rects, shadows and images, not to glyphs, blurs or custom shaders.
- **Layout** (`layout.rs`): each element is measured once per frame; `row_share` measures a row's
  fixed children and `measure_children` must not repeat it, or nested rows cost 2^depth. `measure` bottom-up (negative available = unconstrained; `row_share`
  measures growing row children at their final share so text wraps right), `place` top-down. The width
  handed to an element's content is within its own `min_width` and `max_width`, as `place` applies them;
  otherwise text wraps to more lines than were measured and covers what is below. Shrink
  is weighted by base size; an `Auto` root fills the viewport; only columns scroll.
- **Text** (`text/`): `ttf.rs` reads cmap 4/12, hmtx, loca/glyf including composite glyphs;
  `raster.rs` is a signed-area accumulation rasterizer (font-rs style) with a 1px empty border.
  At atlas insertion, `hint_vertical` fits small outlines to pixel rows using the font's
  `x` and `H` bounds. Apply it once to fresh outlines in font units, leaving advances alone.
  `atlas.rs` boosts partial coverage below 24 physical pixels, with extra weight for faces
  marked fixed-pitch by the optional TrueType `post` table. Keep this adjustment in the
  cached mask so it applies equally to light and dark text.
  `mod.rs` has the font registry (`OnceLock<RwLock<Vec<&'static Face>>>`, loaded font bytes are
  leaked on purpose: fonts live for the program) and `Sized` for measuring, line breaking,
  truncation and caret math. `Sized::glyph` returns the font, face-local ID and scaled advance
  together for layout and paint. It skips variation selectors and ZWJ, tries regular Inter on
  a miss, then lazily caches system faces (including misses) from `sys/mod.rs`. Both renderers
  key the shared atlas by the resolved font and glyph. Keep `Font::glyph` face-local for callers
  with their own fallback order. Use `Font::resolve_glyph` for canvas text matching labels.
  `Font::outline` gives a glyph's quadratic curves at size 1, from the same `raster::curves` walk
  the rasterizer uses.
  See [Fonts](../../../docs/ui/elements-and-layout.md#fonts) for outline and shaping limits.
- **Renderer** (`desktop/renderer.rs`): `build` turns a `DrawList` into `[f32; 32]` instances
  (rect, clip, color, border color, uv, shape = radius/border-or-blur/kind/expand, rounded clip) in target pixels;
  one `shader!` draws kinds 0 rect, 1 glyph, 2 image, 3 shadow, 4 inset shadow
  (`uv` carries its offset), and 5 to 8 the `Shape` kinds. A rect's border is composited
  over its fill (src-over), never mixed with it: theme borders are translucent, and mixing let the
  background show through the antialiased band, which made rounded corners look thicker
  (`a_translucent_border_is_drawn_over_the_fill_around_corners_too` guards it). `push_box` drops invisible boxes and splits
  large ones into a `PLAIN` middle and four edge bands that differ only in their clip, so shading
  costs follow the edges and not the area; the vertex shader cuts quads to their clip, which is in
  whole pixels. Fill rate is what limits integrated GPUs at 4K: measure there when adding shading.
  Batches split only when the sampled
  image changes; images are keyed by `Image::id`. Instance buffers are a ring of 3 `Upload` buffers,
  each waiting on the `Submission` that last read it before being rewritten (mapped writes are not
  synchronized by g1-gpu). The atlas (`desktop/atlas.rs`, R8, shelf packing) doubles and restarts
  when a frame's glyphs don't fit. A changed one is written whole to `atlas_staging` and copied to
  its texture by the frame's own commands; `Texture::write` would wait for a submission of its own
  in every frame with a new glyph. Before the buffer is written again, the frame that read it last
  (`atlas_reader`) has to be through. Use `GlyphKey::positioned`
  after scaling to physical pixels. The key selects one of four horizontal offsets baked into
  coverage before the atlas sharpens edges. Keep the returned pen and baseline on whole pixels
  for 1:1 sampling (see [frames](../../../docs/ui/frames.md)). With an sRGB surface, colors are
  converted to linear on the CPU and glyph coverage gets a luminance-dependent exponent to offset
  linear-space blending.
- **Shapes** (`shape.rs`): `Shape::pack` puts a shape into an instance's border color, uv and shape
  fields, and `Packed::coverage` is the CPU form of the shader's `drawn`; change both together
  (`shapes_look_the_same_on_the_gpu_and_the_cpu`). Neighbouring pieces are cut hard along a shared
  line, so no pixel is blended twice under a translucent color. `CUT_BIAS` moves every cut off pixel
  centers: varyings carry rounding errors, and a center on a cut would be drawn twice or not at all.
- **Backdrop blur**: `DrawStep::Blur` blits the target to 1/4 and 1/8 size, `BLUR_SHADER` filters
  that into `blurred`, and `GLASS_SHADER` samples it once per pixel. It is redone when something was
  drawn since or the reach differs. Targets without `COPY_SRC` are drawn through `scene`.
- **Driver loop** (`sys/window.rs`): with vsync a frame waits for `Window::frame_ready`; after
  `HIDDEN_FRAME` (`HIDDEN_MOTION` when only an animation or timer wants it) without it the view is built
  but not drawn (`unseen`), and drawn once ready. Never
  present without that check: it blocks the loop while the window is hidden. Otherwise wait for window events unless `ui.needs_frame()`, a
  `wake_in` deadline passed, or a frame limit is set (then draw continuously). Window pixels / scale
  = logical pixels; the scale is `Window::scale` unless the app or `G1_UI_SCALE` forces one.
- **Equal frames** (`desktop/shown.rs`): both drivers keep the `DrawList` they last presented and leave
  out an equal one. No frame callback follows, so `SAME_FRAME` paces the loop; without it, a view that
  keeps asking for frames that look alike would spin. Discrete input (clicks, keys, wheel, focus and
  close requests) clears `same` so it runs right away instead of waiting out `SAME_FRAME`. Whatever
  affects the picture outside `DrawList::commands` has to be compared in `Shown::is` or call
  `Shown::forget`, as a resize does. `FocusGrab::CloseOnClick` layer surfaces ask `View::on_close`
  before closing, so popovers can animate out.
- **Carets** (`State::caret`, public as `Cx::caret_shown`): blinking restarts at a key, a press or a
  change of focus, and ends after ten seconds or when the window loses the keyboard, so a focused
  field doesn't keep an idle window awake. Any control with a caret uses it.
- **Software renderer** (`software.rs`): draws each command straight into `0x00RRGGBB` pixels in
  sRGB space, mirroring the fragment shaders' math, and shares `desktop/atlas.rs` for glyphs. A
  change to a shader or to `renderer::build` needs the same change here;
  `crates/uic/tests/software.rs` compares both in every theme (skips without Vulkan). Custom shaders
  draw through their `with_software` function, at time 0, cached by their push constants; an opaque
  fill is copied by rows. A backdrop blur is kept with the pixels it read and reused while they and
  its key are the same, so anything new that changes what a blur draws belongs in the key.
- **Transparent windows**: `run` calls `Renderer::draw` with `see_through`, which clears to transparent and
  sets `Instances::see_through`. A blur then becomes a tinted rectangle unless `covers_detail` finds
  something of the window behind it that blurring would change, so cards on a plain canvas cost no
  blur pass. Glass that does blur has to replace the sharp pixels and still end translucent, which
  one blend can't do: `cut` clears its shape and `pour` adds the premultiplied result
  (`clear_glass`, made on first use). The blur passes keep alpha for it. The UI and custom pipelines
  use `Blend::OVER`, which keeps the target's alpha right; any new pipeline that draws into the frame
  has to do so too. `Cx::set_blur_behind` is kept in `State`; `run` hands it to the window right before
  presenting, so the blur changes with the frame that asked for it.
  A changed blur is therefore presented even when the frame looks the same.
- **Images** (`desktop/offscreen.rs`): draws with the window renderer into an `Rgba8Unorm`
  texture (the format windows prefer, so blending matches). A translucent background is drawn over
  black and over white and `unblend` recovers straight alpha. `tests/images.rs` covers both
  backends, and `crates/uic/tests/images.rs` every theme's ornaments.
- **Device**: both drivers (`run`, `run_lock`) open it with `DeviceOptions::present` and
  `PowerPreference::LowPower`, so it is on the compositor's GPU (or an integrated GPU when nothing
  names one). `ImageRenderer` draws to images and leaves them at default.
- **Lock screen** (`desktop/locker.rs`): a `Ui` and `Renderer` per `SessionLock` surface, one view.
  After locking, an error that ends the program leaves the user locked out, so the device is opened
  before and a failing surface is made again. Surfaces don't wait for vsync.
- **Secret fields** (`TextField::secret`): `Advance` places characters for both modes. Anything
  new that shows or copies a field's text must check `secret`; a test in `tests/ui.rs` asserts
  that no glyph is drawn.
- `Cx::focus` asks for a redraw only when focus moves, so a view may call it every frame.
- **Zoom**: `Cx::set_zoom` is applied only in `Ui::frame` (viewport and mouse divided, scale
  multiplied), so layout, hit testing and views work in unzoomed pixels. The renderer snaps rect,
  image and round-clip edges to whole target pixels.
- **Springs** (`cx.rs`): `State::animate` integrates damped harmonic oscillators in closed form
  (`step_spring`, in `f64`), so trajectories are frame-rate-independent and never overshoot or
  diverge on lag spikes. A spring starting from rest begins moving on the following frame so idle
  sleep `dt` does not skip the animation; desktop drivers pass real elapsed `dt` without clamping.

## File dialogs

The feature `dialog` is off by default, as it pulls in `g1-dbus` (a dependency for Linux targets only:
`g1-dbus` doesn't build for the web). `sys/portal.rs` is the portal client, and `sys/no_dialog.rs`
answers `Unsupported` elsewhere.

- `run` passes `Window::portal_handle` to `Ui::set_parent_window` once, right after opening.
- Order in `request`: subscribe to the predicted request path, then call, then subscribe to the
  returned path if it differs. `Connection::call` queues signals that arrive before its reply, so an
  early `Response` is kept.
- What fails before the portal accepted the call is `Unavailable`, later it is `Failed`. A portal that
  leaves the bus sends no `Response`, hence the match on `NameOwnerChanged`.
- The thread waits in steps of `DROP_CHECK` to notice a dropped handle. `Close` has to come from the
  connection that made the request, so the UI thread can't send it.
- Send the answer before waking, and wake for immediate failures too, or a sleeping app never polls.
- The tests run a fake portal on a `dbus-daemon` with a configuration of their own. A plain
  `dbus-run-session` would start the real portal and open a dialog. They pass without testing
  anything where `dbus-daemon` is missing.

## Capturing elements

`Element::capture_input` marks a `Hit` as `captures`: `key_down` then skips focus cycling and
Enter/Space clicks, and `scroll_by` leaves the wheel alone. `State::events` records raw events for
`Cx::events`; `set_window_title` queues a title only when it changes; `KeyDown` is pushed only after the shortcut check. Clipboard text and paste requests
wait in `State` until a driver takes them from `Ui`; `run` does so after presenting. The
`InputEvent::Paste` that answers becomes a `TypedInput::Text` of the focused element when it takes text,
which is how `TextField` and g1-uic's `TextArea` paste. `run` gives
`Ui` a `Waker` that sets a flag and wakes the window.

## Changing it

- Unit tests sit at the bottom of each file; `tests/ui.rs` covers views end to end through `Ui`;
  `desktop::renderer::tests::draws_rects_text_and_images_on_a_vulkan_device` renders offscreen with
  validation and checks pixels (skips without Vulkan). Run it after any shader or renderer change.
- A new `DrawCommand` needs a case in `paint.rs`, `renderer::build` and, if it needs a new shape
  kind, the shader. Keep `DrawList` free of GPU types.
- A drag of files out (`Cx::start_drag_out`) waits in `State::drag_out` until `run` has drawn its icon
  with an `ImageRenderer` on the window's device and started it; `DragOutStarted` then ends the press
  without a click. `State::accepts` is cleared each frame, so a view that stops accepting refuses.
- A new `InputEvent` or key: `cx.rs::State::handle` and `desktop::translate`/`key_of`.
- A new control: build it from elements in `controls.rs`, fix its id before reading input, set
  `frame`, `changed` and friends on the returned element, and add it to `docs/ui/controls.md` and
  the example (`examples/ui`).
- Docs pages are doc tests (included in `lib.rs`); examples in them use `Ui` headlessly or
  `rust,no_run` for `run`.
- The browser driver has no automated test: run `cargo xtask web uic` and look at the console too.
  Compare with WebGL turned off in the browser: both renderers draw the same.
- Visual changes can't be checked by tests beyond the offscreen pixel test: ask the human to run
  `cargo run -p example-ui` and say what they should see.
