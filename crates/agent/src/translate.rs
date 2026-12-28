//! Creates or updates a TessOS interface translation catalog in
//! `~/.config/tessos/translations/<language>.json` from the shipped English catalog using the
//! configured model, validating every entry against `g1-uic`'s placeholder and plural rules.

use crate::Error;
use g1::llm::{Cancel, Client, JsonValue, Message, Request};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Shipped English catalog installed by `tess-shell`.
pub const SYSTEM_ENGLISH: &str = "/usr/share/tessos/translations/en.json";
/// Fallback English catalog inside `tess-source`.
pub const SOURCE_ENGLISH: &str = "/usr/share/tessos/source/translations/en.json";

const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
const MAX_BATCH_ENTRIES: usize = 50;
const MAX_BATCH_BYTES: usize = 3500;

/// One entry in a `g1-uic` JSON translation catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Text(String),
    Plural(BTreeMap<String, String>),
}

/// Whether `tag` is a valid non-English target language tag such as `nl`, `de`, `fr` or `pt-BR`.
pub fn valid_language(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag != "en"
        && tag.as_bytes()[0].is_ascii_alphabetic()
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn placeholders(text: &str) -> impl Iterator<Item = &str> {
    text.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name)
        .filter(|name| is_name(name))
}

fn check_placeholders(key: &str, translation: &str) -> Result<(), String> {
    match placeholders(translation).find(|name| !placeholders(key).any(|k| k == *name)) {
        Some(name) => Err(format!(
            "the translation of `{key}` has an unknown `{{{name}}}`"
        )),
        None => Ok(()),
    }
}

fn parse_entry(key: &str, value: &JsonValue) -> Result<Entry, String> {
    match value {
        JsonValue::String(text) => {
            check_placeholders(key, text)?;
            Ok(Entry::Text(text.clone()))
        }
        JsonValue::Object(members) => {
            let mut forms = BTreeMap::new();
            for (category, val) in members {
                if !CATEGORIES.contains(&category.as_str()) {
                    return Err(format!("`{key}` has an unknown form `{category}`"));
                }
                let Some(text) = val.as_str() else {
                    return Err(format!("`{key}` form `{category}` must be a string"));
                };
                check_placeholders(key, text)?;
                forms.insert(category.clone(), text.to_owned());
            }
            if !forms.contains_key("other") {
                return Err(format!("`{key}` has no `other` form"));
            }
            Ok(Entry::Plural(forms))
        }
        _ => Err(format!("`{key}` must be a string or plural object")),
    }
}

/// A model's translation also keeps every placeholder of the source, except `{n}` in a plural
/// form such as "one file".
fn check_model_entry(key: &str, entry: &Entry) -> bool {
    let complete = |text: &str, plural: bool| {
        !text.trim().is_empty()
            && placeholders(key)
                .filter(|name| !(plural && *name == "n"))
                .all(|name| placeholders(text).any(|t| t == name))
    };
    match entry {
        Entry::Text(text) => complete(text, false),
        Entry::Plural(forms) => forms.values().all(|text| complete(text, true)),
    }
}

/// The entries of an existing catalog that are still valid, so that one bad line doesn't lose the
/// rest. A file that is not a JSON object is an error rather than something to write over.
fn existing_entries(path: &Path) -> Result<BTreeMap<String, Entry>, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.into()),
    };
    let Ok(JsonValue::Object(members)) = JsonValue::parse(&text) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is not a JSON object; fix or remove it", path.display()),
        )
        .into());
    };
    Ok(members
        .into_iter()
        .filter_map(|(key, value)| Some((key.clone(), parse_entry(&key, &value).ok()?)))
        .collect())
}

/// Parses a `g1-uic` JSON translation catalog.
pub fn parse_catalog(json: &str) -> Result<BTreeMap<String, Entry>, String> {
    let parsed = JsonValue::parse(json).map_err(|e| e.to_string())?;
    let JsonValue::Object(members) = parsed else {
        return Err("catalog must be a JSON object".into());
    };
    let mut entries = BTreeMap::new();
    for (key, value) in members {
        let entry = parse_entry(&key, &value)?;
        entries.insert(key, entry);
    }
    Ok(entries)
}

fn push_json_string(out: &mut String, text: &str) {
    JsonValue::String(text.to_owned()).write(out);
}

