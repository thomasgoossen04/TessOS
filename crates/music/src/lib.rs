//! What plays in every program of the session, for the bar, the media keys, the lock screen and the
//! widget. Programs say it themselves over MPRIS, the D-Bus interface of media players.

pub mod art;
pub mod config;
pub mod feed;
pub mod players;
pub mod spotify;
pub mod ui;
pub mod volume;

pub use config::Config;
pub use feed::Feed;
pub use players::{Command, Player, Repeat, Status, Track};
