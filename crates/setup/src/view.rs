//! A themed walkthrough. Without a Home, all choices and replies stay in memory.

use crate::{
    choices::{
        BROWSERS, Choices, LAYOUTS, PAGES, browser_title, layout_title, package, page_title, slug,
    },
    system::{Home, PACKAGES_FROM, PACKAGES_TO},
};
use g1::ui::{
    Align, Cx, Element, ElementId, Image, Justify, TextField, View, Visual, column, div, image,
    label, row, scroll_y, spacer,
};
use g1::uic::tr;
use g1::uic::{
    Mode, Seed, ThemePreset, Tone, UiIcon, accordion, badge, btn_outline, btn_primary, callout,
    card, card_header, checkbox, current_theme, field, heading, kv_text, muted, ornate,
    progress_bar, sidebar_item, text_field, theme_backdrop, ui_icon, ui_icon_styled,
};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use tess_bar::{Edge, Preset};
use tess_ui::oled::{Oled, Preset as Protect};
use tess_ui::{Appearance, ButtonSide, Packages, Titlebar, custom_seed};

const PREVIEWS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/previews.rs"));

enum Event {
    Preview(String),
    Progress(String, u8),
    Line(String),
    Applied,
}

/// The newest lines of the log that are kept.
const LOG: usize = 500;

/// How far applying the choices is.
#[derive(Default)]
struct Install {
    percent: u8,
    packages: Packages,
    log: VecDeque<String>,
    show_log: bool,
}

pub(crate) struct Wizard {
    home: Option<Home>,
    choices: Choices,
    look: Appearance,
    name: TextField,
    picture: TextField,
    accent: TextField,
    manual: TextField,
    bash_search: TextField,
    bash_page: usize,
    images: Vec<Image>,
    job: Option<Receiver<Result<Event, String>>>,
    status: String,
    error: String,
    done: bool,
    preview: Option<String>,
    password: TextField,
    focus_password: bool,
    install: Option<Install>,
    /// The connected monitors, and the protection each has.
    monitors: Vec<String>,
    oled: Oled,
}

/// The names of the connected monitors, or made-up ones in simulation.
fn monitors(home: Option<&Home>) -> Vec<String> {
    if home.is_none() {
        return vec!["DP-1".into(), "HDMI-A-1".into()];
    }
    g1::gpu::Monitors::open().map_or(Vec::new(), |monitors| {
        monitors.list().iter().map(|m| m.name.clone()).collect()
    })
}

impl Wizard {
    pub(crate) fn new(home: Option<Home>, choices: Choices) -> Self {
        let look = Appearance::parse(&choices.theme);
        let accent = match look.seed {
            Seed::Custom(color) => color.to_hex(),
            _ => String::new(),
        };
        Self {
            monitors: monitors(home.as_ref()),
            oled: home
                .as_ref()
                .map_or(Oled::default(), |home| Oled::load(&home.0)),
            home,
            look,
            picture: TextField::new(&choices.picture)
                .with_placeholder("/home/alex/Pictures/mountains.jpg"),
            name: TextField::new(&choices.name),
            accent: TextField::new(accent).with_placeholder("#6c65ed"),
            bash_search: TextField::default(),
            bash_page: tess_ui::prompt::themes()
                .position(|(name, _)| name == choices.bash)
                .unwrap_or_default()
                / PROMPTS_PER_PAGE,
            choices,
            manual: TextField::default(),
            images: ThemePreset::ALL
                .into_iter()
                .map(|preset| {
                    let key = slug(preset);
                    let (_, bytes) = PREVIEWS
                        .iter()
                        .find(|(name, _)| *name == key)
                        .expect("preset wallpaper");
                    Image::from_rgba(320, 180, bytes.to_vec())
                })
                .collect(),
            job: None,
            status: String::new(),
            error: String::new(),
            done: false,
            preview: None,
            password: TextField::default().with_secret(),
            focus_password: false,
            install: None,
        }
    }

    fn problem(&self) -> Option<String> {
        if self.look.scheme.is_none()
            && !self.accent.text.is_empty()
            && custom_seed(&self.accent.text).is_none()
        {
            return Some(tr!("Use a six-digit accent such as #6c65ed."));
        }
        if !self.choices.picture_valid() {
            return Some(tr!(
                "Enter an absolute PNG or JPEG path, or select a wallpaper."
            ));
        }
        if self.choices.check().is_err() {
            return Some(tr!(
                "Use letters, numbers, spaces, - or _ in a short theme name."
            ));
        }
        None
    }

    fn save(&mut self) -> bool {
        if let Some(home) = &self.home
            && let Err(error) = home.save(&self.choices)
        {
            self.error = error;
            return false;
        }
        true
    }

    fn go(&mut self, page: usize) {
        if self.problem().is_some() || self.job.is_some() || self.preview.is_some() {
            return;
        }
        self.error.clear();
        let previous = self.choices.page;
        self.choices.page = page;
        if !self.save() {
            self.choices.page = previous;
        }
    }

    fn work(
        &mut self,
        status: String,
        task: impl FnOnce(&mpsc::Sender<Result<Event, String>>) -> Result<Event, String>
        + Send
        + 'static,
    ) {
        self.status = status;
        let (send, receive) = mpsc::channel();
        self.error.clear();
        self.job = Some(receive);
        std::thread::spawn(move || drop(send.send(task(&send))));
    }

    fn confirm(&mut self, packages: String) {
        self.preview = Some(packages);
        self.focus_password = true;
        self.error.clear();
    }

    fn prepare(&mut self) {
        if self.problem().is_some() || self.job.is_some() {
            return;
        }
        if let Some(home) = self.home.clone() {
            let choices = self.choices.clone();
            self.work(tr!("Checking packages…"), move |_| {
                home.preview(&choices).map(Event::Preview)
            });
        } else {
            self.confirm(self.choices.packages().join(", "));
        }
    }

    fn cancel(&mut self) {
        self.preview = None;
        self.password.set_text("");
        self.error.clear();
        self.focus_password = false;
    }

    fn finish(&mut self) {
        if self.job.is_some() || self.password.text.is_empty() {
            return;
        }
        let Some(preview) = self.preview.take() else {
            return;
        };
        let password = self.password.text.clone();
        self.password.set_text("");
        if let Some(home) = self.home.clone() {
            let choices = self.choices.clone();
            self.install = Some(Install::default());
            self.work(tr!("Checking your choices…"), move |events| {
                let before = home.load("completed.json")?;
                home.apply(
                    &choices,
                    &preview,
                    password,
                    |stage, percent| drop(events.send(Ok(Event::Progress(stage, percent)))),
                    &|line| drop(events.send(Ok(Event::Line(line)))),
                )?;
                home.wallpaper(&choices, before.as_ref())?;
                Ok(Event::Applied)
            });
        } else if password == "wrong" {
            self.confirm(preview);
            self.error = tr!("Simulated authentication failed. Try another sample password.");
        } else {
            self.install = Some(Install::default());
            self.work(tr!("Checking your choices…"), |events| {
                simulate(events);
                Ok(Event::Applied)
            });
        }
    }

    /// Takes in one line a command printed.
    fn line(&mut self, line: String) {
        let Some(install) = &mut self.install else {
            return;
        };
        install.packages.read(&line);
        if let Some(percent) = install.packages.percent(PACKAGES_FROM, PACKAGES_TO) {
            install.percent = install.percent.max(percent);
        }
        install.log.push_back(line);
        if install.log.len() > LOG {
            install.log.pop_front();
        }
    }

