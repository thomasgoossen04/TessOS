//! Interface translations: `~/.config/tessos/language.conf` chooses the language and
//! `~/.config/tessos/translations/<language>.json` (or `/usr/share/tessos/translations/`) holds
//! the `g1-uic` JSON catalog for it.
//!
//! A program calls [`init`] before it makes any text for a window; without that everything stays
//! English, which command lines rely on and which keeps tests independent of the computer.

use g1::fs::Watcher;
use g1::ui::{Cx, Waker};
use g1::uic::{Catalog, set_catalog};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

/// The built-in source language of all TessOS interfaces.
pub const DEFAULT_LANGUAGE: &str = "en";
/// System-wide language setting used when the owner has not chosen one.
pub const SYSTEM_LANGUAGE_FILE: &str = "/etc/tessos/language.conf";
/// System directory of shipped translation catalogs.
pub const SYSTEM_TRANSLATIONS_DIR: &str = "/usr/share/tessos/translations";
/// Fallback directory inside the shipped source package.
pub const SOURCE_TRANSLATIONS_DIR: &str = "/usr/share/tessos/source/translations";

/// One language available on the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub name: String,
    /// True when the catalog lives in the owner's `~/.config/tessos/translations/`.
    pub user: bool,
}

/// Whether `tag` is a valid language code such as `en`, `nl`, `de` or `pt-BR`.
pub fn is_valid_language(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag.as_bytes()[0].is_ascii_alphabetic()
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The owner's language configuration file.
pub fn language_file(home: &Path) -> PathBuf {
    home.join(".config/tessos/language.conf")
}

/// The owner's translation catalog directory.
pub fn translations_dir(home: &Path) -> PathBuf {
    home.join(".config/tessos/translations")
}

/// Path to an owner-level translation catalog for `language`.
pub fn translation_file(home: &Path, language: &str) -> Option<PathBuf> {
    is_valid_language(language).then(|| translations_dir(home).join(format!("{language}.json")))
}

/// Reads the language code from a `language.conf` file; anything missing or invalid is English.
pub fn parse_language(text: &str) -> String {
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "language"
        {
            let tag = value.trim();
            if is_valid_language(tag) {
                return tag.to_owned();
            }
        }
    }
    DEFAULT_LANGUAGE.to_owned()
}

/// Formats `language.conf` for `language`.
pub fn format_language(language: &str) -> String {
    let code = if is_valid_language(language) {
        language
    } else {
        DEFAULT_LANGUAGE
    };
    format!(
        "# Language of the TessOS interface. \"en\" uses the built-in English text.\n\
         # Translations live in ~/.config/tessos/translations/<language>.json.\n\
         language = {code}\n"
    )
}

/// The active language code from `~/.config/tessos/language.conf`, falling back to
/// `/etc/tessos/language.conf` and then English.
pub fn load_language(home: Option<&Path>) -> String {
    let personal = home.and_then(|dir| std::fs::read_to_string(language_file(dir)).ok());
    let text = personal
        .or_else(|| std::fs::read_to_string(SYSTEM_LANGUAGE_FILE).ok())
        .unwrap_or_default();
    parse_language(&text)
}

/// Writes `~/.config/tessos/language.conf` atomically.
pub fn save_language(home: &Path, language: &str) -> Result<(), String> {
    if !is_valid_language(language) {
        return Err(format!("invalid language code `{language}`"));
    }
    let path = language_file(home);
    g1::fs::write_atomic(&path, format_language(language).as_bytes())
        .map_err(|e| format!("can't write {}: {e}", path.display()))
}

fn candidate_tags(language: &str) -> Vec<&str> {
    let mut tags = vec![language];
    if let Some((base, _)) = language.split_once(['-', '_'])
        && is_valid_language(base)
        && base != language
    {
        tags.push(base);
    }
    tags
}

/// Every catalog file that could serve `language`, best first.
fn catalog_paths_in(
    language: &str,
    user_dir: Option<&Path>,
    system_dirs: &[&Path],
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !is_valid_language(language) {
        return paths;
    }
    for tag in candidate_tags(language) {
        let filename = format!("{tag}.json");
        let system = system_dirs.iter().filter(|_| tag != DEFAULT_LANGUAGE);
        for dir in user_dir.iter().chain(system) {
            let candidate = dir.join(&filename);
            if candidate.is_file() {
                paths.push(candidate);
            }
        }
    }
    paths
}

