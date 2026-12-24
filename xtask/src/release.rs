//! `cargo xtask release`: builds the packages and the ISO from committed sources, signs them with
//! the key of the channel and publishes them on GitHub. It is what the workflows in
//! `.github/workflows` run, and a human can too.
//!
//! - Stable: a release of its own for each version, with the thin ISO and the ISO creator, and the
//!   package repository in the release `repo`, which installed systems update from.
//! - Nightly: one prerelease, `nightly`, with the thin ISO and a package repository of its own.

use std::collections::BTreeSet;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::signing::{self, Key};
use crate::thin::{self, Thin};
use crate::{iso, repo};

const GITHUB: &str = "thomasgoossen04/TessOS";
/// The tag of the release holding the repository, as in the installer's server address.
const REPO: &str = "repo";
const NIGHTLY: &str = "nightly";
/// The file of a repository that names the server of its channel, for the installer.
const SERVER: &str = "server";

/// Who a build is for, which says what signs it and where its systems get updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channel {
    Development,
    Stable,
    Nightly,
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Channel::Development => "development",
            Channel::Stable => "release",
            Channel::Nightly => NIGHTLY,
        })
    }
}

/// The arguments of `cargo xtask release`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub nightly: bool,
    /// Read the key from standard input (see [`Key::imported`]).
    pub key_from_stdin: bool,
    /// The folder with the builds of the ISO creator for the release.
    pub creators: Option<PathBuf>,
}

impl Options {
    pub(crate) fn parse(args: &[&str]) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match *arg {
                "--nightly" => options.nightly = true,
                "--key-from-stdin" => options.key_from_stdin = true,
                "--creators" => {
                    let folder = args.next().ok_or("--creators needs a folder")?;
                    options.creators = Some(folder.into());
                }
                other => return Err(format!("`release` has no option {other}")),
            }
        }
        Ok(options)
    }
}

pub(crate) fn publish(root: &Path, args: &[&str]) -> Result<(), String> {
    let options = Options::parse(args)?;
    let channel = if options.nightly {
        Channel::Nightly
    } else {
        Channel::Stable
    };
    let creators = match &options.creators {
        Some(folder) => repo::entries(folder)?,
        None => Vec::new(),
    };
    let key = key(root, channel, options.key_from_stdin)?;
    clean(root)?;
    let commit = crate::git(root, &["rev-parse", "HEAD"]).ok_or("can't read the commit")?;
    let commit = commit.trim();
    let date = today()?;
    let (version, name, files) = match channel {
        Channel::Nightly => (
            format!("nightly-{date}-{}", &commit[..8]),
            format!("tessos-nightly-{date}-x86_64"),
            // The same for each build, so that a new one takes the place of the old one.
            "tessos-nightly-x86_64".to_string(),
        ),
        _ => {
            let version = free(&format!("v{date}"), &tags()?);
            let name = format!("tessos-{}-x86_64", &version[1..]);
            (version, name.clone(), name)
        }
    };
    let (full, repos) = iso::build(root, channel, &key, &name)?;
    let thin = thin::cut(root, &full, &repos, &files, &version, &key)?;
    drop(key);
    std::fs::remove_file(&full).map_err(|e| format!("can't remove {}: {e}", full.display()))?;
    prove(root, channel, &name)?;
    match channel {
        Channel::Nightly => publish_nightly(root, &thin, commit, &date),
        _ => publish_stable(root, &thin, commit, &version, &creators),
    }
}

/// The key of `channel`. Agents get only the development key.
pub(crate) fn key(root: &Path, channel: Channel, from_stdin: bool) -> Result<Key, String> {
    if channel == Channel::Development {
        return Key::development(root);
    }
    crate::refuse_agents("sign a release")?;
    if !from_stdin {
        return Key::release(root, channel);
    }
    let mut secret = String::new();
    std::io::stdin()
        .read_to_string(&mut secret)
        .map_err(|e| format!("can't read the key: {e}"))?;
    Key::imported(root, channel, &secret)
}

