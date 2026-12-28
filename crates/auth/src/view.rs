//! The window. It lies above every other one and has the keyboard to itself, so that nothing that
//! is typed ends up elsewhere.

use std::time::{Duration, Instant};

use g1::gpu::{KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ui::{AppOptions, Cx, Element, Key, TextField, column, label, row, spacer};
use g1::uic::{
    btn_outline, btn_primary, card, current_theme, muted, ornate, segmented, text_field, tr,
};
use tess_ui::Appearance;

use crate::agent::Request;
use crate::helper::{Said, Talk};

const SIZE: (u32, u32) = (480, 340);
/// Keys meant for the window that was in front don't agree to anything, and don't count as a wrong
/// password, after a few of which the account is locked for a while.
const SETTLE: Duration = Duration::from_millis(600);
/// The part of a long command that is shown.
const DETAIL: usize = 160;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Secret,
    /// An answer that may be seen, such as a user name.
    Text,
    /// Yes or no.
    Confirm,
}

#[derive(Default)]
pub(crate) struct View {
    pub(crate) title: String,
    pub(crate) about: String,
    /// The command that asks.
    pub(crate) detail: String,
    pub(crate) error: String,
    pub(crate) kind: Kind,
    polkit: Option<Polkit>,
    look: Appearance,
    field: TextField,
    revealed: bool,
    focused: bool,
    opened: Option<Instant>,
    answer: Option<String>,
}

/// A request of polkit, whose helper checks the password while the window is open.
struct Polkit {
    users: Vec<String>,
    user: usize,
    cookie: String,
    /// `None` when an attempt has ended and another one waits for the owner.
    talk: Option<Talk>,
    /// Whether the helper waits for an answer.
    asked: bool,
    /// Whether this attempt got an answer.
    answered: bool,
    note: String,
}

impl Polkit {
    fn start(&mut self) -> Result<(), String> {
        self.asked = false;
        self.answered = false;
        self.talk = None;
        self.talk = Some(Talk::start(&self.users[self.user], &self.cookie)?);
        Ok(())
    }
}

