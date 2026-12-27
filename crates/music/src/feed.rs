//! The players and the picture of the current one for an interface, kept up to date by threads that
//! wake it.

use crate::{Command, Player, art, players};
use g1::ui::{Image, Waker};
use std::sync::mpsc::{Receiver, Sender, channel};

type Picture = (String, Option<Image>);

#[derive(Default)]
pub struct Feed {
    pub players: Vec<Player>,
    players_in: Option<Receiver<Vec<Player>>>,
    pictures_in: Option<Receiver<Picture>>,
    wanted: Option<Sender<String>>,
    /// The address asked for last, and the picture that came of it.
    asked: String,
    picture: Option<Image>,
    /// Sends the errors of commands.
    errors: Option<(Sender<String>, Receiver<String>)>,
    waker: Option<Waker>,
}

impl Feed {
    /// One that shows samples and changes nothing.
    pub fn sample() -> Feed {
        Feed {
            players: Player::sample(),
            ..Feed::default()
        }
    }

    /// Starts to follow the players, with pictures of at most `size` pixels.
    pub fn start(waker: Waker, size: u32) -> Feed {
        let (send_players, players_in) = channel();
        let wake = waker.clone();
        std::thread::spawn(move || {
            players::watch(|players| {
                let sent = send_players.send(players).is_ok();
                wake.wake();
                sent
            });
        });
        let (wanted, addresses) = channel::<String>();
        let (send_picture, pictures_in) = channel();
        let wake = waker.clone();
        std::thread::spawn(move || {
            while let Ok(mut address) = addresses.recv() {
                // Skipping through songs only needs the picture of the last one.
                while let Ok(later) = addresses.try_recv() {
                    address = later;
                }
                let image = art::load(&address, size);
                if send_picture.send((address, image)).is_err() {
                    return;
                }
                wake.wake();
            }
        });
        Feed {
            players_in: Some(players_in),
            pictures_in: Some(pictures_in),
            wanted: Some(wanted),
            errors: Some(channel()),
            waker: Some(waker),
            ..Feed::default()
        }
    }

    /// Takes in what the threads found. Call it each frame, with the player whose picture shows.
    pub fn poll(&mut self, shown: impl Fn(&[Player]) -> Option<&Player>) {
        while let Some(players) = self.players_in.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.players = players;
        }
        let address = shown(&self.players).map_or("", |player| player.track.art.as_str());
        if address != self.asked {
            self.asked = address.to_owned();
            self.picture = None;
            if !address.is_empty()
                && let Some(wanted) = &self.wanted
            {
                drop(wanted.send(address.to_owned()));
            }
        }
        while let Some((address, image)) =
            self.pictures_in.as_ref().and_then(|rx| rx.try_recv().ok())
        {
            if address == self.asked {
                self.picture = image;
            }
        }
    }

    pub fn current(&self) -> Option<&Player> {
        self.players.first()
    }

    pub fn picture(&self) -> Option<&Image> {
        self.picture.as_ref()
    }

    /// Whether it follows the real players.
    pub fn live(&self) -> bool {
        self.waker.is_some()
    }

    /// Gives a player a command on a thread. What it does shows once the player says so.
    pub fn send(&self, player: &Player, command: Command) {
        let (Some((errors, _)), Some(waker)) = (&self.errors, &self.waker) else {
            return;
        };
        let (player, errors, waker) = (player.clone(), errors.clone(), waker.clone());
        std::thread::spawn(move || {
            if let Err(error) = players::send(&player, command) {
                drop(errors.send(error));
                waker.wake();
            }
        });
    }

    /// Why the last command failed, once.
    pub fn error(&self) -> Option<String> {
        self.errors.as_ref()?.1.try_iter().last()
    }
}

/// `3:41`, or `1:02:09` from an hour on.
pub fn clock(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn times_have_hours_when_they_need_them() {
        assert_eq!(clock(Duration::from_secs(221)), "3:41");
        assert_eq!(clock(Duration::from_secs(9)), "0:09");
        assert_eq!(clock(Duration::from_secs(3729)), "1:02:09");
    }

    #[test]
    fn a_picture_of_another_song_is_not_shown() {
        let (pictures, pictures_in) = channel();
        let mut feed = Feed {
            pictures_in: Some(pictures_in),
            ..Feed::sample()
        };
        feed.players[0].track.art = "https://a/new.jpg".into();
        let image = Image::from_rgba(1, 1, vec![0; 4]);
        pictures
            .send(("https://a/old.jpg".into(), Some(image.clone())))
            .expect("sent");
        feed.poll(|players| players.first());
        assert!(feed.picture().is_none());
        pictures
            .send(("https://a/new.jpg".into(), Some(image)))
            .expect("sent");
        feed.poll(|players| players.first());
        assert!(feed.picture().is_some());
        assert!(!feed.live() && feed.error().is_none());
    }
}
