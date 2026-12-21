//! The Appearance page: the desktop theme, light or dark, the icon set, the opacity of windows in a
//! see-through theme, the accent color and the title bars.
//! A choice applies at once, the way desktop setup applies it at the end, and recolors the Oh My
//! Bash prompt when it uses the theme's colors. The disk unlock screen is the whole computer's and
//! takes the theme only when asked, with the password.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use g1::llm::DeJson;
use g1::ui::{Element, ElementId, TextField, Visual, column, div, label, row};
use g1::uic::{
    Mode, Seed, Size, ThemePreset, Tone, UiIcon, Variant, btn, callout, current_theme, segmented,
    select_scrolling, settings_row, settings_section, slider, text_field, ui_icon,
};
use tess_ui::{Appearance, ICON_SETS, OPACITY_RANGE, Titlebar, custom_seed};

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

/// The theme of the disk unlock screen and boot splash, which `tess-boot-theme` writes.
const BOOT_THEME: &str = "/etc/tessos/boot-theme.conf";

/// The selected wallpaper: a shipped preset slug or an optional custom image file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WallpaperChoice {
    pub(crate) preset: String,
    pub(crate) picture: String,
}

impl WallpaperChoice {
    fn for_preset(preset: ThemePreset) -> Self {
        Self {
            preset: wallpaper_slug(preset),
            picture: String::new(),
        }
    }
}

pub(crate) fn wallpaper_slug(preset: ThemePreset) -> String {
    preset.name().to_ascii_lowercase().replace(' ', "-")
}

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
    pub(crate) wallpaper: WallpaperChoice,
    applied_wallpaper: WallpaperChoice,
    picture: TextField,
    wallpaper_load: Option<Receiver<WallpaperChoice>>,
    wallpaper_job: Option<Receiver<Result<(), String>>>,
    wallpaper_error: String,
    /// The disk unlock screen's theme; `None` until read or where there is none.
    boot: Option<Appearance>,
    boot_load: Option<Receiver<Option<Appearance>>>,
    boot_job: Option<Receiver<Outcome>>,
    boot_notice: Option<(Tone, String)>,
}

impl AppearancePage {
    pub(crate) fn new(look: Appearance) -> AppearancePage {
        let accent = match look.seed {
            Seed::Custom(color) => color.to_hex(),
            _ => String::new(),
        };
        let wallpaper = WallpaperChoice::for_preset(look.preset);
        AppearancePage {
            look,
            applied: look,
            accent: TextField::new(&accent).with_placeholder("#607ccb"),
            titlebar_open: false,
            icons_open: false,
            job: None,
            error: String::new(),
            applied_wallpaper: wallpaper.clone(),
            wallpaper,
            picture: TextField::new("").with_placeholder("/path/to/wallpaper.png"),
            wallpaper_load: None,
            wallpaper_job: None,
            wallpaper_error: String::new(),
            boot: None,
            boot_load: None,
            boot_job: None,
            boot_notice: None,
        }
    }

    /// Reads the saved wallpaper from setup state.
    pub(crate) fn refresh(&mut self, work: &Work) {
        let fallback = self.look.preset;
        let Some(home) = work.home.clone() else {
            return;
        };
        self.wallpaper_load = Some(work.spawn(move || read_wallpaper_choice(&home, fallback)));
        self.boot_load = Some(work.spawn(|| {
            std::fs::read_to_string(BOOT_THEME)
                .ok()
                .map(|text| Appearance::parse(&text))
        }));
    }

