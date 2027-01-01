//! The Keybinds page: the desktop's shortcuts, which can get other keys or be turned off, and
//! shortcuts of the owner's own that run a command. The changes are the keybinds block of
//! `desktop.lua`, which Hyprland loads after its own shortcuts.

use crate::words::in_language;
use g1::uic::tr;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, TextField, column, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, kbd, muted, select_scrolling, settings_row,
    settings_section, text_field, toggle_group,
};
use tess_bar::Block;

use crate::work::{Job, Work};

struct Action {
    /// Its name in the block.
    id: &'static str,
    title: &'static str,
    /// As `hyprland.lua` binds it.
    keys: &'static str,
    lua: &'static str,
}

/// The shortcuts of `crates/installer/files/hyprland.lua` that can change, with its dispatchers.
const ACTIONS: [Action; 18] = [
    Action {
        id: "terminal",
        title: "Open a terminal",
        keys: "SUPER + Return",
        lua: r#"hl.dsp.exec_cmd("grep -qx 0x1af4 /sys/class/drm/card*/device/vendor && export LIBGL_ALWAYS_SOFTWARE=1; exec ghostty")"#,
    },
    Action {
        id: "search",
        title: "Spotlight search",
        keys: "ALT + Space",
        lua: r#"hl.dsp.exec_cmd("tess-shell toggle search")"#,
    },
    Action {
        id: "tess",
        title: "Tess",
        keys: "SUPER + T",
        lua: r#"hl.dsp.exec_cmd("tess-shell toggle tess")"#,
    },
    Action {
        id: "files",
        title: "Files",
        keys: "SUPER + F",
        lua: r#"hl.dsp.exec_cmd("tess-files")"#,
    },
    Action {
        id: "snip",
        title: "Snipping tool",
        keys: "SUPER + S",
        lua: r#"hl.dsp.exec_cmd("tess-snip")"#,
    },
    Action {
        id: "close",
        title: "Close the window",
        keys: "SUPER + Q",
        lua: "hl.dsp.window.close()",
    },
    Action {
        id: "minimize",
        title: "Minimize the window",
        keys: "SUPER + M",
        lua: r#"function() local w = hl.get_active_window() if w and w.workspace and w.workspace.id then hl.dispatch(hl.dsp.window.move({ window = w, workspace = "special:tess-minimized-" .. w.workspace.id, follow = false })) end end"#,
    },
    Action {
        id: "maximize",
        title: "Maximize the window",
        keys: "SUPER + Space",
        lua: r#"hl.dsp.window.fullscreen({ mode = "maximized", action = "toggle" })"#,
    },
    Action {
        id: "fill-width",
        title: "Fill remaining space",
        keys: "SUPER + SHIFT + Space",
        lua: r#"hl.dsp.exec_cmd("tess-shell fill-width")"#,
    },
    Action {
        id: "float",
        title: "Float or tile the window",
        keys: "SUPER + SHIFT + F",
        lua: r#"hl.dsp.window.float({ action = "toggle" })"#,
    },
    Action {
        id: "switch",
        title: "Switch windows",
        keys: "ALT + Tab",
        lua: r#"function() tess_switching = true hl.exec_cmd("tess-switch next") end"#,
    },
    Action {
        id: "switch-back",
        title: "Switch windows backwards",
        keys: "ALT + SHIFT + Tab",
        lua: r#"function() tess_switching = true hl.exec_cmd("tess-switch back") end"#,
    },
    Action {
        id: "notifications",
        title: "Past notifications",
        keys: "SUPER + N",
        lua: r#"hl.dsp.exec_cmd("tess-notifications history")"#,
    },
    Action {
        id: "clipboard",
        title: "Clipboard history",
        keys: "SUPER + V",
        lua: r#"hl.dsp.exec_cmd("tess-clipboard")"#,
    },
    Action {
        id: "tasks",
        title: "Task manager",
        keys: "CTRL + SHIFT + Escape",
        lua: r#"hl.dsp.exec_cmd("tess-tasks")"#,
    },
    Action {
        id: "lock",
        title: "Lock the session",
        keys: "SUPER + L",
        lua: r#"hl.dsp.exec_cmd("tess-shell lock")"#,
    },
    Action {
        id: "power",
        title: "Power menu",
        keys: "SUPER + P",
        lua: r#"hl.dsp.exec_cmd("tess-bar power-menu")"#,
    },
    Action {
        id: "logout",
        title: "Log out",
        keys: "SUPER + SHIFT + E",
        lua: r#"hl.dsp.exec_cmd("tess-bar power logout")"#,
    },
];

