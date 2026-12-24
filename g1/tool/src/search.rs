//! `g1 search`: ranks items, guide sections and skills by how well they match some words.

use crate::docs::{all_matches, purpose};
use crate::library::Library;
use crate::markdown::{Guides, first_sentence};

const SHOWN: usize = 15;

struct Entry {
    kind: &'static str,
    command: String,
    summary: String,
    name: Vec<String>,
    /// Words of the path or page the name is in.
    context: Vec<String>,
    body: Vec<String>,
}

pub(crate) fn search(library: &Library, guides: &Guides, query: &str) -> Option<String> {
    let mut wanted = words(query);
    wanted.sort();
    wanted.dedup();
    let entries = entries(library, guides);
    let weights: Vec<f64> = wanted
        .iter()
        .map(|word| {
            let holders = entries.iter().filter(|e| score(e, word) > 0.0).count();
            (1.0 + entries.len() as f64 / (1.0 + holders as f64)).ln()
        })
        .collect();
    let mut ranked: Vec<(f64, &Entry)> = Vec::new();
    for entry in &entries {
        let mut total = 0.0;
        let mut matched = 0;
        for (word, weight) in wanted.iter().zip(&weights) {
            let score = score(entry, word);
            total += score * weight;
            matched += usize::from(score > 0.0);
        }
        if matched > 0 {
            let coverage = matched as f64 / wanted.len() as f64;
            let extra = entry.name.len().saturating_sub(matched) as f64;
            ranked.push((total * coverage * coverage / (1.0 + extra * 0.1), entry));
        }
    }
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| x.command.cmp(&y.command)));
    let mut out = String::new();
    for (_, entry) in ranked.iter().take(SHOWN) {
        out.push_str(&format!("{:9} {}", entry.kind, entry.command));
        if !entry.summary.is_empty() {
            out.push_str(&format!("  // {}", entry.summary));
        }
        out.push('\n');
    }
    Some(out)
}

fn entries(library: &Library, guides: &Guides) -> Vec<Entry> {
    let mut entries = Vec::new();
    for m in all_matches(library) {
        let Some(id) = m.id() else {
            continue;
        };
        let item = library.item(id);
        let (parent, name) = m.path.rsplit_once("::").unwrap_or(("", &m.path));
        entries.push(Entry {
            kind: item.kind.word(),
            command: format!("g1 docs {}", m.path),
            summary: purpose(library, &m),
            name: words(name),
            context: words(parent),
            body: words(&item.doc),
        });
    }
    for page in &guides.pages {
        for section in &page.sections {
            let lines = &page.lines[section.lines.start + 1..section.own_end];
            let text = lines.join("\n");
            let mut command = format!("g1 docs {}", page.key);
            if section.level > 1 {
                command.push_str(&format!("#{}", section.slug));
            }
            entries.push(Entry {
                kind: "guide",
                command,
                summary: first_sentence(text.trim_start()),
                name: words(&section.title),
                context: words(page.title()),
                body: words(&text),
            });
        }
    }
    for skill in &guides.skills {
        let description = skill.field("description");
        entries.push(Entry {
            kind: "skill",
            command: format!("g1 skill {}", skill.key),
            summary: first_sentence(description),
            name: words(&skill.key),
            context: words(description),
            body: words(&skill.lines.join("\n")),
        });
    }
    entries
}

fn score(entry: &Entry, word: &str) -> f64 {
    let has = |words: &[String]| words.iter().any(|w| w == word);
    let uses = entry.body.iter().filter(|w| *w == word).count().min(4);
    let mut score = uses as f64 * 0.5;
    if has(&entry.name) {
        score += 8.0;
    }
    if has(&entry.context) {
        score += 3.0;
    }
    score
}

/// Lower case words with common endings removed; `TextField` and `text_field` are two words.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut lower = false;
    for c in text.chars().chain([' ']) {
        if !c.is_alphanumeric() || (c.is_uppercase() && lower) {
            if word.len() > 1 {
                words.push(stem(&word));
            }
            word.clear();
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        lower = c.is_lowercase();
    }
    words
}

fn stem(word: &str) -> String {
    for ending in ["ing", "ed", "es", "s", "e"] {
        if let Some(stem) = word.strip_suffix(ending)
            && stem.len() >= 3
            && !stem.ends_with('s')
        {
            return stem.to_string();
        }
    }
    word.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_split_into_words() {
        assert_eq!(
            words("TextField write_atomic"),
            ["text", "field", "writ", "atomic"]
        );
    }

    #[test]
    fn forms_of_a_word_are_equal() {
        assert_eq!(stem("watch"), stem("watching"));
        assert_eq!(stem("writes"), stem("write"));
        assert_eq!(stem("files"), stem("file"));
        assert_eq!(stem("press"), "press");
    }
}
