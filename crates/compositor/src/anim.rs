//! Movement: the curves and speeds of the config, and values on their way from one place to another.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::desk::Rect;

/// A cubic bezier from (0, 0) to (1, 1) with two points between, as in CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Curve {
    pub(crate) a: (f64, f64),
    pub(crate) b: (f64, f64),
}

impl Default for Curve {
    fn default() -> Curve {
        Curve {
            a: (0., 0.75),
            b: (0.15, 1.),
        }
    }
}

impl Curve {
    pub(crate) fn at(self, x: f64) -> f64 {
        if x <= 0. || x >= 1. {
            return x.clamp(0., 1.);
        }
        let along = |p: f64, q: f64, t: f64| {
            let u = 1. - t;
            3. * u * u * t * p + 3. * u * t * t * q + t * t * t
        };
        let (mut low, mut high) = (0., 1.);
        for _ in 0..24 {
            let t = (low + high) / 2.;
            if along(self.a.0, self.b.0, t) < x {
                low = t;
            } else {
                high = t;
            }
        }
        along(self.a.1, self.b.1, low)
    }
}

/// A weight on a spring, let go at 0 and at rest at 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spring {
    pub(crate) mass: f64,
    pub(crate) stiffness: f64,
    pub(crate) damping: f64,
}

impl Spring {
    pub(crate) fn at(self, seconds: f64) -> f64 {
        let own = (self.stiffness / self.mass).sqrt();
        let loss = self.damping / (2. * (self.stiffness * self.mass).sqrt());
        let t = seconds;
        1. - if loss < 1. {
            let swing = own * (1. - loss * loss).sqrt();
            (-loss * own * t).exp() * ((swing * t).cos() + loss * own / swing * (swing * t).sin())
        } else {
            (-own * t).exp() * (1. + own * t)
        }
    }

    /// When it is within a thousandth of its rest for good.
    fn lasts(self) -> Duration {
        let own = (self.stiffness / self.mass).sqrt();
        let loss = (self.damping / (2. * (self.stiffness * self.mass).sqrt())).min(1.);
        Duration::from_secs_f64((9. / (loss * own)).clamp(0.05, 10.))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Easing {
    Curve(Curve),
    Spring(Spring),
}

/// How one kind of change moves.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Motion {
    pub(crate) enabled: bool,
    /// Tenths of a second.
    pub(crate) speed: f64,
    pub(crate) bezier: String,
    pub(crate) style: String,
}

impl Default for Motion {
    fn default() -> Motion {
        Motion {
            enabled: true,
            speed: 8.,
            bezier: String::new(),
            style: String::new(),
        }
    }
}

/// The `hl.animation` and `hl.curve` calls of the config.
#[derive(Debug, Clone, Default)]
pub(crate) struct Motions {
    pub(crate) leaves: BTreeMap<String, Motion>,
    pub(crate) curves: BTreeMap<String, Easing>,
}

impl Motions {
    /// What `leaf` uses: its own entry, or that of the wider one it belongs to.
    pub(crate) fn get(&self, leaf: &str) -> Motion {
        let mut leaf = leaf;
        loop {
            if let Some(motion) = self.leaves.get(leaf) {
                return motion.clone();
            }
            leaf = match leaf {
                "windowsIn" | "windowsOut" | "windowsMove" => "windows",
                "layersIn" | "layersOut" => "layers",
                "fadeIn" | "fadeOut" | "fadeSwitch" | "fadeDim" | "fadeLayers" => "fade",
                "fadeLayersIn" | "fadeLayersOut" => "fadeLayers",
                "workspacesIn" | "workspacesOut" | "specialWorkspace" => "workspaces",
                "global" => return Motion::default(),
                _ => "global",
            };
        }
    }

