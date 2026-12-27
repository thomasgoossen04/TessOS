//! What Spotify's Web API adds to its app: playlists, liked songs, search and devices. Spotify lets
//! nobody ship one registration for everyone, so each owner registers an app of their own and signs
//! in with it. Everything here blocks.
//!
//! Spotify's rules forbid giving its content to an AI model and letting an assistant control it, so
//! only interfaces that the owner clicks in may use this module, never a command or a tool.

mod auth;
mod http;

pub use auth::{REDIRECT, connect, connected, disconnect};

use crate::{Config, Track};
use g1::llm::JsonValue;
use http::{Reply, Request};

const API: &str = "https://api.spotify.com/v1";
/// The page where the owner registers their app.
pub const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The owner has to connect, or to do it again.
    SignedOut,
    Said(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::SignedOut => f.write_str("Connect to Spotify again in Settings → Music."),
            Error::Said(said) => f.write_str(said),
        }
    }
}

impl From<String> for Error {
    fn from(said: String) -> Error {
        Error::Said(said)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Track,
    Album,
    Playlist,
}

/// Something to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub uri: String,
    pub name: String,
    /// The artists, or whose playlist it is.
    pub detail: String,
    /// Its page at Spotify.
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub active: bool,
}

fn text(value: &JsonValue, key: &str) -> String {
    value
        .get(key)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn item(value: &JsonValue, kind: Kind) -> Option<Item> {
    let uri = text(value, "uri");
    // Files of the owner's own can't be played through the API.
    if !uri.starts_with("spotify:") || uri.starts_with("spotify:local:") {
        return None;
    }
    let detail = if kind == Kind::Playlist {
        value
            .get("owner")
            .map_or_else(String::new, |owner| text(owner, "display_name"))
    } else {
        let artists = value.get("artists").map(JsonValue::items);
        let names = artists.unwrap_or_default().iter();
        names
            .map(|artist| text(artist, "name"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Some(Item {
        kind,
        uri,
        name: text(value, "name"),
        detail,
        page: value
            .get("external_urls")
            .map_or_else(String::new, |urls| text(urls, "spotify")),
    })
}

/// The items of a page of results. Spotify leaves `null` for what it withdrew.
fn items(page: Option<&JsonValue>, kind: Kind) -> Vec<Item> {
    page.and_then(|page| page.get("items"))
        .map(JsonValue::items)
        .unwrap_or_default()
        .iter()
        .filter_map(|value| item(value.get("track").unwrap_or(value), kind))
        .collect()
}

fn devices_of(reply: &JsonValue) -> Vec<Device> {
    let list = reply.get("devices").map(JsonValue::items);
    list.unwrap_or_default()
        .iter()
        .filter(|device| device.get("is_restricted").and_then(JsonValue::as_bool) != Some(true))
        .map(|device| Device {
            id: text(device, "id"),
            name: text(device, "name"),
            active: device.get("is_active").and_then(JsonValue::as_bool) == Some(true),
        })
        .filter(|device| !device.id.is_empty())
        .collect()
}

/// What to tell the owner about a reply that is an error.
fn trouble(reply: &Reply) -> Error {
    let body = JsonValue::parse(&reply.body).unwrap_or_default();
    let error = body.get("error");
    let (message, reason) = error.map_or_else(Default::default, |error| {
        (text(error, "message"), text(error, "reason"))
    });
    Error::Said(match (reply.status, reason.as_str()) {
        (401, _) => return Error::SignedOut,
        (_, "PREMIUM_REQUIRED") => "Spotify only allows this with Premium.".into(),
        (_, "NO_ACTIVE_DEVICE") => NO_DEVICE.into(),
        (429, _) => "Spotify asks to wait a while before the next request.".into(),
        (403, _) if message.is_empty() => "Spotify doesn't allow this for your app.".into(),
        (status, _) if message.is_empty() => format!("Spotify answered with error {status}."),
        _ => format!("Spotify says: {message}"),
    })
}

const NO_DEVICE: &str = "Open Spotify on this computer or your phone first.";

fn call(method: &'static str, path: &str, body: Option<JsonValue>) -> Result<JsonValue, Error> {
    let client = Config::load().client_id;
    let mut fresh = false;
    loop {
        let token = auth::token(&client, fresh)?;
        let reply = http::send(&Request {
            method,
            url: format!("{API}{path}"),
            bearer: Some(token),
            body: body
                .as_ref()
                .map(|body| ("application/json", body.to_string())),
        })?;
        match reply.status {
            200..=299 => return Ok(JsonValue::parse(&reply.body).unwrap_or_default()),
            401 if !fresh => fresh = true,
            _ => return Err(trouble(&reply)),
        }
    }
}

pub fn playlists() -> Result<Vec<Item>, Error> {
    let reply = call("GET", "/me/playlists?limit=50", None)?;
    Ok(items(Some(&reply), Kind::Playlist))
}

/// The songs the owner liked last.
pub fn liked() -> Result<Vec<Item>, Error> {
    let reply = call("GET", "/me/tracks?limit=50", None)?;
    Ok(items(Some(&reply), Kind::Track))
}

pub fn search(words: &str) -> Result<Vec<Item>, Error> {
    let words: String = words.chars().take(200).collect();
    let path = format!(
        "/search?type=track,album,playlist&limit=8&q={}",
        http::encode(&words)
    );
    let reply = call("GET", &path, None)?;
    let mut found = items(reply.get("tracks"), Kind::Track);
    found.extend(items(reply.get("albums"), Kind::Album));
    found.extend(items(reply.get("playlists"), Kind::Playlist));
    Ok(found)
}

pub fn devices() -> Result<Vec<Device>, Error> {
    Ok(devices_of(&call("GET", "/me/player/devices", None)?))
}

/// Goes on playing on another device.
pub fn transfer(device: &Device) -> Result<(), Error> {
    let ids = JsonValue::Array(vec![device.id.as_str().into()]);
    let body = JsonValue::object([("device_ids", ids)]);
    call("PUT", "/me/player", Some(body)).map(drop)
}

/// The body that plays `list` from `at`: an album or playlist, or the songs from there on.
fn play_body(list: &[Item], at: usize) -> Option<JsonValue> {
    let item = list.get(at)?;
    Some(if item.kind == Kind::Track {
        let songs = list[at..]
            .iter()
            .take_while(|item| item.kind == Kind::Track);
        let uris = songs.map(|song| song.uri.as_str().into()).collect();
        JsonValue::object([("uris", JsonValue::Array(uris))])
    } else {
        JsonValue::object([("context_uri", item.uri.as_str().into())])
    })
}

/// Plays `list` from `at`, on the device in use or else the first there is.
pub fn play(list: &[Item], at: usize) -> Result<(), Error> {
    let Some(body) = play_body(list, at) else {
        return Ok(());
    };
    let devices = devices()?;
    let device = devices.iter().find(|device| device.active);
    let device = device
        .or(devices.first())
        .ok_or_else(|| Error::Said(NO_DEVICE.into()))?;
    let path = format!("/me/player/play?device_id={}", http::encode(&device.id));
    call("PUT", &path, Some(body)).map(drop)
}

/// The song's name at Spotify, when it is one of Spotify's.
pub fn uri(track: &Track) -> Option<String> {
    let id = [
        ("spotify:track:", &track.id),
        ("/com/spotify/track/", &track.id),
        ("https://open.spotify.com/track/", &track.url),
    ]
    .into_iter()
    .find_map(|(prefix, text)| text.strip_prefix(prefix))?;
    let id = id.split('?').next().unwrap_or(id);
    let valid = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric());
    valid.then(|| format!("spotify:track:{id}"))
}

pub fn is_liked(uri: &str) -> Result<bool, Error> {
    let path = format!("/me/library/contains?uris={}", http::encode(uri));
    let reply = call("GET", &path, None)?;
    Ok(reply.items().first().and_then(JsonValue::as_bool) == Some(true))
}

pub fn like(uri: &str, liked: bool) -> Result<(), Error> {
    let method = if liked { "PUT" } else { "DELETE" };
    let path = format!("/me/library?uris={}", http::encode(uri));
    call(method, &path, None).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> JsonValue {
        JsonValue::parse(text).expect("json")
    }

    #[test]
    fn songs_and_playlists_are_read() {
        let liked = json(
            r#"{"items":[{"added_at":"x","track":{"name":"One","uri":"spotify:track:1","artists":[{"name":"A"},{"name":"B"}],"external_urls":{"spotify":"https://open.spotify.com/track/1"}}},
            {"track":{"name":"Mine","uri":"spotify:local:x"}}, null]}"#,
        );
        let songs = items(Some(&liked), Kind::Track);
        assert_eq!(songs.len(), 1);
        assert_eq!(
            (songs[0].name.as_str(), songs[0].detail.as_str()),
            ("One", "A, B")
        );
        assert_eq!(songs[0].page, "https://open.spotify.com/track/1");
        let lists = json(
            r#"{"items":[{"name":"Mix","uri":"spotify:playlist:9","owner":{"display_name":"Me"},"tracks":{"total":3}}]}"#,
        );
        assert_eq!(items(Some(&lists), Kind::Playlist)[0].detail, "Me");
    }

    #[test]
    fn a_song_goes_on_with_the_ones_after_it() {
        let item = |kind, uri: &str| Item {
            kind,
            uri: uri.into(),
            name: String::new(),
            detail: String::new(),
            page: String::new(),
        };
        let list = [
            item(Kind::Track, "a"),
            item(Kind::Track, "b"),
            item(Kind::Track, "c"),
            item(Kind::Album, "d"),
        ];
        let body = |at| play_body(&list, at).expect("a body").to_string();
        assert_eq!(body(1), r#"{"uris":["b","c"]}"#);
        assert_eq!(body(3), r#"{"context_uri":"d"}"#);
        assert!(play_body(&list, 4).is_none());
    }

    #[test]
    fn devices_that_take_no_commands_are_left_out() {
        let reply = json(
            r#"{"devices":[{"id":"1","name":"Desk","is_active":true,"is_restricted":false},
            {"id":"2","name":"TV","is_active":false,"is_restricted":true},{"id":null,"name":"x"}]}"#,
        );
        let devices = devices_of(&reply);
        assert_eq!(devices.len(), 1);
        assert!(devices[0].active);
    }

    #[test]
    fn the_song_is_known_however_its_player_names_it() {
        let track = |id: &str, url: &str| Track {
            id: id.into(),
            url: url.into(),
            ..Track::default()
        };
        let known = Some("spotify:track:7a3".to_owned());
        assert_eq!(uri(&track("/com/spotify/track/7a3", "")), known);
        assert_eq!(uri(&track("spotify:track:7a3", "")), known);
        assert_eq!(
            uri(&track("/x", "https://open.spotify.com/track/7a3?si=1")),
            known
        );
        assert_eq!(uri(&track("/x", "https://www.youtube.com/watch?v=1")), None);
        assert_eq!(uri(&track("spotify:track:7a3&x=1", "")), None);
    }

    #[test]
    fn errors_say_what_to_do() {
        let said = |status, body: &str| {
            trouble(&Reply {
                status,
                body: body.into(),
            })
        };
        let premium = r#"{"error":{"status":403,"message":"x","reason":"PREMIUM_REQUIRED"}}"#;
        assert!(said(403, premium).to_string().contains("Premium"));
        assert_eq!(said(401, ""), Error::SignedOut);
        assert!(said(500, "oops").to_string().contains("500"));
    }
}
