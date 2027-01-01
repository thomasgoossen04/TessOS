//! Goes to the window of the program that sent a notification.

use g1::llm::DeJson;
use std::process::Command;
use tess_shell::windows::activate_window;

/// What tells the program of a notification.
#[derive(Clone, Debug, Default)]
pub(crate) struct Program {
    /// Its process, when it is known.
    pub(crate) pid: Option<i64>,
    /// Its desktop entry, when it names one.
    pub(crate) entry: String,
    /// The name it gave itself.
    pub(crate) name: String,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Client {
    #[nserde(default)]
    address: String,
    #[nserde(default)]
    class: String,
    #[nserde(default)]
    pid: i64,
    #[nserde(default, rename = "focusHistoryID")]
    focused: i64,
}

/// `org.mozilla.firefox` is also `firefox`.
fn is(class: &str, name: &str) -> bool {
    let last = class.rsplit('.').next().unwrap_or(class);
    !name.is_empty() && (class.eq_ignore_ascii_case(name) || last.eq_ignore_ascii_case(name))
}

/// The address of the program's window that was in front last, among Hyprland's `clients`. Its
/// process says most, then its desktop entry, then its name.
fn window(clients: &str, program: &Program) -> Option<String> {
    let clients = Vec::<Client>::deserialize_json(clients).ok()?;
    let newest = |matches: &dyn Fn(&Client) -> bool| {
        clients
            .iter()
            .filter(|c| matches(c))
            .min_by_key(|c| c.focused)
            .map(|c| c.address.clone())
    };
    newest(&|c| program.pid == Some(c.pid))
        .or_else(|| newest(&|c| is(&c.class, &program.entry)))
        .or_else(|| newest(&|c| is(&c.class, &program.name)))
}

/// Brings the program's window to the front, if it has one.
pub(crate) fn go_to(program: &Program) {
    let Ok(clients) = Command::new("hyprctl").args(["-j", "clients"]).output() else {
        return;
    };
    let clients = String::from_utf8_lossy(&clients.stdout);
    let Some(command) = window(&clients, program).and_then(|a| activate_window(&a, false)) else {
        return;
    };
    let done = Command::new("hyprctl")
        .args(["eval", command.trim_start_matches("eval ")])
        .output();
    if let Err(e) = done {
        eprintln!("tess-notifications: can't go to the window: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"[
        {"address": "0x1", "class": "org.mozilla.firefox", "pid": 10, "focusHistoryID": 2},
        {"address": "0x2", "class": "org.mozilla.firefox", "pid": 10, "focusHistoryID": 1},
        {"address": "0x3", "class": "tess-files", "pid": 11, "focusHistoryID": 0}
    ]"#;

    #[test]
    fn the_window_is_found_by_process_entry_and_name() {
        let find = |pid, entry: &str, name: &str| {
            let program = Program {
                pid,
                entry: entry.into(),
                name: name.into(),
            };
            window(CLIENTS, &program)
        };
        assert_eq!(find(Some(11), "firefox", "Firefox").as_deref(), Some("0x3"));
        assert_eq!(find(Some(99), "tess-files", "x").as_deref(), Some("0x3"));
        assert_eq!(find(None, "", "Firefox").as_deref(), Some("0x2"));
        assert_eq!(find(None, "", "notify-send"), None);
        assert_eq!(find(None, "", ""), None);
        assert_eq!(window("nonsense", &Program::default()), None);
    }
}
