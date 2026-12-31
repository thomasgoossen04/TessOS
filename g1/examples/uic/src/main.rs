//! Interactive documentation and component gallery for `g1-uic`.
//!
//! Run `cargo run -p example-uic` to open the desktop app, or pass `--sync-gallery` to refresh the
//! standalone HTML reference (`examples/uic/gallery.html`) from `crates/uic/themes.json`.
#![allow(clippy::print_stdout)]

mod doc;
mod pages_basic;
mod pages_chart;
mod pages_data;
mod pages_flair;
mod pages_input;
mod pages_nav;
mod shaders;
mod state;

use std::io::Write as _;
use std::path::Path;

use g1::ui::{
    Action, AppOptions, Color, Cx, Element, Justify, Key, View, Visual, WindowOptions, column, div,
    label, row, run, scroll_y,
};
use g1::uic::{
    Hue, LucideIcon, Mode, Palette, SCHEMES, Scheme, Seed, Size, ThemePreset, Tone, UicTheme,
    Variant, alert_dialog, app_shell, apply_theme, badge, body_text, btn, btn_primary,
    command_palette, current_theme, dialog_card, drawer, icon_button, icon_muted, icon_styled, kbd,
    kv_row, kv_text, modal_backdrop, ornate, overline, presence, separator, sidebar_item,
    toast_layer, tone_text, topbar,
};

use state::{
    ACT_CLOSE_DRAWER, ACT_CLOSE_MODAL, ACT_OPEN_PALETTE, ACT_TOGGLE_MODE, Demo, NAV, SCALES,
};

const THEMES: &str = include_str!("../../../crates/uic/themes.json");
const START: &str = r#"<script type="application/json" id="defaults">"#;

fn gallery_with_themes(html: &str) -> String {
    let (before, rest) = html.split_once(START).expect("gallery theme data");
    let (_, after) = rest.split_once("</script>").expect("end of theme data");
    let themes = THEMES.trim().replace('<', "\\u003c");
    format!("{before}{START}{themes}</script>{after}")
}

fn sync_gallery() -> std::io::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("gallery.html");
    let html = std::fs::read_to_string(&path)?;
    let updated = gallery_with_themes(&html);
    if html != updated {
        std::fs::write(&path, updated)?;
    }
    println!("Synced {}.", path.display());
    Ok(())
}

/// The pages as the sidebar lists them: groups in the order of `NAV`, titles in each by the alphabet.
fn sidebar_order() -> Vec<usize> {
    static ORDER: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    let sorted = || {
        let group_start = |i: usize| NAV.iter().position(|page| page.0 == NAV[i].0);
        let mut order: Vec<usize> = (0..NAV.len()).collect();
        order.sort_by_cached_key(|&i| (group_start(i), NAV[i].1.to_lowercase()));
        order
    };
    ORDER.get_or_init(sorted).clone()
}

/// A scheme at a glance: its background, panel and text, and four of its colors.
pub(crate) fn scheme_strip(own: &Palette, scheme: Option<&Scheme>, mode: Mode) -> Element {
    let shown = scheme.map_or(
        [
            own.canvas,
            own.surface,
            own.text,
            own.accent,
            own.success,
            own.warning,
            own.danger,
        ],
        |scheme| {
            let c = scheme.colors(mode);
            let accent = c.hue(scheme.accent);
            [
                c.canvas, c.surface, c.text, accent, c.green, c.yellow, c.red,
            ]
        },
    );
    let mut strip = row()
        .border(1.0, current_theme().palette.border)
        .rounded(3.0)
        .clip()
        .shrink(0.0);
    for color in shown {
        strip = strip.child(div().size(9.0, 14.0).background(color));
    }
    strip
}

#[derive(Default)]
struct DocsApp {
    d: Demo,
}

