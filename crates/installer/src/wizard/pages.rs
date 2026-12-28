//! What each page of the wizard looks like: one panel in the middle of the screen, as in the setup
//! of Windows, with the question on the left, the choices on the right and Back and Next below.

use g1::ui::{
    Align, Color, Cx, Edges, Element, ElementId, Justify, TextField, Visual, column, div, label,
    row, scroll_y, spacer,
};
use g1::uic::{
    Material, Mode, Size, ThemePreset, TitleStyle, Tone, UiIcon, Variant, alert_dialog, badge,
    btn_danger, btn_outline, btn_primary, btn_secondary, callout, card, card_header, checkbox,
    current_theme, field, heading, kv_text, menu_item, muted, popover_menu, progress_bar,
    search_input, select_scrolling, text_field, theme_backdrop, tr, ui_icon_button, ui_icon_styled,
};

use super::{BACK, CLOSE_MENU, LOCALES, LOG, Page, Wizard};
use crate::config::{Channel, Encryption, Gpu, KEYBOARDS, Loader};
use crate::machine::{Security, Windows};
use tess_ui::Appearance;

/// The largest size of the panel; a smaller window shrinks it. Its height is not a maximum on a
/// growing box, which g1 would centre by its size before the maximum.
const PANEL: (f32, f32) = (1000.0, 640.0);
/// Width of the column that names a page.
const INTRO: f32 = 268.0;
/// Room around the choices for the outline of a focused one, which scrolling would cut off.
const FOCUS: f32 = 2.0;
/// The width of one of two columns of choices, and of one of six theme tiles.
const HALF: f32 = 300.0;
const TILE: f32 = 96.0;

