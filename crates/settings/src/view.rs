//! The settings window: a sidebar of pages and the chosen page beside it.

use crate::words::in_language;
use g1::uic::tr;
use std::str::FromStr;

use g1::ui::{Cx, Element, ElementId, TextField, View, Visual, column, div, row, scroll_y};
use g1::uic::{
    UiIcon, app_shell, current_theme, heading, muted, ornate, overline, search_input,
    sidebar_item_ui_icon, switch_toggle, ui_icon, ui_icon_muted,
};
use tess_ui::Appearance;

use crate::about::AboutPage;
use crate::accounts::AccountsPage;
use crate::admin::Admin;
use crate::ai::AiPage;
use crate::appearance::AppearancePage;
use crate::bar::BarPage;
use crate::bluetooth::BluetoothPage;
use crate::compositor::CompositorSection;
use crate::datetime::DateTimePage;
use crate::default_apps::DefaultAppsPage;
use crate::displays::DisplaysPage;
use crate::fan_page::FansPage;
use crate::graphics::GraphicsPage;
use crate::input::InputPage;
use crate::keybinds::KeybindsPage;
use crate::memory::MemoryPage;
use crate::music::MusicPage;
use crate::network::NetworkPage;
use crate::plugins::PluginsPage;
use crate::power::PowerPage;
use crate::snapshots::SnapshotsPage;
use crate::sound::SoundPage;
use crate::startup::StartupPage;
use crate::syncthing::SyncthingPage;
use crate::tailscale::TailscalePage;
use crate::updates::UpdatesPage;
use crate::vpn::VpnPage;
use crate::wallpaper::WallpaperPage;
use crate::widgets::WidgetsPage;
use crate::work::Work;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    /// Opened by the card at the top of the sidebar instead of a group.
    Accounts,
    Appearance,
    Wallpaper,
    Bar,
    Displays,
    Graphics,
    Sound,
    Network,
    Vpn,
    Bluetooth,
    Input,
    Power,
    Fans,
    Memory,
    Keybinds,
    DateTime,
    DefaultApps,
    Widgets,
    Plugins,
    /// There while the plugin is installed; see [`Page::of_plugin`].
    Syncthing,
    /// There while the plugin is installed.
    Tailscale,
    Music,
    Updates,
    Snapshots,
    Startup,
    Ai,
    About,
}

/// The narrowest the page beside the sidebar gets, so rows never squeeze their text. With the
/// sidebar it is the window's minimum width.
pub(crate) const CONTENT_MIN: f32 = 520.0;
/// The most options a dropdown shows before it scrolls.
pub(crate) const MENU_ROWS: usize = 8;
/// The sidebar's width.
pub(crate) const SIDEBAR: f32 = 232.0;

/// The sidebar's groups, in order.
const GROUPS: [(&str, &[Page]); 3] = [
    (
        "Personal",
        &[
            Page::Appearance,
            Page::Wallpaper,
            Page::Bar,
            Page::Keybinds,
            Page::Widgets,
        ],
    ),
    (
        "Hardware",
        &[
            Page::Displays,
            Page::Graphics,
            Page::Sound,
            Page::Network,
            Page::Vpn,
            Page::Bluetooth,
            Page::Input,
            Page::Power,
            Page::Fans,
            Page::Memory,
        ],
    ),
    (
        "System",
        &[
            Page::DateTime,
            Page::DefaultApps,
            Page::Plugins,
            Page::Music,
            Page::Syncthing,
            Page::Tailscale,
            Page::Updates,
            Page::Snapshots,
            Page::Startup,
            Page::Ai,
            Page::About,
        ],
    ),
];

