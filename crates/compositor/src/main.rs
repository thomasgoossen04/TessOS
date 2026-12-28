//! `tess-compositor` runs the TessOS desktop from Hyprland's Lua config.

mod anim;
mod backend;
mod blur;
mod capture;
mod config;
mod cursor;
mod desk;
mod dispatch;
mod extras;
mod filter;
mod focus;
mod gamma;
mod heads;
mod input;
mod ipc;
mod lists;
mod log;
mod lua;
mod notice;
mod options;
mod outputs;
mod paint;
mod pattern;
mod pointers;
mod protocols;
mod query;
mod render;
mod session;
mod shell;
mod state;
mod text;
mod tiling;
mod timing;
mod titlebar;
mod value;
mod wayland;
#[cfg(test)]
mod wire;
mod x11;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;

use crate::backend::Backend;
use crate::state::{Setup, State};

const HELP: &str = "\
Usage: tess-compositor [options]

  -c, --config <file>       the config to read instead of ~/.config/hypr/hyprland.lua
      --headless <WxH,..>   draw on screens in memory of these sizes, not on monitors
      --no-xwayland         don't start Xwayland
      --verify-config       read the config, say what is wrong with it and end
  -V, --version             the version
  -h, --help                this
";

#[derive(Debug, Default)]
struct Args {
    config: Option<PathBuf>,
    screens: Vec<(i32, i32)>,
    no_x11: bool,
    verify: bool,
}

/// `None` when there is nothing to run.
fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut all = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--config" => {
                all.config = Some(args.next().ok_or("--config needs a file")?.into());
            }
            "--headless" => {
                let sizes = args
                    .next()
                    .ok_or("--headless needs sizes, such as 1920x1080")?;
                for size in sizes.split(',') {
                    let size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    let size =
                        size.filter(|(w, h)| (1..=16384).contains(w) && (1..=16384).contains(h));
                    all.screens.push(size.ok_or("sizes look like 1920x1080")?);
                }
            }
            "--no-xwayland" => all.no_x11 = true,
            "--verify-config" => all.verify = true,
            "-V" | "--version" => {
                say(&format!("tess-compositor {}\n", env!("CARGO_PKG_VERSION")));
                return Ok(None);
            }
            "-h" | "--help" => {
                say(HELP);
                return Ok(None);
            }
            other => return Err(format!("{other} is not an option of tess-compositor")),
        }
    }
    Ok(Some(all))
}

fn say(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn run(args: Args) -> Result<bool, Box<dyn std::error::Error>> {
    let mut events: EventLoop<'static, State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let headless = args.verify || !args.screens.is_empty();
    let (backend, gfx, sources) = if headless {
        let (backend, gfx) = Backend::headless()?;
        (backend, gfx, None)
    } else {
        let (backend, gfx, sources) = Backend::hardware()?;
        (backend, gfx, Some(sources))
    };
    let mut state = State::new(Setup {
        display,
        handle: events.handle(),
        signal: events.get_signal(),
        backend,
        gfx,
    })?;
    if let Some(path) = args.config {
        state.config_file = std::path::absolute(path)?;
    }
    state.listen()?;
    if let Some(sources) = sources {
        state.watch_hardware(sources)?;
    }
    for size in args.screens {
        state.backend.add_virtual(None, size);
    }
    state.offer_buffers();
    state.load_config();
    if args.verify {
        let errors = &state.config.errors;
        say(&if errors.is_empty() {
            "config ok\n".into()
        } else {
            errors.join("\n") + "\n"
        });
        return Ok(errors.is_empty());
    }
    let names = (&state.names.wayland, state.ipc.signature());
    tracing::info!("programs connect to {}, hyprctl to {}", names.0, names.1);
    if args.no_x11 || !state.config.bool("xwayland.enabled") {
        state.ready();
    } else {
        state.start_x11();
    }
    events.run(None, &mut state, State::settle)?;
    Ok(true)
}

fn main() -> ExitCode {
    log::start();
    let done = parse(std::env::args().skip(1)).map_err(Into::into);
    let done = done.and_then(|args| args.map_or(Ok(true), run));
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(problem) => {
            let _ = writeln!(std::io::stderr(), "tess-compositor: {problem}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Result<Option<Args>, String> {
        parse(text.split_whitespace().map(Into::into))
    }

    #[test]
    fn screens_in_memory_have_sensible_sizes() {
        let all = args("--headless 1920x1080,800x600 -c a.lua")
            .expect("they are right")
            .expect("a setup");
        assert_eq!(all.screens, [(1920, 1080), (800, 600)]);
        assert_eq!(all.config, Some("a.lua".into()));
        assert!(args("--headless 0x5").is_err());
        assert!(args("--fast").is_err());
    }
}
