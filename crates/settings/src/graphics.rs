//! The Graphics page of a computer with two graphics cards: which card each app uses
//! (`tess_gpu`), and what keeps the dedicated one from sleeping.

use crate::words::in_language;
use g1::uic::tr;
use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, TextField, column, row};
use g1::uic::{
    Tone, btn_outline, callout, muted, segmented, select_scrolling, settings_row, settings_section,
    text_field,
};
use tess_files::apps;
use tess_gpu::{Card, Choice, Config, DEVICES, Kind, Pair};

use crate::view::{MENU_ROWS, switch};
use crate::work::{Job, Work};

const MODES: [&str; 3] = ["Automatic", "Battery saver", "Performance"];
const CHOICES: [&str; 3] = ["Automatic", "Integrated", "Dedicated"];
/// The most apps listed at once; the search finds the others.
const LISTED: usize = 40;

#[derive(Debug, Clone)]
struct CardInfo {
    card: Card,
    name: String,
    awake: Option<bool>,
}

#[derive(Debug, Clone)]
struct AppInfo {
    id: String,
    name: String,
    demanding: bool,
}

struct Snapshot {
    cards: Vec<CardInfo>,
    /// The programs that have the dedicated card open.
    users: Vec<String>,
    apps: Vec<AppInfo>,
    config: Result<Config, String>,
}

fn pair_of(cards: &[CardInfo], config: &Config) -> Option<Pair> {
    let cards: Vec<Card> = cards.iter().map(|info| info.card.clone()).collect();
    tess_gpu::pair(&cards, config)
}

fn read(path: &Path) -> Snapshot {
    let config = Config::read(path);
    let cards: Vec<CardInfo> = tess_gpu::cards_in(Path::new(DEVICES))
        .into_iter()
        .map(|card| CardInfo {
            name: card.name(),
            awake: card.awake(),
            card,
        })
        .collect();
    let users = config
        .as_ref()
        .ok()
        .and_then(|config| pair_of(&cards, config))
        .map(|pair| pair.dedicated.users())
        .unwrap_or_default();
    let apps = apps::all()
        .into_iter()
        .filter(apps::App::listed)
        .map(|app| AppInfo {
            id: tess_gpu::app_id(&app.id).to_owned(),
            demanding: app.demanding,
            name: app.name,
        })
        .collect();
    Snapshot {
        cards,
        users,
        apps,
        config,
    }
}

fn sample() -> Snapshot {
    let card = |slot: &str, vendor: &str, driver: &str, kind, name: &str, awake| CardInfo {
        card: Card {
            slot: slot.into(),
            vendor: vendor.into(),
            device: "0000".into(),
            driver: driver.into(),
            kind,
        },
        name: name.into(),
        awake: Some(awake),
    };
    let app = |id: &str, name: &str, demanding| AppInfo {
        id: id.into(),
        name: name.into(),
        demanding,
    };
    Snapshot {
        cards: vec![
            card(
                "0000:00:02.0",
                "8086",
                "i915",
                Kind::Integrated,
                &tr!("Intel Iris Xe Graphics"),
                true,
            ),
            card(
                "0000:01:00.0",
                "10de",
                "nvidia",
                Kind::Dedicated,
                &tr!("NVIDIA GeForce RTX 4060"),
                false,
            ),
        ],
        users: Vec::new(),
        apps: vec![
            app("blender", &tr!("Blender"), false),
            app("firefox", &tr!("Firefox"), false),
            app("steam", &tr!("Steam"), true),
        ],
        config: Ok(Config::default()),
    }
}

pub(crate) struct GraphicsPage {
    snapshot: Option<Snapshot>,
    reading: Option<Receiver<Snapshot>>,
    search: TextField,
    /// Whether the menus of the integrated and the dedicated card are open.
    open: [bool; 2],
    error: String,
}