impl Page {
    pub(crate) const ALL: [Page; 27] = [
        Page::Accounts,
        Page::Appearance,
        Page::Wallpaper,
        Page::Bar,
        Page::Displays,
        Page::Graphics,
        Page::Sound,
        Page::Network,
        Page::Vpn,
        Page::Bluetooth,
        Page::Input,
        Page::Power,
        Page::Fans,
        Page::Memory,
        Page::Keybinds,
        Page::DateTime,
        Page::DefaultApps,
        Page::Widgets,
        Page::Plugins,
        Page::Music,
        Page::Syncthing,
        Page::Tailscale,
        Page::Updates,
        Page::Snapshots,
        Page::Startup,
        Page::Ai,
        Page::About,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Page::Accounts => "Accounts",
            Page::Appearance => "Appearance",
            Page::Wallpaper => "Wallpaper",
            Page::Bar => "Bar & dock",
            Page::Displays => "Displays",
            Page::Graphics => "Graphics",
            Page::Sound => "Sound",
            Page::Network => "Network",
            Page::Vpn => "VPN",
            Page::Bluetooth => "Bluetooth",
            Page::Input => "Keyboard & mouse",
            Page::Power => "Power",
            Page::Fans => "Fans",
            Page::Memory => "Memory",
            Page::Keybinds => "Keybinds",
            Page::DateTime => "Date & time",
            Page::DefaultApps => "Default apps",
            Page::Widgets => "Widgets",
            Page::Plugins => "Plugins",
            Page::Syncthing => "Syncthing",
            Page::Tailscale => "Tailscale",
            Page::Music => "Music",
            Page::Updates => "Updates",
            Page::Snapshots => "Snapshots",
            Page::Startup => "Startup",
            Page::Ai => "AI",
            Page::About => "About",
        }
    }

    /// The name `--page` takes.
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Page::Accounts => "accounts",
            Page::Appearance => "appearance",
            Page::Wallpaper => "wallpaper",
            Page::Bar => "bar",
            Page::Displays => "displays",
            Page::Graphics => "graphics",
            Page::Sound => "sound",
            Page::Network => "network",
            Page::Vpn => "vpn",
            Page::Bluetooth => "bluetooth",
            Page::Input => "input",
            Page::Power => "power",
            Page::Fans => "fans",
            Page::Memory => "memory",
            Page::Keybinds => "keybinds",
            Page::DateTime => "date-time",
            Page::DefaultApps => "default-apps",
            Page::Widgets => "widgets",
            Page::Plugins => "plugins",
            Page::Syncthing => "syncthing",
            Page::Tailscale => "tailscale",
            Page::Music => "music",
            Page::Updates => "updates",
            Page::Snapshots => "snapshots",
            Page::Startup => "startup",
            Page::Ai => "ai",
            Page::About => "about",
        }
    }

    fn glyph(self) -> UiIcon {
        match self {
            Page::Accounts => UiIcon::User,
            Page::Appearance => UiIcon::Palette,
            Page::Wallpaper => UiIcon::Image,
            Page::Bar => UiIcon::Menu,
            Page::Displays => UiIcon::Monitor,
            Page::Graphics => UiIcon::Cpu,
            Page::Sound => UiIcon::Volume,
            Page::Network => UiIcon::Wifi,
            Page::Vpn => UiIcon::Lock,
            Page::Bluetooth => UiIcon::Bluetooth,
            Page::Input => UiIcon::Keyboard,
            Page::Power => UiIcon::BatteryCharging,
            Page::Fans => UiIcon::Wind,
            Page::Memory => UiIcon::Layers,
            Page::Keybinds => UiIcon::Command,
            Page::DateTime => UiIcon::Clock,
            Page::DefaultApps => UiIcon::AppWindow,
            Page::Widgets => UiIcon::LayoutDashboard,
            Page::Plugins => UiIcon::Puzzle,
            Page::Syncthing => UiIcon::Refresh,
            Page::Tailscale => UiIcon::Globe,
            Page::Music => UiIcon::Music,
            Page::Updates => UiIcon::Download,
            Page::Snapshots => UiIcon::History,
            Page::Startup => UiIcon::Shield,
            Page::Ai => UiIcon::Sparkles,
            Page::About => UiIcon::Info,
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Page::Accounts => "Who can log in, and what they may do.",
            Page::Appearance => "The theme of the whole desktop.",
            Page::Wallpaper => "Pictures, live scenes and videos behind the windows, and icons.",
            Page::Bar => "The bar, the taskbar or dock, and where they are.",
            Page::Displays => {
                "How your monitors are arranged, and the resolution, scale, rotation and OLED protection of each."
            }
            Page::Graphics => "Which graphics card apps and games use.",
            Page::Sound => "Where sound plays and records, and how loud.",
            Page::Network => "Wired and Wi-Fi connections.",
            Page::Vpn => "WireGuard and OpenVPN connections.",
            Page::Bluetooth => "Pairing and connecting Bluetooth devices.",
            Page::Input => "Keyboard layout, mouse and touchpad.",
            Page::Power => "The power profile, and when the computer locks and sleeps.",
            Page::Fans => "How fast each fan runs, and which temperatures decide it.",
            Page::Memory => "How full the memory is, and what happens when it runs out.",
            Page::Keybinds => "The keyboard shortcuts of the desktop.",
            Page::DateTime => "The time zone, the clock and how it is written.",
            Page::DefaultApps => "Which app opens links and each kind of file.",
            Page::Widgets => "The clock, Spotlight and Tess.",
            Page::Plugins => "Bigger extras that TessOS sets up for you.",
            Page::Syncthing => "Folders that stay the same on your devices.",
            Page::Tailscale => "Your devices on one network, wherever they are.",
            Page::Music => "What plays, where it shows, and Spotify.",
            Page::Updates => "System, TessOS and AUR package updates.",
            Page::Snapshots => "Earlier states of the system, and going back to one.",
            Page::Startup => "Secure Boot, and what unlocks the disk.",
            Page::Ai => "AI providers and the models on this computer.",
            Page::About => "This computer's hardware and its TessOS.",
        }
    }

    /// More words the search finds the page by.
    fn keywords(self) -> &'static str {
        match self {
            Page::Accounts => {
                "user users account picture avatar name password add delete administrator admin permissions groups login automatic"
            }
            Page::Appearance => {
                "theme dark light mode accent color colour colors colours palette scheme black white title bars style look blur opacity glass"
            }
            Page::Wallpaper => {
                "background picture image video animated moving live desktop icons files folders monitor pause battery speed frame rate fps resolution volume sound scaling wallpaper engine"
            }
            Page::Bar => {
                "taskbar panel mode position edge top bottom left right open windows start menu"
            }
            Page::Displays => {
                "monitor screen arrange arrangement position order left right multiple resolution refresh rate scale zoom rotation hz oled burn-in protection auto-hide dim bar dock compositor hyprland tess session"
            }
            Page::Graphics => {
                "gpu graphics card hybrid igpu dgpu nvidia amd intel dedicated integrated prime games battery performance"
            }
            Page::Sound => "audio volume mute speakers headphones microphone output input",
            Page::Network => "wifi wi-fi wireless ethernet internet connection",
            Page::Vpn => {
                "wireguard openvpn ovpn private network tunnel privacy work school provider"
            }
            Page::Bluetooth => "pair devices headphones headset microphone quality wireless",
            Page::Input => {
                "keyboard layout language repeat mouse touchpad trackpad pointer speed acceleration scrolling tap left-handed"
            }
            Page::Power => "battery performance saver suspend sleep idle lock screen off timeout",
            Page::Fans => {
                "fan curve speed cooling temperature thermal noise quiet rpm pwm cpu gpu heat hot"
            }
            Page::Memory => {
                "ram swap page file pagefile swapfile zram compressed low out of memory oom protection freeze"
            }
            Page::Keybinds => "shortcuts keys hotkeys bindings command",
            Page::DateTime => {
                "timezone time zone date clock region city utc ntp automatic internet sync format 12-hour 24-hour am pm seconds language translation locale"
            }
            Page::DefaultApps => {
                "browser email open with file types mime extension pictures videos music pdf"
            }
            Page::Widgets => "clock time date format 12-hour 24-hour spotlight search tess desktop",
            Page::Plugins => {
                "add-ons extensions extras install remove development passwords windows games virtual machines syncthing tailscale music spotify"
            }
            Page::Syncthing => "sync folders files devices share phone backup versions cloud",
            Page::Music => {
                "spotify youtube player song video media keys lock screen notification widget playlist"
            }
            Page::Tailscale => {
                "vpn wireguard mesh remote devices exit node private network ssh headscale"
            }
            Page::Updates => {
                "update upgrade packages pacman aur software store nightly release channel version \
                 config files migrate"
            }
            Page::Snapshots => {
                "rollback roll back restore undo update backup snapper btrfs recovery"
            }
            Page::Startup => {
                "secure boot tpm pin disk encryption luks passphrase unlock boot loader grub firmware uefi keys"
            }
            Page::Ai => "tess strata models llm provider server local store",
            Page::About => {
                "system version computer hardware cpu processor gpu graphics card motherboard mainboard bios memory ram disk ssd drive monitor battery kernel"
            }
        }
    }

    /// Whether the page belongs to a plugin, and is there only while that is installed.
    fn of_plugin(self) -> bool {
        matches!(self, Page::Syncthing | Page::Tailscale | Page::Music)
    }

    /// Whether every word of `query` is in the page's title, summary or keywords.
    pub(crate) fn matches(self, query: &str) -> bool {
        let text = [
            self.title(),
            self.summary(),
            self.keywords(),
            &in_language(self.title()),
            &in_language(self.summary()),
        ]
        .join(" ")
        .to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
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

/// A switch that is found by `id`. Its own element keeps the id it takes clicks with.
pub(crate) fn switch(id: &str, on: &mut bool) -> Element {
    row().id(ElementId::new(id)).child(switch_toggle("", on))
}

pub(crate) struct Settings {
    pub(crate) page: Page,
    /// The page whose state was last read, so opening a page reads it again.
    shown: Option<Page>,
    pub(crate) work: Work,
    pub(crate) accounts: AccountsPage,
    pub(crate) appearance: AppearancePage,
    wallpaper: WallpaperPage,
    bar: BarPage,
    pub(crate) displays: DisplaysPage,
    pub(crate) compositor: CompositorSection,
    pub(crate) graphics: GraphicsPage,
    sound: SoundPage,
    network: NetworkPage,
    bluetooth: BluetoothPage,
    input: InputPage,
    power: PowerPage,
    pub(crate) fans: FansPage,
    memory: MemoryPage,
    datetime: DateTimePage,
    keybinds: KeybindsPage,
    default_apps: DefaultAppsPage,
    widgets: WidgetsPage,
    plugins: PluginsPage,
    syncthing: SyncthingPage,
    tailscale: TailscalePage,
    music: MusicPage,
    vpn: VpnPage,
    updates: UpdatesPage,
    snapshots: SnapshotsPage,
    startup: StartupPage,
    ai: AiPage,
    about: AboutPage,
    /// The password dialog, floating over every page.
    admin: Admin,
    search: TextField,
    /// Per group of [`GROUPS`]: whether the owner folded it.
    folded: [bool; GROUPS.len()],
}

impl Settings {
    pub(crate) fn new(work: Work, look: Appearance, page: Page) -> Settings {
        Settings {
            page,
            shown: None,
            work,
            accounts: AccountsPage::new(),
            appearance: AppearancePage::new(look),
            wallpaper: WallpaperPage::new(),
            bar: BarPage::new(),
            displays: DisplaysPage::new(),
            compositor: CompositorSection::default(),
            graphics: GraphicsPage::new(),
            sound: SoundPage::new(),
            network: NetworkPage::new(),
            bluetooth: BluetoothPage::new(),
            input: InputPage::new(),
            power: PowerPage::new(),
            fans: FansPage::new(),
            memory: MemoryPage::new(),
            datetime: DateTimePage::new(),
            keybinds: KeybindsPage::new(),
            default_apps: DefaultAppsPage::new(),
            widgets: WidgetsPage::new(),
            plugins: PluginsPage::new(),
            syncthing: SyncthingPage::new(),
            tailscale: TailscalePage::new(),
            music: MusicPage::new(),
            vpn: VpnPage::new(),
            updates: UpdatesPage::new(),
            snapshots: SnapshotsPage::default(),
            startup: StartupPage::new(),
            ai: AiPage::new(),
            about: AboutPage::new(),
            admin: Admin::new(),
            search: TextField::default(),
            folded: [false; GROUPS.len()],
        }
    }

    /// Whether the page is there: one of a plugin needs the plugin.
    fn offers(&self, page: Page) -> bool {
        !page.of_plugin() || self.plugins.has_page(page.slug()) == Some(true)
    }

    fn sidebar(&mut self) -> Element {
        let theme = current_theme();
        self.search.placeholder = tr!("Search settings");
        let search = search_input("settings-search", &mut self.search, "");
        let query = self.search.text.trim().to_owned();
        let mut groups = column().gap(2.0);
        let account = Page::Accounts.matches(&query).then(|| {
            let card = self.accounts.card(self.page == Page::Accounts);
            if card.clicked() {
                self.accounts.open();
                self.page = Page::Accounts;
            }
            card
        });
        let mut found = false;
        for (g, (group, pages)) in GROUPS.iter().enumerate() {
            let shown: Vec<Page> = pages
                .iter()
                .copied()
                .filter(|page| page.matches(&query) && self.offers(*page))
                .collect();
            if shown.is_empty() {
                continue;
            }
            if found {
                groups = groups.child(div().height(8.0));
            }
            found = true;
            // A search shows every match, folded or not.
            let open = !query.is_empty() || !self.folded[g];
            let header = row()
                .id(ElementId::new(&format!("group {group}")))
                .padding_xy(10.0, 8.0)
                .align_center()
                .rounded(theme.style.radius.min(8.0))
                .hover(Visual::background(theme.palette.field))
                .focusable()
                .child(overline(&in_language(group)).grow(1.0))
                .child(ui_icon_muted(
                    if open {
                        UiIcon::ChevronDown
                    } else {
                        UiIcon::ChevronRight
                    },
                    14.0,
                ));
            if header.clicked() && query.is_empty() {
                self.folded[g] = !self.folded[g];
            }
            groups = groups.child(header);
            if !open {
                continue;
            }
            for page in shown {
                let item = sidebar_item_ui_icon(
                    page.slug(),
                    page.glyph(),
                    &in_language(page.title()),
                    self.page == page,
                    "",
                );
                if item.clicked() {
                    self.page = page;
                }
                groups = groups.child(item);
            }
        }
        if !found && account.is_none() {
            groups = groups.child(
                column()
                    .padding(10.0)
                    .child(muted(&tr!("No settings match."))),
            );
        }
        let mut sidebar = column()
            .width(SIDEBAR)
            .full_height()
            .padding(12.0)
            .gap(8.0)
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur())
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .padding_xy(8.0, 6.0)
                    .child(ui_icon(UiIcon::Settings, 20.0))
                    .child(heading(&tr!("Settings"), 3)),
            )
            .child(search);
        if let Some(account) = account {
            sidebar = sidebar.child(account);
        }
        sidebar.child(scroll_y("settings-pages").grow(1.0).child(groups))
    }

    fn content(&mut self, cx: &mut Cx) -> Element {
        let page = self.page;
        let body = match page {
            Page::Accounts => self.accounts.render(&self.work, &mut self.admin),
            Page::Appearance => self.appearance.render(&mut self.admin),
            Page::Wallpaper => self.wallpaper.render(cx, &self.work, self.appearance.look),
            Page::Bar => self.bar.render(),
            Page::Displays => column()
                .gap(24.0)
                .child(self.displays.render(cx, &self.work))
                .child(self.compositor.render()),
            Page::Graphics => self.graphics.render(&self.work),
            Page::Sound => self.sound.render(),
            Page::Network => self.network.render(cx, &self.work),
            Page::Bluetooth => self.bluetooth.render(cx, &self.work),
            Page::Input => self.input.render(cx, &mut self.admin),
            Page::Power => self.power.render(&self.work),
            Page::Fans => self.fans.render(cx, &self.work, &mut self.admin),
            Page::Memory => self.memory.render(cx, &self.work, &mut self.admin),
            Page::Keybinds => self.keybinds.render(&self.work),
            Page::Updates => self.updates.render(&self.work, &mut self.admin),
            Page::Snapshots => self.snapshots.render(&self.work, &mut self.admin),
            Page::Startup => self.startup.render(&mut self.admin),
            Page::Ai => self.ai.render(cx, &self.work, &mut self.admin),
            Page::About => self.about.render(),
            Page::DateTime => self.datetime.render(cx, &self.work, &mut self.admin),
            Page::DefaultApps => self.default_apps.render(),
            Page::Widgets => self.widgets.render(),
            Page::Plugins => {
                let (body, open) = self.plugins.render(&self.work, &mut self.admin);
                if let Some(page) = open.and_then(|name| name.parse().ok()) {
                    self.page = page;
                }
                body
            }
            Page::Syncthing => self.syncthing.render(cx, &self.work),
            Page::Tailscale => self.tailscale.render(cx, &self.work, &mut self.admin),
            Page::Music => self.music.render(cx, &self.work, &mut self.admin),
            Page::Vpn => self.vpn.render(cx, &self.work, &mut self.admin),
        };
        let content = column()
            .padding(28.0)
            .gap(20.0)
            .min_width(CONTENT_MIN)
            .max_width(780.0);
        // The account's picture and name are the title there.
        if page == Page::Accounts {
            return content.child(body);
        }
        content
            .child(
                row()
                    .gap(12.0)
                    .align_center()
                    .child(ui_icon(page.glyph(), 26.0))
                    .child(heading(&in_language(page.title()), 1)),
            )
            .child(muted(&in_language(page.summary())))
            .child(body)
    }

    fn refresh(&mut self) {
        match self.page {
            Page::Accounts => self.accounts.refresh(&self.work),
            Page::Appearance => self.appearance.refresh(&self.work),
            Page::Wallpaper => self.wallpaper.refresh(&self.work),
            Page::Bar => self.bar.refresh(&self.work),
            Page::Displays => {
                self.displays.refresh(&self.work);
                self.compositor.refresh(&self.work);
            }
            Page::Graphics => self.graphics.refresh(&self.work),
            Page::Sound => self.sound.refresh(&self.work),
            Page::Ai => self.ai.refresh(&self.work),
            Page::Network => self.network.refresh(&self.work),
            Page::Bluetooth => self.bluetooth.refresh(&self.work),
            Page::Input => self.input.refresh(&self.work),
            Page::Power => self.power.refresh(&self.work),
            Page::Fans => self.fans.refresh(&self.work),
            Page::Memory => self.memory.refresh(&self.work),
            Page::Keybinds => self.keybinds.refresh(&self.work),
            Page::Updates => self.updates.refresh(&self.work),
            Page::Snapshots => self.snapshots.refresh(&self.work),
            Page::Startup => self.startup.refresh(&self.work),
            Page::About => self.about.refresh(&self.work),
            Page::DateTime => self.datetime.refresh(&self.work),
            Page::DefaultApps => self.default_apps.refresh(&self.work),
            Page::Widgets => self.widgets.refresh(&self.work),
            Page::Plugins => self.plugins.refresh(&self.work),
            Page::Syncthing => self.syncthing.refresh(&self.work),
            Page::Tailscale => self.tailscale.refresh(&self.work),
            Page::Music => self.music.refresh(&self.work),
            Page::Vpn => self.vpn.refresh(&self.work),
        }
    }
}

