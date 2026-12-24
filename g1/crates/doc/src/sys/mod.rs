//! Where the system keeps its fonts.

use std::path::{Path, PathBuf};

/// Every TrueType file in the system's and the user's font directories.
pub(crate) fn font_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for directory in font_directories() {
        collect(&directory, 4, &mut files);
    }
    files
}

fn collect(directory: &Path, depth: u8, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect(&path, depth - 1, files);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf"))
        {
            files.push(path);
        }
    }
}

fn under(variable: &str, directories: &[&str]) -> Vec<PathBuf> {
    let base = std::env::var_os(variable).map(PathBuf::from);
    base.iter()
        .flat_map(|base| directories.iter().map(|d| base.join(d)))
        .collect()
}

#[cfg(target_os = "windows")]
fn font_directories() -> Vec<PathBuf> {
    let mut directories = under("WINDIR", &["Fonts"]);
    directories.extend(under("LOCALAPPDATA", &[r"Microsoft\Windows\Fonts"]));
    directories
}

#[cfg(target_os = "macos")]
fn font_directories() -> Vec<PathBuf> {
    let mut directories = under("HOME", &["Library/Fonts"]);
    directories.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
    directories
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn font_directories() -> Vec<PathBuf> {
    let mut directories = under("HOME", &[".local/share/fonts", ".fonts"]);
    directories.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
    directories
}
