//! The media players on the session bus. `playerctld`, which D-Bus starts when it is asked, knows in
//! which order they were last used, so every program here agrees on which one is current.

use crate::Config;
use g1::dbus::{Connection, Error, Value};
use std::time::{Duration, Instant};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const DAEMON: &str = "org.mpris.MediaPlayer2.playerctld";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
/// How long one player may take to answer, so that one that hangs doesn't hold up the others.
const ANSWER: Duration = Duration::from_millis(800);
/// Players send several signals for one change, which are read together.
const SETTLE: Duration = Duration::from_millis(60);
const SETTLE_MOST: Duration = Duration::from_millis(300);
/// How often `music.conf` is looked at.
const CONFIG: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    Playing,
    Paused,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    fn name(self) -> &'static str {
        match self {
            Repeat::Off => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
    }

    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// A song or video. What the player doesn't say is empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The address of its cover or picture.
    pub art: String,
    pub url: String,
    pub length: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Its name on the bus.
    pub bus: String,
    /// What the owner calls it, such as `Spotify`.
    pub name: String,
    /// Its `.desktop` file, or the first part of its bus name.
    pub app: String,
    pub status: Status,
    pub track: Track,
    /// Where it was at `read`.
    pub position: Duration,
    pub read: Instant,
    pub rate: f64,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    pub can_raise: bool,
    /// `None` for a player that doesn't have it.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(Duration),
    Shuffle(bool),
    Repeat(Repeat),
    /// Shows its window.
    Raise,
}

impl Command {
    /// The commands a key or a script can give.
    pub fn parse(name: &str) -> Option<Command> {
        Some(match name {
            "play-pause" => Command::PlayPause,
            "play" => Command::Play,
            "pause" => Command::Pause,
            "stop" => Command::Stop,
            "next" => Command::Next,
            "previous" => Command::Previous,
            _ => return None,
        })
    }
}

impl Track {
    /// The artist, unless the title already names them, as those of many videos do.
    pub fn byline(&self) -> &str {
        let named = self
            .title
            .to_lowercase()
            .contains(&self.artist.to_lowercase());
        if named { "" } else { &self.artist }
    }
}

impl Player {
    pub fn playing(&self) -> bool {
        self.status == Status::Playing
    }

    /// Where it is now, which players only tell when they are asked.
    pub fn position(&self) -> Duration {
        let ahead = if self.playing() {
            self.read.elapsed().mul_f64(self.rate.clamp(0.0, 16.0))
        } else {
            Duration::ZERO
        };
        let now = self.position + ahead;
        self.track.length.map_or(now, |length| now.min(length))
    }

    pub fn sample() -> Vec<Player> {
        let song = Player {
            bus: format!("{PREFIX}spotify"),
            name: "Spotify".into(),
            app: "spotify".into(),
            status: Status::Playing,
            track: Track {
                id: "spotify:track:0000000000000000000000".into(),
                title: "Song title".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                length: Some(Duration::from_secs(221)),
                ..Track::default()
            },
            position: Duration::from_secs(84),
            read: Instant::now(),
            rate: 1.0,
            can_next: true,
            can_previous: true,
            can_seek: true,
            can_raise: true,
            shuffle: Some(true),
            repeat: Some(Repeat::Off),
        };
        let video = Player {
            bus: format!("{PREFIX}firefox.instance_1_1"),
            name: "Firefox".into(),
            app: "firefox".into(),
            status: Status::Paused,
            track: Track {
                title: "Video title".into(),
                artist: "Channel".into(),
                length: Some(Duration::from_secs(754)),
                ..Track::default()
            },
            shuffle: None,
            repeat: None,
            ..song.clone()
        };
        vec![song, video]
    }
}

fn unwrap(value: &Value) -> &Value {
    match value {
        Value::Variant(inner) => unwrap(inner),
        value => value,
    }
}

/// The entry `key` of an `a{sv}`.
fn entry<'a>(dict: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Array(_, entries) = unwrap(dict) else {
        return None;
    };
    entries.iter().find_map(|entry| match entry {
        Value::Entry(pair) if matches!(&pair.0, Value::String(name) if name == key) => {
            Some(unwrap(&pair.1))
        }
        _ => None,
    })
}

fn text(dict: &Value, key: &str) -> String {
    match entry(dict, key) {
        Some(Value::String(text) | Value::Path(text)) => text.trim().to_owned(),
        Some(Value::Array(_, items)) => {
            let names: Vec<&str> = items
                .iter()
                .filter_map(|item| match unwrap(item) {
                    Value::String(name) if !name.trim().is_empty() => Some(name.trim()),
                    _ => None,
                })
                .collect();
            names.join(", ")
        }
        _ => String::new(),
    }
}

