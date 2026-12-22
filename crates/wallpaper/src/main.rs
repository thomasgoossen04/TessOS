//! `tess-wallpaper`, the wallpaper of every monitor. It keeps one player per monitor, follows
//! `wallpaper.conf` and the monitors, and pauses what moves while nobody can see it. With `--live`
//! it is the player of a live scene itself. See `docs/wallpaper/index.md`.

#![allow(clippy::print_stderr)]

mod desktop;
mod live;
mod player;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use g1::cli::Args;
use g1::gpu::Monitors;
use tess_wallpaper::Config;
use tess_wallpaper::scenes::Scene;

use player::Player;

const TICK: Duration = Duration::from_millis(250);
/// How often it is checked whether a moving wallpaper can be seen.
const LOOK: Duration = Duration::from_secs(1);
/// How often games are looked for, which reads every process.
const GAMES: Duration = Duration::from_secs(5);

/// Show the wallpaper of every monitor.
#[derive(Args)]
struct Cli {
    /// Show this live scene on one monitor: aurora, waves, drift, stars or rain.
    live: Option<String>,
    /// The monitor of the live scene.
    monitor: Option<String>,
    /// Frames a second of the live scene.
    fps: Option<u32>,
    /// Show the live scene in a window instead.
    window: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    if let Some(name) = &cli.live {
        let scene = Scene::parse(name).ok_or_else(|| format!("there is no scene `{name}`"))?;
        return live::show(scene, cli.monitor, cli.fps.unwrap_or(30), cli.window);
    }
    serve()
}

fn serve() -> Result<(), String> {
    let home: PathBuf = std::env::var_os("HOME").ok_or("HOME is not set")?.into();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let runtime = PathBuf::from(runtime);
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let lock = runtime.join(format!("tess-wallpaper-{}.lock", display.replace('/', "-")));
    let Some(_lock) = g1::fs::FileLock::try_exclusive(&lock)
        .map_err(|e| format!("can't lock {}: {e}", lock.display()))?
    else {
        return Ok(());
    };
    let file = tess_wallpaper::config::file(&home);
    let folder = file.parent().unwrap_or(&home).to_owned();
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut watcher = g1::fs::Watcher::new(&folder)
        .map_err(|e| format!("can't watch {}: {e}", folder.display()))?;
    let mut monitors = Monitors::open().map_err(|e| format!("can't list the monitors: {e}"))?;

    let games = tess_strata::games::flag(owner()?);
    let mut config = Config::load(&home);
    let mut players: BTreeMap<String, Player> = BTreeMap::new();
    let mut leaving: Vec<(Player, Instant)> = Vec::new();
    let mut events = Vec::new();
    let mut looked: Option<Instant> = None;
    let mut asked: Option<Instant> = None;
    let mut playing = false;
    loop {
        let names: BTreeSet<String> = monitors.list().iter().map(|m| m.name.clone()).collect();
        players.retain(|name, _| names.contains(name));
        for name in &names {
            let source = config.of(name);
            // A file that went away leaves the shipped picture.
            let spec = player::spec(source, name, config.fps, &runtime)
                .filter(|_| source.file().is_none_or(|f| f.is_file()))
                .or_else(|| player::spec(&Default::default(), name, config.fps, &runtime));
            let Some(spec) = spec else { continue };
            if players.get(name).is_some_and(|p| p.spec == spec) {
                continue;
            }
            if let Some(old) = players.insert(name.clone(), Player::new(spec)) {
                leaving.push((old, Instant::now() + player::OVERLAP));
                looked = None;
            }
        }
        for (name, player) in &mut players {
            if let Some(problem) = player.tend() {
                eprintln!("tess-wallpaper: {name}: {problem}");
            }
        }
        leaving.retain(|(_, until)| *until > Instant::now());

        let moving = names.iter().any(|name| config.of(name).moves());
        if moving && looked.is_none_or(|t| t.elapsed() >= LOOK) {
            looked = Some(Instant::now());
            if config.pause_games && asked.is_none_or(|t| t.elapsed() >= GAMES) {
                asked = Some(Instant::now());
                playing = tess_strata::games::playing(&games);
            }
            let everywhere = config.pause_games && playing
                || config.pause_battery && desktop::on_battery()
                || desktop::locked();
            let covered = if config.pause_covered && !everywhere {
                desktop::covered()
            } else {
                Vec::new()
            };
            for (name, player) in &mut players {
                if config.of(name).moves() {
                    player.pause(everywhere || covered.contains(name));
                }
            }
        }

        monitors
            .wait_events(&mut events, TICK)
            .map_err(|e| format!("lost the compositor: {e}"))?;
        events.clear();
        let mut changed = false;
        while let Ok(Some(event)) = watcher.try_next() {
            changed |= event.path == file || event.path == folder;
        }
        if changed {
            config = Config::load(&home);
            looked = None;
        }
    }
}

fn owner() -> Result<u32, String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(Path::new("/proc/self"))
        .map(|m| m.uid())
        .map_err(|e| e.to_string())
}
