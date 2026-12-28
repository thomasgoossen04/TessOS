//! Buttons, icon buttons, and keyboard shortcut caps.

use g1_ui::{Color, Element, Justify, Visual, label, row, with_cx};

use crate::icons::{LucideIcon, UiIcon, icon_image, icon_styled, ui_icon_image, ui_icon_styled};
use crate::theme::{Material, UicTheme, current_theme, is_ornate};
use crate::tokens::{Size, Tone, Variant, size_height, size_pad_x, size_text, tone_text};

fn style_button(mut el: Element, variant: Variant, t: &UicTheme) -> (Element, Color) {
    let p = &t.palette;
    let mat = t.style.material;
    let borderless = matches!(
        mat,
        Material::Glass
            | Material::Android
            | Material::Adwaita
            | Material::Terminal
            | Material::Bauhaus
            | Material::Clay
            | Material::Zen
    );
    let bw = t.style.border_width.max(1.0);
    let mix = if t.mode.is_dark() {
        Color::WHITE
    } else {
        Color::BLACK
    };
    el = el
        .rounded(t.button_radius())
        .focusable()
        .focus_visual(Visual::default().with_border(t.focus_color()));

    let fg = match variant {
        Variant::Primary => {
            let border = if borderless {
                Color::TRANSPARENT
            } else {
                p.control_border.unwrap_or(p.accent)
            };
            el = el
                .background(p.accent)
                .border(bw, border)
                .text_color(p.on_accent)
                .hover(Visual::background(p.accent.lerp(mix, 0.10)))
                .active(Visual::background(p.accent.lerp(mix, 0.18)));
            el = el.shadows(p.button_shadow);
            p.on_accent
        }
        Variant::Secondary => {
            let bg = if mat == Material::Glass {
                if t.mode.is_dark() {
                    Color::rgba(1.0, 1.0, 1.0, 0.18)
                } else {
                    Color::rgba(1.0, 1.0, 1.0, 0.90)
                }
            } else {
                p.secondary
            };
            let fg = if mat == Material::Glass {
                p.text
            } else {
                p.on_secondary
            };
            el = el
                .background(bg)
                .border(
                    bw,
                    if borderless {
                        Color::TRANSPARENT
                    } else {
                        p.border
                    },
                )
                .text_color(fg)
                .hover(Visual::background(bg.lerp(mix, 0.08)))
                .active(Visual::background(bg.lerp(mix, 0.15)));
            el = el.shadows(p.button_shadow);
            fg
        }
        Variant::Outline => {
            let bcol = if mat == Material::Glass {
                if t.mode.is_dark() {
                    Color::rgba(1.0, 1.0, 1.0, 0.20)
                } else {
                    Color::rgba(0.08, 0.12, 0.19, 0.16)
                }
            } else if mat == Material::Bauhaus {
                p.text
            } else {
                p.border
            };
            let fg = if mat == Material::Android {
                tone_text(t, Tone::Accent)
            } else {
                p.text
            };
            el = el
                .background(Color::TRANSPARENT)
                .border(if mat == Material::Terminal { 0.0 } else { bw }, bcol)
                .text_color(fg)
                .hover(Visual::background(p.field).with_border(p.accent.with_alpha(0.6)))
                .active(Visual::background(t.control_fill()));
            if mat == Material::Blueprint {
                el = el.dashed();
            }
            fg
        }
        Variant::Ghost => {
            let fg = if matches!(mat, Material::Glass | Material::Android) {
                p.emphasis
            } else {
                p.text
            };
            el = el
                .background(Color::TRANSPARENT)
                .border(0.0, Color::TRANSPARENT)
                .text_color(fg)
                .hover(Visual::background(p.field.with_alpha(0.6)))
                .active(Visual::background(t.control_fill()));
            fg
        }
        Variant::Danger => {
            let border = if borderless {
                Color::TRANSPARENT
            } else {
                p.danger_border.unwrap_or(p.danger)
            };
            el = el
                .background(p.danger)
                .border(bw, border)
                .text_color(p.on_danger)
                .hover(Visual::background(p.danger.lerp(mix, 0.10)))
                .active(Visual::background(p.danger.lerp(mix, 0.18)));
            el = el.shadows(p.button_shadow);
            p.on_danger
        }
    };
    // One that can't be pressed is grey; the transparent ones only lose their text color.
    let filled = !matches!(variant, Variant::Outline | Variant::Ghost);
    let edged = !borderless && variant != Variant::Ghost;
    el = el.disabled_visual(Visual {
        background: filled.then_some(p.field),
        border_color: edged.then_some(p.line),
        text_color: Some(p.muted),
    });
    (el, fg)
}

/// Button styled with `variant` and `size`. Check [`Element::clicked`].
pub fn btn(text: &str, variant: Variant, size: Size) -> Element {
    let t = current_theme();
    let id = with_cx(|cx| cx.named_id(text)).unwrap_or_else(|| text.into());
    let display = if is_ornate() && t.style.material == Material::Terminal {
        format!("[ {} ]", text.to_uppercase())
    } else if t.style.uppercase_buttons {
        text.to_uppercase()
    } else {
        text.to_owned()
    };
    let font = if matches!(t.style.material, Material::Game | Material::Pixel) {
        t.style.heading_font
    } else {
        t.style.font
    };
    let base = row()
        .id(id)
        .height(t.dense(size_height(size)))
        .padding_xy(size_pad_x(size), 0.0)
        .align_center()
        .justify(Justify::Center)
        .shrink(0.0);
    let (el, _) = style_button(base, variant, &t);
    el.child(
        label(display)
            .font(font)
            .text_size(size_text(size))
            .nowrap(),
    )
}

