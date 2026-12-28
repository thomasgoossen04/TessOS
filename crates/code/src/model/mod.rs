//! The models plugin: agents make 3D models with scripts that Blender runs in the background, and the
//! owner turns them around beside the agent.

mod blender;
mod png;
mod view;

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use g1::llm::JsonValue;
use g1::uic::tr;
use tess_code_executor::protocol::ModelTask;
use tess_preview::model::{CORNER, Camera, Drawn, Look, Scene, count, draw, scene, sizes, summary};

use crate::plugin::{Page, Plugin};
use blender::Job;
pub(crate) use view::ModelView;

/// Reads a model from a checkout or one revision of it.
pub(crate) fn revision(
    path: &Path,
    checkout: Option<&Path>,
    get: &dyn Fn(&Path) -> Result<Vec<u8>, String>,
) -> Result<Scene, String> {
    if scene::reads(path) {
        return scene::read_with(path, get);
    }
    if let Some(dir) = checkout {
        let file = dir.join(path);
        let info = std::fs::symlink_metadata(&file).map_err(|e| e.to_string())?;
        if !info.is_file()
            || info.len() > scene::LARGEST
            || !file.canonicalize().is_ok_and(|p| p.starts_with(dir))
        {
            return Err(tr!(
                "{path} is too large or can't be read.",
                path = path.display()
            ));
        }
        return blender::load(&file);
    }
    let folder = blender::Folder::new()?;
    let file = folder.0.join(format!("model.{}", scene::extension(path)));
    std::fs::write(&file, get(path)?).map_err(|e| e.to_string())?;
    blender::load(&file)
}

pub(crate) const PLUGIN: Plugin = Plugin {
    id: "models",
    name: "Models",
    about: "Agents make 3D models with Blender in the background, and you turn them around beside \
            them, click parts and say what to change.",
    hint: "3D models (blend, glb, gltf, obj, stl, ply, fbx) that the owner can turn around. You can make \
           them too: read the guide with model_guide (`tess-code model-guide`) before you make or \
           change one.",
    takes: |path| scene::reads(path) || ["blend", "fbx"].contains(&scene::extension(path).as_str()),
    check,
    open: |page, _| Box::new(view::ModelView::new(page)),
};

const GUIDE: &str = include_str!("guide.md");
/// How many earlier versions of a model are kept.
const VERSIONS: usize = 30;
/// How many parts are listed by name.
const LISTED: usize = 150;

/// Models change one at a time, so that two runs don't start from the same version.
static WORKING: Mutex<()> = Mutex::new(());

/// Who asks, and what it may use.
pub(crate) struct Desk {
    /// The folders that models can be in; the first is where new ones go.
    pub roots: Vec<PathBuf>,
    /// Where versions and pictures are kept until the agent closes.
    pub kept: PathBuf,
    /// Whether it gets pictures of its work.
    pub sees: bool,
}

/// What an agent hears, and the file to show to the owner.
#[derive(Debug, Default)]
pub(crate) struct Answer {
    pub text: String,
    pub show: Option<PathBuf>,
}

/// What tells that a file changed; none when it isn't there.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let info = std::fs::metadata(path).ok()?;
    Some((info.modified().ok()?, info.len()))
}

fn check(page: &Page) -> Result<String, String> {
    Ok(summary(&blender::load(&page.path)?))
}

impl Desk {
    /// Finds a model, or where a new one goes.
    fn find(&self, file: &str) -> Result<PathBuf, String> {
        if file.is_empty() {
            return Err("Say which file.".into());
        }
        let known = self.roots.iter().chain([&self.kept]);
        let there = known.map(|root| root.join(file)).find(|p| p.is_file());
        let first = self.roots.first().ok_or("There is no folder for it.")?;
        let path = there.unwrap_or_else(|| first.join(file));
        if path.components().any(|part| part == Component::ParentDir) {
            return Err("Name it without `..`.".into());
        }
        let is_inside = |path: &Path| {
            let mut roots = self.roots.iter().chain([&self.kept]);
            roots.any(|root| {
                root.canonicalize()
                    .is_ok_and(|root| path.starts_with(&root))
            })
        };
        // The nearest folder that is there says where links lead.
        let folder = path.ancestors().skip(1).find_map(|p| p.canonicalize().ok());
        if !folder.is_some_and(|folder| is_inside(&folder)) {
            return Err(format!("{file} isn't in a folder of this project."));
        }
        Ok(path.canonicalize().unwrap_or(path))
    }

