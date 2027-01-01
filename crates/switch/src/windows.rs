//! The open windows, the one used last first, from Hyprland.

use g1::llm::DeJson;
use std::process::{Command, Stdio};
use tess_shell::windows::{activate_window, minimized_from};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Window {
    pub(crate) address: String,
    /// What `ext_foreign_toplevel_list_v1` calls it, to take its picture.
    pub(crate) toplevel: String,
    pub(crate) class: String,
    pub(crate) title: String,
    /// What its workspace is called.
    pub(crate) workspace: String,
    pub(crate) minimized: bool,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Workspace {
    #[nserde(default)]
    id: i64,
    #[nserde(default)]
    name: String,
    #[nserde(default)]
    address: String,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Client {
    address: String,
    #[nserde(default)]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
    #[nserde(default)]
    class: String,
    #[nserde(default)]
    title: String,
    workspace: Workspace,
    #[nserde(default, rename = "focusHistoryID")]
    focused: i64,
    #[nserde(default, rename = "stableId")]
    stable_id: String,
    /// Only from Tess Compositor, where it isn't the stable id.
    #[nserde(default)]
    toplevel: String,
}

fn hyprctl(args: &[&str]) -> String {
    let out = Command::new("hyprctl")
        .args(args)
        .stdin(Stdio::null())
        .output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// The windows, and whether the first one has the keyboard.
pub(crate) fn open() -> (Vec<Window>, bool) {
    let windows = parse(&hyprctl(&["-j", "clients"]));
    let active = hyprctl(&["-j", "activewindow"]);
    let focused = windows
        .first()
        .is_some_and(|w| active.contains(&format!("\"{}\"", w.address)));
    (windows, focused)
}

/// Minimized windows come last.
fn parse(clients: &str) -> Vec<Window> {
    let mut clients = Vec::<Client>::deserialize_json(clients).unwrap_or_default();
    clients.retain(|c| c.mapped && !c.hidden);
    let origin = |c: &Client| {
        minimized_from(&c.workspace.address).or_else(|| minimized_from(&c.workspace.name))
    };
    clients.sort_by_key(|c| (origin(c).is_some(), c.focused));
    clients
        .into_iter()
        .map(|c| {
            let from = origin(&c);
            Window {
                workspace: match from {
                    Some(id) => id.to_string(),
                    None if c.workspace.name.is_empty() => c.workspace.id.to_string(),
                    None => c.workspace.name.trim_start_matches("special:").to_owned(),
                },
                minimized: from.is_some(),
                title: if c.title.is_empty() {
                    c.class.clone()
                } else {
                    c.title
                },
                toplevel: if c.toplevel.is_empty() {
                    c.stable_id
                } else {
                    c.toplevel
                },
                address: c.address,
                class: c.class,
            }
        })
        .collect()
}

impl Window {
    /// Goes to the window, wherever it is, and restores it when it is minimized.
    pub(crate) fn activate(&self) {
        let Some(command) = activate_window(&self.address, false) else {
            return;
        };
        hyprctl(&["eval", command.trim_start_matches("eval ")]);
    }
}

pub(crate) fn samples() -> Vec<Window> {
    [
        ("com.mitchellh.ghostty", "~/Dev/TessOS", "1", false),
        ("firefox", "Arch Linux - News — Mozilla Firefox", "1", false),
        ("tess-files", "Documents · Files", "2", false),
        ("code", "main.rs - tess-switch", "2", false),
        ("spotify", "Spotify Premium", "3", false),
        ("mpv", "holiday.mkv", "3", false),
        ("tess-settings", "Settings", "4", false),
        ("org.gnome.Loupe", "mountains.jpg", "1", true),
    ]
    .map(|(class, title, workspace, minimized)| Window {
        address: title.into(),
        toplevel: String::new(),
        class: class.into(),
        title: title.into(),
        workspace: workspace.into(),
        minimized,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_come_in_the_order_they_were_used() {
        let client = |address: &str, title: &str, workspace: &str, focused: i64, mapped: bool| {
            format!(
                r#"{{"address": "{address}", "mapped": {mapped}, "hidden": false, "at": [0, 0],
                "class": "app", "title": "{title}", "pinned": false, "stableId": "18{address}",
                "workspace": {{"id": 2, "name": "{workspace}"}}, "focusHistoryID": {focused}}}"#
            )
        };
        let json = [
            client("0x1", "old", "2", 3, true),
            client("0x2", "", "2", 0, true),
            client("0x3", "parked", "special:tess-minimized-4", 1, true),
            client("0x4", "gone", "2", 2, false),
        ]
        .join(",");
        let windows = parse(&format!("[{json}]"));
        let seen: Vec<_> = windows
            .iter()
            .map(|w| (w.title.as_str(), w.workspace.as_str(), w.minimized))
            .collect();
        assert_eq!(
            seen,
            [
                ("app", "2", false),
                ("old", "2", false),
                ("parked", "4", true)
            ]
        );
        assert!(parse("").is_empty());
    }
}
