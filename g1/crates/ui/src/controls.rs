//! Built-in controls styled from the active `Theme`. Each is an ordinary `Element` built from
//! smaller ones; the stateful ones change the value they are given while the view renders and
//! report it through `changed()`. Their ids are fixed when they are made (from the label, or the
//! id passed in), because they act on last frame's input before `render` returns.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::color::Color;
use crate::cx::{self, FrameIds, TypedInput};
use crate::element::{Element, div, label, row};
use crate::event::{ClipboardEdit, ElementId, Key, KeyPress};
use crate::geom::{Point, Rect};
use crate::style::{Align, Justify, Length, Visual};
use crate::text::Sized;
use crate::theme::Theme;

/// What a control needs from the frame being built.
struct Frame {
    theme: Theme,
    ids: FrameIds,
    mouse: Point,
    mouse_down: bool,
    time: f64,
}

fn frame() -> Frame {
    cx::with(|s| Frame {
        theme: s.theme,
        ids: s.ids,
        mouse: s.mouse,
        mouse_down: s.mouse_down,
        time: s.time,
    })
    .unwrap_or(Frame {
        theme: Theme::default(),
        ids: FrameIds::default(),
        mouse: Point::default(),
        mouse_down: false,
        time: 0.0,
    })
}

fn named_id(name: &str) -> ElementId {
    cx::with(|s| s.named_id(name)).unwrap_or_else(|| ElementId::new(name))
}

fn last_rect(id: ElementId) -> Option<Rect> {
    cx::with(|s| s.rects.get(&id).copied()).flatten()
}

fn animate(id: ElementId, target: f32) -> f32 {
    cx::with(|s| s.animate(id, target)).unwrap_or(target)
}

fn base_button(text: &str, t: &Theme) -> Element {
    row()
        .id(named_id(text))
        .height(t.control_height)
        .padding_xy(14.0, 0.0)
        .align_center()
        .justify(Justify::Center)
        .rounded(t.corner_radius)
        .focusable()
        .child(label(text).nowrap())
}

/// A secondary button. Check `clicked()`, or give it an action with `on_click`.
pub fn button(text: &str) -> Element {
    let t = frame().theme;
    base_button(text, &t)
        .background(t.control)
        .border(1.0, t.border)
        .hover(Visual::background(t.control_hover).with_border(t.border_strong))
        .active(Visual::background(t.control_active))
        .focus_visual(Visual::default().with_border(t.accent))
}

/// An accent-colored button for the main action of a view.
pub fn primary_button(text: &str) -> Element {
    let t = frame().theme;
    base_button(text, &t)
        .background(t.accent)
        .text_color(t.accent_text)
        .hover(Visual::background(t.accent_hover))
        .active(Visual::background(t.accent.lerp(Color::BLACK, 0.15)))
        .focus_visual(Visual::default().with_border(t.accent_text))
        .border(1.0, Color::TRANSPARENT)
}

/// A one-pixel line in the theme's border color, across its parent.
pub fn divider() -> Element {
    let t = frame().theme;
    div().height(1.0).shrink(0.0).background(t.border)
}

fn toggle_row(text: &str, value: &mut bool) -> (Element, f32, Theme) {
    let f = frame();
    let id = named_id(text);
    let mut el = row()
        .id(id)
        .gap(10.0)
        .align_center()
        .focusable()
        .focus_visual(Visual::default().with_text(f.theme.accent));
    el.frame = f.ids;
    if el.clicked() {
        *value = !*value;
        el.changed = true;
    }
    let t = animate(id.child(0), if *value { 1.0 } else { 0.0 });
    (el, t, f.theme)
}

