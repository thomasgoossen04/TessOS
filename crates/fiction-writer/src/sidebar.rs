//! The sidebar of an open series: where to go, every page by what it is, and the backup.

use crate::{
    Dialog, Place, Writer,
    changes::Menu,
    folds::Folds,
    groups::Shelf,
    numbers::order,
    series::{MODES, page_parts},
};
use g1::ui::{Cx, Element, ElementId, Point, Visual, column, row, scroll_y};
use g1::uic::{
    Size, UiIcon, Variant, current_theme, heading, muted, overline, search_input,
    sidebar_item_ui_icon, tooltip, ui_icon_button, ui_icon_muted,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const ICONS: [UiIcon; 4] = [UiIcon::FileText, UiIcon::Globe, UiIcon::User, UiIcon::Map];
/// How many pages a series has before the sidebar offers a search.
const SEARCH_FROM: usize = 8;
/// How many pages a part such as World has at most to start open.
const SHORT: usize = 10;
/// The folders of the pages that all stories share, by mode.
const FOLDERS: [&str; 4] = ["", "World", "Characters", "Plans"];

enum Go {
    Library,
    Home,
    Chat,
    Book,
    Art,
    Page(String),
    New(usize, String),
    Proposal(String),
    /// A page that the chat wants to change.
    Wanted(String),
    /// Parts of the sidebar to open or close.
    Fold(Vec<(String, bool)>),
    Menu(Menu, Point),
    Backup,
}

/// What an agent's file is called in the sidebar, and what it is.
pub(crate) fn proposal_name(file: &str) -> (String, &'static str) {
    let (folder, key) = file.split_once('/').unwrap_or(("", file));
    if folder == crate::studio::WORK || crate::art::valid(key) {
        let kind = match key.ends_with(".blend") {
            true if key.starts_with(crate::art::PICTURES) => "Scene",
            true => "Model",
            false if key.ends_with(".svg") => "Drawing",
            false => "Picture",
        };
        return (crate::art::title(key).to_owned(), kind);
    }
    let title = page_parts(key).map_or_else(
        || key.strip_suffix(".md").unwrap_or(key).to_owned(),
        |(_, story, title)| {
            if story.is_empty() {
                title.to_owned()
            } else {
                format!("{story} · {title}")
            }
        },
    );
    let kind = match folder {
        "Briefs" => "Brief",
        "Writer" => "Chapter",
        "Checks" => "Check",
        "Drafts" => "Proposal",
        "Changes" => "Changes",
        _ => "Preview",
    };
    (title, kind)
}

fn small(id: &str, icon: UiIcon, tip: &str) -> (Element, bool) {
    let button = ui_icon_button(id, icon, Variant::Ghost, Size::Sm).id(ElementId::new(id));
    let clicked = button.clicked();
    (tooltip(&format!("{id}-tip"), tip, "", button), clicked)
}

fn chevron(open: bool) -> UiIcon {
    if open {
        UiIcon::ChevronDown
    } else {
        UiIcon::ChevronRight
    }
}

/// Draws the parts that fold.
struct Shelves<'a> {
    page: &'a dyn Fn(&str, &mut Option<Go>) -> Element,
    unsaved: &'a dyn Fn(&str) -> bool,
    folds: &'a Folds,
    /// A search shows everything it found.
    searching: bool,
}

impl Shelves<'_> {
    /// How many pages a part has, and whether it hides unsaved ones.
    fn note(&self, shelf: &Shelf, open: bool) -> String {
        if !open && shelf.any(self.unsaved) {
            "Unsaved".into()
        } else {
            shelf.count().to_string()
        }
    }

    fn fold(&self, shelf: &Shelf, open: bool, go: &mut Option<Go>) -> Element {
        let item = sidebar_item_ui_icon(
            &format!("fold-{}", shelf.id),
            chevron(open),
            &shelf.title,
            false,
            &self.note(shelf, open),
        );
        if item.clicked() {
            *go = Some(Go::Fold(vec![(shelf.id.clone(), !open)]));
        }
        item
    }

    /// The groups of a part, and then its other pages.
    fn inside(&self, shelf: &Shelf, go: &mut Option<Go>) -> Element {
        let mut list = column().gap(2.);
        for inner in &shelf.shelves {
            let open = self.searching || self.folds.is_open(&inner.id, false);
            list = list.child(self.fold(inner, open, go));
            if open {
                list = list.child(self.inside(inner, go).margin_edges(indent()));
            }
        }
        for key in &shelf.pages {
            list = list.child((self.page)(key, go));
        }
        list
    }
}