/// Formats a translation catalog as pretty-printed, sorted UTF-8 JSON.
pub fn format_catalog(entries: &BTreeMap<String, Entry>) -> String {
    let mut out = String::from("{\n");
    let total = entries.len();
    for (idx, (key, entry)) in entries.iter().enumerate() {
        out.push_str("  ");
        push_json_string(&mut out, key);
        out.push_str(": ");
        match entry {
            Entry::Text(text) => push_json_string(&mut out, text),
            Entry::Plural(forms) => {
                out.push_str("{\n");
                let form_count = forms.len();
                for (fidx, (category, text)) in forms.iter().enumerate() {
                    out.push_str("    ");
                    push_json_string(&mut out, category);
                    out.push_str(": ");
                    push_json_string(&mut out, text);
                    if fidx + 1 < form_count {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str("  }");
            }
        }
        if idx + 1 < total {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

/// Finds the shipped English source catalog on disk.
pub fn default_english_catalog() -> Option<PathBuf> {
    for candidate in [SYSTEM_ENGLISH, SOURCE_ENGLISH] {
        let path = Path::new(candidate);
        if path.is_file() {
            return Some(path.to_owned());
        }
    }
    None
}

fn extract_json_object(reply: &str) -> &str {
    let trimmed = reply.trim();
    let stripped = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(str::trim)
        .and_then(|s| s.strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(trimmed);
    if let (Some(start), Some(end)) = (stripped.find('{'), stripped.rfind('}'))
        && start < end
    {
        return &stripped[start..=end];
    }
    stripped
}

fn make_batches(missing: &[(String, Entry)]) -> Vec<BTreeMap<String, Entry>> {
    let mut batches = Vec::new();
    let mut current = BTreeMap::new();
    let mut size = 2usize;
    for (key, entry) in missing {
        let entry_size = key.len()
            + match entry {
                Entry::Text(text) => text.len() + 12,
                Entry::Plural(forms) => {
                    forms
                        .iter()
                        .map(|(k, v)| k.len() + v.len() + 12)
                        .sum::<usize>()
                        + 16
                }
            };
        if !current.is_empty()
            && (current.len() >= MAX_BATCH_ENTRIES || size + entry_size > MAX_BATCH_BYTES)
        {
            batches.push(std::mem::take(&mut current));
            size = 2;
        }
        current.insert(key.clone(), entry.clone());
        size += entry_size;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

fn translate_batch(
    client: &Client,
    cancel: Option<&Cancel>,
    language: &str,
    batch: &BTreeMap<String, Entry>,
) -> Result<(BTreeMap<String, Entry>, usize), Error> {
    let system = format!(
        "Translate this TessOS desktop UI JSON catalog from English into language `{language}`.\n\
         Rules:\n\
         - Return ONLY a valid JSON object with the exact same keys.\n\
         - Preserve every `{{placeholder}}` name verbatim (for example `{{name}}`, `{{n}}`).\n\
         - When a key has a context prefix `context|Text`, keep the key unchanged and translate only the value.\n\
         - For plural objects, return an object with the CLDR plural forms needed for `{language}` (always including `other`), preserving `{{n}}` and any other placeholders.\n\
         - Keep translations natural and concise for buttons, menus and labels."
    );
    let request = Request {
        messages: vec![
            Message::system(system),
            Message::user(format_catalog(batch)),
        ],
        cancel: cancel.cloned().unwrap_or_default(),
        ..Default::default()
    };
    let reply = client.chat(&request)?;
    let raw = extract_json_object(&reply.text);
    let Ok(JsonValue::Object(members)) = JsonValue::parse(raw) else {
        return Ok((BTreeMap::new(), batch.len()));
    };
    let mut translated = BTreeMap::new();
    for (key, value) in members {
        let Some(expected) = batch.get(&key) else {
            continue;
        };
        let Ok(entry) = parse_entry(&key, &value) else {
            continue;
        };
        let kind_matches = matches!(
            (expected, &entry),
            (Entry::Text(_), Entry::Text(_)) | (Entry::Plural(_), Entry::Plural(_))
        );
        if kind_matches && check_model_entry(&key, &entry) {
            translated.insert(key, entry);
        }
    }
    let skipped = batch.len().saturating_sub(translated.len());
    Ok((translated, skipped))
}

fn format_language_conf(language: &str) -> String {
    format!(
        "# Language of the TessOS interface. \"en\" uses the built-in English text.\n\
         # Translations live in ~/.config/tessos/translations/<language>.json.\n\
         language = {language}\n"
    )
}

/// Translates missing entries from `source_catalog` into `language`, writes
/// `<home>/.config/tessos/translations/<language>.json`, and optionally writes
/// `<home>/.config/tessos/language.conf`.
pub fn translate_catalog(
    client: &Client,
    cancel: Option<&Cancel>,
    home: &Path,
    source_catalog: &Path,
    language: &str,
    activate: bool,
) -> Result<String, Error> {
    if !valid_language(language) {
        return Err(Error::Invalid);
    }
    let english_text = std::fs::read_to_string(source_catalog)?;
    let english = parse_catalog(&english_text).map_err(|_| Error::Invalid)?;

    let out_path = home
        .join(".config/tessos/translations")
        .join(format!("{language}.json"));
    let mut catalog = existing_entries(&out_path)?;

    let missing: Vec<(String, Entry)> = english
        .into_iter()
        .filter(|(key, _)| !catalog.contains_key(key))
        .collect();

    let mut added = 0usize;
    let mut skipped = 0usize;
    for batch in make_batches(&missing) {
        let (done, bad) = translate_batch(client, cancel, language, &batch)?;
        added += done.len();
        skipped += bad;
        catalog.extend(done);
        // Kept after every batch: a later one may fail or be cancelled.
        g1::fs::write_atomic(&out_path, format_catalog(&catalog).as_bytes())?;
    }

    if catalog.is_empty() {
        return Ok(format!(
            "The model returned no usable translations for `{language}`; nothing was changed."
        ));
    }

    if activate {
        let conf_path = home.join(".config/tessos/language.conf");
        g1::fs::write_atomic(&conf_path, format_language_conf(language).as_bytes())?;
    }

    let activated = if activate {
        format!(" and activated `{language}` in .config/tessos/language.conf")
    } else {
        String::new()
    };
    Ok(format!(
        "Wrote {} translations to .config/tessos/translations/{language}.json \
         ({added} new, {skipped} skipped){activated}.",
        catalog.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{FakeReply, FakeServer};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tess-agent-translate-{name}-{}-{n}",
                std::process::id()
            ));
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
    fn validates_language_tags() {
        for ok in ["nl", "de", "fr", "pt-BR", "zh_Hans"] {
            assert!(valid_language(ok), "{ok}");
        }
        for bad in ["", "en", "../nl", "a/b", "12", "-nl", "nl.json"] {
            assert!(!valid_language(bad), "{bad}");
        }
    }

    #[test]
    fn translates_catalog_validates_placeholders_and_updates_incrementally() {
        let dir = TempDir::new("basic");
        let english_path = dir.0.join("en.json");
        std::fs::write(
            &english_path,
            r#"{
  "Save": "Save",
  "Hello, {name}!": "Hello, {name}!",
  "menu|Open": "Open",
  "{n} files": {
    "one": "{n} file",
    "other": "{n} files"
  }
}"#,
        )
        .expect("en.json");

        // Model wraps JSON in a markdown fence and returns one bad placeholder on `Save`.
        let reply1 = FakeReply::text(
            "```json\n{\n  \"Save\": \"Opslaan {oops}\",\n  \"Hello, {name}!\": \"Hallo, {name}!\",\n  \"menu|Open\": \"Openen\",\n  \"{n} files\": { \"one\": \"{n} bestand\", \"other\": \"{n} bestanden\" }\n}\n```",
        );
        // Second call translates only the missing `Save` key.
        let reply2 = FakeReply::text(r#"{"Save": "Opslaan"}"#);
        let server = FakeServer::start(vec![reply1, reply2]).expect("fake server");
        let client = Client::new(server.options());

        let first = translate_catalog(&client, None, &dir.0, &english_path, "nl", true)
            .expect("first translation");
        assert!(first.contains("3 new, 1 skipped"), "{first}");
        assert!(first.contains("activated `nl`"), "{first}");

        let nl_path = dir.0.join(".config/tessos/translations/nl.json");
        let parsed = parse_catalog(&std::fs::read_to_string(&nl_path).expect("nl.json"))
            .expect("valid catalog");
        assert!(!parsed.contains_key("Save"));
        assert_eq!(
            parsed.get("Hello, {name}!"),
            Some(&Entry::Text("Hallo, {name}!".into()))
        );
        assert_eq!(parsed.get("menu|Open"), Some(&Entry::Text("Openen".into())));
        let conf =
            std::fs::read_to_string(dir.0.join(".config/tessos/language.conf")).expect("conf");
        assert!(conf.contains("language = nl"));

        // Re-running only asks the model for the one remaining missing key (`Save`).
        let second = translate_catalog(&client, None, &dir.0, &english_path, "nl", false)
            .expect("second translation");
        assert!(second.contains("1 new, 0 skipped"), "{second}");
        let parsed = parse_catalog(&std::fs::read_to_string(&nl_path).expect("nl.json"))
            .expect("valid catalog");
        assert_eq!(parsed.get("Save"), Some(&Entry::Text("Opslaan".into())));
        assert_eq!(parsed.len(), 4);
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn keeps_what_an_existing_catalog_has_and_refuses_lost_placeholders() {
        let dir = TempDir::new("existing");
        let path = dir.0.join("nl.json");
        assert!(existing_entries(&path).expect("absent").is_empty());

        std::fs::write(&path, r#"{"Save": "Opslaan", "Hi": "Dag {who}"}"#).expect("write");
        let kept = existing_entries(&path).expect("object");
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["Save"]);

        std::fs::write(&path, "{ broken").expect("write");
        assert!(existing_entries(&path).is_err());

        let lost = Entry::Text("Openen".into());
        assert!(!check_model_entry("Open {name}", &lost));
        assert!(!check_model_entry("Open", &Entry::Text(" ".into())));
        let one = BTreeMap::from([("one".into(), "Een bestand".into())]);
        assert!(check_model_entry("{n} files", &Entry::Plural(one)));
    }
}