/// A labeled checkbox that flips `checked` when clicked.
pub fn checkbox(text: &str, checked: &mut bool) -> Element {
    let (el, fill, t) = toggle_row(text, checked);
    let fill = fill.clamp(0.0, 1.0);
    let mut check = div()
        .size(18.0, 18.0)
        .shrink(0.0)
        .rounded(4.0)
        .background(t.control.lerp(t.accent, fill))
        .border(1.0, t.border_strong.lerp(t.accent, fill))
        .shadows(t.field_shadows)
        .align_center()
        .justify_center();
    if fill > 0.05 {
        let mark = (8.0 * fill).max(2.0);
        check = check.child(
            div()
                .size(mark, mark)
                .rounded(2.0)
                .background(t.accent_text)
                .opacity(fill),
        );
    }
    el.child(check).child(label(text).nowrap())
}

/// A labeled on/off switch that flips `on` when clicked.
pub fn switch(text: &str, on: &mut bool) -> Element {
    let (el, position, t) = toggle_row(text, on);
    let track = div()
        .size(38.0, 22.0)
        .shrink(0.0)
        .rounded(11.0)
        .background(t.control.lerp(t.accent, position.clamp(0.0, 1.0)))
        .shadows(t.field_shadows)
        .child(
            div()
                .absolute(3.0 + 16.0 * position, 3.0)
                .size(16.0, 16.0)
                .rounded(8.0)
                .background(Color::WHITE)
                .shadows(t.knob_shadows),
        );
    el.child(track).child(label(text).nowrap())
}

/// A horizontal slider that sets `value` within `range` while it is dragged; the arrow keys
/// step it by a hundredth of the range when it has focus.
pub fn slider(id: impl Into<ElementId>, value: &mut f32, range: Range<f32>) -> Element {
    let id = id.into();
    let f = frame();
    let t = f.theme;
    let span = range.end - range.start;
    let mut changed = false;
    if span > 0.0 {
        let dragging = f.ids.pressed == id && f.mouse_down;
        if let Some(rect) = last_rect(id).filter(|_| dragging || f.ids.clicked == id) {
            let ratio = ((f.mouse.x - rect.x - 8.0) / (rect.width - 16.0).max(1.0)).clamp(0.0, 1.0);
            let next = range.start + ratio * span;
            changed = (next - *value).abs() > f32::EPSILON;
            *value = next;
        }
        if f.ids.focused == id {
            for press in key_presses() {
                let step = match press.key {
                    Key::Left | Key::Down => -span / 100.0,
                    Key::Right | Key::Up => span / 100.0,
                    _ => continue,
                };
                *value = (*value + step).clamp(range.start, range.end);
                changed = true;
            }
        }
    }
    let fraction = if span > 0.0 {
        ((*value - range.start) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let width = last_rect(id).map_or(0.0, |r| r.width);
    let mut el = row()
        .id(id)
        .height(24.0)
        .min_width(48.0)
        .padding_xy(8.0, 0.0)
        .align_center()
        .focusable()
        .focus_visual(Visual::default().with_border(t.accent))
        .child(
            div()
                .full_width()
                .height(6.0)
                .rounded(3.0)
                .background(t.control)
                .shadows(t.field_shadows)
                .clip()
                .child(
                    div()
                        .width(Length::Fraction(fraction))
                        .full_height()
                        .background(t.accent),
                ),
        )
        .child(
            div()
                .absolute(fraction * (width - 16.0).max(0.0) - 8.0, 4.0)
                .size(16.0, 16.0)
                .rounded(8.0)
                .background(Color::WHITE)
                .border(2.0, t.accent)
                .shadows(t.knob_shadows),
        );
    el.frame = f.ids;
    el.changed = changed;
    el
}

/// A progress bar: `Some(0.0..=1.0)` for how far along, `None` for work of unknown length.
pub fn progress(fraction: Option<f32>) -> Element {
    let f = frame();
    let t = f.theme;
    let (start, end) = match fraction {
        Some(value) => (0.0, value.clamp(0.0, 1.0)),
        None => {
            cx::with(|s| s.animating = true);
            let head = (f.time * 0.8).fract() as f32 * 1.3;
            ((head - 0.3).max(0.0), head.min(1.0))
        }
    };
    row()
        .full_width()
        .height(6.0)
        .rounded(3.0)
        .background(t.control)
        .shadows(t.field_shadows)
        .clip()
        .child(div().width(Length::Fraction(start)).shrink(0.0))
        .child(
            div()
                .width(Length::Fraction(end - start))
                .shrink(0.0)
                .full_height()
                .rounded(3.0)
                .background(t.accent),
        )
}

fn key_presses() -> Vec<KeyPress> {
    cx::with(|s| {
        s.input
            .iter()
            .filter_map(|i| match i {
                TypedInput::Key(press) => Some(*press),
                TypedInput::Text(_) => None,
            })
            .collect()
    })
    .unwrap_or_default()
}

/// A row of tabs with `active` highlighted. `selected()` reports a tab clicked this frame.
pub fn tabs(id: impl Into<ElementId>, labels: &[&str], active: usize) -> Element {
    let id = id.into();
    let f = frame();
    let t = f.theme;
    let mut selected = None;
    let mut bar = row()
        .id(id)
        .gap(4.0)
        .padding(4.0)
        .rounded(t.corner_radius)
        .background(t.panel);
    for (i, text) in labels.iter().enumerate() {
        let tab_id = id.child(i as u64);
        let is_active = i == active;
        let mut tab = row()
            .id(tab_id)
            .padding_xy(12.0, 6.0)
            .rounded((t.corner_radius - 2.0).max(0.0))
            .align(Align::Center)
            .focusable()
            .child(label(*text).nowrap());
        tab.frame = f.ids;
        if tab.clicked() && !is_active {
            selected = Some(i);
        }
        tab = if is_active {
            tab.background(t.control).text_color(t.text)
        } else {
            tab.text_color(t.text_muted)
                .hover(Visual::background(t.control_hover).with_text(t.text))
        };
        bar = bar.child(tab);
    }
    bar.selected = selected;
    bar.changed = selected.is_some();
    bar
}

/// Editable single-line text and its cursor, kept by the view between frames and shown with
/// `text_input`. `text` may be changed directly; the cursor is kept inside it.
pub struct TextField {
    pub text: String,
    pub placeholder: String,
    /// Draws a mark for each character in place of the text, for passwords.
    pub secret: bool,
    cursor: usize,
    anchor: usize,
    id: ElementId,
}

/// Leaves a secret text out.
impl std::fmt::Debug for TextField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = if self.secret { "<secret>" } else { &self.text };
        f.debug_struct("TextField")
            .field("text", &text)
            .field("placeholder", &self.placeholder)
            .field("secret", &self.secret)
            .field("cursor", &self.cursor)
            .field("anchor", &self.anchor)
            .field("id", &self.id)
            .finish()
    }
}