impl Writer {
    pub(crate) fn sidebar(&mut self, cx: &mut Cx) -> Element {
        let theme = current_theme();
        let mouse = cx.mouse_position();
        let locked = self.job.is_some();
        let mut go = None;
        let mut side = column()
            .width(272.)
            .full_height()
            .padding(12.)
            .gap(8.)
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur());
        let Some(series) = &self.series else {
            return side;
        };
        let (back, left) = small("all-series", UiIcon::ArrowLeft, "All series");
        if left {
            go = Some(Go::Library);
        }
        side = side.child(
            row()
                .gap(8.)
                .align_center()
                .child(back)
                .child(heading(&self.name.text, 3).truncate().grow(1.)),
        );
        let asks = !self.wants.is_empty() || self.script_waits();
        let running = self.master.as_ref().is_some_and(|m| m.terminal.is_some());
        for (id, icon, text, place, badge) in [
            ("nav-home", UiIcon::Home, "Overview", Place::Home, ""),
            (
                "nav-chat",
                UiIcon::MessageSquare,
                "Story chat",
                Place::Chat,
                match (!asks, running) {
                    (false, _) => "Asks",
                    (true, true) => "Open",
                    (true, false) => "",
                },
            ),
            (
                "nav-book",
                UiIcon::BookOpen,
                "Book and export",
                Place::Book,
                "",
            ),
            ("nav-art", UiIcon::Palette, "Art", Place::Art, ""),
        ] {
            let item = sidebar_item_ui_icon(id, icon, text, self.place == place, badge)
                .disabled(locked && place == Place::Home);
            if item.clicked() {
                go = Some(match place {
                    Place::Home => Go::Home,
                    Place::Book => Go::Book,
                    Place::Art => Go::Art,
                    _ => Go::Chat,
                });
            }
            side = side.child(item);
        }

        let mut keys: BTreeSet<&String> = series.pages.keys().chain(series.drafts.keys()).collect();
        if !self.key.is_empty() {
            keys.insert(&self.key);
        }
        if keys.len() >= SEARCH_FROM {
            side = side.child(search_input("find-page", &mut self.find, ""));
        } else if !self.find.text.is_empty() {
            self.find.set_text("");
        }
        let find = self.find.text.trim().to_lowercase();
        let mut keys = keys
            .into_iter()
            .map(String::as_str)
            .filter(|key| {
                page_parts(key).is_some_and(|(_, story, title)| {
                    format!("{story} {title}").to_lowercase().contains(&find)
                })
            })
            .collect::<Vec<_>>();
        keys.sort_by_cached_key(|key| order(key));
        let mut stories: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut shared: [Vec<&str>; 4] = Default::default();
        for key in keys {
            match page_parts(key) {
                Some((mode, "", _)) => shared[mode].push(key),
                Some((_, story, _)) => stories.entry(story).or_default().push(key),
                None => {}
            }
        }
        let unsaved =
            |key: &str| series.drafts.contains_key(key) || (self.key == key && self.dirty());
        let page = |key: &str, go: &mut Option<Go>| {
            let (mode, _, title) = page_parts(key).unwrap_or((0, "", key));
            let badge = if unsaved(key) {
                "Unsaved"
            } else if series.prelude.iter().any(|kept| kept == key) {
                "Prelude"
            } else if series.pages.contains_key(key) {
                ""
            } else {
                "New"
            };
            let active = self.place == Place::Page && self.open_key() == key;
            let item =
                sidebar_item_ui_icon(&format!("page-{key}"), ICONS[mode], title, active, badge);
            if item.clicked() {
                *go = Some(Go::Page(key.to_owned()));
            } else if item.right_clicked() && !locked {
                *go = Some(Go::Menu(Menu::Page(key.to_owned()), mouse));
            }
            item
        };
        let section = |title: &str, tip: &str, mode: usize, name: Element, go: &mut Option<Go>| {
            let (add, clicked) = small(&format!("add-{title}"), UiIcon::Plus, tip);
            if clicked {
                *go = Some(Go::New(mode, String::new()));
            }
            row()
                .align_center()
                .padding_xy(8., 0.)
                .child(name)
                .child(add)
        };
        let searching = !find.is_empty();
        let shelves = Shelves {
            page: &page,
            unsaved: &unsaved,
            folds: &self.folds,
            searching,
        };
        let first = |text: &str, mode: usize, go: &mut Option<Go>| {
            let item = sidebar_item_ui_icon(
                &format!("first-{}", MODES[mode]),
                UiIcon::Plus,
                text,
                false,
                "",
            )
            .disabled(locked);
            if item.clicked() {
                *go = Some(Go::New(mode, String::new()));
            }
            item
        };

