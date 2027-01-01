//! The groups of pages in the sidebar, such as phases with arcs. They are `Groups.txt` in the series,
//! which the agent writes, and longer lists without groups get blocks of chapters.

use crate::{numbers, series::page_parts};
use std::collections::BTreeSet;

/// What the chat's copy of the file starts with.
pub(crate) const HELP: &str = "\
<!-- The groups of pages in the sidebar. A change is used at once, and Result.txt says what to correct. -->
<!-- `# Stories/<book>`, `# World`, `# Characters` or `# Plans` says whose pages the groups below hold. -->
<!-- `## Phase One` starts a group, and `### The Atlas Cup` one inside it, down to ####. -->
<!-- `- 1-12` holds the chapters with these numbers, `- 7` one, and `- 120-` all from there on. -->
<!-- `- The Big Exercise` holds the page with that title, also a plan. `- Plans/<title>` is the plan only. -->
<!-- A page in no group shows below them. Leave only these lines for no groups. -->
";
/// How many pages a list has before the sidebar makes groups itself, and how many chapters one has.
const MANY: usize = 20;
/// The deepest heading: a group in a group in a group.
const DEEPEST: usize = 4;

#[derive(Clone, Debug, PartialEq)]
enum Member {
    Numbers(u32, u32),
    /// A title, with `Chapters/` or `Plans/` before it or not.
    Title(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Group {
    title: String,
    members: Vec<Member>,
    groups: Vec<Group>,
}

/// The groups of each folder: a story, `World`, `Characters` or `Plans`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Groups(Vec<Group>);

/// A part of the sidebar that folds, with the pages right in it below its own parts.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Shelf<'a> {
    /// What its fold is remembered by.
    pub id: String,
    pub title: String,
    pub shelves: Vec<Shelf<'a>>,
    pub pages: Vec<&'a str>,
}

impl Shelf<'_> {
    pub(crate) fn count(&self) -> usize {
        self.pages.len() + self.shelves.iter().map(Shelf::count).sum::<usize>()
    }

    pub(crate) fn any(&self, is: &dyn Fn(&str) -> bool) -> bool {
        self.pages.iter().any(|key| is(key)) || self.shelves.iter().any(|s| s.any(is))
    }

    /// The folds that `key` is in, or nothing when it isn't here.
    pub(crate) fn path(&self, key: &str) -> Option<Vec<String>> {
        let mut path = if self.pages.contains(&key) {
            Vec::new()
        } else {
            self.shelves.iter().find_map(|shelf| shelf.path(key))?
        };
        path.push(self.id.clone());
        Some(path)
    }
}

/// `1-12`, `7` or `120-`.
fn numbers(line: &str) -> Option<(u32, u32)> {
    let line = line.replace('–', "-");
    let Some((from, to)) = line.split_once('-') else {
        let one = line.parse().ok()?;
        return Some((one, one));
    };
    let from = from.trim().parse().ok()?;
    let to = match to.trim() {
        "" => u32::MAX,
        to => to.parse().ok()?,
    };
    Some((from, to))
}

fn is_folder(folder: &str) -> bool {
    matches!(folder, "World" | "Characters" | "Plans")
        || folder
            .strip_prefix("Stories/")
            .is_some_and(|story| !story.is_empty() && !story.contains('/'))
}

/// The path of a page below the folder of its groups, without the `.md`.
fn below<'a>(folder: &str, key: &'a str) -> Option<&'a str> {
    key.strip_prefix(folder)?
        .strip_prefix('/')?
        .strip_suffix(".md")
}

impl Member {
    fn read(folder: &str, line: &str) -> Self {
        let line = line.strip_prefix("Accepted/").unwrap_or(line);
        let line = line.strip_suffix(".md").unwrap_or(line);
        let line = line
            .strip_prefix(folder)
            .and_then(|line| line.strip_prefix('/'))
            .unwrap_or(line);
        match numbers(line).filter(|_| folder.starts_with("Stories/")) {
            Some((from, to)) => Self::Numbers(from, to),
            None => Self::Title(line.to_owned()),
        }
    }

