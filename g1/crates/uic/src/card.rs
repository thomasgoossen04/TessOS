//! Cards, headers, callouts, KPI stat cards, and separators.

use std::cell::Cell;

use g1_ui::{
    Align, Color, Edges, Element, Justify, Shadow, Shadows, column, div, label, row, with_cx,
};

use crate::badge::badge;
use crate::theme::{Material, TitleStyle, current_theme, is_ornate};
use crate::tokens::{Tone, tone_border, tone_color, tone_surface, tone_text};

/// Bordered surface container styled for the active theme's material (including frosted glass).
pub fn card() -> Element {
    let t = current_theme();
    let bw = match t.style.material {
        Material::Pixel => 4.0,
        Material::Terminal => 3.0,
        Material::Android | Material::Adwaita | Material::Clay | Material::Zen => 0.0,
        _ => t.style.border_width.max(1.0),
    };
    let border_col = match t.style.material {
        Material::Pixel | Material::Terminal => t.palette.border,
        _ => t.panel_border(),
    };
    let pad = match t.style.material {
        Material::Clay => 26.0,
        Material::Zen => 24.0,
        Material::Android => 22.0,
        Material::Pixel => 20.0,
        _ => 16.0,
    };
    let mut el = column()
        .padding(t.dense(pad))
        .gap(t.dense(12.0))
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, border_col)
        .rounded(t.style.panel_radius);
    el = el.shadows(t.palette.panel_shadow);
    let el = panel_frame(el);
    if is_ornate() && t.style.material == Material::Blueprint {
        return dimensioned(el, pad);
    }
    el
}

/// Draws a drafting dimension line above `card`, labelled with its width.
fn dimensioned(card: Element, pad: f32) -> Element {
    let t = current_theme();
    let ink = t.palette.text;
    let width = with_cx(|cx| cx.rect_of(card.element_id()))
        .flatten()
        .map_or(0.0, |r| r.width);
    let tick = || div().width(1.0).shrink(0.0).background(ink);
    let line = || {
        column()
            .justify(Justify::Center)
            .grow(1.0)
            .child(div().height(1.0).background(ink))
    };
    let ruler = row()
        .height(18.0)
        .inset(Some(-pad - 30.0), Some(-pad), None, Some(-pad))
        .child(tick())
        .child(line())
        .child(
            label(format!("{width:.0} px"))
                .font(t.style.mono_font)
                .text_size(11.0)
                .text_color(ink)
                .margin_edges(Edges::xy(9.0, 0.0))
                .nowrap(),
        )
        .child(line())
        .child(tick());
    card.margin_edges(Edges {
        top: 32.0,
        ..Edges::default()
    })
    .child(ruler)
}

/// The next figure number of the frame being built.
fn next_figure() -> u32 {
    thread_local! {
        static FIGURE: Cell<(u64, u32)> = const { Cell::new((0, 0)) };
    }
    let frame = with_cx(|cx| cx.time().to_bits()).unwrap_or(0);
    let (last, count) = FIGURE.get();
    let next = if last == frame { count + 1 } else { 1 };
    FIGURE.set((frame, next));
    next
}

/// Gives a panel the outline that is part of its material's shape: Pixel's thick stepped border
/// with a double ring inside, and Blueprint's second outline 5 pixels out. Other materials are returned as they are. Contents that reach the
/// edges need 9 pixels of padding to leave the ring in view.
pub fn panel_frame(panel: Element) -> Element {
    let t = current_theme();
    if t.style.material == Material::Blueprint {
        return panel.outline(1.0, t.palette.border, 5.0);
    }
    if t.style.material != Material::Pixel {
        return panel;
    }
    let ring = |width: f32, color: Color| {
        Some(Shadow {
            spread: width,
            color,
            inset: true,
            ..Shadow::default()
        })
    };
    let mut rings = Shadows::default();
    rings[0] = ring(3.0, t.palette.secondary);
    rings[1] = ring(5.0, t.palette.border);
    panel
        .border(4.0, t.palette.border)
        .stepped(3.0)
        .shadows(rings)
}

