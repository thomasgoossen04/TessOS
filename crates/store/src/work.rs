//! Background worker for package queries, searches, installs, removals, updates and theme reloads.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use g1::ui::Waker;
use g1::uic::tr;
use tess_plugins::Plugin;
use tess_ui::Appearance;

use tess_store::pacman::{self, InstalledPkg, PkgSource, SearchResult, UpdateReport};
use tess_store::plugins;
use tess_store::progress;
use tess_store::snapshots::{self, Action, Listing};

/// Commands sent from the UI thread to the background worker.
pub(crate) enum Command {
    SetWaker(Waker),
    LoadInstalled,
    CheckUpdates,
    Search {
        id: u64,
        query: String,
        include_aur: bool,
    },
    Install {
        pkg: String,
        source: PkgSource,
        password: Option<String>,
    },
    Remove {
        pkg: String,
        password: Option<String>,
    },
    UpdateSystem {
        include_aur: bool,
        password: Option<String>,
    },
    ReadSnapshots,
    Snapshot {
        action: Action,
        password: Option<String>,
    },
    SwitchPlugin {
        plugin: Plugin,
        on: bool,
    },
    /// In simulation, makes every action from here on fail.
    FailActions,
    Stop,
}

/// Messages sent from the background worker back to the UI thread.
pub(crate) enum Event {
    Installed {
        list: Arc<Vec<InstalledPkg>>,
        map: Arc<HashMap<String, String>>,
    },
    /// The plugins there are, and the ids of the ones that are on.
    Plugins {
        all: Vec<Plugin>,
        on: Vec<String>,
    },
    Updates(UpdateReport),
    Snapshots(Result<Listing, String>),
    SearchResults {
        id: u64,
        results: Result<Vec<SearchResult>, String>,
    },
    /// How the running update goes on.
    Progress(progress::Event),
    ActionDone {
        ok: bool,
        title: String,
        message: String,
    },
    Theme(Appearance),
}

pub(crate) struct Worker {
    tx: Sender<Command>,
    rx: Receiver<Event>,
}

impl Worker {
    pub(crate) fn spawn(simulate: bool, look: Appearance) -> Worker {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        thread::spawn(move || run_worker(simulate, look, cmd_rx, evt_tx));
        Worker {
            tx: cmd_tx,
            rx: evt_rx,
        }
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        let _ = self.tx.send(Command::SetWaker(waker));
    }

    pub(crate) fn fail_actions(&self) {
        let _ = self.tx.send(Command::FailActions);
    }

    pub(crate) fn load_installed(&self) {
        let _ = self.tx.send(Command::LoadInstalled);
    }

    pub(crate) fn check_updates(&self) {
        let _ = self.tx.send(Command::CheckUpdates);
    }

    pub(crate) fn search(&self, id: u64, query: String, include_aur: bool) {
        let _ = self.tx.send(Command::Search {
            id,
            query,
            include_aur,
        });
    }

    pub(crate) fn install(&self, pkg: String, source: PkgSource, password: Option<String>) {
        let _ = self.tx.send(Command::Install {
            pkg,
            source,
            password,
        });
    }

    pub(crate) fn remove(&self, pkg: String, password: Option<String>) {
        let _ = self.tx.send(Command::Remove { pkg, password });
    }

    pub(crate) fn update_system(&self, include_aur: bool, password: Option<String>) {
        let _ = self.tx.send(Command::UpdateSystem {
            include_aur,
            password,
        });
    }

    pub(crate) fn read_snapshots(&self) {
        let _ = self.tx.send(Command::ReadSnapshots);
    }

    pub(crate) fn snapshot(&self, action: Action, password: Option<String>) {
        let _ = self.tx.send(Command::Snapshot { action, password });
    }

    pub(crate) fn switch_plugin(&self, plugin: Plugin, on: bool) {
        let _ = self.tx.send(Command::SwitchPlugin { plugin, on });
    }

