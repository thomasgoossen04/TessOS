//! Syncthing's own settings, and every setting of its configuration by name.

use crate::words::in_language;
use g1::uic::tr;
use std::io::Read;

use g1::llm::JsonValue;
use g1::ui::{Element, column, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, muted, select_scrolling, settings_row, settings_section,
    tabs,
};

use super::form::{Form, Kind, id};
use super::info::About;
use super::state::{State, device_label, folder_label, when};
use super::{Asked, Go, Step, footer};
use crate::json::{at, flag, items_mut, list, members, number, put, text};
use crate::view::MENU_ROWS;

pub(super) struct OptionsEditor {
    /// The whole configuration, of which [`OptionsEditor::steps`] saves its parts.
    pub(super) form: Form,
    pub(super) tab: usize,
    /// The place of this device in the list.
    own: usize,
}

const TABS: [&str; 5] = [
    "General",
    "Web page",
    "Connections",
    "Ignored devices",
    "Ignored folders",
];

/// Letters and numbers nobody can guess.
pub(super) fn random(length: usize) -> Result<String, String> {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnopqrstuvwxyz2345679";
    let mut bytes = vec![0; length];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut bytes))
        .map_err(|e| tr!("can't make a random text: {e}", e = e))?;
    let letter = |byte: &u8| char::from(LETTERS[usize::from(byte % 32)]);
    Ok(bytes.iter().map(letter).collect())
}

/// Whether the web interface can listen there: a socket, or a port that needs no root.
fn listens(address: &str) -> bool {
    let port = address
        .rsplit_once(':')
        .map(|(_, port)| port.parse::<u16>());
    address.starts_with('/') || address.starts_with("unix://") || matches!(port, Some(Ok(1024..)))
}

impl OptionsEditor {
    pub(super) fn new(state: &State) -> OptionsEditor {
        let own = list(&state.config, "devices")
            .iter()
            .position(|device| text(device, "deviceID") == state.me());
        OptionsEditor {
            form: Form::new(state.config.clone()),
            tab: 0,
            own: own.unwrap_or(0),
        }
    }

    fn problem(&self) -> Option<String> {
        let address = text(&self.form.value, "gui.address");
        self.form.problem().or_else(|| {
            (!listens(address))
                .then(|| tr!("The address of the web page needs a port from 1024 to 65535."))
        })
    }

    pub(super) fn steps(&self) -> Vec<Step> {
        let new = self.form.value.clone();
        let own = self.own;
        vec![Step::config(move |config| {
            for part in ["options", "gui", "remoteIgnoredDevices"] {
                if let Some(value) = new.get(part) {
                    config.set(part, value.clone());
                }
            }
            for (i, device) in list(&new, "devices").iter().enumerate() {
                let same = |old: &&mut JsonValue| text(old, "deviceID") == text(device, "deviceID");
                let Some(old) = items_mut(config, "devices").iter_mut().find(same) else {
                    continue;
                };
                let ignored = list(device, "ignoredFolders").to_vec();
                put(old, "ignoredFolders", ignored.into());
                if i == own {
                    put(old, "name", text(device, "name").into());
                }
            }
        })]
    }

    pub(super) fn render(&mut self, state: &State) -> (Element, Option<Asked>) {
        let bar = tabs(
            "st-options-tabs",
            &TABS.map(in_language).each_ref().map(String::as_str),
            self.tab,
        );
        if let Some(tab) = bar.selected() {
            self.tab = tab;
        }
        let mut go = None;
        let body = match self.tab {
            0 => self.general(state, &mut go),
            1 => self.web(state),
            2 => self.connections(),
            3 => self.devices(state),
            _ => self.folders(state),
        };
        let page = column().gap(20.0).child(bar).child(body);
        let (foot, asked) = footer(self.problem(), false, &mut false);
        (page.child(foot), asked.or(go.map(Asked::Go)))
    }

