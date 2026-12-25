//! The speeds that follow from the choices and the temperatures. It touches no hardware.

use std::collections::{HashMap, HashSet};

use super::hardware::chip_of;
use super::{Combine, Config, Curve, Fan, FanReading, Kind, Mode, Sensor};

/// How long a temperature may be missing before its fans run at full speed.
const PATIENCE: f32 = 10.0;
/// How far below the limit the processor and graphics cards have to be before it ends, in °C.
const RELIEF: f32 = 5.0;

/// The sensor that a choice names can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing(pub String);

/// What `curve` asks for; `None` while one of its conditions doesn't hold.
pub fn asked(
    curve: &Curve,
    mut temperature: impl FnMut(&str) -> Option<f32>,
) -> Result<Option<f32>, Missing> {
    let mut read = |id: &str| temperature(id).ok_or_else(|| Missing(id.to_owned()));
    let speed = curve.speed(read(&curve.sensor)?);
    let mut holds = true;
    for condition in &curve.conditions {
        holds &= (read(&condition.sensor)? >= condition.at as f32) == condition.above;
    }
    Ok(holds.then_some(speed))
}

/// The speed a fan should have by `rule`, before how quickly it may change; `None` when it is
/// automatic.
pub fn wanted(
    rule: &Fan,
    mut temperature: impl FnMut(&str) -> Option<f32>,
) -> Result<Option<f32>, Missing> {
    let speed = match rule.mode {
        Mode::Automatic | Mode::Same => return Ok(None),
        Mode::Fixed => rule.fixed as f32,
        Mode::Curves => {
            let mut speeds = Vec::new();
            for curve in &rule.curves {
                speeds.extend(asked(curve, &mut temperature)?);
            }
            match rule.combine {
                _ if speeds.is_empty() => 0.0,
                Combine::Highest => speeds.iter().copied().fold(0.0, f32::max),
                Combine::Lowest => speeds.iter().copied().fold(100.0, f32::min),
                Combine::Average => speeds.iter().sum::<f32>() / speeds.len() as f32,
            }
        }
    };
    // Half a percent is what rounds to none.
    Ok(Some(if speed < 0.5 {
        0.0
    } else {
        speed.max(rule.slowest as f32)
    }))
}

/// The sensors that decide the speed of a fan, conditions included.
pub fn sensors_of(config: &Config) -> HashSet<&str> {
    let mut ids = HashSet::new();
    for fan in &config.fans {
        let rule = config.rule(fan);
        if rule.mode != Mode::Curves {
            continue;
        }
        for curve in &rule.curves {
            ids.insert(curve.sensor.as_str());
            ids.extend(curve.conditions.iter().map(|c| c.sensor.as_str()));
        }
    }
    ids
}

/// The chips of the sensors that decide a speed, and of the fans that aren't automatic. How hot
/// these are counts for the limit.
pub fn chips_of(config: &Config) -> HashSet<&str> {
    let fans = config
        .fans
        .iter()
        .filter(|fan| !matches!(config.rule(fan).mode, Mode::Automatic | Mode::Same))
        .map(|fan| fan.id.as_str());
    sensors_of(config)
        .into_iter()
        .chain(fans)
        .map(chip_of)
        .collect()
}

#[derive(Default)]
struct State {
    speed: Option<f32>,
    /// Each temperature as the fan sees it: rises at once, falls [`Fan::margin`] behind.
    felt: HashMap<String, f32>,
    /// For how many seconds a sensor has been missing.
    missing: f32,
}

/// The speed for a fan.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub fan: String,
    /// In percent; `None` leaves the fan to the hardware.
    pub speed: Option<u32>,
    /// What the owner should know, if anything.
    pub trouble: String,
}

/// Follows the temperatures from one step to the next.
#[derive(Default)]
pub struct Engine {
    states: HashMap<String, State>,
    hot: bool,
    /// For how many seconds the processor's temperature has been missing.
    blind: f32,
}

