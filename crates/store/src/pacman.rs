//! Shared Arch (`pacman`) and AUR (`yay`) package queries, update checks and operations.
//!
//! Parsing functions take `&str` so they are unit-tested without touching a live system.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use g1::uic::tr;

/// Where a package comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PkgSource {
    Official,
    TessOs,
    Aur,
}

impl PkgSource {
    pub fn label(self) -> &'static str {
        match self {
            PkgSource::Official => "Official",
            PkgSource::TessOs => "TessOS",
            PkgSource::Aur => "AUR",
        }
    }

    pub fn translated_label(self) -> String {
        match self {
            PkgSource::Official => tr!("Official"),
            PkgSource::TessOs => "TessOS".into(),
            PkgSource::Aur => "AUR".into(),
        }
    }
}

/// One installed package read from `pacman -Q`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPkg {
    pub name: String,
    pub version: String,
    pub explicit: bool,
    pub foreign: bool,
    pub forked: bool,
    pub is_tess: bool,
    pub name_lower: String,
}

/// One package returned from a repository or AUR search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub name: String,
    pub repo: String,
    pub version: String,
    pub description: String,
    pub source: PkgSource,
    pub installed: bool,
}

/// One pending package update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingUpdate {
    pub name: String,
    pub current: String,
    pub available: String,
    pub source: PkgSource,
}

/// Summary of available system, TessOS and AUR updates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    pub updates: Vec<PendingUpdate>,
    pub note: Option<String>,
    /// The TessOS apps built from the owner's source, with their versions. The repository never
    /// updates them.
    pub forks: Vec<(String, String)>,
}

impl UpdateReport {
    pub fn count(&self) -> usize {
        self.updates.len()
    }

    pub fn tess_count(&self) -> usize {
        self.updates
            .iter()
            .filter(|u| u.source == PkgSource::TessOs)
            .count()
    }

    pub fn official_count(&self) -> usize {
        self.updates
            .iter()
            .filter(|u| u.source == PkgSource::Official)
            .count()
    }

    pub fn aur_count(&self) -> usize {
        self.updates
            .iter()
            .filter(|u| u.source == PkgSource::Aur)
            .count()
    }
}

/// Checks whether `name` is a valid Arch package name (no flags or shell metacharacters).
pub fn is_valid_pkg_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'_' | b'+' | b'-'))
}

/// Reads all installed packages via `pacman -Q`, `-Qe` and `-Qm`.
pub fn read_installed() -> Vec<InstalledPkg> {
    let all = run_stdout("pacman", &["-Q"]).unwrap_or_default();
    let explicit = run_stdout("pacman", &["-Qq", "-e"]).unwrap_or_default();
    let foreign = run_stdout("pacman", &["-Qq", "-m"]).unwrap_or_default();
    parse_installed(&all, &explicit, &foreign)
}

pub fn parse_installed(all: &str, explicit_list: &str, foreign_list: &str) -> Vec<InstalledPkg> {
    let explicit_set: HashSet<&str> = explicit_list.lines().map(str::trim).collect();
    let foreign_set: HashSet<&str> = foreign_list.lines().map(str::trim).collect();
    let mut pkgs = Vec::new();
    for line in all.lines() {
        let Some((name, version)) = line.trim().split_once(' ') else {
            continue;
        };
        let is_tess = name.starts_with("tess-");
        let forked = is_tess && version.contains(':');
        pkgs.push(InstalledPkg {
            name: name.to_string(),
            version: version.to_string(),
            explicit: explicit_set.contains(name),
            foreign: foreign_set.contains(name),
            forked,
            is_tess,
            name_lower: name.to_lowercase(),
        });
    }
    pkgs.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
    pkgs
}

/// Searches official repositories (`pacman -Ss`) and optionally the AUR (`yay -Ss --aur`).
pub fn search_packages(query: &str, include_aur: bool) -> Result<Vec<SearchResult>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let mut results = Vec::new();
    if let Ok(out) = run_stdout("pacman", &["-Ss", "--", q]) {
        results.extend(parse_search_output(&out));
    }
    if include_aur && let Ok(out) = run_stdout("yay", &["-Ss", "--aur", "--", q]) {
        results.extend(parse_search_output(&out));
    }
    // Deduplicate by (name, source) while preserving relevance order.
    let mut seen = HashSet::new();
    results.retain(|r| seen.insert((r.name.clone(), r.source)));
    Ok(results)
}

