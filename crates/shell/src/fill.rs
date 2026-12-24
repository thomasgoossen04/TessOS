//! `tess-shell fill-width`: widens the active column in Hyprland's scrolling layout to fill the
//! remaining space on screen without pushing other fully visible columns off screen. Pressing it
//! again while the window is still at that width restores its previous width.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use g1::llm::JsonValue;

#[derive(Debug, Clone, PartialEq)]
struct Window {
    address: String,
    x: f64,
    w: f64,
    workspace: i64,
    monitor: i64,
    floating: bool,
    mapped: bool,
    hidden: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Monitor {
    id: i64,
    x: f64,
    width: f64,
    height: f64,
    scale: f64,
    transform: i64,
    reserved_left: f64,
    reserved_right: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Gaps {
    between: f64,
    outer_left: f64,
    outer_right: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Saved {
    previous: f64,
    filled: f64,
}

pub(crate) fn run() -> Result<(), String> {
    let workspace = parse_json(&request("j/activeworkspace")?)?;
    let layout = workspace
        .get("tiledLayout")
        .and_then(JsonValue::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            request("j/getoption general:layout")
                .ok()
                .and_then(|raw| parse_json(&raw).ok())
                .and_then(|v| v.get("str").and_then(JsonValue::as_str).map(str::to_owned))
        })
        .unwrap_or_default();
    if layout != "scrolling" {
        return Ok(());
    }

    let active = parse_json(&request("j/activewindow")?)?;
    let Some(focused) = parse_window(&active) else {
        return Ok(());
    };
    if focused.floating {
        return Ok(());
    }

    let clients = parse_json(&request("j/clients")?)?;
    let windows: Vec<Window> = clients.items().iter().filter_map(parse_window).collect();
    let monitors = parse_json(&request("j/monitors")?)?;
    let Some(monitor) = monitors
        .items()
        .iter()
        .filter_map(parse_monitor)
        .find(|m| m.id == focused.monitor)
    else {
        return Ok(());
    };

    let gaps = Gaps {
        between: parse_gap_pair(
            &request("j/getoption general:gaps_in").unwrap_or_default(),
            5.0,
        ),
        outer_left: parse_gap_side(
            &request("j/getoption general:gaps_out").unwrap_or_default(),
            3,
            20.0,
        ),
        outer_right: parse_gap_side(
            &request("j/getoption general:gaps_out").unwrap_or_default(),
            1,
            20.0,
        ),
    };

    let state_path = state_file();
    let mut state = load_state(&state_path);
    let Some(fraction) = next_fraction(&focused, &windows, &monitor, gaps, &mut state) else {
        return Ok(());
    };
    save_state(&state_path, &state)?;

    let reply = request(&format!(
        "eval hl.dispatch(hl.dsp.layout(\"colresize {fraction:.4}\"))"
    ))?;
    let lower = reply.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") {
        return Err(format!("Hyprland: {}", reply.trim()));
    }
    Ok(())
}

fn next_fraction(
    focused: &Window,
    windows: &[Window],
    monitor: &Monitor,
    gaps: Gaps,
    state: &mut BTreeMap<String, Saved>,
) -> Option<f64> {
    let scale = if monitor.scale > 0.0 {
        monitor.scale
    } else {
        1.0
    };
    let logical_width = if monitor.transform % 2 == 1 {
        monitor.height / scale
    } else {
        monitor.width / scale
    };
    let screen_left = monitor.x + monitor.reserved_left;
    let screen_right = monitor.x + logical_width - monitor.reserved_right;
    let usable = screen_right - screen_left - gaps.outer_left - gaps.outer_right;
    if usable <= 1.0 {
        return None;
    }

    // One entry per column (stacked windows share x and w); keep only columns fully on screen.
    let mut columns: Vec<(f64, f64)> = Vec::new();
    for w in windows {
        if w.workspace != focused.workspace || w.floating || !w.mapped || w.hidden {
            continue;
        }
        if (w.x - focused.x).abs() <= 1.0 {
            continue;
        }
        if columns
            .iter()
            .any(|(cx, cw)| (cx - w.x).abs() <= 1.0 && (cw - w.w).abs() <= 1.0)
        {
            continue;
        }
        if w.x >= screen_left - 1.0 && w.x + w.w <= screen_right + 1.0 {
            columns.push((w.x, w.w));
        }
    }

    let denom = usable + gaps.between;
    let others: f64 = columns
        .iter()
        .map(|(_, w)| (w + gaps.between) / denom)
        .sum();
    let current = ((focused.w + gaps.between) / denom).clamp(0.1, 1.0);
    let filled = (1.0 - others).clamp(0.1, 1.0);

    let fraction = match state.remove(&focused.address) {
        Some(saved) if (current - saved.filled).abs() < 0.01 => saved.previous.clamp(0.1, 1.0),
        _ => {
            state.insert(
                focused.address.clone(),
                Saved {
                    previous: current,
                    filled,
                },
            );
            filled
        }
    };
    Some(fraction)
}

fn socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(signature)
            .join(".socket.sock"),
    )
}

