//! Cuts Arch's packages out of an ISO. What is left is the thin ISO, small enough for a file of a
//! GitHub release, and a signed parts list says which package goes where. `tess-creator` puts them
//! back, and gets the same ISO to the byte.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::signing::{self, Key};

#[path = "../../crates/creator/src/manifest.rs"]
mod manifest;
use manifest::{File, Manifest, PARTS, Package};

/// Where the ISO has Arch's packages, their signatures and the databases.
pub(crate) const ARCH: &str = "/tessos/arch";
/// GitHub takes only smaller files.
const LIMIT: u64 = 2 << 30;
const SECTOR: u64 = 2048;

/// The files of a thin release, in the order they are uploaded: the signature makes it complete.
pub(crate) struct Thin {
    pub iso: PathBuf,
    pub parts: PathBuf,
    pub signature: PathBuf,
}

/// Writes the thin ISO of `iso` to `out/thin`, with files called `name`. `repos` has the
/// repository of each package.
pub(crate) fn cut(
    root: &Path,
    iso: &Path,
    repos: &[(String, String)],
    name: &str,
    version: &str,
    key: &Key,
) -> Result<Thin, String> {
    let dir = root.join("out").join("thin");
    crate::repo::clean_dir(&dir)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    let thin = dir.join(format!("{name}.thin.iso"));
    let mut packages = Vec::new();
    for (offset, size, file) in extents(iso)? {
        let (repo, _) = repos
            .iter()
            .find(|(_, name)| *name == file)
            .ok_or_else(|| format!("no repository is known for {file}"))?;
        let archive = root.join(crate::iso::ARCHIVES).join(&file);
        packages.push(Package {
            repo: repo.clone(),
            offset,
            file: describe(&archive, &file)?,
        });
        if packages.last().is_some_and(|p| p.file.size != size) {
            return Err(format!("{file} has another size in the ISO"));
        }
    }
    if packages.len() != repos.len() {
        return Err("the ISO doesn't have every package".into());
    }
    let mut list = Manifest {
        version: version.into(),
        commit: crate::git(root, &["rev-parse", "HEAD"])
            .ok_or("can't read the commit")?
            .trim()
            .into(),
        iso: describe(iso, &file_name(iso))?,
        thin: File::default(),
        packages,
    };
    copy(iso, &thin, &list)?;
    list.thin = describe(&thin, &file_name(&thin))?;
    if list.thin.size >= LIMIT {
        return Err(format!(
            "the thin ISO has {} MB, but GitHub takes less than 2 GiB in a file; \
             make the live system smaller",
            list.thin.size / 1_000_000
        ));
    }
    let text = list.to_string();
    Manifest::parse(&text)?;
    let parts = dir.join(format!("{name}{PARTS}"));
    std::fs::write(&parts, text).map_err(|e| format!("can't write {}: {e}", parts.display()))?;
    key.sign(&parts)?;
    println!(
        "thin ISO of {} MB written to {}",
        list.thin.size / 1_000_000,
        dir.display()
    );
    Ok(Thin {
        signature: signing::signature(&parts),
        iso: thin,
        parts,
    })
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn describe(path: &Path, name: &str) -> Result<File, String> {
    let shown = |e: std::io::Error| format!("{}: {e}", path.display());
    let size = path.metadata().map_err(shown)?.len();
    let out = Command::new("sha256sum")
        .arg("--")
        .arg(path)
        .output()
        .map_err(|e| format!("can't run sha256sum: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    // It puts a backslash before the sum of a file whose name it escapes.
    let sum = text.trim_start_matches('\\').get(..64);
    Ok(File {
        name: name.into(),
        size,
        sha256: sum
            .filter(|_| out.status.success())
            .ok_or_else(|| format!("no checksum for {}", path.display()))?
            .into(),
    })
}

/// Copies what lies between the packages.
fn copy(iso: &Path, thin: &Path, list: &Manifest) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("can't write {}: {e}", thin.display());
    let mut from = std::fs::File::open(iso).map_err(fail)?;
    let mut to = std::fs::File::create(thin).map_err(fail)?;
    for span in list.thin_spans()? {
        from.seek(SeekFrom::Start(span.offset)).map_err(fail)?;
        let copied = std::io::copy(&mut (&mut from).take(span.len), &mut to).map_err(fail)?;
        if copied != span.len {
            return Err(format!("{} ends early", iso.display()));
        }
    }
    to.flush().map_err(fail)
}

/// The offset, size and name of every package in the ISO, by offset.
fn extents(iso: &Path) -> Result<Vec<(u64, u64, String)>, String> {
    let out = Command::new("xorriso")
        .args(["-no_rc", "-indev"])
        .arg(iso)
        .args(["-find", ARCH, "-type", "f", "-name", "*.pkg.tar.zst"])
        .args(["-exec", "report_lba", "--"])
        .output()
        .map_err(|e| format!("can't run xorriso: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let mut found = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| line.starts_with("File data lba:"))
        .map(|line| extent(line).ok_or_else(|| format!("unexpected answer of xorriso: {line}")))
        .collect::<Result<Vec<_>, String>>()?;
    found.sort();
    Ok(found)
}

/// Reads `File data lba:  0 ,  1715078 ,  1465 ,  3000001 , '/tessos/arch/a.pkg.tar.zst'`. A file in
/// more than one piece has another number than 0 at some line, and is not taken.
fn extent(line: &str) -> Option<(u64, u64, String)> {
    let mut fields = line.split_once(':')?.1.splitn(5, ',').map(str::trim);
    if fields.next()? != "0" {
        return None;
    }
    let sector: u64 = fields.next()?.parse().ok()?;
    let _sectors = fields.next()?;
    let size = fields.next()?.parse().ok()?;
    let path = fields.next()?.strip_prefix('\'')?.strip_suffix('\'')?;
    let name = path.rsplit('/').next()?;
    Some((sector * SECTOR, size, name.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_where_a_package_is() {
        let line = "File data lba:  0 ,  1715078 ,     1465 ,  3000001 , '/tessos/arch/a-1:2-1-any.pkg.tar.zst'";
        assert_eq!(
            extent(line),
            Some((1715078 * 2048, 3_000_001, "a-1:2-1-any.pkg.tar.zst".into()))
        );
        assert_eq!(extent(&line.replace(":  0 ,", ":  1 ,")), None);
    }

    #[test]
    fn the_thin_iso_leaves_the_packages_out() {
        let dir = std::env::temp_dir().join(format!("xtask-thin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("iso"), "headPACKAGEtail").expect("ISO");
        let list = Manifest {
            iso: describe(&dir.join("iso"), "iso").expect("sum"),
            packages: vec![Package {
                repo: "core".into(),
                offset: 4,
                file: File {
                    size: 7,
                    ..File::default()
                },
            }],
            ..Manifest::default()
        };
        copy(&dir.join("iso"), &dir.join("thin"), &list).expect("copied");
        let thin = std::fs::read(dir.join("thin"));
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(thin.expect("thin ISO"), b"headtail");
    }
}
