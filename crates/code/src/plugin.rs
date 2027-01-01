//! Plugins: pages beside an agent that show the owner what it works on. A plugin is on for the projects
//! the owner chooses, and shows the files it takes. Agents open and close pages through the team.

use g1::uic::tr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use g1::ui::{Cx, Element, ElementId, column, label, row, spacer};
use g1::uic::{Size, UiIcon, Variant, segmented, ui_icon, ui_icon_button};

use crate::changes::tip;
use crate::{model, preview};

/// How many pages an agent has open at most; another one closes the oldest.
const MOST: usize = 4;
/// The same for an app that draws the tabs itself.
const MOST_TABS: usize = 64;
/// How much of a file's name a tab shows.
const NAME: usize = 24;

#[derive(Debug)]
pub(crate) struct Plugin {
    /// Its name in `project.conf`.
    pub id: &'static str,
    pub name: &'static str,
    /// What the owner reads about it.
    pub about: &'static str,
    /// What an agent has to know to make files for it.
    pub hint: &'static str,
    pub takes: fn(&Path) -> bool,
    /// Reads a file before its page opens, and says what its agent should know.
    pub check: fn(&Page) -> Result<String, String>,
    /// Makes the view of a file, or of a sample in a simulation.
    pub open: fn(&Page, bool) -> Box<dyn Viewer>,
}

/// Every plugin there is.
pub(crate) static PLUGINS: [Plugin; 2] = [preview::PLUGIN, model::PLUGIN];

/// What shows a file, for as long as its page is open.
pub(crate) trait Viewer {
    /// Called in every frame the page is visible. It looks for changes of the file itself.
    fn view(&mut self, cx: &mut Cx, id: &str) -> Element;

    /// Where the owner went from it since the last call.
    fn take_link(&mut self) -> Option<Link> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Link {
    /// An address for the browser.
    Web(String),
    File(PathBuf),
    /// Something of the file that the owner wants to write to the agent about.
    Mention(String),
}

/// The plugins with these ids.
pub(crate) fn chosen(ids: &[String]) -> impl Iterator<Item = &'static Plugin> {
    PLUGINS
        .iter()
        .filter(|plugin| ids.iter().any(|id| id == plugin.id))
}

/// A file that is shown.
#[derive(Debug, Clone)]
pub(crate) struct Page {
    pub plugin: &'static Plugin,
    /// The folder that what the file refers to has to be in.
    pub root: PathBuf,
    pub path: PathBuf,
    /// What the owner has chosen in it, which its agent can ask for. All copies share it.
    pub noted: Arc<Mutex<String>>,
}

impl Page {
    pub(crate) fn note(&self, what: &str) {
        what.clone_into(&mut self.noted.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub(crate) fn noted(&self) -> String {
        let noted = self.noted.lock();
        noted.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Finds `file`, which can be relative to one of `roots`, for one of the plugins with `ids`.
    pub(crate) fn find(file: &str, roots: &[PathBuf], ids: &[String]) -> Result<Page, String> {
        // An absolute path replaces the root it is joined to.
        let path = roots
            .iter()
            .map(|root| root.join(file))
            .find(|path| path.is_file())
            .and_then(|path| path.canonicalize().ok())
            .ok_or_else(|| format!("There is no file {file}."))?;
        let plugin = chosen(ids)
            .find(|plugin| (plugin.takes)(&path))
            .ok_or_else(|| format!("No plugin of this project shows files like {file}."))?;
        let root = roots
            .iter()
            .filter_map(|root| root.canonicalize().ok())
            .find(|root| path.starts_with(root))
            .or_else(|| path.parent().map(Path::to_owned))
            .unwrap_or_default();
        Ok(Page {
            plugin,
            root,
            path,
            noted: Arc::default(),
        })
    }

    fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        if name.chars().count() <= NAME {
            return name.into_owned();
        }
        name.chars().take(NAME - 1).chain(['…']).collect()
    }
}

/// The open pages of an agent.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pages {
    pub open: Vec<Page>,
    /// The one that shows.
    pub front: usize,
}

impl Pages {
    pub(crate) fn show(&mut self, page: Page) {
        self.show_among(page, MOST);
    }

    /// Opens a page, or brings it to the front. With `most` open it closes the oldest.
    fn show_among(&mut self, page: Page, most: usize) {
        if let Some(at) = self.open.iter().position(|open| open.path == page.path) {
            self.front = at;
            return;
        }
        if self.open.len() >= most {
            self.open.remove(0);
        }
        self.open.push(page);
        self.front = self.open.len() - 1;
    }

