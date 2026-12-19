//! One TessOS request, a root snapshot and owner-reviewed tools.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod action;
mod session;

use g1::cli::Args;
use g1::llm::{Client, Options};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::MetadataExt;
use std::process::ExitCode;
use std::time::Duration;

/// Ask a local OpenAI-compatible model to manage TessOS.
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
    /// Preview actions without running them. The model still receives the request.
    simulate: bool,
    /// What to do, for example "install htop".
    #[arg(positional)]
    request: String,
}

g1::error! {
    enum Error {
        Io { source: io::Error } => "I/O failed: {source}",
        File { source: g1::fs::Error } => "file write failed: {source}",
        Shell { source: g1::proc::Error } => "shell failed: {source}",
        Root => "run tess-agent as the owner, without sudo",
        Model { source: g1::llm::Error } => "model request failed: {source}",
        Input => "supply a model and a request",
        Declined => "owner declined the action",
        Failed { program: String } => "{program} failed",
        Incomplete => "model returned an incomplete answer",
        Limit => "model exceeded the session tool limit",
        Invalid => "unsupported tool, invalid argument or file outside tool limits",
    }
}

fn confirm(mut input: impl BufRead, mut output: impl Write, preview: &str) -> Result<(), Error> {
    write!(output, "{preview}? [y/N] ")?;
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
    if !cli.simulate && std::fs::metadata("/proc/self")?.uid() == 0 {
        return Err(Error::Root);
    }
    let base = std::env::current_dir()?;
    session::ask(&client, cli.request, |action| {
        action.perform(&base, cli.simulate, |preview| {
            let tty = io::BufReader::new(std::fs::File::open("/dev/tty")?);
            confirm(
                tty,
                std::fs::File::options().write(true).open("/dev/tty")?,
                preview,
            )
        })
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
            let result = confirm(answer.as_bytes(), &mut shown, "Run as root: pacman -S htop");
            assert_eq!(shown, b"Run as root: pacman -S htop? [y/N] ");
            assert_eq!(result.is_ok(), matches!(answer, "Y\n" | "yes\n"));
        }
    }
}