    fn is(&self, folder: &str, key: &str) -> bool {
        let Some(path) = below(folder, key) else {
            return false;
        };
        match self {
            Self::Numbers(from, to) => path
                .strip_prefix("Chapters/")
                .and_then(numbers::number)
                .is_some_and(|number| (*from..=*to).contains(&number)),
            Self::Title(title) => {
                path == title || path.split_once('/').is_some_and(|(_, last)| last == title)
            }
        }
    }
}

impl Group {
    fn holds(&self, folder: &str, key: &str) -> bool {
        self.members.iter().any(|member| member.is(folder, key))
    }

    /// The pages in this group and the ones inside it. A page in two that are beside each other is a
    /// problem. One in a group and in one around it belongs to the inner one.
    fn covers<'a>(
        &self,
        folder: &str,
        keys: &[&'a str],
        problems: &mut Vec<String>,
    ) -> BTreeSet<&'a str> {
        let mut all = BTreeSet::new();
        for (at, group) in self.groups.iter().enumerate() {
            let inside = group.covers(folder, keys, problems);
            if let Some(key) = inside.intersection(&all).next() {
                let first = self.groups[..at]
                    .iter()
                    .find(|other| other.covers(folder, &[key], &mut Vec::new()).contains(key));
                problems.push(format!(
                    "{} is in “{}” and in “{}”.",
                    below(folder, key).unwrap_or(key),
                    first.map_or("", |group| &group.title),
                    group.title
                ));
            }
            all.extend(inside);
        }
        all.extend(keys.iter().filter(|key| self.holds(folder, key)));
        all
    }

    /// Takes the pages of this group out of `keys`, the inner groups first.
    fn shelf<'a>(&self, folder: &str, within: &str, keys: &mut Vec<&'a str>) -> Shelf<'a> {
        let id = format!("{within}/{}", self.title);
        let shelves = self
            .groups
            .iter()
            .map(|group| group.shelf(folder, &id, keys))
            .filter(|shelf| shelf.count() > 0)
            .collect();
        let pages;
        (pages, *keys) = keys.iter().partition(|key| self.holds(folder, key));
        Shelf {
            id,
            title: self.title.clone(),
            shelves,
            pages,
        }
    }
}

/// Puts the innermost open groups into the ones around them, until `left` are open.
fn close(open: &mut Vec<Group>, left: usize) {
    while open.len() > left.max(1)
        && let Some(group) = open.pop()
        && let Some(around) = open.last_mut()
    {
        around.groups.push(group);
    }
}

