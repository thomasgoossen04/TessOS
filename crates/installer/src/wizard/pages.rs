//! What each page of the wizard looks like.

use g1::ui::{
    Align, Color, Cx, Element, ElementId, Justify, TextField, Visual, column, div, label, row,
    scroll_y, spacer,
};
use g1::uic::{
    LucideIcon, Material, Mode, Seed, ThemePreset, Tone, alert_dialog, app_shell, btn_danger,
    btn_outline, btn_primary, btn_secondary, callout, card, card_header, checkbox, current_theme,
    field, heading, icon_styled, kv_text, muted, progress_bar, search_input, sidebar_item,
    text_field,
};

use super::{AI_CHOICES, AI_ENDPOINT, BACK, BRAND, LOCALES, LOG, Page, STEPS, Wizard};
use crate::config::{Appearance, Gpu, KEYBOARDS};
use crate::machine::Security;

/// Width of a page's content.
const WIDTH: f32 = 560.0;

impl Wizard {
    pub(super) fn draw(&mut self, cx: &mut Cx) -> Element {
        let body = match self.page {
            Page::Welcome => self.welcome(),
            Page::Appearance => self.appearance_page(),
            Page::Keyboard => self.keyboard_page(),
            Page::Region => self.region(),
            Page::Network => self.network_page(),
            Page::Disk => self.disk_page(),
            Page::Account => self.account(),
            Page::Drivers => self.drivers(),
            Page::Ai => self.ai_page(),
            Page::Review => self.review(),
            Page::Installing => self.installing(),
            Page::Done => self.done(cx),
            Page::Failed => self.failed(),
        };
        let mut content = column().gap(16.0).width(WIDTH).child(body);
        if !self.keyboard_error.is_empty() {
            content = content.child(callout("Keyboard", &self.keyboard_error, Tone::Danger));
        }
        let content = row()
            .justify(Justify::Center)
            .padding(32.0)
            .shortcut("Alt+Left", BACK)
            .child(content);
        let bar = self.bar();
        let overlay = self.confirmation();
        app_shell(Some(self.sidebar()), None, content, bar, overlay)
    }

