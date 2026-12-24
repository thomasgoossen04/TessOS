//! Translations: a [`Catalog`] per language, one of them in use by the whole process, and the
//! `tr!` and `trn!` macros that look text up in it.

use std::collections::{BTreeSet, HashMap};
use std::fmt::{Display, Write};
use std::str::Chars;
use std::sync::{Arc, OnceLock};

use g1_core::Mutex;
use nanoserde::{DeJson, DeJsonErr, DeJsonState, DeJsonTok};

/// The translations of one language. The default has none, which shows text as written in the
/// source. Clones share their messages.
#[derive(Clone, Default)]
pub struct Catalog {
    language: String,
    messages: Arc<HashMap<String, Message>>,
}

enum Message {
    Text(String),
    /// Keyed by plural category.
    Plural(HashMap<String, String>),
}

impl DeJson for Message {
    fn de_json(state: &mut DeJsonState, input: &mut Chars) -> Result<Self, DeJsonErr> {
        if state.tok == DeJsonTok::CurlyOpen {
            DeJson::de_json(state, input).map(Message::Plural)
        } else {
            DeJson::de_json(state, input).map(Message::Text)
        }
    }
}

const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

impl Catalog {
    /// Reads a JSON object from source text to translation, or, for a plural, to an object of
    /// plural categories. `language` is a tag such as `de` or `pt-BR` and picks the plural rule.
    pub fn parse_json(language: &str, json: &str) -> Result<Catalog, String> {
        let messages: HashMap<String, Message> =
            DeJson::deserialize_json(json).map_err(|e| e.to_string())?;
        for (key, message) in &messages {
            match message {
                Message::Text(text) => check_placeholders(key, text)?,
                Message::Plural(forms) => {
                    if !forms.contains_key("other") {
                        return Err(format!("`{key}` has no `other` form"));
                    }
                    for (category, text) in forms {
                        if !CATEGORIES.contains(&category.as_str()) {
                            return Err(format!("`{key}` has an unknown form `{category}`"));
                        }
                        check_placeholders(key, text)?;
                    }
                }
            }
        }
        Ok(Catalog {
            language: language.to_owned(),
            messages: Arc::new(messages),
        })
    }

    /// The language tag; empty for the default catalog.
    pub fn language(&self) -> &str {
        &self.language
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.messages.get(key)? {
            Message::Text(text) => Some(text),
            Message::Plural(_) => None,
        }
    }

    fn plural(&self, key: &str, count: u64) -> Option<&str> {
        match self.messages.get(key)? {
            Message::Plural(forms) => forms
                .get(category(&self.language, count))
                .or_else(|| forms.get("other"))
                .map(String::as_str),
            Message::Text(_) => None,
        }
    }
}

