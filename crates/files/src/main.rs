//! `tess-files`, the TessOS file browser. The same program is the file picker other apps open, and
//! runs the search by meaning in the background. See `docs/files/index.md`.

mod archive;
mod clipboard;
mod drives;
mod engine;
mod entry;
mod index;
mod ops;
mod pick;
mod places;
mod portal;
mod search;
mod settings;
mod shares;
mod sys;
mod thumbs;
mod trash;
mod view;
mod work;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use g1::cli::Args;
use g1::ipc::Message;
use g1::ui::{Anchor, AppOptions, KeyboardInteractivity, LinuxOptions, WindowOptions};
use g1::uic::tr;

use tess_files::{apps, paths};
use view::{Files, PICKER_TITLE};

/// Browse, copy, find and open files.
#[derive(Args)]
struct Cli {
    /// Open the folder the files are in, with them selected.
    select: bool,
    /// Show the files of ~/Desktop as icons on the desktop, as the program does under the name
    /// tess-desktop.
    desktop: bool,
    /// Pick files for another program: the request on stdin, the answer on stdout.
    picker: bool,
    /// Serve the file picker of the desktop portal.
    portal: bool,
    /// Serve "Show in folder" of other programs.
    manager: bool,
    /// Serve the search by meaning.
    index: bool,
    /// The folder to open, or the files to select.
    #[arg(positional)]
    paths: Vec<PathBuf>,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    if cli.portal {
        return portal::serve_pickers().map_err(|e| e.to_string());
    }
    if cli.manager {
        return portal::serve_manager().map_err(|e| e.to_string());
    }
    if cli.index {
        return index::serve();
    }
    if cli.desktop || std::env::args_os().next().is_some_and(is_desktop) {
        return desktop();
    }
    if cli.picker {
        return pick_files();
    }
    tess_ui::i18n::init();
    let (start, select) = start(&cli.paths, cli.select);
    let mut app = Files::new(&start, select, None);
    g1::ui::run(&mut app, options(tr!("Files"), (1080, 700))).map_err(|e| e.to_string())
}

fn is_desktop(program: std::ffi::OsString) -> bool {
    Path::new(&program).file_name() == Some("tess-desktop".as_ref())
}

/// Shows the icons on the desktop, over the whole monitor and under the windows.
fn desktop() -> Result<(), String> {
    tess_ui::i18n::init();
    if !tess_ui::has_vulkan() {
        // They would hide the wallpaper. Waiting keeps the shell from starting them again.
        if std::env::var_os(tess_shell::SHELL).is_some() {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        }
        return Err("The icons on the desktop need a graphics card with Vulkan.".into());
    }
    let folder = places::desktop();
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("can't make {}: {e}", folder.display()))?;
    let mut app = Files::desktop(&folder);
    tess_shell::run_with(&mut app, "tess-desktop", (0, 0), |window| {
        window.transparent = true;
        if let Some(layer) = &mut window.linux.layer {
            layer.anchor = Anchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            };
            layer.keyboard = KeyboardInteractivity::OnDemand;
        }
    })
}

fn options(title: impl Into<String>, size: (u32, u32)) -> AppOptions {
    AppOptions {
        window: WindowOptions {
            title: title.into(),
            size,
            min_size: Some((420, 320)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-files".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The folder to open and the files to select in it.
fn start(given: &[PathBuf], select: bool) -> (PathBuf, Vec<PathBuf>) {
    let here = std::env::current_dir().unwrap_or_else(|_| paths::home());
    let given: Vec<PathBuf> = given
        .iter()
        .map(|p| {
            let text = p.to_string_lossy();
            let path = paths::from_uri(&text).unwrap_or_else(|| p.clone());
            paths::clean(&here.join(path))
        })
        .collect();
    let Some(first) = given.first() else {
        return (paths::home(), Vec::new());
    };
    if (first.is_dir() || archive::browsable(first) && first.is_file()) && !select {
        return (first.clone(), Vec::new());
    }
    let folder = first.parent().unwrap_or(Path::new("/"));
    (folder.to_owned(), given.clone())
}

/// Runs the window as a picker for the program that started it.
fn pick_files() -> Result<(), String> {
    tess_ui::i18n::init();
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let request = pick::Request::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let folder = Path::new(&request.folder);
    let start = if folder.is_dir() {
        folder.to_owned()
    } else {
        paths::home()
    };
    let mut app = Files::new(&start, Vec::new(), Some(request));
    g1::ui::run(&mut app, options(PICKER_TITLE, (900, 600))).map_err(|e| e.to_string())?;
    std::io::stdout()
        .write_all(&app.answer.to_bytes())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opens_its_folder() {
        let files = [PathBuf::from("/usr/bin/env")];
        assert_eq!(start(&files, false), ("/usr/bin".into(), files.to_vec()));
        let folder = [PathBuf::from("file:///usr/bin")];
        assert_eq!(start(&folder, false), ("/usr/bin".into(), Vec::new()));
        assert_eq!(start(&folder, true).0, Path::new("/usr"));
    }
}
