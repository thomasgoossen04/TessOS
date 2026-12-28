//! Lists and details that open from the main page: files still to sync, versions to restore, the
//! log, the id of a device and more.

use g1::uic::tr;
use std::collections::{BTreeMap, HashSet};

use g1::llm::JsonValue;
use g1::ui::{Cx, Element, Image, TextField, column, image, label, row};
use g1::uic::{
    Size, Tone, Variant, badge, btn, callout, code_view, kv_text, muted, pagination, search_input,
    select_scrolling, settings_row, settings_section, status_dot, text_field,
};

use super::api::{Api, Error, encode};
use super::form::{Form, id};
use super::state::{State, bytes, when};
use super::{Go, Step};
use crate::json::{at, flag, list, members, number, text};
use crate::view::MENU_ROWS;

/// What is shown, with the id of the folder or device it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum About {
    /// Files this device still has to get.
    Need(String),
    Failed(String),
    /// Files changed here in a folder that only receives.
    Changed(String),
    /// Files another device still has to get.
    RemoteNeed(String),
    Versions(String),
    Recent,
    Log,
    Report,
    Listeners,
    Identity(String),
}

/// How many files a page of a list has.
const PER_PAGE: usize = 50;
/// The most files with versions shown at once; the filter finds the others.
const MOST: usize = 100;

#[derive(Debug, Clone, Default)]
pub(super) struct Read {
    data: JsonValue,
    /// The id as a QR code.
    code: Option<Image>,
}

pub(super) struct Info {
    pub(super) about: About,
    page: usize,
    pub(super) read: Option<Result<Read, String>>,
    filter: TextField,
    from: TextField,
    to: TextField,
    /// The version to restore of each file, by its place in the file's list.
    picks: BTreeMap<String, usize>,
    open: HashSet<String>,
    /// The levels of the log.
    levels: Form,
    /// Set when the list has to be read again.
    pub(super) stale: bool,
}

/// What reading takes, apart from the window.
#[derive(Debug, Clone)]
pub(super) struct Query {
    about: About,
    page: usize,
    /// The folders another device still needs files of.
    folders: Vec<String>,
}

pub(super) fn read(api: &Api, query: &Query) -> Result<Read, Error> {
    let page = format!("&page={}&perpage={PER_PAGE}", query.page + 1);
    let of = |path: &str, folder: &str| format!("/rest/{path}?folder={}", encode(folder));
    let data = match &query.about {
        About::Need(folder) => api.get(&format!("{}{page}", of("db/need", folder)))?,
        About::Failed(folder) => api.get(&format!("{}{page}", of("folder/errors", folder)))?,
        About::Changed(folder) => api.get(&format!("{}{page}", of("db/localchanged", folder)))?,
        About::RemoteNeed(device) => {
            let mut all = Vec::new();
            for folder in &query.folders {
                let path = format!("{}&device={device}{page}", of("db/remoteneed", folder));
                all.push((folder.clone(), api.get(&path)?));
            }
            JsonValue::Object(all)
        }
        About::Versions(folder) => api.get(&of("folder/versions", folder))?,
        About::Recent => api.get("/rest/events/disk?limit=25&timeout=1")?,
        About::Log => JsonValue::object([
            ("log", api.get("/rest/system/log")?),
            ("levels", api.get("/rest/system/loglevels")?),
        ]),
        About::Report => api.get("/rest/svc/report")?,
        About::Listeners => JsonValue::Null,
        About::Identity(device) => {
            let path = format!("/qr/?text={}", encode(device));
            let code = api.send(g1::http::Method::Get, &path, None)?;
            return Ok(Read {
                data: JsonValue::Null,
                code: g1::doc::decode_image(&code).ok(),
            });
        }
    };
    Ok(Read { data, code: None })
}

/// The versions of a file made from day `from` to day `to`, newest first, with their places.
fn between<'a>(versions: &'a [JsonValue], from: &str, to: &str) -> Vec<(usize, &'a JsonValue)> {
    let (from, to) = (from.trim(), to.trim());
    let mut found: Vec<(usize, &JsonValue)> = versions
        .iter()
        .enumerate()
        .filter(|(_, version)| {
            let time = text(version, "versionTime");
            let day = time.get(..to.len().min(time.len())).unwrap_or(time);
            time >= from && (to.is_empty() || day <= to)
        })
        .collect();
    found.sort_by(|(_, a), (_, b)| text(b, "versionTime").cmp(text(a, "versionTime")));
    found
}

