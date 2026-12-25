//! The Accounts page: the picture and name of an account at the top, its password and what it may
//! do below, then the other accounts and adding one. Also the owner's card in the sidebar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::Receiver;

use g1::ui::{
    Align, Element, ElementId, Image, Justify, TextField, Visual, column, image, label, row,
};
use g1::uic::{
    Size, Tone, UiIcon, Variant, btn, callout, current_theme, heading, muted, settings_row,
    settings_section, switch_toggle, text_field, ui_icon, ui_icon_muted,
};
use tess_auth::Conf;
use tess_files::picker::{self, Filter, Request};

use crate::admin::{Admin, Outcome, Sudo};
use crate::people::{self, ADMINS, NewPerson, PERMISSIONS, People, Person};
use crate::view::switch;
use crate::work::{Job, Work};

type Picked = Result<Option<PathBuf>, String>;
type Pictures = Vec<(String, Image)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Panel {
    Closed,
    Password,
    Add,
    Delete,
}

pub(crate) struct AccountsPage {
    people: Option<People>,
    pictures: HashMap<String, Image>,
    load: Option<Receiver<(People, Pictures)>>,
    /// The login name of the account shown; the owner's own without one.
    shown: Option<String>,
    pub(crate) panel: Panel,
    /// The full name being changed, and whose it is.
    name: TextField,
    name_of: String,
    pub(crate) new_name: TextField,
    new_login: TextField,
    /// The login name last offered; another one is the owner's own.
    offered: String,
    new_admin: bool,
    current: TextField,
    password: TextField,
    again: TextField,
    delete_files: bool,
    picking: Option<Receiver<Picked>>,
    job: Option<Receiver<Outcome>>,
    /// The account to show once the job has succeeded.
    then: Option<String>,
    notice: Option<(Tone, String)>,
    asks: Option<Conf>,
}

fn secret(placeholder: &str) -> TextField {
    TextField::default()
        .with_placeholder(placeholder)
        .with_secret()
}

fn action(text: &str, id: &str, variant: Variant) -> Element {
    btn(text, variant, Size::Sm).id(id)
}

fn kind(person: &Person) -> &'static str {
    if person.is_admin() {
        "Administrator"
    } else {
        "Standard"
    }
}

/// A row that opens something.
fn opener(id: &str) -> Element {
    let theme = current_theme();
    row()
        .id(ElementId::new(id))
        .align_center()
        .rounded(theme.style.radius.min(10.0))
        .hover(Visual::background(theme.palette.field))
        .focusable()
}

impl AccountsPage {
    pub(crate) fn new() -> AccountsPage {
        AccountsPage {
            people: None,
            pictures: HashMap::new(),
            load: None,
            shown: None,
            panel: Panel::Closed,
            name: TextField::default().with_placeholder("Full name"),
            name_of: String::new(),
            new_name: TextField::default().with_placeholder("Full name"),
            new_login: TextField::default().with_placeholder("Login name"),
            offered: String::new(),
            new_admin: false,
            current: secret("Current password"),
            password: secret("New password"),
            again: secret("The same again"),
            delete_files: false,
            picking: None,
            job: None,
            then: None,
            notice: None,
            asks: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.people.get_or_insert_with(People::sample);
        } else {
            self.load = Some(work.spawn(|| {
                let people = People::load();
                let pictures = people::pictures(&people);
                (people, pictures)
            }));
        }
    }

    /// Goes to the owner's own account.
    pub(crate) fn open(&mut self) {
        self.show(None);
    }

    fn show(&mut self, login: Option<String>) {
        self.shown = login;
        self.set_panel(Panel::Closed);
        self.name_of.clear();
        self.notice = None;
    }

    fn set_panel(&mut self, panel: Panel) {
        self.panel = panel;
        // No password stays behind in a form that was left.
        for field in [
            &mut self.current,
            &mut self.password,
            &mut self.again,
            &mut self.new_name,
            &mut self.new_login,
        ] {
            field.set_text("");
        }
        self.offered.clear();
        self.new_admin = false;
        self.delete_files = false;
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some((people, pictures)) = self.load.poll() {
            self.people = Some(people);
            self.pictures = pictures.into_iter().collect();
        }
        if self.job.is_some() {
            let outcome = self.job.poll();
            if self.job.is_none() {
                let then = self.then.take();
                if let Some(outcome) = outcome {
                    if outcome.is_ok() {
                        self.show(then.or_else(|| self.shown.clone()));
                    }
                    self.notice = Some(match outcome {
                        Ok(text) => (Tone::Success, text),
                        Err(e) => (Tone::Danger, e),
                    });
                }
                self.refresh(work);
            }
        }
    }

