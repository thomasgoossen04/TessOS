//! Wallpaper Engine's wallpapers, for owners who have it on Steam: the ones it comes with, their
//! own, and those of the Workshop that Steam downloaded. Scenes are drawn by the renderer that the
//! plugin `tess-wallpaper-engine` installs.

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use g1::llm::{DeJson, JsonValue};

use crate::config::{Changes, is_video};

pub const RENDERER: &str = "/usr/bin/linux-wallpaperengine";
/// Its number on Steam, which names the folder of its Workshop.
pub const APP: &str = "431960";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Scene,
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wallpaper {
    /// The name of its folder, which is its number for one of the Workshop.
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub folder: PathBuf,
    /// What its author made of it: the video, or the description of the scene.
    pub file: PathBuf,
    pub preview: Option<PathBuf>,
    /// Wallpaper Engine's own files, which scenes use.
    pub assets: PathBuf,
}

/// What the author lets an owner change of a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub label: String,
    pub control: Control,
    /// What it is until the owner changes it, as the renderer takes it.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    Switch,
    Slider {
        min: f32,
        max: f32,
        step: f32,
    },
    /// The label and value of each option.
    Choice(Vec<(String, String)>),
    Color,
}

/// Whether `name` can be a property's in the config and on the renderer's command line.
pub fn is_property(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.';
    !name.is_empty() && !name.starts_with('-') && name.bytes().all(plain)
}

/// A color as three numbers from 0 to 1.
pub fn color(value: &str) -> Option<[f32; 3]> {
    let parts: Vec<f32> = value
        .split_whitespace()
        .map(|part| part.parse().ok().filter(|n: &f32| n.is_finite()))
        .collect::<Option<_>>()?;
    let [r, g, b, ..] = parts[..] else {
        return None;
    };
    Some([r, g, b].map(|n| n.clamp(0.0, 1.0)))
}

/// The renderer takes whole numbers for ones up to 255, so these always have decimals.
pub fn color_text([r, g, b]: [f32; 3]) -> String {
    format!("{r:.4} {g:.4} {b:.4}")
}

impl Property {
    fn read(name: &str, json: &JsonValue, words: &JsonValue) -> Option<Property> {
        if !is_property(name) {
            return None;
        }
        let text = |json: &JsonValue, key: &str| {
            let text = json.get(key).and_then(JsonValue::as_str).unwrap_or("");
            // Wallpaper Engine's own words are named by a key.
            let text = words.get(text).and_then(JsonValue::as_str).unwrap_or(text);
            plain_text(text)
        };
        let number = |key: &str| {
            let value = json.get(key)?;
            let number = value.as_f64().or_else(|| value.as_str()?.parse().ok())?;
            Some(number as f32).filter(|n| n.is_finite())
        };
        let value = json.get("value")?;
        let (control, value) = match json.get("type")?.as_str()? {
            "bool" => (Control::Switch, value.as_bool()?.to_string()),
            "slider" => {
                let (min, max) = (number("min")?, number("max")?);
                let step = number("step").filter(|s| *s > 0.0);
                let whole = json.get("fraction").and_then(JsonValue::as_bool) != Some(true);
                let step = step.unwrap_or(if whole { 1.0 } else { 0.01 });
                if min >= max {
                    return None;
                }
                let value = number("value")?;
                (Control::Slider { min, max, step }, value.to_string())
            }
            "combo" => {
                let options = json.get("options")?.items();
                let options = options.iter().filter_map(|option| {
                    Some((text(option, "label"), written(option.get("value")?)?))
                });
                (Control::Choice(options.collect()), written(value)?)
            }
            "color" => (Control::Color, color_text(color(value.as_str()?)?)),
            _ => return None,
        };
        let label = text(json, "text");
        Some(Property {
            name: name.into(),
            label: if label.is_empty() { name.into() } else { label },
            control,
            value,
        })
    }

    /// Whether the renderer can take `value`.
    pub fn takes(&self, value: &str) -> bool {
        match &self.control {
            Control::Switch => value == "true" || value == "false",
            Control::Slider { min, max, .. } => {
                value.parse().is_ok_and(|n: f32| (*min..=*max).contains(&n))
            }
            Control::Choice(options) => options.iter().any(|(_, v)| v == value),
            Control::Color => color(value).is_some(),
        }
    }

    /// What it is with the owner's `changes`.
    pub fn now<'a>(&'a self, changes: Option<&'a Changes>) -> &'a str {
        changes
            .and_then(|changes| changes.get(&self.name))
            .filter(|value| self.takes(value))
            .unwrap_or(&self.value)
    }
}

