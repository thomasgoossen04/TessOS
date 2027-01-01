//! A UI framework. A `View` builds a tree of `Element`s from its state every frame (`row()`,
//! `label("hi")`, `button("Save")`), styled with builder methods and laid out as flex boxes;
//! controls report what the user did last frame (`clicked()`, `changed()`). `Ui` turns input into
//! `DrawList`s without knowing about windows; `run` shows a view in a desktop window drawn with
//! `g1-gpu` or in a web page, and `ImageRenderer` draws one into an image. See `docs/ui/`.

mod color;
mod controls;
mod cx;
mod desktop;
#[cfg(feature = "dialog")]
mod dialog;
mod element;
mod event;
mod geom;
mod image;
mod kept;
mod layout;
mod paint;
mod shader;
mod shape;
mod software;
pub mod store;
mod style;
mod sys;
mod text;
mod theme;
mod ui;

pub use color::Color;
pub use controls::{
    TextField, button, checkbox, divider, primary_button, progress, slider, switch, tabs,
    text_input,
};
pub use cx::{Cx, DragOut, Waker, with_cx};
pub use desktop::{AppOptions, ImageRenderer, LockOptions, run, run_lock};
#[cfg(feature = "dialog")]
pub use dialog::{DialogError, FileDialog, FileDialogHandle, FileDialogKind, FileFilter};
pub use element::{
    Element, canvas, canvas_with, column, div, image, label, row, scroll_rows, scroll_x, scroll_y,
    shader, shader_static, spacer,
};
pub use event::{
    Action, ClipboardEdit, Cursor, Drag, DropAction, ElementId, FilesDropped, FilesOver,
    InputEvent, Key, KeyPress, Modifiers, MouseButton, Shortcut,
};
pub use g1_gpu::{
    Anchor, FocusGrab, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, Margin, Monitor,
    MonitorEvent, Monitors, WindowOptions,
};
pub use geom::{Edges, Point, Rect, Size};
pub use image::Image;
pub use paint::{DrawCommand, DrawList};
pub use shader::{Shader, ShaderParams, SoftwareShader};
pub use shape::Shape;
pub use software::SoftwareRenderer;
pub use style::{
    Align, Direction, Justify, Length, Motion, Overflow, OverlayOptions, Position, Shadow, Shadows,
    Side, Style, TextStyle, Visual,
};
pub use text::Font;
pub use theme::Theme;
pub use ui::{Ui, View};

g1_core::error! {
    /// What can go wrong while running a UI.
    pub enum Error {
        /// The window or the GPU failed.
        Gpu { source: g1_gpu::Error } => "{source}",
        /// `Font::load` was given bytes that aren't a TrueType font with `glyf` outlines.
        Font => "not a TrueType font with glyf outlines",
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/index.md")]
struct DocsUi;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/elements-and-layout.md")]
struct DocsElementsAndLayout;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/input-and-actions.md")]
struct DocsInputAndActions;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/controls.md")]
struct DocsControls;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/frames.md")]
struct DocsFrames;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/web.md")]
struct DocsWeb;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/images.md")]
struct DocsImages;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ui/lock-screen.md")]
struct DocsLockScreen;

#[cfg(all(doctest, feature = "dialog"))]
#[doc = include_str!("../../../docs/ui/dialogs.md")]
struct DocsDialogs;
