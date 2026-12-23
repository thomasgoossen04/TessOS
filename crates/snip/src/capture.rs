//! The picture of each monitor, taken with `grim`, and where Hyprland shows windows on it.

use g1::gpu::{Monitor, Monitors};
use g1::llm::DeJson;
use g1::ui::{Image, Rect, Size};
use std::path::Path;
use std::process::{Command, Stdio};

/// What Hyprland calls the plugin of `plugins/titlebars`.
const TITLEBARS: &str = "tess-titlebars";

/// One monitor at the moment the tool started.
pub(crate) struct Shot {
    pub(crate) monitor: String,
    pub(crate) image: Image,
    /// The monitor's size in the compositor's logical pixels.
    pub(crate) size: Size,
    /// The windows that show, the topmost first, in the same pixels from the monitor's corner.
    pub(crate) windows: Vec<Rect>,
}

/// What a command prints, if it succeeds.
fn output(command: &mut Command) -> Result<Vec<u8>, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {name}: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        Err(format!("{name} failed: {}", said.trim()))
    }
}

/// Every monitor. `title` is the height of the title bars on floating windows, which Hyprland
/// leaves out of a window's place.
pub(crate) fn screen(title: f32) -> Result<Vec<Shot>, String> {
    let monitors = Monitors::open().map_err(|e| format!("can't list the monitors: {e}"))?;
    let monitors = monitors.list();
    let (pictures, places, plugins) = std::thread::scope(|scope| {
        let grabs: Vec<_> = monitors
            .iter()
            .map(|m| scope.spawn(|| grab(&m.name)))
            .collect();
        let clients = scope.spawn(|| hyprctl(&["-j", "clients"]));
        let plugins = scope.spawn(|| hyprctl(&["plugin", "list"]));
        let screens = hyprctl(&["-j", "monitors"]);
        let pictures: Vec<_> = grabs
            .into_iter()
            .map(|g| g.join().unwrap_or_else(|_| Err("a capture crashed".into())))
            .collect();
        let clients = clients.join().unwrap_or_default();
        (
            pictures,
            (screens, clients),
            plugins.join().unwrap_or_default(),
        )
    });
    // Tiling layouts leave the title bars out, whatever the theme says.
    let title = if plugins.contains(TITLEBARS) {
        title
    } else {
        0.0
    };
    let mut shots = Vec::new();
    let mut failed = String::from("no monitor is connected");
    for (monitor, picture) in monitors.iter().zip(pictures) {
        match picture {
            Ok(image) => shots.push(Shot {
                monitor: monitor.name.clone(),
                image,
                size: Size::new(monitor.size.0 as f32, monitor.size.1 as f32),
                windows: windows(monitor, &places.0, &places.1, title),
            }),
            Err(e) => failed = e,
        }
    }
    if shots.is_empty() {
        return Err(failed);
    }
    Ok(shots)
}

fn grab(monitor: &str) -> Result<Image, String> {
    let ppm = output(Command::new("grim").args(["-t", "ppm", "-o", monitor, "-"]))?;
    read_ppm(&ppm).ok_or_else(|| "grim gave no picture".into())
}

/// A picture file in place of a monitor.
pub(crate) fn picture(path: &Path) -> Result<Shot, String> {
    let ppm = output(
        Command::new("magick")
            .arg(path)
            .args(["-depth", "8", "ppm:-"]),
    )?;
    let image = read_ppm(&ppm).ok_or("that is no picture")?;
    Ok(Shot {
        monitor: String::new(),
        size: Size::new(image.width() as f32, image.height() as f32),
        image,
        windows: Vec::new(),
    })
}