    fn ask(
        &mut self,
        admin: &mut Admin,
        what: String,
        job: impl FnOnce(&Sudo) -> Outcome + Send + 'static,
    ) {
        self.notice = None;
        self.then = None;
        self.job = Some(admin.ask(what, job));
    }

    fn avatar(&self, person: &Person, size: f32) -> Element {
        let theme = current_theme();
        let round = if theme.style.radius == 0.0 {
            0.0
        } else {
            size / 2.0
        };
        let content = match self.pictures.get(&person.login) {
            Some(picture) => image(picture).size(size, size),
            None => row()
                .size(size, size)
                .align_center()
                .justify(Justify::Center)
                .background(theme.palette.accent.with_alpha(0.18))
                .child(
                    label(person.initials())
                        .text_size(size * 0.38)
                        .text_color(theme.palette.text)
                        .medium()
                        .nowrap(),
                ),
        };
        content.rounded(round).shrink(0.0)
    }

    /// The owner's picture and name, which open the page from the sidebar.
    pub(crate) fn card(&self, active: bool) -> Element {
        let theme = current_theme();
        let mut card = opener("accounts").gap(10.0).padding(8.0);
        if active {
            card = card.background(theme.palette.accent.with_alpha(0.14));
        }
        let me = self.people.as_ref().and_then(|p| p.find(&p.me));
        let (picture, title) = match me {
            Some(me) => (self.avatar(me, 40.0), me.title()),
            None => (ui_icon(UiIcon::User, 40.0), "Accounts"),
        };
        card.child(picture).child(
            column()
                .grow(1.0)
                .gap(1.0)
                .child(label(title).text_size(14.0).medium().truncate())
                .child(
                    label("Your account and others")
                        .text_size(11.0)
                        .text_color(theme.palette.muted)
                        .truncate(),
                ),
        )
    }

    pub(crate) fn render(&mut self, work: &Work, admin: &mut Admin) -> Element {
        let mut page = column().gap(24.0);
        let Some(people) = self.people.clone() else {
            return page.child(muted("Reading the accounts…"));
        };
        let shown = self.shown.clone().unwrap_or_else(|| people.me.clone());
        let Some(person) = people.find(&shown).or(people.list.first()).cloned() else {
            return page.child(muted("No accounts were found."));
        };
        let may = people.find(&people.me).is_some_and(Person::is_admin);
        let busy = self.job.is_some();
        self.take_picture(&person, admin);

        if person.login != people.me {
            let back = action("Back to your account", "account-back", Variant::Ghost);
            if back.clicked() && !busy {
                self.show(None);
            }
            page = page.child(row().child(back));
        }
        page = page.child(self.top(&person, may && !busy, work, admin));
        if let Some((tone, text)) = &self.notice {
            page = page.child(callout("Accounts", text, *tone));
        }
        if busy && !admin.asking() {
            page = page.child(muted("Changing the accounts…"));
        }
        if !may {
            page = page.child(callout(
                "This is a standard account",
                "You can change your own password. An administrator changes the rest.",
                Tone::Neutral,
            ));
        }
        page = page.child(self.about(&person, &people, may, work, admin));
        if may {
            page = page.child(self.permissions(&person, &people, admin));
        }
        if person.login == people.me {
            page = page.child(self.password_window(work));
        }
        if may && person.login != people.me {
            page = page.child(self.deleting(&person, &people, admin));
        }
        page.child(self.others(&person, &people, may, admin))
    }

    /// Which programs of the owner ask for passwords in the window of `tess-auth`.
    fn password_window(&mut self, work: &Work) -> Element {
        let conf = self.asks.get_or_insert_with(|| {
            let home = work.home.as_deref();
            home.map(Conf::load).unwrap_or_default()
        });
        let before = *conf;
        let sudo = switch_toggle("sudo in the terminal", &mut conf.sudo);
        let ssh = switch_toggle("SSH and Git", &mut conf.ssh);
        let conf = *conf;
        if conf != before
            && let Some(home) = &work.home
        {
            match conf.save(home) {
                Err(error) => self.notice = Some((Tone::Danger, error)),
                // Hyprland tells the programs it starts from then on.
                Ok(()) if conf.ssh != before.ssh => drop(work.spawn(|| {
                    drop(Command::new("hyprctl").arg("reload").output());
                })),
                Ok(()) => {}
            }
        }
        settings_section(
            "Password window",
            "Apps that need an administrator ask for your password in a window of the desktop. Other programs can use it too.",
            vec![
                settings_row("", "Instead of asking in the terminal.", sudo),
                settings_row(
                    "",
                    "For keys and servers with a password, in programs opened from now on.",
                    ssh,
                ),
            ],
        )
    }

