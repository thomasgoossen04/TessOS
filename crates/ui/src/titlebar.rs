//! Floating window decorations shared by desktop setup and the Hyprland plugin.

use std::io;
use std::path::Path;

use g1::ui::{
    Color, Cx, Element, ImageRenderer, Justify, Shadow, Size, Ui, View, column, div, label, row,
};
use g1::uic::{
    LucideIcon, Material, ThemePreset, TitleStyle, Tone, UicTheme, apply_theme, card_header,
    current_theme, icon_styled, ornate, tone_text,
};

use crate::{Appearance, Titlebar};

/// The side of a button, in logical pixels, as the plugin draws it.
const BUTTON: f32 = 18.;
/// The images are this many times their logical size, so they stay sharp on scaled monitors.
const SCALE: f32 = 2.;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Close,
    Maximize,
}

#[derive(Clone, Copy)]
struct Bar {
    theme: UicTheme,
    family: &'static str,
}

impl Bar {
    fn height(self) -> f32 {
        self.theme.style.height
    }

    fn centered(self) -> bool {
        self.theme.style.title_style == TitleStyle::Center
            || matches!(
                self.theme.style.material,
                Material::Glass | Material::Adwaita
            )
    }

    fn italic(self) -> bool {
        self.theme.style.title_style == TitleStyle::Double
            || self.theme.style.material == Material::Game
    }

    fn colors(self) -> (Color, Color, Color) {
        let p = self.theme.palette;
        if self.theme.style.title_style == TitleStyle::Bar {
            return (p.accent, p.on_accent, p.on_accent.lerp(p.accent, 0.2));
        }
        let text = if self.theme.style.material == Material::Game {
            tone_text(&self.theme, Tone::Accent)
        } else {
            p.text
        };
        (self.theme.surface_fill(), text, p.muted)
    }

    fn style(self) -> String {
        let (fill, text, inactive) = self.colors();
        let hex = |color: Color| color.with_alpha(1.).to_hex();
        // The fill keeps its alpha: a translucent material's bar is frosted glass.
        let blur = fill.a < 1. && self.theme.surface_blur() > 0.;
        let align = if self.centered() { "center" } else { "left" };
        let buttons = if self.theme.style.material == Material::Glass {
            "left"
        } else {
            "right"
        };
        let style = self.theme.style;
        format!(
            "height={}\nfill={}\nblur={blur}\ntext={}\ninactive_text={}\nfont={}\ntext_size={}\nweight={}\nitalic={}\nalign={align}\nbuttons={buttons}\n",
            self.height(),
            fill.to_hex(),
            hex(text),
            hex(inactive),
            self.family,
            (style.size * 0.75).round(),
            style.weight,
            self.italic()
        )
    }

    /// The bar's rules along its bottom edge, on its fill or, as the plugin gets them, on
    /// nothing: the plugin draws the fill itself, with the window's rounded corners.
    fn background(self, filled: bool) -> Element {
        let p = self.theme.palette;
        let style = self.theme.style;
        let base = column()
            .height(self.height())
            .justify(Justify::End)
            .background(if filled {
                self.colors().0
            } else {
                Color::TRANSPARENT
            });
        let rule = |height, color| div().height(height).background(color);
        match style.material {
            Material::Pixel => base.child(rule(2., p.secondary)).child(rule(3., p.border)),
            Material::Terminal => base.child(rule(2., p.border)),
            Material::Game => base.child(rule(3., p.accent)),
            Material::Blueprint => base.child(rule(1., p.border)),
            Material::Zen | Material::Clay | Material::Android => base,
            _ if style.title_style == TitleStyle::Double => {
                base.gap(2.).child(rule(1., p.text)).child(rule(1., p.text))
            }
            _ if style.title_style == TitleStyle::Bar => base,
            _ => base.child(rule(style.border_width.max(1.), p.line)),
        }
    }

