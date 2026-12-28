//! The Fans page: the speed of each fan, and what decides it. The service `tess-fans` drives the
//! fans; the page reads the hardware itself, and works out what the curves ask for with the same
//! code (`tess_settings::fans`).

use crate::words::in_language;
use g1::uic::tr;
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, ElementId, TextField, Visual, column, div, label, row};
use g1::uic::{
    Size, Tone, UiIcon, Variant, btn, callout, current_theme, muted, number_stepper, segmented,
    select_scrolling, settings_row, settings_section, slider, text_field, ui_icon_button,
};
use tess_settings::fans::config::{HOTTEST, LARGEST_MARGIN, LIMITS, SLOWEST_CHANGE};
use tess_settings::fans::{
    self, Combine, Condition, Config, Curve, Fan, FanReading, Kind, Mode, Point, Readings, Request,
    Sensor, engine, hardware,
};

use crate::admin::{Admin, Outcome};
use crate::appearance::pick;
use crate::fan_chart::{self, MOST_POINTS};
use crate::view::{CONTENT_MIN, MENU_ROWS, switch};
use crate::work::{Job, Work};

const HELPER: &str = "/usr/bin/tess-fans";
const EVERY: Duration = Duration::from_secs(1);
const MODES: [(Mode, &str); 4] = [
    (Mode::Automatic, "Automatic"),
    (Mode::Fixed, "Fixed"),
    (Mode::Curves, "Curves"),
    (Mode::Same, "Same as"),
];
const COMBINES: [(Combine, &str, &str); 3] = [
    (
        Combine::Highest,
        "Highest",
        "The fan runs as fast as the curve that asks for the most: any of them can turn it up.",
    ),
    (
        Combine::Lowest,
        "Lowest",
        "The fan runs as fast as the curve that asks for the least: it turns up only when all of \
         them ask for it.",
    ),
    (
        Combine::Average,
        "Average",
        "The fan runs at the average of what the curves ask for.",
    ),
];

/// A curve to start from: its name, whether it goes in steps, and its points.
type Shape = (&'static str, bool, &'static [(u32, u32)]);
const SHAPES: [Shape; 4] = [
    ("Quiet", false, &[(50, 20), (70, 35), (80, 60), (90, 100)]),
    (
        "Balanced",
        false,
        &[(40, 25), (60, 40), (75, 70), (85, 100)],
    ),
    ("Cool", false, &[(30, 35), (50, 55), (65, 80), (75, 100)]),
    (
        "Off until hot",
        true,
        &[(20, 0), (60, 45), (70, 70), (80, 100)],
    ),
];
const MOST_CURVES: usize = 8;
const MOST_CONDITIONS: usize = 4;

fn points(all: &[(u32, u32)]) -> Vec<Point> {
    all.iter()
        .map(|(at, speed)| Point {
            at: *at,
            speed: *speed,
        })
        .collect()
}

/// What the page reads each second.
struct Seen {
    readings: Readings,
    running: bool,
    hot: bool,
    trouble: HashMap<String, String>,
}

fn see() -> Seen {
    let trouble = std::fs::read_to_string(fans::TROUBLE).unwrap_or_default();
    Seen {
        readings: hardware::read(Path::new(hardware::HWMON), hardware::Which::All),
        running: Path::new(fans::SOCKET).exists(),
        hot: Path::new(fans::HOT).exists(),
        trouble: trouble
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(fan, text)| (fan.to_owned(), text.to_owned()))
            .collect(),
    }
}

fn load() -> Result<Config, String> {
    match std::fs::read_to_string(fans::FILE) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(tr!("Can't read {file}: {e}.", file = fans::FILE, e = e)),
        Ok(text) => Config::parse(&text)
            .map_err(|e| tr!("Can't read {file}: {e}", file = fans::FILE, e = e)),
    }
}

fn sample() -> (Seen, Config) {
    let sensor = |id: &str, name: &str, kind, main, value| Sensor {
        id: id.into(),
        name: name.into(),
        kind,
        main,
        value,
    };
    let fan = |id: &str, name: &str, rpm, percent, slowest| FanReading {
        name: name.into(),
        rpm: Some(rpm),
        percent: Some(percent),
        slowest,
        ..FanReading::sample(id)
    };
    let readings = Readings {
        sensors: vec![
            sensor("cpu", &tr!("Processor"), Kind::Cpu, true, 58.0),
            sensor(
                "gpu/temp1",
                &tr!("GeForce RTX 5070 Ti"),
                Kind::Gpu,
                true,
                66.0,
            ),
            sensor(
                "drive",
                &tr!("Samsung SSD 980 1TB"),
                Kind::Drive,
                false,
                41.0,
            ),
            sensor("board", &tr!("Chipset"), Kind::Board, false, 52.0),
        ],
        fans: vec![
            fan("board/fan1", &tr!("Fan 1"), 1120, 48, 0),
            fan("board/fan2", &tr!("Fan 2"), 780, 45, 0),
            fan("board/fan3", &tr!("Fan 3"), 0, 0, 0),
            fan("gpu/fan0", &tr!("Graphics card"), 1340, 38, 30),
        ],
    };
    let mut config = Config::default();
    *config.fan_mut("board/fan2") = Fan {
        name: tr!("Front"),
        mode: Mode::Curves,
        curves: vec![
            Curve {
                sensor: "gpu/temp1".into(),
                points: points(SHAPES[3].2),
                steps: true,
                conditions: Vec::new(),
            },
            Curve {
                sensor: "cpu".into(),
                points: points(&[(79, 0), (80, 50), (90, 100)]),
                steps: false,
                conditions: Vec::new(),
            },
        ],
        ..Fan::new("board/fan2")
    };
    *config.fan_mut("board/fan3") = Fan {
        mode: Mode::Same,
        same_as: "board/fan2".into(),
        ..Fan::new("board/fan3")
    };
    let seen = Seen {
        readings,
        running: true,
        hot: false,
        trouble: HashMap::new(),
    };
    (seen, config)
}

