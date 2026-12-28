//! Adding a folder and editing one, or the settings new ones start with.

use crate::words::in_language;
use g1::uic::tr;
use std::collections::BTreeMap;

use g1::llm::JsonValue;
use g1::ui::{Cx, Element, FileDialog, FileDialogHandle, FileDialogKind, TextField, column, row};
use g1::uic::{
    Size, TextArea, Tone, Variant, btn, callout, muted, settings_row, settings_section, tabs,
    text_area, text_field,
};

use super::form::{Form, Kind, id, lines_of, unavailable};
use super::state::{State, device_label, find, folder_label, replace, share};
use super::{Asked, Step, footer};
use crate::json::{at, flag, items_mut, list, number, put, strings, text};
use crate::view::switch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Editing {
    New,
    Existing,
    Defaults,
}

/// The ignore patterns of a folder.
pub(super) enum Ignores {
    /// The page reads them.
    Wanted,
    /// As they were read.
    Read(Vec<String>),
    Failed(String),
}

pub(super) struct FolderEditor {
    pub(super) form: Form,
    pub(super) editing: Editing,
    pub(super) tab: usize,
    /// The other devices: whether the folder is shared, and the password it is encrypted with.
    pub(super) shares: BTreeMap<String, (bool, TextField)>,
    /// Devices that get only encrypted data.
    needs_password: Vec<String>,
    patterns: TextArea,
    pub(super) ignores: Ignores,
    /// Whether a new folder gets patterns before it starts.
    pub(super) add_ignores: bool,
    picking: Option<FileDialogHandle>,
    removing: bool,
}

const TABS: [&str; 5] = [
    "General",
    "Sharing",
    "Versions",
    "Ignore patterns",
    "Advanced",
];
/// Settings of the versions in units people use, under a name that is not saved.
const DRAFT: &str = "_versions";

fn patterns() -> String {
    tr!(
        "One pattern per line. * stands for anything within a folder and ** across \
    folders, ! keeps what a later pattern leaves out, (?i) ignores case, (?d) lets the file go \
    when its folder is deleted, and // starts a comment."
    )
}

fn draft(versioning: &JsonValue) -> JsonValue {
    let kind = text(versioning, "type");
    let param = |name: &str, default: f64| {
        let text = text(versioning, &format!("params.{name}"));
        text.parse::<f64>().unwrap_or(default)
    };
    JsonValue::object([
        ("kind", if kind.is_empty() { "none" } else { kind }.into()),
        ("days", param("cleanoutDays", 0.0).into()),
        ("size", (param("maxSize", 0.0) / 1_048_576.0).into()),
        ("keep", param("keep", 5.0).into()),
        (
            "age",
            (param("maxAge", 31_536_000.0) / 86_400.0).floor().into(),
        ),
        ("command", text(versioning, "params.command").into()),
    ])
}

/// Turns the draft into Syncthing's settings, whose parameters are all text.
fn settle(folder: &mut JsonValue) {
    let versions = at(folder, DRAFT).cloned().unwrap_or_default();
    if let JsonValue::Object(members) = folder {
        members.retain(|(name, _)| name != DRAFT);
    }
    let whole =
        |name: &str, times: f64| JsonValue::from(format!("{:.0}", number(&versions, name) * times));
    let kind = text(&versions, "kind");
    let params: Vec<(&str, JsonValue)> = match kind {
        "trashcan" => vec![
            ("cleanoutDays", whole("days", 1.0)),
            ("maxSize", whole("size", 1_048_576.0)),
        ],
        "simple" => vec![
            ("cleanoutDays", whole("days", 1.0)),
            ("maxSize", whole("size", 1_048_576.0)),
            ("keep", whole("keep", 1.0)),
        ],
        "staggered" => vec![("maxAge", whole("age", 86_400.0))],
        "external" => vec![("command", text(&versions, "command").into())],
        _ => {
            put(folder, "versioning.type", "".into());
            put(folder, "versioning.params", JsonValue::Object(Vec::new()));
            return;
        }
    };
    put(folder, "versioning.type", kind.into());
    for (name, value) in params {
        put(folder, &format!("versioning.params.{name}"), value);
    }
}