/// Parses `pacman -Ss` / `yay -Ss` two-line-per-package output.
pub fn parse_search_output(text: &str) -> Vec<SearchResult> {
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(header) = lines.next() {
        if header.starts_with(' ') || header.starts_with('\t') || header.trim().is_empty() {
            continue;
        }
        let Some((repo, rest)) = header.split_once('/') else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let version = parts.next().unwrap_or("").to_string();
        let lower_rest = rest.to_lowercase();
        let installed = lower_rest.contains("[installed");
        let description = match lines.peek() {
            Some(next) if next.starts_with(' ') || next.starts_with('\t') => {
                lines.next().unwrap_or("").trim().to_string()
            }
            _ => String::new(),
        };
        let source = if repo == "aur" {
            PkgSource::Aur
        } else if repo == "tessos" || name.starts_with("tess-") {
            PkgSource::TessOs
        } else {
            PkgSource::Official
        };
        out.push(SearchResult {
            name: name.to_string(),
            repo: repo.to_string(),
            version,
            description,
            source,
            installed,
        });
    }
    out
}

/// Checks for available official/TessOS and AUR updates without modifying the system.
pub fn check_updates() -> UpdateReport {
    let mut updates = Vec::new();
    let mut note = None;

    // `checkupdates` fetches the package lists into a copy of its own, without root. `pacman -Qu`
    // only knows the lists of the last `pacman -Sy`. They exit with 2 and 1 when there is nothing.
    match run_or_none("checkupdates", &[], 2) {
        Ok(out) => updates.extend(parse_updates(&out, false)),
        Err(error) => {
            note = Some(tr!(
                "Could not fetch the package lists, so newer updates may be missing: {error}",
                error = error
            ));
            if let Ok(out) = run_or_none("pacman", &["-Qu"], 1) {
                updates.extend(parse_updates(&out, false));
            }
        }
    }

    if let Ok(aur_out) = run_or_none("yay", &["-Qua"], 1) {
        updates.extend(parse_updates(&aur_out, true));
    }

    // Put TessOS updates first, then official, then AUR.
    updates.sort_by(|a, b| {
        source_rank(a.source)
            .cmp(&source_rank(b.source))
            .then_with(|| a.name.cmp(&b.name))
    });
    let forks = forks(&read_installed());
    UpdateReport {
        updates,
        note,
        forks,
    }
}

/// The forked apps among `installed`, with the version of the source they are built from.
pub fn forks(installed: &[InstalledPkg]) -> Vec<(String, String)> {
    let forked = installed.iter().filter(|p| p.forked);
    forked
        .map(|p| {
            let version = p.version.split_once(':').map_or("", |(_, v)| v);
            (p.name.clone(), version.to_string())
        })
        .collect()
}

fn source_rank(s: PkgSource) -> u8 {
    match s {
        PkgSource::TessOs => 0,
        PkgSource::Official => 1,
        PkgSource::Aur => 2,
    }
}

/// Parses `checkupdates`, `pacman -Qu` or `yay -Qua` lines (`name old -> new`).
pub fn parse_updates(text: &str, aur: bool) -> Vec<PendingUpdate> {
    let mut out = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 || tokens[2] != "->" {
            continue;
        }
        let name = tokens[0];
        let source = if aur {
            PkgSource::Aur
        } else if name.starts_with("tess-") {
            PkgSource::TessOs
        } else {
            PkgSource::Official
        };
        out.push(PendingUpdate {
            name: name.to_string(),
            current: tokens[1].to_string(),
            available: tokens[3].to_string(),
            source,
        });
    }
    out
}

/// Installs an official or TessOS package with `sudo pacman -S --needed --noconfirm <pkg>`, after a
/// refresh of the list of TessOS's packages.
pub fn install_official_with_sudo(password: &str, pkg: &str) -> Result<String, String> {
    if !is_valid_pkg_name(pkg) {
        return Err(tr!("invalid package name: {pkg}", pkg = pkg));
    }
    let install = [
        "/usr/bin/pacman",
        "-S",
        "--needed",
        "--noconfirm",
        "--",
        pkg,
    ];
    let command = tess_plugins::fresh(&install);
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    run_sudo(password, words[0], &words[1..])?;
    Ok(tr!("Installed {pkg}.", pkg = pkg))
}

