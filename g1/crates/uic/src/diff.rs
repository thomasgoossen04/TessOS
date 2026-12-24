//! Diffs of files: a patch read into lines with their numbers and the part of each that changed,
//! shown inline or with both sides next to each other. Only the lines in view are built.

use std::ops::Range;

use g1_ui::{
    Color, Element, ElementId, InputEvent, Justify, Length, column, div, label, row, scroll_rows,
    with_cx,
};

use crate::rich_text::{CODE_ROW, CODE_SIZE, code_background, highlight_line, number_width};
use crate::theme::{UicTheme, current_theme};

/// Lines are cut here, so that a minified file doesn't slow down every frame.
const LONGEST: usize = 2000;
const BAR: f32 = 10.0;
const SIGN: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffKind {
    #[default]
    Same,
    Removed,
    Added,
    /// The line that says where in the file the next ones are.
    Hunk,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    /// Its number in the file before, counted from 1.
    pub old: Option<u32>,
    /// Its number in the file after.
    pub new: Option<u32>,
    pub text: String,
    /// The bytes that differ from the line it replaces or is replaced by. Empty when there is no
    /// such line or little of it is left.
    pub changed: Range<usize>,
}

/// The lines of a changed file, for [`diff_view`].
#[derive(Clone, Debug, Default)]
pub struct Diff {
    lines: Vec<DiffLine>,
    /// The lines next to each other in a split view, as indices in `lines`.
    pairs: Vec<[Option<usize>; 2]>,
    /// The most characters in a line.
    widest: usize,
}

impl Diff {
    /// Reads a unified diff, as `git diff` and `diff -u` write it. Everything outside of its hunks
    /// is skipped, so a patch of several files becomes one list of lines.
    pub fn parse(patch: &str) -> Diff {
        let mut lines: Vec<DiffLine> = Vec::new();
        let (mut old, mut new) = (0, 0);
        let (mut old_left, mut new_left) = (0, 0);
        for line in patch.split('\n') {
            if old_left == 0 && new_left == 0 {
                if let Some([(from, count), (to, length)]) = hunk(line) {
                    (old, old_left, new, new_left) = (from, count, to, length);
                    lines.push(DiffLine {
                        kind: DiffKind::Hunk,
                        text: line.trim_end_matches('\r').into(),
                        ..DiffLine::default()
                    });
                }
                continue;
            }
            let (kind, text) = match line.as_bytes().first() {
                Some(b'-') => (DiffKind::Removed, &line[1..]),
                Some(b'+') => (DiffKind::Added, &line[1..]),
                Some(b' ') => (DiffKind::Same, &line[1..]),
                Some(b'\\') => continue,
                _ => (DiffKind::Same, line),
            };
            let mut next = DiffLine {
                kind,
                text: text.trim_end_matches('\r').into(),
                ..DiffLine::default()
            };
            if kind != DiffKind::Added {
                next.old = Some(old);
                old += 1;
                old_left = old_left.saturating_sub(1);
            }
            if kind != DiffKind::Removed {
                next.new = Some(new);
                new += 1;
                new_left = new_left.saturating_sub(1);
            }
            lines.push(next);
        }
        Diff::new(lines)
    }

    /// A whole file in which nothing changed.
    pub fn file(text: &str) -> Diff {
        let lines = text.lines().zip(1..).map(|(line, number)| DiffLine {
            new: Some(number),
            text: line.into(),
            ..DiffLine::default()
        });
        Diff::new(lines.collect())
    }

