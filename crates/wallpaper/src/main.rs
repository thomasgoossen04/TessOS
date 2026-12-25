//! `tess-wallpaper`, the wallpaper of every monitor. It keeps one player per monitor, follows
//! `wallpaper.conf` and the monitors, and pauses what moves while nobody can see it. With `--live`
//! it is the player of a live scene itself, and with `--saver` the screen saver of an OLED monitor.
//! See `docs/wallpaper/index.md`.

#![allow(clippy::print_stderr)]

mod desktop;
mod live;
mod player;

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use g1::cli::Args;
use g1::gpu::Monitors;
use tess_ui::oled::{Backdrop, Oled};
use tess_wallpaper::engine::{self, Property, Wallpaper};
use tess_wallpaper::scenes::Scene;
use tess_wallpaper::{Config, Source};

use live::Picture;
use player::{Player, Spec};

const TICK: Duration = Duration::from_millis(250);
/// How often it is checked whether a moving wallpaper can be seen.
const LOOK: Duration = Duration::from_secs(1);
/// How often games are looked for, which reads every process.
const GAMES: Duration = Duration::from_secs(5);
/// How often it is checked whether an update replaced this program, and how long that may take to finish.
const UPDATE: Duration = Duration::from_secs(10);
/// How often Steam's folders are read for a wallpaper on a monitor, which can come and go.
const STEAM: Duration = Duration::from_secs(10);

type Found = (Wallpaper, Vec<Property>);

/// The wallpapers of Wallpaper Engine that were asked for, read again now and then.
#[derive(Default)]
struct Engine {
    known: BTreeMap<String, (Instant, Option<Found>)>,
}

impl Engine {
    fn find(&mut self, home: &Path, id: &str) -> Option<&Found> {
        if self
            .known
            .get(id)
            .is_none_or(|(at, _)| at.elapsed() >= STEAM)
        {
            let found = engine::find(home, id).filter(|_| engine::available());
            // The labels aren't shown here.
            let found = found.map(|w| {
                let properties = w.properties(&Default::default());
                (w, properties)
            });
            self.known.insert(id.into(), (Instant::now(), found));
        }
        self.known.get(id)?.1.as_ref()
    }
}

/// The file that an update put in place of this program.
fn replaced() -> Option<PathBuf> {
    let new = g1::current_exe().ok()?;
    (std::env::current_exe().ok()? != new && new.is_file()).then_some(new)
}

/// What `monitor` shows, its OLED protection included; none is black.
fn source(config: &Config, oled: &Oled, monitor: &str) -> Option<Source> {
    match oled.of(monitor).backdrop {
        Backdrop::Keep => Some(config.of(monitor).clone()),
        Backdrop::Black => None,
        Backdrop::Rotate => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let folder = Path::new(tess_wallpaper::config::PICTURES);
            tess_wallpaper::config::rotating(folder, now.map_or(0, |t| t.as_secs()))
                .or_else(|| Some(config.of(monitor).clone()))
        }
    }
}

