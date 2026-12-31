//! A `Screen` as draw commands on a grid of equal cells. Box drawing, block and braille
//! characters are built from rectangles, so that they join up whatever the font; other characters
//! come from the first font that has them.

use std::path::PathBuf;
use std::sync::OnceLock;

use g1_core::{HashMap, Mutex};
use g1_ui::{Color, DrawCommand, Font, Point, Rect};

use crate::screen::{Cell, CursorShape, Rgb, Screen, Width};
use crate::sys;

/// Monospace families tried for the text, in order, as the file names of their regular, bold,
/// italic and bold italic faces.
const FAMILIES: [[&str; 4]; 6] = [
    [
        "JetBrainsMono-Regular",
        "JetBrainsMono-Bold",
        "JetBrainsMono-Italic",
        "JetBrainsMono-BoldItalic",
    ],
    [
        "DejaVuSansMono",
        "DejaVuSansMono-Bold",
        "DejaVuSansMono-Oblique",
        "DejaVuSansMono-BoldOblique",
    ],
    [
        "NotoSansMono-Regular",
        "NotoSansMono-Bold",
        "NotoSansMono-Italic",
        "NotoSansMono-BoldItalic",
    ],
    [
        "LiberationMono-Regular",
        "LiberationMono-Bold",
        "LiberationMono-Italic",
        "LiberationMono-BoldItalic",
    ],
    [
        "UbuntuMono-R",
        "UbuntuMono-B",
        "UbuntuMono-RI",
        "UbuntuMono-BI",
    ],
    ["consola", "consolab", "consolai", "consolaz"],
];

/// Files asked for characters the text font lacks.
const FALLBACKS: [&str; 8] = [
    "DejaVuSansMono",
    "SymbolsNerdFontMono-Regular",
    "DejaVuSans",
    "NotoSansSymbols2-Regular",
    "NotoSansSymbols-Regular",
    "NotoSansMath-Regular",
    "NotoEmoji-Regular",
    "seguisym",
];

/// The font in the file called `name`, loaded once for the program.
fn load(files: &[PathBuf], name: &str) -> Option<Font> {
    static LOADED: OnceLock<Mutex<HashMap<PathBuf, Option<Font>>>> = OnceLock::new();
    let path = files
        .iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == name))?;
    let mut loaded = LOADED.get_or_init(Default::default).lock();
    *loaded
        .entry(path.clone())
        .or_insert_with(|| Font::load(std::fs::read(path).ok()?).ok())
}

pub(crate) struct Fonts {
    /// Regular, bold, italic, bold italic.
    faces: [Font; 4],
    fallbacks: Vec<Font>,
    pub(crate) size: f32,
}

impl Fonts {
    /// `font` for every style, or else the first monospace family the system has.
    pub(crate) fn new(font: Option<Font>, size: f32) -> Fonts {
        let files = sys::font_files();
        let faces = match font {
            Some(font) => [font; 4],
            None => {
                let family = FAMILIES.iter().find_map(|names| {
                    let regular = load(&files, names[0])?;
                    Some(names.map(|name| load(&files, name).unwrap_or(regular)))
                });
                family.unwrap_or([Font::REGULAR; 4])
            }
        };
        let mut fallbacks: Vec<Font> = FALLBACKS
            .iter()
            .filter_map(|name| load(&files, name))
            .collect();
        fallbacks.push(Font::REGULAR);
        Fonts {
            faces,
            fallbacks,
            size,
        }
    }

    /// The font and glyph drawing `c` in the style asked for.
    fn find(&self, c: char, bold: bool, italic: bool) -> Option<(Font, u16)> {
        let styled = self.faces[usize::from(bold) | usize::from(italic) << 1];
        std::iter::once(styled)
            .chain([self.faces[0]])
            .chain(self.fallbacks.iter().copied())
            .find_map(|font| font.glyph(c).map(|glyph| (font, glyph)))
    }

