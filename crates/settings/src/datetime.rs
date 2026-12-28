//! The Date & time page: network time, the time zone, the date and time set by hand, and how the
//! clocks write them. `timedatectl` reads and changes the system's; the clocks' formats are in
//! `bar.conf` and `shell.conf`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use g1::ui::{Align, Cx, Element, TextField, Visual, column, label, row, scroll_y};
use g1::uic::{
    Size, Tone, UiIcon, Variant, btn, callout, current_theme, heading, muted, search_input,
    segmented, select_scrolling, settings_row, settings_section, text_field, tr, ui_icon_styled,
};
use tess_bar::{SetupPanels, set_key, set_module_key, shell_section};
use tess_ui::i18n::{self, Language};

use crate::admin::{Admin, Outcome};
use crate::appearance::write;
use crate::view::{MENU_ROWS, switch};
use crate::work::{Job, Work};

const EVERY: Duration = Duration::from_secs(2);
const TIMEDATECTL: &str = "/usr/bin/timedatectl";
const ZONES: &str = "/usr/share/zoneinfo";
/// What the bar shows without a format of its own.
const BAR_FORMAT: &str = "%a %-d %b  %H:%M";
/// The dates offered for the bar.
const DATES: [(&str, &str); 8] = [
    ("Mon 5 Jan", "%a %-d %b"),
    ("Mon, Jan 5", "%a, %b %-d"),
    ("Monday 5 January", "%A %-d %B"),
    ("Monday, January 5", "%A, %B %-d"),
    ("05-01-2026", "%d-%m-%Y"),
    ("01/05/2026", "%m/%d/%Y"),
    ("2026-01-05", "%Y-%m-%d"),
    ("No date", ""),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    zone: String,
    /// The time comes from the network.
    automatic: bool,
    can_automatic: bool,
    synchronized: bool,
    /// The time in 24 and in 12 hours, the date, and the zone's short name with its offset.
    hours: [String; 2],
    date: String,
    offset: String,
    /// The date and time as they are typed.
    typed: [String; 2],
}

impl State {
    /// From `timedatectl show` and the lines of `date` for [`DATE_FORMAT`].
    fn parse(shown: &str, date: &str) -> Option<State> {
        let get = |key: &str| {
            shown
                .lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(name, value)| (name == key).then_some(value))
        };
        let on = |key| get(key) == Some("yes");
        let mut lines = date.lines().map(str::to_owned);
        let mut next = || lines.next();
        Some(State {
            zone: get("Timezone")?.to_owned(),
            automatic: on("NTP"),
            can_automatic: on("CanNTP"),
            synchronized: on("NTPSynchronized"),
            hours: [next()?, next()?],
            date: next()?,
            offset: next()?,
            typed: [next()?, next()?],
        })
    }

    fn sample() -> State {
        State {
            zone: "Europe/Amsterdam".into(),
            automatic: true,
            can_automatic: true,
            synchronized: true,
            hours: ["14:05".into(), "2:05 PM".into()],
            date: "Monday 5 January 2026".into(),
            offset: "CET, UTC+01:00".into(),
            typed: ["2026-01-05".into(), "14:05".into()],
        }
    }
}

const DATE_FORMAT: &str = "+%H:%M%n%-I:%M %p%n%A %-d %B %Y%n%Z, UTC%:z%n%Y-%m-%d%n%H:%M";

