//! Loading libghostty-vt's shared library.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;

use std::ffi::OsString;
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

/// Where to look, in order: `G1_GHOSTTY_VT`, next to the program, then the system's search path.
pub(crate) fn candidates() -> Vec<OsString> {
    let mut found: Vec<OsString> = Vec::new();
    found.extend(std::env::var_os("G1_GHOSTTY_VT"));
    let beside = std::env::current_exe().ok();
    if let Some(directory) = beside.as_deref().and_then(|exe| exe.parent()) {
        found.extend(NAMES.iter().map(|name| directory.join(name).into()));
    }
    found.extend(NAMES.iter().map(OsString::from));
    found
}