    /// Closes the pages that `closes` picks, and says how many.
    pub(crate) fn close(&mut self, closes: impl Fn(&Page) -> bool) -> usize {
        let before = self.open.len();
        let front = self.open.get(self.front).map(|page| page.path.clone());
        self.open.retain(|page| !closes(page));
        let still = self
            .open
            .iter()
            .position(|p| Some(&p.path) == front.as_ref());
        self.front = still.unwrap_or(self.open.len().saturating_sub(1));
        before - self.open.len()
    }

    /// Keeps the page of `from` open where it is, as the one of `to`.
    pub(crate) fn renamed(&mut self, from: &Path, to: &Path) {
        if self.open.iter().any(|page| page.path == from) {
            self.close(|page| page.path == to);
        }
        for page in &mut self.open {
            if page.path == from {
                to.clone_into(&mut page.path);
            }
        }
    }
}

/// What the owner did with a page.
#[derive(Debug, PartialEq)]
pub(crate) enum Act {
    Front(usize),
    Close(PathBuf),
    /// Open the file in the desktop's own program for it.
    Outside(PathBuf),
    Follow(Link),
}

/// The pages beside one agent on the screen.
pub(crate) struct Beside {
    viewers: Vec<(PathBuf, Box<dyn Viewer>)>,
    /// The agent's share of the width.
    pub ratio: f32,
}

impl Default for Beside {
    fn default() -> Beside {
        Beside {
            viewers: Vec::new(),
            ratio: 0.5,
        }
    }
}

impl Beside {
    /// The page in front, or nothing when none is open. Above it are the tabs and what closes it,
    /// unless the app around it has those.
    pub(crate) fn view(
        &mut self,
        cx: &mut Cx,
        id: &str,
        pages: &Pages,
        sample: bool,
        tabs: bool,
    ) -> Option<(Element, Option<Act>)> {
        self.viewers
            .retain(|(path, _)| pages.open.iter().any(|page| page.path == *path));
        let page = pages.open.get(pages.front)?;
        let at = self.viewers.iter().position(|(path, _)| *path == page.path);
        let at = at.unwrap_or_else(|| {
            let viewer = (page.plugin.open)(page, sample);
            self.viewers.push((page.path.clone(), viewer));
            self.viewers.len() - 1
        });
        let viewer = &mut self.viewers[at].1;
        let body = viewer.view(cx, id);
        let mut act = viewer.take_link().map(Act::Follow);

        let button = |what: &str, icon| {
            let name = format!("{what} {id}");
            ui_icon_button(&name, icon, Variant::Ghost, Size::Sm).id(ElementId::new(&name))
        };
        let outside = button("outside", UiIcon::ExternalLink).disabled(sample);
        let close = button("close", UiIcon::Close);
        if outside.clicked() {
            act = Some(Act::Outside(page.path.clone()));
        } else if close.clicked() {
            act = Some(Act::Close(page.path.clone()));
        }
        let head = row()
            .gap(8.0)
            .padding_xy(10.0, 4.0)
            .align_center()
            .shrink(0.0);
        let head = if tabs && pages.open.len() > 1 {
            let names: Vec<String> = pages.open.iter().map(Page::name).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let tabs = segmented(&format!("tabs {id}"), &names, pages.front);
            if let Some(at) = tabs.selected() {
                act = Some(Act::Front(at));
            }
            head.child(row().grow(1.0).clip().child(tabs.shrink(0.0)))
        } else {
            head.child(ui_icon(UiIcon::File, 13.0))
                .child(label(page.name()).nowrap())
                .child(spacer())
        };
        let head = head
            .child(tip(
                &format!("outside tip {id}"),
                &tr!("Open the file in its own program"),
                outside,
            ))
            .children(tabs.then(|| {
                let id = format!("close tip {id}");
                tip(&id, &tr!("Close this page"), close)
            }));
        let whole = column()
            .child(head)
            .child(column().grow(1.0).full_width().child(body));
        Some((whole, act))
    }
}

/// Files and 3D models for apps embedding a conversation beside a folder, which draw the tabs
/// themselves.
#[derive(Default)]
pub struct PreviewTabs {
    pages: Pages,
    beside: Beside,
    mention: Option<(PathBuf, String)>,
}

impl PreviewTabs {
    pub fn show(&mut self, root: &Path, file: &Path) -> Result<(), String> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let path = file.canonicalize().map_err(|e| e.to_string())?;
        let plugin = PLUGINS.iter().find(|plugin| (plugin.takes)(&path));
        let Some(plugin) = plugin.filter(|_| path.starts_with(&root) && path.is_file()) else {
            return Err(
                "Choose a Markdown, HTML, image or 3D file in the conversation folder.".into(),
            );
        };
        let page = Page {
            plugin,
            root,
            path,
            noted: Arc::default(),
        };
        self.pages.show_among(page, MOST_TABS);
        Ok(())
    }