impl Groups {
    /// Reads the file, without the lines that can't be used. Those are in the second part.
    pub(crate) fn read(text: &str) -> (Self, Vec<String>) {
        let mut folders: Vec<Group> = Vec::new();
        let mut open: Vec<Group> = Vec::new();
        let mut problems = Vec::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("<!--") {
                continue;
            }
            let mut wrong = |what: &str| problems.push(format!("line {}: {what}", at + 1));
            let depth = line.bytes().take_while(|b| *b == b'#').count();
            let title = line[depth..].trim();
            if depth == 1 {
                close(&mut open, 1);
                folders.append(&mut open);
                let title = title.trim_end_matches('/');
                if !is_folder(title) {
                    wrong("write `# Stories/<book>`, `# World`, `# Characters` or `# Plans`.");
                } else if folders.iter().any(|folder| folder.title == title) {
                    wrong(&format!(
                        "{title} is there twice. Keep its groups together."
                    ));
                } else {
                    open.push(Group {
                        title: title.to_owned(),
                        ..Group::default()
                    });
                }
            } else if open.is_empty() {
                wrong("there is no line such as `# Stories/<book>` above it that can be used.");
            } else if depth > 1 {
                close(&mut open, depth - 1);
                let around = &open[open.len() - 1];
                if title.is_empty() {
                    wrong("this group has no name.");
                } else if depth > DEEPEST || open.len() < depth - 1 {
                    wrong("a group goes one # deeper than the one around it, down to ####.");
                } else if around.groups.iter().any(|group| group.title == title) {
                    wrong(&format!("there is already a group “{title}” here."));
                } else {
                    open.push(Group {
                        title: title.to_owned(),
                        ..Group::default()
                    });
                }
            } else if open.len() < 2 {
                wrong("start a group with `## <name>` above it.");
            } else {
                let line = line.trim_start_matches(['-', '*', ' ']);
                let member = Member::read(&open[0].title, line);
                if let Member::Numbers(from, to) = member
                    && from > to
                {
                    wrong("the first number is higher than the last.");
                } else if let Some(group) = open.last_mut() {
                    group.members.push(member);
                }
            }
        }
        close(&mut open, 1);
        folders.append(&mut open);
        (Self(folders), problems)
    }

    /// What is wrong with these groups for the pages of the series.
    pub(crate) fn problems(&self, keys: &[&str]) -> Vec<String> {
        fn missing(group: &Group, folder: &str, keys: &[&str], problems: &mut Vec<String>) {
            for member in &group.members {
                if let Member::Title(title) = member
                    && !keys.iter().any(|key| member.is(folder, key))
                {
                    problems.push(format!("{folder} has no page “{title}”."));
                }
            }
            for group in &group.groups {
                missing(group, folder, keys, problems);
            }
        }
        let mut problems = Vec::new();
        for folder in &self.0 {
            let name = &folder.title;
            if keys.iter().any(|key| below(name, key).is_some()) {
                missing(folder, name, keys, &mut problems);
                folder.covers(name, keys, &mut problems);
            } else {
                problems.push(format!("There are no pages in {name}."));
            }
        }
        problems
    }

    /// Tells the agent what the groups leave out.
    pub(crate) fn summary(&self, keys: &[&str]) -> String {
        fn empty(group: &Group, folder: &str, keys: &[&str], found: &mut Vec<String>) {
            for group in &group.groups {
                if group.covers(folder, keys, &mut Vec::new()).is_empty() {
                    found.push(group.title.clone());
                } else {
                    empty(group, folder, keys, found);
                }
            }
        }
        let mut said = "The groups are in use.".to_owned();
        for folder in &self.0 {
            let name = &folder.title;
            let inside = folder.covers(name, keys, &mut Vec::new());
            let left = keys
                .iter()
                .filter(|key| !inside.contains(*key))
                .filter_map(|key| below(name, key))
                .collect::<Vec<_>>();
            if !left.is_empty() {
                said += &format!("\nIn no group of {name}: {}.", left.join(", "));
            }
            let mut without = Vec::new();
            empty(folder, name, keys, &mut without);
            if !without.is_empty() {
                said += &format!(
                    "\nWithout pages in {name}, and so not shown: {}.",
                    without.join(", ")
                );
            }
        }
        said
    }

    /// Sorts the pages of a folder into its groups. `keys` are in the order they are read in, and `id` is
    /// the fold of the folder itself.
    pub(crate) fn shelf<'a>(
        &self,
        folder: &str,
        id: &str,
        title: &str,
        mut keys: Vec<&'a str>,
    ) -> Shelf<'a> {
        let many = keys.len() > MANY;
        let mut shelves = Vec::new();
        if let Some(groups) = self.0.iter().find(|group| group.title == folder) {
            for group in &groups.groups {
                shelves.push(group.shelf(folder, id, &mut keys));
            }
        }
        if many && folder.starts_with("Stories/") {
            let plans: Vec<&str>;
            (plans, keys) = keys
                .into_iter()
                .partition(|key| page_parts(key).is_some_and(|(mode, ..)| mode == 3));
            if keys.len() > MANY {
                shelves.extend(blocks(id, &mut keys));
            }
            shelves.push(Shelf {
                id: format!("{id}//Plans"),
                title: "Plans".into(),
                shelves: Vec::new(),
                pages: plans,
            });
        }
        shelves.retain(|shelf| shelf.count() > 0);
        Shelf {
            id: id.to_owned(),
            title: title.to_owned(),
            shelves,
            pages: keys,
        }
    }
}