    /// Where the versions of a model are.
    fn versions(&self, model: &Path) -> Result<Versions, String> {
        let mut hasher = DefaultHasher::new();
        model.hash(&mut hasher);
        let name = model.file_stem().unwrap_or_default().to_string_lossy();
        let folder = self
            .kept
            .join("models")
            .join(format!("{name}-{:08x}", hasher.finish() as u32));
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("can't make {}: {e}", folder.display()))?;
        Ok(Versions { folder })
    }

    pub(crate) fn answer(
        &self,
        file: &str,
        task: &ModelTask,
        chosen: &str,
    ) -> Result<Answer, String> {
        if *task == ModelTask::Guide {
            let mut text = GUIDE.to_owned();
            if !blender::is_installed() {
                text += "\nBlender isn't installed here, and models can't be made without it. Tell the owner.\n";
            }
            if !self.sees {
                text += "\nThe owner turned pictures off in this project: a run gives none and `model_look` \
                         doesn't work. Never say how a model looks as if you had seen it.\n";
            }
            return Ok(Answer { text, show: None });
        }
        let path = self.find(file)?;
        let is_new = !path.is_file();
        if is_new && !matches!(task, ModelTask::Run { .. }) {
            return Err(format!("There is no file {file}."));
        }
        let _one = WORKING.lock().unwrap_or_else(PoisonError::into_inner);
        let text = match task {
            ModelTask::Guide => String::new(),
            ModelTask::Run { script } => {
                let text = self.run(&path, script)?;
                return Ok(Answer {
                    text,
                    show: Some(path),
                });
            }
            ModelTask::Undo => {
                self.versions(&path)?.undo(&path)?;
                return Ok(Answer {
                    text: "The model is as it was before your last run.".into(),
                    show: Some(path),
                });
            }
            ModelTask::Info => info(&path, chosen)?,
            ModelTask::Look { part, from } => {
                if !self.sees {
                    return Err("The owner turned pictures of models off in this project.".into());
                }
                let scene = blender::load(&path)?;
                let drawn = pose(&scene, part, from)?;
                let picture = self.versions(&path)?.folder.join("look.png");
                save(&drawn, &picture)?;
                format!("The picture is {}.", picture.display())
            }
            ModelTask::Export { to } => self.export(&path, to)?,
        };
        Ok(Answer { text, show: None })
    }

    fn run(&self, path: &Path, script: &str) -> Result<String, String> {
        if scene::extension(path) != "blend" {
            return Err(
                "Scripts change .blend files only. To go on with another one, start a .blend and \
                        import it there, such as with bpy.ops.import_scene.gltf(filepath=...)."
                    .into(),
            );
        }
        let folder = path.parent().ok_or("It has no folder.")?;
        std::fs::create_dir_all(folder).map_err(|e| format!("can't make its folder: {e}"))?;
        let versions = self.versions(path)?;
        let was = stamp(path);
        // Beside the model, so that what it refers to by a relative path stays right.
        let made = folder.join(format!(".{}.blend", crate::kind::token()));
        let shown = versions.folder.join("shown.glb");
        drop(std::fs::remove_file(&shown));
        let job = Job {
            model: Some(path),
            script: Some(script),
            describe: true,
            save: Some(&made),
            show: Some(&shown),
            ..Job::default()
        };
        let done = blender::run(&job).and_then(|report| {
            if !made.is_file() {
                return Err("Blender saved nothing.".into());
            }
            if stamp(path) != was {
                return Err(
                    "The owner saved the model while your script ran, so nothing was changed. \
                            Run it again on what is there now."
                        .into(),
                );
            }
            versions.keep(path, &report.before)?;
            std::fs::rename(&made, path).map_err(|e| format!("can't save it: {e}"))?;
            Ok(report)
        });
        drop(std::fs::remove_file(&made));
        let report = done.map_err(|e| format!("The model is as it was. {e}"))?;

        let mut text = String::new();
        if let Some(last) = versions.last() {
            let by_hand = differences(&last, &report.before);
            if !by_hand.is_empty() {
                text += &format!(
                    "The owner changed by hand since your last run, so keep it:\n{by_hand}\n"
                );
            }
        }
        versions.note(&report.model, path)?;
        let scene = scene::read(&shown);
        text += &match &scene {
            Ok(scene) => format!("Saved and shown to the owner: {}\n", summary(scene)),
            Err(error) => format!("Saved, but there is nothing to show: {error}\n"),
        };
        let changed = differences(&report.before, &report.model);
        text += if changed.is_empty() {
            "No part changed.\n"
        } else {
            &changed
        };
        if !report.problems.is_empty() {
            text += "Problems:\n";
            for problem in report.problems.iter().take(30) {
                text += &format!("- {problem}\n");
            }
            if report.problems.len() > 30 {
                text += &format!("- and {} more\n", report.problems.len() - 30);
            }
        }
        if !report.output.trim().is_empty() {
            text += &format!("It printed:\n{}\n", report.output.trim_end());
        }
        if let (true, Ok(scene)) = (self.sees, &scene) {
            let picture = versions.folder.join("views.png");
            save(&sheet(scene), &picture)?;
            text += &format!(
                "Look at it before you go on: {} shows it from a corner, the front, its left and the \
                 other corner behind.\n",
                picture.display()
            );
        }
        Ok(text)
    }

    fn export(&self, path: &Path, to: &str) -> Result<String, String> {
        let target = self.find(to)?;
        let kind = scene::extension(&target);
        if !["glb", "gltf", "fbx", "obj", "stl"].contains(&kind.as_str()) {
            return Err("Export to a .glb, .gltf, .fbx, .obj or .stl file.".into());
        }
        if target == path {
            return Err("That is the model itself.".into());
        }
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("can't make its folder: {e}"))?;
        }
        blender::run(&Job {
            model: Some(path),
            export: Some(&target),
            ..Job::default()
        })?;
        let size = std::fs::metadata(&target).map_err(|_| "Blender wrote no file.")?;
        let lost = match kind.as_str() {
            "stl" => " STL has no materials and no separate parts.",
            _ => "",
        };
        Ok(format!(
            "Wrote {} ({} KB).{lost}",
            target.display(),
            size.len().div_ceil(1024)
        ))
    }
}

