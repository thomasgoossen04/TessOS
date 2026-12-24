//! The browser driver: a `Ui` drawn into a canvas through WebGL 2, or by the `SoftwareRenderer`
//! where the browser has none. `web/g1.js` owns the canvas, the events and the frame timing, and calls the exported functions here; what this file
//! needs from the page it asks for through the `g1_ui` imports.

use std::cell::RefCell;
use std::time::Duration;

use g1_gpu::{Device, DeviceOptions, Surface, SurfaceOptions, Window, WindowOptions};

use super::web_input::{button_of, key_of_code};
use crate::Error;
use crate::cx::LINE_SCROLL;
use crate::desktop::AppOptions;
use crate::desktop::renderer::Renderer;
use crate::event::{Cursor, InputEvent};
use crate::geom::{Point, Size};
use crate::paint::DrawList;
use crate::software::SoftwareRenderer;
use crate::ui::{Ui, View};

#[link(wasm_import_module = "g1_ui")]
unsafe extern "C" {
    /// Throws, so that `main` ends with its stack kept as it is; frames start afterwards.
    safe fn start() -> !;
    /// Asks for a frame.
    safe fn wake();
    /// Shows `width * height` RGBA pixels.
    fn present(pixels: *const u32, width: u32, height: u32);
    /// Hands the page a UTF-8 text; `kind` is one of the `SAY_` constants.
    fn say(kind: u32, text: *const u8, len: usize);
}

const SAY_TITLE: u32 = 0;
const SAY_CURSOR: u32 = 1;
const SAY_COPY: u32 = 2;
const SAY_ERROR: u32 = 3;

/// What `g1_ui_frame` returns when no frame is due until something happens.
const IDLE: f64 = -1.0;
/// What `g1_ui_frame` returns once the view has closed.
const CLOSED: f64 = -2.0;

/// What draws the frames.
enum Output {
    Gpu(Box<Gpu>),
    Software(SoftwareRenderer, Vec<u32>),
    /// The browser took the GPU away. It says when there is one again, by asking for a frame.
    Lost,
}

struct Gpu {
    renderer: Renderer,
    surface: Surface,
    transparent: bool,
}

struct App {
    view: &'static mut dyn View,
    ui: Ui,
    output: Output,
    window: WindowOptions,
    forced_scale: Option<f32>,
    scale: f32,
    last_frame: Option<f64>,
    frames_left: Option<u64>,
    cursor: Cursor,
    /// The text last copied by the view or pasted into the page.
    clipboard: Option<String>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Text on its way from the page, which writes it here before a call that takes a length.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn tell(kind: u32, text: &str) {
    // SAFETY: the page only reads `len` bytes at the pointer, during the call.
    unsafe { say(kind, text.as_ptr(), text.len()) }
}

/// Shows `view` in the page. Never returns: the browser calls `g1_ui_frame` from its own loop.
pub(crate) fn run(view: &mut dyn View, options: AppOptions) -> Result<(), Error> {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tell(SAY_ERROR, &info.to_string());
        before(info);
    }));
    tell(SAY_TITLE, &options.window.title);
    let mut ui = Ui::new(options.theme);
    ui.set_waker(crate::Waker::new(|| wake()));
    // SAFETY: `start` leaves this function and its callers by a JavaScript exception. That unwinds
    // no Rust frame and doesn't move the stack pointer back, so what `view` borrows is neither
    // dropped nor overwritten for as long as the page lives.
    let view = unsafe { std::mem::transmute::<&mut dyn View, &'static mut dyn View>(view) };
    let app = App {
        view,
        ui,
        output: Gpu::open(&options.window).map_or_else(
            |error| {
                tell(SAY_ERROR, &format!("drawing without the GPU: {error}"));
                Output::Software(SoftwareRenderer::new(), Vec::new())
            },
            |gpu| Output::Gpu(Box::new(gpu)),
        ),
        window: options.window,
        forced_scale: (options.scale > 0.0).then_some(options.scale),
        scale: 1.0,
        last_frame: None,
        frames_left: options.frame_limit,
        cursor: Cursor::default(),
        clipboard: None,
    };
    let running = APP.replace(Some(app)).is_some();
    assert!(!running, "a page runs one view");
    start()
}

impl Gpu {
    fn open(options: &WindowOptions) -> Result<Gpu, g1_gpu::Error> {
        let device = Device::open(DeviceOptions {
            present: true,
            ..DeviceOptions::default()
        })?;
        let window = Window::open(options.clone())?;
        let surface = device.create_surface(&window, SurfaceOptions::default())?;
        Ok(Gpu {
            renderer: Renderer::new(&device, surface.format()?)?,
            surface,
            transparent: options.transparent,
        })
    }

    fn draw(&mut self, list: &DrawList, width: u32, height: u32) -> Result<(), g1_gpu::Error> {
        self.surface.resize(width, height)?;
        let frame = self.surface.acquire()?;
        self.renderer
            .draw(list, frame.texture(), self.transparent)?;
        frame.present()
    }
}