    fn poll(&mut self, cx: &mut Cx) {
        while let Some(job) = &self.job {
            let result = match job.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    cx.request_redraw_after(Duration::from_millis(80));
                    return;
                }
                Err(TryRecvError::Disconnected) => Err(tr!("The background task stopped.")),
            };
            if !matches!(result, Ok(Event::Progress(..) | Event::Line(_))) {
                self.job = None;
            }
            match result {
                Ok(Event::Progress(stage, percent)) => {
                    self.status = stage;
                    if let Some(install) = &mut self.install {
                        install.percent = install.percent.max(percent);
                    }
                }
                Ok(Event::Line(line)) => self.line(line),
                Ok(Event::Preview(packages)) => self.confirm(packages),
                Ok(Event::Applied) => {
                    self.done = true;
                    if let Some(install) = &mut self.install {
                        install.percent = 100;
                    }
                }
                Err(error) => self.error = error,
            }
        }
    }

    fn appearance(&mut self) -> Element {
        let mut modes = row().gap(8.0);
        for (mode, id, title) in [
            (Mode::Light, "Light", tr!("Light")),
            (Mode::Dark, "Dark", tr!("Dark")),
        ] {
            let button = pick(id, mode == self.look.mode, label(&title)).grow(1.0);
            if button.clicked() {
                self.look.mode = mode;
            }
            modes = modes.child(button);
        }
        let mut body = column().gap(10.0).child(modes);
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
                let item = pick(preset.name(), self.look.preset == preset, content)
                    .width(106.0)
                    .background(colors.canvas);
                if item.clicked() {
                    if self.choices.wallpaper == slug(self.look.preset) {
                        self.choices.wallpaper = slug(preset);
                    }
                    self.look.preset = preset;
                }
                line = line.child(item);
            }
            body = body.child(line);
        }
        body = body.child(heading(
            &tr!(
                "Colors · {palette}",
                palette = self.look.translated_palette_name()
            ),
            3,
        ));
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
                        label(look.translated_palette_name())
                            .text_size(13.0)
                            .text_color(colors.text)
                            .nowrap(),
                    )
                    .child(bars);
                let item = pick(
                    &format!("palette {}", look.palette_name()),
                    look == self.look,
                    content,
                )
                .width(106.0)
                .background(colors.surface.with_alpha(1.0));
                if item.clicked() {
                    self.look = look;
                }
                line = line.child(item);
            }
            body = body.child(line);
        }
        let mut swatches = row().gap(9.0);
        for look in self.look.accents() {
            let fill = look.theme().colors().accent;
            let button = div()
                .id(ElementId::new(look.accent_name()))
                .size(28.0, 28.0)
                .rounded(14.0)
                .background(fill)
                .focusable()
                .border(
                    if self.look == look { 3.0 } else { 0.0 },
                    current_theme().palette.text,
                )
                .focus_visual(Visual::default().with_border(current_theme().palette.text));
            if button.clicked() {
                self.look = look;
                self.accent.set_text("");
            }
            swatches = swatches.child(button);
        }
        let mut custom = row().gap(18.0).child(
            field(
                &tr!("Theme name"),
                &tr!("Optional"),
                text_field(&mut self.name),
            )
            .grow(1.0),
        );
        // A palette has only its own colors.
        if self.look.scheme.is_none() {
            custom = custom.child(
                field(
                    &tr!("Custom accent"),
                    &tr!("Hex color"),
                    text_field(&mut self.accent),
                )
                .grow(1.0),
            );
        }
        if let Some(seed) = custom_seed(&self.accent.text) {
            self.look.seed = seed;
        } else if self.accent.text.is_empty() && matches!(self.look.seed, Seed::Custom(_)) {
            self.look.seed = Seed::Original;
        }
        self.choices.name = self.name.text.clone();
        self.choices.theme = self.look.file();
        body.child(heading(
            &tr!("Accent · {accent}", accent = self.look.accent_name()),
            3,
        ))
        .child(swatches)
        .child(custom)
    }

    fn wallpaper(&mut self) -> Element {
        let custom = text_field(&mut self.picture);
        self.choices.picture = self.picture.text.clone();
        let mut body = column().gap(10.0).child(field(
            &tr!("Your own picture"),
            &tr!("Optional PNG or JPEG path"),
            custom,
        ));
        for (i, group) in ThemePreset::ALL.chunks(3).enumerate() {
            let mut line = row().gap(10.0);
            for (j, &preset) in group.iter().enumerate() {
                let key = slug(preset);
                let inner = column()
                    .gap(6.0)
                    .child(
                        image(&self.images[i * 3 + j])
                            .size(192.0, 108.0)
                            .rounded(6.0),
                    )
                    .child(label(preset.name()));
                let item = pick(
                    &format!("wall-{key}"),
                    self.choices.picture.is_empty() && self.choices.wallpaper == key,
                    inner,
                )
                .width(218.0);
                if item.clicked() {
                    self.picture.set_text("");
                    self.choices.picture.clear();
                    self.choices.wallpaper = key;
                }
                line = line.child(item);
            }
            body = body.child(line);
        }
        body
    }

    fn windows(&mut self, cx: &mut Cx) -> Element {
        let mut line = row().gap(10.0);
        for (i, name) in LAYOUTS.iter().enumerate() {
            let diagram = layout_preview(i);
            let detail = [
                tr!("Move and resize overlapping windows freely."),
                tr!("New windows divide the space automatically."),
                tr!("Move across a horizontal strip of windows."),
            ][i]
                .clone();
            let title = layout_title(i);
            let item = pick(
                name,
                self.choices.layout == i,
                column()
                    .gap(10.0)
                    .child(diagram)
                    .child(heading(&title, 3))
                    .child(muted(&detail)),
            )
            .width(218.0);
            if item.clicked() {
                self.choices.layout = i;
            }
            line = line.child(item);
        }
        let mut body = column().gap(20.0).child(line);
        if self.choices.layout == 0 {
            body = body.child(self.titlebars(cx));
        }
        body.child(callout(&tr!("Desktop shortcuts"), &tr!("Super + Enter opens a terminal and Super + F your files. Super + Q closes a window. Super + arrows change focus. Hold Super and drag with the left or right mouse button to move or resize."), Tone::Accent))
    }

    /// Which theme floating windows take their title bars from, or none.
    fn titlebars(&mut self, cx: &mut Cx) -> Element {
        // The id of each choice and what it shows.
        let choices: Vec<(&str, String, Titlebar)> = [
            ("As theme", tr!("As theme"), Titlebar::Theme),
            ("Off", tr!("Off"), Titlebar::Off),
        ]
        .into_iter()
        .chain(ThemePreset::ALL.map(|preset| {
            let name = preset.name();
            (name, name.into(), Titlebar::Preset(preset))
        }))
        .collect();
        let mut head = row()
            .gap(6.0)
            .align_center()
            .child(heading(&tr!("Title bars"), 3))
            .child(div().grow(1.0));
        if self.look.titlebar != Titlebar::Off {
            head = head.child(label(tr!("Buttons")).text_size(12.0));
            for side in [None, Some(ButtonSide::Left), Some(ButtonSide::Right)] {
                let name = side.map_or("As theme", ButtonSide::label);
                let title = side.map_or_else(|| tr!("As theme"), ButtonSide::translated_label);
                let item = pick(
                    &format!("titlebar buttons {name}"),
                    self.look.buttons == side,
                    label(&title).text_size(12.0),
                )
                .padding(6.0);
                if item.clicked() {
                    self.look.buttons = side;
                }
                head = head.child(item);
            }
        }
        let mut body = column().gap(6.0).child(head);
        for group in choices.chunks(7) {
            let mut line = row().gap(6.0);
            for (name, title, titlebar) in group {
                let item = pick(
                    &format!("titlebar {name}"),
                    self.look.titlebar == *titlebar,
                    label(title).text_size(12.0),
                )
                .width(92.0)
                .padding(6.0);
                if item.clicked() {
                    self.look.titlebar = *titlebar;
                }
                line = line.child(item);
            }
            body = body.child(line);
        }
        self.choices.theme = self.look.file();
        let desktop = self.look.theme();
        let mut window = column();
        if let Some(bar) = self.look.titlebar_preview(cx, &tr!("Terminal")) {
            window = window.child(bar);
        }
        let frame = self.look.window_frame();
        body.child(
            frame.around(
                window.child(
                    row()
                        .padding_xy(12., 8.)
                        .gap(8.)
                        .background(desktop.palette.canvas)
                        .child(
                            label("~")
                                .font(desktop.style.mono_font)
                                .text_color(desktop.palette.muted),
                        )
                        .child(
                            label("$")
                                .font(desktop.style.mono_font)
                                .text_color(desktop.palette.text),
                        )
                        .child(div().size(8., 14.).background(desktop.palette.accent)),
                ),
            ),
        )
    }

    fn bars(&mut self) -> Element {
        let mut panels = self.choices.panels();
        let active_preset = panels.matching_preset();

        let mut presets = row().gap(10.0);
        for preset in Preset::ALL {
            let short = match preset {
                Preset::Mac => tr!("Top + dock"),
                Preset::Windows => tr!("Bottom bar"),
                Preset::TopBar => tr!("Top bar"),
                Preset::None => tr!("Off"),
            };
            let item = pick(
                &format!("preset-{}", preset.label()),
                active_preset == Some(preset),
                column()
                    .gap(6.0)
                    .child(tess_bar::preview::mini(tess_bar::SetupPanels::from_preset(
                        preset,
                    )))
                    .child(label(short).text_size(12.5).medium()),
            )
            .width(162.0)
            .padding(8.0);
            if item.clicked() {
                panels = tess_bar::SetupPanels::from_preset(preset);
            }
            presets = presets.child(item);
        }

        let selected_wp = ThemePreset::ALL
            .iter()
            .position(|&p| slug(p) == self.choices.wallpaper)
            .unwrap_or(0);
        let live = bars_live_preview(&self.images[selected_wp], panels);

        let bar_card = {
            let mut body = column()
                .gap(8.0)
                .child(checkbox(&tr!("Enable bar"), &mut panels.bar_enabled));
            let mut edges = row().gap(5.0);
            for edge in Edge::ALL {
                let item = pick(
                    &format!("bar-edge-{}", edge.name()),
                    panels.bar_enabled && panels.bar_edge == edge,
                    label(edge_title(edge)).text_size(11.5),
                )
                .padding_xy(10.0, 5.0)
                .disabled(!panels.bar_enabled);
                if item.clicked() {
                    panels.bar_edge = edge;
                }
                edges = edges.child(item);
            }
            body = body.child(edges).child(
                checkbox(&tr!("Open windows in bar"), &mut panels.windows_in_bar)
                    .disabled(!panels.bar_enabled),
            );
            card().width(334.0).padding(12.0).child(body)
        };

        let task_card = {
            let mut body = column().gap(8.0).child(checkbox(
                &tr!("Enable taskbar"),
                &mut panels.taskbar_enabled,
            ));
            let mut edges = row().gap(5.0);
            for edge in Edge::ALL {
                let item = pick(
                    &format!("taskbar-edge-{}", edge.name()),
                    panels.taskbar_enabled && panels.taskbar_edge == edge,
                    label(edge_title(edge)).text_size(11.5),
                )
                .padding_xy(10.0, 5.0)
                .disabled(!panels.taskbar_enabled);
                if item.clicked() {
                    panels.taskbar_edge = edge;
                }
                edges = edges.child(item);
            }
            body = body.child(edges).child(
                checkbox(&tr!("Floating dock style"), &mut panels.taskbar_dock)
                    .disabled(!panels.taskbar_enabled),
            );
            card().width(334.0).padding(12.0).child(body)
        };

        self.choices.set_panels(panels);

        let mut body = column()
            .gap(12.0)
            .child(presets)
            .child(live)
            .child(row().gap(10.0).child(bar_card).child(task_card));
        if !self.monitors.is_empty() {
            body = body.child(self.protection());
        }
        body.child(muted(&tr!(
            "Add, reorder or write custom script modules anytime in ~/.config/tessos/bar.conf."
        )))
    }

    /// The OLED preset of each monitor.
    fn protection(&mut self) -> Element {
        let mut body = column()
            .gap(8.0)
            .child(heading(&tr!("OLED protection"), 3))
            .child(muted(
                &tr!("For OLED monitors, which bright things that never move can wear out. Change each part later in Settings → Displays."),
            ));
        for monitor in self.monitors.clone() {
            let chosen = self
                .choices
                .protection()
                .find(|(name, _)| *name == monitor)
                .map(|(_, preset)| preset)
                .or_else(|| Protect::of(&self.oled.of(&monitor)));
            let mut line = row()
                .gap(6.0)
                .align(Align::Center)
                .child(label(&monitor).width(110.0));
            for preset in Protect::ALL {
                let item = pick(
                    &format!("oled-{monitor}-{}", preset.name()),
                    chosen == Some(preset),
                    label(preset.translated_label()).text_size(12.0),
                )
                .padding_xy(12.0, 6.0);
                if item.clicked() {
                    self.choices.protect(&monitor, preset);
                }
                line = line.child(item);
            }
            body = body.child(line).child(muted(
                &chosen.map_or_else(|| tr!("Settings of your own."), Protect::translated_summary),
            ));
        }
        body
    }

    fn browser(&mut self) -> Element {
        let mut list = column().gap(10.0);
        for (i, (name, _, _)) in BROWSERS.iter().enumerate() {
            let detail = [
                tr!("Leave browser settings alone."),
                tr!("Mozilla’s browser with tracking protection."),
                tr!("Open-source browser based on the Chromium engine."),
                tr!("A Qt browser from KDE."),
            ][i]
                .clone();
            let title = browser_title(i);
            let item = pick(
                name,
                self.choices.browser == i,
                column()
                    .gap(4.0)
                    .child(heading(&title, 3))
                    .child(muted(&detail)),
            );
            if item.clicked() {
                self.choices.choose_browser(i);
            }
            list = list.child(item);
        }
        list
    }

    fn apps(&mut self) -> Element {
        let manual = text_field(&mut self.manual).grow(1.0);
        let add = btn_primary(&tr!("Add package"));
        if add.clicked() || manual.submitted() {
            let name = self.manual.text.trim();
            if package(name) {
                if !self.choices.apps.iter().any(|p| p == name) {
                    self.choices.apps.push(name.into());
                }
                self.manual.set_text("");
                self.error.clear();
            } else {
                self.error = tr!("Enter one package name, for example vlc.");
            }
        }
        let mut body = column()
            .gap(12.0)
            .child(row().gap(10.0).child(manual).child(add))
            .child(callout(
                &tr!("Official repositories and AUR"),
                &tr!("Enter Arch repository, multilib or AUR package names. AUR packages are checked against tess-aur lists before building."),
                Tone::Accent,
            ));
        let options = self.choices.apps.clone();
        let mut items = column().gap(6.0);
        for group in options.chunks(3) {
            let mut line = row().gap(8.0);
            for name in group {
                let mut selected = self.choices.apps.contains(name);
                let item = checkbox(name, &mut selected).width(215.0);
                if selected && !self.choices.apps.contains(name) {
                    self.choices.apps.push(name.clone());
                }
                if !selected {
                    self.choices.apps.retain(|p| p != name);
                }
                line = line.child(item);
            }
            items = items.child(line);
        }
        body = body.child(items);
        body
    }

    fn plugins(&mut self) -> Element {
        let mut list = column().gap(10.0);
        for plugin in tess_plugins::all() {
            let chosen = self.choices.plugins.contains(&plugin.id);
            let item = pick(
                &format!("plugin {}", plugin.id),
                chosen,
                row()
                    .gap(12.0)
                    .align_center()
                    .child(ui_icon(plugin.icon(), 24.0))
                    .child(
                        column()
                            .grow(1.0)
                            .gap(4.0)
                            .child(heading(&plugin.name, 3))
                            .child(muted(&plugin.summary)),
                    )
                    .children(chosen.then(|| badge(&tr!("Selected"), Tone::Accent))),
            );
            if item.clicked() {
                if chosen {
                    self.choices.plugins.retain(|id| *id != plugin.id);
                } else {
                    self.choices.plugins.push(plugin.id.clone());
                }
            }
            list = list.child(item);
        }
        list.child(callout(
            &tr!("Add or remove them at any time"),
            &tr!("Settings and the App Store have a Plugins page. A plugin follows your theme and is updated with the system."),
            Tone::Accent,
        ))
    }

    fn bash(&mut self) -> Element {
        let off = btn_outline(&tr!("Off")).disabled(self.choices.bash.is_empty());
        if off.clicked() {
            self.choices.bash.clear();
        }
        let settings = row()
            .gap(12.)
            .align_center()
            .child(off)
            .child(label(if self.choices.bash.is_empty() {
                tr!("Choose a theme")
            } else {
                self.choices.bash.clone()
            }))
            .child(spacer())
            .child(checkbox(
                &tr!("Use system theme colors"),
                &mut self.choices.bash_colors,
            ));
        let input = text_field(&mut self.bash_search).grow(1.);
        if input.changed() {
            self.bash_page = 0;
        }
        let search = self.bash_search.text.trim().to_ascii_lowercase();
        let matches: Vec<_> = tess_ui::prompt::themes()
            .filter(|(name, _)| name.contains(&search))
            .collect();
        let pages = matches.len().div_ceil(PROMPTS_PER_PAGE);
        self.bash_page = self.bash_page.min(pages.saturating_sub(1));
        let back = btn_outline(&tr!("Previous themes")).disabled(self.bash_page == 0);
        let more = btn_outline(&tr!("More themes")).disabled(self.bash_page + 1 >= pages);
        if back.clicked() {
            self.bash_page -= 1;
        }
        if more.clicked() {
            self.bash_page += 1;
        }
        let mut list = column().gap(8.).child(settings).child(
            row()
                .align_center()
                .gap(8.)
                .child(input)
                .child(muted(&format!(
                    "{} / {}",
                    (self.bash_page + 1).min(pages),
                    pages
                )))
                .child(back)
                .child(more),
        );
        if matches.is_empty() {
            return list.child(muted(&tr!("No matching themes. Try a shorter name.")));
        }
        for (name, sample) in matches
            .into_iter()
            .skip(self.bash_page * PROMPTS_PER_PAGE)
            .take(PROMPTS_PER_PAGE)
        {
            let item = pick(
                name,
                self.choices.bash == name,
                column()
                    .gap(4.)
                    .child(heading(name, 3))
                    .child(prompt_sample(name, sample, self.choices.bash_colors)),
            );
            if item.clicked() {
                self.choices.bash = name.into();
            }
            list = list.child(item);
        }
        list
    }

    fn review(&self) -> Element {
        let selected = ThemePreset::ALL
            .iter()
            .position(|&p| slug(p) == self.choices.wallpaper)
            .expect("wallpaper");
        let packages = self.choices.packages();
        let details = column()
            .grow(1.0)
            .gap(10.0)
            .child(kv_text(&tr!("Theme"), &self.choices.title()))
            .child(kv_text(&tr!("Base"), self.look.preset.name()))
            .child(kv_text(
                &tr!("Mode"),
                &if self.look.mode == Mode::Dark {
                    tr!("Dark")
                } else {
                    tr!("Light")
                },
            ))
            .child(kv_text(
                &tr!("Colors"),
                &self.look.translated_palette_name(),
            ))
            .child(kv_text(
                &tr!("Accent"),
                &self.look.theme().colors().accent.to_hex(),
            ))
            .child(kv_text(&tr!("Windows"), &layout_title(self.choices.layout)))
            .child(kv_text(&tr!("Bar & taskbar"), &panels_title(&self.choices)))
            .child(kv_text(
                &tr!("Browser"),
                &browser_title(self.choices.browser),
            ))
            .child(kv_text(&tr!("Plugins"), &plugins_title(&self.choices)))
            .child(kv_text(&tr!("Oh My Bash"), &prompt_title(&self.choices)));
        let preview = if self.choices.picture.is_empty() {
            column()
                .gap(6.0)
                .child(
                    image(&self.images[selected])
                        .size(272.0, 153.0)
                        .rounded(10.0),
                )
                .child(muted(ThemePreset::ALL[selected].name()))
        } else {
            column()
                .width(272.)
                .gap(8.)
                .child(heading(&tr!("Your picture"), 3))
                .child(muted(&self.choices.picture))
        };
        let explain = if self.home.is_none() {
            tr!("Use a made-up password on the next screen. No files or packages will change.")
        } else {
            tr!(
                "Your account password authorizes a root snapshot, package installation and desktop setup. The snapshot excludes your home folder."
            )
        };
        column()
            .gap(14.0)
            .child(row().gap(18.0).child(preview).child(details))
            .child(heading(&tr!("Packages to install"), 3))
            .child(label(if packages.is_empty() {
                tr!("None")
            } else {
                packages.join(", ")
            }))
            .child(callout(&tr!("What happens next"), &explain, Tone::Accent))
    }
}

