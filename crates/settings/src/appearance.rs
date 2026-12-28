//! The Appearance page: the desktop theme, light or dark, the icon set, the opacity of windows in a
//! see-through theme, the accent color and the title bars.
//! A choice applies at once, the way desktop setup applies it at the end, and recolors the Oh My
//! Bash prompt when it uses the theme's colors. The disk unlock screen is the whole computer's and
//! takes the theme only when asked, with the password.

use g1::uic::tr;
use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, ElementId, TextField, Visual, column, div, label, row};
use g1::uic::{
    Mode, Seed, Size, ThemePreset, Tone, UiIcon, Variant, btn, callout, current_theme, segmented,
    select_scrolling, settings_row, settings_section, slider, text_field, ui_icon,
};
use tess_bar::{Block, Blur, theme};
use tess_ui::{Appearance, ButtonSide, ICON_SETS, OPACITY_RANGE, Titlebar, custom_seed};

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

/// The theme of the disk unlock screen and boot splash, which `tess-boot-theme` writes.
const BOOT_THEME: &str = "/etc/tessos/boot-theme.conf";

pub(crate) struct AppearancePage {
    /// What the page shows and the owner chose.
    pub(crate) look: Appearance,
    /// What the system has, or is being given by `job`.
    applied: Appearance,
    /// `None` until read.
    applied_blur: Option<Blur>,
    pub(crate) blur: Blur,
    blur_load: Option<Receiver<Blur>>,
    accent: TextField,
    titlebar_open: bool,
    icons_open: bool,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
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
        AppearancePage {
            look,
            applied: look,
            applied_blur: None,
            blur: Blur::default(),
            blur_load: None,
            accent: TextField::new(&accent).with_placeholder("#607ccb"),
            titlebar_open: false,
            icons_open: false,
            job: None,
            error: String::new(),
            boot: None,
            boot_load: None,
            boot_job: None,
            boot_notice: None,
        }
    }

    /// Reads the blur and the theme of the disk unlock screen.
    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            return;
        }
        if !self.busy()
            && let Some(home) = work.home.clone()
        {
            self.blur_load =
                Some(work.spawn(move || {
                    Blur::read(&crate::hypr::desktop_lua(&home).unwrap_or_default())
                }));
        }
        self.boot_load = Some(work.spawn(|| {
            std::fs::read_to_string(BOOT_THEME)
                .ok()
                .map(|text| Appearance::parse(&text))
        }));
    }

    /// Applies the latest choice once the one before it is done.
    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(result) = self.job.poll() {
            self.job = None;
            self.error = result.err().unwrap_or_default();
        }
        if let Some(blur) = self.blur_load.poll() {
            self.blur = blur;
            self.applied_blur = Some(blur);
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
                    work.spawn(move || theme::save(&home, look))
                } else {
                    work.spawn(move || {
                        theme::apply(&home, look, || crate::hypr::request("reload").map(drop))
                    })
                });
            }
        }
        // After the look, as both change desktop.lua.
        if self.job.is_none()
            && self
                .applied_blur
                .is_some_and(|applied| applied != self.blur)
        {
            self.applied_blur = Some(self.blur);
            if let Some(home) = work.home.clone() {
                let blur = self.blur;
                self.job = Some(work.spawn(move || {
                    crate::hypr::save_block(&home, Block::Blur, blur.lua())?;
                    crate::hypr::request("reload").map(drop)
                }));
            }
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
            || self.look != self.applied
            || self
                .applied_blur
                .is_some_and(|applied| applied != self.blur)
    }

    pub(crate) fn render(&mut self, admin: &mut Admin) -> Element {
        let mut page = column().gap(24.0);
        if self.busy() {
            page = page.child(g1::uic::muted(&tr!("Applying changes…")));
        } else {
            if !self.error.is_empty() {
                page = page.child(callout(
                    &tr!("The change was only partly applied"),
                    &self.error,
                    Tone::Danger,
                ));
            }
        }
        page.child(self.style())
            .child(self.themes())
            .child(self.palettes())
            .child(self.accents())
            .child(self.titlebars())
            .child(self.unlock_screen(admin))
    }

    /// The disk unlock screen and boot splash, which take the desktop theme when asked.
    fn unlock_screen(&mut self, admin: &mut Admin) -> Element {
        let look = self.look;
        let same = self.boot.is_some_and(|boot| boot.same_theme(look));
        let hint = match self.boot {
            Some(boot) => {
                tr!("Asks for the disk's passphrase at start, with the boot splash. It uses {preset} {else}.", preset = boot.preset.name(), else = if boot.mode == Mode::Dark {
                    "dark"
                } else {
                    "light"
                })
            }
            None => tr!("Asks for the disk's passphrase at start, with the boot splash."),
        };
        let control = if self.boot_job.is_some() && !admin.asking() {
            g1::uic::muted(&tr!("Rebuilding the boot image…"))
        } else if same {
            g1::uic::muted(&tr!("Matches the desktop"))
        } else {
            let button = btn(&tr!("Use this theme"), Variant::Secondary, Size::Sm);
            if button.clicked() && self.boot_job.is_none() {
                self.boot_notice = None;
                let file = look.file();
                self.boot_job = Some(admin.ask(
                    tr!(
                        "Give the disk unlock screen and the boot splash the theme {preset}. \
                         Rebuilding the boot image takes a minute or two.",
                        preset = look.preset.name()
                    ),
                    move |sudo| {
                        sudo.run("/usr/bin/tess-boot-theme", &[&file])?;
                        Ok(tr!(
                            "The disk unlock screen has the new theme from the next start."
                        ))
                    },
                ));
            }
            button
        };
        let mut rows = vec![settings_row(&tr!("Disk unlock screen"), &hint, control)];
        if let Some((tone, text)) = &self.boot_notice {
            rows.push(callout(
                &if *tone == Tone::Danger {
                    tr!("Could not change the unlock screen")
                } else {
                    tr!("Done")
                },
                text,
                *tone,
            ));
        }
        settings_section(
            &tr!("Start of the computer"),
            &tr!("These belong to the whole computer, so they ask for your password."),
            rows,
        )
    }

    fn style(&mut self) -> Element {
        let mode = segmented(
            "appearance-mode",
            &[&tr!("Light"), &tr!("Dark")],
            usize::from(self.look.mode == Mode::Dark),
        );
        match mode.selected() {
            Some(0) => self.look.mode = Mode::Light,
            Some(1) => self.look.mode = Mode::Dark,
            _ => {}
        }
        settings_section(
            &tr!("Style"),
            &tr!(
                "TessOS apps, GTK and Qt apps, the terminal and window borders follow these choices."
            ),
            vec![
                settings_row(
                    &tr!("Mode"),
                    &tr!("Light or dark colors for every theme."),
                    mode,
                ),
                self.icons(),
            ],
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
            &tr!("Window opacity"),
            &tr!("Lower lets more of the blurred desktop through."),
            row().gap(10.0).align_center().child(bar).child(value),
        )
    }

    /// Whether windows let the desktop through, which any theme can.
    fn see_through(&mut self) -> Element {
        let mut on = self.look.see_through();
        let control = crate::view::switch("see-through", &mut on);
        if on != self.look.see_through() {
            self.look = self.look.with_see_through(on);
        }
        settings_row(
            &tr!("See-through windows"),
            &tr!("Lets the desktop through TessOS windows, title bars and panels, in any theme."),
            control,
        )
    }

    fn blur(&mut self) -> Element {
        let active = Blur::ALL.iter().position(|blur| *blur == self.blur);
        let control = segmented("blur", &Blur::ALL.map(Blur::label), active.unwrap_or(0));
        // Until the file is read, a click would be taken for what it holds.
        if let Some(index) = control.selected()
            && self.blur_load.is_none()
        {
            self.blur = Blur::ALL[index];
        }
        settings_row(
            &tr!("Blur"),
            &tr!(
                "What shows through see-through windows and bars. Fast blurs only the wallpaper. High \
             quality blurs other windows too and asks more of the graphics card."
            ),
            control,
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
        let mut names = vec![tr!(
            "As theme ({own_name})",
            own_name = icon_set_title(own_name)
        )];
        names.extend(ICON_SETS.iter().map(|(_, name)| icon_set_title(name)));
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
            &tr!("Icons"),
            &tr!("The icons of the TessOS apps."),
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
            &tr!("Theme"),
            &tr!("Each theme has its own shapes, type and colors."),
            vec![grid],
        )
    }

    fn palettes(&mut self) -> Element {
        let mut grid = column().gap(8.0).padding(12.0);
        let looks: Vec<Appearance> = self.look.palettes().collect();
        for group in looks.chunks(6) {
            let mut line = row().gap(8.0);
            for &look in group {
                let colors = look.theme().colors();
                let mut bars = row().gap(3.0);
                for color in [colors.accent, colors.success, colors.warning, colors.danger] {
                    bars = bars.child(div().height(8.0).grow(1.0).rounded(3.0).background(color));
                }
                let content = column()
                    .gap(8.0)
                    .child(
                        label(look.palette_name())
                            .text_size(13.0)
                            .text_color(colors.text)
                            .nowrap(),
                    )
                    .child(bars);
                let tile = pick(
                    &format!("palette {}", look.palette_name()),
                    look == self.look,
                    content,
                )
                .width(106.0)
                .background(colors.surface.with_alpha(1.0));
                if tile.clicked() {
                    self.look = look;
                }
                line = line.child(tile);
            }
            grid = grid.child(line);
        }
        settings_section(
            &tr!(
                "Colors · {palette_name}",
                palette_name = self.look.palette_name()
            ),
            &tr!("Well-known palettes that every theme can wear, light and dark."),
            vec![grid],
        )
    }

    fn accents(&mut self) -> Element {
        let text = current_theme().palette.text;
        let mut swatches = row().gap(9.0).padding(12.0);
        for look in self.look.accents() {
            let fill = look.theme().colors().accent;
            let swatch = div()
                .id(ElementId::new(&format!("accent {}", look.accent_name())))
                .size(26.0, 26.0)
                .rounded(13.0)
                .background(fill)
                .focusable()
                .border(if self.look == look { 3.0 } else { 0.0 }, text)
                .focus_visual(Visual::default().with_border(text));
            if swatch.clicked() {
                self.look = look;
                self.accent.set_text("");
            }
            swatches = swatches.child(swatch);
        }
        let mut rows = vec![swatches];
        // A palette has only its own colors.
        if self.look.scheme.is_none() {
            let custom = text_field(&mut self.accent).width(140.0);
            if let Some(seed) = custom_seed(self.accent.text.trim()) {
                self.look.seed = seed;
            }
            rows.push(settings_row(
                &tr!("Custom color"),
                &tr!("A hex color such as #607ccb."),
                custom,
            ));
        }
        settings_section(
            &tr!(
                "Accent · {accent_name}",
                accent_name = self.look.accent_name()
            ),
            &tr!("The color of selections, switches and highlights."),
            rows,
        )
    }

    fn titlebars(&mut self) -> Element {
        let choices: Vec<(String, Titlebar)> = [
            (tr!("As theme"), Titlebar::Theme),
            (tr!("Off"), Titlebar::Off),
        ]
        .into_iter()
        .chain(ThemePreset::ALL.map(|preset| (preset.name().into(), Titlebar::Preset(preset))))
        .collect();
        let names: Vec<&str> = choices.iter().map(|(name, _)| name.as_str()).collect();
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
        let mut rows = vec![self.see_through()];
        if self.look.see_through() {
            rows.push(self.opacity());
        }
        rows.push(self.blur());
        rows.push(settings_row(
            &tr!("Title bars"),
            &tr!("Shown on floating windows."),
            list,
        ));
        if self.look.titlebar != Titlebar::Off {
            let sides = [None, Some(ButtonSide::Left), Some(ButtonSide::Right)];
            let active = sides.iter().position(|side| *side == self.look.buttons);
            let control = segmented(
                "titlebar-buttons",
                &sides
                    .map(|side| side.map_or_else(|| tr!("As theme"), ButtonSide::translated_label))
                    .each_ref()
                    .map(String::as_str),
                active.unwrap_or(0),
            );
            if let Some(index) = control.selected() {
                self.look.buttons = sides[index];
            }
            rows.push(settings_row(
                &tr!("Window buttons"),
                &tr!("The side of the close, minimize and maximize buttons."),
                control,
            ));
        }
        settings_section(
            &tr!("Windows"),
            &tr!(
                "What shows through windows, and the title bars of floating ones, in the style of any theme."
            ),
            rows,
        )
    }
}