impl Wizard {
    pub(super) fn draw(&mut self, cx: &mut Cx) -> Element {
        let theme = current_theme();
        let body = match self.page {
            Page::Appearance => self.appearance_page(),
            Page::Keyboard => self.keyboard_page(),
            Page::Region => self.region(),
            Page::Network => self.network_page(),
            Page::Disk => self.disk_page(),
            Page::Loader => self.loader_page(),
            Page::Encryption => self.encryption_page(),
            Page::Account => self.account(),
            Page::Drivers => self.drivers(),
            Page::Updates => self.updates(),
            Page::Review => self.review(),
            Page::Installing => self.installing(),
            Page::Done => self.done(),
            Page::Failed => self.failed(),
        };
        let mut content = column()
            .id("content")
            .full_width()
            .gap(12.0)
            .padding(FOCUS)
            .child(body);
        if !self.keyboard_error.is_empty() {
            content = content.child(callout(
                &tr!("Keyboard"),
                &self.keyboard_error,
                Tone::Danger,
            ));
        }
        if !self.notice.is_empty() {
            content = content.child(callout(&tr!("Terminal"), &self.notice, Tone::Accent));
        }
        // A scrolled column is as high as its content, so it is told how much room there is.
        let height = cx.rect_of("page").map_or(0.0, |r| r.height);
        if height != self.view_height || height == 0.0 {
            self.view_height = height;
            cx.request_redraw();
        }
        let centred = column()
            .min_height(height)
            .justify(Justify::Center)
            .align(Align::Center)
            .child(content);
        // Built after the page, so that it shows what the page has just changed.
        let footer = self.footer(cx);
        let main = row()
            .grow(1.0)
            .gap(32.0)
            // Its columns keep `FOCUS` free at their edges; their text lines up with the header.
            .margin_edges(Edges::xy(-FOCUS, 0.0))
            .child(self.intro())
            .child(scroll_y("page").grow(1.0).child(centred));
        let line = || div().height(1.0).shrink(0.0).background(theme.palette.line);
        let panel = card()
            .id("panel")
            .full_width()
            .max_width(PANEL.0)
            .height(PANEL.1)
            .gap(12.0)
            .child(card_header(&tr!("TessOS Setup"), "").shrink(0.0))
            .child(self.header(cx).shrink(0.0))
            .child(line())
            .child(main)
            .child(line())
            .child(footer.shrink(0.0));
        let screen = column()
            .full_size()
            .padding(18.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .child(panel);

        let mut root = column()
            .id("root")
            .full_size()
            .background(theme.palette.canvas)
            .shortcut("Alt+Left", BACK);
        if let Some(backdrop) = theme_backdrop(&theme) {
            root = root.child(backdrop);
        }
        root = root.child(screen);
        if self.menu_open {
            root = root.children(self.menu(cx));
        }
        if let Some(dialog) = self.confirmation() {
            root = root.child(dialog);
        }
        root
    }

    /// How far along the setup is.
    fn header(&mut self, cx: &mut Cx) -> Element {
        let theme = current_theme();
        let p = &theme.palette;
        let phase = match self.page {
            Page::Appearance | Page::Keyboard | Page::Region => 0,
            Page::Network => 1,
            Page::Disk
            | Page::Loader
            | Page::Encryption
            | Page::Account
            | Page::Drivers
            | Page::Updates => 2,
            Page::Review | Page::Installing | Page::Done | Page::Failed => 3,
        };
        let mut phases = row().gap(22.0);
        for (i, name) in [
            tr!("Personalize"),
            tr!("Connect"),
            tr!("Set up"),
            tr!("Install"),
        ]
        .into_iter()
        .enumerate()
        {
            let line = if i <= phase { p.accent } else { p.line };
            let text = if i == phase { p.text } else { p.muted };
            phases = phases.child(
                column()
                    .gap(5.0)
                    .child(label(name).text_size(12.0).text_color(text).nowrap())
                    .child(div().height(2.0).background(line)),
            );
        }
        let mut header = row()
            .id("header")
            .align(Align::Center)
            .gap(32.0)
            .child(phases)
            .child(spacer());
        if self.machine.is_simulated() {
            header = header.child(badge(&tr!("Simulation: nothing changes"), Tone::Warning));
        }
        let dots = ui_icon_button("menu", UiIcon::MoreHorizontal, Variant::Ghost, Size::Sm)
            .id("menu-button")
            .focusable();
        if dots.clicked() {
            self.menu_open = !self.menu_open;
            cx.request_redraw();
        }
        header.child(dots)
    }

    /// The menu under the three dots, over a layer that closes it when clicked.
    fn menu(&mut self, cx: &mut Cx) -> [Element; 2] {
        const MENU: f32 = 200.0;
        let outside = div()
            .id("menu-outside")
            .absolute(0.0, 0.0)
            .full_size()
            .interactive()
            .shortcut("Escape", CLOSE_MENU);
        if outside.clicked() {
            self.menu_open = false;
            cx.request_redraw();
        }
        let terminal =
            menu_item("menu-terminal", &tr!("Open terminal"), "", false).id("menu-terminal");
        if terminal.clicked() {
            self.open_terminal();
            cx.request_redraw();
        }
        let dots = cx.rect_of("menu-button").unwrap_or_default();
        let menu = popover_menu(MENU, vec![terminal])
            .absolute(dots.x + dots.width - MENU, dots.y + dots.height + 6.0);
        [outside, menu]
    }

    /// The page's picture, name and question.
    fn intro(&self) -> Element {
        let (symbol, title, about) = match self.page {
            Page::Appearance => (
                UiIcon::Palette,
                tr!("Make it yours"),
                tr!("Pick the look of your desktop. You can change it at any time."),
            ),
            Page::Keyboard => (
                UiIcon::Keyboard,
                tr!("Welcome to TessOS"),
                tr!(
                    "Choose your keyboard layout and try it here. You can review all choices before erasing the disk."
                ),
            ),
            Page::Region => (
                UiIcon::Globe,
                tr!("Language & region"),
                tr!("How dates, numbers and messages look, and your clock."),
            ),
            Page::Network => (
                UiIcon::Wifi,
                tr!("Network"),
                tr!("You can install offline. Connect now to save Wi-Fi settings for first boot."),
            ),
            Page::Disk => (
                UiIcon::HardDrive,
                tr!("Where to install"),
                tr!("TessOS uses the whole disk. Everything on it will be erased."),
            ),
            Page::Loader => (
                UiIcon::AppWindow,
                tr!("Boot loader"),
                tr!(
                    "The program that starts TessOS. Both can start earlier snapshots of the system."
                ),
            ),
            Page::Encryption => (
                UiIcon::HardDrive,
                tr!("Disk encryption"),
                tr!(
                    "Choose how to protect your files. The EFI bootloader stays unencrypted in every mode."
                ),
            ),
            Page::Account => (
                UiIcon::User,
                tr!("Your account"),
                tr!("The one user of this computer, who may use sudo."),
            ),
            Page::Drivers => (
                UiIcon::Monitor,
                tr!("Graphics"),
                tr!("The drivers for your graphics hardware. What was found is already ticked."),
            ),
            Page::Updates => (
                UiIcon::Download,
                tr!("Updates"),
                tr!("Which versions of TessOS this computer gets. Settings can change it later."),
            ),
            Page::Review => (
                UiIcon::ClipboardCheck,
                tr!("Ready to install"),
                tr!("Check your choices. Go back to change any of them."),
            ),
            Page::Installing => (
                UiIcon::Download,
                tr!("Installing TessOS"),
                tr!("Keep the computer on and the installation media plugged in."),
            ),
            Page::Done => (
                UiIcon::CheckCircle,
                tr!("TessOS is installed"),
                tr!("Remove the install medium and restart."),
            ),
            Page::Failed => (
                UiIcon::Warning,
                tr!("The installation failed"),
                tr!("The log shows what happened. You can change your choices and try again."),
            ),
        };
        let accent = current_theme().palette.accent;
        let badge = row()
            .id("page-icon")
            .size(40.0, 40.0)
            .shrink(0.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .rounded(current_theme().style.radius.min(12.0))
            .background(accent.with_alpha(0.14))
            .child(ui_icon_styled(symbol, 20.0, accent));
        column()
            .width(INTRO)
            .shrink(0.0)
            .justify(Justify::Center)
            .padding_xy(FOCUS, 0.0)
            .gap(12.0)
            .child(
                row()
                    .align(Align::Center)
                    .gap(12.0)
                    .child(badge)
                    .child(page_title(&title).id("page-title")),
            )
            .child(
                muted(&about)
                    .id("page-description")
                    .text_size(13.5)
                    .line_height(1.5),
            )
    }

    /// Back on the left; on the right why the page can't be left yet, and what leaves it.
    fn footer(&mut self, cx: &mut Cx) -> Element {
        let mut bar = row().id("footer").gap(12.0).align(Align::Center);
        if !matches!(
            self.page,
            Page::Keyboard | Page::Installing | Page::Done | Page::Failed
        ) {
            let back = btn_outline(&tr!("Back"));
            if back.clicked() {
                self.back();
            }
            bar = bar.child(back);
        }
        bar = bar.child(spacer());
        if let Some(problem) = self.problem() {
            bar = bar.child(muted(&problem));
        }
        match self.page {
            Page::Installing => bar.child(
                btn_primary(&tr!("Installing…"))
                    .disabled(true)
                    .opacity(0.45),
            ),
            Page::Done => {
                let restart = btn_primary(&tr!("Restart now"));
                if restart.clicked() {
                    match self.machine.restart() {
                        Ok(()) if self.machine.is_simulated() => cx.close(),
                        Ok(()) => {}
                        Err(e) => self.install.error = e,
                    }
                }
                bar.child(restart)
            }
            Page::Failed => {
                let back = btn_primary(&tr!("Back to review"));
                if back.clicked() {
                    self.back();
                }
                bar.child(back)
            }
            Page::Review => {
                let erase = btn_danger(&tr!("Erase disk and install"));
                if erase.clicked() {
                    self.confirming = true;
                }
                bar.child(erase)
            }
            _ => {
                let next = btn_primary(&tr!("Next")).disabled(self.problem().is_some());
                if next.clicked() {
                    self.next();
                }
                let fade = if self.problem().is_some() { 0.45 } else { 1.0 };
                bar.child(next.opacity(fade))
            }
        }
    }

    fn confirmation(&mut self) -> Option<Element> {
        if !self.confirming {
            return None;
        }
        let disk = self.chosen_disk()?;
        let capacity = disk.capacity();
        let what = match &disk.windows {
            Windows::StartsHere(_) if !self.erase_windows => tr!(
                "Everything on {model} ({capacity}, {path}) will be erased. Only the partition that Windows starts from stays. This can't be undone.",
                model = disk.model,
                capacity = capacity,
                path = disk.path,
            ),
            Windows::StartsHere(_) => tr!(
                "Everything on {model} ({capacity}, {path}) will be erased. Windows on your other disk will no longer start. This can't be undone.",
                model = disk.model,
                capacity = capacity,
                path = disk.path,
            ),
            Windows::Installed => tr!(
                "Everything on {model} ({capacity}, {path}) will be erased. That includes Windows and its files. This can't be undone.",
                model = disk.model,
                capacity = capacity,
                path = disk.path,
            ),
            Windows::None => tr!(
                "Everything on {model} ({capacity}, {path}) will be erased. This can't be undone.",
                model = disk.model,
                capacity = capacity,
                path = disk.path,
            ),
        };
        let dialog = alert_dialog(
            "erase",
            &tr!("Erase this disk?"),
            &what,
            &tr!("Erase and install"),
            true,
            &mut self.confirming,
        );
        if dialog.changed() {
            self.start_install();
        }
        Some(dialog)
    }

    fn appearance_page(&mut self) -> Element {
        let chosen = self.appearance;
        let mut modes = row().gap(8.0);
        for (mode, key, name) in [
            (Mode::Light, "Light", tr!("Light")),
            (Mode::Dark, "Dark", tr!("Dark")),
        ] {
            let item = choice(key, &name, "", mode == chosen.mode, true).grow(1.0);
            if item.clicked() {
                self.appearance.mode = mode;
            }
            modes = modes.child(item);
        }
        let mut themes = column().gap(8.0);
        for presets in ThemePreset::ALL.chunks(6) {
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
        for line in chosen.accents().chunks(17) {
            let mut swatches = row().gap(6.0);
            for &look in line {
                let item = swatch(look, look == chosen);
                if item.clicked() {
                    self.appearance = look;
                }
                swatches = swatches.child(item);
            }
            seeds = seeds.child(swatches);
        }
        let looks: Vec<Appearance> = chosen.palettes().collect();
        let owned_names: Vec<String> = looks
            .iter()
            .map(|look| look.translated_palette_name())
            .collect();
        let names: Vec<&str> = owned_names.iter().map(String::as_str).collect();
        let mut index = looks.iter().position(|look| *look == chosen).unwrap_or(0);
        let palettes = select_scrolling("palette", &names, &mut index, &mut self.palettes_open, 6)
            .width(200.0);
        if palettes.changed() {
            self.appearance = looks[index];
        }
        let accent = tr!("Accent color: {color}", color = chosen.accent_name());
        page()
            .child(modes)
            .child(heading(&tr!("Theme"), 3))
            .child(themes)
            .child(
                row()
                    .gap(12.0)
                    .align_center()
                    .child(heading(&accent, 3).grow(1.0))
                    .child(label(tr!("Colors")))
                    .child(palettes),
            )
            .child(seeds)
    }

    fn keyboard_page(&mut self) -> Element {
        let mut list = column().gap(3.0);
        for (at, pair) in KEYBOARDS.chunks(2).enumerate() {
            let mut line = row().gap(6.0);
            for (i, keyboard) in (at * 2..).zip(pair) {
                let item = choice(keyboard.keymap, keyboard.name, "", i == self.keyboard, true)
                    .width(HALF)
                    .grow(1.0);
                if item.clicked() && i != self.keyboard {
                    self.reset_passphrase();
                    self.keyboard = i;
                }
                line = line.child(item);
            }
            list = list.child(line);
        }
        page()
            .gap(10.0)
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
        let mut zones = column().gap(4.0).padding(4.0);
        for zone in &self.timezones {
            if !zone.matches(&self.timezone_search.text) {
                continue;
            }
            let item = choice(
                &zone.name,
                &zone.name,
                &zone.country,
                self.timezone.as_ref() == Some(&zone.name),
                true,
            );
            if item.clicked() {
                self.timezone = Some(zone.name.clone());
            }
            zones = zones.child(item);
        }
        let chosen = match &self.timezone {
            Some(timezone) => tr!("Chosen: {timezone}", timezone = timezone),
            None => tr!("Nothing chosen"),
        };
        let language = column()
            .gap(8.0)
            .width(HALF)
            .grow(1.0)
            .child(heading(&tr!("Language and formats"), 3))
            .child(scroll_y("locales").height(360.0).child(locales));
        let time = column()
            .gap(8.0)
            .width(HALF)
            .grow(1.0)
            .child(heading(&tr!("Time zone"), 3))
            .child(search)
            .child(muted(&chosen))
            .child(scroll_y("zones").height(290.0).child(zones));
        page().child(row().gap(16.0).child(language).child(time))
    }

    fn network_page(&mut self) -> Element {
        let mut body = page();
        if self.online {
            body = body.child(callout(
                &tr!("Connected"),
                &tr!("This computer is online."),
                Tone::Success,
            ));
        }
        if !self.network_error.is_empty() {
            body = body.child(callout(&tr!("Network"), &self.network_error, Tone::Danger));
        }
        let busy = self.network_job.is_some();
        let mut list = column().gap(6.0);
        let mut chosen = None;
        for network in &self.networks {
            let security = match network.security {
                Security::Open => tr!("Open network"),
                Security::Psk => tr!("Password protected"),
                Security::Other => tr!("Needs an account, which the setup can't enter"),
            };
            let detail = tr!(
                "{security} · signal {strength}/4",
                security = security,
                strength = network.strength,
            );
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
                let input = secret_field(&mut self.network_password, self.show_secrets);
                submit = input.submitted();
                body = body
                    .child(input)
                    .child(checkbox(&tr!("Show passwords"), &mut self.show_secrets));
            }
            let connect = btn_secondary(&tr!("Connect")).disabled(busy);
            if connect.clicked() || submit {
                self.join();
            }
            body = body.child(row().child(connect));
        }
        if busy {
            let status = if self.joining {
                tr!("Connecting…")
            } else {
                tr!("Looking for Wi-Fi networks…")
            };
            body = body.child(muted(&status));
        } else {
            if self.scanned && self.networks.is_empty() {
                body = body.child(muted(&tr!("No Wi-Fi networks found.")));
            }
            let again = btn_outline(&tr!("Scan again"));
            if again.clicked() {
                self.online = self.machine.online();
                self.scan();
            }
            body = body.child(row().child(again));
        }
        body
    }

    fn disk_page(&mut self) -> Element {
        let mut body = page();
        if !self.disk_error.is_empty() {
            body = body.child(callout(&tr!("Disks"), &self.disk_error, Tone::Danger));
        }
        let mut list = column().gap(6.0);
        let mut chosen = None;
        for disk in &self.disks {
            let title = if disk.model.is_empty() {
                &disk.path
            } else {
                &disk.model
            };
            let capacity = disk.capacity();
            let detail = if disk.in_use {
                tr!(
                    "{capacity} · {path} · {transport} · in use",
                    capacity = capacity,
                    path = disk.path,
                    transport = disk.transport,
                )
            } else if !disk.usable() {
                tr!(
                    "{capacity} · {path} · {transport} · too small",
                    capacity = capacity,
                    path = disk.path,
                    transport = disk.transport,
                )
            } else {
                format!("{capacity} · {} · {}", disk.path, disk.transport)
            };
            let selected = self.disk.as_deref() == Some(&disk.path);
            let item = choice(&disk.path, title, &detail, selected, disk.usable());
            if item.clicked() {
                chosen = Some(disk.path.clone());
            }
            list = list.child(item);
        }
        if let Some(path) = chosen {
            self.set_disk(&path);
        }
        body = body.child(list);
        match self.chosen_disk().map(|disk| disk.windows.clone()) {
            Some(Windows::StartsHere(_)) => body
                .child(callout(
                    &tr!("Windows starts from this disk"),
                    &tr!(
                        "Windows itself is on another disk. TessOS keeps the partition it starts \
                         from and erases the rest of this disk."
                    ),
                    Tone::Warning,
                ))
                .child(checkbox(
                    &tr!("Erase that partition too, so Windows no longer starts"),
                    &mut self.erase_windows,
                )),
            Some(Windows::Installed) => body
                .child(callout(
                    &tr!("Windows is on this disk"),
                    &tr!(
                        "Installing TessOS here erases Windows and its files. Choose another disk \
                         to keep it."
                    ),
                    Tone::Danger,
                ))
                .child(checkbox(
                    &tr!("Erase Windows and its files"),
                    &mut self.erase_windows,
                )),
            _ => body,
        }
    }

    fn loader_page(&mut self) -> Element {
        let mut body = page().gap(8.0);
        for loader in Loader::ALL {
            let detail = match loader {
                Loader::Grub => {
                    tr!("Works with every kind of encryption. Secure Boot has to be off.")
                }
                Loader::Signed => tr!(
                    "Signed boot files, so Secure Boot can be on and the TPM can unlock the disk."
                ),
            };
            let name = loader_name(loader);
            let item = choice(loader.name(), &name, &detail, loader == self.loader, true);
            if item.clicked() {
                self.set_loader(loader);
            }
            body = body.child(item);
        }
        if self.loader == Loader::Grub {
            return body;
        }
        body.child(if self.firmware.setup_mode {
            callout(
                &tr!("Secure Boot will be on"),
                &tr!(
                    "Your firmware takes new keys. The installer adds those of this computer and \
                     Microsoft's, which Windows needs."
                ),
                Tone::Accent,
            )
        } else {
            callout(
                &tr!("One step is left for you"),
                &tr!(
                    "Your firmware holds other Secure Boot keys. To have it take TessOS's, clear \
                     them in the firmware settings (Setup Mode), now or later. Settings, Startup \
                     then finishes the setup."
                ),
                Tone::Warning,
            )
        })
    }

    fn encryption_page(&mut self) -> Element {
        let mut body = page().gap(8.0);
        for (mode, detail) in [
            (
                Encryption::Full,
                tr!("Encrypt files and kernel. Unlock twice, starting in GRUB."),
            ),
            (
                Encryption::Partial,
                tr!("Encrypt files. Keep boot images on EFI for one themed unlock."),
            ),
            (
                Encryption::None,
                tr!("Anyone with the disk can read your files."),
            ),
        ] {
            if mode == Encryption::Full && self.loader == Loader::Signed {
                continue;
            }
            let name = encryption_name(mode);
            let item = choice(mode.name(), &name, &detail, mode == self.encryption, true);
            if item.clicked() {
                self.set_encryption(mode);
            }
            body = body.child(item);
        }
        if !self.encryption.enabled() {
            return body;
        }
        let hint = if self.encryption == Encryption::Full {
            tr!("US layout here and at boot. Repeat the same physical keys at both prompts.")
        } else if self.loader == Loader::Signed {
            tr!(
                "{layout} here and at startup.",
                layout = self.keyboard().name
            )
        } else {
            tr!(
                "{layout} here and at startup. GRUB uses US keys for snapshots.",
                layout = self.keyboard().name
            )
        };
        body = body.child(muted(&hint));
        let first = secret_field(&mut self.passphrase, self.show_secrets);
        let again = secret_field(&mut self.passphrase_again, self.show_secrets);
        let submit = again.submitted();
        body = body
            .child(field(&tr!("Disk passphrase"), "", first))
            .child(field(&tr!("Again"), "", again))
            .child(checkbox(&tr!("Show passwords"), &mut self.show_secrets));
        if self.loader == Loader::Signed && self.firmware.tpm {
            body = body
                .child(checkbox(
                    &tr!("Let this computer's TPM unlock the disk"),
                    &mut self.tpm,
                ))
                .child(muted(&tr!(
                    "It starts once Secure Boot is on. Keep your passphrase: the TPM asks for \
                     it when the firmware changes."
                )));
        }
        if submit {
            self.next();
        }
        body
    }

    fn account(&mut self) -> Element {
        let user = text_field(&mut self.user);
        let hostname = text_field(&mut self.hostname);
        let mut body = page()
            .child(field(
                &tr!("User name"),
                &tr!("Lower case, without spaces"),
                user,
            ))
            .child(field(
                &tr!("Computer name"),
                &tr!("How it appears on your network"),
                hostname,
            ));
        if self.encryption.enabled() {
            body = body.child(checkbox(
                &tr!("Use my disk passphrase and sign me in at startup"),
                &mut self.one_password,
            ));
        }
        if self.one_password && self.config().tpm {
            body = body.child(callout(
                &tr!("Anyone could get in"),
                &tr!(
                    "The TPM unlocks the disk and this signs you in, so turning the computer on is \
                     enough. Set a PIN in Settings, Startup, or leave one of the two off."
                ),
                Tone::Warning,
            ));
        }
        if self.one_password {
            return body.child(muted(&tr!(
                "Use the same characters with your desktop layout when \
                 signing in again and for sudo."
            )));
        }
        let first = secret_field(&mut self.password, self.show_secrets);
        let again = secret_field(&mut self.password_again, self.show_secrets);
        let submit = again.submitted();
        body = body
            .child(field(&tr!("Password"), "", first))
            .child(field(&tr!("Again"), "", again))
            .child(checkbox(&tr!("Show passwords"), &mut self.show_secrets));
        if submit {
            self.next();
        }
        body
    }

    fn drivers(&mut self) -> Element {
        let detected = self.machine.gpus();
        let mut body = page();
        let before = self.gpus;
        for (gpu, on) in Gpu::ALL.into_iter().zip(&mut self.gpus) {
            let name = gpu_name(gpu);
            let label_text = if detected.contains(&gpu) {
                tr!("{name} (found)", name = name)
            } else {
                name
            };
            body = body.child(checkbox(&label_text, on));
        }
        // NVIDIA's driver keeps nouveau out: choosing one drops the other.
        let index = |wanted| Gpu::ALL.iter().position(|gpu| *gpu == wanted);
        if let (Some(a), Some(b)) = (index(Gpu::Nvidia), index(Gpu::Nouveau)) {
            for (chosen, other) in [(a, b), (b, a)] {
                if self.gpus[chosen] && !before[chosen] {
                    self.gpus[other] = false;
                }
            }
        }
        body
    }

    fn updates(&mut self) -> Element {
        let mut body = page().gap(8.0);
        for channel in Channel::ALL {
            let detail = match channel {
                Channel::Release => tr!("Tested versions, published now and then."),
                Channel::Nightly => tr!("The latest changes each night, less tested."),
            };
            let chosen = channel == self.channel;
            let name = channel_name(channel);
            let item = choice(channel.name(), &name, &detail, chosen, true);
            if item.clicked() {
                self.channel = channel;
            }
            body = body.child(item);
        }
        body
    }

    fn review(&mut self) -> Element {
        let config = self.config();
        let disk = self.chosen_disk().map_or_else(
            || tr!("none"),
            |d| format!("{} · {} · {}", d.model, d.capacity(), d.path),
        );
        let drivers: Vec<String> = config.gpus.iter().map(|&g| gpu_name(g)).collect();
        let drivers = if drivers.is_empty() {
            tr!("Mesa only")
        } else {
            drivers.join(", ")
        };
        let look = self.appearance;
        let mode = if look.mode == Mode::Dark {
            tr!("dark")
        } else {
            tr!("light")
        };
        let accent = look.accent_name().to_lowercase();
        let look = match look.scheme {
            Some(scheme) => tr!(
                "{preset}, {mode}, {scheme} colors, {accent} accent",
                preset = look.preset.name(),
                mode = mode,
                scheme = scheme.name,
                accent = accent,
            ),
            None => tr!(
                "{preset}, {mode}, {accent} accent",
                preset = look.preset.name(),
                mode = mode,
                accent = accent,
            ),
        };
        let loader = loader_name(self.loader);
        let encryption = encryption_name(self.encryption);
        let encryption = if config.tpm {
            tr!("{encryption}, unlocked by the TPM", encryption = encryption)
        } else {
            encryption
        };
        let sign_in = if config.autologin {
            tr!("Automatic at startup, with the disk passphrase")
        } else {
            tr!("With your password")
        };
        let channel = channel_name(self.channel);
        let summary = column()
            .gap(8.0)
            .child(kv_text(&tr!("Appearance"), &look))
            .child(kv_text(&tr!("Keyboard"), self.keyboard().name))
            .child(kv_text(&tr!("Language"), &config.locale))
            .child(kv_text(&tr!("Time zone"), &config.timezone))
            .child(kv_text(&tr!("Disk"), &disk))
            .child(kv_text(&tr!("Boot loader"), &loader))
            .child(kv_text(&tr!("Encryption"), &encryption))
            .child(kv_text(&tr!("User"), &config.user))
            .child(kv_text(&tr!("Sign in"), &sign_in))
            .child(kv_text(&tr!("Computer name"), &config.hostname))
            .child(kv_text(&tr!("Graphics"), &drivers))
            .child(kv_text(&tr!("Updates"), &channel));
        let warning = if config.esp.is_some() {
            tr!(
                "All files on {disk} are lost. Windows can still start.",
                disk = disk
            )
        } else {
            tr!("All files on {disk} are lost.", disk = disk)
        };
        page().child(summary).child(callout(
            &tr!("The disk will be erased"),
            &warning,
            Tone::Danger,
        ))
    }

    fn installing(&mut self) -> Element {
        page()
            .child(
                label(tr!(
                    "{stage}… {percent}%",
                    stage = stage_label(self.install.stage),
                    percent = self.install.percent,
                ))
                .medium(),
            )
            .child(progress_bar(
                f32::from(self.install.percent) / 100.0,
                Tone::Accent,
            ))
            .children(self.install.packages.doing().map(|doing| muted(&doing)))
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

    fn done(&mut self) -> Element {
        let login = if self.one_password {
            tr!("TessOS will sign you in automatically.")
        } else {
            tr!("Sign in with your account password.")
        };
        let message = match self.encryption {
            Encryption::Full => format!(
                "{} {login}",
                tr!("Enter your disk passphrase twice using the US layout.")
            ),
            Encryption::Partial => format!(
                "{} {login}",
                tr!("Enter your disk passphrase using your chosen keyboard layout.")
            ),
            Encryption::None => login,
        };
        let mut body = page().child(label(message).line_height(1.5));
        if self.loader == Loader::Signed && !self.firmware.setup_mode {
            body = body.child(callout(
                &tr!("Secure Boot"),
                &tr!(
                    "Leave it off until the firmware takes TessOS's keys. Settings, Startup says how."
                ),
                Tone::Warning,
            ));
        }
        if !self.install.error.is_empty() {
            body = body.child(callout(&tr!("Restart"), &self.install.error, Tone::Danger));
        }
        body
    }

    fn failed(&mut self) -> Element {
        page()
            .child(callout(&tr!("Error"), &self.install.error, Tone::Danger))
            .child(self.log(LOG))
    }
}

fn stage_label(stage: &str) -> String {
    match stage {
        "Preparing" => tr!("Preparing"),
        "Preparing the disk" => tr!("Preparing the disk"),
        "Installing packages from the ISO" => tr!("Installing packages from the ISO"),
        "Setting up the system" => tr!("Setting up the system"),
        "Installing the boot loader" => tr!("Installing the boot loader"),
        "Finishing" => tr!("Finishing"),
        other => other.to_owned(),
    }
}

fn encryption_name(mode: Encryption) -> String {
    match mode {
        Encryption::Full => tr!("Full encryption"),
        Encryption::Partial => tr!("Partial encryption"),
        Encryption::None => tr!("No encryption"),
    }
}

fn loader_name(loader: Loader) -> String {
    match loader {
        Loader::Grub => "GRUB".to_owned(),
        Loader::Signed => tr!("systemd-boot with Secure Boot"),
    }
}

fn channel_name(channel: Channel) -> String {
    match channel {
        Channel::Release => tr!("Release"),
        Channel::Nightly => tr!("Nightly"),
    }
}

fn gpu_name(gpu: Gpu) -> String {
    match gpu {
        Gpu::Amd => "AMD".to_owned(),
        Gpu::Intel => "Intel".to_owned(),
        Gpu::Nvidia => tr!("NVIDIA, GTX 16 and RTX 20 or newer"),
        Gpu::Nouveau => tr!("NVIDIA, older (nouveau)"),
        Gpu::Virtio => tr!("Virtual machine (virtio)"),
    }
}

/// A page's name in the theme's title style. Some themes' card headers draw window buttons, which
/// belong to the panel around the page and not to a part of it.
fn page_title(title: &str) -> Element {
    let theme = current_theme();
    if theme.style.title_style == TitleStyle::Bar {
        let p = &theme.palette;
        return row().padding_xy(8.0, 5.0).background(p.accent).child(
            label(title)
                .font(theme.style.heading_font)
                .text_size(13.5)
                .text_color(p.on_accent),
        );
    }
    if theme.style.material == Material::Glass {
        return heading(title, 2);
    }
    card_header(title, "")
}

/// The right side of a page, with room for its controls.
fn page() -> Element {
    column().id("page-body").gap(14.0)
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
        .padding_xy(14.0, 6.0)
        .gap(10.0)
        .align(Align::Center)
        .rounded(theme.style.radius)
        .border(if selected { 2.0 } else { 1.0 }, border)
        .background(theme.surface_fill())
        .focus_visual(Visual::default().with_border(p.accent))
        .child(text);
    if selected {
        item = item.child(ui_icon_styled(UiIcon::Check, 16.0, p.accent));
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
    let dot = |color| div().size(14.0, 14.0).rounded(7.0).background(color);
    let name = look.preset.name();
    let item = column()
        .id(ElementId::new(name))
        .width(TILE)
        .grow(1.0)
        .padding(8.0)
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

/// A password's input, readable when `shown`.
fn secret_field(field: &mut TextField, shown: bool) -> Element {
    field.secret = !shown;
    text_field(field)
}

/// An accent color to choose.
fn swatch(look: Appearance, selected: bool) -> Element {
    let text = current_theme().palette.text;
    let item = div()
        .id(ElementId::new(look.accent_name()))
        .size(26.0, 26.0)
        .rounded(13.0)
        .background(look.theme().colors().accent)
        .focusable()
        .focus_visual(Visual::default().with_border(text));
    if selected {
        item.border(3.0, text)
    } else {
        item.border(1.0, Color::TRANSPARENT)
    }
}