fn system_dirs() -> [&'static Path; 2] {
    [
        Path::new(SYSTEM_TRANSLATIONS_DIR),
        Path::new(SOURCE_TRANSLATIONS_DIR),
    ]
}

/// The first of `paths` that reads as a catalog, or the English default.
fn first_catalog(language: &str, paths: &[PathBuf]) -> Catalog {
    paths
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .find_map(|text| Catalog::parse_json(language, &text).ok())
        .unwrap_or_default()
}

/// Loads the `g1-uic` [`Catalog`] for `language`, preferring the owner's directory. A missing or
/// broken file falls back to the next one, and in the end to English.
pub fn load_catalog(language: &str, home: Option<&Path>) -> Catalog {
    let user_dir = home.map(translations_dir);
    let paths = catalog_paths_in(language, user_dir.as_deref(), &system_dirs());
    first_catalog(language, &paths)
}

/// Reads the configured language and activates its catalog for the whole process.
pub fn reload(home: Option<&Path>) -> String {
    let language = load_language(home);
    let catalog = load_catalog(&language, home);
    set_catalog(catalog);
    language
}

/// Human-readable label for a language code.
pub fn display_name(code: &str) -> String {
    if code == DEFAULT_LANGUAGE {
        return "English".to_owned();
    }
    let primary = code.split(['-', '_']).next().unwrap_or(code);
    let label = match primary.to_ascii_lowercase().as_str() {
        "ar" => Some("العربية"),
        "bg" => Some("Български"),
        "ca" => Some("Català"),
        "cs" => Some("Čeština"),
        "da" => Some("Dansk"),
        "de" => Some("Deutsch"),
        "el" => Some("Ελληνικά"),
        "en" => Some("English"),
        "es" => Some("Español"),
        "et" => Some("Eesti"),
        "fi" => Some("Suomi"),
        "fr" => Some("Français"),
        "he" => Some("עברית"),
        "hi" => Some("हिन्दी"),
        "hr" => Some("Hrvatski"),
        "hu" => Some("Magyar"),
        "id" => Some("Bahasa Indonesia"),
        "it" => Some("Italiano"),
        "ja" => Some("日本語"),
        "ko" => Some("한국어"),
        "lt" => Some("Lietuvių"),
        "lv" => Some("Latviešu"),
        "nb" | "nn" | "no" => Some("Norsk"),
        "nl" => Some("Nederlands"),
        "pl" => Some("Polski"),
        "pt" => Some("Português"),
        "ro" => Some("Română"),
        "ru" => Some("Русский"),
        "sk" => Some("Slovenčina"),
        "sl" => Some("Slovenščina"),
        "sr" => Some("Srpski"),
        "sv" => Some("Svenska"),
        "th" => Some("ไทย"),
        "tr" => Some("Türkçe"),
        "uk" => Some("Українська"),
        "vi" => Some("Tiếng Việt"),
        "zh" => Some("中文"),
        _ => None,
    };
    match label {
        Some(name) => format!("{name} ({code})"),
        None => code.to_owned(),
    }
}

fn scan_dir(dir: &Path, user: bool, found: &mut BTreeMap<String, bool>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") || !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_valid_language(stem) || stem == DEFAULT_LANGUAGE {
            continue;
        }
        let entry = found.entry(stem.to_owned()).or_insert(user);
        if user {
            *entry = true;
        }
    }
}

fn available_in(user_dir: Option<&Path>, system_dirs: &[&Path]) -> Vec<Language> {
    let mut found = BTreeMap::new();
    for dir in system_dirs {
        scan_dir(dir, false, &mut found);
    }
    if let Some(dir) = user_dir {
        scan_dir(dir, true, &mut found);
    }
    let mut languages = vec![Language {
        code: DEFAULT_LANGUAGE.to_owned(),
        name: display_name(DEFAULT_LANGUAGE),
        user: false,
    }];
    for (code, user) in found {
        let name = display_name(&code);
        languages.push(Language { code, name, user });
    }
    languages
}

/// Lists English plus every translation catalog found in system and owner directories.
pub fn available(home: Option<&Path>) -> Vec<Language> {
    let user_dir = home.map(translations_dir);
    available_in(user_dir.as_deref(), &system_dirs())
}

/// Wakes for the windows that draw, one per thread that runs one.
static WINDOWS: OnceLock<Mutex<HashMap<ThreadId, Waker>>> = OnceLock::new();

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn is_translation_event(path: &Path, config_dir: &Path) -> bool {
    path == config_dir.join("language.conf") || path.starts_with(config_dir.join("translations"))
}

