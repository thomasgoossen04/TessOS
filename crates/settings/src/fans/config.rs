//! What the owner chose for each fan. It is kept as JSON in [`FILE`](super::FILE), where a field
//! that is left out has its default.

use g1::app::nanoserde::{self, DeJson, SerJson};
use g1::uic::tr;

/// The hottest temperature a curve or condition can name, in °C.
pub const HOTTEST: u32 = 110;
/// The temperatures [`Config::limit`] can be.
pub const LIMITS: (u32, u32) = (70, 105);
/// The longest [`Fan::up`] and [`Fan::down`], in seconds.
pub const SLOWEST_CHANGE: u32 = 120;
/// The largest [`Fan::margin`], in °C.
pub const LARGEST_MARGIN: u32 = 20;
const MOST_FANS: usize = 64;
const MOST_CURVES: usize = 16;
const MOST_POINTS: usize = 32;
const MOST_CONDITIONS: usize = 8;

#[derive(Debug, Clone, PartialEq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub struct Config {
    /// The temperature of the processor or a graphics card, in °C, at which every fan that isn't
    /// automatic runs at full speed.
    #[nserde(default = 95)]
    pub limit: u32,
    #[nserde(default)]
    pub fans: Vec<Fan>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            limit: 95,
            fans: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub enum Mode {
    /// The motherboard or the graphics card decides.
    #[default]
    Automatic,
    Fixed,
    Curves,
    /// The speed of the fan in [`Fan::same_as`].
    Same,
}

/// The speed that several curves give together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub enum Combine {
    #[default]
    Highest,
    Lowest,
    Average,
}

#[derive(Debug, Clone, PartialEq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub struct Fan {
    /// See [`FanReading::id`](super::FanReading::id).
    pub id: String,
    /// The owner's name for it; empty for the one it has.
    #[nserde(default)]
    pub name: String,
    #[nserde(default)]
    pub mode: Mode,
    /// The speed of [`Mode::Fixed`], in percent.
    #[nserde(default = 50)]
    pub fixed: u32,
    #[nserde(default)]
    pub same_as: String,
    #[nserde(default)]
    pub curves: Vec<Curve>,
    #[nserde(default)]
    pub combine: Combine,
    /// The slowest it runs in percent, since a fan stalls below some speed. It stops only when 0
    /// is asked for.
    #[nserde(default = 20)]
    pub slowest: u32,
    /// How far a temperature has to fall before the fan slows down, in °C.
    #[nserde(default = 3)]
    pub margin: u32,
    /// The seconds from standstill to full speed.
    #[nserde(default = 3)]
    pub up: u32,
    /// The seconds from full speed to standstill.
    #[nserde(default = 20)]
    pub down: u32,
}

impl Fan {
    pub fn new(id: &str) -> Fan {
        Fan {
            id: id.into(),
            name: String::new(),
            mode: Mode::Automatic,
            fixed: 50,
            same_as: String::new(),
            curves: Vec::new(),
            combine: Combine::Highest,
            slowest: 20,
            margin: 3,
            up: 3,
            down: 20,
        }
    }
}

/// The speed that one temperature asks for.
#[derive(Debug, Clone, PartialEq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub struct Curve {
    /// See [`Sensor::id`](super::Sensor::id).
    pub sensor: String,
    /// Rising in temperature, at least one. Before the first and after the last, the speed stays.
    pub points: Vec<Point>,
    /// Whether the speed stays that of the last point passed, instead of going along to the next.
    #[nserde(default)]
    pub steps: bool,
    /// The curve only counts while all of these hold.
    #[nserde(default)]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub struct Point {
    /// In °C.
    pub at: u32,
    /// In percent.
    pub speed: u32,
}

#[derive(Debug, Clone, PartialEq, SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
pub struct Condition {
    pub sensor: String,
    /// Whether the sensor has to be at [`Condition::at`] or above, or else below it.
    pub above: bool,
    pub at: u32,
}

