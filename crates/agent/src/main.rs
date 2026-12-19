//! One TessOS request, a root snapshot and an owner-reviewed package tool.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod session;

use g1::cli::Args;
use g1::llm::{Client, Options};
use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode};
use std::time::Duration;

/// Ask a local OpenAI-compatible model to manage TessOS packages.
#[derive(Args)]
struct Cli {
    /// Model server IP address. Requests use plain HTTP.
    #[arg(default = "127.0.0.1")]
    host: std::net::IpAddr,
    /// Local server port for /v1/chat/completions.
    #[arg(default = 8080)]
    port: u16,
    /// Name of the model on the server.
    model: String,
    /// Show system commands without executing them. The model still receives the request.
    simulate: bool,
    /// What to do, for example "install htop".
    #[arg(positional)]
    request: String,
}

g1::error! {
    enum Error {
        Io { source: io::Error } => "terminal or command failed: {source}",
        Model { source: g1::llm::Error } => "model request failed: {source}",
        Input => "supply a model and a request",
        Declined => "owner declined the command",
        Failed { program: String } => "{program} failed",
        Incomplete => "model returned an incomplete answer",
        Limit => "model exceeded the session tool limit",
        Invalid => "model requested an unsupported tool or invalid package",
    }
}

fn confirm(mut input: impl BufRead, mut output: impl Write, args: &[&str]) -> Result<(), Error> {
    write!(output, "Run as root: {}? [y/N] ", args.join(" "))?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim().eq_ignore_ascii_case("y") || answer.trim().eq_ignore_ascii_case("yes") {
        Ok(())
    } else {
        Err(Error::Declined)
    }
}

fn run(cli: Cli) -> Result<String, Error> {
    if cli.model.trim().is_empty() || cli.request.trim().is_empty() {
        return Err(Error::Input);
    }
    let client = Client::new(Options {
        base_url: format!(
            "http://{}/v1",
            std::net::SocketAddr::new(cli.host, cli.port)
        ),
        model: cli.model,
        timeout: Some(Duration::from_secs(300)),
        ..Default::default()
    });
    session::ask(&client, cli.request, |args| {
        if cli.simulate {
            eprintln!("Simulation: would run as root: {}", args.join(" "));
            return Ok("Simulated only. No changes made.");
        }
        let tty = io::BufReader::new(std::fs::File::open("/dev/tty")?);
        confirm(
            tty,
            std::fs::File::options().write(true).open("/dev/tty")?,
            args,
        )?;
        let status = Command::new("/usr/bin/sudo")
            .args(["-k", "--"])
            .args(args)
            .stdin(std::fs::File::open("/dev/tty")?)
            .status()?;
        if !status.success() {
            return Err(Error::Failed {
                program: args[0].into(),
            });
        }
        Ok("Command succeeded.")
    })
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(answer) => {
            for line in answer.lines() {
                println!("{}", line.replace(char::is_control, "�"));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("tess-agent: {}", error.to_string().escape_debug());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_approval_allows_the_displayed_command() {
        for answer in ["", "\n", "no\n", "yes please\n", "Y\n", "yes\n"] {
            let mut shown = Vec::new();
            let result = confirm(answer.as_bytes(), &mut shown, &["pacman", "-S", "htop"]);
            assert_eq!(shown, b"Run as root: pacman -S htop? [y/N] ");
            assert_eq!(result.is_ok(), matches!(answer, "Y\n" | "yes\n"));
        }
    }
}
