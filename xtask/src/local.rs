//! `cargo xtask local`: builds packages into `out/local`, for `install_local.sh`. Only those with
//! changed inputs are built, unless `--all` is given. What went into a program is what Cargo wrote
//! down when it built it (`target/release/<program>.d`), so a change to a crate only concerns the
//! programs that have it. The packages stay unsigned: pacman refuses a file whose signature is from
//! a key it doesn't trust.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::repo::{
    archive_pkg_name, clean_dir, expected_archives, makepkg, packages, run_makepkg,
    walk_newest_mtime,
};

/// Packages made at once. Cargo builds one after another; the rest of the work is packing.
const JOBS: usize = 4;

struct Package<'a> {
    name: &'a str,
    dir: PathBuf,
    archives: Vec<PathBuf>,
}

pub(crate) fn build(root: &Path, args: &[&str]) -> Result<(), String> {
    let all = args.contains(&"--all");
    let names: BTreeSet<&str> = args.iter().copied().filter(|a| *a != "--all").collect();
    if let Some(option) = names.iter().find(|name| name.starts_with('-')) {
        return Err(format!("there is no option {option}"));
    }
    let names: Vec<&str> = names.into_iter().collect();
    if names.is_empty() {
        return Err("which packages?".into());
    }
    let out = root.join("out").join("local");
    let work = root.join("work").join("makepkg");
    for dir in [&out, &work] {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }

    // Reading a PKGBUILD starts a few programs, so all are read at the same time.
    let found = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    in_parallel(threads, &names, |name| {
        let dir = root.join("pkg").join(name);
        if !dir.join("PKGBUILD").is_file() {
            return Err(format!("no PKGBUILD found at {}", dir.display()));
        }
        let archives = expected_archives(&dir, &out, &work)?;
        lock(&found).push(Package {
            name,
            dir,
            archives,
        });
        Ok(())
    })?;
    let mut found = found.into_inner().unwrap_or_else(|e| e.into_inner());
    found.sort_by_key(|package| package.name);

    let stale: Vec<&Package> = found
        .iter()
        .filter(|package| all || is_stale(root, &out, package))
        .collect();
    println!(
        "{} to build, {} up to date",
        stale.len(),
        found.len() - stale.len()
    );
    let alone = stale.len() == 1;
    let done = AtomicUsize::new(0);
    in_parallel(JOBS, &stale, |package| {
        clean_dir(&work.join(package.name))?;
        if alone {
            run_makepkg(&package.dir, &out, &work)?;
        } else {
            quietly(package, &out, &work)?;
        }
        let manifests = manifests(root, &inputs(root, package).files);
        let path = manifests_file(&out, package.name);
        std::fs::write(&path, manifests)
            .map_err(|e| format!("can't write {}: {e}", path.display()))?;
        let done = done.fetch_add(1, Ordering::Relaxed) + 1;
        println!("== {} ({done} of {})", package.name, stale.len());
        Ok(())
    })?;

    // Those of earlier versions.
    for existing in packages(&out)? {
        let file = existing.file_name().and_then(|n| n.to_str());
        let name = file.and_then(archive_pkg_name);
        if found
            .iter()
            .any(|p| Some(p.name) == name && !p.archives.contains(&existing))
        {
            let _ = std::fs::remove_file(&existing);
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `job` for each item on up to `threads` threads. After a failure no further one starts.
fn in_parallel<T: Sync>(
    threads: usize,
    items: &[T],
    job: impl Fn(&T) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = job(item) {
                        lock(&failed).get_or_insert(e);
                        next.store(items.len(), Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(|e| e.into_inner());
    failed.map_or(Ok(()), Err)
}

/// Builds a package and shows what was printed only when that fails, as others build beside it.
fn quietly(package: &Package, out: &Path, work: &Path) -> Result<(), String> {
    let output = makepkg(&package.dir, out, work)
        .output()
        .map_err(|e| format!("can't run makepkg: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{}{}makepkg failed in {}: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        package.dir.display(),
        output.status
    ))
}

#[derive(Default)]
struct Inputs {
    /// The sources of the programs, from Cargo. A build script may name a folder.
    files: Vec<PathBuf>,
    /// What the PKGBUILD takes from the checkout besides them.
    others: Vec<PathBuf>,
    /// A crate's programs weren't built here before.
    unknown: bool,
}

fn inputs(root: &Path, package: &Package) -> Inputs {
    let mut inputs = Inputs::default();
    inputs.others.push(package.dir.clone());
    let pkgbuild = std::fs::read_to_string(package.dir.join("PKGBUILD")).unwrap_or_default();
    for path in checkout_paths(&pkgbuild) {
        // Each crate's version is in the archive's name, and the rest of its manifest in `manifests`.
        if !path.starts_with("target") && !path.ends_with("Cargo.toml") {
            inputs.others.push(root.join(path));
        }
    }
    if package.name == "tess-source" {
        let parts = [
            "crates", "g1", "plugins", "pkg", "iso", "xtask", "assets", "docs",
        ];
        inputs.others.extend(parts.map(|part| root.join(part)));
        inputs
            .others
            .extend(["Cargo.toml", "Cargo.lock"].map(|file| root.join(file)));
    }
    let built = programs(&root.join("target").join("release"));
    for name in cargo_packages(&pkgbuild) {
        let folder = root.join("crates").join(name.trim_start_matches("tess-"));
        let sources = folder.join("src");
        let own = |file: &PathBuf| {
            *file == sources.join("main.rs") || file.starts_with(sources.join("bin"))
        };
        let before = inputs.files.len();
        for files in built.iter().filter(|files| files.iter().any(own)) {
            inputs.files.extend(files.iter().cloned());
        }
        inputs.unknown |= inputs.files.len() == before;
    }
    inputs.files.sort();
    inputs.files.dedup();
    inputs
}

fn is_stale(root: &Path, out: &Path, package: &Package) -> bool {
    let built = |archive: &PathBuf| std::fs::metadata(archive).and_then(|m| m.modified()).ok();
    let times: Option<Vec<SystemTime>> = package.archives.iter().map(built).collect();
    let Some(built) = times.and_then(|times| times.into_iter().min()) else {
        return true;
    };
    let inputs = inputs(root, package);
    // One that is gone was moved or removed since.
    if inputs.unknown || inputs.files.iter().any(|file| !file.exists()) {
        return true;
    }
    let mut newest = None;
    for path in inputs.files.iter().chain(&inputs.others) {
        walk_newest_mtime(path, &mut newest);
    }
    let before = std::fs::read_to_string(manifests_file(out, package.name));
    newest.is_some_and(|newest| newest > built)
        || before.ok().as_deref() != Some(&manifests(root, &inputs.files))
}

fn manifests_file(out: &Path, name: &str) -> PathBuf {
    out.join(format!("{name}.manifests"))
}

/// What the manifests of the crates that `files` are from say, with the crates from crates.io. The
/// versions of our own crates are left out: a new one alone changes no program.
fn manifests(root: &Path, files: &[PathBuf]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let crates: BTreeSet<&Path> = files
        .iter()
        .filter_map(|file| {
            file.ancestors()
                .find(|dir| dir.join("Cargo.toml").is_file())
        })
        .collect();
    let mut text = external_crates(&read(&root.join("Cargo.lock")));
    text.push_str(&unversioned(&read(&root.join("Cargo.toml"))));
    text.push_str(&unversioned(&read(&root.join("g1").join("Cargo.toml"))));
    for dir in crates {
        text.push_str(&unversioned(&read(&dir.join("Cargo.toml"))));
    }
    text
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn unversioned(manifest: &str) -> String {
    let keep = |line: &&str| !line.starts_with("version = ") && !line.starts_with("members = ");
    manifest
        .lines()
        .filter(keep)
        .flat_map(|l| [l, "\n"])
        .collect()
}

/// The entries of a `Cargo.lock` that have a source; those of this checkout have none.
fn external_crates(lock: &str) -> String {
    let entries = lock.split("[[package]]").skip(1);
    entries
        .filter(|entry| entry.contains("\nsource = "))
        .collect()
}

/// The source files of each program Cargo built in `release`, from the `.d` files beside them.
fn programs(release: &Path) -> Vec<Vec<PathBuf>> {
    let files = crate::repo::entries(release).unwrap_or_default();
    let is_program = |path: &&PathBuf| {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        name.ends_with(".d") && !name.starts_with("lib")
    };
    let programs = files.iter().filter(is_program);
    programs.map(|path| sources(&read(path))).collect()
}

/// The files a `.d` file lists after its target. A space in a path is written `\ `.
fn sources(text: &str) -> Vec<PathBuf> {
    let Some((_, list)) = text.lines().next().and_then(|line| line.split_once(": ")) else {
        return Vec::new();
    };
    list.replace("\\ ", "\0")
        .split(' ')
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(path.replace('\0', " ")))
        .collect()
}

/// The crates a PKGBUILD has Cargo build.
fn cargo_packages(pkgbuild: &str) -> Vec<&str> {
    let words: Vec<&str> = pkgbuild.split_whitespace().collect();
    let pairs = words.windows(2).filter(|pair| pair[0] == "--package");
    pairs.map(|pair| pair[1]).collect()
}

/// The paths below `$_root` that a PKGBUILD names, each up to the first character that the shell
/// expands.
fn checkout_paths(pkgbuild: &str) -> Vec<String> {
    let text = pkgbuild.replace('"', "");
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    text.split("$_root/")
        .skip(1)
        .map(|rest| {
            let end = rest.find(|c| !plain(c)).unwrap_or(rest.len());
            let path = &rest[..end];
            match rest[end..].starts_with(char::is_whitespace) || end == rest.len() {
                true => path.to_owned(),
                false => path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned(),
            }
        })
        .filter(|path| !path.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_of_our_own_changes_nothing() {
        let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n[dependencies]\nb = \"1\"\n";
        let newer = manifest.replace("0.1.0", "0.1.1");
        assert_eq!(unversioned(manifest), unversioned(&newer));
        assert_ne!(
            unversioned(manifest),
            unversioned(&newer.replace("b =", "c ="))
        );
        let own = "[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n";
        let other = "[[package]]\nname = \"b\"\nversion = \"1.0.0\"\nsource = \"registry\"\n";
        let lock = format!("version = 4\n\n{own}{other}");
        assert_eq!(
            external_crates(&lock),
            external_crates(&lock.replace("0.1.0", "0.1.1"))
        );
        assert_ne!(
            external_crates(&lock),
            external_crates(&lock.replace("1.0.0", "1.0.1"))
        );
    }

    #[test]
    fn reads_what_a_pkgbuild_takes() {
        let pkgbuild = r#"
    cargo build --release --package tess-code --package tess-code-executor \
        --manifest-path "$_root/Cargo.toml" --target-dir "$_root/target"
    install -Dm755 "$_root/target/release/"{tess-a,tess-b} -t "$pkgdir/usr/bin"
    install -Dm644 "$_root/crates/code/files/a.svg" -t "$pkgdir/usr"
    for file in "$_root"/assets/wallpapers/*.{svg,webp}; do
    install -Dm644 "$_root/assets/keys/"tessos-nightly{.gpg,-trusted} -t x"#;
        assert_eq!(
            cargo_packages(pkgbuild),
            ["tess-code", "tess-code-executor"]
        );
        assert_eq!(
            checkout_paths(pkgbuild),
            [
                "Cargo.toml",
                "target",
                "target/release",
                "crates/code/files/a.svg",
                "assets/wallpapers",
                "assets/keys"
            ]
        );
    }

    #[test]
    fn reads_the_sources_of_a_program() {
        let text = "/t/release/a: /t/a/src/main.rs /t/b\\ c/lib.rs\n";
        let expected = ["/t/a/src/main.rs", "/t/b c/lib.rs"].map(PathBuf::from);
        assert_eq!(sources(text), expected);
    }

    #[test]
    fn a_failure_ends_the_work() {
        let ran = AtomicUsize::new(0);
        let result = in_parallel(1, &[1, 2, 3], |n| {
            ran.fetch_add(1, Ordering::Relaxed);
            if *n == 2 { Err("two".into()) } else { Ok(()) }
        });
        assert_eq!(result, Err("two".to_owned()));
        assert_eq!(ran.into_inner(), 2);
    }
}
