//! What yay runs in place of makepkg. Every makepkg call runs the PKGBUILD's code, so each is
//! checked; the owner's yes holds until the PKGBUILD changes.

use crate::list;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;

const MAKEPKG: &str = "/usr/bin/makepkg";

/// The names the package in `dir` goes by: the folder yay cloned it into and what its `.SRCINFO`
/// says, which is read without running anything.
fn names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    names.extend(dir.file_name().and_then(|n| n.to_str()).map(str::to_owned));
    let info = std::fs::read_to_string(dir.join(".SRCINFO")).unwrap_or_default();
    for line in info.lines() {
        if let Some((key, value)) = line.split_once('=')
            && matches!(key.trim(), "pkgbase" | "pkgname")
        {
            names.insert(value.trim().to_owned());
        }
    }
    names
}

/// Whether the package in `dir` may be built. `ask` is put the listed names.
fn allowed(
    dir: &Path,
    cache: &Path,
    listed: &BTreeSet<String>,
    ask: &dyn Fn(&str) -> Result<bool, String>,
) -> Result<bool, String> {
    let found: Vec<String> = names(dir)
        .into_iter()
        .filter(|name| listed.contains(name))
        .collect();
    let Some(first) = found.first() else {
        return Ok(true);
    };
    let script = std::fs::read(dir.join("PKGBUILD")).map_err(|e| e.to_string())?;
    let mark = cache.join("allowed").join(first.replace('/', "_"));
    if std::fs::read(&mark).is_ok_and(|seen| seen == script) {
        return Ok(true);
    }
    let yes = ask(&found.join(", "))?;
    if yes {
        std::fs::create_dir_all(cache.join("allowed")).map_err(|e| e.to_string())?;
        std::fs::write(mark, script).map_err(|e| e.to_string())?;
    }
    Ok(yes)
}

/// Asks on the terminal, not on stdin and stdout, which yay uses.
fn ask(names: &str) -> Result<bool, String> {
    let fail = |e| format!("{names} is listed as compromised and there is no terminal to ask: {e}");
    let mut tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(fail)?;
    write!(
        tty,
        "\nWARNING: {names} is on a list of compromised AUR packages.\n\
         Read its PKGBUILD and .install files before going on. Build it anyway? [y/N] "
    )
    .map_err(fail)?;
    let mut answer = String::new();
    BufReader::new(tty).read_line(&mut answer).map_err(fail)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

/// Becomes makepkg, unless the owner refuses the package.
pub(crate) fn run(
    args: impl Iterator<Item = OsString>,
    cache: &Path,
    sources: &Path,
) -> Result<bool, String> {
    let dir = std::env::current_dir().map_err(|e| e.to_string())?;
    if dir.join("PKGBUILD").is_file() {
        match list::load(sources, cache, &list::fetch) {
            Ok(listed) => {
                if !allowed(&dir, cache, &listed, &ask)? {
                    return Err("not built".into());
                }
            }
            // Being offline or a list moving must not stop every build.
            Err(error) => {
                #[allow(clippy::print_stderr)]
                {
                    eprintln!("tess-aur: not checked: {error}");
                }
            }
        }
    }
    Err(format!(
        "can't run makepkg: {}",
        std::process::Command::new(MAKEPKG).args(args).exec()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_listed_package_is_asked_about_until_its_script_changes() {
        let dir = std::env::temp_dir().join(format!("tess-aur-build-{}", std::process::id()));
        let package = dir.join("tool");
        std::fs::create_dir_all(&package).expect("dir");
        std::fs::write(package.join("PKGBUILD"), "one").expect("script");
        std::fs::write(
            package.join(".SRCINFO"),
            "pkgbase = tool\n\tpkgname = tool-bad\n",
        )
        .expect("info");
        let asked = Cell::new(0);
        let listed = BTreeSet::from(["tool-bad".to_string()]);
        let check = |yes| {
            allowed(&package, &dir.join("cache"), &listed, &|_| {
                asked.set(asked.get() + 1);
                Ok(yes)
            })
            .expect("check")
        };
        assert!(!check(false));
        assert!(check(true) && check(false));
        std::fs::write(package.join("PKGBUILD"), "two").expect("script");
        assert!(!check(false));
        assert_eq!(asked.get(), 3);
        assert!(allowed(&package, &dir, &BTreeSet::new(), &|_| Ok(false)).expect("unlisted"));
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
