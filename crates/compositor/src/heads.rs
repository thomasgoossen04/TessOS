//! Programs that set up monitors: their mode, place, scale and power.

use std::collections::BTreeMap;
use std::sync::Mutex;

use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1::{
        self as change, ZwlrOutputConfigurationHeadV1 as ChangeOf,
    },
    zwlr_output_configuration_v1::{self as setup, ZwlrOutputConfigurationV1 as Setup},
    zwlr_output_head_v1::{self as head, AdaptiveSyncState, ZwlrOutputHeadV1 as HeadObject},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1 as Manager},
    zwlr_output_mode_v1::ZwlrOutputModeV1 as ModeObject,
};
use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::{
    zwlr_output_power_manager_v1::{self as powers, ZwlrOutputPowerManagerV1 as Powers},
    zwlr_output_power_v1::{self as power, ZwlrOutputPowerV1 as Power},
};
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource, WEnum};

use crate::backend::{Head, Mode};
use crate::config::{self, MonitorRule};
use crate::state::State;
use crate::wayland::Trusted;

#[derive(Default)]
pub(crate) struct Heads {
    managers: Vec<Managed>,
    powers: Vec<(Power, String, Option<bool>)>,
    /// Counts the times that monitors changed, so that a program can't set up what it hasn't seen.
    serial: u32,
}

struct Managed {
    manager: Manager,
    heads: BTreeMap<String, (HeadObject, Vec<(ModeObject, Mode)>)>,
}

/// What a program wants of one monitor. What it doesn't say stays as it is.
#[derive(Debug, Clone, Default)]
pub(crate) struct Change {
    mode: Option<config::Mode>,
    position: Option<(i32, i32)>,
    scale: Option<f64>,
    transform: Option<i32>,
    vrr: Option<bool>,
}

#[derive(Default)]
pub(crate) struct Plan {
    serial: u32,
    /// `None` turns the monitor off.
    monitors: BTreeMap<String, Option<ChangeOf>>,
    used: bool,
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, Manager, _>(4, Trusted);
    dh.create_global::<State, Powers, _>(1, Trusted);
}

crate::offer_trusted!(Manager, |state, _, manager| {
    let heads = BTreeMap::new();
    state.heads.managers.push(Managed { manager, heads });
    state.tell_heads();
});
crate::offer_trusted!(Powers, |_, _, _| {});

impl State {
    /// Tells programs that monitors were added, changed or taken away.
    pub(crate) fn outputs_changed(&mut self) {
        self.emit_plain("monitor.layout_changed", &[]);
        self.lists.stale = true;
        self.heads.serial = self.heads.serial.wrapping_add(1);
        self.tell_heads();
        let mut powers = std::mem::take(&mut self.heads.powers);
        powers.retain(|(power, _, _)| power.is_alive());
        for (power, name, told) in &mut powers {
            let on = self.screen(name).map(|at| !self.screens[at].asleep);
            if on != *told {
                match on {
                    Some(on) => power.mode(if on {
                        power::Mode::On
                    } else {
                        power::Mode::Off
                    }),
                    None => power.failed(),
                }
                *told = on;
            }
        }
        self.heads.powers = powers;
    }

    fn tell_heads(&mut self) {
        let mut managers = std::mem::take(&mut self.heads.managers);
        managers.retain(|managed| managed.manager.is_alive());
        let heads = self.backend.heads();
        for managed in &mut managers {
            if let Some(client) = managed.manager.client() {
                self.tell_manager(managed, &client, &heads);
                managed.manager.done(self.heads.serial);
            }
        }
        self.heads.managers = managers;
    }