fn flag(dict: &Value, key: &str) -> Option<bool> {
    match entry(dict, key) {
        Some(Value::Bool(flag)) => Some(*flag),
        _ => None,
    }
}

/// A time in microseconds, for which players use every type of number.
fn time(dict: &Value, key: &str) -> Option<Duration> {
    let micros = match entry(dict, key)? {
        Value::I64(n) => u64::try_from(*n).ok()?,
        Value::U64(n) => *n,
        Value::I32(n) => u64::try_from(*n).ok()?,
        Value::U32(n) => u64::from(*n),
        Value::F64(n) if *n >= 0.0 && *n < 1e15 => *n as u64,
        _ => return None,
    };
    Some(Duration::from_micros(micros))
}

/// `Mozilla firefox` is `Firefox` to its owner.
fn tidy_name(identity: &str, app: &str) -> String {
    let name = identity.strip_prefix("Mozilla ").unwrap_or(identity).trim();
    let name = if name.is_empty() { app } else { name };
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// A player from its properties of the two interfaces.
fn describe(bus: &str, root: &Value, player: &Value) -> Player {
    let short = bus.strip_prefix(PREFIX).unwrap_or(bus);
    let short = short.split('.').next().unwrap_or(short);
    let entry_name = text(root, "DesktopEntry");
    let app = if entry_name.is_empty() {
        short
    } else {
        entry_name.trim_end_matches(".desktop")
    }
    .to_lowercase();
    let nothing = Value::Array(String::new(), Vec::new());
    let metadata = entry(player, "Metadata").unwrap_or(&nothing);
    let mut artist = text(metadata, "xesam:artist");
    if artist.is_empty() {
        artist = text(metadata, "xesam:albumArtist");
    }
    let url = text(metadata, "xesam:url");
    let mut title = text(metadata, "xesam:title");
    if title.is_empty() {
        // Players of files leave it out when the file has no tags.
        let file = url.rsplit('/').next().unwrap_or_default();
        title = percent_decode(file).unwrap_or_else(|| file.to_owned());
    }
    Player {
        bus: bus.into(),
        name: tidy_name(&text(root, "Identity"), &app),
        app,
        status: match text(player, "PlaybackStatus").as_str() {
            "Playing" => Status::Playing,
            "Paused" => Status::Paused,
            _ => Status::Stopped,
        },
        track: Track {
            id: text(metadata, "mpris:trackid"),
            title,
            artist,
            album: text(metadata, "xesam:album"),
            art: text(metadata, "mpris:artUrl"),
            url,
            length: time(metadata, "mpris:length").filter(|length| !length.is_zero()),
        },
        position: time(player, "Position").unwrap_or_default(),
        read: Instant::now(),
        rate: match entry(player, "Rate") {
            Some(Value::F64(rate)) if *rate > 0.0 => *rate,
            _ => 1.0,
        },
        can_next: flag(player, "CanGoNext").unwrap_or(false),
        can_previous: flag(player, "CanGoPrevious").unwrap_or(false),
        can_seek: flag(player, "CanSeek").unwrap_or(false),
        can_raise: flag(root, "CanRaise").unwrap_or(false),
        shuffle: flag(player, "Shuffle"),
        repeat: match text(player, "LoopStatus").as_str() {
            "None" => Some(Repeat::Off),
            "Playlist" => Some(Repeat::All),
            "Track" => Some(Repeat::One),
            _ => None,
        },
    }
}

/// `%20` as a space; `None` when the result is not text.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

/// The ones that play come first, each group in the order `playerctld` has.
fn sort(players: &mut [Player]) {
    players.sort_by_key(|player| match player.status {
        Status::Playing => 0,
        Status::Paused => 1,
        Status::Stopped => 2,
    });
}

fn strings(value: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(_, items)) = value.map(unwrap) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::String(name) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// The names of the players, the last used one first.
fn names(bus: &mut Connection) -> Result<Vec<String>, Error> {
    let argument = |text: &str| Value::String(text.into());
    let recent = bus.call(
        DAEMON,
        PATH,
        PROPERTIES,
        "Get",
        &[
            argument("com.github.altdesktop.playerctld"),
            argument("PlayerNames"),
        ],
    );
    let mut names = strings(recent.ok().as_deref().and_then(<[Value]>::first));
    let reply = bus.call(BUS, "/org/freedesktop/DBus", BUS, "ListNames", &[])?;
    let all = strings(reply.first());
    names.retain(|name| all.contains(name));
    for name in all {
        if name.starts_with(PREFIX) && name != DAEMON && !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

fn read_with(bus: &mut Connection, config: &Config) -> Result<Vec<Player>, Error> {
    let mut players = Vec::new();
    for name in names(bus)? {
        let mut all = |interface: &str| {
            bus.call(
                &name,
                PATH,
                PROPERTIES,
                "GetAll",
                &[Value::String(interface.into())],
            )
            .ok()
            .and_then(|reply| reply.into_iter().next())
        };
        let (Some(root), Some(player)) = (all(ROOT), all(PLAYER)) else {
            continue;
        };
        let player = describe(&name, &root, &player);
        let shown = !player.track.title.is_empty() || player.status != Status::Stopped;
        if shown && !config.ignore.contains(&player.app) {
            players.push(player);
        }
    }
    sort(&mut players);
    Ok(players)
}

fn connect() -> Result<Connection, String> {
    let mut bus = Connection::session().map_err(|e| e.to_string())?;
    bus.call_timeout = ANSWER;
    Ok(bus)
}

/// The players that have something to show, the current one first. It blocks.
pub fn read(config: &Config) -> Result<Vec<Player>, String> {
    read_with(&mut connect()?, config).map_err(|e| e.to_string())
}

/// Calls `changed` with the players now and after each change, until it returns `false`. It blocks,
/// and connects again when the bus goes away.
pub fn watch(mut changed: impl FnMut(Vec<Player>) -> bool) {
    loop {
        match follow(&mut changed) {
            Ok(()) => return,
            Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
}

fn follow(changed: &mut impl FnMut(Vec<Player>) -> bool) -> Result<(), String> {
    let mut bus = connect()?;
    for rule in [
        format!("type='signal',path='{PATH}',interface='{PROPERTIES}'"),
        format!("type='signal',path='{PATH}',interface='{PLAYER}'"),
        format!("type='signal',sender='{BUS}',member='NameOwnerChanged',arg0namespace='{ROOT}'"),
    ] {
        bus.add_match(&rule).map_err(|e| e.to_string())?;
    }
    let mut config = Config::load();
    loop {
        let players = read_with(&mut bus, &config).map_err(|e| e.to_string())?;
        if !changed(players) {
            return Ok(());
        }
        loop {
            match bus.receive_timeout(CONFIG) {
                Ok(_) => break,
                Err(Error::Timeout) => {
                    let now = Config::load();
                    if now != config {
                        config = now;
                        break;
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        let since = Instant::now();
        while since.elapsed() < SETTLE_MOST {
            match bus.receive_timeout(SETTLE) {
                Ok(_) => {}
                Err(Error::Timeout) => break,
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// The process a bus name belongs to.
pub(crate) fn process(name: &str) -> Option<u32> {
    let reply = connect()
        .ok()?
        .call(
            BUS,
            "/org/freedesktop/DBus",
            BUS,
            "GetConnectionUnixProcessID",
            &[Value::String(name.into())],
        )
        .ok()?;
    match reply.first() {
        Some(Value::U32(pid)) => Some(*pid),
        _ => None,
    }
}

/// Whether `id` can be sent as an object path, which jumping to a place takes.
fn is_path(id: &str) -> bool {
    id.len() > 1
        && id.starts_with('/')
        && id[1..].split('/').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// Gives `player` a command. It blocks.
pub fn send(player: &Player, command: Command) -> Result<(), String> {
    let mut bus = connect()?;
    let micros = |time: Duration| i64::try_from(time.as_micros()).unwrap_or(i64::MAX);
    let set = |name: &str, value: Value| {
        (
            PROPERTIES,
            "Set",
            vec![
                Value::String(PLAYER.into()),
                Value::String(name.into()),
                Value::Variant(Box::new(value)),
            ],
        )
    };
    let (interface, member, body) = match command {
        Command::PlayPause => (PLAYER, "PlayPause", vec![]),
        Command::Play => (PLAYER, "Play", vec![]),
        Command::Pause => (PLAYER, "Pause", vec![]),
        Command::Stop => (PLAYER, "Stop", vec![]),
        Command::Next => (PLAYER, "Next", vec![]),
        Command::Previous => (PLAYER, "Previous", vec![]),
        Command::Raise => (ROOT, "Raise", vec![]),
        Command::Shuffle(on) => set("Shuffle", Value::Bool(on)),
        Command::Repeat(repeat) => set("LoopStatus", Value::String(repeat.name().into())),
        Command::Seek(to) if is_path(&player.track.id) => (
            PLAYER,
            "SetPosition",
            vec![Value::Path(player.track.id.clone()), Value::I64(micros(to))],
        ),
        Command::Seek(to) => {
            let by = micros(to) - micros(player.position());
            (PLAYER, "Seek", vec![Value::I64(by)])
        }
    };
    bus.call(&player.bus, PATH, interface, member, &body)
        .map(drop)
        .map_err(|e| format!("{} didn't do that: {e}", player.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sv}".into(),
            entries
                .into_iter()
                .map(|(key, value)| {
                    Value::Entry(Box::new((
                        Value::String(key.into()),
                        Value::Variant(Box::new(value)),
                    )))
                })
                .collect(),
        )
    }

    fn string(text: &str) -> Value {
        Value::String(text.into())
    }

    #[test]
    fn a_video_in_firefox_is_read() {
        let root = dict(vec![
            ("Identity", string("Mozilla firefox")),
            ("DesktopEntry", string("firefox")),
            ("CanRaise", Value::Bool(true)),
        ]);
        let metadata = dict(vec![
            (
                "mpris:trackid",
                Value::Path("/org/mpris/MediaPlayer2/firefox".into()),
            ),
            ("xesam:title", string("A video")),
            (
                "xesam:artist",
                Value::Array("s".into(), vec![string("One"), string("Two")]),
            ),
            ("mpris:length", Value::I64(213_000_000)),
        ]);
        let player = dict(vec![
            ("PlaybackStatus", string("Playing")),
            ("Metadata", metadata),
            ("Position", Value::I64(16_000_000)),
            ("CanSeek", Value::Bool(true)),
        ]);
        let read = describe(
            "org.mpris.MediaPlayer2.firefox.instance_1_7",
            &root,
            &player,
        );
        assert_eq!(
            (read.name.as_str(), read.app.as_str()),
            ("Firefox", "firefox")
        );
        assert_eq!(read.track.artist, "One, Two");
        assert_eq!(read.track.length, Some(Duration::from_secs(213)));
        assert!(read.position() >= Duration::from_secs(16));
        assert!(read.playing() && read.can_seek && read.can_raise && !read.can_next);
        assert_eq!((read.shuffle, read.repeat), (None, None));
    }

    #[test]
    fn a_file_without_tags_goes_by_its_name() {
        let metadata = dict(vec![("xesam:url", string("file:///m/Some%20song.ogg"))]);
        let player = dict(vec![("Metadata", metadata)]);
        let read = describe("org.mpris.MediaPlayer2.vlc", &dict(vec![]), &player);
        assert_eq!(read.track.title, "Some song.ogg");
        assert_eq!((read.name.as_str(), read.status), ("Vlc", Status::Stopped));
    }

    #[test]
    fn what_plays_comes_before_what_was_used_last() {
        let mut players = Player::sample();
        players[0].status = Status::Paused;
        players[1].status = Status::Playing;
        let mut third = players[0].clone();
        third.app = "third".into();
        players.push(third);
        sort(&mut players);
        let apps: Vec<&str> = players.iter().map(|p| p.app.as_str()).collect();
        assert_eq!(apps, ["firefox", "spotify", "third"]);
    }

    #[test]
    fn a_paused_player_stays_where_it_is() {
        let mut player = Player::sample().remove(1);
        player.read = Instant::now() - Duration::from_secs(30);
        assert_eq!(player.position(), player.position);
        player.status = Status::Playing;
        assert!(player.position() >= player.position + Duration::from_secs(30));
        player.track.length = Some(Duration::from_secs(90));
        assert_eq!(player.position(), Duration::from_secs(90));
    }

    #[test]
    fn an_artist_in_the_title_is_not_said_twice() {
        let mut track = Player::sample().remove(0).track;
        assert_eq!(track.byline(), "Artist");
        track.title = "Song - ARTIST (live)".into();
        assert_eq!(track.byline(), "");
    }

    #[test]
    fn only_object_paths_are_sent_as_one() {
        assert!(is_path("/com/spotify/track/7a3"));
        assert!(!is_path("spotify:track:7a3"));
        assert!(!is_path("/") && !is_path("/a//b") && !is_path("/a b"));
    }
}
