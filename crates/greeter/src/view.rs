//! The login screen's one panel.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use g1::ui::{
    Align, AppOptions, Cx, Element, Justify, TextField, Theme, View, WindowOptions, column, row,
    run as run_window,
};
use g1::uic::{
    Tone, apply_theme, btn_primary, callout, card, card_header, field, ornate, text_field,
    theme_backdrop,
};
use tess_ui::{Appearance, Secret};

use crate::greetd::log_in;

struct Greeter {
    look: Appearance,
    simulate: bool,
    user: TextField,
    password: Secret,
    attempt: Option<Receiver<Result<(), String>>>,
    error: String,
    focused: bool,
}

/// Shows the login screen until somebody is logged in.
pub(crate) fn run(simulate: bool) -> Result<(), String> {
    tess_ui::avoid_broken_vulkan()?;
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mut greeter = Greeter::new(Appearance::load(), simulate, first_user(&users));
    let options = AppOptions {
        window: WindowOptions {
            title: "TessOS Login".into(),
            size: (900, 640),
            ..WindowOptions::default()
        },
        theme: Theme::dark(),
        ..AppOptions::default()
    };
    run_window(&mut greeter, options).map_err(|e| format!("can't show the login screen: {e}"))
}

/// The first person in a password file: the owner.
fn first_user(passwd: &str) -> String {
    passwd
        .lines()
        .find_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let id: u32 = fields.nth(1)?.parse().ok()?;
            let shell = fields.nth(3)?;
            ((1000..60000).contains(&id) && !shell.ends_with("nologin")).then(|| name.into())
        })
        .unwrap_or_default()
}

impl Greeter {
    fn new(look: Appearance, simulate: bool, user: String) -> Greeter {
        Greeter {
            look,
            simulate,
            user: TextField::new(user),
            password: Secret::new("Password"),
            attempt: None,
            error: String::new(),
            focused: false,
        }
    }

    fn submit(&mut self) {
        if self.attempt.is_some() || self.password.value().is_empty() {
            return;
        }
        let (send, result) = channel();
        let (user, password) = (self.user.text.clone(), self.password.value().to_string());
        let simulate = self.simulate;
        std::thread::spawn(move || {
            let logged_in = if simulate {
                (password != "wrong")
                    .then_some(())
                    .ok_or_else(|| "Wrong user name or password.".to_string())
            } else {
                std::env::var_os("GREETD_SOCK")
                    .ok_or_else(|| "greetd did not start this login screen".to_string())
                    .and_then(|path| UnixStream::connect(path).map_err(|e| e.to_string()))
                    .and_then(|mut socket| log_in(&mut socket, &user, &password))
            };
            drop(send.send(logged_in));
        });
        self.attempt = Some(result);
        self.error.clear();
    }

    fn poll(&mut self, cx: &mut Cx) {
        match self.attempt.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(()))) => cx.close(),
            Some(Ok(Err(e))) => {
                self.attempt = None;
                self.error = e;
                self.password.set("");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.attempt = None;
                self.error = "the login stopped unexpectedly".into();
            }
            Some(Err(TryRecvError::Empty)) => cx.request_redraw_after(Duration::from_millis(50)),
            None => {}
        }
    }

    fn panel(&mut self) -> Element {
        let user = text_field(&mut self.user);
        let password = self.password.input(false);
        let submitted = user.submitted() || password.submitted();
        let busy = self.attempt.is_some();
        let enter = btn_primary(if busy { "Logging in…" } else { "Log in" }).disabled(busy);
        if enter.clicked() || submitted {
            self.submit();
        }
        let mut panel = card()
            .width(380.0)
            .gap(14.0)
            .child(card_header("TessOS", ""))
            .child(field("User name", "", user))
            .child(field("Password", "", password));
        if !self.error.is_empty() {
            panel = panel.child(callout("Login failed", &self.error, Tone::Danger));
        }
        panel.child(row().justify(Justify::End).child(enter))
    }
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        // Setting a theme asks for another frame, so it is only set when it differs.
        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        self.poll(cx);
        // The password is what is typed here, so it has the keyboard from the start.
        if !self.focused {
            self.focused = true;
            cx.focus(self.password.field().id());
            cx.request_redraw();
        }
        ornate(|| {
            let mut root = column().full_size().background(theme.palette.canvas);
            if let Some(backdrop) = theme_backdrop(&theme) {
                root = root.child(backdrop);
            }
            root.child(
                column()
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(self.panel()),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use g1::ui::{InputEvent, Key, Size, Ui};
    use g1::uic::ThemePreset;

    use super::*;

    fn frames(ui: &mut Ui, greeter: &mut Greeter, count: usize) {
        for _ in 0..count {
            ui.frame(greeter, Size::new(1280.0, 800.0), 1.0, 1.0 / 60.0);
        }
    }

    #[test]
    fn typing_and_enter_log_in_from_the_start_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Appearance::default()
            };
            let mut greeter = Greeter::new(look, true, "alex".into());
            let mut ui = Ui::new(Theme::dark());
            frames(&mut ui, &mut greeter, 3);
            ui.push_event(InputEvent::Text("wrong".into()));
            ui.push_event(InputEvent::KeyDown {
                key: Key::Enter,
                repeat: false,
            });
            for _ in 0..500 {
                frames(&mut ui, &mut greeter, 1);
                if !greeter.error.is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(greeter.error.starts_with("Wrong"), "{preset:?}");
            assert_eq!(greeter.password.value(), "");
        }
    }

    #[test]
    fn the_owner_is_the_first_person_who_can_log_in() {
        let passwd = "root:x:0:0::/root:/bin/bash\n\
                      greeter:x:967:967::/:/bin/bash\n\
                      alex:x:1000:1000::/home/alex:/bin/bash\n";
        assert_eq!(first_user(passwd), "alex");
    }
}