impl Engine {
    /// Whether the processor or a graphics card reached the limit.
    pub fn hot(&self) -> bool {
        self.hot
    }

    /// The speed of every fan of `config` that is there, `passed` seconds after the last step.
    pub fn step(
        &mut self,
        config: &Config,
        sensors: &[Sensor],
        fans: &[FanReading],
        passed: f32,
    ) -> Vec<Order> {
        let hottest = sensors
            .iter()
            .filter(|sensor| sensor.main)
            .map(|sensor| sensor.value)
            .fold(0.0, f32::max);
        let limit = config.limit as f32;
        let seen = sensors
            .iter()
            .any(|sensor| sensor.main && sensor.kind == Kind::Cpu);
        self.blind = if seen { 0.0 } else { self.blind + passed };
        self.hot = hottest >= limit || (self.hot && (!seen || hottest > limit - RELIEF));
        // Without it the limit protects nothing.
        let blind = self.blind >= PATIENCE;
        let mut orders = Vec::new();
        for fan in &config.fans {
            let Some(there) = fans.iter().find(|reading| reading.id == fan.id) else {
                self.states.remove(&fan.id);
                continue;
            };
            let rule = config.rule(fan);
            if matches!(rule.mode, Mode::Automatic | Mode::Same) {
                self.states.remove(&fan.id);
                orders.push(Order {
                    fan: fan.id.clone(),
                    speed: None,
                    trouble: String::new(),
                });
                continue;
            }
            let state = self.states.entry(fan.id.clone()).or_default();
            let mut order = state.step(rule, there, sensors, self.hot || blind, passed);
            if blind && order.trouble.is_empty() {
                order.trouble = "Runs at full speed, because the processor's temperature can't be \
                                 read."
                    .into();
            }
            orders.push(order);
        }
        self.states.retain(|id, _| config.fan(id).is_some());
        orders
    }
}