    /// The cell's size in logical pixels, a whole number of physical ones at `scale`.
    pub(crate) fn cell(&self, scale: f32) -> Metrics {
        let font = self.faces[0];
        let (ascent, descent) = font.line_metrics(self.size);
        let width = (font.advance(self.size, 'M') * scale).round().max(1.0);
        let height = ((ascent + descent) * scale).ceil().max(1.0);
        let baseline = ((height - (ascent + descent) * scale) * 0.5 + ascent * scale).round();
        Metrics {
            width: width / scale,
            height: height / scale,
            baseline: baseline / scale,
            line: (self.size / 14.0 * scale).round().max(1.0) / scale,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Metrics {
    pub(crate) width: f32,
    pub(crate) height: f32,
    baseline: f32,
    /// The thickness of underlines and box lines.
    line: f32,
}

/// What besides the screen decides how it looks.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub(crate) selection: Rgb,
    pub(crate) focused: bool,
}

fn color(c: Rgb) -> Color {
    Color::hex(u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
    Rgb {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
    }
}

/// The cell's foreground and, unless it is the screen's, background.
fn colors(cell: &Cell, screen: &Screen, look: &Look) -> (Rgb, Option<Rgb>) {
    let mut foreground = cell.foreground.unwrap_or(screen.foreground);
    let mut background = cell.background;
    if cell.inverse {
        let under = background.unwrap_or(screen.background);
        background = Some(foreground);
        foreground = under;
    }
    if cell.selected {
        background = Some(look.selection);
    }
    if cell.faint {
        foreground = mix(foreground, background.unwrap_or(screen.background), 0.4);
    }
    if cell.invisible {
        foreground = background.unwrap_or(screen.background);
    }
    (foreground, background)
}

struct Painter {
    out: Vec<DrawCommand>,
    clip: Rect,
}

impl Painter {
    fn rect(&mut self, rect: Rect, color: Color) {
        self.out.push(DrawCommand::Rect {
            rect,
            clip: self.clip,
            color,
            corner_radius: 0.0,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        });
    }
}

/// Draws `screen` into an area of `width` by `height` logical pixels.
pub(crate) fn draw(
    screen: &Screen,
    fonts: &Fonts,
    look: &Look,
    scale: f32,
    (width, height): (f32, f32),
) -> Vec<DrawCommand> {
    let cell = fonts.cell(scale);
    let mut painter = Painter {
        out: Vec::new(),
        clip: Rect::new(0.0, 0.0, width, height),
    };
    painter.rect(painter.clip, color(screen.background));
    for row in 0..screen.rows {
        backgrounds(&mut painter, screen, look, cell, row);
    }
    let cursor = screen.cursor;
    let solid = |shape| shape == CursorShape::Block && look.focused;
    if let Some(cursor) = cursor {
        let wide = screen.row(cursor.row)[usize::from(cursor.column)].width == Width::Two;
        let columns = if wide { 2.0 } else { 1.0 };
        let area = Rect::new(
            f32::from(cursor.column) * cell.width,
            f32::from(cursor.row) * cell.height,
            cell.width * columns,
            cell.height,
        );
        let ink = color(cursor.color.unwrap_or(screen.foreground));
        let line = cell.line * 2.0;
        match cursor.shape {
            shape if solid(shape) => painter.rect(area, ink),
            CursorShape::Bar if look.focused => {
                painter.rect(Rect::new(area.x, area.y, line, area.height), ink);
            }
            CursorShape::Underline if look.focused => {
                let y = area.bottom() - line;
                painter.rect(Rect::new(area.x, y, area.width, line), ink);
            }
            _ => painter.out.push(DrawCommand::Rect {
                rect: area,
                clip: painter.clip,
                color: Color::TRANSPARENT,
                corner_radius: 0.0,
                border_width: cell.line,
                border_color: ink,
            }),
        }
    }
    for row in 0..screen.rows {
        for (column, content) in screen.row(row).iter().enumerate() {
            let origin = Point::new(column as f32 * cell.width, f32::from(row) * cell.height);
            let (mut ink, _) = colors(content, screen, look);
            let under_cursor = cursor
                .is_some_and(|c| solid(c.shape) && c.row == row && usize::from(c.column) == column);
            if under_cursor {
                ink = screen.background;
            }
            glyphs(&mut painter, fonts, cell, content, origin, color(ink));
        }
    }
    scrollbar(&mut painter, screen);
    painter.out
}

/// One rectangle for each run of cells with the same background.
fn backgrounds(painter: &mut Painter, screen: &Screen, look: &Look, cell: Metrics, row: u16) {
    let mut run: Option<(Rgb, usize)> = None;
    let cells = screen.row(row);
    for column in 0..=cells.len() {
        let next = cells.get(column).and_then(|c| colors(c, screen, look).1);
        if run.map(|(c, _)| c) == next {
            continue;
        }
        if let Some((fill, start)) = run {
            let area = Rect::new(
                start as f32 * cell.width,
                f32::from(row) * cell.height,
                (column - start) as f32 * cell.width,
                cell.height,
            );
            painter.rect(area, color(fill));
        }
        run = next.map(|c| (c, column));
    }
}

fn glyphs(
    painter: &mut Painter,
    fonts: &Fonts,
    cell: Metrics,
    content: &Cell,
    origin: Point,
    ink: Color,
) {
    let columns = if content.width == Width::Two {
        2.0
    } else {
        1.0
    };
    let width = cell.width * columns;
    let mut line = |y: f32| {
        painter.rect(Rect::new(origin.x, origin.y + y, width, cell.line), ink);
    };
    if content.underline {
        line((cell.baseline + cell.line).min(cell.height - cell.line));
    }
    if content.strikethrough {
        line(cell.height * 0.55);
    }
    let area = Rect::new(origin.x, origin.y, width, cell.height);
    for c in content.text.chars() {
        if c.is_whitespace() || shape(painter, c, area, cell.line, ink) {
            continue;
        }
        // Joiners and selectors have no glyph of their own.
        if matches!(c, '\u{200d}' | '\u{fe00}'..='\u{fe0f}') {
            continue;
        }
        let Some((font, glyph)) = fonts.find(c, content.bold, content.italic) else {
            continue;
        };
        // A glyph wider than its cells is shrunk to fit them.
        let advance = font.advance(fonts.size, c);
        let size = if advance > width * 1.05 {
            fonts.size * width / advance
        } else {
            fonts.size
        };
        painter.out.push(DrawCommand::Glyph {
            font,
            glyph,
            size,
            origin: Point::new(origin.x, origin.y + cell.baseline),
            color: ink,
            clip: painter.clip,
        });
    }
}

/// Draws `c` from rectangles if it is a block, braille or straight box drawing character.
fn shape(painter: &mut Painter, c: char, area: Rect, thin: f32, ink: Color) -> bool {
    let code = u32::from(c);
    match code {
        0x2580..=0x259f => block(painter, code, area, ink),
        0x2800..=0x28ff => braille(painter, code - 0x2800, area, ink),
        0x2500..=0x257f => return lines(painter, c, area, thin, ink),
        // Powerline's solid arrows, which have to span the whole cell to join its neighbors.
        0xe0b0 => arrow(painter, area, false, ink),
        0xe0b2 => arrow(painter, area, true, ink),
        _ => return false,
    }
    true
}

/// A triangle filling the cell, its base on the left, or on the right when `flipped`.
fn arrow(painter: &mut Painter, area: Rect, flipped: bool, ink: Color) {
    const SLICES: u16 = 32;
    let height = area.height / f32::from(SLICES);
    for slice in 0..SLICES {
        let middle = (f32::from(slice) + 0.5) / f32::from(SLICES);
        let width = area.width * (1.0 - (2.0 * middle - 1.0).abs());
        let x = if flipped {
            area.right() - width
        } else {
            area.x
        };
        let y = area.y + f32::from(slice) * height;
        painter.rect(Rect::new(x, y, width, height), ink);
    }
}

fn block(painter: &mut Painter, code: u32, area: Rect, ink: Color) {
    let Rect {
        x,
        y,
        width: w,
        height: h,
    } = area;
    let mut part = |px: f32, py: f32, pw: f32, ph: f32| {
        painter.rect(Rect::new(x + px * w, y + py * h, pw * w, ph * h), ink);
    };
    match code {
        0x2580 => part(0.0, 0.0, 1.0, 0.5),
        0x2581..=0x2588 => {
            let eighths = (code - 0x2580) as f32 / 8.0;
            part(0.0, 1.0 - eighths, 1.0, eighths);
        }
        0x2589..=0x258f => part(0.0, 0.0, (0x2590 - code) as f32 / 8.0, 1.0),
        0x2590 => part(0.5, 0.0, 0.5, 1.0),
        0x2591..=0x2593 => {
            let alpha = (code - 0x2590) as f32 * 0.25;
            painter.rect(area, ink.with_alpha(ink.a * alpha));
        }
        0x2594 => part(0.0, 0.0, 1.0, 0.125),
        0x2595 => part(0.875, 0.0, 0.125, 1.0),
        _ => {
            // Quadrants as bits: upper left, upper right, lower left, lower right.
            const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let bits = QUADRANTS[(code - 0x2596) as usize];
            for i in 0..4 {
                if bits & 1 << i != 0 {
                    part((i % 2) as f32 * 0.5, (i / 2) as f32 * 0.5, 0.5, 0.5);
                }
            }
        }
    }
}

fn braille(painter: &mut Painter, dots: u32, area: Rect, ink: Color) {
    const PLACES: [(u8, u8); 8] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (0, 3),
        (1, 3),
    ];
    let size = (area.width / 4.0).min(area.height / 8.0).max(1.0);
    for (bit, (column, row)) in PLACES.into_iter().enumerate() {
        if dots & 1 << bit != 0 {
            let x = area.x + area.width * (0.25 + 0.5 * f32::from(column)) - size * 0.5;
            let y = area.y + area.height * (0.125 + 0.25 * f32::from(row)) - size * 0.5;
            painter.rect(Rect::new(x, y, size, size), ink);
        }
    }
}

/// The arms of a box drawing character from the cell's middle: left, right, up, down, each
/// absent (0), thin (1) or thick (2). Double, dashed, diagonal and rounded ones are left to the
/// font.
fn arms(c: char) -> Option<[u8; 4]> {
    let arms = match c {
        '─' => [1, 1, 0, 0],
        '━' => [2, 2, 0, 0],
        '│' => [0, 0, 1, 1],
        '┃' => [0, 0, 2, 2],
        '┌' => [0, 1, 0, 1],
        '┐' => [1, 0, 0, 1],
        '└' => [0, 1, 1, 0],
        '┘' => [1, 0, 1, 0],
        '├' => [0, 1, 1, 1],
        '┤' => [1, 0, 1, 1],
        '┬' => [1, 1, 0, 1],
        '┴' => [1, 1, 1, 0],
        '┼' => [1, 1, 1, 1],
        '┏' => [0, 2, 0, 2],
        '┓' => [2, 0, 0, 2],
        '┗' => [0, 2, 2, 0],
        '┛' => [2, 0, 2, 0],
        '┣' => [0, 2, 2, 2],
        '┫' => [2, 0, 2, 2],
        '┳' => [2, 2, 0, 2],
        '┻' => [2, 2, 2, 0],
        '╋' => [2, 2, 2, 2],
        '╴' => [1, 0, 0, 0],
        '╵' => [0, 0, 1, 0],
        '╶' => [0, 1, 0, 0],
        '╷' => [0, 0, 0, 1],
        _ => return None,
    };
    Some(arms)
}

fn lines(painter: &mut Painter, c: char, area: Rect, thin: f32, ink: Color) -> bool {
    let Some(arms) = arms(c) else { return false };
    let thickness = |arm: u8| thin * f32::from(arm);
    let (middle_x, middle_y) = (area.x + area.width * 0.5, area.y + area.height * 0.5);
    let [left, right, up, down] = arms;
    for (arm, from, to) in [(left, area.x, middle_x), (right, middle_x, area.right())] {
        if arm != 0 {
            let t = thickness(arm);
            let overlap = thickness(up.max(down)) * 0.5;
            let (from, to) = if from < middle_x {
                (from, to + overlap)
            } else {
                (from - overlap, to)
            };
            painter.rect(Rect::new(from, middle_y - t * 0.5, to - from, t), ink);
        }
    }
    for (arm, from, to) in [(up, area.y, middle_y), (down, middle_y, area.bottom())] {
        if arm != 0 {
            let t = thickness(arm);
            painter.rect(Rect::new(middle_x - t * 0.5, from, t, to - from), ink);
        }
    }
    true
}

/// A thumb at the right edge while the view is scrolled back.
fn scrollbar(painter: &mut Painter, screen: &Screen) {
    let bar = screen.scrollbar;
    if bar.total <= bar.visible || bar.offset + bar.visible >= bar.total {
        return;
    }
    let area = painter.clip;
    let thumb = (area.height * bar.visible as f32 / bar.total as f32).max(24.0);
    let travel = area.height - thumb;
    let y = travel * bar.offset as f32 / (bar.total - bar.visible) as f32;
    let ink = color(screen.foreground).with_alpha(0.4);
    painter.rect(Rect::new(area.right() - 5.0, y, 4.0, thumb), ink);
}

#[cfg(test)]
#[allow(clippy::print_stdout)]
mod tests {
    use super::*;

    fn painter() -> Painter {
        Painter {
            out: Vec::new(),
            clip: Rect::new(0.0, 0.0, 100.0, 100.0),
        }
    }

    #[test]
    fn blocks_braille_and_box_lines_are_rectangles() {
        let area = Rect::new(0.0, 0.0, 8.0, 16.0);
        for (c, count) in [
            ('█', 1),
            ('▚', 2),
            ('⣿', 8),
            ('┼', 4),
            ('─', 2),
            ('\u{e0b0}', 32),
        ] {
            let mut p = painter();
            assert!(shape(&mut p, c, area, 1.0, Color::WHITE), "{c}");
            assert_eq!(p.out.len(), count, "{c}");
        }
        assert!(!shape(&mut painter(), 'a', area, 1.0, Color::WHITE));
        assert!(!shape(&mut painter(), '╭', area, 1.0, Color::WHITE));
    }

    #[test]
    fn symbols_come_from_whichever_installed_font_has_them() {
        let fonts = Fonts::new(None, 14.0);
        let files = sys::font_files();
        for name in FALLBACKS {
            if load(&files, name).is_some() {
                assert!(fonts.fallbacks.len() > 1, "{name}");
            }
        }
        if load(&files, "SymbolsNerdFontMono-Regular").is_some() {
            for c in ['\u{e0a0}', '\u{f07b}'] {
                assert!(fonts.find(c, false, false).is_some(), "{c:?}");
            }
        }
        for c in ['\u{23fa}', '✻', '❯', '✓', '⎿', '●', '➜', '✗'] {
            let found = fonts.find(c, false, false);
            println!("{c} {found:?}");
        }
    }

    #[test]
    fn inverse_and_selection_swap_in_the_background() {
        let screen = Screen {
            foreground: Rgb::hex(0xffffff),
            background: Rgb::hex(0),
            ..Screen::default()
        };
        let look = Look {
            selection: Rgb::hex(0x0000ff),
            focused: true,
        };
        let mut cell = Cell {
            inverse: true,
            ..Cell::default()
        };
        assert_eq!(
            colors(&cell, &screen, &look),
            (screen.background, Some(screen.foreground))
        );
        cell.selected = true;
        assert_eq!(colors(&cell, &screen, &look).1, Some(look.selection));
    }
}
