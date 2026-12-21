//! What the file picker is asked and answers, and which files its filters let through.

use std::path::Path;

use g1::ipc::Message;

use crate::apps;
use crate::entry::Entry;

#[derive(Message, Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Pick {
    #[default]
    Open,
    Folder,
    /// A name for one file.
    Save,
    /// A folder for files that have names.
    SaveAll,
}

#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) struct Filter {
    pub(crate) name: String,
    pub(crate) globs: Vec<String>,
    pub(crate) mimes: Vec<String>,
}

/// Something else the program asks, such as an encoding. Without options it is a checkbox.
#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) struct Choice {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) options: Vec<(String, String)>,
    pub(crate) value: String,
}

#[derive(Message, Debug, Clone, Default, PartialEq)]
pub(crate) struct Request {
    pub(crate) pick: Pick,
    pub(crate) title: String,
    /// What the button says, or empty.
    pub(crate) accept: String,
    pub(crate) multiple: bool,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) filters: Vec<Filter>,
    pub(crate) filter: u64,
    pub(crate) choices: Vec<Choice>,
    pub(crate) files: Vec<String>,
}

#[derive(Message, Debug, Clone, Default, PartialEq)]
pub(crate) struct Answer {
    /// `file://` addresses.
    pub(crate) files: Vec<String>,
    pub(crate) filter: u64,
    pub(crate) choices: Vec<(String, String)>,
}

impl Filter {
    pub(crate) fn allows(&self, entry: &Entry) -> bool {
        self.globs
            .iter()
            .any(|g| glob(&g.to_lowercase(), &entry.lower))
            || !self.mimes.is_empty() && self.allows_type(&entry.path)
    }

    fn allows_type(&self, path: &Path) -> bool {
        let all = apps::lineage(&apps::mime(path));
        self.mimes
            .iter()
            .any(|wanted| match wanted.strip_suffix("/*") {
                Some(group) => all.iter().any(|m| m.split('/').next() == Some(group)),
                None => all.contains(wanted),
            })
    }
}

/// Whether `text` fits `pattern`, with `*`, `?` and sets such as `[pP]`.
fn glob(pattern: &str, text: &str) -> bool {
    let Some(first) = pattern.chars().next() else {
        return text.is_empty();
    };
    let rest = &pattern[first.len_utf8()..];
    let mut letters = text.chars();
    match first {
        '*' => text.char_indices().any(|(at, _)| glob(rest, &text[at..])) || glob(rest, ""),
        '?' => letters.next().is_some() && glob(rest, letters.as_str()),
        '[' if rest.contains(']') => {
            let (set, rest) = rest.split_once(']').unwrap_or_default();
            letters.next().is_some_and(|c| set.contains(c)) && glob(rest, letters.as_str())
        }
        first => letters.next() == Some(first) && glob(rest, letters.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_let_the_right_names_through() {
        assert!(glob("*.[pp][nn][gg]", "photo.png"));
        assert!(glob("*", ""));
        assert!(glob("a?c*", "abcd"));
        assert!(glob("*.tar.*", "x.tar.gz"));
        assert!(!glob("*.png", "photo.png.txt"));
        assert!(!glob("?", ""));
        assert!(glob("[x", "[x"));
    }
}
