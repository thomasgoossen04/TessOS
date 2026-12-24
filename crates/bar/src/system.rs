//! System status readers and command runners for bar modules.

use g1::llm::DeJson;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use tess_bar::ModuleConfig;
use tess_strata::status::{self, Phase};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ModuleTone {
    #[default]
    Normal,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

impl ModuleTone {
    fn parse(name: &str) -> ModuleTone {
        match name.trim().to_ascii_lowercase().as_str() {
            "accent" | "primary" => ModuleTone::Accent,
            "success" | "ok" | "running" | "active" => ModuleTone::Success,
            "warning" | "warn" | "secondary" | "starting" | "stopping" => ModuleTone::Warning,
            "danger" | "error" => ModuleTone::Danger,
            "muted" | "off" | "inactive" => ModuleTone::Muted,
            _ => ModuleTone::Normal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct AudioState {
    pub(crate) available: bool,
    pub(crate) percent: u32,
    pub(crate) muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct NetworkState {
    pub(crate) online: bool,
    pub(crate) wifi: bool,
    pub(crate) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BatteryState {
    pub(crate) present: bool,
    pub(crate) percent: u32,
    pub(crate) charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum StrataStatus {
    #[default]
    Off,
    Starting,
    Running,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct StrataState {
    pub(crate) status: StrataStatus,
    pub(crate) detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CustomState {
    pub(crate) text: String,
    pub(crate) icon: Option<String>,
    pub(crate) tone: ModuleTone,
    pub(crate) hidden: bool,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawCustomJson {
    #[nserde(default)]
    text: String,
    #[nserde(default)]
    icon: String,
    #[nserde(default)]
    tone: String,
    #[nserde(default)]
    hidden: bool,
}

/// Starts an app by its command, on the graphics card the owner's choices give it.
pub(crate) fn spawn_app(command: &str) {
    let mut shell = shell(command);
    if let Some(app) = tess_bar::icons::entry_for_command(command) {
        tess_gpu::prepare(&mut shell, &app.id, app.demanding);
    }
    let _ = shell.spawn();
}

/// Runs a shell command detached in the background so clicks never block the bar.
pub(crate) fn spawn_shell(command: &str) {
    let _ = shell(command).spawn();
}

fn shell(command: &str) -> Command {
    let mut shell = Command::new("sh");
    shell
        .args(["-c", &expand_tilde(command)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    shell
}

fn expand_tilde(text: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = text.strip_prefix("~/") {
            return format!("{home}/{rest}");
        }
        return text.replace(" ~/", &format!(" {home}/"));
    }
    text.to_owned()
}

/// The clock's text in `format`, and how long it stays the same: a second when the format shows
/// seconds, else until the next minute.
pub(crate) fn read_clock(format: &str) -> (String, std::time::Duration) {
    let out = Command::new("date")
        .arg(format!("+{format}%n%S"))
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    parse_clock(&out, format)
}

fn parse_clock(out: &str, format: &str) -> (String, std::time::Duration) {
    let mut lines = out.trim_end().rsplitn(2, '\n');
    let seconds: u64 = lines
        .next()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let text = lines.next().unwrap_or_default().trim().to_owned();
    let every_second = ["%S", "%T", "%r", "%s", "%X", "%c"]
        .iter()
        .any(|code| format.contains(code));
    let wait = if every_second {
        1
    } else {
        60_u64.saturating_sub(seconds).max(1)
    };
    (text, std::time::Duration::from_secs(wait))
}

/// Parses `wpctl get-volume @DEFAULT_AUDIO_SINK@` output (for example `Volume: 0.65 [MUTED]`).
fn parse_wpctl(output: &str) -> Option<AudioState> {
    let rest = output.trim().strip_prefix("Volume:")?.trim();
    let number = rest.split_whitespace().next()?;
    let level: f32 = number.parse().ok()?;
    Some(AudioState {
        available: true,
        percent: (level * 100.0).round().clamp(0.0, 200.0) as u32,
        muted: rest.contains("[MUTED]"),
    })
}

pub(crate) fn read_audio() -> AudioState {
    if let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        && out.status.success()
        && let Some(state) = parse_wpctl(&String::from_utf8_lossy(&out.stdout))
    {
        return state;
    }
    if let Ok(out) = Command::new("pactl")
        .args(["get-sink-volume", "@DEFAULT_SINK@"])
        .output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let percent = text
            .split('%')
            .next()
            .and_then(|s| s.split_whitespace().last())
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0);
        let muted = Command::new("pactl")
            .args(["get-sink-mute", "@DEFAULT_SINK@"])
            .output()
            .ok()
            .is_some_and(|m| String::from_utf8_lossy(&m.stdout).contains("yes"));
        return AudioState {
            available: true,
            percent,
            muted,
        };
    }
    AudioState::default()
}

pub(crate) fn toggle_audio_mute() {
    if Command::new("wpctl")
        .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
        .status()
        .is_ok_and(|s| s.success())
    {
        return;
    }
    let _ = Command::new("pactl")
        .args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
        .status();
}

pub(crate) fn step_audio_volume(delta: i32) {
    let sign = if delta >= 0 { "+" } else { "-" };
    let amount = delta.unsigned_abs();
    let wpctl_arg = format!("{amount}%{sign}");
    if Command::new("wpctl")
        .args([
            "set-volume",
            "-l",
            "1.5",
            "@DEFAULT_AUDIO_SINK@",
            &wpctl_arg,
        ])
        .status()
        .is_ok_and(|s| s.success())
    {
        return;
    }
    let pactl_arg = format!("{sign}{amount}%");
    let _ = Command::new("pactl")
        .args(["set-sink-volume", "@DEFAULT_SINK@", &pactl_arg])
        .status();
}

fn wifi_ssid(iface: &str) -> Option<String> {
    if let Ok(out) = Command::new("iwctl")
        .args(["station", iface, "show"])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("Connected network") {
                let ssid = rest.trim();
                if !ssid.is_empty() {
                    return Some(ssid.to_owned());
                }
            }
        }
    }
    if let Ok(out) = Command::new("iwgetid").args([iface, "-r"]).output()
        && out.status.success()
    {
        let ssid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !ssid.is_empty() {
            return Some(ssid);
        }
    }
    None
}

pub(crate) fn read_network() -> NetworkState {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return NetworkState::default();
    };
    let mut wired = None;
    let mut wireless = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "lo"
            || name.starts_with("docker")
            || name.starts_with("virbr")
            || name.starts_with("veth")
        {
            continue;
        }
        let path = entry.path();
        let oper = fs::read_to_string(path.join("operstate")).unwrap_or_default();
        if oper.trim() != "up" {
            continue;
        }
        if path.join("wireless").is_dir() {
            wireless = Some(name);
        } else {
            wired = Some(name);
        }
    }
    if let Some(iface) = wired {
        return NetworkState {
            online: true,
            wifi: false,
            name: iface,
        };
    }
    if let Some(iface) = wireless {
        let name = wifi_ssid(&iface).unwrap_or(iface);
        return NetworkState {
            online: true,
            wifi: true,
            name,
        };
    }
    NetworkState::default()
}

pub(crate) fn read_battery() -> BatteryState {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return BatteryState::default();
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("BAT") {
            continue;
        }
        let path = entry.path();
        let cap = fs::read_to_string(path.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        if let Some(percent) = cap {
            let status = fs::read_to_string(path.join("status")).unwrap_or_default();
            let charging = matches!(status.trim(), "Charging" | "Full");
            return BatteryState {
                present: true,
                percent: percent.min(100),
                charging,
            };
        }
    }
    BatteryState::default()
}

/// The service that runs the model on this computer.
pub(crate) fn strata_unit() -> Option<String> {
    let user = std::env::var("USER").ok().filter(|user| !user.is_empty())?;
    Some(status::unit(&user))
}

/// What the model on this computer is doing.
pub(crate) fn local_model() -> Option<status::Status> {
    let home = std::env::var_os("HOME")?;
    let uid = std::os::unix::fs::MetadataExt::uid(&fs::metadata("/proc/self").ok()?);
    Some(status::read(&strata_unit()?, Path::new(&home), uid))
}

/// The server Tess asks, when it is one that `tess-strata` doesn't run here.
pub(crate) fn other_server(phase: &Phase) -> Option<tess_agent::Strata> {
    let server = tess_agent::Strata::load_saved().ok().flatten()?;
    (*phase == Phase::Unset || !server.server.ip().is_loopback()).then_some(server)
}

fn strata_state(phase: &Phase, elsewhere: bool) -> StrataState {
    let (status, detail) = match phase {
        _ if elsewhere => (StrataStatus::Running, "On"),
        Phase::Ready => (StrataStatus::Running, "On"),
        Phase::Unset | Phase::Stopped => (StrataStatus::Off, "Off"),
        Phase::Failed(_) => (StrataStatus::Error, "Error"),
        Phase::Installing | Phase::Downloading { .. } => (StrataStatus::Starting, "Downloading"),
        Phase::Loading => (StrataStatus::Starting, "Starting"),
        Phase::Paused => (StrataStatus::Starting, "Paused"),
    };
    StrataState {
        status,
        detail: detail.into(),
    }
}

pub(crate) fn read_strata(module: Option<&ModuleConfig>) -> StrataState {
    if let Some(exec) = module.and_then(|m| m.exec.as_deref()) {
        let custom = run_custom_exec(exec, module.and_then(|m| m.label.as_deref()));
        let status = match custom.tone {
            ModuleTone::Accent | ModuleTone::Success => StrataStatus::Running,
            ModuleTone::Warning => StrataStatus::Starting,
            ModuleTone::Danger => StrataStatus::Error,
            _ => StrataStatus::Off,
        };
        return StrataState {
            status,
            detail: custom.text,
        };
    }

    let Some(model) = local_model() else {
        return StrataState::default();
    };
    strata_state(&model.phase, other_server(&model.phase).is_some())
}

/// Parses either JSON (`{"text": "...", "icon": "...", "tone": "...", "hidden": false}`) or
/// plain-text status lines (`running`, `starting`, `stopping`, `busy:...`, `error:...`, `off`,
/// or arbitrary text) from a custom module's `exec` command.
pub(crate) fn parse_custom_output(raw: &str, fallback_label: Option<&str>) -> CustomState {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return CustomState {
            text: fallback_label.unwrap_or_default().to_owned(),
            icon: None,
            tone: ModuleTone::Muted,
            hidden: fallback_label.is_none(),
        };
    }
    if trimmed.starts_with('{')
        && let Ok(parsed) = RawCustomJson::deserialize_json(trimmed)
    {
        return CustomState {
            text: if parsed.text.is_empty() {
                fallback_label.unwrap_or_default().to_owned()
            } else {
                parsed.text
            },
            icon: (!parsed.icon.is_empty()).then_some(parsed.icon),
            tone: ModuleTone::parse(&parsed.tone),
            hidden: parsed.hidden,
        };
    }
    let label = fallback_label.unwrap_or(trimmed).to_owned();
    let (text, tone) = match trimmed {
        "running" | "active" | "on" => (label, ModuleTone::Accent),
        "starting" | "stopping" => (format!("{label}…"), ModuleTone::Warning),
        "off" | "inactive" => (label, ModuleTone::Muted),
        other if other.starts_with("busy:") => (label, ModuleTone::Warning),
        other if other.starts_with("error:") => (label, ModuleTone::Danger),
        other => (other.to_owned(), ModuleTone::Normal),
    };
    CustomState {
        text,
        icon: None,
        tone,
        hidden: false,
    }
}

pub(crate) fn run_custom_exec(command: &str, fallback_label: Option<&str>) -> CustomState {
    let expanded = expand_tilde(command);
    let output = Command::new("sh")
        .args(["-c", &expanded])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    parse_custom_output(&output, fallback_label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_volume_and_mute() {
        assert_eq!(
            parse_wpctl("Volume: 0.65\n"),
            Some(AudioState {
                available: true,
                percent: 65,
                muted: false,
            })
        );
        assert_eq!(
            parse_wpctl("Volume: 0.00 [MUTED]\n"),
            Some(AudioState {
                available: true,
                percent: 0,
                muted: true,
            })
        );
    }

    #[test]
    fn the_clock_waits_for_the_next_minute_unless_it_shows_seconds() {
        let (text, wait) = parse_clock("Mon 21 Dec  09:05\n07\n", "%a %-d %b  %H:%M");
        assert_eq!(text, "Mon 21 Dec  09:05");
        assert_eq!(wait.as_secs(), 53);
        assert_eq!(parse_clock("09:05:07\n07\n", "%T").1.as_secs(), 1);
    }

    #[test]
    fn the_ai_button_is_on_only_when_something_answers() {
        let status = |phase, elsewhere| strata_state(&phase, elsewhere).status;
        assert_eq!(status(Phase::Ready, false), StrataStatus::Running);
        assert_eq!(status(Phase::Stopped, false), StrataStatus::Off);
        assert_eq!(status(Phase::Loading, false), StrataStatus::Starting);
        assert_eq!(
            status(Phase::Failed("x".into()), false),
            StrataStatus::Error
        );
        assert_eq!(status(Phase::Unset, true), StrataStatus::Running);
    }

    #[test]
    fn parses_custom_json_and_state_text() {
        let json = parse_custom_output(
            r#"{"text":"Qwen 35B","icon":"bot","tone":"accent","hidden":false}"#,
            Some("AI"),
        );
        assert_eq!(json.text, "Qwen 35B");
        assert_eq!(json.icon.as_deref(), Some("bot"));
        assert_eq!(json.tone, ModuleTone::Accent);
        assert!(!json.hidden);

        let running = parse_custom_output("running\n", Some("Win11"));
        assert_eq!(running.text, "Win11");
        assert_eq!(running.tone, ModuleTone::Accent);

        let err = parse_custom_output("error: vm failed\n", Some("Win11"));
        assert_eq!(err.tone, ModuleTone::Danger);

        let off = parse_custom_output("off\n", Some("Win11"));
        assert_eq!(off.tone, ModuleTone::Muted);
    }
}