impl Default for TextField {
    fn default() -> TextField {
        TextField::new("")
    }
}

impl TextField {
    /// A field holding `text`, with the cursor at its end and an id of its own.
    pub fn new(text: impl Into<String>) -> TextField {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let text = text.into();
        let end = text.len();
        TextField {
            text,
            placeholder: String::new(),
            secret: false,
            cursor: end,
            anchor: end,
            id: ElementId::new("g1-ui text field").child(NEXT.fetch_add(1, Ordering::Relaxed)),
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> TextField {
        self.placeholder = placeholder.into();
        self
    }

    /// The field with [`TextField::secret`] on.
    pub fn with_secret(mut self) -> TextField {
        self.secret = true;
        self
    }

    /// The id of the field's element, for `Cx::focus`.
    pub fn id(&self) -> ElementId {
        self.id
    }

    /// The cursor's byte offset in `text`.
    pub fn cursor(&self) -> usize {
        self.clamp(self.cursor)
    }

    /// The selected byte range of `text`; empty when nothing is selected.
    pub fn selection(&self) -> Range<usize> {
        let (a, b) = (self.clamp(self.anchor), self.clamp(self.cursor));
        a.min(b)..a.max(b)
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.anchor = self.cursor;
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    fn clamp(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    fn prev(&self, at: usize) -> usize {
        self.text[..at]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        self.text[at..]
            .chars()
            .next()
            .map_or(at, |c| at + c.len_utf8())
    }

    fn prev_word(&self, at: usize) -> usize {
        // Stopping between words would show where they are.
        if self.secret {
            return 0;
        }
        let before = self.text[..at].trim_end();
        before
            .rfind(|c: char| c.is_whitespace())
            .map_or(0, |i| i + 1)
    }

    fn next_word(&self, at: usize) -> usize {
        if self.secret {
            return self.text.len();
        }
        let rest = &self.text[at..];
        let start = rest.len() - rest.trim_start().len();
        rest[start..]
            .find(|c: char| c.is_whitespace())
            .map_or(self.text.len(), |i| at + start + i)
    }

    fn replace_selection(&mut self, with: &str) {
        let range = self.selection();
        self.text.replace_range(range.clone(), with);
        self.cursor = range.start + with.len();
        self.anchor = self.cursor;
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.cursor = at;
        if !extend {
            self.anchor = at;
        }
    }

    /// Applies one input; returns `(changed, submitted)`.
    fn apply(&mut self, input: &TypedInput) -> (bool, bool) {
        self.cursor = self.clamp(self.cursor);
        self.anchor = self.clamp(self.anchor);
        let press = match input {
            TypedInput::Text(text) => {
                // Pasted text can have several lines, often with a break after the last.
                let lines: Vec<&str> = text.trim_end_matches(['\r', '\n']).lines().collect();
                if lines.is_empty() {
                    return (false, false);
                }
                self.replace_selection(&lines.join(" "));
                return (true, false);
            }
            TypedInput::Key(press) => *press,
        };
        match press.clipboard_edit() {
            Some(ClipboardEdit::Paste) => {
                cx::with(|s| s.paste_requested = true);
                return (false, false);
            }
            Some(edit) => {
                let range = self.selection();
                if self.secret || range.is_empty() {
                    return (false, false);
                }
                let text = self.text[range].to_owned();
                cx::with(|s| s.clipboard = Some(text));
                let cut = edit == ClipboardEdit::Cut;
                if cut {
                    self.replace_selection("");
                }
                return (cut, false);
            }
            None => {}
        }
        let (shift, word) = (press.modifiers.shift, press.modifiers.ctrl);
        let selected = !self.selection().is_empty();
        let at = self.cursor;
        match press.key {
            Key::Enter => return (false, true),
            Key::Backspace | Key::Delete if selected => self.replace_selection(""),
            Key::Backspace if at > 0 => {
                self.anchor = if word {
                    self.prev_word(at)
                } else {
                    self.prev(at)
                };
                self.replace_selection("");
            }
            Key::Delete if at < self.text.len() => {
                self.anchor = if word {
                    self.next_word(at)
                } else {
                    self.next(at)
                };
                self.replace_selection("");
            }
            Key::Left if selected && !shift => self.move_to(self.selection().start, false),
            Key::Right if selected && !shift => self.move_to(self.selection().end, false),
            Key::Left => {
                let to = if word {
                    self.prev_word(at)
                } else {
                    self.prev(at)
                };
                self.move_to(to, shift);
                return (false, false);
            }
            Key::Right => {
                let to = if word {
                    self.next_word(at)
                } else {
                    self.next(at)
                };
                self.move_to(to, shift);
                return (false, false);
            }
            Key::Home | Key::Up => self.move_to(0, shift),
            Key::End | Key::Down => self.move_to(self.text.len(), shift),
            Key::A if press.modifiers.ctrl || press.modifiers.meta => self.select_all(),
            _ => return (false, false),
        }
        let changed = matches!(press.key, Key::Backspace | Key::Delete);
        (changed, false)
    }
}

/// Where the characters of a field lie: by their glyphs, or evenly spaced marks when secret.
enum Advance {
    Glyphs(Sized),
    Marks(f32),
}

impl Advance {
    fn x_at(&self, text: &str, at: usize) -> f32 {
        match self {
            Advance::Glyphs(font) => font.x_at(text, at),
            Advance::Marks(step) => text[..at].chars().count() as f32 * step,
        }
    }

    fn index_at(&self, text: &str, x: f32) -> usize {
        match self {
            Advance::Glyphs(font) => font.index_at(text, x),
            Advance::Marks(step) => {
                let nth = (x / step).round().max(0.0) as usize;
                text.char_indices().nth(nth).map_or(text.len(), |(i, _)| i)
            }
        }
    }

    fn width(&self, text: &str) -> f32 {
        match self {
            Advance::Glyphs(font) => font.width(text),
            Advance::Marks(_) => self.x_at(text, text.len()),
        }
    }
}

const FIELD_PADDING: f32 = 10.0;

/// A single-line text input editing `field`. Click or Tab into it to type; `changed()` and
/// `submitted()` (Enter) report what happened this frame.
pub fn text_input(field: &mut TextField) -> Element {
    let id = field.id;
    let f = frame();
    let t = f.theme;
    let dot = (t.text_size * 0.45).round();
    let font = if field.secret {
        Advance::Marks((dot * 1.6).round())
    } else {
        Advance::Glyphs(Sized::new(t.font, t.text_size))
    };
    let focused = f.ids.focused == id;
    let mut changed = false;
    let mut submitted = false;
    if focused {
        let input = cx::with(|s| s.input.clone()).unwrap_or_default();
        for item in &input {
            let (c, s) = field.apply(item);
            changed |= c;
            submitted |= s;
        }
    }
    let rect = last_rect(id);
    let scroll_key = id.child(1);
    let mut scroll = cx::with(|s| s.values.get(scroll_key, s.frame))
        .flatten()
        .unwrap_or(0.0);
    if let Some(rect) = rect {
        let x = f.mouse.x - rect.x - FIELD_PADDING + scroll;
        if f.ids.just_pressed == id {
            let at = font.index_at(&field.text, x);
            field.move_to(at, false);
        } else if f.ids.pressed == id && f.mouse_down {
            let at = font.index_at(&field.text, x);
            field.move_to(at, true);
        }
    }
    let cursor = field.clamp(field.cursor);
    let caret_x = font.x_at(&field.text, cursor);
    let inner = rect.map_or(200.0, |r| r.width - 2.0 * FIELD_PADDING);
    if caret_x - scroll > inner - 2.0 {
        scroll = caret_x - inner + 2.0;
    }
    if caret_x < scroll {
        scroll = caret_x;
    }
    scroll = scroll
        .min((font.width(&field.text) - inner + 2.0).max(0.0))
        .max(0.0);
    let caret_visible = cx::with(|s| {
        s.values.insert(scroll_key, scroll, s.frame);
        focused && s.caret()
    })
    .unwrap_or(false);

    let line = (t.text_size * t.line_height).round();
    let selection = field.selection();
    let mut content = div().grow(1.0).height(line).clip();
    if focused && !selection.is_empty() {
        let x0 = font.x_at(&field.text, selection.start);
        let x1 = font.x_at(&field.text, selection.end);
        content = content.child(
            div()
                .absolute(x0 - scroll, 0.0)
                .size(x1 - x0, line)
                .background(t.selection),
        );
    }
    let shown = |text: Element| text.nowrap().absolute(-scroll, 0.0).width(10_000.0);
    match &font {
        _ if field.text.is_empty() => {
            let placeholder = label(field.placeholder.clone()).text_color(t.text_muted);
            content = content.child(shown(placeholder));
        }
        Advance::Glyphs(_) => content = content.child(shown(label(field.text.clone()))),
        Advance::Marks(step) => {
            for nth in 0..field.text.chars().count() {
                let x = nth as f32 * step + (step - dot) / 2.0 - scroll;
                if x + dot > 0.0 && x < inner {
                    content = content.child(
                        div()
                            .absolute(x, (line - dot) / 2.0)
                            .size(dot, dot)
                            .rounded(dot / 2.0)
                            .background(t.text),
                    );
                }
            }
        }
    }
    if caret_visible {
        content = content.child(
            div()
                .absolute((caret_x - scroll).round(), 2.0)
                .size(1.5, line - 4.0)
                .background(t.text),
        );
    }
    let mut el = row()
        .id(id)
        .height(t.control_height)
        .padding_xy(FIELD_PADDING, 0.0)
        .align_center()
        .rounded(t.corner_radius)
        .background(t.control)
        .border(1.0, t.border)
        .shadows(t.field_shadows)
        .hover(Visual::default().with_border(t.border_strong))
        .focus_visual(Visual::default().with_border(t.accent))
        .focusable()
        .child(content);
    el.takes_text = true;
    el.frame = f.ids;
    el.changed = changed;
    el.submitted = submitted;
    el
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Modifiers;

    fn key(key: Key) -> TypedInput {
        TypedInput::Key(KeyPress {
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn with(key: Key, modifiers: Modifiers) -> TypedInput {
        TypedInput::Key(KeyPress {
            key,
            modifiers,
            repeat: false,
        })
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn typing_inserts_at_the_cursor() {
        let mut field = TextField::new("hllo");
        field.apply(&key(Key::Home));
        field.apply(&key(Key::Right));
        assert_eq!(field.apply(&TypedInput::Text("e".into())), (true, false));
        assert_eq!(field.text, "hello");
        assert_eq!(field.cursor(), 2);
    }

    #[test]
    fn backspace_and_delete_remove_characters() {
        let mut field = TextField::new("añb");
        field.apply(&key(Key::Left));
        field.apply(&key(Key::Backspace));
        assert_eq!(field.text, "ab");
        field.apply(&key(Key::Delete));
        assert_eq!(field.text, "a");
        field.apply(&key(Key::Delete));
        assert_eq!(field.text, "a");
    }

    #[test]
    fn shift_selects_and_typing_replaces_the_selection() {
        let mut field = TextField::new("hello world");
        field.apply(&with(Key::Left, ctrl()));
        assert_eq!(field.cursor(), 6);
        field.apply(&with(Key::End, shift()));
        assert_eq!(field.selection(), 6..11);
        field.apply(&TypedInput::Text("there".into()));
        assert_eq!(field.text, "hello there");
        assert!(field.selection().is_empty());
    }

    #[test]
    fn ctrl_backspace_deletes_a_word_and_ctrl_a_selects_all() {
        let mut field = TextField::new("one two");
        field.apply(&with(Key::Backspace, ctrl()));
        assert_eq!(field.text, "one ");
        field.apply(&with(Key::A, ctrl()));
        assert_eq!(field.selection(), 0..4);
    }

    #[test]
    fn pasted_lines_are_joined() {
        let mut field = TextField::default();
        field.apply(&TypedInput::Text("one\r\ntwo\n".into()));
        assert_eq!(field.text, "one two");
    }

    #[test]
    fn enter_submits() {
        let mut field = TextField::new("x");
        assert_eq!(field.apply(&key(Key::Enter)), (false, true));
    }

    #[test]
    fn a_cursor_outside_changed_text_is_kept_inside() {
        let mut field = TextField::new("hello");
        field.text = "hi".into();
        assert_eq!(field.cursor(), 2);
        field.apply(&TypedInput::Text("!".into()));
        assert_eq!(field.text, "hi!");
    }

    #[test]
    fn a_secret_field_has_no_word_boundaries_and_stays_out_of_debug_output() {
        let mut field = TextField::new("one two").with_secret();
        assert!(!format!("{field:?}").contains("one"));
        field.apply(&with(Key::Backspace, ctrl()));
        assert_eq!(field.text, "");
    }

    #[test]
    fn marks_are_one_step_per_character() {
        let marks = Advance::Marks(10.0);
        assert_eq!(marks.x_at("añb", 3), 20.0);
        assert_eq!(marks.index_at("añb", 19.0), 3);
        assert_eq!(marks.width("añb"), 30.0);
    }

    #[test]
    fn fields_get_distinct_ids() {
        assert_ne!(TextField::default().id(), TextField::default().id());
    }
}
