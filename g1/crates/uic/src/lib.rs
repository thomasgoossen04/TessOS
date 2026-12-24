//! Themeable UI components for `g1-ui`.
//!
//! Ships 18 peer house styles loaded from `crates/uic/themes.json`, 25 color schemes, 16 OKLCH seed colors (plus
//! `Seed::Original` and `Seed::Custom`), the Lucide 1.89.0 vector icon set, and a full set of
//! buttons, inputs, navigation, overlays, data displays, charts, layout shells, widgets, rich text views,
//! and translations (`tr!`, `trn!`, [`Catalog`]). See `docs/uic/index.md`.

mod backdrop;
mod badge;
mod bootstrap_icons;
mod button;
mod card;
mod chart;
mod clipboard;
mod colors;
mod data;
mod diff;
mod heroicons_solid;
mod i18n;
mod icon_sets;
mod icons;
mod inputs;
mod layout_shell;
mod lucide_data;
mod motion;
mod navigation;
mod octicons;
mod overlays;
mod phosphor_fill;
mod pixelarticons;
mod rich_text;
mod scheme;
mod seed;
mod svg_path;
mod table;
mod tabler_filled;
mod text_area;
mod theme;
mod tokens;
mod typography;
mod widgets;

pub use backdrop::theme_backdrop;
pub use badge::{avatar, badge, status_dot};
pub use button::{
    btn, btn_danger, btn_ghost, btn_outline, btn_primary, btn_secondary, icon_button, kbd,
    ui_icon_button,
};
pub use card::{callout, card, card_header, panel_frame, separator, stat_card};
pub use chart::{
    Candle, Chart, candlestick_chart, chart, donut_chart, heatmap_chart, pie_chart, radar_chart,
};
pub use colors::ThemeColors;
pub use data::{
    ToastPosition, Toasts, avatar_group, banner, dialog_card, empty_state, kv_row, kv_text,
    modal_backdrop, skeleton, skeleton_card, table_header, table_row, table_row_height,
    timeline_item, toast, toast_layer, topbar, tree_item,
};
pub use diff::{Diff, DiffKind, DiffLine, diff_view};
pub use g1_ui::Motion;
pub use i18n::{Catalog, set_catalog, translate, translate_plural, untranslated};
pub use icons::{
    IconSet, LucideIcon, UiIcon, icon, icon_in_set, icon_muted, icon_styled, prewarm_icons,
    ui_icon, ui_icon_muted, ui_icon_styled,
};
pub use inputs::{
    checkbox, field, number_stepper, progress_bar, radio_group, search_input, select,
    select_scrolling, slider, switch_toggle, tag_chip, text_field, toggle_group,
};
pub use layout_shell::{
    app_shell, collapsible_sidebar, master_detail, resizable_split, settings_row, settings_section,
    sidebar_toggle, split_pane, status_bar,
};
pub use motion::{persistent, presence};
pub use navigation::{
    accordion, breadcrumb, segmented, sidebar_item, sidebar_item_icon, sidebar_item_ui_icon, tabs,
};
pub use overlays::{
    command_palette, drawer, menu_item, pagination, popover_menu, stepper, tooltip,
};
pub use rich_text::{
    code_block, code_block_highlighted, code_view, diff_viewer, log_viewer, markdown,
};
pub use scheme::{Hue, SCHEMES, Scheme, SchemeColors, apply_scheme};
pub use seed::{Seed, apply_seed};
pub use table::{Column, DataTable, RowSelection, TableState, data_table, table_cell};
pub use text_area::{TextArea, text_area};
pub use theme::{
    Density, FieldStyle, Material, Mode, Palette, ThemeDef, ThemePreset, ThemeStyle, TitleStyle,
    UicTheme, apply_theme, current_theme, ornate,
};
pub use tokens::{
    Size, Tone, Variant, size_height, size_pad_x, size_text, tone_border, tone_color, tone_surface,
    tone_text,
};
pub use typography::{
    blockquote, body_text, heading, inline_code, lead, link_text, muted, overline,
};
pub use widgets::{alert_dialog, color_picker, filter_bar, notification_item, sparkline};

#[cfg(doctest)]
#[doc = include_str!("../../../docs/uic/index.md")]
struct DocsIndex;
