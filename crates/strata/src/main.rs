//! Serves the chosen model, with `llama-server` for one of its models and Strata for the others,
//! which is installed the first time. A service runs it at each start and again after a failure.
//! While a game runs the model leaves the graphics card: `llama-server` runs on the processor and
//! Strata stops until the game has ended.

use g1::cli::Args;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;
use tess_strata::{CHOICE, Choice, LlamaModel, PORT, games};

/// `DATA` as `srv-tessos.mount` shows it. Strata keeps no model files under `/var/lib`.
const SERVED: &str = "/srv/tessos/models/strata";
/// The settings Strata saves once the chosen model has started.
const PRESET: &str = "tessos";
/// How often it looks for a game.
const WATCH: Duration = Duration::from_secs(3);

/// Serve the model chosen for this computer.
#[derive(Args)]
struct Cli {
    /// `on` gives the graphics card to a game until `off`, for games Steam and gamemoderun don't
    /// start.
    games: Option<String>,
}

/// The arguments of `strata`. `ready` says that the chosen model has started before, so the
/// saved preset, with what the owner changed in it, is used.
fn launch(choice: &Choice, ready: bool) -> Vec<String> {
    let mut args = vec!["launch".to_string()];
    if ready {
        args.extend(["--preset".into(), PRESET.into()]);
    } else {
        args.extend([
            "--family".into(),
            choice.family.clone(),
            "--model".into(),
            choice.model.clone(),
            "--data-dir".into(),
            SERVED.into(),
            "--access".into(),
            "local".into(),
            "--port".into(),
            PORT.to_string(),
            "--no-api-key".into(),
            "--tune".into(),
            "skip".into(),
            "--save-preset".into(),
            PRESET.into(),
        ]);
    }
    args.extend(["--yes".into(), "--no-tui".into()]);
    args
}

/// The arguments of `llama-server`, which downloads the model from Hugging Face the first time.
/// While `playing` nothing of it is on the graphics card.
fn llama_args(model: &LlamaModel, playing: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "-hf",
        model.source,
        // The picture reader is a download of its own.
        "--no-mmproj",
        "--alias",
        &model.name(),
        "--ctx-size",
        "32768",
        "--host",
        "127.0.0.1",
        "--port",
        &PORT.to_string(),
    ]
    .map(str::to_owned)
    .into();
    if playing {
        args.extend(["--device".into(), "none".into()]);
    } else if model.experts_in_ram {
        args.push("--cpu-moe".into());
    }
    args
}

/// Whether the server answers that its model is loaded.
fn healthy(address: SocketAddr) -> bool {
    let wait = Duration::from_secs(2);
    let ask = || -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&address, wait)?;
        stream.set_read_timeout(Some(wait))?;
        stream.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut answer = [0; 12];
        stream.read_exact(&mut answer)?;
        Ok(answer.ends_with(b" 200"))
    };
    ask().unwrap_or(false)
}

/// The server of the chosen model, started again whenever a game starts or ends.
struct Server<'a> {
    choice: &'a Choice,
    /// Written once the model answers, which setup waits for.
    marker: &'a Path,
    text: &'a str,
    flag: &'a Path,
    home: &'a Path,
}

impl Server<'_> {
    /// Runs `llama-server` for as long as it lasts.
    fn llama(&self, model: &LlamaModel) -> Result<(), String> {
        let mut playing = games::playing(self.flag);
        loop {
            let mut server = self.start_llama(model, playing)?;
            let address = SocketAddr::from(([127, 0, 0, 1], PORT));
            let failed = |e: std::io::Error| format!("can't watch llama-server: {e}");
            let mut answered = false;
            loop {
                if let Some(status) = server.try_wait().map_err(failed)? {
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(format!("llama-server failed ({status})"))
                    };
                }
                if !answered && healthy(address) {
                    std::fs::write(self.marker, self.text).map_err(|e| e.to_string())?;
                    answered = true;
                }
                std::thread::sleep(WATCH);
                if games::playing(self.flag) != playing {
                    playing = !playing;
                    server.kill().map_err(failed)?;
                    server.wait().map_err(failed)?;
                    break;
                }
            }
        }
    }

    fn start_llama(&self, model: &LlamaModel, playing: bool) -> Result<Child, String> {
        let data = self.choice.data();
        Command::new("llama-server")
            .args(llama_args(model, playing))
            .env("LLAMA_CACHE", data)
            .env("HF_HUB_CACHE", data)
            .spawn()
            .map_err(|e| format!("can't run llama-server: {e}"))
    }

    /// Starts Strata whenever no game runs, installing it the first time, and stops it while one
    /// does. Strata's server keeps running after `strata launch` has returned.
    fn strata(&self) -> Result<(), String> {
        let strata = self.home.join(".local/bin/strata");
        loop {
            while games::playing(self.flag) {
                std::thread::sleep(WATCH);
            }
            if !strata.exists() {
                tess_strata::install_terminal(
                    &[],
                    &self.home.join(".local/state/tessos"),
                    &self.home.join(".local/share/strata"),
                    &self.home.join(".local/bin"),
                )?;
            }
            let ready = std::fs::read_to_string(self.marker).is_ok_and(|seen| seen == self.text);
            run(
                Command::new(&strata).args(launch(self.choice, ready)),
                "launch",
            )?;
            std::fs::write(self.marker, self.text).map_err(|e| e.to_string())?;
            while !games::playing(self.flag) {
                std::thread::sleep(WATCH);
            }
            run(Command::new(&strata).args(["launch", "--stop"]), "stop")?;
        }
    }
}

