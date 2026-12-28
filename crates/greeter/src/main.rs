//! `tess-greeter`, the login screen: greetd runs it in a session of its own, and starts the
//! owner's session once it has logged them in and exited. `--simulate` shows it on any desktop.
//! `tess-greeter session` is what runs in that session.

#![allow(clippy::print_stderr)]

mod accounts;
mod greetd;
mod power;
mod session;
mod view;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("session") {
        return session::run(args.next().as_deref());
    }
    let simulate = std::env::args().any(|arg| arg == "--simulate");
    match view::run(simulate) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
