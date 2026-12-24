//! The settings file through the public API.

use std::path::PathBuf;

use g1_app::{DeJson, Error, SerJson, Settings, write_atomic};

#[derive(SerJson, DeJson, Debug, PartialEq, Clone)]
#[nserde(crate = "g1_app::nanoserde")]
struct Config {
    port: u16,
    name: String,
    token: Option<String>,
    window: Window,
}

#[derive(SerJson, DeJson, Debug, PartialEq, Clone)]
#[nserde(crate = "g1_app::nanoserde")]
struct Window {
    width: u32,
    height: u32,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            port: 8080,
            name: "demo".to_owned(),
            token: None,
            window: Window {
                width: 800,
                height: 600,
            },
        }
    }
}

/// A directory of its own, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("g1-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Temp(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("nested/settings.json")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_missing_file_gives_defaults_and_save_creates_it() {
    let temp = Temp::new("save");
    let mut settings = Settings::<Config>::open(temp.file()).expect("opens");
    assert_eq!(settings.value, Config::default());
    assert!(!temp.file().exists());

    settings.value.port = 9000;
    settings.save().expect("saves");
    assert!(
        !settings.reload().expect("reloads"),
        "its own write is no change"
    );
    let text = std::fs::read_to_string(temp.file()).expect("reads");
    assert!(text.contains("\n  \"port\": 9000"), "{text}");
    let again = Settings::<Config>::open(temp.file()).expect("opens");
    assert_eq!(again.value, settings.value);
    assert_eq!(
        std::fs::read_dir(temp.0.join("nested"))
            .expect("lists")
            .count(),
        1
    );
}

#[test]
fn fields_left_out_keep_the_structs_defaults() {
    let temp = Temp::new("partial");
    write_atomic(temp.file(), br#"{"window": {"width": 100}, "extra": 1}"#).expect("writes");
    let settings = Settings::<Config>::open(temp.file()).expect("opens");
    let mut expected = Config::default();
    expected.window.width = 100;
    assert_eq!(settings.value, expected);
}

#[test]
fn reload_follows_changes_and_removal() {
    let temp = Temp::new("reload");
    let mut settings = Settings::<Config>::open(temp.file()).expect("opens");
    assert!(!settings.reload().expect("nothing there"));

    write_atomic(temp.file(), br#"{"port": 1}"#).expect("writes");
    assert!(settings.reload().expect("reloads"));
    assert_eq!(settings.value.port, 1);
    assert!(!settings.reload().expect("unchanged"));

    std::fs::remove_file(temp.file()).expect("removes");
    assert!(settings.reload().expect("reloads"));
    assert_eq!(settings.value, Config::default());
}

#[test]
fn a_bad_file_names_the_field_and_keeps_the_value() {
    let temp = Temp::new("bad");
    write_atomic(temp.file(), br#"{"port": 1}"#).expect("writes");
    let mut settings = Settings::<Config>::open(temp.file()).expect("opens");

    write_atomic(temp.file(), br#"{"port": "high"}"#).expect("writes");
    let Err(Error::Parse { reason, .. }) = settings.reload() else {
        panic!("expected a parse error");
    };
    assert!(reason.starts_with("field \"port\""), "{reason}");
    assert_eq!(settings.value.port, 1);
    assert!(!settings.reload().expect("reported once"));

    write_atomic(temp.file(), b"port = 2").expect("writes");
    assert!(matches!(settings.reload(), Err(Error::Parse { .. })));
}
