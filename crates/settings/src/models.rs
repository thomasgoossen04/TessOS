//! The list the AI page offers local models from: those of llama.cpp and, once Strata is installed,
//! Strata's catalog. Models are grouped by family, one family open at a time, and only those that
//! suit this computer show unless the owner asks for all.

use g1::uic::tr;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, ElementId, TextField, Visual, column, div, row};
use g1::uic::{
    Size, Tone, UiIcon, Variant, badge, btn, current_theme, search_input, segmented, settings_row,
    settings_section, ui_icon_muted,
};
use tess_strata::{Catalog, Choice, Model, llama_models};

use crate::work::{Job, Work};

/// How many models of a family show before **Show all**.
const FIRST: usize = 5;

/// What the list needs to know of the computer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Computer<'a> {
    pub(crate) ram_gb: f64,
    pub(crate) chosen: Option<&'a Choice>,
    /// Strata is installed for the owner.
    pub(crate) strata: bool,
    /// The service is installing Strata.
    pub(crate) installing: bool,
    /// A change is being applied, so none can be started.
    pub(crate) busy: bool,
}

impl Computer<'_> {
    fn runs(&self, model: &Model) -> bool {
        self.chosen
            .is_some_and(|c| c.family == model.family && c.model == model.model)
    }

    /// Whether `model` runs well here: Strata's own verdict, or enough memory for llama.cpp's.
    fn suits(&self, model: &Model) -> bool {
        if model.family == tess_strata::SMALL {
            self.ram_gb <= 0.0 || model.ram_gb <= self.ram_gb + 0.5
        } else {
            model.words == "fits"
        }
    }
}

/// The models of one family that are on show.
struct Group<'a> {
    title: String,
    models: Vec<&'a Model>,
}

pub(crate) struct Picker {
    catalog: Option<Catalog>,
    job: Option<Receiver<Result<Catalog, String>>>,
    error: Option<String>,
    pub(crate) search: TextField,
    /// Models that don't suit this computer show too.
    everything: bool,
    /// The title of the open family.
    open: Option<String>,
    /// The open family shows all its models.
    whole: bool,
}

impl Picker {
    pub(crate) fn new() -> Picker {
        Picker {
            catalog: None,
            job: None,
            error: None,
            search: TextField::default(),
            everything: false,
            open: None,
            whole: false,
        }
    }

    pub(crate) fn poll(&mut self) {
        match self.job.poll() {
            Some(Ok(catalog)) => self.catalog = Some(catalog),
            Some(Err(e)) => self.error = Some(e),
            None => {}
        }
    }

    /// Reads Strata's list, which installs Strata first if it is missing.
    fn load(&mut self, work: &Work) {
        self.error = None;
        match work.home.clone() {
            Some(home) => self.job = Some(work.spawn(move || tess_strata::catalog(&home))),
            None => self.catalog = Some(sample()),
        }
    }

    /// `choice` in words: its family and its size, as far as the lists know it.
    pub(crate) fn name_of(&self, choice: &Choice) -> String {
        if choice.small() {
            return choice.model.clone();
        }
        let strata = self.catalog.iter().flat_map(|c| &c.models);
        let family = strata
            .into_iter()
            .find(|m| m.family == choice.family)
            .map_or_else(|| choice.family.clone(), |m| family_title(&m.title));
        format!("{family} · {}", choice.model)
    }

    /// The list, and the model whose **Use** was clicked.
    pub(crate) fn render(&mut self, work: &Work, computer: Computer) -> (Element, Option<Model>) {
        if computer.strata && self.catalog.is_none() && self.job.is_none() && self.error.is_none() {
            self.load(work);
        }
        let mut models = llama_models();
        models.extend(self.catalog.iter().flat_map(|c| c.models.iter().cloned()));

        let query = self.search.text.trim().to_owned();
        let found: Vec<&Model> = models.iter().filter(|m| matches(m, &query)).collect();
        let shown: Vec<&Model> = found
            .iter()
            .copied()
            .filter(|m| self.everything || computer.suits(m) || computer.runs(m))
            .collect();
        let hidden = found.len() - shown.len();

        let mut rows = vec![self.filters()];
        let mut picked = None;
        for group in groups(&shown) {
            self.family(&group, !query.is_empty(), computer, &mut rows, &mut picked);
        }
        if shown.is_empty() {
            let hint = if hidden > 0 {
                tr!(
                    "{hidden} that need a stronger computer are under All.",
                    hidden = hidden
                )
            } else if self.catalog.is_none() {
                tr!("Strata's models can be searched once its list is loaded.")
            } else {
                tr!("Try a shorter name.")
            };
            rows.push(settings_row(&tr!("No model matches"), &hint, div()));
        }
        rows.extend(self.strata_row(work, computer));
        let list = settings_section(
            &tr!("Choose a model"),
            &tr!("The model is downloaded once you choose it, and replaces the one in use."),
            rows,
        );
        (list, picked)
    }