/// `path` with the home folder written out and no slash at its end.
fn full(path: &str, home: &str) -> String {
    let path = path.trim();
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => path.to_owned(),
    };
    path.trim_end_matches('/').to_owned()
}

impl FolderEditor {
    pub(super) fn new(mut folder: JsonValue, editing: Editing, state: &State) -> FolderEditor {
        let shares = state
            .others()
            .into_iter()
            .map(|device| {
                let device = text(device, "deviceID");
                let share = find(list(&folder, "devices"), "deviceID", device);
                let password = share.map_or("", |share| text(share, "encryptionPassword"));
                let field = TextField::new(password).with_secret();
                (device.to_owned(), (share.is_some(), field))
            })
            .collect();
        let needs_password = state
            .others()
            .into_iter()
            .filter(|device| flag(device, "untrusted"))
            .map(|device| text(device, "deviceID").to_owned())
            .collect();
        let versions = draft(at(&folder, "versioning").unwrap_or(&JsonValue::Null));
        put(&mut folder, DRAFT, versions);
        let defaults = strings(&state.config, "defaults.ignores.lines");
        let (patterns, ignores) = match editing {
            Editing::Existing => (TextArea::default(), Ignores::Wanted),
            _ => (TextArea::new(defaults.join("\n")), Ignores::Read(defaults)),
        };
        FolderEditor {
            form: Form::new(folder),
            editing,
            tab: 0,
            shares,
            needs_password,
            patterns,
            ignores,
            add_ignores: false,
            picking: None,
            removing: false,
        }
    }

    /// Shares the folder with a device that offered it, which may only store it encrypted.
    pub(super) fn offer_to(&mut self, device: &str, encrypted: bool) {
        if let Some((on, _)) = self.shares.get_mut(device) {
            *on = true;
        }
        if encrypted {
            self.needs_password.push(device.into());
            self.tab = 1;
        }
    }

    /// The type an offer asks for, with what comes with it.
    pub(super) fn set_type(&mut self, kind: &str) {
        self.form.set("type", kind.into());
        let encrypted = kind == "receiveencrypted";
        self.form.set("fsWatcherEnabled", (!encrypted).into());
        if encrypted {
            self.form.set("ignorePerms", true.into());
            self.form.set(&format!("{DRAFT}.kind"), "none".into());
        }
        if self.editing != Editing::Existing {
            let indexed = matches!(kind, "sendreceive" | "receiveonly");
            self.form.set("blockIndexing", indexed.into());
        }
        self.suit_interval();
    }

    /// Gives the scans the interval that fits watching, unless the owner chose one.
    fn suit_interval(&mut self) {
        let now = number(&self.form.value, "rescanIntervalS");
        if ![60.0, 3600.0, 86_400.0].contains(&now) {
            return;
        }
        let interval = if text(&self.form.value, "type") == "receiveencrypted" {
            86_400u64
        } else if flag(&self.form.value, "fsWatcherEnabled") {
            3600
        } else {
            60
        };
        self.form.set("rescanIntervalS", interval.into());
    }

    pub(super) fn id(&self) -> &str {
        text(&self.form.value, "id")
    }

    pub(super) fn take_ignores(&mut self, answer: Result<JsonValue, String>) {
        self.ignores = match answer {
            Ok(answer) => {
                let lines = strings(&answer, "ignore");
                self.patterns.set_text(&lines.join("\n"));
                match text(&answer, "error") {
                    "" => Ignores::Read(lines),
                    error => Ignores::Failed(error.into()),
                }
            }
            Err(error) => Ignores::Failed(error),
        };
    }