impl DocsApp {
    fn sidebar(&mut self) -> Element {
        let t = current_theme();
        let header = row()
            .align_center()
            .gap(6.0)
            .child(
                label("g1 uic")
                    .font(t.style.heading_font)
                    .text_size(15.0)
                    .nowrap(),
            )
            .child(badge("v0.1", Tone::Accent));

        let mut nav = column().gap(2.0);
        let mut last_group = "";
        for i in sidebar_order() {
            let (group, title) = NAV[i];
            if group != last_group {
                if !last_group.is_empty() {
                    nav = nav.child(div().height(10.0));
                }
                nav = nav.child(column().padding_xy(10.0, 4.0).child(overline(group)));
                last_group = group;
            }
            let item = sidebar_item(&format!("nav-{i}"), title, self.d.page == i, "");
            if item.clicked() {
                self.d.page = i;
            }
            nav = nav.child(item);
        }

        column()
            .width(236.0)
            .full_height()
            .padding(14.0)
            .gap(10.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .child(header)
            .child(separator())
            .child(scroll_y("docs-nav").grow(1.0).child(nav))
    }

    fn header_bar(&mut self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);
        let (_, title) = NAV[self.d.page.min(NAV.len() - 1)];

        let theme_btn = row()
            .id("topbar-theme-btn")
            .height(30.0)
            .padding_xy(10.0, 0.0)
            .gap(8.0)
            .align_center()
            .background(p.field)
            .border(
                bw,
                if self.d.theme_menu_open {
                    p.accent
                } else {
                    p.border
                },
            )
            .rounded(t.style.radius)
            .hover(Visual::background(t.control_fill()))
            .focusable()
            .child(icon_muted(LucideIcon::Palette, 13.0))
            .child(label(self.d.preset().name()).text_size(12.5).nowrap())
            .child(icon_muted(
                if self.d.theme_menu_open {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                },
                13.0,
            ));
        if theme_btn.clicked() {
            let open = !self.d.theme_menu_open;
            self.d.close_menus();
            self.d.theme_menu_open = open;
        }

        let scheme = self.d.scheme();
        let scheme_btn = row()
            .id("topbar-scheme-btn")
            .height(30.0)
            .padding_xy(10.0, 0.0)
            .gap(8.0)
            .align_center()
            .background(p.field)
            .border(
                bw,
                if self.d.scheme_menu_open {
                    p.accent
                } else {
                    p.border
                },
            )
            .rounded(t.style.radius)
            .hover(Visual::background(t.control_fill()))
            .focusable()
            .child(icon_muted(LucideIcon::Palette, 13.0))
            .child(
                label(scheme.map_or("Theme's own", |s| s.name))
                    .text_size(12.5)
                    .nowrap(),
            )
            .child(icon_muted(
                if self.d.scheme_menu_open {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                },
                13.0,
            ));
        if scheme_btn.clicked() {
            let open = !self.d.scheme_menu_open;
            self.d.close_menus();
            self.d.scheme_menu_open = open;
        }

        let accents = self.d.accents(p.accent);
        let (accent_name, swatch) = accents[self.d.accent_idx().min(accents.len() - 1)];
        let seed_btn = row()
            .id("topbar-seed-btn")
            .height(30.0)
            .padding_xy(10.0, 0.0)
            .gap(8.0)
            .align_center()
            .background(p.field)
            .border(
                bw,
                if self.d.seed_menu_open {
                    p.accent
                } else {
                    p.border
                },
            )
            .rounded(t.style.radius)
            .hover(Visual::background(t.control_fill()))
            .focusable()
            .child(
                div()
                    .size(10.0, 10.0)
                    .rounded(999.0)
                    .background(swatch)
                    .border(1.0, Color::rgba(0.0, 0.0, 0.0, 0.25))
                    .shrink(0.0),
            )
            .child(label(accent_name).text_size(12.5).nowrap())
            .child(icon_muted(
                if self.d.seed_menu_open {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                },
                13.0,
            ));
        if seed_btn.clicked() {
            let open = !self.d.seed_menu_open;
            self.d.close_menus();
            self.d.seed_menu_open = open;
        }

        let mode_label = match self.d.mode {
            Mode::Dark => "Light",
            Mode::Light => "Dark",
        };
        let search_btn = row()
            .id("topbar-search-btn")
            .height(30.0)
            .padding_xy(10.0, 0.0)
            .gap(8.0)
            .align_center()
            .background(p.field)
            .border(bw, p.border)
            .rounded(t.style.radius)
            .hover(Visual::background(t.control_fill()))
            .focusable()
            .on_click(ACT_OPEN_PALETTE)
            .child(icon_muted(LucideIcon::Search, 13.0))
            .child(kbd("Ctrl+K"));

        let smaller = icon_button("zoom-out", LucideIcon::Minus, Variant::Outline, Size::Sm)
            .disabled(self.d.scale_idx == 0);
        if smaller.clicked() {
            self.d.scale_idx = self.d.scale_idx.saturating_sub(1);
        }
        let larger = icon_button("zoom-in", LucideIcon::Plus, Variant::Outline, Size::Sm)
            .disabled(self.d.scale_idx + 1 >= SCALES.len());
        if larger.clicked() {
            self.d.scale_idx = (self.d.scale_idx + 1).min(SCALES.len() - 1);
        }
        let zoom = row()
            .gap(4.0)
            .align_center()
            .child(smaller)
            .child(
                label(format!("{:.0}%", self.d.scale() * 100.0))
                    .width(38.0)
                    .text_size(12.0)
                    .nowrap(),
            )
            .child(larger);

        let tools = row()
            .gap(8.0)
            .align_center()
            .child(theme_btn)
            .child(scheme_btn)
            .child(seed_btn)
            .child(zoom)
            .child(btn(mode_label, Variant::Outline, Size::Sm).on_click(ACT_TOGGLE_MODE))
            .child(search_btn);
        topbar(title, "", Some(tools))
    }