/// Takes the numbered chapters out of `keys`, in blocks such as 1 to 20.
fn blocks<'a>(id: &str, keys: &mut Vec<&'a str>) -> Vec<Shelf<'a>> {
    let mut blocks: Vec<(u32, u32, u32, Shelf)> = Vec::new();
    keys.retain(|key| {
        let Some(number) = page_parts(key).and_then(|(.., title)| numbers::number(title)) else {
            return true;
        };
        let block = number.saturating_sub(1) / MANY as u32;
        match blocks.last_mut() {
            Some((last, _, to, shelf)) if *last == block => {
                *to = number;
                shelf.pages.push(key);
            }
            _ => {
                let shelf = Shelf {
                    id: format!("{id}//{block}"),
                    pages: vec![*key],
                    ..Shelf::default()
                };
                blocks.push((block, number, number, shelf));
            }
        }
        false
    });
    blocks
        .into_iter()
        .map(|(_, from, to, mut shelf)| {
            shelf.title = if from == to {
                format!("Chapter {from}")
            } else {
                format!("Chapters {from}–{to}")
            };
            shelf
        })
        .collect()
}

/// The file without its comments, as the series keeps it.
pub(crate) fn plain(text: &str) -> String {
    let lines = text.lines().filter(|l| !l.trim_start().starts_with("<!--"));
    let text = lines.collect::<Vec<_>>().join("\n");
    let text = text.trim();
    if text.is_empty() {
        String::new()
    } else {
        format!("{text}\n")
    }
}