    /// Why the folder can't be saved.
    pub(super) fn problem(&self, state: &State) -> Option<String> {
        if let Some(problem) = self.form.problem() {
            return Some(problem);
        }
        if self.editing != Editing::Defaults {
            if self.id().trim().is_empty() {
                return Some(tr!("The folder needs an ID."));
            }
            if self.editing == Editing::New && state.folder(self.id()).is_some() {
                return Some(tr!("There is a folder with that ID already."));
            }
            if text(&self.form.value, "path").trim().is_empty() {
                return Some(tr!("Choose where the folder is on this computer."));
            }
        }
        if text(&self.form.value, "type") != "receiveencrypted" {
            for device in &self.needs_password {
                if self
                    .shares
                    .get(device)
                    .is_some_and(|(on, key)| *on && key.text.is_empty())
                {
                    let name = state.device_name(device);
                    return Some(tr!(
                        "{name} is untrusted, so the folder needs an encryption password for it.",
                        name = name
                    ));
                }
            }
        }
        let versions = |name: &str| at(&self.form.value, DRAFT).map_or("", |v| text(v, name));
        if versions("kind") == "external" && versions("command").trim().is_empty() {
            return Some(tr!("The external versioning needs a command."));
        }
        if versions("kind") == "simple" && number(&self.form.value, &format!("{DRAFT}.keep")) < 1.0
        {
            return Some(tr!("Keep at least one version."));
        }
        None
    }

    /// A folder this one overlaps with.
    fn overlap(&self, state: &State) -> Option<String> {
        let home = text(&state.status, "tilde");
        let own = full(text(&self.form.value, "path"), home);
        if own.is_empty() {
            return None;
        }
        list(&state.config, "folders")
            .iter()
            .filter(|folder| text(folder, "id") != self.id())
            .find_map(|folder| {
                let other = full(text(folder, "path"), home);
                let name = folder_label(folder);
                if own == other || own.starts_with(&format!("{other}/")) {
                    Some(tr!(
                        "This path is inside the folder {name}, which Syncthing has already.",
                        name = name
                    ))
                } else if other.starts_with(&format!("{own}/")) {
                    Some(tr!(
                        "The folder {name}, which Syncthing has already, is inside this path.",
                        name = name
                    ))
                } else {
                    None
                }
            })
    }

    pub(super) fn steps(&self, state: &State) -> Vec<Step> {
        let mut folder = self.form.value.clone();
        settle(&mut folder);
        items_mut(&mut folder, "xattrFilter.entries").retain(|e| !text(e, "match").is_empty());
        let path = text(&folder, "path").trim().to_owned();
        put(&mut folder, "path", path.into());
        for (device, (on, password)) in &self.shares {
            share(&mut folder, device, *on, &password.text);
        }
        share_with_self(&mut folder, state.me());
        let lines = lines_of(&self.patterns.text);
        match self.editing {
            Editing::Defaults => vec![Step::config(move |config| {
                put(config, "defaults.folder", folder);
                put(config, "defaults.ignores.lines", lines);
            })],
            Editing::Existing => {
                let mut steps = Vec::new();
                if let Ignores::Read(old) = &self.ignores
                    && lines_of(&old.join("\n")) != lines
                {
                    steps.push(Step::Ignores {
                        folder: self.id().into(),
                        lines,
                        instead: true,
                    });
                }
                steps.push(Step::config(move |config| {
                    replace(config, "folders", "id", folder)
                }));
                steps
            }
            Editing::New if self.add_ignores => {
                let id = self.id().to_owned();
                let paused = flag(&folder, "paused");
                put(&mut folder, "paused", true.into());
                let changed = !matches!(&self.ignores, Ignores::Read(old)
                    if lines_of(&old.join("\n")) == lines);
                let again = id.clone();
                vec![
                    Step::config(move |config| replace(config, "folders", "id", folder)),
                    Step::Ignores {
                        folder: id,
                        lines,
                        instead: changed,
                    },
                    Step::config(move |config| {
                        let folders = items_mut(config, "folders");
                        if let Some(folder) = folders.iter_mut().find(|f| text(f, "id") == again) {
                            put(folder, "paused", paused.into());
                        }
                    }),
                ]
            }
            Editing::New => vec![Step::config(move |config| {
                replace(config, "folders", "id", folder);
            })],
        }
    }

    pub(super) fn title(&self) -> String {
        match self.editing {
            Editing::New => tr!("Add folder"),
            Editing::Existing => folder_label(&self.form.value),
            Editing::Defaults => tr!("Defaults for new folders"),
        }
    }