    fn filters(&mut self) -> Element {
        self.search.placeholder = tr!("Search models, such as Qwen 4");
        let search = search_input("ai-model-search", &mut self.search, "").grow(1.0);
        let which = segmented(
            "ai-model-filter",
            &[&tr!("Fits this computer"), &tr!("All")],
            usize::from(self.everything),
        );
        if let Some(index) = which.selected() {
            self.everything = index == 1;
        }
        let t = current_theme();
        row()
            .padding_xy(t.dense(16.0), t.dense(12.0))
            .gap(12.0)
            .align_center()
            .child(search)
            .child(which.shrink(0.0))
    }

    /// The row that opens a family and, while it is open or searched, its models.
    fn family(
        &mut self,
        group: &Group,
        searching: bool,
        computer: Computer,
        rows: &mut Vec<Element>,
        picked: &mut Option<Model>,
    ) {
        let t = current_theme();
        let open = searching || self.open.as_ref() == Some(&group.title);
        let mut end = row().gap(8.0).align_center();
        if group.models.iter().any(|m| computer.runs(m)) {
            end = end.child(badge(&tr!("In use"), Tone::Success));
        }
        let glyph = if open {
            UiIcon::ChevronDown
        } else {
            UiIcon::ChevronRight
        };
        if !searching {
            end = end.child(ui_icon_muted(glyph, 16.0));
        }
        let line = settings_row(&group.title, &summary(&group.models), end).full_width();
        if searching {
            rows.push(line);
        } else {
            let header = row()
                .id(ElementId::new(&format!("ai-family {}", group.title)))
                .hover(Visual::background(t.palette.field))
                .focusable()
                .child(line);
            if header.clicked() {
                self.open = (!open).then(|| group.title.clone());
                self.whole = false;
            }
            rows.push(header);
        }
        if !open {
            return;
        }

        let whole = self.whole || searching || group.models.len() <= FIRST + 1;
        let count = if whole { group.models.len() } else { FIRST };
        let mut list = column();
        for (index, model) in group.models.iter().enumerate() {
            if index >= count && !computer.runs(model) {
                continue;
            }
            list = list.child(model_row(model, computer, picked));
        }
        if !whole {
            let all = btn(
                &tr!("Show all {n}", n = group.models.len()),
                Variant::Ghost,
                Size::Sm,
            )
            .id("ai-family-all");
            if all.clicked() {
                self.whole = true;
            }
            list = list.child(row().padding_xy(t.dense(16.0), t.dense(8.0)).child(all));
        }
        rows.push(row().child(div().width(16.0)).child(list.grow(1.0)));
    }

    /// Offers to load Strata's models, or says how that goes.
    fn strata_row(&mut self, work: &Work, computer: Computer) -> Option<Element> {
        if self.job.is_some() || (computer.installing && self.catalog.is_none()) {
            let hint = if computer.strata {
                tr!("Reading its list of models…")
            } else {
                tr!("Installing Strata, about 90 MB…")
            };
            return Some(settings_row(
                &tr!("Strata"),
                &hint,
                badge(&tr!("Loading"), Tone::Warning),
            ));
        }
        if let Some(catalog) = &self.catalog {
            return (!catalog.gpu).then(|| {
                settings_row(
                    &tr!("Strata found no graphics card it can use"),
                    &tr!("Its models need a supported NVIDIA, AMD or Intel card."),
                    badge(&tr!("Not supported"), Tone::Warning),
                )
            });
        }
        let (title, hint, text) = match &self.error {
            Some(e) => (
                tr!("Strata's models could not be loaded"),
                e.clone(),
                tr!("Try again"),
            ),
            None => (
                tr!("More models with Strata"),
                tr!(
                    "Larger models that make full use of the graphics card, such as Qwen 4. This \
                 installs Strata in your home folder, a download of about 90 MB."
                ),
                tr!("Show them"),
            ),
        };
        let load = btn(&text, Variant::Secondary, Size::Sm).id("ai-strata-load");
        let line = settings_row(&title, &hint, load.clone());
        if load.clicked() {
            self.load(work);
        }
        Some(line)
    }
}