/// The versions of one model: `N.blend` is what it was before a run, with its parts in `N.json`, and
/// `last.json` has the parts after the last run.
struct Versions {
    folder: PathBuf,
}

impl Versions {
    fn numbers(&self) -> Vec<u32> {
        let files = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten();
        let mut numbers: Vec<u32> = files
            .filter_map(|file| {
                let name = file.file_name().into_string().ok()?;
                name.strip_suffix(".blend")?.parse().ok()
            })
            .collect();
        numbers.sort_unstable();
        numbers
    }

    /// Keeps the model as it is before a run changes it.
    fn keep(&self, model: &Path, parts: &JsonValue) -> Result<(), String> {
        if !model.is_file() {
            return Ok(());
        }
        let failed = |e| format!("can't keep the version before it: {e}");
        let numbers = self.numbers();
        let next = numbers.last().map_or(1, |last| last + 1);
        std::fs::copy(model, self.folder.join(format!("{next}.blend"))).map_err(failed)?;
        std::fs::write(self.folder.join(format!("{next}.json")), parts.to_string())
            .map_err(failed)?;
        for old in numbers.iter().rev().skip(VERSIONS - 1) {
            self.forget(*old);
        }
        Ok(())
    }

    fn forget(&self, number: u32) {
        for kind in ["blend", "json"] {
            drop(std::fs::remove_file(
                self.folder.join(format!("{number}.{kind}")),
            ));
        }
    }