    fn tell_manager(&self, managed: &mut Managed, client: &Client, heads: &[Head]) {
        let version = managed.manager.version();
        managed.heads.retain(|name, (object, modes)| {
            let stays = heads.iter().any(|head| head.name == *name);
            if !stays {
                modes.iter().for_each(|(mode, _)| mode.finished());
                object.finished();
            }
            stays
        });
        for head in heads {
            if !managed.heads.contains_key(&head.name) {
                let made = self.make_head(managed, client, head, version);
                let Some(made) = made else {
                    continue;
                };
                managed.heads.insert(head.name.clone(), made);
            }
            let Some((object, modes)) = managed.heads.get(&head.name) else {
                continue;
            };
            let screen = self.screen(&head.name).map(|at| &self.screens[at]);
            object.enabled(i32::from(screen.is_some()));
            let Some(output) = screen.map(|screen| &screen.output) else {
                continue;
            };
            let now = output.current_mode();
            let of = |mode: &Mode| {
                now.is_some_and(|m| m.size == (mode.w, mode.h).into() && m.refresh == mode.rate)
            };
            if let Some((mode, _)) = modes.iter().find(|(_, mode)| of(mode)) {
                object.current_mode(mode);
            }
            let place = output.current_location();
            object.position(place.x, place.y);
            object.transform(output.current_transform().into());
            object.scale(output.current_scale().fractional_scale());
            if version >= 4 {
                let on = self.backend.is_vrr(&head.name);
                let states = [AdaptiveSyncState::Disabled, AdaptiveSyncState::Enabled];
                object.adaptive_sync(states[usize::from(on)]);
            }
        }
    }

    fn make_head(
        &self,
        managed: &Managed,
        client: &Client,
        head: &Head,
        version: u32,
    ) -> Option<(HeadObject, Vec<(ModeObject, Mode)>)> {
        let name = head.name.clone();
        let made = client.create_resource::<HeadObject, _, State>(&self.dh, version, name.clone());
        let object = made.ok()?;
        managed.manager.head(&object);
        object.name(name);
        object.description(head.description());
        if head.physical.0 > 0 {
            object.physical_size(head.physical.0, head.physical.1);
        }
        if version >= 2 {
            object.make(head.make.clone());
            object.model(head.model.clone());
            object.serial_number(head.serial.clone());
        }
        let mut modes = Vec::new();
        for mode in &head.modes {
            let made =
                client.create_resource::<ModeObject, _, State>(&self.dh, version.min(3), *mode);
            let own = made.ok()?;
            object.mode(&own);
            own.size(mode.w, mode.h);
            own.refresh(mode.rate);
            if mode.preferred {
                own.preferred();
            }
            modes.push((own, *mode));
        }
        Some((object, modes))
    }

    /// The rules for what a program wants, or `None` if it can't be done.
    fn rules_for(&self, plan: &Plan) -> Option<Vec<(String, MonitorRule)>> {
        let heads = self.backend.heads();
        let mut rules = Vec::new();
        for (name, change) in &plan.monitors {
            let head = heads.iter().find(|head| head.name == *name)?;
            let mut rule = self.rule_of(head);
            rule.output.clone_from(name);
            let Some(change) = change else {
                rule.disabled = true;
                rules.push((name.clone(), rule));
                continue;
            };
            let change = change.data::<Mutex<Change>>()?.lock().ok()?.clone();
            rule.disabled = false;
            if let Some(at) = self.screen(name) {
                let output = &self.screens[at].output;
                let place = output.current_location();
                rule.position = Some((place.x, place.y));
                rule.scale = Some(output.current_scale().fractional_scale());
            }
            if let Some(mode) = change.mode {
                rule.mode = mode;
            }
            rule.position = change.position.or(rule.position);
            rule.scale = change.scale.or(rule.scale);
            rule.transform = change.transform.unwrap_or(rule.transform);
            rule.vrr = change.vrr.map(i32::from).or(rule.vrr);
            rules.push((name.clone(), rule));
        }
        // Without any monitor there would be no way back.
        let off = |head: &Head| {
            let planned = rules.iter().find(|(name, _)| *name == head.name);
            planned.map_or(self.screen(&head.name).is_none(), |(_, rule)| rule.disabled)
        };
        (!heads.iter().all(off)).then_some(rules)
    }
}

crate::answer!(
    Manager,
    (),
    |state, object, request, (), init| match request {
        manager::Request::CreateConfiguration { id, serial } => {
            let plan = Plan {
                serial,
                ..Plan::default()
            };
            init.init(id, Mutex::new(plan));
        }
        manager::Request::Stop => {
            state
                .heads
                .managers
                .retain(|managed| managed.manager != *object);
            object.finished();
        }
        _ => {}
    }
);

