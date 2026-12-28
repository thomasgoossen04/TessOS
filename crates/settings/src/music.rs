//! The Music page, there while the plugin `music` is installed: which players show, where what plays
//! is shown, and Spotify with its account.

use g1::uic::tr;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, TextField, column, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, muted, select_scrolling, settings_row,
    settings_section, text_field,
};
use tess_bar::{set_key, shell_section};
use tess_music::{Config, Player, config, players, spotify};

use crate::admin::{Admin, Outcome};
use crate::view::{MENU_ROWS, switch};
use crate::widgets;
use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(3);
/// The section of the widget in `shell.conf`.
const WIDGET: &str = "music";
const LAUNCHER: &str = "spotify-launcher";

#[derive(Debug, Clone, Default)]
struct State {
    config: Config,
    /// Every player that is open, by [`Player::app`], with its name.
    open: Vec<(String, String)>,
    /// Where the widget is, while it is on.
    widget: Option<String>,
    /// Whether Spotify is installed.
    installed: bool,
    connected: bool,
}

fn installed() -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|dir| ["spotify", LAUNCHER].iter().any(|p| dir.join(p).is_file()))
    })
}

/// The apps of the players, once each.
fn apps(players: Vec<Player>) -> Vec<(String, String)> {
    let mut apps: Vec<(String, String)> = Vec::new();
    for player in players {
        if !apps.iter().any(|(app, _)| *app == player.app) {
            apps.push((player.app, player.name));
        }
    }
    apps
}

fn anchor(shell: &str) -> Option<String> {
    let keys = shell_section(shell, WIDGET)?;
    (keys.get("enabled") != Some(&"false"))
        .then(|| (*keys.get("anchor").unwrap_or(&"center")).to_owned())
}

