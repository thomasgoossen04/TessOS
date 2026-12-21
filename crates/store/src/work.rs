//! Background worker for package queries, searches, installs, removals, updates and theme reloads.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use g1::ui::Waker;
use tess_ui::Appearance;

use tess_store::pacman::{self, InstalledPkg, PkgSource, SearchResult, UpdateReport};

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
    Stop,
}

/// Messages sent from the background worker back to the UI thread.
pub(crate) enum Event {
    Installed {
        list: Arc<Vec<InstalledPkg>>,
        map: Arc<HashMap<String, String>>,
    },
    Updates(UpdateReport),
    SearchResults {
        id: u64,
        results: Result<Vec<SearchResult>, String>,
    },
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
    let mut last_theme_check = Instant::now();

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
    if !send_installed(initial, &tx) {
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
            Command::SetWaker(w) => {
                waker = w;
            }
            Command::LoadInstalled => {
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                if !send_installed(list, &tx) {
                    return;
                }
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
                let outcome = if simulate {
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
                    }
                    Ok(format!("Installed {pkg}."))
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    match source {
                        PkgSource::Aur => pacman::install_aur_with_sudo(pw, &pkg),
                        PkgSource::Official | PkgSource::TessOs => {
                            pacman::install_official_with_sudo(pw, &pkg)
                        }
                    }
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, format!("Installed {pkg}"), msg),
                    Err(err) => (false, format!("Could not install {pkg}"), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
                let list = if simulate {
                    sim_installed.clone()
                } else {
                    pacman::read_installed()
                };
                let _ = send_installed(list, &tx);
                waker.wake();
            }
            Command::Remove { pkg, password } => {
                let outcome = if simulate {
                    sim_installed.retain(|p| p.name != pkg);
                    Ok(format!("Removed {pkg}."))
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    pacman::remove_with_sudo(pw, &pkg)
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, format!("Removed {pkg}"), msg),
                    Err(err) => (false, format!("Could not remove {pkg}"), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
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
                let outcome = if simulate {
                    if include_aur {
                        sim_updates.updates.clear();
                    } else {
                        sim_updates.updates.retain(|u| u.source == PkgSource::Aur);
                    }
                    Ok("System packages updated.".into())
                } else {
                    let pw = password.as_deref().unwrap_or("");
                    pacman::update_system_with_sudo(pw, include_aur)
                };
                let (ok, title, message) = match outcome {
                    Ok(msg) => (true, "Updates installed".into(), msg),
                    Err(err) => (false, "Update failed".into(), err),
                };
                let _ = tx.send(Event::ActionDone { ok, title, message });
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
