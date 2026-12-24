//! Runs a `g1_ui::View` before the root filesystem is mounted: on a DRM/KMS display drawn by the
//! CPU, typed on with evdev keyboards through an XKB layout. It needs no display server, GPU
//! driver, service manager or network. See `docs/boot/`.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use g1_ui::{Key, Modifiers, Shortcut, Theme, View};

mod sys;

g1_core::error! {
    /// Why `run` could not show the view or had to stop.
    pub enum Error {
        /// `run` was called on a system other than Linux.
        Unsupported => "the early-boot backend needs Linux",
        /// A shared library the backend loads is missing or lacks a symbol.
        Library { name: &'static str } => "can't load {name}",
        /// XKB has no keymap for the layout, or its data files are missing.
        Keymap { layout: String, variant: String } =>
            "no keymap for layout `{layout}`, variant `{variant}`",
        /// No DRM device with a connected screen could be opened and set up.
        NoDisplay { cause: io::Error } => "no usable display: {cause}",
        /// The display was working and failed, and no other one took its place.
        DisplayLost { cause: io::Error } => "the display failed: {cause}",
        /// No keyboard appeared within `BootOptions::keyboard_timeout`.
        NoKeyboard => "no keyboard",
        /// Waiting for input failed.
        Input { cause: io::Error } => "input failed: {cause}",
    }
}

impl Error {
    /// Whether the view was never shown.
    pub fn is_startup(&self) -> bool {
        matches!(
            self,
            Error::Unsupported
                | Error::Library { .. }
                | Error::Keymap { .. }
                | Error::NoDisplay { .. }
        )
    }
}

/// How `run` ended without an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The view called `Cx::close`.
    Closed,
    /// The user pressed `BootOptions::cancel`, or the process got `SIGINT`, `SIGTERM`, `SIGHUP` or
    /// `SIGQUIT`.
    Cancelled,
}

/// An XKB keymap, by the names `localectl` and `xorg.conf` use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    pub layout: String,
    /// Empty for the layout's basic variant.
    pub variant: String,
    pub model: String,
    /// Comma-separated XKB options such as `ctrl:nocaps`; empty for none.
    pub options: String,
}

impl Keymap {
    pub fn new(layout: &str, variant: &str) -> Keymap {
        Keymap {
            layout: layout.into(),
            variant: variant.into(),
            ..Keymap::default()
        }
    }
}

impl Default for Keymap {
    /// The US layout on a 105-key PC keyboard.
    fn default() -> Keymap {
        Keymap {
            layout: "us".into(),
            variant: String::new(),
            model: "pc105".into(),
            options: String::new(),
        }
    }
}

/// Options for `run`.
#[derive(Clone, Debug)]
pub struct BootOptions {
    pub keymap: Keymap,
    /// The compose table that makes dead keys work. A missing file leaves them typing nothing.
    pub compose: PathBuf,
    /// The theme of the first frame; views apply their own in `render`.
    pub theme: Theme,
    /// Screen pixels per logical pixel. None picks 1, or 2 on screens 1600 pixels tall or more.
    pub scale: Option<f32>,
    /// The press that ends `run` with `Outcome::Cancelled`, ahead of the view. None for no such key.
    pub cancel: Option<Shortcut>,
    /// How long to wait at the start for a screen to appear.
    pub display_timeout: Duration,
    /// How long to stay without any keyboard before failing. None waits forever.
    pub keyboard_timeout: Option<Duration>,
    pub repeat_delay: Duration,
    pub repeat_interval: Duration,
}

impl Default for BootOptions {
    fn default() -> BootOptions {
        BootOptions {
            keymap: Keymap::default(),
            compose: "/usr/share/X11/locale/en_US.UTF-8/Compose".into(),
            theme: Theme::dark(),
            scale: None,
            cancel: Some(Shortcut {
                key: Key::Escape,
                modifiers: Modifiers::default(),
            }),
            display_timeout: Duration::from_secs(10),
            keyboard_timeout: Some(Duration::from_secs(60)),
            repeat_delay: Duration::from_millis(600),
            repeat_interval: Duration::from_millis(40),
        }
    }
}

/// Shows `view` full screen until it calls `Cx::close` or the user cancels. Needs root: it takes
/// the display and the keyboards, and switches the console to graphics mode. All of them are given
/// back before it returns, and also when the view panics.
pub fn run(view: &mut dyn View, options: BootOptions) -> Result<Outcome, Error> {
    sys::run(view, options)
}

/// Returns the console to text mode after a greeter that was killed or aborted before it could. It
/// changes nothing on a console that is in text mode.
pub fn restore_console() {
    sys::restore_console();
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/boot/index.md")]
struct DocsBoot;