fn json(file: &Path) -> Option<JsonValue> {
    let text = std::fs::read_to_string(file).ok()?;
    JsonValue::parse(text.trim_start_matches('\u{feff}')).ok()
}

/// The value of an option, which the config can hold.
fn written(value: &JsonValue) -> Option<String> {
    let text = match value {
        JsonValue::String(text) => text.clone(),
        JsonValue::Number(_) | JsonValue::Bool(_) => value.to_string(),
        _ => return None,
    };
    let plain = text.trim() == text && !text.contains(char::is_control);
    plain.then_some(text)
}

/// `text` without the HTML authors dress their labels in.
fn plain_text(text: &str) -> String {
    let mut plain = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                plain.push(' ');
            }
            c if !tag => plain.push(if c.is_control() { ' ' } else { c }),
            _ => {}
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What an owner has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    /// Whether Steam has installed Wallpaper Engine.
    pub installed: bool,
    pub wallpapers: Vec<Wallpaper>,
    /// How many can't be shown: web pages, programs and what lacks a kind.
    pub left_out: usize,
}

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Project {
    #[nserde(default)]
    title: String,
    #[nserde(rename = "type")]
    #[nserde(default)]
    kind: String,
    #[nserde(default)]
    file: String,
    #[nserde(default)]
    preview: String,
}

impl Wallpaper {
    /// The words of Wallpaper Engine by their keys, which labels can name.
    pub fn words(&self) -> JsonValue {
        let folder = self.assets.with_file_name("locale");
        json(&folder.join("ui_en-us.json")).unwrap_or_default()
    }

    /// What can be changed of a scene, in its author's order. Labels are in `words`.
    pub fn properties(&self, words: &JsonValue) -> Vec<Property> {
        if self.kind != Kind::Scene {
            return Vec::new();
        }
        let Some(project) = json(&self.folder.join("project.json")) else {
            return Vec::new();
        };
        let properties = project.get("general").and_then(|g| g.get("properties"));
        let Some(JsonValue::Object(members)) = properties else {
            return Vec::new();
        };
        let order = |json: &JsonValue| {
            let place = |key: &str| json.get(key).and_then(JsonValue::as_f64).unwrap_or(0.0);
            (place("order"), place("index"))
        };
        let mut found: Vec<_> = members
            .iter()
            .filter_map(|(name, json)| Some((order(json), Property::read(name, json, words)?)))
            .collect();
        found.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        found.into_iter().map(|(_, property)| property).collect()
    }

    /// Has the renderer read it, which fails for the scenes it can't draw. That takes a moment.
    pub fn check(&self) -> Result<(), String> {
        if self.kind == Kind::Video {
            return Ok(());
        }
        let status = Command::new(RENDERER)
            .arg("--assets-dir")
            .arg(&self.assets)
            .arg("--list-properties")
            .arg(&self.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("can't run {RENDERER}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} can't be shown. Scenes in 3D and some others only work on Windows.",
                self.title
            ))
        }
    }
}

/// Whether `id` can only name a folder right inside another.
pub fn is_id(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    !id.is_empty() && id.bytes().all(plain)
}

/// Whether the plugin's renderer is there.
pub fn available() -> bool {
    Path::new(RENDERER).is_file()
}

