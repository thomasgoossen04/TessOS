//! What Syncthing is doing, read over its API: the configuration, folders, devices and offers of
//! other devices. After the first time only what its events say has changed is read again.

use g1::uic::tr;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use g1::llm::JsonValue;
use g1::uic::Tone;

use super::api::{Api, Error, encode};
use crate::json::{flag, items_mut, list, members, number, put, text};

/// How far the scan of a folder is, in bytes and bytes a second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Scan {
    pub(super) current: f64,
    pub(super) total: f64,
    pub(super) rate: f64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct State {
    pub(super) config: JsonValue,
    pub(super) status: JsonValue,
    pub(super) version: JsonValue,
    pub(super) connections: JsonValue,
    pub(super) discovery: JsonValue,
    pub(super) device_stats: JsonValue,
    pub(super) folder_stats: JsonValue,
    pub(super) pending_devices: JsonValue,
    pub(super) pending_folders: JsonValue,
    pub(super) errors: Vec<JsonValue>,
    pub(super) restart_needed: bool,
    /// `db/status` of each folder that isn't paused, by its id.
    pub(super) folders: BTreeMap<String, JsonValue>,
    /// `db/completion` by device and folder.
    pub(super) completion: BTreeMap<(String, String), JsonValue>,
    pub(super) scans: BTreeMap<String, Scan>,
    /// The files being fetched, by folder and name.
    pub(super) progress: JsonValue,
    /// Bytes a second in and out by device; all together under the empty name.
    pub(super) rates: BTreeMap<String, (f64, f64)>,
    /// The last event that is part of this.
    event: u64,
}

/// What all folders a device shares come to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Completion {
    pub(super) percent: f64,
    pub(super) bytes: f64,
    pub(super) items: f64,
}

/// Percent done of something that has more to do after its last byte, so never 100.
fn percent(done: f64, total: f64) -> f64 {
    if done >= total {
        99.0
    } else {
        (100.0 * done / total).floor()
    }
}

impl State {
    /// Reads everything, or what changed since `old`.
    pub(super) fn read(api: &Api, old: Option<State>) -> Result<State, Error> {
        let status = api.get("/rest/system/status")?;
        let same_run = |old: &State| text(&old.status, "startTime") == text(&status, "startTime");
        let mut state = old.filter(same_run).unwrap_or_default();
        state.status = status;
        let mut dirty = state.follow(api)?;
        state.config = api.get("/rest/config")?;
        let connections = api.get("/rest/system/connections")?;
        state.rates = rates(&state.connections, &connections);
        state.connections = connections;
        state.restart_needed = !flag(&api.get("/rest/config/insync")?, "configInSync");
        state.errors = list(&api.get("/rest/system/error")?, "errors").to_vec();
        state.discovery = api.get("/rest/system/discovery")?;
        state.device_stats = api.get("/rest/stats/device")?;
        state.folder_stats = api.get("/rest/stats/folder")?;
        state.pending_devices = api.get("/rest/cluster/pending/devices")?;
        state.pending_folders = api.get("/rest/cluster/pending/folders")?;
        if state.version.is_null() {
            state.version = api.get("/rest/system/version")?;
        }

        let mut shares = BTreeSet::new();
        let mut running = BTreeSet::new();
        for folder in list(&state.config, "folders") {
            let id = text(folder, "id");
            if !flag(folder, "paused") {
                running.insert(id.to_owned());
            }
            for device in list(folder, "devices") {
                let device = text(device, "deviceID");
                if device != state.me() {
                    shares.insert((device.to_owned(), id.to_owned()));
                }
            }
        }
        state.folders.retain(|id, _| running.contains(id));
        state.scans.retain(|id, _| running.contains(id));
        state.completion.retain(|share, _| shares.contains(share));
        dirty.extend(
            running
                .iter()
                .filter(|id| !state.folders.contains_key(*id))
                .cloned(),
        );
        for id in dirty.intersection(&running) {
            // A folder that was just added isn't always there at once.
            if let Ok(status) = api.get(&format!("/rest/db/status?folder={}", encode(id))) {
                state.folders.insert(id.clone(), status);
            }
        }
        for share in shares {
            if let Entry::Vacant(place) = state.completion.entry(share) {
                let (device, folder) = place.key();
                let folder = encode(folder);
                let path = format!("/rest/db/completion?device={device}&folder={folder}");
                if let Ok(completion) = api.get(&path) {
                    place.insert(completion);
                }
            }
        }
        Ok(state)
    }