    fn new(mut lines: Vec<DiffLine>) -> Diff {
        let mut pairs = Vec::with_capacity(lines.len());
        let mut at = 0;
        while at < lines.len() {
            let run = |from: usize, kind: DiffKind| {
                let same = lines[from..].iter().take_while(|line| line.kind == kind);
                from + same.count()
            };
            let removed = at..run(at, DiffKind::Removed);
            let added = removed.end..run(removed.end, DiffKind::Added);
            if added.end == at {
                pairs.push([Some(at); 2]);
                at += 1;
                continue;
            }
            for row in 0..removed.len().max(added.len()) {
                let pair = [removed.start + row, added.start + row];
                let there = [pair[0] < removed.end, pair[1] < added.end];
                if there == [true; 2]
                    && let Some([old, new]) = changed(&lines[pair[0]].text, &lines[pair[1]].text)
                {
                    lines[pair[0]].changed = old;
                    lines[pair[1]].changed = new;
                }
                pairs.push([0, 1].map(|side| there[side].then_some(pair[side])));
            }
            at = added.end;
        }
        let widest = lines.iter().map(|line| width(&line.text)).max();
        Diff {
            pairs,
            widest: widest.unwrap_or(0).min(LONGEST),
            lines,
        }
    }

    pub fn lines(&self) -> &[DiffLine] {
        &self.lines
    }

    /// How many lines are of this kind.
    pub fn count(&self, kind: DiffKind) -> usize {
        self.lines.iter().filter(|line| line.kind == kind).count()
    }
}

/// The characters a line takes, a tab being four.
fn width(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// The first line and the number of lines on each side, from `@@ -1,2 +3,4 @@`.
fn hunk(line: &str) -> Option<[(u32, u32); 2]> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some([range(old)?, range(new)?])
}

/// The bytes of two lines between what they have in common at both ends, if that is a good part.
fn changed(old: &str, new: &str) -> Option<[Range<usize>; 2]> {
    let pairs = old.chars().zip(new.chars());
    let start: usize = pairs
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let pairs = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = pairs
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let kept = old[..start].trim_start().len() + old[old.len() - end..].trim_end().len();
    let longest = old.trim().len().max(new.trim().len());
    (kept * 3 >= longest).then(|| [start..old.len() - end, start..new.len() - end])
}

/// Shows a [`Diff`] in the colors of `lang`, filling the space its parent gives it: `split` puts
/// the file before on the left and the file after on the right. Long lines scroll sideways with the
/// bar below them. For diffs of any length: only the lines in view are built.
pub fn diff_view(id: &str, lang: &str, diff: &Diff, split: bool) -> Element {
    let t = current_theme();
    let base = ElementId::new(id);
    let last = |line: fn(&DiffLine) -> Option<u32>| diff.lines.iter().rev().find_map(line);
    let look = Look {
        lang,
        numbers: number_width(last(|l| l.old).max(last(|l| l.new)).unwrap_or(1) as usize) + 8.0,
        has_old: last(|l| l.old).is_some(),
        t: &t,
    };
    let sides = if split { 2.0 } else { 1.0 };
    let gutter = if split || !look.has_old {
        look.numbers + SIGN
    } else {
        2.0 * look.numbers + SIGN
    };
    let font = t.style.mono_font;
    let content = diff.widest as f32 * font.advance(CODE_SIZE, '0') + 24.0;
    let room = with_cx(|cx| cx.rect_of(base)).flatten();
    let room = room.map_or(f32::INFINITY, |rect| rect.width / sides - gutter);
    let (across, bar) = sideways(base, content, room, &t);

    let count = if split {
        diff.pairs.len()
    } else {
        diff.lines.len()
    };
    let rows = scroll_rows(base.child(1), count, CODE_ROW, |at| {
        if !split {
            return look.inline(&diff.lines[at], across);
        }
        let [old, new] = diff.pairs[at].map(|line| line.map(|line| &diff.lines[line]));
        match old {
            Some(line) if line.kind == DiffKind::Hunk => look.hunk(line),
            _ => row()
                .full_width()
                .child(look.half(old, true, across))
                .child(look.half(new, false, across)),
        }
    });
    column()
        .id(base)
        .full_width()
        .grow(1.0)
        .clip()
        .font(font)
        .background(code_background(&t))
        .child(rows.grow(1.0).full_width())
        .children(bar)
}

