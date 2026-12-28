//! Quick settings, which the bar's cog opens: Wi-Fi, Bluetooth, do not disturb, light or dark,
//! sound, brightness, the power profile and the theme. What it reads and changes goes through the
//! library modules the settings app uses.

use super::power::profile_choice;
use super::{
    AudioPanel, NetworkPanel, NetworkScan, Outcome, background, caption, glyph, launch, menu_row,
    note, percent, title,
};
use g1::ui::{Align, Cx, Element, Waker, column, div, label, row, scroll_y};
use g1::uic::{Mode, ThemeColors, ThemePreset, UiIcon, current_theme, slider, tr, trn};
use std::sync::mpsc::{self, Receiver, Sender};
use tess_bar::bluetooth::{self, Bluetooth, Device};
use tess_bar::profiles::{self, Profiles};
use tess_bar::{backlight, quiet};
use tess_ui::Appearance;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Main,
    Network,
    Bluetooth,
    Sound,
    Theme,
    Colors,
}

/// A control's state, read on a thread of its own so that none waits for another.
enum Update {
    Bluetooth(Result<Option<Bluetooth>, String>),
    Quiet(Option<bool>),
    Brightness(Option<u32>),
    Profiles(Option<Profiles>),
}

#[derive(Default)]
pub(super) struct QuickPanel {
    page: Page,
    audio: AudioPanel,
    network: NetworkPanel,
    bluetooth: Option<Result<Option<Bluetooth>, String>>,
    /// `None` when the notification service doesn't say.
    quiet: Option<bool>,
    /// In percent; `None` without a backlight.
    brightness: Option<f32>,
    brightness_tx: Option<Sender<u32>>,
    profiles: Option<Profiles>,
    updates: Option<(Sender<Update>, Receiver<Update>)>,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
    waker: Option<Waker>,
    simulate: bool,
}

/// Sets the last brightness of those that wait, so that dragging doesn't queue up.
fn dim(levels: Receiver<u32>) {
    while let Ok(first) = levels.recv() {
        let level = levels.try_iter().last().unwrap_or(first);
        let _ = backlight::set(level);
    }
}

impl QuickPanel {
    pub(super) fn start(&mut self, waker: Waker, simulate: bool) {
        self.simulate = simulate;
        self.waker = Some(waker.clone());
        self.audio.start(waker.clone(), simulate);
        self.network.simulate = simulate;
        self.network.waker = Some(waker);
        self.network.refresh(false);
        if simulate {
            self.bluetooth = Some(Ok(Some(Bluetooth::sample())));
            self.quiet = Some(false);
            self.brightness = Some(70.0);
            self.profiles = Some(Profiles::sample());
            return;
        }
        self.updates = Some(mpsc::channel());
        self.read(|| Update::Bluetooth(bluetooth::read()));
        self.read(|| Update::Quiet(quiet::read().ok()));
        self.read(|| Update::Brightness(backlight::read()));
        self.read(|| Update::Profiles(profiles::read().ok().flatten()));
    }

    fn read(&self, read: impl FnOnce() -> Update + Send + 'static) {
        if let (Some((tx, _)), Some(waker)) = (&self.updates, &self.waker) {
            let (tx, waker) = (tx.clone(), waker.clone());
            std::thread::spawn(move || {
                let _ = tx.send(read());
                waker.wake();
            });
        }
    }

    /// Runs a change. The controls show it at once; what they show is read again afterwards.
    fn run(&mut self, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.error.clear();
        if let Some(waker) = self.waker.clone()
            && !self.simulate
        {
            self.job = Some(background(waker, job));
        }
    }