    /// Applies the latest choice once the one before it is done.
    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(choice) = self.wallpaper_load.poll() {
            self.wallpaper_load = None;
            self.picture.set_text(&choice.picture);
            self.wallpaper = choice.clone();
            self.applied_wallpaper = choice;
        }
        if let Some(result) = self.job.poll() {
            self.job = None;
            self.error = result.err().unwrap_or_default();
        }
        if let Some(boot) = self.boot_load.poll() {
            self.boot = boot;
        }
        if self.boot_job.is_some() {
            let outcome = self.boot_job.poll();
            if self.boot_job.is_none() {
                match outcome {
                    Some(Ok(message)) => {
                        self.boot_notice = Some((Tone::Success, message));
                        self.refresh(work);
                    }
                    Some(Err(e)) => self.boot_notice = Some((Tone::Danger, e)),
                    None => {}
                }
            }
        }
        if let Some(result) = self.wallpaper_job.poll() {
            self.wallpaper_job = None;
            self.wallpaper_error = result.err().unwrap_or_default();
        }
        if self.job.is_none() && self.look != self.applied {
            // The opacity is only read by the apps, so dragging its slider only saves the file.
            let only_opacity = Appearance {
                opacity: self.applied.opacity,
                ..self.look
            } == self.applied;
            self.applied = self.look;
            if let Some(home) = work.home.clone() {
                let look = self.look;
                self.job = Some(if only_opacity {
                    work.spawn(move || save(&home, look))
                } else {
                    work.spawn(move || apply(&home, look))
                });
            }
        }
        if self.wallpaper_job.is_none() && self.wallpaper != self.applied_wallpaper {
            self.applied_wallpaper = self.wallpaper.clone();
            if let Some(home) = work.home.clone() {
                let choice = self.wallpaper.clone();
                self.wallpaper_job = Some(work.spawn(move || apply_wallpaper(&home, &choice)));
            }
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
            || self.look != self.applied
            || self.wallpaper_job.is_some()
            || self.wallpaper != self.applied_wallpaper
    }

    pub(crate) fn render(&mut self, admin: &mut Admin) -> Element {
        let mut page = column().gap(24.0);
        if self.busy() {
            page = page.child(g1::uic::muted("Applying changes…"));
        } else {
            if !self.error.is_empty() {
                page = page.child(callout(
                    "The theme was only partly applied",
                    &self.error,
                    Tone::Danger,
                ));
            }
            if !self.wallpaper_error.is_empty() {
                page = page.child(callout(
                    "Could not change the wallpaper",
                    &self.wallpaper_error,
                    Tone::Danger,
                ));
            }
        }
        page.child(self.style())
            .child(self.themes())
            .child(self.wallpaper_section())
            .child(self.accents())
            .child(self.titlebars())
            .child(self.unlock_screen(admin))
    }

