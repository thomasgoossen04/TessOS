//! `run` and its options, and what the drivers of `g1-gpu` windows share: the renderer and the
//! translation of window events into `InputEvent`s in logical pixels. The window loop itself is
//! `sys/window.rs`.

use g1_gpu::{Event, WindowOptions};

use crate::Error;
use crate::event::{DropAction, FilesDropped, FilesOver, InputEvent, Key, MouseButton};
use crate::geom::Point;
use crate::theme::Theme;
use crate::ui::View;

pub(crate) mod atlas;
mod locker;
mod offscreen;
pub(crate) mod renderer;
pub(crate) mod shown;

pub use locker::{LockOptions, run_lock};
pub use offscreen::ImageRenderer;

#[derive(Clone, Debug)]
pub struct AppOptions {
    pub window: WindowOptions,
    pub theme: Theme,
    /// Window pixels per logical pixel. `0.0` uses the `G1_UI_SCALE` environment variable, or
    /// the scale the system gives the window's monitor.
    pub scale: f32,
    pub vsync: bool,
    /// Draw frames continuously and close after this many, for smoke tests.
    pub frame_limit: Option<u64>,
    /// Identifier that namespaces [`crate::store::local`]. Defaults to `window.title`.
    pub storage_id: Option<String>,
}

impl Default for AppOptions {
    fn default() -> AppOptions {
        AppOptions {
            window: WindowOptions {
                title: "g1".into(),
                size: (1024, 720),
                ..WindowOptions::default()
            },
            theme: Theme::dark(),
            scale: 0.0,
            vsync: true,
            frame_limit: None,
            storage_id: None,
        }
    }
}

/// Shows `view` in a window until it is closed (or the view calls `Cx::close`). In a web page it
/// fills the page's canvas instead, and `run` doesn't return: end `main` with it.
pub fn run(view: &mut dyn View, options: AppOptions) -> Result<(), Error> {
    crate::store::set_app_id(
        options
            .storage_id
            .as_deref()
            .unwrap_or(&options.window.title),
    );
    crate::sys::run(view, options)
}

/// The scale the app or the user insists on, over what the system says.
pub(crate) fn forced_scale(requested: f32) -> Option<f32> {
    if requested > 0.0 {
        return Some(requested);
    }
    std::env::var("G1_UI_SCALE")
        .ok()
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|scale| (0.25..=8.0).contains(scale))
}

pub(crate) fn translate(event: Event, scale: f32) -> Option<InputEvent> {
    Some(match event {
        Event::MouseMoved { x, y } => {
            InputEvent::MouseMoved(Point::new(x as f32 / scale, y as f32 / scale))
        }
        Event::MouseDown(button) => InputEvent::MouseDown(mouse_button(button)?),
        Event::MouseUp(button) => InputEvent::MouseUp(mouse_button(button)?),
        Event::Scroll { x, y } => InputEvent::Scroll { x, y },
        Event::KeyDown { key, repeat, .. } => InputEvent::KeyDown {
            key: key_of(key)?,
            repeat,
        },
        Event::KeyUp { key, .. } => InputEvent::KeyUp(key_of(key)?),
        Event::Text(text) => InputEvent::Text(text),
        Event::Focused(focused) => InputEvent::Focused(focused),
        Event::FilesOver { x, y, actions } => InputEvent::FilesOver(FilesOver {
            at: Point::new(x as f32 / scale, y as f32 / scale),
            can_copy: actions.copy,
            can_move: actions.moves,
        }),
        Event::FilesLeft => InputEvent::FilesLeft,
        Event::FilesDropped { uri_list, action } => InputEvent::FilesDropped(FilesDropped {
            uri_list,
            action: match action {
                g1_gpu::DropAction::Copy => DropAction::Copy,
                g1_gpu::DropAction::Move => DropAction::Move,
            },
        }),
        Event::DragEnded => InputEvent::DragOutEnded,
        Event::CloseRequested | Event::Resized { .. } => return None,
    })
}