/// The file after pages were renamed or deleted. `keys` are the pages there are now.
pub(crate) fn follow(
    text: &str,
    deletes: &[String],
    renames: &[(String, String)],
    keys: &[&str],
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut folder = "";
    for line in text.lines() {
        let told = line.trim();
        if let Some(name) = told.strip_prefix("# ") {
            folder = name.trim().trim_end_matches('/');
        }
        let member = Member::read(folder, told.trim_start_matches(['-', '*', ' ']));
        let was = |key: &String| member.is(folder, key);
        let other = told.is_empty() || told.starts_with(['#', '<']);
        if other || matches!(member, Member::Numbers(..)) {
            out += line;
            out.push('\n');
            continue;
        }
        let moved = renames
            .iter()
            .filter(|(old, _)| was(old))
            .filter_map(|(_, new)| below(folder, new))
            .collect::<Vec<_>>();
        let gone = !moved.is_empty() || deletes.iter().any(was);
        if !gone || keys.iter().any(|key| member.is(folder, key)) {
            out += line;
            out.push('\n');
        }
        for new in moved {
            out += &format!("- {new}\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters(count: u32) -> Vec<String> {
        (1..=count)
            .map(|n| format!("Stories/Rain/Chapters/{n:02} - Chapter.md"))
            .collect()
    }

    fn keys(of: &[String]) -> Vec<&str> {
        of.iter().map(String::as_str).collect()
    }

    /// The titles and counts of the shelves, with the ones inside them indented.
    fn outline(shelf: &Shelf, depth: usize, out: &mut Vec<String>) {
        for inner in &shelf.shelves {
            let (title, count) = (&inner.title, inner.count());
            out.push(format!("{}{title} {count}", " ".repeat(depth)));
            outline(inner, depth + 1, out);
        }
    }

    fn outlined(groups: &Groups, keys: Vec<&str>) -> Vec<String> {
        let mut out = Vec::new();
        outline(
            &groups.shelf("Stories/Rain", "Rain", "Rain", keys),
            0,
            &mut out,
        );
        out
    }

    const ARCS: &str = "# Stories/Rain\n## Phase One\n- 1-30\n### The Bar\n- 1-10\n- Plans/The Bar\n\
                        ### The Cup\n- 11-20\n## Phase Two\n- 31-\n# World\n## Planets\n- ABC\n";

    #[test]
    fn phases_hold_arcs_and_chapters_to_come() {
        let (groups, problems) = Groups::read(&format!("{HELP}{ARCS}"));
        assert!(problems.is_empty(), "{problems:?}");
        let mut pages = chapters(45);
        pages.push("Stories/Rain/Chapters/Epilogue.md".into());
        pages.push("Stories/Rain/Plans/The Bar.md".into());
        pages.push("Stories/Rain/Plans/Other.md".into());
        pages.push("World/ABC.md".into());
        assert!(groups.problems(&keys(&pages)).is_empty());
        let said = groups.summary(&keys(&pages));
        assert!(said.contains("Chapters/Epilogue, Plans/Other."), "{said}");
        let rain = keys(&pages[..pages.len() - 1]);
        let out = outlined(&groups, rain.clone());
        let is = [
            "Phase One 31",
            " The Bar 11",
            " The Cup 10",
            "Phase Two 15",
            "Plans 1",
        ];
        assert_eq!(out, is);
        let shelf = groups.shelf("Stories/Rain", "Rain", "Rain", rain);
        assert_eq!(shelf.pages, ["Stories/Rain/Chapters/Epilogue.md"]);
        assert_eq!(shelf.count(), 48);
        assert_eq!(
            shelf.path("Stories/Rain/Chapters/03 - Chapter.md"),
            Some(vec![
                "Rain/Phase One/The Bar".into(),
                "Rain/Phase One".into(),
                "Rain".into()
            ])
        );
        assert_eq!(shelf.path("World/ABC.md"), None);
    }

    #[test]
    fn long_stories_get_blocks_and_short_ones_stay_a_list() {
        let none = Groups::default();
        assert!(outlined(&none, keys(&chapters(20))).is_empty());
        let mut pages = chapters(41);
        pages.push("Stories/Rain/Plans/Other.md".into());
        assert_eq!(
            outlined(&none, keys(&pages)),
            [
                "Chapters 1–20 20",
                "Chapters 21–40 20",
                "Chapter 41 1",
                "Plans 1"
            ]
        );
    }

    #[test]
    fn what_cannot_be_used_is_said_and_left_out() {
        let text = "- 1\n# Rain\n## Lost\n# Stories/Rain\n- 1\n## One\n- 9-2\n#### Deep\n- 1-3\n- Nobody\n\
                    ## Two\n- 3-4\n## Two\n# Characters\n## Crew\n";
        let (groups, problems) = Groups::read(text);
        let lines = problems
            .iter()
            .map(|p| p.split_once(':').expect("line").0)
            .collect::<Vec<_>>();
        assert_eq!(
            lines,
            [
                "line 1", "line 2", "line 3", "line 5", "line 7", "line 8", "line 13"
            ]
        );
        let pages = chapters(5);
        assert_eq!(
            groups.problems(&keys(&pages)),
            [
                "Stories/Rain has no page “Nobody”.",
                "Chapters/03 - Chapter is in “One” and in “Two”.",
                "There are no pages in Characters.",
            ]
        );
        // Each page shows once all the same.
        assert_eq!(outlined(&groups, keys(&pages)), ["One 3", "Two 1"]);
    }

    #[test]
    fn groups_follow_renamed_and_deleted_pages() {
        let text = "# Stories/Rain\n## One\n- 1-12\n- The Bar\n- Plans/Cup\n# World\n## Planets\n- ABC\n- Sun\n";
        let bar = |kind: &str, title: &str| format!("Stories/Rain/{kind}/{title}.md");
        let renames = [
            (bar("Plans", "The Bar"), bar("Plans", "The Pub")),
            (bar("Plans", "Cup"), bar("Plans", "The Cup")),
            ("World/ABC.md".into(), "World/Canopus.md".into()),
        ];
        let now = [bar("Chapters", "The Bar"), "World/Canopus.md".into()];
        assert_eq!(
            follow(text, &["World/Sun.md".into()], &renames, &keys(&now)),
            "# Stories/Rain\n## One\n- 1-12\n- The Bar\n- Plans/The Pub\n- Plans/The Cup\n\
             # World\n## Planets\n- Canopus\n"
        );
        assert_eq!(follow(text, &[], &[], &[]), text);
        assert_eq!(plain(&format!("{HELP}\n{text}")), text);
        assert_eq!(plain(HELP), "");
    }
}
