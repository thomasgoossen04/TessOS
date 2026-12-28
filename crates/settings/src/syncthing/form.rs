//! Settings rows that edit a JSON value in place, each by the path of what it changes.

use g1::uic::tr;
use std::collections::{BTreeMap, HashMap, HashSet};

use g1::llm::JsonValue;
use g1::ui::{Element, ElementId, TextField, column};
use g1::uic::{TextArea, muted, select_scrolling, settings_row, text_area, text_field};

use crate::json::{at, flag, list, put};
use crate::view::{MENU_ROWS, switch};

const WIDTH: f32 = 220.0;

/// How the text of a field becomes a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Secret,
    /// A number that isn't negative.
    Number,
    /// A number that may be negative.
    Signed,
    /// Texts between commas.
    List,
}

#[derive(Default)]
pub(super) struct Form {
    pub(super) value: JsonValue,
    fields: HashMap<String, TextField>,
    areas: HashMap<String, TextArea>,
    /// The dropdowns that are open.
    open: HashSet<String>,
    /// What is wrong with a field, by path.
    wrong: BTreeMap<String, String>,
}

fn shown(value: Option<&JsonValue>) -> String {
    match value {
        None | Some(JsonValue::Null) => String::new(),
        Some(JsonValue::String(text)) => text.clone(),
        Some(JsonValue::Array(items)) => {
            let items: Vec<String> = items.iter().map(|item| shown(Some(item))).collect();
            items.join(", ")
        }
        Some(value) => value.to_string(),
    }
}

/// The value `text` stands for.
fn parsed(text: &str, kind: Kind, old: Option<&JsonValue>) -> Result<JsonValue, String> {
    match kind {
        Kind::Text | Kind::Secret => Ok(text.into()),
        Kind::Number => match text.trim().replace(',', ".").parse::<f64>() {
            Ok(number) if number >= 0.0 && number.is_finite() => Ok(number.into()),
            // Some settings of Syncthing use -1.
            Ok(number) if old.and_then(JsonValue::as_f64) == Some(number) => Ok(number.into()),
            _ => Err(tr!("needs a number that is not negative")),
        },
        Kind::Signed => match text.trim().parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(number.into()),
            _ => Err(tr!("needs a number")),
        },
        Kind::List => {
            let numbers = matches!(old, Some(JsonValue::Array(items))
                if items.first().is_some_and(|item| item.as_f64().is_some()));
            let items = text
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty());
            items
                .map(|item| match item.parse::<f64>() {
                    Ok(number) if numbers => Ok(number.into()),
                    Err(_) if numbers => Err(tr!("needs numbers between commas")),
                    _ => Ok(item.into()),
                })
                .collect::<Result<Vec<JsonValue>, String>>()
                .map(JsonValue::Array)
        }
    }
}

impl Form {
    pub(super) fn new(value: JsonValue) -> Form {
        Form {
            value,
            ..Form::default()
        }
    }

    /// Changes a value from outside its field.
    pub(super) fn set(&mut self, path: &str, value: JsonValue) {
        put(&mut self.value, path, value);
        self.fields.remove(path);
        self.wrong.remove(path);
    }

    /// Reads the fields below `path` again, after its list changed.
    pub(super) fn forget(&mut self, path: &str) {
        self.fields.retain(|field, _| !field.starts_with(path));
        self.wrong.retain(|field, _| !field.starts_with(path));
    }

    /// The first field that can't be saved, and why.
    pub(super) fn problem(&self) -> Option<String> {
        let (_, wrong) = self.wrong.first_key_value()?;
        Some(wrong.clone())
    }

    /// The input of a field without its row. `title` names it when something is wrong.
    pub(super) fn input(&mut self, path: &str, title: &str, kind: Kind) -> Element {
        let value = at(&self.value, path);
        let field = self.fields.entry(path.to_owned()).or_insert_with(|| {
            let mut field = TextField::new(shown(value));
            field.secret = kind == Kind::Secret;
            field
        });
        let before = field.text.clone();
        let input = text_field(field).width(WIDTH);
        if field.text != before {
            match parsed(&field.text, kind, value) {
                Ok(new) => {
                    put(&mut self.value, path, new);
                    self.wrong.remove(path);
                }
                Err(why) => drop(self.wrong.insert(path.into(), format!("{title} {why}."))),
            }
        }
        input
    }

    pub(super) fn field(&mut self, path: &str, title: &str, hint: &str, kind: Kind) -> Element {
        let hint = match self.wrong.get(path) {
            Some(wrong) => wrong.clone(),
            None => hint.to_owned(),
        };
        settings_row(title, &hint, self.input(path, title, kind))
    }

    pub(super) fn text(&mut self, path: &str, title: &str, hint: &str) -> Element {
        self.field(path, title, hint, Kind::Text)
    }

    pub(super) fn number(&mut self, path: &str, title: &str, hint: &str) -> Element {
        self.field(path, title, hint, Kind::Number)
    }