    /// The large picture with the name under it.
    fn top(&mut self, person: &Person, may: bool, work: &Work, admin: &mut Admin) -> Element {
        let mut buttons = row().gap(8.0);
        if may {
            let choose = action("Choose picture…", "account-picture", Variant::Secondary);
            if choose.clicked() && self.picking.is_none() && !work.simulated() {
                self.notice = None;
                self.picking = Some(work.spawn(|| {
                    picker::pick_file(&Request {
                        title: "Choose a picture".into(),
                        accept: "Choose".into(),
                        filters: vec![Filter {
                            name: "Pictures".into(),
                            globs: people::FORMATS
                                .iter()
                                .map(|(ending, _)| format!("*.{ending}"))
                                .collect(),
                            mimes: Vec::new(),
                        }],
                        ..Request::default()
                    })
                }));
            }
            buttons = buttons.child(choose);
            if self.pictures.contains_key(&person.login) {
                let remove = action("Remove", "account-no-picture", Variant::Ghost);
                if remove.clicked() {
                    let person = person.clone();
                    let what = format!("Remove the picture of {}.", person.title());
                    self.ask(admin, what, move |sudo| {
                        people::remove_picture(sudo, &person)
                    });
                }
                buttons = buttons.child(remove);
            }
        }
        column()
            .full_width()
            .align(Align::Center)
            .gap(10.0)
            .child(self.avatar(person, 112.0).id("account-avatar"))
            .child(heading(person.title(), 1))
            .child(muted(&format!("{} · {}", person.login, kind(person))))
            .child(buttons)
    }

    /// Asks to use a picture that was just picked.
    fn take_picture(&mut self, person: &Person, admin: &mut Admin) {
        match self.picking.poll() {
            Some(Ok(Some(file))) if self.job.is_none() => {
                let person = person.clone();
                let what = format!("Give {} a new picture.", person.title());
                self.ask(admin, what, move |sudo| {
                    people::set_picture(sudo, &person, &file)
                });
            }
            Some(Err(e)) => self.notice = Some((Tone::Danger, e)),
            _ => {}
        }
    }

    fn about(
        &mut self,
        person: &Person,
        people: &People,
        may: bool,
        work: &Work,
        admin: &mut Admin,
    ) -> Element {
        let mine = person.login == people.me;
        let busy = self.job.is_some();
        let mut rows = Vec::new();
        if may {
            if self.name_of != person.login {
                self.name_of.clone_from(&person.login);
                self.name.set_text(&person.name);
            }
            let field = text_field(&mut self.name).width(220.0);
            let submitted = field.submitted();
            let mut control = row().gap(8.0).align_center().child(field);
            let name = self.name.text.trim().to_owned();
            let problem = people::bad_name(&name);
            if name != person.name {
                let save = action("Save", "account-name-save", Variant::Primary)
                    .disabled(busy || problem.is_some());
                if (save.clicked() || submitted) && !busy && problem.is_none() {
                    let person = person.clone();
                    let what = format!("Change the name of {} to “{name}”.", person.login);
                    self.ask(admin, what, move |sudo| {
                        people::set_name(sudo, &person, &name)
                    });
                }
                control = control.child(save);
            }
            rows.push(settings_row(
                "Full name",
                problem.unwrap_or("Shown in the start menu and here."),
                control,
            ));
        }
        rows.push(settings_row(
            "Login name",
            &format!("The files are in {}.", person.home),
            muted(&person.login),
        ));
        if mine || may {
            let open = self.panel == Panel::Password;
            let text = if open { "Cancel" } else { "Change…" };
            let change = action(text, "account-password", Variant::Secondary);
            if change.clicked() && !busy {
                self.set_panel(if open { Panel::Closed } else { Panel::Password });
            }
            rows.push(settings_row(
                "Password",
                "For logging in and unlocking. A disk passphrase stays as it is.",
                change,
            ));
            if open {
                rows.push(self.password(person, mine, work, admin));
            }
        }
        settings_section("Account", "", rows)
    }

