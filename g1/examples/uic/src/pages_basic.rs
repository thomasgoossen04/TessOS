//! Getting Started, Foundations, and core visual component pages (0..=9).

use g1::ui::{
    Align, Color, Element, ElementId, Justify, column, div, label, row, scroll_y, with_cx,
};
use g1::uic::{
    Density, LucideIcon, Mode, SCHEMES, Size, ThemePreset, ToastPosition, Tone, UiIcon, Variant,
    avatar, avatar_group, badge, banner, blockquote, body_text, btn, btn_danger, btn_ghost,
    btn_outline, btn_primary, btn_secondary, callout, card, card_header, current_theme, heading,
    icon_button, inline_code, kbd, lead, link_text, muted, overline, search_input, segmented,
    select, separator, slider, stat_card, status_dot, tag_chip, ui_icon, ui_icon_muted,
    ui_icon_styled,
};

use crate::doc::{code, demo, p, page, props_table, section, sub};
use crate::state::Demo;

pub(crate) fn introduction() -> Element {
    column()
        .gap(16.0)
        .child(page(
            "Getting Started",
            "Introduction",
            "Themeable, pure-Rust UI components built on g1-ui with 18 peer house styles, 25 color schemes and OKLCH seed colors.",
        ))
        .child(
            row()
                .gap(12.0)
                .child(stat_card("Components", "50+", "pure Rust", Tone::Accent))
                .child(stat_card("Themes", "18", "light + dark", Tone::Success))
                .child(stat_card("Icons", "2,507", "Lucide 1.89", Tone::Neutral)),
        )
        .child(section("How these docs work"))
        .child(body_text(
            "Every page pairs live interactive components with their Rust snippet and API table. Press Ctrl+K from anywhere to jump between pages, or cycle themes and seed colors from the top bar.",
        ))
        .child(section("Quick start"))
        .child(code("intro-start", "rust"))
}

pub(crate) fn installation() -> Element {
    column()
        .gap(16.0)
        .child(page(
            "Getting Started",
            "Installation",
            "Enable the ui and uic features on the umbrella g1 crate.",
        ))
        .child(sub("1. Add the dependency", "Pull g1 from the workspace with ui and uic enabled."))
        .child(code("install-toml", "toml"))
        .child(sub("2. Run the docs app", "Launch this interactive showcase directly with Cargo."))
        .child(code("install-run", "bash"))
        .child(callout(
            "Zero C/C++ dependencies",
            "g1-uic compiles cleanly across Linux, macOS, and Windows with std, g1-core, g1-ui, and nanoserde.",
            Tone::Accent,
        ))
}

