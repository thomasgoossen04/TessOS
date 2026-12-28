//! The login screen's one panel, and the buttons that shut down and restart.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use g1::ui::{
    Align, AppOptions, Cx, Element, Justify, TextField, Theme, View, WindowOptions, column, div,
    row, run as run_window,
};
use g1::uic::{
    Size, Tone, Variant, btn, btn_primary, callout, card, card_header, dialog_card, field,
    modal_backdrop, ornate, select, text_field, theme_backdrop, tr,
};
use tess_ui::Appearance;

use crate::accounts::{self, Session};
use crate::greetd::log_in;
use crate::power::Power;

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
    error_title: String,
    /// The name of the desktop that failed, if one did.
    failed: String,
    /// Set to give the password field the keyboard at the next frame.
    focus_password: bool,
    /// The user the password was typed for.
    typed_for: usize,
    /// Shutting down or restarting, waiting to be confirmed.
    confirm: Option<Power>,
    /// Set to give the dialog's Cancel the keyboard, so that Enter does not confirm.
    focus_cancel: bool,
    power: Option<(Power, Receiver<Result<(), String>>)>,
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
            error_title: String::new(),
            failed: String::new(),
            // The password is what is typed here, so it has the keyboard from the start.
            focus_password: true,
            typed_for: 0,
            confirm: None,
            focus_cancel: false,
            power: None,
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
        self.typed_for = self.user;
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

    fn show_error(&mut self, title: String, error: String) {
        self.error_title = title;
        self.error = error;
    }

    fn submit(&mut self, cx: &mut Cx) {
        if self.attempt.is_some() {
            return;
        }
        let user = self.users.get(self.user).unwrap_or(&self.typed_user.text);
        let (user, password) = (user.clone(), self.password.text.clone());
        let title = tr!("Can't log in");
        if user.trim().is_empty() {
            cx.focus(self.typed_user.id());
            self.show_error(title, tr!("Type your user name."));
            return;
        }
        if password.is_empty() {
            self.focus_password = true;
            cx.request_redraw();
            self.show_error(title, tr!("Type your password."));
            return;
        }
        let Some(session) = self.sessions.get(self.session).cloned() else {
            self.show_error(title, tr!("No desktop is installed."));
            return;
        };
        let (send, result) = channel();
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

    fn confirmed(&mut self, power: Power, cx: &Cx) {
        self.error.clear();
        if self.simulate {
            return;
        }
        let (send, result) = channel();
        let waker = cx.waker();
        std::thread::spawn(move || {
            drop(send.send(power.run()));
            waker.wake();
        });
        self.power = Some((power, result));
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some((power, result)) = &self.power
            && let Ok(done) = result.try_recv()
        {
            let power = *power;
            self.power = None;
            if let Err(error) = done {
                self.show_error(power.refused(), error);
            }
        }
        match self.attempt.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(()))) => cx.close(),
            Some(Ok(Err(e))) => {
                self.attempt = None;
                self.show_error(tr!("Login failed"), e);
                self.password.set_text("");
                self.focus_password = true;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.attempt = None;
                self.show_error(tr!("Login failed"), tr!("the login stopped unexpectedly"));
                self.focus_password = true;
            }
            Some(Err(TryRecvError::Empty)) => cx.request_redraw_after(Duration::from_millis(50)),
            None => {}
        }
    }

    fn panel(&mut self, cx: &mut Cx) -> Element {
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
        // Behind the dialog, Enter is not the panel's.
        let submitted = self.confirm.is_none() && (typed || password.submitted());
        let busy = self.attempt.is_some();
        let enter_label = if busy {
            tr!("Logging in…")
        } else {
            tr!("Log in")
        };
        let enter = btn_primary(&enter_label).disabled(busy);
        if enter.clicked() || submitted {
            self.submit(cx);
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
            panel = panel.child(callout(&self.error_title, &self.error, Tone::Danger));
        }
        panel.child(row().justify(Justify::End).child(enter))
    }

    /// Small, and away from Log in.
    fn power_buttons(&mut self) -> Element {
        let mut buttons = row().padding(16.0).gap(8.0).justify(Justify::End);
        for (id, power) in [
            ("greeter-shut-down", Power::ShutDown),
            ("greeter-restart", Power::Restart),
        ] {
            let button = btn(&power.label(), Variant::Outline, Size::Sm).id(id);
            if button.clicked() {
                self.confirm = Some(power);
                self.focus_cancel = true;
            }
            buttons = buttons.child(button);
        }
        buttons
    }

    fn dialog(&mut self, cx: &mut Cx) -> Option<Element> {
        let power = self.confirm?;
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("greeter-cancel");
        let confirm = btn(&power.label(), Variant::Danger, Size::Md).id("greeter-confirm");
        if self.focus_cancel {
            self.focus_cancel = false;
            cx.focus("greeter-cancel");
            cx.request_redraw();
        }
        let mut open = !cancel.clicked();
        let confirmed = confirm.clicked();
        let card = dialog_card(
            &power.question(),
            &tr!("What is running now ends."),
            div(),
            row().gap(8.0).child(cancel).child(confirm),
        );
        let dialog = modal_backdrop(card, &mut open);
        if confirmed || !open {
            self.confirm = None;
            self.focus_password = true;
            cx.request_redraw();
            if confirmed {
                self.confirmed(power, cx);
            }
            return None;
        }
        Some(div().absolute(0.0, 0.0).full_size().child(dialog))
    }
}