/// The name of the owner's own shortcuts in the block.
const OWN: &str = "own";

const MODS: [(&str, &str); 4] = [
    ("SUPER", "Super"),
    ("CTRL", "Ctrl"),
    ("ALT", "Alt"),
    ("SHIFT", "Shift"),
];

/// The keys offered besides letters, digits and F1 to F12: Hyprland's name and ours.
const KEYS: [(&str, &str); 25] = [
    ("Return", "Enter"),
    ("Space", "Space"),
    ("Tab", "Tab"),
    ("Escape", "Esc"),
    ("BackSpace", "Backspace"),
    ("Delete", "Delete"),
    ("Insert", "Insert"),
    ("Home", "Home"),
    ("End", "End"),
    ("Page_Up", "Page Up"),
    ("Page_Down", "Page Down"),
    ("left", "Left"),
    ("right", "Right"),
    ("up", "Up"),
    ("down", "Down"),
    ("Print", "Print Screen"),
    ("minus", "-"),
    ("equal", "="),
    ("comma", ","),
    ("period", "."),
    ("slash", "/"),
    ("semicolon", ";"),
    ("apostrophe", "'"),
    ("grave", "`"),
    ("backslash", "\\"),
];

/// Every key offered: Hyprland's name and ours.
fn all_keys() -> Vec<(String, String)> {
    let same = |name: String| (name.clone(), name);
    ('A'..='Z')
        .chain('0'..='9')
        .map(|c| same(c.to_string()))
        .chain(KEYS.map(|(key, name)| (key.to_owned(), name.to_owned())))
        .chain((1..=12).map(|n| same(format!("F{n}"))))
        .collect()
}

/// Keys pressed together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Keys {
    /// Which of [`MODS`] are held.
    mods: [bool; 4],
    key: String,
}

impl Keys {
    /// Reads Hyprland's `SUPER + SHIFT + E`, with a key of [`all_keys`].
    fn parse(text: &str) -> Option<Keys> {
        let mut keys = Keys::default();
        let mut parts: Vec<&str> = text.split(" + ").collect();
        let key = parts.pop()?;
        for part in parts {
            keys.mods[MODS.iter().position(|(name, _)| *name == part)?] = true;
        }
        keys.key = all_keys().into_iter().find(|(name, _)| name == key)?.0;
        Some(keys)
    }

    fn join(
        &self,
        mods: impl Fn(&(&'static str, &'static str)) -> &'static str,
        key: &str,
    ) -> String {
        let held = MODS.iter().zip(self.mods).filter(|(_, held)| *held);
        let mut parts: Vec<&str> = held.map(|(name, _)| mods(name)).collect();
        parts.push(key);
        parts.join(" + ")
    }

    fn hyprland(&self) -> String {
        self.join(|m| m.0, &self.key)
    }

    fn pretty(&self) -> String {
        let keys = all_keys();
        let name = keys
            .iter()
            .find(|(key, _)| *key == self.key)
            .map_or("", |(_, name)| name);
        self.join(|m| m.1, name)
    }

    /// Why these keys can't be a shortcut: typing would trigger it.
    fn problem(&self) -> Option<String> {
        let function = self.key == "Print" || self.key.len() > 1 && self.key.starts_with('F');
        (!function && !self.mods[..3].contains(&true))
            .then(|| tr!("Add Super, Ctrl or Alt, or typing would trigger it."))
    }

