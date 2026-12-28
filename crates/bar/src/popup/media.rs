//! The popup of the `media` module: the player with its picture, place, controls and volume, the
//! other players, and Spotify for who connected it.

use super::spotify::SpotifyPanel;
use super::{Outcome, caption, glyph, note, percent};
use crate::hypr;
use g1::ui::{Align, Cx, Element, Justify, Waker, column, div, label, row};
use g1::uic::{ThemeColors, UiIcon, current_theme, slider, tr};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use tess_music::feed::clock;
use tess_music::{Command, Feed, Player, Repeat, art, ui, volume};

/// The width of the panel's contents.
const WIDTH: f32 = 316.0;

enum Ask {
    Read(Player),
    Set(Player, f32),
}

/// The volume of the player with this bus name, if it has a stream.
type Level = (String, Option<f32>);

/// Reads and sets volumes in order. Of the changes waiting together only the last one is made.
fn volume_worker(asks: Receiver<Ask>, answers: Sender<Level>, waker: Waker) {
    while let Ok(mut ask) = asks.recv() {
        while let Ok(later) = asks.try_recv() {
            if let (Ask::Set(player, level), Ask::Read(_)) = (&ask, &later) {
                volume::set(player, *level);
            }
            ask = later;
        }
        match ask {
            Ask::Set(player, level) => volume::set(&player, level),
            Ask::Read(player) => {
                let level = volume::read(&player);
                if answers.send((player.bus, level)).is_err() {
                    return;
                }
                waker.wake();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct MediaPanel {
    feed: Feed,
    /// The player chosen from the others, by its bus name.
    chosen: Option<String>,
    volumes: Option<(Sender<Ask>, Receiver<Level>)>,
    /// The player and status the volume was read for.
    volume_of: (String, bool),
    volume: Option<f32>,
    /// Where the slider is dragged to, until it is let go.
    seek: Option<f32>,
    error: String,
    spotify: SpotifyPanel,
}

fn shown<'a>(players: &'a [Player], chosen: Option<&str>) -> Option<&'a Player> {
    players
        .iter()
        .find(|player| Some(player.bus.as_str()) == chosen)
        .or(players.first())
}

impl MediaPanel {
    pub(super) fn start(&mut self, waker: Waker, simulate: bool) {
        self.spotify.start(waker.clone(), simulate);
        if simulate {
            self.feed = Feed::sample();
            self.volume = Some(0.65);
            return;
        }
        self.feed = Feed::start(waker.clone(), 640);
        let (asks, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        std::thread::spawn(move || volume_worker(asked, answer, waker));
        self.volumes = Some((asks, answers));
    }

    fn poll(&mut self) {
        let chosen = self.chosen.as_deref();
        self.feed.poll(|players| shown(players, chosen));
        if let Some(error) = self.feed.error() {
            self.error = error;
        }
        let Some((asks, answers)) = &self.volumes else {
            return;
        };
        while let Ok((bus, level)) = answers.try_recv() {
            // A paused player may have no stream, and keeps the volume it had.
            if bus == self.volume_of.0 && level.is_some() {
                self.volume = level;
            }
        }
        if let Some(player) = shown(&self.feed.players, chosen) {
            let now = (player.bus.clone(), player.playing());
            if now != self.volume_of {
                if now.0 != self.volume_of.0 {
                    self.volume = None;
                }
                self.volume_of = now;
                let _ = asks.send(Ask::Read(player.clone()));
            }
        }
    }

    fn head(&self, player: &Player, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        let open = ui::control(
            "media-open",
            UiIcon::ExternalLink,
            28.0,
            colors.muted,
            false,
            colors,
        );
        if open.clicked() {
            if self.feed.live() {
                let player = player.clone();
                // The popup's process lasts until it has animated out.
                std::thread::spawn(move || hypr::show_player(&player));
            }
            outcome.close = true;
        }
        row()
            .align(Align::Center)
            .gap(8.0)
            .child(caption(&player.name, colors))
            .child(g1::ui::spacer())
            .child(open)
    }

    /// The picture and what plays: beside each other for a cover, below each other for a video.
    fn track(&self, player: &Player, colors: &ThemeColors) -> Element {
        let radius = current_theme().style.radius.min(12.0);
        let line = |text: &str, size: f32| label(text.to_owned()).text_size(size);
        let track = &player.track;
        let from: Vec<&str> = [track.artist.as_str(), track.album.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        let title = line(&track.title, 16.0).medium().text_color(colors.text);
        let from = line(&from.join(" · "), 13.0)
            .text_color(colors.muted)
            .truncate();
        let picture = self.feed.picture();
        if picture.is_some_and(art::is_wide) {
            let height = WIDTH * 9.0 / 16.0;
            return column()
                .gap(10.0)
                .child(ui::cover(picture, WIDTH, height, radius, colors))
                .child(column().gap(3.0).child(title.truncate()).child(from));
        }
        row()
            .gap(14.0)
            .align(Align::Center)
            .child(ui::cover(picture, 92.0, 92.0, radius, colors))
            .child(
                column()
                    .width(WIDTH - 106.0)
                    .max_height(92.0)
                    .clip()
                    .gap(4.0)
                    .child(title)
                    .child(from),
            )
    }

    fn place(&mut self, cx: &mut Cx, player: &Player, colors: &ThemeColors) -> Option<Element> {
        let length = player.track.length?;
        let whole = length.as_secs_f32();
        let mut at = self.seek.unwrap_or(player.position().as_secs_f32());
        let at_time = |at: f32| clock(Duration::from_secs_f32(at.clamp(0.0, whole)));
        let time = |text: String| caption(&text, colors);
        if player.playing() {
            cx.request_redraw_after(Duration::from_millis(500));
        }
        if !player.can_seek {
            let bar = g1::uic::progress_bar(at / whole, g1::uic::Tone::Accent).grow(1.0);
            return Some(
                row()
                    .gap(10.0)
                    .align(Align::Center)
                    .child(time(at_time(at)))
                    .child(bar)
                    .child(time(clock(length))),
            );
        }
        let bar = slider("media-seek", &mut at, 0.0, whole).grow(1.0);
        if bar.changed() {
            self.seek = Some(at);
        }
        if !cx.mouse_down()
            && let Some(to) = self.seek.take()
        {
            let to = Duration::from_secs_f32(to.clamp(0.0, whole));
            self.feed.send(player, Command::Seek(to));
            // Until the player says where it is.
            for other in &mut self.feed.players {
                if other.bus == player.bus {
                    (other.position, other.read) = (to, Instant::now());
                }
            }
        }
        Some(
            row()
                .gap(10.0)
                .align(Align::Center)
                .child(time(at_time(at)))
                .child(bar)
                .child(time(clock(length))),
        )
    }

    fn controls(&mut self, player: &Player, colors: &ThemeColors) -> Element {
        let mut buttons = row().align(Align::Center).justify(Justify::Center).gap(8.0);
        let lit = |on: bool| if on { colors.accent } else { colors.muted };
        let play = if player.playing() {
            UiIcon::Pause
        } else {
            UiIcon::Play
        };
        let shuffle = player.shuffle.map(|on| {
            let command = Command::Shuffle(!on);
            ("media-shuffle", UiIcon::Shuffle, 34.0, lit(on), command)
        });
        let previous = player.can_previous.then_some((
            "media-previous",
            UiIcon::SkipBack,
            38.0,
            colors.text,
            Command::Previous,
        ));
        let main = Some(("media-play", play, 44.0, colors.text, Command::PlayPause));
        let next = player.can_next.then_some((
            "media-next",
            UiIcon::SkipForward,
            38.0,
            colors.text,
            Command::Next,
        ));
        let repeat = player.repeat.map(|repeat| {
            let color = lit(repeat != Repeat::Off);
            let command = Command::Repeat(repeat.next());
            ("media-repeat", UiIcon::Repeat, 34.0, color, command)
        });
        for (id, icon, size, color, command) in [shuffle, previous, main, next, repeat]
            .into_iter()
            .flatten()
        {
            let filled = command == Command::PlayPause;
            let button = ui::control(id, icon, size, color, filled, colors);
            if button.clicked() {
                self.error.clear();
                self.feed.send(player, command);
            }
            buttons = buttons.child(button);
            if id == "media-repeat" && player.repeat == Some(Repeat::One) {
                buttons = buttons.child(caption("1", colors));
            }
        }
        if let Some(like) = self.spotify.like(&player.track, colors) {
            buttons = buttons.child(like);
        }
        buttons
    }

    fn volume(&mut self, player: &Player, colors: &ThemeColors) -> Option<Element> {
        let mut level = self.volume?;
        let bar = slider("media-volume", &mut level, 0.0, 1.0).grow(1.0);
        if bar.changed() {
            self.volume = Some(level);
            if let Some((asks, _)) = &self.volumes {
                let _ = asks.send(Ask::Set(player.clone(), level));
            }
        }
        Some(
            row()
                .align(Align::Center)
                .gap(10.0)
                .child(glyph(UiIcon::Volume, 16.0, colors.muted))
                .child(bar)
                .child(percent(level * 100.0, colors)),
        )
    }

    fn others(&mut self, player: &Player, colors: &ThemeColors) -> Option<Element> {
        let others: Vec<Player> = self
            .feed
            .players
            .iter()
            .filter(|other| other.bus != player.bus)
            .cloned()
            .collect();
        if others.is_empty() {
            return None;
        }
        let mut list = column().gap(4.0).child(caption(&tr!("Also open"), colors));
        let radius = current_theme().style.radius.min(10.0);
        for (i, other) in others.iter().enumerate() {
            let icon = if other.playing() {
                UiIcon::Pause
            } else {
                UiIcon::Play
            };
            let id = format!("media-other-{i}");
            let play = ui::control(
                &format!("{id}-play"),
                icon,
                30.0,
                colors.text,
                false,
                colors,
            );
            let status = if other.playing() {
                tr!("{name} · playing", name = other.name)
            } else {
                tr!("{name} · paused", name = other.name)
            };
            let line = |text: String, size: f32| label(text).text_size(size).truncate();
            let entry = row()
                .id(id.as_str())
                .interactive()
                .align(Align::Center)
                .gap(8.0)
                .padding_xy(10.0, 6.0)
                .rounded(radius)
                .background(colors.text.with_alpha(0.05))
                .hover_background(colors.text.with_alpha(0.09))
                .child(
                    column()
                        .grow(1.0)
                        .shrink(1.0)
                        .min_width(0.0)
                        .gap(2.0)
                        .child(line(other.track.title.clone(), 13.0).text_color(colors.text))
                        .child(line(status, 12.0).text_color(colors.muted)),
                )
                .child(play.clone());
            if play.clicked() {
                self.feed.send(other, Command::PlayPause);
            }
            if play.clicked() || entry.clicked() {
                self.chosen = Some(other.bus.clone());
                self.seek = None;
                self.error.clear();
            }
            list = list.child(entry);
        }
        Some(list)
    }

    pub(super) fn render(
        &mut self,
        cx: &mut Cx,
        colors: &ThemeColors,
        outcome: &mut Outcome,
    ) -> Element {
        self.poll();
        let mut body = column().gap(14.0);
        let player = shown(&self.feed.players, self.chosen.as_deref()).cloned();
        if let Some(player) = &player {
            body = body
                .child(self.head(player, colors, outcome))
                .child(self.track(player, colors));
            if let Some(place) = self.place(cx, player, colors) {
                body = body.child(place);
            }
            body = body.child(self.controls(player, colors));
            if let Some(volume) = self.volume(player, colors) {
                body = body.child(volume);
            }
            if !self.error.is_empty() {
                body = body.child(note(&self.error, colors));
            }
            if let Some(others) = self.others(player, colors) {
                body = body.child(others);
            }
        } else {
            body = body.child(caption(&tr!("Nothing is playing."), colors));
        }
        if let Some(spotify) = self.spotify.render(colors) {
            body = body
                .child(div().height(1.0).background(colors.line))
                .child(spotify);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_player_shows_until_it_is_gone() {
        let mut players = Player::sample();
        let video = players[1].bus.clone();
        assert_eq!(
            shown(&players, None).map(|p| p.name.as_str()),
            Some("Spotify")
        );
        let chosen = shown(&players, Some(&video)).map(|p| p.name.as_str());
        assert_eq!(chosen, Some("Firefox"));
        players.pop();
        let left = shown(&players, Some(&video)).map(|p| p.name.as_str());
        assert_eq!(left, Some("Spotify"));
    }
}