    fn password(&mut self, person: &Person, mine: bool, work: &Work, admin: &mut Admin) -> Element {
        let mut form = column().gap(8.0).padding(16.0);
        if mine {
            form = form.child(text_field(&mut self.current).width(280.0));
        }
        let first = text_field(&mut self.password).width(280.0);
        let again = text_field(&mut self.again).width(280.0);
        let submitted = again.submitted();
        let password = self.password.text.clone();
        let problem = people::bad_password(&password, &self.again.text).or_else(|| {
            (mine && self.current.text.is_empty()).then_some("Enter your current password.")
        });
        let busy = self.job.is_some();
        let save = action("Change password", "account-password-save", Variant::Primary)
            .disabled(busy || problem.is_some());
        if (save.clicked() || submitted) && !busy && problem.is_none() {
            if mine {
                let current = self.current.text.clone();
                let simulated = work.simulated();
                self.notice = None;
                self.job = Some(work.spawn(move || {
                    if simulated {
                        Ok("Simulated: Change your password.".into())
                    } else {
                        people::change_own_password(&current, &password)
                    }
                }));
            } else {
                let login = person.login.clone();
                let what = format!("Change the password of {}.", person.title());
                self.ask(admin, what, move |sudo| {
                    people::set_password(sudo, &login, &password)
                });
            }
        }
        form = form.child(first).child(again);
        // Nothing is wrong with a form nobody has typed in.
        if let Some(problem) = problem.filter(|_| !self.again.text.is_empty()) {
            form = form.child(muted(problem));
        }
        form.child(row().child(save))
    }

    fn permissions(&mut self, person: &Person, people: &People, admin: &mut Admin) -> Element {
        let mine = person.login == people.me;
        let busy = self.job.is_some();
        let mut rows = Vec::new();
        if mine {
            // So there is always an administrator left.
            rows.push(settings_row(
                "Administrator",
                "Only another administrator can take this away from you.",
                muted("On"),
            ));
        } else {
            let was = person.is_admin();
            let mut on = was;
            let control = switch("account-admin", &mut on);
            if on != was && !busy {
                let what = if on {
                    format!(
                        "Make {} an administrator, who can change everything on this computer.",
                        person.title()
                    )
                } else {
                    format!("Make {} a standard account.", person.title())
                };
                let person = person.clone();
                self.ask(admin, what, move |sudo| {
                    people::set_group(sudo, &person, ADMINS, on)
                });
            }
            rows.push(settings_row(
                "Administrator",
                "Installs apps, changes the system and Wi-Fi, and manages accounts.",
                control,
            ));
        }
        let was = people.autologin.as_ref() == Some(&person.login);
        let mut on = was;
        let control = switch("account-autologin", &mut on);
        if on != was && !busy {
            let what = if on {
                format!(
                    "Log in {} when the computer starts, without a password.",
                    person.title()
                )
            } else {
                "Show the login screen when the computer starts.".into()
            };
            let login = person.login.clone();
            self.ask(admin, what, move |sudo| {
                people::log_in_at_start(sudo, on.then_some(&login))
            });
        }
        rows.push(settings_row(
            "Log in automatically",
            "Skips the login screen when the computer starts, for whoever starts it.",
            control,
        ));
        for permission in &PERMISSIONS {
            let group = permission.group;
            if !people.groups.iter().any(|g| g == group) {
                continue;
            }
            let was = person.has(group);
            let mut on = was;
            let control = switch(&format!("account-group-{group}"), &mut on);
            if on != was && !busy {
                let verb = if on { "Allow" } else { "Stop allowing" };
                let what = format!("{verb} {}: {}.", person.title(), permission.title);
                let person = person.clone();
                self.ask(admin, what, move |sudo| {
                    people::set_group(sudo, &person, group, on)
                });
            }
            rows.push(settings_row(permission.title, permission.hint, control));
        }
        settings_section(
            "Permissions",
            &format!("What {} may do on this computer.", person.title()),
            rows,
        )
    }

    fn deleting(&mut self, person: &Person, people: &People, admin: &mut Admin) -> Element {
        let busy = self.job.is_some();
        let open = self.panel == Panel::Delete;
        let text = if open { "Cancel" } else { "Delete…" };
        let toggle = action(text, "account-delete", Variant::Outline);
        if toggle.clicked() && !busy {
            self.set_panel(if open { Panel::Closed } else { Panel::Delete });
        }
        let mut rows = vec![settings_row(
            "Delete this account",
            &format!("{} has to be logged out.", person.title()),
            toggle,
        )];
        if open {
            rows.push(settings_row(
                "Delete their files too",
                &format!("Everything in {}. This can't be undone.", person.home),
                switch("account-delete-files", &mut self.delete_files),
            ));
            let files = self.delete_files;
            let confirm = action("Delete account", "account-delete-now", Variant::Danger);
            if confirm.clicked() && !busy {
                let what = if files {
                    format!(
                        "Delete the account of {} and everything in {}. This can't be undone.",
                        person.title(),
                        person.home
                    )
                } else {
                    format!(
                        "Delete the account of {} and keep the files in {}.",
                        person.title(),
                        person.home
                    )
                };
                let autologin = people.autologin.as_ref() == Some(&person.login);
                let person = person.clone();
                self.ask(admin, what, move |sudo| {
                    people::delete(sudo, &person, files, autologin)
                });
                self.then = Some(people.me.clone());
            }
            rows.push(settings_row("", "", confirm));
        }
        settings_section("Delete", "", rows)
    }

