//! Styled text: [`Span`]s make a [`Line`], lines make a [`Text`]; widths and word wrapping.

use crate::{Style, Stylize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Center,
    Right,
}

/// A run of text in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub content: String,
    pub style: Style,
}

impl Span {
    pub fn raw(content: impl Into<String>) -> Span {
        Span {
            content: content.into(),
            style: Style::new(),
        }
    }

    pub fn styled(content: impl Into<String>, style: Style) -> Span {
        Span {
            content: content.into(),
            style,
        }
    }

    /// Columns it takes on screen.
    pub fn width(&self) -> usize {
        self.content
            .chars()
            .filter_map(printable)
            .map(char_width)
            .sum()
    }
}

/// Spans shown on one row, unless wrapped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub spans: Vec<Span>,
    pub style: Style,
    /// `None` takes the alignment of the widget.
    pub alignment: Option<Alignment>,
}

impl Line {
    pub fn raw(content: impl Into<String>) -> Line {
        Line::from(Span::raw(content))
    }

    pub fn styled(content: impl Into<String>, style: Style) -> Line {
        Line {
            style,
            ..Line::raw(content)
        }
    }

    pub fn alignment(mut self, alignment: Alignment) -> Line {
        self.alignment = Some(alignment);
        self
    }

    pub fn centered(self) -> Line {
        self.alignment(Alignment::Center)
    }

    pub fn width(&self) -> usize {
        self.spans.iter().map(Span::width).sum()
    }

    /// Every character as it is drawn, with its full style on top of `base`.
    pub(crate) fn cells(&self, base: Style) -> impl Iterator<Item = (char, Style)> + '_ {
        let base = base.patch(self.style);
        self.spans.iter().flat_map(move |span| {
            let style = base.patch(span.style);
            span.content
                .chars()
                .filter_map(printable)
                .map(move |c| (c, style))
        })
    }
}

/// Lines of styled text. A `\n` in a string starts a new line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub lines: Vec<Line>,
}

impl Text {
    pub fn raw(content: impl AsRef<str>) -> Text {
        Text::styled(content, Style::new())
    }

    pub fn styled(content: impl AsRef<str>, style: Style) -> Text {
        let lines = content.as_ref().split('\n');
        Text {
            lines: lines.map(|line| Line::styled(line, style)).collect(),
        }
    }

    pub fn push(&mut self, line: impl Into<Line>) {
        self.lines.push(line.into());
    }
}

impl From<&str> for Span {
    fn from(content: &str) -> Span {
        Span::raw(content)
    }
}

impl From<String> for Span {
    fn from(content: String) -> Span {
        Span::raw(content)
    }
}

impl From<&str> for Line {
    fn from(content: &str) -> Line {
        Line::raw(content)
    }
}

impl From<String> for Line {
    fn from(content: String) -> Line {
        Line::raw(content)
    }
}

impl From<Span> for Line {
    fn from(span: Span) -> Line {
        Line::from(vec![span])
    }
}

impl From<Vec<Span>> for Line {
    fn from(spans: Vec<Span>) -> Line {
        Line {
            spans,
            ..Line::default()
        }
    }
}

impl From<&str> for Text {
    fn from(content: &str) -> Text {
        Text::raw(content)
    }
}

impl From<String> for Text {
    fn from(content: String) -> Text {
        Text::raw(content)
    }
}

impl From<Line> for Text {
    fn from(line: Line) -> Text {
        Text { lines: vec![line] }
    }
}

impl From<Span> for Text {
    fn from(span: Span) -> Text {
        Text::from(Line::from(span))
    }
}

impl From<Vec<Line>> for Text {
    fn from(lines: Vec<Line>) -> Text {
        Text { lines }
    }
}

impl Stylize for Span {
    type Output = Span;

    fn style(mut self, style: Style) -> Span {
        self.style = self.style.patch(style);
        self
    }
}

impl Stylize for Line {
    type Output = Line;

    fn style(mut self, style: Style) -> Line {
        self.style = self.style.patch(style);
        self
    }
}

impl Stylize for &str {
    type Output = Span;

    fn style(self, style: Style) -> Span {
        Span::styled(self, style)
    }
}

impl Stylize for String {
    type Output = Span;

    fn style(self, style: Style) -> Span {
        Span::styled(self, style)
    }
}