    fn current_page(&mut self) -> Element {
        let d = &mut self.d;
        match d.page {
            0 => pages_basic::introduction(),
            1 => pages_basic::installation(),
            2 => pages_basic::theming(d),
            3 => pages_basic::icons_page(d),
            4 => pages_basic::typography_page(d),
            5 => pages_basic::button_page(d),
            6 => pages_basic::badge_page(d),
            7 => pages_basic::avatar_page(d),
            8 => pages_basic::card_page(d),
            9 => pages_basic::alert_page(d),
            10 => pages_input::checkbox_page(d),
            11 => pages_input::switch_page(d),
            12 => pages_input::slider_page(d),
            13 => pages_input::select_page(d),
            14 => pages_input::radio_page(d),
            15 => pages_input::number_page(d),
            16 => pages_input::text_field_page(d),
            17 => pages_input::text_area_page(d),
            18 => pages_input::toggle_group_page(d),
            19 => pages_nav::tabs_page(d),
            20 => pages_nav::accordion_page(d),
            21 => pages_nav::stepper_page(d),
            22 => pages_nav::breadcrumb_page(d),
            23 => pages_nav::tooltip_page(d),
            24 => pages_nav::menu_page(d),
            25 => pages_nav::dialog_page(d),
            26 => pages_nav::drawer_page(d),
            27 => pages_nav::palette_page(d),
            28 => pages_data::table_page(d),
            29 => pages_data::tree_page(d),
            30 => pages_data::timeline_page(d),
            31 => pages_data::skeleton_page(d),
            32 => pages_data::code_page(d),
            33 => pages_data::markdown_page(d),
            34 => pages_data::diff_logs_page(d),
            35 => pages_data::sparkline_color_page(d),
            36 => pages_data::notification_page(d),
            37 => pages_chart::charts_page(d),
            38 => pages_data::layouts_page(d),
            39 => pages_data::shaders_page(d),
            40 => pages_data::storage_page(d),
            41 => pages_data::translation_page(d),
            42 => pages_data::mail_showcase(d),
            _ => pages_flair::flair(d),
        }
    }

