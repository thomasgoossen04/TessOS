//! The list of plugins, shared by the Plugins pages of `tess-store` and `tess-settings`.

use g1::ui::{Element, ElementId, column, label, row};
use g1::uic::{Size, Tone, Variant, badge, btn, current_theme, heading, panel_frame, tr, ui_icon};
use tess_plugins::Plugin;

/// What the plugins are, for the top of a page.
pub const ABOUT: &str =
    "Bigger extras that TessOS sets up for you, in your theme and updated with the system.";

/// Translated description of what plugins are, for the top of a page.
pub fn about() -> String {
    tr!("Bigger extras that TessOS sets up for you, in your theme and updated with the system.")
}

/// What the owner asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Install(Plugin),
    Remove(Plugin),
    /// Turns it on or off and leaves it installed.
    Switch(Plugin, bool),
    /// Opens the plugin's page in Settings.
    Open(Plugin),
}

/// The plugins as cards. `installed` and `on` answer for one plugin; while `busy` the buttons are
/// disabled.
pub fn render(
    plugins: &[Plugin],
    installed: impl Fn(&Plugin) -> bool,
    on: impl Fn(&Plugin) -> bool,
    busy: bool,
) -> (Element, Option<Action>) {
    let mut asked = None;
    let mut list = column().gap(12.0);
    for plugin in plugins {
        list = list.child(card(
            plugin,
            installed(plugin),
            on(plugin),
            busy,
            &mut asked,
        ));
    }
    (list, asked)
}

fn card(
    plugin: &Plugin,
    installed: bool,
    on: bool,
    busy: bool,
    asked: &mut Option<Action>,
) -> Element {
    let t = current_theme();
    let mut button = |name: &str, text: &str, variant: Variant, action: Action| {
        let id = ElementId::new(&format!("plugin-{name}-{}", plugin.id));
        let button = btn(text, variant, Size::Sm).id(id).disabled(busy);
        if button.clicked() {
            *asked = Some(action);
        }
        button
    };
    let mut actions = row().gap(6.0).align_center();
    if installed {
        let (state, tone, turn) = if on {
            (tr!("On"), Tone::Success, tr!("Turn off"))
        } else {
            (tr!("Off"), Tone::Neutral, tr!("Turn on"))
        };
        actions = actions.child(badge(&state, tone));
        if on && !plugin.settings.is_empty() {
            let open = Action::Open(plugin.clone());
            actions = actions.child(button("open", &tr!("Set up"), Variant::Primary, open));
        }
        let switch = Action::Switch(plugin.clone(), !on);
        let remove = Action::Remove(plugin.clone());
        actions = actions
            .child(button("switch", &turn, Variant::Outline, switch))
            .child(button("remove", &tr!("Remove"), Variant::Outline, remove));
    } else {
        let install = Action::Install(plugin.clone());
        actions = actions.child(button(
            "install",
            &tr!("Install"),
            Variant::Primary,
            install,
        ));
    }
    panel_frame(
        column()
            .full_width()
            .padding(16.0)
            .gap(10.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .border(t.style.border_width.max(1.0), t.panel_border())
            .rounded(t.style.panel_radius)
            .child(
                row()
                    .gap(12.0)
                    .align_center()
                    .child(ui_icon(plugin.icon(), 24.0))
                    .child(heading(&plugin.name, 3).grow(1.0))
                    .child(actions.shrink(0.0)),
            )
            .child(
                label(&plugin.summary)
                    .text_size(12.5)
                    .text_color(t.palette.muted)
                    .line_height(1.4),
            ),
    )
}
