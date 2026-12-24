//! Finds the g1 checkout to answer from.

use std::path::{Path, PathBuf};
use std::process::Command;

use nanoserde::DeJson;

#[derive(DeJson)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(DeJson)]
struct Package {
    name: String,
    manifest_path: String,
}

pub(crate) struct Checkout {
    pub(crate) root: PathBuf,
    /// Set when no project here uses g1, so this is the checkout the tool was built from.
    pub(crate) fallback: bool,
}

/// The checkout around `folder`, else the one the Cargo project there depends on, else the one this
/// program was built from.
pub(crate) fn locate(folder: &Path) -> Option<Checkout> {
    let around = folder.ancestors().find(|folder| is_checkout(folder));
    let used = || around.map(Path::to_path_buf).or_else(|| used_by(folder));
    if let Some(root) = used() {
        return Some(Checkout {
            root,
            fallback: false,
        });
    }
    let built_from = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    is_checkout(built_from).then(|| Checkout {
        root: built_from.to_path_buf(),
        fallback: true,
    })
}

fn is_checkout(folder: &Path) -> bool {
    folder.join("crates/g1/Cargo.toml").is_file() && folder.join("docs/index.md").is_file()
}

fn used_by(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|folder| folder.join("Cargo.toml").is_file())?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1"])
        .current_dir(folder)
        .output()
        .ok()?;
    let metadata = Metadata::deserialize_json(&String::from_utf8_lossy(&output.stdout)).ok()?;
    let mut packages = metadata.packages.iter();
    let g1 = packages.find(|package| {
        let root = Path::new(&package.manifest_path).ancestors().nth(3);
        package.name == "g1" && root.is_some_and(is_checkout)
    })?;
    let root = Path::new(&g1.manifest_path).ancestors().nth(3)?;
    Some(root.to_path_buf())
}
