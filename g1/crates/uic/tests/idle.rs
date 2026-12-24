//! A themed view that nothing happens to stops asking for frames.

use std::time::Duration;

use g1_ui::{Cx, Element, Size as Area, TextField, Theme, Ui, View, column};
use g1_uic::{
    Mode, Seed, Size, ThemePreset, UicTheme, Variant, apply_theme, btn, card, card_header, ornate,
    text_field,
};

struct Form {
    theme: UicTheme,
    secret: TextField,
}

impl View for Form {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.theme);
        cx.focus(self.secret.id());
        ornate(|| {
            let card = card()
                .child(card_header("Title", "Subtitle"))
                .child(text_field(&mut self.secret))
                .child(btn("Ok", Variant::Primary, Size::Md));
            column().child(card)
        })
    }
}

#[test]
fn a_focused_password_field_only_wakes_to_blink_in_every_theme() {
    for preset in ThemePreset::ALL {
        for mode in [Mode::Dark, Mode::Light] {
            let mut view = Form {
                theme: UicTheme::preset(preset, mode, Seed::Original),
                secret: TextField::new("abc").with_secret(),
            };
            let mut ui = Ui::new(Theme::dark());
            for _ in 0..2 {
                ui.frame(&mut view, Area::new(600.0, 400.0), 1.0, 1.0 / 60.0);
            }
            assert!(!ui.needs_frame(), "{preset:?} {mode:?} keeps redrawing");
            let blink = ui.wake_in().expect("the caret blinks");
            assert!(blink > Duration::from_millis(100), "{preset:?} {mode:?}");
        }
    }
}