    /// The disk unlock screen and boot splash, which take the desktop theme when asked.
    fn unlock_screen(&mut self, admin: &mut Admin) -> Element {
        let look = self.look;
        let same = self.boot.is_some_and(|boot| {
            boot.preset == look.preset && boot.mode == look.mode && boot.seed == look.seed
        });
        let hint = match self.boot {
            Some(boot) => format!(
                "Asks for the disk's passphrase at start, with the boot splash. It uses {} {}.",
                boot.preset.name(),
                if boot.mode == Mode::Dark {
                    "dark"
                } else {
                    "light"
                }
            ),
            None => "Asks for the disk's passphrase at start, with the boot splash.".into(),
        };
        let control = if self.boot_job.is_some() && !admin.asking() {
            g1::uic::muted("Rebuilding the boot image…")
        } else if same {
            g1::uic::muted("Matches the desktop")
        } else {
            let button = btn("Use this theme", Variant::Secondary, Size::Sm);
            if button.clicked() && self.boot_job.is_none() {
                self.boot_notice = None;
                let file = look.file();
                self.boot_job = Some(admin.ask(
                    format!(
                        "Give the disk unlock screen and the boot splash the theme {}. \
                         Rebuilding the boot image takes a minute or two.",
                        look.preset.name()
                    ),
                    move |sudo| {
                        sudo.run("/usr/bin/tess-boot-theme", &[&file])?;
                        Ok("The disk unlock screen has the new theme from the next start.".into())
                    },
                ));
            }
            button
        };
        let mut rows = vec![settings_row("Disk unlock screen", &hint, control)];
        if let Some((tone, text)) = &self.boot_notice {
            rows.push(callout(
                if *tone == Tone::Danger {
                    "Could not change the unlock screen"
                } else {
                    "Done"
                },
                text,
                *tone,
            ));
        }
        settings_section(
            "Start of the computer",
            "These belong to the whole computer, so they ask for your password.",
            rows,
        )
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

    fn wallpaper_section(&mut self) -> Element {
        let mut grid = column().gap(8.0).padding(12.0);
        for group in ThemePreset::ALL.chunks(6) {
            let mut line = row().gap(8.0);
            for &preset in group {
                let slug = wallpaper_slug(preset);
                let colors = Appearance {
                    preset,
                    ..self.look
                }
                .theme()
                .colors();
                let preview = row()
                    .height(22.0)
                    .rounded(4.0)
                    .background(colors.canvas)
                    .padding(4.0)
                    .gap(3.0)
                    .child(
                        div()
                            .grow(2.0)
                            .full_height()
                            .rounded(2.0)
                            .background(colors.accent),
                    )
                    .child(
                        div()
                            .grow(1.0)
                            .full_height()
                            .rounded(2.0)
                            .background(colors.secondary),
                    );
                let content = column()
                    .gap(6.0)
                    .child(preview)
                    .child(label(preset.name()).text_size(12.0).text_color(colors.text));
                let active = self.wallpaper.picture.is_empty() && self.wallpaper.preset == slug;
                let tile = pick(&format!("wallpaper {slug}"), active, content)
                    .width(106.0)
                    .background(colors.surface);
                if tile.clicked() {
                    self.wallpaper.preset = slug;
                    self.wallpaper.picture.clear();
                    self.picture.set_text("");
                    self.wallpaper_error.clear();
                }
                line = line.child(tile);
            }
            grid = grid.child(line);
        }

        let input = text_field(&mut self.picture).width(220.0);
        let apply_btn = btn("Apply", Variant::Secondary, Size::Sm);
        if apply_btn.clicked() {
            let path = self.picture.text.trim().to_owned();
            if path.is_empty() {
                self.wallpaper.picture.clear();
                self.wallpaper_error.clear();
            } else if !is_valid_picture_path(&path) {
                self.wallpaper_error =
                    "Enter an absolute path to a PNG, JPEG or WebP image.".into();
            } else {
                self.wallpaper.picture = path;
                self.wallpaper_error.clear();
            }
        }
        let mut controls = row().gap(8.0).align_center().child(input).child(apply_btn);
        if !self.wallpaper.picture.is_empty() {
            let clear = btn("Clear", Variant::Ghost, Size::Sm);
            if clear.clicked() {
                self.wallpaper.picture.clear();
                self.picture.set_text("");
                self.wallpaper_error.clear();
            }
            controls = controls.child(clear);
        }
        settings_section(
            "Wallpaper",
            "Pick one of the shipped wallpapers or enter a path to your own image.",
            vec![
                grid,
                settings_row("Custom image", "PNG, JPEG or WebP path.", controls),
            ],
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
    let prompt = tess_ui::prompt::refresh(home, look);
    crate::hypr::request("reload")?;
    desktop.and(prompt.map(drop))
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct SavedWallpaper {
    #[nserde(default)]
    wallpaper: String,
    #[nserde(default)]
    picture: String,
}

fn is_valid_picture_path(path: &str) -> bool {
    let p = Path::new(path);
    if !p.is_absolute() || path.chars().any(char::is_control) {
        return false;
    }
    p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        )
    })
}

fn read_wallpaper_choice(home: &Path, fallback: ThemePreset) -> WallpaperChoice {
    let state = home.join(".local/state/tessos");
    for file in ["completed.json", "setup.json"] {
        if let Ok(text) = std::fs::read_to_string(state.join(file))
            && let Ok(saved) = SavedWallpaper::deserialize_json(&text)
            && (!saved.wallpaper.is_empty() || !saved.picture.is_empty())
        {
            return WallpaperChoice {
                preset: if saved.wallpaper.is_empty() {
                    wallpaper_slug(fallback)
                } else {
                    saved.wallpaper
                },
                picture: saved.picture,
            };
        }
    }
    WallpaperChoice::for_preset(fallback)
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Replaces the string value of `key` in a flat JSON object while keeping all other fields intact.
fn update_json_string(json: &str, key: &str, value: &str) -> String {
    let needle = format!("\"{key}\"");
    let escaped = json_escape(value);
    if let Some(pos) = json.find(&needle) {
        let after_key = pos + needle.len();
        let bytes = json.as_bytes();
        let mut i = after_key;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b':' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'"' {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        let mut out = String::with_capacity(json.len() + escaped.len());
                        out.push_str(&json[..start]);
                        out.push_str(&escaped);
                        out.push_str(&json[i + 1..]);
                        return out;
                    }
                    i += 1;
                }
            }
        }
    }
    if let Some(end) = json.rfind('}') {
        let before = json[..end].trim_end();
        let comma = if before.ends_with('{') || before.ends_with(',') {
            ""
        } else {
            ","
        };
        return format!("{before}{comma}{needle}:{escaped}{}", &json[end..]);
    }
    format!("{{{needle}:{escaped}}}")
}

