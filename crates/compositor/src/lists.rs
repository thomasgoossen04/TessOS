//! What taskbars and docks are told: every window and every workspace, and what they ask for.

use std::collections::BTreeMap;

use smithay::reexports::wayland_protocols::ext::workspace::v1::server::{
    ext_workspace_group_handle_v1::{
        self as group, ExtWorkspaceGroupHandleV1 as Group, GroupCapabilities,
    },
    ext_workspace_handle_v1::{
        self as space, ExtWorkspaceHandleV1 as Space, State as SpaceState, WorkspaceCapabilities,
    },
    ext_workspace_manager_v1::{self as spaces, ExtWorkspaceManagerV1 as Spaces},
};
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};
use smithay::reexports::wayland_server::{DisplayHandle, Resource};

use crate::desk::{Full, WinId, Ws, reason};
use crate::state::State;
use crate::wayland::Trusted;

/// The programs that keep a list, each with what it was told.
#[derive(Default)]
pub(crate) struct Lists {
    windows: Vec<Windows>,
    spaces: Vec<SpaceList>,
    /// Whether they may have to hear something.
    pub(crate) stale: bool,
}

struct Windows {
    manager: Manager,
    told: BTreeMap<WinId, (Handle, Seen)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Seen {
    title: String,
    class: String,
    screen: String,
    states: Vec<u32>,
    parent: Option<WinId>,
}

struct SpaceList {
    manager: Spaces,
    groups: BTreeMap<String, Group>,
    told: BTreeMap<Ws, (Space, SpaceSeen)>,
    /// What to do when the program says that this was all.
    asked: Vec<Ask>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct SpaceSeen {
    name: String,
    screen: String,
    active: bool,
    urgent: bool,
    hidden: bool,
}

enum Ask {
    Show(Ws),
    Hide(Ws),
    Assign(Ws, String),
    Make(String),
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, Manager, _>(3, Trusted);
    dh.create_global::<State, Spaces, _>(1, Trusted);
}

crate::offer_trusted!(Manager, |state, _, manager| {
    let told = BTreeMap::new();
    state.lists.windows.push(Windows { manager, told });
    state.lists.stale = true;
});

crate::offer_trusted!(Spaces, |state, _, manager| {
    state.lists.spaces.push(SpaceList {
        manager,
        groups: BTreeMap::new(),
        told: BTreeMap::new(),
        asked: Vec::new(),
    });
    state.lists.stale = true;
});

/// The window that a program means with its handle.
pub(crate) fn window_of(handle: &Handle) -> Option<WinId> {
    handle.data::<WinId>().copied()
}

/// The workspace that windows are on which were put away from this one.
fn home_of(ws: &Ws) -> Option<Ws> {
    let Ws::Special(name) = ws else {
        return None;
    };
    name.strip_prefix("tess-minimized-")?
        .parse()
        .ok()
        .map(Ws::Num)
}

fn bytes(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_ne_bytes()).collect()
}

impl State {
    fn seen_window(&self, id: WinId) -> Option<Seen> {
        let win = self.desk.win(id)?;
        let away = home_of(&win.ws).is_some();
        let states = [
            (win.full == Full::Maximized, handle::State::Maximized),
            (away, handle::State::Minimized),
            (self.desk.focused == Some(id), handle::State::Activated),
            (win.full == Full::Fullscreen, handle::State::Fullscreen),
        ];
        let shell = self.windows.get(&id)?;
        let parent = shell
            .window
            .toplevel()
            .and_then(|toplevel| toplevel.parent());
        Some(Seen {
            title: win.title.clone(),
            class: win.class.clone(),
            screen: self
                .desk
                .monitor_of(&win.ws)
                .map(|m| m.name.clone())
                .unwrap_or_default(),
            states: states
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, s)| *s as u32)
                .collect(),
            parent: parent.and_then(|surface| self.window_of(&surface)),
        })
    }

    /// Tells programs what changed since they last heard.
    pub(crate) fn tell_lists(&mut self) {
        if !std::mem::take(&mut self.lists.stale) {
            return;
        }
        let mut lists = std::mem::take(&mut self.lists);
        lists.windows.retain(|list| list.manager.is_alive());
        lists.spaces.retain(|list| list.manager.is_alive());
        if !lists.windows.is_empty() {
            let ids = self.desk.wins.iter().map(|w| w.id);
            let now: Vec<(WinId, Seen)> = ids
                .filter_map(|id| Some((id, self.seen_window(id)?)))
                .collect();
            for list in &mut lists.windows {
                self.tell_windows(list, &now);
            }
        }
        if !lists.spaces.is_empty() {
            let now = self.seen_spaces();
            for list in &mut lists.spaces {
                self.tell_spaces(list, &now);
            }
        }
        self.lists = lists;
    }

    fn tell_windows(&self, list: &mut Windows, now: &[(WinId, Seen)]) {
        let Some(client) = list.manager.client() else {
            return;
        };
        list.told.retain(|id, (handle, _)| {
            let stays = now.iter().any(|(other, _)| other == id);
            if !stays {
                handle.closed();
            }
            stays
        });
        let version = list.manager.version();
        for (id, _) in now {
            if let std::collections::btree_map::Entry::Vacant(free) = list.told.entry(*id) {
                let made = client.create_resource::<Handle, _, State>(&self.dh, version, *id);
                let Ok(handle) = made else {
                    continue;
                };
                list.manager.toplevel(&handle);
                free.insert((handle, Seen::default()));
            }
        }
        // The parent has to be known before it is named.
        for (id, seen) in now {
            let parent = seen
                .parent
                .and_then(|id| list.told.get(&id))
                .map(|(h, _)| h.clone());
            let Some((handle, told)) = list.told.get_mut(id) else {
                continue;
            };
            if told == seen || !handle.is_alive() {
                continue;
            }
            let fresh = *told == Seen::default();
            if fresh || told.title != seen.title {
                handle.title(seen.title.clone());
            }
            if fresh || told.class != seen.class {
                handle.app_id(seen.class.clone());
            }
            if told.screen != seen.screen {
                for screen in &self.screens {
                    let name = screen.output.name();
                    for output in screen.output.client_outputs(&client) {
                        if name == told.screen {
                            handle.output_leave(&output);
                        } else if name == seen.screen {
                            handle.output_enter(&output);
                        }
                    }
                }
            }
            if fresh || told.states != seen.states {
                let known = |state: &&u32| version >= 2 || **state < 3;
                let states: Vec<u32> = seen.states.iter().filter(known).copied().collect();
                handle.state(bytes(&states));
            }
            if version >= 3 && told.parent != seen.parent {
                handle.parent(parent.as_ref());
            }
            handle.done();
            *told = seen.clone();
        }
    }

    fn seen_spaces(&self) -> BTreeMap<Ws, SpaceSeen> {
        let all = self.desk.workspaces();
        let seen = |ws: Ws| {
            let screen = self
                .desk
                .monitor_of(&ws)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            let seen = SpaceSeen {
                name: self.desk.name_of(&ws),
                screen,
                active: self.desk.is_shown(&ws),
                urgent: self.desk.windows_of(&ws).any(|w| w.urgent),
                hidden: ws.is_special(),
            };
            (ws, seen)
        };
        all.into_iter().map(seen).collect()
    }

    fn tell_spaces(&self, list: &mut SpaceList, now: &BTreeMap<Ws, SpaceSeen>) {
        let Some(client) = list.manager.client() else {
            return;
        };
        let mut news = false;
        let names: Vec<String> = self.desk.monitors.iter().map(|m| m.name.clone()).collect();
        for name in &names {
            if list.groups.contains_key(name) {
                continue;
            }
            let made = client.create_resource::<Group, _, State>(&self.dh, 1, list.manager.clone());
            let Ok(group) = made else {
                continue;
            };
            list.manager.workspace_group(&group);
            group.capabilities(GroupCapabilities::CreateWorkspace);
            if let Some(at) = self.screen(name) {
                let outputs = self.screens[at].output.client_outputs(&client);
                outputs.for_each(|output| group.output_enter(&output));
            }
            list.groups.insert(name.clone(), group);
            news = true;
        }
        let groups = list.groups.clone();
        list.told.retain(|ws, (space, told)| {
            let stays = now.contains_key(ws);
            if !stays {
                if let Some(group) = groups.get(&told.screen) {
                    group.workspace_leave(space);
                }
                space.removed();
                news = true;
            }
            stays
        });
        for (ws, seen) in now {
            if !list.told.contains_key(ws) {
                let own = (list.manager.clone(), ws.clone());
                let made = client.create_resource::<Space, _, State>(&self.dh, 1, own);
                let Ok(space) = made else {
                    continue;
                };
                list.manager.workspace(&space);
                if !ws.is_special() {
                    space.id(ws.name());
                }
                if let Ws::Num(number) = ws {
                    space.coordinates(bytes(&[(*number).max(0) as u32]));
                }
                space.capabilities(
                    WorkspaceCapabilities::Activate
                        | WorkspaceCapabilities::Deactivate
                        | WorkspaceCapabilities::Assign,
                );
                list.told.insert(ws.clone(), (space, SpaceSeen::default()));
            }
            let Some((space, told)) = list.told.get_mut(ws) else {
                continue;
            };
            if told == seen {
                continue;
            }
            news = true;
            if told.name != seen.name {
                space.name(seen.name.clone());
            }
            if told.screen != seen.screen {
                if let Some(group) = groups.get(&told.screen) {
                    group.workspace_leave(space);
                }
                if let Some(group) = groups.get(&seen.screen) {
                    group.workspace_enter(space);
                }
            }
            let mut state = SpaceState::empty();
            state.set(SpaceState::Active, seen.active);
            state.set(SpaceState::Urgent, seen.urgent);
            state.set(SpaceState::Hidden, seen.hidden);
            space.state(state);
            *told = seen.clone();
        }
        list.groups.retain(|name, group| {
            let stays = names.contains(name);
            if !stays {
                group.removed();
                news = true;
            }
            stays
        });
        if news {
            list.manager.done();
        }
    }

    /// Brings a window back that was put away.
    fn bring_back(&mut self, id: WinId) {
        let home = self.desk.win(id).and_then(|win| home_of(&win.ws));
        if let Some(home) = home {
            let style = self.style();
            self.desk.move_to(id, &home, false, &style);
            self.changed = true;
        }
    }

    fn do_asked(&mut self, ask: Ask) {
        self.changed = true;
        match ask {
            Ask::Show(Ws::Special(name)) if !self.desk.is_shown(&Ws::Special(name.clone())) => {
                self.desk.toggle_special(&name);
            }
            Ask::Show(ws) => self.desk.show(&ws, reason::OTHER),
            Ask::Hide(ws) => {
                if let Ws::Special(name) = &ws
                    && self.desk.is_shown(&ws)
                {
                    self.desk.toggle_special(name);
                }
            }
            Ask::Assign(ws, screen) => self.desk.move_ws_to_monitor(&ws, &screen),
            Ask::Make(name) => {
                if let Some(ws) = self.desk.find_ws(&name) {
                    self.desk.show(&ws, reason::OTHER);
                }
            }
        }
    }

    fn ask(&mut self, manager: &Spaces, ask: Ask) {
        if let Some(list) = self.lists.spaces.iter_mut().find(|l| l.manager == *manager) {
            list.asked.push(ask);
        }
    }
}

