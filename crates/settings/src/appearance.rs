//! The Appearance page: the desktop theme, light or dark, the icon set, the opacity of windows in a
//! see-through theme, the accent color and the title bars.
//! A choice applies at once, the way desktop setup applies it at the end.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use g1::ui::{Element, ElementId, TextField, Visual, column, div, label, row};
use g1::uic::{
    Mode, Seed, ThemePreset, Tone, UiIcon, callout, current_theme, segmented, select_scrolling,
    settings_row, settings_section, slider, text_field, ui_icon,
};
use tess_ui::{Appearance, ICON_SETS, OPACITY_RANGE, Titlebar, custom_seed};

use crate::work::{Job, Work};

pub(crate) struct AppearancePage {
    /// What the page shows and the owner chose.
    pub(crate) look: Appearance,
    /// What the system has, or is being given by `job`.
    applied: Appearance,
    accent: TextField,
    titlebar_open: bool,
    icons_open: bool,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
}

impl AppearancePage {
    pub(crate) fn new(look: Appearance) -> AppearancePage {
        let accent = match look.seed {
            Seed::Custom(color) => color.to_hex(),
            _ => String::new(),
        };
        AppearancePage {
            look,
            applied: look,
            accent: TextField::new(&accent).with_placeholder("#607ccb"),
            titlebar_open: false,
            icons_open: false,
            job: None,
            error: String::new(),
        }
    }

