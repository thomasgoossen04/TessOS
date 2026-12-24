//! Data display components: tables, trees, timelines, skeletons, modals, toasts, banners, topbar.

use std::time::Duration;

use g1_ui::{
    Align, Color, Element, ElementId, Justify, Motion, Visual, column, div, label, row, spacer,
    with_cx,
};

use crate::badge::{avatar, badge};
use crate::card::panel_frame;
use crate::icons::{UiIcon, ui_icon_muted};
use crate::motion::{dismiss, phase, travel};
use crate::theme::current_theme;
use crate::tokens::{Size, Tone, tone_border, tone_color, tone_surface};

/// Table header row. A width `<= 0.0` lets that column grow to fill remaining space.
pub fn table_header(cols: &[&str], widths: &[f32]) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let mut r = row()
        .height(t.dense(34.0))
        .padding_xy(t.dense(12.0), 0.0)
        .gap(12.0)
        .align_center()
        .background(p.field);
    for (i, &col) in cols.iter().enumerate() {
        let w = widths.get(i).copied().unwrap_or(0.0);
        let mut cell = label(col)
            .text_size(11.5)
            .text_color(p.muted)
            .medium()
            .truncate();
        cell = if w > 0.0 {
            cell.width(w).shrink(0.0)
        } else {
            cell.grow(1.0)
        };
        r = r.child(cell);
    }
    r
}

/// The height of a [`table_row`] whose cells take one line, for `g1_ui::scroll_rows`.
pub fn table_row_height() -> f32 {
    let t = current_theme();
    t.dense(36.0) + t.style.border_width.max(1.0)
}

/// Table data row with a top divider and optional alternating tint.
pub fn table_row(cells: &[&str], widths: &[f32], striped: bool) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut r = row()
        .min_height(t.dense(36.0))
        .padding_xy(t.dense(12.0), t.dense(8.0))
        .gap(12.0)
        .align_center()
        .background(if striped {
            p.field.with_alpha(0.45)
        } else {
            p.surface
        });
    for (i, &text) in cells.iter().enumerate() {
        let w = widths.get(i).copied().unwrap_or(0.0);
        let mut cell = label(text).text_size(12.5).text_color(p.text);
        cell = if w > 0.0 {
            cell.width(w).shrink(0.0).truncate()
        } else {
            cell.grow(1.0)
        };
        r = r.child(cell);
    }
    column()
        .child(div().full_width().height(bw).background(p.line))
        .child(r)
}

/// Centered placeholder for empty lists or views.
pub fn empty_state(title: &str, description: &str, action: Option<Element>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let mut col = column()
        .padding(t.dense(32.0))
        .gap(8.0)
        .align_center()
        .justify(Justify::Center)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(t.style.border_width.max(1.0), t.panel_border())
        .rounded(t.style.panel_radius)
        .child(ui_icon_muted(UiIcon::Inbox, 28.0))
        .child(label(title).text_size(15.0).text_color(p.text).medium())
        .child(
            label(description)
                .text_size(13.0)
                .text_color(p.muted)
                .max_width(360.0),
        );
    if let Some(act) = action {
        col = col.child(div().height(4.0)).child(act);
    }
    col
}

/// Full-viewport dimmed backdrop centering `dialog`. Escape or a click on the backdrop sets
/// `open` to `false`, unless it is built inside [`persistent`](crate::persistent).
pub fn modal_backdrop(dialog: Element, open: &mut bool) -> Element {
    let id = with_cx(|cx| cx.named_id("uic-modal-backdrop")).unwrap_or_default();
    dismiss(id, phase("uic-modal-leaving").leaving, open);
    scrim(dialog.interactive()).id(id)
}

/// The dimmed backdrop alone, for overlays that handle their own dismissal.
pub(crate) fn scrim(dialog: Element) -> Element {
    let in_ = phase("uic-modal");
    let shown = in_.progress.clamp(0.0, 1.0);
    let dialog = dialog
        .offset(0.0, (1.0 - in_.progress) * travel(10.0, 48.0))
        .opacity(shown);
    row()
        .absolute(0.0, 0.0)
        .full_size()
        .align_center()
        .justify(Justify::Center)
        .background(Color::rgba(0.0, 0.0, 0.0, 0.60 * shown))
        .interactive()
        .child(dialog)
}

