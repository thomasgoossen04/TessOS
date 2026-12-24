//! Hybrid graphics: which of a computer's two cards each program uses. Launchers call [`prepare`]
//! on the command of an app before they start it; the `tess-gpu` command does the same for any
//! program. See `docs/gpu/index.md`. [`prepare`] also gives X11 programs their scale.

mod cards;
mod config;
mod x11;

use std::path::Path;
use std::process::Command;

pub use cards::{Card, DEVICES, Kind, cards_in};
pub use config::{Choice, Config, app_id, user_file};
pub use x11::{dpi, set_x11_scale, whole_scale, x11_environment, x11_scale};

/// The two cards to choose between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub integrated: Card,
    pub dedicated: Card,
}

/// The pair among `cards`, or nothing on a computer without one of each. The config's addresses
/// come before what the cards seem to be.
pub fn pair(cards: &[Card], config: &Config) -> Option<Pair> {
    let find = |slot: &Option<String>| {
        slot.as_ref()
            .and_then(|slot| cards.iter().find(|card| card.slot == *slot))
    };
    let other = |kind: Kind, taken: Option<&Card>| {
        cards
            .iter()
            .filter(|card| card.kind == kind && Some(*card) != taken)
            // NVIDIA's is the stronger one beside another maker's.
            .min_by_key(|card| !card.nvidia_driver())
    };
    let chosen_integrated = find(&config.integrated);
    let chosen_dedicated = find(&config.dedicated);
    let integrated = chosen_integrated.or_else(|| other(Kind::Integrated, chosen_dedicated))?;
    let dedicated = chosen_dedicated.or_else(|| other(Kind::Dedicated, chosen_integrated))?;
    (integrated != dedicated).then(|| Pair {
        integrated: integrated.clone(),
        dedicated: dedicated.clone(),
    })
}

/// The pair of this computer.
pub fn here(config: &Config) -> Option<Pair> {
    pair(&cards_in(Path::new(DEVICES)), config)
}

const PRIME: &str = "__NV_PRIME_RENDER_OFFLOAD";
const GLX: &str = "__GLX_VENDOR_LIBRARY_NAME";
const OPTIMUS: &str = "__VK_LAYER_NV_optimus";
const DRI: &str = "DRI_PRIME";
const MESA_VK: &str = "MESA_VK_DEVICE_SELECT";
const EGL: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
const MESA_EGL: &str = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";

/// The environment that puts a program on a card: each variable with its value, or nothing to take
/// it away. All of them are named for either card, so that a program started by one on the other
/// card ends up where it is meant to. `Auto` changes nothing.
pub fn environment(pair: &Pair, choice: Choice) -> Vec<(&'static str, Option<String>)> {
    let card = match choice {
        Choice::Auto => return Vec::new(),
        Choice::Integrated => &pair.integrated,
        Choice::Dedicated => &pair.dedicated,
    };
    let nvidia_present = pair.integrated.nvidia_driver() || pair.dedicated.nvidia_driver();
    if card.nvidia_driver() {
        return vec![
            (PRIME, Some("1".into())),
            (GLX, Some("nvidia".into())),
            (OPTIMUS, Some("NVIDIA_only".into())),
            (DRI, None),
            (MESA_VK, None),
            (EGL, None),
        ];
    }
    let address = card.slot.replace([':', '.'], "_");
    vec![
        (PRIME, None),
        (GLX, nvidia_present.then(|| "mesa".into())),
        (OPTIMUS, nvidia_present.then(|| "non_NVIDIA_only".into())),
        (DRI, Some(format!("pci-{address}"))),
        // The `!` hides the other cards from Vulkan programs, which otherwise pick for themselves.
        (MESA_VK, Some(format!("{}:{}!", card.vendor, card.device))),
        (EGL, nvidia_present.then(|| MESA_EGL.into())),
    ]
}