/// Installs an AUR package using `yay` (checks `tess-aur` first if present) with a cached sudo
/// ticket from `password`.
pub fn install_aur_with_sudo(password: &str, pkg: &str) -> Result<String, String> {
    if !is_valid_pkg_name(pkg) {
        return Err(tr!("invalid package name: {pkg}", pkg = pkg));
    }
    // Validate and refresh sudo timestamp so yay's internal pacman step succeeds cleanly.
    run_sudo(password, "", &[])?;
    let out = Command::new("yay")
        .args(["-S", "--needed", "--noconfirm", "--", pkg])
        .output()
        .map_err(|e| tr!("can't run yay: {error}", error = e))?;
    if out.status.success() {
        Ok(tr!("Installed {pkg} from AUR.", pkg = pkg))
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            tr!("yay failed to install {pkg}.", pkg = pkg)
        } else {
            err
        })
    }
}

/// Removes an installed package with `sudo pacman -Rs --noconfirm <pkg>`.
pub fn remove_with_sudo(password: &str, pkg: &str) -> Result<String, String> {
    if !is_valid_pkg_name(pkg) {
        return Err(tr!("invalid package name: {pkg}", pkg = pkg));
    }
    run_sudo(
        password,
        "/usr/bin/pacman",
        &["-Rs", "--noconfirm", "--", pkg],
    )?;
    Ok(tr!("Removed {pkg}.", pkg = pkg))
}

/// What removing `pkg` removes, itself included: `pacman -Rs` also takes the dependencies nothing
/// else needs. The error says why `pacman` refuses. `--print` changes nothing and needs no root.
pub fn removal(pkg: &str) -> Result<Vec<String>, String> {
    if !is_valid_pkg_name(pkg) {
        return Err(tr!("invalid package name: {pkg}", pkg = pkg));
    }
    let out = Command::new("/usr/bin/pacman")
        .args(["-Rs", "--print", "--print-format", "%n", "--", pkg])
        // The reasons for a refusal are read below.
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("pacman: {e}"))?;
    parse_removal(
        pkg,
        out.status.success(),
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    )
}

/// Reads what [`removal`] asked of `pacman`, run in the C locale.
pub fn parse_removal(pkg: &str, ok: bool, out: &str, errors: &str) -> Result<Vec<String>, String> {
    if ok {
        let names = out.lines().map(str::trim);
        return Ok(names
            .filter(|name| is_valid_pkg_name(name))
            .map(str::to_owned)
            .collect());
    }
    // `:: removing a breaks dependency 'a' required by b`
    let needed: BTreeSet<&str> = out
        .lines()
        .filter(|line| line.starts_with(":: "))
        .filter_map(|line| line.rsplit_once(" required by "))
        .map(|(_, by)| by.trim())
        .collect();
    if needed.is_empty() {
        let said = format!("{}\n{}", errors.trim(), out.trim());
        Err(said.trim().to_owned())
    } else {
        let others: Vec<&str> = needed.into_iter().collect();
        Err(needed_by(pkg, &others))
    }
}

fn needed_by(pkg: &str, others: &[&str]) -> String {
    tr!(
        "{pkg} can't be removed, since these need it: {others}",
        pkg = pkg,
        others = others.join(", ")
    )
}

/// Sample answers of [`removal`] for `--simulate` mode.
pub fn simulated_removal(pkg: &str) -> Result<Vec<String>, String> {
    let along: &[&str] = match pkg {
        "hyprland" => return Err(needed_by(pkg, &["tess-shell"])),
        "firefox" => &["mailcap", "libxss"],
        _ => &[],
    };
    Ok([pkg]
        .iter()
        .chain(along)
        .map(|name| (*name).to_owned())
        .collect())
}

/// Runs `yay -Sua --noconfirm` to apply pending AUR updates, passing on the lines it prints.
pub fn run_aur_updates(on_line: impl FnMut(&str)) -> Result<(), String> {
    let mut yay = Command::new("yay");
    yay.args(["-Sua", "--noconfirm"]);
    let (status, said) =
        follow(&mut yay, None, on_line).map_err(|e| tr!("can't run yay: {error}", error = e))?;
    if status.success() {
        Ok(())
    } else if said.is_empty() {
        Err(tr!("AUR updates failed."))
    } else {
        Err(said)
    }
}