/// Standard 420px modal dialog card.
pub fn dialog_card(title: &str, description: &str, body: Element, footer: Element) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let el = column()
        .width(420.0)
        .padding(t.dense(20.0))
        .gap(14.0)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, p.border)
        .rounded(t.style.panel_radius)
        .child(
            column()
                .gap(4.0)
                .child(label(title).text_size(16.0).text_color(p.text).medium())
                .child(
                    label(description)
                        .text_size(13.0)
                        .text_color(p.muted)
                        .line_height(1.45),
                ),
        )
        .child(body)
        .child(row().justify(Justify::End).gap(8.0).child(footer));
    panel_frame(el.shadows(p.panel_shadow))
}

/// Compact transient notification card.
pub fn toast(title: &str, message: &str, tone: Tone) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let mut el = row()
        .padding_xy(t.dense(14.0), t.dense(12.0))
        .gap(10.0)
        .align_center()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .rounded(t.style.panel_radius)
        .child(
            div()
                .size(8.0, 8.0)
                .rounded(999.0)
                .background(tone_color(&t, tone))
                .shrink(0.0),
        )
        .child(
            column()
                .gap(2.0)
                .child(label(title).text_size(13.0).text_color(p.text).medium())
                .child(label(message).text_size(12.0).text_color(p.muted)),
        );
    el = el.shadows(p.panel_shadow);
    el
}

/// The window edge or corner a [`toast_layer`] stacks its toasts at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToastPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    #[default]
    BottomCenter,
    BottomRight,
}

/// How long a toast stays unless [`Toasts::duration`] says otherwise.
const TOAST_DURATION: Duration = Duration::from_secs(3);

/// How long before it goes a toast starts to leave.
const TOAST_LEAVE: f64 = 0.25;

#[derive(Debug)]
struct Pending {
    title: String,
    message: String,
    tone: Tone,
    /// When it goes away, set the first time it is shown.
    until: Option<f64>,
    /// Tells its animation apart from the others.
    number: u64,
}

/// View-owned state for a [`toast_layer`]: the toasts on screen and where they appear.
#[derive(Debug)]
pub struct Toasts {
    pub position: ToastPosition,
    /// How long each toast stays.
    pub duration: Duration,
    shown: Vec<Pending>,
    pushed: u64,
}

impl Default for Toasts {
    fn default() -> Toasts {
        Toasts {
            position: ToastPosition::default(),
            duration: TOAST_DURATION,
            shown: Vec::new(),
            pushed: 0,
        }
    }
}