pub(crate) fn theming(d: &mut Demo) -> Element {
    let t = current_theme();
    let mut preset_rows = column().gap(6.0);
    for chunk in (0..ThemePreset::ALL.len()).collect::<Vec<_>>().chunks(6) {
        let mut r = row().gap(6.0);
        for &idx in chunk {
            let preset = ThemePreset::ALL[idx];
            let active = d.preset_idx == idx;
            let b = btn(
                preset.name(),
                if active {
                    Variant::Primary
                } else {
                    Variant::Outline
                },
                Size::Sm,
            );
            if b.clicked() {
                d.preset_idx = idx;
                d.custom_radius = false;
            }
            r = r.child(b.grow(1.0));
        }
        preset_rows = preset_rows.child(r);
    }

    let own = d.own_palette();
    let mut scheme_rows = column().gap(6.0);
    for chunk in (0..=SCHEMES.len()).collect::<Vec<usize>>().chunks(4) {
        let mut r = row().gap(6.0);
        for &idx in chunk {
            let scheme = idx.checked_sub(1).map(|i| &SCHEMES[i]);
            let active = d.scheme_idx == idx;
            let b = row()
                .id(format!("scheme-btn-{idx}").as_str())
                .height(32.0)
                .padding_xy(8.0, 0.0)
                .gap(8.0)
                .align_center()
                .rounded(t.style.radius)
                .background(if active {
                    t.palette.accent
                } else {
                    t.palette.field
                })
                .border(
                    1.0,
                    if active {
                        t.palette.accent
                    } else {
                        t.palette.border
                    },
                )
                .focusable()
                .width(0.0)
                .grow(1.0)
                .child(crate::scheme_strip(&own, scheme, d.mode))
                .child(
                    label(scheme.map_or("Theme's own", |s| s.name))
                        .text_size(11.5)
                        .text_color(if active {
                            t.palette.on_accent
                        } else {
                            t.palette.text
                        })
                        .truncate(),
                );
            if b.clicked() {
                d.choose_scheme(idx);
            }
            r = r.child(b);
        }
        for _ in chunk.len()..4 {
            r = r.child(div().width(0.0).grow(1.0));
        }
        scheme_rows = scheme_rows.child(r);
    }

    let accents = d.accents(t.palette.accent);
    let mut seed_rows = column().gap(6.0);
    for chunk in (0..accents.len()).collect::<Vec<_>>().chunks(6) {
        let mut r = row().gap(6.0);
        for &idx in chunk {
            let (name, swatch) = accents[idx];
            let active = d.accent_idx() == idx;
            let b = row()
                .id(format!("seed-btn-{idx}").as_str())
                .height(26.0)
                .padding_xy(8.0, 0.0)
                .gap(6.0)
                .align_center()
                .rounded(t.style.radius)
                .background(if active {
                    t.palette.accent
                } else {
                    t.palette.field
                })
                .border(
                    1.0,
                    if active {
                        t.palette.accent
                    } else {
                        t.palette.border
                    },
                )
                .focusable()
                .grow(1.0)
                .child(
                    div()
                        .size(10.0, 10.0)
                        .rounded(999.0)
                        .background(swatch)
                        .border(1.0, Color::rgba(0.0, 0.0, 0.0, 0.25))
                        .shrink(0.0),
                )
                .child(
                    label(name)
                        .text_size(11.5)
                        .text_color(if active {
                            t.palette.on_accent
                        } else {
                            t.palette.text
                        })
                        .truncate(),
                );
            if b.clicked() {
                d.choose_accent(idx);
            }
            r = r.child(b);
        }
        seed_rows = seed_rows.child(r);
    }

    let mode_idx = usize::from(d.mode == Mode::Dark);
    let mode_seg = segmented("theme-mode-seg", &["Light", "Dark"], mode_idx);
    if let Some(i) = mode_seg.selected() {
        d.mode = if i == 0 { Mode::Light } else { Mode::Dark };
    }

    let dens_idx = match d.density {
        Density::Compact => 0,
        Density::Default => 1,
        Density::Comfortable => 2,
    };
    let dens_seg = segmented(
        "theme-density-seg",
        &["Compact", "Default", "Comfortable"],
        dens_idx,
    );
    if let Some(i) = dens_seg.selected() {
        d.density = match i {
            0 => Density::Compact,
            2 => Density::Comfortable,
            _ => Density::Default,
        };
    }

    let motion_seg = segmented(
        "theme-motion-seg",
        &["Off", "Subtle", "Fluid"],
        d.motion_idx,
    );
    if let Some(i) = motion_seg.selected() {
        d.motion_idx = i;
    }

    let mut rad_val = if d.custom_radius {
        d.radius
    } else {
        t.style.radius
    };
    let rad_slider = slider("theme-radius", &mut rad_val, 0.0, 18.0).width(220.0);
    if rad_slider.changed() {
        d.custom_radius = true;
        d.radius = rad_val.round();
    }
    let reset_rad = btn("Preset radius", Variant::Ghost, Size::Sm);
    if reset_rad.clicked() {
        d.custom_radius = false;
    }

    let tp = &t.palette;
    let tokens = [
        ("canvas", tp.canvas),
        ("surface", tp.surface),
        ("field", tp.field),
        ("accent", tp.accent),
        ("emphasis", tp.emphasis),
        ("success", tp.success),
        ("warning", tp.warning),
        ("danger", tp.danger),
    ];
    let mut swatch_row = row().gap(8.0).full_width();
    for (name, col) in tokens {
        swatch_row = swatch_row.child(
            column()
                .gap(4.0)
                .align_center()
                .grow(1.0)
                .child(
                    div()
                        .full_width()
                        .height(30.0)
                        .rounded(t.style.radius)
                        .background(col)
                        .border(1.0, tp.border),
                )
                .child(muted(name)),
        );
    }

    let preview = column()
        .full_width()
        .gap(16.0)
        .child(sub(
            "House styles (18)",
            "All themes are peers loaded from crates/uic/themes.json.",
        ))
        .child(preset_rows)
        .child(sub(
            &format!("Color schemes ({})", SCHEMES.len()),
            "Hand-picked palettes, in light and dark, that every theme can wear.",
        ))
        .child(scheme_rows)
        .child(match d.scheme() {
            Some(scheme) => sub(
                &format!("{} accents", scheme.name),
                "The scheme's own colors, as its makers publish them.",
            ),
            None => sub(
                "Seed colors (OKLCH)",
                "Shifts hues while matching source luminance and preserving 4.5:1 text contrast.",
            ),
        })
        .child(seed_rows)
        .child(
            row()
                .gap(24.0)
                .align_center()
                .child(column().gap(6.0).child(muted("Mode")).child(mode_seg))
                .child(column().gap(6.0).child(muted("Density")).child(dens_seg))
                .child(column().gap(6.0).child(muted("Motion")).child(motion_seg))
                .child(
                    column()
                        .gap(6.0)
                        .child(muted(&format!("Corner radius ({:.0}px)", rad_val)))
                        .child(
                            row()
                                .gap(8.0)
                                .align_center()
                                .child(rad_slider)
                                .child(reset_rad),
                        ),
                ),
        )
        .child(sub(
            "Resolved semantic tokens",
            "Live palette output after mode and seed adjustment.",
        ))
        .child(swatch_row);

    column()
        .gap(16.0)
        .child(page(
            "Getting Started",
            "Theming",
            "Switch between all 18 peer house styles, light/dark mode, and 16 OKLCH seed colors.",
        ))
        .child(demo("theme-editor", &mut d.tabs[0], preview))
        .child(props_table(&[
            p(
                "UicTheme::preset",
                "(ThemePreset, Mode, Seed)",
                "-",
                "Resolve one of the 18 built-in themes",
            ),
            p(
                "with_radius",
                "f32",
                "preset",
                "Override corner radius in logical pixels",
            ),
            p(
                "with_density",
                "Density",
                "Default",
                "Adjust control height and font size",
            ),
            p(
                "apply_theme",
                "(&mut Cx, UicTheme)",
                "-",
                "Activate theme and sync g1::ui::Theme",
            ),
        ]))
}

