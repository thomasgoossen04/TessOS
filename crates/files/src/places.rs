//! The sidebar's folders: the owner's own ones and their bookmarks, which GTK's programs share.

use std::fs;
use std::path::{Path, PathBuf};

use g1::uic::{UiIcon, tr};

use crate::paths;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) icon: UiIcon,
}

/// Home and those of the owner's folders that exist.
pub(crate) fn own() -> Vec<Place> {
    let dirs = fs::read_to_string(paths::config().join("user-dirs.dirs")).unwrap_or_default();
    let home = paths::home();
    let mut places = vec![Place {
        name: tr!("Home"),
        path: home.clone(),
        icon: UiIcon::Home,
    }];
    let own = [
        ("DESKTOP", "Desktop", tr!("Desktop"), UiIcon::Monitor),
        ("DOCUMENTS", "Documents", tr!("Documents"), UiIcon::FileText),
        ("DOWNLOAD", "Downloads", tr!("Downloads"), UiIcon::Download),
        ("MUSIC", "Music", tr!("Music"), UiIcon::Music),
        ("PICTURES", "Pictures", tr!("Pictures"), UiIcon::Image),
        ("VIDEOS", "Videos", tr!("Videos"), UiIcon::Film),
    ];
    places.extend(own.into_iter().filter_map(|(key, dir, name, icon)| {
        let path = user_dir(&dirs, key, &home).unwrap_or_else(|| home.join(dir));
        (path != home && path.is_dir()).then_some(Place { name, path, icon })
    }));
    places
}

/// The folder whose files are on the desktop. One set to the home folder itself counts as none.
pub(crate) fn desktop() -> PathBuf {
    let dirs = fs::read_to_string(paths::config().join("user-dirs.dirs")).unwrap_or_default();
    let home = paths::home();
    user_dir(&dirs, "DESKTOP", &home)
        .filter(|path| *path != home)
        .unwrap_or_else(|| home.join("Desktop"))
}

/// Reads `XDG_DOCUMENTS_DIR="$HOME/Documents"`.
fn user_dir(dirs: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let start = format!("XDG_{key}_DIR=");
    let value = dirs
        .lines()
        .find_map(|l| l.trim().strip_prefix(&start))?
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_matches('/'))),
        None => value.starts_with('/').then(|| value.into()),
    }
}

fn file() -> PathBuf {
    paths::config().join("gtk-3.0/bookmarks")
}

pub(crate) fn bookmarks() -> Vec<Place> {
    parse(&fs::read_to_string(file()).unwrap_or_default())
}

fn parse(text: &str) -> Vec<Place> {
    text.lines()
        .filter_map(|line| {
            let (uri, name) = line.split_once(' ').unwrap_or((line, ""));
            let path = paths::from_uri(uri)?;
            Some(Place {
                name: if name.is_empty() {
                    path.file_name()?.to_string_lossy().into_owned()
                } else {
                    name.into()
                },
                path,
                icon: UiIcon::Bookmark,
            })
        })
        .collect()
}

/// Adds or removes a bookmark, keeping the other lines as they are, also those of servers.
pub(crate) fn toggle_bookmark(path: &Path) -> Result<(), String> {
    let text = fs::read_to_string(file()).unwrap_or_default();
    g1::fs::write_atomic(file(), toggled(&text, path).as_bytes()).map_err(|e| e.to_string())
}

fn toggled(text: &str, path: &Path) -> String {
    let is = |line: &str| {
        let uri = line.split(' ').next().unwrap_or_default();
        paths::from_uri(uri).as_deref() == Some(path)
    };
    let mut lines: Vec<String> = text.lines().filter(|l| !is(l)).map(str::to_owned).collect();
    if lines.len() == text.lines().count() {
        lines.push(paths::uri(path));
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_keep_what_other_programs_wrote() {
        let text = "file:///srv/My%20Work Work\nsmb://nas/x\n";
        let places = parse(text);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].path, Path::new("/srv/My Work"));
        assert_eq!(places[0].name, "Work");
        let added = toggled(text, Path::new("/a"));
        assert_eq!(added, format!("{text}file:///a\n"));
        assert_eq!(toggled(&added, Path::new("/a")), text);
    }

    #[test]
    fn own_folders_can_be_elsewhere() {
        let dirs = "# x\nXDG_MUSIC_DIR=\"$HOME/Sound\"\nXDG_VIDEOS_DIR=\"/data/v\"\n";
        let home = Path::new("/home/me");
        let at = |key| user_dir(dirs, key, home);
        assert_eq!(at("MUSIC"), Some("/home/me/Sound".into()));
        assert_eq!(at("VIDEOS"), Some("/data/v".into()));
        assert_eq!(at("DESKTOP"), None);
    }
}
