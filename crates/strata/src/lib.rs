//! The model this computer serves: the ones llama.cpp runs, installing Strata's Terminal, reading
//! its model list, and the model the owner chose.

pub mod games;
pub mod status;

use g1::llm::DeJson;
use std::os::unix::fs::chown;
use std::path::Path;
use std::process::{Command, Stdio};

/// The model the installed system serves.
pub const CHOICE: &str = "/etc/tessos/strata.conf";
/// Where Strata keeps the model files, in the store of `tess-models`.
pub const DATA: &str = "/var/lib/tessos/models/strata";
pub const PORT: u16 = 8080;
/// The family of the models `llama-server` runs; every other family is Strata's.
pub const SMALL: &str = "llama";
/// Where llama.cpp keeps the model files, in the store of `tess-models`.
const SMALL_DATA: &str = "/var/lib/tessos/models/llama.cpp";
const INSTALLER: &str = "https://github.com/Niko1221/Strata/releases/latest/download/install.sh";
/// The user the live system runs the downloaded installer as.
const NOBODY: u32 = 65534;

/// A model as Strata's command line names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub family: String,
    pub model: String,
    /// The size of the download, or 0 where it is not known.
    pub download_gb: u32,
}

impl Choice {
    /// Both parts become single arguments of `strata launch`.
    pub fn check(&self) -> Result<(), &'static str> {
        let word = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_alphanumeric())
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        if word(&self.family) && word(&self.model) {
            Ok(())
        } else {
            Err("Strata's model names hold letters, digits, dots, dashes and underscores.")
        }
    }

    pub fn small(&self) -> bool {
        self.family == SMALL
    }

    /// The folder its files are downloaded to.
    pub fn data(&self) -> &'static str {
        if self.small() { SMALL_DATA } else { DATA }
    }

    pub fn file(&self) -> String {
        format!(
            "family={}\nmodel={}\ndownload_gb={}\n",
            self.family, self.model, self.download_gb
        )
    }

    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let mut lines = text.lines();
        let mut value = |key| {
            lines
                .next()
                .and_then(|line| line.strip_prefix(key))
                .map(str::to_owned)
                .ok_or("The chosen model is not written as family and model.")
        };
        let choice = Self {
            family: value("family=")?,
            model: value("model=")?,
            download_gb: value("download_gb=")
                .ok()
                .and_then(|size| size.parse().ok())
                .unwrap_or(0),
        };
        choice.check()?;
        Ok(choice)
    }
}

/// A model `llama-server` runs, downloaded from Hugging Face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LlamaModel {
    pub model: &'static str,
    /// The Hugging Face repository and the quantization, as `-hf` takes them.
    pub source: &'static str,
    pub about: &'static str,
    pub download_gb: f64,
    pub ram_gb: f64,
    /// A mixture of experts whose experts stay in memory, so that the graphics card holds only
    /// the rest, about 3 GB.
    pub experts_in_ram: bool,
}

/// The models `llama-server` runs: dense small ones, then larger mixtures of experts.
pub const LLAMA_MODELS: [LlamaModel; 5] = [
    LlamaModel {
        model: "Qwen3.5-2B",
        source: "unsloth/Qwen3.5-2B-GGUF:Q4_K_M",
        about: "Simple questions and app suggestions.",
        download_gb: 1.3,
        ram_gb: 4.0,
        experts_in_ram: false,
    },
    LlamaModel {
        model: "Qwen3.5-4B",
        source: "unsloth/Qwen3.5-4B-GGUF:Q4_K_M",
        about: "Everyday questions. Light for most computers.",
        download_gb: 2.7,
        ram_gb: 6.0,
        experts_in_ram: false,
    },
    LlamaModel {
        model: "Qwen3.5-9B",
        source: "unsloth/Qwen3.5-9B-GGUF:Q4_K_M",
        about: "Better answers, on a stronger computer.",
        download_gb: 5.7,
        ram_gb: 10.0,
        experts_in_ram: false,
    },
    LlamaModel {
        model: "Gemma-4-26B-A4B",
        source: "unsloth/gemma-4-26B-A4B-it-GGUF:UD-Q4_K_M",
        about: "Far better answers and tool use. Its experts stay in memory, so it takes about \
            3 GB of the graphics card.",
        download_gb: 17.0,
        ram_gb: 24.0,
        experts_in_ram: true,
    },
    LlamaModel {
        model: "Qwen3.6-35B-A3B",
        source: "unsloth/Qwen3.6-35B-A3B-GGUF:UD-Q4_K_M",
        about: "The best answers and tool use without a large graphics card. Its experts stay \
            in memory, so it takes about 3 GB of the graphics card.",
        download_gb: 22.1,
        ram_gb: 32.0,
        experts_in_ram: true,
    },
];
/// The one chosen unless the owner picks another.
pub const SMALL_DEFAULT: &str = "Qwen3.5-4B";

impl LlamaModel {
    /// The one `choice` names, if it is a model `llama-server` runs.
    pub fn of(choice: &Choice) -> Option<Self> {
        let found = LLAMA_MODELS.iter().find(|m| m.model == choice.model);
        found.filter(|_| choice.small()).copied()
    }

    /// What the server calls it in requests.
    pub fn name(&self) -> String {
        self.model.to_ascii_lowercase()
    }
}