/// What a character turns into on screen. Control characters never reach the terminal, so text from
/// outside can't send escape sequences.
pub(crate) fn printable(c: char) -> Option<char> {
    match c {
        '\t' => Some(' '),
        c if c.is_control() || char_width(c) == 0 => None,
        c => Some(c),
    }
}

/// Columns a character takes: 0 for combining and invisible ones, 2 for East Asian wide
/// characters and emoji, otherwise 1.
pub fn char_width(c: char) -> usize {
    match u32::from(c) {
        0..0x20 | 0x7f..0xa0 => 0,
        0x20..0x300 => 1,
        0x300..=0x36f
        | 0x483..=0x489
        | 0x591..=0x5bd
        | 0x610..=0x61a
        | 0x64b..=0x65f
        | 0xe34..=0xe3a
        | 0xe47..=0xe4e
        | 0x1ab0..=0x1aff
        | 0x1dc0..=0x1dff
        | 0x200b..=0x200f
        | 0x2028..=0x202e
        | 0x2060..=0x2064
        | 0x20d0..=0x20ff
        | 0xfe00..=0xfe0f
        | 0xfe20..=0xfe2f
        | 0xfeff
        | 0x1f3fb..=0x1f3ff
        | 0xe0000..=0xe01ef => 0,
        0x1100..=0x115f
        | 0x231a..=0x231b
        | 0x23e9..=0x23ec
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x26aa..=0x26ab
        | 0x26bd..=0x26be
        | 0x2705
        | 0x270a..=0x270b
        | 0x2728
        | 0x274c
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x2b1b..=0x2b1c
        | 0x2b50
        | 0x2b55
        | 0x2e80..=0x303e
        | 0x3041..=0x33ff
        | 0x3400..=0x4dbf
        | 0x4e00..=0x9fff
        | 0xa000..=0xa4cf
        | 0xac00..=0xd7a3
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f
        | 0xff00..=0xff60
        | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f
        | 0x1f680..=0x1f6ff
        | 0x1f900..=0x1f9ff
        | 0x1fa70..=0x1faff
        | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

/// Splits `cells` into rows of at most `width` columns, returned as ranges of indices. Rows break
/// at spaces, which are then left out; a word longer than a row is cut.
pub(crate) fn wrap(cells: &[(char, Style)], width: usize) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    loop {
        let mut used = 0;
        let mut end = start;
        while end < cells.len() && used + char_width(cells[end].0) <= width {
            used += char_width(cells[end].0);
            end += 1;
        }
        if end == cells.len() {
            rows.push(start..end);
            return rows;
        }
        if end == start {
            // Wider than a whole row.
            start += 1;
            if start == cells.len() {
                return rows;
            }
            continue;
        }
        let space = (start..=end).rev().find(|&i| cells[i].0 == ' ');
        let word = space.filter(|&i| cells[start..i].iter().any(|cell| cell.0 != ' '));
        match word {
            Some(mut space) => {
                let mut next = space;
                while space > start && cells[space - 1].0 == ' ' {
                    space -= 1;
                }
                while next < cells.len() && cells[next].0 == ' ' {
                    next += 1;
                }
                rows.push(start..space);
                start = next;
            }
            None => {
                rows.push(start..end);
                start = end;
            }
        }
        if start == cells.len() {
            return rows;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrapped(text: &str, width: usize) -> Vec<String> {
        let cells: Vec<_> = Line::raw(text).cells(Style::new()).collect();
        wrap(&cells, width)
            .into_iter()
            .map(|row| cells[row].iter().map(|cell| cell.0).collect())
            .collect()
    }

    #[test]
    fn words_wrap_at_spaces_and_long_words_are_cut() {
        assert_eq!(
            wrapped("the quick brown fox", 9),
            ["the quick", "brown fox"]
        );
        assert_eq!(wrapped("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
        assert_eq!(wrapped("    code", 6), ["    co", "de"]);
        assert_eq!(wrapped("", 4), [""]);
        assert_eq!(wrapped("日本語", 5), ["日本", "語"]);
        assert_eq!(wrapped("日", 1), Vec::<String>::new());
    }

    #[test]
    fn escape_sequences_lose_their_control_characters() {
        assert_eq!(wrapped("a\x1b[2J\tb\r", 20), ["a[2J b"]);
    }
}