/// The fans and temperatures by id.
struct Known<'a> {
    readings: &'a Readings,
    config: &'a Config,
}

impl Known<'_> {
    fn temperature(&self, id: &str) -> Option<f32> {
        let sensors = &self.readings.sensors;
        sensors.iter().find(|s| s.id == id).map(|s| s.value)
    }

    fn sensor(&self, id: &str) -> String {
        let sensors = &self.readings.sensors;
        let found = sensors.iter().find(|s| s.id == id);
        found.map_or_else(|| tr!("{id} (missing)", id = id), |s| s.name.clone())
    }

    fn fan(&self, id: &str) -> String {
        if let Some(fan) = self.config.fan(id)
            && !fan.name.is_empty()
        {
            return fan.name.clone();
        }
        let found = self.readings.fans.iter().find(|fan| fan.id == id);
        found.map_or_else(|| id.to_owned(), |fan| fan.name.clone())
    }

    /// The speed `fan` is on its way to, where the hardware doesn't decide it.
    fn wanted(&self, fan: &Fan) -> Option<f32> {
        engine::wanted(self.config.rule(fan), |id| self.temperature(id))
            .ok()
            .flatten()
    }

    /// What decides the speed of a fan, in a few words.
    fn why(&self, id: &str) -> String {
        let Some(fan) = self.config.fan(id) else {
            return tr!("Automatic");
        };
        match fan.mode {
            Mode::Automatic => tr!("Automatic"),
            Mode::Fixed => tr!("Fixed at {fixed}%", fixed = fan.fixed),
            Mode::Same => tr!("Same as {same_as}", same_as = self.fan(&fan.same_as)),
            Mode::Curves => {
                let asked = |curve: &Curve| {
                    engine::asked(curve, |id| self.temperature(id))
                        .ok()
                        .flatten()
                };
                let asking = fan.curves.iter().filter_map(|c| Some((c, asked(c)?)));
                let decides = match fan.combine {
                    Combine::Average if fan.curves.len() > 1 => {
                        return tr!("Average of {n} curves", n = fan.curves.len());
                    }
                    Combine::Highest | Combine::Average => {
                        asking.max_by(|a, b| a.1.total_cmp(&b.1))
                    }
                    Combine::Lowest => asking.min_by(|a, b| a.1.total_cmp(&b.1)),
                };
                match decides {
                    Some((curve, _)) => tr!("By {sensor}", sensor = self.sensor(&curve.sensor)),
                    None => tr!("No curve counts now"),
                }
            }
        }
    }

    /// The curve a fan starts with: a graphics card's follows that card.
    fn first_curve(&self, fan: &str) -> Option<Curve> {
        let sensors = &self.readings.sensors;
        let chip = hardware::chip_of(fan);
        let own = sensors
            .iter()
            .find(|s| s.main && s.kind == Kind::Gpu && hardware::chip_of(&s.id) == chip);
        let sensor = own
            .or_else(|| sensors.iter().find(|s| s.main))
            .or_else(|| sensors.first())?;
        Some(new_curve(&sensor.id))
    }
}

fn new_curve(sensor: &str) -> Curve {
    let (_, steps, all) = SHAPES[1];
    Curve {
        sensor: sensor.into(),
        points: points(all),
        steps,
        conditions: Vec::new(),
    }
}

/// The open dropdowns by id.
#[derive(Default)]
struct Menus(HashMap<String, bool>);

impl Menus {
    fn select(&mut self, id: &str, names: &[String], index: &mut usize) -> Element {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let open = self.0.entry(id.to_owned()).or_default();
        select_scrolling(id, &names, index, open, MENU_ROWS)
    }

    /// A choice of one of the temperatures, with what each is now.
    fn sensor(&mut self, id: &str, known: &Known, sensor: &mut String) -> Element {
        let sensors = &known.readings.sensors;
        let mut ids: Vec<&str> = sensors.iter().map(|s| s.id.as_str()).collect();
        let mut names: Vec<String> = sensors
            .iter()
            .map(|s| format!("{}, {:.0} °C", s.name, s.value))
            .collect();
        let missing = sensor.clone();
        if !ids.contains(&missing.as_str()) {
            ids.push(&missing);
            names.push(known.sensor(&missing));
        }
        let mut index = ids.iter().position(|id| *id == sensor).unwrap_or(0);
        let menu = self.select(id, &names, &mut index);
        if menu.changed() {
            *sensor = ids[index].to_owned();
        }
        menu
    }
}