    /// What the desktop does with these keys that this page can't change.
    fn fixed(&self) -> Option<String> {
        let digit = ("1"..="9").contains(&self.key.as_str()) && self.key.len() == 1;
        match self.mods {
            [true, false, false, false]
                if ["left", "right", "up", "down"].contains(&self.key.as_str()) =>
            {
                Some(tr!("Move the focus"))
            }
            [true, false, false, false] if digit => Some(tr!("Show a workspace")),
            [true, false, false, true] if digit => Some(tr!("Move the window to a workspace")),
            _ => None,
        }
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn unquote(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// What the owner changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Binds {
    /// Of an action of [`ACTIONS`]: its new keys, or `None` when it is off.
    changed: BTreeMap<&'static str, Option<Keys>>,
    /// Keys and the command they run.
    own: Vec<(Keys, String)>,
}

impl Binds {
    fn keys(&self, action: &Action) -> Option<Keys> {
        match self.changed.get(action.id) {
            Some(keys) => keys.clone(),
            None => Keys::parse(action.keys),
        }
    }

    /// The block's Lua. Old keys are all freed before any is bound, so an action can take
    /// another's.
    fn lua(&self) -> String {
        let actions = || {
            ACTIONS
                .iter()
                .filter_map(|a| Some((a, self.changed.get(a.id)?)))
        };
        let mut lua = String::new();
        for (action, _) in actions() {
            lua += &format!("hl.unbind(\"{}\") -- {}\n", action.keys, action.id);
        }
        for (action, keys) in actions() {
            if let Some(keys) = keys {
                lua += &format!(
                    "hl.bind(\"{}\", {}) -- {}\n",
                    keys.hyprland(),
                    action.lua,
                    action.id
                );
            }
        }
        for (keys, command) in &self.own {
            lua += &format!(
                "hl.bind(\"{}\", hl.dsp.exec_cmd({})) -- {OWN}\n",
                keys.hyprland(),
                quote(command)
            );
        }
        lua
    }

    /// Reads what [`Binds::lua`] wrote.
    fn parse(lua: &str) -> Binds {
        let mut binds = Binds::default();
        for line in lua.lines() {
            let Some((call, id)) = line.rsplit_once(" -- ") else {
                continue;
            };
            let keys = call.split('"').nth(1).and_then(Keys::parse);
            let action = ACTIONS.iter().find(|a| a.id == id);
            if let Some(action) = action {
                let keys = keys.filter(|_| call.starts_with("hl.bind("));
                binds.changed.insert(action.id, keys);
            } else if id == OWN
                && let Some(keys) = keys
                && let Some((_, command)) = call.split_once("hl.dsp.exec_cmd(\"")
                && let Some(command) = command.strip_suffix("\"))")
            {
                binds.own.push((keys, unquote(command)));
            }
        }
        binds
    }

    /// What uses `keys` already, besides the action `except`.
    fn user_of(&self, keys: &Keys, except: &str) -> Option<String> {
        if let Some(fixed) = keys.fixed() {
            return Some(fixed);
        }
        ACTIONS
            .iter()
            .find(|a| a.id != except && self.keys(a).as_ref() == Some(keys))
            .map(|a| in_language(a.title))
            .or_else(|| {
                let own = self.own.iter().find(|(own, _)| own == keys);
                own.map(|(_, command)| command.clone())
            })
    }

    /// Why `keys` can't go to the action `id`.
    fn problem(&self, keys: &Keys, id: &str) -> Option<String> {
        if let Some(problem) = keys.problem() {
            return Some(problem);
        }
        let user = self.user_of(keys, id)?;
        Some(tr!(
            "{pretty} is used by “{user}”.",
            pretty = keys.pretty(),
            user = user
        ))
    }
}

fn save(home: &Path, binds: &Binds) -> Result<(), String> {
    crate::hypr::save_block(home, Block::Keybinds, &binds.lua())?;
    crate::hypr::request("reload").map(drop)
}

/// The keys being chosen, for the action with this id or for [`OWN`].
struct Draft {
    id: &'static str,
    keys: Keys,
    open: bool,
    command: TextField,
    problem: String,
}

pub(crate) struct KeybindsPage {
    binds: Option<Binds>,
    draft: Option<Draft>,
    reading: Option<Receiver<Result<Binds, String>>>,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
}

impl KeybindsPage {
    pub(crate) fn new() -> KeybindsPage {
        KeybindsPage {
            binds: None,
            draft: None,
            reading: None,
            job: None,
            error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.binds.get_or_insert_with(|| Binds {
                own: vec![(
                    Keys::parse("SUPER + B").unwrap_or_default(),
                    "firefox".into(),
                )],
                ..Default::default()
            });
            return;
        };
        if self.reading.is_none() && self.job.is_none() {
            self.reading = Some(work.spawn(move || {
                Ok(Binds::parse(
                    Block::Keybinds.lua(&crate::hypr::desktop_lua(&home)?),
                ))
            }));
        }
    }

    pub(crate) fn poll(&mut self) {
        match self.reading.poll() {
            Some(Ok(binds)) => self.binds = Some(binds),
            Some(Err(e)) => self.error = e,
            None => {}
        }
        if let Some(Err(e)) = self.job.poll() {
            self.error = e;
        }
    }

    /// The keys of an action as Hyprland names them.
    #[cfg(test)]
    pub(crate) fn keys_of(&self, id: &str) -> Option<String> {
        let action = ACTIONS.iter().find(|a| a.id == id)?;
        Some(self.binds.as_ref()?.keys(action)?.hyprland())
    }

    pub(crate) fn render(&mut self, work: &Work) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Keybinds"), &self.error, Tone::Danger));
        }
        let Some(old) = self.binds.clone() else {
            return page.child(muted(&tr!("Reading the shortcuts…")));
        };
        // One change at a time, so they are saved in order.
        let busy = self.job.is_some() || self.reading.is_some();
        let mut new = old.clone();
        page = page
            .child(self.actions(&mut new, busy))
            .child(self.own(&mut new, busy))
            .child(fixed());
        if new != old && !busy {
            self.binds = Some(new.clone());
            self.error.clear();
            if let Some(home) = work.home.clone() {
                self.job = Some(work.spawn(move || save(&home, &new)));
            }
        }
        page
    }

