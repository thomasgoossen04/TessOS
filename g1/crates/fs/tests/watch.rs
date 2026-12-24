//! The watcher against the real file system.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use g1_fs::{Change, Watcher, write_atomic};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("g1-fs-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("creates the test directory");
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Everything reported until the watcher has been quiet for a while, as paths under `temp`.
fn changes(watcher: &mut Watcher, temp: &Temp) -> Vec<(String, Change)> {
    let mut found = Vec::new();
    let mut patience = Duration::from_secs(10);
    while let Some(event) = watcher.wait_timeout(patience).expect("watches") {
        let inside = event.path.strip_prefix(&temp.0).expect("below the root");
        let parts: Vec<_> = inside.iter().map(|p| p.to_string_lossy()).collect();
        found.push((parts.join("/"), event.change));
        patience = Duration::from_millis(300);
    }
    found
}

fn event(path: &str, change: Change) -> (String, Change) {
    (path.to_owned(), change)
}

#[test]
fn a_file_is_created_modified_and_removed() {
    let temp = Temp::new("file-life");
    let mut watcher = Watcher::new(&temp.0).expect("watches");
    assert_eq!(watcher.try_next().expect("watches"), None);
    let file = temp.0.join("a");

    fs::write(&file, "1").expect("writes");
    assert_eq!(changes(&mut watcher, &temp)[0], event("a", Change::Created));
    fs::write(&file, "22").expect("writes");
    assert_eq!(changes(&mut watcher, &temp), [event("a", Change::Modified)]);
    write_atomic(&file, b"33").expect("replaces");
    assert_eq!(changes(&mut watcher, &temp), [event("a", Change::Modified)]);
    fs::remove_file(&file).expect("removes");
    assert_eq!(changes(&mut watcher, &temp), [event("a", Change::Removed)]);
}

#[test]
fn directories_made_later_are_watched_too() {
    let temp = Temp::new("new-dirs");
    let mut watcher = Watcher::new(&temp.0).expect("watches");
    fs::create_dir_all(temp.0.join("a/b")).expect("creates");
    fs::write(temp.0.join("a/b/c"), "").expect("writes");
    assert_eq!(
        changes(&mut watcher, &temp),
        [
            event("a", Change::Created),
            event("a/b", Change::Created),
            event("a/b/c", Change::Created),
        ]
    );
    fs::write(temp.0.join("a/b/d"), "").expect("writes");
    assert_eq!(
        changes(&mut watcher, &temp),
        [event("a/b/d", Change::Created)]
    );
}

#[test]
fn a_renamed_directory_is_removed_and_created_and_followed() {
    let temp = Temp::new("rename");
    fs::create_dir(temp.0.join("old")).expect("creates");
    fs::write(temp.0.join("old/f"), "").expect("writes");
    let mut watcher = Watcher::new(&temp.0).expect("watches");

    fs::rename(temp.0.join("old"), temp.0.join("new")).expect("renames");
    assert_eq!(
        changes(&mut watcher, &temp),
        [
            event("old/f", Change::Removed),
            event("old", Change::Removed),
            event("new", Change::Created),
            event("new/f", Change::Created),
        ]
    );
    fs::write(temp.0.join("new/g"), "").expect("writes");
    assert_eq!(
        changes(&mut watcher, &temp),
        [event("new/g", Change::Created)]
    );
}

#[test]
fn a_watched_file_ignores_its_neighbours_and_survives_replacement() {
    let temp = Temp::new("one-file");
    let file = temp.0.join("settings");
    fs::write(&file, "1").expect("writes");
    let mut watcher = Watcher::new(&file).expect("watches");

    fs::write(temp.0.join("other"), "").expect("writes");
    assert_eq!(
        watcher
            .wait_timeout(Duration::from_millis(300))
            .expect("watches"),
        None
    );
    write_atomic(&file, b"22").expect("replaces");
    assert_eq!(
        changes(&mut watcher, &temp),
        [event("settings", Change::Modified)]
    );
    fs::remove_file(&file).expect("removes");
    assert_eq!(
        changes(&mut watcher, &temp),
        [event("settings", Change::Removed)]
    );
    fs::write(&file, "1").expect("writes");
    assert_eq!(
        changes(&mut watcher, &temp)[0],
        event("settings", Change::Created)
    );
}

#[test]
fn removing_the_watched_directory_removes_its_contents() {
    let temp = Temp::new("root-gone");
    let root = temp.0.join("root");
    fs::create_dir(&root).expect("creates");
    fs::write(root.join("f"), "").expect("writes");
    let mut watcher = Watcher::new(&root).expect("watches");
    fs::remove_dir_all(&root).expect("removes");
    assert_eq!(
        changes(&mut watcher, &temp),
        [event("root/f", Change::Removed)]
    );
}

#[test]
fn a_missing_path_cannot_be_watched() {
    assert!(Watcher::new("/no/such/path").is_err());
}