fn model_row(model: &Model, computer: Computer, picked: &mut Option<Model>) -> Element {
    let mut end = row().gap(8.0).align_center();
    if model.recommended {
        end = end.child(badge(&tr!("Recommended"), Tone::Accent));
    }
    if !computer.suits(model) {
        end = end.child(badge(&tr!("Slow here"), Tone::Warning));
    }
    if computer.runs(model) {
        end = end.child(badge(&tr!("In use"), Tone::Success));
    } else {
        let choose = btn(&tr!("Use"), Variant::Secondary, Size::Sm).id(ElementId::new(&format!(
            "ai-use {} {}",
            model.family, model.model
        )));
        if choose.clicked() && !computer.busy {
            *picked = Some(model.clone());
        }
        end = end.child(choose);
    }
    settings_row(&model.model, &detail(model), end)
}

/// What a model costs, then what it is: `28 GB download, 19 GB of memory. The smallest build.`
fn detail(model: &Model) -> String {
    let memory = if model.ram_gb >= 1.0 {
        tr!(
            ", {size} GB of memory",
            size = format!("{:.0}", model.ram_gb)
        )
    } else {
        String::new()
    };
    tr!(
        "{download_gb} GB download{memory}. {about}",
        download_gb = gb(model.download_gb),
        memory = memory,
        about = sentence(&model.about)
    )
}

fn gb(size: f64) -> String {
    if size < 10.0 {
        format!("{size:.1}")
    } else {
        format!("{size:.0}")
    }
}

/// `text` with a capital at the start and a full stop at the end.
fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let stop = if text.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{}{}{stop}", first.to_uppercase(), chars.as_str())
}

/// Strata's title without a maker the name repeats: `Qwen4-35B-A3B` of `Qwen Qwen4-35B-A3B`.
fn family_title(title: &str) -> String {
    match title.split_once(' ') {
        Some((maker, name)) if name.starts_with(maker) => name.to_owned(),
        _ => title.to_owned(),
    }
}

/// `4 models, 28 to 65 GB`.
fn summary(models: &[&Model]) -> String {
    let sizes = models.iter().map(|m| m.download_gb);
    let least = gb(sizes.clone().fold(f64::INFINITY, f64::min));
    let most = gb(sizes.fold(0.0, f64::max));
    let count = match models.len() {
        1 => tr!("1 model"),
        n => tr!("{n} models", n = n),
    };
    if least == most {
        tr!("{count}, {least} GB", count = count, least = least)
    } else {
        tr!(
            "{count}, {least} to {most} GB",
            count = count,
            least = least,
            most = most
        )
    }
}

/// `models` by family, in the order the lists have them.
fn groups<'a>(models: &[&'a Model]) -> Vec<Group<'a>> {
    let mut groups: Vec<Group> = Vec::new();
    for model in models {
        let title = family_title(&model.title);
        match groups.iter_mut().find(|g| g.title == title) {
            Some(group) => group.models.push(model),
            None => groups.push(Group {
                title,
                models: vec![model],
            }),
        }
    }
    groups
}

/// Whether every word of `query` is in the model's names, however they are spaced: `qwen 4` finds
/// `Qwen4-35B-A3B`, and not a `Qwen3.6` with a 4 elsewhere.
fn matches(model: &Model, query: &str) -> bool {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let names = plain(&format!("{} {}", model.title, model.model));
    if names.contains(&plain(query)) {
        return true;
    }
    // A lone digit is in nearly every name, so words count apart only when they say more.
    query
        .split_whitespace()
        .map(plain)
        .all(|word| word.chars().count() > 1 && names.contains(&word))
}