    pub(super) fn render(
        &mut self,
        cx: &mut Cx,
        state: &State,
        simulated: bool,
    ) -> (Element, Option<Asked>) {
        self.poll_dialog();
        let bar = tabs(
            "st-folder-tabs",
            &TABS.map(in_language).each_ref().map(String::as_str),
            self.tab,
        );
        if let Some(tab) = bar.selected() {
            self.tab = tab;
        }
        let body = match self.tab {
            0 => self.general(cx, state, simulated),
            1 => self.sharing(state),
            2 => self.versions(),
            3 => self.ignore(),
            _ => self.advanced(),
        };
        let mut page = column().gap(20.0).child(bar).child(body);
        let existing = self.editing == Editing::Existing;
        if self.removing {
            page = page.child(callout(
                &tr!("Remove this folder?"),
                &tr!("Syncthing stops syncing it on this computer. Its files stay here and on the other devices."),
                Tone::Warning,
            ));
        }
        let (foot, asked) = footer(self.problem(state), existing, &mut self.removing);
        (page.child(foot), asked)
    }

    fn poll_dialog(&mut self) {
        let Some(answer) = self.picking.as_mut().and_then(FileDialogHandle::poll) else {
            return;
        };
        self.picking = None;
        // Without a dialog the path is typed.
        if let Ok(Some(paths)) = answer
            && let Some(path) = paths.first()
        {
            if text(&self.form.value, "label").is_empty()
                && let Some(name) = path.file_name()
            {
                self.form
                    .set("label", name.to_string_lossy().into_owned().into());
            }
            self.form
                .set("path", path.to_string_lossy().into_owned().into());
        }
    }

    fn general(&mut self, cx: &mut Cx, state: &State, simulated: bool) -> Element {
        let mut rows = vec![
            self.form.text(
                "label",
                &tr!("Name"),
                &tr!("What you call it. It can differ on each device."),
            ),
            self.form.text(
                "group",
                &tr!("Group"),
                &tr!("Optional. Folders of a group are listed together."),
            ),
        ];
        match self.editing {
            Editing::New => rows.push(self.form.text(
                "id",
                &tr!("Folder ID"),
                &tr!("Ties the folder together: it must be exactly the same on every device."),
            )),
            Editing::Existing => {
                rows.push(settings_row(
                    &tr!("Folder ID"),
                    &tr!("The same on every device."),
                    muted(self.id()),
                ));
            }
            Editing::Defaults => {}
        }
        if self.editing == Editing::Existing {
            let path = text(&self.form.value, "path").to_owned();
            rows.push(settings_row(&tr!("Path"), &path, muted("")));
        } else {
            let choose = btn(&tr!("Choose"), Variant::Outline, Size::Sm).id("st-folder-choose");
            if choose.clicked() && self.picking.is_none() && !simulated {
                self.picking = Some(cx.open_dialog(FileDialog {
                    kind: FileDialogKind::OpenFolder,
                    title: tr!("Choose a folder to sync"),
                    accept_label: tr!("Choose"),
                    ..Default::default()
                }));
            }
            let hint = if self.editing == Editing::Defaults {
                tr!("New folders start with this path. ~ is your home folder.")
            } else {
                tr!("It is made if it doesn't exist. ~ is your home folder.")
            };
            let input = self.form.input("path", &tr!("The path"), Kind::Text);
            let control = row().gap(8.0).align_center().child(input).child(choose);
            rows.push(settings_row(&tr!("Path"), &hint, control));
        }
        let mut page = column()
            .gap(20.0)
            .child(settings_section(&tr!("Folder"), "", rows));
        if let Some(overlap) = self.overlap(state) {
            page = page.child(callout(&tr!("Folders overlap"), &overlap, Tone::Warning));
        }
        page
    }

    fn sharing(&mut self, state: &State) -> Element {
        if self.shares.is_empty() {
            return muted(&tr!(
                "There are no other devices to share with. Add one first."
            ));
        }
        let encrypts = text(&self.form.value, "type") != "receiveencrypted";
        let all = btn(&tr!("Select all"), Variant::Ghost, Size::Sm);
        let none = btn(&tr!("Select none"), Variant::Ghost, Size::Sm);
        if all.clicked() || none.clicked() {
            let on = all.clicked();
            self.shares.values_mut().for_each(|share| share.0 = on);
        }
        let own = self.id().to_owned();
        let mut rows = Vec::new();
        for (device, (on, password)) in &mut self.shares {
            let name = state
                .device(device)
                .map_or_else(|| device.clone(), device_label);
            let mut hint = in_language(state.remote_hint(device, &own));
            if self.needs_password.contains(device) {
                hint = tr!("Untrusted: it gets only encrypted data.");
            }
            let mut control = row().gap(8.0).align_center();
            if *on && encrypts {
                password.placeholder = tr!("Encryption password");
                control = control.child(text_field(password).width(180.0));
            }
            let toggle = switch(&format!("st-share {device}"), on);
            rows.push(settings_row(&name, &hint, control.child(toggle)));
        }
        let about = if encrypts {
            tr!(
                "With an encryption password, the device stores the files without being able to read them."
            )
        } else {
            tr!("The files are encrypted already, with the password of the devices that sent them.")
        };
        column()
            .gap(12.0)
            .child(settings_section(&tr!("Share with"), &about, rows))
            .child(row().gap(8.0).child(all).child(none))
    }

