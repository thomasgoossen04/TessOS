//! The administrator password dialog. It checks the password off the UI thread and stays open
//! until the password is right or the owner cancels.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use g1::ui::{Cx, Element, ElementId, TextField, column, label, row};
use g1::uic::{Size, Variant, btn, current_theme, dialog_card, modal_backdrop, text_field, tr};
use tess_store::pacman;

/// What became of the dialog.
pub(crate) enum Answer {
    Open(Box<Element>),
    Cancelled,
    /// The password, checked.
    Confirmed(String),
}

pub(crate) struct Auth {
    secret: TextField,
    shown: bool,
    /// Cleared by Escape or a click beside the dialog.
    open: bool,
    /// The password being checked, with the result.
    checking: Option<Receiver<Result<String, String>>>,
    error: Option<String>,
    focus: bool,
}

impl Auth {
    pub(crate) fn new() -> Auth {
        Auth {
            secret: TextField::default().with_secret(),
            shown: false,
            open: true,
            checking: None,
            error: None,
            focus: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn failed(&self) -> bool {
        self.error.is_some() && self.checking.is_none()
    }

    /// The dialog for the action `what` describes. In simulation every password but `wrong` is
    /// right.
    pub(crate) fn render(&mut self, cx: &mut Cx, what: &str, simulate: bool) -> Answer {
        match self.checking.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(password))) => return Answer::Confirmed(password),
            Some(Ok(Err(error))) => self.refuse(error),
            Some(Err(TryRecvError::Disconnected)) => {
                self.refuse(tr!("The password could not be checked."));
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        if self.focus {
            self.focus = false;
            cx.focus(self.secret.id());
            cx.request_redraw();
        }
        let checking = self.checking.is_some();
        let toggle_label = if self.shown { tr!("Hide") } else { tr!("Show") };
        let toggle = btn(&toggle_label, Variant::Ghost, Size::Sm).id("store-auth-show");
        if toggle.clicked() {
            self.shown = !self.shown;
        }
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("store-auth-cancel");
        if cancel.clicked() {
            self.open = false;
        }
        let confirm_label = if checking {
            tr!("Checking…")
        } else {
            tr!("Authenticate")
        };
        let confirm = btn(&confirm_label, Variant::Primary, Size::Md)
            .id("store-auth-confirm")
            .disabled(checking);
        self.secret.secret = !self.shown;
        self.secret.placeholder = tr!("Account password");
        let input = text_field(&mut self.secret).grow(1.0);
        let submit = confirm.clicked() || input.submitted();
        let mut body = column()
            .gap(8.0)
            .child(row().gap(8.0).align_center().child(input).child(toggle));
        if let Some(error) = &self.error {
            body = body.child(
                label(error.clone())
                    .text_size(12.0)
                    .text_color(current_theme().palette.danger),
            );
        }
        let card = dialog_card(
            &tr!("Administrator password"),
            what,
            body,
            row().gap(8.0).child(cancel).child(confirm),
        )
        .id(ElementId::new("store-auth-dialog"));
        let dialog = modal_backdrop(card, &mut self.open);
        if !self.open {
            return Answer::Cancelled;
        }
        if submit && !checking {
            self.check(cx, simulate);
        }
        Answer::Open(Box::new(dialog))
    }

    fn check(&mut self, cx: &Cx, simulate: bool) {
        let password = self.secret.text.clone();
        if password.is_empty() {
            self.refuse(tr!("Enter your account password."));
            return;
        }
        self.error = None;
        let (send, result) = channel();
        let waker = cx.waker();
        std::thread::spawn(move || {
            let checked = match simulate {
                true if password == "wrong" => Err(tr!("That password is wrong.")),
                true => Ok(()),
                false => pacman::check_password(&password),
            };
            drop(send.send(checked.map(|()| password)));
            waker.wake();
        });
        self.checking = Some(result);
    }

    /// Empties the field for another try.
    fn refuse(&mut self, error: String) {
        self.checking = None;
        self.error = Some(error);
        self.secret.set_text("");
        self.focus = true;
    }
}