    fn actions(&mut self, binds: &mut Binds, busy: bool) -> Element {
        let mut rows = Vec::new();
        for action in &ACTIONS {
            let keys = binds.keys(action);
            let shown = match &keys {
                Some(keys) => kbd(&keys.pretty()),
                None => muted(&tr!("Off")),
            };
            let change = button(&tr!("Change"), &format!("keys-change {}", action.id), busy);
            if change.clicked() && !busy {
                self.draft = Some(Draft {
                    id: action.id,
                    keys: keys
                        .or_else(|| Keys::parse(action.keys))
                        .unwrap_or_default(),
                    open: false,
                    command: TextField::default(),
                    problem: String::new(),
                });
            }
            let mut control = row().gap(8.0).align_center().child(shown);
            if binds.changed.contains_key(action.id) {
                let reset = button(&tr!("Reset"), &format!("keys-reset {}", action.id), busy);
                if reset.clicked() && !busy {
                    let problem =
                        Keys::parse(action.keys).and_then(|k| binds.problem(&k, action.id));
                    match problem {
                        Some(problem) => self.error = problem,
                        None => {
                            binds.changed.remove(action.id);
                            self.error.clear();
                        }
                    }
                    self.draft = None;
                }
                control = control.child(reset);
            }
            rows.push(settings_row(
                &in_language(action.title),
                "",
                control.child(change),
            ));
            if self.draft.as_ref().is_some_and(|d| d.id == action.id) {
                rows.push(self.editor(binds, busy));
            }
        }
        settings_section(&tr!("Desktop"), "", rows)
    }