    fn button(self, kind: Kind, hover: bool) -> Element {
        let t = self.theme;
        let p = t.palette;
        let close = kind == Kind::Close;
        let face = || {
            row()
                .size(BUTTON, BUTTON)
                .align_center()
                .justify(Justify::Center)
        };
        if t.style.material == Material::Glass {
            let color = Color::hex(if close { 0xff5f57 } else { 0x28c840 });
            let mut dot = face().size(12., 12.).rounded(6.).background(color);
            if hover {
                dot = dot.child(icon_styled(
                    if close {
                        LucideIcon::X
                    } else {
                        LucideIcon::Plus
                    },
                    10.,
                    Color::hex(0x301818),
                    3.,
                ));
            }
            return face().child(dot);
        }
        let mut button = face().rounded(t.button_radius().min(BUTTON / 2.));
        let (fill, ink) = match t.style.material {
            _ if hover && close => (p.danger.lerp(p.on_danger, 0.12), p.on_danger),
            _ if hover => (p.accent.lerp(p.on_accent, 0.12), p.on_accent),
            Material::Terminal | Material::Blueprint => {
                button = button.border(1., p.text);
                (p.surface, p.text)
            }
            Material::Pixel => {
                button = button.border(2., p.border).stepped(2.);
                (p.secondary, p.on_secondary)
            }
            Material::Bauhaus | Material::Game if close => (p.danger, p.on_danger),
            Material::Bauhaus | Material::Game => (p.accent, p.on_accent),
            Material::Adwaita | Material::Android | Material::Clay => (p.secondary, p.on_secondary),
            _ if t.style.title_style == TitleStyle::Bar => {
                button = button.border(1., p.border);
                (p.secondary, p.on_secondary)
            }
            _ if t.style.title_style == TitleStyle::Center => (p.secondary, p.on_secondary),
            _ => (p.surface, p.text),
        };
        let icon = if close {
            LucideIcon::X
        } else {
            LucideIcon::Square
        };
        button.background(fill).child(icon_styled(
            icon,
            if close { 15. } else { 12. },
            ink,
            t.style.weight as f32 / 270.,
        ))
    }

    fn ornament_size(self) -> Option<Size> {
        let (w, h) = match self.theme.style.material {
            Material::Fluent | Material::Zen => (14., 14.),
            Material::Bauhaus => (66., 18.),
            Material::Pixel => (21., 18.),
            Material::Terminal | Material::Blueprint | Material::Game => (18., 18.),
            _ if self.theme.style.title_style == TitleStyle::Stripe => (14., 18.),
            _ => return None,
        };
        Some(Size::new(w, h))
    }

    fn ornament(self) -> Element {
        let icon = match self.theme.style.material {
            Material::Terminal => LucideIcon::Terminal,
            Material::Blueprint => LucideIcon::Crosshair,
            Material::Game => LucideIcon::ChevronsRight,
            _ => {
                return div()
                    .full_size()
                    .clip()
                    .child(ornate(|| card_header("", "")).absolute(0., 0.).width(96.));
            }
        };
        icon_styled(icon, 18., tone_text(&self.theme, Tone::Accent), 2.)
    }

    fn preview(self, title: &str) -> Element {
        let style = self.theme.style;
        let glass = style.material == Material::Glass;
        let mut line = row().full_size().align_center().padding_xy(10., 0.).gap(8.);
        let control = |kind, id: &'static str| {
            let hit = div().id(id).size(BUTTON, BUTTON).interactive();
            let hover = hit.hovered();
            hit.child(self.button(kind, hover))
        };
        let close = || control(Kind::Close, "preview-close");
        let maximize = || control(Kind::Maximize, "preview-maximize");
        if glass {
            line = line.child(close()).child(maximize());
        }
        if let Some(size) = self.ornament_size() {
            line = line.child(
                div()
                    .size(size.width, size.height)
                    .clip()
                    .child(self.ornament()),
            );
        }
        let font = if self.italic() {
            style.heading_italic
        } else {
            style.heading_font
        };
        let text = || {
            label(title)
                .font(font)
                .text_color(self.colors().1)
                .text_size(style.size)
                .nowrap()
        };
        if self.centered() {
            line = line.child(div().grow(1.));
        } else {
            line = line.child(text().grow(1.));
        }
        if !glass {
            line = line.child(maximize()).child(close());
        }
        let mut bar = self
            .background(true)
            .id("titlebar-preview")
            .child(line.absolute(0., 0.));
        if self.centered() {
            bar = bar.child(
                row()
                    .full_size()
                    .absolute(0., 0.)
                    .align_center()
                    .justify(Justify::Center)
                    .child(text()),
            );
        }
        bar
    }
}