/// Puts `command` on the card of `choice`.
pub fn apply(command: &mut Command, pair: &Pair, choice: Choice) {
    for (name, value) in environment(pair, choice) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// Puts the command that starts the app `id` on the card the owner's choices give it. `demanding`
/// is what [`demanding`] says of its `.desktop` file. A computer with one card has nothing to choose.
/// Also tells the app the scale of X11 programs.
pub fn prepare(command: &mut Command, id: &str, demanding: bool) {
    let config = Config::load();
    let choice = config.choice(id, demanding);
    if choice != Choice::Auto
        && let Some(pair) = here(&config)
    {
        apply(command, &pair, choice);
    }
    if let Some(scale) = x11_scale() {
        command.envs(x11_environment(scale));
    }
}

/// Whether the text of a `.desktop` file is that of a game or of a program that asks for the
/// dedicated card.
pub fn demanding(desktop: &str) -> bool {
    desktop
        .lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .any(|(key, value)| match key.trim() {
            "Categories" => value.trim().split(';').any(|category| category == "Game"),
            "PrefersNonDefaultGPU" | "X-KDE-RunOnDiscreteGpu" => value.trim() == "true",
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cards::tests::card;

    fn amd_and_nvidia() -> Vec<Card> {
        vec![
            card("0000:01:00.0", "10de", "nvidia", Kind::Dedicated),
            card("0000:65:00.0", "1002", "amdgpu", Kind::Integrated),
        ]
    }

    fn value<'a>(env: &'a [(&str, Option<String>)], name: &str) -> Option<&'a str> {
        env.iter().find(|(n, _)| *n == name)?.1.as_deref()
    }

    #[test]
    fn a_pair_needs_one_card_of_each_kind() {
        let mut cards = amd_and_nvidia();
        let config = Config::default();
        let found = pair(&cards, &config).expect("a pair");
        assert_eq!(found.dedicated.slot, "0000:01:00.0");
        assert_eq!(found.integrated.slot, "0000:65:00.0");
        assert_eq!(pair(&cards[..1], &config), None);
        // Two cards of their own, until the owner says which to take as the lesser one.
        cards[1].kind = Kind::Dedicated;
        assert_eq!(pair(&cards, &config), None);
        let chosen = Config {
            integrated: Some("0000:65:00.0".into()),
            ..Config::default()
        };
        let found = pair(&cards, &chosen).expect("a pair");
        assert_eq!(found.dedicated.slot, "0000:01:00.0");
    }

    #[test]
    fn each_card_has_its_environment() {
        let pair = pair(&amd_and_nvidia(), &Config::default()).expect("a pair");
        let dedicated = environment(&pair, Choice::Dedicated);
        assert_eq!(value(&dedicated, PRIME), Some("1"));
        assert_eq!(value(&dedicated, OPTIMUS), Some("NVIDIA_only"));
        assert_eq!(value(&dedicated, DRI), None);
        let integrated = environment(&pair, Choice::Integrated);
        assert_eq!(value(&integrated, DRI), Some("pci-0000_65_00_0"));
        assert_eq!(value(&integrated, MESA_VK), Some("1002:13c0!"));
        assert_eq!(value(&integrated, PRIME), None);
        assert_eq!(value(&integrated, GLX), Some("mesa"));
        assert!(environment(&pair, Choice::Auto).is_empty());
        let names = |env: &[(&'static str, Option<String>)]| {
            let mut names: Vec<_> = env.iter().map(|(name, _)| *name).collect();
            names.sort_unstable();
            names
        };
        assert_eq!(names(&dedicated), names(&integrated));
    }

    #[test]
    fn games_and_programs_that_ask_are_demanding() {
        let entry = |line: &str| format!("[Desktop Entry]\nName=A\n{line}\n");
        assert!(demanding(&entry("Categories=Network;Game;")));
        assert!(demanding(&entry("PrefersNonDefaultGPU=true")));
        assert!(!demanding(&entry("Categories=GameTool;")));
        assert!(!demanding(
            "[Desktop Entry]\n[Desktop Action a]\nCategories=Game;\n"
        ));
    }
}
