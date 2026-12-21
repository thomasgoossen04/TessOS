//! The settings window: a sidebar of pages and the chosen page beside it.

use std::str::FromStr;

use g1::ui::{Cx, Element, View, column, row};
use g1::uic::{
    LucideIcon, app_shell, apply_theme, current_theme, empty_state, heading, icon, muted, ornate,
    overline, sidebar_item,
};
use tess_ui::Appearance;

use crate::about::AboutPage;
use crate::appearance::AppearancePage;
use crate::displays::DisplaysPage;
use crate::sound::SoundPage;
use crate::work::Work;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Appearance,
    Displays,
    Sound,
    Network,
    Bluetooth,
    Input,
    Power,
    Keybinds,
    DefaultApps,
    Widgets,
    Ai,
    About,
}

/// The sidebar's groups, in order.
const GROUPS: [(&str, &[Page]); 3] = [
    (
        "Personal",
        &[Page::Appearance, Page::Keybinds, Page::Widgets],
    ),
    (
        "Hardware",
        &[
            Page::Displays,
            Page::Sound,
            Page::Network,
            Page::Bluetooth,
            Page::Input,
            Page::Power,
        ],
    ),
    ("System", &[Page::DefaultApps, Page::Ai, Page::About]),
];

impl Page {
    pub(crate) const ALL: [Page; 12] = [
        Page::Appearance,
        Page::Displays,
        Page::Sound,
        Page::Network,
        Page::Bluetooth,
        Page::Input,
        Page::Power,
        Page::Keybinds,
        Page::DefaultApps,
        Page::Widgets,
        Page::Ai,
        Page::About,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Page::Appearance => "Appearance",
            Page::Displays => "Displays",
            Page::Sound => "Sound",
            Page::Network => "Network",
            Page::Bluetooth => "Bluetooth",
            Page::Input => "Keyboard & mouse",
            Page::Power => "Power",
            Page::Keybinds => "Keybinds",
            Page::DefaultApps => "Default apps",
            Page::Widgets => "Widgets",
            Page::Ai => "AI",
            Page::About => "About",
        }
    }

    /// The name `--page` takes.
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Page::Appearance => "appearance",
            Page::Displays => "displays",
            Page::Sound => "sound",
            Page::Network => "network",
            Page::Bluetooth => "bluetooth",
            Page::Input => "input",
            Page::Power => "power",
            Page::Keybinds => "keybinds",
            Page::DefaultApps => "default-apps",
            Page::Widgets => "widgets",
            Page::Ai => "ai",
            Page::About => "about",
        }
    }

    fn glyph(self) -> LucideIcon {
        match self {
            Page::Appearance => LucideIcon::Palette,
            Page::Displays => LucideIcon::Monitor,
            Page::Sound => LucideIcon::Volume2,
            Page::Network => LucideIcon::Wifi,
            Page::Bluetooth => LucideIcon::Bluetooth,
            Page::Input => LucideIcon::Keyboard,
            Page::Power => LucideIcon::BatteryCharging,
            Page::Keybinds => LucideIcon::Command,
            Page::DefaultApps => LucideIcon::AppWindow,
            Page::Widgets => LucideIcon::LayoutDashboard,
            Page::Ai => LucideIcon::Sparkles,
            Page::About => LucideIcon::Info,
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Page::Appearance => "The theme of the whole desktop.",
            Page::Displays => "Resolution, refresh rate, scale and rotation of each monitor.",
            Page::Sound => "Where sound plays and records, and how loud.",
            Page::Network => "Wired and Wi-Fi connections.",
            Page::Bluetooth => "Pairing and connecting Bluetooth devices.",
            Page::Input => "Keyboard layout, mouse and touchpad.",
            Page::Power => "Power profiles, idle and the power button.",
            Page::Keybinds => "The keyboard shortcuts of the desktop.",
            Page::DefaultApps => "Which app opens links and each kind of file.",
            Page::Widgets => "The bar, dock, clock, Spotlight and Tess.",
            Page::Ai => "AI providers and the models on this computer.",
            Page::About => "This computer and its TessOS.",
        }
    }

    /// For the pages that change nothing yet: where these settings are today.
    fn elsewhere(self) -> &'static str {
        match self {
            Page::Network => {
                "The network button on the bar lists Wi-Fi networks and joins them. iwctl in a terminal does the rest."
            }
            Page::Bluetooth => {
                "Pair and connect devices with bluetoothctl in a terminal, or ask Tess (Super + T)."
            }
            Page::Input => {
                "The keyboard layout is the one chosen in the installer. Mouse and touchpad follow Hyprland's defaults, which ~/.config/tessos/desktop.lua can change."
            }
            Page::Power => {
                "Lock, log out, suspend, restart and shut down are in the bar's power menu."
            }
            Page::Keybinds => {
                "Super + Enter opens a terminal, Super + Q closes a window, Super + arrows move the focus, Alt + Space opens Spotlight and Super + T opens Tess. Bindings of your own go in ~/.config/tessos/desktop.lua."
            }
            Page::DefaultApps => {
                "The browser is chosen in desktop setup (run tess-setup). Other file types use xdg-mime."
            }
            Page::Widgets => {
                "Widgets are listed in ~/.config/tessos/shell.conf, and the bar and dock in bar.conf, which reloads when saved."
            }
            Page::Ai => {
                "The model store is managed with tess-models, and the local model with tess-strata."
            }
            _ => "",
        }
    }
}

impl FromStr for Page {
    type Err = String;