    fn sidebar(&mut self) -> Element {
        let at = self.step().unwrap_or(STEPS.len());
        let done = matches!(self.page, Page::Installing | Page::Done | Page::Failed);
        let theme = current_theme();
        let mut list = column()
            .width(220.0)
            .full_height()
            .padding(14.0)
            .gap(4.0)
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur())
            .child(
                row()
                    .padding_xy(10.0, 12.0)
                    .child(label("Tess").text_size(22.0).medium())
                    .child(
                        label("OS")
                            .text_size(22.0)
                            .medium()
                            .text_color(Color::hex(BRAND)),
                    ),
            );
        for (i, (page, name)) in STEPS.iter().enumerate() {
            let item = sidebar_item(name, name, i == at, "");
            // Only pages already passed can be jumped back to.
            let open = !done && i < at;
            if open && item.clicked() {
                self.enter(*page);
            }
            list = list.child(
                item.disabled(!open)
                    .opacity(if i <= at { 1.0 } else { 0.5 }),
            );
        }
        list = list.child(spacer());
        if self.machine.is_simulated() {
            list = list.child(callout(
                "Simulation",
                "Made-up hardware. Nothing on this computer changes.",
                Tone::Warning,
            ));
        }
        list
    }

    /// Back and Continue, on the pages that have them.
    fn bar(&mut self) -> Option<Element> {
        self.step()?;
        let theme = current_theme();
        let mut bar = row()
            .padding(16.0)
            .gap(10.0)
            .align(Align::Center)
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur());
        if self.page != Page::Welcome {
            let back = btn_outline("Back");
            if back.clicked() {
                self.back();
            }
            bar = bar.child(back);
        }
        bar = bar.child(spacer());
        if let Some(problem) = self.problem() {
            bar = bar.child(muted(problem));
        }
        if self.page == Page::Review {
            let erase = btn_danger("Erase disk and install");
            if erase.clicked() {
                self.confirming = true;
            }
            bar = bar.child(erase);
        } else {
            let next = btn_primary("Continue").disabled(self.problem().is_some());
            if next.clicked() {
                self.next();
            }
            let fade = if self.problem().is_some() { 0.45 } else { 1.0 };
            bar = bar.child(next.opacity(fade));
        }
        Some(bar)
    }

    fn confirmation(&mut self) -> Option<Element> {
        if !self.confirming {
            return None;
        }
        let disk = self.chosen_disk()?;
        let what = format!(
            "Everything on {} ({}, {}) will be erased. This can't be undone.",
            disk.model,
            disk.capacity(),
            disk.path
        );
        let dialog = alert_dialog(
            "erase",
            "Erase this disk?",
            &what,
            "Erase and install",
            true,
            &mut self.confirming,
        );
        if dialog.changed() {
            self.start_install();
        }
        Some(dialog)
    }

    fn welcome(&mut self) -> Element {
        page(
            "Welcome to TessOS",
            "A few questions, then TessOS installs itself. Nothing is written to the disk until \
             you have reviewed your choices.",
        )
    }

    fn appearance_page(&mut self) -> Element {
        let chosen = self.appearance;
        let mut modes = row().gap(8.0);
        for (mode, name) in [(Mode::Light, "Light"), (Mode::Dark, "Dark")] {
            let item = choice(name, name, "", mode == chosen.mode, true).grow(1.0);
            if item.clicked() {
                self.appearance.mode = mode;
            }
            modes = modes.child(item);
        }
        let mut themes = column().gap(8.0);
        for presets in ThemePreset::ALL.chunks(3) {
            let mut line = row().gap(8.0);
            for &preset in presets {
                let item = theme_tile(Appearance { preset, ..chosen }, preset == chosen.preset);
                if item.clicked() {
                    self.appearance.preset = preset;
                }
                line = line.child(item);
            }
            themes = themes.child(line);
        }
        let mut seeds = column().gap(8.0);
        for line in Seed::ALL.chunks(9) {
            let mut swatches = row().gap(8.0);
            for &seed in line {
                let item = swatch(Appearance { seed, ..chosen }, seed == chosen.seed);
                if item.clicked() {
                    self.appearance.seed = seed;
                }
                swatches = swatches.child(item);
            }
            seeds = seeds.child(swatches);
        }
        page(
            "Appearance",
            "The look of your desktop. You can change it at any time.",
        )
        .child(modes)
        .child(heading("Theme", 3))
        .child(themes)
        .child(heading(&format!("Accent color: {}", chosen.seed.name()), 3))
        .child(seeds)
    }

    fn keyboard_page(&mut self) -> Element {
        let mut list = column().gap(6.0);
        for (i, keyboard) in KEYBOARDS.iter().enumerate() {
            let item = choice(keyboard.keymap, keyboard.name, "", i == self.keyboard, true);
            if item.clicked() {
                self.keyboard = i;
            }
            list = list.child(item);
        }
        page("Keyboard", "Which layout is printed on your keys?")
            .child(text_field(&mut self.try_typing))
            .child(list)
    }

    fn region(&mut self) -> Element {
        let mut locales = column().gap(4.0).padding(4.0);
        for (i, (name, locale)) in LOCALES.iter().enumerate() {
            let item = choice(locale, name, locale, i == self.locale, true);
            if item.clicked() {
                self.locale = i;
            }
            locales = locales.child(item);
        }
        let search = search_input("timezone-search", &mut self.timezone_search, "");
        let wanted = self.timezone_search.text.to_lowercase().replace(' ', "_");
        let mut zones = column().gap(4.0).padding(4.0);
        for zone in &self.timezones {
            if !zone.to_lowercase().contains(&wanted) {
                continue;
            }
            let item = choice(zone, zone, "", *zone == self.timezone, true);
            if item.clicked() {
                self.timezone = zone.clone();
            }
            zones = zones.child(item);
        }
        page(
            "Language & region",
            "How dates, numbers and messages look, and your clock.",
        )
        .child(heading("Language and formats", 3))
        .child(scroll_y("locales").height(220.0).child(locales))
        .child(heading(&format!("Time zone: {}", self.timezone), 3))
        .child(search)
        .child(scroll_y("zones").height(220.0).child(zones))
    }

    fn network_page(&mut self) -> Element {
        let mut body = page(
            "Network",
            "TessOS downloads its packages while it installs. A network cable works by itself.",
        );
        if self.online {
            body = body.child(callout(
                "Connected",
                "This computer is online.",
                Tone::Success,
            ));
        }
        if !self.network_error.is_empty() {
            body = body.child(callout("Network", &self.network_error, Tone::Danger));
        }
        let busy = self.network_job.is_some();
        let mut list = column().gap(6.0);
        let mut chosen = None;
        for network in &self.networks {
            let detail = match network.security {
                Security::Open => "Open network",
                Security::Psk => "Password protected",
                Security::Other => "Needs an account, which the setup can't enter",
            };
            let detail = format!("{detail} · signal {}/4", network.strength);
            let selected = self.network.as_deref() == Some(&network.name);
            let usable = network.security != Security::Other;
            let item = choice(&network.name, &network.name, &detail, selected, usable);
            if item.clicked() {
                chosen = Some(network.name.clone());
            }
            if selected {
                chosen.get_or_insert_with(|| network.name.clone());
            }
            list = list.child(item);
        }
        if chosen != self.network {
            self.network = chosen;
            self.network_password.set_text("");
            self.network_error.clear();
        }
        body = body.child(list);
        let security = self
            .networks
            .iter()
            .find(|n| Some(&n.name) == self.network.as_ref())
            .map(|n| n.security);
        if let Some(security) = security {
            let mut submit = false;
            if security == Security::Psk {
                let input = secret(&mut self.network_password, self.show_secrets);
                submit = input.submitted();
                body = body
                    .child(input)
                    .child(checkbox("Show passwords", &mut self.show_secrets));
            }
            let connect = btn_secondary("Connect").disabled(busy);
            if connect.clicked() || submit {
                self.join();
            }
            body = body.child(row().child(connect));
        }
        if busy {
            body = body.child(muted(if self.joining {
                "Connecting…"
            } else {
                "Looking for Wi-Fi networks…"
            }));
        } else {
            if self.scanned && self.networks.is_empty() {
                body = body.child(muted("No Wi-Fi networks found."));
            }
            let again = btn_outline("Scan again");
            if again.clicked() {
                self.online = self.machine.online();
                self.scan();
            }
            body = body.child(row().child(again));
        }
        body
    }

    fn disk_page(&mut self) -> Element {
        let mut body = page(
            "Disk & encryption",
            "TessOS takes a whole disk and encrypts it.",
        );
        if !self.disk_error.is_empty() {
            body = body.child(callout("Disks", &self.disk_error, Tone::Danger));
        }
        let mut list = column().gap(6.0);
        for disk in &self.disks {
            let why = if disk.in_use {
                " · in use"
            } else if !disk.usable() {
                " · too small"
            } else {
                ""
            };
            let title = if disk.model.is_empty() {
                &disk.path
            } else {
                &disk.model
            };
            let detail = format!(
                "{} · {} · {}{why}",
                disk.capacity(),
                disk.path,
                disk.transport
            );
            let selected = self.disk.as_deref() == Some(&disk.path);
            let item = choice(&disk.path, title, &detail, selected, disk.usable());
            if item.clicked() {
                self.disk = Some(disk.path.clone());
            }
            list = list.child(item);
        }
        body = body.child(list);
        if self.keyboard != 0 {
            body = body.child(callout(
                "US keyboard layout on this page",
                "The passphrase is asked for when the computer starts, before your layout is \
                 loaded. Type it here as on a US keyboard, and you will type it the same way then.",
                Tone::Accent,
            ));
        }
        let first = secret(&mut self.passphrase, self.show_secrets);
        let again = secret(&mut self.passphrase_again, self.show_secrets);
        let submit = again.submitted();
        body = body
            .child(field("Disk passphrase", &count(&self.passphrase), first))
            .child(field("Again", &count(&self.passphrase_again), again))
            .child(checkbox("Show passwords", &mut self.show_secrets));
        if submit {
            self.next();
        }
        body
    }

    fn account(&mut self) -> Element {
        let user = text_field(&mut self.user);
        let hostname = text_field(&mut self.hostname);
        let first = secret(&mut self.password, self.show_secrets);
        let again = secret(&mut self.password_again, self.show_secrets);
        let submit = again.submitted();
        let body = page(
            "Your account",
            "The one user of this computer, who may use sudo.",
        )
        .child(field("User name", "Lower case, without spaces", user))
        .child(field(
            "Computer name",
            "How it appears on your network",
            hostname,
        ))
        .child(field("Password", &count(&self.password), first))
        .child(field("Again", &count(&self.password_again), again))
        .child(checkbox("Show passwords", &mut self.show_secrets));
        if submit {
            self.next();
        }
        body
    }

    fn drivers(&mut self) -> Element {
        let detected = self.machine.gpus();
        let mut body = page(
            "Graphics",
            "The drivers for your graphics hardware. What was found is already ticked.",
        );
        for (gpu, on) in Gpu::ALL.into_iter().zip(&mut self.gpus) {
            let found = if detected.contains(&gpu) {
                " (found)"
            } else {
                ""
            };
            body = body.child(checkbox(&format!("{}{found}", gpu.name()), on));
        }
        body
    }

    fn ai_page(&mut self) -> Element {
        let mut body = page(
            "AI assistant",
            "TessOS is set up and changed with an AI. Which one should it use? You sign in after \
             installing.",
        );
        for (i, (name, detail)) in AI_CHOICES.iter().enumerate() {
            let item = choice(name, name, detail, i == self.ai, true);
            if item.clicked() {
                self.ai = i;
            }
            body = body.child(item);
        }
        if self.ai == AI_ENDPOINT {
            let input = text_field(&mut self.endpoint);
            let submit = input.submitted();
            body = body.child(field("Server address", "", input));
            if submit {
                self.next();
            }
        }
        body
    }

    fn review(&mut self) -> Element {
        let config = self.config();
        let disk = self.chosen_disk().map_or_else(
            || "none".into(),
            |d| format!("{} · {} · {}", d.model, d.capacity(), d.path),
        );
        let drivers: Vec<&str> = config.gpus.iter().map(|g| g.name()).collect();
        let drivers = if drivers.is_empty() {
            "Mesa only".into()
        } else {
            drivers.join(", ")
        };
        let ai = AI_CHOICES.get(self.ai).map_or("", |(name, _)| name);
        let ai = match self.ai {
            AI_ENDPOINT => format!("{ai}: {}", self.endpoint.text),
            _ => ai.into(),
        };
        let look = self.appearance;
        let look = format!(
            "{}, {}, {} accent",
            look.preset.name(),
            if look.mode == Mode::Dark {
                "dark"
            } else {
                "light"
            },
            look.seed.name().to_lowercase()
        );
        let summary = card()
            .padding(18.0)
            .gap(10.0)
            .child(kv_text("Appearance", &look))
            .child(kv_text("Keyboard", self.keyboard().name))
            .child(kv_text("Language", &config.locale))
            .child(kv_text("Time zone", &config.timezone))
            .child(kv_text("Disk", &disk))
            .child(kv_text("Encryption", "LUKS, with your passphrase"))
            .child(kv_text("User", &config.user))
            .child(kv_text("Computer name", &config.hostname))
            .child(kv_text("Graphics", &drivers))
            .child(kv_text("AI assistant", &ai));
        page(
            "Review",
            "Check your choices. Go back to change any of them.",
        )
        .child(summary)
        .child(callout(
            "The disk will be erased",
            &format!("All files on {disk} are lost."),
            Tone::Danger,
        ))
    }

    fn installing(&mut self) -> Element {
        page(
            "Installing TessOS",
            "This takes a while. Keep the computer on and connected.",
        )
        .child(label(format!("{}… {}%", self.install.stage, self.install.percent)).medium())
        .child(progress_bar(
            f32::from(self.install.percent) / 100.0,
            Tone::Accent,
        ))
        .child(self.log(12))
    }

    /// The newest `lines` of the installation log.
    fn log(&self, lines: usize) -> Element {
        let skip = self.install.log.len().saturating_sub(lines);
        card().padding(12.0).gap(2.0).clip().children(
            self.install
                .log
                .iter()
                .skip(skip)
                .map(|line| muted(line).truncate()),
        )
    }

    fn done(&mut self, cx: &mut Cx) -> Element {
        let restart = btn_primary("Restart now");
        if restart.clicked() {
            match self.machine.restart() {
                Ok(()) if self.machine.is_simulated() => cx.close(),
                Ok(()) => {}
                Err(e) => self.install.error = e,
            }
        }
        let mut body = page(
            "TessOS is installed",
            "Remove the install medium and restart. The computer asks for your disk passphrase, \
             then for your user name and password, and starts your desktop.",
        )
        .child(icon_styled(
            LucideIcon::CircleCheck,
            48.0,
            Color::hex(BRAND),
            2.0,
        ))
        .child(row().child(restart));
        if !self.install.error.is_empty() {
            body = body.child(callout("Restart", &self.install.error, Tone::Danger));
        }
        body
    }

    fn failed(&mut self) -> Element {
        let back = btn_primary("Back to review");
        if back.clicked() {
            self.back();
        }
        page(
            "The installation failed",
            "The log shows what happened. You can change your choices and try again.",
        )
        .child(callout("Error", &self.install.error, Tone::Danger))
        .child(self.log(LOG))
        .child(row().child(back))
    }
}

