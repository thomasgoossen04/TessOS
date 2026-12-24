//! The releases on GitHub, or one in a folder, and the plan for the ISO each describes. A plan
//! exists only for a parts list with the signature of its channel's key.

use std::path::{Path, PathBuf};

use g1::http::Client;
use g1::http::DeJson;

use crate::make::{Origin, Piece, Plan};
use crate::manifest::{Manifest, PARTS, Package, Span};
use crate::{net, signature};

/// The end of the name of a parts list's signature.
const SIGNATURE: &str = ".parts.sig";
const RELEASES: &str = "https://api.github.com/repos/thomasgoossen04/TessOS/releases?per_page=100";
/// Arch's mirrors have the current packages, and its archive every one there was.
const MIRROR: &str = "https://geo.mirror.pkgbuild.com";
const ARCHIVE: &str = "https://archive.archlinux.org/packages";
/// The tag that every nightly build replaces.
pub(crate) const NIGHTLY: &str = "nightly";

pub(crate) const STABLE_KEY: &[u8] = include_bytes!("../../../pkg/tessos-keyring/tessos.gpg");
/// Empty until `cargo xtask key --nightly` made the key.
const NIGHTLY_KEY: &[u8] = include_bytes!("../../../assets/keys/tessos-nightly.gpg");

#[derive(DeJson)]
#[nserde(crate = "g1::http::nanoserde")]
struct Listed {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, DeJson)]
#[nserde(crate = "g1::http::nanoserde")]
struct Asset {
    name: String,
    browser_download_url: String,
    updated_at: String,
}

/// A release with an ISO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub tag: String,
    /// The day it was built, as `2026-12-24`.
    pub date: String,
    assets: Vec<Asset>,
}

impl Release {
    pub(crate) fn nightly(&self) -> bool {
        self.tag == NIGHTLY
    }

    /// What to call it in a list.
    pub(crate) fn title(&self) -> String {
        if self.nightly() {
            format!("Nightly ({})", self.date)
        } else {
            self.tag.clone()
        }
    }

    fn url(&self, matches: impl Fn(&str) -> bool) -> Result<&str, String> {
        self.assets
            .iter()
            .find(|asset| matches(&asset.name))
            .map(|asset| &*asset.browser_download_url)
            .ok_or_else(|| format!("{} is being replaced; try again in a while", self.tag))
    }

    /// The plan for its ISO.
    pub(crate) fn plan(&self, client: &Client) -> Result<Plan, String> {
        let (key, version) = if self.nightly() {
            (NIGHTLY_KEY, "nightly-")
        } else {
            (STABLE_KEY, &*self.tag)
        };
        let list = net::get(client, self.url(|name| name.ends_with(PARTS))?)?;
        let signed = net::get(client, self.url(|name| name.ends_with(SIGNATURE))?)?;
        let manifest = read(key, &list, &signed)?;
        // A signature is good for one release, so that an old one can't pass for a newer one.
        let right = if self.nightly() {
            manifest.version.starts_with(version)
        } else {
            manifest.version == version
        };
        if !right {
            return Err(format!(
                "{} holds the ISO of {}",
                self.tag, manifest.version
            ));
        }
        let thin = Origin::Url(self.url(|name| name == manifest.thin.name)?.into());
        plan(manifest, thin)
    }
}

/// The releases that have an ISO: the newest first, and the nightly build last.
pub(crate) fn list(client: &Client) -> Result<Vec<Release>, String> {
    parse(&String::from_utf8_lossy(&net::get(client, RELEASES)?))
}

fn parse(json: &str) -> Result<Vec<Release>, String> {
    let listed: Vec<Listed> =
        DeJson::deserialize_json(json).map_err(|e| format!("can't read GitHub's answer: {e}"))?;
    let mut releases: Vec<Release> = listed
        .into_iter()
        .filter(|one| !one.draft)
        .filter_map(|one| {
            // It comes last, so without it the release is incomplete.
            let signed = one.assets.iter().find(|a| a.name.ends_with(SIGNATURE))?;
            Some(Release {
                tag: one.tag_name,
                date: signed.updated_at.chars().take(10).collect(),
                assets: one.assets,
            })
        })
        .collect();
    releases.sort_by_key(|one| (one.nightly(), std::cmp::Reverse(order(&one.tag))));
    Ok(releases)
}

/// The numbers of a tag, so that `v2026.12.24.10` comes after `v2026.12.24.9`.
fn order(tag: &str) -> Vec<u32> {
    let numbers = tag.trim_start_matches('v').split('.');
    numbers.map(|part| part.parse().unwrap_or(0)).collect()
}

