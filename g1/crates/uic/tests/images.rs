//! Every theme's ornaments drawn into an image with `g1_ui::ImageRenderer`.

use g1_ui::{Align, Cx, Element, ImageRenderer, Justify, Size as Area, Theme, Ui, View, row};
use g1_uic::{Mode, Seed, Size, ThemePreset, UicTheme, Variant, apply_theme, btn, ornate};

struct Decoration(UicTheme);

impl View for Decoration {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.0);
        ornate(|| {
            row()
                .align(Align::Center)
                .justify(Justify::Center)
                .child(btn("Close", Variant::Primary, Size::Sm))
        })
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn each_theme_draws_its_button_over_transparency() {
    let mut renderer = match ImageRenderer::new() {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipped: {error}");
            return;
        }
    };
    for preset in ThemePreset::ALL {
        let mut view = Decoration(UicTheme::preset(preset, Mode::Dark, Seed::Original));
        let mut ui = Ui::new(Theme::dark());
        let image = renderer
            .render(&mut ui, &mut view, Area::new(160.0, 60.0), 1.5)
            .expect("renders");
        assert_eq!((image.width(), image.height()), (240, 90));
        let alpha = |x: usize, y: usize| image.pixels()[(y * 240 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "{preset:?} leaves the corner clear");
        assert!(
            image.pixels().chunks(4).any(|p| p[3] > 0),
            "{preset:?} draws a button"
        );
    }
}
