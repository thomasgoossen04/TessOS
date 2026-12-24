//! A passphrase greeter: a themed backdrop, an ornate card and a masked field.

mod sys;

use g1::ui::{Align, Cx, Element, Justify, TextField, View, column, div, row};
use g1::uic::{
    LucideIcon, Mode, Seed, Size, ThemePreset, UicTheme, Variant, apply_theme, btn, card,
    card_header, field, icon, muted, ornate, text_field, theme_backdrop,
};
pub use sys::console_is_text;

pub struct Greeter {
    theme: UicTheme,
    keymap: String,
    pub secret: TextField,
    focused: bool,
}

impl Greeter {
    /// `theme` is a preset's name in any case; an unknown one gives Glass.
    pub fn new(theme: &str, keymap: &str) -> Greeter {
        let preset = ThemePreset::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(theme))
            .unwrap_or(ThemePreset::Glass);
        Greeter {
            theme: UicTheme::preset(preset, Mode::Dark, Seed::Original),
            keymap: keymap.to_owned(),
            secret: TextField::new("")
                .with_placeholder("Passphrase")
                .with_secret(),
            focused: false,
        }
    }

    /// Overwrites and empties the secret.
    pub fn forget(&mut self) {
        let mut bytes = std::mem::take(&mut self.secret.text).into_bytes();
        bytes.fill(0);
        std::hint::black_box(bytes);
        self.secret.set_text("");
    }
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.theme);
        // Typing goes to the field until Tab moves focus to the button.
        if !self.focused {
            self.focused = true;
            cx.focus(self.secret.id());
        }
        let backdrop = theme_backdrop(&self.theme);
        let keymap = format!("Keyboard: {}", self.keymap);
        ornate(|| {
            let input = text_field(&mut self.secret);
            let mut submit = input.submitted();
            let unlock = btn("Unlock", Variant::Primary, Size::Md);
            submit |= unlock.clicked();
            if submit && !self.secret.text.is_empty() {
                cx.close();
            }
            let card = card()
                .width(380.0)
                .child(card_header("Unlock", "Enter the disk passphrase"))
                .child(
                    row()
                        .justify(Justify::Center)
                        .child(icon(LucideIcon::Lock, 32.0)),
                )
                .child(field("Passphrase", "", input))
                .child(unlock)
                .child(muted(&keymap));
            let mut root = div();
            if let Some(backdrop) = backdrop {
                root = root.child(backdrop);
            }
            root.child(
                column()
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(card),
            )
        })
    }
}
