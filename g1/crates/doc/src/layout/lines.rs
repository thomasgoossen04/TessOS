//! Lines of text: words, boxes and floats in the order they are read, broken into lines that fit
//! between the floats and lined up on their baselines.

use std::rc::Rc;

use g1_ui::Rect;

use crate::fonts::Face;
use crate::style::{
    BOTTOM, Case, Decoration, LEFT, LineHeight, RIGHT, Style, TOP, TextAlign, VerticalAlign,
};

use super::boxes::{BoxId, Content};
use super::{Floats, Layouter, Look, Space, TextLook};

const TAB: usize = 8;

/// A piece of a line. `run` is the style it is in.
#[derive(Clone, Copy, Debug)]
enum Piece {
    /// A stretch of `Pieces::text`; `breaks` when a line may end after it.
    Word {
        start: usize,
        end: usize,
        width: f32,
        run: usize,
        breaks: bool,
    },
    Space {
        width: f32,
        run: usize,
        breaks: bool,
    },
    /// The start and end of an inline box, with its margin, border and padding on that side.
    Open(BoxId, f32),
    Close(BoxId, f32),
    /// A box in the line, with the size of its margin box and its baseline from the top.
    Atom {
        id: BoxId,
        width: f32,
        height: f32,
        baseline: f32,
        run: usize,
    },
    Break,
    Float(BoxId),
    Absolute(BoxId),
    Nothing,
}

struct Run {
    style: Rc<Style>,
    face: Face,
    link: u32,
    /// How far this run is raised above the baseline of the line.
    raise: f32,
    /// Its reach above and below the baseline, line height included.
    above: f32,
    below: f32,
}

#[derive(Default)]
struct Pieces {
    list: Vec<Piece>,
    runs: Vec<Run>,
    text: String,
    /// Whether a space here would follow another and vanish.
    after_space: bool,
    column: usize,
}

#[derive(Clone, Copy)]
enum Sizing {
    Place(Space),
    /// An atom gets its largest width, and its smallest one as its height.
    Intrinsic,
}

fn is_ideograph(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c')
}

fn change_case(text: &str, case: Case, in_word: bool) -> String {
    match case {
        Case::AsIs => text.to_owned(),
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut in_word = in_word;
            for c in text.chars() {
                if in_word {
                    out.push(c);
                } else {
                    out.extend(c.to_uppercase());
                }
                in_word = c.is_alphanumeric() || c == '\'' || c == '’';
            }
            out
        }
    }
}