/// The models `llama-server` runs, as the list shows them.
pub fn llama_models() -> Vec<Model> {
    LLAMA_MODELS
        .iter()
        .map(|m| Model {
            family: SMALL.into(),
            title: if m.experts_in_ram {
                "Larger models, experts in memory"
            } else {
                "Small models"
            }
            .into(),
            model: m.model.into(),
            name: m.name(),
            about: m.about.into(),
            download_gb: m.download_gb,
            ram_gb: m.ram_gb,
            words: "fits".into(),
            recommended: m.model == SMALL_DEFAULT,
        })
        .collect()
}

/// A model that can be served, with what it needs.
#[derive(Debug, Clone, Default, PartialEq, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
pub struct Model {
    pub family: String,
    /// The family's name for people.
    pub title: String,
    pub model: String,
    /// What the server calls it in requests.
    pub name: String,
    pub about: String,
    pub download_gb: f64,
    pub ram_gb: f64,
    /// Strata's verdict for this computer, such as `fits`.
    pub words: String,
    pub recommended: bool,
}

impl Model {
    pub fn choice(&self) -> Choice {
        Choice {
            family: self.family.clone(),
            model: self.model.clone(),
            download_gb: self.download_gb.ceil() as u32,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
pub struct Catalog {
    /// Whether Strata could read a graphics card, so that the verdicts count it.
    pub gpu: bool,
    pub models: Vec<Model>,
}

impl Catalog {
    fn read(printed: &str) -> Result<Self, String> {
        let line = printed.lines().last().unwrap_or_default();
        let catalog = Self::deserialize_json(line)
            .map_err(|_| "Strata's model list could not be read.".to_string())?;
        if catalog.models.is_empty() {
            return Err("Strata listed no models.".into());
        }
        Ok(catalog)
    }
}

/// Runs `command`, keeping the last thing it said for the error.
fn finish(command: &mut Command, what: &str) -> Result<String, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't {what}: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Could not {what}. {}",
            said.trim().lines().last().unwrap_or_default()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Strata's own installer, into `data` with its command in `bin`. It checks the archive's
/// checksum and the release's signature. `prefix` runs it as someone else.
pub fn install_terminal(
    prefix: &[&str],
    work: &Path,
    data: &Path,
    bin: &Path,
) -> Result<(), String> {
    let script = work.join("strata-install.sh");
    let command = |program: &str| {
        let mut command = match prefix.split_first() {
            Some((first, rest)) => {
                let mut command = Command::new(first);
                command.args(rest).arg(program);
                command
            }
            None => Command::new(program),
        };
        command.current_dir(work);
        command
    };
    finish(
        command("curl")
            .args(["-fsSL", "--proto", "=https", "--max-time", "120", "-o"])
            .arg(&script)
            .arg(INSTALLER),
        "download Strata's installer",
    )?;
    finish(
        command("sh")
            .arg(&script)
            .env("STRATA_DATA_DIR", data)
            .env("STRATA_BIN_DIR", bin),
        "install Strata",
    )
    .map(drop)
}

/// The model list on the live system, run by root: Strata is put in `dir`, a temporary folder,
/// and everything of it runs as nobody.
pub fn live_catalog(dir: &Path) -> Result<Catalog, String> {
    let fail = |e: std::io::Error| format!("can't prepare {}: {e}", dir.display());
    let root = dir.join("terminal/current");
    // Strata keeps state in the home folder, and root's is closed to nobody.
    let home = format!("HOME={}", dir.display());
    let prefix = [
        "setpriv",
        "--reuid=65534",
        "--regid=65534",
        "--clear-groups",
        "env",
        &home,
    ];
    if !root.exists() {
        std::fs::create_dir_all(dir).map_err(fail)?;
        chown(dir, Some(NOBODY), Some(NOBODY)).map_err(fail)?;
        install_terminal(&prefix, dir, dir, &dir.join("bin"))?;
    }
    let printed = finish(
        Command::new(prefix[0])
            .args(&prefix[1..])
            .arg(root.join("python/bin/python3"))
            .args(["-I", "-B", "-c", include_str!("catalog.py")])
            .arg(&root)
            .current_dir(dir),
        "read Strata's models",
    )?;
    Catalog::read(&printed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_survives_its_file_and_takes_no_options() {
        let choice = Choice {
            family: "qwen4-35b-a3b".into(),
            model: "UD-Q4_K_XL".into(),
            download_gb: 23,
        };
        assert_eq!(Choice::parse(&choice.file()), Ok(choice));
        assert!(Choice::parse("family=--yes\nmodel=x\n").is_err());
        assert!(Choice::parse("family=a b\nmodel=x\n").is_err());
        assert!(Choice::parse("model=x\n").is_err());
    }

    #[test]
    fn reads_the_list_after_anything_strata_says() {
        let printed = "a notice\n{\"gpu\":false,\"models\":[{\"family\":\"swift\",\
            \"title\":\"Swift 1.5\",\"model\":\"IQ2_XS\",\"name\":\"swift-1.5-iq2_xs\",\
            \"about\":\"2-bit\",\"download_gb\":68,\"ram_gb\":19.0,\"words\":\"fits\",\
            \"recommended\":true}]}\n";
        let catalog = Catalog::read(printed).expect("list");
        assert_eq!(catalog.models[0].download_gb, 68.0);
        assert_eq!(catalog.models[0].choice().check(), Ok(()));
        assert!(Catalog::read("{\"gpu\":true,\"models\":[]}").is_err());
        assert!(Catalog::read("Traceback").is_err());
    }
}