fn read(home: &std::path::Path) -> State {
    let config = Config::load();
    let everything = Config {
        ignore: Vec::new(),
        ..config.clone()
    };
    State {
        open: apps(players::read(&everything).unwrap_or_default()),
        widget: anchor(&widgets::read(home).unwrap_or_default()),
        installed: installed(),
        connected: spotify::connected(&config.client_id),
        config,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    Show(String, bool),
    Notify(bool),
    Lock(bool),
}

impl Change {
    fn apply(&self, config: &mut Config) {
        match self {
            Change::Show(app, shown) => {
                config.ignore.retain(|ignored| ignored != app);
                if !shown {
                    config.ignore.push(app.clone());
                }
            }
            Change::Notify(on) => config.notify = *on,
            Change::Lock(on) => config.lock = *on,
        }
    }
}

#[derive(Default)]
pub(crate) struct MusicPage {
    state: Option<State>,
    reading: Option<Receiver<State>>,
    read_at: Option<Instant>,
    client: TextField,
    /// The dropdown with the widget's places is open.
    placing: bool,
    /// What runs as the owner, with what it is doing.
    action: Option<Receiver<Outcome>>,
    doing: String,
    /// What waits for the password or runs with it.
    applying: Option<Receiver<Outcome>>,
    notice: Option<(Tone, String)>,
}

/// Starts what sends the notifications, which the next login does by itself. A second one ends at
/// once, and it goes on without this window.
fn watch_songs() {
    let started = Command::new("tess-music")
        .arg("watch")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = started {
        std::thread::spawn(move || drop(child.wait()));
    }
}

fn show_page(page: &str) {
    // It returns once the browser has the page.
    drop(Command::new("xdg-open").arg(page).status());
}

impl MusicPage {
    pub(crate) fn new() -> MusicPage {
        MusicPage {
            client: TextField::default(),
            ..MusicPage::default()
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.state.get_or_insert_with(|| State {
                open: apps(Player::sample()),
                widget: Some("bottom-left".into()),
                ..State::default()
            });
            return;
        };
        if self.reading.is_none() {
            self.read_at = Some(Instant::now());
            self.reading = Some(work.spawn(move || read(&home)));
        }
    }

    fn again(&mut self, work: &Work) {
        // What is being read may be from before the change.
        self.reading = None;
        self.refresh(work);
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(state) = self.reading.poll() {
            if self.state.is_none() {
                self.client.text.clone_from(&state.config.client_id);
            }
            self.state = Some(state);
        }
        if let Some(outcome) = self.action.poll() {
            self.doing.clear();
            self.tell(outcome);
            self.again(work);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Ok(outcome)) => {
                self.applying = None;
                self.tell(outcome);
                self.again(work);
            }
        }
    }

    fn tell(&mut self, outcome: Outcome) {
        self.notice = match outcome {
            Ok(said) if said.is_empty() => None,
            Ok(said) => Some((Tone::Success, said)),
            Err(error) => Some((Tone::Danger, error)),
        };
    }

    /// Runs `job` as the owner, saying `doing` meanwhile.
    fn run(&mut self, work: &Work, doing: &str, job: impl FnOnce() -> Outcome + Send + 'static) {
        if self.action.is_some() {
            return;
        }
        self.notice = None;
        if work.simulated() {
            self.notice = Some((Tone::Success, tr!("Simulated: {doing}", doing = doing)));
            return;
        }
        self.doing = doing.into();
        self.action = Some(work.spawn(job));
    }

    /// Changes `music.conf`, as it is by then.
    fn change(&mut self, work: &Work, change: Change) {
        if self.action.is_some() {
            return;
        }
        if let Some(state) = &mut self.state {
            change.apply(&mut state.config);
        }
        if let Some(home) = work.home.clone() {
            self.run(work, "Saving…", move || {
                let mut config = Config::load();
                change.apply(&mut config);
                config.save(&home)?;
                if change == Change::Notify(true) {
                    watch_songs();
                }
                Ok(String::new())
            });
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.refresh(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if self.action.is_some() {
            page = page.child(muted(&self.doing));
        } else if let Some((tone, said)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, said, *tone));
        }
        let Some(state) = self.state.clone() else {
            return page.child(muted(&tr!("Reading the players…")));
        };
        page.child(self.places(work, &state))
            .child(self.players(work, &state))
            .child(self.spotify(cx, work, admin, &state))
    }

    fn places(&mut self, work: &Work, state: &State) -> Element {
        let mut rows = Vec::new();
        for (id, name, hint, was, change) in [
            (
                "music-notify",
                tr!("Say which song starts"),
                tr!("A notification with its title and artist."),
                state.config.notify,
                Change::Notify as fn(bool) -> Change,
            ),
            (
                "music-lock",
                tr!("Show it on the lock screen"),
                tr!("With its controls, for anyone at this computer."),
                state.config.lock,
                Change::Lock,
            ),
        ] {
            let mut on = was;
            let toggle = switch(id, &mut on);
            if on != was {
                self.change(work, change(on));
            }
            rows.push(settings_row(&name, &hint, toggle));
        }
        let was = state.widget.is_some();
        let mut on = was;
        let toggle = switch("music-widget", &mut on);
        if on != was {
            let word = if on { "on" } else { "off" };
            self.run(work, "Switching the widget…", move || {
                let out = Command::new("tess-music")
                    .args(["widget", word])
                    .output()
                    .map_err(|e| tr!("can't run tess-music: {e}", e = e))?;
                if out.status.success() {
                    Ok(String::new())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
                }
            });
        }
        rows.push(settings_row(
            &tr!("Widget on the desktop"),
            &tr!("The cover, the song and its controls. It is there while a player is open."),
            toggle,
        ));
        if let Some(place) = &state.widget {
            let anchors = widgets::anchors();
            let names: Vec<&str> = anchors.iter().map(|(name, _)| name.as_str()).collect();
            let found = anchors.iter().position(|(_, v)| v == place);
            let mut index = found.unwrap_or(0);
            let menu = select_scrolling(
                "music-place",
                &names,
                &mut index,
                &mut self.placing,
                MENU_ROWS,
            )
            .width(200.0);
            if menu.changed()
                && let Some(home) = work.home.clone()
            {
                let place = anchors[index].1;
                self.run(work, "Moving the widget…", move || {
                    let text = widgets::read(&home)?;
                    let text = set_key(&text, WIDGET, "anchor", place);
                    crate::appearance::write(&widgets::path(&home), &text).map(|()| String::new())
                });
            }
            rows.push(settings_row(&tr!("Its place"), "", menu));
        }
        settings_section(
            &tr!("Where it shows"),
            &tr!(
                "The bar shows what plays while the plugin is on. Its place there is on the Bar page."
            ),
            rows,
        )
    }

    fn players(&mut self, work: &Work, state: &State) -> Element {
        let mut apps = state.open.clone();
        for app in &state.config.ignore {
            if !apps.iter().any(|(open, _)| open == app) {
                apps.push((app.clone(), app.clone()));
            }
        }
        let mut rows = Vec::new();
        for (app, name) in apps {
            let was = !state.config.ignore.contains(&app);
            let mut on = was;
            let toggle = switch(&format!("music-player {app}"), &mut on);
            if on != was {
                self.change(work, Change::Show(app, on));
            }
            rows.push(settings_row(&name, "", toggle));
        }
        if rows.is_empty() {
            rows.push(settings_row(
                &tr!("No player is open"),
                &tr!("Play something and it shows up here."),
                muted(""),
            ));
        }
        settings_section(
            &tr!("Players"),
            &tr!(
                "Music apps, and browsers with the video or song they play. The media keys skip the ones that are off."
            ),
            rows,
        )
    }

    fn spotify(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin, state: &State) -> Element {
        let mut rows = Vec::new();
        if state.installed {
            rows.push(settings_row(
                &tr!("The Spotify app"),
                &tr!("It works in the bar without an account here."),
                badge(&tr!("Installed"), Tone::Success),
            ));
        } else {
            let install = btn(&tr!("Install"), Variant::Outline, Size::Md)
                .id("music-install")
                .disabled(self.applying.is_some());
            if install.clicked() {
                self.notice = None;
                self.applying = Some(admin.ask(tr!("Install Spotify."), |sudo| {
                    let pacman = ["/usr/bin/pacman", "-S", "--needed", "--noconfirm", LAUNCHER];
                    let command = tess_plugins::fresh(&pacman);
                    let words: Vec<&str> = command.iter().map(String::as_str).collect();
                    let (program, arguments) = words.split_first().expect("a command");
                    sudo.run(program, arguments)?;
                    Ok(tr!(
                        "Open Spotify from the launcher. It downloads the app the first time."
                    ))
                }));
            }
            rows.push(settings_row(
                &tr!("The Spotify app"),
                &tr!("It works in the bar without an account here."),
                install,
            ));
        }
        if state.connected {
            let leave = btn(&tr!("Disconnect"), Variant::Outline, Size::Md).id("music-disconnect");
            if leave.clicked() {
                let client = state.config.client_id.clone();
                self.run(work, "Disconnecting…", move || {
                    spotify::disconnect(&client).map(|()| String::new())
                });
            }
            rows.push(settings_row(
                &tr!("Your account"),
                &tr!(
                    "Your playlists, liked songs, search and devices are in the popup of the bar."
                ),
                row()
                    .gap(12.0)
                    .align_center()
                    .child(badge(&tr!("Connected"), Tone::Success))
                    .child(leave),
            ));
            return settings_section(&tr!("Spotify"), "", rows);
        }
        let open = btn(&tr!("Open"), Variant::Outline, Size::Md).id("music-dashboard");
        if open.clicked() {
            self.run(work, "Opening Spotify's page…", || {
                show_page(spotify::DASHBOARD);
                Ok(String::new())
            });
        }
        rows.push(settings_row(
            &tr!("1. Make an app on Spotify's page"),
            &tr!("For playlists, search and devices in the bar. Any name will do. It takes Spotify Premium."),
            open,
        ));
        let copy = btn(&tr!("Copy"), Variant::Outline, Size::Md).id("music-redirect");
        if copy.clicked() {
            cx.set_clipboard(spotify::REDIRECT);
        }
        rows.push(settings_row(
            &tr!("2. Give it this redirect URI, and choose Web API"),
            spotify::REDIRECT,
            copy,
        ));
        self.client.placeholder = tr!("32 digits and letters");
        rows.push(settings_row(
            &tr!("3. Paste its client ID"),
            &tr!("It is on the page of the app, under Settings."),
            text_field(&mut self.client).width(240.0),
        ));
        let client = self.client.text.trim().to_lowercase();
        let connect = btn(&tr!("Connect"), Variant::Primary, Size::Md)
            .id("music-connect")
            .disabled(!config::is_client_id(&client) || self.action.is_some());
        if connect.clicked() {
            let home = work.home.clone();
            self.run(
                work,
                "Waiting for you to agree in your browser…",
                move || {
                    if let Some(home) = home {
                        let mut config = Config::load();
                        config.client_id.clone_from(&client);
                        config.save(&home)?;
                    }
                    spotify::connect(&client, show_page)?;
                    Ok(tr!("Your playlists are in the popup of the bar."))
                },
            );
        }
        rows.push(settings_row(
            &tr!("4. Connect"),
            &tr!("It opens your browser, where you agree. The sign-in stays in this computer's keyring."),
            connect,
        ));
        settings_section(&tr!("Spotify"), "", rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_is_hidden_once_and_comes_back() {
        let mut config = Config::default();
        for _ in 0..2 {
            Change::Show("firefox".into(), false).apply(&mut config);
        }
        assert_eq!(config.ignore, ["firefox"]);
        Change::Show("firefox".into(), true).apply(&mut config);
        assert!(config.ignore.is_empty());
    }

    #[test]
    fn the_widget_has_a_place_while_it_is_on() {
        assert_eq!(anchor("[bar]\n"), None);
        assert_eq!(anchor("[music]\nenabled = false\nanchor = top\n"), None);
        assert_eq!(anchor("[music]\nanchor = top\n").as_deref(), Some("top"));
    }

    #[test]
    fn an_app_with_two_players_is_listed_once() {
        let twice = [Player::sample(), Player::sample()].concat();
        assert_eq!(apps(twice).len(), apps(Player::sample()).len());
    }
}