    /// The row that chooses keys, below the shortcut it is for.
    fn editor(&mut self, binds: &mut Binds, busy: bool) -> Element {
        let Some(draft) = &mut self.draft else {
            return row();
        };
        let own = draft.id == OWN;
        let mods = toggle_group(
            "keys-mods",
            &MODS.map(|(_, name)| name),
            &mut draft.keys.mods,
        );
        let all = all_keys();
        let names: Vec<&str> = all.iter().map(|(_, name)| name.as_str()).collect();
        let mut chosen = all
            .iter()
            .position(|(key, _)| *key == draft.keys.key)
            .unwrap_or(0);
        let list = select_scrolling(
            "keys-key",
            &names,
            &mut chosen,
            &mut draft.open,
            crate::view::MENU_ROWS,
        )
        .width(140.0);
        draft.keys.key.clone_from(&all[chosen].0);
        if mods.changed() || list.changed() {
            draft.problem.clear();
        }
        let save = btn(
            &if own { tr!("Add") } else { tr!("Save") },
            Variant::Primary,
            Size::Sm,
        )
        .id("keys-save")
        .disabled(busy);
        let cancel = btn(&tr!("Cancel"), Variant::Ghost, Size::Sm).id("keys-cancel");
        let off = button(&tr!("Turn off"), "keys-off", busy);
        let mut done = cancel.clicked();
        if save.clicked() && !busy {
            let command = draft.command.text.trim().to_owned();
            if let Some(problem) = binds.problem(&draft.keys, draft.id) {
                draft.problem = problem;
            } else if !own {
                binds.changed.insert(draft.id, Some(draft.keys.clone()));
                done = true;
            } else if command.is_empty() || command.contains(char::is_control) {
                draft.problem = tr!("Enter the command to run, on one line.");
            } else {
                binds.own.push((draft.keys.clone(), command));
                done = true;
            }
        }
        if !own && off.clicked() && !busy {
            binds.changed.insert(draft.id, None);
            done = true;
        }
        let mut body = column().gap(10.0).padding_xy(16.0, 12.0);
        if own {
            draft.command.placeholder = tr!("Command, such as firefox");
            body = body.child(text_field(&mut draft.command));
        }
        body = body.child(row().gap(8.0).align_center().child(mods).child(list));
        if !draft.problem.is_empty() {
            body = body.child(callout(
                &tr!("Choose other keys"),
                &draft.problem,
                Tone::Warning,
            ));
        }
        let mut buttons = row().gap(8.0).align_center().child(save);
        if !own {
            buttons = buttons.child(off);
        }
        body = body.child(buttons.child(cancel));
        if done {
            self.draft = None;
        }
        body
    }

    fn own(&mut self, binds: &mut Binds, busy: bool) -> Element {
        let mut rows = Vec::new();
        let mut removed = None;
        for (i, (keys, command)) in binds.own.iter().enumerate() {
            let remove = button(
                &tr!("Remove"),
                &format!("keys-remove {}", keys.hyprland()),
                busy,
            );
            if remove.clicked() && !busy {
                removed = Some(i);
            }
            let control = row()
                .gap(8.0)
                .align_center()
                .child(kbd(&keys.pretty()))
                .child(remove);
            rows.push(settings_row(command, "", control));
        }
        if let Some(i) = removed {
            binds.own.remove(i);
        }
        if self.draft.as_ref().is_some_and(|d| d.id == OWN) {
            rows.push(self.editor(binds, busy));
        } else {
            let add = button(&tr!("Add"), "keys-add", busy);
            if add.clicked() && !busy {
                self.draft = Some(Draft {
                    id: OWN,
                    keys: Keys {
                        mods: [true, false, false, false],
                        key: "A".into(),
                    },
                    open: false,
                    command: TextField::default(),
                    problem: String::new(),
                });
            }
            rows.push(settings_row(
                &tr!("New shortcut"),
                &tr!("Runs a command."),
                add,
            ));
        }
        settings_section(&tr!("Your own"), "", rows)
    }
}

