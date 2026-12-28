//! The part of the media popup for owners who connected Spotify: playlists, liked songs, search and
//! devices. A thread makes the requests.

use super::{caption, glyph, note};
use g1::ui::{Align, Element, TextField, Waker, column, label, row, scroll_y};
use g1::uic::{ThemeColors, UiIcon, current_theme, segmented, text_field, tr};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use tess_music::spotify::{self, Device, Error, Item, Kind};
use tess_music::{Config, Track, ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Playlists,
    Liked,
    Search,
    Devices,
}

const TABS: [Tab; 4] = [Tab::Playlists, Tab::Liked, Tab::Search, Tab::Devices];

fn tab_label(tab: Tab) -> String {
    match tab {
        Tab::Playlists => tr!("Playlists"),
        Tab::Liked => tr!("Liked"),
        Tab::Search => tr!("Search"),
        Tab::Devices => tr!("Devices"),
    }
}

enum Ask {
    Items(Tab, String),
    Devices,
    Play(Vec<Item>, usize),
    Transfer(Device),
    IsLiked(String),
    Like(String, bool),
}

enum Got {
    Connected,
    Items(Tab, Result<Vec<Item>, Error>),
    Devices(Result<Vec<Device>, Error>),
    Did(Result<(), Error>),
    Liked(String, bool),
}

fn answer(ask: Ask) -> Got {
    match ask {
        Ask::Items(tab, words) => Got::Items(
            tab,
            match tab {
                Tab::Playlists => spotify::playlists(),
                Tab::Liked => spotify::liked(),
                Tab::Search => spotify::search(&words),
                Tab::Devices => Ok(Vec::new()),
            },
        ),
        Ask::Devices => Got::Devices(spotify::devices()),
        Ask::Play(list, at) => Got::Did(spotify::play(&list, at)),
        Ask::Transfer(device) => Got::Did(spotify::transfer(&device)),
        // Without an answer the heart is empty, which is no reason for a message.
        Ask::IsLiked(uri) => {
            let liked = spotify::is_liked(&uri).unwrap_or(false);
            Got::Liked(uri, liked)
        }
        Ask::Like(uri, like) => match spotify::like(&uri, like) {
            Ok(()) => Got::Liked(uri, like),
            Err(e) => Got::Did(Err(e)),
        },
    }
}

#[derive(Default)]
pub(super) struct SpotifyPanel {
    /// Whether the owner connected it; without that nothing of it shows.
    connected: bool,
    asks: Option<Sender<Ask>>,
    answers: Option<Receiver<Got>>,
    /// The tab that is open, if any.
    tab: Option<Tab>,
    /// What each tab listed, kept while the popup is open.
    items: Vec<(Tab, Vec<Item>)>,
    devices: Option<Vec<Device>>,
    waiting: bool,
    said: String,
    query: TextField,
    /// The song that was asked about, and whether the owner likes it.
    song: String,
    liked: Option<bool>,
}

fn open_page(page: &str) {
    if page.starts_with("https://open.spotify.com/") {
        let command = Command::new("xdg-open")
            .arg(page)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = command {
            std::thread::spawn(move || drop(child.wait()));
        }
    }
}

impl SpotifyPanel {
    pub(super) fn start(&mut self, waker: Waker, simulate: bool) {
        self.query = TextField::default();
        if simulate {
            self.connected = true;
            let item = |kind, name: &str, detail: &str| Item {
                kind,
                uri: format!("spotify:sample:{name}"),
                name: name.into(),
                detail: detail.into(),
                page: String::new(),
            };
            self.items = vec![
                (
                    Tab::Playlists,
                    vec![
                        item(Kind::Playlist, "A playlist", "You"),
                        item(Kind::Playlist, "Another one", "A friend"),
                    ],
                ),
                (Tab::Liked, vec![item(Kind::Track, "Song title", "Artist")]),
            ];
            self.devices = Some(vec![Device {
                id: "1".into(),
                name: "This computer".into(),
                active: true,
            }]);
            return;
        }
        let (asks, asked) = mpsc::channel();
        let (answers, got) = mpsc::channel();
        std::thread::spawn(move || {
            if !spotify::connected(&Config::load().client_id) {
                return;
            }
            if answers.send(Got::Connected).is_err() {
                return;
            }
            waker.wake();
            while let Ok(ask) = asked.recv() {
                if answers.send(answer(ask)).is_err() {
                    return;
                }
                waker.wake();
            }
        });
        self.asks = Some(asks);
        self.answers = Some(got);
    }