/// The day in UTC, as `2026.12.24`.
pub(crate) fn today() -> Result<String, String> {
    let out = Command::new("date")
        .args(["-u", "+%Y.%m.%d"])
        .output()
        .map_err(|e| format!("can't run date: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `version`, or with `.1`, `.2` and so on for another release of the same day.
fn free(version: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(version) {
        return version.into();
    }
    let mut number = 1;
    while taken.contains(&format!("{version}.{number}")) {
        number += 1;
    }
    format!("{version}.{number}")
}

/// The tags on GitHub, and those of drafts.
fn tags() -> Result<BTreeSet<String>, String> {
    let tags = format!("repos/{GITHUB}/tags");
    let releases = format!("repos/{GITHUB}/releases");
    let mut found = BTreeSet::new();
    for (list, field) in [(tags, ".[].name"), (releases, ".[].tag_name")] {
        let names = answer(&["gh", "api", "--paginate", &list, "--jq", field])?;
        found.extend(names.lines().map(str::to_string));
    }
    Ok(found)
}

/// Makes the ISO from the thin one like its users do, which also shows that Arch's servers have
/// every package.
fn prove(root: &Path, channel: Channel, name: &str) -> Result<(), String> {
    let [public, _] = signing::files(root, channel);
    let iso = root.join("out").join(format!("{name}.iso"));
    let text = |path: &Path| path.display().to_string();
    let command = [
        "cargo",
        "run",
        "--release",
        "--locked",
        "--package",
        "tess-creator",
        "--",
        "--folder",
        &text(&root.join("out").join("thin")),
        "--key",
        &text(&public),
        "--output",
        &text(&iso),
    ];
    crate::run(&command.map(str::to_string))?;
    std::fs::remove_file(&iso).map_err(|e| format!("can't remove {}: {e}", iso.display()))
}

/// Publishes the version last, so that a failure before leaves only a draft.
fn publish_stable(
    root: &Path,
    thin: &Thin,
    commit: &str,
    version: &str,
    creators: &[PathBuf],
) -> Result<(), String> {
    let title = format!("TessOS {}", &version[1..]);
    let mut create = release("create", version, &["--draft", "--target", commit]);
    create.extend(["--title", &title, "--notes", NOTES].map(str::to_string));
    crate::run(&create)?;
    let files = [&thin.iso, &thin.parts, &thin.signature];
    upload(version, files.into_iter().chain(creators))?;
    if !exists(REPO)? {
        crate::run(&release(
            "create",
            REPO,
            &[
                "--latest=false",
                "--title",
                "TessOS package repository",
                "--notes",
                "The pacman repository installed systems update from.",
            ],
        ))?;
    }
    let repository = upload_repository(root, REPO)?;
    remove_others(REPO, &repository)?;
    crate::run(&release("edit", version, &["--draft=false", "--latest"]))
}

const NOTES: &str = "To install TessOS, download the ISO creator for your system and run it. It \
makes the ISO from the files here and Arch's packages, and checks it.";

/// Replaces the nightly build. Without the signature of the parts list the ISO creator doesn't
/// offer it, so that goes first and comes back last. The tag says that all of it is there.
fn publish_nightly(root: &Path, thin: &Thin, commit: &str, date: &str) -> Result<(), String> {
    let title = format!("Nightly {date}");
    let notes = format!(
        "The latest changes, less tested than a release. Built from {commit}. The ISO creator of \
         the latest release makes its ISO."
    );
    if exists(NIGHTLY)? {
        let signature = thin.signature.file_name().unwrap_or_default();
        let signature = signature.to_string_lossy();
        if assets(NIGHTLY)?.iter().any(|name| *name == signature) {
            crate::run(&release("delete-asset", NIGHTLY, &[&signature, "--yes"]))?;
        }
    } else {
        let options = ["--prerelease", "--target", commit, "--title", &title];
        let mut create = release("create", NIGHTLY, &options);
        create.extend(["--notes", &notes].map(str::to_string));
        crate::run(&create)?;
    }
    upload(NIGHTLY, [&thin.iso, &thin.parts])?;
    let mut current = upload_repository(root, NIGHTLY)?;
    upload(NIGHTLY, [&thin.signature])?;
    current.extend([&thin.iso, &thin.parts, &thin.signature].map(|file| name_of(file)));
    remove_others(NIGHTLY, &current)?;
    let options = ["--prerelease", "--title", &title, "--notes", &notes];
    crate::run(&release("edit", NIGHTLY, &options))?;
    let tag = format!("repos/{GITHUB}/git/refs/tags/{NIGHTLY}");
    let sha = format!("sha={commit}");
    let command = [
        "gh",
        "api",
        "--silent",
        "--method",
        "PATCH",
        &tag,
        "-f",
        &sha,
        "-F",
        "force=true",
    ];
    crate::run(&command.map(str::to_string))
}

/// Uploads the repository in `out/release` to the release `tag`, and returns its files. gh uploads
/// the files of one command side by side. The database goes in a second one, so that it never names a
/// package still missing.
fn upload_repository(root: &Path, tag: &str) -> Result<BTreeSet<String>, String> {
    let [packages, databases] = signed_files(&root.join("out").join("release"))?;
    upload(tag, &packages)?;
    upload(tag, &databases)?;
    let current = packages.iter().chain(&databases);
    Ok(current.map(|file| name_of(file)).collect())
}

fn upload<'a>(tag: &str, files: impl IntoIterator<Item = &'a PathBuf>) -> Result<(), String> {
    let mut upload = release("upload", tag, &["--clobber"]);
    upload.extend(files.into_iter().map(|file| file.display().to_string()));
    crate::run(&upload)
}

fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Builds the packages and writes the repository of `channel`, signed with `key`. A release has it in
/// `out/release`, and a development build in `out/repo`.
pub(crate) fn prepare(root: &Path, channel: Channel, key: &Key) -> Result<PathBuf, String> {
    let built = root.join("out").join("repo");
    if channel == Channel::Development {
        repo::build(root)?;
        return Ok(built);
    }
    clean(root)?;
    repo::build(root)?;
    let dir = root.join("out").join("release");
    collect(&built, &dir, key)?;
    // Installed systems have the key in this file, whatever the keyring of this user holds.
    let [public, trust] = signing::files(root, channel);
    for file in repo::databases(&dir) {
        signing::verify(&public, &file)?;
    }
    if channel == Channel::Nightly {
        for (from, name) in [public, trust].iter().zip(signing::NIGHTLY_FILES) {
            std::fs::copy(from, dir.join(name)).map_err(|e| format!("can't copy {name}: {e}"))?;
        }
        let server = format!("https://github.com/{GITHUB}/releases/download/{NIGHTLY}\n");
        std::fs::write(dir.join(SERVER), server).map_err(|e| format!("can't write: {e}"))?;
    }
    Ok(dir)
}

/// Makes `dir` a repository of the packages in `built`, signed with `key`.
fn collect(built: &Path, dir: &Path, key: &Key) -> Result<(), String> {
    repo::clean_dir(dir)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    for package in repo::packages(built)? {
        let name = package.file_name().ok_or("missing archive name")?;
        std::fs::copy(&package, dir.join(name))
            .map_err(|e| format!("can't copy {}: {e}", package.display()))?;
    }
    repo::index(dir)?;
    key.sign_repository(dir)
}

/// A release holds what is committed, so that the source it ships has a commit to name.
fn clean(dir: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if out.status.success() && out.stdout.is_empty() {
        Ok(())
    } else {
        Err(format!("commit the changes in {} first", dir.display()))
    }
}

/// The packages and the databases, each with its signature.
fn signed_files(dir: &Path) -> Result<[Vec<PathBuf>; 2], String> {
    let signed = |files: Vec<PathBuf>| -> Vec<PathBuf> {
        files
            .into_iter()
            .flat_map(|file| [signing::signature(&file), file])
            .collect()
    };
    Ok([
        signed(repo::packages(dir)?),
        signed(repo::databases(dir).into()),
    ])
}

/// Removes the files of earlier builds, because GitHub takes 1000 in one release.
fn remove_others(tag: &str, current: &BTreeSet<String>) -> Result<(), String> {
    for name in assets(tag)? {
        if !current.contains(&name) {
            crate::run(&release("delete-asset", tag, &[&name, "--yes"]))?;
        }
    }
    Ok(())
}

/// The names of the files of a release.
fn assets(tag: &str) -> Result<Vec<String>, String> {
    let list = release("view", tag, &["--json", "assets", "--jq", ".assets[].name"]);
    let list: Vec<&str> = list.iter().map(String::as_str).collect();
    Ok(answer(&list)?.lines().map(str::to_string).collect())
}

fn exists(tag: &str) -> Result<bool, String> {
    let list = format!("repos/{GITHUB}/releases");
    let tags = answer(&["gh", "api", "--paginate", &list, "--jq", ".[].tag_name"])?;
    Ok(tags.lines().any(|one| one == tag))
}

/// What a command prints.
fn answer(command: &[&str]) -> Result<String, String> {
    let out = Command::new(command[0])
        .args(&command[1..])
        .output()
        .map_err(|e| format!("can't run {}: {e}", command[0]))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A `gh release` command about the release `tag`.
fn release(action: &str, tag: &str, args: &[&str]) -> Vec<String> {
    let mut command = vec!["gh", "release", action, tag];
    command.extend_from_slice(args);
    command.extend(["--repo", GITHUB]);
    command.into_iter().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_holds_the_built_packages_with_new_signatures() {
        let root = std::env::temp_dir().join(format!("xtask-collect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (built, dir) = (root.join("built"), root.join("release"));
        std::fs::create_dir_all(&built).expect("folder");
        std::fs::write(
            built.join(".PKGINFO"),
            "pkgname = a\npkgver = 1-1\narch = any\n",
        )
        .expect("package info");
        let archive = "a-1-1-any.pkg.tar.zst";
        let packed = Command::new("bsdtar")
            .args(["--zstd", "-cf", archive, ".PKGINFO"])
            .current_dir(&built)
            .status()
            .expect("bsdtar");
        assert!(packed.success());
        std::fs::write(built.join("a-1-1-any.pkg.tar.zst.sig"), "old").expect("signature");

        let key = Key::development(&root).expect("key");
        collect(&built, &dir, &key).expect("release");
        let public = root.join("key.gpg");
        std::fs::write(&public, key.public().expect("public half")).expect("keyring");
        for file in [dir.join(archive)].iter().chain(&repo::databases(&dir)) {
            signing::verify(&public, file).expect("a good signature");
        }
        assert!(!dir.join(signing::DEV_KEYRING).exists());
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn a_second_release_on_a_day_gets_a_number() {
        let taken = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect();
        let next = |tags: &[&str]| free("v2026.12.24", &taken(tags));
        assert_eq!(next(&["v2026.12.23", "nightly"]), "v2026.12.24");
        assert_eq!(next(&["v2026.12.24"]), "v2026.12.24.1");
        assert_eq!(next(&["v2026.12.24", "v2026.12.24.1"]), "v2026.12.24.2");
    }

    #[test]
    fn reads_the_options_of_the_workflows() {
        let options = Options::parse(&["--key-from-stdin", "--creators", "dir"]).expect("options");
        assert_eq!(options.creators, Some("dir".into()));
        assert!(options.key_from_stdin && !options.nightly);
        assert!(Options::parse(&["--nightly"]).expect("options").nightly);
        assert!(Options::parse(&["--creators"]).is_err());
        assert!(Options::parse(&["--other"]).is_err());
    }

    #[test]
    fn uploads_every_file_with_its_signature() {
        let dir = std::env::temp_dir().join(format!("xtask-release-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("a-1-1-any.pkg.tar.zst"), "").expect("file");
        let names = signed_files(&dir).expect("files").map(|files| {
            let name = |f: &PathBuf| f.strip_prefix(&dir).expect("inside").display().to_string();
            files.iter().map(name).collect::<Vec<_>>()
        });
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(
            names[0],
            ["a-1-1-any.pkg.tar.zst.sig", "a-1-1-any.pkg.tar.zst"]
        );
        assert_eq!(
            names[1],
            [
                "tessos.files.sig",
                "tessos.files",
                "tessos.db.sig",
                "tessos.db"
            ]
        );
    }
}
