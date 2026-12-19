//! One TessOS request, a root snapshot and owner-reviewed tools.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod action;
mod session;

use g1::cli::Args;
use std::io::{self, BufRead, Write};
use std::os::unix::fs::MetadataExt;
use std::process::ExitCode;
use std::time::Duration;
use tess_agent::{CONFIG, Strata};

/// Ask a local OpenAI-compatible model to manage TessOS.
#[derive(Args)]
struct Cli {
    /// Model server IP address. Requests use plain HTTP.
    host: Option<std::net::IpAddr>,
    /// Local server port for /v1/chat/completions.
    port: Option<u16>,
    /// Name of the model on the server.
    model: Option<String>,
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
        Input => "supply a model with --model or configure Strata in /etc/tessos/ai.conf, and give a request",
        Settings { reason: &'static str } => "{reason}",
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

fn settings(cli: &Cli, saved: Option<&str>) -> Result<Strata, Error> {
    let saved = saved
        .map(Strata::parse)
        .transpose()
        .map_err(|reason| Error::Settings { reason })?;
    let mut server = saved
        .as_ref()
        .map(|s| s.server)
        .unwrap_or_else(|| ([127, 0, 0, 1], 8080).into());
    if let Some(host) = cli.host {
        server.set_ip(host);
    }
    if let Some(port) = cli.port {
        server.set_port(port);
    }
    let model = cli
        .model
        .clone()
        .or_else(|| saved.map(|s| s.model))
        .ok_or(Error::Input)?;
    let settings = Strata { server, model };
    settings
        .check()
        .map_err(|reason| Error::Settings { reason })?;
    Ok(settings)
}

fn run(cli: Cli) -> Result<String, Error> {
    if cli.request.trim().is_empty() {
        return Err(Error::Input);
    }
    let saved = match std::fs::read_to_string(CONFIG) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let client = settings(&cli, saved.as_deref())?.client(Duration::from_secs(300));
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
    fn wizard_defaults_and_independent_overrides() {
        let saved = "provider=strata\nserver=10.0.2.2:8080\nmodel=Qwen4\n";
        let cli = Cli::try_parse(["hello"]).expect("no flags");
        assert!(settings(&cli, None).is_err());
        assert_eq!(settings(&cli, Some(saved)).expect("settings").file(), saved);
        let cli = Cli::try_parse(["--port", "9090", "hello"]).expect("port");
        assert_eq!(
            settings(&cli, Some(saved)).expect("settings").file(),
            saved.replace("8080", "9090")
        );
        let cli =
            Cli::try_parse(["--host", "127.0.0.1", "--model", "test", "hello"]).expect("manual");
        assert_eq!(
            settings(&cli, Some(saved)).expect("override"),
            settings(&cli, None).expect("manual")
        );
        assert!(settings(&cli, Some("provider=claude")).is_err());
    }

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
