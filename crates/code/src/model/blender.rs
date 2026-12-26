//! Runs Blender without a window for one job at a time, with `run.py`.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use g1::llm::JsonValue;
use g1::proc::{Options, capture};

use crate::kind::token;
use tess_preview::model::{Scene, scene};

const RUN: &str = include_str!("run.py");
const SHAPES: &str = include_str!("shapes.py");
/// A script that takes longer is stopped.
const PATIENCE: Duration = Duration::from_secs(300);

/// A folder that is gone when this is.
pub(crate) struct Folder(pub PathBuf);

impl Folder {
    pub(crate) fn new() -> Result<Folder, String> {
        let path = std::env::temp_dir().join(format!("tess-code-model-{}", token()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| format!("can't make {}: {e}", path.display()))?;
        Ok(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// What Blender should do with a model, in this order.
#[derive(Debug, Default)]
pub(crate) struct Job<'a> {
    /// The file to open; an empty scene when it isn't there.
    pub model: Option<&'a Path>,
    pub script: Option<&'a str>,
    /// Say what it is made of.
    pub describe: bool,
    pub save: Option<&'a Path>,
    /// Exports for the page leave out animations.
    pub show: Option<&'a Path>,
    pub export: Option<&'a Path>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Report {
    /// What the script printed.
    pub output: String,
    /// What the model was before the script and is after it.
    pub before: JsonValue,
    pub model: JsonValue,
    pub problems: Vec<String>,
}

pub(crate) fn is_installed() -> bool {
    crate::kind::find("blender").is_some()
}

pub(crate) fn run(job: &Job) -> Result<Report, String> {
    let program = crate::kind::find("blender").ok_or(
        "Blender isn't installed. The owner has to install it first, on Arch with `sudo pacman -S blender`.",
    )?;
    let folder = Folder::new()?;
    let place = |name: &str| folder.0.join(name);
    let path = |path: Option<&Path>| {
        path.map_or(JsonValue::Null, |path| {
            path.to_string_lossy().into_owned().into()
        })
    };
    let about = JsonValue::object([
        ("model", path(job.model)),
        (
            "script",
            job.script.map_or(JsonValue::Null, JsonValue::from),
        ),
        ("shapes", SHAPES.into()),
        ("describe", job.describe.into()),
        ("save", path(job.save)),
        ("export", path(job.show.or(job.export))),
        ("still", job.show.is_some().into()),
        ("report", path(Some(&place("report.json")))),
    ]);
    let write = |name: &str, text: &str| {
        std::fs::write(place(name), text).map_err(|e| format!("can't write {name}: {e}"))
    };
    write("run.py", RUN)?;
    write("job.json", &about.to_string())?;

    let mut command = Command::new(program);
    // The owner's add-ons and scripts inside a file stay out of it.
    command
        .args(["--background", "--factory-startup", "--disable-autoexec"])
        .args(["-noaudio", "--python"])
        .arg(place("run.py"))
        .arg("--")
        .arg(place("job.json"));
    let options = Options {
        timeout: Some(PATIENCE),
        ..Options::default()
    };
    let ended = capture(command, options).map_err(|e| format!("Blender didn't finish: {e}"))?;
    let Ok(report) = std::fs::read_to_string(place("report.json")) else {
        let said = String::from_utf8_lossy(&ended.stderr).into_owned();
        let last: Vec<&str> = said.lines().rev().take(5).collect();
        let last: Vec<&str> = last.into_iter().rev().collect();
        return Err(format!("Blender ended early. {}", last.join("\n")));
    };
    let report = JsonValue::parse(&report).map_err(|e| format!("Blender's report: {e}"))?;
    let text = |key: &str| {
        let text = report.get(key).and_then(JsonValue::as_str);
        text.unwrap_or_default().to_owned()
    };
    let (output, error) = (text("output"), text("error"));
    if !error.is_empty() {
        return Err(if output.trim().is_empty() {
            error
        } else {
            format!("{error}\n\nIt printed before that:\n{}", output.trim_end())
        });
    }
    let value = |key: &str| report.get(key).cloned().unwrap_or_default();
    let problems = value("problems");
    Ok(Report {
        output,
        before: value("before"),
        model: value("model"),
        problems: problems
            .items()
            .iter()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
    })
}

/// Reads a model of any kind that can be shown, some of them through Blender.
pub(crate) fn load(path: &Path) -> Result<Scene, String> {
    if scene::reads(path) {
        return scene::read(path);
    }
    if !path.is_file() {
        return Err(format!("There is no file {}.", path.display()));
    }
    let folder = Folder::new()?;
    let shown = folder.0.join("shown.glb");
    run(&Job {
        model: Some(path),
        show: Some(&shown),
        ..Job::default()
    })?;
    scene::read(&shown)
}