    fn poll(&mut self) {
        self.audio.poll();
        self.network.poll();
        while let Some(update) = self.updates.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
            match update {
                Update::Bluetooth(state) => self.bluetooth = Some(state),
                Update::Quiet(on) => self.quiet = on,
                Update::Brightness(level) => self.brightness = level.map(|l| l as f32),
                Update::Profiles(profiles) => self.profiles = profiles,
            }
        }
        if let Some(done) = self.job.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.job = None;
            self.error = done.err().unwrap_or_default();
            self.read(|| Update::Bluetooth(bluetooth::read()));
            self.read(|| Update::Quiet(quiet::read().ok()));
            self.read(|| Update::Profiles(profiles::read().ok().flatten()));
        }
    }

    pub(super) fn render(
        &mut self,
        cx: &mut Cx,
        colors: &ThemeColors,
        look: Appearance,
        outcome: &mut Outcome,
    ) -> Element {
        self.poll();
        let page = match self.page {
            Page::Main => return self.main(colors, look, outcome),
            Page::Network => self.network.view(cx, colors),
            Page::Bluetooth => self.bluetooth(colors, outcome),
            Page::Sound => self.audio.render(colors),
            Page::Theme => themes(colors, look, outcome),
            Page::Colors => palettes(colors, look, outcome),
        };
        // The network page has a title of its own, beside its summary.
        let name = match self.page {
            Page::Main | Page::Network => tr!("Quick settings"),
            Page::Bluetooth => tr!("Bluetooth"),
            Page::Sound => tr!("Sound"),
            Page::Theme => tr!("Theme"),
            Page::Colors => tr!("Colors"),
        };
        let back = icon_button("quick-back", UiIcon::ChevronLeft, colors);
        if back.clicked() {
            self.page = Page::Main;
        }
        column()
            .gap(10.0)
            .child(
                row()
                    .align(Align::Center)
                    .gap(6.0)
                    .child(back)
                    .child(title(&name, colors)),
            )
            .child(page)
            .child(self.problem(colors))
    }

    fn problem(&self, colors: &ThemeColors) -> Element {
        if self.error.is_empty() {
            div()
        } else {
            label(self.error.clone())
                .text_size(12.5)
                .text_color(colors.danger)
        }
    }

    fn main(&mut self, colors: &ThemeColors, look: Appearance, outcome: &mut Outcome) -> Element {
        let mut body = column()
            .gap(12.0)
            .child(
                row()
                    .gap(8.0)
                    .child(self.network_tile(colors))
                    .child(self.bluetooth_tile(colors)),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(self.quiet_tile(colors))
                    .child(dark_tile(colors, look, outcome)),
            );
        if let Some(volume) = self.audio.volume_row(colors) {
            let outputs = icon_button("quick-sound", UiIcon::ChevronRight, colors);
            if outputs.clicked() {
                self.page = Page::Sound;
            }
            body = body.child(
                row()
                    .align(Align::Center)
                    .gap(4.0)
                    .child(volume.grow(1.0))
                    .child(outputs),
            );
        }
        if let Some(brightness) = self.brightness_row(colors) {
            body = body.child(brightness);
        }
        if let Some(power) = self.power(colors) {
            body = body.child(power);
        }
        let theme = more_row(
            "quick-theme",
            UiIcon::Palette,
            &tr!("Theme"),
            look.preset.name(),
            colors,
        );
        if theme.clicked() {
            self.page = Page::Theme;
        }
        let palette = more_row(
            "quick-colors",
            UiIcon::Droplet,
            &tr!("Colors"),
            &look.translated_palette_name(),
            colors,
        );
        if palette.clicked() {
            self.page = Page::Colors;
        }
        let settings = menu_row(
            "quick-settings",
            Some(glyph(UiIcon::Settings, 16.0, colors.text)),
            &tr!("All settings"),
            colors.text,
            colors,
        );
        if settings.clicked() {
            launch("tess-settings", self.simulate);
            outcome.close = true;
        }
        if let Some(status) = &self.network.status {
            body = body.child(note(status, colors));
        }
        body.child(self.problem(colors)).child(
            column()
                .gap(1.0)
                .child(div().height(1.0).background(colors.line))
                .child(theme)
                .child(palette)
                .child(settings),
        )
    }

    fn network_tile(&mut self, colors: &ThemeColors) -> Element {
        let (icon, name, state, on, wifi) = match &self.network.scan {
            None => (UiIcon::Wifi, tr!("Network"), "…".to_owned(), false, None),
            Some(scan) => {
                let (icon, raw_name, state, on, wifi) = network_state(scan);
                let name = match raw_name {
                    "Wi-Fi" => tr!("Wi-Fi"),
                    _ => tr!("Network"),
                };
                (icon, name, state, on, wifi)
            }
        };
        let (tile, pressed, more) = tile("network", icon, &name, &state, on, true, colors);
        match wifi {
            Some(powered) if pressed => self.network.set_wifi(!powered),
            _ if pressed || more => {
                self.page = Page::Network;
                self.network.refresh(true);
            }
            _ => {}
        }
        tile
    }

    fn bluetooth_tile(&mut self, colors: &ThemeColors) -> Element {
        let adapter = match &self.bluetooth {
            Some(Ok(Some(adapter))) => Some(adapter.clone()),
            _ => None,
        };
        let state = match (&self.bluetooth, &adapter) {
            (None, _) => "…".into(),
            (_, None) => tr!("Not available"),
            (_, Some(adapter)) => bluetooth_state(adapter),
        };
        let on = adapter.as_ref().is_some_and(|a| a.powered);
        let (tile, pressed, more) = tile(
            "bluetooth",
            UiIcon::Bluetooth,
            &tr!("Bluetooth"),
            &state,
            on,
            adapter.is_some(),
            colors,
        );
        if let Some(adapter) = adapter {
            if pressed {
                self.set_bluetooth(&adapter.path, !on);
            } else if more {
                self.page = Page::Bluetooth;
            }
        }
        tile
    }

    fn set_bluetooth(&mut self, adapter: &str, on: bool) {
        if let Some(Ok(Some(state))) = &mut self.bluetooth {
            state.powered = on;
        }
        let adapter = adapter.to_owned();
        self.run(move || bluetooth::set_powered(&adapter, on));
    }

    fn quiet_tile(&mut self, colors: &ThemeColors) -> Element {
        let on = self.quiet == Some(true);
        let state = match self.quiet {
            Some(true) => tr!("On"),
            Some(false) => tr!("Off"),
            None => tr!("Not available"),
        };
        let icon = if on { UiIcon::BellOff } else { UiIcon::Bell };
        let (tile, pressed, _) = tile(
            "quiet",
            icon,
            &tr!("Do not disturb"),
            &state,
            on,
            false,
            colors,
        );
        if pressed && self.quiet.is_some() {
            self.quiet = Some(!on);
            self.run(move || quiet::set(!on));
        }
        tile
    }

    fn brightness_row(&mut self, colors: &ThemeColors) -> Option<Element> {
        let level = self.brightness.as_mut()?;
        let control = slider("quick-brightness", level, 1.0, 100.0).grow(1.0);
        let level = *level;
        if control.changed() && !self.simulate {
            let tx = self.brightness_tx.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || dim(rx));
                tx
            });
            let _ = tx.send(level.round() as u32);
        }
        Some(
            row()
                .align(Align::Center)
                .gap(10.0)
                .child(
                    div()
                        .padding(7.0)
                        .child(glyph(UiIcon::Sun, 18.0, colors.text)),
                )
                .child(control)
                .child(percent(level, colors))
                // Lines up with the volume, which has a button at its end.
                .child(div().width(16.0)),
        )
    }

    fn power(&mut self, colors: &ThemeColors) -> Option<Element> {
        let profiles = self.profiles.as_mut()?;
        let (choice, picked) = profile_choice("quick-profile", profiles, colors);
        if let Some(profile) = picked {
            self.run(move || profiles::set(&profile));
        }
        Some(choice)
    }

    /// The paired devices, to connect and disconnect.
    fn bluetooth(&mut self, colors: &ThemeColors, outcome: &mut Outcome) -> Element {
        let mut body = column().gap(8.0);
        let Some(Ok(Some(adapter))) = self.bluetooth.clone() else {
            return body.child(caption(&tr!("This computer has no Bluetooth."), colors));
        };
        if !adapter.powered {
            let on = menu_row(
                "bluetooth-on",
                Some(glyph(UiIcon::Bluetooth, 16.0, colors.text)),
                &tr!("Turn Bluetooth on"),
                colors.text,
                colors,
            );
            if on.clicked() {
                self.set_bluetooth(&adapter.path, true);
            }
            return body.child(on);
        }
        let paired: Vec<&Device> = adapter.devices.iter().filter(|d| d.paired).collect();
        if paired.is_empty() {
            body = body.child(caption(&tr!("No paired devices."), colors));
        }
        let mut list = scroll_y("quick-devices").max_height(300.0).gap(1.0);
        for device in paired {
            let state = if device.connected {
                tr!("Connected")
            } else {
                String::new()
            };
            let icon = match device.icon.as_str() {
                icon if icon.contains("head") => UiIcon::Headphones,
                "input-mouse" => UiIcon::Mouse,
                "input-keyboard" => UiIcon::Keyboard,
                "input-gaming" => UiIcon::Gamepad2,
                "phone" => UiIcon::Smartphone,
                icon if icon.starts_with("audio") => UiIcon::Speaker,
                _ => UiIcon::Bluetooth,
            };
            let item = detail_row(
                &format!("device-{}", device.path),
                icon,
                &device.name,
                &state,
                colors,
            );
            if item.clicked() && self.job.is_none() {
                let (path, connected) = (device.path.clone(), device.connected);
                self.run(move || {
                    if connected {
                        bluetooth::disconnect(&path)
                    } else {
                        bluetooth::connect(&path)
                    }
                });
            }
            list = list.child(item);
        }
        body = body.child(list);
        if self.job.is_some() {
            body = body.child(caption(&tr!("Working…"), colors));
        }
        let pair = menu_row(
            "quick-pair",
            Some(glyph(UiIcon::Plus, 16.0, colors.text)),
            &tr!("Pair a device"),
            colors.text,
            colors,
        );
        if pair.clicked() {
            launch("tess-settings --page bluetooth", self.simulate);
            outcome.close = true;
        }
        body.child(pair)
    }
}