    /// Notes what the model is after a run, to tell what the owner changes from then on.
    fn note(&self, parts: &JsonValue, model: &Path) -> Result<(), String> {
        let note = JsonValue::object([
            ("model", parts.clone()),
            ("stamp", format!("{:?}", stamp(model)).into()),
        ]);
        std::fs::write(self.folder.join("last.json"), note.to_string())
            .map_err(|e| format!("can't note the version: {e}"))
    }

    fn noted(&self) -> Option<JsonValue> {
        JsonValue::parse(&std::fs::read_to_string(self.folder.join("last.json")).ok()?).ok()
    }

    fn last(&self) -> Option<JsonValue> {
        self.noted()?.get("model").cloned()
    }

    fn undo(&self, model: &Path) -> Result<(), String> {
        let numbers = self.numbers();
        let last = *numbers
            .last()
            .ok_or("There is no version from before a run of yours in this session.")?;
        let now = format!("{:?}", stamp(model));
        let noted = self.noted();
        let noted = noted.as_ref().and_then(|n| n.get("stamp")?.as_str());
        if noted != Some(&now) {
            return Err(
                "The model was changed since your last run, and undoing would lose that. Change \
                        back what you did with a script, or ask the owner."
                    .into(),
            );
        }
        let version = |kind: &str| self.folder.join(format!("{last}.{kind}"));
        let parts = std::fs::read_to_string(version("json")).unwrap_or_default();
        let bytes = std::fs::read(version("blend")).map_err(|e| format!("can't read it: {e}"))?;
        g1::fs::write_atomic(model, &bytes).map_err(|e| format!("can't write it: {e}"))?;
        self.note(&JsonValue::parse(&parts).unwrap_or_default(), model)?;
        self.forget(last);
        Ok(())
    }
}

/// The members of an object under `key`.
fn members<'a>(value: &'a JsonValue, key: &str) -> &'a [(String, JsonValue)] {
    match value.get(key) {
        Some(JsonValue::Object(members)) => members,
        _ => &[],
    }
}

