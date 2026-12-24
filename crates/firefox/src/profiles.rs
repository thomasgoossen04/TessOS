//! Finds the owner's Firefox profiles and puts the stylesheets into them. The theme is in files of its
//! own, which the owner's `userChrome.css` and `userContent.css` import, so what they wrote there stays.

use std::io;
use std::path::{Path, PathBuf};

use tess_ui::Appearance;

use crate::theme;

/// The file that Firefox reads, the file with the theme, and the line that imports it.
const SHEETS: [(&str, &str, &str); 2] = [
    (
        "userChrome.css",
        "tessos-chrome.css",
        "@import url(\"tessos-chrome.css\");",
    ),
    (
        "userContent.css",
        "tessos-content.css",
        "@import url(\"tessos-content.css\");",
    ),
];

/// The profiles that `profiles.ini` lists. Firefox keeps them in `~/.mozilla/firefox` where that is
/// there from before, and otherwise in the config folder.
pub(crate) fn find(home: &Path, config: &Path) -> Vec<PathBuf> {
    [
        config.join("mozilla/firefox"),
        home.join(".mozilla/firefox"),
    ]
    .iter()
    .flat_map(|root| {
        let ini = std::fs::read_to_string(root.join("profiles.ini")).unwrap_or_default();
        listed(&ini)
            .into_iter()
            .map(|path| root.join(path))
            .collect::<Vec<_>>()
    })
    .filter(|path| path.is_dir())
    .collect()
}

/// The paths of the `[ProfileN]` sections, relative to the file or absolute.
fn listed(ini: &str) -> Vec<&str> {
    let mut in_profile = false;
    let mut paths = Vec::new();
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            in_profile = line.starts_with("[Profile");
        } else if let Some(path) = line.strip_prefix("Path=")
            && in_profile
            && !path.is_empty()
        {
            paths.push(path);
        }
    }
    paths
}

fn read(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

/// Writes a file whose contents changed. One that is a link, as in a folder of dotfiles, stays one.
fn write(path: &Path, text: &str) -> io::Result<()> {
    if path.exists() && read(path)? == text {
        return Ok(());
    }
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    g1::fs::write_atomic(target, text.as_bytes()).map_err(io::Error::other)
}

fn delete(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Writes the theme into every profile. Firefox reads the files when it starts.
pub(crate) fn install(profiles: &[PathBuf], look: Appearance) -> io::Result<()> {
    let sheets = [theme::chrome(look), theme::content(look)];
    for profile in profiles {
        let chrome = profile.join("chrome");
        std::fs::create_dir_all(&chrome)?;
        for ((user, own, import), css) in SHEETS.iter().zip(&sheets) {
            write(&chrome.join(own), css)?;
            let user = chrome.join(user);
            let text = read(&user)?;
            if !text.lines().any(|line| line.trim() == *import) {
                // An import counts only above the rules.
                write(&user, &format!("{import}\n{text}"))?;
            }
        }
    }
    Ok(())
}

/// Takes the theme out of every profile, and files and folders that held nothing else.
pub(crate) fn remove(profiles: &[PathBuf]) -> io::Result<()> {
    for profile in profiles {
        let chrome = profile.join("chrome");
        for (user, own, import) in SHEETS {
            let user = chrome.join(user);
            let text = read(&user)?;
            let kept: String = text
                .split_inclusive('\n')
                .filter(|line| line.trim() != import)
                .collect();
            if kept.trim().is_empty() && kept != text {
                delete(&user)?;
            } else if kept != text {
                write(&user, &kept)?;
            }
            delete(&chrome.join(own))?;
        }
        // It fails when the owner has other files there.
        let _ = std::fs::remove_dir(&chrome);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_profiles_are_listed() {
        let ini = "[Install4F]\nDefault=a.release\n[Profile0]\nName=x\nIsRelative=1\nPath=a.release\n\
                   [General]\nPath=no\n[Profile1]\nIsRelative=0\nPath=/data/b\n";
        assert_eq!(listed(ini), ["a.release", "/data/b"]);
    }

    #[test]
    fn the_owners_styles_stay() {
        let home = std::env::temp_dir().join(format!("tess-firefox-{}", std::process::id()));
        let root = home.join(".config/mozilla/firefox");
        let (own, new) = (root.join("a.own/chrome"), root.join("b.new"));
        std::fs::create_dir_all(&own).expect("scratch");
        std::fs::create_dir_all(&new).expect("scratch");
        std::fs::write(own.join("userChrome.css"), "#x { color: red }\n").expect("own style");
        let ini = "[Profile0]\nPath=a.own\n[Profile1]\nPath=b.new\n[Profile2]\nPath=gone\n";
        std::fs::write(root.join("profiles.ini"), ini).expect("profiles.ini");

        let profiles = find(&home, &home.join(".config"));
        assert_eq!(profiles.len(), 2);
        let look = Appearance::default();
        install(&profiles, look).expect("install");
        install(&profiles, look).expect("install again");
        let text = std::fs::read_to_string(own.join("userChrome.css")).expect("user file");
        assert_eq!(text, format!("{}\n#x {{ color: red }}\n", SHEETS[0].2));
        let css = std::fs::read_to_string(new.join("chrome/tessos-chrome.css")).expect("theme");
        assert_eq!(css, theme::chrome(look));

        remove(&profiles).expect("remove");
        let text = std::fs::read_to_string(own.join("userChrome.css")).expect("user file");
        assert_eq!(text, "#x { color: red }\n");
        assert!(!own.join("tessos-chrome.css").exists());
        assert!(!new.join("chrome").exists());
        std::fs::remove_dir_all(home).expect("remove scratch");
    }
}