/// The icon, name and state of the network tile, whether it is lit, and whether Wi-Fi is on where
/// the tile switches it. A wired computer's tile only opens the page.
fn network_state(scan: &NetworkScan) -> (UiIcon, &'static str, String, bool, Option<bool>) {
    let wired = scan.state.online && !scan.state.wifi;
    match &scan.wifi {
        Ok(Some(wifi)) => {
            let state = match wifi.connected() {
                _ if !wifi.powered => tr!("Off"),
                Some(network) => network.name.clone(),
                None if wired => tr!("Using the cable"),
                None => tr!("Not connected"),
            };
            let icon = if wifi.powered {
                UiIcon::Wifi
            } else {
                UiIcon::WifiOff
            };
            (icon, "Wi-Fi", state, wifi.powered, Some(wifi.powered))
        }
        _ => {
            let state = if wired {
                tr!("Wired")
            } else {
                tr!("Not connected")
            };
            (UiIcon::EthernetPort, "Network", state, wired, None)
        }
    }
}

fn bluetooth_state(adapter: &Bluetooth) -> String {
    if !adapter.powered {
        return tr!("Off");
    }
    let connected: Vec<&Device> = adapter.devices.iter().filter(|d| d.connected).collect();
    match connected.as_slice() {
        [] => tr!("On"),
        [device] => device.name.clone(),
        several => trn!(several.len() as u64, "{n} device", "{n} devices"),
    }
}