pub(crate) fn icons_page(d: &mut Demo) -> Element {
    const ICON_COLS: usize = 6;
    const ICON_ROW_H: f32 = 64.0;
    const ICON_ROW_GAP: f32 = 8.0;
    const ICON_ROW_STRIDE: f32 = ICON_ROW_H + ICON_ROW_GAP;
    const ICON_VIEW_H: f32 = 420.0;
    const ICON_OVERSCAN: usize = 2;

    let t = current_theme();
    let set_bar = select(
        "icon-set-toggle",
        &[
            "Theme default",
            "Lucide",
            "Thin",
            "Bold",
            "Tabler Filled",
            "Pixel (Pixelarticons)",
            "Phosphor (Fill)",
            "Heroicons (Solid)",
            "Bootstrap Icons",
            "Octicons",
        ],
        &mut d.icon_set_idx,
        &mut d.icon_set_open,
    )
    .width(200.0);

    let needle = d.icon_search.text.trim().to_ascii_lowercase();
    let filtered: Vec<UiIcon> = UiIcon::ALL
        .iter()
        .copied()
        .filter(|ic| needle.is_empty() || ic.name().contains(&needle))
        .collect();

    let list_id = ElementId::new("icon-grid-scroll");
    let offset = with_cx(|cx| cx.scroll_offset(list_id)).unwrap_or(0.0);
    let total_rows = filtered.len().div_ceil(ICON_COLS);
    let first_row = ((offset / ICON_ROW_STRIDE).floor() as usize)
        .saturating_sub(ICON_OVERSCAN)
        .min(total_rows);
    let visible_rows = (ICON_VIEW_H / ICON_ROW_STRIDE).ceil() as usize + ICON_OVERSCAN * 2;
    let last_row = (first_row + visible_rows).min(total_rows);

    let mut grid = scroll_y(list_id).height(ICON_VIEW_H).full_width();
    if first_row > 0 {
        grid = grid.child(div().height(first_row as f32 * ICON_ROW_STRIDE).shrink(0.0));
    }
    for row_idx in first_row..last_row {
        let start = row_idx * ICON_COLS;
        let end = (start + ICON_COLS).min(filtered.len());
        let chunk = &filtered[start..end];
        let mut r = row().height(ICON_ROW_H).gap(ICON_ROW_GAP).shrink(0.0);
        for &ic in chunk {
            r = r.child(
                column()
                    .height(ICON_ROW_H)
                    .padding(10.0)
                    .gap(6.0)
                    .align_center()
                    .justify(Justify::Center)
                    .background(t.palette.field)
                    .border(1.0, t.palette.line)
                    .rounded(t.style.radius)
                    .grow(1.0)
                    .child(ui_icon(ic, 22.0))
                    .child(
                        label(ic.name())
                            .text_size(10.5)
                            .text_color(t.palette.muted)
                            .truncate(),
                    ),
            );
        }
        for _ in chunk.len()..ICON_COLS {
            r = r.child(div().grow(1.0));
        }
        grid = grid.child(r);
        if row_idx + 1 < total_rows {
            grid = grid.child(div().height(ICON_ROW_GAP).shrink(0.0));
        }
    }
    if last_row < total_rows {
        let tail = (total_rows - last_row) as f32 * ICON_ROW_STRIDE - ICON_ROW_GAP;
        grid = grid.child(div().height(tail.max(0.0)).shrink(0.0));
    }

    let count_text = format!(
        "{} / {} icons · active set: {:?}",
        filtered.len(),
        UiIcon::ALL.len(),
        t.style.icon_set
    );
    let styled = row()
        .gap(16.0)
        .align_center()
        .child(ui_icon(UiIcon::Star, 24.0))
        .child(ui_icon_muted(UiIcon::Settings, 24.0))
        .child(ui_icon_styled(UiIcon::Heart, 24.0, t.palette.danger))
        .child(ui_icon_styled(UiIcon::Check, 24.0, t.palette.success));

    column()
        .gap(16.0)
        .child(page(
            "Foundations",
            "Icons",
            "Theme-aware UiIcon sets (Lucide, Thin, Bold, Tabler Filled, Pixelarticons, Phosphor, Heroicons, Bootstrap Icons, and Octicons) backed by the full Lucide 1.89.0 catalog.",
        ))
        .child(
            row()
                .gap(12.0)
                .align_center()
                .child(set_bar)
                .child(muted(&count_text)),
        )
        .child(search_input("icon-filter", &mut d.icon_search, ""))
        .child(demo("icons-grid", &mut d.tabs[1], grid))
        .child(demo("icons-styled", &mut d.tabs[2], styled))
        .child(props_table(&[
            p("ui_icon", "(UiIcon, f32)", "-", "Render icon in active theme's IconSet and text color"),
            p("ui_icon_muted", "(UiIcon, f32)", "-", "Render icon in active theme's IconSet and muted color"),
            p("ui_icon_styled", "(UiIcon, f32, Color)", "-", "Render icon in active theme's IconSet with custom color"),
            p("icon_in_set", "(IconSet, UiIcon, f32, Color)", "-", "Render icon in an explicit IconSet"),
            p("icon", "(LucideIcon, f32)", "-", "Render any Lucide stroke icon directly"),
        ]))
}

