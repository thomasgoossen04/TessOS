//! Input and identity: the events a platform feeds the UI, keys and shortcuts, element ids and
//! the actions views receive.

use crate::geom::{Point, Rect};

/// Identifies an element across frames, so a click on last frame's layout reaches this frame's
/// element. Built from a name (`ElementId::new("save")`, or `.id("save")` on an element).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ElementId(pub u64);

impl ElementId {
    pub const NONE: ElementId = ElementId(0);

    pub const fn new(name: &str) -> ElementId {
        let bytes = name.as_bytes();
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut i = 0;
        while i < bytes.len() {
            hash ^= bytes[i] as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            i += 1;
        }
        ElementId(mix(hash) | 1)
    }

    /// A distinct id derived from this one, for the parts of a control.
    pub const fn child(self, index: u64) -> ElementId {
        ElementId(mix(self.0 ^ mix(index.wrapping_add(0x9e37_79b9_7f4a_7c15))) | 1)
    }

    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

impl From<&str> for ElementId {
    fn from(name: &str) -> ElementId {
        ElementId::new(name)
    }
}

pub(crate) const fn mix(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Something that happened in the UI that the view handles in `View::on_action`: a click on an
/// element with `on_click`, a shortcut, or `Cx::dispatch`. `kind` says what, `data` which one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Action {
    pub kind: u32,
    pub data: u64,
}

impl Action {
    pub const fn new(kind: u32) -> Action {
        Action { kind, data: 0 }
    }

    pub const fn with_data(self, data: u64) -> Action {
        Action {
            kind: self.kind,
            data,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// A key, named by its position on a US keyboard. Left and right modifier keys are one key each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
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
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Shift,
    Ctrl,
    Alt,
    Meta,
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

const NAMED_KEYS: [(&str, Key); 41] = [
    ("-", Key::Minus),
    ("=", Key::Equal),
    ("[", Key::LeftBracket),
    ("]", Key::RightBracket),
    ("\\", Key::Backslash),
    (";", Key::Semicolon),
    ("'", Key::Quote),
    ("`", Key::Backquote),
    (",", Key::Comma),
    (".", Key::Period),
    ("/", Key::Slash),
    ("escape", Key::Escape),
    ("esc", Key::Escape),
    ("enter", Key::Enter),
    ("return", Key::Enter),
    ("space", Key::Space),
    ("tab", Key::Tab),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("del", Key::Delete),
    ("insert", Key::Insert),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("f1", Key::F1),
    ("f2", Key::F2),
    ("f3", Key::F3),
    ("f4", Key::F4),
    ("f5", Key::F5),
    ("f6", Key::F6),
    ("f7", Key::F7),
    ("f8", Key::F8),
    ("f9", Key::F9),
    ("f10", Key::F10),
    ("f11", Key::F11),
    ("f12", Key::F12),
];

const LETTERS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

const DIGITS: [Key; 10] = [
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

impl Key {
    /// A key by name, case ignored: a letter, a digit, or a name such as `Enter`, `Esc`, `Left`,
    /// `PageUp`, `F5`.
    pub fn from_name(name: &str) -> Option<Key> {
        let lower = name.to_ascii_lowercase();
        let mut chars = lower.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if c.is_ascii_lowercase() {
                return Some(LETTERS[(c as u8 - b'a') as usize]);
            }
            if c.is_ascii_digit() {
                return Some(DIGITS[(c as u8 - b'0') as usize]);
            }
        }
        NAMED_KEYS
            .iter()
            .find(|(n, _)| *n == lower)
            .map(|&(_, key)| key)
    }
}

/// The modifier keys held down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// The Windows, Command or Super key.
    pub meta: bool,
}

/// A key press as views and controls see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    pub repeat: bool,
}

/// What a key press asks of the clipboard; see `KeyPress::clipboard_edit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardEdit {
    Copy,
    Cut,
    Paste,
}

impl KeyPress {
    /// Whether the press stands for copy, cut or paste in a text: Ctrl or Cmd with C, X or V, or
    /// Ctrl+Insert, Shift+Delete and Shift+Insert.
    pub fn clipboard_edit(&self) -> Option<ClipboardEdit> {
        let m = self.modifiers;
        let command = (m.ctrl || m.meta) && !m.alt;
        match self.key {
            Key::C | Key::Insert if command => Some(ClipboardEdit::Copy),
            Key::X if command => Some(ClipboardEdit::Cut),
            Key::V if command => Some(ClipboardEdit::Paste),
            Key::Delete if m.shift && !command && !m.alt => Some(ClipboardEdit::Cut),
            Key::Insert if m.shift && !m.alt => Some(ClipboardEdit::Paste),
            _ => None,
        }
    }
}

/// What the mouse pointer looks like over an element; see `Element::cursor`.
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

/// The left mouse button held on an element, from `Cx::drag`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// Where the element was when the button went down on it. Placing it at `from` moved by
    /// [`Drag::moved`] keeps it under the mouse, also after it was held at a limit.
    pub from: Rect,
    /// Where the button went down.
    pub start: Point,
    /// Where the mouse is.
    pub at: Point,
    /// Whether the button came up; this frame is the drag's last.
    pub released: bool,
}