    fn versions(&mut self) -> Element {
        if text(&self.form.value, "type") == "receiveencrypted" {
            return muted(&tr!(
                "A folder that stores encrypted files keeps no versions."
            ));
        }
        let path = |name: &str| format!("{DRAFT}.{name}");
        let kind = text(&self.form.value, &path("kind")).to_owned();
        let about = match kind.as_str() {
            "trashcan" => {
                tr!("Files that another device replaces or deletes go to the .stversions folder.")
            }
            "simple" => {
                tr!(
                    "Old files go to the .stversions folder with their date, a number of them per file."
                )
            }
            "staggered" => {
                tr!(
                    "Old files go to the .stversions folder with their date: one per 30 seconds for an hour, one per hour for a day, one per day for 30 days and then one per week."
                )
            }
            "external" => {
                tr!(
                    "A command of your own takes the old file. It has to remove it from the folder."
                )
            }
            _ => tr!("Files that another device replaces or deletes are gone."),
        };
        let options = [
            (tr!("None"), "none"),
            (tr!("Trash can"), "trashcan"),
            (tr!("Simple"), "simple"),
            (tr!("Staggered"), "staggered"),
            (tr!("External command"), "external"),
        ];
        let mut rows =
            vec![
                self.form
                    .choice(&path("kind"), &tr!("Keep old versions"), &about, &options),
            ];
        if kind == "simple" {
            rows.push(self.form.number(
                &path("keep"),
                &tr!("Versions"),
                &tr!("How many to keep per file."),
            ));
        }
        if matches!(kind.as_str(), "trashcan" | "simple") {
            rows.push(self.form.number(
                &path("days"),
                &tr!("Days"),
                &tr!("When they are deleted. 0 keeps them."),
            ));
            rows.push(self.form.number(
                &path("size"),
                &tr!("Total size (MiB)"),
                &tr!("The oldest go when they take more. 0 has no limit."),
            ));
        }
        if kind == "staggered" {
            rows.push(self.form.number(
                &path("age"),
                &tr!("Longest time (days)"),
                &tr!("When a version is deleted. 0 keeps them."),
            ));
        }
        if kind == "external" {
            rows.push(self.form.text(
                &path("command"),
                &tr!("Command"),
                "%FOLDER_PATH% and %FILE_PATH% stand for the folder and the file in it.",
            ));
        } else if kind != "none" {
            rows.push(self.form.text(
                "versioning.fsPath",
                &tr!("Versions folder"),
                &tr!("Empty for .stversions in the folder."),
            ));
            rows.push(self.form.number(
                "versioning.cleanupIntervalS",
                &tr!("Clean up every (seconds)"),
                &tr!("0 never does."),
            ));
        }
        settings_section(
            &tr!("Versions"),
            &tr!("Copies of what other devices change on this one."),
            rows,
        )
    }

    fn ignore(&mut self) -> Element {
        if text(&self.form.value, "type") == "receiveencrypted" {
            return muted(&tr!(
                "A folder that stores encrypted files has no ignore patterns."
            ));
        }
        let mut page = column().gap(12.0);
        if self.editing == Editing::New {
            let toggle = switch("st-add-ignores", &mut self.add_ignores);
            let row = settings_row(
                &tr!("Leave files out from the start"),
                &tr!("The folder waits until its patterns are in place."),
                toggle,
            );
            page = page.child(settings_section(&tr!("Ignore patterns"), "", vec![row]));
            if !self.add_ignores {
                return page;
            }
        }
        match &self.ignores {
            Ignores::Wanted => return page.child(muted(&tr!("Reading the patterns…"))),
            Ignores::Failed(error) => {
                page = page.child(callout(
                    &tr!("The patterns can't be used"),
                    error,
                    Tone::Danger,
                ));
            }
            Ignores::Read(_) => {}
        }
        page.child(text_area(&mut self.patterns, 240.0))
            .child(muted(&patterns()))
    }

