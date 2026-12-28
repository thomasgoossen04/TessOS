//! Monitors: which are on, in which mode and where, from the config's rules and from programs.

use smithay::desktop::layer_map_for_output;
use smithay::output::{Mode as OutputMode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::Transform;

use crate::backend::{Head, Mode, seen_size};
use crate::config::{self, MonitorRule};
use crate::desk::Rect;
use crate::render::Screen;
use crate::state::State;
use crate::timing::Timing;

/// The mode a rule asks for, or the nearest there is.
fn choose(modes: &[Mode], wanted: &config::Mode) -> Option<Mode> {
    let area = |m: &Mode| i64::from(m.w) * i64::from(m.h);
    let preferred = || modes.iter().find(|m| m.preferred).or(modes.first());
    let found = match wanted {
        config::Mode::Preferred => preferred(),
        config::Mode::HighestResolution => modes.iter().max_by_key(|m| (area(m), m.rate)),
        config::Mode::HighestRate => modes.iter().max_by_key(|m| (m.rate, area(m))),
        config::Mode::Size(w, h, rate) => {
            let sized = modes.iter().filter(|m| (m.w, m.h) == (*w, *h));
            let rate = if *rate > 0. {
                (rate * 1000.) as i32
            } else {
                i32::MAX
            };
            let nearest = sized.min_by_key(|m| (i64::from(m.rate) - i64::from(rate)).abs());
            nearest.or_else(preferred)
        }
        config::Mode::Line(_) => preferred(),
    };
    found.copied()
}

/// A scale at which things have a readable size, by how dense the pixels are.
fn natural_scale(mode: Mode, physical: (i32, i32)) -> f64 {
    let inches = f64::from(physical.0).hypot(physical.1.into()) / 25.4;
    if inches < 1. {
        return 1.;
    }
    match f64::from(mode.w).hypot(mode.h.into()) / inches {
        dense if dense > 200. => 2.,
        dense if dense > 140. => 1.5,
        _ => 1.,
    }
}

/// The nearest scale programs can be told, which counts in parts of 120.
fn exact(scale: f64) -> f64 {
    (scale * 120.).round().max(30.) / 120.
}

pub(crate) fn transform(number: i32) -> Transform {
    match number {
        1 => Transform::_90,
        2 => Transform::_180,
        3 => Transform::_270,
        4 => Transform::Flipped,
        5 => Transform::Flipped90,
        6 => Transform::Flipped180,
        7 => Transform::Flipped270,
        _ => Transform::Normal,
    }
}

impl State {
    pub(crate) fn rule_of(&self, head: &Head) -> MonitorRule {
        let own = self.monitor_rules.get(&head.name).cloned();
        own.unwrap_or_else(|| self.config.monitor(&head.name, &head.description()))
    }

    /// A mode the monitor doesn't list, if one is asked for.
    fn made_mode(&mut self, head: &Head, wanted: &config::Mode) -> Option<Mode> {
        let timing = match *wanted {
            config::Mode::Line(timing) => timing,
            config::Mode::Size(w, h, rate) if !head.modes.iter().any(|m| (m.w, m.h) == (w, h)) => {
                Timing::reduced(w, h, rate)?
            }
            _ => return None,
        };
        self.backend.make_mode(&head.name, timing)
    }

    /// Turns monitors on and off and puts them where the rules say.
    pub(crate) fn apply_monitors(&mut self) {
        let heads = self.backend.heads();
        let mut wanted: Vec<(Head, MonitorRule, Mode)> = Vec::new();
        for head in heads {
            let rule = self.rule_of(&head);
            // Virtual screens take any size.
            let custom = match rule.mode {
                config::Mode::Size(w, h, rate) if self.backend.picture_only(&head.name) => {
                    let rate = if rate > 0. { rate } else { 60. };
                    Some(Mode {
                        w,
                        h,
                        rate: (rate * 1000.) as i32,
                        preferred: true,
                    })
                }
                _ => None,
            };
            let custom = custom.or_else(|| self.made_mode(&head, &rule.mode));
            let mode = custom.or_else(|| choose(&head.modes, &rule.mode));
            if let Some(mode) = mode.filter(|_| !rule.disabled) {
                wanted.push((head, rule, mode));
            }
        }
        let gone: Vec<String> = self
            .screens
            .iter()
            .map(|s| s.output.name())
            .filter(|name| !wanted.iter().any(|(head, _, _)| head.name == *name))
            .collect();
        for name in gone {
            self.drop_screen(&name);
        }
        // Those with a place come first; the others go to the right of what is there.
        wanted.sort_by_key(|(_, rule, _)| rule.position.is_none());
        let mut right = 0;
        for (head, rule, mode) in &wanted {
            let known = self.screen(&head.name);
            let output = match known {
                Some(at) => self.screens[at].output.clone(),
                None => Output::new(
                    head.name.clone(),
                    PhysicalProperties {
                        size: head.physical.into(),
                        subpixel: Subpixel::Unknown,
                        make: head.make.clone(),
                        model: head.model.clone(),
                    },
                ),
            };
            let of = |mode: &Mode| OutputMode {
                size: (mode.w, mode.h).into(),
                refresh: mode.rate,
            };
            for mode in &head.modes {
                output.add_mode(of(mode));
            }
            if let Some(best) = head.modes.iter().find(|m| m.preferred) {
                output.set_preferred(of(best));
            }
            let scale = exact(
                rule.scale
                    .unwrap_or_else(|| natural_scale(*mode, head.physical)),
            );
            let kind = if scale.fract() == 0. {
                Scale::Integer(scale as i32)
            } else {
                Scale::Fractional(scale)
            };
            output.change_current_state(
                Some(of(mode)),
                Some(transform(rule.transform)),
                Some(kind),
                None,
            );
            let size = seen_size(&output)
                .to_f64()
                .to_logical(scale)
                .to_i32_round::<i32>();
            let mirrored = !rule.mirror.is_empty() && rule.mirror != head.name;
            let (x, y) = rule.position.unwrap_or((right, 0));
            if !mirrored {
                right = right.max(x + size.w);
            }
            output.change_current_state(None, None, None, Some((x, y).into()));
            let deep = rule.ten_bit;
            let vrr = rule.vrr.unwrap_or_else(|| self.config.int("misc.vrr"));
            let started = self
                .backend
                .enable(&head.name, &output, &mut self.gfx, deep, vrr == 1);
            if let Err(problem) = started {
                if self.backend.refuse_made(&head.name) {
                    tracing::warn!("{} doesn't take its mode: {problem}", head.name);
                    return self.apply_monitors();
                }
                tracing::warn!("{} stays off: {problem}", head.name);
                self.drop_screen(&head.name);
                continue;
            }
            let at = known.unwrap_or_else(|| {
                let global = output.create_global::<State>(&self.dh);
                let mut screen = Screen::new(output.clone());
                screen.global = Some(global);
                self.screens.push(screen);
                self.screens.len() - 1
            });
            let screen = &mut self.screens[at];
            screen.dirty = true;
            screen.vrr = vrr;
            screen.mirror = if mirrored {
                rule.mirror.clone()
            } else {
                String::new()
            };
            screen.reserved = rule.reserved;
            if mirrored {
                self.desk.remove_monitor(&head.name);
            } else {
                self.desk
                    .set_monitor(&head.name, Rect::new(x, y, size.w, size.h));
            }
            layer_map_for_output(&output).arrange();
        }
        let style = self.style();
        self.desk.open_persistent();
        self.desk.rescue(&style);
        self.fit_locks();
        self.keep_pointer();
        for layer in &self.layers {
            self.tell_scale(layer.surface.wl_surface());
        }
        self.outputs_changed();
        self.keep_gamma();
        self.changed = true;
        self.redraw();
    }

    fn drop_screen(&mut self, name: &str) {
        let Some(at) = self.screen(name) else {
            return;
        };
        let mut screen = self.screens.remove(at);
        self.backend.disable(name);
        let gone: Vec<_> = {
            let layers = &mut self.layers;
            let gone = layers.iter().filter(|l| l.output == screen.output);
            let gone = gone.map(|l| l.surface.clone()).collect();
            layers.retain(|l| l.output != screen.output);
            gone
        };
        for surface in gone {
            surface.layer_surface().send_close();
            layer_map_for_output(&screen.output).unmap_layer(&surface);
        }
        self.lock
            .surfaces
            .retain(|(output, _)| *output != screen.output);
        self.desk.remove_monitor(name);
        if let Some(global) = screen.global.take() {
            // Programs may still ask for it for a moment.
            self.dh.disable_global::<State>(global.clone());
            let dh = self.dh.clone();
            let timer = smithay::reexports::calloop::timer::Timer::from_duration(
                std::time::Duration::from_secs(10),
            );
            let _ = self.handle.insert_source(timer, move |_, (), _| {
                dh.remove_global::<State>(global.clone());
                smithay::reexports::calloop::timer::TimeoutAction::Drop
            });
        }
        self.changed = true;
    }

    /// Tells the surfaces of the screen lock how large their monitors are.
    fn fit_locks(&self) {
        for (output, surface) in &self.lock.surfaces {
            if let Some(monitor) = self.desk.monitor(&output.name()) {
                let size = (monitor.rect.w as u32, monitor.rect.h as u32);
                surface.with_pending_state(|state| state.size = Some(size.into()));
                surface.send_configure();
            }
        }
    }

    /// Turns monitors on or off without taking them away. `None` turns each to the other.
    pub(crate) fn set_power(&mut self, name: Option<&str>, on: Option<bool>) {
        for screen in &mut self.screens {
            let own = screen.output.name();
            if name.is_some_and(|name| name != own) {
                continue;
            }
            let on = on.unwrap_or(screen.asleep);
            if on == !screen.asleep {
                continue;
            }
            screen.asleep = !on;
            screen.waiting = false;
            screen.dirty = true;
            if !on {
                self.backend.sleep(&own);
            }
        }
        self.confirm_lock();
        self.outputs_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(w: i32, h: i32, rate: i32, preferred: bool) -> Mode {
        Mode {
            w,
            h,
            rate,
            preferred,
        }
    }

    #[test]
    fn modes_are_chosen_by_the_rule() {
        let modes = [
            mode(2560, 1440, 59_951, true),
            mode(2560, 1440, 179_999, false),
            mode(1920, 1080, 240_000, false),
        ];
        let rate = |wanted| choose(&modes, &wanted).map(|m| m.rate);
        assert_eq!(rate(config::Mode::Preferred), Some(59_951));
        assert_eq!(rate(config::Mode::Size(2560, 1440, 180.)), Some(179_999));
        assert_eq!(rate(config::Mode::Size(2560, 1440, 0.)), Some(179_999));
        assert_eq!(rate(config::Mode::Size(800, 600, 0.)), Some(59_951));
        assert_eq!(rate(config::Mode::HighestResolution), Some(179_999));
        assert_eq!(rate(config::Mode::HighestRate), Some(240_000));
    }

    #[test]
    fn dense_monitors_get_a_scale() {
        let laptop = mode(2880, 1800, 60_000, true);
        assert_eq!(natural_scale(laptop, (302, 189)), 2.);
        assert_eq!(
            natural_scale(mode(2560, 1440, 60_000, true), (600, 330)),
            1.
        );
        assert_eq!(exact(1.333_333), 1.333_333_333_333_333_3);
    }
}