pub(crate) fn request(command: &str) -> Result<String, String> {
    let path = socket().ok_or("Hyprland is not running")?;
    let mut stream =
        UnixStream::connect(&path).map_err(|e| format!("can't reach Hyprland: {e}"))?;
    let timeout = Some(Duration::from_secs(3));
    stream
        .set_read_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .write_all(command.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream
        .read_to_string(&mut reply)
        .map_err(|e| e.to_string())?;
    Ok(reply)
}

pub(crate) fn parse_json(text: &str) -> Result<JsonValue, String> {
    JsonValue::parse(text).map_err(|e| format!("bad JSON from Hyprland: {e}"))
}

fn parse_window(value: &JsonValue) -> Option<Window> {
    let address = value.get("address")?.as_str()?.to_owned();
    if address.is_empty() {
        return None;
    }
    let at = value.get("at")?.items();
    let size = value.get("size")?.items();
    let x = at.first()?.as_f64()?;
    let w = size.first()?.as_f64()?;
    let workspace = value.get("workspace")?.get("id")?.as_f64()? as i64;
    let monitor = value.get("monitor")?.as_f64()? as i64;
    let floating = value
        .get("floating")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let mapped = value
        .get("mapped")
        .and_then(JsonValue::as_bool)
        .unwrap_or(true);
    let hidden = value
        .get("hidden")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    Some(Window {
        address,
        x,
        w,
        workspace,
        monitor,
        floating,
        mapped,
        hidden,
    })
}

fn parse_monitor(value: &JsonValue) -> Option<Monitor> {
    let id = value.get("id")?.as_f64()? as i64;
    let x = value.get("x").and_then(JsonValue::as_f64).unwrap_or(0.0);
    let width = value.get("width")?.as_f64()?;
    let height = value.get("height")?.as_f64()?;
    let scale = value
        .get("scale")
        .and_then(JsonValue::as_f64)
        .unwrap_or(1.0);
    let transform = value
        .get("transform")
        .and_then(JsonValue::as_f64)
        .map_or(0, |v| v as i64);
    let reserved = value.get("reserved").map(JsonValue::items).unwrap_or(&[]);
    let reserved_left = reserved.first().and_then(JsonValue::as_f64).unwrap_or(0.0);
    let reserved_right = reserved.get(2).and_then(JsonValue::as_f64).unwrap_or(0.0);
    Some(Monitor {
        id,
        x,
        width,
        height,
        scale,
        transform,
        reserved_left,
        reserved_right,
    })
}

/// Parses Hyprland's `gaps_in` option (`custom: "t r b l"` or `int`) into the horizontal gap
/// between two adjacent columns (`left + right`).
fn parse_gap_pair(raw: &str, default_each: f64) -> f64 {
    parse_gap_side(raw, 3, default_each) + parse_gap_side(raw, 1, default_each)
}

/// Parses one CSS side (`0=top, 1=right, 2=bottom, 3=left`) of Hyprland's `gaps_in`/`gaps_out`.
fn parse_gap_side(raw: &str, side: usize, default: f64) -> f64 {
    let Ok(value) = JsonValue::parse(raw) else {
        return default;
    };
    if let Some(custom) = value.get("custom").and_then(JsonValue::as_str) {
        let nums: Vec<f64> = custom
            .split_whitespace()
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        let picked = match nums.as_slice() {
            [a] => Some(*a),
            [tb, rl] => Some(if side.is_multiple_of(2) { *tb } else { *rl }),
            [t, rl, b] => Some(match side {
                0 => *t,
                2 => *b,
                _ => *rl,
            }),
            [t, r, b, l, ..] => Some([*t, *r, *b, *l][side]),
            [] => None,
        };
        if let Some(n) = picked {
            return n.max(0.0);
        }
    }
    value
        .get("int")
        .and_then(JsonValue::as_f64)
        .unwrap_or(default)
        .max(0.0)
}

fn state_file() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("tess-fill-width.json")
}