        let mut list = column().gap(2.).full_width();
        if let Some(master) = &self.master
            && !(master.files.is_empty() && self.wants.is_empty())
            && find.is_empty()
        {
            let open = self.folds.is_open("/chat", true);
            let fold = sidebar_item_ui_icon(
                "fold-/chat",
                chevron(open),
                "From the story chat",
                false,
                &(master.files.len() + self.wants.len()).to_string(),
            );
            if fold.clicked() {
                go = Some(Go::Fold(vec![("/chat".into(), !open)]));
            }
            list = list.child(fold);
            if open {
                let mut files = column().gap(2.).margin_edges(indent());
                for (key, text) in &self.wants {
                    let (title, _) = proposal_name(&format!("Accepted/{key}"));
                    let kind = match text {
                        None => "Delete?",
                        Some(_) if series.pages.contains_key(key) => "Change?",
                        Some(_) => "Add?",
                    };
                    let active = self.place == Place::Chat && self.asked.as_ref() == Some(key);
                    let id = format!("wants-{key}");
                    let item = sidebar_item_ui_icon(&id, UiIcon::Sparkles, &title, active, kind);
                    if item.clicked() {
                        go = Some(Go::Wanted(key.clone()));
                    }
                    files = files.child(item);
                }
                for file in &master.files {
                    let (title, kind) = proposal_name(file);
                    let active = self.place == Place::Chat
                        && self.asked.is_none()
                        && master.front() == Some(file);
                    let item = sidebar_item_ui_icon(
                        &format!("agent-{file}"),
                        UiIcon::Sparkles,
                        &title,
                        active,
                        kind,
                    );
                    if item.clicked() {
                        go = Some(Go::Proposal(file.clone()));
                    } else if item.right_clicked() && !locked {
                        go = Some(Go::Menu(Menu::Proposal(file.clone()), mouse));
                    }
                    files = files.child(item);
                }
                list = list.child(files);
            }
        }
        list = list.child(section(
            "Stories",
            "New story",
            0,
            overline("Stories").grow(1.),
            &mut go,
        ));
        if stories.is_empty() && find.is_empty() {
            list = list.child(first("Write the first chapter", 0, &mut go));
        }
        // The folds around the open page.
        let mut around = None;
        for (story, pages) in stories {
            let folder = format!("Stories/{story}");
            let shelf = series.groups.shelf(&folder, story, story, pages);
            around = around.or_else(|| shelf.path(self.open_key()));
            let open = searching || self.folds.is_open(story, true);
            let fold = shelves.fold(&shelf, open, &mut go).grow(1.);
            if fold.right_clicked() && !locked {
                go = Some(Go::Menu(Menu::Story(story.to_owned()), mouse));
            }
            let id = format!("more-{story}");
            let (more, clicked) = small(
                &id,
                UiIcon::MoreHorizontal,
                "Number chapters or delete plans",
            );
            if clicked && !locked {
                let at = cx
                    .rect_of(&*id)
                    .map_or(mouse, |r| Point::new(r.x, r.y + r.height));
                go = Some(Go::Menu(Menu::Story(story.to_owned()), at));
            }
            let (add, clicked) = small(
                &format!("add-to-{story}"),
                UiIcon::Plus,
                "New chapter in this story",
            );
            if clicked {
                go = Some(Go::New(0, story.to_owned()));
            }
            list = list.child(
                row()
                    .align_center()
                    .padding_edges(g1::ui::Edges {
                        right: 8.,
                        ..Default::default()
                    })
                    .child(fold)
                    .child(more)
                    .child(add),
            );
            if open {
                list = list.child(shelves.inside(&shelf, &mut go).margin_edges(indent()));
            }
        }
        for (mode, title, tip, empty) in [
            (1, "World", "New world page", "Describe a place"),
            (2, "Characters", "New character", "Add a character"),
            (3, "Series plans", "New plan", "Plan the series"),
        ] {
            if shared[mode].is_empty() && !find.is_empty() {
                continue;
            }
            let id = format!("/{title}");
            if shared[mode].is_empty() {
                let name = overline(title).grow(1.);
                list = list
                    .child(section(title, tip, mode, name, &mut go))
                    .child(first(empty, mode, &mut go));
                continue;
            }
            let pages = std::mem::take(&mut shared[mode]);
            let shelf = series.groups.shelf(FOLDERS[mode], &id, title, pages);
            around = around.or_else(|| shelf.path(self.open_key()));
            let open = searching || self.folds.is_open(&id, shelf.count() <= SHORT);
            let t = current_theme();
            let name = row()
                .id(ElementId::new(&format!("fold-{id}")))
                .grow(1.)
                .height(26.)
                .gap(6.)
                .align_center()
                .rounded(t.style.radius.min(8.))
                .hover(Visual::background(t.palette.field))
                .focusable()
                .child(overline(title))
                .child(
                    muted(&shelves.note(&shelf, open))
                        .text_size(11.)
                        .truncate()
                        .grow(1.),
                )
                .child(ui_icon_muted(chevron(open), 13.));
            if name.clicked() {
                go = Some(Go::Fold(vec![(id, !open)]));
            }
            list = list.child(section(title, tip, mode, name, &mut go));
            if open {
                list = list.child(shelves.inside(&shelf, &mut go));
            }
        }
        side = side.child(scroll_y("library").grow(1.).height(0.).child(list));

