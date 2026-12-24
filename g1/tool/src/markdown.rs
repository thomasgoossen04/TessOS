//! The guides in `docs/`, the skills and their sections.

use std::path::{Path, PathBuf};

use g1::HashMap;

use crate::library::{Error, list, read, relative};

pub(crate) struct Section {
    pub(crate) title: String,
    /// The heading as a link target: `reading-a-body`.
    pub(crate) slug: String,
    pub(crate) level: usize,
    /// Line range in the page, 0-based, up to the next heading of the same level or higher.
    pub(crate) lines: std::ops::Range<usize>,
    /// Where the section's first subsection starts, or its end.
    pub(crate) own_end: usize,
}

pub(crate) struct Page {
    /// `ui/controls` for a guide, the name for a skill.
    pub(crate) key: String,
    /// Relative to the root of the checkout.
    pub(crate) path: String,
    pub(crate) lines: Vec<String>,
    pub(crate) sections: Vec<Section>,
}

impl Page {
    fn read(root: &Path, path: &Path, key: String) -> Result<Page, Error> {
        let text = read(path)?;
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let sections = sections(&lines);
        Ok(Page {
            key,
            path: relative(root, path),
            lines,
            sections,
        })
    }

    pub(crate) fn title(&self) -> &str {
        self.sections.first().map_or(&self.key, |s| &s.title)
    }

    /// The first sentence below the title.
    pub(crate) fn summary(&self) -> String {
        let text = self.lines.join("\n");
        let body = text.split_once("\n\n").map_or("", |(_, body)| body);
        first_sentence(body)
    }

    pub(crate) fn section(&self, name: &str) -> Option<&Section> {
        let slug = slug(name);
        let mut sections = self.sections.iter();
        sections.find(|section| section.slug == slug)
    }

    /// A value from the front matter.
    pub(crate) fn field(&self, name: &str) -> &str {
        let front = self.lines.iter().skip(1).take_while(|line| *line != "---");
        front
            .filter_map(|line| line.split_once(": "))
            .find(|(key, _)| *key == name)
            .map_or("", |(_, value)| value)
    }
}

pub(crate) struct Guides {
    /// Pages of `docs/`, sorted by key, a folder's `index.md` first in it.
    pub(crate) pages: Vec<Page>,
    pub(crate) skills: Vec<Page>,
}

impl Guides {
    pub(crate) fn open(root: &Path) -> Result<Guides, Error> {
        let docs = root.join("docs");
        let mut pages = Vec::new();
        for path in markdown_files(&docs)? {
            let key = relative(&docs, &path).trim_end_matches(".md").to_string();
            pages.push(Page::read(root, &path, key)?);
        }
        pages.sort_by_key(|page| page.key.replace("index", ""));
        let mut skills = Vec::new();
        for folder in list(&root.join(".agents/skills"))? {
            let path = folder.join("SKILL.md");
            if path.is_file() {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                skills.push(Page::read(root, &path, name.into_owned())?);
            }
        }
        Ok(Guides { pages, skills })
    }

    /// A guide by its key; a folder means its index.
    pub(crate) fn page(&self, key: &str) -> Option<&Page> {
        let key = key.trim_end_matches(".md").trim_matches('/');
        let index = format!("{key}/index");
        let mut pages = self.pages.iter();
        pages.find(|page| page.key == key || page.key == index)
    }

    /// A skill by its name, or by the name of its block.
    pub(crate) fn skill(&self, name: &str) -> Option<&Page> {
        let block = format!("g1-{name}");
        let find = |name: &str| self.skills.iter().find(|page| page.key == name);
        find(name).or_else(|| find(&block))
    }

    /// What the "What's in it" table of a block's skill says each item is for.
    pub(crate) fn purposes(&self, block: &str) -> HashMap<String, String> {
        let mut purposes = HashMap::default();
        let Some(page) = self.skill(&format!("g1-{block}")) else {
            return purposes;
        };
        let Some(section) = page.section("What's in it") else {
            return purposes;
        };
        for line in &page.lines[section.lines.clone()] {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").collect();
            if !line.starts_with('|') || cells.len() < 3 {
                continue;
            }
            for name in code_spans(cells[0]) {
                let name = name.trim_matches(|c: char| !c.is_alphanumeric());
                let name = name.split('<').next().unwrap_or(name);
                purposes.insert(name.to_string(), cells[1].trim().to_string());
            }
        }
        purposes
    }
}

fn markdown_files(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut files = Vec::new();
    for path in list(folder)? {
        if path.is_dir() {
            files.extend(markdown_files(&path)?);
        } else if path.extension().is_some_and(|e| e == "md") {
            files.push(path);
        }
    }
    Ok(files)
}

fn sections(lines: &[String]) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut fenced = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let level = line.len() - line.trim_start_matches('#').len();
        if fenced || level == 0 || !line[level..].starts_with(' ') {
            continue;
        }
        for open in &mut sections {
            if open.lines.end == lines.len() && open.level >= level {
                open.lines.end = i;
            }
            open.own_end = open.own_end.min(i.max(open.lines.start + 1));
        }
        let title = line[level..].trim().replace('`', "");
        sections.push(Section {
            slug: slug(&title),
            title,
            level,
            lines: i..lines.len(),
            own_end: lines.len(),
        });
    }
    sections
}

pub(crate) fn slug(title: &str) -> String {
    let title = title.to_lowercase();
    let kept = title
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    kept.map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// The text between single backticks.
pub(crate) fn code_spans(line: &str) -> impl Iterator<Item = &str> {
    line.split('`').skip(1).step_by(2)
}

/// The first sentence of a doc comment or page, on one line, cut at about 160 characters.
pub(crate) fn first_sentence(text: &str) -> String {
    let mut paragraphs = text.split("\n\n");
    let paragraph = paragraphs.find(|p| !p.starts_with('#')).unwrap_or("");
    if paragraph.starts_with("```") {
        return String::new();
    }
    let line = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = line
        .match_indices(". ")
        .map(|(i, _)| i)
        .find(|i| !line[..*i].ends_with("e.g") && !line[..*i].ends_with("i.e"));
    let sentence = end.map_or(line.as_str(), |i| &line[..=i]);
    if sentence.chars().count() <= 160 {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(157).collect();
    let cut = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(start, _)| start);
    format!("{cut} ...")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_nest_and_ignore_code() {
        let text = "# Page\n\nIntro.\n\n## One `x`\n\n```\n# not one\n```\n\n### Deep\n\ntext\n\n## Two\nend";
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let found: Vec<_> = sections(&lines)
            .into_iter()
            .map(|s| (s.slug, s.lines, s.own_end))
            .collect();
        assert_eq!(
            found,
            [
                ("page".to_string(), 0..16, 4),
                ("one-x".to_string(), 4..14, 10),
                ("deep".to_string(), 10..14, 14),
                ("two".to_string(), 14..16, 16),
            ]
        );
    }

    #[test]
    fn a_sentence_ends_at_its_period() {
        assert_eq!(first_sentence("Reads a\nfile. Then more."), "Reads a file.");
        assert_eq!(first_sentence("One, e.g. this. Two"), "One, e.g. this.");
        assert_eq!(first_sentence("No period\n\nNext"), "No period");
    }
}
