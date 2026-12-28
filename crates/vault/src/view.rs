//! The window: the setup, what is in the vault, a new login and the settings. Everything that
//! waits runs on a thread, one thing at a time. Without a home the vault is a sample.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use g1::ui::{Cx, Element, ElementId, Key, TextField, View, column, row, scroll_y, spacer};
use g1::uic::{
    Tone, UiIcon, body_text, btn_ghost, btn_outline, btn_primary, callout, card, empty_state,
    field, heading, kbd, muted, ornate, radio_group, search_input, segmented, settings_row,
    settings_section, switch_toggle, text_field, tr, trn, ui_icon,
};
use tess_ui::{Appearance, section_header};

use crate::bw::{Client, Item, Kind, NewLogin, Part, Proof, Stop};
use crate::conf::{self, Conf, LOCK_AFTER, NEVER, Server};
use crate::hand::{self, Window};
use crate::{agent, local};

/// Rows that are built at most. Typing narrows the rest down.
const ROWS: usize = 60;

/// The two-step login methods that work without a browser, with their numbers in Bitwarden.
const METHODS: [u8; 3] = [0, 1, 3];

fn server_place(conf: &Conf) -> String {
    match conf.server {
        Server::Local => tr!("this computer"),
        _ => conf.place(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    /// Which server, and the account.
    Connect,
    /// The account on the server that now runs on this computer.
    SignUp,
    /// The second step of logging in.
    Code,
    /// The choices after the first login.
    Ready,
    Unlock,
    List,
    New,
    Settings,
}

/// What a finished job brings.
enum Done {
    Nothing,
    Said(String),
    /// The address of the server on this computer.
    Installed(String),
    /// The account that is connected now.
    LoggedIn(Conf),
    Items(Vec<Item>),
    Saved(Vec<Item>),
    Generated(String),
    Type(String),
    Copied,
    LoggedOut,
}

type Outcome = Result<Done, Stop>;

pub(crate) struct Vault {
    home: Option<PathBuf>,
    look: Appearance,
    /// The window that was in front, which logins are typed into.
    target: Option<Window>,
    conf: Conf,
    page: Page,
    items: Vec<Item>,
    /// Whether `items` are what is in the vault.
    loaded: bool,
    query: TextField,
    selected: usize,
    server: usize,
    url: TextField,
    email: TextField,
    /// Emptied as soon as it has been of use.
    password: TextField,
    /// The `client_id` and `client_secret` of Bitwarden's API key.
    api_key: [TextField; 2],
    method: usize,
    code: TextField,
    new: [TextField; 4],
    job: Option<Receiver<Outcome>>,
    busy: String,
    error: String,
    said: String,
    focused: Option<Page>,
    /// What to type into the target once this window is closed.
    pub(crate) to_type: Option<String>,
}

fn sample() -> Vec<Item> {
    let item = |id: &str, name: &str, user: &str, uri: &str, kind: Kind| Item {
        id: id.into(),
        name: name.into(),
        user: user.into(),
        uris: Vec::from_iter((!uri.is_empty()).then(|| uri.into())),
        kind,
    };
    vec![
        item("1", "Bank", "4711", "https://bank.example", Kind::Login),
        item("2", "Door code", "", "", Kind::Note),
        item(
            "3",
            "GitHub",
            "alex@example.com",
            "https://github.com",
            Kind::Login,
        ),
        item(
            "4",
            "Mail",
            "alex@example.com",
            "https://mail.example.com",
            Kind::Login,
        ),
        item("5", "Server", "", "", Kind::SshKey),
    ]
}

/// Whether `item` is likely what the window titled `title` asks for: its name or the name of its
/// website is a word of the title.
fn fits(item: &Item, title: &str) -> bool {
    let title = title.to_lowercase();
    let word = |name: &str| {
        let name = name.to_lowercase();
        name.chars().count() > 2
            && title.match_indices(&name).any(|(at, _)| {
                let ends = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
                ends(title[..at].chars().next_back())
                    && ends(title[at + name.len()..].chars().next())
            })
    };
    let site = |uri: &String| {
        let host = conf::host(uri).split(':').next().unwrap_or_default();
        let mut parts = host.rsplit('.').skip(1);
        parts.next().is_some_and(word)
    };
    item.kind == Kind::Login && (word(&item.name) || item.uris.iter().any(site))
}

/// The items that match every word of `query`, the ones for the window `title` first.
fn found<'a>(items: &'a [Item], query: &str, title: &str) -> Vec<&'a Item> {
    let query = query.to_lowercase();
    let mut found: Vec<&Item> = items
        .iter()
        .filter(|item| {
            let uris = item.uris.join(" ");
            let text = format!("{} {} {uris}", item.name, item.user).to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .collect();
    found.sort_by_key(|item| !fits(item, title));
    found
}

impl Vault {
    pub(crate) fn new(
        home: Option<PathBuf>,
        look: Appearance,
        target: Option<Window>,
        setup: bool,
    ) -> Vault {
        let conf = match &home {
            Some(home) => Conf::load(home),
            None => Conf {
                url: "https://vault.example.com".into(),
                email: "alex@example.com".into(),
                ..Default::default()
            },
        };
        let page = if setup || !conf.ready() {
            Page::Connect
        } else {
            Page::List
        };
        let url = match conf.server {
            Server::Own => conf.url.clone(),
            _ => String::new(),
        };
        let mut vault = Vault {
            look,
            target,
            page,
            items: Vec::new(),
            loaded: false,
            query: TextField::default(),
            selected: 0,
            server: Server::ALL
                .iter()
                .position(|s| *s == conf.server)
                .unwrap_or_default(),
            url: TextField::new(url).with_placeholder("https://vault.example.com"),
            email: TextField::new(conf.email.clone()).with_placeholder("alex@example.com"),
            password: TextField::default().with_secret(),
            api_key: [
                TextField::default().with_placeholder("user."),
                TextField::default().with_secret(),
            ],
            method: 0,
            code: TextField::default(),
            new: Vault::empty_login(),
            job: None,
            busy: String::new(),
            error: String::new(),
            said: String::new(),
            focused: None,
            to_type: None,
            conf,
            home,
        };
        if vault.home.is_none() {
            vault.items = sample();
            vault.loaded = true;
        } else if page == Page::List {
            vault.load();
        }
        vault
    }

    fn empty_login() -> [TextField; 4] {
        [
            TextField::default().with_placeholder("GitHub"),
            TextField::default().with_placeholder("alex@example.com"),
            TextField::default().with_placeholder("https://github.com"),
            TextField::default().with_secret(),
        ]
    }

    /// Runs `task` on a thread. A sample vault takes `simulated` for its outcome.
    fn run(
        &mut self,
        busy: &str,
        simulated: Done,
        task: impl FnOnce(PathBuf) -> Outcome + Send + 'static,
    ) {
        self.error.clear();
        self.said.clear();
        let Some(home) = self.home.clone() else {
            self.finish(Ok(simulated));
            return;
        };
        let (send, receive) = mpsc::channel();
        self.busy = busy.into();
        self.job = Some(receive);
        std::thread::spawn(move || drop(send.send(task(home))));
    }

    fn load(&mut self) {
        self.run(&tr!("Opening your vault…"), Done::Nothing, |home| {
            let mut items = agent::list();
            // With a key that no longer works the vault is as good as locked.
            if matches!(items, Err(Stop::Locked)) && agent::resume(&home).is_ok() {
                items = agent::list();
            }
            items.map(Done::Items)
        });
    }

    fn unlock(&mut self) {
        if self.password.text.is_empty() || !self.idle() {
            return;
        }
        let password = self.password.text.clone();
        self.run(
            &tr!("Opening your vault…"),
            Done::Items(sample()),
            move |home| {
                agent::start(&Client::new(&home).unlock(&password)?)?;
                agent::list().map(Done::Items)
            },
        );
    }

    fn poll(&mut self, cx: &mut Cx) {
        let Some(job) = &self.job else {
            return;
        };
        let outcome = match job.try_recv() {
            Err(TryRecvError::Empty) => {
                cx.request_redraw_after(Duration::from_millis(60));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(Stop::Failed(tr!("That stopped halfway."))),
            Ok(outcome) => outcome,
        };
        self.job = None;
        self.busy.clear();
        self.finish(outcome);
        cx.request_redraw();
    }

    fn finish(&mut self, outcome: Outcome) {
        match outcome {
            Err(Stop::Locked) => self.show_locked(),
            Err(Stop::Code) => self.page = Page::Code,
            Err(Stop::LoggedOut) => {
                self.page = Page::Connect;
                self.error = tr!("The server has logged this computer out. Log in again.");
            }
            Err(Stop::Failed(error)) => self.error = error,
            Ok(Done::Nothing) => {}
            Ok(Done::Said(text)) => self.said = text,
            Ok(Done::Installed(url)) => {
                self.conf.url = url;
                self.page = Page::SignUp;
            }
            Ok(Done::LoggedIn(conf)) => {
                self.conf = conf;
                self.forget_secrets();
                self.page = Page::Ready;
                self.loaded = self.home.is_none();
            }
            Ok(Done::Items(items)) => {
                self.items = items;
                self.loaded = true;
                self.forget_secrets();
                if self.page == Page::Unlock {
                    self.page = Page::List;
                }
            }
            Ok(Done::Saved(items)) => {
                self.items = items;
                self.loaded = true;
                self.query
                    .set_text(std::mem::take(&mut self.new[0].text).trim());
                self.new = Vault::empty_login();
                self.selected = 0;
                self.page = Page::List;
                self.said = tr!("Saved.");
            }
            Ok(Done::Generated(password)) => self.new[3].set_text(password),
            Ok(Done::Type(text)) => self.to_type = Some(text),
            Ok(Done::Copied) => {
                self.said = trn!(
                    hand::PASTE.as_secs(),
                    "Copied. You can paste it for {n} second.",
                    "Copied. You can paste it for {n} seconds."
                );
            }
            Ok(Done::LoggedOut) => {
                self.items.clear();
                self.loaded = false;
                self.page = Page::Connect;
            }
        }
    }

    fn forget_secrets(&mut self) {
        let [_, secret] = &mut self.api_key;
        for field in [&mut self.password, &mut self.code, secret] {
            field.set_text("");
        }
    }

    fn show_locked(&mut self) {
        self.items.clear();
        self.loaded = false;
        self.page = Page::Unlock;
    }

    fn idle(&self) -> bool {
        self.job.is_none()
    }

    fn save_conf(&mut self) {
        if let Some(home) = &self.home
            && let Err(error) = self.conf.save(home)
        {
            self.error = error;
        }
    }

    /// Logs in with what is in the fields, and with `step` as the second step.
    fn login(&mut self, step: Option<(u8, String)>) {
        let mut conf = self.conf.clone();
        let api_key = matches!(conf.server, Server::Bitwarden | Server::BitwardenEu).then(|| {
            let [id, secret] = &self.api_key;
            (id.text.trim().to_owned(), secret.text.trim().to_owned())
        });
        let missing = match &api_key {
            Some((id, secret)) if id.is_empty() || secret.is_empty() => {
                Some(tr!("Enter both parts of the API key."))
            }
            Some(_) => None,
            None => conf::email(&self.email.text)
                .map(|email| conf.email = email)
                .err(),
        };
        let password = self.password.text.clone();
        let missing = missing.or_else(|| {
            password
                .is_empty()
                .then(|| tr!("Enter your master password."))
        });
        if let Some(missing) = missing {
            self.error = missing;
            return;
        }
        let proof = Proof {
            password,
            step,
            api_key,
        };
        let simulated = Done::LoggedIn(conf.clone());
        self.run(&tr!("Logging in…"), simulated, move |home| {
            let session = Client::new(&home).login(&mut conf, &proof)?;
            // Only an account that works is remembered.
            conf.save(&home)?;
            if conf.server == Server::Local {
                local::close_signups(&home)?;
            }
            agent::start(&session)?;
            reload_desktop();
            Ok(Done::LoggedIn(conf))
        });
    }

    fn second_step(&mut self) -> Element {
        let auth_app = tr!("Authenticator app");
        let email = tr!("Email");
        let choice = radio_group(
            "method",
            &[auth_app.as_str(), email.as_str(), "YubiKey"],
            &mut self.method,
        );
        let number = METHODS[self.method];
        let input = text_field(&mut self.code);
        let idle = self.idle();
        let back = btn_outline(&tr!("Back")).id("back").disabled(!idle);
        let next = btn_primary(&tr!("Log in")).id("next").disabled(!idle);
        let mut buttons = row().gap(8.0);
        if number == 1 {
            let send = btn_outline(&tr!("Send me a code"))
                .id("send")
                .disabled(!idle);
            if send.clicked() {
                self.login(Some((number, String::new())));
            }
            buttons = buttons.child(send);
        }
        if back.clicked() {
            self.error.clear();
            self.page = Page::Connect;
        } else if (next.clicked() || input.submitted()) && idle {
            let code = self.code.text.trim().to_owned();
            if code.is_empty() {
                self.error = tr!("Enter the code.");
            } else {
                self.login(Some((number, code)));
            }
        }
        card()
            .full_width()
            .shrink(0.0)
            .gap(14.0)
            .child(section_header(
                &tr!("Two-step login"),
                &tr!("Your account asks for a code as well."),
            ))
            .child(choice)
            .child(field(&tr!("Code"), "", input))
            .child(buttons.child(spacer()).child(back).child(next))
    }

    /// The field for the master password, with the button that shows it, and whether Enter was
    /// pressed in it.
    fn master_password(&mut self) -> (Element, bool) {
        let input = text_field(&mut self.password);
        let submitted = input.submitted();
        let show_label = if self.password.secret {
            tr!("Show")
        } else {
            tr!("Hide")
        };
        let show = btn_outline(&show_label).id("show");
        if show.clicked() {
            self.password.secret = !self.password.secret;
        }
        let line = row()
            .full_width()
            .gap(8.0)
            .align_center()
            .child(column().grow(1.0).child(input))
            .child(show);
        (field(&tr!("Master password"), "", line), submitted)
    }

    fn locked(&mut self) -> Element {
        let (password, enter) = self.master_password();
        let next = btn_primary(&tr!("Unlock"))
            .id("unlock")
            .disabled(!self.idle());
        if next.clicked() || enter {
            self.unlock();
        }
        let change = btn_ghost(&tr!("Use another account"))
            .id("change")
            .disabled(!self.idle());
        if change.clicked() {
            self.error.clear();
            self.page = Page::Connect;
        }
        let about = tr!(
            "{email} on {place}",
            email = self.conf.email,
            place = server_place(&self.conf)
        );
        card()
            .full_width()
            .shrink(0.0)
            .gap(14.0)
            .child(section_header(&tr!("Unlock your passwords"), &about))
            .child(password)
            .child(row().child(change).child(spacer()).child(next))
    }

    fn connect(&mut self) -> Element {
        let server_labels = Server::LABELS.map(|label| match label {
            "My own server (Vaultwarden or Bitwarden)" => {
                tr!("My own server (Vaultwarden or Bitwarden)")
            }
            "Only on this computer" => tr!("Only on this computer"),
            other => other.to_owned(),
        });
        let server_refs = server_labels.each_ref().map(String::as_str);
        let choice = radio_group("server", &server_refs, &mut self.server);
        let server = Server::ALL[self.server];
        let next_label = if server == Server::Local {
            tr!("Set it up")
        } else {
            tr!("Log in")
        };
        let next = btn_primary(&next_label).id("next").disabled(!self.idle());
        let mut form = card().full_width().shrink(0.0).gap(14.0).child(section_header(
            &tr!("Where are your passwords?"),
            &tr!("TessOS works with Bitwarden and with Vaultwarden, the server you can run yourself."),
        ));
        form = form.child(choice);
        let mut enter = false;
        if server == Server::Own {
            let input = text_field(&mut self.url);
            enter |= input.submitted();
            form = form.child(field(&tr!("Address of the server"), "", input));
        }
        if server == Server::Local {
            form = form.child(callout(
                &tr!("This is the only copy"),
                &tr!("The server runs on this computer and only this computer reaches it. If the disk breaks, your passwords are gone, unless you save copies elsewhere: Settings has a button for it."),
                Tone::Warning,
            ));
            form = form.child(muted(&tr!(
                "Installs Vaultwarden, about 200 MB, for which an administrator's password is needed."
            )));
        } else {
            if server == Server::Own {
                let input = text_field(&mut self.email);
                enter |= input.submitted();
                form = form.child(field(&tr!("Email of your account"), "", input));
            } else {
                form = form.child(muted(&tr!(
                    "Bitwarden asks for your API key once. In its web vault: Settings, Security, Keys, View API key."
                )));
                let [id, secret] = &mut self.api_key;
                form = form
                    .child(field("client_id", "", text_field(id)))
                    .child(field("client_secret", "", text_field(secret)));
            }
            let (password, submitted) = self.master_password();
            enter |= submitted;
            form = form.child(password);
        }
        if (next.clicked() || enter) && self.idle() {
            self.conf.server = server;
            self.error.clear();
            if server == Server::Local {
                let simulated = Done::Installed("https://localhost:8222".into());
                self.run(&tr!("Setting up the server…"), simulated, |home| {
                    Ok(Done::Installed(local::install(&home)?))
                });
            } else {
                match if server == Server::Own {
                    conf::server_url(&self.url.text)
                } else {
                    Ok(String::new())
                } {
                    Ok(url) => {
                        self.conf.url = url;
                        self.login(None);
                    }
                    Err(error) => self.error = error,
                }
            }
        }
        let mut buttons = row().gap(8.0).child(spacer());
        if self.home.as_ref().is_some_and(|h| Conf::load(h).ready()) || self.home.is_none() {
            let back = btn_outline(&tr!("Back")).id("back").disabled(!self.idle());
            if back.clicked() {
                self.back_to_list();
            }
            buttons = buttons.child(back);
        }
        form.child(buttons.child(next))
    }

    fn sign_up(&mut self) -> Element {
        let page = format!("{}/#/signup", self.conf.url);
        let open = btn_primary(&tr!("Open the sign-up page")).id("signup");
        if open.clicked() {
            self.open(&page);
        }
        let input = text_field(&mut self.email);
        let (password, enter) = self.master_password();
        let next = btn_primary(&tr!("I have made it, log in"))
            .id("next")
            .disabled(!self.idle());
        if (next.clicked() || input.submitted() || enter) && self.idle() {
            self.login(None);
        }
        card()
            .full_width()
            .shrink(0.0)
            .gap(14.0)
            .child(section_header(
                &tr!("Make your account"),
                &tr!("The server runs. Your browser opens its page, where you choose a master password."),
            ))
            .child(callout(
                &tr!("Remember the master password"),
                &tr!("It encrypts everything, and nobody can reset it. The email address is only a name here; the server sends no mail."),
                Tone::Accent,
            ))
            .child(row().child(open))
            .child(field(&tr!("The email you entered there"), "", input))
            .child(password)
            .child(row().child(spacer()).child(next))
    }

    fn open(&mut self, url: &str) {
        if self.home.is_none() {
            self.said = tr!("Opens {url}", url = url);
        } else if let Err(e) = std::process::Command::new("xdg-open").arg(url).spawn() {
            self.error = tr!("can't open the browser: {error}", error = e);
        }
    }

    fn choices(&mut self) -> Vec<Element> {
        let mut changed = false;
        let chosen = LOCK_AFTER
            .iter()
            .position(|(seconds, _)| *seconds == self.conf.lock_after)
            .unwrap_or(LOCK_AFTER.len());
        let lock_labels = LOCK_AFTER.map(|(_, name)| match name {
            "15 minutes" => tr!("15 minutes"),
            "1 hour" => tr!("1 hour"),
            "4 hours" => tr!("4 hours"),
            "12 hours" => tr!("12 hours"),
            "A week" => tr!("A week"),
            "Never" => tr!("Never"),
            other => other.to_owned(),
        });
        let lock_refs = lock_labels.each_ref().map(String::as_str);
        let after = segmented("lock-after", &lock_refs, chosen);
        if let Some(index) = after.selected()
            && index != chosen
            && self.idle()
        {
            self.conf.lock_after = LOCK_AFTER[index].0;
            if self.conf.lock_after == NEVER {
                self.conf.lock_with_screen = false;
            }
            self.save_conf();
            let seconds = self.conf.lock_after;
            self.run(&tr!("Saving…"), Done::Nothing, move |_| {
                agent::set_lock_after(seconds)?;
                Ok(Done::Nothing)
            });
        }
        let screen = switch_toggle(
            &tr!("Lock with the screen"),
            &mut self.conf.lock_with_screen,
        );
        changed |= screen.changed();
        let ssh = switch_toggle(&tr!("SSH keys from the vault"), &mut self.conf.ssh);
        let ssh_changed = ssh.changed();
        changed |= ssh_changed;
        let passkeys = switch_toggle(&tr!("Passkeys from the vault"), &mut self.conf.passkeys);
        let passkeys_changed = passkeys.changed();
        changed |= passkeys_changed;
        if changed {
            self.save_conf();
        }
        if ssh_changed && self.idle() {
            let on = self.conf.ssh;
            self.run(&tr!("Saving…"), Done::Nothing, move |_| {
                agent::set_ssh(on)?;
                reload_desktop();
                Ok(Done::Nothing)
            });
        }
        if passkeys_changed && self.idle() {
            let on = self.conf.passkeys;
            self.run(&tr!("Saving…"), Done::Nothing, move |_| {
                agent::set_passkeys(on)?;
                Ok(Done::Nothing)
            });
        }
        let never = (self.conf.lock_after == NEVER).then(|| {
            callout(
                &tr!("Less secure"),
                &tr!("You are not asked for the master password again, also after a restart. The key to your vault is kept in a file on this computer, so whoever can read your files can open it. Encrypt the disk if others can get at the computer. Lock still locks the vault until you enter the password."),
                Tone::Warning,
            )
        });
        vec![
            column()
                .full_width()
                .gap(8.0)
                .child(body_text(&tr!("Lock when not used for")))
                .child(row().child(after))
                .children(never),
            settings_row("", &tr!("Whenever the lock screen appears."), screen),
            settings_row(
                "",
                &tr!("Programs opened from now on use them for ssh and git."),
                ssh,
            ),
            settings_row(
                "",
                &tr!("Browsers find them as a security key while the vault is open."),
                passkeys,
            ),
        ]
    }

    fn extension(&mut self) -> Element {
        let get = btn_outline(&tr!("Get the extension")).id("extension");
        if get.clicked() {
            self.open("https://bitwarden.com/download/#downloads-web-browser");
        }
        let hint = match self.conf.server {
            Server::Own | Server::Local => tr!(
                "Fills in logins and passkeys on websites. When it asks where to log in, choose self-hosted and enter {url}",
                url = self.conf.url
            ),
            _ => tr!(
                "Fills in logins and passkeys on websites. When it asks where to log in, choose {place}.",
                place = self.conf.place()
            ),
        };
        settings_section(
            &tr!("In your browser"),
            &hint,
            vec![settings_row(&tr!("Bitwarden's own extension"), "", get)],
        )
    }

    fn ready(&mut self) -> Element {
        let rows = self.choices();
        let done = btn_primary(&tr!("Show my passwords"))
            .id("done")
            .disabled(!self.idle());
        if done.clicked() {
            self.back_to_list();
        }
        column()
            .gap(14.0)
            .child(callout(
                &tr!("Your vault is connected"),
                &tr!("Press Super + Shift + P in any window to type or copy a login."),
                Tone::Success,
            ))
            .child(settings_section(
                &tr!("Locking, SSH and passkeys"),
                "",
                rows,
            ))
            .child(self.extension())
            .child(row().child(spacer()).child(done))
    }

    fn back_to_list(&mut self) {
        if let Some(home) = &self.home {
            self.conf = Conf::load(home);
        }
        self.page = Page::List;
        self.error.clear();
        self.said.clear();
        if !self.loaded {
            self.load();
        }
    }

    fn settings(&mut self) -> Element {
        let idle = self.idle();
        let back = btn_outline(&tr!("Back")).id("back").disabled(!idle);
        let sync = btn_outline(&tr!("Sync now")).id("sync").disabled(!idle);
        let change = btn_outline(&tr!("Change")).id("change").disabled(!idle);
        let out = btn_outline(&tr!("Log out")).id("logout").disabled(!idle);
        if back.clicked() {
            self.back_to_list();
        } else if sync.clicked() {
            self.run(&tr!("Syncing…"), Done::Said(tr!("Up to date.")), |_| {
                agent::sync()?;
                agent::list().map(Done::Items)
            });
        } else if change.clicked() {
            self.page = Page::Connect;
        } else if out.clicked() {
            self.run(&tr!("Logging out…"), Done::LoggedOut, |home| {
                agent::lock()?;
                Client::new(&home).remove()?;
                let mut conf = Conf::load(&home);
                conf.email.clear();
                conf.save(&home)?;
                Ok(Done::LoggedOut)
            });
        }
        let mut account = vec![
            settings_row(
                &self.conf.email.clone(),
                &tr!("On {place}", place = server_place(&self.conf)),
                row().gap(8.0).child(change).child(out),
            ),
            settings_row(
                &tr!("Changes from other devices"),
                &tr!("They arrive by themselves within the hour."),
                sync,
            ),
        ];
        if self.conf.server == Server::Local {
            let copy = btn_outline(&tr!("Save a copy"))
                .id("backup")
                .disabled(!idle);
            if copy.clicked() {
                self.run(
                    &tr!("Saving a copy…"),
                    Done::Said(tr!("Saved a copy.")),
                    |home| {
                        let folder = local::backup(&home, &home.join("Documents"))?;
                        Ok(Done::Said(tr!(
                            "Saved in {folder}. Put it on another device.",
                            folder = folder.display()
                        )))
                    },
                );
            }
            account.push(settings_row(
                &tr!("Copy of the vault"),
                &tr!("Goes to Documents, encrypted with your master password."),
                copy,
            ));
        }
        let rows = self.choices();
        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .child(heading(&tr!("Settings"), 2))
                    .child(spacer())
                    .child(back),
            )
            .child(settings_section(&tr!("Account"), "", account))
            .child(settings_section(
                &tr!("Locking, SSH and passkeys"),
                "",
                rows,
            ))
            .child(self.extension())
    }

    fn new_login(&mut self) -> Element {
        let idle = self.idle();
        let make = btn_outline(&tr!("Generate")).id("generate").disabled(!idle);
        let show_label = if self.new[3].secret {
            tr!("Show")
        } else {
            tr!("Hide")
        };
        let show = btn_outline(&show_label).id("show");
        let cancel = btn_outline(&tr!("Cancel")).id("back").disabled(!idle);
        let save = btn_primary(&tr!("Save")).id("save").disabled(!idle);
        if make.clicked() {
            self.run("", Done::Generated("sample-Password-1".into()), |home| {
                Client::new(&home).generate().map(Done::Generated)
            });
        } else if show.clicked() {
            self.new[3].secret = !self.new[3].secret;
        } else if cancel.clicked() {
            self.new = Vault::empty_login();
            self.back_to_list();
        } else if save.clicked() {
            let text = |i: usize| self.new[i].text.clone();
            let new = NewLogin {
                name: text(0),
                user: text(1),
                website: text(2),
                password: text(3),
            };
            let mut items = self.items.clone();
            items.push(Item {
                id: "new".into(),
                name: new.name.clone(),
                user: new.user.clone(),
                ..Default::default()
            });
            self.run(&tr!("Saving…"), Done::Saved(items), move |_| {
                agent::add(new)?;
                agent::list().map(Done::Saved)
            });
        }
        let [name, user, website, password] = &mut self.new;
        card()
            .full_width()
            .shrink(0.0)
            .gap(12.0)
            .child(section_header(&tr!("New login"), ""))
            .child(field(&tr!("Name"), "", text_field(name)))
            .child(field(&tr!("User name"), "", text_field(user)))
            .child(field(&tr!("Website"), "", text_field(website)))
            .child(field(&tr!("Password"), "", text_field(password)))
            .child(
                row()
                    .gap(8.0)
                    .child(make)
                    .child(show)
                    .child(spacer())
                    .child(cancel)
                    .child(save),
            )
    }

    /// Fetches a part of `item` and types or copies it.
    fn hand_over(&mut self, item: &Item, part: Part, typing: bool) {
        if !self.idle() {
            return;
        }
        let item = item.clone();
        let simulated = Done::Said(format!("Hands over {part:?} of {}", item.name));
        self.run("", simulated, move |_| {
            let text = agent::get(&item, part)?;
            if typing {
                return Ok(Done::Type(text));
            }
            hand::copy(&text)?;
            Ok(Done::Copied)
        });
    }

    fn title(&self) -> String {
        match &self.target {
            Some(window) if window.title != tr!("Passwords") => window.title.clone(),
            Some(_) => String::new(),
            None if self.home.is_none() => "Sign in to GitHub · GitHub".into(),
            None => String::new(),
        }
    }

    /// The shortcuts for the selected item, which are its buttons as well.
    fn parts(&self, item: &Item) -> Vec<(&'static str, String, &'static str, Part, bool)> {
        if item.kind != Kind::Login {
            return vec![("Copy", tr!("Copy"), "Enter", Part::Content, false)];
        }
        let mut parts = Vec::new();
        if self.home.is_none() || self.target.as_ref().is_some_and(Window::takes_typing) {
            parts.push(("Type login", tr!("Type login"), "Enter", Part::Login, true));
        }
        parts.push((
            "Copy password",
            tr!("Copy password"),
            "Ctrl P",
            Part::Password,
            false,
        ));
        parts.push(("User name", tr!("User name"), "Ctrl U", Part::User, false));
        parts.push(("Code", tr!("Code"), "Ctrl O", Part::Code, false));
        parts
    }

    fn list(&mut self, cx: &mut Cx) -> Element {
        let title = self.title();
        let shown: Vec<Item> = found(&self.items, &self.query.text, &title)
            .into_iter()
            .take(ROWS)
            .cloned()
            .collect();
        self.selected = self.selected.min(shown.len().saturating_sub(1));
        let mut hand = None;
        for press in cx.key_presses() {
            let wanted = match press.key {
                Key::Escape => {
                    cx.close();
                    None
                }
                Key::Down if self.selected + 1 < shown.len() => {
                    self.selected += 1;
                    None
                }
                Key::Up => {
                    self.selected = self.selected.saturating_sub(1);
                    None
                }
                Key::Enter => Some("Enter"),
                Key::P if press.modifiers.ctrl => Some("Ctrl P"),
                Key::U if press.modifiers.ctrl => Some("Ctrl U"),
                Key::O if press.modifiers.ctrl => Some("Ctrl O"),
                _ => None,
            };
            if let (Some(wanted), Some(item)) = (wanted, shown.get(self.selected)) {
                let parts = self.parts(item);
                let pressed = parts.iter().find(|(_, _, keys, ..)| *keys == wanted);
                // Without a window to type in, Enter copies the password.
                let pressed = pressed.or(parts.first().filter(|_| wanted == "Enter"));
                hand = pressed.map(|(_, _, _, part, typing)| (item.clone(), *part, *typing));
            }
        }
        let before = self.query.text.clone();
        self.query.placeholder = tr!("Search your passwords");
        let search = search_input("search", &mut self.query, "Esc");
        if self.query.text != before {
            self.selected = 0;
        }
        let mut rows = column().full_width().gap(6.0);
        for (index, item) in shown.iter().enumerate() {
            let selected = index == self.selected;
            let icon = match item.kind {
                Kind::Login => UiIcon::Globe,
                Kind::SshKey => UiIcon::KeyRound,
                Kind::Card => UiIcon::Wallet,
                Kind::Identity => UiIcon::User,
                Kind::Note => UiIcon::File,
            };
            let about = match item.user.as_str() {
                "" => match item.kind.name() {
                    "Login" => tr!("Login"),
                    "Note" => tr!("Note"),
                    "Card" => tr!("Card"),
                    "Identity" => tr!("Identity"),
                    "SSH key" => tr!("SSH key"),
                    other => other.to_owned(),
                },
                user => user.to_owned(),
            };
            let mut line = row()
                .full_width()
                .gap(10.0)
                .align_center()
                .child(ui_icon(icon, 18.0))
                .child(body_text(&item.name))
                .child(muted(&about))
                .child(spacer());
            if fits(item, &title) {
                line = line.child(muted(&tr!("For this window")));
            }
            let id = ElementId::new(&format!("item {}", item.id));
            let mut entry = card().full_width().shrink(0.0).gap(10.0).child(line);
            if selected {
                let mut buttons = row().gap(8.0).align_center();
                for (n, (id, name, keys, part, typing)) in self.parts(item).into_iter().enumerate()
                {
                    let button = if n == 0 {
                        btn_primary(&name)
                    } else {
                        btn_outline(&name)
                    }
                    .id(ElementId::new(id));
                    if button.clicked() {
                        hand = Some((item.clone(), part, typing));
                    }
                    buttons = buttons.child(button).child(kbd(keys));
                }
                entry = entry.child(buttons);
            } else {
                entry = entry.id(id).interactive();
                if entry.clicked() {
                    self.selected = index;
                    cx.request_redraw();
                }
            }
            rows = rows.child(entry);
        }
        if let Some((item, part, typing)) = hand {
            self.hand_over(&item, part, typing);
        }
        if shown.is_empty() {
            rows = rows.child(self.nothing());
        }
        let add = btn_outline(&tr!("New login"))
            .id("new")
            .disabled(!self.loaded || !self.idle());
        let lock = btn_ghost(&tr!("Lock")).id("lock").disabled(!self.idle());
        let settings = btn_ghost(&tr!("Settings"))
            .id("settings")
            .disabled(!self.idle());
        if add.clicked() {
            self.page = Page::New;
        } else if settings.clicked() {
            self.page = Page::Settings;
        } else if lock.clicked() {
            self.show_locked();
            self.run("", Done::Nothing, |home| {
                agent::lock_up(&home)?;
                Ok(Done::Nothing)
            });
        }
        column()
            .full_size()
            .gap(12.0)
            .child(search)
            .child(scroll_y("items").full_width().grow(1.0).child(rows))
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(add)
                    .child(spacer())
                    .child(lock)
                    .child(settings),
            )
    }

    fn nothing(&mut self) -> Element {
        if self.loaded {
            return empty_state(
                &tr!("Nothing found"),
                &tr!("Try another word, or add a new login."),
                None,
            );
        }
        empty_state(&tr!("Opening your vault…"), "", None)
    }

    fn draw(&mut self, cx: &mut Cx) -> Element {
        let page = match self.page {
            Page::Connect => self.connect(),
            Page::SignUp => self.sign_up(),
            Page::Code => self.second_step(),
            Page::Ready => self.ready(),
            Page::Unlock => self.locked(),
            Page::New => self.new_login(),
            Page::Settings => self.settings(),
            Page::List => self.list(cx),
        };
        let mut top = column().full_width().shrink(0.0).gap(10.0);
        if !self.busy.is_empty() {
            top = top.child(muted(&self.busy));
        }
        if !self.said.is_empty() {
            top = top.child(callout("", &self.said, Tone::Success));
        }
        if !self.error.is_empty() {
            top = top.child(callout(&tr!("That didn't work"), &self.error, Tone::Danger));
        }
        let body = column().full_size().padding(18.0).gap(12.0);
        if self.page == Page::List {
            // The list scrolls by itself, so that the search stays in view.
            body.child(top).child(page)
        } else {
            let id = ElementId::new(&format!("{:?}", self.page));
            body.child(top)
                .child(scroll_y(id).full_width().grow(1.0).child(page))
        }
    }

    /// The field to type in when a page opens.
    fn focus(&mut self, cx: &mut Cx) {
        if self.page == Page::Unlock && cx.key_presses().iter().any(|p| p.key == Key::Escape) {
            cx.close();
        }
        if self.focused == Some(self.page) {
            return;
        }
        self.focused = Some(self.page);
        match self.page {
            Page::List => cx.focus(self.query.id()),
            Page::New => cx.focus(self.new[0].id()),
            Page::SignUp => cx.focus(self.email.id()),
            Page::Unlock => cx.focus(self.password.id()),
            Page::Code => cx.focus(self.code.id()),
            Page::Connect if self.url.text.is_empty() => cx.focus(self.url.id()),
            _ => {}
        }
    }
}

/// Has Hyprland give the programs it starts from now on the SSH agent, or take it away.
fn reload_desktop() {
    drop(
        std::process::Command::new("hyprctl")
            .arg("reload")
            .stdout(std::process::Stdio::null())
            .status(),
    );
}

impl View for Vault {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        if self.to_type.is_some() {
            cx.close();
        }
        self.focus(cx);
        let state = |v: &Vault| {
            (
                v.page,
                v.job.is_some(),
                v.said.clone(),
                v.error.clone(),
                v.server,
            )
        };
        let before = state(self);
        let root = ornate(|| self.draw(cx));
        if before != state(self) {
            cx.request_redraw();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    const WINDOW: Size = Size::new(620.0, 1200.0);

    struct Zoomed<'a>(&'a mut Vault, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    fn frames(ui: &mut Ui, app: &mut Vault) -> f32 {
        let mut zoomed = Zoomed(app, 1.0);
        for _ in 0..4 {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        zoomed.1
    }

    fn click(ui: &mut Ui, app: &mut Vault, id: ElementId) {
        let zoom = frames(ui, app);
        let r = ui.rect_of(id).unwrap_or_else(|| panic!("missing {id:?}"));
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        frames(ui, app);
    }

    fn press(ui: &mut Ui, app: &mut Vault, key: Key) {
        frames(ui, app);
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
        frames(ui, app);
        ui.push_event(InputEvent::KeyUp(key));
    }

    fn vault(setup: bool) -> Vault {
        Vault::new(None, Appearance::default(), None, setup)
    }

    #[test]
    fn logins_for_the_window_come_first() {
        let items = sample();
        let names = |query: &str, title: &str| -> Vec<String> {
            let found = found(&items, query, title);
            found.iter().map(|i| i.name.clone()).collect()
        };
        assert_eq!(names("", "Sign in to GitHub · Firefox")[0], "GitHub");
        assert_eq!(names("", "Terminal")[0], "Bank");
        assert_eq!(names("alex mail", ""), ["Mail"]);
        // The end of another word is no match.
        assert!(!fits(&items[0], "Riverbank"));
    }

    #[test]
    fn keys_hand_over_what_is_selected() {
        let (mut ui, mut app) = (Ui::new(Theme::dark()), vault(false));
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(app.said, "Hands over Login of GitHub");
        press(&mut ui, &mut app, Key::Down);
        press(&mut ui, &mut app, Key::Down);
        press(&mut ui, &mut app, Key::Enter);
        assert_eq!(app.said, "Hands over Content of Door code");
        app.selected = 0;
        ui.push_event(InputEvent::KeyDown {
            key: Key::Ctrl,
            repeat: false,
        });
        press(&mut ui, &mut app, Key::P);
        assert_eq!(app.said, "Hands over Password of GitHub");
    }

    #[test]
    fn a_server_is_connected_or_set_up_here() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = vault(true);
        app.url.set_text("http://vault.example.com");
        click(&mut ui, &mut app, "next".into());
        assert!(app.error.contains("https://") && app.page == Page::Connect);
        app.url.set_text("vault.example.com");
        click(&mut ui, &mut app, "next".into());
        assert!(app.error.contains("master password") && app.page == Page::Connect);
        app.password.set_text("hush");
        click(&mut ui, &mut app, "next".into());
        assert_eq!(app.page, Page::Ready);
        assert_eq!(app.conf.url, "https://vault.example.com");
        assert!(app.password.text.is_empty());
        click(&mut ui, &mut app, "done".into());
        assert_eq!(app.page, Page::List);

        let mut app = vault(true);
        app.server = 1;
        click(&mut ui, &mut app, "next".into());
        assert_eq!(app.page, Page::SignUp);
        app.password.set_text("hush");
        click(&mut ui, &mut app, "next".into());
        assert_eq!((app.page, app.conf.server), (Page::Ready, Server::Local));
    }

    #[test]
    fn a_new_login_is_found_after_saving() {
        let (mut ui, mut app) = (Ui::new(Theme::dark()), vault(false));
        click(&mut ui, &mut app, "new".into());
        app.new[0].set_text("Forum");
        click(&mut ui, &mut app, "generate".into());
        assert!(!app.new[3].text.is_empty());
        click(&mut ui, &mut app, "save".into());
        assert_eq!((app.page, app.query.text.as_str()), (Page::List, "Forum"));
        click(&mut ui, &mut app, "lock".into());
        assert!(app.items.is_empty() && app.page == Page::Unlock);
        ui.push_event(InputEvent::Text("hush".into()));
        press(&mut ui, &mut app, Key::Enter);
        assert!(app.page == Page::List && !app.items.is_empty());
        assert!(app.password.text.is_empty());
    }

    #[test]
    fn a_second_step_is_asked_for() {
        let (mut ui, mut app) = (Ui::new(Theme::dark()), vault(true));
        app.password.set_text("hush");
        app.finish(Err(Stop::Code));
        assert_eq!(app.page, Page::Code);
        click(&mut ui, &mut app, "next".into());
        assert_eq!(app.error, "Enter the code.");
        app.code.set_text("123456");
        click(&mut ui, &mut app, "next".into());
        assert_eq!(app.page, Page::Ready);
        assert!(app.code.text.is_empty());
    }

    #[test]
    fn draws_every_page_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = Vault::new(None, look, None, false);
            for page in [
                Page::Connect,
                Page::SignUp,
                Page::Code,
                Page::Ready,
                Page::Unlock,
                Page::List,
                Page::New,
                Page::Settings,
            ] {
                app.page = page;
                frames(&mut ui, &mut app);
            }
        }
    }
}
