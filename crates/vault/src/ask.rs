//! The window that asks the owner before a passkey is used or saved. The agent starts it with the
//! question on stdin, and it prints the number of the choice.

use std::io::{BufRead, Read};
use std::time::{Duration, Instant};

use g1::app::DeJson;
use g1::ui::{
    AppOptions, Cx, Element, ElementId, Key, LinuxOptions, View, WindowOptions, column, row,
    scroll_y, spacer,
};
use g1::uic::{
    UiIcon, body_text, btn_outline, btn_primary, card, heading, muted, ornate, tr, ui_icon,
};
use tess_ui::Appearance;

use crate::passkey::{About, Choice, Question};

/// Keys meant for the window that was in front don't answer the question.
const SETTLE: Duration = Duration::from_millis(600);

struct Window {
    question: Question,
    look: Appearance,
    selected: usize,
    opened: Instant,
    chosen: Option<usize>,
}

/// The title, what is below it, and the button.
fn words(question: &Question) -> (String, String, String) {
    let Question { site, user, .. } = question;
    match question.about {
        About::Use => (
            tr!("Sign in to {site}?", site = site),
            tr!("A program wants to use a passkey from your vault."),
            tr!("Sign in"),
        ),
        About::Save => (
            tr!("Save a passkey for {site}?", site = site),
            match user.as_str() {
                "" => tr!("Choose the login that gets it."),
                user => tr!(
                    "It is for the account {user}. Choose the login that gets it.",
                    user = user
                ),
            },
            tr!("Save"),
        ),
        About::Exists => (
            tr!("You have a passkey for {site}", site = site),
            tr!("Your vault has one for this account, so no other is made."),
            tr!("Close"),
        ),
        About::Touch => (
            tr!("Use a passkey from your vault?"),
            tr!("A program asks which security key to use."),
            tr!("Use my vault"),
        ),
    }
}

impl Window {
    fn new(question: Question, look: Appearance) -> Window {
        Window {
            question,
            look,
            selected: 0,
            opened: Instant::now(),
            chosen: None,
        }
    }

    fn draw(&mut self, cx: &mut Cx) -> Element {
        let settled = self.opened.elapsed() >= SETTLE;
        let last = self.question.choices.len().saturating_sub(1);
        let mut take = false;
        for press in cx.key_presses() {
            match press.key {
                Key::Escape => cx.close(),
                Key::Down => self.selected = (self.selected + 1).min(last),
                Key::Up => self.selected = self.selected.saturating_sub(1),
                Key::Enter if settled => take = true,
                _ => {}
            }
        }
        let (title, about, button) = words(&self.question);
        let mut rows = column().full_width().gap(6.0);
        for (index, choice) in self.question.choices.iter().enumerate() {
            let selected = index == self.selected;
            let name = if self.question.about == About::Save
                && choice.user.is_empty()
                && choice.name == "New login"
            {
                tr!("New login")
            } else {
                choice.name.clone()
            };
            let chosen_label = if selected {
                tr!("Chosen")
            } else {
                String::new()
            };
            let line = row()
                .full_width()
                .gap(10.0)
                .align_center()
                .child(ui_icon(UiIcon::KeyRound, 18.0))
                .child(body_text(&name))
                .child(muted(&choice.user))
                .child(spacer())
                .child(muted(&chosen_label));
            let id = ElementId::new(&format!("choice {index}"));
            let entry = card().full_width().shrink(0.0).child(line);
            let entry = entry.id(id).interactive();
            if entry.clicked() {
                self.selected = index;
                cx.request_redraw();
            }
            rows = rows.child(entry);
        }
        let cancel = btn_outline(&tr!("Cancel")).id("cancel");
        let next = btn_primary(&button).id("next");
        if cancel.clicked() {
            cx.close();
        } else if take || next.clicked() {
            self.chosen = Some(self.selected);
            cx.close();
        }
        let mut buttons = row().gap(8.0).child(spacer());
        if self.question.about != About::Exists {
            buttons = buttons.child(cancel);
        }
        column()
            .full_size()
            .padding(18.0)
            .gap(12.0)
            .child(heading(&title, 2))
            .child(muted(&about))
            .child(scroll_y("choices").full_width().grow(1.0).child(rows))
            .child(buttons.child(next))
    }
}

impl View for Window {
    fn render(&mut self, cx: &mut Cx) -> Element {
        tess_ui::use_theme(cx, self.look.theme());
        let root = ornate(|| self.draw(cx));
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }
}

fn sample() -> Question {
    let choice = |name: &str, user: &str| Choice {
        name: name.into(),
        user: user.into(),
    };
    Question {
        about: About::Use,
        site: "github.com".into(),
        user: String::new(),
        choices: vec![
            choice("GitHub", "alex@example.com"),
            choice("GitHub at work", "alex@work.example"),
        ],
    }
}

/// Asks what is on stdin, or a sample question. Returns the choice, if the owner made one.
pub(crate) fn run(simulate: bool) -> Result<Option<usize>, String> {
    let question = if simulate {
        sample()
    } else {
        let mut line = String::new();
        let mut stdin = std::io::stdin().lock();
        stdin.read_line(&mut line).map_err(|e| e.to_string())?;
        drop(stdin);
        // The input stays open for as long as somebody waits for the answer.
        std::thread::spawn(|| {
            drop(std::io::stdin().lock().read(&mut [0]));
            std::process::exit(1);
        });
        DeJson::deserialize_json(&line).map_err(|e| e.to_string())?
    };
    tess_ui::i18n::init();
    let mut window = Window::new(question, Appearance::load());
    let options = AppOptions {
        window: WindowOptions {
            // English: a Hyprland rule finds the window by it.
            title: "Passkey".into(),
            size: (480, 360),
            min_size: Some((380, 280)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-vault".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut window, options).map_err(|e| e.to_string())?;
    Ok(window.chosen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    fn press(ui: &mut Ui, window: &mut Window, key: Key) {
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
        ui.frame(window, Size::new(480.0, 360.0), 1.0, 1.0 / 60.0);
        ui.push_event(InputEvent::KeyUp(key));
        ui.frame(window, Size::new(480.0, 360.0), 1.0, 1.0 / 60.0);
    }

    #[test]
    fn enter_takes_the_choice_once_the_window_has_been_seen() {
        let mut ui = Ui::new(Theme::dark());
        let mut window = Window::new(sample(), Appearance::default());
        press(&mut ui, &mut window, Key::Enter);
        assert_eq!(window.chosen, None);
        window.opened = Instant::now() - SETTLE;
        for _ in 0..3 {
            press(&mut ui, &mut window, Key::Down);
        }
        press(&mut ui, &mut window, Key::Enter);
        assert_eq!(window.chosen, Some(1));
    }

    #[test]
    fn draws_every_question_in_every_theme() {
        for preset in ThemePreset::ALL {
            for about in [About::Use, About::Save, About::Exists, About::Touch] {
                let look = Appearance {
                    preset,
                    ..Default::default()
                };
                let question = Question { about, ..sample() };
                let mut ui = Ui::new(Theme::dark());
                press(&mut ui, &mut Window::new(question, look), Key::Down);
            }
        }
    }
}
