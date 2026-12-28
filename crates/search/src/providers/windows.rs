//! Open windows provider backed by Hyprland's IPC socket.

use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use g1::llm::DeJson;
use g1::uic::{UiIcon, tr};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone)]
struct OpenWindow {
    address: String,
    title: String,
    class: String,
    workspace: i32,
    minimized: bool,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawWorkspace {
    #[nserde(default)]
    address: String,
    #[nserde(default)]
    id: i32,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawClient {
    #[nserde(default)]
    address: String,
    #[nserde(default)]
    title: String,
    #[nserde(default)]
    class: String,
    #[nserde(default)]
    workspace: RawWorkspace,
    #[nserde(default)]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
}

pub struct WindowsProvider {
    windows: Vec<OpenWindow>,
    simulate: bool,
}

impl WindowsProvider {
    pub fn new(simulate: bool) -> WindowsProvider {
        let windows = if simulate {
            sample_windows()
        } else {
            fetch_windows()
        };
        WindowsProvider { windows, simulate }
    }
}

impl Provider for WindowsProvider {
    fn id(&self) -> &str {
        "windows"
    }

    fn label(&self) -> &str {
        "Open Windows"
    }

    fn translated_label(&self) -> String {
        tr!("Open Windows")
    }

    fn prefix(&self) -> Option<&str> {
        Some("win")
    }

    fn aliases(&self) -> Vec<String> {
        vec!["windows".into()]
    }

    fn icon(&self) -> UiIcon {
        UiIcon::AppWindow
    }

    fn priority(&self) -> i32 {
        110
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        if active_prefix.is_none() && query.trim().is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for win in &self.windows {
            let title = if win.title.is_empty() {
                &win.class
            } else {
                &win.title
            };
            if let Some(s) = match_score::score_fields(query, title, &[&win.class]) {
                out.push(ResultItem {
                    provider_id: self.id().into(),
                    badge: if win.minimized {
                        tr!("Minimized · WS {workspace}", workspace = win.workspace)
                    } else {
                        tr!("WS {workspace}", workspace = win.workspace)
                    },
                    title: title.clone(),
                    subtitle: win.class.clone(),
                    payload: win.address.clone(),
                    icon: UiIcon::AppWindow,
                    icon_name: (!win.class.is_empty()).then(|| win.class.clone()),
                    score: s,
                });
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);
        out
    }

    fn execute(&self, item: &ResultItem, _secondary: bool) -> Result<Outcome, String> {
        if self.simulate {
            return Ok(Outcome::Message(tr!(
                "Focus window: {title}",
                title = item.title
            )));
        }
        let command = tess_shell::windows::activate_window(&item.payload, false)
            .ok_or_else(|| tr!("invalid window address"))?;
        hypr_request(&command)?;
        Ok(Outcome::Close)
    }
}

fn socket_path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(sig)
            .join(".socket.sock"),
    )
}

fn hypr_request(command: &str) -> Result<String, String> {
    let path = socket_path().ok_or_else(|| tr!("Hyprland IPC socket is not available"))?;
    let mut stream = UnixStream::connect(&path).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    stream
        .write_all(command.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream
        .read_to_string(&mut reply)
        .map_err(|e| e.to_string())?;
    Ok(reply)
}

fn fetch_windows() -> Vec<OpenWindow> {
    let Ok(json) = hypr_request("j/clients") else {
        return Vec::new();
    };
    parse_clients(&json)
}

fn parse_clients(json: &str) -> Vec<OpenWindow> {
    let clients: Vec<RawClient> = DeJson::deserialize_json(json).unwrap_or_default();
    clients
        .into_iter()
        .filter(|c| c.mapped && !c.hidden && !c.address.is_empty())
        .map(|c| {
            let origin = tess_shell::windows::minimized_from(&c.workspace.address);
            OpenWindow {
                address: c.address,
                title: c.title,
                class: c.class,
                workspace: origin.unwrap_or(c.workspace.id),
                minimized: origin.is_some(),
            }
        })
        .collect()
}

fn sample_windows() -> Vec<OpenWindow> {
    vec![
        OpenWindow {
            address: "0x1001".into(),
            title: "TessOS — nvim".into(),
            class: "com.mitchellh.ghostty".into(),
            workspace: 1,
            minimized: false,
        },
        OpenWindow {
            address: "0x1002".into(),
            title: "Arch Wiki — Firefox".into(),
            class: "firefox".into(),
            workspace: 2,
            minimized: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_marks_minimized_windows_with_their_original_workspace() {
        let windows = parse_clients(
            r#"[{"address":"0x1","title":"Editor","workspace":{"address":"special:tess-minimized-3"},"mapped":true}]"#,
        );
        let provider = WindowsProvider {
            windows,
            simulate: false,
        };
        let items = provider.search("Editor", Some("win"), 5);
        assert_eq!(items[0].badge, "Minimized · WS 3");
        assert_eq!(items[0].payload, "0x1");
    }

    #[test]
    fn parses_hyprland_clients_json() {
        let json = r#"[
            {"address":"0x1","title":"Editor","class":"ghostty","workspace":{"id":1},"mapped":true,"hidden":false},
            {"address":"0x2","title":"Hidden","class":"x","workspace":{"id":1},"mapped":true,"hidden":true}
        ]"#;
        let wins = parse_clients(json);
        assert_eq!(wins.len(), 1);
        assert_eq!(wins[0].title, "Editor");
        assert_eq!(wins[0].workspace, 1);
    }
}