    fn overlay(&mut self, cx: &Cx) -> Option<Element> {
        if self.d.theme_menu_open || self.d.scheme_menu_open || self.d.seed_menu_open {
            if cx.key_presses().iter().any(|k| k.key == Key::Escape) {
                self.d.close_menus();
                return None;
            }
            let t = current_theme();
            let p = &t.palette;
            let bw = t.style.border_width.max(1.0);
            let dismiss = div()
                .id("dropdown-backdrop")
                .absolute(0.0, 0.0)
                .full_size()
                .interactive();
            if dismiss.clicked() {
                self.d.close_menus();
                return None;
            }
            let (anchor, list, width) = if self.d.theme_menu_open {
                let mut col = column().gap(2.0);
                for (i, &preset) in ThemePreset::ALL.iter().enumerate() {
                    let active = i == self.d.preset_idx;
                    let item = row()
                        .id(format!("dd-theme-{i}").as_str())
                        .height(30.0)
                        .padding_xy(10.0, 0.0)
                        .justify(Justify::SpaceBetween)
                        .align_center()
                        .rounded((t.style.radius - 2.0).max(0.0))
                        .background(if active {
                            p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16))
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(Visual::background(p.field))
                        .interactive()
                        .child(label(preset.name()).text_size(12.5).nowrap());
                    let item = if active {
                        item.child(icon_styled(
                            LucideIcon::Check,
                            13.0,
                            tone_text(&t, Tone::Accent),
                            2.2,
                        ))
                    } else {
                        item
                    };
                    if item.clicked() {
                        self.d.preset_idx = i;
                        self.d.custom_radius = false;
                        self.d.theme_menu_open = false;
                    }
                    col = col.child(item);
                }
                (cx.rect_of("topbar-theme-btn"), col, 184.0)
            } else if self.d.scheme_menu_open {
                let own = self.d.own_palette();
                let mut col = column().gap(2.0);
                for i in 0..=SCHEMES.len() {
                    let active = i == self.d.scheme_idx;
                    let scheme = i.checked_sub(1).map(|i| &SCHEMES[i]);
                    let mut item = row()
                        .id(format!("dd-scheme-{i}").as_str())
                        .height(30.0)
                        .padding_xy(10.0, 0.0)
                        .gap(10.0)
                        .align_center()
                        .rounded((t.style.radius - 2.0).max(0.0))
                        .background(if active {
                            p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16))
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(Visual::background(p.field))
                        .interactive()
                        .child(scheme_strip(&own, scheme, self.d.mode))
                        .child(
                            label(scheme.map_or("Theme's own", |s| s.name))
                                .text_size(12.5)
                                .nowrap()
                                .grow(1.0),
                        );
                    if active {
                        item = item.child(icon_styled(
                            LucideIcon::Check,
                            13.0,
                            tone_text(&t, Tone::Accent),
                            2.2,
                        ));
                    }
                    if item.clicked() {
                        self.d.choose_scheme(i);
                        self.d.close_menus();
                    }
                    col = col.child(item);
                }
                (cx.rect_of("topbar-scheme-btn"), col, 220.0)
            } else {
                let mut col = column().gap(2.0);
                for (i, (name, sw)) in self.d.accents(p.accent).into_iter().enumerate() {
                    let active = i == self.d.accent_idx();
                    let mut item = row()
                        .id(format!("dd-seed-{i}").as_str())
                        .height(30.0)
                        .padding_xy(10.0, 0.0)
                        .gap(8.0)
                        .align_center()
                        .rounded((t.style.radius - 2.0).max(0.0))
                        .background(if active {
                            p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16))
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(Visual::background(p.field))
                        .interactive()
                        .child(
                            div()
                                .size(10.0, 10.0)
                                .rounded(999.0)
                                .background(sw)
                                .border(1.0, Color::rgba(0.0, 0.0, 0.0, 0.25))
                                .shrink(0.0),
                        )
                        .child(label(name).text_size(12.5).grow(1.0));
                    if active {
                        item = item.child(icon_styled(
                            LucideIcon::Check,
                            13.0,
                            tone_text(&t, Tone::Accent),
                            2.2,
                        ));
                    }
                    if item.clicked() {
                        self.d.choose_accent(i);
                        self.d.seed_menu_open = false;
                    }
                    col = col.child(item);
                }
                (cx.rect_of("topbar-seed-btn"), col, 170.0)
            };
            let vp = cx.viewport();
            let (x, y) = anchor.map_or((vp.width - width - 16.0, 48.0), |r| {
                (r.x.min((vp.width - width - 8.0).max(8.0)), r.bottom() + 4.0)
            });
            let mut menu = scroll_y("topbar-dropdown-scroll")
                .absolute(x, y)
                .width(width)
                .max_height(360.0)
                .padding(4.0)
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, p.border)
                .rounded(t.style.radius)
                .child(list);
            menu = menu.shadows(p.panel_shadow);
            return Some(
                div()
                    .absolute(0.0, 0.0)
                    .full_size()
                    .child(dismiss)
                    .child(menu),
            );
        }
        // Every overlay is asked for each frame, so that a closed one can animate out.
        let mut layers = Vec::new();
        let modal_open = self.d.modal_open;
        layers.extend(presence("docs-modal", modal_open, || {
            modal_backdrop(
                dialog_card(
                    "Modal Dialog",
                    "Centered dialog rendered over a dimmed backdrop.",
                    body_text("Press Done, Escape or click outside to dismiss."),
                    btn_primary("Done").on_click(ACT_CLOSE_MODAL),
                ),
                &mut self.d.modal_open,
            )
        }));
        let alert_open = self.d.alert_open;
        layers.extend(presence("docs-alert-layer", alert_open, || {
            alert_dialog(
                "docs-alert",
                "Reset Workspace?",
                "This clears all local in-memory demo edits.",
                "Reset",
                true,
                &mut self.d.alert_open,
            )
        }));
        let (preset, dark) = (self.d.preset(), self.d.mode.is_dark());
        let scheme = self.d.scheme().map_or("Theme's own", |s| s.name);
        let accent = self.d.accents(Color::TRANSPARENT)[self.d.accent_idx()].0;
        let drawer_open = self.d.drawer_open;
        layers.extend(presence("docs-drawer", drawer_open, || {
            drawer(
                "Component Inspector",
                "Active theme configuration",
                true,
                column()
                    .gap(8.0)
                    .child(kv_text("Theme", preset.name()))
                    .child(kv_text("Color scheme", scheme))
                    .child(kv_text("Accent", accent))
                    .child(kv_row(
                        "Mode",
                        badge(if dark { "Dark" } else { "Light" }, Tone::Accent),
                    )),
                btn_primary("Close").on_click(ACT_CLOSE_DRAWER),
                &mut self.d.drawer_open,
            )
        }));
        let palette_open = self.d.palette_open;
        layers.extend(presence("docs-palette", palette_open, || self.palette()));
        (!layers.is_empty()).then(|| div().absolute(0.0, 0.0).full_size().children(layers))
    }

    fn palette(&mut self) -> Element {
        let mut items: Vec<String> = NAV.iter().map(|(_, t)| format!("Go to {t}")).collect();
        items.push("Toggle Light / Dark Mode".into());
        items.push("Next Theme Preset".into());
        items.push("Next Color Scheme".into());
        items.push("Next Accent Color".into());
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        let pal = command_palette(
            "docs-cmd",
            &mut self.d.palette_query,
            &refs,
            &[],
            &mut self.d.palette_open,
        );
        if let Some(idx) = pal.selected() {
            if idx < NAV.len() {
                self.d.page = idx;
            } else if idx == NAV.len() {
                self.d.mode = self.d.mode.toggle();
            } else if idx == NAV.len() + 1 {
                self.d.preset_idx = (self.d.preset_idx + 1) % ThemePreset::ALL.len();
                self.d.custom_radius = false;
            } else if idx == NAV.len() + 2 {
                let next = (self.d.scheme_idx + 1) % (SCHEMES.len() + 1);
                self.d.choose_scheme(next);
            } else {
                let count = self.d.accents(Color::TRANSPARENT).len();
                self.d.choose_accent((self.d.accent_idx() + 1) % count);
            }
        }
        pal
    }
}