impl View for Greeter {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        self.poll(cx);
        if self.user != self.typed_for {
            self.typed_for = self.user;
            self.password.set_text("");
            self.error.clear();
            self.focus_password = true;
        }
        if self.focus_password {
            self.focus_password = false;
            cx.focus(self.password.id());
            cx.request_redraw();
        }
        let chosen = self.user;
        let root = ornate(|| {
            let mut root = column().full_size().background(theme.palette.canvas);
            if let Some(backdrop) = theme_backdrop(&theme) {
                root = root.child(backdrop);
            }
            let panel = column()
                .full_width()
                .grow(1.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(self.panel(cx));
            root.child(panel)
                .child(self.power_buttons())
                .children(self.dialog(cx))
        });
        // Picked in the list just now: the next frame clears and focuses.
        if self.user != chosen {
            cx.request_redraw();
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use g1::ui::{InputEvent, Key, MouseButton, Point, Size, Ui};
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

    fn greeter(users: &[&str]) -> Greeter {
        let session = Session {
            id: "hyprland".into(),
            name: "Hyprland".into(),
            command: "start-hyprland".into(),
            desktop: "Hyprland".into(),
        };
        let users = users.iter().map(|user| (*user).into()).collect();
        Greeter::new(Appearance::default(), true, users, vec![session])
    }

    fn click(ui: &mut Ui, greeter: &mut Greeter, id: &str) {
        struct Probe<'a>(&'a mut Greeter, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let root = self.0.render(cx);
                self.1 = cx.zoom();
                root
            }
        }
        let mut probe = Probe(greeter, 1.0);
        ui.frame(&mut probe, Size::new(1280.0, 800.0), 1.0, 1.0 / 60.0);
        let zoom = probe.1;
        frames(ui, greeter, 2);
        let rect = ui.rect_of(id).expect("drawn");
        let point = Point::new(
            (rect.x + rect.width / 2.0) * zoom,
            (rect.y + rect.height / 2.0) * zoom,
        );
        ui.push_event(InputEvent::MouseMoved(point));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        frames(ui, greeter, 2);
    }

    fn enter(ui: &mut Ui, greeter: &mut Greeter) {
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        frames(ui, greeter, 2);
    }

    fn typed(ui: &mut Ui, greeter: &mut Greeter, text: &str) {
        ui.push_event(InputEvent::Text(text.into()));
        frames(ui, greeter, 1);
    }

    #[test]
    fn a_missing_password_or_user_name_is_named() {
        let mut ui = Ui::new(Theme::dark());
        let mut screen = greeter(&["alex"]);
        frames(&mut ui, &mut screen, 3);
        enter(&mut ui, &mut screen);
        assert_eq!(screen.error, "Type your password.");
        assert!(screen.attempt.is_none());

        let mut ui = Ui::new(Theme::dark());
        let mut screen = greeter(&[]);
        frames(&mut ui, &mut screen, 3);
        typed(&mut ui, &mut screen, "secret");
        enter(&mut ui, &mut screen);
        assert_eq!(screen.error, "Type your user name.");
        // The keyboard went to the field that is missing.
        typed(&mut ui, &mut screen, "sam");
        assert_eq!(screen.typed_user.text, "sam");
    }

    #[test]
    fn the_password_field_takes_the_keyboard_after_another_user_and_a_wrong_password() {
        let mut ui = Ui::new(Theme::dark());
        let mut screen = greeter(&["alex", "sam"]);
        frames(&mut ui, &mut screen, 3);
        typed(&mut ui, &mut screen, "for alex");
        click(&mut ui, &mut screen, "greeter-restart");
        click(&mut ui, &mut screen, "greeter-cancel");
        screen.user = 1;
        frames(&mut ui, &mut screen, 2);
        assert_eq!(screen.password.text, "");
        typed(&mut ui, &mut screen, "wrong");
        assert_eq!(screen.password.text, "wrong");
        click(&mut ui, &mut screen, "greeter-restart");
        click(&mut ui, &mut screen, "greeter-cancel");
        enter(&mut ui, &mut screen);
        for _ in 0..500 {
            frames(&mut ui, &mut screen, 1);
            if !screen.error.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        frames(&mut ui, &mut screen, 2);
        typed(&mut ui, &mut screen, "again");
        assert_eq!(screen.password.text, "again");
    }

    #[test]
    fn the_power_buttons_stay_on_a_small_screen_in_every_theme() {
        // In logical pixels: 1024 by 768.
        let size = Size::new(1024.0, 768.0);
        for preset in ThemePreset::ALL {
            let mut screen = greeter(&["alex"]);
            screen.look.preset = preset;
            screen.show_error("Login failed".into(), "Wrong user name or password.".into());
            let mut ui = Ui::new(Theme::dark());
            for _ in 0..3 {
                ui.frame(&mut screen, size, 1.0, 1.0 / 60.0);
            }
            let button = ui.rect_of("greeter-restart").expect("drawn");
            assert!(
                button.y + button.height <= size.height,
                "{preset:?}: {button:?}"
            );
        }
    }

    #[test]
    fn shutting_down_and_restarting_ask_first() {
        let mut ui = Ui::new(Theme::dark());
        let mut screen = greeter(&["alex"]);
        frames(&mut ui, &mut screen, 3);
        for (button, power) in [
            ("greeter-shut-down", Power::ShutDown),
            ("greeter-restart", Power::Restart),
        ] {
            typed(&mut ui, &mut screen, "x");
            click(&mut ui, &mut screen, button);
            assert_eq!(screen.confirm, Some(power));
            // Enter lands on Cancel, neither confirming nor logging in.
            enter(&mut ui, &mut screen);
            assert_eq!(screen.confirm, None);
            assert!(screen.attempt.is_none() && screen.power.is_none());
            click(&mut ui, &mut screen, button);
            click(&mut ui, &mut screen, "greeter-confirm");
            assert_eq!(screen.confirm, None);
            assert!(screen.power.is_none(), "simulation does nothing");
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