/// Plays an installation without touching the system.
fn simulate(events: &mpsc::Sender<Result<Event, String>>) {
    let send = |event| drop(events.send(Ok(event)));
    let pause = || {
        if !cfg!(test) {
            std::thread::sleep(Duration::from_millis(600));
        }
    };
    send(Event::Progress(
        tr!("Installing packages and dependencies…"),
        PACKAGES_FROM,
    ));
    for line in [
        "Packages (2) sample-app-1.0-1  sample-library-2.0-1",
        " sample-library-2.0-1-x86_64 downloading...",
        " sample-app-1.0-1-x86_64 downloading...",
        "checking keyring...",
        "installing sample-library...",
        "installing sample-app...",
    ] {
        pause();
        send(Event::Line(line.into()));
    }
    pause();
    send(Event::Progress(
        tr!("Saving desktop settings…"),
        PACKAGES_TO,
    ));
    pause();
}

const PROMPTS_PER_PAGE: usize = 4;

fn prompt_sample(name: &str, sample: &str, system: bool) -> Element {
    let theme = current_theme();
    let palette = system.then(|| theme.colors());
    let palette = palette.as_ref();
    let background = palette.map_or(g1::ui::Color::hex(0x161923), |c| c.canvas);
    let text = palette.map_or(tess_ui::prompt::color(7, None), |c| c.text);
    let mut terminal = column().padding(8.).rounded(6.).background(background);
    let mut lines = sample.split(r"\n").peekable();
    while let Some(line) = lines.next() {
        let mut prompt = row().align_center();
        for run in line.split('§').skip(1) {
            let (style, content) = run.split_once(' ').expect("prompt text");
            let (fg, bg) = style.split_once(':').unwrap_or((style, ""));
            let color = |index: &str| {
                let mut index = index.parse().expect("terminal color");
                if system && name.starts_with("powerline") {
                    index = match (name, index) {
                        ("powerline-naked", 240) => 8,
                        ("powerline-naked", 254) => 6,
                        (_, 0) => 32,
                        (_, 7) => 240,
                        _ => index,
                    };
                }
                tess_ui::prompt::color(index, palette)
            };
            let mut segment = label(content)
                .font(theme.style.mono_font)
                .text_size(13.)
                .text_color(if fg.is_empty() { text } else { color(fg) });
            if system && name == "dos" {
                segment = segment.text_color(color("6"));
            }
            if !bg.is_empty() {
                let fill = color(bg);
                segment = segment.background(fill);
                if fg.is_empty() && !system && fill.r + fill.g + fill.b > 1.5 {
                    segment = segment.text_color(color("0"));
                }
            }
            prompt = prompt.child(segment);
        }
        if lines.peek().is_none() {
            prompt = prompt
                .child(div().width(5.))
                .child(div().size(7., 14.).background(theme.palette.accent));
        }
        terminal = terminal.child(prompt);
    }
    terminal
}