impl Info {
    pub(super) fn new(about: About) -> Info {
        Info {
            about,
            page: 0,
            read: None,
            filter: TextField::default(),
            from: TextField::default().with_placeholder("2026-01-31"),
            to: TextField::default().with_placeholder("2026-12-31"),
            picks: BTreeMap::new(),
            open: HashSet::new(),
            levels: Form::default(),
            stale: true,
        }
    }

    pub(super) fn query(&self, state: &State) -> Query {
        let folders = match &self.about {
            About::RemoteNeed(device) => state
                .completion
                .iter()
                .filter(|((id, _), c)| {
                    id == device && number(c, "needItems") + number(c, "needDeletes") > 0.0
                })
                .map(|((_, folder), _)| folder.clone())
                .collect(),
            _ => Vec::new(),
        };
        Query {
            about: self.about.clone(),
            page: self.page,
            folders,
        }
    }

    pub(super) fn take(&mut self, read: Result<Read, String>) {
        if let Ok(read) = &read
            && let Some(levels) = at(&read.data, "levels.levels")
        {
            self.levels = Form::new(JsonValue::object(
                members(levels)
                    .iter()
                    .map(|(name, level)| (name.as_str(), level.clone())),
            ));
        }
        self.read = Some(read);
    }

    pub(super) fn title(&self, state: &State) -> String {
        let folder = |what: &str, id: &str| format!("{what} {}", state.folder_name(id));
        match &self.about {
            About::Need(id) => folder(&tr!("Still to get in"), id),
            About::Failed(id) => folder(&tr!("Failed in"), id),
            About::Changed(id) => folder(&tr!("Changed here in"), id),
            About::RemoteNeed(id) => tr!("Still to send to {id}", id = state.device_name(id)),
            About::Versions(id) => folder(&tr!("Versions in"), id),
            About::Recent => tr!("Recent changes"),
            About::Log => tr!("Log"),
            About::Report => tr!("Usage report"),
            About::Listeners => tr!("Connections of this device"),
            About::Identity(id) => tr!("ID of {id}", id = state.device_name(id)),
        }
    }

    pub(super) fn render(&mut self, cx: &mut Cx, state: &State) -> (Element, Option<Go>) {
        let mut go = None;
        if self.about == About::Listeners {
            return (listeners(state), None);
        }
        let read = match &self.read {
            None => return (muted(&tr!("Reading…")), None),
            Some(Err(error)) => {
                return (callout(&tr!("That didn't work"), error, Tone::Danger), None);
            }
            Some(Ok(read)) => read.clone(),
        };
        let page = match self.about.clone() {
            About::Need(folder) => self.need(state, &folder, &read.data, &mut go),
            About::Failed(folder) => {
                let rows = list(&read.data, "errors")
                    .iter()
                    .map(|e| settings_row(text(e, "path"), text(e, "error"), muted("")))
                    .collect();
                let count = state
                    .folders
                    .get(&folder)
                    .map_or(0.0, |m| number(m, "errors"));
                self.paged(
                    rows,
                    count,
                    &tr!("Nothing failed. Syncthing tries again by itself."),
                )
            }
            About::Changed(folder) => {
                let rows = list(&read.data, "files").iter().map(file_row).collect();
                let count = state.folders.get(&folder);
                let count = count.map_or(0.0, |m| number(m, "receiveOnlyTotalItems"));
                self.paged(rows, count, &tr!("Nothing was changed here."))
            }
            About::RemoteNeed(device) => {
                let mut page = column().gap(24.0);
                for (folder, answer) in members(&read.data) {
                    let rows: Vec<Element> = list(answer, "files").iter().map(file_row).collect();
                    page = page.child(settings_section(&state.folder_name(folder), "", rows));
                }
                let count = state.completed(&device).items;
                let pages = (count / PER_PAGE as f64).ceil() as usize;
                page.child(self.pages(pages))
            }
            About::Versions(folder) => self.versions(state, &folder, &read.data, &mut go),
            About::Recent => recent(state, &read.data),
            About::Log => self.log(&read.data, &mut go),
            About::Report => {
                let lines: Vec<String> = members(&read.data)
                    .iter()
                    .map(|(name, value)| format!("{name}: {value}"))
                    .collect();
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                column()
                    .gap(12.0)
                    .child(muted(&tr!(
                        "What is sent once a day while usage reporting is on."
                    )))
                    .child(code_view("st-report-text", "", &lines, 440.0))
            }
            About::Identity(device) => {
                let copy = btn(&tr!("Copy"), Variant::Primary, Size::Sm).id("st-copy-id");
                if copy.clicked() {
                    cx.set_clipboard(device.as_str());
                }
                let mut page = column().gap(16.0).child(muted(
                    &tr!("Enter or scan it on the other device to connect the two. It is no secret: a device connects only once both have added each other."),
                ));
                if let Some(code) = &read.code {
                    page = page.child(image(code).size(232.0, 232.0));
                }
                page.child(label(device).text_size(14.0).medium())
                    .child(row().child(copy))
            }
            About::Listeners => unreachable!("shown above"),
        };
        (page, go)
    }