/// The outline of a window as Hyprland draws it: the shape of the theme's cards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowFrame {
    /// Corner radius in logical pixels.
    pub radius: f32,
    pub border_width: f32,
    pub border: Color,
    /// The card's most visible outer shadow.
    pub shadow: Option<Shadow>,
}

impl WindowFrame {
    /// The frame of `theme`'s cards (`g1::uic::card`).
    pub fn of(theme: UicTheme) -> WindowFrame {
        let m = theme.style.material;
        let border_width = match m {
            Material::Pixel => 4.,
            Material::Terminal => 3.,
            Material::Android | Material::Adwaita | Material::Clay | Material::Zen => 0.,
            _ => theme.style.border_width.max(1.),
        };
        let border = match m {
            Material::Pixel | Material::Terminal => theme.palette.border,
            _ => theme.panel_border(),
        };
        // Hyprland draws one shadow: the layer that reaches furthest.
        let reach = |s: &Shadow| s.blur + s.offset.x.abs() + s.offset.y.abs();
        let shadow = theme
            .palette
            .panel_shadow
            .iter()
            .flatten()
            .filter(|s| !s.inset && s.color.a > 0. && reach(s) > 1.)
            .max_by(|a, b| reach(a).total_cmp(&reach(b)))
            .copied();
        WindowFrame {
            radius: theme.style.panel_radius,
            border_width: if border.a > 0. { border_width } else { 0. },
            border,
            shadow,
        }
    }

    /// The `desktop.lua` lines that give Hyprland's windows this frame.
    pub fn lua(&self) -> String {
        let rgba = |c: Color| {
            let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
            format!(
                "rgba({:02x}{:02x}{:02x}{:02x})",
                byte(c.r),
                byte(c.g),
                byte(c.b),
                byte(c.a)
            )
        };
        let dim = |c: Color, by: f32| c.with_alpha(c.a * by);
        let shadow = match self.shadow {
            None => "shadow = { enabled = false }".to_owned(),
            Some(s) => {
                let sharp = s.blur < 0.5;
                // CSS Gaussian shadows attenuate at the box edge (~0.5x alpha, and less with
                // negative spread), while Hyprland starts at full color at the window edge.
                let (range, offset_x, offset_y, color) = if sharp {
                    (s.spread.max(0.), s.offset.x, s.offset.y, s.color)
                } else {
                    let range = (s.blur * 0.55 + s.spread).clamp(4., 32.);
                    let alpha = (s.color.a * 0.45).min(0.35);
                    (
                        range,
                        s.offset.x * 0.5,
                        s.offset.y * 0.5,
                        s.color.with_alpha(alpha),
                    )
                };
                format!(
                    "shadow = {{ enabled = true, sharp = {sharp}, range = {}, render_power = 3, offset = {{ {}, {} }}, color = \"{}\", color_inactive = \"{}\" }}",
                    range.round().min(100.),
                    offset_x.round(),
                    offset_y.round(),
                    rgba(color),
                    rgba(dim(color, 0.6)),
                )
            }
        };
        format!(
            "hl.config({{\n    general = {{\n        border_size = {},\n        col = {{ active_border = \"{}\", inactive_border = \"{}\" }},\n    }},\n    decoration = {{\n        rounding = {},\n        {shadow},\n    }},\n}})\n",
            self.border_width.round(),
            rgba(self.border),
            rgba(dim(self.border, 0.55)),
            self.radius.round(),
        )
    }

    /// Puts this frame around `window`, as setup's sample window shows it.
    pub fn around(&self, window: Element) -> Element {
        let mut framed = window
            .rounded(self.radius)
            .clip()
            .border(self.border_width, self.border);
        if let Some(shadow) = self.shadow {
            framed = framed.shadow(shadow);
        }
        framed
    }
}

enum Artwork {
    Background,
    Button(Kind, bool),
    Ornament,
}

struct Part(Bar, Artwork);

impl View for Part {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.0.theme);
        cx.set_zoom(1.);
        match self.1 {
            Artwork::Background => self.0.background(false),
            Artwork::Button(kind, hover) => self.0.button(kind, hover),
            Artwork::Ornament => self.0.ornament(),
        }
    }
}

/// The plugin reads a size line and premultiplied BGRA rows.
fn encode(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut file = format!("{width} {height}\n").into_bytes();
    for pixel in rgba.as_chunks::<4>().0 {
        let a = u16::from(pixel[3]);
        let pre = |c: u8| ((u16::from(c) * a + 127) / 255) as u8;
        file.extend([pre(pixel[2]), pre(pixel[1]), pre(pixel[0]), pixel[3]]);
    }
    file
}

