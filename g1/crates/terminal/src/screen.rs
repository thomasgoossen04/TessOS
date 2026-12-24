//! What a terminal shows, as plain data.

/// An opaque sRGB color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn hex(value: u32) -> Rgb {
        Rgb {
            r: (value >> 16) as u8,
            g: (value >> 8) as u8,
            b: value as u8,
        }
    }
}

/// The colors a terminal starts with; programs can change them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// The background of selected text.
    pub selection: Rgb,
    /// The 16 named ANSI colors. The other 240 are the usual color cube and grays.
    pub ansi: [Rgb; 16],
}

impl Default for Colors {
    fn default() -> Colors {
        const fn c(value: u32) -> Rgb {
            Rgb::hex(value)
        }
        Colors {
            foreground: c(0xd4d4d4),
            background: c(0x161616),
            cursor: c(0xd4d4d4),
            selection: c(0x264f78),
            ansi: [
                c(0x1e1e1e),
                c(0xf14c4c),
                c(0x23d18b),
                c(0xe5c07b),
                c(0x3b8eea),
                c(0xd670d6),
                c(0x29b8db),
                c(0xcccccc),
                c(0x767676),
                c(0xff6b6b),
                c(0x4ae3a0),
                c(0xf5f543),
                c(0x6cb6ff),
                c(0xe99be9),
                c(0x5fd7f0),
                c(0xffffff),
            ],
        }
    }
}

impl Colors {
    /// Whether the background is darker than the text.
    pub fn is_dark(&self) -> bool {
        let light = |c: Rgb| 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
        light(self.background) < light(self.foreground)
    }

    /// All 256 palette entries.
    pub(crate) fn palette(&self) -> [Rgb; 256] {
        let mut palette = [Rgb::default(); 256];
        palette[..16].copy_from_slice(&self.ansi);
        let level = |v: usize| if v == 0 { 0 } else { (55 + 40 * v) as u8 };
        for i in 0..216 {
            palette[16 + i] = Rgb {
                r: level(i / 36),
                g: level(i / 6 % 6),
                b: level(i % 6),
            };
        }
        for i in 0..24 {
            let v = (8 + 10 * i) as u8;
            palette[232 + i] = Rgb { r: v, g: v, b: v };
        }
        palette
    }
}

/// How many columns a cell covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Width {
    #[default]
    One,
    /// The first of the two columns of a wide character.
    Two,
    /// A column covered by the wide character before it, or left empty by one that wrapped.
    Covered,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// The grapheme cluster in the cell; empty for a blank one.
    pub text: String,
    pub width: Width,
    /// `None` is the screen's foreground.
    pub foreground: Option<Rgb>,
    /// `None` is the screen's background.
    pub background: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Bar,
    Block,
    Underline,
    HollowBlock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub column: u16,
    pub row: u16,
    pub shape: CursorShape,
    /// Set by the program.
    pub color: Option<Rgb>,
}

/// Where the visible rows sit in everything the terminal holds, in rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrollbar {
    pub total: u64,
    /// Rows above the visible ones.
    pub offset: u64,
    pub visible: u64,
}

/// The visible rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub columns: u16,
    pub rows: u16,
    /// Row by row, `columns * rows` of them.
    pub cells: Vec<Cell>,
    /// `None` while hidden or scrolled out of view.
    pub cursor: Option<Cursor>,
    pub foreground: Rgb,
    pub background: Rgb,
    pub scrollbar: Scrollbar,
}

impl Screen {
    pub fn row(&self, row: u16) -> &[Cell] {
        let columns = usize::from(self.columns);
        &self.cells[usize::from(row) * columns..][..columns]
    }

    /// A row's text, trailing blanks left out.
    pub fn line(&self, row: u16) -> String {
        let mut line = String::new();
        for cell in self.row(row) {
            match cell.width {
                Width::Covered => {}
                _ if cell.text.is_empty() => line.push(' '),
                _ => line.push_str(&cell.text),
            }
        }
        line.truncate(line.trim_end().len());
        line
    }
}