fn names(names: &[&str]) -> String {
    let shown = names
        .iter()
        .take(40)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    match names.len().saturating_sub(40) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// What is different between two descriptions of `run.py`, a line for each kind of change.
fn differences(before: &JsonValue, after: &JsonValue) -> String {
    let mut text = String::new();
    for (key, what) in [("parts", "parts"), ("materials", "materials")] {
        let (old, new) = (members(before, key), members(after, key));
        let find =
            |list: &'_ [(String, JsonValue)], name: &str| list.iter().position(|(n, _)| n == name);
        let only = |a: &[(String, JsonValue)], b: &[(String, JsonValue)]| -> Vec<String> {
            let alone = a.iter().filter(|(name, _)| find(b, name).is_none());
            alone.map(|(name, _)| name.clone()).collect()
        };
        for (verb, list) in [("Added", only(new, old)), ("Removed", only(old, new))] {
            if !list.is_empty() {
                let list: Vec<&str> = list.iter().map(String::as_str).collect();
                writeln!(text, "- {verb} {what}: {}", names(&list)).ok();
            }
        }
        let mut changed = Vec::new();
        for (name, now) in new {
            let Some(was) = find(old, name).map(|at| &old[at].1) else {
                continue;
            };
            let aspects: Vec<&str> = [
                ("shape", "shape"),
                ("place", "place"),
                ("parent", "parent"),
                ("materials", "material"),
                ("hidden", "visibility"),
                ("color", "color"),
                ("metallic", "metal"),
                ("roughness", "roughness"),
                ("alpha", "transparency"),
                ("glow", "glow"),
            ]
            .into_iter()
            .filter(|(key, _)| was.get(key) != now.get(key))
            .map(|(_, word)| word)
            .collect();
            if !aspects.is_empty() {
                changed.push(format!("{name} ({})", aspects.join(", ")));
            }
        }
        if !changed.is_empty() {
            let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
            writeln!(text, "- Changed {what}: {}", names(&changed)).ok();
        }
    }
    text
}

fn info(path: &Path, chosen: &str) -> Result<String, String> {
    let mut text = String::new();
    let chosen = if chosen.is_empty() {
        "The owner has no part chosen.\n".to_owned()
    } else {
        format!("The owner has {chosen} chosen.\n")
    };
    if scene::reads(path) {
        let scene = blender::load(path)?;
        text += &format!("{}\n{chosen}Parts:\n", summary(&scene));
        for part in scene.parts.iter().take(LISTED) {
            let material = &scene.materials[part.material as usize].name;
            let about = count(part.triangles, "triangle");
            let size = sizes(part.low, part.high);
            writeln!(text, "- {}: {size}, {about}, {material}", part.name).ok();
        }
        return Ok(text);
    }
    let report = blender::run(&Job {
        model: Some(path),
        describe: true,
        ..Job::default()
    })?;
    let parts = members(&report.model, "parts");
    text += &format!(
        "{}.\n{chosen}Parts, as x, y, z with z up:\n",
        count(parts.len(), "part")
    );
    for (name, about) in parts.iter().take(LISTED) {
        let three = |key: &str| {
            let list = about.get(key).map(JsonValue::items).unwrap_or_default();
            let list: Vec<String> = list
                .iter()
                .map(|v| format!("{:.3}", v.as_f64().unwrap_or(0.0)))
                .collect();
            list.join(" ")
        };
        write!(text, "- {name}").ok();
        if let Some(parent) = about.get("parent").and_then(JsonValue::as_str)
            && !parent.is_empty()
        {
            write!(text, " under {parent}").ok();
        }
        if about.get("low").is_some() {
            let triangles = about.get("triangles").and_then(JsonValue::as_u64);
            let triangles = count(triangles.unwrap_or(0) as usize, "triangle");
            write!(
                text,
                ": from {} to {}, {triangles}",
                three("low"),
                three("high")
            )
            .ok();
        }
        for material in about
            .get("materials")
            .map(JsonValue::items)
            .unwrap_or_default()
        {
            write!(text, ", {}", material.as_str().unwrap_or("")).ok();
        }
        if about.get("hidden").and_then(JsonValue::as_bool) == Some(true) {
            text += ", hidden";
        }
        text += "\n";
    }
    if parts.len() > LISTED {
        writeln!(text, "- and {} more", parts.len() - LISTED).ok();
    }
    text += "Materials:\n";
    for (name, about) in members(&report.model, "materials") {
        let value = |key: &str| about.get(key).and_then(JsonValue::as_f64);
        let color = about.get("color").map(JsonValue::items).unwrap_or_default();
        let color: Vec<f32> = color
            .iter()
            .filter_map(|v| Some(v.as_f64()? as f32))
            .collect();
        write!(text, "- {name}: {}", hex(&color)).ok();
        for key in ["metallic", "roughness", "alpha", "glow"] {
            if let Some(value) = value(key) {
                write!(text, ", {key} {value:.2}").ok();
            }
        }
        text += "\n";
    }
    for problem in report.problems.iter().take(30) {
        writeln!(text, "Problem: {problem}").ok();
    }
    Ok(text)
}

/// A linear color as `shapes.color` takes it.
fn hex(color: &[f32]) -> String {
    let byte = |v: &f32| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        format!("{:02x}", (v * 255.0).round() as u8)
    };
    format!("#{}", color.iter().map(byte).collect::<String>())
}

fn save(drawn: &Drawn, path: &Path) -> Result<(), String> {
    let png = png::encode(drawn.width, drawn.height, &drawn.pixels);
    std::fs::write(path, png).map_err(|e| format!("can't save the picture: {e}"))
}