impl Toasts {
    pub fn push(&mut self, title: impl Into<String>, message: impl Into<String>, tone: Tone) {
        self.pushed += 1;
        self.shown.push(Pending {
            number: self.pushed,
            title: title.into(),
            message: message.into(),
            tone,
            until: None,
        });
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn clear(&mut self) {
        self.shown.clear();
    }
}

/// Floats the toasts over the window at `toasts.position`, the newest nearest that edge, and drops
/// the expired ones. Add it as the last child of the root element; it lets the pointer through.
pub fn toast_layer(toasts: &mut Toasts) -> Element {
    let now = with_cx(|cx| cx.time()).unwrap_or(0.0);
    let duration = toasts.duration.as_secs_f64();
    for pending in &mut toasts.shown {
        pending.until.get_or_insert(now + duration);
    }
    toasts
        .shown
        .retain(|pending| pending.until.is_some_and(|until| until > now));
    if let Some(next) = toasts
        .shown
        .iter()
        .filter_map(|pending| pending.until)
        .map(|until| match until - now {
            left if left < TOAST_LEAVE => left,
            left => left - TOAST_LEAVE,
        })
        .reduce(f64::min)
    {
        // Rounding may put the clock just short of the time asked for.
        let wait = Duration::from_secs_f64(next + 0.001);
        with_cx(|cx| cx.request_redraw_after(wait));
    }

    use ToastPosition::*;
    let top = matches!(toasts.position, TopLeft | TopCenter | TopRight);
    let across = match toasts.position {
        TopLeft | BottomLeft => Align::Start,
        TopCenter | BottomCenter => Align::Center,
        TopRight | BottomRight => Align::End,
    };
    let mut cards: Vec<Element> = toasts
        .shown
        .iter()
        .map(|pending| {
            let key = ElementId::new("uic-toast").child(pending.number);
            let leaving = pending.until.is_some_and(|until| until - now < TOAST_LEAVE);
            let stays = if leaving { 0.0 } else { 1.0 };
            let (entered, stayed) = with_cx(|cx| (cx.appear(key), cx.animate(key.child(1), stays)))
                .unwrap_or((1.0, 1.0));
            let away = (1.0 - entered) + (1.0 - stayed);
            let from = if top { -1.0 } else { 1.0 };
            toast(&pending.title, &pending.message, pending.tone)
                .max_width(360.0)
                .offset(0.0, from * away * travel(12.0, 56.0))
                .opacity((entered * stayed).clamp(0.0, 1.0))
        })
        .collect();
    if top {
        cards.reverse();
    }
    column()
        .absolute(0.0, 0.0)
        .full_size()
        .padding(16.0)
        .gap(8.0)
        .align(across)
        .justify(if top { Justify::Start } else { Justify::End })
        .children(cards)
}

/// Single row of a hierarchical tree view. Toggles `expanded` on click when `has_children` is true.
pub fn tree_item(
    id: &str,
    text: &str,
    depth: usize,
    has_children: bool,
    expanded: &mut bool,
    selected: bool,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let eid = ElementId::new(id);
    let mut changed = false;
    if with_cx(|cx| cx.is_clicked(eid)).unwrap_or(false) && has_children {
        *expanded = !*expanded;
        changed = true;
    }
    let indent = 8.0 + depth as f32 * 16.0;
    let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.14));
    let mut r = row()
        .id(eid)
        .height(t.dense(28.0))
        .padding_edges(g1_ui::Edges {
            top: 0.0,
            right: 8.0,
            bottom: 0.0,
            left: indent,
        })
        .gap(6.0)
        .align_center()
        .rounded((t.style.radius - 2.0).max(0.0))
        .background(if selected { sel_bg } else { Color::TRANSPARENT })
        .hover(Visual::background(if selected { sel_bg } else { p.field }))
        .focusable();

    if has_children {
        let chev = if *expanded {
            UiIcon::ChevronDown
        } else {
            UiIcon::ChevronRight
        };
        r = r
            .child(ui_icon_muted(chev, 13.0))
            .child(ui_icon_muted(UiIcon::Folder, 14.0));
    } else {
        r = r
            .child(div().width(13.0).shrink(0.0))
            .child(ui_icon_muted(UiIcon::File, 14.0));
    }
    r.child(label(text).text_size(12.5).text_color(p.text).nowrap())
        .mark_changed(changed)
}

/// Key/value pair row with a 140px label column.
pub fn kv_row(key: &str, value: Element) -> Element {
    let t = current_theme();
    row()
        .gap(12.0)
        .align_center()
        .child(
            label(key)
                .width(140.0)
                .shrink(0.0)
                .text_size(12.5)
                .text_color(t.palette.muted),
        )
        .child(value.grow(1.0))
}

/// Key/value pair row with plain text value.
pub fn kv_text(key: &str, value: &str) -> Element {
    let t = current_theme();
    kv_row(key, label(value).text_size(12.5).text_color(t.palette.text))
}

/// Placeholder rectangle, pulsing unless the theme has no motion. Pass `width <= 0.0` for full width.
pub fn skeleton(width: f32, height: f32, radius: f32) -> Element {
    let t = current_theme();
    let pulse = if t.motion == Motion::Off {
        0.7
    } else {
        let time = with_cx(|cx| {
            cx.request_redraw_after(Duration::from_millis(33));
            cx.time()
        });
        0.55 + 0.30 * (time.unwrap_or(0.0) as f32 * 3.0).sin().abs()
    };
    let mut el = div()
        .height(height)
        .rounded(radius)
        .background(t.palette.field)
        .opacity(pulse);
    el = if width > 0.0 {
        el.width(width)
    } else {
        el.full_width()
    };
    el
}

