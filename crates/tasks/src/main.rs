//! `tess-tasks`, the TessOS task manager and system monitor: processes, live performance graphs,
//! systemd services and detailed process inspection. See `docs/tasks/index.md`.

mod format;
mod sample;
mod sensors;
mod sys;
mod view;
mod work;

use g1::cli::Args;
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
use g1::uic::{Mode, ThemePreset, tr};
use tess_ui::Appearance;

use view::{CONTENT_MIN, Page, SIDEBAR_WIDTH, TaskManager};

/// Monitor processes, CPU, memory, disks, network, GPU and services.
#[derive(Args)]
struct Cli {
    /// Show realistic sample data and change nothing on this computer.
    simulate: bool,
    /// The page to open: processes, performance, sensors, services or details.
    page: Option<Page>,
    /// The theme to show instead of the owner's, such as glass.
    theme: Option<String>,
    /// Show the theme's light colors.
    light: bool,
    /// Show the theme's dark colors.
    dark: bool,
}

impl Cli {
    /// `look` with the theme options applied, or `None` without any.
    fn themed(&self, mut look: Appearance) -> Result<Option<Appearance>, String> {
        if let Some(name) = &self.theme {
            look.preset = ThemePreset::ALL
                .into_iter()
                .find(|p| p.name().eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    let names = ThemePreset::ALL.map(ThemePreset::name).join(", ");
                    format!("unknown theme `{name}` (available: {names})")
                })?;
        }
        match (self.light, self.dark) {
            (true, true) => return Err("choose --light or --dark, not both".into()),
            (true, false) => look.mode = Mode::Light,
            (false, true) => look.mode = Mode::Dark,
            (false, false) => {}
        }
        Ok((self.theme.is_some() || self.light || self.dark).then_some(look))
    }
}

fn main() -> Result<(), String> {
    tess_ui::i18n::init();
    let cli = Cli::parse();
    let look = if cli.simulate {
        Appearance::default()
    } else {
        Appearance::load()
    };
    let themed = cli.themed(look)?;
    let follow_theme = !cli.simulate && themed.is_none();
    tess_ui::i18n::init();
    let mut app = TaskManager::new(
        cli.simulate,
        themed.unwrap_or(look),
        follow_theme,
        cli.page.unwrap_or(Page::Processes),
    );
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("Task Manager"),
            size: (1140, 740),
            min_size: Some(((SIDEBAR_WIDTH + CONTENT_MIN) as u32, 520)),
            transparent: true,
            linux: LinuxOptions {
                app_id: "tess-tasks".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(theme: Option<&str>, light: bool, dark: bool) -> Cli {
        Cli {
            simulate: true,
            page: None,
            theme: theme.map(str::to_owned),
            light,
            dark,
        }
    }

    #[test]
    fn theme_options_change_the_look() {
        let own = Appearance::default();
        assert_eq!(cli(None, false, false).themed(own), Ok(None));
        for preset in ThemePreset::ALL {
            let name = preset.name().to_lowercase();
            let look = cli(Some(&name), true, false).themed(own);
            let expected = Appearance {
                preset,
                mode: Mode::Light,
                ..own
            };
            assert_eq!(look, Ok(Some(expected)));
        }
        assert!(cli(Some("nope"), false, false).themed(own).is_err());
        assert!(cli(None, true, true).themed(own).is_err());
    }
}