fn dark_tile(colors: &ThemeColors, look: Appearance, outcome: &mut Outcome) -> Element {
    let dark = look.mode == Mode::Dark;
    let (icon, state) = if dark {
        (UiIcon::Moon, tr!("On"))
    } else {
        (UiIcon::Sun, tr!("Off"))
    };
    let (tile, pressed, _) = tile("dark", icon, &tr!("Dark mode"), &state, dark, false, colors);
    if pressed {
        outcome.look = Some(Appearance {
            mode: if dark { Mode::Light } else { Mode::Dark },
            ..look
        });
    }
    tile
}

fn themes(colors: &ThemeColors, look: Appearance, outcome: &mut Outcome) -> Element {
    let mut list = scroll_y("quick-themes").max_height(360.0).gap(1.0);
    for preset in ThemePreset::ALL {
        let choice = Appearance { preset, ..look };
        let id = format!("theme-{}", preset.name());
        list = list.child(look_row(&id, preset.name(), choice, look, colors, outcome));
    }
    list
}

/// The palettes, then the accents of the chosen one.
fn palettes(colors: &ThemeColors, look: Appearance, outcome: &mut Outcome) -> Element {
    let mut list = scroll_y("quick-palettes").max_height(300.0).gap(1.0);
    for choice in look.palettes() {
        let id = format!("palette-{}", choice.palette_name());
        list = list.child(look_row(
            &id,
            &choice.translated_palette_name(),
            choice,
            look,
            colors,
            outcome,
        ));
    }
    let mut accents = column().gap(6.0).padding_xy(10.0, 0.0);
    for group in look.accents().chunks(9) {
        let mut line = row().gap(8.0);
        for &choice in group {
            let swatch = div()
                .id(format!("accent-{}", choice.accent_name()).as_str())
                .interactive()
                .size(20.0, 20.0)
                .rounded(10.0)
                .border(if choice == look { 2.0 } else { 0.0 }, colors.text)
                .background(choice.theme().palette.accent);
            if swatch.clicked() && choice != look {
                outcome.look = Some(choice);
            }
            line = line.child(swatch);
        }
        accents = accents.child(line);
    }
    column()
        .gap(8.0)
        .child(list)
        .child(note(
            &tr!("Accent · {name}", name = look.accent_name()),
            colors,
        ))
        .child(accents)
}

