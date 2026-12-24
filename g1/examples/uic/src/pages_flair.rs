//! The Flair showcase: the same components plain and ornate, chosen one by one.

use g1::ui::{Element, column, row};
use g1::uic::{
    ThemePreset, body_text, btn_primary, card, card_header, current_theme, heading, muted, ornate,
    segmented, switch_toggle, theme_backdrop,
};

use crate::doc::{demo, page, sub};
use crate::state::Demo;

/// The themes with the most to show, to try without leaving the page.
const SHOWY: [ThemePreset; 7] = [
    ThemePreset::Glass,
    ThemePreset::Classic,
    ThemePreset::Bauhaus,
    ThemePreset::Terminal,
    ThemePreset::Blueprint,
    ThemePreset::Game,
    ThemePreset::Pixel,
];

fn sample(frame: Element, header: Element, action: Element) -> Element {
    frame
        .width(300.0)
        .child(header)
        .child(body_text("Three new messages since this morning."))
        .child(row().child(action))
}

pub(crate) fn flair(d: &mut Demo) -> Element {
    let current = SHOWY
        .iter()
        .position(|&preset| preset == d.preset())
        .unwrap_or(SHOWY.len());
    let themes = segmented("flair-theme", &SHOWY.map(ThemePreset::name), current);
    if let Some(i) = themes.selected()
        && let Some(index) = ThemePreset::ALL.iter().position(|&p| p == SHOWY[i])
    {
        d.preset_idx = index;
    }

    let cards = row()
        .gap(20.0)
        .child(column().gap(6.0).child(muted("Default")).child(sample(
            card(),
            card_header("Inbox", "Plain"),
            btn_primary("Open"),
        )))
        .child(column().gap(6.0).child(muted("ornate")).child(sample(
            ornate(card),
            ornate(|| card_header("Inbox", "Ornate")),
            ornate(|| btn_primary("Open")),
        )));

    let titles = column()
        .gap(8.0)
        .child(heading("Weekly report", 2))
        .child(ornate(|| heading("Weekly report", 2)));

    let mut scene = column().width(440.0).height(220.0).padding(24.0).clip();
    let t = current_theme();
    scene = scene.rounded(t.style.panel_radius);
    scene = match theme_backdrop(&t) {
        Some(backdrop) => scene.child(backdrop),
        None => scene.background(t.palette.canvas),
    };
    scene = scene.child(sample(
        card(),
        card_header("Over a backdrop", "Placed in this panel only"),
        btn_primary("Open"),
    ));

    column()
        .gap(16.0)
        .child(page(
            "Showcase",
            "Flair",
            "Components are plain by default. Each one asks for its theme's decorations.",
        ))
        .child(themes)
        .child(sub("Cards", "Wrap one call: ornate(|| card_header(..))."))
        .child(demo("flair-cards", &mut d.tabs[48], cards))
        .child(sub("Titles", "Plain above, ornate below."))
        .child(demo("flair-titles", &mut d.tabs[49], titles))
        .child(sub(
            "Backdrops",
            "theme_backdrop puts the scenery behind any element (Glass, Terminal, Blueprint, Game, Pixel).",
        ))
        .child(demo("flair-backdrop", &mut d.tabs[63], scene))
        .child(switch_toggle(
            "Behind the whole window: ornate(|| app_shell(..))",
            &mut d.window_backdrop,
        ))
}