/// A slider for a whole number, with the number before it.
fn amount(id: &str, value: &mut u32, (low, high): (u32, u32), text: String) -> Element {
    let mut at = *value as f32;
    let control = slider(id, &mut at, low as f32, high as f32).width(140.0);
    if at.round() as u32 != *value {
        *value = (at.round() as u32).clamp(low, high);
    }
    row()
        .gap(10.0)
        .align_center()
        .child(label(text).text_size(12.5))
        .child(control)
}

fn seconds(seconds: u32) -> String {
    match seconds {
        0 => tr!("At once"),
        1 => tr!("1 second"),
        s => tr!("{s} seconds", s = s),
    }
}

/// A row for controls that need the whole width.
fn wide(title: &str, hint: &str, control: Element) -> Element {
    let theme = current_theme();
    let mut head = column()
        .gap(2.0)
        .child(label(title).text_size(13.0).medium());
    if !hint.is_empty() {
        head = head.child(label(hint).text_size(12.0).text_color(theme.palette.muted));
    }
    column()
        .padding_xy(theme.dense(16.0), theme.dense(12.0))
        .gap(10.0)
        .child(head)
        .child(control)
}

fn trash(id: &str) -> Element {
    ui_icon_button(id, UiIcon::Trash, Variant::Ghost, Size::Sm).id(ElementId::new(id))
}

fn dot(index: usize) -> Element {
    div()
        .size(10.0, 10.0)
        .rounded(5.0)
        .shrink(0.0)
        .background(fan_chart::color(index))
}

pub(crate) struct FansPage {
    seen: Option<Seen>,
    read_at: Option<Instant>,
    reading: Option<Receiver<Seen>>,
    /// What the owner chose, once it is read.
    config: Option<Result<Config, String>>,
    loading: Option<Receiver<Result<Config, String>>>,
    /// Whether the service doesn't have `config` yet.
    unsent: bool,
    sending: Option<Receiver<Result<(), String>>>,
    applying: Option<Receiver<Outcome>>,
    outcome: Option<Outcome>,
    error: String,
    /// The fan shown, its curve and that curve's point.
    fan: String,
    curve: usize,
    point: usize,
    name: TextField,
    menus: Menus,
}