/// A look to choose, with a few of its colors.
fn look_row(
    id: &str,
    name: &str,
    choice: Appearance,
    now: Appearance,
    colors: &ThemeColors,
    outcome: &mut Outcome,
) -> Element {
    let own = choice.theme().colors();
    let mut dots = row().gap(4.0);
    for color in [own.canvas, own.accent, own.secondary] {
        dots = dots.child(
            div()
                .size(12.0, 12.0)
                .rounded(6.0)
                .border(1.0, colors.line)
                .background(color),
        );
    }
    let icon = if choice == now {
        glyph(UiIcon::Check, 16.0, colors.accent)
    } else {
        div().size(16.0, 16.0)
    };
    let item = line_row(id, icon, name, dots, colors);
    if item.clicked() && choice != now {
        outcome.look = Some(choice);
    }
    item
}

fn icon_button(id: &str, icon: UiIcon, colors: &ThemeColors) -> Element {
    div()
        .id(id)
        .interactive()
        .padding(5.0)
        .rounded(current_theme().style.radius.min(8.0))
        .hover_background(colors.text.with_alpha(0.08))
        .child(glyph(icon, 16.0, colors.text))
}

/// A row that lights up under the mouse, with `end` at its right.
fn line_row(id: &str, icon: Element, text: &str, end: Element, colors: &ThemeColors) -> Element {
    div()
        .id(id)
        .interactive()
        .padding_xy(10.0, 7.0)
        .rounded(current_theme().style.radius.min(8.0))
        .hover_background(colors.text.with_alpha(0.08))
        .child(
            row()
                .align(Align::Center)
                .gap(10.0)
                .child(icon)
                .child(
                    label(text.to_owned())
                        .text_size(13.0)
                        .text_color(colors.text)
                        .truncate()
                        .grow(1.0),
                )
                .child(end),
        )
}

fn detail_row(id: &str, icon: UiIcon, text: &str, end: &str, colors: &ThemeColors) -> Element {
    let icon = glyph(icon, 16.0, colors.text);
    line_row(id, icon, text, caption(end, colors), colors)
}

/// A row that opens a page.
fn more_row(id: &str, icon: UiIcon, text: &str, end: &str, colors: &ThemeColors) -> Element {
    let end = row()
        .align(Align::Center)
        .gap(6.0)
        .child(caption(end, colors))
        .child(glyph(UiIcon::ChevronRight, 14.0, colors.muted));
    line_row(id, glyph(icon, 16.0, colors.text), text, end, colors)
}

