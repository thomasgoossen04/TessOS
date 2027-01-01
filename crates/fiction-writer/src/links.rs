//! References from one page to another by file: links in Markdown and whole paths.

use crate::art::{decode, encode, resolve};

/// The folders of the story chat that hold a page under its own path.
pub(crate) const COPIES: [&str; 6] = [
    "Accepted", "Working", "Drafts", "Briefs", "Writer", "Checks",
];

/// `text` with its references to renamed pages following them, or nothing when it has none. `key` is
/// the page that the text belongs to, and each page stays in its folder.
pub(crate) fn follow(text: &str, key: &str, renames: &[(String, String)]) -> Option<String> {
    let folder = key.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut out = links(text, folder, renames);
    for (old, new) in renames {
        out = paths(&out, old, new);
        out = paths(&out, &old.replace(' ', "%20"), &new.replace(' ', "%20"));
    }
    (out != text).then_some(out)
}

/// Follows links that are relative to the page they are on.
fn links(text: &str, folder: &str, renames: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let (before, after) = rest.split_at(at + 2);
        out.push_str(before);
        rest = after;
        let angled = rest.starts_with('<');
        let end = if angled {
            rest.find('>')
        } else {
            rest.find([')', '#', '"', '\n'])
        };
        let Some(end) = end else { continue };
        let target = rest[usize::from(angled)..end].trim_end();
        let target = target.split('#').next().unwrap_or(target);
        let path = decode(target);
        let Some((_, new)) = renames
            .iter()
            .find(|(old, _)| resolve(folder, &path).as_deref() == Some(old))
        else {
            continue;
        };
        let name = new.rsplit('/').next().unwrap_or(new);
        let start = target.rfind('/').map_or(0, |at| at + 1);
        if angled {
            out.push('<');
        }
        out.push_str(&target[..start]);
        if angled {
            out.push_str(name);
        } else {
            out.push_str(&encode(name));
        }
        rest = &rest[usize::from(angled) + target.len()..];
    }
    out.push_str(rest);
    out
}

/// Follows a path from the top of the series, or from a folder of the story chat.
fn paths(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(old) {
        let before = &text[..at];
        let starts = match before.strip_suffix('/') {
            Some(before) => COPIES.iter().any(|copy| before.ends_with(copy)),
            None => !before.ends_with(char::is_alphanumeric),
        };
        let end = at + old.len();
        if at < done || !starts || text[end..].starts_with(char::is_alphanumeric) {
            continue;
        }
        out.push_str(&text[done..at]);
        out.push_str(new);
        done = end;
    }
    out.push_str(&text[done..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_follow_a_renamed_page() {
        let folder = "Stories/One/Chapters";
        let renames = [(
            format!("{folder}/Chapter One.md"),
            format!("{folder}/01 - Chapter One.md"),
        )];
        for (key, text, is) in [
            (
                "Stories/One/Chapters/02.md",
                "After [that](Chapter%20One.md#end), [this](<./Chapter One.md>) and [é](Chapter One.md \"x\").",
                "After [that](01%20-%20Chapter%20One.md#end), [this](<./01 - Chapter One.md>) and [é](01%20-%20Chapter%20One.md \"x\").",
            ),
            (
                "Stories/One/Plans/A.md",
                "[a](../Chapters/Chapter%20One.md) `Accepted/Stories/One/Chapters/Chapter One.md`",
                "[a](../Chapters/01%20-%20Chapter%20One.md) `Accepted/Stories/One/Chapters/01 - Chapter One.md`",
            ),
        ] {
            assert_eq!(follow(text, key, &renames).as_deref(), Some(is));
        }
        for text in [
            "Chapter One begins. [x](https://a.b/Chapter%20One.md) [y](",
            "Other/Stories/One/Chapters/Chapter One.md",
            "[z](../../Two/Chapters/Chapter%20One.md)",
        ] {
            assert_eq!(follow(text, "Stories/One/Plans/A.md", &renames), None);
        }
        let picture = [(
            "Pictures/A (1).jpg".to_owned(),
            "Pictures/B (2).jpg".to_owned(),
        )];
        let text = "![a](../Pictures/A%20%281%29.jpg#page \"Pictures\")";
        assert_eq!(
            follow(text, "World/X.md", &picture).as_deref(),
            Some("![a](../Pictures/B%20%282%29.jpg#page \"Pictures\")")
        );
        let plan = [("Plans/A.md".to_owned(), "Plans/B.md".to_owned())];
        assert_eq!(follow("Stories/One/Plans/A.md", "World/X.md", &plan), None);
    }
}