pub(crate) fn typography_page(d: &mut Demo) -> Element {
    let preview = column()
        .full_width()
        .gap(10.0)
        .align(Align::Start)
        .child(overline("Overline label"))
        .child(heading("Heading Level 1", 1))
        .child(heading("Heading Level 2", 2))
        .child(heading("Heading Level 3", 3))
        .child(lead("Lead paragraph for introducing a page or section."))
        .child(body_text(
            "Body copy styled with the active theme's base font size and line height.",
        ))
        .child(muted("Muted helper text for timestamps and captions."))
        .child(
            row()
                .gap(10.0)
                .align_center()
                .child(inline_code("g1::uic::btn_primary"))
                .child(link_text("typo-link", "Read the docs")),
        )
        .child(blockquote(
            "Design primitives should be plain data with owned values.",
        ));

    column()
        .gap(16.0)
        .child(page(
            "Foundations",
            "Typography",
            "Text hierarchy and inline treatments.",
        ))
        .child(demo("type-scale", &mut d.tabs[3], preview))
        .child(props_table(&[
            p("heading", "(&str, u8)", "-", "Heading at level 1..=4"),
            p(
                "lead / body_text",
                "(&str)",
                "-",
                "Introductory and body copy",
            ),
            p(
                "muted / overline",
                "(&str)",
                "-",
                "Secondary and uppercase eyebrow text",
            ),
            p("inline_code", "(&str)", "-", "Bordered inline code pill"),
        ]))
}

