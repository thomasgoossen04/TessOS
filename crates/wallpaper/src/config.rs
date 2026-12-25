//! `~/.config/tessos/wallpaper.conf`: the wallpaper of every monitor, those with one of their own,
//! and when moving ones pause.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::engine;
use crate::scenes::Scene;

/// Where the shipped pictures are.
pub const PICTURES: &str = "/usr/share/tessos/wallpapers";

const VIDEOS: [&str; 8] = ["mp4", "webm", "mkv", "mov", "m4v", "ogv", "avi", "gif"];
const IMAGES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// How long a rotating monitor shows a picture, in seconds.
const ROTATION: u64 = 1800;

/// The shipped picture a rotating monitor shows `seconds` after the epoch.
pub fn rotating(folder: &Path, seconds: u64) -> Option<Source> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| has_extension(path, &["png", "jpg", "webp"]))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    names.dedup();
    let turn = (seconds / ROTATION) as usize;
    let count = names.len().max(1);
    names.into_iter().nth(turn % count).map(Source::Preset)
}

/// What a monitor shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A shipped picture, by the name of its file.
    Preset(String),
    Live(Scene),
    /// A picture or video of the owner's or from the catalog.
    File(PathBuf),
    /// One of Wallpaper Engine, by its [id](engine::Wallpaper::id).
    Engine(String),
}

impl Default for Source {
    fn default() -> Source {
        Source::Preset("glass".into())
    }
}

fn has_extension(path: &Path, known: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| known.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn is_video(path: &Path) -> bool {
    has_extension(path, &VIDEOS)
}

/// Why `path` can't be a wallpaper, by its name alone.
pub fn check_path(path: &str) -> Result<PathBuf, String> {
    let file = PathBuf::from(path);
    if !file.is_absolute() || path.chars().any(char::is_control) {
        return Err("Enter a path that starts with /.".into());
    }
    if !has_extension(&file, &IMAGES) && !is_video(&file) {
        return Err(
            "Enter a picture (PNG, JPEG, WebP) or a video (MP4, WebM, MKV, MOV, GIF).".into(),
        );
    }
    Ok(file)
}

impl Source {
    fn parse(value: &str) -> Option<Source> {
        if value.starts_with('/') {
            return check_path(value).ok().map(Source::File);
        }
        let (kind, name) = value.split_once(':')?;
        match kind {
            "preset" => {
                let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
                (!name.is_empty() && name.bytes().all(plain)).then(|| Source::Preset(name.into()))
            }
            "live" => Scene::parse(name).map(Source::Live),
            "engine" => engine::is_id(name).then(|| Source::Engine(name.into())),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Source::Preset(name) => format!("preset:{name}"),
            Source::Live(scene) => format!("live:{}", scene.slug()),
            Source::File(path) => path.display().to_string(),
            Source::Engine(id) => format!("engine:{id}"),
        }
    }

    pub fn moves(&self) -> bool {
        match self {
            Source::Preset(_) => false,
            Source::Live(_) | Source::Engine(_) => true,
            Source::File(path) => is_video(path),
        }
    }

    /// The file to show, for what is one.
    pub fn file(&self) -> Option<PathBuf> {
        match self {
            Source::Live(_) | Source::Engine(_) => None,
            Source::File(path) => Some(path.clone()),
            Source::Preset(name) => ["png", "jpg", "webp"]
                .map(|ext| Path::new(PICTURES).join(format!("{name}.{ext}")))
                .into_iter()
                .find(|p| p.is_file()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// For every monitor without one of its own.
    pub all: Source,
    /// By the monitor's connector, such as `DP-1`.
    pub monitors: BTreeMap<String, Source>,
    pub pause_covered: bool,
    pub pause_battery: bool,
    pub pause_games: bool,
    /// Frames a second of live scenes.
    pub fps: u32,
    /// The space downloaded videos may take, in gigabytes.
    pub keep_gb: u32,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            all: Source::default(),
            monitors: BTreeMap::new(),
            pause_covered: true,
            pause_battery: true,
            pause_games: true,
            fps: 30,
            keep_gb: 5,
        }
    }
}

pub fn file(home: &Path) -> PathBuf {
    home.join(".config/tessos/wallpaper.conf")
}

impl Config {
    /// Lines that are wrong are left out.
    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        let mut section: Option<String> = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = Some(name.trim().to_owned());
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if let Some(monitor) = &section {
                if key == "wallpaper"
                    && !monitor.is_empty()
                    && let Some(source) = Source::parse(value)
                {
                    config.monitors.insert(monitor.clone(), source);
                }
                continue;
            }
            let on = value == "true";
            match key {
                "wallpaper" => config.all = Source::parse(value).unwrap_or(config.all),
                "pause-covered" => config.pause_covered = on,
                "pause-battery" => config.pause_battery = on,
                "pause-games" => config.pause_games = on,
                "fps" => config.fps = value.parse().map_or(config.fps, |n: u32| n.clamp(5, 240)),
                "keep-gb" => {
                    config.keep_gb = value.parse().map_or(config.keep_gb, |n: u32| n.max(1));
                }
                _ => {}
            }
        }
        config
    }

    pub fn text(&self) -> String {
        let mut text = format!(
            "# The wallpaper, read again whenever this file is saved.\n\
             # wallpaper: preset:<name>, live:<scene>, engine:<id> or the path of a picture or video\n\
             # A [section] named after a monitor, such as [DP-1], gives it one of its own.\n\
             wallpaper = {}\npause-covered = {}\npause-battery = {}\npause-games = {}\n\
             fps = {}\nkeep-gb = {}\n",
            self.all.text(),
            self.pause_covered,
            self.pause_battery,
            self.pause_games,
            self.fps,
            self.keep_gb
        );
        for (monitor, source) in &self.monitors {
            text.push_str(&format!("\n[{monitor}]\nwallpaper = {}\n", source.text()));
        }
        text
    }

    /// The owner's config. Without one, the picture desktop setup saved.
    pub fn load(home: &Path) -> Config {
        match std::fs::read_to_string(file(home)) {
            Ok(text) => Config::parse(&text),
            Err(_) => Config {
                all: from_setup(home).unwrap_or_default(),
                ..Config::default()
            },
        }
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = file(home);
        g1::fs::write_atomic(&path, self.text().as_bytes())
            .map_err(|e| format!("can't write {}: {e}", path.display()))
    }

    pub fn of(&self, monitor: &str) -> &Source {
        self.monitors.get(monitor).unwrap_or(&self.all)
    }

    /// Whether `file` is on a monitor.
    pub fn shows(&self, file: &Path) -> bool {
        std::iter::once(&self.all)
            .chain(self.monitors.values())
            .any(|source| matches!(source, Source::File(path) if path == file))
    }
}

