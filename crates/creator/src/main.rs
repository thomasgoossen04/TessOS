//! `tess-creator`, which makes the TessOS ISO of a release: in a window on Linux, and in the terminal
//! everywhere. See `docs/creator/index.md`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod headless;
mod make;
mod manifest;
mod net;
mod releases;
mod signature;
#[cfg(target_os = "linux")]
mod view;

use std::path::PathBuf;
use std::process::ExitCode;

use g1::cli::Args;

/// Make the TessOS ISO. Without options it opens a window, or asks in the terminal where there is
/// none.
#[derive(Args, Default)]
struct Cli {
    /// Stay in the terminal.
    headless: bool,
    /// List the releases and make nothing.
    list: bool,
    /// The release to make: a tag such as v2026.12.24, "latest" or "nightly". Implies --headless.
    #[arg(short = 'r', value_name = "tag")]
    release: Option<String>,
    /// The folder for the ISO, or the name of its file.
    #[arg(short = 'o', value_name = "path")]
    output: Option<PathBuf>,
    /// Use the release in this folder instead of one on GitHub. Implies --headless.
    #[arg(value_name = "path")]
    folder: Option<PathBuf>,
    /// The public key that signed the release in --folder, if it isn't that of TessOS.
    #[arg(value_name = "file")]
    key: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = if !graviola_quic::util::is_cpu_supported() {
        Err("This processor is too old for the ISO creator.".into())
    } else if wants_window(&cli) {
        window(&cli)
    } else {
        headless::run(&cli)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn wants_window(cli: &Cli) -> bool {
    let terminal = cli.headless || cli.list || cli.release.is_some() || cli.folder.is_some();
    let screen = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    cfg!(target_os = "linux") && !terminal && screen
}

#[cfg(target_os = "linux")]
fn window(cli: &Cli) -> Result<(), String> {
    view::run(cli.output.clone())
        .map_err(|e| format!("can't open a window: {e}\nRun it with --headless instead."))
}

#[cfg(not(target_os = "linux"))]
fn window(cli: &Cli) -> Result<(), String> {
    headless::run(cli)
}