    fn ask(&mut self, ask: Ask) {
        if let Some(asks) = &self.asks {
            self.waiting |= !matches!(ask, Ask::IsLiked(_) | Ask::Like(..));
            self.said.clear();
            let _ = asks.send(ask);
        }
    }

    fn poll(&mut self) {
        while let Some(got) = self.answers.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let error = match got {
                Got::Connected => {
                    self.connected = true;
                    continue;
                }
                Got::Liked(uri, liked) => {
                    if uri == self.song {
                        self.liked = Some(liked);
                    }
                    continue;
                }
                Got::Items(tab, Ok(items)) => {
                    self.items.retain(|(of, _)| *of != tab);
                    self.items.push((tab, items));
                    None
                }
                Got::Devices(Ok(devices)) => {
                    self.devices = Some(devices);
                    None
                }
                Got::Did(Ok(())) => None,
                Got::Items(_, Err(e)) | Got::Devices(Err(e)) | Got::Did(Err(e)) => Some(e),
            };
            self.waiting = false;
            if let Some(error) = error {
                self.said = error.to_string();
            }
        }
    }

    /// The heart for a song of Spotify's.
    pub(super) fn like(&mut self, track: &Track, colors: &ThemeColors) -> Option<Element> {
        self.poll();
        if !self.connected {
            return None;
        }
        let uri = spotify::uri(track)?;
        if uri != self.song {
            self.song.clone_from(&uri);
            self.liked = None;
            self.ask(Ask::IsLiked(uri.clone()));
        }
        let liked = self.liked == Some(true);
        let color = if liked { colors.accent } else { colors.muted };
        let heart = ui::control("spotify-like", UiIcon::Heart, 34.0, color, false, colors);
        if heart.clicked() && self.liked.is_some() {
            self.ask(Ask::Like(uri, !liked));
        }
        Some(heart)
    }

    fn open(&mut self, tab: Tab) {
        self.said.clear();
        if self.tab == Some(tab) {
            self.tab = None;
            return;
        }
        self.tab = Some(tab);
        match tab {
            // Devices come and go.
            Tab::Devices => self.ask(Ask::Devices),
            Tab::Search => {}
            tab if self.items.iter().any(|(of, _)| *of == tab) => {}
            tab => self.ask(Ask::Items(tab, String::new())),
        }
    }

    fn list(&mut self, tab: Tab, colors: &ThemeColors) -> Element {
        let items = self.items.iter().find(|(of, _)| *of == tab);
        let items = items.map(|(_, items)| items.clone()).unwrap_or_default();
        let mut list = scroll_y("spotify-items").max_height(260.0).gap(1.0);
        for (i, item) in items.iter().enumerate() {
            let icon = match item.kind {
                Kind::Track => UiIcon::Music,
                Kind::Album => UiIcon::CircleDot,
                Kind::Playlist => UiIcon::Layers,
            };
            let id = format!("spotify-item-{i}");
            // Spotify asks for a way from each item to its page.
            let page = ui::control(
                &format!("{id}-page"),
                UiIcon::ExternalLink,
                26.0,
                colors.muted,
                false,
                colors,
            );
            let line = |text: &str, size: f32| label(text.to_owned()).text_size(size).truncate();
            let entry = row()
                .id(id.as_str())
                .interactive()
                .align(Align::Center)
                .gap(10.0)
                .padding_xy(8.0, 5.0)
                .rounded(current_theme().style.radius.min(8.0))
                .hover_background(colors.text.with_alpha(0.08))
                .child(glyph(icon, 16.0, colors.muted))
                .child(
                    column()
                        .grow(1.0)
                        .shrink(1.0)
                        .min_width(0.0)
                        .gap(1.0)
                        .child(line(&item.name, 13.0).text_color(colors.text))
                        .child(line(&item.detail, 12.0).text_color(colors.muted)),
                )
                .child(page.clone());
            if page.clicked() {
                open_page(&item.page);
            } else if entry.clicked() {
                self.ask(Ask::Play(items.clone(), i));
            }
            list = list.child(entry);
        }
        list
    }

    fn device_list(&mut self, colors: &ThemeColors) -> Element {
        let mut list = column().gap(1.0);
        let devices = self.devices.clone().unwrap_or_default();
        if devices.is_empty() && !self.waiting {
            return list.child(caption(&tr!("Spotify isn't open on any device."), colors));
        }
        for (i, device) in devices.iter().enumerate() {
            let (icon, color) = if device.active {
                (UiIcon::CheckCircle, colors.accent)
            } else {
                (UiIcon::Speaker, colors.muted)
            };
            let entry = super::menu_row(
                &format!("spotify-device-{i}"),
                Some(glyph(icon, 16.0, color)),
                &device.name,
                colors.text,
                colors,
            );
            if entry.clicked() && !device.active {
                for other in self.devices.iter_mut().flatten() {
                    other.active = other.id == device.id;
                }
                self.ask(Ask::Transfer(device.clone()));
            }
            list = list.child(entry);
        }
        list
    }

    /// The section, for owners who connected Spotify.
    pub(super) fn render(&mut self, colors: &ThemeColors) -> Option<Element> {
        self.poll();
        if !self.connected {
            return None;
        }
        let labels = TABS.map(tab_label);
        let names: [&str; 4] = std::array::from_fn(|i| labels[i].as_str());
        // No tab is open at first, which is one past the last.
        let active = TABS.iter().position(|tab| Some(*tab) == self.tab);
        let tabs = segmented("spotify-tabs", &names, active.unwrap_or(TABS.len()));
        if let Some(tab) = tabs.selected().and_then(|i| TABS.get(i)) {
            self.open(*tab);
        }
        let mut body = column()
            .gap(10.0)
            .child(caption("Spotify", colors))
            .child(tabs);
        match self.tab {
            None => {}
            Some(Tab::Devices) => body = body.child(self.device_list(colors)),
            Some(tab) => {
                if tab == Tab::Search {
                    self.query.placeholder = tr!("Songs, albums and playlists");
                    let field = text_field(&mut self.query);
                    if field.submitted() && !self.query.text.trim().is_empty() {
                        let words = self.query.text.trim().to_owned();
                        self.ask(Ask::Items(Tab::Search, words));
                    }
                    body = body.child(field);
                }
                body = body.child(self.list(tab, colors));
            }
        }
        if !self.said.is_empty() {
            body = body.child(note(&self.said, colors));
        } else if self.waiting {
            body = body.child(caption(&tr!("Asking Spotify…"), colors));
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{Cx, MouseButton, Point, Size, Theme, Ui, View};

    struct Panel(SpotifyPanel);

    impl View for Panel {
        fn render(&mut self, _: &mut Cx) -> Element {
            let colors = current_theme().colors();
            self.0.render(&colors).unwrap_or_else(column).width(316.0)
        }
    }

    #[test]
    fn nothing_shows_until_spotify_is_connected() {
        assert!(
            SpotifyPanel::default()
                .render(&current_theme().colors())
                .is_none()
        );
    }

    #[test]
    fn a_tab_lists_what_can_be_played() {
        let mut panel = Panel(SpotifyPanel::default());
        panel.0.start(Waker::new(|| {}), true);
        let (asks, asked) = mpsc::channel();
        panel.0.asks = Some(asks);
        panel.0.open(Tab::Playlists);
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(316.0, 400.0);
        for _ in 0..2 {
            ui.frame(&mut panel, size, 1.0, 0.016);
        }
        let rect = ui.rect_of("spotify-item-1").expect("a playlist");
        let at = Point::new(rect.x + 60.0, rect.y + rect.height / 2.0);
        ui.push_event(g1::ui::InputEvent::MouseMoved(at));
        ui.push_event(g1::ui::InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(g1::ui::InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..2 {
            ui.frame(&mut panel, size, 1.0, 0.016);
        }
        assert!(matches!(asked.try_recv(), Ok(Ask::Play(list, 1)) if list.len() == 2));
        panel.0.open(Tab::Playlists);
        assert_eq!(panel.0.tab, None);
    }
}
