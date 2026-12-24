//! Application state and navigation catalog for `example-uic`.

use g1::ui::{Action, Color, TextField, store};
use g1::uic::{
    Density, Hue, IconSet, Mode, Motion, Palette, SCHEMES, Scheme, Seed, TableState, TextArea,
    ThemePreset, Toasts, UicTheme,
};

pub(crate) const ACT_OPEN_PALETTE: Action = Action::new(1);
pub(crate) const ACT_CLOSE_MODAL: Action = Action::new(2);
pub(crate) const ACT_CLOSE_DRAWER: Action = Action::new(3);
pub(crate) const ACT_TOGGLE_MODE: Action = Action::new(4);

pub(crate) const NAV: &[(&str, &str)] = &[
    ("Getting Started", "Introduction"),
    ("Getting Started", "Installation"),
    ("Getting Started", "Theming"),
    ("Foundations", "Icons"),
    ("Foundations", "Typography"),
    ("Components", "Button"),
    ("Components", "Badge"),
    ("Components", "Avatar"),
    ("Components", "Card"),
    ("Components", "Alert"),
    ("Components", "Checkbox"),
    ("Components", "Switch"),
    ("Components", "Slider"),
    ("Components", "Select"),
    ("Components", "Radio Group"),
    ("Components", "Number Stepper"),
    ("Components", "Text Field"),
    ("Components", "Text Area"),
    ("Components", "Toggle Group"),
    ("Components", "Tabs"),
    ("Components", "Accordion"),
    ("Components", "Stepper"),
    ("Components", "Breadcrumb"),
    ("Components", "Tooltip"),
    ("Components", "Popover Menu"),
    ("Components", "Dialog"),
    ("Components", "Drawer"),
    ("Components", "Command Palette"),
    ("Components", "Table"),
    ("Components", "Tree View"),
    ("Components", "Timeline"),
    ("Components", "Skeleton"),
    ("Components", "Code Block"),
    ("Components", "Markdown"),
    ("Components", "Diff & Logs"),
    ("Components", "Sparkline & Color"),
    ("Components", "Notification"),
    ("Components", "Charts"),
    ("Layouts", "Layouts"),
    ("Rendering", "Shaders"),
    ("Platform", "Storage"),
    ("Platform", "Translation"),
    ("Showcase", "Mail"),
    ("Showcase", "Flair"),
];

pub(crate) const SCALES: [f32; 8] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

pub(crate) const MOTIONS: [Motion; 3] = [Motion::Off, Motion::Subtle, Motion::Fluid];

pub(crate) const SWATCHES: [Color; 8] = [
    Color::hex(0x2478ef),
    Color::hex(0x893de4),
    Color::hex(0x2caa51),
    Color::hex(0x00958c),
    Color::hex(0xee9c09),
    Color::hex(0xef711b),
    Color::hex(0xf04888),
    Color::hex(0xe73535),
];

/// What the saved theme was made of, to notice a change.
type ThemeSig = (
    usize,
    bool,
    usize,
    bool,
    u32,
    u8,
    usize,
    usize,
    usize,
    Option<Hue>,
);