    /// Takes in the events since the last time, and returns the folders to read again.
    fn follow(&mut self, api: &Api) -> Result<BTreeSet<String>, Error> {
        let last = |events: &JsonValue| {
            let id = events.items().last().map(|event| number(event, "id"));
            id.map(|id| id as u64)
        };
        if self.event == 0 {
            // Before anything is read, so that no change falls in between.
            let events = api.get("/rest/events?limit=1&timeout=0")?;
            self.event = last(&events).unwrap_or(0);
            return Ok(BTreeSet::new());
        }
        let events = api.get(&format!("/rest/events?since={}&timeout=0", self.event))?;
        let first = events
            .items()
            .first()
            .map(|event| number(event, "id") as u64);
        if first.is_some_and(|first| first > self.event + 1) {
            // Syncthing keeps only so many: read everything again.
            self.folders.clear();
            self.completion.clear();
        }
        self.event = last(&events).unwrap_or(self.event);
        Ok(self.take(events.items()))
    }

    fn take(&mut self, events: &[JsonValue]) -> BTreeSet<String> {
        let mut dirty = BTreeSet::new();
        for event in events {
            let Some(data) = event.get("data") else {
                continue;
            };
            let folder = text(data, "folder").to_owned();
            match text(event, "type") {
                "FolderCompletion" => {
                    let share = (text(data, "device").to_owned(), folder);
                    self.completion.insert(share, data.clone());
                    continue;
                }
                "FolderScanProgress" => {
                    let scan = Scan {
                        current: number(data, "current"),
                        total: number(data, "total"),
                        rate: number(data, "rate"),
                    };
                    self.scans.insert(folder, scan);
                    continue;
                }
                "DownloadProgress" => self.progress = data.clone(),
                "StateChanged" if text(data, "from") == "scanning" => {
                    self.scans.remove(&folder);
                }
                // The other device may have accepted or paused a folder.
                "ClusterConfigReceived" => {
                    let device = text(data, "device");
                    self.completion.retain(|(id, _), _| id != device);
                }
                "ConfigSaved" => {
                    self.folders.clear();
                    self.completion.clear();
                }
                _ => {}
            }
            if !folder.is_empty() {
                dirty.insert(folder);
            }
        }
        dirty
    }

    /// The id of this device.
    pub(super) fn me(&self) -> &str {
        text(&self.status, "myID")
    }

    pub(super) fn folder(&self, id: &str) -> Option<&JsonValue> {
        find(list(&self.config, "folders"), "id", id)
    }

    pub(super) fn device(&self, id: &str) -> Option<&JsonValue> {
        find(list(&self.config, "devices"), "deviceID", id)
    }

    /// The other devices, by group and name.
    pub(super) fn others(&self) -> Vec<&JsonValue> {
        let mut devices: Vec<&JsonValue> = list(&self.config, "devices")
            .iter()
            .filter(|device| text(device, "deviceID") != self.me())
            .collect();
        devices.sort_by_key(|device| {
            let name = device_label(device).to_lowercase();
            (text(device, "group").to_owned(), name)
        });
        devices
    }

    /// The folders, by group and name.
    pub(super) fn sorted_folders(&self) -> Vec<&JsonValue> {
        let mut folders: Vec<&JsonValue> = list(&self.config, "folders").iter().collect();
        folders.sort_by_key(|folder| {
            let name = folder_label(folder).to_lowercase();
            (text(folder, "group").to_owned(), name)
        });
        folders
    }

    /// The folders shared with a device.
    pub(super) fn folders_of(&self, device: &str) -> Vec<&JsonValue> {
        let shared =
            |folder: &&JsonValue| find(list(folder, "devices"), "deviceID", device).is_some();
        self.sorted_folders().into_iter().filter(shared).collect()
    }

    pub(super) fn device_name(&self, id: &str) -> String {
        self.device(id)
            .map_or_else(|| short(id).to_owned(), device_label)
    }

    pub(super) fn folder_name(&self, id: &str) -> String {
        self.folder(id).map_or_else(|| id.to_owned(), folder_label)
    }