impl Output {
    fn draw(&mut self, list: &DrawList, window: &WindowOptions, width: u32, height: u32) {
        if matches!(self, Output::Lost)
            && let Ok(gpu) = Gpu::open(window)
        {
            *self = Output::Gpu(Box::new(gpu));
        }
        match self {
            Output::Gpu(gpu) => {
                if let Err(error) = gpu.draw(list, width, height) {
                    if !matches!(error, g1_gpu::Error::DeviceLost) {
                        tell(SAY_ERROR, &error.to_string());
                    }
                    *self = Output::Lost;
                }
            }
            Output::Software(renderer, pixels) => {
                pixels.resize(width as usize * height as usize, 0);
                renderer.draw(list, width, height, pixels);
                for pixel in pixels.iter_mut() {
                    *pixel = (pixel.swap_bytes() >> 8) | 0xff00_0000;
                }
                // SAFETY: `pixels` holds `width * height` values, which the page only reads.
                unsafe { present(pixels.as_ptr(), width, height) };
            }
            Output::Lost => {}
        }
    }
}

impl App {
    fn frame(&mut self, now: f64, width: u32, height: u32, ratio: f32) -> f64 {
        self.scale = self.forced_scale.unwrap_or(ratio);
        let dt = self.last_frame.map_or(0.0, |last| (now - last) / 1000.0);
        self.last_frame = Some(now);
        let size = Size::new(width as f32 / self.scale, height as f32 / self.scale);
        let list = self
            .ui
            .frame(self.view, size, self.scale, dt.max(0.0) as f32);
        self.output.draw(list, &self.window, width, height);
        self.deliver();
        self.next_frame()
    }

    fn deliver(&mut self) {
        if let Some(title) = self.ui.take_window_title() {
            tell(SAY_TITLE, &title);
        }
        if self.ui.cursor() != self.cursor {
            self.cursor = self.ui.cursor();
            tell(SAY_CURSOR, css_cursor(self.cursor));
        }
        if let Some(text) = self.ui.take_clipboard() {
            tell(SAY_COPY, &text);
            self.clipboard = Some(text);
        }
        if self.ui.take_paste_request()
            && let Some(text) = self.clipboard.clone()
        {
            self.ui.push_event(InputEvent::Paste(text));
        }
    }

    /// Milliseconds until the next frame is due, `IDLE` or `CLOSED`.
    fn next_frame(&mut self) -> f64 {
        if let Some(left) = &mut self.frames_left {
            *left = left.saturating_sub(1);
            if *left == 0 {
                return CLOSED;
            }
        }
        if self.ui.close_requested() {
            CLOSED
        } else if self.frames_left.is_some() || self.ui.needs_frame() {
            0.0
        } else {
            let wait = self.ui.wake_in();
            wait.map_or(IDLE, |wait: Duration| wait.as_secs_f64() * 1000.0)
        }
    }
}

fn push(event: impl FnOnce(&App) -> Option<InputEvent>) {
    APP.with_borrow_mut(|app| {
        if let Some(app) = app
            && let Some(event) = event(app)
        {
            app.ui.push_event(event);
        }
    });
}

fn received(len: usize) -> String {
    TEXT.with_borrow(|text| String::from_utf8_lossy(&text[..len]).into_owned())
}

/// Room for `len` bytes of text, valid until the next call.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_text(len: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        text.resize(len, 0);
        text.as_mut_ptr()
    })
}

/// Builds and draws a frame of `width` by `height` canvas pixels, `ratio` of them to a CSS pixel.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_frame(now: f64, width: u32, height: u32, ratio: f32) -> f64 {
    APP.with_borrow_mut(|app| {
        app.as_mut()
            .map_or(IDLE, |app| app.frame(now, width, height, ratio))
    })
}

/// The pointer is at `x`, `y` in canvas pixels.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_pointer(x: f32, y: f32) {
    push(|app| {
        let at = Point::new(x / app.scale, y / app.scale);
        Some(InputEvent::MouseMoved(at))
    });
}

#[unsafe(no_mangle)]
extern "C" fn g1_ui_button(button: u32, down: bool) {
    push(|_| {
        button_of(button).map(|button| match down {
            true => InputEvent::MouseDown(button),
            false => InputEvent::MouseUp(button),
        })
    });
}

/// The wheel turned by `x`, `y` in CSS pixels, positive to the right and down.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_scroll(x: f32, y: f32) {
    push(|_| {
        Some(InputEvent::Scroll {
            x: -x / LINE_SCROLL,
            y: -y / LINE_SCROLL,
        })
    });
}

/// The key whose `KeyboardEvent.code` was written to `g1_ui_text`.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_key(len: usize, down: bool, repeat: bool) {
    let code = received(len);
    push(|_| {
        key_of_code(&code).map(|key| match down {
            true => InputEvent::KeyDown { key, repeat },
            false => InputEvent::KeyUp(key),
        })
    });
}

#[unsafe(no_mangle)]
extern "C" fn g1_ui_typed(len: usize) {
    let text = received(len);
    push(|_| Some(InputEvent::Text(text)));
}

/// Text was pasted into the page; a view that asks for the clipboard gets it.
#[unsafe(no_mangle)]
extern "C" fn g1_ui_pasted(len: usize) {
    let text = received(len);
    APP.with_borrow_mut(|app| {
        if let Some(app) = app {
            app.clipboard = Some(text);
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn g1_ui_focused(focused: bool) {
    push(|_| Some(InputEvent::Focused(focused)));
}

fn css_cursor(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Default => "default",
        Cursor::Pointer => "pointer",
        Cursor::Text => "text",
        Cursor::Crosshair => "crosshair",
        Cursor::Move => "move",
        Cursor::Grab => "grab",
        Cursor::Grabbing => "grabbing",
        Cursor::NotAllowed => "not-allowed",
        Cursor::ResizeColumn => "col-resize",
        Cursor::ResizeRow => "row-resize",
        Cursor::Hidden => "none",
    }
}
