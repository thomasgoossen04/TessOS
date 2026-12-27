//! Multi-line editable text area with soft wrapping, selection, and scrolling.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use g1_ui::{ClipboardEdit, Element, ElementId, Font, Key, Overflow, Visual, div, label, with_cx};

use crate::theme::current_theme;

/// View-owned state for a [`text_area`].
#[derive(Clone, Debug)]
pub struct TextArea {
    pub text: String,
    pub placeholder: String,
    cursor: usize,
    anchor: usize,
    id: ElementId,
    preferred_x: Option<f32>,
    wrapped: Wrapped,
}

/// The line breaks of a text at a width, kept until either changes.
#[derive(Clone, Debug, Default)]
struct Wrapped {
    text: String,
    width: f32,
    lines: Vec<WrapLine>,
}

impl Wrapped {
    fn update(&mut self, text: &str, font: Font, size: f32, width: f32) {
        if self.lines.is_empty() || self.width != width || self.text != text {
            self.lines = wrap_lines(text, font, size, width);
            self.width = width;
            self.text.clear();
            self.text.push_str(text);
        }
    }
}

impl Default for TextArea {
    fn default() -> TextArea {
        TextArea::new("")
    }
}

impl TextArea {
    pub fn new(initial: impl Into<String>) -> TextArea {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let text = normalize_newlines(&initial.into());
        let end = text.len();
        TextArea {
            text,
            placeholder: String::new(),
            cursor: end,
            anchor: end,
            id: ElementId::new("g1-uic text area").child(NEXT.fetch_add(1, Ordering::Relaxed)),
            preferred_x: None,
            wrapped: Wrapped::default(),
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> TextArea {
        self.placeholder = placeholder.into();
        self
    }

    pub fn id(&self) -> ElementId {
        self.id
    }

    pub fn set_text(&mut self, value: &str) {
        self.text = normalize_newlines(value);
        self.cursor = self.text.len();
        self.anchor = self.cursor;
        self.preferred_x = None;
    }

    pub fn selection(&self) -> Range<usize> {
        let a = clamp_boundary(&self.text, self.anchor);
        let b = clamp_boundary(&self.text, self.cursor);
        a.min(b)..a.max(b)
    }

    fn replace_selection(&mut self, with: &str) {
        let range = self.selection();
        self.text.replace_range(range.clone(), with);
        self.cursor = range.start + with.len();
        self.anchor = self.cursor;
        self.preferred_x = None;
    }

    fn move_to(&mut self, pos: usize, extend: bool) {
        self.cursor = clamp_boundary(&self.text, pos);
        if !extend {
            self.anchor = self.cursor;
        }
    }
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn clamp_boundary(s: &str, mut at: usize) -> usize {
    at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn prev_char(s: &str, at: usize) -> usize {
    s[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next_char(s: &str, at: usize) -> usize {
    s[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

#[derive(Clone, Copy, Debug)]
struct WrapLine {
    start: usize,
    end: usize,
}

fn wrap_lines(text: &str, font: Font, size: f32, max_w: f32) -> Vec<WrapLine> {
    let mut lines = Vec::new();
    let max_w = max_w.max(32.0);
    let mut para_start = 0;
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(WrapLine {
                start: para_start,
                end: para_start,
            });
        } else {
            let mut line_start = 0;
            let mut last_space: Option<usize> = None;
            let mut width = 0.0;
            for (idx, ch) in para.char_indices() {
                let adv = font.advance(size, ch);
                if ch == ' ' {
                    last_space = Some(idx);
                }
                if width + adv > max_w && idx > line_start {
                    if let Some(sp) = last_space.filter(|&s| s > line_start) {
                        lines.push(WrapLine {
                            start: para_start + line_start,
                            end: para_start + sp,
                        });
                        line_start = sp + 1;
                        last_space = None;
                        width = font.measure_width(size, &para[line_start..idx + ch.len_utf8()]);
                    } else {
                        lines.push(WrapLine {
                            start: para_start + line_start,
                            end: para_start + idx,
                        });
                        line_start = idx;
                        last_space = None;
                        width = adv;
                    }
                } else {
                    width += adv;
                }
            }
            lines.push(WrapLine {
                start: para_start + line_start,
                end: para_start + para.len(),
            });
        }
        para_start += para.len() + 1;
    }
    if lines.is_empty() {
        lines.push(WrapLine { start: 0, end: 0 });
    }
    lines
}

fn index_at_x(slice: &str, font: Font, size: f32, x: f32) -> usize {
    if x <= 0.0 {
        return 0;
    }
    let mut acc = 0.0;
    for (idx, ch) in slice.char_indices() {
        let adv = font.advance(size, ch);
        if acc + adv * 0.5 >= x {
            return idx;
        }
        acc += adv;
    }
    slice.len()
}

fn line_for_offset(lines: &[WrapLine], offset: usize) -> usize {
    lines
        .partition_point(|line| line.end < offset)
        .min(lines.len().saturating_sub(1))
}

/// Multi-line text editor. Reports edits through [`Element::changed`].
pub fn text_area(area: &mut TextArea, height: f32) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let pad = 10.0;
    let font = Font::REGULAR;
    let font_size = 13.0_f32;
    let line_h = (font_size * 1.45).round();
    let id = area.id;

    area.cursor = clamp_boundary(&area.text, area.cursor);
    area.anchor = clamp_boundary(&area.text, area.anchor);

    let (focused, just_pressed, mouse_down, mouse, rect, scroll, keys, texts) = with_cx(|cx| {
        (
            cx.focused() == id,
            cx.just_pressed() == id,
            cx.mouse_down() && cx.is_pressed(id),
            cx.mouse_position(),
            cx.rect_of(id),
            cx.scroll_offset(id),
            cx.key_presses(),
            cx.text_inputs(),
        )
    })
    .unwrap_or_default();

    let inner_w = rect.map_or(320.0, |r| (r.width - pad * 2.0).max(40.0));
    // Taken out so that edits can borrow the area, and put back at the end.
    let mut wrapped = std::mem::take(&mut area.wrapped);
    wrapped.update(&area.text, font, font_size, inner_w);
    let lines = &wrapped.lines;
    let mut changed = false;

    if (just_pressed || mouse_down)
        && let Some(r) = rect
    {
        let rel_x = mouse.x - r.x - pad;
        let rel_y = mouse.y - r.y - pad + scroll;
        let row_idx =
            ((rel_y / line_h).floor() as isize).clamp(0, lines.len() as isize - 1) as usize;
        let wl = lines[row_idx];
        let local = index_at_x(&area.text[wl.start..wl.end], font, font_size, rel_x);
        area.move_to(wl.start + local, mouse_down && !just_pressed);
        area.preferred_x = None;
    }

    if focused {
        for kp in &keys {
            let ctrl = kp.modifiers.ctrl || kp.modifiers.meta;
            let shift = kp.modifiers.shift;
            match kp.clipboard_edit() {
                Some(ClipboardEdit::Paste) => {
                    with_cx(|cx| cx.request_paste());
                    continue;
                }
                Some(edit) => {
                    let sel = area.selection();
                    if !sel.is_empty() {
                        with_cx(|cx| cx.set_clipboard(&area.text[sel]));
                        if edit == ClipboardEdit::Cut {
                            area.replace_selection("");
                            changed = true;
                        }
                    }
                    continue;
                }
                None => {}
            }
            match kp.key {
                Key::A if ctrl => {
                    area.anchor = 0;
                    area.cursor = area.text.len();
                }
                Key::Enter => {
                    area.replace_selection("\n");
                    changed = true;
                }
                Key::Backspace => {
                    if !area.selection().is_empty() {
                        area.replace_selection("");
                        changed = true;
                    } else if area.cursor > 0 {
                        let prev = prev_char(&area.text, area.cursor);
                        area.text.replace_range(prev..area.cursor, "");
                        area.move_to(prev, false);
                        changed = true;
                    }
                }
                Key::Delete => {
                    if !area.selection().is_empty() {
                        area.replace_selection("");
                        changed = true;
                    } else if area.cursor < area.text.len() {
                        let next = next_char(&area.text, area.cursor);
                        area.text.replace_range(area.cursor..next, "");
                        changed = true;
                    }
                }
                Key::Left => {
                    let next = if !shift && !area.selection().is_empty() {
                        area.selection().start
                    } else {
                        prev_char(&area.text, area.cursor)
                    };
                    area.move_to(next, shift);
                    area.preferred_x = None;
                }
                Key::Right => {
                    let next = if !shift && !area.selection().is_empty() {
                        area.selection().end
                    } else {
                        next_char(&area.text, area.cursor)
                    };
                    area.move_to(next, shift);
                    area.preferred_x = None;
                }
                Key::Home => {
                    let li = line_for_offset(lines, area.cursor);
                    area.move_to(lines[li].start, shift);
                    area.preferred_x = None;
                }
                Key::End => {
                    let li = line_for_offset(lines, area.cursor);
                    area.move_to(lines[li].end, shift);
                    area.preferred_x = None;
                }
                Key::Up | Key::Down => {
                    let li = line_for_offset(lines, area.cursor);
                    let cur = lines[li];
                    let x = area.preferred_x.unwrap_or_else(|| {
                        font.measure_width(font_size, &area.text[cur.start..area.cursor])
                    });
                    area.preferred_x = Some(x);
                    let target = if kp.key == Key::Up {
                        li.saturating_sub(1)
                    } else {
                        (li + 1).min(lines.len() - 1)
                    };
                    let tl = lines[target];
                    let local = index_at_x(&area.text[tl.start..tl.end], font, font_size, x);
                    area.move_to(tl.start + local, shift);
                }
                _ => {}
            }
        }
        for chunk in &texts {
            let clean = normalize_newlines(chunk);
            if !clean.is_empty() && !clean.chars().all(char::is_control) {
                area.replace_selection(&clean);
                changed = true;
            }
        }
    }

    if changed {
        wrapped.update(&area.text, font, font_size, inner_w);
    }

    let lines = &wrapped.lines;
    let mut scroll = scroll;
    let caret_line = line_for_offset(lines, area.cursor);
    if focused && (changed || !keys.is_empty()) {
        let caret_top = caret_line as f32 * line_h;
        let caret_bottom = caret_top + line_h;
        let view_h = (height - pad * 2.0).max(line_h);
        let mut next_scroll = scroll;
        if caret_top < next_scroll {
            next_scroll = caret_top;
        } else if caret_bottom > next_scroll + view_h {
            next_scroll = caret_bottom - view_h;
        }
        if (next_scroll - scroll).abs() > 0.5 {
            with_cx(|cx| cx.set_scroll_offset(id, next_scroll));
            scroll = next_scroll;
        }
    }

    let content_h = (lines.len() as f32 * line_h).max(line_h);
    let mut canvas = div().full_width().height(content_h);
    let sel = area.selection();
    let sel_color = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.3));

    if area.text.is_empty() && !area.placeholder.is_empty() {
        canvas = canvas.child(
            label(area.placeholder.clone())
                .text_size(font_size)
                .text_color(p.muted)
                .absolute(0.0, 2.0),
        );
    } else {
        // Only the lines that show: the offset may still be past the end of a text cut short.
        let shown = (height / line_h).ceil() as usize + 4;
        let first = ((scroll / line_h) as usize)
            .saturating_sub(2)
            .min(lines.len().saturating_sub(shown));
        for (i, wl) in lines.iter().enumerate().skip(first).take(shown) {
            let y = i as f32 * line_h;
            let slice = &area.text[wl.start..wl.end];
            if focused && !sel.is_empty() && sel.end > wl.start && sel.start < wl.end {
                let s0 = sel.start.max(wl.start) - wl.start;
                let s1 = sel.end.min(wl.end) - wl.start;
                let x0 = font.measure_width(font_size, &slice[..s0]);
                let x1 = font.measure_width(font_size, &slice[..s1]);
                canvas = canvas.child(
                    div()
                        .absolute(x0, y)
                        .size((x1 - x0).max(4.0), line_h)
                        .background(sel_color)
                        .rounded(2.0),
                );
            }
            if !slice.is_empty() {
                canvas = canvas.child(
                    label(slice)
                        .text_size(font_size)
                        .text_color(p.text)
                        .nowrap()
                        .absolute(0.0, y + 2.0),
                );
            }
        }
    }

    if focused && with_cx(|cx| cx.caret_shown()).unwrap_or(false) {
        let wl = lines[caret_line];
        let cx_pos = font.measure_width(font_size, &area.text[wl.start..area.cursor.min(wl.end)]);
        canvas = canvas.child(
            div()
                .absolute(cx_pos, caret_line as f32 * line_h + 1.0)
                .size(1.5, line_h - 2.0)
                .background(p.accent),
        );
    }

    area.wrapped = wrapped;
    div()
        .id(id)
        .full_width()
        .height(height)
        .padding(pad)
        .background(p.field)
        .border(bw, if focused { t.focus_color() } else { p.border })
        .rounded(t.style.radius)
        .shadows(p.field_shadow)
        .overflow(Overflow::Scroll)
        .takes_text()
        .focus_visual(Visual::default().with_border(t.focus_color()))
        .child(canvas)
        .mark_changed(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_wraps_between_characters_of_any_length() {
        let text = "“It’s” she’d said… ‘né’ — 日本語 🚀’’’ and\n’“🚀” wouldn’t";
        for width in 32..400 {
            let lines = wrap_lines(text, Font::REGULAR, 13.0, width as f32);
            let shown: String = lines.iter().map(|l| &text[l.start..l.end]).collect();
            let letters = |s: &str| s.replace([' ', '\n'], "");
            assert_eq!(letters(&shown), letters(text), "at {width}");
        }
    }
}
