//! A themed view that nothing happens to stops asking for frames.

use std::time::Duration;

use g1_ui::{Cx, Element, InputEvent, Key, Size as Area, TextField, Theme, Ui, View, column};
use g1_uic::{
    Mode, Seed, Size, TextArea, ThemePreset, Toasts, Tone, UicTheme, Variant, apply_theme, btn,
    card, card_header, ornate, text_area, text_field, toast_layer,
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

struct Page {
    area: TextArea,
    toasts: Toasts,
}

impl View for Page {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(
            cx,
            UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Original),
        );
        cx.focus(self.area.id());
        let page = column().child(text_area(&mut self.area, 100.0));
        page.child(toast_layer(&mut self.toasts))
    }
}

/// Runs frames as a driver does until the view sleeps for good, or for `most` frames.
fn frames_until_asleep(ui: &mut Ui, view: &mut Page, most: usize) -> usize {
    let mut dt = 1.0 / 60.0;
    for frame in 1..=most {
        ui.frame(view, Area::new(600.0, 400.0), 1.0, dt);
        dt = match (ui.needs_frame(), ui.wake_in()) {
            (true, _) => 1.0 / 60.0,
            (false, Some(wait)) => wait.as_secs_f32(),
            (false, None) => return frame,
        };
    }
    most
}

#[test]
fn a_caret_rests_after_a_while_and_without_the_keyboard() {
    let mut page = Page {
        area: TextArea::new("abc"),
        toasts: Toasts::default(),
    };
    let mut ui = Ui::new(Theme::dark());
    assert!((15..60).contains(&frames_until_asleep(&mut ui, &mut page, 1000)));
    ui.push_event(InputEvent::KeyDown {
        key: Key::Left,
        repeat: false,
    });
    assert!(frames_until_asleep(&mut ui, &mut page, 1000) > 15);
    ui.push_event(InputEvent::Focused(true));
    ui.push_event(InputEvent::Focused(false));
    assert!(frames_until_asleep(&mut ui, &mut page, 1000) < 5);
}

#[test]
fn a_waiting_toast_takes_no_frames() {
    let mut page = Page {
        area: TextArea::new(""),
        toasts: Toasts::default(),
    };
    let mut ui = Ui::new(Theme::dark());
    ui.push_event(InputEvent::Focused(false));
    page.toasts.push("Saved", "", Tone::Success);
    let mut dt = 1.0 / 60.0;
    let mut longest = Duration::ZERO;
    for _ in 0..400 {
        ui.frame(&mut page, Area::new(600.0, 400.0), 1.0, dt);
        if ui.needs_frame() {
            dt = 1.0 / 60.0;
        } else if let Some(wait) = ui.wake_in() {
            longest = longest.max(wait);
            dt = wait.as_secs_f32();
        }
    }
    assert!(page.toasts.is_empty());
    assert!(longest > Duration::from_secs(1), "{longest:?}");
}