fn shortened(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match text.char_indices().nth(DETAIL) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

impl View {
    pub(crate) fn of_polkit(request: Request, me: &str) -> Result<View, String> {
        // The password the owner knows best is their own.
        let user = request.users.iter().position(|user| user == me);
        let mut polkit = Polkit {
            user: user.unwrap_or_default(),
            users: request.users,
            cookie: request.cookie,
            talk: None,
            asked: false,
            answered: false,
            note: String::new(),
        };
        if user.is_some() {
            polkit.users.swap(0, polkit.user);
            polkit.users.truncate(1);
            polkit.user = 0;
        }
        polkit.start()?;
        Ok(View {
            title: tr!("Administrator password"),
            about: request.message,
            detail: request.command,
            polkit: Some(polkit),
            ..View::default()
        })
    }

    pub(crate) fn new(kind: Kind, title: &str, about: &str, detail: &str) -> View {
        View {
            title: title.into(),
            about: about.into(),
            detail: detail.into(),
            kind,
            ..View::default()
        }
    }

    pub(crate) fn sample() -> View {
        View::new(
            Kind::Secret,
            &tr!("Administrator password"),
            &tr!("A command wants to run with administrator rights."),
            "sudo pacman -Syu",
        )
    }

    /// Takes in what polkit's helper says.
    fn poll(&mut self, cx: &mut Cx) {
        let Some(polkit) = &mut self.polkit else {
            return;
        };
        while let Some(said) = polkit.talk.as_ref().and_then(|t| t.said.try_recv().ok()) {
            match said {
                Said::Question { text, shown } => {
                    polkit.asked = true;
                    self.kind = if shown { Kind::Text } else { Kind::Secret };
                    if !text.to_lowercase().starts_with("password") {
                        polkit.note = text;
                    }
                }
                Said::Note(text) => polkit.note = text,
                Said::Problem(text) => self.error = text,
                Said::Done(true) => {
                    self.answer = Some(String::new());
                    polkit.talk = None;
                }
                Said::Done(false) => {
                    let answered = polkit.answered;
                    polkit.talk = None;
                    if self.error.is_empty() {
                        self.error = if answered {
                            tr!("That password is wrong.")
                        } else {
                            tr!("That didn't work. Confirm tries it again.")
                        };
                    }
                    // One that fails without a question would do so forever.
                    if answered && let Err(error) = polkit.start() {
                        self.error = error;
                    }
                    self.focused = false;
                }
            }
        }
        if polkit.talk.is_some() {
            cx.request_redraw_after(Duration::from_millis(60));
        }
    }

    /// Whether an answer can be given now.
    fn ready(&self) -> bool {
        self.polkit
            .as_ref()
            .is_none_or(|polkit| polkit.asked || polkit.talk.is_none())
    }

    fn submit(&mut self) {
        let Some(polkit) = &mut self.polkit else {
            self.answer = Some(match self.kind {
                Kind::Confirm => "yes".into(),
                _ => self.field.text.clone(),
            });
            return;
        };
        if polkit.talk.is_none() {
            self.error = polkit.start().err().unwrap_or_default();
            return;
        }
        polkit.asked = false;
        polkit.answered = true;
        self.error.clear();
        if let Some(talk) = &mut polkit.talk
            && let Err(error) = talk.answer(&self.field.text)
        {
            self.error = error;
        }
        self.field.set_text("");
    }

    fn draw(&mut self, cx: &mut Cx) -> Element {
        let ready = self.ready();
        let mut submit = false;
        for press in cx.key_presses() {
            match press.key {
                Key::Escape => cx.close(),
                Key::Enter => submit = true,
                _ => {}
            }
        }
        let settled = self.opened.is_some_and(|at| at.elapsed() >= SETTLE);
        if submit && !settled {
            submit = false;
            self.field.set_text("");
        }
        let mut body = column()
            .full_width()
            .gap(10.0)
            .child(muted(&shortened(&self.about)));
        if !self.detail.is_empty() {
            body = body.child(label(shortened(&self.detail)).text_size(13.0));
        }
        if let Some(polkit) = &mut self.polkit {
            if polkit.users.len() > 1 {
                let names: Vec<&str> = polkit.users.iter().map(String::as_str).collect();
                let picked = segmented("user", &names, polkit.user);
                if let Some(user) = picked.selected()
                    && user != polkit.user
                {
                    polkit.user = user;
                    self.error = polkit.start().err().unwrap_or_default();
                }
                body = body.child(row().child(picked));
            }
            if !polkit.note.is_empty() {
                body = body.child(muted(&polkit.note));
            }
        }
        if self.kind != Kind::Confirm {
            self.field.secret = self.kind == Kind::Secret && !self.revealed;
            let mut line = row().full_width().gap(8.0).align_center();
            line = line.child(column().grow(1.0).child(text_field(&mut self.field)));
            if self.kind == Kind::Secret {
                let show_label = if self.revealed {
                    tr!("Hide")
                } else {
                    tr!("Show")
                };
                let show = btn_outline(&show_label).id("show");
                if show.clicked() {
                    self.revealed = !self.revealed;
                }
                line = line.child(show);
            }
            body = body.child(line);
            if !self.focused {
                self.focused = true;
                cx.focus(self.field.id());
            }
        }
        if !self.error.is_empty() {
            let danger = current_theme().palette.danger;
            let error = label(self.error.clone()).text_size(13.0);
            body = body.child(error.text_color(danger));
        }
        let cancel = btn_outline(&tr!("Cancel")).id("cancel");
        let waits = self.polkit.as_ref().is_some_and(|p| p.answered);
        let next_label = match self.kind {
            Kind::Confirm => tr!("Yes"),
            _ if !ready && waits => tr!("Checking…"),
            _ => tr!("Confirm"),
        };
        let next = btn_primary(&next_label).id("next").disabled(!ready);
        if cancel.clicked() {
            cx.close();
        } else if (submit || next.clicked()) && ready {
            self.submit();
            cx.request_redraw();
        }
        let buttons = row().full_width().gap(8.0).child(spacer());
        card()
            .full_size()
            .gap(12.0)
            .background(self.look.panel_fill())
            .child(tess_ui::section_header(&self.title, ""))
            .child(body)
            .child(spacer())
            .child(buttons.child(cancel).child(next))
    }
}

impl g1::ui::View for View {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.opened.get_or_insert_with(Instant::now);
        tess_ui::use_theme(cx, self.look.theme());
        self.poll(cx);
        let root = ornate(|| self.draw(cx));
        if self.answer.is_some() {
            cx.close();
        }
        column().full_size().padding(8.0).child(root)
    }
}

