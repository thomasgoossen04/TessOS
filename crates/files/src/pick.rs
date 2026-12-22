//! Which files the filters of the file picker let through.

use std::path::Path;

use crate::apps;
use crate::entry::Entry;

pub(crate) use tess_files::picker::{Answer, Choice, Filter, Pick, Request};

/// Whether `filter` lets `entry` through.
pub(crate) fn allows(filter: &Filter, entry: &Entry) -> bool {
    filter
        .globs
        .iter()
        .any(|g| glob(&g.to_lowercase(), &entry.lower))
        || !filter.mimes.is_empty() && allows_type(filter, &entry.path)
}

fn allows_type(filter: &Filter, path: &Path) -> bool {
    let all = apps::lineage(&apps::mime(path));
    filter
        .mimes
        .iter()
        .any(|wanted| match wanted.strip_suffix("/*") {
            Some(group) => all.iter().any(|m| m.split('/').next() == Some(group)),
            None => all.contains(wanted),
        })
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
