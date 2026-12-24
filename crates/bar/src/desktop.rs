//! What a popup starts and has to outlive it: giving the desktop a look and starting the AI. Opening
//! another popup ends the one before it at once, so both run as a `tess-bar` of their own.

use crate::system;
use g1::uic::{Mode, ThemePreset};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tess_bar::theme;
use tess_ui::Appearance;

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is unset".into())
}

fn spawn(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

fn notify(summary: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["--app-name", "TessOS", "--", summary, body])
        .status();
}

/// Keeps `look` as the owner's choice and has the desktop follow it.
pub(crate) fn choose_look(look: Appearance) {
    let done = home()
        .and_then(|home| theme::save(&home, look))
        .and_then(|()| spawn(&["apply-look"]));
    if let Err(e) = done {
        std::thread::spawn(move || notify("The theme wasn't changed", &e));
    }
}

/// `tess-bar apply-look`: gives the desktop the look in `theme.conf`. One runs at a time and reads
/// the file once it is its turn, so the last of several quick choices is the one that stays.
pub(crate) fn apply_look() -> Result<(), String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is unset")?;
    let _turn = g1::fs::FileLock::exclusive(PathBuf::from(runtime).join("tess-bar-look.lock"))
        .map_err(|e| e.to_string())?;
    let done = theme::apply(&home()?, Appearance::load(), || {
        crate::hypr::request("reload").map(drop)
    });
    if let Err(e) = &done {
        notify("The theme was only partly applied", e);
    }
    done
}

/// `tess-bar theme [<name>] [light|dark]`: shows the desktop's theme, or gives it another.
pub(crate) fn set_theme(words: &[&str]) -> Result<(), String> {
    let now = Appearance::load();
    if words.is_empty() {
        let names: Vec<_> = ThemePreset::ALL.iter().map(|p| p.name()).collect();
        println!(
            "{}, {}\nThemes: {}",
            now.preset.name(),
            if now.mode == Mode::Light {
                "light"
            } else {
                "dark"
            },
            names.join(", ")
        );
        return Ok(());
    }
    theme::save(&home()?, chosen(now, words)?)?;
    apply_look()
}

/// `tess-bar colors [<palette>|own] [<accent>]`: shows the desktop's palette, or gives it another,
/// another accent, or both.
pub(crate) fn set_colors(words: &[&str]) -> Result<(), String> {
    let now = Appearance::load();
    if words.is_empty() {
        let names = |looks: Vec<Appearance>, name: fn(Appearance) -> &'static str| {
            looks.into_iter().map(name).collect::<Vec<_>>().join(", ")
        };
        let palettes = now.palettes().skip(1).collect();
        println!(
            "{}, {}\nPalettes: own, {}\nAccents: {}",
            now.palette_name(),
            now.accent_name(),
            names(palettes, Appearance::palette_name),
            names(now.accents(), Appearance::accent_name)
        );
        return Ok(());
    }
    theme::save(&home()?, recolored(now, words)?)?;
    apply_look()
}

/// `now` in the palette, the accent or both that `words` name. The palette may be two words.
fn recolored(now: Appearance, words: &[&str]) -> Result<Appearance, String> {
    let plain = |name: &str| name.to_lowercase().replace('é', "e");
    let palette = |words: &[&str]| {
        let name = plain(&words.join(" "));
        if name == "own" {
            return now.palettes().next();
        }
        now.palettes()
            .skip(1)
            .find(|look| plain(look.palette_name()) == name)
    };
    if let Some(look) = palette(words) {
        return Ok(look);
    }
    let (accent, name) = words.split_last().ok_or("name a palette or an accent")?;
    let look = if name.is_empty() {
        now
    } else {
        palette(name).ok_or_else(|| format!("there is no palette `{}`", name.join(" ")))?
    };
    look.accents()
        .into_iter()
        .find(|look| plain(look.accent_name()) == plain(accent))
        .ok_or_else(|| {
            if name.is_empty() {
                format!("there is no palette or accent `{accent}`")
            } else {
                format!("{} has no accent `{accent}`", look.palette_name())
            }
        })
}

/// `now` with what `words` name: a theme, which may be two words, light or dark, or both.
fn chosen(now: Appearance, words: &[&str]) -> Result<Appearance, String> {
    let mut look = now;
    let mut name = Vec::new();
    for word in words {
        match word.to_ascii_lowercase().as_str() {
            "light" => look.mode = Mode::Light,
            "dark" => look.mode = Mode::Dark,
            _ => name.push(*word),
        }
    }
    let name = name.join(" ");
    if !name.is_empty() {
        look.preset = ThemePreset::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(&name))
            .ok_or_else(|| format!("there is no theme `{name}`"))?;
    }
    Ok(look)
}

/// How the AI popup starts the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartAi {
    Now,
    /// Now and each time the computer starts.
    Always,
    /// Again, after a failure.
    Again,
}

impl StartAi {
    fn name(self) -> &'static str {
        match self {
            StartAi::Now => "now",
            StartAi::Always => "always",
            StartAi::Again => "again",
        }
    }

    /// Polkit asks for the password. Enabling a unit takes three permissions, which `pkexec` turns
    /// into one question.
    fn command(self, unit: &str) -> Vec<&str> {
        match self {
            StartAi::Now => vec!["systemctl", "start", unit],
            StartAi::Always => vec!["pkexec", "/usr/bin/systemctl", "enable", "--now", unit],
            StartAi::Again => vec!["systemctl", "restart", unit],
        }
    }

    pub(crate) fn spawn(self) {
        if let Err(e) = spawn(&["start-ai", self.name()]) {
            std::thread::spawn(move || notify("The AI wasn't started", &e));
        }
    }
}

/// `tess-bar start-ai now|always|again`.
pub(crate) fn start_ai(how: &str) -> Result<(), String> {
    let how = [StartAi::Now, StartAi::Always, StartAi::Again]
        .into_iter()
        .find(|start| start.name() == how)
        .ok_or("start-ai takes now, always or again")?;
    let unit = system::strata_unit().ok_or("USER is unset")?;
    let argv = how.command(&unit);
    let output = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {}: {e}", argv[0]))?;
    let _ = crate::ipc::broadcast_refresh("strata");
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    notify("The AI wasn't started", &said);
    Err(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_named_by_palette_accent_or_both() {
        let now = Appearance::default();
        let names = |words: &[&str]| {
            recolored(now, words).map(|look| (look.palette_name(), look.accent_name()))
        };
        assert_eq!(names(&["nord"]), Ok(("Nord", "Cyan")));
        assert_eq!(names(&["rose", "pine", "blue"]), Ok(("Rosé Pine", "Blue")));
        assert_eq!(names(&["Night", "Owl"]), Ok(("Night Owl", "Blue")));
        assert_eq!(names(&["teal"]), Ok(("Theme's own", "Teal")));
        assert_eq!(names(&["mono", "ink"]), Ok(("Mono", "Ink")));
        assert!(names(&["nord", "teal"]).is_err());
        assert!(names(&["nonsense"]).is_err());
        let mono = recolored(now, &["mono", "red"]).expect("Mono");
        assert_eq!(recolored(mono, &["own"]), Ok(now));
    }

    #[test]
    fn starting_with_the_computer_asks_once() {
        let unit = "tess-strata@ada.service";
        assert_eq!(
            StartAi::Now.command(unit),
            ["systemctl", "start", "tess-strata@ada.service"]
        );
        let always = StartAi::Always.command(unit);
        assert_eq!(always[0], "pkexec");
        assert!(always.ends_with(&["enable", "--now", unit]));
    }
}