    fn pages(&mut self, pages: usize) -> Element {
        if pages < 2 {
            return column();
        }
        let before = self.page;
        let control = pagination("st-pages", &mut self.page, pages);
        self.stale |= self.page != before;
        control
    }

    fn paged(&mut self, rows: Vec<Element>, count: f64, none: &str) -> Element {
        if rows.is_empty() {
            return muted(none);
        }
        let pages = self.pages((count / PER_PAGE as f64).ceil() as usize);
        column()
            .gap(16.0)
            .child(settings_section(&tr!("Files"), "", rows))
            .child(pages)
    }

    fn need(
        &mut self,
        state: &State,
        folder: &str,
        data: &JsonValue,
        go: &mut Option<Go>,
    ) -> Element {
        let mut rows = Vec::new();
        for part in ["progress", "queued", "rest"] {
            for file in list(data, part) {
                let name = text(file, "name");
                let what = if flag(file, "deleted") {
                    tr!("To delete")
                } else {
                    bytes(number(file, "size"))
                };
                let control = match part {
                    "progress" => {
                        let done = state.progress.get(folder).and_then(|files| files.get(name));
                        let percent = done.map(|done| {
                            let total = number(done, "bytesTotal").max(1.0);
                            format!(", {:.0}%", 100.0 * number(done, "bytesDone") / total)
                        });
                        badge(
                            &format!("{}{}", tr!("Syncing"), percent.unwrap_or_default()),
                            Tone::Accent,
                        )
                    }
                    "queued" => {
                        let first = btn(&tr!("Get it first"), Variant::Outline, Size::Sm)
                            .id(id("first", name));
                        if first.clicked() {
                            let path = format!(
                                "/rest/db/prio?folder={}&file={}",
                                encode(folder),
                                encode(name)
                            );
                            *go = Some(Go::run("Moving it to the front…", vec![Step::post(path)]));
                            self.stale = true;
                        }
                        first
                    }
                    _ => muted(&tr!("Waiting")),
                };
                rows.push(settings_row(name, &what, control));
            }
        }
        let count = state.folders.get(folder);
        let count = count.map_or(0.0, |m| number(m, "needTotalItems"));
        self.paged(rows, count, &tr!("Everything is here."))
    }

