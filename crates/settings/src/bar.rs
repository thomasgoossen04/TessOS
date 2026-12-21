//! The Bar & dock page: the bar modes of desktop setup, and each panel's edge and style.
//! A choice applies at once: the bar and `tess-shell` follow their files.

use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, ElementId, column, label, row};
use g1::uic::{Tone, callout, muted, segmented, settings_row, settings_section, switch_toggle};
use tess_bar::{Edge, Preset, SetupPanels, preview};

use crate::appearance::{pick, save_setup_state, write};
use crate::work::{Job, Work};

pub(crate) struct BarPage {
    /// What the page shows and the owner chose.
    pub(crate) panels: SetupPanels,
    /// What the files have, or are being given by `job`; `None` until they were read.
    applied: Option<SetupPanels>,
    load: Option<Receiver<SetupPanels>>,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
}

impl BarPage {
    pub(crate) fn new() -> BarPage {
        BarPage {
            panels: SetupPanels::default(),
            applied: None,
            load: None,
            job: None,
            error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.applied.get_or_insert(self.panels);
            return;
        };
        // What is being applied is newer than the files.
        if self.job.is_none() {
            self.load = Some(work.spawn(move || read(&home)));
        }
    }

    /// Applies the latest choice once the one before it is done.
    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(result) = self.job.poll() {
            self.job = None;
            self.error = result.err().unwrap_or_default();
            if !self.error.is_empty() {
                self.refresh(work);
            }
        }
        if self.job.is_none()
            && let Some(panels) = self.load.poll()
        {
            self.panels = panels;
            self.applied = Some(panels);
        }
        if self.job.is_none() && self.applied.is_some_and(|applied| applied != self.panels) {
            self.applied = Some(self.panels);
            // Older than the choice.
            self.load = None;
            if let Some(home) = work.home.clone() {
                let panels = self.panels;
                self.job = Some(work.spawn(move || apply(&home, panels)));
            }
        }
    }

    pub(crate) fn render(&mut self) -> Element {
        if self.applied.is_none() {
            return muted("Reading the bar's settings…");
        }
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(
                "Could not change the bar",
                &self.error,
                Tone::Danger,
            ));
        }
        page.child(self.modes())
            .child(self.bar())
            .child(self.taskbar())
            .child(muted(
                "The modules in the bar and scripts of your own are in ~/.config/tessos/bar.conf. \
                 What you changed there stays when you choose another mode.",
            ))
    }

    fn modes(&mut self) -> Element {
        let active = self.panels.matching_preset();
        let mut tiles = row().gap(8.0).padding(12.0);
        for preset in Preset::ALL {
            let tile = pick(
                &format!("bar-mode {}", preset.label()),
                active == Some(preset),
                column()
                    .gap(6.0)
                    .child(preview::mini(SetupPanels::from_preset(preset)))
                    .child(label(preset.label()).text_size(12.0)),
            )
            .padding(8.0);
            if tile.clicked() {
                self.panels = SetupPanels::from_preset(preset);
            }
            tiles = tiles.child(tile);
        }
        settings_section(
            "Mode",
            "Where the bar and the open windows are.",
            vec![tiles],
        )
    }

    fn bar(&mut self) -> Element {
        let panels = &mut self.panels;
        let mut rows = vec![settings_row(
            "Show the bar",
            "The start menu, workspaces, clock and status.",
            switch("bar-enabled", &mut panels.bar_enabled),
        )];
        if panels.bar_enabled {
            rows.push(settings_row(
                "Position",
                "The edge of the screen it sits at.",
                edges("bar-edge", &mut panels.bar_edge),
            ));
            rows.push(settings_row(
                "Open windows in the bar",
                "Shows the open windows and pinned apps beside the workspaces.",
                switch("bar-windows", &mut panels.windows_in_bar),
            ));
        }
        settings_section("Bar", "", rows)
    }

    fn taskbar(&mut self) -> Element {
        let panels = &mut self.panels;
        let mut rows = vec![settings_row(
            "Show the taskbar",
            "The open windows and pinned apps in a panel of their own.",
            switch("taskbar-enabled", &mut panels.taskbar_enabled),
        )];
        if panels.taskbar_enabled {
            rows.push(settings_row(
                "Position",
                "The edge of the screen it sits at.",
                edges("taskbar-edge", &mut panels.taskbar_edge),
            ));
            rows.push(settings_row(
                "Floating dock",
                "A centered panel as long as its apps, instead of one along the whole edge.",
                switch("taskbar-dock", &mut panels.taskbar_dock),
            ));
        }
        settings_section("Taskbar and dock", "", rows)
    }
}

