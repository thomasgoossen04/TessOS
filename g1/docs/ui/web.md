# In a web page

A program that shows its view with `run` also runs in a browser: compiled to WebAssembly, it draws
into a `<canvas>` of the page. The view, its input and `g1-uic` themes work as on the desktop, and
the program's code is the same.

```bash
rustup target add wasm32-unknown-unknown
cargo xtask web uic
```

`cargo xtask web <example>` builds `examples/<example>` into `target/web/<example>` and serves it on
this machine, at the address it prints. With `--no-serve` it only builds. The folder holds four
files that any static file server can host: `index.html`, `g1.js`, `g1-gpu.js` and `app.wasm`, which
must be served as `application/wasm`.

## Your own page

Build your program with `cargo build --release --target wasm32-unknown-unknown`, copy
`crates/ui/web/g1.js` and `crates/gpu/web/g1-gpu.js` next to the `.wasm` file, and start it in a canvas:

```html
<canvas style="width: 100%; height: 400px; touch-action: none"></canvas>
<script type="module">
  import { run } from "./g1.js";
  run("./app.wasm", document.querySelector("canvas"));
</script>
```

The canvas keeps the size the page's CSS gives it, and the view follows when that changes. A page
runs one program per call of `run`. Take both scripts from the same version of g1 as the program.

## How it works

`main` runs until `g1_ui::run`, which hands the view to the page and leaves `main` through a
JavaScript exception. A page's code may never block, so there is no loop to stay in. **Nothing after
`run` happens**, and what `main` owns is never dropped.

From then on the browser makes the frames. `g1.js` passes events on and asks for an animation frame;
the program draws it and says when the next one is due: at once while something moves, after a timer,
or once something happens. An idle page uses no CPU. In a hidden tab the browser makes no frames, so
timers wait until it is seen again.

Frames are drawn on the GPU with WebGL 2, by the renderer of desktop windows and `g1-gpu`'s
[OpenGL backend](../gpu/opengl.md#in-a-web-page), so custom shaders work too. A full redraw of the
`g1-uic` example on an integrated Intel GPU takes about 5 ms at 1280 by 800 and 12 ms at 2800 by 1626.
When the browser takes the GPU away, as after a driver reset, the picture stops and comes back with it.

A browser without WebGL 2 gets frames drawn on the CPU by
[`SoftwareRenderer`](frames.md#drawing-without-a-gpu), with its limits, and a message in the console
that says why. Those take ten times as long and more, growing with the canvas's pixels.

The bindings are written by hand: `src/sys/web.rs` exports functions such as `g1_ui_frame` and imports
four from `g1.js`, and `g1-gpu.js` provides the OpenGL functions, so no `wasm-bindgen` or build tool is involved.

## Differences from a desktop window

| What | In a page |
|---|---|
| `AppOptions::window` | only `title`, for the page, and `transparent`, which lets the page show through, are used |
| `AppOptions::scale` | `0.0` follows the browser's pixel ratio, which includes its zoom |
| `Cx::close` | stops the frames; the last one stays visible |
| `Cx::request_paste` | gives what was last pasted into the page or copied by the view, since a page can't read the clipboard on its own |
| `Cx::set_clipboard` | needs a page served over HTTPS or from this machine |
| `store::local` | lives in memory, `is_persistent` is false |
| fonts | Inter only, unless the program brings others with `Font::load` |
| threads | none: `std::thread::spawn` panics, `g1-core` jobs run inline |
| time | `std::time::Instant::now` panics; use `Cx::time` |
| `run_lock` | returns an error |

Shortcuts the browser needs stay with it, such as Ctrl with T, W, R, L and the digits; the others go to
the view. The view still sees every key. Panics are written to the browser's console and end the
program.

A canvas is one picture to the browser: screen readers, find in page and text selection don't see
inside it, and touch works as a mouse without scrolling.
