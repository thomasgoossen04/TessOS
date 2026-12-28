//! The administrator password dialog. It checks the password off the UI thread and stays open
//! until the password is right or the owner cancels. Before a removal it lists what goes.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use g1::ui::{Cx, Element, ElementId, TextField, column, label, row, scroll_y};
use g1::uic::{
    Size, Variant, btn, current_theme, dialog_card, modal_backdrop, text_field, tr, trn,
};
use tess_store::pacman;

/// What became of the dialog.
pub(crate) enum Answer {
    Open(Box<Element>),
    Cancelled,
    /// The password, checked.
    Confirmed(String),
}

/// What a removal takes with it.
enum Removal {
    Unread(String),
    Reading(Receiver<Result<Vec<String>, String>>),
    Read(Result<Vec<String>, String>),
}

pub(crate) struct Auth {
    /// For a removal.
    removal: Option<Removal>,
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
    /// `removes` is the package, when the action removes one.
    pub(crate) fn new(removes: Option<String>) -> Auth {
        Auth {
            removal: removes.map(Removal::Unread),
            secret: TextField::default().with_secret(),
            shown: false,
            open: true,
            checking: None,
            error: None,
            focus: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn read(&self) -> bool {
        matches!(self.removal, None | Some(Removal::Read(_)))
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
        self.read_removal(cx, simulate);
        // `pacman` refuses some removals, which then need no password.
        let refused = matches!(&self.removal, Some(Removal::Read(Err(_))));
        let ready = matches!(&self.removal, None | Some(Removal::Read(Ok(_))));
        if self.focus && !refused {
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
        let cancel_label = if refused { tr!("Close") } else { tr!("Cancel") };
        let cancel = btn(&cancel_label, Variant::Outline, Size::Md).id("store-auth-cancel");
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
            .disabled(checking || !ready);
        let mut body = column().gap(8.0).children(self.removal_list());
        let mut submit = false;
        if !refused {
            self.secret.secret = !self.shown;
            self.secret.placeholder = tr!("Account password");
            let input = text_field(&mut self.secret).grow(1.0);
            submit = ready && (confirm.clicked() || input.submitted());
            body = body.child(row().gap(8.0).align_center().child(input).child(toggle));
        }
        if let Some(error) = &self.error {
            body = body.child(
                label(error.clone())
                    .text_size(12.0)
                    .text_color(current_theme().palette.danger),
            );
        }
        let mut buttons = row().gap(8.0).child(cancel);
        if !refused {
            buttons = buttons.child(confirm);
        }
        let card = dialog_card(&tr!("Administrator password"), what, body, buttons)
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

    /// Asks `pacman` what goes, off the UI thread.
    fn read_removal(&mut self, cx: &Cx, simulate: bool) {
        match &self.removal {
            Some(Removal::Unread(pkg)) => {
                let (pkg, waker) = (pkg.clone(), cx.waker());
                let (send, result) = channel();
                std::thread::spawn(move || {
                    let goes = if simulate {
                        pacman::simulated_removal(&pkg)
                    } else {
                        pacman::removal(&pkg)
                    };
                    drop(send.send(goes));
                    waker.wake();
                });
                self.removal = Some(Removal::Reading(result));
            }
            Some(Removal::Reading(result)) => match result.try_recv() {
                Ok(goes) => self.removal = Some(Removal::Read(goes)),
                Err(TryRecvError::Disconnected) => {
                    let error = tr!("The packages could not be read.");
                    self.removal = Some(Removal::Read(Err(error)));
                }
                Err(TryRecvError::Empty) => {}
            },
            Some(Removal::Read(_)) | None => {}
        }
    }

    fn removal_list(&self) -> Option<Element> {
        let p = &current_theme().palette;
        let text = |text: String| label(text).text_size(12.0).text_color(p.text);
        Some(match self.removal.as_ref()? {
            Removal::Unread(_) | Removal::Reading(_) => {
                text(tr!("Reading what goes with it…")).text_color(p.muted)
            }
            Removal::Read(Err(error)) => scroll_y("store-removal-refused")
                .max_height(160.0)
                .child(text(error.clone()).text_color(p.danger)),
            Removal::Read(Ok(packages)) => {
                let mut list = scroll_y("store-removal-list").max_height(160.0).gap(2.0);
                for name in packages {
                    list = list.child(text(name.clone()).shrink(0.0));
                }
                let count = trn!(
                    packages.len() as u64,
                    "{n} package will be removed:",
                    "{n} packages will be removed:"
                );
                column().gap(6.0).child(text(count).medium()).child(list)
            }
        })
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