    pub(super) fn switch(&mut self, path: &str, title: &str, hint: &str) -> Element {
        let was = flag(&self.value, path);
        let mut on = was;
        let control = switch(&format!("st {path}"), &mut on);
        if on != was {
            put(&mut self.value, path, on.into());
        }
        settings_row(title, hint, control)
    }

    /// A dropdown of `(name, value)`. A value that isn't among them is the last option.
    pub(super) fn menu(&mut self, path: &str, options: &[(String, &str)], width: f32) -> Element {
        let old = at(&self.value, path);
        let current = shown(old);
        let number = matches!(old, Some(JsonValue::Number(_)));
        let mut names: Vec<&str> = options.iter().map(|(name, _)| name.as_str()).collect();
        let found = options.iter().position(|(_, value)| *value == current);
        if found.is_none() {
            names.push(&current);
        }
        let mut index = found.unwrap_or(options.len());
        let mut open = self.open.contains(path);
        let id = format!("st {path}");
        let menu = select_scrolling(&id, &names, &mut index, &mut open, MENU_ROWS).width(width);
        if menu.changed()
            && let Some((_, value)) = options.get(index)
        {
            let value = match value.parse::<f64>() {
                Ok(value) if number => value.into(),
                _ => (*value).into(),
            };
            self.set(path, value);
        }
        if open {
            self.open.insert(path.into());
        } else {
            self.open.remove(path);
        }
        menu
    }

    pub(super) fn choice(
        &mut self,
        path: &str,
        title: &str,
        hint: &str,
        options: &[(String, &str)],
    ) -> Element {
        settings_row(title, hint, self.menu(path, options, WIDTH))
    }

    /// An amount of disk space, in percent or bytes.
    pub(super) fn space(&mut self, path: &str, title: &str, hint: &str) -> Element {
        const UNITS: [(&str, &str); 5] = [
            ("%", "%"),
            ("kB", "kB"),
            ("MB", "MB"),
            ("GB", "GB"),
            ("TB", "TB"),
        ];
        let units = UNITS.map(|(name, value)| (name.to_owned(), value));
        let value = self
            .input(&format!("{path}.value"), title, Kind::Number)
            .width(112.0);
        let unit = self.menu(&format!("{path}.unit"), &units, 100.0);
        let hint = match self.wrong.get(&format!("{path}.value")) {
            Some(wrong) => wrong.clone(),
            None => hint.to_owned(),
        };
        let control = g1::ui::row().gap(8.0).child(value).child(unit);
        settings_row(title, &hint, control)
    }

    /// The texts of a list, one per line.
    pub(super) fn lines(&mut self, path: &str, hint: &str, height: f32) -> Element {
        let value = &self.value;
        let area = self.areas.entry(path.to_owned()).or_insert_with(|| {
            let lines: Vec<String> = list(value, path)
                .iter()
                .map(|line| shown(Some(line)))
                .collect();
            TextArea::new(lines.join("\n"))
        });
        let before = area.text.clone();
        let input = text_area(area, height);
        if area.text != before {
            put(&mut self.value, path, lines_of(&area.text));
        }
        let mut body = column().padding(16.0).gap(8.0).child(input);
        if !hint.is_empty() {
            body = body.child(muted(hint));
        }
        body
    }

    #[cfg(test)]
    pub(super) fn type_in(&mut self, path: &str, text: &str, kind: Kind) {
        match parsed(text, kind, at(&self.value, path)) {
            Ok(value) => self.set(path, value),
            Err(why) => drop(self.wrong.insert(path.into(), why)),
        }
    }
}

/// The lines of a text as a list; none for an empty one.
pub(super) fn lines_of(text: &str) -> JsonValue {
    if text.is_empty() {
        return JsonValue::Array(Vec::new());
    }
    JsonValue::Array(text.split('\n').map(JsonValue::from).collect())
}

/// A row that says why a setting can't be used.
pub(super) fn unavailable(title: &str, why: &str) -> Element {
    settings_row(title, why, muted(&tr!("Not available")))
}

/// An id for a button of a list, which follows `key` when the list changes.
pub(super) fn id(name: &str, key: &str) -> ElementId {
    ElementId::new(&format!("st-{name} {key}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_becomes_the_kind_of_value_that_was_there() {
        let mut form = Form::new(
            JsonValue::parse(r#"{"n":5,"names":["a"],"ports":[1],"low":-1}"#).expect("json"),
        );
        form.type_in("n", "2,5", Kind::Number);
        form.type_in("names", " x, y ,", Kind::List);
        form.type_in("ports", "7, 8", Kind::List);
        form.type_in("low", "-1", Kind::Number);
        assert_eq!(
            form.value.to_string(),
            r#"{"n":2.5,"names":["x","y"],"ports":[7,8],"low":-1}"#
        );
        assert!(form.problem().is_none());
        form.type_in("n", "-3", Kind::Number);
        assert!(form.problem().is_some());
        form.set("n", 1u64.into());
        assert!(form.problem().is_none());
        assert_eq!(lines_of("").items().len(), 0);
        assert_eq!(lines_of("a\n\nb").items().len(), 3);
    }
}
