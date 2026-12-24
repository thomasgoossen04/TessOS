//! `cargo xtask iso`: builds the TessOS repository, then the archiso profile in `iso/` with that
//! repository, and Arch's packages for the installation beside the live system, into `out/`. It needs
//! no root: `mkarchiso` run by a user works in a user namespace.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::release::{self, Channel};
use crate::signing::{self, Key};
use crate::{repo, thin};

#[path = "../../crates/installer/src/packages.rs"]
mod packages;

/// Where `mkarchiso` writes the ISO of the live system alone.
const LIVE: &str = "work/live";

/// How many days' ISOs stay in `out`.
const KEPT: usize = 2;

/// A program and its arguments.
type Step = Vec<String>;

/// The trust in the signatures of the TessOS repository: a system requires them, while the build reads
/// the packages it has just made and knows none of the keys.
const REQUIRED: &str = "Required";
const UNCHECKED: &str = "Never";

/// Where the live system has its copy of the TessOS repository.
const SHIPPED_REPO: &str = "/usr/share/tessos/repo";
/// Where the live system finds the medium it started from.
const MEDIUM: &str = "/run/archiso/bootmnt";
/// The packages of Arch that go on the ISO, in the checkout.
pub(crate) const ARCHIVES: &str = "work/arch";

/// `cargo xtask iso`, with a thin ISO as well for `thin`.
pub(crate) fn command(root: &Path, channel: Channel, thin: bool) -> Result<(), String> {
    let key = release::key(root, channel, false)?;
    let date = crate::release::today()?;
    let name = format!("tessos-{date}-x86_64");
    let (iso, repos) = build(root, channel, &key, &name)?;
    if thin {
        thin::cut(root, &iso, &repos, &name, &format!("v{date}"), &key)?;
    }
    for dir in ["out", "out/thin"] {
        remove_old(&root.join(dir))?;
    }
    Ok(())
}

/// Leaves the ISOs of the last `KEPT` days they were built on, with the files that belong to them.
fn remove_old(dir: &Path) -> Result<(), String> {
    let mut dated: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (date, _) = name.strip_prefix("tessos-")?.split_once("-x86_64.")?;
            let is_date =
                date.starts_with("20") && date.chars().all(|c| c.is_ascii_digit() || c == '.');
            is_date.then(|| (date.to_owned(), entry.path()))
        })
        .collect();
    let mut dates: Vec<String> = dated.iter().map(|(date, _)| date.clone()).collect();
    dates.sort();
    dates.dedup();
    let kept = dates.split_off(dates.len().saturating_sub(KEPT));
    dated.retain(|(date, _)| !kept.contains(date));
    for (_, path) in dated {
        std::fs::remove_file(&path).map_err(|e| format!("can't remove {}: {e}", path.display()))?;
        println!("Removed the older {}", path.display());
    }
    Ok(())
}

/// Builds the ISO `out/<name>.iso` with TessOS packages signed by the `key` of `channel`. Returns it
/// and the repository of each of Arch's packages on it.
pub(crate) fn build(
    root: &Path,
    channel: Channel,
    key: &Key,
    name: &str,
) -> Result<(PathBuf, Vec<(String, String)>), String> {
    // mkarchiso needs the parent of its work directory to exist.
    for dir in ["out", "work"] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let [remove, make, tidy] = plan(root);
    let built = release::prepare(root, channel, key)?;
    let repos = stage(root, &built)?;
    let live = root.join(LIVE);
    repo::clean_dir(&live)?;
    crate::run(&remove)?;
    crate::run(&make)?;
    crate::run(&tidy)?;
    let [live] = &repo::entries(&live)?[..] else {
        return Err("mkarchiso didn't write one ISO".into());
    };
    let iso = root.join("out").join(format!("{name}.iso"));
    if iso.exists() {
        std::fs::remove_file(&iso).map_err(|e| format!("can't remove {}: {e}", iso.display()))?;
    }
    crate::run(&add_packages(live, &iso, &root.join(ARCHIVES)))?;
    trim(&iso).map_err(|e| format!("can't trim {}: {e}", iso.display()))?;
    std::fs::remove_file(live).map_err(|e| format!("can't remove {}: {e}", live.display()))?;
    println!("ISO written to {}", iso.display());
    Ok((iso, repos))
}