/// A switch with its state below its name and, with `more`, a button to its page. Returns whether
/// the switch and that button were clicked.
fn tile(
    id: &str,
    icon: UiIcon,
    name: &str,
    state: &str,
    on: bool,
    more: bool,
    colors: &ThemeColors,
) -> (Element, bool, bool) {
    let radius = current_theme().style.radius.min(12.0);
    let (fill, fg) = if on {
        (colors.accent, colors.on_accent)
    } else {
        (colors.text.with_alpha(0.06), colors.text)
    };
    let hover = fg.with_alpha(0.1);
    let press = div()
        .id(format!("tile-{id}").as_str())
        .interactive()
        .grow(1.0)
        .padding_xy(10.0, 9.0)
        .rounded(radius)
        .hover_background(hover)
        .child(
            row()
                .align(Align::Center)
                .gap(10.0)
                .child(glyph(icon, 18.0, fg))
                .child(
                    column()
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            label(name.to_owned())
                                .text_size(13.0)
                                .medium()
                                .text_color(fg)
                                .truncate(),
                        )
                        .child(
                            label(state.to_owned())
                                .text_size(11.5)
                                .text_color(fg.with_alpha(0.75))
                                .truncate(),
                        ),
                ),
        );
    let pressed = press.clicked();
    let mut line = row()
        .width(0.0)
        .grow(1.0)
        .align(Align::Center)
        .rounded(radius)
        .background(fill)
        .child(press);
    let mut opened = false;
    if more {
        let button = div()
            .id(format!("more-{id}").as_str())
            .interactive()
            .padding_xy(6.0, 14.0)
            .rounded(radius)
            .hover_background(hover)
            .child(glyph(UiIcon::ChevronRight, 15.0, fg));
        opened = button.clicked();
        line = line.child(button);
    }
    (line, pressed, opened)
}

#[cfg(test)]
mod tests {
    use super::super::{At, Content, PopupView};
    use super::*;
    use crate::system::NetworkState;
    use g1::ui::{InputEvent, MouseButton, Point, Rect, Size, Theme, Ui, View};
    use tess_bar::wifi::Wifi;

    const SCREEN: Size = Size {
        width: 1280.0,
        height: 1000.0,
    };

    fn opened(look: Appearance) -> (PopupView, Ui) {
        let mut view = PopupView::simulated(
            look,
            At::parse("top false 36 8 6 0 900 4 28 28").expect("at"),
            380.0,
            Content::Quick(Box::default()),
        );
        let mut ui = Ui::new(Theme::default());
        ui.frame(&mut view, SCREEN, 1.0, 0.016);
        std::thread::sleep(std::time::Duration::from_millis(20));
        for _ in 0..3 {
            ui.frame(&mut view, SCREEN, 1.0, 0.016);
        }
        (view, ui)
    }

    fn panel(view: &PopupView) -> &QuickPanel {
        match &view.content {
            Content::Quick(panel) => panel,
            _ => panic!("quick settings"),
        }
    }

