//! A themed walkthrough. Without a Home, all choices and replies stay in memory.

use crate::{
    bash, chat,
    choices::{BROWSERS, Choices, LAYOUTS, PAGES, Turn, package, slug},
    model::Download,
    system::{Home, PACKAGES_FROM, PACKAGES_TO},
};
use g1::ui::{
    Align, Cx, Element, ElementId, Image, Justify, TextField, View, Visual, column, div, image,
    label, row, scroll_y, spacer,
};
use g1::uic::{
    Mode, Seed, ThemePreset, Tone, accordion, apply_theme, badge, btn_outline, btn_primary,
    callout, card, card_header, checkbox, current_theme, field, heading, kv_text, muted, ornate,
    progress_bar, sidebar_item, text_field, theme_backdrop,
};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use tess_ui::{Appearance, Packages, Secret, Titlebar, custom_seed};

const PREVIEWS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/previews.rs"));

enum Event {
    Reply(Turn),
    Preview(String),
    Progress(&'static str, u8),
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
    message: TextField,
    manual: TextField,
    bash_search: TextField,
    bash_page: usize,
    images: Vec<Image>,
    job: Option<Receiver<Result<Event, String>>>,
    status: &'static str,
    error: String,
    done: bool,
    preview: Option<String>,
    password: Secret,
    focus_password: bool,
    install: Option<Install>,
    /// The download of the local model, and whether its step is the one shown.
    model: Option<Download>,
    at_model: bool,
}

impl Wizard {
    pub(crate) fn new(home: Option<Home>, choices: Choices) -> Self {
        let look = Appearance::parse(&choices.theme);
        let accent = match look.seed {
            Seed::Custom(color) => color.to_hex(),
            _ => String::new(),
        };
        Self {
            home,
            look,
            picture: TextField::new(&choices.picture)
                .with_placeholder("/home/alex/Pictures/mountains.jpg"),
            name: TextField::new(&choices.name).with_placeholder("My theme"),
            accent: TextField::new(accent).with_placeholder("#6c65ed"),
            bash_search: TextField::default().with_placeholder("Search Bash themes"),
            bash_page: bash::themes()
                .position(|(name, _)| name == choices.bash)
                .unwrap_or_default()
                / PROMPTS_PER_PAGE,
            choices,
            message: TextField::default().with_placeholder("I edit photos and make music…"),
            manual: TextField::default().with_placeholder("Arch package name"),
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
            status: "",
            error: String::new(),
            done: false,
            preview: None,
            password: Secret::new("Account password"),
            focus_password: false,
            install: None,
            model: None,
            at_model: false,
        }
    }

    /// Adds the download of the local model as the first step, shown first until it is done.
    pub(crate) fn with_model(mut self, model: Option<Download>) -> Self {
        self.at_model = model.as_ref().is_some_and(|m| !m.status.ready);
        self.model = model;
        self
    }

    fn problem(&self) -> Option<&'static str> {
        if !self.accent.text.is_empty() && custom_seed(&self.accent.text).is_none() {
            return Some("Use a six-digit accent such as #6c65ed.");
        }
        if !self.choices.picture_valid() {
            return Some("Enter an absolute PNG or JPEG path, or select a wallpaper.");
        }
        if self.choices.check().is_err() {
            return Some("Use letters, numbers, spaces, - or _ in a short theme name.");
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
        status: &'static str,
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

    fn send(&mut self) {
        let question = self.message.text.trim().to_owned();
        if self.job.is_some() || question.is_empty() {
            return;
        }
        self.error.clear();
        if self.home.is_some() {
            let history = self.choices.turns.clone();
            self.work("Waiting for Strata…", move |_| {
                chat::ask(&history, question).map(Event::Reply)
            });
        } else {
            self.reply(chat::simulate(question));
        }
    }

    fn reply(&mut self, turn: Turn) {
        self.message.set_text("");
        self.choices.turns.push(turn);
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
            self.work("Checking packages…", move |_| {
                home.preview(&choices).map(Event::Preview)
            });
        } else {
            self.confirm(self.choices.packages().join(", "));
        }
    }

