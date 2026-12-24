//! What the Lua config asked for: options, binds, rules, monitors, animations.

use std::collections::BTreeMap;

use smithay::input::keyboard::{Keysym, ModifiersState, xkb};

use crate::anim::{Curve, Motion, Motions};
use crate::desk::{Sides, Style};
use crate::pattern::Pattern;
use crate::value::{Value, map};

/// The options that are read here, with the value they have when the config doesn't set them.
const DEFAULTS: &[(&str, Value)] = &[
    ("animations.enabled", Value::Bool(true)),
    ("cursor.inactive_timeout", Value::Num(0.)),
    ("cursor.no_hardware_cursors", Value::Int(2)),
    ("decoration.active_opacity", Value::Num(1.)),
    ("decoration.blur.brightness", Value::Num(1.)),
    ("decoration.blur.contrast", Value::Num(0.8916)),
    ("decoration.blur.enabled", Value::Bool(true)),
    ("decoration.blur.noise", Value::Num(0.0117)),
    ("decoration.blur.passes", Value::Int(1)),
    ("decoration.blur.popups", Value::Bool(false)),
    ("decoration.blur.size", Value::Int(8)),
    ("decoration.blur.vibrancy", Value::Num(0.1696)),
    ("decoration.fullscreen_opacity", Value::Num(1.)),
    ("decoration.inactive_opacity", Value::Num(1.)),
    ("decoration.rounding", Value::Int(0)),
    ("decoration.shadow.color", Value::Int(0xee1a_1a1a)),
    ("decoration.shadow.enabled", Value::Bool(true)),
    ("decoration.shadow.range", Value::Int(4)),
    ("general.border_size", Value::Int(1)),
    ("general.col.active_border", Value::Int(0xffff_ffff)),
    ("general.col.inactive_border", Value::Int(0xff44_4444)),
    ("general.extend_border_grab_area", Value::Int(15)),
    ("general.gaps_in", Value::Int(5)),
    ("general.gaps_out", Value::Int(20)),
    ("general.layout", Value::Str(String::new())),
    ("general.resize_on_border", Value::Bool(false)),
    ("input.accel_profile", Value::Str(String::new())),
    ("input.follow_mouse", Value::Int(1)),
    ("input.kb_layout", Value::Str(String::new())),
    ("input.kb_model", Value::Str(String::new())),
    ("input.kb_options", Value::Str(String::new())),
    ("input.kb_rules", Value::Str(String::new())),
    ("input.kb_variant", Value::Str(String::new())),
    ("input.left_handed", Value::Bool(false)),
    ("input.natural_scroll", Value::Bool(false)),
    ("input.numlock_by_default", Value::Bool(false)),
    ("input.repeat_delay", Value::Int(600)),
    ("input.repeat_rate", Value::Int(25)),
    ("input.scroll_factor", Value::Num(1.)),
    ("input.sensitivity", Value::Num(0.)),
    ("input.touchpad.clickfinger_behavior", Value::Bool(false)),
    ("input.touchpad.disable_while_typing", Value::Bool(true)),
    ("input.touchpad.natural_scroll", Value::Bool(false)),
    ("input.touchpad.scroll_factor", Value::Num(1.)),
    ("input.touchpad.tap_to_click", Value::Bool(true)),
    ("misc.background_color", Value::Int(0xff11_1111)),
    ("misc.focus_on_activate", Value::Bool(false)),
    ("misc.vrr", Value::Int(0)),
    ("scrolling.column_width", Value::Num(0.5)),
    ("xwayland.enabled", Value::Bool(true)),
];