    fn general(&mut self, state: &State, go: &mut Option<Go>) -> Element {
        let name = format!("devices.{}.name", self.own);
        let mut rows = vec![
            self.form.text(
                &name,
                &tr!("Device name"),
                &tr!("What the other devices call this one."),
            ),
            self.form.space(
                "options.minHomeDiskFree",
                &tr!("Keep free"),
                &tr!("On the disk with Syncthing's database."),
            ),
        ];
        let latest = number(&state.status, "urVersionMax") as u64;
        let versions: Vec<(String, String)> = (2..=latest)
            .rev()
            .map(|version| {
                (
                    tr!("On, version {version}", version = version),
                    version.to_string(),
                )
            })
            .collect();
        let mut options: Vec<(String, &str)> = versions
            .iter()
            .map(|(name, value)| (name.clone(), value.as_str()))
            .collect();
        options.extend([(tr!("Ask me"), "0"), (tr!("Off"), "-1")]);
        let preview = btn(&tr!("Preview"), Variant::Ghost, Size::Sm).id("st-report");
        if preview.clicked() {
            *go = Some(Go::Info(About::Report));
        }
        let menu = self.form.menu("options.urAccepted", &options, 160.0);
        rows.push(settings_row(
            &tr!("Anonymous usage reporting"),
            &tr!("Tells the makers of Syncthing how it is used."),
            row().gap(8.0).align_center().child(preview).child(menu),
        ));
        rows.push(settings_row(
            &tr!("Updates"),
            &tr!("Syncthing is updated with the system."),
            muted(text(&state.version, "version")),
        ));
        let folder = btn(&tr!("New folders"), Variant::Outline, Size::Sm).id("st-folder-defaults");
        let device = btn(&tr!("New devices"), Variant::Outline, Size::Sm).id("st-device-defaults");
        if folder.clicked() {
            *go = Some(Go::FolderDefaults);
        }
        if device.clicked() {
            *go = Some(Go::DeviceDefaults);
        }
        rows.push(settings_row(
            &tr!("Defaults"),
            &tr!("The settings that new ones start with. Save your changes here first."),
            row().gap(8.0).child(folder).child(device),
        ));
        settings_section(&tr!("General"), "", rows)
    }

    fn web(&mut self, state: &State) -> Element {
        let address = if flag(&state.status, "guiAddressOverridden") {
            tr!("How Syncthing is started decides it, so a change here does nothing.")
        } else {
            tr!("127.0.0.1 is this computer only, 0.0.0.0 everyone on the network.")
        };
        let mut rows = vec![self.form.text("gui.address", &tr!("Address"), &address)];
        let listens = text(&self.form.value, "gui.address");
        if listens.starts_with('/') || listens.starts_with("unix://") {
            rows.push(self.form.text(
                "gui.unixSocketPermissions",
                &tr!("Permissions of the socket"),
                &tr!("Three digits, as chmod takes them."),
            ));
        }
        rows.push(self.form.text("gui.user", &tr!("User"), ""));
        rows.push(self.form.field(
            "gui.password",
            &tr!("Password"),
            &tr!("Without one, everyone who reaches the address can change everything."),
            Kind::Secret,
        ));
        rows.push(self.form.switch(
            "gui.useTLS",
            &tr!("Use HTTPS"),
            &tr!("With a certificate of its own."),
        ));
        rows.push(self.form.switch(
            "options.startBrowser",
            &tr!("Open it when Syncthing starts"),
            &tr!("Not when TessOS starts it."),
        ));
        rows.push(self.form.choice(
            "gui.theme",
            &tr!("Theme"),
            "",
            &[
                (tr!("Follow the browser"), "default"),
                (tr!("Light"), "light"),
                (tr!("Dark"), "dark"),
                (tr!("Black"), "black"),
            ],
        ));
        let generate = btn(&tr!("Make a new one"), Variant::Outline, Size::Sm).id("st-api-key");
        if generate.clicked()
            && let Ok(key) = random(32)
        {
            self.form.set("gui.apiKey", key.into());
        }
        let input = self
            .form
            .input("gui.apiKey", &tr!("The API key"), Kind::Secret);
        rows.push(settings_row(
            &tr!("API key"),
            &tr!("For programs that control Syncthing, as this page does."),
            row().gap(8.0).align_center().child(input).child(generate),
        ));
        settings_section(
            &tr!("Web page"),
            &tr!("Syncthing's own interface, in a browser."),
            rows,
        )
    }

    fn connections(&mut self) -> Element {
        let find = vec![
            self.form.switch(
                "options.localAnnounceEnabled",
                &tr!("On the local network"),
                &tr!("Finds devices that are near."),
            ),
            self.form.switch(
                "options.globalAnnounceEnabled",
                &tr!("Over the internet"),
                &tr!("Asks discovery servers for the addresses of your devices."),
            ),
            self.form.field(
                "options.globalAnnounceServers",
                &tr!("Discovery servers"),
                &tr!("With commas between them. default is Syncthing's own."),
                Kind::List,
            ),
        ];
        let reach = vec![
            self.form.switch(
                "options.natEnabled",
                &tr!("Open a port in the router"),
                &tr!("With UPnP or NAT-PMP, so that devices elsewhere can connect."),
            ),
            self.form.switch(
                "options.relaysEnabled",
                &tr!("Use relays"),
                &tr!("Servers that pass on the encrypted data when two devices can't reach each other."),
            ),
            self.form.field(
                "options.listenAddresses",
                &tr!("Listen on"),
                "With commas between them, such as tcp://:22000. default is all.",
                Kind::List,
            ),
        ];
        let limits = vec![
            self.form
                .number("options.maxRecvKbps", &tr!("Download"), ""),
            self.form.number("options.maxSendKbps", &tr!("Upload"), ""),
            self.form.switch(
                "options.limitBandwidthInLan",
                &tr!("Limit the local network too"),
                "",
            ),
        ];
        column()
            .gap(24.0)
            .child(settings_section(&tr!("Finding devices"), "", find))
            .child(settings_section(&tr!("Reaching devices"), "", reach))
            .child(settings_section(
                &tr!("Limits"),
                &tr!("In KiB a second, for everything together. 0 has no limit."),
                limits,
            ))
    }