impl GraphicsPage {
    pub(crate) fn new() -> GraphicsPage {
        GraphicsPage {
            snapshot: None,
            reading: None,
            search: TextField::default(),
            open: [false; 2],
            error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.snapshot.get_or_insert_with(sample);
        } else if self.reading.is_none()
            && let Some(path) = tess_gpu::user_file()
        {
            self.reading = Some(work.spawn(move || read(&path)));
        }
    }

    pub(crate) fn poll(&mut self) {
        if let Some(snapshot) = self.reading.poll() {
            self.snapshot = Some(snapshot);
        }
    }

    #[cfg(test)]
    pub(crate) fn mode(&self) -> Option<Choice> {
        Some(self.snapshot.as_ref()?.config.as_ref().ok()?.mode)
    }

    /// Keeps `config` and writes it, which is quick enough for the thread that draws.
    fn save(&mut self, work: &Work, config: Config) {
        self.error.clear();
        if !work.simulated()
            && let Some(path) = tess_gpu::user_file()
            && let Err(e) = config.save(&path)
        {
            self.error = e;
            return;
        }
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.config = Ok(config);
        }
    }

    pub(crate) fn render(&mut self, work: &Work) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Graphics"), &self.error, Tone::Danger));
        }
        let Some(snapshot) = &self.snapshot else {
            return page.child(muted(&tr!("Looking for graphics cards…")));
        };
        let config = match &snapshot.config {
            Ok(config) => config.clone(),
            // Saving would replace what couldn't be read.
            Err(e) => return page.child(callout(&tr!("Your choices"), e, Tone::Danger)),
        };
        let pair = pair_of(&snapshot.cards, &config);
        let cards: Vec<CardInfo> = snapshot.cards.clone();
        let users = snapshot.users.join(", ");
        let apps = snapshot.apps.clone();
        let mut new = config.clone();

        page = page.child(self.cards(work, &cards, pair.as_ref(), &mut new));
        if let Some(pair) = &pair {
            page = page
                .child(mode(&mut new))
                .child(self.apps(&apps, &mut new))
                .child(settings_section(
                    &tr!("One game in Steam"),
                    &tr!("Steam gives its games the card it runs on. For one game, set its launch options."),
                    vec![
                        settings_row(
                            &tr!("Dedicated card"),
                            "",
                            muted(&tr!("tess-gpu run -- %command%")),
                        ),
                        settings_row(
                            &tr!("Integrated card"),
                            "",
                            muted(&tr!("tess-gpu run --integrated -- %command%")),
                        ),
                    ],
                ));
            let awake = cards
                .iter()
                .any(|info| info.card == pair.dedicated && info.awake == Some(true));
            if awake && !users.is_empty() {
                page = page.child(settings_section(
                    &tr!("Awake"),
                    &tr!("A dedicated card that nothing has open can sleep and save power."),
                    vec![settings_row(&tr!("Open in"), &users, muted(""))],
                ));
            }
        }
        if new != config {
            self.save(work, new);
        }
        page
    }

    fn cards(
        &mut self,
        work: &Work,
        cards: &[CardInfo],
        pair: Option<&Pair>,
        config: &mut Config,
    ) -> Element {
        let mut rows: Vec<Element> = cards
            .iter()
            .map(|info| {
                let power = match info.awake {
                    Some(true) => tr!("Awake"),
                    Some(false) => tr!("Asleep"),
                    None => String::new(),
                };
                let driver = &info.card.driver;
                let hint = match pair {
                    Some(pair) if pair.integrated == info.card => {
                        tr!("Integrated, driver {driver}", driver = driver)
                    }
                    Some(pair) if pair.dedicated == info.card => {
                        tr!("Dedicated, driver {driver}", driver = driver)
                    }
                    _ => tr!("driver {driver}", driver = driver),
                };
                settings_row(&info.name, &hint, muted(&power))
            })
            .collect();
        if cards.len() < 2 {
            rows.push(settings_row(
                &tr!("One graphics card"),
                &tr!("Every app uses it, so there is nothing to choose."),
                muted(""),
            ));
        } else {
            let automatic = tr!("Automatic");
            let names: Vec<&str> = std::iter::once(automatic.as_str())
                .chain(cards.iter().map(|info| info.name.as_str()))
                .collect();
            let [first, second] = &mut self.open;
            for (id, title, slot, open) in [
                (
                    "gpu-integrated",
                    tr!("Integrated card"),
                    &mut config.integrated,
                    first,
                ),
                (
                    "gpu-dedicated",
                    tr!("Dedicated card"),
                    &mut config.dedicated,
                    second,
                ),
            ] {
                let at = slot
                    .as_ref()
                    .and_then(|slot| cards.iter().position(|info| info.card.slot == *slot));
                let mut index = at.map_or(0, |at| at + 1);
                let menu = select_scrolling(id, &names, &mut index, open, MENU_ROWS).width(240.0);
                if menu.changed() {
                    *slot = index.checked_sub(1).map(|at| cards[at].card.slot.clone());
                }
                rows.push(settings_row(&title, "", menu));
            }
        }
        let again = btn_outline(&tr!("Look again"));
        if again.clicked() {
            self.refresh(work);
        }
        column()
            .gap(10.0)
            .child(settings_section(&tr!("Cards"), "", rows))
            .child(row().child(again))
    }

    fn apps(&mut self, apps: &[AppInfo], config: &mut Config) -> Element {
        self.search.placeholder = tr!("Search apps");
        let field = text_field(&mut self.search).width(240.0);
        let query = self.search.text.trim().to_lowercase();
        let mut found: Vec<&AppInfo> = apps
            .iter()
            .filter(|app| app.name.to_lowercase().contains(&query))
            .collect();
        // Those with a choice first, then those that ask for the dedicated card.
        found.sort_by_key(|app| (config.of(&app.id) == Choice::Auto, !app.demanding));
        let left = found.len().saturating_sub(LISTED);
        let mut rows = vec![settings_row(&tr!("Find an app"), "", field)];
        for app in found.into_iter().take(LISTED) {
            let own = config.of(&app.id);
            let active = Choice::ALL.iter().position(|c| *c == own).unwrap_or(0);
            let control = segmented(
                &format!("gpu-app-{}", app.id),
                &CHOICES.map(in_language).each_ref().map(String::as_str),
                active,
            );
            if let Some(picked) = control.selected() {
                config.set(&app.id, Choice::ALL[picked]);
            }
            let hint = match config.choice(&app.id, app.demanding) {
                Choice::Auto => "",
                Choice::Integrated => &tr!("Starts on the integrated card"),
                Choice::Dedicated => &tr!("Starts on the dedicated card"),
            };
            rows.push(settings_row(&app.name, hint, control));
        }
        if left > 0 {
            rows.push(settings_row(
                &tr!("{left} more", left = left),
                &tr!("Search to find them."),
                muted(""),
            ));
        }
        settings_section(
            &tr!("Apps"),
            &tr!("Used when an app starts; one that is open already stays where it is."),
            rows,
        )
    }
}

fn mode(config: &mut Config) -> Element {
    let active = Choice::ALL
        .iter()
        .position(|c| *c == config.mode)
        .unwrap_or(0);
    let control = segmented(
        "gpu-mode",
        &MODES.map(in_language).each_ref().map(String::as_str),
        active,
    );
    if let Some(picked) = control.selected() {
        config.mode = Choice::ALL[picked];
    }
    let hint = match config.mode {
        Choice::Auto => tr!("Each app goes by its choice below."),
        Choice::Integrated => tr!("Everything starts on the integrated card."),
        Choice::Dedicated => tr!("Everything starts on the dedicated card."),
    };
    let mut rows = vec![settings_row(&tr!("Mode"), &hint, control)];
    if config.mode == Choice::Auto {
        rows.push(settings_row(
            &tr!("Games on the dedicated card"),
            &tr!("Games, Steam and apps that ask for it, unless you choose otherwise."),
            switch("gpu-games", &mut config.games),
        ));
    }
    settings_section(&tr!("Which card"), "", rows)
}