fn button(text: &str, id: &str, busy: bool) -> Element {
    btn(text, Variant::Ghost, Size::Sm).id(id).disabled(busy)
}

/// The shortcuts that stay as they are.
fn fixed() -> Element {
    let rows = [
        (tr!("Move the focus"), tr!("Super + arrows")),
        (tr!("Show a workspace"), tr!("Super + 1 to 9")),
        (
            tr!("Move the window to a workspace"),
            tr!("Super + Shift + 1 to 9"),
        ),
        (tr!("Move a window"), tr!("Super + drag")),
        (tr!("Resize a window"), tr!("Super + right drag")),
    ];
    settings_section(
        &tr!("Always there"),
        &tr!("The keyboard's volume, brightness and media keys work too."),
        rows.iter()
            .map(|(title, keys)| settings_row(title, "", kbd(keys)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Keys {
        Keys::parse(text).unwrap_or_else(|| panic!("no keys {text}"))
    }

    #[test]
    fn the_actions_are_the_ones_of_the_session() {
        let squeeze = |text: &str| text.split_whitespace().collect::<String>();
        let session = squeeze(include_str!("../../installer/files/hyprland.lua"));
        for action in &ACTIONS {
            let bind = squeeze(&format!("hl.bind(\"{}\", {})", action.keys, action.lua));
            assert!(session.contains(&bind), "{bind}");
            assert_eq!(keys(action.keys).hyprland(), action.keys);
        }
    }

    #[test]
    fn changes_read_back_and_old_keys_are_freed_first() {
        let mut binds = Binds::default();
        assert_eq!(binds.lua(), "");
        binds.changed.insert("close", Some(keys("SUPER + W")));
        binds.changed.insert("minimize", Some(keys("SUPER + Q")));
        binds.changed.insert("float", None);
        binds.changed.insert("terminal", Some(keys("SUPER + X")));
        let command = r#"sh -c "echo \"a -- own\"" -- own"#;
        binds.own.push((keys("CTRL + ALT + slash"), command.into()));
        let lua = binds.lua();
        assert_eq!(Binds::parse(&lua), binds);
        assert!(lua.rfind("hl.unbind(") < lua.find("hl.bind("));
        assert!(lua.contains("hl.unbind(\"SUPER + Q\")"));
        assert!(lua.contains("hl.bind(\"SUPER + W\", hl.dsp.window.close())"));
        assert!(!lua.contains("hl.bind(\"SUPER + SHIFT + F\""));
    }

    #[test]
    fn keys_in_use_or_without_a_modifier_are_refused() {
        let mut binds = Binds::default();
        assert!(binds.problem(&keys("SUPER + Q"), OWN).is_some());
        assert!(binds.problem(&keys("SUPER + Q"), "close").is_none());
        assert!(binds.problem(&keys("SUPER + 3"), OWN).is_some());
        assert!(binds.problem(&keys("SUPER + left"), OWN).is_some());
        assert!(binds.problem(&keys("SHIFT + A"), OWN).is_some());
        assert!(binds.problem(&keys("F"), OWN).is_some());
        assert!(binds.problem(&keys("F5"), OWN).is_none());
        assert!(binds.problem(&keys("Print"), OWN).is_none());
        // Keys an action gave up are free.
        binds.changed.insert("close", None);
        assert!(binds.problem(&keys("SUPER + Q"), OWN).is_none());
        assert_eq!(
            keys("SUPER + SHIFT + Return").pretty(),
            "Super + Shift + Enter"
        );
        assert_eq!(Keys::parse("SUPER + nope"), None);
    }
}
