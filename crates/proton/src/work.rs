//! What the window does on a thread: installing, choosing the program, running and changing Proton.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use g1::uic::tr;

use crate::apps::{App, Library};
use crate::find::{self, Found};
use crate::icon;
use crate::run::{self, NEWEST, Task};

/// A program that fails sooner than this never worked. Later, its exit code says nothing: many
/// programs end with an error when they are closed.
const TOO_SOON: Duration = Duration::from_secs(15);

/// The app that runs the program at `exe` already.
pub(crate) fn known(library: &Library, exe: &Path) -> Option<App> {
    let mut apps = library.apps().into_iter();
    apps.find(|app| app.exe.as_deref() == Some(exe))
}

/// Has the app keep the Proton that `umu-run` just chose for it, so that a later version can't
/// break it.
fn keep_proton(library: &Library, app: &mut App) {
    let family = if app.proton.starts_with(NEWEST[1]) {
        NEWEST[1]
    } else {
        NEWEST[0]
    };
    let there = run::protons(library)
        .iter()
        .any(|(name, _)| *name == app.proton);
    if !there {
        app.proton = run::newest(library, family).unwrap_or_default();
    }
}

/// Makes `found` the program of the app.
pub(crate) fn choose(library: &Library, app: &mut App, found: &Found) -> Result<(), String> {
    app.exe = Some(found.exe.clone());
    app.arguments = found.arguments.clone();
    app.game = app.folder.is_some() || find::is_game(&found.exe);
    icon::extract(&found.exe, &library.icon(app));
    library.save(app)
}

/// Runs the installer `file` for the new app and looks for what it installed. With several programs
/// the owner has to choose.
pub(crate) fn install(library: &Library, mut app: App, file: PathBuf) -> Result<(), String> {
    run::run(library, &app, &Task::Install(file))?;
    keep_proton(library, &mut app);
    library.save(&app)?;
    match find::candidates(&library.prefix(&app), None).as_slice() {
        [] => Err(tr!(
            "The installer left no program. It may have been cancelled, or it doesn't work \
             with this Proton. The log below says more."
        )),
        [found] => {
            app.name = found.name.clone();
            choose(library, &mut app, found)
        }
        _ => Ok(()),
    }
}

/// Adds a program that needs no installer.
pub(crate) fn portable(exe: &Path) -> App {
    App {
        name: find::name_of(exe),
        exe: Some(exe.to_owned()),
        game: find::is_game(exe),
        ..App::default()
    }
}

/// Runs the app until it ends.
pub(crate) fn play(library: &Library, app: &App) -> Result<(), String> {
    crate::apps::remove_file(&library.stopped(app))?;
    let started = Instant::now();
    let status = run::run(library, app, &Task::Program)?;
    // Read again: the owner can have changed it while it ran.
    if let Some(mut now) = library.find(&app.id) {
        let before = now.proton.clone();
        keep_proton(library, &mut now);
        if now.proton != before {
            library.save(&now)?;
        }
    }
    let stopped = library.stopped(app).exists();
    if !status.success() && !stopped && started.elapsed() < TOO_SOON {
        return Err(tr!(
            "{name} closed right after it started. Try another Proton version or install a part \
             of Windows it may miss.",
            name = app.name
        ));
    }
    Ok(())
}

pub(crate) fn part(library: &Library, app: &App, verb: &'static str) -> Result<(), String> {
    let status = run::run(library, app, &Task::Part(verb))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| tr!("It could not be installed. The log below says why."))
}

/// Downloads the newest Proton of `family`, one of [`NEWEST`], and gives it to the app.
pub(crate) fn update(library: &Library, mut app: App, family: &str) -> Result<(), String> {
    family.clone_into(&mut app.proton);
    // Making the Windows of the app ends with an error, as there is no program to run in it.
    run::run(library, &app, &Task::Prepare)?;
    app.proton = run::newest(library, family)
        .ok_or_else(|| tr!("Proton could not be downloaded. The log below says why."))?;
    library.save(&app)
}

/// Ends the app and everything else in its Windows.
pub(crate) fn stop(library: &Library, app: &App) -> Result<(), String> {
    let stopped = library.stopped(app);
    std::fs::write(&stopped, "").map_err(|e| {
        tr!(
            "can't write {path}: {error}",
            path = stopped.display(),
            error = e
        )
    })?;
    run::stop(&library.prefix(app))
}

/// Stops the app if it runs, and deletes it.
pub(crate) fn remove(library: &Library, app: &App) -> Result<(), String> {
    stop(library, app)?;
    library.remove(app)
}