pub(crate) struct Demo {
    pub(crate) page: usize,
    pub(crate) preset_idx: usize,
    pub(crate) mode: Mode,
    pub(crate) seed_idx: usize,
    /// The color scheme in `SCHEMES`, from 1; 0 keeps the theme's own colors.
    pub(crate) scheme_idx: usize,
    /// The scheme's accent, or its own choice.
    pub(crate) hue: Option<Hue>,
    pub(crate) custom_radius: bool,
    pub(crate) radius: f32,
    pub(crate) density: Density,
    pub(crate) scale_idx: usize,
    pub(crate) motion_idx: usize,
    pub(crate) icon_set_idx: usize,
    pub(crate) icon_set_open: bool,
    pub(crate) window_backdrop: bool,
    pub(crate) tabs: [usize; 80],
    pub(crate) palette_open: bool,
    pub(crate) theme_menu_open: bool,
    pub(crate) scheme_menu_open: bool,
    pub(crate) seed_menu_open: bool,
    pub(crate) palette_query: TextField,
    pub(crate) modal_open: bool,
    pub(crate) alert_open: bool,
    pub(crate) drawer_open: bool,
    pub(crate) toasts: Toasts,
    pub(crate) btn_clicks: u32,
    pub(crate) chips: [bool; 3],
    pub(crate) check_a: bool,
    pub(crate) check_b: bool,
    pub(crate) switch_a: bool,
    pub(crate) switch_b: bool,
    pub(crate) slider_val: f32,
    pub(crate) select_idx: usize,
    pub(crate) select_open: bool,
    pub(crate) radio_idx: usize,
    pub(crate) stepper_val: i64,
    pub(crate) name_field: TextField,
    pub(crate) search_field: TextField,
    pub(crate) icon_search: TextField,
    pub(crate) notes: TextArea,
    pub(crate) toggles: [bool; 3],
    pub(crate) demo_tab: usize,
    pub(crate) demo_seg: usize,
    pub(crate) acc_a: bool,
    pub(crate) acc_b: bool,
    pub(crate) step: usize,
    pub(crate) pag_page: usize,
    pub(crate) sb_item: usize,
    pub(crate) last_menu: &'static str,
    pub(crate) tree_root: bool,
    pub(crate) tree_src: bool,
    pub(crate) tree_sel: usize,
    pub(crate) log_filter: usize,
    pub(crate) swatch_idx: usize,
    pub(crate) notif: [bool; 2],
    pub(crate) files: TableState,
    pub(crate) last_file: Option<usize>,
    pub(crate) split: f32,
    pub(crate) split_side: f32,
    pub(crate) chart_style: usize,
    pub(crate) chart_pick: Option<usize>,
    pub(crate) md_item: usize,
    pub(crate) mail_folder: usize,
    pub(crate) mail_sel: usize,
    pub(crate) mail_query: TextField,
    pub(crate) mail_starred: [bool; 4],
    pub(crate) mail_reply: TextArea,
    pub(crate) mail_sent: bool,
    pub(crate) shader_intensity: f32,
    pub(crate) storage_note: TextField,
    pub(crate) language: usize,
    pub(crate) file_count: i64,
    pub(crate) file_page: usize,
    pub(crate) i18n_tab: usize,
    pub(crate) storage_loaded: bool,
    pub(crate) visits: i64,
    pub(crate) opens: i64,
    pub(crate) saved_sig: ThemeSig,
}

impl Default for Demo {
    fn default() -> Demo {
        Demo {
            page: 0,
            preset_idx: 1, // Office
            mode: Mode::Dark,
            seed_idx: 0, // Original
            scheme_idx: 0,
            hue: None,
            custom_radius: false,
            radius: 6.0,
            density: Density::Default,
            scale_idx: 2,    // 100%
            motion_idx: 1,   // Subtle
            icon_set_idx: 0, // Theme default
            icon_set_open: false,
            window_backdrop: true,
            tabs: [0; 80],
            palette_open: false,
            theme_menu_open: false,
            scheme_menu_open: false,
            seed_menu_open: false,
            palette_query: TextField::new("").with_placeholder("Jump to page or action..."),
            modal_open: false,
            alert_open: false,
            drawer_open: false,
            toasts: Toasts::default(),
            btn_clicks: 0,
            chips: [true, true, true],
            check_a: true,
            check_b: false,
            switch_a: true,
            switch_b: false,
            slider_val: 62.0,
            select_idx: 0,
            select_open: false,
            radio_idx: 0,
            stepper_val: 4,
            name_field: TextField::new("goosestack").with_placeholder("Project name"),
            search_field: TextField::new("").with_placeholder("Search components..."),
            icon_search: TextField::new("").with_placeholder("Search icons..."),
            notes: TextArea::new(
                "g1-uic wraps g1-ui with 18 peer themes.\nTry Ctrl+A, Ctrl+C, Ctrl+V, or Enter.",
            )
            .with_placeholder("Write a note..."),
            toggles: [true, false, true],
            demo_tab: 0,
            demo_seg: 1,
            acc_a: true,
            acc_b: false,
            step: 1,
            pag_page: 1,
            sb_item: 0,
            last_menu: "None",
            tree_root: true,
            tree_src: true,
            tree_sel: 2,
            log_filter: 0,
            swatch_idx: 0,
            notif: [true, true],
            files: TableState::default(),
            last_file: None,
            split: 0.38,
            split_side: 0.6,
            chart_style: 0,
            chart_pick: None,
            md_item: 0,
            mail_folder: 0,
            mail_sel: 0,
            mail_query: TextField::new("").with_placeholder("Filter mail..."),
            mail_starred: [true, false, false, false],
            mail_reply: TextArea::new("").with_placeholder("Write a quick reply..."),
            mail_sent: false,
            shader_intensity: 0.72,
            language: 0,
            file_count: 3,
            file_page: 0,
            i18n_tab: 0,
            storage_note: TextField::new("")
                .with_placeholder("Saved automatically to local storage..."),
            storage_loaded: false,
            visits: 0,
            opens: 0,
            saved_sig: (1, true, 0, false, 6, 1, 2, 1, 0, None),
        }
    }
}