    fn advanced(&mut self) -> Element {
        let kind = text(&self.form.value, "type").to_owned();
        let existing = self.editing == Editing::Existing;
        let encrypted = kind == "receiveencrypted";
        let mut types = vec![
            (tr!("Send & receive"), "sendreceive"),
            (tr!("Send only"), "sendonly"),
            (tr!("Receive only"), "receiveonly"),
        ];
        if !existing {
            types.push((tr!("Receive encrypted"), "receiveencrypted"));
        }
        let about = match kind.as_str() {
            "sendonly" => tr!("Changes made here go to the others. Theirs are not taken over."),
            "receiveonly" => tr!("Changes of the others come here. The ones made here stay here."),
            "receiveencrypted" => {
                tr!("Stores only encrypted files, for devices that have the password.")
            }
            _ => tr!("Changes go both ways."),
        };
        let mut rows = vec![if existing && encrypted {
            settings_row(&tr!("Type"), &about, muted(&tr!("Receive encrypted")))
        } else {
            self.form.choice("type", &tr!("Type"), &about, &types)
        }];
        let chosen = text(&self.form.value, "type").to_owned();
        if chosen != kind {
            self.set_type(&chosen);
        }
        if kind != "sendonly" {
            let orders = [
                (tr!("Random"), "random"),
                (tr!("Alphabetic"), "alphabetic"),
                (tr!("Smallest first"), "smallestFirst"),
                (tr!("Largest first"), "largestFirst"),
                (tr!("Oldest first"), "oldestFirst"),
                (tr!("Newest first"), "newestFirst"),
            ];
            rows.push(self.form.choice(
                "order",
                &tr!("Order"),
                &tr!("Which files come first."),
                &orders,
            ));
        }
        rows.push(self.form.space(
            "minDiskFree",
            &tr!("Keep free"),
            &tr!("The folder stops when the disk has less space."),
        ));
        let mut page = column()
            .gap(24.0)
            .child(settings_section(&tr!("Syncing"), "", rows));

        let watched = flag(&self.form.value, "fsWatcherEnabled");
        let watch = self.form.switch(
            "fsWatcherEnabled",
            &tr!("Watch for changes"),
            &tr!("Finds most changes at once, without a scan."),
        );
        if watched != flag(&self.form.value, "fsWatcherEnabled") {
            self.suit_interval();
        }
        let interval = self.form.number(
            "rescanIntervalS",
            &tr!("Scan everything every (seconds)"),
            &tr!("0 never does."),
        );
        page = page.child(settings_section(
            &tr!("Finding changes"),
            "",
            vec![watch, interval],
        ));

        let mut rows = vec![if encrypted {
            unavailable(
                &tr!("Ignore permissions"),
                &tr!("Always on for encrypted files."),
            )
        } else {
            self.form.switch(
                "ignorePerms",
                &tr!("Ignore permissions"),
                &tr!("For file systems without them, such as FAT and Android's."),
            )
        }];
        for (name, what, needs) in [
            (
                "Ownership",
                tr!("the owner and group of files"),
                tr!(" Needs more rights than Syncthing has here."),
            ),
            ("Xattrs", tr!("extended attributes"), String::new()),
        ] {
            let (sync, send) = (format!("sync{name}"), format!("send{name}"));
            let title = if name == "Xattrs" {
                tr!("extended attributes")
            } else {
                tr!("ownership")
            };
            let both = tr!("Sync {title}", title = title);
            rows.push(
                if matches!(kind.as_str(), "sendonly" | "receiveencrypted") {
                    unavailable(&both, &tr!("This type of folder doesn't take them over."))
                } else {
                    self.form.switch(
                        &sync,
                        &both,
                        &tr!(
                            "Sends and takes over {what}.{needs}",
                            what = what,
                            needs = needs
                        ),
                    )
                },
            );
            let only = tr!("Send {title}", title = title);
            rows.push(
                if matches!(kind.as_str(), "receiveonly" | "receiveencrypted") {
                    unavailable(&only, &tr!("This type of folder sends nothing."))
                } else if flag(&self.form.value, &sync) {
                    unavailable(&only, &tr!("Part of syncing them."))
                } else {
                    self.form.switch(
                        &send,
                        &only,
                        &tr!("Sends {what} without taking over theirs.", what = what),
                    )
                },
            );
        }
        rows.push(self.form.switch(
            "blockIndexing",
            &tr!("Index blocks"),
            &tr!("Reuses parts of other files instead of downloading them, for a larger database."),
        ));
        page = page.child(settings_section(&tr!("Files"), "", rows));
        if flag(&self.form.value, "syncXattrs") || flag(&self.form.value, "sendXattrs") {
            page = page.child(self.xattrs());
        }
        page
    }

