//! Serves the chosen model: installs Strata and downloads the model the first time. A service
//! runs it at each start and again after a failure; Strata continues what it had downloaded.

use g1::cli::Args;
use std::path::{Path, PathBuf};
use std::process::Command;
use tess_strata::{CHOICE, Choice, DATA, PORT};

/// The settings Strata saves once the chosen model has started.
const PRESET: &str = "tessos";

/// Serve the model chosen at installation with Strata on this computer.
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
            DATA.into(),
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

fn main() -> Result<(), String> {
    Cli::parse();
    let text = std::fs::read_to_string(CHOICE).map_err(|e| format!("can't read {CHOICE}: {e}"))?;
    let choice = Choice::parse(&text)?;
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
    let strata = home.join(".local/bin/strata");
    let state = home.join(".local/state/tessos");
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    if !strata.exists() {
        tess_strata::install_terminal(
            &[],
            &state,
            &home.join(".local/share/strata"),
            Path::new(&home.join(".local/bin")),
        )?;
    }
    let marker = state.join("strata-ready");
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

    #[test]
    fn the_model_is_named_until_it_has_started_once() {
        let choice = Choice {
            family: "swift".into(),
            model: "IQ2_XS".into(),
            download_gb: 68,
        };
        let first = launch(&choice, false).join(" ");
        assert!(first.contains("--family swift --model IQ2_XS --data-dir /var/lib/tessos/models/"));
        assert!(first.ends_with("--save-preset tessos --yes --no-tui"));
        assert_eq!(
            launch(&choice, true).join(" "),
            "launch --preset tessos --yes --no-tui"
        );
    }
}