impl Demo {
    pub(crate) fn preset(&self) -> ThemePreset {
        ThemePreset::ALL[self.preset_idx % ThemePreset::ALL.len()]
    }

    pub(crate) fn seed(&self) -> Seed {
        Seed::ALL[self.seed_idx % Seed::ALL.len()]
    }

    pub(crate) fn scheme(&self) -> Option<&'static Scheme> {
        SCHEMES.get(self.scheme_idx.checked_sub(1)?)
    }

    /// The colors of the theme without a scheme.
    pub(crate) fn own_palette(&self) -> Palette {
        UicTheme::preset(self.preset(), self.mode, self.seed()).palette
    }

    /// Wears the scheme at `idx`, with the accent it comes with.
    pub(crate) fn choose_scheme(&mut self, idx: usize) {
        self.scheme_idx = idx;
        self.hue = None;
    }

    pub(crate) fn close_menus(&mut self) {
        self.theme_menu_open = false;
        self.scheme_menu_open = false;
        self.seed_menu_open = false;
    }

    /// The accents to choose from, each with its name and color: the scheme's hues, or the seed
    /// colors without a scheme.
    pub(crate) fn accents(&self, own: Color) -> Vec<(&'static str, Color)> {
        match self.scheme() {
            Some(scheme) => {
                let colors = scheme.colors(self.mode);
                let hues = scheme.hues().into_iter();
                hues.map(|hue| (hue.name(), colors.hue(hue))).collect()
            }
            None => Seed::ALL
                .iter()
                .map(|seed| (seed.name(), seed.color().unwrap_or(own)))
                .collect(),
        }
    }

    /// Which of [`Demo::accents`] is in use.
    pub(crate) fn accent_idx(&self) -> usize {
        match self.scheme() {
            Some(scheme) => {
                let hue = self.hue.unwrap_or(scheme.accent);
                scheme.hues().iter().position(|&h| h == hue).unwrap_or(0)
            }
            None => self.seed_idx,
        }
    }

    pub(crate) fn choose_accent(&mut self, idx: usize) {
        match self.scheme() {
            Some(scheme) => self.hue = scheme.hues().get(idx).copied(),
            None => self.seed_idx = idx,
        }
    }

    pub(crate) fn scale(&self) -> f32 {
        SCALES[self.scale_idx.min(SCALES.len() - 1)]
    }

    pub(crate) fn build_theme(&self) -> UicTheme {
        let mut t = match self.scheme() {
            Some(scheme) => UicTheme::preset(self.preset(), self.mode, Seed::Original)
                .with_scheme(scheme, self.hue),
            None => UicTheme::preset(self.preset(), self.mode, self.seed()),
        };
        t = t
            .with_density(self.density)
            .with_scale(self.scale())
            .with_motion(MOTIONS[self.motion_idx.min(2)]);
        if self.custom_radius {
            t = t.with_radius(self.radius);
        }
        if let Some(set) = match self.icon_set_idx {
            1 => Some(IconSet::Lucide),
            2 => Some(IconSet::Thin),
            3 => Some(IconSet::Bold),
            4 => Some(IconSet::Filled),
            5 => Some(IconSet::Pixel),
            6 => Some(IconSet::Phosphor),
            7 => Some(IconSet::Heroicons),
            8 => Some(IconSet::Bootstrap),
            9 => Some(IconSet::Octicons),
            _ => None,
        } {
            t = t.with_icon_set(set);
        }
        t
    }

    fn theme_sig(&self) -> ThemeSig {
        let dens = match self.density {
            Density::Compact => 0,
            Density::Default => 1,
            Density::Comfortable => 2,
        };
        (
            self.preset_idx,
            self.mode.is_dark(),
            self.seed_idx,
            self.custom_radius,
            self.radius.round().max(0.0) as u32,
            dens,
            self.scale_idx,
            self.motion_idx,
            self.scheme_idx,
            self.hue,
        )
    }

    pub(crate) fn ensure_loaded(&mut self) {
        if self.storage_loaded {
            return;
        }
        self.storage_loaded = true;
        let local = store::local();
        let session = store::session();
        if let Some(name) = local.get("docs.theme")
            && let Some(pos) = ThemePreset::ALL.iter().position(|p| p.name() == name)
        {
            self.preset_idx = pos;
        }
        if local.has("docs.dark") {
            self.mode = if local.get_bool("docs.dark", true) {
                Mode::Dark
            } else {
                Mode::Light
            };
        }
        if let Some(name) = local.get("docs.seed")
            && let Some(pos) = Seed::ALL.iter().position(|s| s.name() == name)
        {
            self.seed_idx = pos;
        }
        if let Some(name) = local.get("docs.scheme")
            && let Some(pos) = SCHEMES.iter().position(|s| s.name == name)
        {
            self.scheme_idx = pos + 1;
            self.hue = local.get("docs.hue").and_then(|name| Hue::from_name(&name));
        }
        if local.has("docs.radius") {
            self.custom_radius = true;
            self.radius = local.get_f64("docs.radius", 6.0) as f32;
        }
        self.density = match local.get_i64("docs.density", 1) {
            0 => Density::Compact,
            2 => Density::Comfortable,
            _ => Density::Default,
        };
        let scale_idx = local.get_i64("docs.ui_scale", 2);
        self.scale_idx = usize::try_from(scale_idx).map_or(2, |i| i.min(SCALES.len() - 1));
        let motion_idx = local.get_i64("docs.motion", 1);
        self.motion_idx = usize::try_from(motion_idx).map_or(1, |i| i.min(2));
        self.storage_note.set_text(local.get_or("docs.note", ""));
        self.visits = local.get_i64("docs.visits", 0) + 1;
        local.set_i64("docs.visits", self.visits);
        self.opens = session.get_i64("docs.opens", 0) + 1;
        session.set_i64("docs.opens", self.opens);
        self.saved_sig = self.theme_sig();
    }

    pub(crate) fn sync_saved_theme(&mut self) {
        let sig = self.theme_sig();
        if sig == self.saved_sig {
            return;
        }
        self.saved_sig = sig;
        let local = store::local();
        local.set("docs.theme", self.preset().name());
        local.set_bool("docs.dark", self.mode.is_dark());
        local.set("docs.seed", self.seed().name());
        match self.scheme() {
            Some(scheme) => local.set("docs.scheme", scheme.name),
            None => local.remove("docs.scheme"),
        };
        match self.hue {
            Some(hue) => local.set("docs.hue", hue.name()),
            None => local.remove("docs.hue"),
        };
        if self.custom_radius {
            local.set_f64("docs.radius", f64::from(self.radius));
        } else {
            local.remove("docs.radius");
        }
        local.set_i64("docs.density", i64::from(sig.5));
        local.set_i64("docs.ui_scale", sig.6 as i64);
        local.set_i64("docs.motion", sig.7 as i64);
    }
}