/// Title and optional muted subtitle for a card. Inside [`ornate`](crate::ornate) it has
/// the material's header decorations.
pub fn card_header(title: &str, subtitle: &str) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let (material, title_style) = if is_ornate() {
        (t.style.material, t.style.title_style)
    } else if t.style.title_style == TitleStyle::Center {
        (Material::Default, TitleStyle::Center)
    } else {
        (Material::Default, TitleStyle::Plain)
    };
    let display = match material {
        Material::Terminal => format!("[ {} ]", title.to_uppercase()),
        Material::Bauhaus => title.to_lowercase(),
        Material::Blueprint | Material::Game => title.to_uppercase(),
        _ if title_style == TitleStyle::Stripe => title.to_uppercase(),
        _ => title.to_owned(),
    };
    let font = if t.style.title_style == TitleStyle::Double || t.style.material == Material::Game {
        t.style.heading_italic
    } else {
        t.style.heading_font
    };
    let title_color = if material == Material::Game {
        tone_text(&t, Tone::Accent)
    } else if title_style == TitleStyle::Bar {
        p.on_accent
    } else {
        p.text
    };

    let heading_row = match material {
        Material::Glass => row()
            .gap(10.0)
            .align_center()
            .child(
                row()
                    .gap(6.0)
                    .child(
                        div()
                            .size(11.0, 11.0)
                            .rounded(999.0)
                            .background(Color::hex(0xff5f57)),
                    )
                    .child(
                        div()
                            .size(11.0, 11.0)
                            .rounded(999.0)
                            .background(Color::hex(0xfebc2e)),
                    )
                    .child(
                        div()
                            .size(11.0, 11.0)
                            .rounded(999.0)
                            .background(Color::hex(0x28c840)),
                    ),
            )
            .child(
                label(display)
                    .font(font)
                    .text_size(14.5)
                    .text_color(title_color),
            ),
        Material::Fluent => row()
            .gap(10.0)
            .align_center()
            .child(
                column()
                    .gap(2.0)
                    .child(
                        row()
                            .gap(2.0)
                            .child(div().size(6.0, 6.0).background(p.accent))
                            .child(div().size(6.0, 6.0).background(p.accent)),
                    )
                    .child(
                        row()
                            .gap(2.0)
                            .child(div().size(6.0, 6.0).background(p.accent))
                            .child(div().size(6.0, 6.0).background(p.accent)),
                    ),
            )
            .child(
                label(display)
                    .font(font)
                    .text_size(15.5)
                    .text_color(title_color),
            ),
        Material::Bauhaus => column()
            .gap(10.0)
            .child(
                row()
                    .gap(6.0)
                    .child(div().size(18.0, 18.0).rounded(999.0).background(p.danger))
                    .child(div().size(18.0, 18.0).background(p.accent))
                    .child(div().size(18.0, 18.0).background(p.secondary)),
            )
            .child(
                label(display)
                    .font(font)
                    .text_size(18.0)
                    .text_color(title_color),
            ),
        Material::Zen => row()
            .gap(10.0)
            .align_center()
            .child(
                div()
                    .size(14.0, 14.0)
                    .rounded(999.0)
                    .background(p.danger.with_alpha(0.84)),
            )
            .child(
                label(display)
                    .font(font)
                    .text_size(16.0)
                    .text_color(title_color),
            )
            .child(div().height(1.0).grow(1.0).background(p.line)),
        Material::Blueprint => row()
            .gap(10.0)
            .align_center()
            .child(
                label(display)
                    .font(font)
                    .text_size(16.0)
                    .text_color(title_color)
                    .grow(1.0),
            )
            .child(
                row()
                    .padding_xy(7.0, 4.0)
                    .border(1.0, p.text)
                    .shrink(0.0)
                    .child(
                        label(format!("FIG. {}", next_figure()))
                            .font(t.style.mono_font)
                            .text_size(11.0)
                            .text_color(p.text)
                            .nowrap(),
                    ),
            ),
        Material::Pixel => row()
            .gap(12.0)
            .align_center()
            .child(pixel_heart(p.danger))
            .child(
                label(display)
                    .font(font)
                    .text_size(15.0)
                    .text_color(title_color),
            ),
        _ if title_style == TitleStyle::Bar => row()
            .padding_xy(8.0, 4.0)
            .justify(Justify::SpaceBetween)
            .align_center()
            .background(p.accent)
            .child(
                label(display)
                    .font(font)
                    .text_size(13.5)
                    .text_color(title_color),
            )
            .child(
                row()
                    .size(18.0, 18.0)
                    .align_center()
                    .justify(Justify::Center)
                    .background(p.secondary)
                    .child(label("x").text_size(11.0).text_color(p.on_secondary)),
            ),
        _ if title_style == TitleStyle::Stripe => row()
            .gap(8.0)
            .align_center()
            .child(div().size(14.0, 18.0).background(p.accent))
            .child(
                label(display)
                    .font(font)
                    .text_size(16.0)
                    .text_color(title_color),
            ),
        _ => {
            let mut r = row().child(
                label(display)
                    .font(font)
                    .text_size(15.5)
                    .text_color(title_color),
            );
            if title_style == TitleStyle::Center {
                r = r.justify(Justify::Center);
            }
            r
        }
    };

    let mut col = column().gap(4.0).child(heading_row);
    if !subtitle.is_empty() {
        col = col.child(label(subtitle).text_size(12.5).text_color(p.muted));
    }
    if material == Material::Blueprint {
        col = col.child(div().height(1.0).background(p.border));
    }
    if material == Material::Pixel {
        let dash = || div().size(8.0, 3.0).shrink(0.0).background(p.line);
        // Out of the flow, so the rule takes the card's width instead of setting it.
        let rule = row()
            .absolute(0.0, 0.0)
            .gap(5.0)
            .children((0..96).map(|_| dash()));
        col = col.child(div().height(3.0).clip().child(rule));
    }
    col
}