impl Layouter<'_> {
    fn run(&mut self, style: &Rc<Style>, link: u32, raise: f32) -> Run {
        let face = self.fonts.face(&style.families, style.weight, style.italic);
        let (ascent, descent) = self.fonts.metrics(face, style.font_size);
        let line = match style.line_height {
            LineHeight::Normal => self.fonts.line_height(face, style.font_size),
            LineHeight::Times(times) => style.font_size * times,
            LineHeight::Px(px) => px,
        };
        let spare = line - ascent - descent;
        let leading = (spare / 2.0).floor();
        Run {
            style: style.clone(),
            face,
            link,
            raise,
            above: ascent + leading + raise,
            below: descent + spare - leading - raise,
        }
    }

    fn pieces(&mut self, children: &[BoxId], sizing: Sizing) -> Pieces {
        let mut pieces = Pieces {
            after_space: true,
            ..Pieces::default()
        };
        for &child in children {
            self.add_pieces(child, sizing, 0.0, &mut pieces);
        }
        pieces
    }

    fn add_pieces(&mut self, id: BoxId, sizing: Sizing, raise: f32, out: &mut Pieces) {
        let boxes = self.boxes;
        let node = &boxes[id as usize];
        let style = &node.style;
        let raised = |style: &Style| match style.vertical {
            VerticalAlign::Shift(by) => raise + by,
            _ => raise,
        };
        if style.leaves_flow() {
            out.list.push(Piece::Absolute(id));
            return;
        }
        if style.floats() {
            out.list.push(Piece::Float(id));
            return;
        }
        match &node.content {
            Content::Text(text) => {
                out.runs.push(self.run(style, node.link, raise));
                self.add_text(text, out);
            }
            Content::Break => {
                out.list.push(Piece::Break);
                (out.after_space, out.column) = (true, 0);
            }
            Content::Span(children) => {
                let w = match sizing {
                    Sizing::Place(space) => space.w,
                    Sizing::Intrinsic => 0.0,
                };
                let edges = Self::edges(style, w);
                let side = |side: usize| edges[side] + style.margin[side].of(w).unwrap_or(0.0);
                let raise = raised(style);
                out.list.push(Piece::Open(id, side(LEFT)));
                for &child in children {
                    self.add_pieces(child, sizing, raise, out);
                }
                out.list.push(Piece::Close(id, side(RIGHT)));
            }
            Content::Replaced(_) | Content::Lines(_) | Content::Blocks(_) => {
                out.runs.push(self.run(style, node.link, raised(style)));
                let run = out.runs.len() - 1;
                let atom = self.atom(id, run, sizing);
                out.list.push(atom);
                out.after_space = false;
            }
        }
    }

    fn atom(&mut self, id: BoxId, run: usize, sizing: Sizing) -> Piece {
        let Sizing::Place(space) = sizing else {
            let (least, most) = self.outer_intrinsic(id);
            return Piece::Atom {
                id,
                width: most,
                height: least,
                baseline: 0.0,
                run,
            };
        };
        let margin = [TOP, RIGHT, BOTTOM, LEFT].map(|side| self.margin(id, side, space.w));
        let width = self.shrunk_width(id, space);
        let measured = self.measure(id, width, space);
        let below = if measured.baseline == measured.height {
            measured.height + margin[BOTTOM]
        } else {
            measured.baseline
        };
        Piece::Atom {
            id,
            width: width + margin[LEFT] + margin[RIGHT],
            height: measured.height + margin[TOP] + margin[BOTTOM],
            baseline: below + margin[TOP],
            run,
        }
    }

    fn add_text(&mut self, text: &str, out: &mut Pieces) {
        let run = out.runs.len() - 1;
        let style = out.runs[run].style.clone();
        let face = out.runs[run].face;
        let white = style.white_space;
        let changed;
        let text = if style.case == Case::AsIs {
            text
        } else {
            let in_word = !out.after_space && matches!(out.list.last(), Some(Piece::Word { .. }));
            changed = change_case(text, style.case, in_word);
            &changed
        };
        let space = self.fonts.advance(face, ' ') * style.font_size + style.letter_spacing;
        let mut start = out.text.len();
        let mut width = 0.0;
        let mut chars = text.chars().peekable();
        let end_word = |out: &mut Pieces, start: &mut usize, width: &mut f32, breaks: bool| {
            let end = out.text.len();
            if end > *start {
                out.list.push(Piece::Word {
                    start: *start,
                    end,
                    width: std::mem::take(width),
                    run,
                    breaks,
                });
                out.after_space = false;
            }
            *start = end;
        };
        while let Some(c) = chars.next() {
            if c == '\n' && white.keep_lines {
                end_word(out, &mut start, &mut width, false);
                out.list.push(Piece::Break);
                (out.after_space, out.column) = (true, 0);
                continue;
            }
            if c == '\r' && white.keep_lines {
                continue;
            }
            if is_space(c) {
                if !white.collapse && !white.wrap {
                    let count = if c == '\t' { TAB - out.column % TAB } else { 1 };
                    out.text.extend(std::iter::repeat_n(' ', count));
                    out.column += count;
                    width += space * count as f32;
                    continue;
                }
                end_word(out, &mut start, &mut width, false);
                if !white.collapse || !out.after_space {
                    let count = if c == '\t' && !white.collapse { TAB } else { 1 };
                    for _ in 0..count {
                        out.list.push(Piece::Space {
                            width: space,
                            run,
                            breaks: white.wrap,
                        });
                    }
                    out.after_space = white.collapse;
                }
                continue;
            }
            out.column += 1;
            if matches!(c, '\u{200b}' | '\u{ad}') {
                end_word(out, &mut start, &mut width, white.wrap);
                continue;
            }
            if c.is_control() {
                continue;
            }
            out.text.push(c);
            width += self.fonts.advance(face, c) * style.font_size + style.letter_spacing;
            let next = chars.peek().copied();
            let hyphen = matches!(c, '-' | '‐' | '–' | '—')
                && width > space
                && next.is_some_and(|n| n.is_alphabetic());
            let wide = is_ideograph(c) || next.is_some_and(is_ideograph);
            let closing =
                next.is_some_and(|n| matches!(n, '、' | '。' | '，' | '）' | '」' | '』'));
            if white.wrap && (hyphen || (wide && !closing)) {
                end_word(out, &mut start, &mut width, true);
            }
        }
        end_word(out, &mut start, &mut width, false);
    }

    /// The widest piece that can't be broken, and the width of everything on as few lines as
    /// possible.
    pub(super) fn lines_intrinsic(&mut self, children: &[BoxId]) -> (f32, f32) {
        let pieces = self.pieces(children, Sizing::Intrinsic);
        let (mut least, mut most, mut word, mut line, mut trailing) =
            (0f32, 0f32, 0f32, 0f32, 0f32);
        for piece in &pieces.list {
            match *piece {
                Piece::Word {
                    width, breaks, run, ..
                } => {
                    let anywhere = pieces.runs[run].style.narrow_words;
                    word += if anywhere { 0.0 } else { width };
                    line += trailing + width;
                    trailing = 0.0;
                    least = least.max(word);
                    if breaks {
                        word = 0.0;
                    }
                }
                Piece::Space { width, breaks, .. } => {
                    trailing += width;
                    word = if breaks { 0.0 } else { word + width };
                }
                Piece::Open(_, width) | Piece::Close(_, width) => {
                    word += width;
                    line += width;
                }
                Piece::Atom { width, height, .. } => {
                    least = least.max(word).max(height);
                    word = 0.0;
                    line += trailing + width;
                    trailing = 0.0;
                }
                Piece::Break => {
                    most = most.max(line);
                    (word, line, trailing) = (0.0, 0.0, 0.0);
                }
                Piece::Float(id) => {
                    let widths = self.outer_intrinsic(id);
                    least = least.max(widths.0);
                    line += widths.1;
                }
                Piece::Absolute(_) | Piece::Nothing => {}
            }
        }
        (least.max(word), most.max(line))
    }

    /// Places lines from `y` down and returns their height.
    pub(super) fn lines(
        &mut self,
        children: &[BoxId],
        style: &Rc<Style>,
        (x, y, w): (f32, f32, f32),
        space: Space,
        floats: &mut Floats,
    ) -> f32 {
        let mut pieces = self.pieces(children, Sizing::Place(space));
        let visible = |p: &Piece| {
            matches!(p, Piece::Word { .. } | Piece::Atom { .. } | Piece::Break)
                || matches!(p, Piece::Space { breaks, .. } if !breaks)
                || matches!(p, Piece::Open(_, w) | Piece::Close(_, w) if *w != 0.0)
        };
        let any = pieces.list.iter().any(visible);
        let strut = self.run(style, 0, 0.0);
        let mut line = LineState {
            x,
            w,
            y,
            space,
            open: Vec::new(),
        };
        let mut from = 0;
        let mut indent = style.indent.of(w);
        while from < pieces.list.len() {
            let height = strut.above + strut.below;
            let Some(end) = self.break_line(&mut pieces, from, indent, height, &mut line, floats)
            else {
                continue;
            };
            let last = end == pieces.list.len();
            if any {
                let height = self.place_line(
                    &pieces,
                    from..end,
                    indent,
                    (&strut, last),
                    &mut line,
                    floats,
                );
                line.y += height;
            } else {
                self.place_unseen(&pieces, from..end, (line.x, line.y));
            }
            indent = 0.0;
            from = end;
        }
        line.y - y
    }

    /// Notes the anchors and absolutely positioned boxes of a line with nothing else on it.
    fn place_unseen(&mut self, pieces: &Pieces, range: std::ops::Range<usize>, (x, y): (f32, f32)) {
        for piece in &pieces.list[range] {
            match *piece {
                Piece::Open(id, _) if self.node(id).anchor => {
                    self.out.anchors.push((self.node(id).node, y));
                }
                Piece::Absolute(id) => self.absolute.push((id, x, y)),
                _ => {}
            }
        }
    }

    /// Finds where the line that starts at piece `from` ends, placing the floats in it. `None`
    /// when the line has to start further down, below a float.
    fn break_line(
        &mut self,
        pieces: &mut Pieces,
        from: usize,
        indent: f32,
        height: f32,
        line: &mut LineState,
        floats: &mut Floats,
    ) -> Option<usize> {
        let room = |floats: &Floats, y: f32| {
            let (left, right) = floats.band(y, height, line.x, line.w);
            right - left - indent
        };
        let mut limit = room(floats, line.y);
        let (mut width, mut trailing) = (0f32, 0f32);
        let mut started = false;
        let mut end: Option<usize> = None;
        let mut at = from;
        while at < pieces.list.len() {
            let piece = pieces.list[at];
            let size = match piece {
                Piece::Word { width, .. } | Piece::Atom { width, .. } => width,
                Piece::Space {
                    width, breaks, run, ..
                } => {
                    trailing += width;
                    if breaks {
                        let preserved = !pieces.runs[run].style.white_space.collapse;
                        end = Some(at + 1);
                        started |= preserved;
                    }
                    at += 1;
                    continue;
                }
                Piece::Open(_, side) | Piece::Close(_, side) => {
                    width += side;
                    at += 1;
                    continue;
                }
                Piece::Break => {
                    let nothing = |p: &Piece| match *p {
                        Piece::Close(_, side) => side == 0.0,
                        Piece::Nothing => true,
                        _ => false,
                    };
                    let rest = &pieces.list[at + 1..];
                    let end = if rest.iter().all(nothing) {
                        pieces.list.len()
                    } else {
                        at + 1
                    };
                    return Some(end);
                }
                Piece::Float(id) => {
                    pieces.list[at] = Piece::Nothing;
                    let outer = self.outer_intrinsic(id).1;
                    let beside = !started || width + outer <= limit;
                    let y = if beside { line.y } else { line.y + height };
                    self.place_float(id, y, (line.x, line.w), line.space, floats);
                    limit = room(floats, line.y);
                    at += 1;
                    continue;
                }
                Piece::Absolute(_) | Piece::Nothing => {
                    at += 1;
                    continue;
                }
            };
            let run = match piece {
                Piece::Word { run, .. } | Piece::Atom { run, .. } => run,
                _ => 0,
            };
            let wraps = pieces.runs[run].style.white_space.wrap;
            let is_atom = matches!(piece, Piece::Atom { .. });
            if started && is_atom && wraps {
                end = Some(at);
            }
            // Rounding must not break a line that was measured to fit exactly.
            if width + trailing + size > limit + 0.01 {
                if started && let Some(end) = end {
                    return Some(end);
                }
                if !started
                    && limit + indent < line.w - 0.01
                    && let Some(next) = floats.next_bottom(line.y)
                {
                    line.y = next;
                    return None;
                }
                let breaks = pieces.runs[run].style.break_words && wraps;
                if breaks && self.split_word(pieces, at, limit - width - trailing) {
                    return Some(at + 1);
                }
            }
            width += trailing + size;
            trailing = 0.0;
            started = true;
            let breaks = match piece {
                Piece::Word { breaks, .. } => breaks,
                _ => is_atom && wraps,
            };
            at += 1;
            if breaks {
                end = Some(at);
            }
        }
        Some(at)
    }

    /// Splits the word at `at` so that its first part is at most `room` wide, or one character.
    fn split_word(&mut self, pieces: &mut Pieces, at: usize, room: f32) -> bool {
        let Piece::Word {
            start,
            end,
            width,
            run,
            breaks,
        } = pieces.list[at]
        else {
            return false;
        };
        let (style, face) = (pieces.runs[run].style.clone(), pieces.runs[run].face);
        let mut used = 0.0;
        for (i, c) in pieces.text[start..end].char_indices() {
            let advance = self.fonts.advance(face, c) * style.font_size + style.letter_spacing;
            if i > 0 && used + advance > room {
                let part = |start, end, width, breaks| Piece::Word {
                    start,
                    end,
                    width,
                    run,
                    breaks,
                };
                pieces.list[at] = part(start, start + i, used, true);
                let rest = part(start + i, end, width - used, breaks);
                pieces.list.insert(at + 1, rest);
                return true;
            }
            used += advance;
        }
        false
    }

    /// Places one line and returns its height.
    fn place_line(
        &mut self,
        pieces: &Pieces,
        range: std::ops::Range<usize>,
        indent: f32,
        (strut, last): (&Run, bool),
        line: &mut LineState,
        floats: &Floats,
    ) -> f32 {
        let list = &pieces.list[range.clone()];
        let (mut above, mut below, mut tallest) = (strut.above, strut.below, 0f32);
        let mut content = 0;
        for (i, piece) in list.iter().enumerate() {
            match *piece {
                Piece::Word { run, .. } => {
                    above = above.max(pieces.runs[run].above);
                    below = below.max(pieces.runs[run].below);
                    content = i + 1;
                }
                Piece::Atom {
                    height,
                    baseline,
                    run,
                    ..
                } => {
                    let run = &pieces.runs[run];
                    match run.style.vertical {
                        VerticalAlign::Top | VerticalAlign::Bottom => {
                            tallest = tallest.max(height);
                        }
                        VerticalAlign::Middle => {
                            let raise = strut.style.font_size * 0.25;
                            above = above.max(height / 2.0 + raise);
                            below = below.max(height / 2.0 - raise);
                        }
                        VerticalAlign::Baseline | VerticalAlign::Shift(_) => {
                            above = above.max(baseline + run.raise);
                            below = below.max(height - baseline - run.raise);
                        }
                    }
                    content = i + 1;
                }
                Piece::Open(..) | Piece::Close(..) => {}
                Piece::Space { breaks: false, .. } => content = i + 1,
                _ => {}
            }
        }
        below = below.max(tallest - above);
        let height = above + below;

        let (mut width, mut spaces) = (0f32, 0);
        for (i, piece) in list.iter().enumerate() {
            match *piece {
                Piece::Space { width: w, .. } if i < content => {
                    width += w;
                    spaces += 1;
                }
                Piece::Word { width: w, .. }
                | Piece::Atom { width: w, .. }
                | Piece::Open(_, w)
                | Piece::Close(_, w) => width += w,
                _ => {}
            }
        }
        let (left, right) = floats.band(line.y, height, line.x, line.w);
        let free = (right - left - indent - width).max(0.0);
        let forced = matches!(list.last(), Some(Piece::Break));
        let (offset, stretch) = match strut.style.align {
            TextAlign::Left => (0.0, 0.0),
            TextAlign::Center => (free / 2.0, 0.0),
            TextAlign::Right => (free, 0.0),
            TextAlign::Justify if last || forced || spaces == 0 => (0.0, 0.0),
            TextAlign::Justify => (0.0, free / spaces as f32),
        };
        let at = LineAt {
            x: left + indent + offset,
            top: line.y,
            baseline: line.y + above,
            height,
            stretch,
        };
        self.place_spans(list, content, line, &at);
        self.place_pieces(pieces, range, content, line, &at);
        height
    }

    /// Paints the backgrounds and borders of the inline boxes on a line.
    fn place_spans(&mut self, list: &[Piece], content: usize, line: &mut LineState, at: &LineAt) {
        let mut x = at.x;
        let mut found: Vec<(BoxId, f32, f32, bool, bool)> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for &id in &line.open {
            open.push(found.len());
            found.push((id, x, x, false, false));
        }
        for (i, piece) in list.iter().enumerate() {
            match *piece {
                Piece::Open(id, side) => {
                    let margin = self.margin(id, LEFT, line.space.w);
                    open.push(found.len());
                    found.push((id, x + margin, x, true, false));
                    line.open.push(id);
                    x += side;
                }
                Piece::Close(id, side) => {
                    x += side;
                    let margin = self.margin(id, RIGHT, line.space.w);
                    if let Some(index) = open.pop() {
                        (found[index].2, found[index].4) = (x - margin, true);
                    }
                    line.open.pop();
                }
                Piece::Word { width, .. } | Piece::Atom { width, .. } => x += width,
                Piece::Space { width, .. } if i < content => x += width + at.stretch,
                _ => {}
            }
        }
        for index in open {
            found[index].2 = x;
        }
        for (id, from, to, starts, ends) in found {
            let style = self.style(id).clone();
            if self.node(id).anchor && starts {
                self.out.anchors.push((self.node(id).node, at.top));
            }
            if !style.has_look() || !style.visible || to <= from {
                continue;
            }
            let face = self.fonts.face(&style.families, style.weight, style.italic);
            let (ascent, descent) = self.fonts.metrics(face, style.font_size);
            let edges = Self::edges(&style, line.space.w);
            let raise = match style.vertical {
                VerticalAlign::Shift(by) => by,
                _ => 0.0,
            };
            let top = at.baseline - raise - ascent - edges[TOP];
            let height = ascent + descent + edges[TOP] + edges[BOTTOM];
            let mut look = (*style).clone();
            if !starts {
                look.border[LEFT].stroke = None;
            }
            if !ends {
                look.border[RIGHT].stroke = None;
            }
            let link = self.node(id).link;
            self.push_box(&look, Rect::new(from, top, to - from, height), link);
        }
    }

    fn place_pieces(
        &mut self,
        pieces: &Pieces,
        range: std::ops::Range<usize>,
        content: usize,
        line: &LineState,
        at: &LineAt,
    ) {
        let mut x = at.x;
        // The text item being put together: its run, where it started and where it ends.
        let mut text: Option<(usize, usize, f32)> = None;
        for (i, piece) in pieces.list[range].iter().enumerate() {
            let run = match *piece {
                Piece::Word { run, .. } => Some(run),
                Piece::Space { run, .. } if i < content => Some(run),
                _ => None,
            };
            if text.is_some_and(|t| Some(t.0) != run) {
                self.finish_text(pieces, text.take(), x, at);
            }
            match *piece {
                Piece::Word {
                    start, end, width, ..
                } => {
                    let run = run.unwrap_or(0);
                    text.get_or_insert((run, self.out.text.len(), x));
                    self.out.text.push_str(&pieces.text[start..end]);
                    x += width;
                }
                Piece::Space { width, run, .. } => {
                    if i < content {
                        text.get_or_insert((run, self.out.text.len(), x));
                        x += width + at.stretch;
                    }
                    self.out.text.push(' ');
                }
                Piece::Open(_, side) | Piece::Close(_, side) => x += side,
                Piece::Atom {
                    id,
                    width,
                    height,
                    baseline,
                    run,
                } => {
                    let run = &pieces.runs[run];
                    let top = match run.style.vertical {
                        VerticalAlign::Top => at.top,
                        VerticalAlign::Bottom => at.top + at.height - height,
                        VerticalAlign::Middle => {
                            at.baseline - run.style.font_size * 0.25 - height / 2.0
                        }
                        _ => at.baseline - run.raise - baseline,
                    };
                    self.place_atom(id, (x, top, width), line.space);
                    x += width;
                }
                Piece::Break => self.out.text.push('\n'),
                Piece::Absolute(id) => self.absolute.push((id, x, at.top)),
                Piece::Float(_) | Piece::Nothing => {}
            }
        }
        self.finish_text(pieces, text, x, at);
    }

    fn place_atom(&mut self, id: BoxId, (x, y, width): (f32, f32, f32), space: Space) {
        let left = self.margin(id, LEFT, space.w);
        let right = self.margin(id, RIGHT, space.w);
        let top = self.margin(id, TOP, space.w);
        let mut floats = Floats::default();
        let w = width - left - right;
        self.joined = true;
        self.place(id, x + left, y + top, w, None, space, &mut floats);
        self.joined = false;
    }

    fn finish_text(
        &mut self,
        pieces: &Pieces,
        text: Option<(usize, usize, f32)>,
        x: f32,
        at: &LineAt,
    ) {
        let Some((run, start, from)) = text else {
            return;
        };
        let run = &pieces.runs[run];
        let style = &run.style;
        if !style.visible {
            return;
        }
        let baseline = at.baseline - run.raise;
        let (ascent, descent) = self.fonts.metrics(run.face, style.font_size);
        let look = TextLook {
            start,
            end: self.out.text.len(),
            face: run.face,
            size: style.font_size,
            color: style.color,
            baseline,
            spacing: style.letter_spacing,
            word_spacing: at.stretch,
            decoration: style.decoration,
            decoration_color: style.decoration_color.unwrap_or(style.color),
        };
        debug_assert!(look.decoration == Decoration::default() || look.size >= 0.0);
        let rect = Rect::new(from, baseline - ascent, x - from, ascent + descent);
        self.push(rect, run.link, Look::Text(look));
    }
}

/// What carries over from one line of a block to the next.
struct LineState {
    x: f32,
    w: f32,
    y: f32,
    space: Space,
    /// The inline boxes that started on an earlier line.
    open: Vec<BoxId>,
}

struct LineAt {
    x: f32,
    top: f32,
    baseline: f32,
    height: f32,
    /// Added to every space of a justified line.
    stretch: f32,
}