/// Ends the ISO where its partition table says that the disk ends, with the copy of the table.
/// `xorriso` fills the file up to a whole number of its blocks.
fn trim(iso: &Path) -> std::io::Result<()> {
    const SECTOR: u64 = 512;
    let mut file = std::fs::File::options().read(true).write(true).open(iso)?;
    let mut read = |at: u64| -> std::io::Result<[u8; 40]> {
        let mut bytes = [0; 40];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    };
    // The table's header has the sector of the other copy in its bytes 32 to 39.
    let header = read(SECTOR)?;
    let mut last = [0; 8];
    last.copy_from_slice(&header[32..]);
    let last = u64::from_le_bytes(last);
    let copy = read(last.saturating_mul(SECTOR))?;
    if !header.starts_with(b"EFI PART") || !copy.starts_with(b"EFI PART") {
        return Err(std::io::Error::other("it has no partition table"));
    }
    file.set_len((last + 1) * SECTOR)
}

/// The command that writes `live` with the packages in `archives` to `iso`, bootable like before.
fn add_packages(live: &Path, iso: &Path, archives: &Path) -> Step {
    let text = |path: &Path| path.display().to_string();
    let (live, iso, archives) = (text(live), text(iso), text(archives));
    let args = [
        &["xorriso", "-no_rc", "-report_about", "SORRY"][..],
        &["-indev", &live, "-outdev", &iso],
        &["-boot_image", "any", "replay", "-padding", "0"],
        &["-map", &archives, thin::ARCH],
        &["-chown_r", "0", thin::ARCH, "--"],
        &["-chgrp_r", "0", thin::ARCH, "--"],
        &["-commit"],
    ];
    args.concat().iter().map(|arg| arg.to_string()).collect()
}

/// Copies the profile to `work/profile` and adds the TessOS repository: the image is built from
/// `built`, and carries a copy that the live system and the installer use. Returns the repository of
/// each of Arch's packages it gathered in `ARCHIVES`.
fn stage(root: &Path, built: &Path) -> Result<Vec<(String, String)>, String> {
    let profile = root.join("work").join("profile");
    let shipped = profile.join("airootfs").join(&SHIPPED_REPO[1..]);
    let text = |path: &Path| path.display().to_string();
    let step = |args: &[&str]| args.iter().map(|s| s.to_string()).collect::<Step>();
    let parent = shipped
        .parent()
        .ok_or("the repository path has no parent")?;
    crate::run(&step(&["rm", "-rf", "--", &text(&profile)]))?;
    crate::run(&step(&[
        "cp",
        "-a",
        &text(&root.join("iso")),
        &text(&profile),
    ]))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("can't create {}: {e}", parent.display()))?;
    crate::run(&step(&["cp", "-a", &text(built), &text(&shipped)]))?;
    trust_keys(built, &profile)?;

    // A user cannot write to the system's package cache, and pacman would download into /tmp.
    let cache = root.join("work").join("pkg");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("can't create {}: {e}", cache.display()))?;
    // A rebuilt package keeps its name, so a cached copy would not match the new repository.
    for package in repo::packages(built)? {
        let cached = cache.join(package.file_name().ok_or("missing archive name")?);
        for file in [signing::signature(&cached), cached] {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("can't remove {}: {e}", file.display()));
                }
                _ => {}
            }
        }
    }

    let conf = profile.join("pacman.conf");
    let base = std::fs::read_to_string(&conf)
        .map_err(|e| format!("can't read {}: {e}", conf.display()))?;
    let write = |path: &Path, contents: String| {
        std::fs::write(path, contents).map_err(|e| format!("can't write {}: {e}", path.display()))
    };
    let live = profile.join("airootfs/etc/pacman.conf");
    write(&live, with_repo(&base, SHIPPED_REPO, REQUIRED))?;
    let online = with_cache(&with_repo(&base, &text(built), UNCHECKED), &text(&cache));
    write(&conf, online)?;
    let sources = profile.join("sources.conf");
    let local = format!("{} {}", text(&cache), text(built));
    write(
        &sources,
        with_multilib(&with_cache(
            &with_repo(&base, &text(built), UNCHECKED),
            &local,
        )),
    )?;
    let install = profile.join("airootfs/etc/tessos/install.conf");
    write(&install, offline_config(&base))?;
    bundle(&profile, &sources, &cache, &root.join(ARCHIVES))
}