/// A page's title and what it asks, with room for its controls below.
fn page(title: &str, about: &str) -> Element {
    card()
        .gap(16.0)
        .child(card_header(title, ""))
        .child(muted(about).text_size(14.0).line_height(1.5))
}

/// One entry of a list to choose from.
fn choice(key: &str, title: &str, detail: &str, selected: bool, enabled: bool) -> Element {
    let theme = current_theme();
    let p = &theme.palette;
    let border = if selected { p.accent } else { p.line };
    let mut text = column().gap(2.0).grow(1.0).child(label(title).medium());
    if !detail.is_empty() {
        text = text.child(muted(detail));
    }
    let mut item = row()
        .id(ElementId::new(key))
        .padding_xy(14.0, 10.0)
        .gap(10.0)
        .align(Align::Center)
        .rounded(theme.style.radius)
        .border(if selected { 2.0 } else { 1.0 }, border)
        .background(theme.surface_fill())
        .focus_visual(Visual::default().with_border(p.accent))
        .child(text);
    if selected {
        item = item.child(icon_styled(LucideIcon::Check, 16.0, p.accent, 2.4));
    }
    if theme.style.material == Material::Pixel {
        item = item.stepped(3.0);
    }
    if enabled {
        item.focusable().hover(Visual::background(p.field))
    } else {
        item.opacity(0.45).disabled(true)
    }
}