/// How far the lines are scrolled sideways, and the bar that does it when they don't fit.
fn sideways(base: ElementId, content: f32, room: f32, t: &UicTheme) -> (f32, Option<Element>) {
    let most = content - room;
    if most <= 0.0 || room <= 0.0 {
        return (0.0, None);
    }
    let (thumb, offset) = (base.child(2), base.child(3));
    let track = with_cx(|cx| cx.rect_of(base)).flatten();
    let track = track.map_or(1.0, |rect| rect.width).max(1.0);
    let length = (track * room / content).clamp(30.0_f32.min(track), track);
    let per_pixel = most / (track - length).max(1.0);
    let now = with_cx(|cx| {
        let before = cx.get_state(offset, 0.0);
        let mut now = before;
        if let Some(drag) = cx.drag(thumb) {
            let left = cx.rect_of(base).map_or(0.0, |rect| rect.x);
            now = (drag.from.x - left + drag.moved().x) * per_pixel;
        } else if cx.is_hovered(base)
            || cx
                .rect_of(base)
                .is_some_and(|r| r.contains(cx.mouse_position()))
        {
            for event in cx.events() {
                if let InputEvent::Scroll { x, .. } = event {
                    now -= x * 40.0;
                }
            }
        }
        now = now.clamp(0.0, most);
        if now != before {
            cx.set_state(offset, now);
            cx.request_redraw();
        }
        now
    })
    .unwrap_or(0.0);
    let held = with_cx(|cx| cx.is_hovered(thumb) || cx.is_pressed(thumb)).unwrap_or(false);
    let color = t.palette.muted.with_alpha(if held { 0.7 } else { 0.4 });
    let bar = div().full_width().height(BAR).shrink(0.0).child(
        column()
            .id(thumb)
            .absolute(now / per_pixel, 0.0)
            .size(length, BAR)
            .padding(2.0)
            .interactive()
            .child(div().full_width().grow(1.0).rounded(3.0).background(color)),
    );
    (now, Some(bar))
}

/// What all lines of a view share.
struct Look<'a> {
    lang: &'a str,
    /// The width of one column of line numbers.
    numbers: f32,
    has_old: bool,
    t: &'a UicTheme,
}