    /// Applies the latest choice once the one before it is done.
    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(result) = self.job.poll() {
            self.job = None;
            self.error = result.err().unwrap_or_default();
        }
        if self.job.is_some() || self.look == self.applied {
            return;
        }
        // The opacity is only read by the apps, so dragging its slider only saves the file.
        let only_opacity = Appearance {
            opacity: self.applied.opacity,
            ..self.look
        } == self.applied;
        self.applied = self.look;
        let Some(home) = work.home.clone() else {
            return;
        };
        let look = self.look;
        self.job = Some(if only_opacity {
            work.spawn(move || save(&home, look))
        } else {
            work.spawn(move || apply(&home, look))
        });
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.is_some() || self.look != self.applied
    }

    pub(crate) fn render(&mut self) -> Element {
        let mut page = column().gap(24.0);
        if self.busy() {
            page = page.child(g1::uic::muted("Applying the theme…"));
        } else if !self.error.is_empty() {
            page = page.child(callout(
                "The theme was only partly applied",
                &self.error,
                Tone::Danger,
            ));
        }
        page.child(self.style())
            .child(self.themes())
            .child(self.accents())
            .child(self.titlebars())
    }

    fn style(&mut self) -> Element {
        let mode = segmented(
            "appearance-mode",
            &["Light", "Dark"],
            usize::from(self.look.mode == Mode::Dark),
        );
        match mode.selected() {
            Some(0) => self.look.mode = Mode::Light,
            Some(1) => self.look.mode = Mode::Dark,
            _ => {}
        }
        settings_section(
            "Style",
            "TessOS apps, GTK and Qt apps, the terminal and window borders follow these choices.",
            {
                let mut rows = vec![
                    settings_row("Mode", "Light or dark colors for every theme.", mode),
                    self.icons(),
                ];
                if self.look.see_through() {
                    rows.push(self.opacity());
                }
                rows
            },
        )
    }

    /// How much of the blurred desktop a see-through theme lets through windows.
    fn opacity(&mut self) -> Element {
        let mut percent = f32::from(self.look.window_opacity());
        let (low, high) = (*OPACITY_RANGE.start(), *OPACITY_RANGE.end());
        let bar = slider(
            "window-opacity",
            &mut percent,
            f32::from(low),
            f32::from(high),
        )
        .width(200.0);
        if bar.changed() {
            self.look.opacity = Some((percent.round() as u8).clamp(low, high));
        }
        let value = label(format!("{}%", self.look.window_opacity()))
            .text_size(13.0)
            .text_color(current_theme().palette.muted)
            .width(44.0);
        settings_row(
            "Window opacity",
            "Lower lets more of the blurred desktop through.",
            row().gap(10.0).align_center().child(bar).child(value),
        )
    }

    /// The icon set of the TessOS apps: the theme's own or one the owner picks.
    fn icons(&mut self) -> Element {
        let own = Appearance {
            icons: None,
            ..self.look
        }
        .theme()
        .style
        .icon_set;
        let own_name = ICON_SETS
            .iter()
            .find(|(set, _)| *set == own)
            .map_or("", |(_, name)| *name);
        let mut names = vec![format!("As theme ({})", icon_set_title(own_name))];
        names.extend(
            ICON_SETS
                .iter()
                .map(|(_, name)| icon_set_title(name).to_owned()),
        );
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut index = self
            .look
            .icons
            .and_then(|chosen| ICON_SETS.iter().position(|(set, _)| *set == chosen))
            .map_or(0, |i| i + 1);
        let list = select_scrolling(
            "icons",
            &names,
            &mut index,
            &mut self.icons_open,
            crate::view::MENU_ROWS,
        )
        .width(180.0);
        if list.changed() {
            self.look.icons = index.checked_sub(1).map(|i| ICON_SETS[i].0);
        }
        // The page is drawn in the chosen look, so these show the set as the apps will.
        let mut samples = row().gap(10.0).align_center();
        for sample in [
            UiIcon::Home,
            UiIcon::Folder,
            UiIcon::Search,
            UiIcon::Settings,
            UiIcon::Bell,
            UiIcon::Lock,
            UiIcon::Star,
        ] {
            samples = samples.child(ui_icon(sample, 18.0));
        }
        settings_row(
            "Icons",
            "The icons of the TessOS apps.",
            row().gap(16.0).align_center().child(samples).child(list),
        )
    }

    fn themes(&mut self) -> Element {
        let mut grid = column().gap(8.0).padding(12.0);
        for group in ThemePreset::ALL.chunks(6) {
            let mut line = row().gap(8.0);
            for &preset in group {
                let colors = Appearance {
                    preset,
                    ..self.look
                }
                .theme()
                .colors();
                let mut bars = row().gap(3.0);
                for color in [colors.accent, colors.secondary, colors.muted] {
                    bars = bars.child(div().height(8.0).grow(1.0).rounded(3.0).background(color));
                }
                let content = column()
                    .gap(8.0)
                    .child(label(preset.name()).text_size(13.0).text_color(colors.text))
                    .child(bars);
                let tile = pick(
                    &format!("theme {}", preset.name()),
                    self.look.preset == preset,
                    content,
                )
                .width(106.0)
                .background(colors.canvas);
                if tile.clicked() {
                    self.look.preset = preset;
                }
                line = line.child(tile);
            }
            grid = grid.child(line);
        }
        settings_section(
            "Theme",
            "Each theme has its own shapes, type and colors.",
            vec![grid],
        )
    }

    fn accents(&mut self) -> Element {
        let text = current_theme().palette.text;
        let mut swatches = row().gap(9.0).padding(12.0);
        for seed in Seed::ALL {
            let fill = Appearance { seed, ..self.look }.theme().colors().accent;
            let swatch = div()
                .id(ElementId::new(&format!("accent {}", seed.name())))
                .size(26.0, 26.0)
                .rounded(13.0)
                .background(fill)
                .focusable()
                .border(if self.look.seed == seed { 3.0 } else { 0.0 }, text)
                .focus_visual(Visual::default().with_border(text));
            if swatch.clicked() {
                self.look.seed = seed;
                self.accent.set_text("");
            }
            swatches = swatches.child(swatch);
        }
        let custom = text_field(&mut self.accent).width(140.0);
        if let Some(seed) = custom_seed(self.accent.text.trim()) {
            self.look.seed = seed;
        }
        settings_section(
            &format!("Accent · {}", self.look.seed.name()),
            "The color of selections, switches and highlights.",
            vec![
                swatches,
                settings_row("Custom color", "A hex color such as #607ccb.", custom),
            ],
        )
    }

    fn titlebars(&mut self) -> Element {
        let choices: Vec<(&str, Titlebar)> =
            [("As theme", Titlebar::Theme), ("Off", Titlebar::Off)]
                .into_iter()
                .chain(ThemePreset::ALL.map(|preset| (preset.name(), Titlebar::Preset(preset))))
                .collect();
        let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
        let mut index = choices
            .iter()
            .position(|(_, titlebar)| *titlebar == self.look.titlebar)
            .unwrap_or(0);
        let list = select_scrolling(
            "titlebars",
            &names,
            &mut index,
            &mut self.titlebar_open,
            crate::view::MENU_ROWS,
        )
        .width(180.0);
        if list.changed() {
            self.look.titlebar = choices[index].1;
        }
        settings_section(
            "Windows",
            "Floating windows can carry a title bar in the style of any theme.",
            vec![settings_row(
                "Title bars",
                "Shown on floating windows.",
                list,
            )],
        )
    }
}