/// Show the wallpaper of every monitor.
#[derive(Args)]
struct Cli {
    /// Show this live scene on one monitor: aurora, waves, drift, stars or rain.
    live: Option<String>,
    /// Show the screen saver over one monitor until the end of the input.
    saver: bool,
    /// The monitor of the live scene or screen saver.
    monitor: Option<String>,
    /// Frames a second of either.
    fps: Option<u32>,
    /// How fast the live scene moves, in percent.
    speed: Option<u32>,
    /// Show it in a window instead.
    window: bool,
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let picture = match &cli.live {
        _ if cli.saver => Picture::Saver,
        Some(name) => Picture::Wallpaper(
            Scene::parse(name).ok_or_else(|| format!("there is no scene `{name}`"))?,
        ),
        None => return serve(),
    };
    let speed = cli.speed.unwrap_or(100);
    live::show(
        picture,
        cli.monitor,
        cli.fps.unwrap_or(30),
        speed,
        cli.window,
    )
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
    let mut oled = Oled::load(&home);
    let protected = Oled::file(&home);
    let mut players: BTreeMap<String, Player> = BTreeMap::new();
    let mut leaving: Vec<(Player, Instant)> = Vec::new();
    let mut events = Vec::new();
    let mut looked: Option<Instant> = None;
    let mut asked: Option<Instant> = None;
    let mut playing = false;
    let mut steam = Engine::default();
    // The players that kept ending, which make way for the shipped picture.
    let mut broken: BTreeMap<String, Spec> = BTreeMap::new();
    let mut checked = Instant::now();
    let mut update = false;
    loop {
        if checked.elapsed() >= UPDATE {
            checked = Instant::now();
            let new = replaced();
            if let Some(program) = new.as_ref().filter(|_| update) {
                // Those that take no orders would outlive this program.
                players.clear();
                leaving.clear();
                let e = Command::new(program).exec();
                eprintln!("tess-wallpaper: can't start the updated program: {e}");
            }
            update = new.is_some();
        }
        let names: BTreeSet<String> = monitors.list().iter().map(|m| m.name.clone()).collect();
        players.retain(|name, _| names.contains(name));
        let sources: BTreeMap<&String, Option<Source>> = names
            .iter()
            .map(|name| (name, source(&config, &oled, name)))
            .collect();
        let moves = |name: &String| sources[name].as_ref().is_some_and(Source::moves);
        for name in &names {
            // The same wallpaper on several monitors sounds once.
            let echo = sources
                .iter()
                .take_while(|(other, _)| **other != name)
                .any(|(_, source)| *source == sources[name]);
            let mut play = config.playback.clone();
            if echo {
                play.volume = 0;
            }
            let shipped = || player::spec(&Default::default(), name, &play, &runtime);
            let spec = match &sources[name] {
                None => Some(player::black(name)),
                Some(Source::Engine(id)) => steam
                    .find(&home, id)
                    .and_then(|(w, properties)| {
                        let changes = config.properties.get(id);
                        player::engine(w, properties, name, &play, changes, &runtime)
                    })
                    .filter(|spec| broken.get(name) != Some(spec))
                    .or_else(shipped),
                // A file that went away leaves the shipped picture.
                Some(source) => player::spec(source, name, &play, &runtime)
                    .filter(|_| source.file().is_none_or(|f| f.is_file()))
                    .or_else(shipped),
            };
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
            if player.gave_up() {
                broken.insert(name.clone(), player.spec.clone());
            }
        }
        leaving.retain(|(_, until)| *until > Instant::now());

        let moving = names.iter().any(moves);
        if moving && looked.is_none_or(|t| t.elapsed() >= LOOK) {
            looked = Some(Instant::now());
            if config.pause_games && asked.is_none_or(|t| t.elapsed() >= GAMES) {
                asked = Some(Instant::now());
                playing = tess_strata::games::playing(&games);
            }
            let everywhere = config.pause_games && playing
                || config.pause_battery && tess_shell::battery::discharging()
                || desktop::locked();
            let covered = if config.pause_covered && !everywhere {
                desktop::covered()
            } else {
                Vec::new()
            };
            for (name, player) in &mut players {
                if moves(name) {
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
            changed |= [&file, &folder, &protected].contains(&&event.path);
        }
        if changed {
            config = Config::load(&home);
            oled = Oled::load(&home);
            looked = None;
            broken.clear();
            steam = Engine::default();
        }
    }
}

fn owner() -> Result<u32, String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(Path::new("/proc/self"))
        .map(|m| m.uid())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_ui::oled::Protection;

    #[test]
    fn a_protected_monitor_leaves_the_others_their_wallpaper() {
        let config = Config::default();
        let mut oled = Oled::default();
        let black = Protection {
            backdrop: Backdrop::Black,
            ..Protection::default()
        };
        oled.monitors.insert("DP-1".into(), black);
        assert_eq!(source(&config, &oled, "DP-1"), None);
        assert_eq!(source(&config, &oled, "DP-2"), Some(config.all.clone()));
    }
}