    fn versions(
        &mut self,
        state: &State,
        folder: &str,
        data: &JsonValue,
        go: &mut Option<Go>,
    ) -> Element {
        if members(data).is_empty() {
            return muted(&tr!("There are no old versions in this folder."));
        }
        let wanted = self.filter.text.to_lowercase();
        let (from, to) = (self.from.text.clone(), self.to.text.clone());
        let found: Vec<(&String, Vec<(usize, &JsonValue)>)> = members(data)
            .iter()
            .filter(|(name, _)| name.to_lowercase().contains(&wanted))
            .map(|(name, versions)| (name, between(versions.items(), &from, &to)))
            .filter(|(_, versions)| !versions.is_empty())
            .collect();

        let newest = btn(&tr!("Newest of all"), Variant::Ghost, Size::Sm).id("st-newest");
        let oldest = btn(&tr!("Oldest of all"), Variant::Ghost, Size::Sm).id("st-oldest");
        let none = btn(&tr!("None"), Variant::Ghost, Size::Sm).id("st-none");
        for (name, versions) in &found {
            let pick = if newest.clicked() {
                versions.first()
            } else if oldest.clicked() {
                versions.last()
            } else {
                None
            };
            if let Some((place, _)) = pick {
                self.picks.insert((*name).clone(), *place);
            } else if none.clicked() {
                self.picks.remove(*name);
            }
        }

        let mut rows = Vec::new();
        for (name, versions) in found.iter().take(MOST) {
            let mut names = vec![tr!("Keep as it is")];
            names.extend(versions.iter().map(|(_, version)| {
                let time = when(text(version, "versionTime"), state.now());
                format!("{time}, {}", bytes(number(version, "size")))
            }));
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let picked = self.picks.get(*name);
            let place = versions.iter().position(|(place, _)| Some(place) == picked);
            let mut index = place.map_or(0, |place| place + 1);
            let mut open = self.open.contains(*name);
            let menu = select_scrolling(
                &format!("st-version {name}"),
                &names,
                &mut index,
                &mut open,
                MENU_ROWS,
            )
            .width(240.0);
            if menu.changed() {
                match index.checked_sub(1).and_then(|i| versions.get(i)) {
                    Some((place, _)) => drop(self.picks.insert((*name).clone(), *place)),
                    None => drop(self.picks.remove(*name)),
                }
            }
            if open {
                self.open.insert((*name).clone());
            } else {
                self.open.remove(*name);
            }
            rows.push(settings_row(name, "", menu));
        }
        let count = self.picks.len();
        let restore = btn(
            &tr!("Restore {count}", count = count),
            Variant::Primary,
            Size::Sm,
        )
        .id("st-restore")
        .disabled(count == 0);
        if restore.clicked() && count > 0 {
            let chosen = self.picks.iter().filter_map(|(name, place)| {
                let version = data.get(name)?.items().get(*place)?;
                Some((name.clone(), text(version, "versionTime").into()))
            });
            let step = Step::Restore {
                folder: folder.into(),
                files: JsonValue::Object(chosen.collect()),
            };
            *go = Some(Go::run("Restoring…", vec![step]));
            self.picks.clear();
            self.stale = true;
        }
        let about = if found.len() > MOST {
            tr!(
                "The first {MOST} of {n} files. Search to find the others.",
                MOST = MOST,
                n = found.len()
            )
        } else {
            tr!("The file that is there now becomes a version itself.")
        };
        self.filter.placeholder = tr!("Find a file");
        column()
            .gap(16.0)
            .child(search_input("st-version-search", &mut self.filter, ""))
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(muted(&tr!("From")))
                    .child(text_field(&mut self.from).width(120.0))
                    .child(muted("to"))
                    .child(text_field(&mut self.to).width(120.0)),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(newest)
                    .child(oldest)
                    .child(none)
                    .child(restore),
            )
            .child(settings_section(&tr!("Files"), &about, rows))
    }

    fn log(&mut self, data: &JsonValue, go: &mut Option<Go>) -> Element {
        let lines: Vec<String> = list(data, "log.messages")
            .iter()
            .rev()
            .map(|line| {
                let time = text(line, "when").get(11..19).unwrap_or_default();
                format!("{time} {} {}", text(line, "level"), text(line, "message"))
            })
            .collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let again = btn(&tr!("Read again"), Variant::Outline, Size::Sm).id("st-log-again");
        self.stale |= again.clicked();
        let mut rows = Vec::new();
        for (name, about) in at(data, "levels.packages").map(members).unwrap_or_default() {
            let options = [
                (tr!("Everything"), "DEBUG"),
                (tr!("Normal"), "INFO"),
                (tr!("Warnings"), "WARN"),
                (tr!("Errors"), "ERROR"),
            ];
            let before = text(&self.levels.value, name).to_owned();
            let menu = self.levels.menu(name, &options, 140.0);
            let level = text(&self.levels.value, name);
            if level != before {
                let body = JsonValue::object([(name.as_str(), level.into())]);
                let step = Step::Call("/rest/system/loglevels".into(), Some(body));
                *go = Some(Go::run("Changing the log…", vec![step]));
            }
            rows.push(settings_row(name, about.as_str().unwrap_or_default(), menu));
        }
        column()
            .gap(16.0)
            .child(row().child(again))
            .child(code_view("st-log", "", &lines, 420.0))
            .child(settings_section(
                &tr!("How much is logged"),
                &tr!("Until Syncthing starts again."),
                rows,
            ))
    }
}