/// Runs `strata`, which says itself what went wrong.
fn run(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|e| format!("can't run strata: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("strata {what} failed ({status})"))
    }
}

/// Sets or clears the flag that gives the graphics card to a game.
fn set_games(flag: &Path, on: &str) -> Result<(), String> {
    let done = match on {
        "on" => std::fs::write(flag, ""),
        "off" => match std::fs::remove_file(flag) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        },
        _ => return Err("--games takes on or off".into()),
    };
    done.map_err(|e| format!("can't change {}: {e}", flag.display()))
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| format!("can't read /proc/self: {e}"))?
        .uid();
    let flag = games::flag(uid);
    if let Some(on) = cli.games {
        return set_games(&flag, &on);
    }
    let text = std::fs::read_to_string(CHOICE).map_err(|e| format!("can't read {CHOICE}: {e}"))?;
    let choice = Choice::parse(&text)?;
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
    let state = home.join(".local/state/tessos");
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let marker = state.join("strata-ready");
    let server = Server {
        choice: &choice,
        marker: &marker,
        text: &text,
        flag: &flag,
        home: &home,
    };
    if choice.small() {
        let model = LlamaModel::of(&choice)
            .ok_or_else(|| format!("{} is not a model llama-server runs here", choice.model))?;
        return server.llama(&model);
    }
    server.strata()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_strata::DATA;

    #[test]
    fn a_small_model_is_served_under_its_own_name() {
        let choice = Choice {
            family: tess_strata::SMALL.into(),
            model: tess_strata::SMALL_DEFAULT.into(),
            download_gb: 3,
        };
        let model = LlamaModel::of(&choice).expect("a llama.cpp model");
        let args = llama_args(&model, false).join(" ");
        assert!(args.starts_with("-hf unsloth/Qwen3.5-4B-GGUF:Q4_K_M "));
        assert!(args.contains("--alias qwen3.5-4b "));
        assert!(!args.contains("--cpu-moe") && !args.contains("--device"));
        assert!(choice.data().ends_with("llama.cpp"));
        for listed in tess_strata::llama_models() {
            assert_eq!(listed.choice().check(), Ok(()));
            assert!(LlamaModel::of(&listed.choice()).is_some());
        }
    }

    #[test]
    fn experts_stay_in_memory_and_games_get_the_whole_card() {
        let qwen = tess_strata::LLAMA_MODELS
            .iter()
            .find(|m| m.model == "Qwen3.6-35B-A3B")
            .expect("listed");
        let args = llama_args(qwen, false).join(" ");
        assert!(args.contains(":UD-Q4_K_M --no-mmproj --alias qwen3.6-35b-a3b "));
        assert!(args.ends_with(" --cpu-moe"));
        assert!(llama_args(qwen, true).join(" ").ends_with(" --device none"));
        let flag = std::env::temp_dir().join(format!("tess-strata-flag-{}", std::process::id()));
        set_games(&flag, "on").expect("on");
        assert!(games::playing(&flag));
        set_games(&flag, "off").expect("off");
        set_games(&flag, "off").expect("off twice");
        assert!(!flag.exists());
        assert!(set_games(&flag, "yes").is_err());
    }

    #[test]
    fn the_model_is_named_until_it_has_started_once() {
        let choice = Choice {
            family: "swift".into(),
            model: "IQ2_XS".into(),
            download_gb: 68,
        };
        let first = launch(&choice, false).join(" ");
        assert!(
            first.contains("--family swift --model IQ2_XS --data-dir /srv/tessos/models/strata ")
        );
        // The mount is what makes that folder the one in the store.
        let mount = include_str!("../files/srv-tessos.mount");
        let value = |key| mount.lines().find_map(|line| line.strip_prefix(key));
        let from = value("What=").expect("source");
        let to = value("Where=").expect("target");
        assert_eq!(DATA.strip_prefix(from), SERVED.strip_prefix(to));
        let service = include_str!("../files/tess-strata@.service");
        assert!(service.contains("Requires=srv-tessos.mount\n"));
        assert!(first.ends_with("--save-preset tessos --yes --no-tui"));
        assert_eq!(
            launch(&choice, true).join(" "),
            "launch --preset tessos --yes --no-tui"
        );
    }
}