/// What simulation shows of Strata's list.
fn sample() -> Catalog {
    let model =
        |family: &str, title: &str, model: &str, about: &str, size: f64, fits: bool| Model {
            family: family.into(),
            title: title.into(),
            model: model.into(),
            name: format!("{family}-{}", model.to_lowercase()),
            about: about.into(),
            download_gb: size,
            ram_gb: 19.0,
            words: if fits { "fits" } else { "may run slower" }.into(),
            recommended: model == "IQ2_XS",
        };
    let qwen = |name, about, size, fits| {
        model(
            "qwen4-35b-a3b",
            &tr!("Qwen Qwen4-35B-A3B"),
            name,
            about,
            size,
            fits,
        )
    };
    Catalog {
        gpu: true,
        models: vec![
            model(
                "swift",
                &tr!("Swift 1.5"),
                "IQ2_XS",
                "2-bit i-quant, a little better quality, close in speed",
                68.0,
                true,
            ),
            qwen(
                &tr!("Compact"),
                "the smallest build: for a 12 to 16 GB graphics card, or a Mac or PC with limited \
                 memory",
                28.1,
                true,
            ),
            qwen(
                &tr!("Balanced"),
                "the middle build: for a 24 GB graphics card",
                37.7,
                true,
            ),
            qwen(
                &tr!("Ultra"),
                "the best quality: for a card of 32 GB or more",
                40.5,
                true,
            ),
            qwen(
                "UD-Q4_K_XL",
                &tr!("Unsloth's UD-Q4_K_XL GGUF of the model"),
                38.9,
                true,
            ),
            qwen(
                "UD-IQ4_XS",
                &tr!("Unsloth's UD-IQ4_XS GGUF of the model"),
                34.7,
                true,
            ),
            qwen(
                "UD-IQ3_XXS",
                &tr!("Unsloth's UD-IQ3_XXS GGUF of the model"),
                31.4,
                true,
            ),
            qwen(
                "UD-Q5_K_XL",
                &tr!("Unsloth's UD-Q5_K_XL GGUF of the model"),
                45.8,
                true,
            ),
            qwen(
                "UD-Q8_K_XL",
                &tr!("Unsloth's UD-Q8_K_XL GGUF of the model"),
                64.9,
                false,
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Computer = Computer {
        ram_gb: 30.0,
        chosen: None,
        strata: true,
        installing: false,
        busy: false,
    };

    fn find(name: &str) -> Model {
        let mut models = llama_models();
        models.extend(sample().models);
        let found = models.into_iter().find(|m| m.model == name);
        found.unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn a_search_finds_names_however_they_are_spaced() {
        for query in ["", "qwen 4", "Qwen4", "qwen4 compact", "compact"] {
            assert!(matches(&find("Compact"), query), "{query}");
        }
        assert!(!matches(&find("Compact"), "gemma"));
        assert!(!matches(&find("Qwen3.5-4B"), "qwen 4"));
    }

    #[test]
    fn only_what_suits_the_computer_counts_as_fitting() {
        assert!(HERE.suits(&find("Compact")) && !HERE.suits(&find("UD-Q8_K_XL")));
        assert!(HERE.suits(&find("Gemma-4-26B-A4B")) && !HERE.suits(&find("Qwen3.6-35B-A3B")));
    }

    #[test]
    fn a_model_is_described_in_a_line() {
        assert_eq!(
            detail(&find("Balanced")),
            "38 GB download, 19 GB of memory. The middle build: for a 24 GB graphics card."
        );
        let models = sample().models;
        let shown: Vec<&Model> = models.iter().collect();
        let groups = groups(&shown);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].title, "Qwen4-35B-A3B");
        assert_eq!(summary(&groups[1].models), "8 models, 28 to 65 GB");
        assert_eq!(summary(&groups[0].models), "1 model, 68 GB");
    }

    #[test]
    fn the_chosen_model_is_named_before_and_after_the_list_is_there() {
        let mut picker = Picker::new();
        let choice = find("Compact").choice();
        assert_eq!(picker.name_of(&choice), "qwen4-35b-a3b · Compact");
        picker.catalog = Some(sample());
        assert_eq!(picker.name_of(&choice), "Qwen4-35B-A3B · Compact");
        assert_eq!(picker.name_of(&find("Qwen3.5-4B").choice()), "Qwen3.5-4B");
    }
}
