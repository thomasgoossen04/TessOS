//! Windows and input. A `Window` opens a native window (Wayland or X11 on Linux), reports its
//! events through `poll_events` and gives `Device::create_surface` what it needs to present.

use std::any::Any;
use std::ffi::c_void;
use std::sync::Arc;

use crate::error::Result;

mod lock;
mod monitor;
mod sys;

pub use lock::{LockEvent, LockId, SessionLock};
pub use monitor::{Monitor, MonitorEvent, Monitors};
pub(crate) use sys::compositor_device;

/// A kernel graphics device, by the numbers of its `/dev/dri` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DrmNode {
    pub(crate) major: u64,
    pub(crate) minor: u64,
}

#[derive(Clone, Debug)]
pub struct WindowOptions {
    pub title: String,
    /// Inner size in logical pixels: the window has [`Window::scale`] times as many pixels.
    pub size: (u32, u32),
    /// Minimum inner size in logical pixels, sent to the compositor as a hint. Tiling compositors
    /// may still give the window less.
    pub min_size: Option<(u32, u32)>,
    pub resizable: bool,
    /// The compositor blends the window with what is behind it by the alpha of each frame, which
    /// holds colors already multiplied by their alpha (see [`crate::Blend::OVER`]).
    pub transparent: bool,
    /// The compositor blurs what shows through a [`transparent`](Self::transparent) window, over
    /// its whole rectangle; [`Window::set_blur_behind`] changes it later. It takes a Wayland
    /// compositor with `org_kde_kwin_blur_manager` and does nothing elsewhere.
    pub blur_behind: bool,
    /// Only used on Linux; ignored elsewhere.
    pub linux: LinuxOptions,
}

#[derive(Clone, Debug, Default)]
pub struct LinuxOptions {
    /// Use X11 even when a Wayland compositor is running.
    pub x11: bool,
    /// The name of the app's `.desktop` file without the ending, by which desktops find its icon
    /// and group its windows, and which compositor rules match: the Wayland app id and the X11
    /// class. `"g1"` when empty.
    pub app_id: String,
    /// Show a layer-shell surface (a bar, launcher or notification) instead of a window. Needs a
    /// Wayland compositor with `zwlr_layer_shell_v1`; opening fails without one.
    pub layer: Option<LayerOptions>,
}

/// Where a layer-shell surface sits. [`WindowOptions::size`] is its size, where `0` stretches that
/// dimension between two opposite anchored edges; `title` and `resizable` don't apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerOptions {
    pub layer: Layer,
    /// The screen edges the surface sticks to. With none it is centered.
    pub anchor: Anchor,
    /// Logical pixels along the anchored edge that windows stay out of. `0` reserves nothing and
    /// keeps out of what others reserve; `-1` reserves nothing and covers what others reserve.
    pub exclusive_zone: i32,
    /// Distance from the anchored edges.
    pub margin: Margin,
    pub keyboard: KeyboardInteractivity,
    pub grab: FocusGrab,
    /// The name compositor rules match the surface by; `"g1"` when empty.
    pub namespace: String,
    /// The [`Monitor::name`] to show the surface on. `None` leaves the choice to the compositor.
    pub monitor: Option<String>,
}

/// The stacking order of layer-shell surfaces, bottom to top. Windows are between `Bottom` and
/// `Top`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    Background,
    Bottom,
    #[default]
    Top,
    Overlay,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anchor {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

/// Logical pixels between a surface and each edge it is anchored to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Margin {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

/// Whether a layer-shell surface gets keyboard input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardInteractivity {
    /// Never: bars and notifications.
    #[default]
    None,
    /// Takes the keyboard while shown (on `Top` and `Overlay`): launchers and lock prompts.
    Exclusive,
    /// Gets the keyboard when the user focuses it, as a window does. Compositors with a
    /// layer-shell older than version 4 treat it as `None`.
    OnDemand,
}

/// Whether a layer-shell surface that opens holds on to the focus until the user presses a mouse
/// button outside it. It goes with [`KeyboardInteractivity::OnDemand`]. It takes a Wayland compositor
/// with `hyprland_focus_grab_v1`; others give the focus as `keyboard` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusGrab {
    #[default]
    None,
    /// The surface stays open and is focused as `keyboard` says from then on: panels.
    UntilClick,
    /// The surface then reports [`Event::CloseRequested`]: menus and popovers.
    CloseOnClick,
}

