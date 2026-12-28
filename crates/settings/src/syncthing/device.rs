//! Adding another device and editing one, or the settings new ones start with.

use crate::words::in_language;
use g1::uic::tr;
use std::collections::BTreeMap;

use g1::llm::JsonValue;
use g1::ui::{Element, TextField, column, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, muted, settings_row, settings_section, tabs, text_field,
};

use super::folder::Editing;
use super::form::{Form, Kind, id, unavailable};
use super::state::{State, device_label, find, folder_label, replace, share, short};
use super::{Asked, Step, footer};
use crate::json::{flag, items_mut, list, members, put, text};
use crate::view::switch;

pub(super) struct DeviceEditor {
    pub(super) form: Form,
    pub(super) editing: Editing,
    pub(super) tab: usize,
    /// The folders: whether they are shared, and the password they are encrypted with.
    pub(super) shares: BTreeMap<String, (bool, TextField)>,
    removing: bool,
}

const TABS: [&str; 3] = ["General", "Sharing", "Advanced"];

/// The letters and numbers of a device's id, which may be written with spaces and dashes.
fn plain(id: &str) -> String {
    id.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase()
}

impl DeviceEditor {
    pub(super) fn new(device: JsonValue, editing: Editing, state: &State) -> DeviceEditor {
        let device_id = text(&device, "deviceID");
        let shares = state
            .sorted_folders()
            .into_iter()
            .map(|folder| {
                let share = find(list(folder, "devices"), "deviceID", device_id)
                    .filter(|_| !device_id.is_empty());
                let password = share.map_or("", |share| text(share, "encryptionPassword"));
                let field = TextField::new(password).with_secret();
                (text(folder, "id").to_owned(), (share.is_some(), field))
            })
            .collect();
        DeviceEditor {
            form: Form::new(device),
            editing,
            tab: 0,
            shares,
            removing: false,
        }
    }

    pub(super) fn id(&self) -> &str {
        text(&self.form.value, "deviceID")
    }