impl FansPage {
    pub(crate) fn new() -> FansPage {
        FansPage {
            seen: None,
            read_at: None,
            reading: None,
            config: None,
            loading: None,
            unsent: false,
            sending: None,
            applying: None,
            outcome: None,
            error: String::new(),
            fan: String::new(),
            curve: 0,
            point: 0,
            name: TextField::default(),
            menus: Menus::default(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            if self.seen.is_none() {
                let (seen, config) = sample();
                self.seen = Some(seen);
                self.config = Some(Ok(config));
            }
            return;
        }
        self.read(work);
        if self.loading.is_none() && !self.unsent && self.sending.is_none() {
            self.loading = Some(work.spawn(load));
        }
    }

    fn read(&mut self, work: &Work) {
        self.read_at = Some(Instant::now());
        if self.reading.is_none() && !work.simulated() {
            self.reading = Some(work.spawn(see));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(seen) = self.reading.poll() {
            self.seen = Some(seen);
        }
        if let Some(config) = self.loading.poll()
            && !self.unsent
        {
            self.config = Some(config);
        }
        if let Some(done) = self.sending.poll() {
            self.error = done.err().unwrap_or_default();
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            Some(Ok(outcome)) => {
                self.applying = None;
                self.outcome = Some(outcome);
                self.refresh(work);
            }
            // The dialog was cancelled.
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn config(&self) -> &Config {
        self.config
            .as_ref()
            .and_then(|config| config.as_ref().ok())
            .expect("the choices")
    }

    /// Hands the choices to the service, once the mouse lets go of what changes them.
    fn send(&mut self, cx: &Cx, work: &Work) {
        if !self.unsent || self.sending.is_some() || cx.mouse_down() {
            return;
        }
        let Some(Ok(config)) = &self.config else {
            return;
        };
        self.unsent = false;
        if !work.simulated() {
            let text = config.text();
            self.sending = Some(work.spawn(move || fans::ask(&Request::Set(text))));
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.read(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Fans"), &self.error, Tone::Danger));
        }
        match &self.outcome {
            Some(Ok(done)) => page = page.child(callout(&tr!("Fans"), done, Tone::Success)),
            Some(Err(e)) => page = page.child(callout(&tr!("Fans"), e, Tone::Warning)),
            None => {}
        }
        if self.applying.is_some() && !admin.asking() {
            page = page.child(muted(&tr!("One moment…")));
        }
        let Some(seen) = self.seen.take() else {
            return page.child(muted(&tr!("Looking for fans…")));
        };
        page = self.body(cx, work, admin, &seen, page);
        self.seen = Some(seen);
        self.send(cx, work);
        page
    }

    fn body(
        &mut self,
        cx: &mut Cx,
        work: &Work,
        admin: &mut Admin,
        seen: &Seen,
        mut page: Element,
    ) -> Element {
        page = page.child(self.control(admin, seen));
        if seen.hot {
            page = page.child(callout(
                &tr!("Too hot"),
                &tr!("The processor or graphics card reached the limit below, so the fans run at full \
                 speed."),
                Tone::Danger,
            ));
        }
        let before = match &self.config {
            None => return page.child(muted(&tr!("Reading your choices…"))),
            // Saving would replace what couldn't be read.
            Some(Err(e)) => return page.child(callout(&tr!("Your choices"), e, Tone::Danger)),
            Some(Ok(config)) => config.clone(),
        };
        if seen.readings.fans.is_empty() {
            return page.child(self.find_more(admin, true));
        }
        let mut config = before.clone();
        page = page.child(self.tiles(cx, seen, &before));
        if seen.running {
            for section in self.editor(cx, work, seen, &before, &mut config) {
                page = page.child(section);
            }
            page = page.child(settings_section(
                &tr!("Protection"),
                "",
                vec![settings_row(
                    &tr!("Full speed when too hot"),
                    &tr!(
                        "When the processor or a graphics card gets this hot, every fan that isn't \
                     automatic runs at full speed."
                    ),
                    {
                        let text = format!("{} °C", config.limit);
                        amount("fan-limit", &mut config.limit, LIMITS, text)
                    },
                )],
            ));
        }
        if config != before {
            self.config = Some(Ok(config));
            self.unsent = true;
            cx.request_redraw();
        }
        page.child(self.find_more(admin, false))
    }

    fn control(&mut self, admin: &mut Admin, seen: &Seen) -> Element {
        let busy = self.applying.is_some();
        let mut on = seen.running;
        let toggle = switch("fan-control", &mut on).disabled(busy);
        if on != seen.running && !busy {
            let (what, verb, done) = if on {
                (
                    tr!("Let TessOS control the fans, now and when the computer starts."),
                    "on",
                    tr!("Fan control is on. Every fan stays automatic until you choose otherwise."),
                )
            } else {
                (
                    tr!("Leave the fans to the motherboard and the graphics card."),
                    "off",
                    tr!("The hardware controls the fans again. Your choices are kept."),
                )
            };
            self.outcome = None;
            self.applying = Some(admin.ask(what, move |sudo| {
                sudo.run(HELPER, &[verb])?;
                Ok(done)
            }));
        }
        let hint = if seen.running {
            tr!("Off gives every fan back to the motherboard and the graphics card.")
        } else {
            tr!(
                "The motherboard and the graphics card control the fans. Turn this on to choose their \
             speeds."
            )
        };
        settings_section(
            &tr!("Fan control"),
            "",
            vec![settings_row(&tr!("Control the fans"), &hint, toggle)],
        )
    }

    fn find_more(&mut self, admin: &mut Admin, none: bool) -> Element {
        let look = btn(&tr!("Look for fans"), Variant::Outline, Size::Md)
            .id("fan-look")
            .disabled(self.applying.is_some());
        if look.clicked() && self.applying.is_none() {
            self.outcome = None;
            self.applying = Some(admin.ask(
                tr!("Look for the motherboard's fan chip and load its driver."),
                |sudo| {
                    let mut said = String::new();
                    sudo.follow(HELPER, &["detect"], |line| said = line.to_owned())?;
                    Ok(said)
                },
            ));
        }
        let title = if none {
            tr!("No fans that can be set")
        } else {
            tr!("A fan is missing")
        };
        settings_section(
            &tr!("More fans"),
            "",
            vec![settings_row(
                &title,
                &tr!(
                    "Fans on the motherboard need the driver of its fan chip, which doesn't load by \
                 itself."
                ),
                look,
            )],
        )
    }

    fn tiles(&mut self, cx: &mut Cx, seen: &Seen, config: &Config) -> Element {
        let readings = &seen.readings;
        let known = Known { readings, config };
        if !readings.fans.iter().any(|fan| fan.id == self.fan) {
            let chosen = readings
                .fans
                .iter()
                .find(|fan| config.fan(&fan.id).is_some_and(|f| f.mode == Mode::Curves));
            if let Some(fan) = chosen.or(readings.fans.first()) {
                self.show(&fan.id, config);
            }
        }
        let p = current_theme().palette;
        let all = cx.rect_of("fan-tiles").map(|r| r.width).unwrap_or_else(|| {
            cx.request_redraw();
            CONTENT_MIN - 56.0
        });
        let width = (all - 10.0) / 2.0;
        let mut tiles = column().id("fan-tiles").full_width().gap(10.0);
        // Two in a row fit the narrowest page.
        for pair in readings.fans.chunks(2) {
            let mut line = row().gap(10.0);
            for fan in pair {
                let speed = match (fan.rpm, fan.percent) {
                    (Some(0), _) => tr!("Stopped"),
                    (Some(rpm), _) => tr!("{rpm} rpm", rpm = rpm),
                    (None, Some(percent)) => format!("{percent}%"),
                    (None, None) => tr!("Unknown"),
                };
                let percent = fan.percent.filter(|_| fan.rpm.is_some_and(|rpm| rpm > 0));
                let why = if seen.running {
                    known.why(&fan.id)
                } else {
                    tr!("Automatic")
                };
                let mut body = column()
                    .full_width()
                    .gap(4.0)
                    .child(label(known.fan(&fan.id)).text_size(13.0).medium())
                    .child(
                        row()
                            .gap(8.0)
                            .align_center()
                            .child(label(speed).text_size(18.0).medium())
                            .child(muted(
                                &percent.map_or(String::new(), |percent| format!("{percent}%")),
                            )),
                    )
                    .child(label(why).text_size(12.0).text_color(p.muted));
                if let Some(trouble) = seen.trouble.get(&fan.id) {
                    // The service names sensors by their id.
                    let sensors = readings.sensors.iter();
                    let trouble = sensors.fold(trouble.clone(), |text, sensor| {
                        text.replace(&sensor.id, &sensor.name)
                    });
                    body = body.child(label(trouble).text_size(12.0).text_color(p.danger));
                }
                let tile = pick(
                    &format!("fan-tile {}", fan.id),
                    seen.running && self.fan == fan.id,
                    body,
                )
                .width(width)
                .shrink(0.0);
                if tile.clicked() {
                    self.show(&fan.id, config);
                }
                line = line.child(tile);
            }
            tiles = tiles.child(line);
        }
        tiles
    }

    fn show(&mut self, id: &str, config: &Config) {
        self.fan = id.to_owned();
        self.curve = 0;
        self.point = 0;
        self.menus = Menus::default();
        let name = config.fan(id).map_or("", |fan| fan.name.as_str());
        self.name.set_text(name);
    }

    fn editor(
        &mut self,
        cx: &mut Cx,
        work: &Work,
        seen: &Seen,
        before: &Config,
        config: &mut Config,
    ) -> Vec<Element> {
        let readings = &seen.readings;
        let known = Known {
            readings,
            config: before,
        };
        let id = self.fan.clone();
        let Some(reading) = readings.fans.iter().find(|fan| fan.id == id) else {
            return Vec::new();
        };
        let mut fan = before.fan(&id).cloned().unwrap_or_else(|| Fan::new(&id));
        let old = fan.clone();
        let mut sections = vec![self.general(work, &known, reading, &mut fan)];
        if fan.mode == Mode::Curves {
            if fan.curves.is_empty() {
                fan.curves.extend(known.first_curve(&id));
            }
            if fan.curves.is_empty() {
                fan.mode = old.mode;
                self.error = tr!("No temperature of this computer can be read.");
            } else {
                sections.push(self.curves(cx, &known, &mut fan));
                sections.push(self.curve(&known, &mut fan));
            }
        }
        if matches!(fan.mode, Mode::Curves | Mode::Fixed) {
            sections.push(changes(reading, &mut fan));
        }
        if fan != old {
            if fan.mode == Mode::Same && config.fan(&fan.same_as).is_none() {
                config.fan_mut(&fan.same_as);
            }
            *config.fan_mut(&id) = fan;
        }
        sections
    }

    fn general(
        &mut self,
        work: &Work,
        known: &Known,
        reading: &FanReading,
        fan: &mut Fan,
    ) -> Element {
        self.name.placeholder = reading.name.clone();
        let typed = self.name.text.clone();
        let name = text_field(&mut self.name).width(200.0);
        if self.name.text != typed {
            let name: String = self.name.text.chars().take(40).collect();
            fan.name = name.trim().to_owned();
        }
        let find = btn(&tr!("Run at full speed"), Variant::Outline, Size::Md).id("fan-find");
        if find.clicked() && !work.simulated() && self.sending.is_none() {
            let id = fan.id.clone();
            self.sending = Some(work.spawn(move || fans::ask(&Request::Find(id))));
        }
        let mut rows = vec![
            settings_row(&tr!("Name"), "", name),
            settings_row(
                &tr!("Which fan is this?"),
                &tr!(
                    "Runs it at full speed for {find_seconds} seconds, so you can hear or see it.",
                    find_seconds = fans::FIND_SECONDS
                ),
                find,
            ),
        ];

        let others: Vec<&FanReading> = known
            .readings
            .fans
            .iter()
            .filter(|other| {
                let mode = known.config.fan(&other.id).map(|fan| fan.mode);
                other.id != fan.id && mode != Some(Mode::Same)
            })
            .collect();
        let followers: Vec<String> = known
            .config
            .followers(&fan.id)
            .map(|fan| known.fan(&fan.id))
            .collect();
        // A fan that others follow, or without another to follow, can't be the same as one.
        let offered = if fan.mode == Mode::Same || (followers.is_empty() && !others.is_empty()) {
            4
        } else {
            3
        };
        let names = MODES.map(|(_, name)| in_language(name));
        let names = names.each_ref().map(String::as_str);
        let active = MODES.iter().position(|(mode, _)| *mode == fan.mode);
        let modes = segmented("fan-mode", &names[..offered], active.unwrap_or(0));
        if let Some(picked) = modes.selected() {
            fan.mode = MODES[picked].0;
            if fan.mode == Mode::Same
                && !others.iter().any(|other| other.id == fan.same_as)
                && let Some(other) = others.first()
            {
                fan.same_as = other.id.clone();
            }
        }
        let mut hint = match fan.mode {
            Mode::Automatic => tr!("The motherboard or the graphics card decides."),
            Mode::Fixed => tr!("Always the same speed."),
            Mode::Curves => tr!("Follows one or more temperatures, each with a curve of its own."),
            Mode::Same => tr!("Does what another fan does."),
        }
        .to_owned();
        if !followers.is_empty() {
            hint += &format!(
                " {}",
                tr!("Also decides for {fans}.", fans = followers.join(", "))
            );
        }
        rows.push(wide(&tr!("Speed"), &hint, row().child(modes)));
        if fan.mode == Mode::Fixed {
            let text = format!("{}%", fan.fixed);
            rows.push(settings_row(
                &tr!("Fixed speed"),
                "",
                amount("fan-fixed", &mut fan.fixed, (0, 100), text),
            ));
        }
        if fan.mode == Mode::Same {
            let mut ids: Vec<&str> = others.iter().map(|other| other.id.as_str()).collect();
            if !ids.contains(&fan.same_as.as_str()) {
                ids.push(&fan.same_as);
            }
            let names: Vec<String> = ids.iter().map(|id| known.fan(id)).collect();
            let mut index = ids.iter().position(|id| *id == fan.same_as).unwrap_or(0);
            let menu = self
                .menus
                .select("fan-same", &names, &mut index)
                .width(220.0);
            if menu.changed() {
                fan.same_as = ids[index].to_owned();
            }
            rows.push(settings_row(&tr!("Same as"), "", menu));
        }
        settings_section(&known.fan(&fan.id), "", rows)
    }

    /// The chart with the curves, the list of them and how they work together.
    fn curves(&mut self, cx: &mut Cx, known: &Known, fan: &mut Fan) -> Element {
        let theme = current_theme();
        let p = theme.palette;
        let temperatures: Vec<Option<f32>> = fan
            .curves
            .iter()
            .map(|curve| known.temperature(&curve.sensor))
            .collect();
        let wanted = known.wanted(fan);
        let chart = fan_chart::chart(
            cx,
            &mut fan.curves,
            &mut self.curve,
            &mut self.point,
            &temperatures,
            wanted,
        );
        let mut rows = vec![
            column()
                .padding_edges(g1::ui::Edges {
                    top: 12.0,
                    right: 0.0,
                    bottom: 12.0,
                    left: 0.0,
                })
                .gap(8.0)
                .child(chart)
                .child(
                    column().padding_xy(theme.dense(16.0), 0.0).child(
                        label(tr!(
                            "Drag a point to change it. Click to add one, right-click one to \
                             remove it. The dots with a line below them are the temperatures now, \
                             the dashed line is the speed they give."
                        ))
                        .text_size(12.0)
                        .text_color(p.muted),
                    ),
                ),
        ];

        let mut removed = None;
        let several = fan.curves.len() > 1;
        for (i, curve) in fan.curves.iter_mut().enumerate() {
            let menu = self
                .menus
                .sensor(&format!("fan-sensor-{i}"), known, &mut curve.sensor)
                .width(230.0);
            let asks = match engine::asked(curve, |id| known.temperature(id)) {
                Ok(Some(speed)) => tr!("asks for {speed}%", speed = format!("{speed:.0}")),
                Ok(None) => tr!("doesn't count now"),
                Err(_) => tr!("missing"),
            };
            let mut line = row()
                .id(ElementId::new(&format!("fan-curve-{i}")))
                .padding_xy(theme.dense(16.0), theme.dense(10.0))
                .gap(10.0)
                .align_center()
                .hover(Visual::background(p.field))
                .focusable()
                .child(dot(i))
                .child(menu)
                .child(label(asks).text_size(12.5).text_color(p.muted).grow(1.0));
            if several && i == self.curve {
                line = line.background(p.field);
            }
            if line.clicked() && self.curve != i {
                self.curve = i;
                self.point = 0;
            }
            if several {
                let remove = trash(&format!("fan-curve-remove-{i}"));
                if remove.clicked() {
                    removed = Some(i);
                }
                line = line.child(remove);
            }
            rows.push(line);
        }
        if let Some(i) = removed {
            fan.curves.remove(i);
            self.curve = self.curve.min(fan.curves.len() - 1);
            self.point = 0;
            self.menus = Menus::default();
        }
        let add = btn(&tr!("Add a temperature"), Variant::Outline, Size::Md)
            .id("fan-curve-add")
            .disabled(fan.curves.len() >= MOST_CURVES);
        if add.clicked() && fan.curves.len() < MOST_CURVES {
            let used = |sensor: &&Sensor| fan.curves.iter().any(|c| c.sensor == sensor.id);
            let sensors = &known.readings.sensors;
            let free = sensors.iter().find(|s| s.main && !used(s));
            let free = free.or_else(|| sensors.iter().find(|s| !used(s)));
            if let Some(sensor) = free.or(sensors.first()) {
                fan.curves.push(new_curve(&sensor.id));
                self.curve = fan.curves.len() - 1;
                self.point = 0;
            }
        }
        rows.push(settings_row(
            &tr!("Another temperature"),
            &tr!("With a curve of its own, for the same fan."),
            add,
        ));
        if several {
            let names = COMBINES.map(|(_, name, _)| in_language(name));
            let names = names.each_ref().map(String::as_str);
            let active = COMBINES.iter().position(|(by, ..)| *by == fan.combine);
            let active = active.unwrap_or(0);
            let choice = segmented("fan-combine", &names, active);
            if let Some(picked) = choice.selected() {
                fan.combine = COMBINES[picked].0;
            }
            rows.push(wide(
                &tr!("Together"),
                &in_language(COMBINES[active].2),
                row().child(choice),
            ));
        }
        settings_section(&tr!("Curves"), "", rows)
    }

    /// The selected curve in numbers, and when it counts.
    fn curve(&mut self, known: &Known, fan: &mut Fan) -> Element {
        self.curve = self.curve.min(fan.curves.len().saturating_sub(1));
        let curve = &mut fan.curves[self.curve];
        self.point = self.point.min(curve.points.len().saturating_sub(1));

        let mut shapes = row().gap(8.0);
        for (name, steps, all) in SHAPES {
            let button = btn(&in_language(name), Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("fan-shape {name}")));
            if button.clicked() {
                curve.points = points(all);
                curve.steps = steps;
                self.point = 0;
            }
            shapes = shapes.child(button);
        }
        let between = segmented(
            "fan-steps",
            &[&tr!("Slope"), &tr!("Steps")],
            usize::from(curve.steps),
        );
        if let Some(picked) = between.selected() {
            curve.steps = picked == 1;
        }
        let mut rows = vec![
            wide(&tr!("Start from"), "", shapes),
            settings_row(
                &tr!("Between two points"),
                &tr!("A slope changes the speed little by little, steps change it at each point."),
                between,
            ),
        ];

        let (low, high) = fan_chart::room(&curve.points, self.point);
        let number = tr!(
            "Point {point} of {n}",
            point = self.point + 1,
            n = curve.points.len()
        );
        let point = &mut curve.points[self.point];
        let mut at = i64::from(point.at);
        let mut speed = i64::from(point.speed);
        let temperature = number_stepper("fan-point-at", &mut at, low.into(), high.into(), 1);
        let percent = number_stepper("fan-point-speed", &mut speed, 0, 100, 1);
        if temperature.changed() {
            point.at = at as u32;
        }
        if percent.changed() {
            point.speed = speed as u32;
        }
        rows.push(settings_row(
            &tr!("{number}: temperature", number = number),
            &tr!("In °C. Click a point in the chart to choose it."),
            temperature,
        ));
        rows.push(settings_row(
            &tr!("{number}: speed", number = number),
            &tr!("In percent. At 0 the fan stops."),
            percent,
        ));
        let mut buttons = row().gap(8.0);
        let next = middle(&curve.points, self.point).filter(|_| curve.points.len() < MOST_POINTS);
        let add = btn(&tr!("Add a point"), Variant::Outline, Size::Sm)
            .id("fan-point-add")
            .disabled(next.is_none());
        if add.clicked()
            && let Some(at) = next
        {
            let speed = curve.speed(at as f32).round() as u32;
            self.point = fan_chart::put(&mut curve.points, Point { at, speed });
        }
        let remove = btn(&tr!("Remove this point"), Variant::Outline, Size::Sm)
            .id("fan-point-remove")
            .disabled(curve.points.len() < 2);
        if remove.clicked() && curve.points.len() > 1 {
            curve.points.remove(self.point);
            self.point = self.point.saturating_sub(1);
        }
        buttons = buttons.child(add).child(remove);
        rows.push(settings_row(&tr!("Points"), "", buttons));
        self.conditions(known, curve, &mut rows);
        settings_section(
            &tr!("Curve of {sensor}", sensor = known.sensor(&curve.sensor)),
            "",
            rows,
        )
    }

    fn conditions(&mut self, known: &Known, curve: &mut Curve, rows: &mut Vec<Element>) {
        let mut removed = None;
        for (i, condition) in curve.conditions.iter_mut().enumerate() {
            let key = format!("fan-if-{}-{i}", self.curve);
            let sensor = self
                .menus
                .sensor(&key, known, &mut condition.sensor)
                .width(230.0);
            let remove = trash(&format!("fan-if-remove-{i}"));
            if remove.clicked() {
                removed = Some(i);
            }
            let side = segmented(
                &format!("fan-if-side-{i}"),
                &[&tr!("At or above"), &tr!("Below")],
                usize::from(!condition.above),
            );
            if let Some(picked) = side.selected() {
                condition.above = picked == 0;
            }
            let text = format!("{} °C", condition.at);
            let at = amount(
                &format!("fan-if-at-{i}"),
                &mut condition.at,
                (LOWEST_CONDITION, HOTTEST),
                text,
            );
            let holds = known
                .temperature(&condition.sensor)
                .map(|now| (now >= condition.at as f32) == condition.above);
            let hint = match holds {
                Some(true) => tr!("This is so now."),
                Some(false) => tr!("This isn't so now, so the curve doesn't count."),
                None => tr!("This temperature is missing."),
            };
            rows.push(wide(
                &if i == 0 {
                    tr!("Only while")
                } else {
                    tr!("And while")
                },
                &hint,
                column()
                    .gap(10.0)
                    .child(
                        row()
                            .gap(10.0)
                            .align_center()
                            .child(sensor)
                            .child(div().grow(1.0))
                            .child(remove),
                    )
                    .child(row().gap(14.0).align_center().child(side).child(at)),
            ));
        }
        if let Some(i) = removed {
            curve.conditions.remove(i);
            self.menus = Menus::default();
        }
        let add = btn(&tr!("Add a condition"), Variant::Outline, Size::Md)
            .id("fan-if-add")
            .disabled(curve.conditions.len() >= MOST_CONDITIONS);
        if add.clicked() && curve.conditions.len() < MOST_CONDITIONS {
            let sensors = &known.readings.sensors;
            let other = sensors.iter().find(|s| s.main && s.id != curve.sensor);
            if let Some(sensor) = other.or(sensors.first()) {
                curve.conditions.push(Condition {
                    sensor: sensor.id.clone(),
                    above: true,
                    at: 60,
                });
            }
        }
        let hint = if curve.conditions.is_empty() {
            tr!("Have this curve count only while another temperature is high or low.")
        } else {
            tr!("The curve counts while all of its conditions are so.")
        };
        rows.push(settings_row(&tr!("Condition"), &hint, add));
    }
}

const LOWEST_CONDITION: u32 = 20;

/// The temperature for a new point: halfway to the next point, or else to the one before.
fn middle(points: &[Point], index: usize) -> Option<u32> {
    let at = points.get(index)?.at;
    let next = points.get(index + 1).map_or(fan_chart::HIGH, |p| p.at);
    let before = index
        .checked_sub(1)
        .map_or(fan_chart::LOW, |i| points[i].at);
    if next > at + 1 {
        Some(at + (next - at) / 2)
    } else {
        (at > before + 1).then(|| before + (at - before) / 2)
    }
}

/// How a fan gets from one speed to another.
fn changes(reading: &FanReading, fan: &mut Fan) -> Element {
    let slowest = if reading.slowest > 0 {
        tr!(
            "Below some speed a fan stalls. This one can't be set below {slowest}%; at 0% its card \
             decides, which can stop it.",
            slowest = reading.slowest
        )
    } else {
        tr!("Below some speed a fan stalls. It runs at least this fast, or stops at 0%.")
    };
    let text = format!("{}%", fan.slowest);
    let mut rows = vec![settings_row(
        &tr!("Slowest speed"),
        &slowest,
        amount("fan-slowest", &mut fan.slowest, (0, 100), text),
    )];
    let text = seconds(fan.up);
    rows.push(settings_row(
        &tr!("Speed up in"),
        &tr!("From stopped to full speed."),
        amount("fan-up", &mut fan.up, (0, SLOWEST_CHANGE), text),
    ));
    let text = seconds(fan.down);
    rows.push(settings_row(
        &tr!("Slow down in"),
        &tr!("From full speed to stopped. Longer is calmer."),
        amount("fan-down", &mut fan.down, (0, SLOWEST_CHANGE), text),
    ));
    if fan.mode == Mode::Curves {
        let text = format!("{} °C", fan.margin);
        rows.push(settings_row(
            &tr!("Slow down after a drop of"),
            &tr!("Keeps the fan from going up and down when a temperature hovers."),
            amount("fan-margin", &mut fan.margin, (0, LARGEST_MARGIN), text),
        ));
    }
    settings_section(&tr!("How it changes"), "", rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_to_start_from_are_valid() {
        for (name, _, all) in SHAPES {
            let mut config = Config::default();
            let mut curve = new_curve("cpu");
            curve.points = points(all);
            config.fan_mut("a").curves = vec![curve.clone()];
            config.check().expect(name);
            assert_eq!(config.fans[0].curves[0], curve, "{name}");
        }
    }

    #[test]
    fn a_tile_says_what_decides() {
        let (seen, config) = sample();
        let known = Known {
            readings: &seen.readings,
            config: &config,
        };
        let why = |id: &str| known.why(id);
        assert_eq!(why("board/fan1"), "Automatic");
        assert_eq!(why("board/fan2"), "By GeForce RTX 5070 Ti");
        assert_eq!(why("board/fan3"), "Same as Front");
        let first = known.first_curve("gpu/fan0").expect("a curve");
        assert_eq!(first.sensor, "gpu/temp1");
        assert_eq!(
            known.first_curve("board/fan1").expect("a curve").sensor,
            "cpu"
        );
    }

    #[test]
    fn a_new_point_goes_where_there_is_room() {
        let all = points(&[(40, 0), (41, 50), (60, 100)]);
        assert_eq!(middle(&all, 0), Some(30));
        assert_eq!(middle(&all, 1), Some(50));
        assert_eq!(middle(&all, 2), Some(82));
        assert_eq!(middle(&points(&[(20, 0), (21, 1)]), 0), None);
    }
}