    fn xattrs(&mut self) -> Element {
        const ENTRIES: &str = "xattrFilter.entries";
        let mut rows = Vec::new();
        let mut gone = None;
        for i in 0..list(&self.form.value, ENTRIES).len() {
            let path = format!("{ENTRIES}.{i}");
            let input = self
                .form
                .input(&format!("{path}.match"), &tr!("The rule"), Kind::Text);
            let mut permit = flag(&self.form.value, &format!("{path}.permit"));
            let toggle = switch(&format!("st-xattr {i}"), &mut permit);
            put(
                &mut self.form.value,
                &format!("{path}.permit"),
                permit.into(),
            );
            let remove =
                btn(&tr!("Remove"), Variant::Ghost, Size::Sm).id(id("xattr-remove", &path));
            if remove.clicked() {
                gone = Some(i);
            }
            let control = row()
                .gap(8.0)
                .align_center()
                .child(input)
                .child(toggle)
                .child(remove);
            let title = if permit {
                tr!("Take")
            } else {
                tr!("Leave out")
            };
            rows.push(settings_row(&title, "", control));
        }
        let add = btn(&tr!("Add rule"), Variant::Outline, Size::Sm).id("st-xattr-add");
        if add.clicked() {
            items_mut(&mut self.form.value, ENTRIES).push(JsonValue::object([
                ("match", "".into()),
                ("permit", false.into()),
            ]));
        }
        if let Some(gone) = gone {
            items_mut(&mut self.form.value, ENTRIES).remove(gone);
            self.form.forget(ENTRIES);
        }
        let entries = list(&self.form.value, ENTRIES);
        let rest = if entries.iter().any(|e| text(e, "match") == "*") {
            tr!("The rules are tried in order.")
        } else if entries.iter().all(|e| !flag(e, "permit")) {
            tr!("The rules are tried in order. Anything else is taken.")
        } else {
            tr!("The rules are tried in order. Anything else is left out.")
        };
        rows.push(settings_row(
            &tr!("Another rule"),
            &tr!("A name, in which * stands for anything."),
            add,
        ));
        rows.push(self.form.number(
            "xattrFilter.maxSingleEntrySize",
            &tr!("Largest attribute (bytes)"),
            "",
        ));
        rows.push(self.form.number(
            "xattrFilter.maxTotalSize",
            &tr!("Largest total (bytes)"),
            "",
        ));
        settings_section(&tr!("Which extended attributes"), &rest, rows)
    }
}