/// The names an option goes by: `general:border_size` and `tap-to-click` are other spellings.
fn normal(name: &str) -> String {
    name.replace([':'], ".").replace('-', "_")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mods(u8);

impl Mods {
    const SHIFT: Mods = Mods(1);
    const CTRL: Mods = Mods(2);
    const ALT: Mods = Mods(4);
    const SUPER: Mods = Mods(8);

    pub(crate) fn of(state: &ModifiersState) -> Mods {
        let mut mods = Mods(0);
        for (on, bit) in [
            (state.shift, Mods::SHIFT),
            (state.ctrl, Mods::CTRL),
            (state.alt, Mods::ALT),
            (state.logo, Mods::SUPER),
        ] {
            mods.0 |= if on { bit.0 } else { 0 };
        }
        mods
    }

    fn named(name: &str) -> Option<Mods> {
        match name.to_ascii_uppercase().as_str() {
            "SHIFT" => Some(Mods::SHIFT),
            "CTRL" | "CONTROL" => Some(Mods::CTRL),
            "ALT" | "MOD1" => Some(Mods::ALT),
            "SUPER" | "WIN" | "LOGO" | "MOD4" | "META" => Some(Mods::SUPER),
            _ => None,
        }
    }

    /// The bits Hyprland's IPC gives them.
    pub(crate) fn mask(self) -> i32 {
        let bit = |mods: Mods, bit: i32| if self.0 & mods.0 != 0 { bit } else { 0 };
        bit(Mods::SHIFT, 1) | bit(Mods::CTRL, 4) | bit(Mods::ALT, 8) | bit(Mods::SUPER, 64)
    }

    /// The keys that have to be down for these.
    pub(crate) fn keys(self) -> Vec<Keysym> {
        [
            (Mods::SHIFT, Keysym::Shift_L),
            (Mods::CTRL, Keysym::Control_L),
            (Mods::ALT, Keysym::Alt_L),
            (Mods::SUPER, Keysym::Super_L),
        ]
        .into_iter()
        .filter(|(mods, _)| self.0 & mods.0 != 0)
        .map(|(_, key)| key)
        .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Sym(Keysym),
    /// As the kernel numbers it, plus 8.
    Code(u32),
    Button(u32),
    WheelUp,
    WheelDown,
}

/// Reads `SUPER + SHIFT + Return`, or a list with commas or spaces.
pub(crate) fn parse_keys(text: &str) -> Result<(Mods, Key), String> {
    let mut mods = Mods::default();
    let mut key = None;
    let parts: Vec<&str> = text
        .split(['+', ',', ' ', '&'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    for (i, part) in parts.iter().enumerate() {
        match Mods::named(part) {
            Some(named) if i + 1 < parts.len() => mods.0 |= named.0,
            _ if key.is_some() => return Err(format!("`{text}` has more than one key")),
            _ => key = Some(parse_key(part)?),
        }
    }
    let key = key.ok_or_else(|| format!("`{text}` has no key"))?;
    Ok((mods, key))
}

pub(crate) fn parse_mods(text: &str) -> Mods {
    let named = text
        .split(['+', ',', ' ', '&', '_'])
        .filter_map(Mods::named);
    Mods(named.fold(0, |all, mods| all | mods.0))
}

pub(crate) fn parse_key(name: &str) -> Result<Key, String> {
    let number = |text: &str| {
        text.parse::<u32>()
            .map_err(|_| format!("`{name}` has no number"))
    };
    match name {
        "mouse_up" => return Ok(Key::WheelUp),
        "mouse_down" => return Ok(Key::WheelDown),
        _ => {}
    }
    if let Some(button) = name.strip_prefix("mouse:") {
        return Ok(Key::Button(number(button)?));
    }
    if let Some(code) = name.strip_prefix("code:") {
        return Ok(Key::Code(number(code)?));
    }
    let sym = xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
    if sym == Keysym::NoSymbol {
        return Err(format!("there is no key `{name}`"));
    }
    Ok(Key::Sym(sym))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    /// A Lua function by its number.
    Run(i64),
    /// `hl.dsp.<name>(argument)`
    Dispatch(String, Value),
}

impl Action {
    pub(crate) fn read(value: &Value) -> Result<Action, String> {
        let name = value.get("dsp").str().ok_or("this is nothing to do")?;
        Ok(Action::Dispatch(name.into(), value.get("argument").clone()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bind {
    /// As the config wrote it.
    pub(crate) keys: String,
    pub(crate) mods: Mods,
    pub(crate) key: Key,
    pub(crate) action: Action,
    pub(crate) submap: String,
    pub(crate) description: String,
    pub(crate) release: bool,
    pub(crate) repeating: bool,
    pub(crate) locked: bool,
    pub(crate) mouse: bool,
    pub(crate) non_consuming: bool,
    pub(crate) transparent: bool,
    pub(crate) ignore_mods: bool,
}

/// A window rule or a layer rule.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rule {
    name: String,
    enabled: bool,
    matches: Vec<(String, Match)>,
    /// Everything but `name`, `match` and `enabled`.
    effects: Value,
}

#[derive(Debug, Clone, PartialEq)]
enum Match {
    Text(Pattern),
    Is(bool),
    Workspace(String),
}

/// What rules look at. `None` where it doesn't have the property.
#[derive(Default)]
pub(crate) struct Subject<'a> {
    pub(crate) class: &'a str,
    pub(crate) title: &'a str,
    pub(crate) initial_class: &'a str,
    pub(crate) initial_title: &'a str,
    pub(crate) namespace: &'a str,
    pub(crate) workspace: &'a str,
    pub(crate) monitor: &'a str,
    pub(crate) focus: bool,
    pub(crate) floating: bool,
    pub(crate) fullscreen: bool,
    pub(crate) pinned: bool,
    pub(crate) xwayland: bool,
}

impl Rule {
    fn read(value: &Value) -> Result<Rule, String> {
        let mut matches = Vec::new();
        for (key, wanted) in value.get("match").members() {
            let found = match (key.as_str(), wanted) {
                ("workspace", wanted) => {
                    Match::Workspace(wanted.text().ok_or("`workspace` needs a selector")?)
                }
                (_, Value::Bool(on)) => Match::Is(*on),
                (_, wanted) => {
                    let text = wanted
                        .text()
                        .ok_or_else(|| format!("`{key}` needs a pattern"))?;
                    Match::Text(Pattern::new(&text)?)
                }
            };
            matches.push((key.clone(), found));
        }
        let effects = value
            .members()
            .iter()
            .filter(|(key, _)| !["name", "match", "enabled"].contains(&key.as_str()))
            .cloned()
            .collect();
        Ok(Rule {
            name: value.get("name").text().unwrap_or_default(),
            enabled: value.get("enabled").bool().unwrap_or(true),
            matches,
            effects: Value::Map(effects),
        })
    }

    fn fits(&self, of: &Subject) -> bool {
        self.enabled
            && self.matches.iter().all(|(key, wanted)| match wanted {
                Match::Text(pattern) => match key.as_str() {
                    "class" => pattern.matches(of.class),
                    "title" => pattern.matches(of.title),
                    "initial_class" => pattern.matches(of.initial_class),
                    "initial_title" => pattern.matches(of.initial_title),
                    "namespace" => pattern.matches(of.namespace),
                    _ => false,
                },
                Match::Is(on) => match key.as_str() {
                    "focus" => of.focus == *on,
                    "float" | "floating" => of.floating == *on,
                    "fullscreen" => of.fullscreen == *on,
                    "pin" | "pinned" => of.pinned == *on,
                    "xwayland" => of.xwayland == *on,
                    _ => false,
                },
                Match::Workspace(selector) => {
                    let monitor = selector
                        .strip_prefix("m[")
                        .and_then(|s| s.strip_suffix(']'));
                    match monitor {
                        Some(monitor) => monitor == of.monitor,
                        None => {
                            selector == of.workspace
                                || *selector == format!("name:{}", of.workspace)
                        }
                    }
                }
            })
    }
}

/// What the rules that fit give together; a later rule wins.
fn effects(rules: &[Rule], of: &Subject) -> Value {
    let mut all: Vec<(String, Value)> = Vec::new();
    for (key, value) in rules
        .iter()
        .filter(|rule| rule.fits(of))
        .flat_map(|rule| rule.effects.members())
    {
        match all.iter_mut().find(|(other, _)| other == key) {
            Some((_, old)) => *old = value.clone(),
            None => all.push((key.clone(), value.clone())),
        }
    }
    Value::Map(all)
}

fn add_rule(rules: &mut Vec<Rule>, value: &Value) -> Result<(), String> {
    let rule = Rule::read(value)?;
    match rules
        .iter_mut()
        .find(|other| !rule.name.is_empty() && other.name == rule.name)
    {
        Some(other) => *other = rule,
        None => rules.push(rule),
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Mode {
    #[default]
    Preferred,
    HighestResolution,
    HighestRate,
    /// Width, height, and refresh rate in Hz, 0 for the best there is.
    Size(i32, i32, f64),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MonitorRule {
    /// A connector, `desc:` and the start of a description, or nothing for every other monitor.
    pub(crate) output: String,
    pub(crate) mode: Mode,
    /// `None` puts it to the right of the others.
    pub(crate) position: Option<(i32, i32)>,
    /// `None` goes by the size of its pixels.
    pub(crate) scale: Option<f64>,
    pub(crate) transform: i32,
    pub(crate) disabled: bool,
    pub(crate) vrr: Option<bool>,
}

impl MonitorRule {
    fn read(value: &Value) -> Result<MonitorRule, String> {
        let mode = value.get("mode").text().unwrap_or_default();
        let position = value.get("position").text().unwrap_or_default();
        let pair = |text: &str| -> Option<(i32, i32)> {
            let (a, b) = text.split_once('x')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        };
        let parsed = match mode.as_str() {
            "" | "preferred" => Mode::Preferred,
            "highres" => Mode::HighestResolution,
            "highrr" | "maxwidth" => Mode::HighestRate,
            "disable" | "disabled" => Mode::Preferred,
            text => {
                let (size, rate) = text.split_once('@').unwrap_or((text, "0"));
                let rate = rate.trim_end_matches("Hz").parse();
                match (pair(size), rate) {
                    (Some((w, h)), Ok(rate)) if w > 0 && h > 0 => Mode::Size(w, h, rate),
                    _ => return Err(format!("`{text}` is no mode")),
                }
            }
        };
        let scale = value.get("scale");
        Ok(MonitorRule {
            output: value.get("output").text().unwrap_or_default(),
            mode: parsed,
            position: pair(&position),
            scale: scale.num().filter(|s| (0.25..=10.).contains(s)),
            transform: value.get("transform").int().unwrap_or(0).clamp(0, 7),
            disabled: value.get("disabled").bool().unwrap_or(false) || mode.starts_with("disable"),
            vrr: value.get("vrr").bool(),
        })
    }
}

/// One or two colors along a direction, premultiplied.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Gradient {
    pub(crate) from: [f32; 4],
    pub(crate) to: [f32; 4],
    /// Degrees.
    pub(crate) angle: f32,
}

/// Reads `rgba(rrggbbaa)`, `rgb(rrggbb)`, `#rrggbb`, `#rrggbbaa`, `0xaarrggbb` or that number.
/// The result is premultiplied.
pub(crate) fn parse_color(value: &Value) -> Option<[f32; 4]> {
    let argb = match value {
        Value::Str(text) => {
            let text = text.trim();
            let rgba = |hex: &str| match hex.len() {
                6 => Some(0xff00_0000 | u32::from_str_radix(hex, 16).ok()?),
                8 => Some(u32::from_str_radix(hex, 16).ok()?.rotate_right(8)),
                _ => None,
            };
            if let Some(hex) = text.strip_prefix("0x") {
                u32::from_str_radix(hex, 16).ok()?
            } else if let Some(hex) = text.strip_prefix('#') {
                rgba(hex)?
            } else {
                let (_, inner) = text.split_once('(')?;
                rgba(inner.strip_suffix(')')?.trim())?
            }
        }
        value => value.num()? as i64 as u32,
    };
    let [a, r, g, b] = argb.to_be_bytes().map(|byte| f32::from(byte) / 255.);
    Some([r * a, g * a, b * a, a])
}

pub(crate) fn parse_gradient(value: &Value) -> Option<Gradient> {
    let (colors, angle): (Vec<[f32; 4]>, f32) = match value {
        Value::Str(text) => {
            let mut angle = 0.;
            let mut colors = Vec::new();
            for part in text.split_whitespace() {
                match part.strip_suffix("deg") {
                    Some(degrees) => angle = degrees.parse().ok()?,
                    None => colors.push(parse_color(&part.into())?),
                }
            }
            (colors, angle)
        }
        Value::Map(_) => (
            value
                .get("colors")
                .items()
                .iter()
                .map(parse_color)
                .collect::<Option<_>>()?,
            value.get("angle").num().unwrap_or(0.) as f32,
        ),
        value => (vec![parse_color(value)?], 0.),
    };
    Some(Gradient {
        from: *colors.first()?,
        to: *colors.last()?,
        angle,
    })
}

/// A size for all sides, `"5 10"` as in CSS, or a table with the sides.
fn parse_sides(value: &Value) -> Option<Sides> {
    if let Value::Map(_) = value {
        let side = |name| value.get(name).int().unwrap_or(0);
        return Some(Sides {
            top: side("top"),
            right: side("right"),
            bottom: side("bottom"),
            left: side("left"),
        });
    }
    let text = value.text()?;
    let sizes: Vec<i32> = text
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<f64>().ok().map(|n| n as i32))
        .collect::<Option<_>>()?;
    let (top, right, bottom, left) = match sizes[..] {
        [a] => (a, a, a, a),
        [a, b] => (a, b, a, b),
        [a, b, c] => (a, b, c, b),
        [a, b, c, d] => (a, b, c, d),
        _ => return None,
    };
    Some(Sides {
        top,
        right,
        bottom,
        left,
    })
}

#[derive(Debug, Default)]
pub(crate) struct Config {
    options: BTreeMap<String, Value>,
    pub(crate) binds: Vec<Bind>,
    window_rules: Vec<Rule>,
    layer_rules: Vec<Rule>,
    pub(crate) monitors: Vec<MonitorRule>,
    pub(crate) motions: Motions,
    pub(crate) env: BTreeMap<String, String>,
    /// Whether the config loads the plugin that draws title bars in Hyprland.
    pub(crate) titlebars: bool,
    pub(crate) submap: String,
    pub(crate) errors: Vec<String>,
}

impl Config {
    /// Takes a call from the config. `None` when it isn't about the config.
    pub(crate) fn call(&mut self, name: &str, value: &Value) -> Option<Result<Value, String>> {
        let done = match name {
            "config" => {
                self.set("", value);
                Ok(())
            }
            "get_config" => {
                return Some(Ok(value.text().map_or(Value::Nil, |name| self.get(&name))));
            }
            "bind" => self.bind(value),
            "unbind" => value
                .text()
                .ok_or_else(|| "unbind needs the keys".to_owned())
                .and_then(|text| {
                    if text == "all" {
                        self.binds.clear();
                        return Ok(());
                    }
                    let (mods, key) = parse_keys(&text)?;
                    self.binds.retain(|b| b.mods != mods || b.key != key);
                    Ok(())
                }),
            "window_rule" => add_rule(&mut self.window_rules, value),
            "layer_rule" => add_rule(&mut self.layer_rules, value),
            "workspace_rule" => Ok(()),
            "monitor" => MonitorRule::read(value).map(|rule| {
                self.monitors.retain(|other| other.output != rule.output);
                self.monitors.push(rule);
            }),
            "env" => {
                if let (Some(name), Some(text)) =
                    (value.get("name").str(), value.get("value").str())
                {
                    self.env.insert(name.into(), text.into());
                }
                Ok(())
            }
            "curve" => self.curve(value),
            "animation" => self.animation(value),
            _ => return None,
        };
        Some(done.map(|()| Value::Nil))
    }

    fn set(&mut self, prefix: &str, value: &Value) {
        for (key, value) in value.members() {
            let name = if prefix.is_empty() {
                normal(key)
            } else {
                format!("{prefix}.{}", normal(key))
            };
            let whole = name.starts_with("general.gaps")
                || name.contains("color")
                || name.starts_with("general.col.");
            match value {
                Value::Map(members) if !whole && !members.is_empty() => self.set(&name, value),
                value => {
                    self.options.insert(name, value.clone());
                }
            }
        }
    }

    fn get(&self, name: &str) -> Value {
        let name = normal(name);
        self.options.get(&name).cloned().unwrap_or_else(|| {
            let default = DEFAULTS.iter().find(|(other, _)| *other == name);
            default.map_or(Value::Nil, |(_, value)| value.clone())
        })
    }

    /// The value of an option, whatever kind it is, or its default if it has the wrong one.
    fn option<T>(&self, name: &str, read: impl Fn(&Value) -> Option<T>) -> Option<T> {
        self.options.get(name).and_then(&read).or_else(|| {
            let default = DEFAULTS.iter().find(|(other, _)| *other == name);
            debug_assert!(default.is_some(), "{name} has no default");
            default.and_then(|(_, value)| read(value))
        })
    }

    pub(crate) fn num(&self, name: &str) -> f64 {
        self.option(name, Value::num).unwrap_or_default()
    }

    pub(crate) fn int(&self, name: &str) -> i32 {
        self.option(name, Value::int).unwrap_or_default()
    }

    pub(crate) fn bool(&self, name: &str) -> bool {
        self.option(name, Value::bool).unwrap_or_default()
    }

    pub(crate) fn text(&self, name: &str) -> String {
        self.option(name, Value::text).unwrap_or_default()
    }

    pub(crate) fn color(&self, name: &str) -> [f32; 4] {
        self.option(name, parse_color).unwrap_or_default()
    }

    pub(crate) fn gradient(&self, name: &str) -> Gradient {
        self.option(name, parse_gradient).unwrap_or_default()
    }

    /// How Hyprland's IPC shows an option.
    pub(crate) fn describe(&self, name: &str) -> Option<Value> {
        let value = self.get(name);
        let set = self.options.contains_key(&normal(name));
        let (kind, value) = match &value {
            Value::Nil => return None,
            value if name.contains("gaps_") => {
                let s = parse_sides(value).unwrap_or_default();
                let text = format!("{} {} {} {}", s.top, s.right, s.bottom, s.left);
                ("css", text.into())
            }
            Value::Str(text) if text.is_empty() && name.ends_with("layout") => {
                let own = if name.starts_with("general") {
                    "dwindle"
                } else {
                    "us"
                };
                ("str", own.into())
            }
            Value::Bool(on) => ("bool", (*on).into()),
            Value::Int(_) => ("int", value.clone()),
            Value::Num(_) => ("float", value.clone()),
            Value::Str(_) => ("str", value.clone()),
            other => ("custom", other.json().into()),
        };
        Some(map! { "option" => name, kind => value, "set" => set })
    }

    pub(crate) fn style(&self, bar: Option<i32>) -> Style {
        let sides = |name| self.option(name, parse_sides).unwrap_or_default();
        Style {
            border: self.int("general.border_size").clamp(0, 50),
            gaps_in: sides("general.gaps_in"),
            gaps_out: sides("general.gaps_out"),
            bar: bar.filter(|_| self.titlebars),
            scrolling: self.text("general.layout") == "scrolling",
            column: self.num("scrolling.column_width").clamp(0.1, 1.),
        }
    }

    pub(crate) fn window_effects(&self, of: &Subject) -> Value {
        effects(&self.window_rules, of)
    }

    pub(crate) fn layer_effects(&self, of: &Subject) -> Value {
        effects(&self.layer_rules, of)
    }

    /// The rule for a monitor: the one that names it, or the one for all.
    pub(crate) fn monitor(&self, name: &str, description: &str) -> MonitorRule {
        let find =
            |fits: &dyn Fn(&str) -> bool| self.monitors.iter().rev().find(|r| fits(&r.output));
        find(&|output| output == name)
            .or_else(|| {
                find(&|output| {
                    let desc = output.strip_prefix("desc:");
                    desc.is_some_and(|desc| description.starts_with(desc.trim()))
                })
            })
            .or_else(|| find(&str::is_empty))
            .cloned()
            .unwrap_or_default()
    }

    fn bind(&mut self, value: &Value) -> Result<(), String> {
        let keys = value.get("keys").text().unwrap_or_default();
        let (mods, key) = parse_keys(&keys)?;
        let action = match value.get("run") {
            Value::Int(id) => Action::Run(*id),
            _ => Action::read(value.get("action"))?,
        };
        let options = value.get("options");
        let on = |name| options.get(name).bool().unwrap_or(false);
        let described = [options.get("description"), options.get("desc")];
        self.binds.push(Bind {
            keys,
            mods,
            key,
            action,
            submap: self.submap.clone(),
            description: described.iter().find_map(|d| d.text()).unwrap_or_default(),
            release: on("release"),
            repeating: on("repeating") || on("repeat"),
            locked: on("locked"),
            mouse: on("mouse"),
            non_consuming: on("non_consuming"),
            transparent: on("transparent"),
            ignore_mods: on("ignore_mods"),
        });
        Ok(())
    }

    fn curve(&mut self, value: &Value) -> Result<(), String> {
        let name = value.get("name").text().unwrap_or_default();
        let points = value.get("curve").get("points").items();
        let point = |at: usize| -> Option<(f64, f64)> {
            let point = points.get(at)?.items();
            Some((point.first()?.num()?.clamp(0., 1.), point.get(1)?.num()?))
        };
        let (Some(a), Some(b)) = (point(0), point(1)) else {
            // Springs have no points; what uses one moves along the default curve.
            return Ok(());
        };
        self.motions.curves.insert(name, Curve { a, b });
        Ok(())
    }

    fn animation(&mut self, value: &Value) -> Result<(), String> {
        let leaf = value
            .get("leaf")
            .text()
            .ok_or("an animation needs a leaf")?;
        let motion = Motion {
            enabled: value.get("enabled").bool().unwrap_or(true),
            speed: value.get("speed").num().unwrap_or(8.),
            bezier: value.get("bezier").text().unwrap_or_default(),
            style: value.get("style").text().unwrap_or_default(),
        };
        self.motions.leaves.insert(leaf, motion);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::{Host, Lua};

    impl Host for Config {
        fn call(&mut self, name: &str, value: Value) -> Result<Value, String> {
            Config::call(self, name, &value).unwrap_or(Ok(Value::Nil))
        }
    }

    fn run(code: &str) -> Config {
        let mut config = Config::default();
        let lua = Lua::new().expect("Lua");
        lua.run(&mut config, code, "test").expect("no error");
        config
    }

    fn window<'a>(class: &'a str, title: &'a str) -> Subject<'a> {
        Subject {
            class,
            title,
            ..Subject::default()
        }
    }

    #[test]
    fn the_session_of_tessos_loads() {
        let config = run(concat!(
            include_str!("../../installer/files/hyprland.lua"),
            "\n",
        ));
        let bind = |keys| {
            let (mods, key) = parse_keys(keys).expect("keys");
            config.binds.iter().find(|b| b.mods == mods && b.key == key)
        };
        let close = Action::Dispatch("window.close".into(), Value::Nil);
        assert_eq!(bind("SUPER + q").map(|b| &b.action), Some(&close));
        assert!(matches!(
            bind("SUPER + M").map(|b| &b.action),
            Some(Action::Run(_))
        ));
        let alt = bind("Alt_L").expect("Alt_L");
        assert!(alt.release && alt.ignore_mods && alt.non_consuming);
        assert!(bind("SUPER + mouse:272").is_some_and(|b| b.mouse));
        assert_eq!(
            config.env.get("XCURSOR_SIZE").map(String::as_str),
            Some("24")
        );
        assert_eq!(config.motions.get("windowsMove").speed, 1.6);
        let picker = config.window_effects(&window("g1", "Choose files · Files"));
        assert_eq!(picker.get("float").bool(), Some(true));
        let bar = Subject {
            namespace: "tess-bar",
            ..Subject::default()
        };
        assert_eq!(config.layer_effects(&bar).get("blur").bool(), Some(true));
        assert_eq!(config.monitor("DP-1", ""), MonitorRule::default());
    }

    #[test]
    fn stacking_loads() {
        // The file it loads is that of the system the test runs on.
        let session = "pcall(dofile, \"/usr/share/tessos/session.lua\")";
        let stacking = include_str!("../../shell/files/stacking.lua");
        assert!(stacking.contains(session));
        let config = run(&stacking.replace(session, ""));
        assert!(config.bool("misc.focus_on_activate"));
        assert_eq!(config.binds.len(), 3);
    }

    #[test]
    fn options_have_two_spellings() {
        let config = run(
            r#"hl.config({ general = { gaps_in = { top = 1, right = 2, bottom = 3, left = 4 }, border_size = 3,
                 col = { active_border = "rgba(ff000080)" } }, input = { touchpad = { tap_to_click = false } } })
               hl.config({ ["decoration:rounding"] = 7 })"#,
        );
        assert_eq!(config.int("decoration.rounding"), 7);
        assert!(!config.bool("input.touchpad.tap_to_click"));
        let half = config.gradient("general.col.active_border").from;
        assert!((half[0] - 0.502).abs() < 0.001 && half[0] == half[3]);
        let gaps = config.describe("general:gaps_in").expect("gaps");
        assert_eq!(gaps.get("css"), &Value::from("1 2 3 4"));
        assert_eq!(config.style(Some(30)).border, 3);
        assert_eq!(config.style(Some(30)).bar, None);
        assert_eq!(config.int("general.extend_border_grab_area"), 15);
        assert!(config.describe("no:such").is_none());
    }

    #[test]
    fn named_rules_replace_each_other() {
        let rule = |on: bool| {
            format!(
                "hl.window_rule({{ name = 'float', match = {{ class = '.*' }}, float = true, enabled = {on} }})\n"
            )
        };
        let float = |config: &Config| config.window_effects(&window("a", "b")).get("float").bool();
        assert_eq!(float(&run(&rule(true))), Some(true));
        assert_eq!(float(&run(&(rule(true) + &rule(false)))), None);
    }

    #[test]
    fn rules_see_the_monitor_and_the_focus() {
        let config = run(
            r#"hl.window_rule({ match = { workspace = "m[DP-1]", focus = false }, border_color = "rgb(000000)" })"#,
        );
        let subject = |monitor, focus| Subject {
            monitor,
            focus,
            ..Subject::default()
        };
        assert!(
            !config
                .window_effects(&subject("DP-1", false))
                .get("border_color")
                .is_nil()
        );
        assert!(
            config
                .window_effects(&subject("DP-1", true))
                .get("border_color")
                .is_nil()
        );
        assert!(
            config
                .window_effects(&subject("DP-2", false))
                .get("border_color")
                .is_nil()
        );
    }

    #[test]
    fn unbinding_and_monitors() {
        let config = run(
            r#"hl.bind("SUPER + Q", hl.dsp.exit()) hl.bind("SUPER+SHIFT+Q", hl.dsp.exit()) hl.unbind("SUPER + Q")
               hl.monitor({ output = "", scale = "auto" })
               hl.monitor({ output = "DP-1", mode = "2560x1440@143.99", position = "0x0", scale = 1.25, transform = 1 })"#,
        );
        assert_eq!(config.binds.len(), 1);
        let monitor = config.monitor("DP-1", "");
        assert_eq!(monitor.mode, Mode::Size(2560, 1440, 143.99));
        assert_eq!(
            (monitor.scale, monitor.position),
            (Some(1.25), Some((0, 0)))
        );
        assert_eq!(config.monitor("DP-2", "").scale, None);
        assert!(parse_keys("SUPER + NoSuchKey").is_err());
    }
}