/// Lets the live system trust the development or nightly key, if `built` is signed with it. The
/// installed system gets its trust from the live one. `tessos-keyring` ships only the release key.
fn trust_keys(built: &Path, profile: &Path) -> Result<(), String> {
    let keyrings = profile.join("airootfs/usr/share/pacman/keyrings");
    for files in [signing::DEV_FILES, signing::NIGHTLY_FILES] {
        if !built.join(files[0]).is_file() {
            continue;
        }
        std::fs::create_dir_all(&keyrings)
            .map_err(|e| format!("can't create {}: {e}", keyrings.display()))?;
        for name in files {
            std::fs::copy(built.join(name), keyrings.join(name))
                .map_err(|e| format!("can't copy {name}: {e}"))?;
        }
    }
    Ok(())
}

fn with_multilib(conf: &str) -> String {
    format!("{conf}\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n")
}

fn offline_config(base: &str) -> String {
    with_multilib(&with_repo(base, SHIPPED_REPO, REQUIRED)).replace(
        "Include = /etc/pacman.d/mirrorlist",
        &format!("Server = file://{MEDIUM}{}", thin::ARCH),
    )
}

/// Resolve against an empty system. Keep Arch's databases with the matching archives so
/// pacstrap can check their signatures and the installed system inherits the sync databases.
/// Returns the repository and name of each archive.
fn bundle(
    profile: &Path,
    sources: &Path,
    cache: &Path,
    arch: &Path,
) -> Result<Vec<(String, String)>, String> {
    use packages::{Gpu, PACKAGES, SERVER, SIGNED};
    let db = profile.join("db");
    repo::clean_dir(arch)?;
    for dir in [&db, arch] {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let mut args = vec![
        "--config",
        sources.to_str().ok_or("invalid profile path")?,
        "--dbpath",
        db.to_str().ok_or("invalid database path")?,
        "--logfile",
        "/dev/null",
        "--noconfirm",
    ];
    args.extend_from_slice(PACKAGES);
    args.extend_from_slice(SERVER);
    args.extend_from_slice(SIGNED);
    for gpu in Gpu::ALL {
        args.extend_from_slice(gpu.packages());
    }
    let status = std::process::Command::new("unshare")
        .args([
            "--map-root-user",
            "--",
            "pacman",
            "-Syw",
            "--disable-sandbox",
        ])
        .args(&args)
        .status()
        .map_err(|e| format!("can't fetch installation packages: {e}"))?;
    if !status.success() {
        return Err(format!("fetching installation packages failed: {status}"));
    }
    let list = std::process::Command::new("pacman")
        .args(["-Sp", "--print-format", "%r/%f"])
        .args(&args)
        .output()
        .map_err(|e| format!("can't list installation packages: {e}"))?;
    if !list.status.success() {
        return Err(String::from_utf8_lossy(&list.stderr).into_owned());
    }
    let copy = |path: &Path| {
        let name = path.file_name().ok_or("missing archive name")?;
        let to = arch.join(name);
        // The cache may be on another file system.
        std::fs::hard_link(path, &to)
            .or_else(|_| std::fs::copy(path, &to).map(drop))
            .map_err(|e| format!("can't copy {}: {e}", path.display()))
    };
    let mut repos = Vec::new();
    for name in ["core.db", "extra.db", "multilib.db"] {
        copy(&db.join("sync").join(name))?;
    }
    for line in String::from_utf8(list.stdout)
        .map_err(|e| e.to_string())?
        .lines()
    {
        let (repo, name) = line
            .split_once('/')
            .ok_or_else(|| format!("unexpected package: {line}"))?;
        if repo == repo::NAME {
            continue;
        }
        if name.contains('/') || !name.ends_with(".pkg.tar.zst") {
            return Err(format!("unexpected archive: {name}"));
        }
        for file in [name.to_string(), format!("{name}.sig")] {
            let path = [cache, Path::new("/var/cache/pacman/pkg")]
                .iter()
                .map(|dir| dir.join(&file))
                .find(|path| path.is_file())
                .ok_or_else(|| format!("missing {file} in the package caches"))?;
            copy(&path)?;
        }
        repos.push((repo.to_string(), name.to_string()));
    }
    Ok(repos)
}

/// The pacman configuration with the TessOS repository in `dir`, ahead of Arch's.
fn with_repo(conf: &str, dir: &str, signatures: &str) -> String {
    let section = format!(
        "[{}]\nSigLevel = {signatures}\nServer = file://{dir}\n\n[core]\n",
        repo::NAME
    );
    conf.replacen("[core]\n", &section, 1)
}

/// The pacman configuration reading the system's package cache and downloading into `cache`.
fn with_cache(conf: &str, cache: &str) -> String {
    let options = format!("[options]\nCacheDir = {cache} /var/cache/pacman/pkg/\n");
    conf.replacen("[options]\n", &options, 1)
}

/// The commands of a build. The work directory is removed first because `mkarchiso` skips every
/// stage an earlier, failed build left a stamp for. Its files belong to the user's subordinate
/// ids, so removing them takes the same namespace, before and after.
fn plan(root: &Path) -> [Step; 3] {
    let path = |dir: &str| root.join(dir).display().to_string();
    let work = path("work/archiso");
    let (out, profile) = (path(LIVE), path("work/profile"));
    let step = |args: &[&str]| -> Step { args.iter().map(|s| s.to_string()).collect() };
    let remove = step(&[
        "unshare",
        "--map-auto",
        "--map-root-user",
        "--",
        "rm",
        "-rf",
        "--",
        &work,
    ]);
    let make = step(&["mkarchiso", "-r", "-w", &work, "-o", &out, &profile]);
    [remove.clone(), make, remove]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_older_isos_are_removed() {
        let dir = std::env::temp_dir().join(format!("xtask-isos-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("repo")).expect("folder");
        let names = [
            "notes-2025.01.01.iso",
            "tessos-2026.12.09-x86_64.iso",
            "tessos-2026.12.10-x86_64.iso",
            "tessos-2026.12.11-x86_64.iso",
            "tessos-2026.12.11-x86_64.iso.sig",
            "tessos-nightly-x86_64.iso",
        ];
        for name in names {
            std::fs::write(dir.join(name), "").expect("file");
        }
        remove_old(&dir).expect("removed");
        let left = names.map(|name| dir.join(name).exists());
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(left, [true, false, true, true, true, true]);
        assert_eq!(remove_old(&dir), Ok(()), "there may be no folder");
    }

    #[test]
    fn the_repository_comes_before_core() {
        assert_eq!(
            with_repo("[options]\n[core]\n", "/r", REQUIRED),
            "[options]\n[tessos]\nSigLevel = Required\nServer = file:///r\n\n[core]\n"
        );
    }

    #[test]
    fn installation_uses_only_local_servers_and_requires_signatures() {
        let config = offline_config(include_str!("../../iso/pacman.conf"));
        assert!(!config.contains("Include"));
        assert!(config.contains("SigLevel = Required DatabaseOptional"));
        assert!(
            config.contains(
                "[tessos]\nSigLevel = Required\nServer = file:///usr/share/tessos/repo\n"
            )
        );
        for repo in ["core", "extra", "multilib"] {
            assert!(config.contains(&format!(
                "[{repo}]\nServer = file:///run/archiso/bootmnt/tessos/arch"
            )));
        }
        assert!(
            config
                .lines()
                .filter(|line| line.starts_with("Server"))
                .all(|line| line.starts_with("Server = file:///"))
        );
    }

    #[test]
    fn the_iso_ends_with_the_copy_of_its_partition_table() {
        let iso = std::env::temp_dir().join(format!("xtask-trim-{}", std::process::id()));
        let mut disk = vec![0; 20 * 512];
        disk[512..520].copy_from_slice(b"EFI PART");
        disk[512 + 32] = 9;
        std::fs::write(&iso, &disk).expect("file");
        assert!(trim(&iso).is_err());
        disk[9 * 512..9 * 512 + 8].copy_from_slice(b"EFI PART");
        std::fs::write(&iso, &disk).expect("file");
        trim(&iso).expect("trimmed");
        let left = std::fs::read(&iso).expect("file");
        std::fs::remove_file(&iso).expect("cleanup");
        assert!(left == disk[..10 * 512]);
    }

    #[test]
    fn the_live_system_keeps_the_medium_with_the_packages() {
        let entry = include_str!("../../iso/efiboot/loader/entries/tessos.conf");
        assert!(entry.contains(" copytoram=n "));
    }

    #[test]
    fn the_build_cache_comes_first() {
        assert_eq!(
            with_cache("[options]\nX\n", "/repo/work/pkg"),
            "[options]\nCacheDir = /repo/work/pkg /var/cache/pacman/pkg/\nX\n"
        );
    }

    #[test]
    fn removes_the_work_directory_it_builds_in() {
        let [remove, build, tidy] = plan(Path::new("/repo"));
        assert_eq!(
            remove.last().map(String::as_str),
            Some("/repo/work/archiso")
        );
        assert_eq!(
            build.join(" "),
            "mkarchiso -r -w /repo/work/archiso -o /repo/work/live /repo/work/profile"
        );
        assert_eq!(tidy, remove);
    }
}