impl Default for WindowOptions {
    fn default() -> Self {
        WindowOptions {
            title: "g1".into(),
            size: (1280, 720),
            min_size: None,
            resizable: true,
            transparent: false,
            blur_behind: false,
            linux: LinuxOptions::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Other(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Unknown,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    Escape,
    Enter,
    Space,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    LeftShift,
    RightShift,
    LeftCtrl,
    RightCtrl,
    LeftAlt,
    RightAlt,
    LeftSuper,
    RightSuper,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Minus,
    Equal,
    LeftBracket,
    RightBracket,
    Backslash,
    Semicolon,
    Quote,
    Backquote,
    Comma,
    Period,
    Slash,
}

impl Key {
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Key::LeftShift
                | Key::RightShift
                | Key::LeftCtrl
                | Key::RightCtrl
                | Key::LeftAlt
                | Key::RightAlt
                | Key::LeftSuper
                | Key::RightSuper
        )
    }
}

/// What the mouse pointer looks like over a window, drawn by the system in the user's own theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Default,
    /// Over links.
    Pointer,
    Text,
    Crosshair,
    Move,
    /// Over something that can be dragged, and `Grabbing` while it is.
    Grab,
    Grabbing,
    NotAllowed,
    /// Over an edge that moves left and right.
    ResizeColumn,
    /// Over an edge that moves up and down.
    ResizeRow,
    /// No pointer, such as over a video or a presentation.
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    CloseRequested,
    /// The inner size in pixels changed.
    Resized {
        width: u32,
        height: u32,
    },
    Focused(bool),
    /// A physical key, named by its position on a US keyboard. `scancode` is the platform's code.
    KeyDown {
        key: Key,
        scancode: u32,
        repeat: bool,
    },
    KeyUp {
        key: Key,
        scancode: u32,
    },
    /// Text typed with the keyboard, after the keyboard layout and modifiers are applied. Follows
    /// the `KeyDown` that typed it; control characters are left out.
    Text(String),
    /// Pointer position in pixels from the window's top left corner.
    MouseMoved {
        x: f64,
        y: f64,
    },
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    /// Scroll distance in lines; positive `y` scrolls up.
    Scroll {
        x: f32,
        y: f32,
    },
    /// Files dragged from this or another program are over the window, or moved there. The position is
    /// as in `MouseMoved`, which doesn't come meanwhile. [`Window::accept_files`] answers it.
    FilesOver {
        x: f64,
        y: f64,
        /// What the program they come from allows.
        actions: DropActions,
    },
    /// The files went elsewhere, or were let go of without being accepted.
    FilesLeft,
    /// The files were let go of where the latest `FilesOver` was. Moving them is up to this program.
    FilesDropped {
        /// A `text/uri-list`: one URI per line, and comments after `#`.
        uri_list: String,
        action: DropAction,
    },
    /// The button of a drag that [`Window::start_drag`] began came up, wherever that was.
    DragEnded,
}

/// What becomes of files that are dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAction {
    Copy,
    Move,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropActions {
    pub copy: bool,
    pub moves: bool,
}

/// Files to drag out of a window; see [`Window::start_drag`].
#[derive(Clone, Debug, Default)]
pub struct FileDrag {
    /// A `text/uri-list`: one URI per line, CRLF-ended.
    pub uri_list: String,
    /// What the program that gets them may do. One that moves them does so itself.
    pub actions: DropActions,
    /// What is drawn at the pointer, over every window.
    pub icon: Option<DragIcon>,
}

/// The picture at the pointer during a drag.
#[derive(Clone, Debug, Default)]
pub struct DragIcon {
    /// RGBA with straight alpha, row by row from the top.
    pub pixels: Vec<u8>,
    /// In pixels, each a multiple of `scale`.
    pub size: (u32, u32),
    /// Pixels per logical pixel.
    pub scale: u32,
    /// The point of the picture that is at the pointer, in logical pixels.
    pub hotspot: (i32, i32),
}

/// The platform handles a graphics API needs to draw into a window. The handles stay valid while
/// `keep_alive` lives.
#[derive(Clone)]
pub struct NativeWindow {
    pub handle: NativeHandle,
    /// Inner size in pixels when the window was queried.
    pub size: (u32, u32),
    /// Whether the window was opened with [`WindowOptions::transparent`].
    pub transparent: bool,
    pub(crate) keep_alive: Arc<dyn Any + Send + Sync>,
}

#[derive(Clone, Copy, Debug)]
pub enum NativeHandle {
    Wayland {
        display: *mut c_void,
        surface: *mut c_void,
    },
    Xlib {
        display: *mut c_void,
        window: u64,
    },
    Win32 {
        instance: *mut c_void,
        window: *mut c_void,
    },
    Cocoa {
        view: *mut c_void,
    },
    /// The canvas the page's script runs the program in.
    Canvas,
}

// SAFETY: the pointers are opaque handles that are only passed on to graphics APIs, which accept
// them from any thread; `keep_alive` keeps what they point to alive.
unsafe impl Send for NativeWindow {}
// SAFETY: as above, the handles are never dereferenced by this crate.
unsafe impl Sync for NativeWindow {}