pub fn btn_primary(text: &str) -> Element {
    btn(text, Variant::Primary, Size::Md)
}

pub fn btn_secondary(text: &str) -> Element {
    btn(text, Variant::Secondary, Size::Md)
}

pub fn btn_outline(text: &str) -> Element {
    btn(text, Variant::Outline, Size::Md)
}

pub fn btn_ghost(text: &str) -> Element {
    btn(text, Variant::Ghost, Size::Md)
}

pub fn btn_danger(text: &str) -> Element {
    btn(text, Variant::Danger, Size::Md)
}

/// Square button displaying a `LucideIcon`. Check [`Element::clicked`].
pub fn icon_button(id: &str, glyph: LucideIcon, variant: Variant, size: Size) -> Element {
    let icon_sz = match size {
        Size::Sm => 14.0,
        Size::Md => 16.0,
        Size::Lg => 18.0,
    };
    let (el, fg) = icon_button_shell(id, variant, size);
    let grey = icon_image(glyph, icon_sz, current_theme().palette.muted);
    el.child(icon_styled(glyph, icon_sz, fg, 2.0).disabled_image(&grey))
}

/// Square button displaying a theme-aware [`UiIcon`]. Check [`Element::clicked`].
pub fn ui_icon_button(id: &str, glyph: UiIcon, variant: Variant, size: Size) -> Element {
    let icon_sz = match size {
        Size::Sm => 14.0,
        Size::Md => 16.0,
        Size::Lg => 18.0,
    };
    let (el, fg) = icon_button_shell(id, variant, size);
    let grey = ui_icon_image(glyph, icon_sz, current_theme().palette.muted);
    el.child(ui_icon_styled(glyph, icon_sz, fg).disabled_image(&grey))
}

fn icon_button_shell(id: &str, variant: Variant, size: Size) -> (Element, Color) {
    let t = current_theme();
    let eid = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let side = t.dense(size_height(size));
    let base = row()
        .id(eid)
        .size(side, side)
        .align_center()
        .justify(Justify::Center)
        .shrink(0.0);
    style_button(base, variant, &t)
}

/// Keyboard shortcut keycap badge.
pub fn kbd(keys: &str) -> Element {
    let t = current_theme();
    row()
        .height(20.0)
        .padding_xy(6.0, 0.0)
        .align_center()
        .justify(Justify::Center)
        .background(t.palette.field)
        .border(t.style.border_width.max(1.0), t.palette.border)
        .rounded((t.style.radius * 0.5).min(5.0))
        .shrink(0.0)
        .child(
            label(keys)
                .font(t.style.mono_font)
                .text_size(11.0)
                .text_color(t.palette.muted)
                .nowrap(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_button_looks_different() {
        use g1_ui::{Size as Viewport, Theme, Ui, View, column};

        struct One(Variant, bool);
        impl View for One {
            fn render(&mut self, _: &mut g1_ui::Cx) -> Element {
                column().child(btn("Go", self.0, Size::Sm).disabled(self.1))
            }
        }
        let draw = |variant, disabled| {
            let mut ui = Ui::new(Theme::dark());
            let mut view = One(variant, disabled);
            let list = ui.frame(&mut view, Viewport::new(200.0, 100.0), 1.0, 0.0);
            list.commands.clone()
        };
        for variant in [
            Variant::Primary,
            Variant::Secondary,
            Variant::Outline,
            Variant::Ghost,
            Variant::Danger,
        ] {
            assert_ne!(draw(variant, false), draw(variant, true), "{variant:?}");
        }
    }

    #[test]
    fn a_disabled_icon_button_greys_its_icon() {
        use g1_ui::{DrawCommand, Size as Viewport, Theme, Ui, View, column};

        struct One(Variant, bool);
        impl View for One {
            fn render(&mut self, _: &mut g1_ui::Cx) -> Element {
                let themed = ui_icon_button("a", UiIcon::Check, self.0, Size::Sm);
                let lucide = icon_button("b", LucideIcon::Check, self.0, Size::Sm);
                column()
                    .child(themed.disabled(self.1))
                    .child(lucide.disabled(self.1))
            }
        }
        let icons = |variant, disabled| {
            let mut ui = Ui::new(Theme::dark());
            let mut view = One(variant, disabled);
            let list = ui.frame(&mut view, Viewport::new(200.0, 100.0), 1.0, 0.0);
            let images = list.commands.iter().filter_map(|command| match command {
                DrawCommand::Image { image, .. } => Some(image.clone()),
                _ => None,
            });
            images.collect::<Vec<_>>()
        };
        for variant in [Variant::Primary, Variant::Ghost] {
            let (on, off) = (icons(variant, false), icons(variant, true));
            assert_eq!((on.len(), off.len()), (2, 2));
            assert!(on[0] != off[0] && on[1] != off[1], "{variant:?}");
        }
    }
}