impl View for DocsApp {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.d.ensure_loaded();
        self.d.sync_saved_theme();
        apply_theme(cx, self.d.build_theme());
        let shown = self.d.page;
        let sb = self.sidebar();
        let tb = self.header_bar();
        let body = column()
            .padding(28.0)
            .child(column().max_width(920.0).child(self.current_page()));
        let ov = self.overlay(cx);
        // A new page starts at its top, and one chosen after the body was built needs a frame.
        if self.d.page != shown {
            cx.set_scroll_offset("uic-app-shell-content", 0.0);
            cx.request_redraw();
        }
        let shell = || app_shell(Some(sb), Some(tb), body, None, ov);
        let window = if self.d.window_backdrop {
            ornate(shell)
        } else {
            shell()
        };
        window
            .child(toast_layer(&mut self.d.toasts))
            .shortcut("Ctrl+K", ACT_OPEN_PALETTE)
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        if action == ACT_OPEN_PALETTE {
            self.d.palette_open = !self.d.palette_open;
            self.d.palette_query.set_text("");
        } else if action == ACT_CLOSE_MODAL {
            self.d.modal_open = false;
        } else if action == ACT_CLOSE_DRAWER {
            self.d.drawer_open = false;
        } else if action == ACT_TOGGLE_MODE {
            self.d.mode = self.d.mode.toggle();
        }
    }
}