    /// The open files, oldest first.
    pub fn open(&self) -> impl Iterator<Item = &Path> {
        self.pages.open.iter().map(|page| page.path.as_path())
    }

    pub fn front(&self) -> Option<&Path> {
        self.pages
            .open
            .get(self.pages.front)
            .map(|page| page.path.as_path())
    }

    pub fn close(&mut self, file: Option<&Path>) {
        self.pages
            .close(|page| file.is_none_or(|file| page.path == file));
    }

    /// The part that the owner has chosen in each open model.
    pub fn chosen(&self) -> Vec<(PathBuf, String)> {
        let open = self.pages.open.iter();
        open.map(|page| (page.path.clone(), page.noted()))
            .filter(|(_, part)| !part.is_empty())
            .collect()
    }

    /// The model and its part that the owner wants to write about, once.
    pub fn take_mention(&mut self) -> Option<(PathBuf, String)> {
        self.mention.take()
    }

    /// Follows a file that got another name.
    pub fn renamed(&mut self, from: &Path, to: &Path) {
        self.pages.renamed(from, to);
    }

    pub fn view(&mut self, cx: &mut Cx, id: &str) -> Result<Option<Element>, String> {
        let Some((view, action)) = self.beside.view(cx, id, &self.pages, false, false) else {
            return Ok(None);
        };
        if let Some(action) = action {
            cx.request_redraw();
            match action {
                Act::Front(at) => self.pages.front = at,
                Act::Close(path) => self.close(Some(&path)),
                Act::Outside(path) => crate::view::open_outside(path.as_os_str())?,
                Act::Follow(Link::Web(address)) => crate::view::open_outside(address.as_ref())?,
                Act::Follow(Link::File(path)) => {
                    let root = self.pages.open[self.pages.front].root.clone();
                    self.show(&root, &path)?;
                }
                Act::Follow(Link::Mention(part)) => {
                    self.mention = self.front().map(|path| (path.to_owned(), part));
                }
            }
        }
        Ok(Some(view))
    }
}

/// A page of the sample project.
pub(crate) fn sample() -> Page {
    Page {
        plugin: &PLUGINS[0],
        root: "/home/alex/poster".into(),
        path: "/home/alex/poster/plan.md".into(),
        noted: Arc::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;

    #[test]
    fn a_file_is_found_in_the_folder_for_pages_and_then_in_the_project() {
        let scratch = Scratch::new("pages");
        let roots = ["pages", "app"].map(|name| scratch.0.join(name));
        for (root, file) in [
            (0, "a.html"),
            (1, "a.html"),
            (1, "docs/plan.md"),
            (1, "x.rs"),
        ] {
            let path = roots[root].join(file);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
            std::fs::write(path, "x").expect("write");
        }
        let outside = scratch.0.join("b.html");
        std::fs::write(&outside, "x").expect("write");
        let ids = ["preview".to_owned()];
        let find = |file: &str| Page::find(file, &roots, &ids);
        assert_eq!(
            find("a.html").expect("a page").path,
            roots[0].join("a.html")
        );
        let plan = find("docs/plan.md").expect("a page");
        assert_eq!(
            (&plan.path, &plan.root),
            (&roots[1].join("docs/plan.md"), &roots[1])
        );
        let outside = find(&outside.to_string_lossy()).expect("a page");
        assert_eq!(
            outside.root, scratch.0,
            "it reaches no further than its folder"
        );
        assert!(find("x.rs").is_err() && find("gone.html").is_err());
        assert!(Page::find("a.html", &roots, &[]).is_err());
    }

    #[test]
    fn a_page_opens_once_and_the_one_in_front_stays_there() {
        let page = |name: &str| Page {
            path: name.into(),
            ..sample()
        };
        let mut pages = Pages::default();
        let front = |pages: &Pages| pages.open[pages.front].path.clone();
        for name in ["a", "b", "c", "a"] {
            pages.show(page(name));
        }
        assert_eq!((pages.open.len(), front(&pages)), (3, "a".into()));
        pages.show(page("c"));
        assert_eq!(pages.close(|page| page.path == Path::new("a")), 1);
        assert_eq!(front(&pages), Path::new("c"));
        assert_eq!(pages.close(|page| page.path == Path::new("c")), 1);
        assert_eq!(front(&pages), Path::new("b"));
        for name in ["1", "2", "3", "4"] {
            pages.show(page(name));
        }
        assert_eq!((pages.open.len(), front(&pages)), (MOST, "4".into()));
        pages.renamed(Path::new("4"), Path::new("2"));
        assert_eq!((pages.open.len(), front(&pages)), (MOST - 1, "2".into()));
        pages.renamed(Path::new("gone"), Path::new("2"));
        assert_eq!(pages.close(|_| true), MOST - 1);
        assert!(pages.open.is_empty());
    }
}
