//! `tess-auth`, the password window of the desktop. It answers polkit, which programs ask for
//! administrator rights, and is the askpass program of `sudo`, `ssh` and `git`. See
//! `docs/auth/index.md`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod agent;
mod askpass;
mod helper;
mod view;

use std::process::ExitCode;

const USAGE: &str = "usage: tess-auth serve | askpass [PROMPT] | sudo ARGS... | --simulate";

fn run(args: &[String]) -> Result<bool, String> {
    let (command, rest) = args.split_first().ok_or(USAGE)?;
    match command.as_str() {
        "serve" if rest.is_empty() => agent::serve().map(|()| true),
        // The process of `serve` runs this for each request.
        "polkit" if rest.is_empty() => {
            tess_ui::i18n::init();
            agent::ask()
        }
        "askpass" => {
            tess_ui::i18n::init();
            askpass::run(rest)
        }
        "sudo" => Err(askpass::sudo(rest)),
        "--simulate" if rest.is_empty() => {
            tess_ui::i18n::init();
            view::show(view::View::sample(), true).map(|answer| answer.is_some())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        // The owner said no, which is nothing to report.
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("tess-auth: {error}");
            ExitCode::FAILURE
        }
    }
}