crate::answer!(Manager, (), |state, object, request, (), _| {
    if let manager::Request::Stop = request {
        state.lists.windows.retain(|list| list.manager != *object);
        object.finished();
    }
});

crate::answer!(Handle, WinId, |state, _, request, id, _| {
    let id = *id;
    let Some(full) = state.desk.win(id).map(|win| win.full) else {
        return;
    };
    state.changed = true;
    match request {
        handle::Request::SetMaximized => state.desk.set_full(id, Full::Maximized),
        handle::Request::SetFullscreen { .. } => state.desk.set_full(id, Full::Fullscreen),
        handle::Request::UnsetMaximized if full == Full::Maximized => {
            state.desk.set_full(id, Full::None);
        }
        handle::Request::UnsetFullscreen if full == Full::Fullscreen => {
            state.desk.set_full(id, Full::None);
        }
        handle::Request::SetMinimized => state.minimize(id),
        handle::Request::UnsetMinimized => state.bring_back(id),
        handle::Request::Activate { .. } => {
            state.bring_back(id);
            state.layer_focus = None;
            state.desk.focus(Some(id), reason::OTHER);
            state.desk.raise(id);
        }
        handle::Request::Close => {
            if let Some(shell) = state.windows.get(&id) {
                shell.close();
            }
        }
        _ => {}
    }
});