/// Runs `command` with `input`, passing on each line it prints, and returns its status and errors.
/// The output goes through files, since a program that installs packages must not be stopped by a
/// broken pipe when the window that shows it is closed.
pub fn follow(
    command: &mut Command,
    input: Option<&str>,
    mut on_line: impl FnMut(&str),
) -> std::io::Result<(ExitStatus, String)> {
    let (output, errors) = (unnamed_file()?, unnamed_file()?);
    let mut child = command
        .stdin(match input {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()?;
    if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
        drop(stdin.write_all(input.as_bytes()));
    }
    let (mut at, mut rest) = (0, Vec::new());
    loop {
        let status = child.try_wait()?;
        at += read_from(&output, at, &mut rest)?;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = rest.drain(..=end).collect();
            on_line(String::from_utf8_lossy(&line).trim_end());
        }
        if let Some(status) = status {
            let mut said = Vec::new();
            read_from(&errors, 0, &mut said)?;
            return Ok((status, String::from_utf8_lossy(&said).trim().to_owned()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Appends what `file` holds after `at` and returns its length. The program writes at the position
/// it shares with `file`, so that stays as it is.
fn read_from(file: &File, at: u64, into: &mut Vec<u8>) -> std::io::Result<u64> {
    let mut buffer = [0; 8192];
    let mut read = 0;
    loop {
        match file.read_at(&mut buffer, at + read)? {
            0 => return Ok(read),
            n => {
                into.extend_from_slice(&buffer[..n]);
                read += n as u64;
            }
        }
    }
}

/// A file only this program and those it starts can reach.
fn unnamed_file() -> std::io::Result<File> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tess-store-{}-{n}", std::process::id()));
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// Whether `password` is the owner's. `-k` keeps a password `sudo` remembers from answering for
/// this one.
pub fn check_password(password: &str) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(tr!("Enter your account password."));
    }
    let mut sudo = Command::new("/usr/bin/sudo");
    sudo.args(["-k", "-S", "-p", "", "-v"]);
    let (status, said) = follow(&mut sudo, Some(&format!("{password}\n")), |_| {})
        .map_err(|e| tr!("can't run sudo: {error}", error = e))?;
    if status.success() {
        return Ok(());
    }
    let lower = said.to_lowercase();
    if lower.contains("incorrect password") || lower.contains("try again") {
        Err(tr!("That password is wrong."))
    } else if said.is_empty() {
        Err(tr!("{program} failed.", program = "sudo"))
    } else {
        Err(said)
    }
}

/// Runs a command via `sudo -S -p ""`; with an empty `program`, validates the password (`sudo -v`).
pub fn run_sudo(password: &str, program: &str, args: &[&str]) -> Result<(), String> {
    follow_sudo(password, program, args, |_| {})
}

/// Does what `run_sudo` does and passes on each line the program prints.
pub fn follow_sudo(
    password: &str,
    program: &str,
    args: &[&str],
    on_line: impl FnMut(&str),
) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(tr!("Enter your account password."));
    }
    let mut cmd = Command::new("/usr/bin/sudo");
    cmd.args(["-S", "-p", ""]);
    if program.is_empty() {
        cmd.arg("-v");
    } else {
        cmd.arg("--").arg(program).args(args);
    }
    let (status, said) = follow(&mut cmd, Some(&format!("{password}\n")), on_line)
        .map_err(|e| tr!("can't run sudo: {error}", error = e))?;
    if status.success() {
        return Ok(());
    }
    let lower = said.to_lowercase();
    if lower.contains("incorrect password") || lower.contains("try again") {
        Err(tr!("That password is wrong."))
    } else if said.is_empty() {
        Err(tr!("{program} failed.", program = program))
    } else {
        Err(said)
    }
}

/// Builds a map of installed package names to versions for fast membership checks.
pub fn installed_map(pkgs: &[InstalledPkg]) -> HashMap<String, String> {
    pkgs.iter()
        .map(|p| (p.name.clone(), p.version.clone()))
        .collect()
}

/// Sample installed packages for `--simulate` mode.
pub fn simulated_installed() -> Vec<InstalledPkg> {
    let entries = [
        ("firefox", "134.0-1", true, false),
        ("ghostty", "1.1.0-1", true, false),
        ("hyprland", "0.46.2-1", true, false),
        ("linux", "6.12.4.arch1-1", true, false),
        ("mailcap", "2.1.54-2", false, false),
        ("neovim", "0.10.3-1", true, false),
        ("tess-agent", "0.1.3-1", true, false),
        ("tess-bar", "0.1.9-1", true, false),
        ("tess-settings", "0.1.3-1", true, false),
        ("tess-shell", "0.1.7-1", true, false),
        ("tess-store", "0.1.0-1", true, false),
        ("tess-tasks", "0.1.0-1", true, false),
        ("yay", "12.4.2-1", true, true),
    ];
    entries
        .into_iter()
        .map(|(name, ver, explicit, foreign)| {
            let is_tess = name.starts_with("tess-");
            InstalledPkg {
                name: name.into(),
                version: ver.into(),
                explicit,
                foreign,
                forked: false,
                is_tess,
                name_lower: name.to_lowercase(),
            }
        })
        .collect()
}

/// Sample updates for `--simulate` mode (shared by `tess-store` and `tess-settings`).
pub fn simulated_updates() -> UpdateReport {
    UpdateReport {
        updates: vec![
            PendingUpdate {
                name: "tess-bar".into(),
                current: "0.1.8-1".into(),
                available: "0.1.9-1".into(),
                source: PkgSource::TessOs,
            },
            PendingUpdate {
                name: "tess-settings".into(),
                current: "0.1.2-1".into(),
                available: "0.1.3-1".into(),
                source: PkgSource::TessOs,
            },
            PendingUpdate {
                name: "firefox".into(),
                current: "133.0.3-1".into(),
                available: "134.0-1".into(),
                source: PkgSource::Official,
            },
            PendingUpdate {
                name: "linux".into(),
                current: "6.12.1.arch1-1".into(),
                available: "6.12.4.arch1-1".into(),
                source: PkgSource::Official,
            },
            PendingUpdate {
                name: "mesa".into(),
                current: "1:24.3.1-1".into(),
                available: "1:24.3.2-1".into(),
                source: PkgSource::Official,
            },
            PendingUpdate {
                name: "zen-browser-bin".into(),
                current: "1.0.2-1".into(),
                available: "1.0.3-1".into(),
                source: PkgSource::Aur,
            },
        ],
        note: None,
        forks: vec![("tess-clock".into(), "0.1.2-1".into())],
    }
}

/// Sample search results for `--simulate` mode.
pub fn simulated_search(query: &str, installed: &HashMap<String, String>) -> Vec<SearchResult> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    for app in crate::catalog::FEATURED {
        if app.title.to_lowercase().contains(&q)
            || app.package.to_lowercase().contains(&q)
            || app.summary.to_lowercase().contains(&q)
        {
            let repo = match app.source {
                PkgSource::Official => "extra",
                PkgSource::TessOs => "tessos",
                PkgSource::Aur => "aur",
            };
            results.push(SearchResult {
                name: app.package.into(),
                repo: repo.into(),
                version: installed
                    .get(app.package)
                    .cloned()
                    .unwrap_or_else(|| "1.0.0-1".into()),
                description: app.translated_summary(),
                source: app.source,
                installed: installed.contains_key(app.package),
            });
        }
    }
    results
}

