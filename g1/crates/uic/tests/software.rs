//! A greeter drawn by `g1_ui::SoftwareRenderer`, compared with the GPU renderer in every theme.

use g1_ui::{
    Cx, Element, ImageRenderer, Size as Area, SoftwareRenderer, TextField, Theme, Ui, View, column,
    div,
};
use g1_uic::{
    LucideIcon, Mode, Seed, Size, ThemePreset, UicTheme, Variant, apply_theme, btn, card,
    card_header, field, icon, ornate, text_field, theme_backdrop,
};

struct Greeter {
    theme: UicTheme,
    secret: TextField,
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.theme);
        cx.focus(self.secret.id());
        let backdrop = theme_backdrop(&self.theme);
        ornate(|| {
            let card = card()
                .width(320.0)
                .child(card_header("Unlock", "Enter the passphrase"))
                .child(icon(LucideIcon::Lock, 24.0))
                .child(field("Passphrase", "", text_field(&mut self.secret)))
                .child(btn("Unlock", Variant::Primary, Size::Md));
            let mut root = div();
            if let Some(backdrop) = backdrop {
                root = root.child(backdrop);
            }
            root.child(
                column()
                    .full_size()
                    .align(g1_ui::Align::Center)
                    .justify(g1_ui::Justify::Center)
                    .child(card),
            )
        })
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn software_frames_match_the_gpu_in_every_theme() {
    let mut gpu = match ImageRenderer::new() {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipped: {error}");
            return;
        }
    };
    let mut software = SoftwareRenderer::new();
    let mut failures = Vec::new();
    for preset in ThemePreset::ALL {
        for mode in [Mode::Dark, Mode::Light] {
            let mut view = Greeter {
                theme: UicTheme::preset(preset, mode, Seed::Original),
                secret: TextField::new("abc").with_secret(),
            };
            let mut ui = Ui::new(Theme::dark());
            gpu.background = view.theme.to_ui_theme().background;
            let expected = gpu
                .render(&mut ui, &mut view, Area::new(480.0, 360.0), 1.0)
                .expect("renders");
            let mut list = ui.draw_list().clone();
            list.background = gpu.background;
            let actual = software.image(&list, expected.width(), expected.height());
            // The second frame draws from what the first one kept.
            let again = software.image(&list, expected.width(), expected.height());
            assert_eq!(again.pixels(), actual.pixels(), "{preset:?} {mode:?}");
            let differences = actual
                .pixels()
                .chunks(4)
                .zip(expected.pixels().chunks(4))
                .map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0));
            let pixels = f64::from(expected.width() * expected.height());
            let (sum, far) = differences.fold((0.0, 0.0), |(sum, far), d| {
                (sum + f64::from(d), far + f64::from(u8::from(d > 32)))
            });
            let (mean, far) = (sum / pixels, far / pixels);
            eprintln!(
                "{preset:?} {mode:?}: mean {mean:.2}, far {:.3}%",
                far * 100.0
            );
            if mean > 3.0 || far > 0.02 {
                failures.push((preset, mode, mean, far));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