/// The choice in the file of desktop setup.
fn from_setup(home: &Path) -> Option<Source> {
    use g1::llm::DeJson;

    #[derive(DeJson)]
    #[nserde(crate = "g1::llm::nanoserde")]
    struct Saved {
        #[nserde(default)]
        wallpaper: String,
        #[nserde(default)]
        picture: String,
    }

    let state = home.join(".local/state/tessos/completed.json");
    let saved = Saved::deserialize_json(&std::fs::read_to_string(state).ok()?).ok()?;
    Source::parse(&saved.picture).or_else(|| Source::parse(&format!("preset:{}", saved.wallpaper)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_survives_its_file() {
        let config = Config {
            all: Source::Live(Scene::Aurora),
            monitors: [
                ("DP-1".into(), Source::File("/home/me/my = sea.webm".into())),
                ("eDP-1".into(), Source::Preset("material-3".into())),
                ("DP-3".into(), Source::Engine("1155502386".into())),
            ]
            .into(),
            pause_covered: false,
            pause_battery: false,
            pause_games: false,
            fps: 60,
            keep_gb: 12,
        };
        assert_eq!(Config::parse(&config.text()), config);
        assert_eq!(config.of("eDP-1"), &Source::Preset("material-3".into()));
        assert_eq!(config.of("HDMI-A-1"), &config.all);
        assert!(config.shows(Path::new("/home/me/my = sea.webm")));
    }

    #[test]
    fn wrong_lines_leave_the_defaults() {
        let text = "wallpaper = preset:../../etc\nfps = many\nkeep-gb = 0\n[]\nwallpaper = live:x";
        let config = Config::parse(text);
        assert_eq!(
            config,
            Config {
                keep_gb: 1,
                ..Config::default()
            }
        );
    }

    #[test]
    fn an_engine_wallpaper_is_named_without_a_path() {
        assert!(Source::parse("engine:neon_sunset").is_some_and(|s| s.moves()));
        assert_eq!(Source::parse("engine:../../etc"), None);
        assert_eq!(Source::parse("engine:"), None);
    }

    #[test]
    fn pictures_rotate_and_start_over() {
        let folder = std::env::temp_dir().join(format!("tess-rotate-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        assert_eq!(rotating(&folder, 0), None);
        for name in ["b.png", "a.webp", "notes.txt"] {
            std::fs::write(folder.join(name), "").expect("a file");
        }
        let at = |turn: u64| rotating(&folder, turn * ROTATION + 5);
        assert_eq!(at(0), Some(Source::Preset("a".into())));
        assert_eq!(at(1), Some(Source::Preset("b".into())));
        assert_eq!(at(2), at(0));
        std::fs::remove_dir_all(&folder).expect("clean");
    }

    #[test]
    fn files_are_known_by_their_names() {
        assert!(check_path("/a/b.WEBP").is_ok_and(|p| !is_video(&p)));
        assert!(check_path("/a/b c.Mp4").is_ok_and(|p| is_video(&p)));
        assert!(check_path("b.png").is_err());
        assert!(check_path("/a/notes.txt").is_err());
        assert!(check_path("/a/x\n.png").is_err());
        assert!(!Source::File("/a.jpg".into()).moves());
        assert!(Source::File("/a.gif".into()).moves());
    }

    #[test]
    fn the_choice_of_setup_is_the_default() {
        let home = std::env::temp_dir().join(format!("tess-wallpaper-{}", std::process::id()));
        let state = home.join(".local/state/tessos");
        std::fs::create_dir_all(&state).expect("a folder");
        let write = |text: &str| std::fs::write(state.join("completed.json"), text).expect("state");
        write(r#"{"page":7,"wallpaper":"dusk","picture":"","layout":1}"#);
        assert_eq!(Config::load(&home).all, Source::Preset("dusk".into()));
        write(r#"{"wallpaper":"dusk","picture":"/me/a.png"}"#);
        assert_eq!(Config::load(&home).all, Source::File("/me/a.png".into()));
        std::fs::remove_dir_all(&home).expect("clean");
    }
}