/// A switch that is found by `id`. Its own element keeps the id it takes clicks with.
fn switch(id: &str, on: &mut bool) -> Element {
    row().id(ElementId::new(id)).child(switch_toggle("", on))
}

fn edges(id: &str, edge: &mut Edge) -> Element {
    let names = Edge::ALL.map(Edge::label);
    let active = Edge::ALL.iter().position(|e| e == edge).unwrap_or(0);
    let choice = segmented(id, &names, active);
    if let Some(picked) = choice.selected() {
        *edge = Edge::ALL[picked];
    }
    choice
}

/// The owner's `bar.conf` and `shell.conf`. A missing file is empty; one that can't be read must
/// not be written over.
fn files(home: &Path) -> Result<[String; 2], String> {
    let read = |name: &str| {
        let path = home.join(".config/tessos").join(name);
        match std::fs::read_to_string(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("can't read {}: {e}", path.display()))
            }
            text => Ok(text.unwrap_or_default()),
        }
    };
    Ok([read("bar.conf")?, read("shell.conf")?])
}

fn read(home: &Path) -> SetupPanels {
    let [bar, shell] = files(home).unwrap_or_default();
    SetupPanels::read(&bar, &shell)
}

fn apply(home: &Path, panels: SetupPanels) -> Result<(), String> {
    let [bar, shell] = files(home)?;
    let config = home.join(".config/tessos");
    write(
        &config.join("bar.conf"),
        &tess_bar::update_bar_conf(&bar, &shell, panels),
    )?;
    write(
        &config.join("shell.conf"),
        &tess_bar::update_shell_conf(&shell, panels),
    )?;
    let edge = |edge: Edge| format!("\"{}\"", edge.name());
    save_setup_state(
        home,
        &[
            ("bar_configured", "true".into()),
            ("bar_enabled", panels.bar_enabled.to_string()),
            ("bar_edge", edge(panels.bar_edge)),
            ("taskbar_enabled", panels.taskbar_enabled.to_string()),
            ("taskbar_edge", edge(panels.taskbar_edge)),
            ("taskbar_dock", panels.taskbar_dock.to_string()),
            ("windows_in_bar", panels.windows_in_bar.to_string()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_reaches_the_files_and_setup() {
        let home = std::env::temp_dir().join(format!("tess-settings-bar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let state = home.join(".local/state/tessos/completed.json");
        write(
            &state,
            r#"{"page":7,"bar_enabled":false,"bar_edge":"top","windows_in_bar":false}"#,
        )
        .expect("state");
        write(
            &home.join(".config/tessos/shell.conf"),
            "[clock]\nanchor = top\n",
        )
        .expect("shell.conf");
        for preset in Preset::ALL {
            apply(&home, SetupPanels::from_preset(preset)).expect("apply");
            assert_eq!(read(&home).matching_preset(), Some(preset));
        }
        apply(&home, SetupPanels::from_preset(Preset::Windows)).expect("apply");
        let [_, shell] = files(&home).expect("files");
        assert!(shell.starts_with("[clock]\nanchor = top\n"));
        assert_eq!(
            std::fs::read_to_string(&state).expect("state"),
            r#"{"page":7,"bar_enabled":true,"bar_edge":"bottom","windows_in_bar":true,"bar_configured":true,"taskbar_enabled":false,"taskbar_edge":"bottom","taskbar_dock":false}"#
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