/// The `steamapps` folder of every drive Steam installs to.
fn steam_folders(home: &Path) -> Vec<PathBuf> {
    let main = home.join(".local/share/Steam/steamapps");
    let list = std::fs::read_to_string(main.join("libraryfolders.vdf")).unwrap_or_default();
    let mut folders = vec![main];
    for line in list.lines() {
        // `"path"  "/mnt/games"`
        let mut words = line.trim().splitn(4, '"').skip(1);
        if words.next() != Some("path") {
            continue;
        }
        let Some(path) = words.nth(1).and_then(|rest| rest.strip_suffix('"')) else {
            continue;
        };
        let folder = Path::new(&path.replace("\\\\", "\\")).join("steamapps");
        if folder.is_absolute() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// Where Wallpaper Engine is installed.
fn program(steam: &[PathBuf]) -> Option<PathBuf> {
    steam
        .iter()
        .map(|folder| folder.join("common/wallpaper_engine"))
        .find(|folder| folder.join("assets").is_dir())
}

/// The folders whose folders are wallpapers.
fn shelves(steam: &[PathBuf], program: &Path) -> Vec<PathBuf> {
    let workshop = steam
        .iter()
        .map(|folder| folder.join("workshop/content").join(APP));
    ["projects/myprojects", "projects/defaultprojects"]
        .map(|folder| program.join(folder))
        .into_iter()
        .chain(workshop)
        .collect()
}

/// `name` in `folder`, unless it would lead out of it.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    // Authors work on Windows.
    let name = name.replace('\\', "/");
    let mut parts = Path::new(&name).components().peekable();
    parts.peek()?;
    parts
        .all(|part| matches!(part, Component::Normal(_)))
        .then(|| folder.join(&name))
        .filter(|path| path.is_file())
}

/// The wallpaper in `folder`; `Err` for one that can't be shown.
fn read(folder: &Path, program: &Path) -> Option<Result<Wallpaper, ()>> {
    let id = folder.file_name()?.to_str().filter(|id| is_id(id))?;
    let text = std::fs::read_to_string(folder.join("project.json")).ok()?;
    let project = Project::deserialize_json(text.trim_start_matches('\u{feff}')).ok()?;
    let kind = match project.kind.to_ascii_lowercase().as_str() {
        "scene" => Kind::Scene,
        "video" => Kind::Video,
        _ => return Some(Err(())),
    };
    let file = match kind {
        // A scene of the Workshop is packed, and only its package is there, named after the scene:
        // `gifscene.pkg` for `gifscene.json`.
        Kind::Scene => inside(folder, &project.file).or_else(|| {
            let package = Path::new(&project.file).with_extension("pkg");
            inside(folder, package.to_str()?)
        }),
        Kind::Video => inside(folder, &project.file).filter(|file| is_video(file)),
    };
    let Some(file) = file else {
        return Some(Err(()));
    };
    let title = project.title.trim();
    Some(Ok(Wallpaper {
        id: id.into(),
        title: if title.is_empty() { id } else { title }.into(),
        kind,
        folder: folder.into(),
        file,
        preview: inside(folder, &project.preview),
        assets: program.join("assets"),
    }))
}

/// The wallpaper `id`, if it is there and can be shown.
pub fn find(home: &Path, id: &str) -> Option<Wallpaper> {
    if !is_id(id) {
        return None;
    }
    let steam = steam_folders(home);
    let program = program(&steam)?;
    shelves(&steam, &program)
        .iter()
        .find_map(|shelf| read(&shelf.join(id), &program)?.ok())
}

/// Everything the owner has by title, with what comes with Wallpaper Engine at the end.
pub fn library(home: &Path) -> Library {
    let steam = steam_folders(home);
    let Some(program) = program(&steam) else {
        return Library::default();
    };
    let shipped = program.join("projects/defaultprojects");
    let mut library = Library {
        installed: true,
        ..Library::default()
    };
    let folders = shelves(&steam, &program)
        .into_iter()
        .filter_map(|shelf| std::fs::read_dir(shelf).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()));
    for folder in folders {
        match read(&folder, &program) {
            // `find` takes the first of a name too.
            Some(Ok(new)) if !library.wallpapers.iter().any(|w| w.id == new.id) => {
                library.wallpapers.push(new);
            }
            Some(Err(())) => library.left_out += 1,
            _ => {}
        }
    }
    library.wallpapers.sort_by_cached_key(|w| {
        (
            w.folder.starts_with(&shipped),
            w.title.to_lowercase(),
            w.id.clone(),
        )
    });
    library
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(folder: &Path, files: &[(&str, &str)]) {
        std::fs::create_dir_all(folder).expect("a folder");
        for (name, text) in files {
            std::fs::write(folder.join(name), text).expect("a file");
        }
    }

    #[test]
    fn wallpapers_are_found_on_every_drive() {
        let root = std::env::temp_dir().join(format!("tess-engine-{}", std::process::id()));
        let home = root.join("home");
        let drive = root.join("games");
        let steam = home.join(".local/share/Steam/steamapps");
        let paths = format!(
            "\"libraryfolders\"\n{{\n\"0\"\n{{\n\t\"path\"\t\t\"{}\"\n\t\"label\"\t\t\"\"\n}}\n}}\n",
            drive.display()
        );
        put(&steam, &[("libraryfolders.vdf", &paths)]);
        assert_eq!(library(&home), Library::default());

        let program = drive.join("steamapps/common/wallpaper_engine");
        put(&program.join("assets"), &[]);
        put(
            &program.join("projects/defaultprojects/beach"),
            &[
                (
                    "project.json",
                    r#"{"title":"Beach","type":"scene","file":"scene.json","preview":"p.jpg",
                        "general":{"properties":{"x":{"value":[1,"a"]}}}}"#,
                ),
                ("scene.json", ""),
                ("p.jpg", ""),
            ],
        );
        let workshop = steam.join("workshop/content/431960");
        put(
            &workshop.join("101"),
            &[
                (
                    "project.json",
                    "\u{feff}{\"title\":\"a sea\",\"type\":\"Video\",\"file\":\"sea.mp4\",\"workshopid\":101}",
                ),
                ("sea.mp4", ""),
            ],
        );
        put(
            &workshop.join("102"),
            &[
                (
                    "project.json",
                    r#"{"type":"scene","file":"scene.json","preview":"../101/sea.mp4"}"#,
                ),
                ("scene.pkg", ""),
            ],
        );
        put(
            &workshop.join("103"),
            &[
                (
                    "project.json",
                    r#"{"title":"Clock","type":"web","file":"index.html"}"#,
                ),
                ("index.html", ""),
            ],
        );
        put(
            &workshop.join("104"),
            &[(
                "project.json",
                r#"{"title":"Out","type":"video","file":"../101/sea.mp4"}"#,
            )],
        );

        put(
            &workshop.join("105"),
            &[
                (
                    "project.json",
                    r#"{"title":"River","type":"scene","file":"gifscene.json"}"#,
                ),
                ("gifscene.pkg", ""),
            ],
        );

        let all = library(&home);
        assert!(all.installed);
        assert_eq!(all.left_out, 2);
        let titles: Vec<&str> = all.wallpapers.iter().map(|w| w.title.as_str()).collect();
        assert_eq!(titles, ["102", "a sea", "River", "Beach"]);
        assert!(all.wallpapers[0].file.ends_with("102/scene.pkg"));
        assert_eq!(all.wallpapers[0].preview, None);
        assert_eq!(all.wallpapers[1].kind, Kind::Video);
        assert!(all.wallpapers[3].preview.is_some());
        assert!(all.wallpapers[2].file.ends_with("105/gifscene.pkg"));
        assert_eq!(all.wallpapers[3].assets, program.join("assets"));
        assert_eq!(find(&home, "beach").as_ref(), Some(&all.wallpapers[3]));
        assert_eq!(find(&home, "103"), None);
        assert_eq!(find(&home, "../101"), None);
        std::fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn the_properties_of_a_scene_are_read_and_checked() {
        let root = std::env::temp_dir().join(format!("tess-properties-{}", std::process::id()));
        let folder = root.join("scene");
        put(
            &folder,
            &[(
                "project.json",
                r#"{"general":{"properties":{
                    "size":{"order":2,"type":"slider","text":"<b>Size</b> of it","min":0.5,"max":2,
                        "step":0.1,"fraction":true,"value":1},
                    "schemecolor":{"order":0,"type":"color","text":"ui_color","value":"1 0 0"},
                    "mode":{"order":1,"type":"combo","text":"Mode","value":"1",
                        "options":[{"label":"Big","value":"0"},{"label":"Small","value":"1"}]},
                    "rays":{"order":3,"type":"bool","text":"","value":true},
                    "-odd name":{"type":"bool","text":"Odd","value":true},
                    "about":{"type":"text","text":"By me"}}}}"#,
            )],
        );
        put(
            &root.join("locale"),
            &[("ui_en-us.json", r#"{"ui_color":"Scheme color"}"#)],
        );
        let scene = Wallpaper {
            id: "scene".into(),
            title: "Scene".into(),
            kind: Kind::Scene,
            file: folder.join("scene.json"),
            folder,
            preview: None,
            assets: root.join("assets"),
        };
        let all = scene.properties(&scene.words());
        let labels: Vec<&str> = all.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(labels, ["Scheme color", "Mode", "Size of it", "rays"]);
        assert_eq!(all[0].value, "1.0000 0.0000 0.0000");
        assert!(all[1].takes("0") && !all[1].takes("2"));
        assert!(all[2].takes("1.5") && !all[2].takes("9") && !all[2].takes("NaN"));
        let changes: Changes = [("size".into(), "2".into()), ("mode".into(), "7".into())].into();
        assert_eq!(all[2].now(Some(&changes)), "2");
        assert_eq!(all[1].now(Some(&changes)), "1");
        std::fs::remove_dir_all(&root).expect("clean");
    }
}
