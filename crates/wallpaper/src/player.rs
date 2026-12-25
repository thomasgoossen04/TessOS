//! The program that shows one monitor's wallpaper: `swaybg` for a picture, `mpvpaper` for a video,
//! this program itself for a live scene and `linux-wallpaperengine` for one of Wallpaper Engine. One each, so a broken file takes only its own down.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use tess_wallpaper::Source;
use tess_wallpaper::config::{Changes, Playback, Scaling, is_video};
use tess_wallpaper::engine::{self, Control, Kind, Property};

/// How long the last wallpaper stays under a new one, which needs a moment to draw.
pub(crate) const OVERLAP: Duration = Duration::from_millis(1200);
/// A run at least this long was no failure to start.
const STEADY: Duration = Duration::from_secs(30);
const ATTEMPTS: u32 = 4;

/// What to run for a monitor. A change of it starts another player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    /// Where `mpv` takes orders, for a video.
    pub(crate) socket: Option<PathBuf>,
}

/// The player of `source` on `monitor`, or none when its picture is missing.
pub(crate) fn spec(
    source: &Source,
    monitor: &str,
    play: &Playback,
    runtime: &Path,
) -> Option<Spec> {
    if let Source::Live(scene) = source {
        return Some(Spec {
            program: "tess-wallpaper".into(),
            args: [
                "--live",
                scene.slug(),
                "--monitor",
                monitor,
                "--fps",
                &play.fps.to_string(),
                "--speed",
                &play.speed.to_string(),
            ]
            .map(String::from)
            .into(),
            socket: None,
        });
    }
    let file = source.file()?;
    let path = file.to_str()?.to_owned();
    if !is_video(&file) {
        return Some(Spec {
            program: "swaybg".into(),
            args: ["-o", monitor, "-m", "fill", "-i", &path]
                .map(String::from)
                .into(),
            socket: None,
        });
    }
    Some(video(path, monitor, play, runtime))
}

/// The player of a wallpaper of Wallpaper Engine with these `properties`.
pub(crate) fn engine(
    wallpaper: &engine::Wallpaper,
    properties: &[Property],
    monitor: &str,
    play: &Playback,
    changes: Option<&Changes>,
    runtime: &Path,
) -> Option<Spec> {
    if wallpaper.kind == Kind::Video {
        return Some(video(
            wallpaper.file.to_str()?.into(),
            monitor,
            play,
            runtime,
        ));
    }
    let mut args = [
        "--screen-root",
        monitor,
        "--bg",
        wallpaper.folder.to_str()?,
        "--scaling",
        play.scaling.slug(),
        "--layer",
        "background",
        "--fps",
        &play.fps.to_string(),
        // The service knows better when to pause, and says so on the standard input.
        "--no-fullscreen-pause",
        "--control",
        "--assets-dir",
        wallpaper.assets.to_str()?,
    ]
    .map(String::from)
    .to_vec();
    for (name, percent) in [("--speed", play.speed), ("--resolution", play.resolution)] {
        if percent != 100 {
            args.extend([name.into(), percent.to_string()]);
        }
    }
    if play.volume == 0 {
        args.push("--silent".into());
    } else {
        // Its loudest is 128.
        let volume = (play.volume * 128).div_ceil(100);
        args.extend(["--volume".into(), volume.to_string()]);
    }
    let off = [
        (play.particles, "--disable-particles"),
        (play.mouse, "--disable-mouse"),
        (play.parallax, "--disable-parallax"),
    ];
    args.extend(off.iter().filter(|(on, _)| !on).map(|(_, a)| (*a).into()));
    for property in properties {
        let now = property.now(changes);
        // Colors always, since the renderer misreads those an author wrote in whole numbers.
        if now != property.value || property.control == Control::Color {
            args.extend(["--set-property".into(), format!("{}={now}", property.name)]);
        }
    }
    Some(Spec {
        program: engine::RENDERER.into(),
        args,
        socket: None,
    })
}

fn video(path: String, monitor: &str, play: &Playback, runtime: &Path) -> Spec {
    let socket = runtime.join(format!("tess-wallpaper-{monitor}.sock"));
    let sound = match play.volume {
        0 => "no-audio".into(),
        volume => format!("volume={volume}"),
    };
    let scaling = match play.scaling {
        Scaling::Fill => "panscan=1.0",
        Scaling::Fit => "panscan=0.0",
        Scaling::Stretch => "keepaspect=no",
    };
    let speed = f64::from(play.speed) / 100.0;
    // No script or config of the owner's own mpv is read.
    let options = format!(
        "no-config {sound} speed={speed} loop-file=inf hwdec=auto-safe {scaling} load-scripts=no \
         no-osc no-osd-bar no-input-default-bindings input-ipc-server={}",
        socket.display()
    );
    Spec {
        program: "mpvpaper".into(),
        args: vec!["-o".into(), options, monitor.into(), path],
        socket: Some(socket),
    }
}

/// The player of a black monitor.
pub(crate) fn black(monitor: &str) -> Spec {
    Spec {
        program: "swaybg".into(),
        args: ["-o", monitor, "-c", "#000000"].map(String::from).into(),
        socket: None,
    }
}

pub(crate) struct Player {
    pub(crate) spec: Spec,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    started: Instant,
    /// When to start it, while it has no process; none once given up.
    due: Option<Instant>,
    quick: u32,
    /// What it was last told, unknown until it has taken an order.
    paused: Option<bool>,
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            // Both fail only for a process that is already gone.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Player {
    pub(crate) fn new(spec: Spec) -> Player {
        Player {
            spec,
            child: None,
            stdin: None,
            started: Instant::now(),
            due: Some(Instant::now()),
            quick: 0,
            paused: None,
        }
    }