impl Appearance {
    /// The theme the title bars are drawn in; `None` when the owner turned them off.
    pub fn titlebar_theme(self) -> Option<UicTheme> {
        Some(self.bar()?.theme)
    }

    fn bar(self) -> Option<Bar> {
        use ThemePreset::*;
        let preset = match self.titlebar {
            Titlebar::Theme => self.preset,
            Titlebar::Preset(preset) => preset,
            Titlebar::Off => return None,
        };
        let family = match preset {
            Dusk => "GeistMono Nerd Font,monospace",
            Office | Glass => "Inter,Adwaita Sans,sans-serif",
            Press | Folio | Zen => "Crimson,serif",
            Bonbon | Clay => "Cantarell,sans-serif",
            Signal | Game => "Nimbus Sans Narrow,sans-serif",
            Classic | Bauhaus => "Liberation Sans,sans-serif",
            Material3 => "Roboto,Noto Sans,sans-serif",
            Fluent => "Segoe UI Variable,Segoe UI,Noto Sans,sans-serif",
            Adwaita => "Adwaita Sans,Cantarell,sans-serif",
            Terminal | Pixel => "Liberation Mono,monospace",
            Blueprint => "Inconsolata,monospace",
        };
        Some(Bar {
            theme: UicTheme::preset(preset, self.mode, self.seed),
            family,
        })
    }

    /// The frame of windows: the title bars' theme's cards, or the desktop theme's when the
    /// owner turned title bars off.
    pub fn window_frame(self) -> WindowFrame {
        WindowFrame::of(self.titlebar_theme().unwrap_or_else(|| self.theme()))
    }

    /// Builds the selected decoration without changing the enclosing window's theme or scale.
    pub fn titlebar_preview(self, cx: &mut Cx, title: &str) -> Option<Element> {
        let bar = self.bar()?;
        let (outer, zoom) = (current_theme(), cx.zoom());
        apply_theme(cx, bar.theme);
        let preview = bar.preview(title);
        apply_theme(cx, outer);
        cx.set_zoom(zoom);
        Some(preview)
    }