impl Curve {
    pub fn speed(&self, temperature: f32) -> f32 {
        let next = self
            .points
            .iter()
            .position(|p| p.at as f32 > temperature)
            .unwrap_or(self.points.len());
        let before = next.checked_sub(1).and_then(|i| self.points.get(i));
        match (before, self.points.get(next)) {
            (Some(a), Some(b)) if !self.steps => {
                let along = (temperature - a.at as f32) / (b.at - a.at) as f32;
                a.speed as f32 + (b.speed as f32 - a.speed as f32) * along
            }
            (Some(point), _) | (None, Some(point)) => point.speed as f32,
            (None, None) => 100.0,
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut config: Config = DeJson::deserialize_json(text).map_err(|e| e.to_string())?;
        config.check()?;
        Ok(config)
    }

    pub fn text(&self) -> String {
        self.serialize_json()
    }

    pub fn fan(&self, id: &str) -> Option<&Fan> {
        self.fans.iter().find(|fan| fan.id == id)
    }

    /// The entry of a fan, which is made if there is none.
    pub fn fan_mut(&mut self, id: &str) -> &mut Fan {
        let at = self.fans.iter().position(|fan| fan.id == id);
        let at = at.unwrap_or_else(|| {
            self.fans.push(Fan::new(id));
            self.fans.len() - 1
        });
        &mut self.fans[at]
    }

    /// The fan whose choices decide the speed of `fan`: itself, or the one it is the same as.
    pub fn rule<'a>(&'a self, fan: &'a Fan) -> &'a Fan {
        match fan.mode {
            Mode::Same => self.fan(&fan.same_as).unwrap_or(fan),
            _ => fan,
        }
    }

    /// The fans that are the same as `id`.
    pub fn followers<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Fan> {
        self.fans
            .iter()
            .filter(move |fan| fan.mode == Mode::Same && fan.same_as == id)
    }

    /// Brings numbers into their range and points in order, and refuses what has no meaning.
    pub fn check(&mut self) -> Result<(), String> {
        self.limit = self.limit.clamp(LIMITS.0, LIMITS.1);
        if self.fans.len() > MOST_FANS {
            return Err(tr!(
                "There can be {MOST_FANS} fans at most.",
                MOST_FANS = MOST_FANS
            ));
        }
        for i in 0..self.fans.len() {
            let fan = &self.fans[i];
            if fan.id.is_empty() || fan.id.contains(['\n', '\t']) {
                return Err(tr!("A fan has no usable id."));
            }
            if self.fans[..i].iter().any(|other| other.id == fan.id) {
                return Err(tr!("The fan {id} is there twice.", id = fan.id));
            }
            if fan.mode == Mode::Same {
                let other = self.fan(&fan.same_as);
                if other.is_none_or(|other| other.mode == Mode::Same) {
                    return Err(tr!(
                        "The fan {id} is the same as a fan without a speed of its own.",
                        id = fan.id
                    ));
                }
            }
        }
        for fan in &mut self.fans {
            fan.fixed = fan.fixed.min(100);
            fan.slowest = fan.slowest.min(100);
            fan.margin = fan.margin.min(LARGEST_MARGIN);
            fan.up = fan.up.min(SLOWEST_CHANGE);
            fan.down = fan.down.min(SLOWEST_CHANGE);
            if fan.mode == Mode::Curves && fan.curves.is_empty() {
                return Err(tr!("The fan {id} follows no temperature.", id = fan.id));
            }
            if fan.curves.len() > MOST_CURVES {
                return Err(tr!(
                    "A fan has {MOST_CURVES} curves at most.",
                    MOST_CURVES = MOST_CURVES
                ));
            }
            for curve in &mut fan.curves {
                if curve.points.is_empty() || curve.points.len() > MOST_POINTS {
                    return Err(tr!(
                        "A curve has 1 to {MOST_POINTS} points.",
                        MOST_POINTS = MOST_POINTS
                    ));
                }
                if curve.conditions.len() > MOST_CONDITIONS {
                    return Err(tr!(
                        "A curve has {MOST_CONDITIONS} conditions at most.",
                        MOST_CONDITIONS = MOST_CONDITIONS
                    ));
                }
                for point in &mut curve.points {
                    point.at = point.at.min(HOTTEST);
                    point.speed = point.speed.min(100);
                }
                curve.points.sort_by_key(|point| point.at);
                curve.points.dedup_by_key(|point| point.at);
                for condition in &mut curve.conditions {
                    condition.at = condition.at.min(HOTTEST);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[(u32, u32)], steps: bool) -> Curve {
        Curve {
            sensor: "cpu".into(),
            points: points
                .iter()
                .map(|(at, speed)| Point {
                    at: *at,
                    speed: *speed,
                })
                .collect(),
            steps,
            conditions: Vec::new(),
        }
    }

    #[test]
    fn a_curve_goes_from_point_to_point() {
        let smooth = curve(&[(40, 20), (60, 40), (80, 100)], false);
        for (at, speed) in [
            (10.0, 20.0),
            (40.0, 20.0),
            (50.0, 30.0),
            (70.0, 70.0),
            (99.0, 100.0),
        ] {
            assert_eq!(smooth.speed(at), speed, "{at}");
        }
        let steps = curve(&[(20, 0), (60, 70)], true);
        assert_eq!((steps.speed(59.9), steps.speed(60.0)), (0.0, 70.0));
    }

    #[test]
    fn a_file_may_leave_fields_out() {
        let config = Config::parse(
            r#"{"fans":[{"id":"a","mode":"Curves","curves":[
                {"sensor":"cpu","points":[{"at":80,"speed":300},{"at":40,"speed":0}]}]}]}"#,
        )
        .expect("a config");
        assert_eq!(config.limit, 95);
        let fan = config.fan("a").expect("the fan");
        assert_eq!((fan.slowest, fan.down), (20, 20));
        assert_eq!(fan.curves[0], curve(&[(40, 0), (80, 100)], false));
        assert_eq!(Config::parse(&config.text()), Ok(config));
        assert_eq!(Config::parse("{}"), Ok(Config::default()));
    }

    #[test]
    fn what_has_no_meaning_is_refused() {
        for text in [
            r#"{"fans":[{"id":"a"},{"id":"a"}]}"#,
            r#"{"fans":[{"id":"a","mode":"Curves"}]}"#,
            r#"{"fans":[{"id":"a","mode":"Same","same_as":"a"}]}"#,
            r#"{"fans":[{"id":"a","mode":"Same","same_as":"b"}]}"#,
            r#"{"fans":[{"id":"a","curves":[{"sensor":"cpu","points":[]}]}]}"#,
            "fans",
        ] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }
}