fn edge_title(edge: Edge) -> String {
    match edge {
        Edge::Top => tr!("Top"),
        Edge::Bottom => tr!("Bottom"),
        Edge::Left => tr!("Left"),
        Edge::Right => tr!("Right"),
    }
}

/// The review's line on the bar and the taskbar. [`Choices::panels_summary`] is the same in English,
/// for the notes of the setup.
fn panels_title(choices: &Choices) -> String {
    let panels = choices.panels();
    let mut parts = Vec::new();
    if panels.bar_enabled {
        let edge = edge_title(panels.bar_edge);
        parts.push(if panels.windows_in_bar {
            tr!("Bar ({edge}, with open windows)", edge = edge)
        } else {
            tr!("Bar ({edge})", edge = edge)
        });
    }
    if panels.taskbar_enabled {
        let edge = edge_title(panels.taskbar_edge);
        parts.push(if panels.taskbar_dock {
            tr!("Dock ({edge})", edge = edge)
        } else {
            tr!("Taskbar ({edge})", edge = edge)
        });
    }
    if parts.is_empty() {
        tr!("Off")
    } else {
        parts.join(" + ")
    }
}

fn plugins_title(choices: &Choices) -> String {
    if choices.chosen_plugins().is_empty() {
        tr!("None")
    } else {
        choices.plugins_summary()
    }
}

fn prompt_title(choices: &Choices) -> String {
    let theme = &choices.bash;
    if theme.is_empty() {
        tr!("Off")
    } else if choices.bash_colors {
        tr!("{theme} (system colors)", theme = theme)
    } else {
        tr!("{theme} (theme colors)", theme = theme)
    }
}