/// The packages among `names` that are neither installed nor in the package lists.
pub(crate) fn unavailable<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let known = |name: &&&str| {
        ["-Qq", "-Si"]
            .iter()
            .any(|list| run_stdout("pacman", &[list, "--", name]).is_ok())
    };
    names.iter().filter(|name| !known(name)).copied().collect()
}

fn run_stdout(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// What `program` prints; nothing when it exits with `none`, its code for an empty answer.
fn run_or_none(program: &str, args: &[&str], none: i32) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() || out.status.code() == Some(none) {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_followed_program_passes_on_its_lines_and_errors() {
        let mut lines = Vec::new();
        let script = "read word; echo $word; sleep 0.3; printf 'two\\nend\\n'; echo no >&2; exit 3";
        let mut command = Command::new("sh");
        let done = follow(command.args(["-c", script]), Some("one\n"), |line| {
            lines.push(line.to_owned());
        });
        let (status, said) = done.expect("sh");
        assert_eq!((status.code(), said.as_str()), (Some(3), "no"));
        assert_eq!(lines, ["one", "two", "end"]);
    }

    #[test]
    fn a_removal_lists_what_goes_or_who_needs_it() {
        assert_eq!(
            parse_removal("blender", true, "blender\nusd\npython-jinja\n", ""),
            Ok(vec!["blender".into(), "usd".into(), "python-jinja".into()])
        );
        let refused = "\
:: removing btrfs-progs breaks dependency 'btrfs-progs' required by snapper
:: removing btrfs-progs breaks dependency 'btrfs-progs' required by snap-pac
:: removing btrfs-progs breaks dependency 'libbtrfs.so=0-64' required by snapper
";
        let failed = "error: failed to prepare transaction (could not satisfy dependencies)\n";
        assert_eq!(
            parse_removal("btrfs-progs", false, refused, failed),
            Err("btrfs-progs can't be removed, since these need it: snap-pac, snapper".into())
        );
        assert_eq!(
            parse_removal("nope", false, "", "error: target not found: nope\n"),
            Err("error: target not found: nope".into())
        );
    }

    #[test]
    fn validates_package_names() {
        assert!(is_valid_pkg_name("firefox"));
        assert!(is_valid_pkg_name("gtk3+extra"));
        assert!(is_valid_pkg_name("visual-studio-code-bin"));
        assert!(!is_valid_pkg_name(""));
        assert!(!is_valid_pkg_name("--noconfirm"));
        assert!(!is_valid_pkg_name("foo; rm -rf /"));
        assert!(!is_valid_pkg_name("foo bar"));
    }

    #[test]
    fn parses_pacman_and_yay_search_output() {
        let sample = "\
extra/firefox 134.0-1 [installed]
    Fast, Private & Safe Web Browser
tessos/tess-tasks 0.1.0-1
    The TessOS task manager and system monitor
aur/zen-browser-bin 1.0.3-1 (+210 8.5)
    Performance oriented Firefox-based web browser
";
        let res = parse_search_output(sample);
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].name, "firefox");
        assert!(res[0].installed);
        assert_eq!(res[0].source, PkgSource::Official);
        assert_eq!(res[1].source, PkgSource::TessOs);
        assert_eq!(res[2].source, PkgSource::Aur);
        assert!(!res[2].installed);
    }

    #[test]
    fn a_failed_check_is_not_an_empty_answer() {
        let run = |script| run_or_none("sh", &["-c", script], 2);
        assert_eq!(run("echo a"), Ok("a\n".into()));
        assert_eq!(run("exit 2"), Ok(String::new()));
        assert_eq!(run("echo no lists >&2; exit 1"), Err("no lists".into()));
    }

    #[test]
    fn parses_updates_and_classifies_sources() {
        let official = "firefox 133.0-1 -> 134.0-1\ntess-bar 0.1.8-1 -> 0.1.9-1\n";
        let aur = "zen-browser-bin 1.0.2-1 -> 1.0.3-1\n";
        let mut list = parse_updates(official, false);
        list.extend(parse_updates(aur, true));
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].source, PkgSource::Official);
        assert_eq!(list[1].source, PkgSource::TessOs);
        assert_eq!(list[2].source, PkgSource::Aur);
    }

    #[test]
    fn parses_installed_and_detects_forks() {
        let all = "firefox 134.0-1\ntess-bar 1:0.1.9-1\nyay 12.4.2-1\n";
        let explicit = "firefox\ntess-bar\nyay\n";
        let foreign = "yay\n";
        let list = parse_installed(all, explicit, foreign);
        assert_eq!(list.len(), 3);
        let bar = list.iter().find(|p| p.name == "tess-bar").expect("bar");
        assert!(bar.is_tess);
        assert!(bar.forked);
        assert_eq!(forks(&list), [("tess-bar".into(), "0.1.9-1".into())]);
        let yay = list.iter().find(|p| p.name == "yay").expect("yay");
        assert!(yay.foreign);
    }
}