    pub(super) fn connection(&self, device: &str) -> Option<&JsonValue> {
        self.connections.get("connections")?.get(device)
    }

    pub(super) fn connected(&self, device: &str) -> bool {
        self.connection(device)
            .is_some_and(|c| flag(c, "connected"))
    }

    /// What the web interface calls the folder's status, and its color.
    pub(super) fn folder_status(&self, folder: &JsonValue) -> (String, Tone) {
        if flag(folder, "paused") {
            return (tr!("Paused"), Tone::Neutral);
        }
        let Some(model) = self.folders.get(text(folder, "id")) else {
            return (tr!("Unknown"), Tone::Neutral);
        };
        let kind = text(folder, "type");
        match text(model, "state") {
            "" => (tr!("Unknown"), Tone::Neutral),
            "error" => (tr!("Stopped"), Tone::Danger),
            "syncing" => (tr!("Syncing"), Tone::Accent),
            "sync-preparing" => (tr!("Preparing to sync"), Tone::Accent),
            "sync-waiting" => (tr!("Waiting to sync"), Tone::Warning),
            "scanning" => (tr!("Scanning"), Tone::Accent),
            "scan-waiting" => (tr!("Waiting to scan"), Tone::Warning),
            "cleaning" => (tr!("Cleaning versions"), Tone::Accent),
            "clean-waiting" => (tr!("Waiting to clean"), Tone::Warning),
            "starting" => (tr!("Starting"), Tone::Accent),
            _ if number(model, "needTotalItems") > 0.0 => (tr!("Out of sync"), Tone::Danger),
            _ if number(model, "errors") > 0.0 => (tr!("Failed items"), Tone::Danger),
            _ if number(model, "receiveOnlyTotalItems") > 0.0 && kind == "receiveonly" => {
                (tr!("Local additions"), Tone::Success)
            }
            _ if number(model, "receiveOnlyTotalItems") > 0.0 && kind == "receiveencrypted" => {
                (tr!("Unexpected items"), Tone::Danger)
            }
            _ if list(folder, "devices").len() <= 1 => (tr!("Unshared"), Tone::Warning),
            _ => (tr!("Up to date"), Tone::Success),
        }
    }

    /// How far the folder is with syncing or scanning, while it does.
    pub(super) fn folder_percent(&self, id: &str) -> Option<f64> {
        let model = self.folders.get(id)?;
        match text(model, "state") {
            "scanning" => {
                let scan = self.scans.get(id)?;
                Some(percent(scan.current, scan.total))
            }
            "syncing" if number(model, "needBytes") == 0.0 => Some(95.0),
            "syncing" => Some(percent(
                number(model, "inSyncBytes"),
                number(model, "globalBytes"),
            )),
            _ => None,
        }
    }

    /// How complete the shared folders are on another device.
    pub(super) fn completed(&self, device: &str) -> Completion {
        let (mut total, mut bytes, mut items) = (0.0, 0.0, 0.0);
        for ((id, _), folder) in &self.completion {
            if id == device {
                total += number(folder, "globalBytes");
                bytes += number(folder, "needBytes");
                items += number(folder, "needItems") + number(folder, "needDeletes");
            }
        }
        let percent = if bytes == 0.0 && items > 0.0 {
            95.0
        } else if total == 0.0 {
            100.0
        } else {
            (100.0 * (1.0 - bytes / total)).floor()
        };
        Completion {
            percent,
            bytes,
            items,
        }
    }

    pub(super) fn device_status(&self, device: &JsonValue) -> (String, Tone) {
        let id = text(device, "deviceID");
        let unused = self.folders_of(id).is_empty();
        if flag(device, "paused") {
            return (
                if unused {
                    tr!("Paused, unused")
                } else {
                    tr!("Paused")
                },
                Tone::Neutral,
            );
        }
        if self.connection(id).is_none() {
            return (tr!("Unknown"), Tone::Neutral);
        }
        if self.connected(id) {
            return if self.completed(id).percent < 100.0 {
                (tr!("Syncing"), Tone::Accent)
            } else if unused {
                (tr!("Connected, unused"), Tone::Success)
            } else {
                (tr!("Up to date"), Tone::Success)
            };
        }
        match self.days_away(id) {
            _ if unused => (tr!("Disconnected, unused"), Tone::Neutral),
            Some(days) if days < 7 => (tr!("Disconnected"), Tone::Neutral),
            _ => (tr!("Disconnected, inactive"), Tone::Warning),
        }
    }