crate::answer!(Spaces, (), |state, object, request, (), _| {
    let Some(at) = state.lists.spaces.iter().position(|l| l.manager == *object) else {
        return;
    };
    match request {
        spaces::Request::Commit => {
            for ask in std::mem::take(&mut state.lists.spaces[at].asked) {
                state.do_asked(ask);
            }
        }
        spaces::Request::Stop => {
            state.lists.spaces.remove(at);
            object.finished();
        }
        _ => {}
    }
});

/// The workspace a program names with what a list told it.
pub(crate) fn listed_workspace(handle: &Space) -> Option<Ws> {
    handle.data::<(Spaces, Ws)>().map(|(_, ws)| ws.clone())
}

crate::answer!(Group, Spaces, |state, _, request, manager, _| {
    if let group::Request::CreateWorkspace { workspace } = request {
        state.ask(manager, Ask::Make(workspace));
    }
});

crate::answer!(
    Space,
    (Spaces, Ws),
    |state, _, request, (manager, ws), _| {
        let ask = match request {
            space::Request::Activate => Ask::Show(ws.clone()),
            space::Request::Deactivate => Ask::Hide(ws.clone()),
            space::Request::Assign { workspace_group } => {
                let lists = &state.lists.spaces;
                let groups = lists.iter().flat_map(|list| &list.groups);
                let found = groups
                    .into_iter()
                    .find(|(_, group)| **group == workspace_group);
                let Some(name) = found.map(|(name, _)| name.clone()) else {
                    return;
                };
                Ask::Assign(ws.clone(), name)
            }
            _ => return,
        };
        state.ask(manager, ask);
    }
);