/// Placeholder card combining a circular avatar and three text bars.
pub fn skeleton_card() -> Element {
    let t = current_theme();
    row()
        .padding(t.dense(16.0))
        .gap(12.0)
        .align_center()
        .background(t.palette.surface)
        .border(t.style.border_width.max(1.0), t.panel_border())
        .rounded(t.style.panel_radius)
        .child(skeleton(40.0, 40.0, 999.0).shrink(0.0))
        .child(
            column()
                .gap(8.0)
                .grow(1.0)
                .child(skeleton(160.0, 12.0, 4.0))
                .child(skeleton(0.0, 10.0, 4.0))
                .child(skeleton(220.0, 10.0, 4.0)),
        )
}

/// Row of avatars truncated to `max_visible` with a `+N` overflow circle.
pub fn avatar_group(initials: &[&str], tones: &[Tone], max_visible: usize, size: Size) -> Element {
    let mut r = row().gap(6.0).align_center();
    let shown = initials.len().min(max_visible);
    for (i, &init) in initials.iter().enumerate().take(shown) {
        let tone = tones.get(i).copied().unwrap_or(Tone::Neutral);
        r = r.child(avatar(init, tone, size));
    }
    if initials.len() > max_visible {
        let extra = format!("+{}", initials.len() - max_visible);
        r = r.child(avatar(&extra, Tone::Neutral, size));
    }
    r
}

/// Single event entry in a vertical timeline.
pub fn timeline_item(
    title: &str,
    description: &str,
    timestamp: &str,
    tone: Tone,
    is_last: bool,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let mut rail = column().width(16.0).align_center().shrink(0.0).child(
        div()
            .margin_edges(g1_ui::Edges::xy(0.0, 4.0))
            .size(9.0, 9.0)
            .rounded(999.0)
            .background(tone_color(&t, tone)),
    );
    if !is_last {
        rail = rail.child(
            div()
                .width(2.0)
                .min_height(t.dense(32.0))
                .grow(1.0)
                .background(p.line),
        );
    }
    row().gap(10.0).child(rail).child(
        column()
            .gap(3.0)
            .padding_edges(g1_ui::Edges {
                top: 0.0,
                right: 0.0,
                bottom: if is_last { 0.0 } else { 14.0 },
                left: 0.0,
            })
            .grow(1.0)
            .child(
                row()
                    .justify(Justify::SpaceBetween)
                    .gap(8.0)
                    .child(label(title).text_size(13.0).text_color(p.text).medium())
                    .child(
                        label(timestamp)
                            .text_size(11.5)
                            .text_color(p.muted)
                            .nowrap(),
                    ),
            )
            .child(label(description).text_size(12.5).text_color(p.muted)),
    )
}

/// Full-width tinted announcement banner with an optional trailing action.
pub fn banner(text: &str, tone: Tone, action: Option<Element>) -> Element {
    let t = current_theme();
    let mut r = row()
        .padding_xy(t.dense(14.0), t.dense(10.0))
        .gap(12.0)
        .align_center()
        .background(tone_surface(&t, tone))
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .rounded(t.style.radius)
        .child(
            div()
                .size(7.0, 7.0)
                .rounded(999.0)
                .background(tone_color(&t, tone))
                .shrink(0.0),
        )
        .child(
            label(text)
                .text_size(13.0)
                .text_color(t.palette.text)
                .grow(1.0),
        );
    if let Some(act) = action {
        r = r.child(act);
    }
    r
}

/// Compact 44px top navigation bar.
pub fn topbar(title: &str, badge_text: &str, right: Option<Element>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut bar = row()
        .height(t.dense(44.0))
        .padding_xy(t.dense(16.0), 0.0)
        .gap(10.0)
        .align_center()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .child(
            label(title)
                .font(t.style.heading_font)
                .text_size(14.0)
                .text_color(p.text)
                .nowrap(),
        );
    if !badge_text.is_empty() {
        bar = bar.child(badge(badge_text, Tone::Accent));
    }
    bar = bar.child(spacer());
    if let Some(el) = right {
        bar = bar.child(el);
    }
    column()
        .child(bar)
        .child(div().full_width().height(bw).background(p.line))
}