    fn devices(&mut self, state: &State) -> Element {
        const PATH: &str = "remoteIgnoredDevices";
        let mut rows = Vec::new();
        let mut gone = None;
        for (i, device) in list(&self.form.value, PATH).iter().enumerate() {
            let own = text(device, "deviceID");
            let hint = tr!(
                "{own}, since {now}",
                own = own,
                now = when(text(device, "time"), state.now())
            );
            let stop =
                btn(&tr!("Stop ignoring"), Variant::Outline, Size::Sm).id(id("unignore", own));
            if stop.clicked() {
                gone = Some(i);
            }
            rows.push(settings_row(&device_label(device), &hint, stop));
        }
        if let Some(gone) = gone {
            items_mut(&mut self.form.value, PATH).remove(gone);
        }
        if rows.is_empty() {
            return muted(&tr!("You ignore no devices."));
        }
        settings_section(
            &tr!("Ignored devices"),
            &tr!("They can ask again once you stop."),
            rows,
        )
    }

    fn folders(&mut self, state: &State) -> Element {
        let mut rows = Vec::new();
        let mut gone = None;
        for (d, device) in list(&self.form.value, "devices").iter().enumerate() {
            for (i, folder) in list(device, "ignoredFolders").iter().enumerate() {
                let hint = tr!(
                    "From {device}, since {now}",
                    device = device_label(device),
                    now = when(text(folder, "time"), state.now())
                );
                let key = format!("{} {}", text(device, "deviceID"), text(folder, "id"));
                let stop =
                    btn(&tr!("Stop ignoring"), Variant::Outline, Size::Sm).id(id("unignore", &key));
                if stop.clicked() {
                    gone = Some((d, i));
                }
                rows.push(settings_row(&folder_label(folder), &hint, stop));
            }
        }
        if let Some((device, folder)) = gone {
            let path = format!("devices.{device}.ignoredFolders");
            items_mut(&mut self.form.value, &path).remove(folder);
        }
        if rows.is_empty() {
            return muted(&tr!("You ignore no folders."));
        }
        settings_section(
            &tr!("Ignored folders"),
            &tr!("They are offered again once you stop."),
            rows,
        )
    }
}

/// Every setting of the configuration, by the name Syncthing has for it.
pub(super) struct AdvancedEditor {
    form: Form,
    old: JsonValue,
    part: usize,
    open: bool,
}

/// `maxSendKbps` as `Max Send Kbps`.
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in name.chars() {
        if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
        }
        if out.is_empty() {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        before = c;
    }
    out
}

/// The parts of the configuration with their paths.
fn parts(config: &JsonValue) -> Vec<(String, String)> {
    let mut parts: Vec<(String, String)> = [
        (tr!("Options"), "options"),
        (tr!("Web page"), "gui"),
        ("LDAP".into(), "ldap"),
        (tr!("New folders"), "defaults.folder"),
        (tr!("New devices"), "defaults.device"),
        (tr!("Ignore patterns of new folders"), "defaults.ignores"),
    ]
    .map(|(name, path)| (name.to_owned(), path.to_owned()))
    .to_vec();
    for (i, folder) in list(config, "folders").iter().enumerate() {
        parts.push((
            tr!("Folder {folder}", folder = folder_label(folder)),
            format!("folders.{i}"),
        ));
    }
    for (i, device) in list(config, "devices").iter().enumerate() {
        parts.push((
            tr!("Device {device}", device = device_label(device)),
            format!("devices.{i}"),
        ));
    }
    parts
}

impl AdvancedEditor {
    pub(super) fn new(state: &State) -> AdvancedEditor {
        AdvancedEditor {
            form: Form::new(state.config.clone()),
            old: state.config.clone(),
            part: 0,
            open: false,
        }
    }

