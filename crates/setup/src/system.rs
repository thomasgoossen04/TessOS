//! Per-owner checkpoints, the reviewed desktop transaction and first-login startup.

use crate::choices::{BROWSERS, Choices};
use g1::llm::{DeJson, SerJson};
use g1::uic::tr;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tess_plugins::Owner;
use tess_ui::Appearance;
use tess_ui::oled::Oled;
use tess_wallpaper::{Config, Source};

fn write(path: &Path, text: &str) -> Result<(), String> {
    g1::fs::write_atomic(path, text.as_bytes()).map_err(|e| e.to_string())
}

fn run(command: &mut Command, log: &dyn Fn(String)) -> Result<(), String> {
    let output = command.output().map_err(|e| e.to_string())?;
    for text in [&output.stdout, &output.stderr] {
        String::from_utf8_lossy(text)
            .lines()
            .for_each(|line| log(line.to_owned()));
    }
    let status = output.status;
    if status.success() {
        Ok(())
    } else {
        Err(tr!(
            "{program} failed ({status})",
            program = command.get_program().to_string_lossy(),
            status = status
        ))
    }
}

const PROMPT: &str = "tess-setup-password";
const AUR_PROMPT: &str = "tess-setup-sudo:";

/// Where each part of applying starts on the progress bar, in percent.
const SNAPSHOT: u8 = 5;
pub(crate) const PACKAGES_FROM: u8 = 15;
pub(crate) const PACKAGES_TO: u8 = 85;
const THEMING: u8 = 92;

struct Plan {
    preview: String,
    repo: Vec<String>,
    repo_preview: String,
    aur: Vec<String>,
}

/// Extracts `(name, version)` pairs from `yay -Si --aur` output.
fn parse_aur_info(output: &str) -> Vec<(String, String)> {
    let mut packages = Vec::new();
    let mut name = None;
    for line in output.lines() {
        if let Some((key, value)) = line.split_once(':') {
            match key.trim() {
                "Name" => name = Some(value.trim().to_owned()),
                "Version" => {
                    if let Some(pkg) = name.take() {
                        packages.push((pkg, value.trim().to_owned()));
                    }
                }
                _ => {}
            }
        }
    }
    packages
}