fn save_wallpaper_state(home: &Path, choice: &WallpaperChoice) -> Result<(), String> {
    let state = home.join(".local/state/tessos");
    for file in ["completed.json", "setup.json"] {
        let path = state.join(file);
        if let Ok(text) = std::fs::read_to_string(&path) {
            let updated = update_json_string(
                &update_json_string(&text, "wallpaper", &choice.preset),
                "picture",
                &choice.picture,
            );
            return write(&path, &updated);
        }
    }
    Ok(())
}

fn resolve_wallpaper_file(choice: &WallpaperChoice) -> Result<PathBuf, String> {
    if !choice.picture.is_empty() {
        if !is_valid_picture_path(&choice.picture) {
            return Err("Enter an absolute path to a PNG, JPEG or WebP image.".into());
        }
        let path = PathBuf::from(&choice.picture);
        if !path.is_file() {
            return Err("The wallpaper file was not found.".into());
        }
        return Ok(path);
    }
    let base = Path::new("/usr/share/tessos/wallpapers").join(&choice.preset);
    ["png", "jpg", "webp"]
        .map(|ext| base.with_extension(ext))
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "Wallpaper `{}` is missing from /usr/share/tessos/wallpapers.",
                choice.preset
            )
        })
}

fn apply_wallpaper(home: &Path, choice: &WallpaperChoice) -> Result<(), String> {
    let file = resolve_wallpaper_file(choice)?;
    save_wallpaper_state(home, choice)?;
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| e.to_string())?
        .uid();
    let _ = Command::new("/usr/bin/pkill")
        .args(["-u", &uid.to_string(), "-x", "swaybg"])
        .status();
    Command::new("/usr/bin/swaybg")
        .args(["-m", "fill", "-i"])
        .arg(&file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start swaybg: {e}"))?;
    Ok(())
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

    #[test]
    fn wallpaper_state_updates_preserve_other_fields() {
        let root = std::env::temp_dir().join(format!("tess-settings-wall-{}", std::process::id()));
        let state = root.join(".local/state/tessos");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&state).expect("state dir");
        std::fs::write(
            state.join("completed.json"),
            r#"{"page":7,"wallpaper":"dusk","picture":"","layout":1,"browser":2}"#,
        )
        .expect("write completed.json");

        let read = read_wallpaper_choice(&root, ThemePreset::Glass);
        assert_eq!(
            read,
            WallpaperChoice {
                preset: "dusk".into(),
                picture: String::new(),
            }
        );

        let next = WallpaperChoice {
            preset: "glass".into(),
            picture: "/home/me/my \"wall\".png".into(),
        };
        save_wallpaper_state(&root, &next).expect("save");
        let saved = std::fs::read_to_string(state.join("completed.json")).expect("read");
        assert!(saved.contains("\"layout\":1"));
        assert!(saved.contains("\"browser\":2"));
        assert_eq!(read_wallpaper_choice(&root, ThemePreset::Dusk), next);

        assert!(is_valid_picture_path("/home/me/wall.PNG"));
        assert!(is_valid_picture_path("/home/me/wall.webp"));
        assert!(!is_valid_picture_path("relative/wall.png"));
        assert!(!is_valid_picture_path("/home/me/notes.txt"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