/// Reads a binary PPM of 8 bits per color.
fn read_ppm(bytes: &[u8]) -> Option<Image> {
    let mut rest = bytes.strip_prefix(b"P6")?;
    let mut numbers = [0u32; 3];
    for number in &mut numbers {
        rest = rest.trim_ascii_start();
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        *number = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
        rest = &rest[digits..];
    }
    let [width, height, most] = numbers;
    // One space or line end stands before the pixels.
    let pixels = rest.get(1..)?;
    let size = (width as usize).checked_mul(height as usize)?;
    if most != 255 || size == 0 || pixels.len() < size.checked_mul(3)? {
        return None;
    }
    let mut rgba = Vec::with_capacity(size * 4);
    for rgb in pixels[..size * 3].as_chunks::<3>().0 {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Some(Image::from_rgba(width, height, rgba))
}

/// Nothing without Hyprland, where only windows can't be picked.
fn hyprctl(args: &[&str]) -> String {
    output(Command::new("hyprctl").args(args))
        .map(|said| String::from_utf8_lossy(&said).into_owned())
        .unwrap_or_default()
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Workspace {
    #[nserde(default)]
    id: i64,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Screen {
    id: i64,
    name: String,
    #[nserde(rename = "activeWorkspace")]
    workspace: Workspace,
    #[nserde(default, rename = "specialWorkspace")]
    special: Workspace,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Client {
    #[nserde(default)]
    mapped: bool,
    #[nserde(default)]
    hidden: bool,
    at: Vec<f64>,
    size: Vec<f64>,
    workspace: Workspace,
    monitor: i64,
    #[nserde(default)]
    floating: bool,
    #[nserde(default)]
    pinned: bool,
    #[nserde(default, rename = "focusHistoryID")]
    focused: i64,
}

fn windows(monitor: &Monitor, screens: &str, clients: &str, title: f32) -> Vec<Rect> {
    let screens = Vec::<Screen>::deserialize_json(screens).unwrap_or_default();
    let Some(screen) = screens.iter().find(|s| s.name == monitor.name) else {
        return Vec::new();
    };
    let special = |c: &Client| screen.special.id != 0 && c.workspace.id == screen.special.id;
    let mut clients = Vec::<Client>::deserialize_json(clients).unwrap_or_default();
    clients.retain(|c| {
        c.mapped
            && !c.hidden
            && c.monitor == screen.id
            && (c.pinned || c.workspace.id == screen.workspace.id || special(c))
    });
    // How Hyprland stacks them: the window used last is on top of its kind.
    clients.sort_by_key(|c| (!special(c), !c.pinned, !c.floating, c.focused));
    let (width, height) = monitor.size;
    let whole = Rect::new(0.0, 0.0, width as f32, height as f32);
    clients
        .iter()
        .filter_map(|c| {
            let (&[x, y], &[width, height]) = (c.at.as_slice(), c.size.as_slice()) else {
                return None;
            };
            let title = if c.floating { title } else { 0.0 };
            let place = Rect::new(
                x as f32 - monitor.position.0 as f32,
                y as f32 - monitor.position.1 as f32 - title,
                width as f32,
                height as f32 + title,
            );
            Some(place.intersect(whole)).filter(|r| !r.is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ppm_becomes_an_image() {
        let image = read_ppm(b"P6\n2 1\n255\n\x01\x02\x03\n \t").expect("an image");
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.pixels(), [1, 2, 3, 255, b'\n', b' ', b'\t', 255]);
        for wrong in [
            &b"P6\n2 1\n255\n\x01"[..],
            b"P5\n1 1\n255\n\x01",
            b"P6\n0 1\n255\n",
            b"P6\n1 1\n65535\n123456",
            b"P6",
            b"",
        ] {
            assert!(read_ppm(wrong).is_none());
        }
    }

    #[test]
    fn windows_that_show_are_found_topmost_first() {
        let monitor = Monitor {
            name: "DP-1".into(),
            position: (1000, 0),
            size: (800, 600),
            ..Monitor::default()
        };
        let screens = r#"[
            {"id": 0, "name": "eDP-1", "activeWorkspace": {"id": 1, "name": "1"}},
            {"id": 1, "name": "DP-1", "activeWorkspace": {"id": 2, "name": "2"},
             "specialWorkspace": {"id": 0, "name": ""}}
        ]"#;
        let client = |at: &str, workspace: i64, monitor: i64, floating: bool, focused: i64| {
            format!(
                r#"{{"mapped": true, "hidden": false, "at": [{at}], "size": [200, 100],
                "workspace": {{"id": {workspace}, "name": "x"}}, "monitor": {monitor},
                "floating": {floating}, "pinned": false, "fullscreen": 0,
                "focusHistoryID": {focused}}}"#
            )
        };
        let clients = [
            client("1000, 0", 2, 1, false, 0),
            client("1100, 50", 2, 1, true, 2),
            client("1700, 550", 2, 1, true, 1),
            client("1100, 50", 3, 1, true, 3),
            client("100, 50", 1, 0, true, 4),
        ]
        .join(",");
        assert_eq!(
            windows(&monitor, screens, &format!("[{clients}]"), 30.0),
            [
                Rect::new(700.0, 520.0, 100.0, 80.0),
                Rect::new(100.0, 20.0, 200.0, 130.0),
                Rect::new(0.0, 0.0, 200.0, 100.0),
            ]
        );
        assert!(windows(&monitor, "", "", 30.0).is_empty());
    }
}