/// Shows the window and returns the answer, or `None` if the owner gave none. For polkit an answer
/// is one that it took.
pub(crate) fn show(mut view: View, simulate: bool) -> Result<Option<String>, String> {
    tess_ui::i18n::init();
    view.look = Appearance::load();
    let layer = LayerOptions {
        layer: Layer::Overlay,
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::Exclusive,
        namespace: "tess-auth".into(),
        ..LayerOptions::default()
    };
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Password"),
            size: SIZE,
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-auth".into(),
                layer: (!simulate).then_some(layer),
                ..LinuxOptions::default()
            },
            ..WindowOptions::default()
        },
        ..AppOptions::default()
    };
    g1::ui::run(&mut view, options).map_err(|e| format!("can't show the window: {e}"))?;
    Ok(view.answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    fn frame(ui: &mut Ui, view: &mut View) {
        let size = Size::new(SIZE.0 as f32, SIZE.1 as f32);
        ui.frame(view, size, 1.0, 1.0 / 60.0);
    }

    fn enter(ui: &mut Ui, view: &mut View) {
        frame(ui, view);
        let key = Key::Enter;
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
        frame(ui, view);
        ui.push_event(InputEvent::KeyUp(key));
        frame(ui, view);
    }

    #[test]
    fn enter_hands_over_what_was_typed_for_this_window() {
        let mut ui = Ui::new(Theme::dark());
        let mut view = View::sample();
        view.field.set_text("ls");
        enter(&mut ui, &mut view);
        assert_eq!((view.answer.as_deref(), &*view.field.text), (None, ""));
        view.opened = Some(Instant::now() - SETTLE);
        view.field.set_text(" pass word ");
        enter(&mut ui, &mut view);
        assert_eq!(view.answer.as_deref(), Some(" pass word "));
    }

    #[test]
    fn a_question_is_not_answered_by_a_key_meant_for_another_window() {
        let mut ui = Ui::new(Theme::dark());
        let mut view = View {
            kind: Kind::Confirm,
            ..View::sample()
        };
        enter(&mut ui, &mut view);
        assert_eq!(view.answer, None);
        view.opened = Some(Instant::now() - SETTLE);
        enter(&mut ui, &mut view);
        assert_eq!(view.answer.as_deref(), Some("yes"));
    }

    #[test]
    fn draws_every_kind_in_every_theme() {
        for preset in ThemePreset::ALL {
            for kind in [Kind::Secret, Kind::Text, Kind::Confirm] {
                let mut view = View {
                    kind,
                    error: "That password is wrong.".into(),
                    detail: "x\n".repeat(400),
                    ..View::sample()
                };
                view.look.preset = preset;
                frame(&mut Ui::new(Theme::dark()), &mut view);
            }
        }
        assert_eq!(shortened("a\nb"), "a b");
        assert_eq!(shortened(&"é".repeat(400)).chars().count(), DETAIL + 1);
    }
}