/// Puts pictures of the same size next to each other, `across` in a row.
fn beside(pictures: &[Drawn], across: usize) -> Drawn {
    let (width, height) = (pictures[0].width, pictures[0].height);
    let rows = pictures.len().div_ceil(across);
    let mut out = Drawn {
        width: width * across,
        height: height * rows,
        ..Drawn::default()
    };
    for row in pictures.chunks(across) {
        for y in 0..height {
            for picture in row {
                out.pixels
                    .extend(&picture.pixels[y * width * 4..(y + 1) * width * 4]);
            }
        }
    }
    out.pixels.resize(out.width * out.height * 4, 255);
    out
}

/// The model from four sides.
fn sheet(scene: &Scene) -> Drawn {
    use std::f32::consts::{FRAC_PI_2, PI};
    let from = [CORNER, (0.0, 0.0), (FRAC_PI_2, 0.0), (CORNER.0 + PI, 0.35)];
    let pictures = from.map(|(yaw, pitch)| {
        let (width, height) = (560, 480);
        let aspect = width as f32 / height as f32;
        let look = Look {
            camera: Camera::fit(yaw, pitch, scene.low, scene.high, aspect),
            width,
            height,
            samples: 2,
            hidden: &[],
            chosen: None,
        };
        draw(scene, &look)
    });
    beside(&pictures, 2)
}