    /// When the device was last seen; `None` for never.
    pub(super) fn last_seen(&self, device: &str) -> Option<&str> {
        let seen = text(self.device_stats.get(device)?, "lastSeen");
        (!seen.is_empty() && !seen.starts_with("1970-")).then_some(seen)
    }

    fn days_away(&self, device: &str) -> Option<i64> {
        let seen = seconds(self.last_seen(device)?)?;
        Some((seconds(self.now())? - seen) / 86400)
    }

    /// The time on this computer, as Syncthing writes it.
    pub(super) fn now(&self) -> &str {
        text(&self.connections, "total.at")
    }

    /// Whether anyone on the network can open the web interface.
    pub(super) fn open_to_all(&self) -> bool {
        let address = text(&self.status, "guiAddressUsed");
        let gui = self.config.get("gui").unwrap_or(&JsonValue::Null);
        let local = ["127.", "[::1]:", "/"]
            .iter()
            .any(|own| address.starts_with(own));
        !address.is_empty() && !local && !self.has_login() && !flag(gui, "insecureAdminAccess")
    }

    pub(super) fn has_login(&self) -> bool {
        let gui = |name: &str| text(&self.config, &format!("gui.{name}"));
        gui("authMode") == "ldap" || !(gui("user").is_empty() || gui("password").is_empty())
    }

    /// Whether the folder is encrypted for the device.
    pub(super) fn encrypted_for(&self, folder: &JsonValue, device: &str) -> bool {
        text(folder, "type") != "receiveencrypted"
            && find(list(folder, "devices"), "deviceID", device)
                .is_some_and(|share| !text(share, "encryptionPassword").is_empty())
    }

    /// Why the other device doesn't sync the folder although it is shared with it.
    pub(super) fn remote_hint(&self, device: &str, folder: &str) -> &'static str {
        let key = (device.to_owned(), folder.to_owned());
        match self.completion.get(&key).map(|c| text(c, "remoteState")) {
            Some("notSharing") => "not accepted there",
            Some("paused") => "paused there",
            _ => "",
        }
    }
}

pub(super) fn find<'a>(items: &'a [JsonValue], key: &str, value: &str) -> Option<&'a JsonValue> {
    items.iter().find(|item| text(item, key) == value)
}

/// Replaces the item of the list at `path` whose `key` is that of `new`, or adds it.
pub(super) fn replace(config: &mut JsonValue, path: &str, key: &str, new: JsonValue) {
    let items = items_mut(config, path);
    let same = |item: &JsonValue| text(item, key) == text(&new, key);
    match items.iter().position(same) {
        Some(i) => items[i] = new,
        None => items.push(new),
    }
}

/// Shares `folder` with `device` or stops it, keeping what else the share says.
pub(super) fn share(folder: &mut JsonValue, device: &str, on: bool, password: &str) {
    let devices = items_mut(folder, "devices");
    let found = devices.iter().position(|d| text(d, "deviceID") == device);
    match (found, on) {
        (Some(i), true) => put(&mut devices[i], "encryptionPassword", password.into()),
        (Some(i), false) => drop(devices.remove(i)),
        (None, true) => devices.push(JsonValue::object([
            ("deviceID", device.into()),
            ("encryptionPassword", password.into()),
        ])),
        (None, false) => {}
    }
}

fn rates(old: &JsonValue, new: &JsonValue) -> BTreeMap<String, (f64, f64)> {
    let mut rates = BTreeMap::new();
    let mut rate = |name: &str, old: Option<&JsonValue>, new: &JsonValue| {
        let Some(old) = old else {
            return;
        };
        let at = |value| precise_seconds(text(value, "at"));
        let Some(passed) = at(new).zip(at(old)).map(|(new, old)| new - old) else {
            return;
        };
        if passed > 0.0 {
            let since = |key| ((number(new, key) - number(old, key)) / passed).max(0.0);
            rates.insert(
                name.to_owned(),
                (since("inBytesTotal"), since("outBytesTotal")),
            );
        }
    };
    if let Some(total) = new.get("total") {
        rate("", old.get("total"), total);
    }
    for (id, connection) in new.get("connections").map(members).unwrap_or_default() {
        let before = old.get("connections").and_then(|all| all.get(id));
        rate(id, before, connection);
    }
    rates
}