impl Drag {
    /// How far the mouse is from where the button went down.
    pub fn moved(&self) -> Point {
        Point::new(self.at.x - self.start.x, self.at.y - self.start.y)
    }
}

/// An input event, in logical pixels. Platform drivers translate their events into these.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    MouseMoved(Point),
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    /// Wheel distance in lines; positive `y` scrolls up (toward the start of the content).
    Scroll {
        x: f32,
        y: f32,
    },
    KeyDown {
        key: Key,
        repeat: bool,
    },
    KeyUp(Key),
    /// Text typed with the keyboard, after the layout is applied; no control characters.
    Text(String),
    /// The window gained or lost keyboard focus.
    Focused(bool),
    /// The clipboard's text, in answer to `Cx::request_paste`.
    Paste(String),
    /// Files dragged from this or another window are over the window, or moved there.
    FilesOver(FilesOver),
    /// The files went elsewhere, or were let go of without being accepted.
    FilesLeft,
    /// The files were let go of where they were last.
    FilesDropped(FilesDropped),
    /// The system took over a drag of files that `Cx::start_drag_out` asked for, and the mouse
    /// with it.
    DragOutStarted,
    /// The button of that drag came up, wherever that was.
    DragOutEnded,
}

/// What becomes of files that are dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAction {
    Copy,
    Move,
}

/// Files held over the window; see `Cx::files_over`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilesOver {
    pub at: Point,
    /// What the program they come from allows.
    pub can_copy: bool,
    pub can_move: bool,
}

/// Files let go of over the window; see `Cx::files_dropped`.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesDropped {
    /// A `text/uri-list`: one URI per line, and comments after `#`.
    pub uri_list: String,
    /// What to do with them, as the view and the program they come from agreed.
    pub action: DropAction,
}

/// A key combination such as `Ctrl+S`, parsed by `Shortcut::parse`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Shortcut {
    /// Parses `"Ctrl+Shift+S"`: modifiers (`Ctrl`, `Shift`, `Alt`, `Meta`/`Cmd`/`Super`) and one
    /// key, joined with `+`, case ignored. None when a part is unknown or the key is missing.
    pub fn parse(spec: &str) -> Option<Shortcut> {
        let mut modifiers = Modifiers::default();
        let mut key = None;
        for part in spec.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "shift" => modifiers.shift = true,
                "alt" | "option" => modifiers.alt = true,
                "meta" | "cmd" | "super" | "win" => modifiers.meta = true,
                _ if key.is_none() => key = Some(Key::from_name(part)?),
                _ => return None,
            }
        }
        Some(Shortcut {
            key: key?,
            modifiers,
        })
    }

    pub fn matches(&self, press: &KeyPress) -> bool {
        self.key == press.key && self.modifiers == press.modifiers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_from_names_are_stable_and_distinct() {
        assert_eq!(ElementId::new("save"), ElementId::from("save"));
        assert_ne!(ElementId::new("save"), ElementId::new("open"));
        assert_ne!(ElementId::new("a").child(0), ElementId::new("a").child(1));
        assert!(!ElementId::new("").is_none());
    }

    #[test]
    fn parses_shortcuts() {
        let s = Shortcut::parse("Ctrl+Shift+S").expect("valid");
        assert_eq!(s.key, Key::S);
        assert!(s.modifiers.ctrl && s.modifiers.shift && !s.modifiers.alt);
        assert_eq!(Shortcut::parse("esc").map(|s| s.key), Some(Key::Escape));
        assert_eq!(Shortcut::parse("Ctrl+5").map(|s| s.key), Some(Key::Num5));
        assert_eq!(Shortcut::parse("Ctrl+"), None);
        assert_eq!(Shortcut::parse("Ctrl+Nope"), None);
        assert_eq!(Shortcut::parse("A+B"), None);
    }

    #[test]
    fn shortcuts_need_the_exact_modifiers() {
        let s = Shortcut::parse("Ctrl+S").expect("valid");
        let press = |ctrl, shift| KeyPress {
            key: Key::S,
            modifiers: Modifiers {
                ctrl,
                shift,
                ..Modifiers::default()
            },
            repeat: false,
        };
        assert!(s.matches(&press(true, false)));
        assert!(!s.matches(&press(true, true)));
        assert!(!s.matches(&press(false, false)));
    }
}
