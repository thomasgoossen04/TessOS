//! What the Lua config asked for: options, binds, rules, monitors, animations.

use std::collections::BTreeMap;

use smithay::input::keyboard::{Keysym, ModifiersState, xkb};

use crate::anim::{Curve, Easing, Motion, Motions, Spring};
use crate::desk::{Desk, Sides, Style, Ws, WsRule};
use crate::options;
use crate::pattern::Pattern;
use crate::tiling::{Layout, Options, Side};
use crate::timing::Timing;
use crate::value::{Value, map};

/// The names an option goes by: `general:border_size` and `tap-to-click` are other spellings.
/// The options that are two numbers.
const PAIRS: &[&str] = &[
    "decoration:shadow:offset",
    "input:tablet:region_position",
    "input:tablet:region_size",
    "input:tablet:active_area_size",
    "input:tablet:active_area_position",
    "layout:single_window_aspect_ratio",
];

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

    /// With the one a key stands for.
    pub(crate) fn with_key(self, key: Keysym) -> Mods {
        let own = match key {
            Keysym::Shift_L | Keysym::Shift_R => Mods::SHIFT,
            Keysym::Control_L | Keysym::Control_R => Mods::CTRL,
            Keysym::Alt_L | Keysym::Alt_R => Mods::ALT,
            Keysym::Super_L | Keysym::Super_R => Mods::SUPER,
            _ => Mods(0),
        };
        Mods(self.0 | own.0)
    }

    /// The bits Hyprland's IPC gives them.
    pub(crate) fn mask(self) -> i32 {
        let bit = |mods: Mods, bit: i32| if self.0 & mods.0 != 0 { bit } else { 0 };
        bit(Mods::SHIFT, 1) | bit(Mods::CTRL, 4) | bit(Mods::ALT, 8) | bit(Mods::SUPER, 64)
    }

    /// The keys that have to be down for these.
    pub(crate) fn state(self) -> ModifiersState {
        let held = self.keys();
        let has = |key| held.contains(&key);
        ModifiersState {
            ctrl: has(Keysym::Control_L),
            alt: has(Keysym::Alt_L),
            shift: has(Keysym::Shift_L),
            logo: has(Keysym::Super_L),
            ..ModifiersState::default()
        }
    }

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
    WheelLeft,
    WheelRight,
    /// A lid or another switch by its name, and the state it has to go to, or any.
    Switch(SwitchKind, Option<bool>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchKind {
    Lid,
    Tablet,
}

/// Reads `SUPER + SHIFT + Return`, or a list with commas or spaces.
pub(crate) fn parse_keys(text: &str) -> Result<(Mods, Key), String> {
    if let Some(at) = text.find("switch:") {
        // Its name may have spaces.
        return Ok((parse_mods(&text[..at]), parse_key(text[at..].trim())?));
    }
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
        "mouse_left" => return Ok(Key::WheelLeft),
        "mouse_right" => return Ok(Key::WheelRight),
        _ => {}
    }
    if let Some(switch) = name.strip_prefix("switch:") {
        let (state, name) = match switch.split_once(':') {
            Some(("on", name)) => (Some(true), name),
            Some(("off", name)) => (Some(false), name),
            _ => (None, switch),
        };
        let is_lid = name.to_ascii_lowercase().contains("lid");
        let kind = if is_lid {
            SwitchKind::Lid
        } else {
            SwitchKind::Tablet
        };
        return Ok(Key::Switch(kind, state));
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
        let mut argument = value.get("argument").clone();
        let second = value.get("second");
        if name == "exec_cmd" && !second.is_nil() {
            argument = map! { "command" => argument, "rules" => second.clone() };
        }
        Ok(Action::Dispatch(name.into(), argument))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bind {
    /// What the config's Lua calls it.
    pub(crate) id: i64,
    pub(crate) enabled: bool,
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
    /// Whether a program that asks for all shortcuts doesn't get this one.
    pub(crate) dont_inhibit: bool,
    pub(crate) long_press: bool,
    /// A press and release in one place, or one with a movement between.
    pub(crate) click: bool,
    pub(crate) drag: bool,
    pub(crate) in_all_submaps: bool,
    /// The devices it is for, or not for when `false`.
    pub(crate) devices: Option<(bool, Vec<String>)>,
}

impl Bind {
    /// The shortcut of a program that it presses.
    pub(crate) fn global(&self) -> Option<String> {
        match &self.action {
            Action::Dispatch(name, argument) if name == "global" => argument.text(),
            _ => None,
        }
    }
}

/// A movement of fingers on a touchpad and what it does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gesture {
    pub(crate) fingers: u32,
    /// `left`, `horizontal`, `swipe`, `pinchin` and so on.
    pub(crate) direction: String,
    pub(crate) mods: Mods,
    /// `workspace`, `move`, `resize`, `close`, `fullscreen`, `float`, `special`, `unset`, or a
    /// function of the config.
    pub(crate) action: Result<i64, String>,
    pub(crate) scale: f64,
    pub(crate) argument: String,
}

/// A window rule or a layer rule.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rule {
    /// What the config's Lua calls it: its name or a number.
    id: String,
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
#[derive(Clone, Copy, Default)]
pub(crate) struct Subject<'a> {
    pub(crate) class: &'a str,
    pub(crate) title: &'a str,
    pub(crate) initial_class: &'a str,
    pub(crate) initial_title: &'a str,
    pub(crate) namespace: &'a str,
    pub(crate) workspace: Option<(&'a Desk, &'a Ws)>,
    pub(crate) tags: &'a [String],
    pub(crate) xdg_tag: &'a str,
    pub(crate) content: &'a str,
    pub(crate) group: bool,
    pub(crate) modal: bool,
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
            .filter(|(key, _)| !["name", "match", "enabled", "_id"].contains(&key.as_str()))
            .cloned()
            .collect();
        Ok(Rule {
            id: value.get("_id").text().unwrap_or_default(),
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
                    "tag" => of.tags.iter().any(|tag| pattern.matches(tag)),
                    "xdg_tag" => pattern.matches(of.xdg_tag),
                    "content" => pattern.matches(of.content),
                    _ => false,
                },
                Match::Is(on) => match key.as_str() {
                    "focus" => of.focus == *on,
                    "float" | "floating" => of.floating == *on,
                    "fullscreen" => of.fullscreen == *on,
                    "pin" | "pinned" => of.pinned == *on,
                    "xwayland" => of.xwayland == *on,
                    "group" => of.group == *on,
                    "modal" => of.modal == *on,
                    _ => false,
                },
                Match::Workspace(selector) => of
                    .workspace
                    .is_some_and(|(desk, ws)| desk.fits(selector, ws)),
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

fn enable_rule(rules: &mut [Rule], value: &Value) -> Result<(), String> {
    let id = value.get("id").text().unwrap_or_default();
    for rule in rules.iter_mut().filter(|rule| rule.id == id) {
        rule.enabled = value.get("on").bool() == Some(true);
    }
    Ok(())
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
    /// Exactly these timings.
    Line(Timing),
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
    /// 0 for never, 1 for always, 2 for fullscreen windows.
    pub(crate) vrr: Option<i32>,
    pub(crate) mirror: String,
    pub(crate) reserved: Sides,
    pub(crate) ten_bit: bool,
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
            text if text.starts_with("modeline ") => {
                let timing = Timing::read(&text["modeline ".len()..]);
                Mode::Line(timing.ok_or_else(|| format!("`{text}` is no modeline"))?)
            }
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
            vrr: value.get("vrr").int(),
            mirror: value.get("mirror").text().unwrap_or_default(),
            reserved: parse_sides(value.get("reserved"))
                .or_else(|| parse_sides(value.get("reserved_area")))
                .unwrap_or_default(),
            ten_bit: value.get("bitdepth").int() == Some(10),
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
            } else if text.len() == 8 && text.bytes().all(|c| c.is_ascii_hexdigit()) {
                u32::from_str_radix(text, 16).ok()?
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
    pub(crate) workspaces: Vec<WsRule>,
    pub(crate) gestures: Vec<Gesture>,
    /// What `hl.device` said, by the name of the device.
    pub(crate) devices: BTreeMap<String, Value>,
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
            "unbind" if !value.get("id").is_nil() => {
                let id = value.get("id").int().map(i64::from);
                self.binds.retain(|bind| Some(bind.id) != id);
                Ok(())
            }
            "enable_bind" => {
                let id = value.get("id").int().map(i64::from);
                for bind in self.binds.iter_mut().filter(|bind| Some(bind.id) == id) {
                    bind.enabled = value.get("on").bool() == Some(true);
                }
                Ok(())
            }
            "enable_window_rule" => enable_rule(&mut self.window_rules, value),
            "enable_layer_rule" => enable_rule(&mut self.layer_rules, value),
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
            "workspace_rule" => self.workspace_rule(value),
            "gesture" => self.gesture(value),
            "device" => {
                let name = value.get("name").text().unwrap_or_default();
                self.devices.insert(name, value.clone());
                Ok(())
            }
            "submap" => {
                // What is bound from here on belongs to it.
                self.submap = value.text().unwrap_or_default();
                Ok(())
            }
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

    pub(crate) fn get(&self, name: &str) -> Value {
        let name = normal(name);
        self.options
            .get(&name)
            .cloned()
            .unwrap_or_else(|| options::default(&name).unwrap_or_default())
    }

    /// Whether the config says something about an option.
    pub(crate) fn is_set(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    /// The value of an option, whatever kind it is, or its default if it has the wrong one.
    fn option<T>(&self, name: &str, read: impl Fn(&Value) -> Option<T>) -> Option<T> {
        self.options.get(name).and_then(&read).or_else(|| {
            let default = options::default(name);
            debug_assert!(default.is_some(), "{name} has no default");
            default.and_then(|value| read(&value))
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

    /// An option as the device with this name has it.
    pub(crate) fn of_device(&self, device: &str, name: &str) -> Value {
        let own = self.devices.get(device).map(|own| {
            let short = name.rsplit('.').next().unwrap_or(name);
            own.get(short).clone()
        });
        own.filter(|own| !own.is_nil())
            .unwrap_or_else(|| self.get(name))
    }

    /// An option as `hyprctl descriptions` shows it.
    pub(crate) fn about(&self, about: &options::About) -> Value {
        // Hyprland shows two numbers as a list and no text as `[[EMPTY]]`.
        let shown = |value: Value| match value {
            Value::Str(text) if text.is_empty() => "[[EMPTY]]".into(),
            Value::Str(text) if PAIRS.contains(&about.name) => {
                let number = |part: &str| part.parse().map(Value::Num).ok();
                Value::List(text.split_whitespace().filter_map(number).collect())
            }
            value => value,
        };
        let name = normal(about.name);
        let mut members = vec![
            ("name".to_string(), about.name.into()),
            ("description".to_string(), about.text.into()),
            (
                "default".to_string(),
                shown(options::default(&name).unwrap_or_default()),
            ),
            ("current".to_string(), shown(self.get(&name))),
        ];
        let [least, most] = about.range.clone();
        let more = [("min", least), ("max", most), ("map", about.names.clone())];
        for (key, value) in more {
            if let Some(value) = value {
                members.push((key.to_string(), value));
            }
        }
        Value::Map(members)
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
            Value::Str(text) if text.is_empty() && name.ends_with("kb_layout") => {
                ("str", "us".into())
            }
            value if is_gradient(name) => {
                let gradient = parse_gradient(value).unwrap_or_default();
                let text = format!(
                    "{} {} {}deg",
                    hex(gradient.from),
                    hex(gradient.to),
                    gradient.angle
                );
                let single = gradient.from == gradient.to;
                let text = if single {
                    format!("{} {}deg", hex(gradient.from), gradient.angle)
                } else {
                    text
                };
                ("gradient", text.into())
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
        let scrolling = |name| self.get(&format!("scrolling.{name}"));
        let widths = self.text("scrolling.explicit_column_widths");
        let widths = widths.split(',').filter_map(|w| w.trim().parse().ok());
        Style {
            tabs: self.tabs_height(),
            gaps_float: sides("general.float_gaps"),
            layout: Layout::parse(&self.text("general.layout")),
            how: Options {
                preserve_split: self.bool("dwindle.preserve_split"),
                force_split: self.int("dwindle.force_split"),
                split_ratio: (self.num("dwindle.default_split_ratio") / 2.).clamp(0.05, 0.95),
                split_width: self.num("dwindle.split_width_multiplier").max(0.1),
                master: self.num("master.mfact").clamp(0.05, 0.95),
                new_master: match self.text("master.new_status").as_str() {
                    "master" => Some(true),
                    "inherit" => None,
                    _ => Some(false),
                },
                new_on_top: self.bool("master.new_on_top"),
                side: Side::parse(&self.text("master.orientation")).unwrap_or_default(),
                center_from: self.int("master.slave_count_for_center_master").max(0) as usize,
                column: self.num("scrolling.column_width").clamp(0.1, 1.),
                widths: widths.collect(),
                fill_alone: scrolling("fullscreen_on_one_column").bool() != Some(false),
                center_focus: scrolling("focus_fit_method").int() == Some(0),
                wrap_swap: scrolling("wrap_swapcol").bool() != Some(false),
                wrap_focus: scrolling("wrap_focus").bool() != Some(false),
                down: matches!(scrolling("direction").str(), Some("down" | "up")),
            },
            border: self.int("general.border_size").clamp(0, 50),
            gaps_in: sides("general.gaps_in"),
            gaps_out: sides("general.gaps_out"),
            bar: bar.filter(|_| self.titlebars),
        }
    }

    /// The tabs of a group with the gap below them, or 0 without.
    fn tabs_height(&self) -> i32 {
        let of = |name: &str| self.int(&format!("group.groupbar.{name}")).max(0);
        if !self.bool("group.groupbar.enabled") {
            return 0;
        }
        let text =
            if self.bool("group.groupbar.render_titles") || self.bool("group.groupbar.gradients") {
                of("height") + of("indicator_gap")
            } else {
                0
            };
        text + of("indicator_height") + of("gaps_out") * 2
    }

    pub(crate) fn window_effects(&self, of: &Subject) -> Value {
        effects(&self.window_rules, of)
    }

    /// And every change of tags among them, in order.
    pub(crate) fn window_effects_and_tags(&self, of: &Subject) -> (Value, Vec<String>) {
        let tags = self.window_rules.iter().filter(|rule| rule.fits(of));
        let tags = tags.filter_map(|rule| rule.effects.get("tag").text());
        (self.window_effects(of), tags.collect())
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
            id: value.get("id").int().unwrap_or(0).into(),
            enabled: on("enabled") || options.get("enabled").is_nil(),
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
            dont_inhibit: on("dont_inhibit"),
            long_press: on("long_press"),
            click: on("click"),
            drag: on("drag"),
            in_all_submaps: on("submap_universal"),
            devices: match options.get("device") {
                Value::Map(_) => {
                    let of = options.get("device");
                    let names = of.get("list").items().iter().filter_map(Value::text);
                    Some((of.get("inclusive").bool().unwrap_or(true), names.collect()))
                }
                _ => None,
            },
        });
        Ok(())
    }

    fn curve(&mut self, value: &Value) -> Result<(), String> {
        let name = value.get("name").text().unwrap_or_default();
        let curve = value.get("curve");
        let points = curve.get("points").items();
        let point = |at: usize| -> Option<(f64, f64)> {
            let point = points.get(at)?.items();
            Some((point.first()?.num()?.clamp(0., 1.), point.get(1)?.num()?))
        };
        let easing = if let (Some(a), Some(b)) = (point(0), point(1)) {
            Easing::Curve(Curve { a, b })
        } else if curve.get("type").str() == Some("spring") {
            let of = |name: &str, other: f64| curve.get(name).num().unwrap_or(other);
            Easing::Spring(Spring {
                mass: of("mass", 1.).max(0.01),
                stiffness: of("stiffness", 100.).max(0.01),
                damping: of("dampening", of("damping", 10.)).max(0.01),
            })
        } else {
            return Err(format!("the curve `{name}` needs two points"));
        };
        self.motions.curves.insert(name, easing);
        Ok(())
    }

    fn animation(&mut self, value: &Value) -> Result<(), String> {
        let leaf = value
            .get("leaf")
            .text()
            .ok_or("an animation needs a leaf")?;
        let named = value.get("bezier").text().or(value.get("spring").text());
        let motion = Motion {
            enabled: value.get("enabled").bool().unwrap_or(true),
            speed: value.get("speed").num().unwrap_or(8.),
            bezier: named.unwrap_or_default(),
            style: value.get("style").text().unwrap_or_default(),
        };
        self.motions.leaves.insert(leaf, motion);
        Ok(())
    }

    fn workspace_rule(&mut self, value: &Value) -> Result<(), String> {
        let selector = value
            .get("workspace")
            .text()
            .ok_or("a rule needs a workspace")?;
        let on = |name: &str| value.get(name).bool();
        let sides = |name: &str| parse_sides(value.get(name));
        let old = self.workspaces.iter().position(|r| r.selector == selector);
        if on("enabled") == Some(false) {
            if let Some(old) = old {
                self.workspaces.remove(old);
            }
            return Ok(());
        }
        let no_border = on("no_border").unwrap_or(false);
        let rule = WsRule {
            monitor: value.get("monitor").text(),
            default: on("default").unwrap_or(false),
            persistent: on("persistent").unwrap_or(false),
            gaps_in: sides("gaps_in"),
            gaps_out: sides("gaps_out"),
            border: if no_border {
                Some(0)
            } else {
                value.get("border_size").int()
            },
            rounding: on("no_rounding").map(|no| !no),
            shadow: on("no_shadow").map(|no| !no),
            layout: value.get("layout").str().map(Layout::parse),
            on_created_empty: value.get("on_created_empty").text(),
            name: value.get("default_name").text(),
            selector,
        };
        match old {
            Some(old) => self.workspaces[old] = rule,
            None => self.workspaces.push(rule),
        }
        Ok(())
    }

    fn gesture(&mut self, value: &Value) -> Result<(), String> {
        let fingers = value.get("fingers").int().filter(|n| (2..=9).contains(n));
        let action = match value.get("run") {
            Value::Int(id) => Ok(*id),
            _ => Err(value
                .get("action")
                .text()
                .ok_or("a gesture needs an action")?),
        };
        let named = ["workspace_name", "mode", "zoom_level"];
        let gesture = Gesture {
            fingers: fingers.ok_or("a gesture needs 2 to 9 fingers")? as u32,
            direction: value.get("direction").text().unwrap_or_default(),
            mods: parse_mods(&value.get("mods").text().unwrap_or_default()),
            action,
            scale: value.get("scale").num().unwrap_or(1.),
            argument: named
                .iter()
                .find_map(|n| value.get(n).text())
                .unwrap_or_default(),
        };
        let same = |g: &Gesture| {
            (g.fingers, &g.direction, g.mods) == (gesture.fingers, &gesture.direction, gesture.mods)
        };
        self.gestures.retain(|other| !same(other));
        if gesture.action != Err("unset".into()) {
            self.gestures.push(gesture);
        }
        Ok(())
    }
}

fn is_gradient(name: &str) -> bool {
    let name = normal(name);
    name.contains(".col.") || name.contains("glow.color") || name.contains("shadow.color")
}

/// `aarrggbb`, as Hyprland's IPC writes colors.
fn hex(color: [f32; 4]) -> String {
    let [r, g, b, a] = color;
    let byte = |c: f32| (c * 255.).round().clamp(0., 255.) as u8;
    let own = |c: f32| if a > 0. { byte(c / a) } else { 0 };
    format!("{:02x}{:02x}{:02x}{:02x}", byte(a), own(r), own(g), own(b))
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
        let mut desk = Desk::default();
        desk.set_monitor("DP-1", crate::desk::Rect::new(0, 0, 100, 100));
        desk.set_monitor("DP-2", crate::desk::Rect::new(100, 0, 100, 100));
        let of = |name| desk.monitor(name).map(|m| (&desk, &m.active));
        let subject = |monitor, focus| Subject {
            workspace: of(monitor),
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
    fn springs_workspaces_and_gestures() {
        let config = run(
            r#"hl.curve("bouncy", { type = "spring", mass = 1, stiffness = 200, dampening = 12 })
               hl.animation({ leaf = "windows", speed = 3, spring = "bouncy" })
               hl.workspace_rule({ workspace = "3", monitor = "DP-1", default = true, gaps_out = 0, layout = "master" })
               hl.gesture({ fingers = 3, direction = "horizontal", action = "workspace" })
               hl.gesture({ fingers = 4, direction = "up", action = function() end })
               hl.device({ name = "mouse", sensitivity = -0.5 })
               hl.define_submap("resize", function() hl.bind("h", hl.dsp.submap("reset")) end)"#,
        );
        assert!(matches!(
            config.motions.curves.get("bouncy"),
            Some(Easing::Spring(_))
        ));
        let rule = &config.workspaces[0];
        assert!(rule.default && rule.gaps_out == Some(Sides::all(0)));
        assert_eq!(rule.layout, Some(Layout::Master));
        assert_eq!(config.gestures.len(), 2);
        assert!(config.gestures[1].action.is_ok());
        assert_eq!(
            config.of_device("mouse", "input.sensitivity"),
            Value::Num(-0.5)
        );
        assert_eq!(
            config.of_device("other", "input.sensitivity").num(),
            Some(0.)
        );
        assert_eq!(
            (config.binds[0].submap.as_str(), config.submap.as_str()),
            ("resize", "")
        );
        let border = config
            .describe("general:col.active_border")
            .expect("a color");
        assert_eq!(border.get("gradient").str(), Some("ffffffff 0deg"));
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