    /// The motion of `leaf` with its curve looked up, or `None` when it is off.
    pub(crate) fn glide(&self, leaf: &str) -> Option<Glide> {
        let motion = self.get(leaf);
        let easing = self.curves.get(&motion.bezier).copied();
        let easing = easing.unwrap_or(Easing::Curve(Curve::default()));
        (motion.enabled && motion.speed > 0.).then(|| Glide {
            lasts: match easing {
                Easing::Curve(_) => Duration::from_secs_f64((motion.speed / 10.).min(10.)),
                Easing::Spring(spring) => spring.lasts(),
            },
            easing,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glide {
    pub(crate) lasts: Duration,
    pub(crate) easing: Easing,
}

impl Glide {
    fn at(self, passed: Duration) -> f64 {
        match self.easing {
            Easing::Curve(curve) => curve.at(passed.as_secs_f64() / self.lasts.as_secs_f64()),
            Easing::Spring(spring) => spring.at(passed.as_secs_f64()),
        }
    }
}

/// What can be anywhere between two values.
pub(crate) trait Between: Copy + PartialEq {
    fn between(self, to: Self, part: f64) -> Self;
}

impl Between for f64 {
    fn between(self, to: f64, part: f64) -> f64 {
        self + (to - self) * part
    }
}

impl Between for Rect {
    fn between(self, to: Rect, part: f64) -> Rect {
        let side = |a: i32, b: i32| f64::from(a).between(f64::from(b), part).round() as i32;
        Rect {
            x: side(self.x, to.x),
            y: side(self.y, to.y),
            w: side(self.w, to.w).max(1),
            h: side(self.h, to.h).max(1),
        }
    }
}

/// A value that glides to each new goal. Times are those of one monotonic clock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moving<T> {
    from: T,
    goal: T,
    start: Duration,
    glide: Option<Glide>,
}

impl<T: Between> Moving<T> {
    pub(crate) fn new(value: T) -> Moving<T> {
        Moving {
            from: value,
            goal: value,
            start: Duration::ZERO,
            glide: None,
        }
    }

    pub(crate) fn goal(&self) -> T {
        self.goal
    }

    pub(crate) fn at(&self, now: Duration) -> T {
        match self.glide {
            Some(glide) if self.is_moving(now) => {
                let part = glide.at(now.saturating_sub(self.start));
                self.from.between(self.goal, part)
            }
            _ => self.goal,
        }
    }

    pub(crate) fn is_moving(&self, now: Duration) -> bool {
        self.glide
            .is_some_and(|glide| now < self.start + glide.lasts)
    }

    /// Sends the value to `goal` from where it is now. Without a glide it is there at once.
    pub(crate) fn go(&mut self, goal: T, now: Duration, glide: Option<Glide>) {
        if self.goal == goal {
            return;
        }
        self.from = self.at(now);
        self.goal = goal;
        self.start = now;
        self.glide = glide;
    }

    pub(crate) fn jump(&mut self, value: T) {
        *self = Moving::new(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: Curve = Curve {
        a: (0.25, 0.25),
        b: (0.75, 0.75),
    };

    #[test]
    fn curves_start_and_end_where_they_should() {
        let snappy = Curve {
            a: (0.2, 0.9),
            b: (0.2, 1.),
        };
        assert_eq!((snappy.at(0.), snappy.at(1.)), (0., 1.));
        assert!(snappy.at(0.3) > 0.8 && snappy.at(0.3) < 1.);
        assert!((LINEAR.at(0.4) - 0.4).abs() < 0.001);
    }

    #[test]
    fn a_new_goal_starts_where_the_value_is() {
        let ms = Duration::from_millis;
        let glide = Some(Glide {
            lasts: ms(100),
            easing: Easing::Curve(LINEAR),
        });
        let mut x = Moving::new(0.);
        x.go(100., ms(1000), glide);
        assert!((x.at(ms(1050)) - 50.).abs() < 0.1);
        x.go(0., ms(1050), glide);
        assert!((x.at(ms(1050)) - 50.).abs() < 0.1);
        assert!(x.is_moving(ms(1100)) && !x.is_moving(ms(1150)));
        assert_eq!(x.at(ms(1200)), 0.);
        x.go(7., ms(1300), None);
        assert_eq!(x.at(ms(1300)), 7.);
    }

    #[test]
    fn leaves_fall_back_to_wider_ones() {
        let mut motions = Motions::default();
        for (leaf, speed) in [("global", 2.), ("windows", 1.6)] {
            let motion = Motion {
                speed,
                ..Motion::default()
            };
            motions.leaves.insert(leaf.into(), motion);
        }
        assert_eq!(motions.get("windowsMove").speed, 1.6);
        assert_eq!(motions.get("fadeLayersIn").speed, 2.);
        assert_eq!(
            motions.glide("windows").map(|g| g.lasts),
            Some(Duration::from_millis(160))
        );
    }
}