    fn cancel(&mut self) {
        self.preview = None;
        self.password.set("");
        self.error.clear();
        self.focus_password = false;
    }

    fn finish(&mut self) {
        if self.job.is_some() || self.password.value().is_empty() {
            return;
        }
        let Some(preview) = self.preview.take() else {
            return;
        };
        let password = self.password.value().to_owned();
        self.password.set("");
        if let Some(home) = self.home.clone() {
            let choices = self.choices.clone();
            self.install = Some(Install::default());
            self.work("Checking your choices…", move |events| {
                home.apply(
                    &choices,
                    &preview,
                    password,
                    |stage, percent| drop(events.send(Ok(Event::Progress(stage, percent)))),
                    &|line| drop(events.send(Ok(Event::Line(line)))),
                )?;
                home.wallpaper(&choices)?;
                Ok(Event::Applied)
            });
        } else if password == "wrong" {
            self.confirm(preview);
            self.error = "Simulated authentication failed. Try another sample password.".into();
        } else {
            self.install = Some(Install::default());
            self.work("Checking your choices…", |events| {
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
                Err(TryRecvError::Disconnected) => Err("The background task stopped.".into()),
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
                Ok(Event::Reply(turn)) => {
                    self.reply(turn);
                    self.save();
                }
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
        for (mode, title) in [(Mode::Light, "Light"), (Mode::Dark, "Dark")] {
            let button = pick(title, mode == self.look.mode, label(title)).grow(1.0);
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
        let mut swatches = row().gap(9.0);
        for seed in Seed::ALL {
            let fill = Appearance { seed, ..self.look }.theme().colors().accent;
            let button = div()
                .id(ElementId::new(seed.name()))
                .size(28.0, 28.0)
                .rounded(14.0)
                .background(fill)
                .focusable()
                .border(
                    if self.look.seed == seed { 3.0 } else { 0.0 },
                    current_theme().palette.text,
                )
                .focus_visual(Visual::default().with_border(current_theme().palette.text));
            if button.clicked() {
                self.look.seed = seed;
                self.accent.set_text("");
            }
            swatches = swatches.child(button);
        }
        let custom = row()
            .gap(18.0)
            .child(field("Theme name", "Optional", text_field(&mut self.name)).grow(1.0))
            .child(field("Custom accent", "Hex color", text_field(&mut self.accent)).grow(1.0));
        if let Some(seed) = custom_seed(&self.accent.text) {
            self.look.seed = seed;
        } else if self.accent.text.is_empty() && matches!(self.look.seed, Seed::Custom(_)) {
            self.look.seed = Seed::Original;
        }
        self.choices.name = self.name.text.clone();
        self.choices.theme = self.look.file();
        body.child(heading(&format!("Accent · {}", self.look.seed.name()), 3))
            .child(swatches)
            .child(custom)
    }

    fn wallpaper(&mut self) -> Element {
        let custom = text_field(&mut self.picture);
        self.choices.picture = self.picture.text.clone();
        let mut body = column().gap(10.0).child(field(
            "Your own picture",
            "Optional PNG or JPEG path",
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
                "Move and resize overlapping windows freely.",
                "New windows divide the space automatically.",
                "Move across a horizontal strip of windows.",
            ][i];
            let item = pick(
                name,
                self.choices.layout == i,
                column()
                    .gap(10.0)
                    .child(diagram)
                    .child(heading(name, 3))
                    .child(muted(detail)),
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
        body.child(callout("Desktop shortcuts", "Super + Enter opens a terminal. Super + Q closes a window. Super + arrows change focus. Hold Super and drag with the left or right mouse button to move or resize.", Tone::Accent))
    }

    /// Which theme floating windows take their title bars from, or none.
    fn titlebars(&mut self, cx: &mut Cx) -> Element {
        let choices: Vec<(&str, Titlebar)> =
            [("As theme", Titlebar::Theme), ("Off", Titlebar::Off)]
                .into_iter()
                .chain(ThemePreset::ALL.map(|preset| (preset.name(), Titlebar::Preset(preset))))
                .collect();
        let mut body = column().gap(6.0).child(heading("Title bars", 3));
        for group in choices.chunks(7) {
            let mut line = row().gap(6.0);
            for &(name, titlebar) in group {
                let item = pick(
                    &format!("titlebar {name}"),
                    self.look.titlebar == titlebar,
                    label(name).text_size(12.0),
                )
                .width(92.0)
                .padding(6.0);
                if item.clicked() {
                    self.look.titlebar = titlebar;
                }
                line = line.child(item);
            }
            body = body.child(line);
        }
        self.choices.theme = self.look.file();
        let desktop = self.look.theme();
        let mut window = column().border(1., desktop.palette.accent);
        if let Some(bar) = self.look.titlebar_preview(cx, "Terminal") {
            window = window.child(bar);
        }
        body.child(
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
        )
    }

    fn browser(&mut self) -> Element {
        let mut list = column().gap(10.0);
        for (i, (name, _, _)) in BROWSERS.iter().enumerate() {
            let detail = [
                "Leave browser settings alone.",
                "Mozilla’s browser with tracking protection.",
                "Open-source browser based on the Chromium engine.",
                "A Qt browser from KDE.",
            ][i];
            let item = pick(
                name,
                self.choices.browser == i,
                column()
                    .gap(4.0)
                    .child(heading(name, 3))
                    .child(muted(detail)),
            );
            if item.clicked() {
                self.choices.browser = i;
            }
            list = list.child(item);
        }
        list
    }

    fn apps(&mut self) -> Element {
        let input = text_field(&mut self.message).grow(1.0);
        let send =
            btn_primary("Ask").disabled(self.job.is_some() || self.message.text.trim().is_empty());
        if input.submitted() || send.clicked() {
            self.send();
        }
        let manual = text_field(&mut self.manual).grow(1.0);
        let add = btn_outline("Add package");
        if add.clicked() || manual.submitted() {
            let name = self.manual.text.trim();
            if package(name) {
                if !self.choices.apps.iter().any(|p| p == name) {
                    self.choices.apps.push(name.into());
                }
                self.manual.set_text("");
                self.error.clear();
            } else {
                self.error = "Enter one package name, for example vlc.".into();
            }
        }
        let mut body = column().gap(12.0);
        if let Some(model) = self.model.as_ref().filter(|m| !m.status.ready) {
            body = body.child(callout(
                "Your model is still downloading",
                &format!("{}. It answers once it is ready.", model.summary()),
                Tone::Accent,
            ));
        }
        body = body
            .child(row().gap(10.0).child(input).child(send))
            .child(row().gap(10.0).child(manual).child(add));
        let mut options = self.choices.apps.clone();
        for turn in self.choices.turns.iter().rev() {
            for name in &turn.packages {
                if !options.contains(name) {
                    options.push(name.clone());
                }
            }
        }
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
        for turn in self.choices.turns.iter().rev() {
            body = body
                .child(label(&turn.question).medium())
                .child(muted(&turn.answer));
        }
        body
    }

    fn bash(&mut self) -> Element {
        let off = btn_outline("Off").disabled(self.choices.bash.is_empty());
        if off.clicked() {
            self.choices.bash.clear();
        }
        let settings = row()
            .gap(12.)
            .align_center()
            .child(off)
            .child(label(if self.choices.bash.is_empty() {
                "Choose a theme"
            } else {
                &self.choices.bash
            }))
            .child(spacer())
            .child(checkbox(
                "Use system theme colors",
                &mut self.choices.bash_colors,
            ));
        let input = text_field(&mut self.bash_search).grow(1.);
        if input.changed() {
            self.bash_page = 0;
        }
        let search = self.bash_search.text.trim().to_ascii_lowercase();
        let matches: Vec<_> = bash::themes()
            .filter(|(name, _)| name.contains(&search))
            .collect();
        let pages = matches.len().div_ceil(PROMPTS_PER_PAGE);
        self.bash_page = self.bash_page.min(pages.saturating_sub(1));
        let back = btn_outline("Previous themes").disabled(self.bash_page == 0);
        let more = btn_outline("More themes").disabled(self.bash_page + 1 >= pages);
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
            return list.child(muted("No matching themes. Try a shorter name."));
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
            .child(kv_text("Theme", &self.choices.title()))
            .child(kv_text("Base", self.look.preset.name()))
            .child(kv_text(
                "Mode",
                if self.look.mode == Mode::Dark {
                    "Dark"
                } else {
                    "Light"
                },
            ))
            .child(kv_text(
                "Accent",
                &self.look.theme().colors().accent.to_hex(),
            ))
            .child(kv_text("Windows", LAYOUTS[self.choices.layout]))
            .child(kv_text("Browser", BROWSERS[self.choices.browser].0))
            .child(kv_text("Oh My Bash", &self.choices.prompt()));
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
                .child(heading("Your picture", 3))
                .child(muted(&self.choices.picture))
        };
        let explain = if self.home.is_none() {
            "Use a made-up password on the next screen. No files or packages will change."
        } else {
            "Your account password authorizes a root snapshot, package installation and desktop setup. The snapshot excludes your home folder."
        };
        column()
            .gap(14.0)
            .child(row().gap(18.0).child(preview).child(details))
            .child(heading("Packages to install", 3))
            .child(label(if packages.is_empty() {
                "None".into()
            } else {
                packages.join(", ")
            }))
            .child(callout("What happens next", explain, Tone::Accent))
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
        "Installing packages and dependencies…",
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
    send(Event::Progress("Saving desktop settings…", PACKAGES_TO));
    pause();
}

const PROMPTS_PER_PAGE: usize = 4;

fn prompt_sample(name: &str, sample: &str, system: bool) -> Element {
    let theme = current_theme();
    let palette = system.then(|| theme.colors());
    let palette = palette.as_ref();
    let background = palette.map_or(g1::ui::Color::hex(0x161923), |c| c.canvas);
    let text = palette.map_or(bash::color(7, None), |c| c.text);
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
                bash::color(index, palette)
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
            lines = lines.child(muted("Nothing has been printed."));
        }
        let lines = scroll_y("console").height(250.).child(lines);
        Some(accordion(
            "log",
            "Console output",
            &mut install.show_log,
            lines,
        ))
    }

    fn installing(&mut self) -> (&'static str, &'static str, Element) {
        let Some(install) = &self.install else {
            return ("", "", column());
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
                "Setup stopped",
                "Earlier changes may remain. Go back to review to try again.",
                body,
            )
        } else {
            (
                "Setting up your desktop",
                "Keep this window open until setup is finished.",
                body,
            )
        }
    }

    fn confirmation(&mut self, cx: &mut Cx) -> Element {
        let simulation = self.home.is_none();
        if self.focus_password {
            cx.focus(self.password.field().id());
            self.focus_password = false;
        }
        let input = self.password.input(false);
        let submitted = input.submitted();
        let packages = self.preview.as_deref().unwrap_or_default();
        let explanation = if simulation {
            "Use a made-up password. Enter wrong to simulate a failed attempt. No system changes will be made."
        } else {
            "Authorize a root snapshot and apply your desktop settings. Pacman will install the listed packages and dependencies using its default answers."
        };
        let cancel = btn_outline("Cancel");
        let apply = btn_primary(if simulation {
            "Finish preview"
        } else {
            "Authenticate and apply"
        })
        .disabled(self.password.value().is_empty());
        let mut panel = card()
            .id("confirmation")
            .full_width()
            .max_width(640.)
            .height(530.)
            .gap(14.)
            .child(
                card_header(
                    if simulation {
                        "Preview authentication"
                    } else {
                        "Confirm desktop setup"
                    },
                    "",
                )
                .shrink(0.),
            )
            .child(muted(explanation))
            .child(heading("Packages to install", 3))
            .child(
                scroll_y("transaction")
                    .grow(1.)
                    .child(label(if packages.is_empty() {
                        "No packages need installing."
                    } else {
                        packages
                    })),
            )
            .child(field(
                if simulation {
                    "Sample password"
                } else {
                    "Account password"
                },
                "",
                input,
            ));
        if !self.error.is_empty() {
            panel = panel.child(callout("Setup", &self.error, Tone::Danger));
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
        let at_model = self.at_model && !locked;
        let first = usize::from(self.model.is_some());
        if self.model.is_some() {
            let item = sidebar_item("Your model", "Your model", at_model, "1").disabled(locked);
            if item.clicked() {
                self.at_model = true;
            }
            rail = rail.child(item);
        }
        for (i, title) in PAGES.iter().enumerate() {
            let number = (i + 1 + first).to_string();
            let item = sidebar_item(title, title, !at_model && i == page, &number).disabled(locked);
            if item.clicked() {
                self.at_model = false;
                self.go(i);
            }
            rail = rail.child(item);
        }
        rail = rail.child(spacer()).child(badge(
            if simulation {
                "Simulation"
            } else {
                "First login"
            },
            Tone::Accent,
        ));
        let titles = [
            "Make TessOS yours",
            "Choose a background",
            "How should windows open?",
            "Pick your default browser",
            "What do you use your computer for?",
            "Choose a Bash prompt",
            "Review your desktop",
        ];
        let detail = [
            "Start with a preset. Give it a name and a custom accent to save your own version.",
            "Choose a wallpaper independently of your theme.",
            "Try a familiar floating desktop or let Hyprland arrange windows for you.",
            "Your selection opens web links and HTML files.",
            if simulation {
                "Try the sample assistant or add a package by name. Check suggestions to include them."
            } else {
                "Your model sees this conversation. Check the apps you want or add a package by name."
            },
            "Select a theme to install Oh My Bash and add a line to ~/.bashrc, or leave it off.",
            "Go back to change any choice before finishing.",
        ];
        let installing = self.install.is_some() && !self.done;
        let (title, subtitle, content) = if installing {
            self.installing()
        } else if self.done {
            (
                if simulation {
                    "Preview complete"
                } else {
                    "Your desktop is ready"
                },
                if simulation {
                    "No system changes were made."
                } else {
                    "Open a terminal with Super + Enter. Run tess-setup to revisit these choices."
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
        } else if let Some(model) = self.model.as_mut().filter(|_| at_model) {
            (
                "Getting your model",
                "The model you chose is downloaded to this computer.",
                model.page(),
            )
        } else {
            let body = match page {
                0 => self.appearance(),
                1 => self.wallpaper(),
                2 => self.windows(cx),
                3 => self.browser(),
                4 => self.apps(),
                5 => self.bash(),
                _ => self.review(),
            };
            (titles[page], detail[page], body)
        };
        let body = column()
            .width(682.)
            .gap(14.)
            .padding(2.)
            .child(heading(title, 1))
            .child(muted(subtitle))
            .child(content);
        let mut footer = row().id("footer").gap(12.).align_center().shrink(0.);
        if self.done {
            let close = btn_primary("Close");
            if close.clicked() {
                cx.close();
            }
            footer = footer.child(spacer()).child(close);
        } else if installing {
            if !busy {
                let back = btn_outline("Back to review").id("footer-back");
                if back.clicked() {
                    self.install = None;
                    self.error.clear();
                }
                footer = footer.child(back);
            }
        } else if at_model {
            let ready = self.model.as_ref().is_some_and(|m| m.status.ready);
            let next = btn_primary(if ready {
                "Continue"
            } else {
                "Continue while it downloads"
            });
            if next.clicked() {
                self.at_model = false;
            }
            footer = footer.child(spacer()).child(next);
        } else {
            if page > 0 {
                let back = btn_outline("Back").disabled(busy);
                if back.clicked() {
                    self.go(page - 1);
                }
                footer = footer.child(back);
            }
            let last = page + 1 == PAGES.len();
            footer = footer.child(spacer());
            if let Some(problem) = self.problem() {
                footer = footer.child(muted(problem));
            } else if busy {
                footer = footer.child(muted(self.status));
            }
            let next = btn_primary(if !last {
                "Continue"
            } else {
                "Review and apply"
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
            .child(card_header("TessOS • Desktop setup", "").shrink(0.))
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
            panel = panel.child(callout("Setup", &self.error, Tone::Danger));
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
        self.poll(cx);
        if let Some(model) = &mut self.model {
            model.poll();
            if !model.status.ready {
                cx.request_redraw_after(Duration::from_millis(500));
            }
        }
        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        let before = self.choices.clone();
        let done = self.done;
        let confirming = self.preview.is_some();
        let at_model = self.at_model;
        let busy = self.job.is_some();
        let root = ornate(|| self.draw(cx));
        if self.choices != before
            || self.done != done
            || busy != self.job.is_some()
            || confirming != self.preview.is_some()
            || at_model != self.at_model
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
            assert_eq!(wizard.password.value(), text);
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
    fn the_model_download_is_a_step_that_can_be_left() {
        let mut wizard = Wizard::new(None, Choices::new(Appearance::default()))
            .with_model(Some(Download::simulated()));
        let mut ui = Ui::new(Theme::dark());
        frame(&mut ui, &mut wizard);
        assert!(wizard.at_model);
        click(&mut ui, &mut wizard, "Wallpaper");
        assert!(!wizard.at_model);
        assert_eq!(wizard.choices.page, 1);
        click(&mut ui, &mut wizard, "Your model");
        assert!(wizard.at_model);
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
        let names: std::collections::BTreeSet<_> = bash::themes().map(|(name, _)| name).collect();
        assert_eq!(names.len(), 83);
        assert_eq!(names.len(), bash::themes().count());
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
        wizard.message.set_text("I edit photos and documents");
        wizard.send();
        assert_eq!(
            wizard.choices.turns[0].packages,
            ["krita", "libreoffice-fresh"]
        );
        assert_eq!(wizard.choices.packages(), ["firefox"]);
        click(&mut ui, &mut wizard, "krita");
        assert_eq!(wizard.choices.packages(), ["firefox", "krita"]);
        click(&mut ui, &mut wizard, "Bash");
        click(&mut ui, &mut wizard, "font");
        click(&mut ui, &mut wizard, "Use system theme colors");
        assert_eq!(wizard.choices.prompt(), "font (system colors)");
        assert_eq!(
            wizard.choices.packages(),
            ["firefox", "krita", "oh-my-bash"]
        );
        click(&mut ui, &mut wizard, "Review");
        assert_eq!(wizard.choices.title(), "Evening");
        assert!(wizard.choices.theme.contains("#456789"));
        click(&mut ui, &mut wizard, "Review and apply");
        assert!(wizard.preview.is_some());
        wizard.password.set("sample");
        click(&mut ui, &mut wizard, "Cancel");
        assert!(wizard.password.value().is_empty() && wizard.preview.is_none());
        click(&mut ui, &mut wizard, "Review and apply");
        click(&mut ui, &mut wizard, "Finish preview");
        assert!(!wizard.done);
        wizard.password.set("wrong");
        click(&mut ui, &mut wizard, "Finish preview");
        assert!(!wizard.error.is_empty() && wizard.password.value().is_empty());
        wizard.password.set("sample");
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
        wizard.work("Installing…", |events| {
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