    pub(super) fn problem(&self, state: &State) -> Option<String> {
        if let Some(problem) = self.form.problem() {
            return Some(problem);
        }
        if self.editing == Editing::New {
            let own = plain(self.id());
            if own.is_empty() {
                return Some(tr!("Enter the ID of the other device."));
            }
            if ![52, 56].contains(&own.len()) || !own.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Some(tr!(
                    "That is not a device ID: it has 56 letters and numbers."
                ));
            }
            let known = list(&state.config, "devices");
            if known
                .iter()
                .any(|device| plain(text(device, "deviceID")) == own)
            {
                return Some(tr!("That device is there already."));
            }
        }
        if flag(&self.form.value, "untrusted") {
            for (folder, (on, password)) in &self.shares {
                let encrypted = state
                    .folder(folder)
                    .is_some_and(|folder| text(folder, "type") == "receiveencrypted");
                if *on && !encrypted && password.text.is_empty() {
                    let name = state.folder_name(folder);
                    return Some(tr!(
                        "The device is untrusted, so the folder {name} needs an encryption password.",
                        name = name
                    ));
                }
            }
        }
        None
    }

    pub(super) fn steps(&self) -> Vec<Step> {
        let mut device = self.form.value.clone();
        if self.editing == Editing::Defaults {
            return vec![Step::config(move |config| {
                put(config, "defaults.device", device);
            })];
        }
        let own = if self.editing == Editing::New {
            plain(self.id())
        } else {
            self.id().to_owned()
        };
        put(&mut device, "deviceID", own.as_str().into());
        if list(&device, "addresses").is_empty() {
            put(&mut device, "addresses", vec!["dynamic".into()].into());
        }
        let shares: Vec<(String, bool, String)> = self
            .shares
            .iter()
            .map(|(folder, (on, password))| (folder.clone(), *on, password.text.clone()))
            .collect();
        vec![Step::config(move |config| {
            replace(config, "devices", "deviceID", device);
            for folder in items_mut(config, "folders") {
                let found = shares.iter().find(|(id, ..)| id == text(folder, "id"));
                if let Some((_, on, password)) = found {
                    share(folder, &own, *on, password);
                }
            }
        })]
    }

    pub(super) fn title(&self) -> String {
        match self.editing {
            Editing::New => tr!("Add device"),
            Editing::Existing => device_label(&self.form.value),
            Editing::Defaults => tr!("Defaults for new devices"),
        }
    }

    pub(super) fn render(&mut self, state: &State) -> (Element, Option<Asked>) {
        let bar = tabs(
            "st-device-tabs",
            &TABS.map(in_language).each_ref().map(String::as_str),
            self.tab,
        );
        if let Some(tab) = bar.selected() {
            self.tab = tab;
        }
        let body = match self.tab {
            0 => self.general(state),
            1 => self.sharing(state),
            _ => self.advanced(state),
        };
        let mut page = column().gap(20.0).child(bar).child(body);
        let own = self.id() == state.me();
        if self.removing {
            page = page.child(callout(
                &tr!("Remove this device?"),
                &tr!("It gets no more changes from this computer and sends none. The files stay on both."),
                Tone::Warning,
            ));
            let by = text(&self.form.value, "introducedBy");
            if state
                .device(by)
                .is_some_and(|device| flag(device, "introducer"))
            {
                let name = state.device_name(by);
                page = page.child(muted(&tr!(
                    "{name} introduced it and will add it again, unless you remove it there too.",
                    name = name
                )));
            }
        }
        let removable = self.editing == Editing::Existing && !own;
        let (foot, asked) = footer(self.problem(state), removable, &mut self.removing);
        (page.child(foot), asked)
    }

    fn general(&mut self, state: &State) -> Element {
        let mut rows = Vec::new();
        match self.editing {
            Editing::New => {
                rows.push(self.form.text(
                    "deviceID",
                    &tr!("Device ID"),
                    &tr!("On the other device: Show ID. This one has to be added there too."),
                ));
            }
            Editing::Existing => {
                let own = self.id().to_owned();
                rows.push(settings_row(&tr!("Device ID"), &own, muted("")));
            }
            Editing::Defaults => {}
        }
        let hint = if self.id() == state.me() {
            tr!("Other devices suggest it as the name of this one.")
        } else {
            tr!("Empty takes the name the device gives itself.")
        };
        rows.push(self.form.text("name", &tr!("Name"), &hint));
        rows.push(self.form.text(
            "group",
            &tr!("Group"),
            &tr!("Optional. Devices of a group are listed together."),
        ));
        let mut page = column()
            .gap(24.0)
            .child(settings_section(&tr!("Device"), "", rows));
        if self.editing == Editing::New {
            let near: Vec<&str> = members(&state.discovery)
                .iter()
                .map(|(id, _)| id.as_str())
                .filter(|id| state.device(id).is_none())
                .take(5)
                .collect();
            let mut rows = Vec::new();
            for device in near {
                let pick = btn(&tr!("Use"), Variant::Outline, Size::Sm).id(id("near", device));
                if pick.clicked() {
                    self.form.set("deviceID", device.into());
                }
                rows.push(settings_row(short(device), device, pick));
            }
            if !rows.is_empty() {
                page = page.child(settings_section(&tr!("On this network"), "", rows));
            }
        }
        page
    }

    fn sharing(&mut self, state: &State) -> Element {
        let mut page = column().gap(24.0);
        if self.id() != state.me() || self.editing == Editing::New {
            let rows = if flag(&self.form.value, "untrusted") {
                vec![unavailable(
                    &tr!("Introducer and automatic folders"),
                    &tr!("Not for an untrusted device."),
                )]
            } else {
                vec![
                    self.form.switch(
                        "introducer",
                        &tr!("Introducer"),
                        &tr!("Adds the devices it shares folders with here too."),
                    ),
                    self.form.switch(
                        "autoAcceptFolders",
                        &tr!("Accept its folders"),
                        &tr!("Adds the folders it offers without asking, at the default path."),
                    ),
                ]
            };
            page = page.child(settings_section(&tr!("What it may do"), "", rows));
        }
        if self.editing == Editing::Defaults || self.id() == state.me() {
            return page;
        }
        if self.shares.is_empty() {
            return page.child(muted(&tr!("There are no folders to share yet.")));
        }
        let all = btn(&tr!("Select all"), Variant::Ghost, Size::Sm);
        let none = btn(&tr!("Select none"), Variant::Ghost, Size::Sm);
        if all.clicked() || none.clicked() {
            let on = all.clicked();
            self.shares.values_mut().for_each(|share| share.0 = on);
        }
        let own = self.id().to_owned();
        let mut rows = Vec::new();
        for (folder, (on, password)) in &mut self.shares {
            let known = state.folder(folder);
            let name = known.map_or_else(|| folder.clone(), folder_label);
            let encrypted = known.is_some_and(|f| text(f, "type") == "receiveencrypted");
            let mut control = row().gap(8.0).align_center();
            if *on && !encrypted {
                password.placeholder = tr!("Encryption password");
                control = control.child(text_field(password).width(180.0));
            }
            let toggle = switch(&format!("st-share {folder}"), on);
            let hint = in_language(state.remote_hint(&own, folder));
            rows.push(settings_row(&name, &hint, control.child(toggle)));
        }
        page.child(settings_section(
            &tr!("Shared folders"),
            &tr!("With an encryption password, the device stores the files without being able to read them."),
            rows,
        ))
        .child(row().gap(8.0).child(all).child(none))
    }

    fn advanced(&mut self, state: &State) -> Element {
        let mut rows = Vec::new();
        if self.id() != state.me() || self.editing == Editing::New {
            rows.push(self.form.field(
                "addresses",
                &tr!("Addresses"),
                "dynamic finds it by itself. Or tcp://host:port, with commas between several.",
                Kind::List,
            ));
        }
        rows.push(self.form.choice(
            "compression",
            &tr!("Compression"),
            &tr!("What is made smaller on the way."),
            &[
                (tr!("Everything"), "always"),
                (tr!("Only metadata"), "metadata"),
                (tr!("Nothing"), "never"),
            ],
        ));
        rows.push(self.form.number(
            "numConnections",
            &tr!("Connections"),
            &tr!("How many at once. 0 lets Syncthing decide; the higher of both devices counts."),
        ));
        let mut page = column()
            .gap(24.0)
            .child(settings_section(&tr!("Connection"), "", rows));
        page = page.child(settings_section(
            &tr!("Limits"),
            &tr!("In KiB a second, over all connections to the device. 0 has no limit."),
            vec![
                self.form.number("maxRecvKbps", &tr!("Download"), ""),
                self.form.number("maxSendKbps", &tr!("Upload"), ""),
            ],
        ));
        if self.id() != state.me() || self.editing == Editing::New {
            let trust = self.form.switch(
                "untrusted",
                &tr!("Untrusted"),
                &tr!("Every folder shared with it needs a password and is sent encrypted."),
            );
            if flag(&self.form.value, "untrusted") {
                put(&mut self.form.value, "introducer", false.into());
                put(&mut self.form.value, "autoAcceptFolders", false.into());
            }
            page = page.child(settings_section(&tr!("Trust"), "", vec![trust]));
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::sample;
    use super::*;
    use crate::json::at;

    const ID: &str = "mfzwi3d-bonsgyc-yltmrwg-c43enr5-qxgzdmm-fzwi3dp-bonsgyy-ltmrwad";

    #[test]
    fn a_device_is_added_with_its_folders() {
        let state = sample();
        let defaults = at(&state.config, "defaults.device")
            .expect("defaults")
            .clone();
        let mut editor = DeviceEditor::new(defaults, Editing::New, &state);
        assert!(editor.shares.values().all(|(on, _)| !on));
        assert!(editor.problem(&state).is_some());
        editor.form.set("deviceID", "ABC-123".into());
        assert!(
            editor
                .problem(&state)
                .expect("too short")
                .contains("not a device ID")
        );
        editor
            .form
            .set("deviceID", state.me().to_lowercase().into());
        assert!(editor.problem(&state).expect("known").contains("already"));
        editor.form.set("deviceID", format!(" {ID} ").into());
        assert_eq!(editor.problem(&state), None);
        editor.shares.get_mut("photo-album").expect("folder").0 = true;
        editor.form.set("untrusted", true.into());
        assert!(
            editor
                .problem(&state)
                .expect("no password")
                .contains("Photos")
        );
        editor
            .shares
            .get_mut("photo-album")
            .expect("folder")
            .1
            .set_text("secret");
        assert_eq!(editor.problem(&state), None);

        let mut config = state.config.clone();
        for step in editor.steps() {
            if let Step::Config(edit) = step {
                edit(&mut config);
            }
        }
        let id = plain(ID);
        let device = find(list(&config, "devices"), "deviceID", &id).expect("added");
        assert_eq!(text(device, "addresses.0"), "dynamic");
        let shared = |folder: &str| {
            let folder = find(list(&config, "folders"), "id", folder).expect("folder");
            find(list(folder, "devices"), "deviceID", &id).map(|s| text(s, "encryptionPassword"))
        };
        assert_eq!(shared("photo-album"), Some("secret"));
        assert_eq!(shared("abcde-fghij"), None);
    }
}