    /// Writes the title bar files into `~/.config/tessos/titlebar`. Needs a GPU to render with.
    pub fn write_titlebar(self, home: &Path) -> io::Result<()> {
        let Some(bar) = self.bar() else {
            return Ok(());
        };
        let dir = home.join(".config/tessos/titlebar");
        std::fs::create_dir_all(&dir)?;
        let write = |name: &str, data: &[u8]| {
            g1::fs::write_atomic(dir.join(name), data).map_err(io::Error::other)
        };

        let mut renderer = ImageRenderer::new().map_err(io::Error::other)?;
        let mut draw = |name: &str, artwork, size| {
            let mut ui = Ui::new(bar.theme.to_ui_theme());
            let image = renderer
                .render(&mut ui, &mut Part(bar, artwork), size, SCALE)
                .map_err(io::Error::other)?;
            let (width, height) = (image.width() as usize, image.height() as usize);
            write(name, &encode(image.pixels(), width, height))
        };
        draw(
            "background",
            Artwork::Background,
            Size::new(4., bar.height()),
        )?;
        for (name, kind) in [("close", Kind::Close), ("maximize", Kind::Maximize)] {
            for (suffix, hover) in [("", false), ("-hover", true)] {
                draw(
                    &format!("{name}{suffix}"),
                    Artwork::Button(kind, hover),
                    Size::new(BUTTON, BUTTON),
                )?;
            }
        }
        if let Some(size) = bar.ornament_size() {
            draw("ornament", Artwork::Ornament, size)?;
        } else if let Err(e) = std::fs::remove_file(dir.join("ornament"))
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e);
        }
        write("style", bar.style().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::uic::{Mode, ThemePreset};

    #[test]
    fn images_are_premultiplied() {
        assert_eq!(encode(&[255, 100, 0, 128], 1, 1), b"1 1\n\x00\x32\x80\x80");
    }

    #[test]
    fn the_style_follows_the_chosen_theme() {
        let look = Appearance {
            titlebar: Titlebar::Preset(ThemePreset::Glass),
            ..Default::default()
        };
        assert!(look.bar().expect("on").style().contains("buttons=left"));
        let off = Appearance {
            titlebar: Titlebar::Off,
            ..look
        };
        assert!(off.titlebar_theme().is_none());
    }

    #[test]
    fn window_frames_follow_the_cards() {
        let frame =
            |preset| WindowFrame::of(UicTheme::preset(preset, Mode::Dark, Default::default()));
        let glass = frame(ThemePreset::Glass);
        assert_eq!(glass.radius, 21.);
        assert_eq!(glass.border_width, 1.);
        let shadow = glass.shadow.expect("glass has a shadow");
        assert_eq!((shadow.offset.y, shadow.blur), (25., 76.));
        let lua = glass.lua();
        assert!(lua.contains("rounding = 21"), "{lua}");
        assert!(lua.contains("sharp = false, range = 32"), "{lua}");
        assert!(lua.contains("offset = { 0, 13 }"), "{lua}");
        assert!(lua.contains("color = \"rgba(00000045)\""), "{lua}");
        assert!(lua.contains("active_border = \"rgba(ffffff3d)\""), "{lua}");

        let press = frame(ThemePreset::Press).lua();
        assert!(press.contains("sharp = true, range = 0"), "{press}");
        assert!(press.contains("offset = { 5, 5 }"), "{press}");
        let adwaita = frame(ThemePreset::Adwaita);
        assert_eq!(adwaita.border_width, 0.);
        assert!(
            frame(ThemePreset::Dusk)
                .lua()
                .contains("shadow = { enabled = false }")
        );

        let glass_bar = Appearance {
            titlebar: Titlebar::Preset(ThemePreset::Glass),
            ..Default::default()
        }
        .bar()
        .expect("on")
        .style();
        assert!(glass_bar.contains("blur=true"), "{glass_bar}");
        assert!(
            glass_bar
                .lines()
                .any(|l| l.starts_with("fill=#") && l.len() == 14),
            "{glass_bar}"
        );
    }

    #[test]
    fn every_theme_renders() {
        // Machines without a GPU have nothing to render with.
        if ImageRenderer::new().is_err() {
            return;
        }
        let home = std::env::temp_dir().join(format!("tess-ui-titlebar-{}", std::process::id()));
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                mode: Mode::Dark,
                ..Default::default()
            };
            look.write_titlebar(&home).expect("render");
            let dir = home.join(".config/tessos/titlebar");
            let close = std::fs::read(dir.join("close")).expect("close button");
            assert!(close.starts_with(b"36 36\n"));
            assert_eq!(close.len(), 6 + 36 * 36 * 4);
            for name in ["close", "close-hover", "maximize", "maximize-hover"] {
                let button = std::fs::read(dir.join(name)).expect("button");
                let shows = button[6..].as_chunks::<4>().0.iter().any(|p| p[3] > 0);
                assert!(shows, "{preset:?} {name}");
            }
            let bar = look.bar().expect("on");
            let background = std::fs::read(dir.join("background")).expect("background");
            let header = format!("8 {}\n", bar.height() * SCALE);
            assert!(background.starts_with(header.as_bytes()));
            // The plugin draws the fill, with rounded corners; the artwork is the rules only.
            assert_eq!(
                background[header.len()..].as_chunks::<4>().0[0][3],
                0,
                "{preset:?}"
            );
            assert_ne!(
                close,
                std::fs::read(dir.join("close-hover")).expect("hover"),
                "{preset:?}"
            );
            if let Some(size) = bar.ornament_size() {
                let file = std::fs::read(dir.join("ornament")).expect("ornament");
                let header = format!("{} {}\n", size.width * SCALE, size.height * SCALE);
                assert!(file.starts_with(header.as_bytes()));
                let pixels = &file[header.len()..];
                assert!(
                    pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 128),
                    "{preset:?}"
                );
                if preset == ThemePreset::Bauhaus {
                    for x in [9, 33, 57] {
                        assert_eq!(pixels[(18 * 132 + x * 2) * 4 + 3], 255, "shape at {x}");
                    }
                }
            }
            assert_eq!(
                dir.join("ornament").exists(),
                bar.ornament_size().is_some(),
                "{preset:?}"
            );
        }
        std::fs::remove_dir_all(home).expect("remove scratch home");
    }
}