fn read() -> Result<State, String> {
    let output = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("can't run {program}: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    };
    let shown = output(TIMEDATECTL, &["show"])?;
    let date = output("/usr/bin/date", &[DATE_FORMAT])?;
    State::parse(&shown, &date).ok_or_else(|| "The date and time can't be read.".into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Zone {
    /// Its name, such as `America/New_York`.
    name: String,
    place: String,
    country: String,
}

impl Zone {
    fn new(name: &str, country: &str) -> Zone {
        let place = name.split_once('/').map_or(name, |(_, place)| place);
        Zone {
            name: name.to_owned(),
            place: place.replace('_', " ").replace('/', ", "),
            country: country.to_owned(),
        }
    }

    /// Whether every word of `query` is in its name or country.
    fn matches(&self, query: &str) -> bool {
        let text = format!("{} {} {}", self.name, self.place, self.country).to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

/// The zones of `zone.tab` by place, UTC first. Unlike `zone1970.tab` it has each country's own.
fn zones(table: &str, countries: &str) -> Vec<Zone> {
    let country = |code: &str| {
        countries
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find_map(|(key, name)| (key == code).then_some(name))
            .unwrap_or_default()
    };
    let mut zones: Vec<Zone> = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let code = columns.next()?;
            Some(Zone::new(columns.nth(1)?, country(code)))
        })
        .collect();
    zones.sort_by(|a, b| a.place.cmp(&b.place));
    zones.insert(0, Zone::new("UTC", "Coordinated Universal Time"));
    zones
}

fn read_zones() -> Vec<Zone> {
    let read =
        |name: &str| std::fs::read_to_string(Path::new(ZONES).join(name)).unwrap_or_default();
    zones(&read("zone.tab"), &read("iso3166.tab"))
}

/// Whether a format of `date` has a 12-hour clock.
fn is_twelve(format: &str) -> bool {
    ["%I", "%-I", "%l", "%p", "%P", "%r"]
        .iter()
        .any(|code| format.contains(code))
}

/// `format` with a 12-hour or a 24-hour clock, and the rest as it was.
fn with_hours(format: &str, twelve: bool) -> String {
    if is_twelve(format) == twelve {
        return format.to_owned();
    }
    if !twelve {
        let format = format.replace("%r", "%H:%M:%S");
        return [
            (" %p", ""),
            (" %P", ""),
            ("%p", ""),
            ("%P", ""),
            ("%-I", "%H"),
            ("%I", "%H"),
            ("%l", "%H"),
        ]
        .iter()
        .fold(format, |text, (from, to)| text.replace(from, to));
    }
    let format = format
        .replace("%T", "%H:%M:%S")
        .replace("%R", "%H:%M")
        .replace("%-H", "%H");
    for time in ["%H:%M:%S", "%H:%M", "%H"] {
        if format.contains(time) {
            let new = format!("{} %p", time.replace("%H", "%-I"));
            return format.replacen(time, &new, 1);
        }
    }
    format
}

/// The bar's format, taken apart into what the page offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BarFormat {
    /// In [`DATES`].
    date: usize,
    twelve: bool,
    seconds: bool,
}

impl BarFormat {
    /// `None` for a format of the owner's own.
    fn parse(format: &str) -> Option<BarFormat> {
        (0..DATES.len())
            .flat_map(|date| {
                [(false, false), (false, true), (true, false), (true, true)].map(
                    |(twelve, seconds)| BarFormat {
                        date,
                        twelve,
                        seconds,
                    },
                )
            })
            .find(|known| {
                known
                    .text()
                    .split_whitespace()
                    .eq(format.split_whitespace())
            })
    }

    fn text(self) -> String {
        let time = if self.seconds { "%H:%M:%S" } else { "%H:%M" };
        let time = with_hours(time, self.twelve);
        format!("{}  {time}", DATES[self.date].1).trim().to_owned()
    }
}

/// The formats of the bar's clock and of the time on the wallpaper, when that is there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Formats {
    bar: String,
    wallpaper: Option<String>,
}

impl Formats {
    fn parse(bar: &str, shell: &str) -> Formats {
        let format = |text, section: &str, key| {
            shell_section(text, section).map(|keys| keys.get(key).map(|v| (*v).to_owned()))
        };
        Formats {
            bar: format(bar, "module.clock", "format")
                .flatten()
                .unwrap_or_else(|| BAR_FORMAT.into()),
            wallpaper: format(shell, "clock", "time")
                .map(|time| time.unwrap_or_else(|| "%H:%M".into())),
        }
    }

    fn with_hours(&self, twelve: bool) -> Formats {
        Formats {
            bar: with_hours(&self.bar, twelve),
            wallpaper: self.wallpaper.as_ref().map(|f| with_hours(f, twelve)),
        }
    }
}

fn read_formats(home: &Path) -> Result<Formats, String> {
    let [bar, shell] = crate::bar::files(home)?;
    Ok(Formats::parse(&bar, &shell))
}

/// Writes the formats that differ from the files', and leaves the rest of those as it is.
fn save_formats(home: &Path, new: &Formats) -> Result<(), String> {
    let [bar, shell] = crate::bar::files(home)?;
    let old = Formats::parse(&bar, &shell);
    let config = home.join(".config/tessos");
    if new.bar != old.bar {
        // Without the file the bar is the default one, which a file with only a clock is not.
        let bar = if bar.trim().is_empty() {
            tess_bar::update_bar_conf("", &shell, SetupPanels::default())
        } else {
            bar
        };
        write(
            &config.join("bar.conf"),
            &set_module_key(&bar, "clock", "format", &new.bar),
        )?;
    }
    if new.wallpaper != old.wallpaper
        && let Some(time) = &new.wallpaper
    {
        write(
            &config.join("shell.conf"),
            &set_key(&shell, "clock", "time", time),
        )?;
    }
    Ok(())
}

/// The date and time for `timedatectl set-time`, if they are written as one.
fn typed_time(date: &str, time: &str) -> Option<String> {
    let numbers = |text: &str, by: char, sizes: &[usize]| -> Option<Vec<u32>> {
        let parts: Vec<&str> = text.trim().split(by).collect();
        let fits = parts.len() == sizes.len()
            && parts.iter().zip(sizes).all(|(part, size)| {
                part.len() == *size && part.bytes().all(|b| b.is_ascii_digit())
            });
        fits.then(|| parts.iter().filter_map(|p| p.parse().ok()).collect())
    };
    let (day, clock) = (
        numbers(date, '-', &[4, 2, 2])?,
        numbers(time, ':', &[2, 2])?,
    );
    let valid =
        (1..=12).contains(&day[1]) && (1..=31).contains(&day[2]) && clock[0] < 24 && clock[1] < 60;
    valid.then(|| format!("{} {}:00", date.trim(), time.trim()))
}

pub(crate) struct DateTimePage {
    state: Option<Result<State, String>>,
    read_at: Option<Instant>,
    reading: Option<Receiver<Result<State, String>>>,
    zones: Vec<Zone>,
    load_zones: Option<Receiver<Vec<Zone>>>,
    /// The list of time zones is open.
    choosing: bool,
    search: TextField,
    date: TextField,
    time: TextField,
    /// The fields have the time from when they appeared.
    filled: bool,
    applying: Option<Receiver<Outcome>>,
    outcome: Option<Outcome>,
    formats: Option<Formats>,
    load_formats: Option<Receiver<Result<Formats, String>>>,
    saving: Option<Receiver<Result<(), String>>>,
    dates_open: bool,
    error: String,
    languages: Vec<Language>,
    language: String,
    language_open: bool,
    language_error: String,
}

impl DateTimePage {
    pub(crate) fn new() -> DateTimePage {
        DateTimePage {
            state: None,
            read_at: None,
            reading: None,
            zones: Vec::new(),
            load_zones: None,
            choosing: false,
            search: TextField::default().with_placeholder(tr!("Search a city or country")),
            date: TextField::default().with_placeholder("2026-01-31"),
            time: TextField::default().with_placeholder("14:05"),
            filled: false,
            applying: None,
            outcome: None,
            formats: None,
            load_formats: None,
            saving: None,
            dates_open: false,
            error: String::new(),
            languages: vec![Language {
                code: i18n::DEFAULT_LANGUAGE.into(),
                name: i18n::display_name(i18n::DEFAULT_LANGUAGE),
                user: false,
            }],
            language: i18n::DEFAULT_LANGUAGE.into(),
            language_open: false,
            language_error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        self.read(work);
        self.languages = i18n::available(work.home.as_deref());
        self.language = i18n::load_language(work.home.as_deref());
        let Some(home) = work.home.clone() else {
            if self.formats.is_none() {
                self.formats = Some(Formats::parse("", "[clock]\n"));
                self.zones = zones(
                    "NL\t+5222+00454\tEurope/Amsterdam\nUS\t+404251-0740023\tAmerica/New_York\t\
                     Eastern\nJP\t+353916+1394441\tAsia/Tokyo\n",
                    "JP\tJapan\nNL\tNetherlands\nUS\tUnited States\n",
                );
            }
            return;
        };
        if self.zones.is_empty() && self.load_zones.is_none() {
            self.load_zones = Some(work.spawn(read_zones));
        }
        if self.saving.is_none() {
            self.load_formats = Some(work.spawn(move || read_formats(&home)));
        }
    }

    fn read(&mut self, work: &Work) {
        self.read_at = Some(Instant::now());
        if work.simulated() {
            self.state.get_or_insert_with(|| Ok(State::sample()));
        } else if self.reading.is_none() {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(state) = self.reading.poll() {
            self.state = Some(state);
        }
        if let Some(zones) = self.load_zones.poll() {
            self.zones = zones;
        }
        match self.load_formats.poll() {
            Some(Ok(formats)) => self.formats = Some(formats),
            Some(Err(e)) => self.error = e,
            None => {}
        }
        if let Some(Err(e)) = self.saving.poll() {
            self.error = e;
            // The page shows what the files say again.
            self.refresh(work);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            Some(Ok(outcome)) => {
                self.applying = None;
                if outcome.is_ok() {
                    self.choosing = false;
                    self.filled = false;
                }
                self.outcome = Some(outcome);
                // What is being read may be from before the change.
                self.reading = None;
                self.read(work);
            }
            // The dialog was cancelled.
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// Runs `timedatectl` with the password, then has the bar show the new time.
    fn change(&mut self, admin: &mut Admin, what: &str, args: [String; 2], done: String) {
        self.outcome = None;
        self.applying = Some(admin.ask(what, move |sudo| {
            sudo.run(TIMEDATECTL, &[&args[0], &args[1]])?;
            // There may be no bar.
            drop(
                Command::new("tess-bar")
                    .args(["refresh", "clock"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status(),
            );
            Ok(done)
        }));
    }

    fn save(&mut self, work: &Work, formats: Formats) {
        self.error.clear();
        // Read before the change.
        self.load_formats = None;
        self.formats = Some(formats.clone());
        if let Some(home) = work.home.clone() {
            self.saving = Some(work.spawn(move || save_formats(&home, &formats)));
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, admin: &mut Admin) -> Element {
        if self.read_at.is_none_or(|at| at.elapsed() >= EVERY) {
            self.read(work);
        }
        cx.request_redraw_after(EVERY);
        let mut page = column().gap(24.0);
        if self.applying.is_some() && !admin.asking() {
            page = page.child(muted(&tr!("Changing the date and time…")));
        }
        match &self.outcome {
            Some(Ok(done)) => page = page.child(callout(&tr!("Date & time"), done, Tone::Success)),
            Some(Err(e)) => page = page.child(callout(&tr!("Date & time"), e, Tone::Danger)),
            None => {}
        }
        match self.state.clone() {
            None => page = page.child(muted(&tr!("Reading the date and time…"))),
            Some(Err(e)) => page = page.child(callout(&tr!("Date & time"), &e, Tone::Danger)),
            Some(Ok(state)) => {
                page = page
                    .child(self.now(&state))
                    .child(self.clock(admin, &state))
                    .child(self.zone(admin, &state));
            }
        }
        if !self.error.is_empty() {
            page = page.child(callout(
                &tr!("Could not change the clock's format"),
                &self.error,
                Tone::Danger,
            ));
        }
        if let Some(formats) = self.formats.clone() {
            page = page.child(self.format(work, &formats));
        }
        if !self.language_error.is_empty() {
            page = page.child(callout(
                &tr!("Could not change the language"),
                &self.language_error,
                Tone::Danger,
            ));
        }
        page = page.child(self.language_section(work));
        page
    }

    fn language_section(&mut self, work: &Work) -> Element {
        let names: Vec<&str> = self.languages.iter().map(|l| l.name.as_str()).collect();
        let current = self
            .languages
            .iter()
            .position(|l| l.code == self.language)
            .unwrap_or(0);
        let mut selected = current;
        let picker = select_scrolling(
            "language-select",
            &names,
            &mut selected,
            &mut self.language_open,
            MENU_ROWS,
        )
        .width(220.0);
        if selected != current
            && let Some(chosen) = self.languages.get(selected).cloned()
        {
            self.language_error.clear();
            if let Some(home) = &work.home {
                match i18n::save_language(home, &chosen.code) {
                    Ok(()) => {
                        self.language = i18n::reload(Some(home));
                    }
                    Err(e) => {
                        self.language_error = e;
                    }
                }
            } else {
                self.language = chosen.code.clone();
                g1::uic::set_catalog(i18n::load_catalog(&chosen.code, None));
            }
        }
        settings_section(
            &tr!("Language"),
            "",
            vec![settings_row(
                &tr!("Interface language"),
                &tr!(
                    "English ships with TessOS. Ask Tess to translate the interface into another language."
                ),
                picker,
            )],
        )
    }

    #[cfg(test)]
    pub(crate) fn twelve_hours(&self) -> bool {
        self.formats.as_ref().is_some_and(|f| is_twelve(&f.bar))
    }

    fn now(&self, state: &State) -> Element {
        let twelve = self.formats.as_ref().is_some_and(|f| is_twelve(&f.bar));
        column()
            .gap(4.0)
            .child(heading(&state.hours[usize::from(twelve)], 1))
            .child(muted(&format!("{} · {}", state.date, state.offset)))
    }

    fn clock(&mut self, admin: &mut Admin, state: &State) -> Element {
        let busy = self.applying.is_some();
        let mut on = state.automatic;
        let toggle = switch("time-automatic", &mut on).disabled(busy || !state.can_automatic);
        if on != state.automatic && !busy {
            let (what, done) = if on {
                (
                    tr!("Set the date and time from the internet."),
                    tr!("The date and time are set from the internet."),
                )
            } else {
                (
                    tr!("Stop setting the date and time from the internet."),
                    tr!("You set the date and time yourself now."),
                )
            };
            self.change(admin, &what, ["set-ntp".into(), on.to_string()], done);
        }
        let about = match (state.can_automatic, state.automatic, state.synchronized) {
            (false, ..) => tr!("No time service is installed."),
            (_, true, true) => tr!("From time servers on the internet. The clock is in sync."),
            (_, true, false) => tr!("From time servers on the internet. Waiting for an answer."),
            (_, false, _) => tr!("From time servers on the internet."),
        };
        let mut rows = vec![settings_row(
            &tr!("Set the time automatically"),
            &about,
            toggle,
        )];
        if state.automatic {
            self.filled = false;
        } else {
            if !self.filled {
                self.date.set_text(&state.typed[0]);
                self.time.set_text(&state.typed[1]);
                self.filled = true;
            }
            let typed = typed_time(&self.date.text, &self.time.text);
            let set = btn(&tr!("Set"), Variant::Primary, Size::Sm)
                .id("time-set")
                .disabled(busy || typed.is_none());
            if set.clicked()
                && !busy
                && let Some(time) = typed
            {
                self.change(
                    admin,
                    &tr!("Set the date and time to {time}.", time = time),
                    ["set-time".into(), time],
                    tr!("The date and time are set."),
                );
            }
            rows.push(settings_row(
                &tr!("Date and time"),
                &tr!("Year-month-day, and the time in 24 hours."),
                row()
                    .gap(8.0)
                    .align_center()
                    .child(text_field(&mut self.date).width(120.0))
                    .child(text_field(&mut self.time).width(76.0))
                    .child(set),
            ));
        }
        settings_section(&tr!("Clock"), "", rows)
    }

    fn zone(&mut self, admin: &mut Admin, state: &State) -> Element {
        let now = self.zones.iter().find(|zone| zone.name == state.zone);
        let name = match now {
            Some(zone) if !zone.country.is_empty() => format!("{}, {}", zone.place, zone.country),
            _ => state.zone.clone(),
        };
        let button_label = if self.choosing {
            tr!("Cancel")
        } else {
            tr!("Change")
        };
        let button = btn(&button_label, Variant::Secondary, Size::Sm).id("zone-change");
        if button.clicked() {
            self.choosing = !self.choosing;
            self.search.set_text("");
        }
        let section = settings_section(
            &tr!("Time zone"),
            "",
            vec![settings_row(&name, &state.offset, button)],
        );
        if !self.choosing {
            return section;
        }
        self.search.placeholder = tr!("Search a city or country");
        let search = search_input("zone-search", &mut self.search, "");
        let mut list = column().gap(2.0).padding(4.0);
        let mut chosen = None;
        let mut any = false;
        for zone in self.zones.iter().filter(|z| z.matches(&self.search.text)) {
            any = true;
            let item = zone_item(zone, zone.name == state.zone);
            if item.clicked() && self.applying.is_none() {
                chosen = Some(zone.clone());
            }
            list = list.child(item);
        }
        if !any {
            list = list.child(muted(&tr!(
                "No city found. Try a larger one nearby, or the country."
            )));
        }
        if let Some(zone) = chosen {
            if zone.name == state.zone {
                self.choosing = false;
            } else {
                self.change(
                    admin,
                    &tr!("Change the time zone to {place}.", place = zone.place),
                    ["set-timezone".into(), zone.name.clone()],
                    tr!("The time zone is {place} now.", place = zone.place),
                );
            }
        }
        column()
            .gap(10.0)
            .child(section)
            .child(search)
            .child(scroll_y("zones").height(300.0).child(list))
    }

    fn format(&mut self, work: &Work, formats: &Formats) -> Element {
        let busy = self.saving.is_some();
        let twelve = is_twelve(&formats.bar);
        let h24 = tr!("24-hour");
        let h12 = tr!("12-hour");
        let hours = segmented(
            "time-hours",
            &[h24.as_str(), h12.as_str()],
            usize::from(twelve),
        )
        .disabled(busy);
        let picked = hours.selected().map(|index| index == 1);

        let known = BarFormat::parse(&formats.bar);
        let own_label = tr!("Your own format");
        let no_date_label = tr!("No date");
        let mut names: Vec<&str> = DATES
            .iter()
            .map(|(name, _)| {
                if *name == "No date" {
                    no_date_label.as_str()
                } else {
                    *name
                }
            })
            .collect();
        if known.is_none() {
            names.push(&own_label);
        }
        let mut date = known.map_or(DATES.len(), |known| known.date);
        let dates = select_scrolling(
            "time-date",
            &names,
            &mut date,
            &mut self.dates_open,
            MENU_ROWS,
        )
        .width(200.0)
        .disabled(busy);
        let shown = formats.bar.contains("%S") || formats.bar.contains("%T");
        let mut seconds = shown;
        let toggle = switch("time-seconds", &mut seconds).disabled(busy || known.is_none());

        let new = if busy {
            None
        } else if let Some(picked) = picked.filter(|picked| *picked != twelve) {
            Some(formats.with_hours(picked))
        } else if date < DATES.len() && (known.is_none_or(|k| k.date != date) || seconds != shown) {
            let bar = BarFormat {
                date,
                twelve,
                seconds,
            };
            Some(Formats {
                bar: bar.text(),
                ..formats.clone()
            })
        } else {
            None
        };
        if let Some(new) = new {
            self.save(work, new);
        }
        settings_section(
            &tr!("Format"),
            "",
            vec![
                settings_row(
                    &tr!("Hours"),
                    &tr!("In the bar and on the wallpaper."),
                    hours,
                ),
                settings_row(
                    &tr!("Date in the bar"),
                    &tr!("The clock on the wallpaper has its own, on the Widgets page."),
                    dates,
                ),
                settings_row(&tr!("Seconds in the bar"), "", toggle),
            ],
        )
    }
}

fn zone_item(zone: &Zone, selected: bool) -> Element {
    let theme = current_theme();
    let p = &theme.palette;
    let mut item = row()
        .id(format!("zone-{}", zone.name).as_str())
        .padding_xy(12.0, 7.0)
        .gap(10.0)
        .align(Align::Center)
        .rounded(theme.style.radius)
        .focusable()
        .hover(Visual::background(p.field))
        .focus_visual(Visual::background(p.field))
        .child(label(zone.place.clone()).medium())
        .child(column().grow(1.0).child(muted(&zone.country)));
    if selected {
        item = item.child(ui_icon_styled(UiIcon::Check, 16.0, p.accent));
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_comes_from_timedatectl_and_date() {
        let state = State::parse(
            "Timezone=Europe/Amsterdam\nLocalRTC=no\nCanNTP=yes\nNTP=no\nNTPSynchronized=yes\n",
            "14:05\n2:05 PM\nMonday 5 January 2026\nCET, UTC+01:00\n2026-01-05\n14:05\n",
        );
        let sample = State {
            automatic: false,
            ..State::sample()
        };
        assert_eq!(state, Some(sample));
        assert_eq!(State::parse("", ""), None);
    }

    #[test]
    fn zones_are_found_by_city_and_country() {
        let zones = zones(
            "# code\nUS\t+1\tAmerica/New_York\tEastern\nNL\t+5\tEurope/Amsterdam\n\
             US\t+4\tAmerica/Indiana/Knox\tCentral\n",
            "NL\tNetherlands\nUS\tUnited States\n",
        );
        let found = |query: &str| -> Vec<&str> {
            let found = zones.iter().filter(|zone| zone.matches(query));
            found.map(|zone| zone.place.as_str()).collect()
        };
        assert_eq!(found(""), ["UTC", "Amsterdam", "Indiana, Knox", "New York"]);
        assert_eq!(found("netherl"), ["Amsterdam"]);
        assert_eq!(found("new york"), ["New York"]);
        assert_eq!(found("america/new_york"), ["New York"]);
    }

    #[test]
    fn hours_change_and_the_rest_of_a_format_stays() {
        for (day, half) in [
            ("%a %-d %b  %H:%M", "%a %-d %b  %-I:%M %p"),
            ("%H:%M:%S", "%-I:%M:%S %p"),
            ("%H:%M | week %V", "%-I:%M %p | week %V"),
        ] {
            assert_eq!(with_hours(day, true), half);
            assert_eq!(with_hours(half, false), day);
            assert_eq!(with_hours(day, false), day);
        }
        assert_eq!(with_hours("%T", true), "%-I:%M:%S %p");
        assert_eq!(with_hours("%A", true), "%A");
    }

    #[test]
    fn the_bars_format_comes_apart_and_together() {
        let shipped = BarFormat::parse(BAR_FORMAT).expect("the format it ships with");
        assert_eq!(shipped.text(), BAR_FORMAT);
        for date in 0..DATES.len() {
            for (twelve, seconds) in [(false, false), (true, true)] {
                let format = BarFormat {
                    date,
                    twelve,
                    seconds,
                };
                assert_eq!(BarFormat::parse(&format.text()), Some(format));
            }
        }
        assert_eq!(BarFormat::parse("%H:%M | week %V"), None);
    }

    #[test]
    fn a_typed_time_has_to_be_one() {
        let typed = typed_time(" 2026-01-05", "14:05 ");
        assert_eq!(typed.as_deref(), Some("2026-01-05 14:05:00"));
        for (date, time) in [
            ("2026-13-05", "14:05"),
            ("2026-01-05", "24:00"),
            ("26-1-5", "14:05"),
            ("--help", "14:05"),
            ("2026-01-05", ""),
        ] {
            assert_eq!(typed_time(date, time), None, "{date} {time}");
        }
    }

    #[test]
    fn the_formats_reach_both_files_and_keep_the_rest() {
        let home = std::env::temp_dir().join(format!("tess-settings-time-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let config = home.join(".config/tessos");
        let read = |name: &str| std::fs::read_to_string(config.join(name)).unwrap_or_default();
        // Without a bar.conf the bar keeps the modules it has by default.
        let formats = read_formats(&home).expect("no files");
        assert_eq!(formats.wallpaper, None);
        save_formats(&home, &formats.with_hours(true)).expect("saves");
        assert!(
            tess_bar::parse(&read("bar.conf"))
                .0
                .bars
                .contains_key("bar")
        );
        assert!(read("bar.conf").contains("%-I:%M %p"));
        assert_eq!(read("shell.conf"), "");

        let own = "# mine\n[bar]\nedge = top\n\n[module.clock]\non_click = foo\n";
        write(&config.join("bar.conf"), own).expect("bar.conf");
        write(&config.join("shell.conf"), "[clock]\nstyle = plain\n").expect("shell.conf");
        let formats = read_formats(&home).expect("files").with_hours(true);
        save_formats(&home, &formats).expect("saves");
        assert_eq!(read_formats(&home), Ok(formats));
        assert!(read("bar.conf").starts_with(own.trim_end()));
        assert!(read("shell.conf").starts_with("[clock]\nstyle = plain\ntime = %-I:%M %p"));
        std::fs::remove_dir_all(&home).expect("cleans up");
    }
}