/// A translation may leave a placeholder out, but not name one the source does not have.
fn check_placeholders(key: &str, translation: &str) -> Result<(), String> {
    match placeholders(translation).find(|name| !placeholders(key).any(|k| k == *name)) {
        Some(name) => Err(format!(
            "the translation of `{key}` has an unknown `{{{name}}}`"
        )),
        None => Ok(()),
    }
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

/// Puts each value where `{name}` stands, in one pass, leaving other braces as they are.
fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let found = rest[1..].find('}').and_then(|end| {
            let name = &rest[1..=end];
            let value = args.iter().find(|(n, _)| *n == name)?.1;
            Some((value, end + 2))
        });
        match found {
            Some((value, length)) => {
                let _ = write!(out, "{value}");
                rest = &rest[length..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The CLDR plural category of a whole number.
fn category(language: &str, n: u64) -> &'static str {
    let (ten, hundred) = (n % 10, n % 100);
    let teen = (12..=14).contains(&hundred);
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    match primary {
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" => "other",
        "fr" if n <= 1 => "one",
        "pt" if n <= 1 && !language.ends_with("PT") => "one",
        "ru" | "uk" | "be" | "sr" | "hr" | "bs" => match ten {
            1 if hundred != 11 => "one",
            2..=4 if !teen => "few",
            _ => "many",
        },
        "pl" => match ten {
            _ if n == 1 => "one",
            2..=4 if !teen => "few",
            _ => "many",
        },
        "cs" | "sk" => match n {
            1 => "one",
            2..=4 => "few",
            _ => "other",
        },
        "ar" => match (n, hundred) {
            (0, _) => "zero",
            (1, _) => "one",
            (2, _) => "two",
            (_, 3..=10) => "few",
            (_, 11..) => "many",
            _ => "other",
        },
        "he" if n == 2 => "two",
        "ro" if n == 1 => "one",
        "ro" if n == 0 || (1..=19).contains(&hundred) => "few",
        "ro" => "other",
        "lt" => match ten {
            _ if (11..=19).contains(&hundred) => "other",
            1 => "one",
            2..=9 => "few",
            _ => "other",
        },
        "lv" if ten == 0 || (11..=19).contains(&hundred) => "zero",
        "lv" if ten == 1 => "one",
        "lv" => "other",
        "sl" => match hundred {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        _ if n == 1 => "one",
        _ => "other",
    }
}

#[derive(Default)]
struct Active {
    catalog: Catalog,
    missing: BTreeSet<String>,
}

fn active() -> &'static Mutex<Active> {
    static ACTIVE: OnceLock<Mutex<Active>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

impl Active {
    fn miss(&mut self, key: &str) {
        if !self.catalog.language.is_empty() && !self.missing.contains(key) {
            self.missing.insert(key.to_owned());
        }
    }
}

/// Uses `catalog` for all text from the next lookup on, on every thread.
pub fn set_catalog(catalog: Catalog) {
    *active().lock() = Active {
        catalog,
        missing: BTreeSet::new(),
    };
}

/// The keys looked up since [`set_catalog`] that its catalog lacks, sorted.
pub fn untranslated() -> Vec<String> {
    active().lock().missing.iter().cloned().collect()
}

/// What `tr!` calls. `context` is empty for none; it tells apart equal texts that translate
/// differently, and its key in the catalog is `context|text`.
pub fn translate(context: &str, text: &str, args: &[(&str, &dyn Display)]) -> String {
    let joined;
    let key = if context.is_empty() {
        text
    } else {
        joined = format!("{context}|{text}");
        &joined
    };
    // The lock is released before `fill`, which runs the arguments' `Display`.
    let found = {
        let mut active = active().lock();
        let found = active.catalog.text(key).map(str::to_owned);
        if found.is_none() {
            active.miss(key);
        }
        found
    };
    fill(found.as_deref().unwrap_or(text), args)
}

/// What `trn!` calls. The catalog key is `other`, and `{n}` is `count`.
pub fn translate_plural(
    count: u64,
    one: &str,
    other: &str,
    args: &[(&str, &dyn Display)],
) -> String {
    let found = {
        let mut active = active().lock();
        let found = active.catalog.plural(other, count).map(str::to_owned);
        if found.is_none() {
            active.miss(other);
        }
        found
    };
    let source = if count == 1 { one } else { other };
    let mut all: Vec<(&str, &dyn Display)> = vec![("n", &count)];
    all.extend_from_slice(args);
    fill(found.as_deref().unwrap_or(source), &all)
}

/// The translation of a text, with `{name}` placeholders filled in.
///
/// ```
/// # use g1_uic::tr;
/// let user = "Ada";
/// assert_eq!(tr!("Save"), "Save");
/// assert_eq!(tr!("Hello {name}", name = user), "Hello Ada");
/// assert_eq!(tr!(in "menu", "Open"), "Open");
/// ```
#[macro_export]
macro_rules! tr {
    (in $context:expr, $text:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::translate($context, $text, &[$((
            ::core::stringify!($name),
            &$value as &dyn ::core::fmt::Display,
        )),*])
    };
    ($text:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::tr!(in "", $text $(, $name = $value)*)
    };
}

/// The translation of a text that depends on a number, which `{n}` stands for. The two texts are
/// the source language's singular and plural.
///
/// ```
/// # use g1_uic::trn;
/// assert_eq!(trn!(1, "{n} file", "{n} files"), "1 file");
/// assert_eq!(trn!(3, "{n} file in {dir}", "{n} files in {dir}", dir = "src"), "3 files in src");
/// ```
#[macro_export]
macro_rules! trn {
    ($count:expr, $one:expr, $other:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::translate_plural($count, $one, $other, &[$((
            ::core::stringify!($name),
            &$value as &dyn ::core::fmt::Display,
        )),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_once_and_other_braces_stay() {
        let name = "{n}";
        let args: [(&str, &dyn Display); 2] = [("name", &name), ("n", &2)];
        assert_eq!(fill("{name} {n} {x} {", &args), "{n} 2 {x} {");
        assert_eq!(fill("{{n}}", &args), "{2}");
    }

    #[test]
    fn plural_categories_follow_each_language() {
        let of = |language, numbers: &[u64]| -> Vec<&str> {
            numbers.iter().map(|&n| category(language, n)).collect()
        };
        assert_eq!(of("de", &[0, 1, 2]), ["other", "one", "other"]);
        assert_eq!(of("fr-CA", &[0, 1, 2]), ["one", "one", "other"]);
        assert_eq!(of("pt-PT", &[0, 1]), ["other", "one"]);
        assert_eq!(of("ja", &[1]), ["other"]);
        assert_eq!(
            of("ru", &[1, 2, 5, 11, 21]),
            ["one", "few", "many", "many", "one"]
        );
        assert_eq!(
            of("pl", &[1, 2, 5, 21, 22]),
            ["one", "few", "many", "many", "few"]
        );
        let arabic = of("ar", &[0, 1, 2, 3, 11, 100]);
        assert_eq!(arabic, ["zero", "one", "two", "few", "many", "other"]);
    }

    #[test]
    fn a_catalog_reads_texts_and_plurals() {
        let json =
            r#"{"Save": "Speichern", "{n} files": {"one": "Eine Datei", "other": "{n} Dateien"}}"#;
        let catalog = Catalog::parse_json("de", json).expect("valid");
        assert_eq!(catalog.text("Save"), Some("Speichern"));
        assert_eq!(catalog.plural("{n} files", 1), Some("Eine Datei"));
        assert_eq!(catalog.plural("{n} files", 4), Some("{n} Dateien"));
        assert_eq!(catalog.text("{n} files"), None);
    }

    #[test]
    fn a_broken_catalog_is_rejected() {
        for json in [
            r#"["Save"]"#,
            r#"{"Hi {name}": "Hallo {nmae}"}"#,
            r#"{"{n} files": {"one": "Datei"}}"#,
            r#"{"{n} files": {"other": "Dateien", "lots": "x"}}"#,
        ] {
            assert!(Catalog::parse_json("de", json).is_err(), "{json}");
        }
    }
}