/// The name the page shows for an icon set of [`ICON_SETS`].
fn icon_set_title(name: &str) -> String {
    match name {
        "lucide" => tr!("Outlines"),
        "thin" => tr!("Thin outlines"),
        "bold" => tr!("Bold outlines"),
        "filled" => tr!("Filled"),
        "pixel" => tr!("Pixel"),
        "phosphor" => tr!("Phosphor"),
        "heroicons" => tr!("Heroicons"),
        "bootstrap" => tr!("Bootstrap"),
        "octicons" => tr!("Octicons"),
        other => other.to_owned(),
    }
}

/// A selectable tile, as in desktop setup.
pub(crate) fn pick(key: &str, active: bool, content: Element) -> Element {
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

pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    g1::fs::write_atomic(path, text.as_bytes())
        .map_err(|e| tr!("can't write {path}: {e}", path = path.display(), e = e))
}

pub(crate) fn json_escape(value: &str) -> String {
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

/// Replaces the value of `key`, a string, number or boolean, in a flat JSON object while keeping
/// all other fields intact. `value` is JSON.
fn update_json(json: &str, key: &str, value: &str) -> String {
    let needle = format!("\"{key}\"");
    let field = json.find(&needle).and_then(|at| {
        let rest = json[at + needle.len()..].trim_start().strip_prefix(':')?;
        Some(json.len() - rest.trim_start().len())
    });
    if let Some(start) = field {
        let old = &json[start..];
        let len = if old.starts_with('"') {
            let mut escaped = false;
            old.char_indices()
                .skip(1)
                .find(|&(_, c)| {
                    let ends = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    ends
                })
                .map(|(i, _)| i + 1)
        } else {
            old.find([',', '}'])
        };
        if let Some(len) = len {
            return format!("{}{value}{}", &json[..start], &old[len..]);
        }
    }
    if let Some(end) = json.rfind('}') {
        let before = json[..end].trim_end();
        let comma = if before.ends_with('{') || before.ends_with(',') {
            ""
        } else {
            ","
        };
        return format!("{before}{comma}{needle}:{value}{}", &json[end..]);
    }
    format!("{{{needle}:{value}}}")
}

/// Changes the choices desktop setup saved, so running it again starts from what the desktop has.
/// The values are JSON.
pub(crate) fn save_setup_state(home: &Path, fields: &[(&str, String)]) -> Result<(), String> {
    let state = home.join(".local/state/tessos");
    for file in ["completed.json", "setup.json"] {
        let path = state.join(file);
        if let Ok(mut text) = std::fs::read_to_string(&path) {
            for (key, value) in fields {
                text = update_json(&text, key, value);
            }
            return write(&path, &text);
        }
    }
    Ok(())
}
