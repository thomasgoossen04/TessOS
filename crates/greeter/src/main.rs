//! `tess-greeter`, the login screen: greetd runs it in a session of its own, and starts the
//! owner's session once it has logged them in and exited. `--simulate` shows it on any desktop.

#![allow(clippy::print_stderr)]

mod accounts;
mod greetd;
mod view;

use std::process::ExitCode;

fn main() -> ExitCode {
    let simulate = std::env::args().any(|arg| arg == "--simulate");
    match view::run(simulate) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
