//! The header of a card that is a part of a window.

use g1::ui::{Element, column};
use g1::uic::{Material, TitleStyle, UicTheme, card_header, current_theme, heading, muted};

/// Whether the theme's `card_header` makes a card look like a window: Glass has window buttons in it
/// and Classic a title bar.
fn stands_for_a_window(theme: &UicTheme) -> bool {
    theme.style.material == Material::Glass || theme.style.title_style == TitleStyle::Bar
}

/// `card_header` for a card inside a window, without the decorations that belong to a window. The
/// outermost panel of a full-screen app takes `card_header` itself.
pub fn section_header(title: &str, subtitle: &str) -> Element {
    if !stands_for_a_window(&current_theme()) {
        return card_header(title, subtitle);
    }
    let header = column().gap(2.0).child(heading(title, 3));
    if subtitle.is_empty() {
        header
    } else {
        header.child(muted(subtitle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::uic::{Mode, Seed, ThemePreset};

    #[test]
    fn two_themes_have_window_parts_in_their_headers() {
        let windows: Vec<ThemePreset> = ThemePreset::ALL
            .into_iter()
            .filter(|preset| {
                stands_for_a_window(&UicTheme::preset(*preset, Mode::Dark, Seed::Original))
            })
            .collect();
        assert_eq!(windows, [ThemePreset::Classic, ThemePreset::Glass]);
    }
}