fn pick(key: &str, active: bool, content: Element) -> Element {
    let theme = current_theme();
    let p = theme.palette;
    column()
        .id(ElementId::new(key))
        .padding(10.0)
        .rounded(theme.style.radius.min(12.0))
        .background(if active {
            p.accent.with_alpha(0.13)
        } else {
            theme.surface_fill()
        })
        .border(
            if active { 2.0 } else { 1.0 },
            if active { p.accent } else { p.line },
        )
        .focusable()
        .focus_visual(Visual::default().with_border(p.text))
        .hover(Visual::default().with_border(p.accent))
        .child(content)
}

fn layout_preview(index: usize) -> Element {
    let p = current_theme().palette;
    let windows = [
        [
            (14., 16., 100., 71.),
            (78., 48., 104., 64.),
            (45., 29., 100., 72.),
        ],
        [
            (8., 8., 88., 110.),
            (101., 8., 83., 52.),
            (101., 65., 83., 53.),
        ],
        [
            (-47., 8., 76., 110.),
            (35., 8., 112., 110.),
            (153., 8., 76., 110.),
        ],
    ];
    let mut preview = div()
        .size(192., 126.)
        .background(p.canvas)
        .rounded(6.)
        .clip();
    for (i, (x, y, w, h)) in windows[index].into_iter().enumerate() {
        let fill = if i == 1 { p.accent } else { p.muted };
        preview = preview.child(
            column()
                .absolute(x, y)
                .size(w, h)
                .rounded(5.)
                .border(1., fill)
                .background(p.surface)
                .child(div().height(10.).background(fill)),
        );
    }
    preview
}

fn bars_live_preview(wallpaper: &Image, panels: tess_bar::SetupPanels) -> Element {
    let theme = current_theme();
    let c = theme.colors();
    let w = 678.0_f32;
    let h = 216.0_f32;
    let bar_h = if panels.windows_in_bar { 28.0 } else { 24.0 };
    let bar_w = 34.0_f32;
    let dock_h = 30.0_f32;
    let dock_w = 36.0_f32;

    // Reserve visual insets so sample windows sit cleanly inside the available desktop area.
    let mut top_in = 0.0_f32;
    let mut bottom_in = 0.0_f32;
    let mut left_in = 0.0_f32;
    let mut right_in = 0.0_f32;
    if panels.bar_enabled {
        match panels.bar_edge {
            Edge::Top => top_in += bar_h,
            Edge::Bottom => bottom_in += bar_h,
            Edge::Left => left_in += bar_w,
            Edge::Right => right_in += bar_w,
        }
    }
    let taskbar_offset = if panels.bar_enabled && panels.bar_edge == panels.taskbar_edge {
        if panels.bar_edge.is_vertical() {
            bar_w
        } else {
            bar_h
        }
    } else {
        0.0
    };
    if panels.taskbar_enabled {
        let extra = if panels.taskbar_dock { 8.0 } else { 0.0 };
        match panels.taskbar_edge {
            Edge::Top => top_in += dock_h + extra,
            Edge::Bottom => bottom_in += dock_h + extra,
            Edge::Left => left_in += dock_w + extra,
            Edge::Right => right_in += dock_w + extra,
        }
    }

    let area_x = left_in;
    let area_y = top_in;
    let area_w = (w - left_in - right_in).max(160.0);
    let area_h = (h - top_in - bottom_in).max(80.0);

    let mut stage = div()
        .size(w, h)
        .rounded(theme.style.radius.min(10.0))
        .border(1.0, c.border)
        .clip()
        .child(image(wallpaper).absolute(0.0, 0.0).size(w, h));

    // Sample desktop windows sitting in the unobstructed desktop area.
    let win1_w = (area_w * 0.42).min(240.0);
    let win1_h = (area_h * 0.68).min(112.0);
    let win1_x = area_x + 28.0;
    let win1_y = area_y + ((area_h - win1_h) * 0.35).max(8.0);
    let win2_w = (area_w * 0.40).min(230.0);
    let win2_h = (area_h * 0.64).min(104.0);
    let win2_x = (area_x + area_w - win2_w - 28.0).max(win1_x + 60.0);
    let win2_y = area_y + ((area_h - win2_h) * 0.72).max(14.0);

    let sample_window = |title: &str, active: bool, x: f32, y: f32, ww: f32, wh: f32| {
        let header_bg = if active { c.accent } else { c.field };
        let header_fg = if active { c.on_accent } else { c.muted };
        column()
            .absolute(x, y)
            .size(ww, wh)
            .rounded(6.0)
            .background(c.surface.with_alpha(0.92))
            .border(1.0, if active { c.accent } else { c.border })
            .clip()
            .child(
                row()
                    .full_width()
                    .height(18.0)
                    .padding_xy(8.0, 0.0)
                    .align_center()
                    .background(header_bg)
                    .child(label(title).text_size(10.0).text_color(header_fg)),
            )
            .child(
                column()
                    .padding(8.0)
                    .gap(5.0)
                    .child(
                        div()
                            .size(ww * 0.55, 5.0)
                            .rounded(2.5)
                            .background(c.muted.with_alpha(0.35)),
                    )
                    .child(
                        div()
                            .size(ww * 0.38, 5.0)
                            .rounded(2.5)
                            .background(c.muted.with_alpha(0.22)),
                    ),
            )
    };

    stage = stage
        .child(sample_window(
            &tr!("Browser"),
            false,
            win2_x,
            win2_y,
            win2_w,
            win2_h,
        ))
        .child(sample_window(
            &tr!("Terminal"),
            true,
            win1_x,
            win1_y,
            win1_w,
            win1_h,
        ));

    let mini_pill = |text: &str, fg: g1::ui::Color, bg: g1::ui::Color| {
        div()
            .padding_xy(6.0, 2.0)
            .rounded(4.0)
            .background(bg)
            .child(label(text).text_size(9.5).text_color(fg))
    };
    let icon_pill = |glyph: UiIcon, size: f32, fg: g1::ui::Color, bg: g1::ui::Color| {
        div()
            .padding_xy(5.0, 3.0)
            .rounded(4.0)
            .background(bg)
            .child(ui_icon_styled(glyph, size, fg))
    };

    if panels.bar_enabled {
        let fill = theme.surface_fill();
        if panels.bar_edge.is_vertical() {
            let x = if panels.bar_edge == Edge::Left {
                0.0
            } else {
                w - bar_w
            };
            let mut col_inner = column()
                .full_size()
                .align(Align::Center)
                .padding_xy(4.0, 6.0)
                .gap(5.0)
                .child(icon_pill(UiIcon::Grid, 11.0, c.on_accent, c.accent))
                .child(mini_pill("1", c.on_accent, c.accent))
                .child(mini_pill("2", c.text, c.field));
            if panels.windows_in_bar {
                col_inner = col_inner
                    .child(div().size(18.0, 1.0).background(c.line))
                    .child(icon_pill(UiIcon::Terminal, 11.0, c.on_accent, c.accent))
                    .child(icon_pill(UiIcon::Globe, 11.0, c.text, c.field));
            }
            col_inner = col_inner
                .child(spacer())
                .child(icon_pill(UiIcon::Sparkles, 11.0, c.on_accent, c.accent))
                .child(icon_pill(UiIcon::Wifi, 11.0, c.text, c.field))
                .child(label("16:42").text_size(8.5).text_color(c.text));
            stage = stage.child(
                div()
                    .absolute(x, 0.0)
                    .size(bar_w, h)
                    .background(fill)
                    .border(1.0, c.border)
                    .child(col_inner),
            );
        } else {
            let y = if panels.bar_edge == Edge::Top {
                0.0
            } else {
                h - bar_h
            };
            let mut start = row()
                .align_center()
                .gap(4.0)
                .child(icon_pill(UiIcon::Grid, 11.0, c.on_accent, c.accent))
                .child(mini_pill("1", c.on_accent, c.accent))
                .child(mini_pill("2", c.text, c.field))
                .child(mini_pill("3", c.muted, c.field));
            if panels.windows_in_bar {
                start = start
                    .child(div().size(1.0, 12.0).background(c.line))
                    .child(icon_pill(UiIcon::Terminal, 12.0, c.on_accent, c.accent))
                    .child(icon_pill(UiIcon::Globe, 12.0, c.text, c.field))
                    .child(icon_pill(UiIcon::Folder, 12.0, c.muted, c.field));
            }
            let center = if panels.windows_in_bar {
                row()
            } else {
                row().child(
                    label(tr!("Sun 20 Dec  16:42"))
                        .text_size(9.5)
                        .text_color(c.text),
                )
            };
            let mut end = row()
                .align_center()
                .gap(4.0)
                .child(icon_pill(UiIcon::AppWindow, 11.0, c.text, c.field))
                .child(icon_pill(UiIcon::Sparkles, 11.0, c.on_accent, c.accent))
                .child(icon_pill(UiIcon::Volume, 11.0, c.text, c.field))
                .child(icon_pill(UiIcon::Wifi, 11.0, c.text, c.field))
                .child(icon_pill(UiIcon::BatteryFull, 11.0, c.text, c.field));
            if panels.windows_in_bar {
                end = end.child(label("16:42").text_size(9.5).text_color(c.text));
            }
            stage = stage.child(
                div()
                    .absolute(0.0, y)
                    .size(w, bar_h)
                    .background(fill)
                    .border(1.0, c.border)
                    .child(
                        row()
                            .full_size()
                            .align_center()
                            .padding_xy(8.0, 0.0)
                            .child(start)
                            .child(spacer())
                            .child(center)
                            .child(spacer())
                            .child(end),
                    ),
            );
        }
    }

    if panels.taskbar_enabled {
        let fill = theme.surface_fill();
        let rad = if panels.taskbar_dock { 14.0 } else { 0.0 };
        let gap_edge = if panels.taskbar_dock { 6.0 } else { 0.0 };
        if panels.taskbar_edge.is_vertical() {
            let th = if panels.taskbar_dock { 112.0 } else { h };
            let y = if panels.taskbar_dock {
                (h - th) * 0.5
            } else {
                0.0
            };
            let x = if panels.taskbar_edge == Edge::Left {
                taskbar_offset + gap_edge
            } else {
                w - dock_w - taskbar_offset - gap_edge
            };
            stage = stage.child(
                div()
                    .absolute(x, y)
                    .size(dock_w, th)
                    .rounded(rad)
                    .background(fill)
                    .border(1.0, c.border)
                    .child(
                        column()
                            .full_size()
                            .align(Align::Center)
                            .justify(Justify::Center)
                            .gap(6.0)
                            .child(icon_pill(UiIcon::Terminal, 13.0, c.on_accent, c.accent))
                            .child(icon_pill(UiIcon::Globe, 13.0, c.text, c.field))
                            .child(icon_pill(UiIcon::Folder, 13.0, c.muted, c.field)),
                    ),
            );
        } else {
            let tw = if panels.taskbar_dock { 150.0 } else { w };
            let x = if panels.taskbar_dock {
                (w - tw) * 0.5
            } else {
                0.0
            };
            let y = if panels.taskbar_edge == Edge::Top {
                taskbar_offset + gap_edge
            } else {
                h - dock_h - taskbar_offset - gap_edge
            };
            stage = stage.child(
                div()
                    .absolute(x, y)
                    .size(tw, dock_h)
                    .rounded(rad)
                    .background(fill)
                    .border(1.0, c.border)
                    .child(
                        row()
                            .full_size()
                            .align_center()
                            .justify(Justify::Center)
                            .gap(8.0)
                            .child(icon_pill(UiIcon::Terminal, 14.0, c.on_accent, c.accent))
                            .child(icon_pill(UiIcon::Globe, 14.0, c.text, c.field))
                            .child(icon_pill(UiIcon::Folder, 14.0, c.muted, c.field))
                            .child(icon_pill(UiIcon::Code, 14.0, c.muted, c.field)),
                    ),
            );
        }
    }

    stage
}