    /// The place of `id` in layout units, and the zoom that turns it into pixels.
    fn rect(view: &mut PopupView, ui: &mut Ui, id: &str) -> (Rect, f32) {
        struct Zoom<'a>(&'a mut PopupView, f32);
        impl View for Zoom<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let el = self.0.render(cx);
                self.1 = cx.zoom();
                el
            }
        }
        let mut probe = Zoom(view, 1.0);
        ui.frame(&mut probe, SCREEN, 1.0, 0.016);
        let zoom = probe.1;
        (ui.rect_of(id).unwrap_or_else(|| panic!("{id}")), zoom)
    }

    fn click(view: &mut PopupView, ui: &mut Ui, id: &str) {
        let (r, zoom) = rect(view, ui, id);
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..3 {
            ui.frame(view, SCREEN, 1.0, 0.016);
        }
    }

    #[test]
    fn the_tiles_switch_and_their_arrows_open_pages() {
        let (mut view, mut ui) = opened(Appearance::default());
        let dark = view.look.mode == Mode::Dark;
        click(&mut view, &mut ui, "tile-dark");
        assert_eq!(view.look.mode == Mode::Dark, !dark);
        click(&mut view, &mut ui, "tile-quiet");
        assert_eq!(panel(&view).quiet, Some(true));
        click(&mut view, &mut ui, "tile-bluetooth");
        assert!(matches!(&panel(&view).bluetooth, Some(Ok(Some(b))) if !b.powered));
        click(&mut view, &mut ui, "tile-network");
        let wifi = |view: &PopupView| match &panel(view).network.scan {
            Some(scan) => network_state(scan).4,
            None => None,
        };
        assert_eq!(wifi(&view), Some(false));

        for (arrow, page) in [
            ("more-network", Page::Network),
            ("more-bluetooth", Page::Bluetooth),
            ("quick-sound", Page::Sound),
            ("quick-theme", Page::Theme),
            ("quick-colors", Page::Colors),
        ] {
            click(&mut view, &mut ui, arrow);
            assert_eq!(panel(&view).page, page);
            click(&mut view, &mut ui, "quick-back");
            assert_eq!(panel(&view).page, Page::Main);
        }
        assert!(!ui.close_requested());
    }

    #[test]
    fn a_palette_and_one_of_its_accents_are_chosen() {
        let (mut view, mut ui) = opened(Appearance::default());
        click(&mut view, &mut ui, "quick-colors");
        click(&mut view, &mut ui, "palette-Mono");
        assert_eq!(view.look.palette_name(), "Mono");
        click(&mut view, &mut ui, "accent-Blue");
        assert_eq!(view.look.accent_name(), "Blue");
        click(&mut view, &mut ui, "palette-Theme's own");
        assert_eq!(view.look, Appearance::default());
    }

    #[test]
    fn everything_fits_the_panel_in_every_theme() {
        for preset in ThemePreset::ALL {
            let (mut view, mut ui) = opened(Appearance {
                preset,
                ..Appearance::default()
            });
            let (panel, _) = rect(&mut view, &mut ui, "popup-panel");
            let (first, _) = rect(&mut view, &mut ui, "tile-network");
            let (second, _) = rect(&mut view, &mut ui, "tile-quiet");
            assert!(first.width > 90.0 && second.width > 120.0, "{preset:?}");
            for id in [
                "more-bluetooth",
                "tile-dark",
                "quick-sound",
                "quick-profile",
            ] {
                let (r, _) = rect(&mut view, &mut ui, id);
                assert!(
                    r.x >= panel.x && r.x + r.width <= panel.x + panel.width - 8.0,
                    "{id} in {preset:?}: {r:?} in {panel:?}"
                );
            }
        }
    }

    #[test]
    fn the_network_tile_switches_wifi_only_where_there_is_some() {
        let mut scan = NetworkScan {
            state: NetworkState {
                online: true,
                wifi: false,
                name: "enp1s0".into(),
            },
            wifi: Ok(None),
        };
        let (_, name, state, on, wifi) = network_state(&scan);
        assert_eq!(
            (name, state.as_str(), on, wifi),
            ("Network", "Wired", true, None)
        );
        let mut sample = Wifi::sample();
        scan.wifi = Ok(Some(sample.clone()));
        let (_, name, state, _, wifi) = network_state(&scan);
        assert_eq!(
            (name, state.as_str(), wifi),
            ("Wi-Fi", "TessNet", Some(true))
        );
        sample.powered = false;
        scan.wifi = Ok(Some(sample));
        assert_eq!(network_state(&scan).2, "Off");
    }

    #[test]
    fn the_bluetooth_tile_names_what_is_connected() {
        let mut adapter = Bluetooth::sample();
        assert_eq!(bluetooth_state(&adapter), "Headphones");
        adapter.devices[1].connected = true;
        assert_eq!(bluetooth_state(&adapter), "2 devices");
        adapter.powered = false;
        assert_eq!(bluetooth_state(&adapter), "Off");
    }
}
