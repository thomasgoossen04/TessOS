//! The Plugins page, which shares its list and changes with `tess-store`. It also knows which pages
//! of the settings belong to a plugin that is installed.

use g1::uic::tr;
use std::sync::mpsc::{Receiver, TryRecvError};

use g1::ui::{Element, column};
use g1::uic::{Tone, callout, muted};
use tess_plugins::Plugin;
use tess_store::plugins;
use tess_store::plugins_ui::{self, Action};

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

#[derive(Default)]
struct Listing {
    all: Vec<Plugin>,
    installed: Vec<String>,
    on: Vec<String>,
}

pub(crate) struct PluginsPage {
    listing: Option<Listing>,
    reading: Option<Receiver<Listing>>,
    applying: Option<(Action, Receiver<Outcome>)>,
    notice: Option<(Tone, String)>,
}

fn read() -> Listing {
    let all = tess_plugins::all();
    let installed = all.iter().filter(|plugin| plugin.installed());
    Listing {
        installed: installed.map(|plugin| plugin.id.clone()).collect(),
        on: plugins::enabled(),
        all,
    }
}

impl Listing {
    /// What the action would leave, for simulation.
    fn simulate(&mut self, action: &Action) {
        let set = |ids: &mut Vec<String>, id: &str, on: bool| {
            ids.retain(|known| known != id);
            if on {
                ids.push(id.into());
            }
        };
        match action {
            Action::Install(plugin) | Action::Remove(plugin) => {
                let on = matches!(action, Action::Install(_));
                set(&mut self.installed, &plugin.id, on);
                set(&mut self.on, &plugin.id, on);
            }
            Action::Switch(plugin, on) => set(&mut self.on, &plugin.id, *on),
            Action::Open(_) => {}
        }
    }
}

impl PluginsPage {
    pub(crate) fn new() -> PluginsPage {
        PluginsPage {
            listing: None,
            reading: None,
            applying: None,
            notice: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.listing.get_or_insert_with(|| Listing {
                all: tess_plugins::all(),
                installed: vec!["music".into(), "syncthing".into(), "tailscale".into()],
                on: vec!["music".into(), "syncthing".into(), "tailscale".into()],
            });
        } else if self.reading.is_none() {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(listing) = self.reading.poll() {
            self.listing = Some(listing);
        }
        let Some((action, answer)) = &self.applying else {
            return;
        };
        match answer.try_recv() {
            Ok(outcome) => {
                if let (true, true, Some(listing)) =
                    (work.simulated(), outcome.is_ok(), &mut self.listing)
                {
                    listing.simulate(action);
                }
                self.notice = Some(match outcome {
                    Ok(said) => (Tone::Success, said),
                    Err(error) => (Tone::Danger, error),
                });
                self.applying = None;
                self.refresh(work);
            }
            // The dialog was cancelled.
            Err(TryRecvError::Disconnected) => self.applying = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Whether the plugin with the page `page` is installed; `None` until that was read.
    pub(crate) fn has_page(&self, page: &str) -> Option<bool> {
        let listing = self.listing.as_ref()?;
        let mut plugins = listing
            .all
            .iter()
            .filter(|p| listing.installed.contains(&p.id));
        Some(plugins.any(|plugin| plugin.settings == page))
    }

    /// The page, and the name of another one the owner asked for.
    pub(crate) fn render(&mut self, work: &Work, admin: &mut Admin) -> (Element, Option<String>) {
        let mut page = column().gap(14.0);
        let Some(listing) = &self.listing else {
            return (page.child(muted(&tr!("Reading the plugins…"))), None);
        };
        if let Some((action, _)) = self.applying.as_ref().filter(|_| !admin.asking()) {
            page = page.child(muted(&match action {
                Action::Install(plugin) => tr!("Installing {name}…", name = plugin.name),
                Action::Remove(plugin) => tr!("Removing {name}…", name = plugin.name),
                Action::Switch(plugin, _) | Action::Open(plugin) => {
                    tr!("Switching {name}…", name = plugin.name)
                }
            }));
        } else if let Some((tone, said)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("That didn't work")
            } else {
                tr!("Done")
            };
            page = page.child(callout(&title, said, *tone));
        }
        let (list, asked) = plugins_ui::render(
            &listing.all,
            |plugin| listing.installed.contains(&plugin.id),
            |plugin| listing.on.contains(&plugin.id),
            self.applying.is_some(),
        );
        let page = page.child(list);
        let Some(action) = asked else {
            return (page, None);
        };
        self.notice = None;
        let answer = match action.clone() {
            Action::Open(plugin) => return (page, Some(plugin.settings)),
            Action::Switch(plugin, on) => {
                let simulated = work.simulated();
                work.spawn(move || {
                    if simulated {
                        Ok(tr!("Simulated: switched {name}.", name = plugin.name))
                    } else {
                        plugins::switch(&plugin, on)
                    }
                })
            }
            Action::Install(plugin) => admin
                .ask(tr!("Install {name}.", name = plugin.name), move |sudo| {
                    plugins::install(&plugin, &|program, args| sudo.run(program, args))
                }),
            Action::Remove(plugin) => admin.ask(
                tr!(
                    "Remove {name}. What you made with it stays.",
                    name = plugin.name
                ),
                move |sudo| plugins::remove(&plugin, &|program, args| sudo.run(program, args)),
            ),
        };
        self.applying = Some((action, answer));
        (page, None)
    }
}