/// A theme to choose, drawn in its own colors.
fn theme_tile(look: Appearance, selected: bool) -> Element {
    let theme = look.theme();
    let colors = theme.colors();
    let accent = current_theme().palette.accent;
    let dot = |color| div().size(16.0, 16.0).rounded(8.0).background(color);
    let name = look.preset.name();
    let item = column()
        .id(ElementId::new(name))
        .grow(1.0)
        .width(0.0)
        .padding(10.0)
        .gap(8.0)
        .rounded(theme.style.radius.min(16.0))
        .background(colors.canvas)
        .focusable()
        .focus_visual(Visual::default().with_border(accent))
        .child(label(name).medium().text_color(colors.text))
        .child(
            row()
                .gap(6.0)
                .child(dot(colors.surface))
                .child(dot(colors.accent))
                .child(dot(colors.muted)),
        );
    if selected {
        item.border(3.0, accent)
    } else {
        item.border(1.0, colors.border)
    }
}

/// An accent color to choose.
fn swatch(look: Appearance, selected: bool) -> Element {
    let text = current_theme().palette.text;
    let item = div()
        .id(ElementId::new(look.seed.name()))
        .size(32.0, 32.0)
        .rounded(16.0)
        .background(look.theme().colors().accent)
        .focusable()
        .focus_visual(Visual::default().with_border(text));
    if selected {
        item.border(3.0, text)
    } else {
        item.border(1.0, Color::TRANSPARENT)
    }
}

/// A text field whose text is invisible unless `shown`.
fn secret(value: &mut TextField, shown: bool) -> Element {
    let input = text_field(value);
    if shown {
        input
    } else {
        input.text_color(Color::TRANSPARENT)
    }
}

/// How much has been typed, for a field that does not show it.
fn count(value: &TextField) -> String {
    match value.text.chars().count() {
        0 => String::new(),
        1 => "1 character".into(),
        n => format!("{n} characters"),
    }
}