fn start_watcher(home: PathBuf) {
    let config_dir = home.join(".config/tessos");
    // The watcher needs the folder, which a fresh account doesn't have.
    let _ = std::fs::create_dir_all(&config_dir);
    let Ok(mut watcher) = Watcher::new(&config_dir) else {
        return;
    };
    std::thread::spawn(move || {
        while let Ok(event) = watcher.wait() {
            if !is_translation_event(&event.path, &config_dir) {
                continue;
            }
            reload(Some(&home));
            if let Some(windows) = WINDOWS.get() {
                let windows = windows.lock().unwrap_or_else(PoisonError::into_inner);
                windows.values().for_each(Waker::wake);
            }
        }
    });
}

/// Activates the configured catalog and follows changes to it. Call it where a window opens, before making its text.
pub fn init() {
    WINDOWS.get_or_init(|| {
        let home = home_dir();
        reload(home.as_deref());
        if let Some(home) = home {
            start_watcher(home);
        }
        Mutex::default()
    });
}

/// Has this window redrawn when the language changes. Called by [`crate::use_theme`]; does nothing
/// without [`init`].
pub fn sync(cx: &mut Cx) {
    if let Some(windows) = WINDOWS.get() {
        let mut windows = windows.lock().unwrap_or_else(PoisonError::into_inner);
        windows.insert(std::thread::current().id(), cx.waker());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let n = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("tess-ui-i18n-{name}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn language_validation_and_conf_roundtrip() {
        for valid in ["en", "nl", "de", "pt-BR", "zh_Hans"] {
            assert!(is_valid_language(valid), "{valid}");
            let conf = format_language(valid);
            assert_eq!(parse_language(&conf), valid);
        }
        for invalid in ["", "../nl", "a/b", "123", "nl.json", "a b", "-en"] {
            assert!(!is_valid_language(invalid), "{invalid}");
            assert_eq!(parse_language(&format!("language = {invalid}\n")), "en");
        }
        assert_eq!(parse_language("# comment\n\n"), "en");
    }

    #[test]
    fn save_and_load_language_and_catalogs() {
        let home = TempDir::new("home");
        let sys = TempDir::new("sys");

        save_language(&home.0, "nl").expect("save");
        assert_eq!(load_language(Some(&home.0)), "nl");
        assert!(save_language(&home.0, "../bad").is_err());

        let user_dir = translations_dir(&home.0);
        std::fs::create_dir_all(&user_dir).expect("user translations");
        std::fs::write(user_dir.join("nl.json"), r#"{"Save": "Opslaan"}"#).expect("nl");
        std::fs::write(sys.0.join("de.json"), r#"{"Save": "Speichern"}"#).expect("de");
        std::fs::write(sys.0.join("en.json"), r#"{"Save": "Save"}"#).expect("en");
        std::fs::write(user_dir.join("..bad.json"), r#"{}"#).expect("ignored");

        let langs = available_in(Some(&user_dir), &[&sys.0]);
        let codes: Vec<&str> = langs.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes, ["en", "de", "nl"]);
        assert!(langs[2].user);
        assert!(!langs[1].user);

        // Regional tag falls back to base tag when exact file is absent.
        let found = catalog_paths_in("nl-NL", Some(&user_dir), &[&sys.0]);
        assert_eq!(found, [user_dir.join("nl.json")]);

        // English skips system en.json unless owner created an override.
        assert!(catalog_paths_in("en", Some(&user_dir), &[&sys.0]).is_empty());

        assert_eq!(first_catalog("nl", &found).language(), "nl");
    }

    #[test]
    fn broken_catalog_falls_back_to_default() {
        let dir = TempDir::new("broken");
        let bad = dir.0.join("nl.json");
        let paths = [bad.clone()];
        std::fs::write(&bad, "not json").expect("write");
        assert_eq!(first_catalog("nl", &paths).language(), "");

        // Placeholder mismatch is rejected by g1-uic.
        std::fs::write(&bad, r#"{"Hello": "Hallo {who}"}"#).expect("write");
        assert_eq!(first_catalog("nl", &paths).language(), "");

        // A good catalog further down still serves.
        let good = dir.0.join("good.json");
        std::fs::write(&good, r#"{"Save": "Opslaan"}"#).expect("write");
        assert_eq!(first_catalog("nl", &[bad, good]).language(), "nl");
    }
}