impl View for Settings {
    fn on_close(&mut self) -> bool {
        self.displays.leave(&self.work);
        true
    }

    fn render(&mut self, cx: &mut Cx) -> Element {
        self.work.waker = cx.waker();
        let theme = self.appearance.look.theme();
        tess_ui::use_theme(cx, theme);
        cx.set_blur_behind(self.appearance.look.see_through());
        self.accounts.poll(&self.work);
        self.appearance.poll(&self.work);
        self.wallpaper.poll(&self.work);
        self.bar.poll(&self.work);
        self.displays.poll(cx, &self.work);
        self.compositor.poll(&self.work);
        self.graphics.poll();
        self.sound.poll(&self.work);
        self.ai.poll(&self.work);
        self.network.poll(&self.work);
        self.bluetooth.poll(&self.work);
        self.input.poll(cx, &self.work);
        self.power.poll(&self.work);
        self.fans.poll(&self.work);
        self.memory.poll(&self.work);
        self.datetime.poll(&self.work);
        self.keybinds.poll();
        self.default_apps.poll(&self.work);
        self.widgets.poll(cx, &self.work);
        self.plugins.poll(&self.work);
        self.syncthing.poll(&self.work);
        self.tailscale.poll(&self.work);
        self.music.poll(&self.work);
        self.vpn.poll(&self.work);
        self.updates.poll(&self.work);
        self.snapshots.poll(&self.work);
        self.startup.poll(&self.work);
        self.about.poll();
        if self.shown.is_none() {
            // The sidebar shows the owner and the pages of plugins on every page.
            self.accounts.refresh(&self.work);
            self.plugins.refresh(&self.work);
        }
        if self.page.of_plugin() && self.plugins.has_page(self.page.slug()) == Some(false) {
            self.page = Page::Plugins;
        }
        if self.shown != Some(self.page) {
            self.shown = Some(self.page);
            self.refresh();
        }
        let page = self.page;
        // The parts are themed in full, but the shell is built outside `ornate` so the window has
        // the theme's canvas instead of its decorative backdrop.
        let sidebar = ornate(|| self.sidebar());
        let content = ornate(|| self.content(cx));
        // Before the password dialog, which it may ask for.
        let question = ornate(|| self.compositor.dialog(&self.work, &mut self.admin));
        let dialog = ornate(|| self.admin.render(cx, &self.work)).or(question);
        let root = app_shell(Some(sidebar), None, content, None, dialog)
            .background(self.appearance.look.window_fill());
        if self.page != page || self.appearance.look.theme() != theme {
            cx.request_redraw();
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Key, MouseButton, Point, Size, Theme, Ui};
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
        click_id(ui, settings, ElementId::new(key));
    }