    pub(crate) fn drain(&self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

fn run_worker(simulate: bool, mut look: Appearance, rx: Receiver<Command>, tx: Sender<Event>) {
    let mut waker = Waker::default();
    let mut sim_installed = pacman::simulated_installed();
    let mut sim_updates = pacman::simulated_updates();
    let mut sim_snapshots = snapshots::simulated();
    let mut last_theme_check = Instant::now();

    let mut sim_on: Vec<String> = Vec::new();
    let mut fail = false;

    let send_plugins = |sim_on: &[String], tx: &Sender<Event>| {
        let on = if simulate {
            sim_on.to_vec()
        } else {
            plugins::enabled()
        };
        let all = tess_plugins::all();
        tx.send(Event::Plugins { all, on }).is_ok()
    };
    let send_installed = |list: Vec<InstalledPkg>, tx: &Sender<Event>| {
        let map = Arc::new(pacman::installed_map(&list));
        let list = Arc::new(list);
        tx.send(Event::Installed { list, map }).is_ok()
    };

    // Initial load of installed packages.
    let initial = if simulate {
        sim_installed.clone()
    } else {
        pacman::read_installed()
    };
    if !send_plugins(&sim_on, &tx) || !send_installed(initial, &tx) {
        return;
    }
    waker.wake();

    loop {
        let cmd = match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };

        if !simulate && last_theme_check.elapsed() >= Duration::from_secs(2) {
            last_theme_check = Instant::now();
            let fresh = Appearance::load();
            if fresh != look {
                look = fresh;
                let _ = tx.send(Event::Theme(fresh));
                waker.wake();
            }
        }

        let Some(cmd) = cmd else { continue };
        match cmd {
            Command::Stop => return,
            Command::FailActions => fail = simulate,
            Command::SetWaker(w) => {
                waker = w;
            }
            Command::LoadInstalled => {
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                if !send_plugins(&sim_on, &tx) || !send_installed(list, &tx) {
                    return;
                }
                waker.wake();
            }
            Command::ReadSnapshots => {
                let listing = if simulate {
                    Ok(sim_snapshots.clone())
                } else {
                    snapshots::read()
                };
                if tx.send(Event::Snapshots(listing)).is_err() {
                    return;
                }
                waker.wake();
            }
            Command::Snapshot { action, password } => {
                let outcome = if fail {
                    Err(simulated_failure())
                } else if simulate {
                    action.simulate(&mut sim_snapshots);
                    Ok(())
                } else {
                    let (program, args) = action.command();
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    pacman::run_sudo(password.as_deref().unwrap_or(""), program, &args)
                };
                let (ok, message) = match outcome {
                    Ok(()) => (true, action.translated_done()),
                    Err(err) => (false, err),
                };
                let title = match (&action, ok) {
                    (Action::Create, true) => tr!("Snapshot taken"),
                    (Action::Create, false) => tr!("Could not take a snapshot"),
                    (Action::RollBack { .. }, true) => tr!("Rolled back"),
                    (Action::RollBack { .. }, false) => tr!("Could not roll back"),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                waker.wake();
            }
            Command::SwitchPlugin { plugin, on } => {
                let outcome = if fail {
                    Err(simulated_failure())
                } else if simulate {
                    sim_on.retain(|id| *id != plugin.id);
                    if on {
                        sim_on.push(plugin.id.clone());
                    }
                    Ok(if on {
                        plugins::next(&plugin)
                    } else {
                        tr!("It stays installed.")
                    })
                } else {
                    plugins::switch(&plugin, on)
                };
                let name = &plugin.name;
                let (ok, title, message) = match outcome {
                    Ok(message) => {
                        let title = if on {
                            tr!("{name} is on", name = name)
                        } else {
                            tr!("{name} is off", name = name)
                        };
                        (true, title, message)
                    }
                    Err(error) => (false, tr!("Could not switch {name}", name = name), error),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                let _ = send_plugins(&sim_on, &tx);
                waker.wake();
            }
            Command::CheckUpdates => {
                let report = if simulate {
                    sim_updates.clone()
                } else {
                    pacman::check_updates()
                };
                if tx.send(Event::Updates(report)).is_err() {
                    return;
                }
                waker.wake();
            }
            Command::Search {
                id,
                query,
                include_aur,
            } => {
                let results = if simulate {
                    let map = pacman::installed_map(&sim_installed);
                    let mut list = pacman::simulated_search(&query, &map);
                    if !include_aur {
                        list.retain(|r| r.source != PkgSource::Aur);
                    }
                    Ok(list)
                } else {
                    pacman::search_packages(&query, include_aur)
                };
                if tx.send(Event::SearchResults { id, results }).is_err() {
                    return;
                }
                waker.wake();
            }
            Command::Install {
                pkg,
                source,
                password,
            } => {
                let outcome = if fail {
                    Err(simulated_failure())
                } else if simulate {
                    if !sim_installed.iter().any(|p| p.name == pkg) {
                        sim_installed.push(InstalledPkg {
                            name: pkg.clone(),
                            version: "1.0.0-1".into(),
                            explicit: true,
                            foreign: source == PkgSource::Aur,
                            forked: false,
                            is_tess: pkg.starts_with("tess-"),
                            name_lower: pkg.to_lowercase(),
                        });
                        sim_installed.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
                        sim_on.extend(plugins::of_package(&pkg).map(|plugin| plugin.id));
                    }
                    Ok(tr!("Installed {pkg}.", pkg = pkg))
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    match (source, plugins::of_package(&pkg)) {
                        (PkgSource::Aur, _) => pacman::install_aur_with_sudo(pw, &pkg),
                        (_, Some(plugin)) => plugins::install(&plugin, &|program, args| {
                            pacman::run_sudo(pw, program, args)
                        }),
                        (_, None) => pacman::install_official_with_sudo(pw, &pkg),
                    }
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, tr!("Installed {pkg}", pkg = pkg), msg),
                    Err(err) => (false, tr!("Could not install {pkg}", pkg = pkg), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                let _ = send_plugins(&sim_on, &tx);
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                let _ = send_installed(list, &tx);
                waker.wake();
            }
            Command::Remove { pkg, password } => {
                let outcome = if fail {
                    Err(simulated_failure())
                } else if simulate {
                    sim_installed.retain(|p| p.name != pkg);
                    if let Some(plugin) = plugins::of_package(&pkg) {
                        sim_on.retain(|id| *id != plugin.id);
                    }
                    Ok(tr!("Removed {pkg}.", pkg = pkg))
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    match plugins::of_package(&pkg) {
                        Some(plugin) => plugins::remove(&plugin, &|program, args| {
                            pacman::run_sudo(pw, program, args)
                        }),
                        None => pacman::remove_with_sudo(pw, &pkg),
                    }
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, tr!("Removed {pkg}", pkg = pkg), msg),
                    Err(err) => (false, tr!("Could not remove {pkg}", pkg = pkg), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                let _ = send_plugins(&sim_on, &tx);
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                let _ = send_installed(list, &tx);
                waker.wake();
            }
            Command::UpdateSystem {
                include_aur,
                password,
            } => {
                let report = |event| {
                    // The update goes on when the window is gone.
                    drop(tx.send(Event::Progress(event)));
                    waker.wake();
                };
                let outcome = if fail {
                    Err(simulated_failure())
                } else if simulate {
                    let pace = Duration::from_millis(if cfg!(test) { 1 } else { 400 });
                    progress::simulate(&report, include_aur, pace);
                    if include_aur {
                        sim_updates.updates.clear();
                    } else {
                        sim_updates.updates.retain(|u| u.source == PkgSource::Aur);
                    }
                    Ok(tr!("System packages updated."))
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    let aur = include_aur.then_some(pw);
                    progress::update(&report, aur, |program, args, on_line| {
                        pacman::follow_sudo(pw, program, args, on_line)
                    })
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, tr!("Updates installed"), msg),
                    Err(err) => (false, tr!("Update failed"), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                // Looking for what is left to update takes a while.
                waker.wake();
                let report = if simulate {
                    sim_updates.clone()
                } else {
                    pacman::check_updates()
                };
                let _ = tx.send(Event::Updates(report));
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                let _ = send_installed(list, &tx);
                waker.wake();
            }
        }
    }
}

/// What `pacman` could say when it fails, long enough to scroll.
fn simulated_failure() -> String {
    let mut said = String::from("error: failed to commit transaction (conflicting files)");
    for n in 1..=20 {
        said.push_str(&format!(
            "\nsample: /usr/share/sample/file-{n} exists in filesystem"
        ));
    }
    said.push_str("\nErrors occurred, no packages were upgraded.");
    said
}