crate::answer!(HeadObject, String, |_, _, _: head::Request, _, _| {});
crate::answer!(ModeObject, Mode, |_, _, _, _, _| {});

crate::answer!(Setup, Mutex<Plan>, |state, object, request, plan, init| {
    let Ok(mut plan) = plan.lock() else {
        return;
    };
    let test = matches!(request, setup::Request::Test);
    match request {
        setup::Request::EnableHead { id, head } => {
            let own = init.init(id, Mutex::new(Change::default()));
            let name = head.data::<String>().cloned().unwrap_or_default();
            if plan.monitors.insert(name, Some(own)).is_some() {
                object.post_error(setup::Error::AlreadyConfiguredHead, "it is set up already");
            }
        }
        setup::Request::DisableHead { head } => {
            let name = head.data::<String>().cloned().unwrap_or_default();
            if plan.monitors.insert(name, None).is_some() {
                object.post_error(setup::Error::AlreadyConfiguredHead, "it is set up already");
            }
        }
        setup::Request::Apply | setup::Request::Test => {
            if std::mem::replace(&mut plan.used, true) {
                object.post_error(setup::Error::AlreadyUsed, "it was used before");
                return;
            }
            if plan.serial != state.heads.serial {
                object.cancelled();
                return;
            }
            let Some(rules) = state.rules_for(&plan) else {
                object.failed();
                return;
            };
            if !test {
                state.monitor_rules.extend(rules);
                state.apply_monitors();
            }
            object.succeeded();
        }
        _ => {}
    }
});

crate::answer!(ChangeOf, Mutex<Change>, |_, object, request, wanted, _| {
    let Ok(mut wanted) = wanted.lock() else {
        return;
    };
    match request {
        change::Request::SetMode { mode } => {
            let mode = mode.data::<Mode>();
            wanted.mode = mode.map(|m| config::Mode::Size(m.w, m.h, f64::from(m.rate) / 1000.));
        }
        change::Request::SetCustomMode {
            width,
            height,
            refresh,
        } => {
            if width <= 0 || height <= 0 || refresh < 0 {
                object.post_error(change::Error::InvalidCustomMode, "there is no such size");
                return;
            }
            let rate = f64::from(refresh) / 1000.;
            wanted.mode = Some(config::Mode::Size(width, height, rate));
        }
        change::Request::SetPosition { x, y } => wanted.position = Some((x, y)),
        change::Request::SetTransform {
            transform: WEnum::Value(transform),
        } => {
            wanted.transform = Some(crate::query::transform_number(transform.into()));
        }
        change::Request::SetScale { scale } => {
            if !(0.25..=10.).contains(&scale) {
                object.post_error(change::Error::InvalidScale, "it would be of no use");
                return;
            }
            wanted.scale = Some(scale);
        }
        change::Request::SetAdaptiveSync { state } => {
            wanted.vrr = Some(state == WEnum::Value(AdaptiveSyncState::Enabled));
        }
        _ => {}
    }
});

crate::answer!(Powers, (), |state, _, request, (), init| {
    if let powers::Request::GetOutputPower { id, output } = request {
        let name = Output::from_resource(&output)
            .map(|output| output.name())
            .unwrap_or_default();
        let power = init.init(id, name.clone());
        let on = state.screen(&name).map(|at| !state.screens[at].asleep);
        match on {
            Some(on) => power.mode(if on {
                power::Mode::On
            } else {
                power::Mode::Off
            }),
            None => power.failed(),
        }
        state.heads.powers.push((power, name, on));
    }
});

crate::answer!(Power, String, |state, object, request, name, _| {
    if let power::Request::SetMode { mode } = request {
        match mode {
            WEnum::Value(mode) => state.set_power(Some(name), Some(mode == power::Mode::On)),
            WEnum::Unknown(_) => {
                object.post_error(power::Error::InvalidMode, "there is no such mode")
            }
        }
    }
});
