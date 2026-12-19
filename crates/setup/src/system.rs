//! Per-owner checkpoints, the reviewed desktop transaction and first-login startup.

use crate::choices::{BROWSERS, Choices};
use g1::llm::{DeJson, SerJson};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tess_ui::Appearance;

fn write(path: &Path, text: &str) -> Result<(), String> {
    g1::fs::write_atomic(path, text.as_bytes()).map_err(|e| e.to_string())
}

fn run(command: &mut Command) -> Result<(), String> {
    let status = command.status().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} failed ({status})",
            command.get_program().to_string_lossy()
        ))
    }
}

const PROMPT: &str = "tess-setup-password";

/// Answer sudo's prompt once. Close the pipe before the program runs or sudo retries.
fn authenticate(mut input: impl BufRead, output: impl Write, password: &str) -> io::Result<bool> {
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
        }
        line.clear();
    }
    Ok(retry)
}

fn privileged(args: &[&str], password: &str, failure: &str) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err("Enter your account password.".into());
    }
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-k", "-S", "-p", &format!("\n{PROMPT}\n"), "--"])
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let retry = authenticate(
        BufReader::new(child.stderr.take().expect("piped stderr")),
        child.stdin.take().expect("piped stdin"),
        password,
    );
    let status = child.wait().map_err(|e| e.to_string())?;
    if retry.map_err(|e| e.to_string())? {
        return Err("Authentication failed. Check your account password and try again.".into());
    }
    if !status.success() {
        return Err(format!(
            "{failure} Check your password and sudo permissions."
        ));
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct Home(pub PathBuf);

impl Home {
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
        let choices = Choices::deserialize_json(&data).map_err(|_| format!("Invalid {file}"))?;
        choices.check()?;
        Ok(Some(choices))
    }

    pub(crate) fn wallpaper(&self, choices: &Choices) -> Result<(), String> {
        let path = Path::new("/usr/share/tessos/wallpapers").join(&choices.wallpaper);
        let file = if !choices.picture.is_empty() && Path::new(&choices.picture).is_file() {
            PathBuf::from(&choices.picture)
        } else {
            ["png", "jpg"]
                .map(|ext| path.with_extension(ext))
                .into_iter()
                .find(|p| p.is_file())
                .ok_or("Wallpaper is missing from the setup package.")?
        };
        // Replace the one showing the previous wallpaper; pkill fails when there is none.
        let uid = std::fs::metadata("/proc/self")
            .map_err(|e| e.to_string())?
            .uid();
        Command::new("/usr/bin/pkill")
            .args(["-u", &uid.to_string(), "-x", "swaybg"])
            .status()
            .map_err(|e| e.to_string())?;
        Command::new("/usr/bin/swaybg")
            .args(["-m", "fill", "-i"])
            .arg(file)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn preview(&self, choices: &Choices) -> Result<String, String> {
        choices.check()?;
        if !choices.picture.is_empty() && !Path::new(&choices.picture).is_file() {
            return Err("The wallpaper file is missing. Check its path.".into());
        }
        let packages = choices.packages();
        if packages.is_empty() {
            return Ok(String::new());
        }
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
            .args(packages)
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "Check the selected packages. {}",
                String::from_utf8_lossy(&output.stderr)
                    .trim()
                    .chars()
                    .take(240)
                    .collect::<String>()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    pub(crate) fn apply(
        &self,
        choices: &Choices,
        preview: &str,
        password: String,
        progress: impl Fn(&'static str),
    ) -> Result<(), String> {
        if self.preview(choices)? != preview {
            return Err("The package list changed. Review it again before applying.".into());
        }
        self.save(choices)?;
        progress("Authenticating and creating a snapshot…");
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
            "Could not create the root snapshot.",
        )?;
        let packages = choices.packages();
        if !packages.is_empty() && !preview.is_empty() {
            progress("Installing packages and dependencies…");
            let mut args = vec!["/usr/bin/pacman", "-S", "--needed", "--noconfirm", "--"];
            args.extend(packages.iter().map(String::as_str));
            privileged(
                &args,
                &password,
                "Package installation failed. Check your connection and package choices.",
            )?;
        }
        drop(password);
        progress("Saving desktop settings and notes…");
        let browser = BROWSERS[choices.browser].2;
        if !browser.is_empty() {
            for mime in [
                "text/html",
                "x-scheme-handler/http",
                "x-scheme-handler/https",
            ] {
                run(Command::new("/usr/bin/xdg-mime").args(["default", browser, mime]))?;
            }
        }
        self.personalize(choices)?;
        Appearance::parse(&choices.theme)
            .apply_desktop(&self.0)
            .map_err(|e| format!("Could not apply the desktop theme: {e}"))?;
        run(Command::new("/usr/bin/hyprctl").arg("reload"))?;
        write(&self.state("completed.json"), &choices.serialize_json())
    }

    fn personalize(&self, choices: &Choices) -> Result<(), String> {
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
        write(&config.join("desktop.lua"), &choices.desktop())?;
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
            assert_eq!(
                authenticate(stderr.as_bytes(), &mut sent, "sample").expect("pipe"),
                retry
            );
            assert_eq!(sent, expected.as_bytes());
        }
    }

    #[test]
    fn checkpoint_and_notes_are_separate_from_completion() {
        let home = Home(std::env::temp_dir().join(format!("tess-setup-{}", std::process::id())));
        std::fs::create_dir(&home.0).expect("scratch home");
        let mut choices = Choices::new(Appearance::default());
        choices.page = 4;
        choices.layout = 0;
        choices.name = "Personal".into();
        choices.browser = 1;
        choices.apps = vec!["firefox".into(), "kate".into()];
        choices.turns.push(crate::chat::simulate("music".into()));
        home.save(&choices).expect("save");
        assert_eq!(
            home.load("setup.json").expect("resume"),
            Some(choices.clone())
        );
        assert!(home.load("completed.json").expect("first boot").is_none());
        assert_eq!(choices.packages(), ["firefox", "kate"]);
        home.personalize(&choices).expect("notes");
        let read = |file: &str| std::fs::read_to_string(home.0.join(file)).expect("setup file");
        assert!(read(".config/tessos/desktop.lua").contains("float = true"));
        assert_eq!(read(".config/tessos/themes/Personal.conf"), choices.theme);
        assert!(read(".local/share/tessos/system/software/setup.md").contains("kate"));
        assert!(!read(".local/share/tessos/system/customization/setup.md").contains("music"));
        choices.apps.push("--help".into());
        assert!(choices.check().is_err());
        choices.apps.clear();
        choices.name = "../escape".into();
        assert!(choices.check().is_err());
        std::fs::remove_dir_all(home.0).expect("remove scratch home");
    }
}