/// The name the page shows for an icon set of [`ICON_SETS`].
fn icon_set_title(name: &str) -> &str {
    match name {
        "lucide" => "Outlines",
        "thin" => "Thin outlines",
        "bold" => "Bold outlines",
        "filled" => "Filled",
        "pixel" => "Pixel",
        "phosphor" => "Phosphor",
        "heroicons" => "Heroicons",
        "bootstrap" => "Bootstrap",
        "octicons" => "Octicons",
        other => other,
    }
}

/// A selectable tile, as in desktop setup.
fn pick(key: &str, active: bool, content: Element) -> Element {
    let theme = current_theme();
    let p = theme.palette;
    column()
        .id(ElementId::new(key))
        .padding(10.0)
        .rounded(theme.style.radius.min(12.0))
        .border(
            if active { 2.0 } else { 1.0 },
            if active { p.accent } else { p.line },
        )
        .focusable()
        .focus_visual(Visual::default().with_border(p.text))
        .hover(Visual::default().with_border(p.accent))
        .child(content)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    g1::fs::write_atomic(path, text.as_bytes())
        .map_err(|e| format!("can't write {}: {e}", path.display()))
}

/// `desktop.lua` for `look`: the window frame of its theme and the title bar plugin, the layout
/// as it was.
pub(crate) fn desktop_lua(text: &str, look: Appearance) -> String {
    let framed = tess_bar::set_window_frame(text, &look.window_frame().lua());
    match tess_bar::desktop_layout(text) {
        Some(layout) => {
            tess_bar::set_desktop_layout(&framed, layout, look.titlebar != Titlebar::Off)
        }
        None => framed,
    }
}

/// Writes `look` into the owner's theme file only.
fn save(home: &Path, look: Appearance) -> Result<(), String> {
    write(&home.join(".config/tessos/theme.conf"), &look.file())
}

/// Gives the desktop `look`: the owner's theme file, Hyprland's window frame, GTK, Qt, the
/// terminal and the title bars, then reloads Hyprland so the frame and title bars change too.
fn apply(home: &Path, look: Appearance) -> Result<(), String> {
    let config: PathBuf = home.join(".config/tessos");
    save(home, look)?;
    let lua = config.join("desktop.lua");
    if let Ok(text) = std::fs::read_to_string(&lua) {
        write(&lua, &desktop_lua(&text, look))?;
    }
    let desktop = look
        .apply_desktop(home)
        .map_err(|e| format!("GTK, Qt, the terminal or the title bars: {e}"));
    crate::hypr::request("reload")?;
    desktop
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_bar::Layout;

    #[test]
    fn the_frame_follows_the_theme_and_the_layout_stays() {
        let look = Appearance::default();
        let text = tess_bar::set_desktop_layout(
            "hl.config({ general = { layout = \"dwindle\" } })\n",
            Layout::Floating,
            true,
        );
        let themed = desktop_lua(&text, look);
        assert!(themed.contains(&look.window_frame().lua()));
        assert_eq!(tess_bar::desktop_layout(&themed), Some(Layout::Floating));
        assert!(themed.contains(tess_bar::TITLEBARS_PLUGIN));

        let other = Appearance {
            preset: ThemePreset::Pixel,
            titlebar: Titlebar::Off,
            ..look
        };
        let again = desktop_lua(&themed, other);
        assert!(again.contains(&other.window_frame().lua()));
        assert_eq!(again.matches("border_size").count(), 1);
        assert!(!again.contains(tess_bar::TITLEBARS_PLUGIN));
        assert_eq!(tess_bar::desktop_layout(&again), Some(Layout::Floating));
    }
}