impl State {
    fn step(
        &mut self,
        rule: &Fan,
        there: &FanReading,
        sensors: &[Sensor],
        full: bool,
        passed: f32,
    ) -> Order {
        let felt = &mut self.felt;
        let wanted = wanted(rule, |id| {
            let now = sensors.iter().find(|sensor| sensor.id == id)?.value;
            let felt = felt.entry(id.to_owned()).or_insert(now);
            *felt = felt.clamp(now, now + rule.margin as f32);
            Some(*felt)
        });
        let order = |speed: Option<f32>, trouble: String| Order {
            fan: there.id.clone(),
            // A fan that can't be told to stop is left to the hardware, which may stop it.
            speed: speed
                .map(|speed| speed.round() as u32)
                .filter(|speed| *speed > 0 || there.slowest == 0)
                .map(|speed| speed.clamp(there.slowest, 100)),
            trouble,
        };
        let target = match wanted {
            Ok(target) => {
                self.missing = 0.0;
                target.unwrap_or(100.0)
            }
            Err(Missing(id)) => {
                self.missing += passed;
                if self.missing < PATIENCE && !full {
                    // As it is, which at the start is automatic.
                    return order(self.speed, String::new());
                }
                self.speed = Some(100.0);
                return order(
                    self.speed,
                    format!("Runs at full speed, because the temperature {id} can't be read."),
                );
            }
        };
        if full {
            self.speed = Some(100.0);
            return order(self.speed, String::new());
        }
        let from = self
            .speed
            .unwrap_or_else(|| there.percent.map_or(target, |percent| percent as f32));
        // No time at all is as quick as it gets.
        let step = |seconds: u32| match seconds {
            0 => 100.0,
            seconds => 100.0 * passed / seconds as f32,
        };
        let mut speed = if target > from {
            (from + step(rule.up)).min(target)
        } else {
            (from - step(rule.down)).max(target)
        };
        // Between standstill and the slowest speed there is nothing to stay at.
        if speed < rule.slowest as f32 {
            speed = if target > 0.0 {
                rule.slowest as f32
            } else {
                0.0
            };
        }
        self.speed = Some(speed);
        order(self.speed, String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Condition, Kind, Point};
    use super::*;

    fn sensor(id: &str, value: f32) -> Sensor {
        Sensor {
            id: id.into(),
            name: id.into(),
            kind: Kind::Cpu,
            main: true,
            value,
        }
    }

    fn at(cpu: f32, gpu: f32) -> Vec<Sensor> {
        vec![sensor("cpu", cpu), sensor("gpu", gpu)]
    }

    fn on_from(id: &str, at: u32, speed: u32) -> Curve {
        Curve {
            sensor: id.into(),
            points: vec![Point { at: 20, speed: 0 }, Point { at, speed }],
            steps: true,
            conditions: Vec::new(),
        }
    }

    /// Off below 60 °C of the graphics card and 80 °C of the processor.
    fn config(combine: Combine) -> Config {
        let mut config = Config::default();
        *config.fan_mut("case") = Fan {
            mode: Mode::Curves,
            curves: vec![on_from("gpu", 60, 50), on_from("cpu", 80, 90)],
            combine,
            up: 0,
            down: 0,
            ..Fan::new("case")
        };
        config
    }

    fn fans() -> Vec<FanReading> {
        ["case", "rear"].map(FanReading::sample).to_vec()
    }

    fn speed(engine: &mut Engine, config: &Config, sensors: &[Sensor]) -> Option<u32> {
        engine.step(config, sensors, &fans(), 1.0)[0].speed
    }

    #[test]
    fn each_temperature_asks_for_itself() {
        for (combine, speeds) in [
            (Combine::Highest, [0, 50, 90, 90]),
            (Combine::Lowest, [0, 0, 0, 50]),
            (Combine::Average, [0, 25, 45, 70]),
        ] {
            let config = config(combine);
            let given = [(50.0, 50.0), (50.0, 65.0), (85.0, 50.0), (85.0, 65.0)]
                .map(|(cpu, gpu)| speed(&mut Engine::default(), &config, &at(cpu, gpu)));
            assert_eq!(given, speeds.map(Some), "{combine:?}");
        }
    }

    #[test]
    fn a_curve_counts_while_its_conditions_hold() {
        let mut config = config(Combine::Highest);
        let curves = &mut config.fans[0].curves;
        curves.truncate(1);
        curves[0].conditions = vec![Condition {
            sensor: "cpu".into(),
            above: true,
            at: 80,
        }];
        let mut engine = Engine::default();
        assert_eq!(speed(&mut engine, &config, &at(70.0, 65.0)), Some(0));
        assert_eq!(speed(&mut engine, &config, &at(80.0, 65.0)), Some(50));
        config.fans[0].curves[0].conditions[0].above = false;
        assert_eq!(speed(&mut engine, &config, &at(80.0, 65.0)), Some(0));
    }

    #[test]
    fn a_temperature_around_a_step_does_not_switch_the_fan_each_time() {
        let config = config(Combine::Highest);
        let mut engine = Engine::default();
        let speeds = [59.0, 60.0, 58.0, 60.0, 57.5, 56.9]
            .map(|gpu| speed(&mut engine, &config, &at(40.0, gpu)));
        assert_eq!(speeds, [0, 50, 50, 50, 50, 0].map(Some));
    }

    #[test]
    fn speeds_change_as_quickly_as_chosen() {
        let mut config = config(Combine::Highest);
        config.fans[0].up = 10;
        config.fans[0].down = 20;
        let mut engine = Engine::default();
        let mut run = |gpu: f32, steps: usize| -> Vec<u32> {
            (0..steps)
                .filter_map(|_| speed(&mut engine, &config, &at(40.0, gpu)))
                .collect()
        };
        assert_eq!(run(30.0, 10).last(), Some(&0));
        // It starts at its slowest speed and stops from there.
        assert_eq!(run(65.0, 5), [20, 30, 40, 50, 50]);
        assert_eq!(run(30.0, 7), [45, 40, 35, 30, 25, 20, 0]);
    }

    #[test]
    fn a_fan_is_the_same_as_another_or_automatic() {
        let mut config = config(Combine::Highest);
        config.fan_mut("rear").mode = Mode::Same;
        config.fan_mut("rear").same_as = "case".into();
        config.fan_mut("gone").mode = Mode::Fixed;
        config.check().expect("a config");
        let given = |config: &Config| -> Vec<Option<u32>> {
            Engine::default()
                .step(config, &at(40.0, 65.0), &fans(), 1.0)
                .iter()
                .map(|order| order.speed)
                .collect()
        };
        assert_eq!(given(&config), [Some(50), Some(50)]);
        config.fan_mut("case").mode = Mode::Automatic;
        assert_eq!(given(&config), [None, None]);
    }

    #[test]
    fn fans_run_at_full_speed_when_it_is_too_hot() {
        let mut config = config(Combine::Highest);
        config.fan_mut("case").mode = Mode::Fixed;
        config.fan_mut("rear").mode = Mode::Automatic;
        let mut engine = Engine::default();
        for (cpu, expected) in [(94.0, 50), (95.0, 100), (91.0, 100), (89.0, 50)] {
            let orders = engine.step(&config, &at(cpu, 40.0), &fans(), 1.0);
            assert_eq!(orders[0].speed, Some(expected), "{cpu}");
            assert_eq!(orders[1].speed, None);
        }
    }

    #[test]
    fn a_missing_temperature_ends_in_full_speed() {
        let config = config(Combine::Lowest);
        let mut engine = Engine::default();
        assert_eq!(
            speed(&mut engine, &config, &[sensor("cpu", 30.0)]),
            None,
            "automatic until it is there"
        );
        assert_eq!(speed(&mut engine, &config, &at(85.0, 65.0)), Some(50));
        assert_eq!(
            speed(&mut engine, &config, &[sensor("cpu", 30.0)]),
            Some(50)
        );
        for _ in 0..10 {
            speed(&mut engine, &config, &[]);
        }
        let order = engine.step(&config, &[], &fans(), 1.0).remove(0);
        assert_eq!(order.speed, Some(100));
        assert!(order.trouble.contains("gpu"));
        assert_eq!(speed(&mut engine, &config, &at(30.0, 30.0)), Some(0));
    }

    #[test]
    fn without_the_processors_temperature_fans_end_in_full_speed() {
        let mut config = config(Combine::Highest);
        config.fan_mut("case").mode = Mode::Fixed;
        let mut engine = Engine::default();
        for second in 1..12 {
            let order = engine.step(&config, &[], &fans(), 1.0).remove(0);
            let full = second >= 10;
            assert_eq!(order.speed, Some(if full { 100 } else { 50 }), "{second}");
            assert_eq!(order.trouble.contains("processor"), full);
        }
        assert!(!engine.hot());
        assert_eq!(speed(&mut engine, &config, &at(40.0, 40.0)), Some(50));
        // Heat isn't over because it can't be seen.
        engine.step(&config, &at(96.0, 40.0), &fans(), 1.0);
        assert_eq!(speed(&mut engine, &config, &[]), Some(100));
    }

    #[test]
    fn a_fan_keeps_to_what_its_hardware_can_do() {
        let mut config = config(Combine::Highest);
        config.fans[0].curves[0].points[1].speed = 25;
        let mut fan = FanReading::sample("case");
        fan.slowest = 30;
        for (gpu, speed) in [(30.0, None), (65.0, Some(30))] {
            let orders = Engine::default().step(&config, &at(30.0, gpu), &[fan.clone()], 1.0);
            assert_eq!(orders[0].speed, speed);
        }
    }

    #[test]
    fn only_the_sensors_in_use_are_read() {
        let mut config = config(Combine::Highest);
        assert_eq!(sensors_of(&config), HashSet::from(["cpu", "gpu"]));
        config.fan_mut("case").mode = Mode::Fixed;
        assert!(sensors_of(&config).is_empty());
    }
}