/// Answers sudo prompts emitted without a trailing newline while forwarding other stderr lines.
fn authenticate_stream(
    mut input: impl Read,
    mut output: impl Write,
    password: &str,
    log: &dyn Fn(String),
) -> io::Result<bool> {
    const MAX_PROMPTS: usize = 16;
    let prompt = AUR_PROMPT.as_bytes();
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    let mut answered = 0usize;
    let mut retry = false;
    while input.read(&mut byte)? != 0 {
        let ch = byte[0];
        if ch == b'\n' {
            let text = String::from_utf8_lossy(&buf);
            let text = text.trim_end();
            if !text.is_empty() && !text.contains(AUR_PROMPT) {
                if text.contains("Sorry, try again") {
                    retry = true;
                }
                log(text.to_owned());
            }
            buf.clear();
            continue;
        }
        buf.push(ch);
        if buf.ends_with(prompt) {
            let prefix = &buf[..buf.len() - prompt.len()];
            let text = String::from_utf8_lossy(prefix);
            let text = text.trim_end();
            if !text.is_empty() {
                log(text.to_owned());
            }
            buf.clear();
            if answered < MAX_PROMPTS && !retry {
                output.write_all(password.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
                answered += 1;
            } else {
                retry = true;
            }
        }
    }
    if !buf.is_empty() {
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim_end();
        if !text.is_empty() && !text.contains(AUR_PROMPT) {
            log(text.to_owned());
        }
    }
    Ok(retry)
}

/// Installs AUR packages as the owner through `/usr/local/bin/yay`, which checks them with
/// `tess-aur` before building.
fn install_aur(
    packages: &[String],
    password: &str,
    output: &Path,
    log: &(dyn Fn(String) + Sync),
) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(tr!("Enter your account password."));
    }
    let fail = |e: io::Error| e.to_string();
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output)
        .map_err(fail)?;
    let mut read = std::fs::File::open(output).map_err(fail)?;
    read.seek(io::SeekFrom::End(0)).map_err(fail)?;
    let mut read = BufReader::new(read);
    let sudoflags = format!("-S -p {AUR_PROMPT}");
    let mut child = Command::new("/usr/local/bin/yay")
        .args([
            "-S",
            "--aur",
            "--needed",
            "--noconfirm",
            "--answerclean",
            "None",
            "--answerdiff",
            "None",
            "--answeredit",
            "None",
            "--mflags",
            "--noconfirm",
            "--sudo",
            "/usr/bin/sudo",
            "--sudoflags",
            &sudoflags,
            "--",
        ])
        .args(packages)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(written)
        .spawn()
        .map_err(fail)?;
    let stderr = child.stderr.take().expect("piped stderr");
    let stdin = child.stdin.take().expect("piped stdin");
    let (retry, status) = std::thread::scope(|scope| {
        let prompt = scope.spawn(move || authenticate_stream(stderr, stdin, password, log));
        let mut line = Vec::new();
        let status = loop {
            let status = child.try_wait();
            if let Err(e) = follow(&mut read, &mut line, log) {
                break Err(e);
            }
            match status {
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Ok(Some(status)) => break Ok(status),
                Err(e) => break Err(e),
            }
        };
        (prompt.join(), status)
    });
    if retry
        .map_err(|_| "Could not read from yay.")?
        .map_err(fail)?
    {
        return Err(tr!("Authentication failed while installing AUR packages."));
    }
    if !status.map_err(fail)?.success() {
        return Err(tr!(
            "AUR package installation failed. Check the log and package choices."
        ));
    }
    Ok(())
}

/// Passes on the complete lines added to `output` since the last call.
fn follow(output: &mut impl BufRead, line: &mut Vec<u8>, log: &dyn Fn(String)) -> io::Result<()> {
    while output.read_until(b'\n', line)? != 0 && line.ends_with(b"\n") {
        log(String::from_utf8_lossy(line).trim_end().to_owned());
        line.clear();
    }
    Ok(())
}

/// Answer sudo's prompt once. Close the pipe before the program runs or sudo retries.
fn authenticate(
    mut input: impl BufRead,
    output: impl Write,
    password: &str,
    log: &dyn Fn(String),
) -> io::Result<bool> {
    let mut pipe = Some(output);
    let mut line = Vec::new();
    let mut retry = false;
    while input.read_until(b'\n', &mut line)? != 0 {
        if line.strip_suffix(b"\n") == Some(PROMPT.as_bytes()) {
            if let Some(mut writer) = pipe.take() {
                writer.write_all(password.as_bytes())?;
                writer.write_all(b"\n")?;
            } else {
                retry = true;
            }
        } else {
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end();
            if !text.is_empty() {
                log(text.to_owned());
            }
        }
        line.clear();
    }
    Ok(retry)
}

/// Runs `args` as root, logging what it prints. The command writes to a file rather than a pipe,
/// so it is not cut off in the middle of a transaction when this program is closed.
fn privileged(
    args: &[&str],
    password: &str,
    failure: &str,
    output: &Path,
    log: &(dyn Fn(String) + Sync),
) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(tr!("Enter your account password."));
    }
    let fail = |e: io::Error| e.to_string();
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output)
        .map_err(fail)?;
    let mut read = std::fs::File::open(output).map_err(fail)?;
    read.seek(io::SeekFrom::End(0)).map_err(fail)?;
    let mut read = BufReader::new(read);
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-k", "-S", "-p", &format!("\n{PROMPT}\n"), "--"])
        .args(["/usr/bin/sh", "-c", "exec \"$@\" 2>&1", "sh"])
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(written)
        .spawn()
        .map_err(fail)?;
    let stderr = BufReader::new(child.stderr.take().expect("piped stderr"));
    let stdin = child.stdin.take().expect("piped stdin");
    let (retry, status) = std::thread::scope(|scope| {
        let prompt = scope.spawn(move || authenticate(stderr, stdin, password, log));
        let mut line = Vec::new();
        let status = loop {
            let status = child.try_wait();
            if let Err(e) = follow(&mut read, &mut line, log) {
                break Err(e);
            }
            match status {
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Ok(Some(status)) => break Ok(status),
                Err(e) => break Err(e),
            }
        };
        (prompt.join(), status)
    });
    if retry
        .map_err(|_| "Could not read from sudo.")?
        .map_err(fail)?
    {
        return Err(tr!(
            "Authentication failed. Check your account password and try again."
        ));
    }
    if !status.map_err(fail)?.success() {
        return Err(tr!(
            "{failure} Check your password and sudo permissions.",
            failure = failure
        ));
    }
    Ok(())
}