        let (icon, text) = if self.origin.is_none() {
            (UiIcon::CloudOff, "Set up a backup")
        } else if self.backup.is_some() {
            (UiIcon::CloudUpload, "Backing up…")
        } else if self.backup_error.is_some() {
            (UiIcon::Warning, "Backup failed")
        } else {
            (UiIcon::Cloud, "Backup is on")
        };
        let backup = sidebar_item_ui_icon("nav-backup", icon, text, false, "");
        if backup.clicked() {
            go = Some(Go::Backup);
        }
        side = side.child(backup);
        if locked {
            side = side
                .child(muted("Other pages are read only until the AI is done.").text_size(11.5));
        }

        if let Some(go) = go {
            self.follow(go, locked);
            cx.request_redraw();
        } else if self.place == Place::Page && !searching {
            self.reveal(cx, around);
        }
        side
    }

    /// Unfolds what the open page is in and scrolls to it, once for each page that opens.
    fn reveal(&mut self, cx: &mut Cx, around: Option<Vec<String>>) {
        if self.revealed != self.open_key() {
            let Some(around) = around else { return };
            self.revealed = self.open_key().to_owned();
            self.scroll_to_page = true;
            self.fold(around.into_iter().map(|id| (id, true)).collect());
            cx.request_redraw();
        } else if self.scroll_to_page
            && let Some(list) = cx.rect_of("library")
            && let Some(item) = cx.rect_of(&*format!("page-{}", self.open_key()))
        {
            // The row is there a frame after its group opened.
            self.scroll_to_page = false;
            let below = item.y + item.height - (list.y + list.height);
            if item.y < list.y || below > 0. {
                let middle = item.y - list.y - (list.height - item.height) / 2.;
                let offset = cx.scroll_offset("library");
                cx.set_scroll_offset("library", offset + middle);
                cx.request_redraw();
            }
        }
    }

    fn fold(&mut self, parts: Vec<(String, bool)>) {
        if let Err(e) = self.folds.set(&parts) {
            self.fail(format!("Cannot remember what is folded: {e}"));
        }
    }

    fn follow(&mut self, go: Go, locked: bool) {
        match go {
            Go::Chat => {
                self.status.clear();
                self.place = Place::Chat;
            }
            Go::Book => {
                self.status.clear();
                self.place = Place::Book;
            }
            Go::Art => {
                self.status.clear();
                self.place = Place::Art;
            }
            Go::Fold(parts) => self.fold(parts),
            Go::Proposal(file) => self.show_proposal(&file),
            Go::Wanted(key) => {
                self.status.clear();
                self.place = Place::Chat;
                self.asked = Some(key);
            }
            Go::Page(key) => {
                self.status.clear();
                self.open_page(key);
            }
            Go::Menu(menu, at) => self.open_menu(menu, at),
            Go::Backup => {
                self.problem.clear();
                self.dialog = Some(Dialog::Backup);
            }
            _ if locked => self.say("Wait for the AI to finish, or stop it first."),
            Go::Library => self.leave(),
            Go::Home => {
                self.status.clear();
                self.place = Place::Home;
            }
            Go::New(mode, story) => self.ask_new(mode, &story),
        }
    }

    pub(crate) fn show_proposal(&mut self, file: &str) {
        self.place = Place::Chat;
        self.asked = None;
        if let Some(master) = &mut self.master
            && let Err(e) = master.show(file)
        {
            self.fail(e);
        }
    }
}

fn indent() -> g1::ui::Edges {
    g1::ui::Edges {
        left: 14.,
        ..Default::default()
    }
}
