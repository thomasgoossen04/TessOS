//! Colors, text attributes and the [`Style`] that combines them.

use std::fmt::Write;

/// A terminal color. The sixteen named ones exist on every terminal; the Linux console maps
/// `Indexed` and `Rgb` onto the nearest of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// The terminal's default foreground or background.
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
    White,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

g1_core::bitflags! {
    /// Text attributes.
    pub struct Modifier: u8 {
        const BOLD = 1 << 0;
        const DIM = 1 << 1;
        const ITALIC = 1 << 2;
        const UNDERLINED = 1 << 3;
        const REVERSED = 1 << 4;
        const CROSSED_OUT = 1 << 5;
    }
}

/// How text looks. A `None` color keeps what is underneath.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub modifiers: Modifier,
}

impl Style {
    pub const fn new() -> Style {
        Style {
            fg: None,
            bg: None,
            modifiers: Modifier::empty(),
        }
    }

    /// This style with `over` on top: its colors win and the modifiers add up.
    pub fn patch(mut self, over: Style) -> Style {
        self.fg = over.fg.or(self.fg);
        self.bg = over.bg.or(self.bg);
        self.modifiers |= over.modifiers;
        self
    }
}

/// Shorthands for styling a [`Style`], or anything that has one: `"error".red().bold()`.
pub trait Stylize: Sized {
    type Output;

    /// Lays `style` over the current one.
    fn style(self, style: Style) -> Self::Output;

    fn fg(self, color: Color) -> Self::Output {
        self.style(Style {
            fg: Some(color),
            ..Style::new()
        })
    }

    fn bg(self, color: Color) -> Self::Output {
        self.style(Style {
            bg: Some(color),
            ..Style::new()
        })
    }

    fn modifier(self, modifiers: Modifier) -> Self::Output {
        self.style(Style {
            modifiers,
            ..Style::new()
        })
    }

    fn red(self) -> Self::Output {
        self.fg(Color::Red)
    }

    fn green(self) -> Self::Output {
        self.fg(Color::Green)
    }

    fn yellow(self) -> Self::Output {
        self.fg(Color::Yellow)
    }

    fn blue(self) -> Self::Output {
        self.fg(Color::Blue)
    }

    fn magenta(self) -> Self::Output {
        self.fg(Color::Magenta)
    }

    fn cyan(self) -> Self::Output {
        self.fg(Color::Cyan)
    }

    fn dark_gray(self) -> Self::Output {
        self.fg(Color::DarkGray)
    }

    fn bold(self) -> Self::Output {
        self.modifier(Modifier::BOLD)
    }

    fn dim(self) -> Self::Output {
        self.modifier(Modifier::DIM)
    }

    fn italic(self) -> Self::Output {
        self.modifier(Modifier::ITALIC)
    }

    fn underlined(self) -> Self::Output {
        self.modifier(Modifier::UNDERLINED)
    }

    fn reversed(self) -> Self::Output {
        self.modifier(Modifier::REVERSED)
    }
}

impl Stylize for Style {
    type Output = Style;

    fn style(self, style: Style) -> Style {
        self.patch(style)
    }
}

/// The SGR sequence that selects exactly `fg`, `bg` and `modifiers`.
pub(crate) fn sgr(out: &mut String, fg: Color, bg: Color, modifiers: Modifier) {
    out.push_str("\x1b[0");
    let codes = [
        (Modifier::BOLD, ";1"),
        (Modifier::DIM, ";2"),
        (Modifier::ITALIC, ";3"),
        (Modifier::UNDERLINED, ";4"),
        (Modifier::REVERSED, ";7"),
        (Modifier::CROSSED_OUT, ";9"),
    ];
    for (modifier, code) in codes {
        if modifiers.intersects(modifier) {
            out.push_str(code);
        }
    }
    color(out, fg, 30);
    color(out, bg, 40);
    out.push('m');
}

/// `base` is 30 for the foreground and 40 for the background.
fn color(out: &mut String, color: Color, base: u8) {
    use Color::*;
    let code = match color {
        Reset => return,
        Black => base,
        Red => base + 1,
        Green => base + 2,
        Yellow => base + 3,
        Blue => base + 4,
        Magenta => base + 5,
        Cyan => base + 6,
        Gray => base + 7,
        DarkGray => base + 60,
        LightRed => base + 61,
        LightGreen => base + 62,
        LightYellow => base + 63,
        LightBlue => base + 64,
        LightMagenta => base + 65,
        LightCyan => base + 66,
        White => base + 67,
        Indexed(i) => {
            let _ = write!(out, ";{};5;{i}", base + 8);
            return;
        }
        Rgb(r, g, b) => {
            let _ = write!(out, ";{};2;{r};{g};{b}", base + 8);
            return;
        }
    };
    let _ = write!(out, ";{code}");
}
