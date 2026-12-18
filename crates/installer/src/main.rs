//! `tess-installer` installs TessOS on a disk from the live system, erasing the disk: GPT with an
//! EFI partition and LUKS2, btrfs subvolumes for snapper, GRUB with bootable snapshots and a
//! minimal Hyprland session.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod config;
mod plan;

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use g1::cli::Args;

use config::Config;
use plan::{Ids, Step};

/// Install TessOS. Everything on the disk is erased. The disk passphrase and the user's password
/// are asked for, or read as two lines from stdin.
#[derive(Args)]
struct Cli {
    /// Disk to erase and install on, such as /dev/nvme0n1.
    disk: String,
    /// Name of the user to create.
    user: String,
    /// Name of the machine.
    #[arg(default = "tessos")]
    hostname: String,
    /// Time zone, such as Europe/Brussels.
    #[arg(default = "UTC")]
    timezone: String,
    /// Language and formats.
    #[arg(default = "en_US.UTF-8")]
    locale: String,
    /// Console keyboard layout.
    #[arg(default = "us")]
    keymap: String,
    /// Extra kernel parameters for the installed system.
    kernel_params: Option<String>,
    /// Erase the disk without asking.
    yes: bool,
}

fn main() -> ExitCode {
    match install(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn install(cli: Cli) -> Result<(), String> {
    if !Path::new("/run/archiso").exists() {
        return Err("tess-installer only runs on the TessOS live system".into());
    }
    if !Path::new("/sys/firmware/efi").exists() {
        return Err("TessOS needs a machine booted with UEFI".into());
    }
    let interactive = std::io::stdin().is_terminal();
    let mut config = Config {
        disk: cli.disk,
        user: cli.user,
        hostname: cli.hostname,
        timezone: cli.timezone,
        locale: cli.locale,
        keymap: cli.keymap,
        kernel_params: cli.kernel_params.unwrap_or_default(),
        passphrase: "-".into(),
        password: "-".into(),
    };
    config.check()?;
    check_system(&config)?;

    let about = output(&["lsblk", "-dno", "SIZE,MODEL", &config.disk])?;
    println!(
        "Everything on {} ({}) will be erased.",
        config.disk,
        about.trim()
    );
    if !cli.yes {
        let typed = ask(&format!("Type {} to continue: ", config.disk))?;
        if typed != config.disk {
            return Err("nothing was changed".into());
        }
    }
    config.passphrase = secret(
        "Disk passphrase (typed with a US layout at boot)",
        interactive,
    )?;
    config.password = secret(&format!("Password of {}", config.user), interactive)?;
    config.check()?;

    let ids = Ids {
        luks: uuid()?,
        btrfs: uuid()?,
        efi: uuid()?.chars().take(8).collect(),
    };
    for step in plan::steps(&config, &ids) {
        if let Err(e) = apply(&step) {
            // Leave the disk free for another attempt; either may have nothing to undo.
            let _ = Command::new("umount").args(["-R", plan::TARGET]).status();
            let _ = Command::new("cryptsetup")
                .args(["close", plan::MAPPING])
                .status();
            return Err(e);
        }
    }
    println!("TessOS is installed. Restart and remove the install medium.");
    Ok(())
}

/// Checks the choices against the running system.
fn check_system(config: &Config) -> Result<(), String> {
    let kind = output(&["lsblk", "-dno", "TYPE", &config.disk])?;
    if kind.trim() != "disk" {
        return Err(format!("{} is not a whole disk", config.disk));
    }
    if !output(&["lsblk", "-no", "MOUNTPOINTS", &config.disk])?
        .trim()
        .is_empty()
    {
        return Err(format!("{} is in use", config.disk));
    }
    if !Path::new("/usr/share/zoneinfo")
        .join(&config.timezone)
        .is_file()
    {
        return Err(format!("unknown time zone {}", config.timezone));
    }
    Ok(())
}

fn apply(step: &Step) -> Result<(), String> {
    match step {
        Step::Run { argv, input } => run(argv, input.as_deref()),
        Step::Write { path, contents } => {
            println!("> write {path}");
            std::fs::write(path, contents).map_err(|e| format!("can't write {path}: {e}"))
        }
        Step::Link { path, to } => {
            println!("> link {path} -> {to}");
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("can't remove {path}: {e}"))
                }
                _ => std::os::unix::fs::symlink(to, path)
                    .map_err(|e| format!("can't link {path}: {e}")),
            }
        }
    }
}

fn run(argv: &[String], input: Option<&str>) -> Result<(), String> {
    let line = argv.join(" ");
    println!("> {line}");
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let fail = |e: std::io::Error| format!("can't run {program}: {e}");
    let stdin = if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(stdin)
        .spawn()
        .map_err(fail)?;
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        pipe.write_all(input.as_bytes()).map_err(fail)?;
    }
    let status = child.wait().map_err(fail)?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("`{line}` failed: {status}"))
}

fn output(argv: &[&str]) -> Result<String, String> {
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn uuid() -> Result<String, String> {
    std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .map(|s| s.trim().to_string())
        .map_err(|e| format!("can't make a UUID: {e}"))
}

/// Prints `prompt` and reads one line without its line break.
fn ask(prompt: &str) -> Result<String, String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("can't read: {e}"))?;
    if read == 0 {
        return Err("input ended".into());
    }
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

/// Reads a password: from a terminal unseen and twice, otherwise one line.
fn secret(name: &str, interactive: bool) -> Result<String, String> {
    if !interactive {
        return ask("");
    }
    let hidden = |prompt: String| {
        let echo = |arg| Command::new("stty").arg(arg).status();
        echo("-echo").map_err(|e| format!("can't run stty: {e}"))?;
        let line = ask(&prompt);
        let _ = echo("echo");
        println!();
        line
    };
    loop {
        let first = hidden(format!("{name}: "))?;
        if !first.is_empty() && first == hidden(format!("{name} again: "))? {
            return Ok(first);
        }
        println!("Empty or not the same; try again.");
    }
}