/// Whether the owner may use sudo.
pub(crate) fn is_admin() -> bool {
    Command::new("/usr/bin/id")
        .arg("-Gn")
        .output()
        .is_ok_and(|out| lists_admins(&String::from_utf8_lossy(&out.stdout)))
}

fn lists_admins(groups: &str) -> bool {
    groups.split_whitespace().any(|group| group == "wheel")
}

fn owner_name() -> Result<String, String> {
    let output = Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[derive(Clone)]
pub(crate) struct Home(pub PathBuf);

impl Home {
    /// Gives an account without sudo the desktop the wizard starts with, and finishes setup.
    pub(crate) fn use_defaults(&self) -> Result<(), String> {
        let choices = Choices::new(Appearance::load());
        self.save(&choices)?;
        self.personalize(&choices)?;
        self.save_wallpaper(&choices)?;
        write(&self.state("completed.json"), &choices.serialize_json())?;
        run(
            Command::new("/usr/bin/hyprctl").arg("reload"),
            &|_: String| {},
        )
    }

    fn state(&self, file: &str) -> PathBuf {
        self.0.join(".local/state/tessos").join(file)
    }

    pub(crate) fn save(&self, choices: &Choices) -> Result<(), String> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(self.state(""))
            .map_err(|e| e.to_string())?;
        write(&self.state("setup.json"), &choices.serialize_json())
    }

    pub(crate) fn load(&self, file: &str) -> Result<Option<Choices>, String> {
        let data = match std::fs::read_to_string(self.state(file)) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let choices =
            Choices::deserialize_json(&data).map_err(|_| tr!("Invalid {file}", file = file))?;
        choices.check()?;
        Ok(Some(choices))
    }

    /// Gives the monitors the chosen wallpaper and starts the service that shows it. When setup is
    /// revisited and the choice is as it was `before`, what the owner picked in Settings stays.
    pub(crate) fn wallpaper(
        &self,
        choices: &Choices,
        before: Option<&Choices>,
    ) -> Result<(), String> {
        let same = |b: &Choices| b.wallpaper == choices.wallpaper && b.picture == choices.picture;
        if !before.is_some_and(same) {
            self.save_wallpaper(choices)?;
        }
        tess_wallpaper::start()
    }

    fn save_wallpaper(&self, choices: &Choices) -> Result<(), String> {
        let mut config = Config::load(&self.0);
        config.all = if choices.picture.is_empty() {
            Source::Preset(choices.wallpaper.clone())
        } else {
            Source::File(tess_wallpaper::config::check_path(&choices.picture)?)
        };
        config.save(&self.0)
    }

    fn resolve(&self, choices: &Choices) -> Result<Plan, String> {
        choices.check()?;
        if !choices.picture.is_empty() && !Path::new(&choices.picture).is_file() {
            return Err(tr!("The wallpaper file is missing. Check its path."));
        }
        let packages = choices.packages();
        if packages.is_empty() {
            return Ok(Plan {
                preview: String::new(),
                repo: Vec::new(),
                repo_preview: String::new(),
                aur: Vec::new(),
            });
        }
        let all = Command::new("/usr/bin/pacman")
            .args([
                "-S",
                "--needed",
                "--print",
                "--print-format",
                "%n %v",
                "--noconfirm",
                "--",
            ])
            .args(&packages)
            .output()
            .map_err(|e| e.to_string())?;
        if all.status.success() {
            let preview = String::from_utf8_lossy(&all.stdout).trim().to_owned();
            return Ok(Plan {
                repo_preview: preview.clone(),
                preview,
                repo: packages,
                aur: Vec::new(),
            });
        }
        let mut repo = Vec::new();
        let mut aur = Vec::new();
        for name in packages {
            let status = Command::new("/usr/bin/pacman")
                .args(["-S", "--needed", "--print", "--noconfirm", "--", &name])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                repo.push(name);
            } else {
                aur.push(name);
            }
        }
        let mut lines = Vec::new();
        let repo_preview = if repo.is_empty() {
            String::new()
        } else {
            let output = Command::new("/usr/bin/pacman")
                .args([
                    "-S",
                    "--needed",
                    "--print",
                    "--print-format",
                    "%n %v",
                    "--noconfirm",
                    "--",
                ])
                .args(&repo)
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(tr!(
                    "Check the selected packages. {details}",
                    details = String::from_utf8_lossy(&output.stderr)
                        .trim()
                        .chars()
                        .take(240)
                        .collect::<String>()
                ));
            }
            let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !text.is_empty() {
                lines.push(text.clone());
            }
            text
        };
        if !aur.is_empty() {
            let check = Command::new("/usr/bin/tess-aur")
                .arg("check")
                .args(&aur)
                .output()
                .map_err(|e| e.to_string())?;
            if check.status.code() == Some(1) {
                return Err(tr!(
                    "Blocked by tess-aur:\n{blocked}\nRemove listed packages or inspect them manually with yay.",
                    blocked = String::from_utf8_lossy(&check.stdout).trim()
                ));
            }
            let info = Command::new("/usr/local/bin/yay")
                .args(["-Si", "--aur", "--"])
                .args(&aur)
                .output()
                .map_err(|e| e.to_string())?;
            if !info.status.success() {
                return Err(tr!(
                    "Check the selected packages. {details}",
                    details = String::from_utf8_lossy(&info.stderr)
                        .trim()
                        .chars()
                        .take(240)
                        .collect::<String>()
                ));
            }
            let found = parse_aur_info(&String::from_utf8_lossy(&info.stdout));
            for name in &aur {
                if !found.iter().any(|(pkg, _)| pkg == name) {
                    return Err(tr!(
                        "Package {name} was not found in official repositories or the AUR.",
                        name = name
                    ));
                }
            }
            for (name, version) in found {
                lines.push(format!("{name} {version} (AUR)"));
            }
        }
        Ok(Plan {
            preview: lines.join("\n"),
            repo,
            repo_preview,
            aur,
        })
    }

    pub(crate) fn preview(&self, choices: &Choices) -> Result<String, String> {
        self.resolve(choices).map(|plan| plan.preview)
    }

    pub(crate) fn apply(
        &self,
        choices: &Choices,
        preview: &str,
        password: String,
        progress: impl Fn(String, u8),
        log: &(dyn Fn(String) + Sync),
    ) -> Result<(), String> {
        let plan = self.resolve(choices)?;
        if plan.preview != preview {
            return Err(tr!(
                "The package list changed. Review it again before applying."
            ));
        }
        self.save(choices)?;
        let output = self.state("setup.log");
        std::fs::write(&output, "").map_err(|e| e.to_string())?;
        progress(tr!("Authenticating and creating a snapshot…"), SNAPSHOT);
        privileged(
            &[
                "/usr/bin/snapper",
                "-c",
                "root",
                "create",
                "--cleanup-algorithm",
                "number",
                "--description",
                "tess-setup",
            ],
            &password,
            &tr!("Could not create the root snapshot."),
            &output,
            log,
        )?;
        if !plan.repo.is_empty() && !plan.repo_preview.is_empty() {
            progress(tr!("Installing packages and dependencies…"), PACKAGES_FROM);
            let mut args = vec!["/usr/bin/pacman", "-S", "--needed", "--noconfirm", "--"];
            args.extend(plan.repo.iter().map(String::as_str));
            let install = tess_plugins::fresh(&args);
            let args: Vec<&str> = install.iter().map(String::as_str).collect();
            privileged(
                &args,
                &password,
                &tr!("Package installation failed. Check your connection and package choices."),
                &output,
                log,
            )?;
        }
        if !plan.aur.is_empty() {
            progress(tr!("Checking and building AUR packages…"), PACKAGES_FROM);
            install_aur(&plan.aur, &password, &output, log)?;
        }
        let plugins = choices.chosen_plugins();
        if !plugins.is_empty() {
            progress(tr!("Setting up plugins…"), PACKAGES_TO);
        }
        for plugin in &plugins {
            for command in plugin.after_install(&owner_name()?)? {
                let args: Vec<&str> = command.iter().map(String::as_str).collect();
                let failure = tr!("Could not set up {name}.", name = plugin.name);
                privileged(&args, &password, &failure, &output, log)?;
            }
        }
        progress(tr!("Updating the disk unlock screen…"), PACKAGES_TO);
        privileged(
            &["/usr/bin/tess-boot-theme", &choices.theme],
            &password,
            &tr!("Could not update the disk unlock screen."),
            &output,
            log,
        )?;
        drop(password);
        progress(tr!("Saving desktop settings and notes…"), PACKAGES_TO);
        let browser = BROWSERS[choices.browser].2;
        if !browser.is_empty() {
            for mime in [
                "text/html",
                "x-scheme-handler/http",
                "x-scheme-handler/https",
            ] {
                run(
                    Command::new("/usr/bin/xdg-mime").args(["default", browser, mime]),
                    log,
                )?;
            }
        }
        self.personalize(choices)?;
        let changed = self.protect(choices)?;
        for plugin in &plugins {
            log(format!("Turning on {}", plugin.name));
            Owner::new(&self.0).enable(&plugin.id)?;
        }
        progress(tr!("Applying the theme…"), THEMING);
        Appearance::parse(&choices.theme)
            .apply_desktop(&self.0)
            .map_err(|e| tr!("Could not apply the desktop theme: {error}", error = e))?;
        run(Command::new("/usr/bin/hyprctl").arg("reload"), log)?;
        for [command, argument] in changed.requests() {
            let mut hyprctl = Command::new("/usr/bin/hyprctl");
            hyprctl.arg(command);
            if !argument.is_empty() {
                hyprctl.arg(argument);
            }
            run(&mut hyprctl, log)?;
        }
        // Settings changes the protection from here on.
        let choices = Choices {
            oled: Vec::new(),
            ..choices.clone()
        };
        self.save(&choices)?;
        write(&self.state("completed.json"), &choices.serialize_json())
    }

    /// Gives the monitors with a chosen preset its protection. The others keep theirs.
    fn protect(&self, choices: &Choices) -> Result<tess_bar::oled::Changed, String> {
        let mut oled = Oled::load(&self.0);
        let mut chosen = false;
        for (monitor, preset) in choices.protection() {
            oled.monitors
                .insert(monitor.to_owned(), preset.protection());
            chosen = true;
        }
        if chosen {
            tess_bar::oled::save(&self.0, &oled)
        } else {
            Ok(Default::default())
        }
    }

    fn personalize(&self, choices: &Choices) -> Result<(), String> {
        crate::bash::apply(&self.0, choices)?;
        let config = self.0.join(".config/tessos");
        write(&config.join("theme.conf"), &choices.theme)?;
        if !choices.name.trim().is_empty() {
            write(
                &config
                    .join("themes")
                    .join(format!("{}.conf", choices.name.trim())),
                &choices.theme,
            )?;
        }
        // What the settings app keeps in the file stays.
        let desktop = config.join("desktop.lua");
        let old = std::fs::read_to_string(&desktop).unwrap_or_default();
        write(
            &desktop,
            &tess_bar::keep_settings_blocks(&old, &choices.desktop()),
        )?;
        let panels = choices.panels();
        let bar_conf = tess_bar::format_config(&panels.to_config());
        write(&config.join("bar.conf"), &bar_conf)?;
        let shell_path = config.join("shell.conf");
        let existing_shell = std::fs::read_to_string(&shell_path).unwrap_or_default();
        let updated_shell = tess_chat::ensure_shell_conf_section(
            &tess_search::ensure_shell_conf_section(&tess_bar::ensure_desktop_icons(
                &tess_bar::update_shell_conf(&existing_shell, panels),
            )),
        );
        write(&shell_path, &updated_shell)?;
        let notes = self.0.join(".local/share/tessos/system");
        for topic in ["customization", "software", "hardware", "troubleshooting"] {
            std::fs::create_dir_all(notes.join(topic)).map_err(|e| e.to_string())?;
        }
        let rules = notes.join("AGENTS.md");
        if !rules.exists() {
            write(
                &rules,
                "# This TessOS system\n\nReview customization/setup.md and software/setup.md before making changes. Ask the owner before privileged actions. Keep system notes free of secrets.\n",
            )?;
        }
        write(
            &notes.join("customization/setup.md"),
            &format!("# Desktop setup\n\n{}\n", choices.summary()),
        )?;
        write(
            &notes.join("software/setup.md"),
            &format!(
                "# Packages selected during setup\n\n{}\n",
                choices.packages().join("\n")
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_ui::oled::Preset;

    #[test]
    fn only_wheel_may_use_sudo() {
        assert!(lists_admins("alex wheel uucp\n"));
        assert!(!lists_admins("sam wheelhouse\n"));
    }

    #[test]
    fn only_a_sudo_prompt_gets_one_line_of_input() {
        let prompt = format!("\n{PROMPT}\n");
        for (stderr, expected, retry) in [
            ("no password needed\n".to_string(), "", false),
            (prompt.clone(), "sample\n", false),
            (
                format!("{prompt}incorrect password{prompt}"),
                "sample\n",
                true,
            ),
        ] {
            let mut sent = Vec::new();
            let lines = std::cell::RefCell::new(Vec::new());
            let log = |line| lines.borrow_mut().push(line);
            assert_eq!(
                authenticate(stderr.as_bytes(), &mut sent, "sample", &log).expect("pipe"),
                retry
            );
            assert!(!lines.borrow().iter().any(|line| line.contains(PROMPT)));
            assert_eq!(sent, expected.as_bytes());
        }
    }

    #[test]
    fn only_whole_lines_of_output_are_passed_on() {
        let lines = std::cell::RefCell::new(Vec::new());
        let log = |line| lines.borrow_mut().push(line);
        let mut rest = Vec::new();
        follow(&mut &b"one\ntw"[..], &mut rest, &log).expect("read");
        follow(&mut &b"o\n"[..], &mut rest, &log).expect("read");
        assert_eq!(*lines.borrow(), ["one", "two"]);
    }

    #[test]
    fn aur_info_and_sudo_stream_are_parsed_cleanly() {
        let info = "\
Repository      : aur
Name            : spotify
Version         : 1:1.2.63-1
Description     : Music player

Repository      : aur
Name            : visual-studio-code-bin
Version         : 1.99.0-1
";
        assert_eq!(
            parse_aur_info(info),
            [
                ("spotify".into(), "1:1.2.63-1".into()),
                ("visual-studio-code-bin".into(), "1.99.0-1".into()),
            ]
        );
        let mut sent = Vec::new();
        let lines = std::cell::RefCell::new(Vec::new());
        let log = |line| lines.borrow_mut().push(line);
        let stream = format!("building\n{AUR_PROMPT}installing\n{AUR_PROMPT}");
        assert!(
            !authenticate_stream(stream.as_bytes(), &mut sent, "sample", &log).expect("stream")
        );
        assert_eq!(sent, b"sample\nsample\n");
        assert_eq!(*lines.borrow(), ["building", "installing"]);

        let mut sent = Vec::new();
        let failed = format!("{AUR_PROMPT}Sorry, try again.\n{AUR_PROMPT}");
        assert!(authenticate_stream(failed.as_bytes(), &mut sent, "sample", &log).expect("retry"));
        assert_eq!(sent, b"sample\n");
    }

    #[test]
    fn checkpoint_and_notes_are_separate_from_completion() {
        let home = Home(std::env::temp_dir().join(format!("tess-setup-{}", std::process::id())));
        std::fs::create_dir(&home.0).expect("scratch home");
        let mut choices = Choices::new(Appearance::default());
        choices.page = 4;
        choices.name = "Personal".into();
        choices.browser = 1;
        choices.apps = vec!["firefox".into(), "kate".into()];
        home.save(&choices).expect("save");
        assert_eq!(
            home.load("setup.json").expect("resume"),
            Some(choices.clone())
        );
        assert!(home.load("completed.json").expect("first boot").is_none());
        let legacy = choices.serialize_json().replace(
            "}",
            ",\"turns\":[{\"question\":\"q\",\"answer\":\"a\",\"packages\":[]}]}",
        );
        std::fs::write(home.state("setup.json"), legacy).expect("legacy checkpoint");
        assert_eq!(
            home.load("setup.json").expect("legacy resume"),
            Some(choices.clone())
        );
        assert_eq!(choices.packages(), ["firefox", "kate"]);
        home.personalize(&choices).expect("notes");
        let read = |file: &str| std::fs::read_to_string(home.0.join(file)).expect("setup file");
        assert!(read(".config/tessos/desktop.lua").contains("float = true"));
        assert!(read(".config/tessos/bar.conf").contains("[bar]"));
        assert!(read(".config/tessos/shell.conf").contains("widget = bar"));
        assert!(read(".config/tessos/shell.conf").contains("[desktop]\nmonitor = all\n"));
        assert_eq!(read(".config/tessos/themes/Personal.conf"), choices.theme);
        home.save_wallpaper(&choices).expect("wallpaper");
        let shown = Config::load(&home.0).all;
        assert_eq!(shown, Source::Preset(choices.wallpaper.clone()));
        choices.picture = "/home/me/sea.png".into();
        home.save_wallpaper(&choices).expect("picture");
        assert!(read(".config/tessos/wallpaper.conf").contains("= /home/me/sea.png\n"));
        assert!(read(".local/share/tessos/system/software/setup.md").contains("kate"));
        std::fs::write(
            home.0.join(".config/tessos/hypridle.conf"),
            "general {\n}\n",
        )
        .expect("idle config");
        choices.protect("DP-1", Preset::Balanced);
        choices.protect("DP-1", Preset::Maximum);
        choices.check().expect("a preset");
        assert_eq!(choices.oled, ["DP-1=maximum"]);
        assert!(home.protect(&choices).expect("protected").idle);
        let oled = Oled::load(&home.0);
        assert_eq!(oled.of("DP-1"), Preset::Maximum.protection());
        assert_eq!(oled.monitors.len(), 1);
        choices.oled = vec!["DP-1=most".into()];
        assert!(choices.check().is_err());
        choices.oled.clear();
        choices.apps.push("--help".into());
        assert!(choices.check().is_err());
        choices.apps.clear();
        choices.plugins = vec!["dev".into()];
        assert!(choices.check().is_ok());
        assert_eq!(choices.packages(), ["firefox", "tess-dev"]);
        assert!(choices.summary().contains("Plugins: Development\n"));
        choices.plugins.push("no-such-plugin".into());
        assert!(choices.check().is_err());
        choices.plugins.clear();
        choices.name = "../escape".into();
        assert!(choices.check().is_err());
        std::fs::remove_dir_all(home.0).expect("remove scratch home");
    }
}