    fn from_str(name: &str) -> Result<Page, String> {
        Page::ALL
            .into_iter()
            .find(|page| page.slug() == name)
            .ok_or_else(|| {
                let names: Vec<&str> = Page::ALL.iter().map(|p| p.slug()).collect();
                format!("no page {name}; the pages are {}", names.join(", "))
            })
    }
}

pub(crate) struct Settings {
    pub(crate) page: Page,
    /// The page whose state was last read, so opening a page reads it again.
    shown: Option<Page>,
    pub(crate) work: Work,
    pub(crate) appearance: AppearancePage,
    displays: DisplaysPage,
    sound: SoundPage,
    about: AboutPage,
}

impl Settings {
    pub(crate) fn new(work: Work, look: Appearance, page: Page) -> Settings {
        Settings {
            page,
            shown: None,
            work,
            appearance: AppearancePage::new(look),
            displays: DisplaysPage::new(),
            sound: SoundPage::new(),
            about: AboutPage::new(),
        }
    }

    fn sidebar(&mut self) -> Element {
        let mut side = column()
            .width(220.0)
            .full_height()
            .padding(12.0)
            .gap(2.0)
            .background(current_theme().surface_fill())
            .backdrop_blur(current_theme().surface_blur())
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .padding_xy(8.0, 10.0)
                    .child(icon(LucideIcon::Settings, 20.0))
                    .child(heading("Settings", 3)),
            );
        for (group, pages) in GROUPS {
            side = side.child(column().padding_xy(10.0, 10.0).child(overline(group)));
            for &page in pages {
                let item = sidebar_item(page.slug(), page.title(), self.page == page, "");
                if item.clicked() {
                    self.page = page;
                }
                side = side.child(item);
            }
        }
        side
    }

    fn content(&mut self) -> Element {
        let page = self.page;
        let body = match page {
            Page::Appearance => self.appearance.render(),
            Page::Displays => self.displays.render(&self.work),
            Page::Sound => self.sound.render(),
            Page::About => self.about.render(),
            other => empty_state(
                &format!("{} settings aren't in this app yet", other.title()),
                other.elsewhere(),
                None,
            ),
        };
        column()
            .padding(28.0)
            .gap(20.0)
            .max_width(780.0)
            .child(
                row()
                    .gap(12.0)
                    .align_center()
                    .child(icon(page.glyph(), 26.0))
                    .child(heading(page.title(), 1)),
            )
            .child(muted(page.summary()))
            .child(body)
    }

    fn refresh(&mut self) {
        match self.page {
            Page::Displays => self.displays.refresh(&self.work),
            Page::Sound => self.sound.refresh(&self.work),
            Page::About => self.about.refresh(&self.work),
            _ => {}
        }
    }
}

impl View for Settings {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.work.waker = cx.waker();
        // Setting a theme asks for another frame, so it is only set when it differs.
        let theme = self.appearance.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }
        self.appearance.poll(&self.work);
        self.displays.poll(cx, &self.work);
        self.sound.poll(&self.work);
        self.about.poll();
        if self.shown != Some(self.page) {
            self.shown = Some(self.page);
            self.refresh();
        }
        let page = self.page;
        let root = ornate(|| {
            let sidebar = self.sidebar();
            let content = self.content();
            app_shell(Some(sidebar), None, content, None, None)
        });
        if self.page != page || self.appearance.look.theme() != theme {
            cx.request_redraw();
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{ElementId, InputEvent, MouseButton, Point, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    const SIZE: Size = Size::new(1000.0, 700.0);

    fn simulated(page: Page) -> Settings {
        let work = Work {
            home: None,
            waker: Default::default(),
        };
        Settings::new(work, Appearance::default(), page)
    }

    fn frames(ui: &mut Ui, settings: &mut Settings, count: usize) {
        for _ in 0..count {
            ui.frame(settings, SIZE, 1.0, 1.0 / 60.0);
        }
    }

    /// Clicks the middle of `key`. Rects are in zoomed units, the mouse in surface pixels.
    fn click(ui: &mut Ui, settings: &mut Settings, key: &str) {
        struct Probe<'a>(&'a mut Settings, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let root = self.0.render(cx);
                self.1 = cx.zoom();
                root
            }
        }
        frames(ui, settings, 3);
        let mut probe = Probe(settings, 1.0);
        ui.frame(&mut probe, SIZE, 1.0, 1.0 / 60.0);
        let zoom = probe.1;
        let r = ui
            .rect_of(ElementId::new(key))
            .unwrap_or_else(|| panic!("no {key} on {:?}", settings.page));
        let at = Point::new((r.x + r.width / 2.0) * zoom, (r.y + r.height / 2.0) * zoom);
        assert!(at.y < SIZE.height, "{key} is below the window");
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        frames(ui, settings, 3);
    }

    #[test]
    fn every_page_draws_in_every_theme() {
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Appearance);
            settings.appearance.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            for page in Page::ALL {
                settings.page = page;
                frames(&mut ui, &mut settings, 2);
            }
        }
    }

    #[test]
    fn the_sidebar_opens_pages() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "sound");
        assert_eq!(settings.page, Page::Sound);
        click(&mut ui, &mut settings, "about");
        assert_eq!(settings.page, Page::About);
    }

    #[test]
    fn choosing_a_theme_changes_the_look() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "theme Pixel");
        assert_eq!(settings.appearance.look.preset, ThemePreset::Pixel);
        assert!(!settings.appearance.busy(), "simulation applies nothing");
    }

    #[test]
    fn pages_are_named_for_the_command_line() {
        for page in Page::ALL {
            assert_eq!(page.slug().parse::<Page>(), Ok(page));
        }
        assert!("nope".parse::<Page>().is_err());
    }
}