    /// Whether it kept ending and is left closed.
    pub(crate) fn gave_up(&self) -> bool {
        self.child.is_none() && self.due.is_none() && self.quick >= ATTEMPTS
    }

    /// Starts it when it is due and notes when it ended. Returns what went wrong.
    pub(crate) fn tend(&mut self) -> Option<String> {
        if let Some(child) = &mut self.child {
            let status = child.try_wait().ok()??;
            self.child = None;
            self.stdin = None;
            self.quick = if self.started.elapsed() < STEADY {
                self.quick + 1
            } else {
                1
            };
            let again = self.quick < ATTEMPTS;
            self.due = again.then(|| Instant::now() + Duration::from_secs(1 << self.quick));
            let what = if again { "" } else { "; left closed" };
            return Some(format!("{} ended: {status}{what}", self.spec.program));
        }
        if self.due.is_none_or(|due| due > Instant::now()) {
            return None;
        }
        self.due = None;
        self.started = Instant::now();
        self.paused = None;
        if let Some(socket) = &self.spec.socket {
            // The last video still plays under this one, and must not get its orders.
            let _ = std::fs::remove_file(socket);
        }
        let spawned = Command::new(&self.spec.program)
            .args(&self.spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                self.stdin = child.stdin.take();
                self.child = Some(child);
                None
            }
            Err(e) => Some(format!("can't start {}: {e}", self.spec.program)),
        }
    }

    /// Tells it to pause or go on. One that isn't ready to listen is told again at the next call.
    pub(crate) fn pause(&mut self, paused: bool) {
        if self.child.is_none() || self.paused == Some(paused) {
            return;
        }
        let told = match (&self.spec.socket, &mut self.stdin) {
            (Some(socket), _) => tell_mpv(socket, paused),
            (None, Some(stdin)) => writeln!(stdin, "{}", if paused { "pause" } else { "play" }),
            (None, None) => Ok(()),
        };
        if told.is_ok() {
            self.paused = Some(paused);
        }
    }
}

fn tell_mpv(socket: &Path, paused: bool) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    writeln!(stream, r#"{{"command":["set_property","pause",{paused}]}}"#)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_wallpaper::scenes::Scene;

    #[test]
    fn each_kind_of_wallpaper_has_its_player() {
        let runtime = Path::new("/run/user/1000");
        let spec = |source| spec(&source, "DP-1", &Playback::default(), runtime).expect("a player");
        let picture = spec(Source::File("/me/a b.png".into()));
        assert_eq!(picture.program, "swaybg");
        assert_eq!(picture.args.last().map(String::as_str), Some("/me/a b.png"));
        let video = spec(Source::File("/me/sea.webm".into()));
        assert_eq!(video.program, "mpvpaper");
        assert_eq!(video.args[2..], ["DP-1", "/me/sea.webm"]);
        assert!(video.args[1].ends_with("=/run/user/1000/tess-wallpaper-DP-1.sock"));
        let live = spec(Source::Live(Scene::Rain));
        assert_eq!(live.args[..4], ["--live", "rain", "--monitor", "DP-1"]);
    }

    #[test]
    fn a_video_of_wallpaper_engine_needs_no_renderer() {
        let mut wallpaper = engine::Wallpaper {
            id: "101".into(),
            title: "Sea".into(),
            kind: Kind::Video,
            folder: "/steam/101".into(),
            file: "/steam/101/sea.mp4".into(),
            preview: None,
            assets: "/steam/assets".into(),
        };
        let mut play = Playback {
            fps: 60,
            ..Playback::default()
        };
        let spec = |w: &engine::Wallpaper, play: &Playback| {
            super::engine(w, &[], "DP-1", play, None, Path::new("/run/user/1000"))
                .expect("a player")
        };
        let video = spec(&wallpaper, &play);
        assert_eq!(video.program, "mpvpaper");
        assert_eq!(video.args[2..], ["DP-1", "/steam/101/sea.mp4"]);
        wallpaper.kind = Kind::Scene;
        let scene = spec(&wallpaper, &play);
        assert_eq!(scene.program, engine::RENDERER);
        // The renderer applies what follows a monitor to that monitor.
        assert_eq!(
            scene.args[..4],
            ["--screen-root", "DP-1", "--bg", "/steam/101"]
        );
        assert!(scene.args.contains(&"60".into()) && scene.socket.is_none());
        assert!(scene.args.contains(&"--silent".into()));
        play.volume = 50;
        play.particles = false;
        let loud = spec(&wallpaper, &play).args;
        assert!(!loud.contains(&"--silent".into()));
        assert!(loud.windows(2).any(|a| a == ["--volume", "64"]));
        assert!(loud.contains(&"--disable-particles".into()));
    }

    #[test]
    fn a_player_that_keeps_ending_is_left_closed() {
        let mut player = Player::new(Spec {
            program: "false".into(),
            args: Vec::new(),
            socket: None,
        });
        for round in 1..=ATTEMPTS {
            player.due = player.due.map(|_| Instant::now());
            assert!(player.tend().is_none(), "it starts");
            let mut said = None;
            while said.is_none() {
                std::thread::sleep(Duration::from_millis(2));
                said = player.tend();
            }
            assert_eq!(player.due.is_none(), round == ATTEMPTS);
        }
        assert!(player.tend().is_none());
        assert!(player.gave_up());
    }

    #[test]
    fn mpv_is_told_over_its_socket() {
        use std::io::{BufRead, BufReader};
        let path = std::env::temp_dir().join(format!("tess-wall-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("a socket");
        tell_mpv(&path, true).expect("told");
        let (stream, _) = listener.accept().expect("a call");
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).expect("a line");
        assert_eq!(line, "{\"command\":[\"set_property\",\"pause\",true]}\n");
        std::fs::remove_file(&path).expect("clean");
    }
}