    fn others(&mut self, shown: &Person, people: &People, may: bool, admin: &mut Admin) -> Element {
        let mut rows = Vec::new();
        for person in people.list.iter().filter(|p| p.login != shown.login) {
            let item = opener(&format!("account {}", person.login))
                .full_width()
                .gap(12.0)
                .padding_xy(16.0, 10.0)
                .child(self.avatar(person, 36.0))
                .child(
                    column()
                        .grow(1.0)
                        .gap(2.0)
                        .child(label(person.title()).text_size(13.0).medium())
                        .child(muted(kind(person))),
                )
                .child(ui_icon_muted(UiIcon::ChevronRight, 16.0));
            if item.clicked() && self.job.is_none() {
                self.show(Some(person.login.clone()));
            }
            rows.push(item);
        }
        if may {
            let open = self.panel == Panel::Add;
            let text = if open { "Cancel" } else { "Add account…" };
            let toggle = action(text, "account-add", Variant::Secondary);
            if toggle.clicked() && self.job.is_none() {
                self.set_panel(if open { Panel::Closed } else { Panel::Add });
            }
            rows.push(settings_row(
                "Add an account",
                "With its own files, desktop and password.",
                toggle,
            ));
            if open {
                rows.push(self.adding(people, admin));
            }
        }
        if rows.is_empty() {
            rows.push(settings_row("", "", muted("There are no other accounts.")));
        }
        settings_section("Other accounts", "", rows)
    }

    fn adding(&mut self, people: &People, admin: &mut Admin) -> Element {
        let name_field = text_field(&mut self.new_name).width(280.0);
        let name = self.new_name.text.trim().to_owned();
        // The login name follows the full name until the owner writes one.
        if self.new_login.text == self.offered {
            let offer = people::suggest_login(&name);
            if offer != self.offered {
                self.new_login.set_text(&offer);
                self.offered = offer;
            }
        }
        let login_field = text_field(&mut self.new_login).width(280.0);
        let first = text_field(&mut self.password).width(280.0);
        let again = text_field(&mut self.again).width(280.0);
        let submitted = again.submitted();
        let new = NewPerson {
            login: self.new_login.text.trim().to_owned(),
            name,
            password: self.password.text.clone(),
            admin: self.new_admin,
        };
        let problem = people::bad_name(&new.name)
            .or_else(|| people::bad_login(&new.login, people))
            .or_else(|| people::bad_password(&new.password, &self.again.text));
        let busy = self.job.is_some();
        let create = action("Create account", "account-create", Variant::Primary)
            .disabled(busy || problem.is_some());
        let mut form = column()
            .gap(8.0)
            .padding(16.0)
            .child(name_field)
            .child(login_field)
            .child(first)
            .child(again)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(switch("account-new-admin", &mut self.new_admin))
                    .child(muted("Administrator, who can change the whole computer")),
            );
        let typed = !new.login.is_empty() || !new.password.is_empty();
        if let Some(problem) = problem.filter(|_| typed) {
            form = form.child(muted(problem));
        }
        if (create.clicked() || submitted) && !busy && problem.is_none() {
            let kind = if new.admin {
                "an administrator"
            } else {
                "a standard account"
            };
            let what = format!("Add {} as {kind}.", new.login);
            let login = new.login.clone();
            self.ask(admin, what, move |sudo| people::create(sudo, &new));
            self.then = Some(login);
        }
        form.child(row().child(create))
    }
}

#[cfg(test)]
impl AccountsPage {
    pub(crate) fn shown(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    /// Fills in the form for a new account.
    pub(crate) fn type_new(&mut self, name: &str, password: &str) {
        self.new_name.set_text(name);
        self.password.set_text(password);
        self.again.set_text(password);
    }

    pub(crate) fn new_login(&self) -> &str {
        &self.new_login.text
    }
}