fn load_state(path: &Path) -> BTreeMap<String, Saved> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(JsonValue::Object(entries)) = JsonValue::parse(&text) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (address, value) in entries {
        if let (Some(previous), Some(filled)) = (
            value.get("previous").and_then(JsonValue::as_f64),
            value.get("filled").and_then(JsonValue::as_f64),
        ) {
            out.insert(address, Saved { previous, filled });
        }
    }
    out
}

fn save_state(path: &Path, state: &BTreeMap<String, Saved>) -> Result<(), String> {
    let object = JsonValue::object(state.iter().map(|(address, saved)| {
        (
            address.as_str(),
            JsonValue::object([
                ("previous", saved.previous.into()),
                ("filled", saved.filled.into()),
            ]),
        )
    }));
    g1::fs::write_atomic(path, format!("{object}\n").as_bytes())
        .map_err(|e| format!("can't save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor() -> Monitor {
        Monitor {
            id: 0,
            x: 0.0,
            width: 1920.0,
            height: 1080.0,
            scale: 1.0,
            transform: 0,
            reserved_left: 0.0,
            reserved_right: 0.0,
        }
    }

    fn window(address: &str, x: f64, w: f64) -> Window {
        Window {
            address: address.into(),
            x,
            w,
            workspace: 1,
            monitor: 0,
            floating: false,
            mapped: true,
            hidden: false,
        }
    }

    #[test]
    fn fills_remaining_space_and_toggles_back_to_previous_width() {
        let gaps = Gaps {
            between: 10.0,
            outer_left: 20.0,
            outer_right: 20.0,
        };
        // usable = 1880, denom = 1890
        // Column A (other): x=20, w=500 -> fraction = 510 / 1890
        // Column B (focused): x=530, w=600 -> current = 610 / 1890
        // Stacked window in Column A shares (x=20, w=500) and must only be counted once.
        // Off-screen column at x=1900 must be ignored.
        let focused = window("0xb", 530.0, 600.0);
        let windows = vec![
            window("0xa1", 20.0, 500.0),
            window("0xa2", 20.0, 500.0),
            focused.clone(),
            window("0xc", 1900.0, 500.0),
        ];
        let mut state = BTreeMap::new();
        let filled = next_fraction(&focused, &windows, &monitor(), gaps, &mut state).expect("fill");
        let expected_filled = 1.0 - (510.0 / 1890.0);
        assert!((filled - expected_filled).abs() < 1e-6);

        // Pressing again at the filled width restores the previous fraction.
        let widened = window("0xb", 530.0, expected_filled * 1890.0 - 10.0);
        let restored =
            next_fraction(&widened, &windows, &monitor(), gaps, &mut state).expect("restore");
        assert!((restored - (610.0 / 1890.0)).abs() < 1e-6);
        assert!(state.is_empty());
    }

    #[test]
    fn parses_hyprland_gap_options() {
        assert_eq!(parse_gap_pair(r#"{"custom":"5 8 5 6"}"#, 5.0), 14.0);
        assert_eq!(parse_gap_pair(r#"{"int":6}"#, 5.0), 12.0);
        assert_eq!(parse_gap_side(r#"{"custom":"10 20"}"#, 1, 5.0), 20.0);
        assert_eq!(parse_gap_side(r#"{"custom":"10 20"}"#, 0, 5.0), 10.0);
        assert_eq!(parse_gap_side("invalid", 1, 20.0), 20.0);
    }

    #[test]
    fn state_round_trips_on_disk() {
        let path =
            std::env::temp_dir().join(format!("tess-fill-width-{}.json", std::process::id()));
        let mut state = BTreeMap::new();
        state.insert(
            "0xabc".into(),
            Saved {
                previous: 0.4,
                filled: 0.75,
            },
        );
        save_state(&path, &state).expect("save");
        assert_eq!(load_state(&path), state);
        drop(std::fs::remove_file(&path));
    }
}