pub(crate) fn button_page(d: &mut Demo) -> Element {
    let b1 = btn_primary("Primary");
    let b2 = btn_secondary("Secondary");
    let b3 = btn_outline("Outline");
    let b4 = btn_ghost("Ghost");
    let b5 = btn_danger("Danger");
    if b1.clicked() || b2.clicked() || b3.clicked() || b4.clicked() || b5.clicked() {
        d.btn_clicks += 1;
    }
    let variants = column()
        .gap(12.0)
        .align_center()
        .child(
            row()
                .gap(8.0)
                .child(b1)
                .child(b2)
                .child(b3)
                .child(b4)
                .child(b5),
        )
        .child(muted(&format!("Clicks: {}", d.btn_clicks)));

    let sizes = row()
        .gap(8.0)
        .align_center()
        .child(btn("Small", Variant::Secondary, Size::Sm))
        .child(btn("Medium", Variant::Secondary, Size::Md))
        .child(btn("Large", Variant::Secondary, Size::Lg));

    let icons = row()
        .gap(10.0)
        .align_center()
        .child(icon_button(
            "ib-add",
            LucideIcon::Plus,
            Variant::Secondary,
            Size::Md,
        ))
        .child(icon_button(
            "ib-close",
            LucideIcon::X,
            Variant::Ghost,
            Size::Md,
        ))
        .child(kbd("Ctrl+K"));

    column()
        .gap(16.0)
        .child(page("Components", "Button", "Triggers an action or event."))
        .child(demo("button-variants", &mut d.tabs[4], variants))
        .child(demo("button-sizes", &mut d.tabs[5], sizes))
        .child(demo("button-icon", &mut d.tabs[6], icons))
        .child(props_table(&[
            p(
                "variant",
                "Variant",
                "Secondary",
                "Primary, Secondary, Outline, Ghost, Danger",
            ),
            p("size", "Size", "Md", "Sm (26px), Md (32px), Lg (38px)"),
            p(
                "clicked()",
                "bool",
                "-",
                "Check whether the button was clicked",
            ),
        ]))
}

pub(crate) fn badge_page(d: &mut Demo) -> Element {
    let tones = row()
        .gap(8.0)
        .child(badge("Neutral", Tone::Neutral))
        .child(badge("Accent", Tone::Accent))
        .child(badge("Success", Tone::Success))
        .child(badge("Warning", Tone::Warning))
        .child(badge("Danger", Tone::Danger));

    let status = row()
        .gap(16.0)
        .child(status_dot("Online", Tone::Success))
        .child(status_dot("Degraded", Tone::Warning))
        .child(status_dot("Offline", Tone::Danger));

    let names = [
        ("wasm32", Tone::Accent),
        ("vulkan", Tone::Success),
        ("metal", Tone::Neutral),
    ];
    let mut chips_row = row().gap(8.0).align_center();
    let mut any_hidden = false;
    for (i, (name, tone)) in names.into_iter().enumerate() {
        if d.chips[i] {
            let c = tag_chip(&format!("chip-{i}"), name, tone);
            if c.clicked() {
                d.chips[i] = false;
            }
            chips_row = chips_row.child(c);
        } else {
            any_hidden = true;
        }
    }
    if any_hidden {
        let restore = btn("Restore", Variant::Ghost, Size::Sm);
        if restore.clicked() {
            d.chips = [true, true, true];
        }
        chips_row = chips_row.child(restore);
    }

    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Badge",
            "Compact status labels, dots, and dismissible chips.",
        ))
        .child(demo("badge-tones", &mut d.tabs[7], tones))
        .child(demo("badge-status", &mut d.tabs[8], status))
        .child(demo("badge-chip", &mut d.tabs[9], chips_row))
        .child(props_table(&[p(
            "tone",
            "Tone",
            "Neutral",
            "Neutral, Accent, Success, Warning, Danger",
        )]))
}

