//! Which compositor draws the desktop, on the Displays page: Hyprland or TessOS's own. A change
//! restarts the session, which closes every app, so a dialog asks first.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use g1::ui::{Element, column, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, dialog_card, modal_backdrop, muted, segmented, settings_row,
    settings_section, tr,
};

use crate::admin::{Admin, Outcome};
use crate::hypr;
use crate::work::{Job, Work};

/// The sessions as `tess-greeter session` knows them, and their names.
const SESSIONS: [(&str, &str); 2] = [(HYPRLAND, "Hyprland"), (PACKAGE, "Tess Compositor")];
pub(crate) const HYPRLAND: &str = "hyprland";
pub(crate) const PACKAGE: &str = "tess-compositor";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct State {
    /// An index of [`SESSIONS`].
    runs: usize,
    installed: bool,
}

#[derive(Default)]
pub(crate) struct CompositorSection {
    state: Option<State>,
    reading: Option<Receiver<State>>,
    /// The one the dialog asks about.
    wanted: Option<usize>,
    open: bool,
    installing: Option<Receiver<Outcome>>,
    switching: Option<Receiver<Result<(), String>>>,
    error: Option<String>,
}

fn read() -> State {
    let version = hypr::request("version").unwrap_or_default();
    State {
        runs: usize::from(version.contains(PACKAGE)),
        installed: Path::new("/usr/bin").join(PACKAGE).exists(),
    }
}

/// Whether the session goes on by itself with another compositor, without a new login.
fn goes_on() -> bool {
    std::env::var_os("TESS_SESSION").is_some()
}

/// Says which session comes next, and ends this one.
pub(crate) fn switch(id: &str, home: &Path) -> Result<(), String> {
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| tr!("XDG_RUNTIME_DIR isn't set"))?;
    let mut files = vec![PathBuf::from(runtime).join("tess-session-next")];
    if !goes_on() {
        // For an automatic login. The login screen asks otherwise.
        files = vec![home.join(".local/state/tessos/session")];
    }
    for file in &files {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        std::fs::write(file, format!("{id}\n")).map_err(|e| {
            tr!(
                "can't write {file}: {error}",
                file = file.display(),
                error = e
            )
        })?;
    }
    let reply = hypr::request("dispatch hl.dsp.exit()");
    if let Err(problem) = &reply {
        for file in &files {
            let _ = std::fs::remove_file(file);
        }
        return Err(problem.clone());
    }
    Ok(())
}

impl CompositorSection {
    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.state.get_or_insert(State {
                runs: 0,
                installed: true,
            });
        } else {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(state) = self.reading.poll() {
            self.state = Some(state);
        }
        if let Some(Err(problem)) = self.switching.poll() {
            self.error = Some(problem);
            self.wanted = None;
        }
        match self.installing.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(_))) => {
                self.installing = None;
                self.go(work);
            }
            Some(Ok(Err(problem))) => {
                self.installing = None;
                self.wanted = None;
                self.error = Some(problem);
            }
            // The password dialog was cancelled.
            Some(Err(TryRecvError::Disconnected)) => {
                self.installing = None;
                self.wanted = None;
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    pub(crate) fn render(&mut self) -> Element {
        let mut section = column().gap(12.0);
        if let Some(error) = &self.error {
            let title = tr!("The compositor was not changed");
            section = section.child(callout(&title, error, Tone::Danger));
        }
        let Some(state) = self.state else {
            return section;
        };
        let shown = self.wanted.unwrap_or(state.runs);
        let busy = self.wanted.is_some();
        let choice = segmented("compositor", &SESSIONS.map(|(_, name)| name), shown).disabled(busy);
        if let Some(picked) = choice.selected()
            && picked != shown
            && !busy
        {
            self.error = None;
            self.wanted = Some(picked);
            self.open = true;
        }
        section.child(settings_section(
            &tr!("Compositor"),
            &tr!("The program that draws the desktop and its windows."),
            vec![settings_row(
                &tr!("Compositor"),
                &tr!(
                    "Tess Compositor is TessOS's own, uses less memory and is experimental. If it \
                     fails, the login screen chooses Hyprland."
                ),
                choice,
            )],
        ))
    }

    /// Asks before the session restarts.
    pub(crate) fn dialog(&mut self, work: &Work, admin: &mut Admin) -> Option<Element> {
        let wanted = self.wanted.filter(|_| self.open)?;
        let (_, name) = SESSIONS[wanted];
        let missing = wanted == 1 && self.state.is_some_and(|state| !state.installed);
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("compositor-cancel");
        let restart =
            btn(&tr!("Restart session"), Variant::Danger, Size::Md).id("compositor-restart");
        let (cancelled, restarted) = (cancel.clicked(), restart.clicked());
        let mut body = column().gap(8.0);
        if missing {
            body = body.child(muted(&tr!("{name} is installed first.", name = name)));
        }
        if !goes_on() && !work.simulated() {
            body = body.child(muted(&tr!(
                "On the login screen, choose {name} as the session.",
                name = name
            )));
        }
        let card = dialog_card(
            &tr!("Restart your session?"),
            &tr!(
                "Changing to {name} restarts your session. This will close your apps, so save your \
                 work first.",
                name = name
            ),
            body,
            row().gap(8.0).child(cancel).child(restart),
        );
        let dialog = modal_backdrop(card, &mut self.open);
        if restarted {
            self.open = false;
            if missing {
                let what = tr!("Install {name}, then restart your session.", name = name);
                self.installing = Some(admin.ask(what, |sudo| {
                    let pacman = ["/usr/bin/pacman", "-S", "--needed", "--noconfirm", PACKAGE];
                    let command = tess_plugins::fresh(&pacman);
                    let words: Vec<&str> = command.iter().map(String::as_str).collect();
                    let (program, arguments) =
                        words.split_first().ok_or_else(|| tr!("nothing to run"))?;
                    sudo.run(program, arguments)?;
                    Ok(String::new())
                }));
            } else {
                self.go(work);
            }
            return None;
        }
        if cancelled {
            self.open = false;
        }
        if !self.open {
            self.wanted = None;
            return None;
        }
        Some(dialog)
    }

    fn go(&mut self, work: &Work) {
        let Some(wanted) = self.wanted else {
            return;
        };
        match work.home.clone() {
            Some(home) => {
                let (id, _) = SESSIONS[wanted];
                self.switching = Some(work.spawn(move || switch(id, &home)));
            }
            None => {
                self.wanted = None;
                if let Some(state) = &mut self.state {
                    state.runs = wanted;
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn uninstall(&mut self) {
        self.state = Some(State {
            runs: 0,
            installed: false,
        });
    }

    #[cfg(test)]
    pub(crate) fn runs(&self) -> Option<&'static str> {
        self.state.map(|state| SESSIONS[state.runs].0)
    }
}
