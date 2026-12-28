//! The login screen's one panel.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use g1::ui::{
    Align, AppOptions, Cx, Element, Justify, TextField, Theme, View, WindowOptions, column, row,
    run as run_window,
};
use g1::uic::{
    Tone, btn_primary, callout, card, card_header, field, ornate, select, text_field,
    theme_backdrop, tr,
};
use tess_ui::Appearance;

use crate::accounts::{self, Session};
use crate::greetd::log_in;

struct Greeter {
    look: Appearance,
    simulate: bool,
    users: Vec<String>,
    user: usize,
    /// Typed in when the system lists nobody.
    typed_user: TextField,
    sessions: Vec<Session>,
    session: usize,
    user_open: bool,
    session_open: bool,
    password: TextField,
    attempt: Option<Receiver<Result<(), String>>>,
    error: String,
    /// The name of the desktop that failed, if one did.
    failed: String,
    focused: bool,
}

/// Shows the login screen until somebody is logged in.
pub(crate) fn run(simulate: bool) -> Result<(), String> {
    tess_ui::i18n::init();
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mut greeter = Greeter::new(
        Appearance::load(),
        simulate,
        accounts::users(&users),
        accounts::sessions(),
    );
    let (user, session) = accounts::last();
    greeter.choose(&user, &session);
    greeter.avoid(crate::session::failed(accounts::LAST.as_ref()).as_deref());
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("TessOS Login"),
            size: (900, 640),
            ..WindowOptions::default()
        },
        theme: Theme::dark(),
        ..AppOptions::default()
    };
    run_window(&mut greeter, options).map_err(|e| format!("can't show the login screen: {e}"))
}

impl Greeter {
    fn new(
        look: Appearance,
        simulate: bool,
        users: Vec<String>,
        sessions: Vec<Session>,
    ) -> Greeter {
        Greeter {
            look,
            simulate,
            users,
            user: 0,
            typed_user: TextField::default(),
            sessions,
            session: 0,
            user_open: false,
            session_open: false,
            password: TextField::default().with_secret(),
            attempt: None,
            error: String::new(),
            failed: String::new(),
            focused: false,
        }
    }

    /// Selects the user and session of an earlier login, where they still exist.
    fn choose(&mut self, user: &str, session: &str) {
        self.user = self.users.iter().position(|u| u == user).unwrap_or(0);
        self.session = self
            .sessions
            .iter()
            .position(|s| s.id == session)
            // Without a last login, the desktop TessOS installs.
            .or_else(|| self.sessions.iter().position(|s| s.id == "hyprland"))
            .unwrap_or(0);
    }

    /// Chooses Hyprland after another session failed.
    fn avoid(&mut self, failed: Option<&str>) {
        let Some(failed) = failed else {
            return;
        };
        let name = self.sessions.iter().find(|s| s.id == failed);
        self.failed = name.map_or(failed, |s| s.name.as_str()).into();
        let user = self.users.get(self.user).cloned().unwrap_or_default();
        self.choose(&user, crate::session::HYPRLAND);
    }

    fn submit(&mut self) {
        if self.attempt.is_some() || self.password.text.is_empty() {
            return;
        }
        let (send, result) = channel();
        let user = self.users.get(self.user).unwrap_or(&self.typed_user.text);
        let (user, password) = (user.clone(), self.password.text.clone());
        let Some(session) = self.sessions.get(self.session).cloned() else {
            return;
        };
        let simulate = self.simulate;
        std::thread::spawn(move || {
            let logged_in = if simulate {
                (password != "wrong")
                    .then_some(())
                    .ok_or_else(|| tr!("Wrong user name or password."))
            } else {
                std::env::var_os("GREETD_SOCK")
                    .ok_or_else(|| tr!("greetd did not start this login screen"))
                    .and_then(|path| UnixStream::connect(path).map_err(|e| e.to_string()))
                    .and_then(|mut socket| log_in(&mut socket, &user, &password, &session))
                    .inspect(|()| accounts::remember(&user, &session.id))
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
                self.password.set_text("");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.attempt = None;
                self.error = tr!("the login stopped unexpectedly");
            }
            Some(Err(TryRecvError::Empty)) => cx.request_redraw_after(Duration::from_millis(50)),
            None => {}
        }
    }

    fn panel(&mut self) -> Element {
        self.typed_user.placeholder = tr!("User name");
        self.password.placeholder = tr!("Password");
        let (user, typed) = if self.users.is_empty() {
            let user = text_field(&mut self.typed_user);
            let typed = user.submitted();
            (user, typed)
        } else {
            let names: Vec<&str> = self.users.iter().map(String::as_str).collect();
            let list = select("user", &names, &mut self.user, &mut self.user_open);
            (list, false)
        };
        let names: Vec<&str> = self.sessions.iter().map(|s| s.name.as_str()).collect();
        let session = select("session", &names, &mut self.session, &mut self.session_open);
        let password = text_field(&mut self.password);
        let submitted = typed || password.submitted();
        let busy = self.attempt.is_some();
        let enter_label = if busy {
            tr!("Logging in…")
        } else {
            tr!("Log in")
        };
        let enter = btn_primary(&enter_label).disabled(busy);
        if enter.clicked() || submitted {
            self.submit();
        }
        let mut panel = card()
            .width(380.0)
            .gap(14.0)
            .child(card_header("TessOS", ""))
            .child(field(&tr!("User"), "", user))
            .child(field(&tr!("Password"), "", password))
            .child(field(&tr!("Session"), "", session));
        if !self.failed.is_empty() && self.error.is_empty() {
            let notice = tr!(
                "{desktop} stopped with an error. Hyprland is chosen now.",
                desktop = self.failed
            );
            panel = panel.child(callout(&tr!("Another desktop"), &notice, Tone::Accent));
        }
        if !self.error.is_empty() {
            panel = panel.child(callout(&tr!("Login failed"), &self.error, Tone::Danger));
        }
        panel.child(row().justify(Justify::End).child(enter))
    }
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        self.poll(cx);
        // The password is what is typed here, so it has the keyboard from the start.
        if !self.focused {
            self.focused = true;
            cx.focus(self.password.id());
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
            let session = Session {
                id: "hyprland".into(),
                name: "Hyprland".into(),
                command: "start-hyprland".into(),
                desktop: "Hyprland".into(),
            };
            let mut greeter = Greeter::new(look, true, vec!["alex".into()], vec![session]);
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
            assert_eq!(greeter.password.text, "");
        }
    }

    #[test]
    fn the_last_login_is_selected_and_hyprland_without_one() {
        let session = |id: &str| Session {
            id: id.into(),
            name: id.into(),
            command: id.into(),
            desktop: id.into(),
        };
        let users = vec!["alex".into(), "sam".into()];
        let sessions = vec![session("gnome"), session("hyprland")];
        let mut greeter = Greeter::new(Appearance::default(), true, users, sessions);
        greeter.choose("", "");
        assert_eq!((greeter.user, greeter.session), (0, 1));
        greeter.choose("sam", "gnome");
        assert_eq!((greeter.user, greeter.session), (1, 0));
        greeter.avoid(None);
        assert_eq!(greeter.session, 0);
        greeter.avoid(Some("gnome"));
        assert_eq!((greeter.user, greeter.session), (1, 1));
        assert!(greeter.failed == "gnome");
    }
}