pub(crate) fn avatar_page(d: &mut Demo) -> Element {
    let basic = row()
        .gap(12.0)
        .align_center()
        .child(avatar("AL", Tone::Accent, Size::Sm))
        .child(avatar("BK", Tone::Success, Size::Md))
        .child(avatar("CM", Tone::Warning, Size::Lg));
    let group = avatar_group(
        &["AL", "BK", "CM", "DR", "EV"],
        &[
            Tone::Accent,
            Tone::Success,
            Tone::Warning,
            Tone::Danger,
            Tone::Neutral,
        ],
        3,
        Size::Md,
    );
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Avatar",
            "Circular initials and overflow groups.",
        ))
        .child(demo("avatar-basic", &mut d.tabs[10], basic))
        .child(demo("avatar-group", &mut d.tabs[11], group))
}

pub(crate) fn card_page(d: &mut Demo) -> Element {
    let basic = card()
        .width(360.0)
        .child(card_header(
            "Release 0.1.1",
            "All checks passed across three targets.",
        ))
        .child(separator())
        .child(body_text("Promote the current workspace tag to release."))
        .child(
            row()
                .justify(Justify::End)
                .gap(8.0)
                .child(btn_outline("Cancel"))
                .child(btn_primary("Deploy")),
        );
    let stats = row()
        .gap(12.0)
        .full_width()
        .child(stat_card("Build time", "0.9s", "-22%", Tone::Success))
        .child(stat_card("Binary size", "2.4 MB", "release", Tone::Accent));
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Card",
            "Elevated surface containers and KPI blocks.",
        ))
        .child(demo("card-basic", &mut d.tabs[12], basic))
        .child(demo("card-stat", &mut d.tabs[13], stats))
}

pub(crate) fn alert_page(d: &mut Demo) -> Element {
    let callouts = column()
        .gap(10.0)
        .full_width()
        .child(callout(
            "Info",
            "Seed colors apply across both light and dark modes.",
            Tone::Accent,
        ))
        .child(callout(
            "Success",
            "All 18 theme presets validated.",
            Tone::Success,
        ))
        .child(callout(
            "Error",
            "Missing required field in configuration.",
            Tone::Danger,
        ));
    let bn = banner(
        "You can press Ctrl+K to open the command palette.",
        Tone::Accent,
        Some(btn("Open", Variant::Outline, Size::Sm)),
    );
    use ToastPosition::*;
    const PLACES: [ToastPosition; 6] = [
        TopLeft,
        TopCenter,
        TopRight,
        BottomLeft,
        BottomCenter,
        BottomRight,
    ];
    let at = PLACES
        .iter()
        .position(|&place| place == d.toasts.position)
        .unwrap_or(0);
    let places = segmented(
        "toast-position",
        &[
            "Top left",
            "Top",
            "Top right",
            "Bottom left",
            "Bottom",
            "Bottom right",
        ],
        at,
    );
    if let Some(i) = places.selected() {
        d.toasts.position = PLACES[i];
    }
    let show = btn_outline("Show toast");
    if show.clicked() {
        d.toasts
            .push("Saved", "Theme preset updated.", Tone::Success);
    }
    let toast_col = column().gap(10.0).align_center().child(places).child(show);
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Alert",
            "Callouts, banners, and floating toasts.",
        ))
        .child(demo("alert-callout", &mut d.tabs[14], callouts))
        .child(demo("alert-banner", &mut d.tabs[15], bn))
        .child(demo("alert-toast", &mut d.tabs[16], toast_col))
}