/// The plan for the release in `folder`, signed with the key in the file `key` or that of releases.
pub(crate) fn in_folder(folder: &Path, key: Option<&Path>) -> Result<Plan, String> {
    let read_file =
        |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let files = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let lists: Vec<PathBuf> = files
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(PARTS))
        .collect();
    let [list] = &lists[..] else {
        return Err(format!("{} doesn't hold one release", folder.display()));
    };
    let key = key.map_or_else(|| Ok(STABLE_KEY.to_vec()), read_file)?;
    let mut signed = list.clone().into_os_string();
    signed.push(".sig");
    let manifest = read(&key, &read_file(list)?, &read_file(signed.as_ref())?)?;
    let thin = Origin::File(folder.join(&manifest.thin.name));
    plan(manifest, thin)
}

fn read(key: &[u8], list: &[u8], signed: &[u8]) -> Result<Manifest, String> {
    signature::verify(key, signed, list)?;
    Manifest::parse(&String::from_utf8_lossy(list))
}

fn plan(manifest: Manifest, thin: Origin) -> Result<Plan, String> {
    let mut pieces = vec![Piece {
        spans: manifest.thin_spans()?,
        file: manifest.thin,
        origins: vec![thin],
    }];
    for Package { repo, offset, file } in manifest.packages {
        let origins = addresses(&repo, &file.name)?.map(Origin::Url).to_vec();
        pieces.push(Piece {
            spans: vec![Span {
                offset,
                len: file.size,
            }],
            file,
            origins,
        });
    }
    Ok(Plan {
        version: manifest.version,
        iso: manifest.iso,
        pieces,
    })
}

/// Where a package of Arch can be downloaded.
fn addresses(repo: &str, file: &str) -> Result<[String; 2], String> {
    // The name ends before the version, the release and the architecture.
    let name = file.rsplitn(4, '-').nth(3);
    let name = name.ok_or_else(|| format!("`{file}` is no package"))?;
    let first = &name[..1];
    let escaped = file.replace(':', "%3A").replace('+', "%2B");
    let folder = name.replace('+', "%2B");
    Ok([
        format!("{MIRROR}/{repo}/os/x86_64/{escaped}"),
        format!("{ARCHIVE}/{first}/{folder}/{escaped}"),
    ])
}

/// A release and a nightly build, for tests of the window.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn samples() -> Vec<Release> {
    let release = |tag: &str| Release {
        tag: tag.into(),
        date: "2026-12-24".into(),
        assets: Vec::new(),
    };
    vec![release("v2026.12.24"), release(NIGHTLY)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_newest_first_and_only_what_has_an_iso() {
        let release = |tag: &str, draft: bool, file: &str| {
            format!(
                r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":false,"author":{{"id":1}},
                "published_at":"2026-12-01T03:00:00Z",
                "assets":[{{"name":"{file}","size":3,"updated_at":"2026-12-24T03:00:00Z","browser_download_url":"https://x/{file}"}}]}}"#
            )
        };
        let json = [
            release("nightly", false, "n.parts.sig"),
            release("repo", false, "tessos.db"),
            release("v2026.12.24", false, "a.parts.sig"),
            release("v2026.12.24.10", false, "a.parts.sig"),
            release("v2026.12.24.9", false, "a.parts.sig"),
            release("v2027.1.1", true, "a.parts.sig"),
        ]
        .join(",");
        let releases = parse(&format!("[{json}]")).expect("releases");
        let tags: Vec<&str> = releases.iter().map(|one| &*one.tag).collect();
        assert_eq!(
            tags,
            ["v2026.12.24.10", "v2026.12.24.9", "v2026.12.24", "nightly"]
        );
        assert_eq!(releases[3].title(), "Nightly (2026-12-24)");
    }

    #[test]
    fn a_package_is_on_the_mirrors_and_in_the_archive() {
        assert_eq!(
            addresses("extra", "gtk-doc++-1:2.3-1-x86_64.pkg.tar.zst"),
            Ok([
                "https://geo.mirror.pkgbuild.com/extra/os/x86_64/gtk-doc%2B%2B-1%3A2.3-1-x86_64.pkg.tar.zst".into(),
                "https://archive.archlinux.org/packages/g/gtk-doc%2B%2B/gtk-doc%2B%2B-1%3A2.3-1-x86_64.pkg.tar.zst".into(),
            ])
        );
        assert!(addresses("extra", "x.pkg.tar.zst").is_err());
    }
}