/// The model from one side, or a part among the others and next to that by itself.
fn pose(scene: &Scene, part: &str, from: &str) -> Result<Drawn, String> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (yaw, pitch) = match from {
        "" | "corner" => CORNER,
        "front" => (0.0, 0.0),
        "back" => (PI, 0.0),
        "left" => (FRAC_PI_2, 0.0),
        "right" => (-FRAC_PI_2, 0.0),
        "top" => (0.0, 1.55),
        "bottom" => (0.0, -1.55),
        _ => return Err("Look from front, back, left, right, top, bottom or corner.".into()),
    };
    let look = |low, high, width, hidden: &[bool], chosen| {
        let height = 800;
        let look = Look {
            camera: Camera::fit(yaw, pitch, low, high, width as f32 / height as f32),
            width,
            height,
            samples: 2,
            hidden,
            chosen,
        };
        draw(scene, &look)
    };
    if part.is_empty() {
        return Ok(look(scene.low, scene.high, 1000, &[], None));
    }
    let at = scene.parts.iter().position(|p| p.name == part);
    let at =
        at.ok_or_else(|| format!("There is no part {part} that shows. model_info lists them."))?;
    let of = &scene.parts[at];
    let others: Vec<bool> = (0..scene.parts.len()).map(|i| i != at).collect();
    // Some of what is around it.
    let room = scene::times(scene::sub(of.high, of.low), 0.3);
    let (low, high) = (scene::sub(of.low, room), scene::add(of.high, room));
    Ok(beside(
        &[
            look(low, high, 700, &[], Some(at as u32)),
            look(of.low, of.high, 700, &others, None),
        ],
        2,
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::git::tests::Scratch;

    /// Two boxes as an OBJ file, a metal one on the ground and a clear one on top.
    pub(crate) const BOXES: &str = "mtllib boxes.mtl
v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv -1 2 -1\nv 1 2 -1\nv 1 2 1\nv -1 2 1
v -1 3 -1\nv 1 3 -1\nv 1 3 1\nv -1 3 1
o Foot\nusemtl Steel
f 1 2 3 4\nf 8 7 6 5\nf 4 3 7 8\nf 2 1 5 6\nf 3 2 6 7\nf 1 4 8 5
o Lid\nusemtl Glass
f 5 6 7 8\nf 12 11 10 9\nf 8 7 11 12\nf 6 5 9 10\nf 7 6 10 11\nf 5 8 12 9
o Nothing
";
    pub(crate) const BOXES_MTL: &str = "newmtl Steel\nKd 0.5 0.5 0.6\nPm 1.0\nPr 0.25
newmtl Glass\nKd 0.6 0.8 0.9\nd 0.3
";

    pub(crate) fn boxes(scratch: &Scratch) -> std::path::PathBuf {
        let path = scratch.0.join("boxes.obj");
        std::fs::write(&path, BOXES).expect("write");
        std::fs::write(scratch.0.join("boxes.mtl"), BOXES_MTL).expect("write");
        path
    }

    fn desk(scratch: &Scratch) -> Desk {
        let (project, kept) = (scratch.0.join("project"), scratch.0.join("pages"));
        for folder in [&project, &kept] {
            std::fs::create_dir_all(folder).expect("folder");
        }
        Desk {
            roots: vec![project],
            kept,
            sees: true,
        }
    }

    #[test]
    fn models_stay_in_the_project() {
        let scratch = Scratch::new("model-places");
        let desk = desk(&scratch);
        let new = desk.find("models/a.blend").expect("a place");
        assert_eq!(new, desk.roots[0].join("models/a.blend"));
        assert!(desk.find("../a.blend").is_err());
        assert!(desk.find("/etc/a.blend").is_err());
        std::os::unix::fs::symlink("/etc", desk.roots[0].join("link")).expect("link");
        assert!(desk.find("link/a.blend").is_err());
        assert!(desk.find("").is_err());
    }

    #[test]
    fn differences_are_named() {
        let json = |text: &str| JsonValue::parse(text).expect("json");
        let before = json(
            r#"{"parts":{"A":{"shape":"1","place":[0]},"B":{"shape":"1"},"C":{"shape":"1"}},"materials":{"M":{"color":[1]}}}"#,
        );
        let after = json(
            r#"{"parts":{"A":{"shape":"2","place":[1]},"C":{"shape":"1"},"D":{"shape":"1"}},"materials":{"M":{"color":[0]}}}"#,
        );
        assert_eq!(
            differences(&before, &after),
            "- Added parts: D\n- Removed parts: B\n- Changed parts: A (shape, place)\n- Changed materials: M (color)\n"
        );
        assert!(differences(&after, &after).is_empty());
    }

    #[test]
    fn a_version_comes_back_unless_the_owner_changed_the_model() {
        let scratch = Scratch::new("model-versions");
        let desk = desk(&scratch);
        let model = desk.roots[0].join("a.blend");
        let versions = desk.versions(&model).expect("versions");
        let parts = |name: &str| JsonValue::object([("parts", JsonValue::from(name))]);
        versions
            .keep(&model, &parts("none"))
            .expect("nothing to keep");
        assert!(versions.undo(&model).is_err());
        std::fs::write(&model, "one").expect("write");
        versions.note(&parts("one"), &model).expect("note");
        versions.keep(&model, &parts("one")).expect("keep");
        std::fs::write(&model, "two!").expect("write");
        assert!(versions.undo(&model).is_err(), "nobody noted this change");
        versions.note(&parts("two"), &model).expect("note");
        versions.undo(&model).expect("undo");
        assert_eq!(std::fs::read(&model).expect("model"), b"one");
        assert_eq!(versions.last(), Some(parts("one")));
        assert!(versions.undo(&model).is_err(), "that was the only one");
        for _ in 0..VERSIONS + 5 {
            versions.keep(&model, &parts("one")).expect("keep");
        }
        assert_eq!(versions.numbers().len(), VERSIONS);
    }

    #[test]
    fn a_picture_shows_a_model_or_a_part() {
        let scratch = Scratch::new("model-look");
        let mut desk = desk(&scratch);
        desk.roots = vec![scratch.0.clone()];
        boxes(&scratch);
        let look = |desk: &Desk, part: &str, from: &str| {
            let task = ModelTask::Look {
                part: part.into(),
                from: from.into(),
            };
            desk.answer("boxes.obj", &task, "")
        };
        assert!(look(&desk, "Lid", "top").is_ok() && look(&desk, "", "").is_ok());
        assert!(look(&desk, "Leg", "").is_err() && look(&desk, "", "above").is_err());
        desk.sees = false;
        assert!(look(&desk, "", "").is_err());
        let info = desk
            .answer("boxes.obj", &ModelTask::Info, "Lid")
            .expect("info");
        assert!(
            info.text.contains("Lid chosen")
                && info.text.contains("- Foot: 2.00 m × 2.00 m × 2.00 m")
        );
        let run = ModelTask::Run {
            script: String::new(),
        };
        assert!(
            desk.answer("boxes.obj", &run, "").is_err(),
            "it isn't a .blend"
        );
    }

    /// Does nothing where Blender isn't installed.
    #[test]
    fn a_model_is_made_changed_and_exported() {
        if !blender::is_installed() {
            return;
        }
        let scratch = Scratch::new("model-make");
        let desk = desk(&scratch);
        let ask = |task: &ModelTask| desk.answer("lamp/lamp.blend", task, "");
        let run = |script: &str| {
            ask(&ModelTask::Run {
                script: script.into(),
            })
        };
        let first = run(
            "iron = shapes.material('Iron', '#445566', metallic=1, roughness=0.4)
base = shapes.lathe('Base', [(0.1, 0), (0.12, 0.02), (0.05, 0.06)], material=iron)
shapes.tube('Pole', [(0, 0, 0.05), (0, 0, 0.3), (0.1, 0, 0.35)], 0.01, material=iron, parent=base)
shapes.plate('Sign', [(0, 0), (0.1, 0), (0.05, 0.1)], 0.01, location=(0, 0, 0.6), material=iron)
print('hello')",
        );
        let first = first.expect("a model");
        let model = first.show.expect("a page");
        for part in [
            "3 parts",
            "Added parts: Base, Pole, Sign",
            "hello",
            "Sign touches nothing",
            "views.png",
        ] {
            assert!(first.text.contains(part), "{part}: {}", first.text);
        }
        let scene = revision(Path::new("saved.blend"), None, &|_| {
            std::fs::read(&model).map_err(|e| e.to_string())
        })
        .expect("a scene");
        assert_eq!(
            (scene.materials[0].metallic, scene.materials[0].roughness),
            (1.0, 0.4)
        );
        assert!(
            (scene.high[1] - 0.7).abs() < 0.01,
            "up is up: {:?}",
            scene.high
        );

        let before = std::fs::read(&model).expect("model");
        let error =
            run("shapes.remove('Sign')\nshapes.box('Base', (1, 1, 1))").expect_err("a name twice");
        assert!(
            error.contains("line 2 of script") && error.contains("Base already"),
            "{error}"
        );
        assert_eq!(std::fs::read(&model).expect("model"), before);
        let folder = std::fs::read_dir(model.parent().expect("folder")).expect("folder");
        assert_eq!(folder.count(), 1, "nothing is left beside it");

        let second = run("shapes.part('Sign').location.z = 0.34").expect("a change");
        assert!(
            second.text.contains("Changed parts: Sign (place)"),
            "{}",
            second.text
        );
        assert!(
            !second.text.contains("Problems") && !second.text.contains("by hand"),
            "{}",
            second.text
        );
        let export = ModelTask::Export {
            to: "out/lamp.fbx".into(),
        };
        ask(&export).expect("an export");
        let exported = desk.roots[0].join("out/lamp.fbx");
        assert_eq!(blender::load(&exported).expect("fbx").parts.len(), 3);
        ask(&ModelTask::Undo).expect("undo");
        let info = ask(&ModelTask::Info).expect("info").text;
        assert!(
            info.contains("Pole under Base") && info.contains("- Iron: #445566"),
            "{info}"
        );

        // As the owner would in Blender.
        let script = "shapes.remove('Pole')";
        let job = Job {
            model: Some(&model),
            script: Some(script),
            save: Some(&scratch.0.join("by-hand.blend")),
            ..Job::default()
        };
        blender::run(&job).expect("a change");
        std::fs::rename(scratch.0.join("by-hand.blend"), &model).expect("move");
        assert!(ask(&ModelTask::Undo).is_err());
        let third = run("pass").expect("a run").text;
        assert!(
            third.contains("by hand") && third.contains("Removed parts: Pole"),
            "{third}"
        );
    }
}