impl Look<'_> {
    fn inline(&self, line: &DiffLine, across: f32) -> Element {
        if line.kind == DiffKind::Hunk {
            return self.hunk(line);
        }
        let mut row = self.line(line.kind);
        if self.has_old {
            row = row.child(self.number(line.old));
        }
        row.child(self.number(line.new))
            .children(self.code(line, across))
    }

    fn half(&self, line: Option<&DiffLine>, old: bool, across: f32) -> Element {
        let row = match line {
            Some(line) => self
                .line(line.kind)
                .child(self.number(if old { line.old } else { line.new }))
                .children(self.code(line, across)),
            None => row().background(self.t.palette.muted.with_alpha(0.08)),
        };
        row.width(Length::Fraction(0.5))
            .height(CODE_ROW)
            .shrink(0.0)
            .clip()
    }

    fn hunk(&self, line: &DiffLine) -> Element {
        let p = &self.t.palette;
        row()
            .full_width()
            .align_center()
            .padding_xy(12.0, 0.0)
            .background(p.accent.with_alpha(0.10))
            .child(
                label(line.text.as_str())
                    .text_size(11.5)
                    .text_color(p.muted)
                    .truncate(),
            )
    }

    fn color(&self, kind: DiffKind) -> Color {
        match kind {
            DiffKind::Same | DiffKind::Hunk => Color::TRANSPARENT,
            DiffKind::Removed => self.t.palette.danger,
            DiffKind::Added => self.t.palette.success,
        }
    }

    fn line(&self, kind: DiffKind) -> Element {
        let background = match kind {
            DiffKind::Same | DiffKind::Hunk => Color::TRANSPARENT,
            DiffKind::Removed | DiffKind::Added => self.color(kind).with_alpha(0.13),
        };
        row().full_width().align_center().background(background)
    }

    fn number(&self, number: Option<u32>) -> Element {
        row()
            .width(self.numbers)
            .shrink(0.0)
            .padding_xy(6.0, 0.0)
            .justify(Justify::End)
            .child(
                label(number.map_or_else(String::new, |number| number.to_string()))
                    .text_size(11.0)
                    .text_color(self.t.palette.muted.with_alpha(0.7))
                    .nowrap(),
            )
    }

    /// The sign and the text of a line, moved `across` to the left.
    fn code(&self, line: &DiffLine, across: f32) -> [Element; 2] {
        let sign = match line.kind {
            DiffKind::Same | DiffKind::Hunk => "",
            DiffKind::Removed => "-",
            DiffKind::Added => "+",
        };
        let end = line.text.char_indices().nth(LONGEST);
        let text = &line.text[..end.map_or(line.text.len(), |(at, _)| at)];
        let color = self.color(line.kind);
        let mark = match line.kind {
            DiffKind::Same | DiffKind::Hunk => color,
            DiffKind::Removed | DiffKind::Added => color.with_alpha(0.30),
        };
        [
            row()
                .width(SIGN)
                .shrink(0.0)
                .justify_center()
                .child(label(sign).text_size(CODE_SIZE).text_color(color)),
            row()
                .grow(1.0)
                .height(CODE_ROW)
                .align_center()
                .clip()
                .child(
                    highlight_line(text, self.lang, &line.changed, mark, self.t)
                        .shrink(0.0)
                        .offset(-across, 0.0),
                ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,4 @@ fn main\n same\n--- gone\n+let x = 2;\n+more\n same\n\\ No newline at end of file\n@@ -9 +10 @@\n-let x = 1;\n+let x = 2;\n";

    #[test]
    fn lines_have_their_numbers_on_both_sides() {
        let diff = Diff::parse(PATCH);
        let shape: Vec<_> = diff
            .lines()
            .iter()
            .map(|l| (l.kind, l.old, l.new))
            .collect();
        assert_eq!(
            shape,
            [
                (DiffKind::Hunk, None, None),
                (DiffKind::Same, Some(1), Some(1)),
                (DiffKind::Removed, Some(2), None),
                (DiffKind::Added, None, Some(2)),
                (DiffKind::Added, None, Some(3)),
                (DiffKind::Same, Some(3), Some(4)),
                (DiffKind::Hunk, None, None),
                (DiffKind::Removed, Some(9), None),
                (DiffKind::Added, None, Some(10)),
            ]
        );
        assert_eq!(diff.lines()[2].text, "-- gone");
        assert_eq!(diff.count(DiffKind::Added), 3);
    }

    #[test]
    fn a_split_view_puts_a_line_next_to_the_one_that_replaces_it() {
        let diff = Diff::parse(PATCH);
        assert_eq!(diff.pairs[2..4], [[Some(2), Some(3)], [None, Some(4)]]);
        assert_eq!(diff.pairs.last(), Some(&[Some(7), Some(8)]));
    }

    #[test]
    fn only_the_part_that_differs_is_marked() {
        let diff = Diff::parse(PATCH);
        let marked = |at: usize| {
            let line = &diff.lines()[at];
            &line.text[line.changed.clone()]
        };
        assert_eq!((marked(7), marked(8)), ("1", "2"));
        assert_eq!(marked(2), "", "another line altogether");
        assert_eq!(changed("naïve é", "naïve è"), Some([7..9, 7..9]));
        assert_eq!(changed("aa", "aaa"), Some([2..2, 2..3]));
    }

    #[test]
    fn a_file_is_numbered_on_one_side() {
        let diff = Diff::file("a\nb\n");
        assert_eq!(diff.lines().len(), 2);
        assert!(diff.lines().iter().all(|line| line.old.is_none()));
    }
}