fn file_row(file: &JsonValue) -> Element {
    let what = if flag(file, "deleted") {
        tr!("Deleted")
    } else if text(file, "type").contains("DIRECTORY") {
        tr!("Folder")
    } else {
        bytes(number(file, "size"))
    };
    settings_row(text(file, "name"), &what, muted(""))
}

fn recent(state: &State, data: &JsonValue) -> Element {
    let mut rows = Vec::new();
    for event in data.items().iter().rev() {
        let by = text(event, "data.modifiedBy");
        let device = list(&state.config, "devices")
            .iter()
            .find(|device| text(device, "deviceID").starts_with(by) && !by.is_empty());
        let by = device.map_or(by.to_owned(), super::state::device_label);
        let hint = tr!(
            "{event} in {event2} by {by}, {now}",
            event = text(event, "data.action"),
            event2 = state.folder_name(text(event, "data.folder")),
            by = by,
            now = when(text(event, "time"), state.now())
        );
        rows.push(settings_row(text(event, "data.path"), &hint, muted("")));
    }
    if rows.is_empty() {
        return muted(&tr!("Nothing has changed since Syncthing started."));
    }
    settings_section(
        &tr!("Files"),
        &tr!("Since Syncthing started, the last one first."),
        rows,
    )
}

fn listeners(state: &State) -> Element {
    let rows = |path: &str| -> Vec<Element> {
        at(&state.status, path)
            .map(members)
            .unwrap_or_default()
            .iter()
            .map(|(name, status)| {
                let error = text(status, "error");
                let dot = if error.is_empty() {
                    status_dot(&tr!("Works"), Tone::Success)
                } else {
                    status_dot(&tr!("Failed"), Tone::Danger)
                };
                settings_row(name, error, dot)
            })
            .collect()
    };
    let mut page = column().gap(24.0);
    for (title, about, path) in [
        (
            tr!("Listening on"),
            tr!("Where other devices reach this one."),
            "connectionServiceStatus",
        ),
        (
            tr!("Finding devices"),
            tr!("How this one finds the others."),
            "discoveryStatus",
        ),
    ] {
        let rows = rows(path);
        page = page.child(if rows.is_empty() {
            muted(&tr!("{title}: nothing, it is turned off.", title = title))
        } else {
            settings_section(&title, &about, rows)
        });
    }
    let seen: Vec<Element> = members(&state.discovery)
        .iter()
        .map(|(id, found)| {
            let addresses = crate::json::strings(found, "addresses").join(", ");
            kv_text(&state.device_name(id), &addresses).padding_xy(16.0, 10.0)
        })
        .collect();
    if !seen.is_empty() {
        page = page.child(settings_section(&tr!("Found devices"), "", seen));
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_found_by_day() {
        let versions = JsonValue::parse(
            r#"[{"versionTime":"2026-12-01T10:00:00+01:00"},
                {"versionTime":"2026-12-05T10:00:00+01:00"},
                {"versionTime":"2026-12-03T23:59:59+01:00"}]"#,
        )
        .expect("json");
        let places = |from: &str, to: &str| -> Vec<usize> {
            let found = between(versions.items(), from, to);
            found.into_iter().map(|(place, _)| place).collect()
        };
        assert_eq!(places("", ""), [1, 2, 0]);
        assert_eq!(places("2026-12-02", "2026-12-03"), [2]);
        assert_eq!(places("2026-12-05", ""), [1]);
        assert_eq!(places("", "2026-11"), []);
    }
}