impl Wizard {
    /// The log, closed until the owner opens it.
    fn console(&mut self) -> Option<Element> {
        let install = self.install.as_mut()?;
        // The newest lines while it runs, so they stay in view; all of them once it has stopped.
        let shown = if self.job.is_some() {
            14
        } else {
            install.log.len()
        };
        let skip = install.log.len().saturating_sub(shown);
        let mut lines = column().gap(2.);
        for line in install.log.iter().skip(skip) {
            lines = lines.child(label(line).text_size(12.).truncate());
        }
        if install.log.is_empty() {
            lines = lines.child(muted(&tr!("Nothing has been printed.")));
        }
        let lines = scroll_y("console").height(250.).child(lines);
        Some(accordion(
            "log",
            &tr!("Console output"),
            &mut install.show_log,
            lines,
        ))
    }

    fn installing(&mut self) -> (String, String, Element) {
        let Some(install) = &self.install else {
            return (String::new(), String::new(), column());
        };
        let (percent, doing) = (install.percent, install.packages.doing());
        let failed = self.job.is_none();
        let mut body = column()
            .gap(12.)
            .child(label(format!("{} {percent}%", self.status)).medium())
            .child(progress_bar(
                f32::from(percent) / 100.,
                if failed { Tone::Danger } else { Tone::Accent },
            ));
        if let Some(doing) = doing {
            body = body.child(muted(&doing));
        }
        body = body.children(self.console());
        if failed {
            (
                tr!("Setup stopped"),
                tr!("Earlier changes may remain. Go back to review to try again."),
                body,
            )
        } else {
            (
                tr!("Setting up your desktop"),
                tr!("Keep this window open until setup is finished."),
                body,
            )
        }
    }

    fn confirmation(&mut self, cx: &mut Cx) -> Element {
        let simulation = self.home.is_none();
        if self.focus_password {
            cx.focus(self.password.id());
            self.focus_password = false;
        }
        let input = text_field(&mut self.password);
        let submitted = input.submitted();
        let packages = self.preview.as_deref().unwrap_or_default();
        let explanation = if simulation {
            tr!(
                "Use a made-up password. Enter wrong to simulate a failed attempt. No system changes will be made."
            )
        } else {
            tr!(
                "Authorize a root snapshot and apply your desktop settings. Pacman and yay will install the listed packages and dependencies using their default answers."
            )
        };
        let cancel = btn_outline(&tr!("Cancel"));
        let apply = btn_primary(&if simulation {
            tr!("Finish preview")
        } else {
            tr!("Authenticate and apply")
        })
        .disabled(self.password.text.is_empty());
        let mut panel = card()
            .id("confirmation")
            .full_width()
            .max_width(640.)
            .height(530.)
            .gap(14.)
            .child(
                card_header(
                    &if simulation {
                        tr!("Preview authentication")
                    } else {
                        tr!("Confirm desktop setup")
                    },
                    "",
                )
                .shrink(0.),
            )
            .child(muted(&explanation))
            .child(heading(&tr!("Packages to install"), 3))
            .child(
                scroll_y("transaction")
                    .grow(1.)
                    .child(label(if packages.is_empty() {
                        tr!("No packages need installing.")
                    } else {
                        packages.into()
                    })),
            )
            .child(field(
                &if simulation {
                    tr!("Sample password")
                } else {
                    tr!("Account password")
                },
                "",
                input,
            ));
        if !self.error.is_empty() {
            panel = panel.child(callout(&tr!("Setup"), &self.error, Tone::Danger));
        }
        let accepted = apply.clicked() || submitted;
        let cancelled = cancel.clicked();
        panel = panel.child(
            row()
                .align_center()
                .shrink(0.)
                .child(cancel)
                .child(spacer())
                .child(apply),
        );
        if cancelled {
            self.cancel();
        } else if accepted {
            self.finish();
        }
        column()
            .full_size()
            .align(Align::Center)
            .justify(Justify::Center)
            .background(current_theme().palette.canvas)
            .child(panel)
    }

