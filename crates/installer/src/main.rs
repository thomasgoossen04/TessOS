//! `tess-installer` installs TessOS on a disk from the live system, erasing the disk: GPT with an
//! EFI partition and optional LUKS2, btrfs subvolumes for snapper, GRUB or systemd-boot with bootable
//! snapshots and a minimal Hyprland session. The owner makes the choices in a full-screen wizard (`--gui`) or as
//! command line options; `--simulate` shows the wizard on any machine and changes nothing.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod boot;
mod config;
mod install;
mod machine;
mod packages;
mod plan;
mod wizard;

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, ExitCode};

use g1::cli::Args;

use config::{Channel, Config, Encryption, Loader};
use machine::{Machine, Windows, check_system, output};

/// Install TessOS. Everything on the disk is erased. The disk passphrase and the user's password
/// are read in order. With no encryption only the user password is needed.
#[derive(Args)]
struct Cli {
    /// Show the graphical setup wizard.
    gui: bool,
    /// Show the wizard with made-up hardware; nothing on this machine is changed.
    simulate: bool,
    /// With --simulate, let the installation fail.
    simulate_failure: bool,
    /// Disk to erase and install on, such as /dev/nvme0n1.
    disk: Option<String>,
    /// Name of the user to create.
    user: Option<String>,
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
    /// Disk encryption (full, partial or none).
    #[arg(default = "partial")]
    encryption: String,
    /// Boot loader: grub, or systemd-boot with signed files for Secure Boot.
    #[arg(default = "grub")]
    loader: String,
    /// Have the TPM unlock the disk, with systemd-boot and partial encryption.
    tpm: bool,
    /// Erase a Windows on the disk, or the boot loader of one on another disk.
    erase_windows: bool,
    /// Builds that updates come from: release or nightly. Those of the live system by default.
    channel: Option<String>,
    /// Extra kernel parameters for the installed system.
    kernel_params: Option<String>,
    /// Use the disk passphrase as the user's password and log the user in at startup.
    one_password: bool,
    /// Erase the disk without asking.
    yes: bool,
}

fn main() -> ExitCode {
    tess_ui::i18n::init();
    match start(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn start(cli: Cli) -> Result<(), String> {
    if cli.simulate {
        return wizard::run(Machine::simulated(cli.simulate_failure));
    }
    if !Path::new("/run/archiso").exists() {
        return Err("tess-installer only runs on the TessOS live system".into());
    }
    if !Path::new("/sys/firmware/efi").exists() {
        return Err("TessOS needs a machine booted with UEFI".into());
    }
    if cli.gui {
        return wizard::run(Machine::Real);
    }
    command_line(cli)
}

fn command_line(cli: Cli) -> Result<(), String> {
    let (Some(disk), Some(user)) = (cli.disk, cli.user) else {
        return Err("--disk and --user are needed, or --gui for the wizard".into());
    };
    let interactive = std::io::stdin().is_terminal();
    let windows = machine::windows(&disk)?;
    let mut config = Config {
        loader: match cli.loader.as_str() {
            "grub" => Loader::Grub,
            "systemd-boot" => Loader::Signed,
            _ => return Err("--loader must be grub or systemd-boot".into()),
        },
        tpm: cli.tpm,
        esp: match windows {
            Windows::StartsHere(esp) if !cli.erase_windows => Some(esp),
            _ => None,
        },
        erase_windows: cli.erase_windows,
        encryption: match cli.encryption.as_str() {
            "full" => Encryption::Full,
            "partial" => Encryption::Partial,
            "none" => Encryption::None,
            _ => return Err("--encryption must be full, partial or none".into()),
        },
        disk,
        user,
        hostname: cli.hostname,
        timezone: cli.timezone,
        locale: cli.locale,
        keymap: cli.keymap,
        appearance: Default::default(),
        gpus: machine::gpus(),
        channel: match cli.channel.as_deref() {
            None => machine::channel(),
            Some("release") => Channel::Release,
            Some("nightly") => Channel::Nightly,
            Some(_) => return Err("--channel must be release or nightly".into()),
        },
        ai: None,
        local: None,
        autologin: cli.one_password,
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
    if config.esp.is_some() {
        println!(
            "Windows on another disk starts from it, so its EFI partition {} stays.",
            config.efi_partition()
        );
    }
    println!("{}, {}", config.encryption.name(), config.loader.name());
    if !cli.yes {
        let typed = ask(&format!("Type {} to continue: ", config.disk))?;
        if typed != config.disk {
            return Err("nothing was changed".into());
        }
    }
    config.passphrase = match config.encryption {
        Encryption::None => String::new(),
        Encryption::Full => secret("Disk passphrase (US layout at boot)", interactive)?,
        Encryption::Partial => secret("Disk passphrase (GRUB snapshots use US keys)", interactive)?,
    };
    config.password = if config.autologin {
        config.passphrase.clone()
    } else {
        secret(&format!("Password of {}", config.user), interactive)?
    };
    config.check()?;

    install::install(&config, None)?;
    println!("TessOS is installed. Restart and remove the install medium.");
    Ok(())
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
