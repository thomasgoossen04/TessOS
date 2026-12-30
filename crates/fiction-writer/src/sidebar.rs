//! The sidebar of an open series: where to go, every page by what it is, and the backup.

use crate::{
    Dialog, Place, Writer,
    changes::Menu,
    numbers::order,
    series::{MODES, page_parts},
};
use g1::ui::{Cx, Element, ElementId, Point, column, row, scroll_y};
use g1::uic::{
    Size, UiIcon, Variant, current_theme, heading, muted, overline, search_input,
    sidebar_item_ui_icon, tooltip, ui_icon_button,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const ICONS: [UiIcon; 4] = [UiIcon::FileText, UiIcon::Globe, UiIcon::User, UiIcon::Map];
/// How many pages a series has before the sidebar offers a search.
const SEARCH_FROM: usize = 8;

enum Go {
    Library,
    Home,
    Chat,
    Book,
    Page(String),
    New(usize, String),
    Proposal(String),
    /// A page that the chat wants to change.
    Wanted(String),
    Fold(String),
    Menu(Menu, Point),
    Backup,
}

/// What an agent's file is called in the sidebar, and what it is.
pub(crate) fn proposal_name(file: &str) -> (String, &'static str) {
    let (folder, key) = file.split_once('/').unwrap_or(("", file));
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
        let running = self.master.as_ref().is_some_and(|m| m.terminal.is_some());
        for (id, icon, text, place, badge) in [
            ("nav-home", UiIcon::Home, "Overview", Place::Home, ""),
            (
                "nav-chat",
                UiIcon::MessageSquare,
                "Story chat",
                Place::Chat,
                match (self.wants.is_empty(), running) {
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
        ] {
            let item = sidebar_item_ui_icon(id, icon, text, self.place == place, badge)
                .disabled(locked && place == Place::Home);
            if item.clicked() {
                go = Some(match place {
                    Place::Home => Go::Home,
                    Place::Book => Go::Book,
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
        let mut stories: BTreeMap<&str, Vec<(&str, usize, &str)>> = BTreeMap::new();
        let mut shared: [Vec<(&str, usize, &str)>; 4] = Default::default();
        for key in keys {
            let Some((mode, story, title)) = page_parts(key) else {
                continue;
            };
            if !format!("{story} {title}").to_lowercase().contains(&find) {
                continue;
            }
            if story.is_empty() {
                shared[mode].push((key, mode, title));
            } else {
                stories.entry(story).or_default().push((key, mode, title));
            }
        }
        let page = |(key, mode, title): &(&str, usize, &str), go: &mut Option<Go>| {
            let badge = if series.drafts.contains_key(*key) || (self.key == *key && self.dirty()) {
                "Unsaved"
            } else if series.prelude.iter().any(|kept| kept == *key) {
                "Prelude"
            } else if series.pages.contains_key(*key) {
                ""
            } else {
                "New"
            };
            let active = self.place == Place::Page && self.key == *key;
            let item =
                sidebar_item_ui_icon(&format!("page-{key}"), ICONS[*mode], title, active, badge)
                    .disabled(locked);
            if item.clicked() {
                *go = Some(Go::Page((*key).to_owned()));
            } else if item.right_clicked() && !locked {
                *go = Some(Go::Menu(Menu::Page((*key).to_owned()), mouse));
            }
            item
        };
        let section = |title: &str, tip: &str, mode: usize, go: &mut Option<Go>| {
            let (add, clicked) = small(&format!("add-{title}"), UiIcon::Plus, tip);
            if clicked {
                *go = Some(Go::New(mode, String::new()));
            }
            row()
                .align_center()
                .padding_xy(8., 0.)
                .child(overline(title).grow(1.))
                .child(add)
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
            let open = !self.folded.contains("/chat");
            let fold = sidebar_item_ui_icon(
                "fold-/chat",
                if open {
                    UiIcon::ChevronDown
                } else {
                    UiIcon::ChevronRight
                },
                "From the story chat",
                false,
                &(master.files.len() + self.wants.len()).to_string(),
            );
            if fold.clicked() {
                go = Some(Go::Fold("/chat".into()));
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
        list = list.child(section("Stories", "New story", 0, &mut go));
        if stories.is_empty() && find.is_empty() {
            list = list.child(first("Write the first chapter", 0, &mut go));
        }
        for pages in &mut shared {
            pages.sort_by_cached_key(|(key, ..)| order(key));
        }
        for (story, mut pages) in stories {
            pages.sort_by_cached_key(|(key, ..)| order(key));
            let open = !find.is_empty() || !self.folded.contains(story);
            let fold = sidebar_item_ui_icon(
                &format!("fold-{story}"),
                if open {
                    UiIcon::ChevronDown
                } else {
                    UiIcon::ChevronRight
                },
                story,
                false,
                "",
            )
            .grow(1.);
            if fold.clicked() {
                go = Some(Go::Fold(story.to_owned()));
            } else if fold.right_clicked() && !locked {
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
                let mut inside = column().gap(2.).margin_edges(indent());
                for entry in &pages {
                    inside = inside.child(page(entry, &mut go));
                }
                list = list.child(inside);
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
            list = list.child(section(title, tip, mode, &mut go));
            if shared[mode].is_empty() {
                list = list.child(first(empty, mode, &mut go));
            }
            for entry in &shared[mode] {
                list = list.child(page(entry, &mut go));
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
            side = side.child(muted("Other pages open once the AI is done.").text_size(11.5));
        }

        if let Some(go) = go {
            self.follow(go, locked);
            cx.request_redraw();
        }
        side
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
            Go::Fold(name) => {
                if !self.folded.remove(&name) {
                    self.folded.insert(name);
                }
            }
            Go::Proposal(file) => self.show_proposal(&file),
            Go::Wanted(key) => {
                self.status.clear();
                self.place = Place::Chat;
                self.asked = Some(key);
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
            Go::Page(key) => self.select(key),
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
