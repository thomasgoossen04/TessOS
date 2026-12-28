//! Fan control: what the owner chose for each fan ([`config`]), the speeds that follow from it
//! ([`engine`]), and the fans and temperatures of this computer ([`hardware`], [`nvidia`]).
//! The service `tess-fans` drives the fans with it, and the Fans page shows and changes it. See
//! `docs/settings/fans.md`.

pub mod config;
pub mod engine;
pub mod hardware;
mod nvidia;

use g1::ipc::{Conn, Message};
use g1::uic::tr;

pub use config::{Combine, Condition, Config, Curve, Fan, Mode, Point};
pub use hardware::{FanReading, Kind, Readings, Sensor};

/// What the owner chose, as JSON.
pub const FILE: &str = "/etc/tessos/fans.json";
/// Where the service takes [`Request`]s, from root and the group `wheel`.
pub const SOCKET: &str = "/run/tess-fans/socket";
/// What the service has to say about each fan, for the page: a fan's id, a tab and a sentence.
pub const TROUBLE: &str = "/run/tess-fans/trouble";
/// Exists while the service runs every fan it controls at full speed.
pub const HOT: &str = "/run/tess-fans/hot";
/// How long a fan runs at full speed to be found.
pub const FIND_SECONDS: u64 = 5;

/// Answered with `Result<(), String>`.
#[derive(Debug, Message)]
pub enum Request {
    /// Save a [`Config`], written as JSON, and follow it.
    Set(String),
    /// Run the fan with this id at full speed for [`FIND_SECONDS`].
    Find(String),
}

/// Has the service carry out `request`.
pub fn ask(request: &Request) -> Result<(), String> {
    Conn::connect(SOCKET)
        .and_then(|conn| conn.request::<_, Result<(), String>>(request))
        .map_err(|e| {
            tr!(
                "Fan control can't be reached: {e}. Only administrators can change the fans.",
                e = e
            )
        })?
}