/// A heart of 3-pixel blocks, 21 by 18.
fn pixel_heart(color: Color) -> Element {
    const ROWS: [&[(f32, f32)]; 6] = [
        &[(1.0, 2.0), (4.0, 2.0)],
        &[(0.0, 7.0)],
        &[(0.0, 7.0)],
        &[(1.0, 5.0)],
        &[(2.0, 3.0)],
        &[(3.0, 1.0)],
    ];
    let blocks = ROWS.iter().enumerate().flat_map(|(y, runs)| {
        runs.iter().map(move |&(x, width)| {
            div()
                .absolute(x * 3.0, y as f32 * 3.0)
                .size(width * 3.0, 3.0)
                .background(color)
        })
    });
    div().size(21.0, 18.0).shrink(0.0).children(blocks)
}

/// Tinted callout box with a left accent stripe.
pub fn callout(title: &str, body: &str, tone: Tone) -> Element {
    let t = current_theme();
    row()
        .padding_xy(t.dense(14.0), t.dense(12.0))
        .gap(12.0)
        .align(Align::Stretch)
        .background(tone_surface(&t, tone))
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .rounded(t.style.panel_radius.min(12.0))
        .child(
            div()
                .width(3.0)
                .min_height(t.dense(28.0))
                .shrink(0.0)
                .rounded(2.0)
                .background(tone_color(&t, tone)),
        )
        .child(
            column()
                .gap(3.0)
                .grow(1.0)
                .child(
                    label(title)
                        .text_size(13.0)
                        .text_color(t.palette.text)
                        .medium(),
                )
                .child(
                    label(body)
                        .text_size(12.5)
                        .text_color(t.palette.muted)
                        .line_height(1.45),
                ),
        )
}

/// KPI card with a label, prominent value, and optional delta badge.
pub fn stat_card(title: &str, value: &str, delta: &str, delta_tone: Tone) -> Element {
    let t = current_theme();
    let mut header = row()
        .justify(Justify::SpaceBetween)
        .align_center()
        .gap(8.0)
        .child(
            label(title)
                .text_size(12.0)
                .text_color(t.palette.muted)
                .medium(),
        );
    if !delta.is_empty() {
        header = header.child(badge(delta, delta_tone));
    }
    card().grow(1.0).gap(8.0).child(header).child(
        label(value)
            .text_size(24.0)
            .text_color(t.palette.text)
            .medium(),
    )
}

/// One-pixel horizontal divider spanning its parent.
pub fn separator() -> Element {
    let t = current_theme();
    div()
        .height(t.style.border_width.max(1.0))
        .full_width()
        .shrink(0.0)
        .background(t.palette.line)
}