fn mouse_button(button: g1_gpu::MouseButton) -> Option<MouseButton> {
    match button {
        g1_gpu::MouseButton::Left => Some(MouseButton::Left),
        g1_gpu::MouseButton::Right => Some(MouseButton::Right),
        g1_gpu::MouseButton::Middle => Some(MouseButton::Middle),
        g1_gpu::MouseButton::Other(_) => None,
    }
}

fn key_of(key: g1_gpu::Key) -> Option<Key> {
    use g1_gpu::Key as K;
    Some(match key {
        K::A => Key::A,
        K::B => Key::B,
        K::C => Key::C,
        K::D => Key::D,
        K::E => Key::E,
        K::F => Key::F,
        K::G => Key::G,
        K::H => Key::H,
        K::I => Key::I,
        K::J => Key::J,
        K::K => Key::K,
        K::L => Key::L,
        K::M => Key::M,
        K::N => Key::N,
        K::O => Key::O,
        K::P => Key::P,
        K::Q => Key::Q,
        K::R => Key::R,
        K::S => Key::S,
        K::T => Key::T,
        K::U => Key::U,
        K::V => Key::V,
        K::W => Key::W,
        K::X => Key::X,
        K::Y => Key::Y,
        K::Z => Key::Z,
        K::Num0 => Key::Num0,
        K::Num1 => Key::Num1,
        K::Num2 => Key::Num2,
        K::Num3 => Key::Num3,
        K::Num4 => Key::Num4,
        K::Num5 => Key::Num5,
        K::Num6 => Key::Num6,
        K::Num7 => Key::Num7,
        K::Num8 => Key::Num8,
        K::Num9 => Key::Num9,
        K::Escape => Key::Escape,
        K::Enter => Key::Enter,
        K::Space => Key::Space,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Insert => Key::Insert,
        K::Left => Key::Left,
        K::Right => Key::Right,
        K::Up => Key::Up,
        K::Down => Key::Down,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::LeftShift | K::RightShift => Key::Shift,
        K::LeftCtrl | K::RightCtrl => Key::Ctrl,
        K::LeftAlt | K::RightAlt => Key::Alt,
        K::LeftSuper | K::RightSuper => Key::Meta,
        K::F1 => Key::F1,
        K::F2 => Key::F2,
        K::F3 => Key::F3,
        K::F4 => Key::F4,
        K::F5 => Key::F5,
        K::F6 => Key::F6,
        K::F7 => Key::F7,
        K::F8 => Key::F8,
        K::F9 => Key::F9,
        K::F10 => Key::F10,
        K::F11 => Key::F11,
        K::F12 => Key::F12,
        K::Minus => Key::Minus,
        K::Equal => Key::Equal,
        K::LeftBracket => Key::LeftBracket,
        K::RightBracket => Key::RightBracket,
        K::Backslash => Key::Backslash,
        K::Semicolon => Key::Semicolon,
        K::Quote => Key::Quote,
        K::Backquote => Key::Backquote,
        K::Comma => Key::Comma,
        K::Period => Key::Period,
        K::Slash => Key::Slash,
        K::Unknown => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_positions_become_logical_pixels() {
        let event = translate(Event::MouseMoved { x: 200.0, y: 100.0 }, 2.0);
        assert_eq!(event, Some(InputEvent::MouseMoved(Point::new(100.0, 50.0))));
    }

    #[test]
    fn left_and_right_modifiers_become_one_key() {
        for key in [g1_gpu::Key::LeftCtrl, g1_gpu::Key::RightCtrl] {
            assert_eq!(key_of(key), Some(Key::Ctrl));
        }
        assert_eq!(key_of(g1_gpu::Key::Unknown), None);
    }

    #[test]
    fn an_explicit_scale_wins() {
        assert_eq!(forced_scale(1.5), Some(1.5));
    }
}