/// This device is always one of the folder's.
fn share_with_self(folder: &mut JsonValue, me: &str) {
    if find(list(folder, "devices"), "deviceID", me).is_none() {
        share(folder, me, true, "");
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::sample;
    use super::*;

    fn apply(steps: Vec<Step>, state: &State) -> JsonValue {
        let mut config = state.config.clone();
        for step in steps {
            if let Step::Config(edit) = step {
                edit(&mut config);
            }
        }
        config
    }

    #[test]
    fn a_new_folder_is_shared_with_this_device_and_the_chosen_ones() {
        let state = sample();
        let defaults = at(&state.config, "defaults.folder")
            .expect("defaults")
            .clone();
        let mut editor = FolderEditor::new(defaults, Editing::New, &state);
        assert_eq!(
            editor.problem(&state).as_deref(),
            Some("The folder needs an ID.")
        );
        editor.form.set("id", "new-one".into());
        editor.form.set("path", "~/Documents/letters/ ".into());
        assert!(
            editor
                .overlap(&state)
                .expect("inside")
                .contains("inside the folder Documents")
        );
        editor.form.set("path", "~/Music".into());
        assert!(editor.overlap(&state).is_none());
        assert_eq!(editor.problem(&state), None);
        let device = state.others()[0].clone();
        editor.offer_to(text(&device, "deviceID"), false);
        editor.form.set("_versions.kind", "simple".into());
        editor.form.set("_versions.size", 2u64.into());
        let config = apply(editor.steps(&state), &state);
        let folder = find(list(&config, "folders"), "id", "new-one").expect("added");
        assert_eq!(list(folder, "devices").len(), 2);
        assert_eq!(text(folder, "versioning.type"), "simple");
        assert_eq!(text(folder, "versioning.params.maxSize"), "2097152");
        assert_eq!(text(folder, "versioning.params.keep"), "5");
        assert!(at(folder, "_versions").is_none());
        assert_eq!(list(&config, "folders").len(), 3);
    }

    #[test]
    fn a_folder_with_patterns_waits_for_them() {
        let state = sample();
        let defaults = at(&state.config, "defaults.folder")
            .expect("defaults")
            .clone();
        let mut editor = FolderEditor::new(defaults, Editing::New, &state);
        editor.form.set("id", "new-one".into());
        editor.add_ignores = true;
        editor.patterns.set_text("*.tmp");
        let steps = editor.steps(&state);
        assert!(
            matches!(&steps[1], Step::Ignores { folder, instead: true, .. } if folder == "new-one")
        );
        let config = apply(steps, &state);
        let folder = find(list(&config, "folders"), "id", "new-one").expect("added");
        assert!(!flag(folder, "paused"), "it starts in the end");
    }

    #[test]
    fn an_untouched_folder_is_saved_as_it_was() {
        let state = sample();
        for folder in list(&state.config, "folders") {
            let editor = FolderEditor::new(folder.clone(), Editing::Existing, &state);
            let config = apply(editor.steps(&state), &state);
            let saved = find(list(&config, "folders"), "id", editor.id()).expect("there");
            for key in [
                "label",
                "path",
                "type",
                "devices",
                "rescanIntervalS",
                "order",
            ] {
                assert_eq!(saved.get(key), folder.get(key), "{key}");
            }
            assert_eq!(
                text(saved, "versioning.type"),
                text(folder, "versioning.type")
            );
        }
    }

    #[test]
    fn the_type_brings_its_settings_along() {
        let state = sample();
        let defaults = at(&state.config, "defaults.folder")
            .expect("defaults")
            .clone();
        let mut editor = FolderEditor::new(defaults, Editing::New, &state);
        editor.set_type("receiveencrypted");
        assert_eq!(number(&editor.form.value, "rescanIntervalS"), 86_400.0);
        assert!(flag(&editor.form.value, "ignorePerms"));
        assert!(!flag(&editor.form.value, "blockIndexing"));
        editor.set_type("sendreceive");
        assert_eq!(number(&editor.form.value, "rescanIntervalS"), 3600.0);
        editor.form.set("rescanIntervalS", 500u64.into());
        editor.set_type("sendonly");
        assert_eq!(number(&editor.form.value, "rescanIntervalS"), 500.0);
    }

    #[test]
    fn an_untrusted_device_needs_a_password() {
        let mut state = sample();
        let id = text(state.others()[0], "deviceID").to_owned();
        let device = items_mut(&mut state.config, "devices")
            .iter_mut()
            .find(|d| text(d, "deviceID") == id)
            .expect("device");
        put(device, "untrusted", true.into());
        let folder = list(&state.config, "folders")[0].clone();
        let mut editor = FolderEditor::new(folder, Editing::Existing, &state);
        assert!(
            editor
                .problem(&state)
                .expect("no password")
                .contains("untrusted")
        );
        editor
            .shares
            .get_mut(&id)
            .expect("share")
            .1
            .set_text("secret");
        assert_eq!(editor.problem(&state), None);
    }
}