/// The first part of a device's id, which stands for it where it has no name.
pub(super) fn short(id: &str) -> &str {
    id.split('-').next().unwrap_or(id)
}

pub(super) fn device_label(device: &JsonValue) -> String {
    match text(device, "name") {
        "" => short(text(device, "deviceID")).to_owned(),
        name => name.to_owned(),
    }
}

pub(super) fn folder_label(folder: &JsonValue) -> String {
    match text(folder, "label") {
        "" => text(folder, "id").to_owned(),
        label => label.to_owned(),
    }
}

/// Seconds since 1970 of a time such as `2026-12-23T22:58:52.89+01:00`.
pub(super) fn seconds(time: &str) -> Option<i64> {
    let part = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let clock = part(11, 13)? * 3600 + part(14, 16)? * 60 + part(17, 19)?;
    // Counted from March, a year ends with its leap day.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some(days * 86400 + clock - offset(time))
}

/// With the fraction, for rates.
fn precise_seconds(time: &str) -> Option<f64> {
    let digits: String = time
        .get(19..)?
        .strip_prefix('.')
        .map_or_else(String::new, |rest| {
            rest.chars().take_while(char::is_ascii_digit).collect()
        });
    let fraction = format!("0.{digits}").parse().unwrap_or(0.0);
    Some(seconds(time)? as f64 + fraction)
}

/// The seconds a time is ahead of UTC.
fn offset(time: &str) -> i64 {
    let Some(zone) = time.len().checked_sub(6).and_then(|at| time.get(at..)) else {
        return 0;
    };
    let sign = match zone.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return 0,
    };
    let part = |from: usize, to: usize| zone.get(from..to).and_then(|n| n.parse::<i64>().ok());
    sign * (part(1, 3).unwrap_or(0) * 3600 + part(4, 6).unwrap_or(0) * 60)
}

/// `time` as a date and time in the zone of `now`.
pub(super) fn when(time: &str, now: &str) -> String {
    let Some(at) = seconds(time) else {
        return time.to_owned();
    };
    let at = at + offset(now);
    let (days, clock) = (at.div_euclid(86400) + 719_468, at.rem_euclid(86400));
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (clock / 3600, clock / 60 % 60);
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Bytes the way Syncthing writes them.
pub(crate) fn bytes(count: f64) -> String {
    let mut count = count;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if count < 1024.0 {
            return if unit == "B" {
                format!("{count:.0} B")
            } else {
                format!("{count:.1} {unit}")
            };
        }
        count /= 1024.0;
    }
    tr!("{count} TiB", count = format!("{:.1}", count))
}

/// A length of time in its two largest units.
pub(super) fn duration(seconds: f64) -> String {
    let mut left = seconds.max(0.0) as u64;
    let mut parts = Vec::new();
    for (unit, length) in [("d", 86400), ("h", 3600), ("m", 60), ("s", 1)] {
        let count = left / length;
        left %= length;
        if count > 0 {
            parts.push(format!("{count}{unit}"));
        }
    }
    parts.truncate(2);
    if parts.is_empty() {
        "0s".into()
    } else {
        parts.join(" ")
    }
}

pub(super) fn amount(items: f64, bytes_: f64) -> String {
    let noun = if items == 1.0 { "item" } else { "items" };
    format!("{items:.0} {noun}, {}", bytes(bytes_))
}

