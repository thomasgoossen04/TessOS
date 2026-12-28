//! Who can log in, what they can start, and what was chosen last.

use std::path::Path;

/// Where the system and its packages list their Wayland sessions.
const SESSIONS: [&str; 2] = [
    "/usr/local/share/wayland-sessions",
    "/usr/share/wayland-sessions",
];
/// In the home of greetd's user.
pub(crate) const LAST: &str = "/var/lib/tess-greeter/last";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Session {
    /// The file's name without `.desktop`.
    pub id: String,
    pub name: String,
    /// The command line that starts it.
    pub command: String,
    pub desktop: String,
}

impl Session {
    /// Hyprland, for a system that lists no session.
    fn fallback() -> Session {
        Session {
            id: "hyprland".into(),
            name: "Hyprland".into(),
            command: "start-hyprland".into(),
            desktop: "Hyprland".into(),
        }
    }

    /// What greetd runs. TessOS's own sessions can change their compositor later.
    pub(crate) fn login(&self) -> Vec<String> {
        if crate::session::is_ours(&self.id) {
            let words = ["/usr/bin/tess-greeter", "session", &self.id];
            return words.map(String::from).to_vec();
        }
        vec![self.command.clone()]
    }

    /// What greetd adds to the session's environment.
    pub(crate) fn environment(&self) -> Vec<String> {
        vec![
            "XDG_SESSION_TYPE=wayland".into(),
            format!("XDG_SESSION_DESKTOP={}", self.id),
            format!("XDG_CURRENT_DESKTOP={}", self.desktop),
        ]
    }
}

/// The people in a password file, the owner first.
pub(crate) fn users(passwd: &str) -> Vec<String> {
    passwd
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let id: u32 = fields.nth(1)?.parse().ok()?;
            let shell = fields.nth(3)?;
            let person = (1000..60000).contains(&id) && !shell.ends_with("nologin");
            person.then(|| name.to_string())
        })
        .collect()
}

/// A desktop entry as a session, unless it is hidden or its program is missing.
fn session(id: &str, entry: &str, installed: impl Fn(&str) -> bool) -> Option<Session> {
    let mut lines = entry.lines().map(str::trim);
    lines.find(|line| *line == "[Desktop Entry]")?;
    let (mut name, mut exec, mut desktop) = (None, None, None);
    for line in lines.take_while(|line| !line.starts_with('[')) {
        match line.split_once('=') {
            Some(("Name", v)) => name = Some(v),
            Some(("Exec", v)) => exec = Some(v),
            Some(("DesktopNames", v)) => desktop = Some(v.trim_end_matches(';').replace(';', ":")),
            Some(("Hidden" | "NoDisplay", "true")) => return None,
            Some(("TryExec", program)) if !installed(program) => return None,
            _ => {}
        }
    }
    // Field codes such as %U stand for files, which a login has none of.
    let command: Vec<&str> = exec?
        .split_whitespace()
        .filter(|word| !word.starts_with('%'))
        .collect();
    let name = name?.to_string();
    Some(Session {
        id: id.into(),
        desktop: desktop.unwrap_or_else(|| name.clone()),
        command: command.join(" "),
        name,
    })
}

fn installed(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // An absolute program replaces whatever it is joined to.
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// The installed Wayland sessions by name; never empty.
pub(crate) fn sessions() -> Vec<Session> {
    let mut found: Vec<Session> = Vec::new();
    for dir in SESSIONS {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = file.path();
            let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let entry = path.extension().is_some_and(|e| e == "desktop");
            if !entry || found.iter().any(|s| s.id == id) {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            found.extend(session(id, &text, installed));
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    if found.is_empty() {
        found.push(Session::fallback());
    }
    found
}

/// The session with this id, or else Hyprland.
pub(crate) fn pick(sessions: &[Session], id: &str) -> Session {
    let find = |id: &str| sessions.iter().find(|s| s.id == id).cloned();
    find(id)
        .or_else(|| find(crate::session::HYPRLAND))
        .unwrap_or_else(Session::fallback)
}

/// The user and session id of the last login.
pub(crate) fn last() -> (String, String) {
    let saved = std::fs::read_to_string(LAST).unwrap_or_default();
    let mut lines = saved.lines().map(String::from);
    (
        lines.next().unwrap_or_default(),
        lines.next().unwrap_or_default(),
    )
}

pub(crate) fn remember(user: &str, session: &str) {
    // Only a convenience: a login does not fail over it.
    let _ = std::fs::write(Path::new(LAST), format!("{user}\n{session}\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_person_who_can_log_in_is_listed() {
        let passwd = "root:x:0:0::/root:/bin/bash\n\
                      greeter:x:967:967::/:/bin/bash\n\
                      alex:x:1000:1000::/home/alex:/bin/bash\n\
                      sam:x:1001:1001::/home/sam:/usr/bin/fish\n\
                      svc:x:1002:1002::/:/usr/bin/nologin\n";
        assert_eq!(users(passwd), ["alex", "sam"]);
    }

    #[test]
    fn reads_a_session_entry() {
        let entry = "[Desktop Entry]\nName=Plasma\nExec=/usr/bin/start %U\n\
                     DesktopNames=KDE;\n[Desktop Action x]\nName=Other\n";
        let read = session("plasma", entry, |_| true).expect("a session");
        assert_eq!(read.name, "Plasma");
        assert_eq!(read.command, "/usr/bin/start");
        assert_eq!(read.desktop, "KDE");
        let needs = "[Desktop Entry]\nName=U\nExec=u\nTryExec=uwsm\n";
        assert_eq!(session("u", needs, |_| false), None);
    }
}