    fn click_id(ui: &mut Ui, settings: &mut Settings, id: ElementId) {
        click_in(ui, settings, id, SIZE);
    }

    /// Draws a frame and returns the zoom it had.
    fn zoom(ui: &mut Ui, settings: &mut Settings, size: Size) -> f32 {
        struct Probe<'a>(&'a mut Settings, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let root = self.0.render(cx);
                self.1 = cx.zoom();
                root
            }
        }
        let mut probe = Probe(settings, 1.0);
        ui.frame(&mut probe, size, 1.0, 1.0 / 60.0);
        probe.1
    }

    fn click_in(ui: &mut Ui, settings: &mut Settings, id: ElementId, size: Size) {
        for _ in 0..3 {
            ui.frame(settings, size, 1.0, 1.0 / 60.0);
        }
        let zoom = zoom(ui, settings, size);
        let r = ui
            .rect_of(id)
            .unwrap_or_else(|| panic!("no {id:?} on {:?}", settings.page));
        let at = Point::new((r.x + r.width / 2.0) * zoom, (r.y + r.height / 2.0) * zoom);
        assert!(
            at.y < size.height && at.x < size.width,
            "{id:?} is outside the window"
        );
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..3 {
            ui.frame(settings, size, 1.0, 1.0 / 60.0);
        }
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
        // The last page is below the window until groups are folded.
        click(&mut ui, &mut settings, "group Personal");
        click(&mut ui, &mut settings, "group Hardware");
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
    fn a_palette_brings_its_own_accents() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        // Tall enough for the whole page.
        let tall = Size::new(1000.0, 3000.0);
        let mut press = |settings: &mut Settings, id: &str| {
            click_in(&mut ui, settings, ElementId::new(id), tall);
        };
        press(&mut settings, "palette Mono");
        press(&mut settings, "accent Blue");
        let look = settings.appearance.look;
        assert_eq!((look.palette_name(), look.accent_name()), ("Mono", "Blue"));
        press(&mut settings, "palette Theme's own");
        press(&mut settings, "accent Teal");
        let look = settings.appearance.look;
        assert_eq!(
            (look.palette_name(), look.accent_name()),
            ("Theme's own", "Teal")
        );
    }

    #[test]
    fn the_blur_is_chosen() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        let tall = Size::new(1000.0, 3000.0);
        assert_eq!(settings.appearance.blur, tess_bar::Blur::Fast);
        let high = ElementId::new("blur").child(3);
        click_in(&mut ui, &mut settings, high, tall);
        assert_eq!(settings.appearance.blur, tess_bar::Blur::High);
    }

    #[test]
    fn a_bar_mode_is_chosen_and_changed() {
        let mut settings = simulated(Page::Bar);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "bar-mode Bottom taskbar");
        assert_eq!(
            settings.bar.panels.matching_preset(),
            Some(tess_bar::Preset::Windows)
        );
        assert!(ui.rect_of(ElementId::new("taskbar-edge")).is_none());
        // The switch is below the window until the page is scrolled.
        ui.push_event(InputEvent::MouseMoved(Point::new(600.0, 400.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -8.0 });
        frames(&mut ui, &mut settings, 60);
        click(&mut ui, &mut settings, "bar-windows");
        assert_eq!(settings.bar.panels.matching_preset(), None);
        assert!(!settings.bar.panels.windows_in_bar);
    }

    #[test]
    fn the_bar_modes_fit_the_narrowest_page() {
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Bar);
            settings.appearance.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            for _ in 0..3 {
                let size = Size::new(SIDEBAR + CONTENT_MIN, 700.0);
                ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
            }
            for mode in tess_bar::Preset::ALL {
                let id = ElementId::new(&format!("bar-mode {}", mode.label()));
                let tile = ui.rect_of(id).expect("a tile");
                assert!(tile.width >= crate::bar::TILE - 0.5, "{preset:?}: {tile:?}");
                assert!(
                    tile.x + tile.width <= SIDEBAR + CONTENT_MIN - 28.0,
                    "{preset:?}: {tile:?}"
                );
            }
        }
    }

    #[test]
    fn a_switch_on_the_keyboard_and_mouse_page_takes_a_click() {
        let mut settings = simulated(Page::Input);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert_eq!(settings.input.natural_scroll(), Some(false));
        // The switch is below the window until the page is scrolled.
        ui.push_event(InputEvent::MouseMoved(Point::new(600.0, 400.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -8.0 });
        frames(&mut ui, &mut settings, 60);
        click(&mut ui, &mut settings, "input-natural");
        assert_eq!(settings.input.natural_scroll(), Some(true));
    }

    #[test]
    fn groups_fold_and_the_search_finds_pages_by_their_words() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "group Hardware");
        frames(&mut ui, &mut settings, 2);
        assert!(ui.rect_of(ElementId::new("sound")).is_none());
        settings.search.set_text("volume");
        frames(&mut ui, &mut settings, 3);
        assert!(
            ui.rect_of(ElementId::new("sound")).is_some(),
            "a search unfolds"
        );
        assert!(ui.rect_of(ElementId::new("about")).is_none());
        assert!(Page::Displays.matches("Monitor  RESOLUTION"));
        assert!(!Page::Displays.matches("monitor volume"));
    }

    #[test]
    fn displays_are_arranged_by_dragging() {
        let mut settings = simulated(Page::Displays);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 5);
        assert_eq!(settings.displays.positions(), [(0, 0), (2560, 0)]);
        let first = ui.rect_of(ElementId::new("display-map-0")).expect("a tile");
        let second = ui.rect_of(ElementId::new("display-map-1")).expect("a tile");
        let zoom = zoom(&mut ui, &mut settings, SIZE);
        let from = Point::new((first.x + 20.0) * zoom, (first.y + 20.0) * zoom);
        let to = Point::new(from.x + (second.right() - first.x) * zoom, from.y);
        for event in [
            InputEvent::MouseMoved(from),
            InputEvent::MouseDown(MouseButton::Left),
            InputEvent::MouseMoved(to),
            InputEvent::MouseUp(MouseButton::Left),
        ] {
            ui.push_event(event);
            frames(&mut ui, &mut settings, 1);
        }
        frames(&mut ui, &mut settings, 2);
        assert_eq!(settings.displays.positions(), [(1920, 0), (0, 0)]);
    }

    #[test]
    fn an_open_dropdown_floats_over_the_rows_below_it() {
        let mut settings = simulated(Page::Displays);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        let below = ElementId::new("display-0-scale").child(0);
        let before = ui.rect_of(below).expect("the scale dropdown");
        click_id(
            &mut ui,
            &mut settings,
            ElementId::new("display-0-mode").child(0),
        );
        frames(&mut ui, &mut settings, 30);
        assert!(settings.displays.menu_open(), "the mode dropdown opened");
        assert_eq!(ui.rect_of(below), Some(before));
    }

    #[test]
    fn the_opacity_slider_is_there_for_see_through_themes_only() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(ElementId::new("window-opacity")).is_none());
        settings.appearance.look.preset = ThemePreset::Glass;
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(ElementId::new("window-opacity")).is_some());
    }

    #[test]
    fn any_theme_can_be_see_through_or_solid() {
        let tall = Size::new(1000.0, 3000.0);
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Appearance);
            settings.appearance.look.preset = preset;
            let own = settings.appearance.look;
            let mut ui = Ui::new(Theme::dark());
            for wanted in [!own.see_through(), own.see_through()] {
                click_in(&mut ui, &mut settings, ElementId::new("see-through"), tall);
                assert_eq!(settings.appearance.look.see_through(), wanted, "{preset:?}");
            }
            assert_eq!(settings.appearance.look, own);
        }
    }

    #[test]
    fn a_new_icon_set_reaches_the_icons_drawn() {
        let mut settings = simulated(Page::Appearance);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 2);
        for (set, _) in tess_ui::ICON_SETS {
            settings.appearance.look.icons = Some(set);
            frames(&mut ui, &mut settings, 2);
            assert_eq!(current_theme().style.icon_set, set);
        }
    }

    #[test]
    fn pages_are_named_for_the_command_line() {
        for page in Page::ALL {
            assert_eq!(page.slug().parse::<Page>(), Ok(page));
        }
        assert!("nope".parse::<Page>().is_err());
    }

    /// Frames until the page has read its sample data.
    fn wallpapers() -> (Ui, Settings) {
        let mut settings = simulated(Page::Wallpaper);
        let mut ui = Ui::new(Theme::dark());
        while ui.rect_of(ElementId::new("wallpaper-kind")).is_none() {
            frames(&mut ui, &mut settings, 1);
            std::thread::yield_now();
        }
        (ui, settings)
    }

    #[test]
    fn a_wallpaper_of_each_kind_is_chosen() {
        use tess_wallpaper::{Source, scenes::Scene};

        let (mut ui, mut settings) = wallpapers();
        click(&mut ui, &mut settings, "wallpaper dusk");
        let shown = settings.wallpaper.config.all.clone();
        assert_eq!(shown, Source::Preset("dusk".into()));
        let kind = |i: u64| ElementId::new("wallpaper-kind").child(i + 1);
        click_id(&mut ui, &mut settings, kind(1));
        click(&mut ui, &mut settings, "wallpaper-live waves");
        assert_eq!(settings.wallpaper.config.all, Source::Live(Scene::Waves));
        click_id(&mut ui, &mut settings, kind(2));
        settings.wallpaper.search.set_text("crab nebula");
        frames(&mut ui, &mut settings, 3);
        click(&mut ui, &mut settings, "wallpaper-video hubble-heic2607b");
        assert!(settings.wallpaper.config.all.moves());
        click_id(&mut ui, &mut settings, kind(3));
        settings.wallpaper.engine_search.set_text("night");
        frames(&mut ui, &mut settings, 3);
        assert!(
            ui.rect_of(ElementId::new("wallpaper-engine beach"))
                .is_none()
        );
        click(&mut ui, &mut settings, "wallpaper-engine 1155502386");
        let chosen = Source::Engine("1155502386".into());
        // The renderer is asked first, on a thread.
        while settings.wallpaper.config.all != chosen {
            frames(&mut ui, &mut settings, 1);
            std::thread::yield_now();
        }
    }

    #[test]
    fn every_wallpaper_of_wallpaper_engine_is_drawn_and_its_scene_changed() {
        use tess_wallpaper::Source;

        let (mut ui, mut settings) = wallpapers();
        click_id(
            &mut ui,
            &mut settings,
            ElementId::new("wallpaper-kind").child(4u64),
        );
        let library = settings.wallpaper.engine.as_mut().expect("a library");
        let one = library.wallpapers[0].clone();
        for i in 0..15 {
            let mut more = one.clone();
            more.id = format!("more-{i}");
            library.wallpapers.push(more);
        }
        settings.wallpaper.config.all = Source::Engine("beach".into());
        let switch = ElementId::new("wallpaper-property rays");
        while ui.rect_of(switch).is_none() {
            frames(&mut ui, &mut settings, 1);
            std::thread::yield_now();
        }
        for i in 0..15 {
            let id = format!("wallpaper-engine more-{i}");
            assert!(ui.rect_of(ElementId::new(&id)).is_some(), "{id}");
        }
        assert!(settings.wallpaper.config.properties.is_empty());
    }

    #[test]
    fn wallpaper_search_and_ai_page_work_in_simulation() {
        assert!(Page::Wallpaper.matches("wallpaper"));
        assert!(Page::Wallpaper.matches("desktop icons"));
        assert!(Page::Ai.matches("strata"));
        let mut settings = simulated(Page::Ai);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(ElementId::new("ai-model-search")).is_some());
    }

    #[test]
    fn a_local_model_is_found_and_chosen() {
        let mut settings = simulated(Page::Ai);
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(1000.0, 2400.0);
        let compact = ElementId::new("ai-use qwen4-35b-a3b Compact");
        let slow = ElementId::new("ai-use qwen4-35b-a3b UD-Q8_K_XL");
        let family = ElementId::new("ai-family Qwen4-35B-A3B");
        click_in(&mut ui, &mut settings, family, size);
        assert!(ui.rect_of(compact).is_some() && ui.rect_of(slow).is_none());
        click_in(&mut ui, &mut settings, "ai-family-all".into(), size);
        assert!(ui.rect_of(slow).is_none(), "it doesn't suit the computer");
        click_in(&mut ui, &mut settings, family, size);
        assert!(ui.rect_of(compact).is_none(), "the family folds");
        let all = ElementId::new("ai-model-filter").child(2);
        click_in(&mut ui, &mut settings, all, size);
        settings.ai.picker.search.set_text("qwen 4");
        click_in(&mut ui, &mut settings, compact, size);
        assert!(ui.rect_of(slow).is_some(), "a search shows all it finds");
        assert!(settings.admin.asking());
    }

    #[test]
    fn the_model_list_fits_the_narrowest_page() {
        let narrow = Size::new(SIDEBAR + CONTENT_MIN, 700.0);
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Ai);
            settings.appearance.look.preset = preset;
            settings.ai.picker.search.set_text("q");
            let mut ui = Ui::new(Theme::dark());
            for _ in 0..4 {
                ui.frame(&mut settings, narrow, 1.0, 1.0 / 60.0);
            }
            for id in [
                ElementId::new("ai-model-filter"),
                ElementId::new("ai-use qwen4-35b-a3b Compact"),
                ElementId::new("ai-use swift IQ2_XS"),
            ] {
                let at = ui.rect_of(id).unwrap_or_else(|| panic!("no {id:?}"));
                assert!(
                    at.x + at.width <= narrow.width - 20.0,
                    "{preset:?}: {id:?} at {at:?}"
                );
            }
            let search = ui.rect_of(ElementId::new("ai-model-search"));
            assert!(
                search.is_some_and(|r| r.width >= 120.0),
                "{preset:?}: {search:?}"
            );
        }
    }

    #[test]
    fn the_password_dialog_floats_over_the_page_and_runs_the_job() {
        let mut settings = simulated(Page::Ai);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 2);
        let answer = settings.admin.ask("Do a thing.", |_| Ok("done".into()));
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(settings.admin.field()).is_some());
        ui.push_event(InputEvent::Text("secret".into()));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        // The password is checked on a thread, and a frame after that starts the job.
        let start = std::time::Instant::now();
        let outcome = loop {
            frames(&mut ui, &mut settings, 1);
            if let Ok(outcome) = answer.recv_timeout(std::time::Duration::from_millis(5)) {
                break outcome;
            }
            assert!(start.elapsed().as_secs() < 30, "no outcome");
        };
        // Simulation never runs the job.
        assert_eq!(outcome, Ok("Simulated: Do a thing.".into()));
        frames(&mut ui, &mut settings, 2);
        assert!(!settings.admin.asking());
    }

    #[test]
    fn one_bluetooth_adapter_is_chosen_under_advanced() {
        let size = Size::new(SIDEBAR + CONTENT_MIN, 1400.0);
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Bluetooth);
            settings.appearance.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            let choice = ElementId::new("bt-adapter");
            frames(&mut ui, &mut settings, 2);
            assert!(ui.rect_of(choice).is_none(), "folded at first");
            click_in(
                &mut ui,
                &mut settings,
                ElementId::new("bt-advanced").child(1),
                size,
            );
            for _ in 0..60 {
                ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
            }
            let at = ui.rect_of(choice).expect("the adapters");
            assert!(at.x + at.width <= size.width - 20.0, "{preset:?}: {at:?}");
        }
    }

    #[test]
    fn a_headset_has_a_switch_for_its_microphone() {
        let mut settings = simulated(Page::Bluetooth);
        let mut ui = Ui::new(Theme::dark());
        let microphone = |name: &str| format!("bt-microphone /sample/{name}");
        frames(&mut ui, &mut settings, 2);
        assert!(ui.rect_of(ElementId::new(&microphone("Mouse"))).is_none());
        assert!(settings.bluetooth.microphones_off.is_empty());
        click(&mut ui, &mut settings, &microphone("Headphones"));
        assert_eq!(settings.bluetooth.microphones_off.len(), 1);
        click(&mut ui, &mut settings, &microphone("Headphones"));
        assert!(settings.bluetooth.microphones_off.is_empty());
    }

    #[test]
    fn a_secured_network_asks_for_its_passphrase_and_devices_pair() {
        let mut settings = simulated(Page::Network);
        let mut ui = Ui::new(Theme::dark());
        let passphrase = ElementId::new("Join network").child(1);
        frames(&mut ui, &mut settings, 2);
        assert!(ui.rect_of(passphrase).is_none());
        click(&mut ui, &mut settings, "wifi-join /sample/Neighbours");
        assert!(ui.rect_of(passphrase).is_some());

        let mut settings = simulated(Page::Bluetooth);
        click(&mut ui, &mut settings, "bt-pair /sample/Speaker");
        frames(&mut ui, &mut settings, 2);
        assert!(
            ui.rect_of(ElementId::new("bt-remove /sample/Mouse"))
                .is_some()
        );
    }

    #[test]
    fn a_shortcut_changes_and_goes_back() {
        let mut settings = simulated(Page::Keybinds);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "keys-change close");
        click_id(&mut ui, &mut settings, ElementId::new("keys-mods").child(2));
        click(&mut ui, &mut settings, "keys-save");
        assert_eq!(
            settings.keybinds.keys_of("close").as_deref(),
            Some("SUPER + CTRL + Q")
        );
        click(&mut ui, &mut settings, "keys-reset close");
        assert_eq!(
            settings.keybinds.keys_of("close").as_deref(),
            Some("SUPER + Q")
        );
    }

    #[test]
    fn a_default_app_is_chosen_and_one_for_an_ending() {
        let mut settings = simulated(Page::DefaultApps);
        let mut ui = Ui::new(Theme::dark());
        let menu = ElementId::new("app-browser");
        click_id(&mut ui, &mut settings, menu.child(0));
        frames(&mut ui, &mut settings, 30);
        // Below "Not chosen".
        click_id(&mut ui, &mut settings, menu.child(2));
        for mime in ["x-scheme-handler/https", "text/html"] {
            assert_eq!(
                settings.default_apps.chosen(mime).as_deref(),
                Some("Chromium")
            );
        }
        let ending = ElementId::new("app-ending").child(0);
        assert!(ui.rect_of(ending).is_none());
        settings.default_apps.ending.set_text("pdf");
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(ending).is_some());
    }

    #[test]
    fn the_clock_turns_off_and_keeps_its_settings() {
        let mut settings = simulated(Page::Widgets);
        let mut ui = Ui::new(Theme::dark());
        let position = ElementId::new("clock-anchor").child(0);
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(position).is_some());
        click(&mut ui, &mut settings, "widget-clock");
        assert!(ui.rect_of(position).is_none());
        let value = |settings: &Settings, key: &str| settings.widgets.value("clock", key);
        assert_eq!(value(&settings, "enabled").as_deref(), Some("false"));
        assert_eq!(value(&settings, "anchor").as_deref(), Some("top-right"));
        click(&mut ui, &mut settings, "widget-clock");
        assert!(ui.rect_of(position).is_some());
        click_id(
            &mut ui,
            &mut settings,
            ElementId::new("clock-style").child(2),
        );
        assert_eq!(value(&settings, "style").as_deref(), Some("plain"));
    }

    #[test]
    fn the_card_in_the_sidebar_opens_the_accounts() {
        let mut settings = simulated(Page::Sound);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "accounts");
        assert_eq!(settings.page, Page::Accounts);
        assert!(ui.rect_of(ElementId::new("account-avatar")).is_some());
        // The owner can't take their own rights away or delete themselves.
        assert!(ui.rect_of(ElementId::new("account-admin")).is_none());
        assert!(ui.rect_of(ElementId::new("account-delete")).is_none());
        scroll(&mut ui, &mut settings);
        click(&mut ui, &mut settings, "account sam");
        assert_eq!(settings.accounts.shown(), Some("sam"));
        scroll(&mut ui, &mut settings);
        assert!(ui.rect_of(ElementId::new("account-delete")).is_some());
        click(&mut ui, &mut settings, "account-admin");
        assert!(settings.admin.asking());
    }

    #[test]
    fn another_update_channel_needs_the_password() {
        let mut settings = simulated(Page::Updates);
        let mut ui = Ui::new(Theme::dark());
        let nightly = ElementId::new("update-channel").child(2);
        for _ in 0..200 {
            frames(&mut ui, &mut settings, 1);
            if settings.updates.ready() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        click_id(&mut ui, &mut settings, nightly);
        assert!(settings.admin.asking());
    }

    #[test]
    fn a_new_account_needs_a_login_name_and_a_password() {
        let mut settings = simulated(Page::Accounts);
        let mut ui = Ui::new(Theme::dark());
        scroll(&mut ui, &mut settings);
        click(&mut ui, &mut settings, "account-add");
        scroll(&mut ui, &mut settings);
        click(&mut ui, &mut settings, "account-create");
        assert!(!settings.admin.asking());
        settings.accounts.type_new("Robin Bakker", "secret");
        frames(&mut ui, &mut settings, 3);
        assert_eq!(settings.accounts.new_login(), "robin");
        scroll(&mut ui, &mut settings);
        click(&mut ui, &mut settings, "account-create");
        assert!(settings.admin.asking());
    }

    /// Scrolls the page to its end.
    fn scroll(ui: &mut Ui, settings: &mut Settings) {
        frames(ui, settings, 3);
        ui.push_event(InputEvent::MouseMoved(Point::new(600.0, 400.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -40.0 });
        frames(ui, settings, 90);
    }

    #[test]
    fn a_power_profile_is_chosen() {
        let mut settings = simulated(Page::Power);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert!(ui.rect_of(ElementId::new("power-profile")).is_some());
        for wait in ["idle-lock", "idle-battery", "idle-suspend"] {
            assert!(ui.rect_of(ElementId::new(wait).child(0)).is_some());
        }
    }

    #[test]
    fn a_missing_compositor_asks_for_the_password_at_once() {
        let size = Size::new(1000.0, 3600.0);
        let mut settings = simulated(Page::Displays);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        settings.compositor.uninstall();
        let tess = ElementId::new("compositor").child(2);
        click_in(&mut ui, &mut settings, tess, size);
        for _ in 0..60 {
            ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
        }
        let zoom = zoom(&mut ui, &mut settings, size);
        let restart = ui
            .rect_of(ElementId::new("compositor-restart"))
            .expect("button");
        let (x, y) = (
            restart.x + restart.width / 2.0,
            restart.y + restart.height / 2.0,
        );
        ui.push_event(InputEvent::MouseMoved(Point::new(x * zoom, y * zoom)));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
        // Nothing else happens until the owner types.
        assert!(ui.rect_of(settings.admin.field()).is_some());
    }

    #[test]
    fn another_compositor_asks_before_it_closes_the_apps() {
        let size = Size::new(1000.0, 3600.0);
        let mut settings = simulated(Page::Displays);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        let tess = ElementId::new("compositor").child(2);
        click_in(&mut ui, &mut settings, tess, size);
        assert_eq!(settings.compositor.runs(), Some("hyprland"));
        let cancel = ElementId::new("compositor-cancel");
        click_in(&mut ui, &mut settings, cancel, size);
        assert_eq!(settings.compositor.runs(), Some("hyprland"));
        click_in(&mut ui, &mut settings, tess, size);
        let restart = ElementId::new("compositor-restart");
        click_in(&mut ui, &mut settings, restart, size);
        assert_eq!(settings.compositor.runs(), Some("tess-compositor"));
    }

    #[test]
    fn a_graphics_mode_is_chosen() {
        let mut settings = simulated(Page::Graphics);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert_eq!(settings.graphics.mode(), Some(tess_gpu::Choice::Auto));
        // The mode is below the two cards.
        ui.push_event(InputEvent::MouseMoved(Point::new(700.0, 400.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -8.0 });
        frames(&mut ui, &mut settings, 60);
        click_id(&mut ui, &mut settings, ElementId::new("gpu-mode").child(2));
        assert_eq!(settings.graphics.mode(), Some(tess_gpu::Choice::Integrated));
    }

    /// High enough for all of the Fans page.
    const FANS: Size = Size::new(1000.0, 3600.0);

    fn fans(preset: ThemePreset, size: Size) -> (Ui, Settings) {
        let mut settings = simulated(Page::Fans);
        settings.appearance.look.preset = preset;
        let mut ui = Ui::new(Theme::dark());
        for _ in 0..4 {
            ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
        }
        (ui, settings)
    }

    #[test]
    fn every_kind_of_fan_fits_the_narrowest_page() {
        let narrow = Size::new(SIDEBAR + CONTENT_MIN, FANS.height);
        for preset in ThemePreset::ALL {
            let (mut ui, mut settings) = fans(preset, narrow);
            let fits = |ui: &Ui, ids: &[&str]| {
                for id in ids {
                    let at = ui.rect_of(ElementId::new(id));
                    let at = at.unwrap_or_else(|| panic!("{preset:?}: no {id}"));
                    assert!(
                        at.x + at.width <= narrow.width - 20.0 && at.y + at.height <= narrow.height,
                        "{preset:?}: {id} at {at:?}"
                    );
                }
            };
            click_in(&mut ui, &mut settings, "fan-if-add".into(), narrow);
            fits(
                &ui,
                &[
                    "fan-tile board/fan1",
                    "fan-mode",
                    "fan-find",
                    "fan-chart",
                    "fan-curve-remove-1",
                    "fan-combine",
                    "fan-shape Off until hot",
                    "fan-steps",
                    "fan-point-remove",
                    "fan-if-side-0",
                    "fan-if-at-0",
                    "fan-if-remove-0",
                    "fan-slowest",
                    "fan-down",
                    "fan-margin",
                    "fan-limit",
                    "fan-look",
                ],
            );
            click_in(&mut ui, &mut settings, "fan-tile board/fan3".into(), narrow);
            fits(&ui, &["fan-same"]);
        }
    }

    #[test]
    fn a_curve_is_drawn_with_the_mouse() {
        let (mut ui, mut settings) = fans(ThemePreset::ALL[0], FANS);
        let points = |settings: &Settings| -> Vec<(u32, u32)> {
            let fan = settings.fans.config().fan("board/fan2").expect("the fan");
            let points = &fan.curves[0].points;
            points.iter().map(|p| (p.at, p.speed)).collect()
        };
        let start = points(&settings);
        assert_eq!(start, [(20, 0), (60, 45), (70, 70), (80, 100)]);
        let zoom = zoom(&mut ui, &mut settings, FANS);
        let plot = ui.rect_of(ElementId::new("fan-plot")).expect("the plot");
        let place = |at: f32, speed: f32| {
            Point::new(
                (plot.x + (at - 20.0) / 85.0 * plot.width) * zoom,
                (plot.y + (1.0 - speed / 100.0) * plot.height) * zoom,
            )
        };
        let mut play = |settings: &mut Settings, events: &[InputEvent]| {
            for event in events {
                ui.push_event(event.clone());
                ui.frame(settings, FANS, 1.0, 1.0 / 60.0);
            }
            for _ in 0..3 {
                ui.frame(settings, FANS, 1.0, 1.0 / 60.0);
            }
        };
        let (down, up) = (InputEvent::MouseDown, InputEvent::MouseUp);
        let left = MouseButton::Left;
        play(
            &mut settings,
            &[
                InputEvent::MouseMoved(place(60.0, 45.0)),
                down(left),
                InputEvent::MouseMoved(place(50.0, 30.0)),
                up(left),
            ],
        );
        assert_eq!(points(&settings)[1], (50, 30));
        // A point can't pass the next one.
        play(
            &mut settings,
            &[
                InputEvent::MouseMoved(place(50.0, 30.0)),
                down(left),
                InputEvent::MouseMoved(place(95.0, 30.0)),
                up(left),
            ],
        );
        assert_eq!(points(&settings)[1], (69, 30));
        let empty = InputEvent::MouseMoved(place(40.0, 60.0));
        play(&mut settings, &[empty.clone(), down(left), up(left)]);
        assert_eq!(points(&settings)[1], (40, 60));
        let right = MouseButton::Right;
        play(&mut settings, &[empty, down(right), up(right)]);
        assert_eq!(points(&settings)[1], (69, 30));
        // Near the line of the other curve, which selects that one.
        let other = InputEvent::MouseMoved(place(85.0, 74.0));
        let before = points(&settings);
        play(&mut settings, &[other, down(left), up(left)]);
        assert_eq!(points(&settings), before);
    }

    #[test]
    fn a_fan_gets_its_own_temperatures_and_rules() {
        use tess_settings::fans::{Combine, Mode};

        let (mut ui, mut settings) = fans(ThemePreset::ALL[0], FANS);
        let mut press = |settings: &mut Settings, id: ElementId| {
            click_in(&mut ui, settings, id, FANS);
        };
        press(&mut settings, "fan-combine".into());
        press(&mut settings, ElementId::new("fan-combine").child(2));
        press(&mut settings, "fan-curve-add".into());
        press(&mut settings, "fan-if-add".into());
        let fan = settings.fans.config().fan("board/fan2").expect("the fan");
        assert_eq!(fan.combine, Combine::Lowest);
        assert_eq!(fan.curves.len(), 3);
        assert_eq!(fan.curves[2].sensor, "drive");
        assert_eq!(fan.curves[2].conditions.len(), 1);

        press(&mut settings, "fan-tile gpu/fan0".into());
        for (child, mode) in [(3, Mode::Curves), (2, Mode::Fixed), (4, Mode::Same)] {
            press(&mut settings, ElementId::new("fan-mode").child(child));
            let fan = settings.fans.config().fan("gpu/fan0").expect("the fan");
            assert_eq!(fan.mode, mode);
        }
        let mut config = settings.fans.config().clone();
        assert_eq!(config.check(), Ok(()));
        assert_eq!(&config, settings.fans.config());
        assert!(!settings.admin.asking());
        press(&mut settings, "fan-control".into());
        assert!(settings.admin.asking());
    }

    #[test]
    fn memory_changes_ask_for_the_password() {
        for (key, option) in [
            ("memory-compressed", Some(1)),
            ("memory-page-file", Some(1)),
            ("memory-protection", None),
        ] {
            let mut settings = simulated(Page::Memory);
            let mut ui = Ui::new(Theme::dark());
            let id = ElementId::new(key);
            frames(&mut ui, &mut settings, 3);
            ui.push_event(InputEvent::MouseMoved(Point::new(700.0, 400.0)));
            ui.push_event(InputEvent::Scroll { x: 0.0, y: -8.0 });
            frames(&mut ui, &mut settings, 60);
            click_id(&mut ui, &mut settings, option.map_or(id, |_| id.child(0)));
            if let Some(option) = option {
                assert!(!settings.admin.asking(), "{key} only opened");
                frames(&mut ui, &mut settings, 30);
                click_id(&mut ui, &mut settings, id.child(option));
            }
            assert!(settings.admin.asking(), "{key}");
        }
    }

    #[test]
    fn a_time_zone_is_chosen_and_the_hours_change() {
        let size = Size::new(SIDEBAR + CONTENT_MIN, 1400.0);
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::DateTime);
            settings.appearance.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            let tokyo = ElementId::new("zone-Asia/Tokyo");
            click_in(
                &mut ui,
                &mut settings,
                ElementId::new("time-hours").child(2),
                size,
            );
            click_in(&mut ui, &mut settings, ElementId::new("zone-change"), size);
            for _ in 0..30 {
                ui.frame(&mut settings, size, 1.0, 1.0 / 60.0);
            }
            for id in [
                tokyo,
                "time-automatic".into(),
                "time-hours".into(),
                "time-date".into(),
            ] {
                let at = ui
                    .rect_of(id)
                    .unwrap_or_else(|| panic!("{preset:?}: no {id:?}"));
                assert!(at.x + at.width <= size.width - 20.0, "{preset:?}: {at:?}");
            }
            assert!(settings.datetime.twelve_hours(), "{preset:?}");
            assert!(!settings.admin.asking());
            click_in(&mut ui, &mut settings, tokyo, size);
            assert!(settings.admin.asking(), "{preset:?}");
        }
    }

    /// Frames until `done`.
    fn until(ui: &mut Ui, settings: &mut Settings, done: impl Fn(&Ui, &Settings) -> bool) {
        let start = std::time::Instant::now();
        while !done(ui, settings) {
            assert!(start.elapsed().as_secs() < 5, "it never happened");
            frames(ui, settings, 1);
            std::thread::yield_now();
        }
    }

    #[test]
    fn removing_a_plugin_takes_its_page_along_and_installing_brings_it_back() {
        let mut settings = simulated(Page::Plugins);
        let mut ui = Ui::new(Theme::dark());
        settings.search.set_text("syncthing");
        for (button, there) in [("remove", false), ("install", true)] {
            click(
                &mut ui,
                &mut settings,
                &format!("plugin-{button}-syncthing"),
            );
            assert!(settings.admin.asking(), "{button} needs the password");
            ui.push_event(InputEvent::Text("secret".into()));
            ui.push_event(InputEvent::KeyDown {
                key: Key::Enter,
                repeat: false,
            });
            until(&mut ui, &mut settings, |_, settings| {
                settings.offers(Page::Syncthing) == there
            });
            frames(&mut ui, &mut settings, 3);
            let entry = ui.rect_of(ElementId::new("syncthing"));
            assert_eq!(entry.is_some(), there);
        }
        click(&mut ui, &mut settings, "plugin-open-syncthing");
        assert_eq!(settings.page, Page::Syncthing);
    }

    #[test]
    fn the_page_of_a_plugin_that_is_missing_leads_to_the_plugins() {
        let mut settings = simulated(Page::Plugins);
        let mut ui = Ui::new(Theme::dark());
        click(&mut ui, &mut settings, "plugin-switch-syncthing");
        frames(&mut ui, &mut settings, 3);
        assert!(settings.offers(Page::Syncthing), "off is still installed");
        click(&mut ui, &mut settings, "plugin-remove-syncthing");
        ui.push_event(InputEvent::Text("secret".into()));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        until(&mut ui, &mut settings, |_, s| !s.offers(Page::Syncthing));
        settings.page = Page::Syncthing;
        frames(&mut ui, &mut settings, 1);
        assert_eq!(settings.page, Page::Plugins);
    }

    #[test]
    fn every_syncthing_screen_draws_and_fits_the_narrowest_page() {
        let narrow = Size::new(SIDEBAR + CONTENT_MIN, 700.0);
        for preset in ThemePreset::ALL {
            let mut settings = simulated(Page::Syncthing);
            settings.appearance.look.preset = preset;
            let mut ui = Ui::new(Theme::dark());
            let mut number = 0;
            loop {
                let more = {
                    let Settings {
                        syncthing, work, ..
                    } = &mut settings;
                    syncthing.open_screen(work, number)
                };
                for _ in 0..3 {
                    ui.frame(&mut settings, narrow, 1.0, 1.0 / 60.0);
                }
                for id in [
                    "st-save",
                    "st-cancel",
                    "st-remove",
                    "st-folder-choose",
                    "st-report",
                    "st-api-key",
                    "st-restore",
                    "st-add-device",
                    "st-resume-folders",
                    "st-pause-folders",
                    "st-details folder photo-album",
                    "st-versions photo-album",
                    "st-listeners",
                    "st-options",
                ] {
                    if let Some(at) = ui.rect_of(ElementId::new(id)) {
                        assert!(
                            at.x + at.width <= narrow.width - 20.0,
                            "{preset:?}, screen {number}: {id} at {at:?}"
                        );
                    }
                }
                if !more {
                    break;
                }
                number += 1;
            }
            assert_eq!(number, 40);
        }
    }

    #[test]
    fn a_syncthing_folder_is_added_and_an_offer_is_ignored() {
        use g1::llm::JsonValue;

        let mut settings = simulated(Page::Syncthing);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        let folders = |settings: &Settings| {
            let folders = settings.syncthing.config().get("folders");
            folders.map_or(0, |folders| folders.items().len())
        };
        let before = folders(&settings);
        let offer = settings.syncthing.offer();
        let (accept, ignore) = (format!("st-accept {offer}"), format!("st-ignore {offer}"));
        click(&mut ui, &mut settings, &accept);
        assert!(!settings.syncthing.at_home());
        click(&mut ui, &mut settings, "st-cancel");
        assert!(settings.syncthing.at_home());
        click(&mut ui, &mut settings, &accept);
        settings.syncthing.fill("path", "~/Music");
        click(&mut ui, &mut settings, "st-save");
        assert!(settings.syncthing.at_home());
        assert_eq!(folders(&settings), before + 1);
        frames(&mut ui, &mut settings, 2);
        assert!(ui.rect_of(ElementId::new(&ignore)).is_none());

        let mut settings = simulated(Page::Syncthing);
        click(&mut ui, &mut settings, &ignore);
        frames(&mut ui, &mut settings, 2);
        assert!(ui.rect_of(ElementId::new(&ignore)).is_none());
        let devices = settings.syncthing.config().get("devices").cloned();
        let ignored = devices.unwrap_or_default().items().iter().any(|device| {
            let folders = device.get("ignoredFolders").map(JsonValue::items);
            folders.is_some_and(|folders| !folders.is_empty())
        });
        assert!(ignored);
        assert_eq!(folders(&settings), before);
    }

    #[test]
    fn a_vpn_connects_and_one_is_added_from_its_text() {
        let mut settings = simulated(Page::Vpn);
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut settings, 3);
        assert!(!settings.vpn.connected("work"));
        click(&mut ui, &mut settings, "vpn-switch work");
        assert!(settings.vpn.connected("work"));
        click(&mut ui, &mut settings, "vpn-add");
        click(&mut ui, &mut settings, "vpn-save");
        assert!(!settings.admin.asking(), "nothing to add yet");
        let config = "[Interface]\nPrivateKey = a\n[Peer]\nPublicKey = b\nEndpoint = c:1\nAllowedIPs = 0.0.0.0/0\n";
        settings.vpn.type_in("School", config);
        click(&mut ui, &mut settings, "vpn-save");
        assert!(settings.admin.asking());
    }

    #[test]
    fn the_vpn_and_plugin_pages_fit_the_narrowest_page() {
        let narrow = Size::new(SIDEBAR + CONTENT_MIN, 700.0);
        for preset in ThemePreset::ALL {
            for (page, ids) in [
                (
                    Page::Vpn,
                    ["vpn-switch home", "vpn-remove work", "vpn-startup home"],
                ),
                (Page::Tailscale, ["ts-send laptop", "ts-share", "ts-admin"]),
                (
                    Page::Music,
                    ["music-place", "music-install", "music-connect"],
                ),
            ] {
                let mut settings = simulated(page);
                settings.appearance.look.preset = preset;
                let mut ui = Ui::new(Theme::dark());
                for _ in 0..4 {
                    ui.frame(&mut settings, narrow, 1.0, 1.0 / 60.0);
                }
                for id in ids {
                    let at = ui.rect_of(ElementId::new(id));
                    let at = at.unwrap_or_else(|| panic!("no {id} on {page:?}"));
                    assert!(
                        at.x + at.width <= narrow.width - 20.0,
                        "{preset:?}: {id} at {at:?}"
                    );
                }
            }
        }
    }
}