/// Sample data in the form Syncthing sends, for simulation.
pub(super) fn sample() -> State {
    let sample = JsonValue::parse(include_str!("sample.json")).unwrap_or_default();
    let part = |name: &str| sample.get(name).cloned().unwrap_or_default();
    let mut state = State {
        config: part("config"),
        status: part("status"),
        version: part("version"),
        connections: part("connections"),
        device_stats: part("deviceStats"),
        folder_stats: part("folderStats"),
        pending_devices: part("pendingDevices"),
        pending_folders: part("pendingFolders"),
        ..State::default()
    };
    for (id, status) in members(&part("folders")) {
        state.folders.insert(id.clone(), status.clone());
    }
    for completion in part("completion").items() {
        let key = |name: &str| text(completion, name).to_owned();
        state
            .completion
            .insert((key("device"), key("folder")), completion.clone());
    }
    state.rates.insert(String::new(), (1_800_000.0, 42_000.0));
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_shown_in_the_zone_of_now() {
        assert_eq!(seconds("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(seconds("2026-12-23T22:00:09Z"), Some(1_798_063_209));
        assert_eq!(seconds("soon"), None);
        let now = "2026-12-23T23:00:21+01:00";
        assert_eq!(when("2026-12-23T23:30:09Z", now), "2026-12-24 00:30");
        assert_eq!(
            when("2024-02-29T12:00:00.123456789-02:00", now),
            "2024-02-29 15:00"
        );
        assert_eq!(when("0001-01-01T00:00:00Z", "Z"), "1-01-01 00:00");
        assert_eq!(precise_seconds("1970-01-01T00:00:01.5Z"), Some(1.5));
    }

    #[test]
    fn sizes_and_lengths_are_short() {
        assert_eq!(
            (bytes(3.0), bytes(1536.0)),
            ("3 B".into(), "1.5 KiB".into())
        );
        assert_eq!(duration(93_784.0), "1d 2h");
        assert_eq!((duration(0.0), duration(60.0)), ("0s".into(), "1m".into()));
    }

    #[test]
    fn a_folder_has_the_status_the_web_interface_gives_it() {
        let mut state = sample();
        let folder = list(&state.config, "folders")[0].clone();
        let id = text(&folder, "id").to_owned();
        let mut said = |changes: &[(&str, JsonValue)], folder: &JsonValue| {
            let mut model = JsonValue::object([("state", "idle".into())]);
            for (key, value) in changes {
                put(&mut model, key, value.clone());
            }
            state.folders.insert(id.clone(), model);
            state.folder_status(folder).0
        };
        assert_eq!(said(&[], &folder), "Up to date");
        assert_eq!(
            said(&[("needTotalItems", 2u64.into())], &folder),
            "Out of sync"
        );
        assert_eq!(said(&[("errors", 1u64.into())], &folder), "Failed items");
        assert_eq!(said(&[("state", "error".into())], &folder), "Stopped");
        let changed = [("receiveOnlyTotalItems", 1u64.into())];
        assert_eq!(said(&changed, &folder), "Up to date");
        let mut own = folder.clone();
        put(&mut own, "type", "receiveonly".into());
        assert_eq!(said(&changed, &own), "Local additions");
        put(&mut own, "devices", JsonValue::Array(Vec::new()));
        assert_eq!(said(&[], &own), "Unshared");
        put(&mut own, "paused", true.into());
        assert_eq!(said(&[], &own), "Paused");
    }

    #[test]
    fn events_say_what_to_read_again() {
        let mut state = sample();
        let events = JsonValue::parse(
            r#"[{"type":"FolderScanProgress","data":{"folder":"a","current":5,"total":10,"rate":2}},
                {"type":"FolderCompletion","data":{"folder":"a","device":"D","globalBytes":100,
                 "needBytes":25,"needItems":1,"needDeletes":0}},
                {"type":"LocalIndexUpdated","data":{"folder":"b"}},
                {"type":"DeviceConnected","data":{"id":"D"}}]"#,
        )
        .expect("events");
        let dirty = state.take(events.items());
        assert_eq!(dirty.into_iter().collect::<Vec<_>>(), ["b"]);
        assert_eq!(state.scans["a"].current, 5.0);
        assert_eq!(state.completed("D").percent, 75.0);
        let done =
            r#"[{"type":"StateChanged","data":{"folder":"a","from":"scanning","to":"idle"}}]"#;
        state.take(JsonValue::parse(done).expect("events").items());
        assert!(state.scans.is_empty());
    }

    #[test]
    fn a_folder_is_shared_and_not_shared_again() {
        let mut folder =
            JsonValue::parse(r#"{"devices":[{"deviceID":"A","introducedBy":"B"}]}"#).expect("json");
        share(&mut folder, "A", true, "secret");
        share(&mut folder, "C", true, "");
        share(&mut folder, "D", false, "");
        assert_eq!(text(&folder, "devices.0.introducedBy"), "B");
        assert_eq!(text(&folder, "devices.0.encryptionPassword"), "secret");
        share(&mut folder, "A", false, "");
        assert_eq!(list(&folder, "devices").len(), 1);
        assert_eq!(text(&folder, "devices.0.deviceID"), "C");
    }
}