/// Writes `name=#rrggbb` lines for a theme, `light` or `dark`, and a seed color, or a color scheme
/// with one of its hues.
fn print_colors(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let usage = "usage: --colors <theme> <light|dark> <seed | scheme [hue]>";
    let [theme, mode, color, hue @ ..] = args else {
        return Err(usage.into());
    };
    let theme = ThemePreset::from_name(theme).ok_or(usage)?;
    let mode = match mode.as_str() {
        "light" => Mode::Light,
        "dark" => Mode::Dark,
        _ => return Err(usage.into()),
    };
    let hue = match hue {
        [] => None,
        [name] => Some(Hue::from_name(name).ok_or(usage)?),
        _ => return Err(usage.into()),
    };
    let theme = if let Some(scheme) = Scheme::from_name(color) {
        UicTheme::preset(theme, mode, Seed::Original).with_scheme(scheme, hue)
    } else {
        let seed = Seed::ALL.into_iter().find(|s| s.name() == color);
        UicTheme::preset(theme, mode, seed.ok_or(usage)?)
    };
    let mut out = std::io::stdout().lock();
    for (name, color) in theme.colors().named() {
        writeln!(out, "{name}={}", color.to_hex())?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--colors") {
        return print_colors(&args[1..]);
    }
    if std::env::args().any(|a| a == "--sync-gallery") {
        sync_gallery()?;
        return Ok(());
    }
    let mut app = DocsApp::default();
    let initial = app.d.build_theme().to_ui_theme();
    run(
        &mut app,
        AppOptions {
            window: WindowOptions {
                title: "g1 uic — Component Documentation".into(),
                size: (1280, 800),
                ..WindowOptions::default()
            },
            theme: initial,
            storage_id: Some("g1-uic-docs".into()),
            ..AppOptions::default()
        },
    )?;
    Ok(())
}

#[test]
fn gallery_matches_theme_data() {
    let html = include_str!("../gallery.html");
    assert_eq!(
        html,
        gallery_with_themes(html),
        "run cargo run -p example-uic -- --sync-gallery"
    );
}

#[test]
fn the_sidebar_lists_every_page_by_title_within_its_group() {
    let order = sidebar_order();
    let mut pages = order.clone();
    pages.sort_unstable();
    assert_eq!(pages, (0..NAV.len()).collect::<Vec<_>>());
    for pair in order.windows(2) {
        let ((group, title), (next_group, next)) = (NAV[pair[0]], NAV[pair[1]]);
        assert!(group != next_group || title.to_lowercase() < next.to_lowercase());
    }
    assert_eq!(NAV[order[0]].0, "Getting Started");
}

#[test]
fn every_docs_page_renders_cleanly() {
    g1::ui::store::set_ephemeral(true);
    let mut app = DocsApp::default();
    let mut ui = g1::ui::Ui::new(app.d.build_theme().to_ui_theme());
    let vp = g1::ui::Size::new(1280.0, 800.0);
    for page_idx in 0..NAV.len() {
        app.d.page = page_idx;
        let list = ui.frame(&mut app, vp, 1.0, 0.016);
        assert!(
            !list.commands.is_empty(),
            "page {page_idx} produced no draw commands"
        );
    }
}

#[test]
fn a_scheme_and_its_accent_are_chosen_from_the_top_bar() {
    use g1::ui::{ElementId, InputEvent, MouseButton, Point, Ui};
    use g1::uic::current_theme;

    struct Probe<'a>(&'a mut DocsApp, f32);
    impl View for Probe<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            self.1 = cx.zoom();
            self.0.render(cx)
        }
    }

    // Rects are in zoomed units, the mouse in surface pixels.
    fn click(ui: &mut Ui, app: &mut DocsApp, id: &str) {
        let vp = g1::ui::Size::new(1280.0, 800.0);
        for _ in 0..3 {
            ui.frame(app, vp, 1.0, 0.016);
        }
        let mut probe = Probe(app, 1.0);
        ui.frame(&mut probe, vp, 1.0, 0.016);
        let zoom = probe.1;
        let rect = ui.rect_of(ElementId::new(id)).expect(id);
        assert!(
            rect.x >= 0.0 && rect.x + rect.width <= vp.width / zoom,
            "{id} is outside"
        );
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (rect.x + rect.width / 2.0) * zoom,
            (rect.y + rect.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..3 {
            ui.frame(app, vp, 1.0, 0.016);
        }
    }

    g1::ui::store::set_ephemeral(true);
    let mut app = DocsApp::default();
    let mut ui = Ui::new(app.d.build_theme().to_ui_theme());
    click(&mut ui, &mut app, "topbar-scheme-btn");
    click(&mut ui, &mut app, "dd-scheme-1");
    assert_eq!(app.d.scheme().map(|s| s.name), Some("Mono"));
    let ink = SCHEMES[0].colors(app.d.mode).text;
    assert_eq!(current_theme().palette.accent, ink);
    click(&mut ui, &mut app, "topbar-seed-btn");
    click(&mut ui, &mut app, "dd-seed-1");
    assert_eq!(app.d.hue, Some(Hue::Red));
    click(&mut ui, &mut app, "topbar-scheme-btn");
    click(&mut ui, &mut app, "dd-scheme-0");
    assert_eq!((app.d.scheme().is_none(), app.d.hue), (true, None));
}
