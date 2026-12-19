//! Per-owner checkpoints, the reviewed terminal transaction and first-login startup.

use crate::choices::{BROWSERS, Choices};
use g1::llm::{DeJson, SerJson};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        Command::new("/usr/bin/swaybg")
            .args(["-m", "fill", "-i"])
            .arg(file)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn open_terminal(&self, choices: &Choices) -> Result<(), String> {
        choices.check()?;
        if !choices.picture.is_empty() && !Path::new(&choices.picture).is_file() {
            return Err("The wallpaper file is missing. Check its path.".into());
        }
        self.save(choices)?;
        write(&self.state("result"), "pending")?;
        let mut terminal = Command::new("/usr/bin/ghostty");
        if std::fs::read_dir("/sys/class/drm")
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                std::fs::read_to_string(entry.path().join("device/vendor"))
                    .is_ok_and(|v| v.trim() == "0x1af4")
            })
        {
            terminal.env("LIBGL_ALWAYS_SOFTWARE", "1");
        }
        run(terminal.args([
            "--gtk-single-instance=false",
            "-e",
            "/usr/bin/tess-setup",
            "--apply",
        ]))?;
        match std::fs::read_to_string(self.state("result")).as_deref() {
            Ok("done") => Ok(()),
            Ok("pending") | Err(_) => {
                Err("The terminal closed before setup finished. You can try again.".into())
            }
            Ok(error) => Err(error.into()),
        }
    }

    pub(crate) fn terminal(&self) -> Result<(), String> {
        let choices = self
            .load("setup.json")?
            .ok_or("Open tess-setup to choose your settings first.")?;
        let result = self.apply(&choices);
        write(
            &self.state("result"),
            result.as_ref().map_or_else(|e| e.as_str(), |_| "done"),
        )?;
        result
    }

    fn apply(&self, choices: &Choices) -> Result<(), String> {
        let mut out = io::stdout().lock();
        writeln!(
            out,
            "{}\n\nTake a root snapshot and apply these choices? [y/N]",
            choices.summary()
        )
        .map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "yes" | "y") {
            return Err("Setup cancelled. Your choices are saved.".into());
        }
        run(Command::new("/usr/bin/sudo").args([
            "-k",
            "--",
            "/usr/bin/snapper",
            "-c",
            "root",
            "create",
            "--cleanup-algorithm",
            "number",
            "--description",
            "tess-setup",
        ]))?;
        let packages = choices.packages();
        if !packages.is_empty() {
            run(Command::new("/usr/bin/sudo")
                .args(["-k", "--", "/usr/bin/pacman", "-S", "--needed", "--"])
                .args(&packages))?;
        }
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
    use tess_ui::Appearance;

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