pub struct Window {
    sys: sys::Window,
}

/// Ends a [`Window::wait_events`] from any thread, such as when work finishes in the background.
#[derive(Clone)]
pub struct Waker(sys::Waker);

impl Waker {
    pub fn wake(&self) {
        self.0.wake();
    }
}

impl Window {
    pub fn open(options: WindowOptions) -> Result<Window> {
        Ok(Window {
            sys: sys::Window::open(&options)?,
        })
    }

    /// Collects the events that arrived since the last call, without waiting.
    pub fn poll_events(&mut self, out: &mut Vec<Event>) -> Result<()> {
        self.sys.poll_events(out)
    }

    /// Like `poll_events`, but sleeps until at least one event arrives or `timeout` passes.
    pub fn wait_events(
        &mut self,
        out: &mut Vec<Event>,
        timeout: std::time::Duration,
    ) -> Result<()> {
        self.sys.wait_events(out, timeout)
    }

    /// Inner size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.sys.size()
    }

    /// Pixels per logical pixel on the monitor showing the window, as the system is set up
    /// (`1.0` when it doesn't say). A change that resizes the window reports `Resized`.
    pub fn scale(&self) -> f32 {
        self.sys.scale()
    }

    pub fn set_title(&mut self, title: &str) {
        self.sys.set_title(title);
    }

    /// Changes the mouse pointer over the window. On Wayland it takes a compositor with
    /// `wp_cursor_shape_manager_v1`, except for `Cursor::Hidden`; others keep the pointer they show.
    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.sys.set_cursor(cursor);
    }

    /// Turns [`WindowOptions::blur_behind`] on or off. It shows with the next frame presented.
    pub fn set_blur_behind(&mut self, blur: bool) {
        self.sys.set_blur_behind(blur);
    }

    /// Limits the part of the surface that takes the mouse to `[x, y, width, height]` in logical
    /// pixels; a press elsewhere goes to what is below. `None` is all of it. It takes effect with
    /// the next frame presented, on Wayland only. A surface with [`FocusGrab::CloseOnClick`] keeps
    /// all of it where the compositor has no focus grab, so that it sees the presses outside itself.
    pub fn set_input_region(&mut self, region: Option<[i32; 4]>) {
        self.sys.set_input_region(region);
    }

    pub fn waker(&self) -> Waker {
        Waker(self.sys.waker())
    }

    /// Puts `text` on the system clipboard. Wayland accepts it only from the window that has the
    /// keyboard, after a key or button press.
    pub fn set_clipboard(&mut self, text: &str) {
        self.sys.set_clipboard(text);
    }

    /// Starts dragging files out of this window, to other programs and to its own parts. From then on
    /// the mouse belongs to the drag: the window hears of it through [`Event::FilesOver`] while it
    /// is over the window, and [`Event::DragEnded`] says that the button came up. Call it while the
    /// button that began the drag is held. False where it can't be done, which is everywhere but on
    /// Wayland; the window then keeps the mouse.
    pub fn start_drag(&mut self, drag: &FileDrag) -> bool {
        self.sys.start_drag(drag)
    }

    /// Answers [`Event::FilesOver`]: what letting go of the files where they are would do, which the
    /// pointer shows. `None`, as after they entered, refuses them.
    pub fn accept_files(&mut self, action: Option<DropAction>) {
        self.sys.accept_files(action);
    }

    /// The text on the system clipboard, if it holds any.
    pub fn clipboard(&mut self) -> Option<String> {
        self.sys.clipboard()
    }

    /// What names this window to other programs, as the `parent_window` that desktop portals put
    /// their dialogs over. It stays the same and valid until the window closes. `None` on Wayland
    /// compositors without `zxdg_exporter_v2`, for layer-shell and lock surfaces, and on systems
    /// other than Linux.
    pub fn portal_handle(&mut self) -> Option<String> {
        self.sys.portal_handle()
    }

    /// Asks to be told when the next frame presented has been shown and it is time for another.
    /// Call it right before `Frame::present`, then hold back the next frame until [`frame_ready`]
    /// says so. A vsynced present of a window that can't be seen may otherwise block until it can.
    ///
    /// [`frame_ready`]: Window::frame_ready
    pub fn request_frame(&mut self) {
        self.sys.request_frame();
    }

    /// Whether the compositor wants a frame. It answers a [`request_frame`] during
    /// `poll_events` or `wait_events`, which return early for it, and not while the window is
    /// hidden. Always true where the window system doesn't say.
    ///
    /// [`request_frame`]: Window::request_frame
    pub fn frame_ready(&self) -> bool {
        self.sys.frame_ready()
    }

    pub fn native_window(&self) -> NativeWindow {
        self.sys.native_window()
    }
}
