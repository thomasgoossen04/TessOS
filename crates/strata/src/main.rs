//! Serves the chosen model, with `llama-server` for a small one and Strata for the others, which
//! is installed the first time. A service runs it at each start and again after a failure.

use g1::cli::Args;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tess_strata::{CHOICE, Choice, PORT};

/// `DATA` as `srv-tessos.mount` shows it. Strata keeps no model files under `/var/lib`.
const SERVED: &str = "/srv/tessos/models/strata";
/// The settings Strata saves once the chosen model has started.
const PRESET: &str = "tessos";

/// Serve the model chosen at installation on this computer.
#[derive(Args)]
struct Cli {}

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
fn small_args(choice: &Choice) -> Vec<String> {
    let repository = format!("unsloth/{}-GGUF:Q4_K_M", choice.model);
    [
        "-hf",
        &repository,
        // The picture reader is a download of its own.
        "--no-mmproj",
        "--alias",
        &choice.model.to_ascii_lowercase(),
        "--ctx-size",
        "32768",
        "--host",
        "127.0.0.1",
        "--port",
        &PORT.to_string(),
    ]
    .map(str::to_owned)
    .into()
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

/// Runs `llama-server` for as long as it lasts, writing `text` to `marker` once it answers.
fn serve_small(choice: &Choice, marker: &Path, text: &str) -> Result<(), String> {
    let data = choice.data();
    let mut server = Command::new("llama-server")
        .args(small_args(choice))
        .env("LLAMA_CACHE", data)
        .env("HF_HUB_CACHE", data)
        .spawn()
        .map_err(|e| format!("can't run llama-server: {e}"))?;
    let address = SocketAddr::from(([127, 0, 0, 1], PORT));
    let failed = |e: std::io::Error| format!("can't watch llama-server: {e}");
    while server.try_wait().map_err(failed)?.is_none() {
        if healthy(address) {
            std::fs::write(marker, text).map_err(|e| e.to_string())?;
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let status = server.wait().map_err(failed)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("llama-server failed ({status})"))
    }
}

fn main() -> Result<(), String> {
    Cli::parse();
    let text = std::fs::read_to_string(CHOICE).map_err(|e| format!("can't read {CHOICE}: {e}"))?;
    let choice = Choice::parse(&text)?;
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
    let strata = home.join(".local/bin/strata");
    let state = home.join(".local/state/tessos");
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let marker = state.join("strata-ready");
    if choice.small() {
        return serve_small(&choice, &marker, &text);
    }
    if !strata.exists() {
        tess_strata::install_terminal(
            &[],
            &state,
            &home.join(".local/share/strata"),
            Path::new(&home.join(".local/bin")),
        )?;
    }
    let ready = std::fs::read_to_string(&marker).is_ok_and(|seen| seen == text);
    let status = Command::new(strata)
        .args(launch(&choice, ready))
        .status()
        .map_err(|e| format!("can't run strata: {e}"))?;
    if !status.success() {
        return Err(format!("strata launch failed ({status})"));
    }
    std::fs::write(marker, text).map_err(|e| e.to_string())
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
        let args = small_args(&choice).join(" ");
        assert!(args.starts_with("-hf unsloth/Qwen3.5-4B-GGUF:Q4_K_M "));
        assert!(args.contains("--alias qwen3.5-4b "));
        assert!(choice.data().ends_with("llama.cpp"));
        assert!(
            tess_strata::small_models()
                .iter()
                .any(|m| m.choice().check().is_ok())
        );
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