    fn draw(&mut self, cx: &mut Cx) -> Element {
        if self.preview.is_some() {
            return self.confirmation(cx);
        }
        let theme = current_theme();
        let page = self.choices.page;
        let busy = self.job.is_some();
        let simulation = self.home.is_none();
        let mut rail = column().width(184.).shrink(0.).gap(10.).padding(8.);
        let locked = busy || self.done || self.install.is_some();
        for (i, title) in PAGES.iter().enumerate() {
            let number = (i + 1).to_string();
            let item = sidebar_item(title, &page_title(i), i == page, &number).disabled(locked);
            if item.clicked() {
                self.go(i);
            }
            rail = rail.child(item);
        }
        rail = rail.child(spacer()).child(badge(
            &if simulation {
                tr!("Simulation")
            } else {
                tr!("First login")
            },
            Tone::Accent,
        ));
        let titles = [
            tr!("Make TessOS yours"),
            tr!("Choose a background"),
            tr!("How should windows open?"),
            tr!("Bar and taskbar"),
            tr!("Pick your default browser"),
            tr!("Install extra apps"),
            tr!("Add plugins"),
            tr!("Choose a Bash prompt"),
            tr!("Review your desktop"),
        ];
        let detail = [
            tr!(
                "Start with a preset. Give it a name and a custom accent to save your own version."
            ),
            tr!("Choose a wallpaper independently of your theme."),
            tr!("Try a familiar floating desktop or let Hyprland arrange windows for you."),
            tr!("Enable a bar, a taskbar or dock, or leave the screen clear."),
            tr!("Your selection opens web links and HTML files."),
            tr!(
                "Add Arch repository, multilib or AUR packages by name. Uncheck any package to remove it."
            ),
            tr!("Bigger extras that TessOS sets up for you. Choose any, or continue without them."),
            tr!(
                "Select a theme to install Oh My Bash and add a line to ~/.bashrc, or leave it off."
            ),
            tr!("Go back to change any choice before finishing."),
        ];
        let installing = self.install.is_some() && !self.done;
        let (title, subtitle, content) = if installing {
            self.installing()
        } else if self.done {
            (
                if simulation {
                    tr!("Preview complete")
                } else {
                    tr!("Your desktop is ready")
                },
                if simulation {
                    tr!("No system changes were made.")
                } else {
                    tr!(
                        "Open a terminal with Super + Enter. Run tess-setup to revisit these choices."
                    )
                },
                column().gap(14.).children(self.console()).child(
                    if self.choices.picture.is_empty() {
                        let index = ThemePreset::ALL
                            .iter()
                            .position(|&p| slug(p) == self.choices.wallpaper)
                            .expect("wallpaper");
                        image(&self.images[index]).size(480., 270.).rounded(12.)
                    } else {
                        muted(&self.choices.picture)
                    },
                ),
            )
        } else {
            let body = match page {
                0 => self.appearance(),
                1 => self.wallpaper(),
                2 => self.windows(cx),
                3 => self.bars(),
                4 => self.browser(),
                5 => self.apps(),
                6 => self.plugins(),
                7 => self.bash(),
                _ => self.review(),
            };
            (titles[page].clone(), detail[page].clone(), body)
        };
        let body = column()
            .width(682.)
            .gap(14.)
            .padding(2.)
            .child(heading(&title, 1))
            .child(muted(&subtitle))
            .child(content);
        let mut footer = row().id("footer").gap(12.).align_center().shrink(0.);
        if self.done {
            let close = btn_primary(&tr!("Close"));
            if close.clicked() {
                cx.close();
            }
            footer = footer.child(spacer()).child(close);
        } else if installing {
            if !busy {
                let back = btn_outline(&tr!("Back to review")).id("footer-back");
                if back.clicked() {
                    self.install = None;
                    self.error.clear();
                }
                footer = footer.child(back);
            }
        } else {
            if page > 0 {
                let back = btn_outline(&tr!("Back")).disabled(busy);
                if back.clicked() {
                    self.go(page - 1);
                }
                footer = footer.child(back);
            }
            let last = page + 1 == PAGES.len();
            footer = footer.child(spacer());
            if let Some(problem) = self.problem() {
                footer = footer.child(muted(&problem));
            } else if busy {
                footer = footer.child(muted(&self.status));
            }
            let next = btn_primary(&if !last {
                tr!("Continue")
            } else {
                tr!("Review and apply")
            })
            .disabled(busy || self.problem().is_some());
            if next.clicked() {
                if last {
                    self.prepare();
                } else {
                    self.go(page + 1);
                }
            }
            footer = footer.child(next);
        }
        let line = || div().height(1.).shrink(0.).background(theme.palette.line);
        let mut panel = card()
            .id("panel")
            .full_width()
            .max_width(1000.)
            .height(692.)
            .gap(14.)
            .child(card_header(&tr!("TessOS • Desktop setup"), "").shrink(0.))
            .child(line())
            .child(
                row()
                    .grow(1.)
                    .gap(26.)
                    .child(rail)
                    .child(div().width(1.).background(theme.palette.line))
                    .child(
                        scroll_y(ElementId::new(PAGES[page]).child(700))
                            .grow(1.)
                            .child(body),
                    ),
            );
        if !self.error.is_empty() {
            panel = panel.child(callout(&tr!("Setup"), &self.error, Tone::Danger));
        }
        let panel = panel.child(line()).child(footer);
        let mut root = column().full_size().background(theme.palette.canvas);
        if let Some(backdrop) = theme_backdrop(&theme) {
            root = root.child(backdrop);
        }
        root.child(
            column()
                .full_size()
                .padding(16.)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(panel),
        )
    }
}

impl View for Wizard {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let viewport = cx.viewport();
        let fit = (viewport.width / 1032.).min(viewport.height / 724.) * cx.zoom();
        if (cx.zoom() - fit.clamp(0.5, 1.)).abs() > 0.001 {
            cx.set_zoom(fit.min(1.));
        }
        self.name.placeholder = tr!("My theme");
        self.bash_search.placeholder = tr!("Search Bash themes");
        self.manual.placeholder = tr!("Arch or AUR package name");
        self.password.placeholder = tr!("Account password");
        self.poll(cx);
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        let before = self.choices.clone();
        let done = self.done;
        let confirming = self.preview.is_some();
        let busy = self.job.is_some();
        let root = ornate(|| self.draw(cx));
        if self.choices != before
            || self.done != done
            || busy != self.job.is_some()
            || confirming != self.preview.is_some()
        {
            if self.choices.page == before.page
                && self.choices != before
                && self.problem().is_none()
                && self.job.is_none()
            {
                self.save();
            }
            cx.request_redraw();
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size, Theme, Ui};

    fn frame(ui: &mut Ui, wizard: &mut Wizard) {
        ui.frame(wizard, Size::new(1120., 780.), 1., 1. / 60.);
    }

    fn click(ui: &mut Ui, wizard: &mut Wizard, key: &str) {
        for _ in 0..3 {
            frame(ui, wizard);
        }
        let r = ui
            .rect_of(ElementId::new(key))
            .or_else(|| ui.rect_of(ElementId::new(key).child(1)))
            .unwrap_or_else(|| panic!("missing {key} on page {}", wizard.choices.page));
        assert!(
            r.x >= 0. && r.x + r.width <= 1120. && r.y + r.height <= 780.,
            "{key} {r:?}"
        );
        let at = Point::new(r.x + r.width / 2., r.y + r.height / 2.);
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        frame(ui, wizard);
        frame(ui, wizard);
    }

    #[test]
    fn password_is_masked_and_outside_the_checkpoint() {
        use g1::llm::SerJson;
        use g1::ui::DrawCommand;
        let typed = |text: &str| {
            let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
            let saved = wizard.choices.serialize_json();
            wizard.confirm("firefox".into());
            let mut ui = Ui::new(Theme::dark());
            for _ in 0..3 {
                frame(&mut ui, &mut wizard);
            }
            ui.push_event(InputEvent::Text(text.into()));
            frame(&mut ui, &mut wizard);
            assert_eq!(wizard.password.text, text);
            assert_eq!(wizard.choices.serialize_json(), saved);
            ui.frame(&mut wizard, Size::new(1120., 780.), 1., 1. / 60.)
                .commands
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::Glyph { glyph, color, .. } if color.a > 0. => Some(*glyph),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(typed("abcdefgh"), typed("12345678"));
    }

    #[test]
    fn titlebar_preview_tracks_the_saved_choice() {
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut wizard, "Windows");
        assert!(ui.rect_of("titlebar-preview").is_some());
        for preset in ThemePreset::ALL {
            click(&mut ui, &mut wizard, &format!("titlebar {}", preset.name()));
            let saved = Appearance::parse(&wizard.choices.theme);
            assert_eq!(saved.titlebar, Titlebar::Preset(preset));
            let bar = ui.rect_of("titlebar-preview").expect("preview");
            let close = ui.rect_of("preview-close").expect("close");
            assert_eq!(
                bar.height,
                saved.titlebar_theme().expect("selected theme").style.height
            );
            assert!(
                bar.width > 400. && bar.y + bar.height <= ui.rect_of("footer").expect("footer").y,
                "{preset:?} {bar:?}"
            );
            assert_eq!(
                close.x < bar.x + bar.width / 2.,
                preset == ThemePreset::Glass,
                "{preset:?} {close:?} {bar:?}"
            );
            assert_eq!(current_theme(), wizard.look.theme());
        }
        for (side, left) in [("Right", false), ("Left", true)] {
            click(&mut ui, &mut wizard, &format!("titlebar buttons {side}"));
            let bar = ui.rect_of("titlebar-preview").expect("preview");
            let close = ui.rect_of("preview-close").expect("close");
            assert_eq!(close.x < bar.x + bar.width / 2., left, "{side}");
            let saved = Appearance::parse(&wizard.choices.theme);
            assert_eq!(saved.buttons.map(ButtonSide::label), Some(side));
        }
        click(&mut ui, &mut wizard, "titlebar buttons As theme");
        click(&mut ui, &mut wizard, "titlebar Off");
        assert!(ui.rect_of("titlebar-preview").is_none());
        click(&mut ui, &mut wizard, "titlebar As theme");
        assert!(ui.rect_of("titlebar-preview").is_some());
        click(&mut ui, &mut wizard, "Scrolling");
        assert!(ui.rect_of("titlebar-preview").is_none());
    }