    pub(super) fn steps(&self) -> Vec<Step> {
        let changed: Vec<(String, JsonValue)> = members(&self.form.value)
            .iter()
            .filter(|(name, value)| self.old.get(name) != Some(value))
            .cloned()
            .collect();
        vec![Step::config(move |config| {
            for (name, value) in changed {
                config.set(&name, value);
            }
        })]
    }

    pub(super) fn render(&mut self) -> (Element, Option<Asked>) {
        let parts = parts(&self.form.value);
        let names: Vec<&str> = parts.iter().map(|(name, _)| name.as_str()).collect();
        self.part = self.part.min(parts.len() - 1);
        let menu = select_scrolling(
            "st-advanced",
            &names,
            &mut self.part,
            &mut self.open,
            MENU_ROWS,
        )
        .width(260.0);
        let (name, path) = &parts[self.part];
        let part = at(&self.form.value, path).cloned().unwrap_or_default();
        let mut rows = Vec::new();
        for (key, value) in members(&part) {
            let title = spaced(key);
            let path = format!("{path}.{key}");
            rows.push(match value {
                JsonValue::Bool(_) => self.form.switch(&path, &title, ""),
                JsonValue::Number(_) => self.form.field(&path, &title, "", Kind::Signed),
                JsonValue::String(_) if key == "password" || key == "apiKey" => {
                    self.form.field(&path, &title, "", Kind::Secret)
                }
                JsonValue::String(_) => self.form.text(&path, &title, ""),
                JsonValue::Array(_) if path == "defaults.ignores.lines" => {
                    self.form.lines(&path, &tr!("One pattern per line."), 200.0)
                }
                JsonValue::Array(items)
                    if items
                        .iter()
                        .all(|i| i.as_str().is_some() || i.as_f64().is_some()) =>
                {
                    // An empty list may be one of objects, which text would break.
                    if key == "ignoredFolders" || key == "devices" {
                        continue;
                    }
                    self.form
                        .field(&path, &title, &tr!("With commas between."), Kind::List)
                }
                _ => continue,
            });
        }
        let page = column()
            .gap(20.0)
            .child(callout(
                &tr!("Be careful"),
                &tr!(
                    "A wrong setting here can damage your folders or keep Syncthing from starting."
                ),
                Tone::Warning,
            ))
            .child(settings_row(&tr!("Settings of"), "", menu))
            .child(settings_section(name, "", rows));
        let (foot, asked) = footer(self.form.problem(), false, &mut false);
        (page.child(foot), asked)
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::{find, sample};
    use super::*;

    fn apply(steps: Vec<Step>, mut config: JsonValue) -> JsonValue {
        for step in steps {
            if let Step::Config(edit) = step {
                edit(&mut config);
            }
        }
        config
    }

    #[test]
    fn saving_keeps_what_changed_elsewhere_meanwhile() {
        let state = sample();
        let mut editor = OptionsEditor::new(&state);
        let own = editor.own;
        editor.form.set("options.natEnabled", false.into());
        editor
            .form
            .set(&format!("devices.{own}.name"), "desk".into());
        let mut now = state.config.clone();
        put(&mut now, "folders.0.paused", true.into());
        let other = usize::from(own == 0);
        put(&mut now, &format!("devices.{other}.paused"), true.into());
        let saved = apply(editor.steps(), now);
        assert!(!flag(&saved, "options.natEnabled"));
        assert!(flag(&saved, "folders.0.paused"));
        assert!(flag(&saved, &format!("devices.{other}.paused")));
        let me = find(list(&saved, "devices"), "deviceID", state.me()).expect("this device");
        assert_eq!(text(me, "name"), "desk");
    }

    #[test]
    fn advanced_settings_save_only_the_part_that_changed() {
        let state = sample();
        let mut editor = AdvancedEditor::new(&state);
        editor
            .form
            .set("folders.0.maxConflicts", JsonValue::Number(-1.0));
        let mut now = state.config.clone();
        put(&mut now, "options.natEnabled", false.into());
        let saved = apply(editor.steps(), now);
        assert_eq!(number(&saved, "folders.0.maxConflicts"), -1.0);
        assert!(!flag(&saved, "options.natEnabled"));
    }

    #[test]
    fn addresses_need_a_port_that_is_free_for_all() {
        for good in ["127.0.0.1:8384", ":8384", "[::1]:9000", "/run/st.sock"] {
            assert!(listens(good), "{good}");
        }
        for bad in ["127.0.0.1", "127.0.0.1:80", "", "host:99999"] {
            assert!(!listens(bad), "{bad}");
        }
        assert_eq!(random(32).expect("random").len(), 32);
        assert_eq!(spaced("maxSendKbps"), "Max Send Kbps");
        assert_eq!(spaced("useTLS"), "Use TLS");
    }
}