    #[test]
    fn browse_and_filter_every_bash_preview() {
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut wizard, "Bash");
        let names: std::collections::BTreeSet<_> =
            tess_ui::prompt::themes().map(|(name, _)| name).collect();
        assert_eq!(names.len(), 83);
        assert_eq!(names.len(), tess_ui::prompt::themes().count());
        for page in 0..names.len().div_ceil(PROMPTS_PER_PAGE) {
            if page != 0 {
                click(&mut ui, &mut wizard, "More themes");
            }
            assert_eq!(wizard.bash_page, page);
            for colors in [true, false] {
                wizard.choices.bash_colors = colors;
                frame(&mut ui, &mut wizard);
            }
        }
        click(&mut ui, &mut wizard, "Previous themes");
        wizard.bash_search.set_text("WIZARD");
        click(&mut ui, &mut wizard, "powerline-wizard");
        assert_eq!(wizard.choices.bash, "powerline-wizard");
        click(&mut ui, &mut wizard, "Off");
        assert!(wizard.choices.bash.is_empty());
    }

    #[test]
    fn a_monitor_gets_the_preset_picked_for_it() {
        struct Part<'a>(&'a mut Wizard);
        impl View for Part<'_> {
            fn render(&mut self, _: &mut Cx) -> Element {
                self.0.protection()
            }
        }
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(800., 600.);
        for _ in 0..3 {
            ui.frame(&mut Part(&mut wizard), size, 1., 0.016);
        }
        let key = ElementId::new("oled-HDMI-A-1-balanced");
        let r = ui
            .rect_of(key)
            .or_else(|| ui.rect_of(key.child(1)))
            .expect("the preset");
        ui.push_event(InputEvent::MouseMoved(Point::new(
            r.x + r.width / 2.,
            r.y + r.height / 2.,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        ui.frame(&mut Part(&mut wizard), size, 1., 0.016);
        assert_eq!(wizard.choices.oled, ["HDMI-A-1=balanced"]);
        assert!(wizard.choices.summary().contains("HDMI-A-1: Balanced"));
    }

    #[test]
    fn simulated_walkthrough_with_independent_choices() {
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut wizard, "Dusk");
        assert_eq!(wizard.look.preset, ThemePreset::Dusk);
        wizard.name.set_text("Evening");
        wizard.accent.set_text("#abcd");
        frame(&mut ui, &mut wizard);
        wizard.go(1);
        assert_eq!(wizard.choices.page, 0);
        wizard.accent.set_text("#456789");
        frame(&mut ui, &mut wizard);
        click(&mut ui, &mut wizard, "Wallpaper");
        assert_eq!(wizard.choices.page, 1);
        wizard.picture.set_text("/home/alex/Pictures/demo.png");
        frame(&mut ui, &mut wizard);
        assert!(wizard.problem().is_none());
        click(&mut ui, &mut wizard, "wall-office");
        assert!(wizard.choices.picture.is_empty());
        assert_eq!(wizard.choices.wallpaper, "office");
        click(&mut ui, &mut wizard, "Windows");
        click(&mut ui, &mut wizard, "Scrolling");
        assert!(wizard.choices.desktop().contains("scrolling"));
        click(&mut ui, &mut wizard, "Browser");
        click(&mut ui, &mut wizard, "Firefox");
        click(&mut ui, &mut wizard, "More apps");
        wizard.manual.set_text("krita");
        click(&mut ui, &mut wizard, "Add package");
        assert_eq!(
            wizard.choices.packages(),
            ["firefox", "krita", "tess-firefox"]
        );
        click(&mut ui, &mut wizard, "Plugins");
        click(&mut ui, &mut wizard, "plugin syncthing");
        click(&mut ui, &mut wizard, "plugin dev");
        assert_eq!(
            wizard.choices.packages(),
            [
                "firefox",
                "krita",
                "tess-dev",
                "tess-firefox",
                "tess-syncthing"
            ]
        );
        click(&mut ui, &mut wizard, "plugin dev");
        click(&mut ui, &mut wizard, "Bash");
        click(&mut ui, &mut wizard, "font");
        click(&mut ui, &mut wizard, "Use system theme colors");
        assert_eq!(wizard.choices.prompt(), "font (system colors)");
        assert_eq!(
            wizard.choices.packages(),
            [
                "firefox",
                "krita",
                "oh-my-bash",
                "tess-firefox",
                "tess-syncthing"
            ]
        );
        click(&mut ui, &mut wizard, "Review");
        assert_eq!(wizard.choices.title(), "Evening");
        assert!(wizard.choices.theme.contains("#456789"));
        click(&mut ui, &mut wizard, "Review and apply");
        assert!(wizard.preview.is_some());
        wizard.password.set_text("sample");
        click(&mut ui, &mut wizard, "Cancel");
        assert!(wizard.password.text.is_empty() && wizard.preview.is_none());
        click(&mut ui, &mut wizard, "Review and apply");
        click(&mut ui, &mut wizard, "Finish preview");
        assert!(!wizard.done);
        wizard.password.set_text("wrong");
        click(&mut ui, &mut wizard, "Finish preview");
        assert!(!wizard.error.is_empty() && wizard.password.text.is_empty());
        wizard.password.set_text("sample");
        click(&mut ui, &mut wizard, "Finish preview");
        for _ in 0..1000 {
            if wizard.done {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
            frame(&mut ui, &mut wizard);
        }
        assert!(wizard.done && wizard.home.is_none() && wizard.job.is_none());
        let install = wizard.install.as_ref().expect("install page");
        assert_eq!(install.percent, 100);
        assert!(
            install
                .log
                .iter()
                .any(|line| line.starts_with("installing"))
        );
    }

    #[test]
    fn a_failed_installation_keeps_its_log_until_review() {
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        let mut ui = Ui::new(Theme::dark());
        wizard.install = Some(Install::default());
        wizard.work("Installing…".into(), |events| {
            drop(events.send(Ok(Event::Line("error: no network".into()))));
            Err("Package installation failed.".into())
        });
        for _ in 0..1000 {
            frame(&mut ui, &mut wizard);
            if wizard.job.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!wizard.done && !wizard.error.is_empty());
        click(&mut ui, &mut wizard, "log");
        assert!(wizard.install.as_ref().is_some_and(|i| i.show_log));
        click(&mut ui, &mut wizard, "footer-back");
        assert!(wizard.install.is_none() && wizard.error.is_empty());
    }

    #[test]
    fn all_themes_and_pages_fit_a_vm_display() {
        let mut ui = Ui::new(Theme::dark());
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()));
        assert_eq!(wizard.images.len(), 18);
        for preset in ThemePreset::ALL {
            wizard.look.preset = preset;
            for page in 0..PAGES.len() {
                wizard.go(page);
                for _ in 0..3 {
                    ui.frame(&mut wizard, Size::new(800., 600.), 1., 1. / 60.);
                }
                let panel = ui.rect_of("panel").expect("panel");
                let footer = ui.rect_of("footer").expect("footer");
                assert!(
                    footer.y + footer.height <= panel.y + panel.height,
                    "{preset:?} {page} {footer:?} {panel:?}"
                );
            }
        }
    }
}
