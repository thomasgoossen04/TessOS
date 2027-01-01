//! Renaming and deleting pages: the menu of the sidebar, the questions before a change, and the changes
//! that the story chat proposes. Every one of them is applied by `apply`.

use crate::{
    Dialog, Place, Writer, button, links, numbers, primary,
    series::{self, page_parts},
};
use g1::ui::{
    Cx, Edges, Element, ElementId, Key, OverlayOptions, Point, column, div, row, scroll_y,
};
use g1::uic::{
    Size, Variant, alert_dialog, btn, checkbox, dialog_card, field, menu_item, modal_backdrop,
    muted, popover_menu, separator, text_field,
};

/// What was clicked with the right button.
#[derive(Clone, PartialEq)]
pub(crate) enum Menu {
    Page(String),
    Story(String),
    Proposal(String),
    /// A picture or model of the series.
    Art(String),
}

#[derive(Clone, Copy)]
enum Act {
    Open,
    /// Show the model of a page.
    Model,
    Rename,
    Delete,
    NewChapter,
    Number,
    Plans,
    Dismiss,
    Prelude,
}

/// One page to rename, or to delete when it gets no new path.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Change {
    pub key: String,
    pub to: Option<String>,
    /// Whether the owner has it ticked.
    pub on: bool,
}

/// Where a list of changes comes from.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Batch {
    Number,
    Plans,
    Chat,
}

fn title(key: &str) -> &str {
    page_parts(key).map_or_else(|| crate::art::title(key), |(_, _, title)| title)
}

/// The path of a page with another title.
fn retitled(key: &str, title: &str) -> std::io::Result<String> {
    if let Some((stem, end)) = key.rsplit_once('.')
        && crate::art::valid(key)
    {
        let folder = crate::art::folder(stem);
        return Ok(format!("{folder}/{}.{end}", series::name(title)?));
    }
    let (mode, story, _) =
        page_parts(key).ok_or_else(|| std::io::Error::other("This isn’t a page."))?;
    series::page(mode, story, title)
}

/// Reads the changes in a file of the story chat. Lines that name no page are an explanation.
fn parse(text: &str) -> Result<Vec<Change>, String> {
    let mut changes: Vec<Change> = Vec::new();
    for line in text.lines() {
        let line = line
            .trim_start_matches(['-', '*', ' '])
            .replace(['`', '*'], "");
        let Some((what, rest)) = line.split_once([' ', ':']) else {
            continue;
        };
        let rename = what.eq_ignore_ascii_case("rename");
        if !(rename || what.eq_ignore_ascii_case("delete")) || !rest.contains(".md") {
            continue;
        }
        let (key, to) = if rename {
            let (key, to) = rest
                .split_once("->")
                .or_else(|| rest.split_once('→'))
                .ok_or_else(|| format!("This line has no arrow before the new title: {line}"))?;
            (key, Some(to.trim()))
        } else {
            (rest, None)
        };
        let key = key.trim_matches([' ', ':']);
        let key = key.strip_prefix("Accepted/").unwrap_or(key);
        if !series::valid_key(key) {
            return Err(format!("This line names no page: {line}"));
        }
        let to = match to {
            Some(to) => {
                let to = to.strip_prefix("Accepted/").unwrap_or(to);
                let to = to.strip_suffix(".md").unwrap_or(to);
                let folder = key.rsplit_once('/').map_or("", |(folder, _)| folder);
                let to = to
                    .strip_prefix(folder)
                    .and_then(|to| to.strip_prefix('/'))
                    .unwrap_or(to);
                Some(retitled(key, to).map_err(|e| format!("{line}: {e}"))?)
            }
            None => None,
        };
        changes.push(Change {
            key: key.to_owned(),
            to,
            on: true,
        });
    }
    if changes.is_empty() {
        return Err("This file has no pages to rename or delete yet.".into());
    }
    Ok(changes)
}

impl Writer {
    /// Opens the menu of something in the sidebar at `at`.
    pub(crate) fn open_menu(&mut self, menu: Menu, at: Point) {
        self.menu = Some((menu, at));
    }

    /// The open menu, which any click or Escape closes.
    pub(crate) fn menu_layer(&mut self, cx: &mut Cx) -> Option<Element> {
        let (menu, Point { x, y }) = self.menu.clone()?;
        let prelude = match (&menu, &self.series) {
            (Menu::Page(key), Some(series)) if series.prelude.contains(key) => {
                Some(("Remove from prelude", Act::Prelude))
            }
            (Menu::Page(key), Some(series)) if series.pages.contains_key(key) => {
                Some(("Add to prelude", Act::Prelude))
            }
            _ => None,
        };
        let mut lines: Vec<Option<(&str, Act)>> = match &menu {
            Menu::Page(_) => vec![
                Some(("Open", Act::Open)),
                Some(("Rename…", Act::Rename)),
                None,
                Some(("Delete…", Act::Delete)),
            ],
            Menu::Story(_) => vec![
                Some(("New chapter", Act::NewChapter)),
                Some(("Number chapters…", Act::Number)),
                None,
                Some(("Delete chapter plans…", Act::Plans)),
            ],
            Menu::Proposal(_) => vec![
                Some(("Open", Act::Open)),
                None,
                Some(("Dismiss", Act::Dismiss)),
            ],
            Menu::Art(key) if crate::art::is_picture(key) => vec![
                Some(("Open", Act::Open)),
                Some(("Rename…", Act::Rename)),
                None,
                Some(("Delete…", Act::Delete)),
            ],
            Menu::Art(_) => vec![
                Some(("Open", Act::Open)),
                None,
                Some(("Delete…", Act::Delete)),
            ],
        };
        if prelude.is_some() {
            lines.insert(1, prelude);
        }
        if let (Menu::Page(key), Some(series)) = (&menu, &self.series)
            && crate::art::model_of(key).is_some_and(|model| series.art.contains(&model))
        {
            lines.insert(1, Some(("Show its model", Act::Model)));
        }
        let mut chosen = None;
        let items = lines
            .iter()
            .map(|line| {
                let Some((text, act)) = *line else {
                    return div().padding_xy(6., 3.).child(separator());
                };
                let id = format!("menu-{text}");
                let danger = matches!(act, Act::Delete | Act::Plans);
                let item = menu_item(&id, text, "", danger).id(ElementId::new(&id));
                if item.clicked() {
                    chosen = Some(act);
                }
                item
            })
            .collect();
        let panel = ElementId::new("page-menu");
        let area = cx.rect_of(panel);
        let outside = area.is_some_and(|r| !r.contains(cx.mouse_position()));
        let escape = cx.key_presses().iter().any(|k| k.key == Key::Escape);
        if chosen.is_some() || escape || cx.mouse_just_pressed() && outside {
            self.menu = None;
            cx.request_redraw();
        }
        if let Some(act) = chosen {
            self.act(cx, menu, act);
        }
        let anchor = ElementId::new("page-menu-at");
        let options = OverlayOptions {
            gap: 2.,
            viewport_margin: 8.,
            ..Default::default()
        };
        Some(
            div()
                .absolute(0., 0.)
                .full_size()
                .child(div().absolute(x, y).size(1., 1.).id(anchor))
                .child(popover_menu(210., items).id(panel).overlay(anchor, options)),
        )
    }

    fn act(&mut self, cx: &mut Cx, menu: Menu, act: Act) {
        if self.job.is_some() {
            self.say("Wait for the AI to finish, or stop it first.");
            return;
        }
        self.problem.clear();
        match (menu, act) {
            (Menu::Page(key), Act::Open) => self.select(key),
            (Menu::Page(key), Act::Model) => {
                if let Some(model) = crate::art::model_of(&key) {
                    self.show_art(&model);
                }
            }
            (Menu::Page(key), Act::Prelude) => self.toggle_prelude(cx, &key),
            (Menu::Page(key), Act::Rename) => {
                self.title.set_text(title(&key));
                self.changing = key;
                self.dialog = Some(Dialog::Rename);
                self.focus_dialog = true;
            }
            (Menu::Page(key), _) => {
                self.changing = key;
                self.dialog = Some(Dialog::DeletePage);
            }
            (Menu::Story(story), Act::Number) => self.ask_numbers(&story),
            (Menu::Story(story), Act::Plans) => self.ask_plans(&story),
            (Menu::Story(story), _) => self.ask_new(0, &story),
            (Menu::Art(key), Act::Open) => self.show_art(&key),
            (Menu::Art(key), Act::Rename) => self.ask_rename_art(key),
            (Menu::Art(key), _) => self.ask_delete_art(key),
            (Menu::Proposal(file), Act::Open) => self.show_proposal(&file),
            (Menu::Proposal(file), _) => {
                if let Some(master) = &mut self.master
                    && let Err(e) = master.dismiss(&file)
                {
                    self.fail(format!("Cannot dismiss the proposal: {e}"));
                }
            }
        }
        cx.request_redraw();
    }

    fn toggle_prelude(&mut self, cx: &Cx, key: &str) {
        let Some(series) = &mut self.series else {
            return;
        };
        let on = !series.prelude.iter().any(|kept| kept == key);
        match series.set_prelude(key, on) {
            Ok(()) => {
                self.back_up(cx);
                self.say(if on {
                    format!("The writer now gets “{}” before every brief.", title(key))
                } else {
                    format!("“{}” is no longer in the prelude.", title(key))
                });
            }
            Err(e) => self.fail(e),
        }
    }

    /// Says which pages the writer gets before the brief, if there are any.
    pub(crate) fn prelude_note(&self) -> Option<String> {
        let prelude = &self.series.as_ref()?.prelude;
        let titles = prelude.iter().map(|key| title(key)).collect::<Vec<_>>();
        (!titles.is_empty()).then(|| format!("The writer first gets: {}.", titles.join(", ")))
    }

    /// Offers to number the chapters and plans of a story that name their chapter in another way.
    fn ask_numbers(&mut self, story: &str) {
        let Some(series) = &self.series else { return };
        let changes = series
            .keys()
            .into_iter()
            .filter_map(|key| {
                let (mode, of, title) = page_parts(key)?;
                if !matches!(mode, 0 | 3) || of != story || numbers::is_numbered(title) {
                    return None;
                }
                let title = numbers::numbered(title, numbers::number(title)?);
                Some(Change {
                    key: key.clone(),
                    to: Some(series::page(mode, story, &title).ok()?),
                    on: true,
                })
            })
            .collect::<Vec<_>>();
        if changes.is_empty() {
            self.say("Nothing to number. Every chapter that names its number, such as Chapter One, already starts with it.");
            return;
        }
        self.ask_changes(Batch::Number, changes);
    }

    /// Whether the chapter that a plan is for is saved.
    fn is_written(&self, plan: &str) -> bool {
        let Some((_, story, title)) = page_parts(plan) else {
            return false;
        };
        let number = numbers::number(title);
        self.series.as_ref().is_some_and(|series| {
            series
                .pages
                .keys()
                .filter_map(|key| page_parts(key))
                .any(|(mode, of, chapter)| {
                    mode == 0
                        && of == story
                        && (chapter == title
                            || number.is_some() && numbers::number(chapter) == number)
                })
        })
    }

    fn ask_plans(&mut self, story: &str) {
        let Some(series) = &self.series else { return };
        let changes = series
            .keys()
            .into_iter()
            .filter(|key| page_parts(key).is_some_and(|(mode, of, _)| mode == 3 && of == story))
            .map(|key| Change {
                key: key.clone(),
                to: None,
                on: false,
            })
            .collect::<Vec<_>>();
        if changes.is_empty() {
            self.say(format!("“{story}” has no plans."));
            return;
        }
        self.ask_changes(Batch::Plans, changes);
    }

    /// Asks about the changes in a file of the story chat.
    pub(crate) fn ask_proposed(&mut self, file: &str) {
        let read = match &self.master {
            Some(master) => master.read(file).map_err(|e| e.to_string()),
            None => return,
        };
        match read.and_then(|text| parse(&text)) {
            Ok(changes) => {
                let gone = changes
                    .iter()
                    .find(|c| !self.series.as_ref().is_some_and(|s| s.has(&c.key)));
                if let Some(change) = gone {
                    self.fail(format!("The series has no page {}.", change.key));
                    return;
                }
                file.clone_into(&mut self.changing);
                self.ask_changes(Batch::Chat, changes);
            }
            Err(e) => self.fail(e),
        }
    }

    fn ask_changes(&mut self, batch: Batch, changes: Vec<Change>) {
        self.problem.clear();
        self.changes = changes;
        self.dialog = Some(Dialog::Changes(batch));
    }

    /// Renames and deletes pages everywhere: the series, the editor and the story chat.
    pub(crate) fn apply(&mut self, cx: &Cx, changes: &[Change]) -> Result<(), String> {
        if self.job.is_some() {
            return Err("Wait for the AI to finish, or stop it first.".into());
        }
        if !self.remember() {
            return Err(self.status.clone());
        }
        let mut deletes = Vec::new();
        let mut renames = Vec::new();
        for change in changes {
            match &change.to {
                Some(to) if *to != change.key => renames.push((change.key.clone(), to.clone())),
                Some(_) => {}
                None => deletes.push(change.key.clone()),
            }
        }
        let Some(series) = &mut self.series else {
            return Err("No series is open.".into());
        };
        if let Some(file) = self.master.as_ref().and_then(|m| m.in_the_way(&renames)) {
            return Err(format!(
                "The story chat already has a proposal named “{}”. Save or dismiss it first.",
                title(&file)
            ));
        }
        series
            .change(&deletes, &renames)
            .map_err(|e| e.to_string())?;
        let chat = match &mut self.master {
            Some(master) => master
                .changed(&deletes, &renames, &series.pages)
                .and_then(|()| master.tell_groups(&series.grouping)),
            None => Ok(()),
        };
        self.rename_tabs(&renames);
        self.share_art();
        if let Some((_, to)) = renames.iter().find(|(old, _)| *old == self.art_key) {
            self.show_art(&to.clone());
        }
        if deletes.contains(&self.key) {
            self.load(String::new());
            if self.place == Place::Page {
                self.place = Place::Home;
            }
        } else {
            for area in [&mut self.draft, &mut self.direction] {
                if let Some(text) = links::follow(&area.text, &self.key, &renames) {
                    area.set_text(&text);
                }
            }
            if let Some((_, to)) = renames.iter().find(|(old, _)| *old == self.key) {
                self.key.clone_from(to);
            }
        }
        self.book.changed();
        self.back_up(cx);
        let said = match (&*deletes, &*renames) {
            ([key], []) => format!("Deleted “{}”.", title(key)),
            ([], [(_, new)]) => format!("Renamed to “{}”.", title(new)),
            (_, []) => format!("Deleted {} pages.", deletes.len()),
            ([], _) => format!("Renamed {} pages.", renames.len()),
            _ => format!(
                "Renamed {} and deleted {} pages.",
                renames.len(),
                deletes.len()
            ),
        };
        match chat {
            Ok(()) if deletes.is_empty() && renames.is_empty() => {}
            Ok(()) => self.say(said),
            Err(e) => self.fail(format!("{said} But the story chat is not up to date: {e}")),
        }
        Ok(())
    }

    pub(crate) fn rename_dialog(&mut self, cx: &mut Cx) -> Element {
        let name = text_field(&mut self.title);
        let enter = name.submitted();
        if std::mem::take(&mut self.focus_dialog) {
            cx.focus(self.title.id());
        }
        let picture = crate::art::valid(&self.changing);
        let hint = if matches!(page_parts(&self.changing), Some((0, _, _))) {
            "Chapters are read by the number they start with, such as 01 - Chapter One."
        } else {
            ""
        };
        let body = column()
            .full_width()
            .gap(14.)
            .child(field("New name", hint, name));
        let cancel = button("Cancel").id("rename-no");
        let rename = primary("Rename").id("rename-yes");
        let mut open = !cancel.clicked();
        if rename.clicked() || enter {
            let done = retitled(&self.changing, self.title.text.trim())
                .map_err(|e| e.to_string())
                .and_then(|to| {
                    let change = Change {
                        key: self.changing.clone(),
                        to: Some(to),
                        on: true,
                    };
                    self.apply(cx, &[change])
                });
            match done {
                Ok(()) => open = false,
                Err(e) => self.problem = e,
            }
            cx.request_redraw();
        }
        let card = dialog_card(
            &format!("Rename “{}”", title(&self.changing)),
            if picture {
                "Its history stays with it, and the pages that show it follow."
            } else {
                "The text, its history and unsaved changes stay with the page. Links to it from other pages follow."
            },
            self.with_problem(body),
            row().gap(8.).child(cancel).child(rename),
        );
        let dialog = modal_backdrop(card, &mut open);
        self.close_if(cx, !open);
        dialog
    }

    pub(crate) fn delete_page_dialog(&mut self, cx: &mut Cx) -> Element {
        let series = self.series.as_ref();
        let unsaved = series.is_some_and(|s| s.drafts.contains_key(&self.changing))
            || self.key == self.changing && self.dirty();
        let saved = series.is_some_and(|s| s.pages.contains_key(&self.changing));
        let picture = crate::art::valid(&self.changing);
        let model = series
            .zip(crate::art::model_of(&self.changing))
            .is_some_and(|(series, model)| series.art.contains(&model));
        let art = picture.then(|| self.delete_art_text(&self.changing));
        let text = match (saved, unsaved) {
            (true, false) => {
                "It leaves your series. The saved text stays in the series history, from which it can be restored."
            }
            (true, true) => {
                "It leaves your series. The saved text stays in the series history, but its unsaved changes and notes are lost."
            }
            (false, _) => "This page was never saved, so its text and notes are lost.",
        };
        let mut open = true;
        let dialog = alert_dialog(
            "delete-page-dialog",
            &format!("Delete “{}”?", title(&self.changing)),
            &format!(
                "{}{}",
                art.as_deref().unwrap_or(text),
                if model {
                    " Its 3D model goes with it."
                } else {
                    ""
                }
            ),
            if picture { "Delete" } else { "Delete page" },
            true,
            &mut open,
        );
        if dialog.changed() {
            let change = Change {
                key: self.changing.clone(),
                to: None,
                on: true,
            };
            if let Err(e) = self.apply(cx, &[change]) {
                self.fail(format!("Cannot delete it: {e}"));
            }
        }
        self.close_if(cx, !open);
        dialog
    }

    fn close_if(&mut self, cx: &mut Cx, close: bool) {
        if close {
            self.dialog = None;
            cx.request_redraw();
        }
    }

    pub(crate) fn changes_dialog(&mut self, cx: &mut Cx, batch: Batch) -> Element {
        let mut changes = std::mem::take(&mut self.changes);
        let mut body = column().full_width().gap(12.);
        if batch == Batch::Plans {
            let written = button("Select plans of saved chapters").id("changes-written");
            if written.clicked() {
                for change in &mut changes {
                    change.on = self.is_written(&change.key);
                }
                cx.request_redraw();
            }
            body = body.child(row().child(written));
        }
        let mut list = scroll_y("changes").full_width().max_height(300.).gap(10.);
        for change in &mut changes {
            let (mode, story, title) = page_parts(&change.key).unwrap_or_default();
            let unsaved = self
                .series
                .as_ref()
                .is_some_and(|s| s.drafts.contains_key(&change.key))
                || self.key == change.key && self.dirty();
            let mut about = match &change.to {
                Some(to) => format!("Becomes {}", self::title(to)),
                None if batch == Batch::Plans && self.is_written(&change.key) => {
                    "Its chapter is saved".into()
                }
                None if batch == Batch::Plans => "Its chapter isn’t saved".into(),
                None => "Delete".into(),
            };
            if batch != Batch::Plans {
                about = format!("{about} · {}", series::place(mode, story));
            }
            if change.to.is_none() && unsaved {
                about += " · unsaved changes are lost";
            }
            list = list.child(
                column()
                    .full_width()
                    .shrink(0.)
                    .gap(2.)
                    .child(checkbox(title, &mut change.on).full_width().clip())
                    .child(muted(&about).text_size(12.).margin_edges(Edges {
                        left: 28.,
                        ..Default::default()
                    })),
            );
        }
        body = body.child(list);
        let chosen = changes.iter().filter(|c| c.on).cloned().collect::<Vec<_>>();
        let deletes = chosen.iter().any(|c| c.to.is_none());
        let (heading, about, yes) = match batch {
            Batch::Number => (
                "Number chapters",
                "Puts the number that each name spells out in front, so chapters and their plans are in reading order. Only the names change.",
                "Rename",
            ),
            Batch::Plans => (
                "Delete chapter plans",
                "Choose the plans you no longer need. Their saved text stays in the series history.",
                "Delete",
            ),
            Batch::Chat => (
                "Changes from the story chat",
                "The AI proposes these. Untick what should stay as it is. The saved text of deleted pages stays in the series history.",
                "Accept",
            ),
        };
        let cancel = button("Cancel").id("changes-no");
        let accept = btn(
            &format!("{yes} {}", chosen.len()),
            if deletes {
                Variant::Danger
            } else {
                Variant::Primary
            },
            Size::Sm,
        )
        .id("changes-yes")
        .disabled(chosen.is_empty());
        let mut open = !cancel.clicked();
        if accept.clicked() && !chosen.is_empty() {
            match self.apply(cx, &chosen) {
                Ok(()) => {
                    open = false;
                    if batch == Batch::Chat
                        && let Some(master) = &mut self.master
                        && let Err(e) = master.dismiss(&self.changing)
                    {
                        self.fail(format!("The changes are made, but still on the list: {e}"));
                    }
                }
                Err(e) => self.problem = e,
            }
            cx.request_redraw();
        }
        self.changes = changes;
        let card = dialog_card(
            heading,
            about,
            self.with_problem(body),
            row().gap(8.).child(cancel).child(accept),
        );
        let dialog = modal_backdrop(card, &mut open);
        self.close_if(cx, !open);
        dialog
    }

    /// The page that a proposal of the story chat is for. A chapter that the series doesn't have gets a
    /// number in front of its name, and its files in the chat's folder do too.
    pub(crate) fn numbered_proposal(&mut self, key: String) -> Result<String, String> {
        let (Some(series), Some(master)) = (&self.series, &mut self.master) else {
            return Ok(key);
        };
        let Some((0, story, title)) = page_parts(&key) else {
            return Ok(key);
        };
        if series.has(&key) || numbers::is_numbered(title) {
            return Ok(key);
        }
        let next = numbers::next_chapter(series.keys().into_iter(), story);
        let to =
            series::page(0, story, &numbers::numbered(title, next)).map_err(|e| e.to_string())?;
        let renames = [(key, to.clone())];
        if master.in_the_way(&renames).is_some() {
            return Err(format!(
                "The story chat also has a proposal named “{}”. Use or dismiss that one first.",
                self::title(&to)
            ));
        }
        master
            .changed(&[], &renames, &series.pages)
            .map_err(|e| e.to_string())?;
        self.rename_tabs(&renames);
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_of_the_chat_are_read_line_by_line() {
        let change = |key: &str, to: Option<&str>| Change {
            key: key.into(),
            to: to.map(Into::into),
            on: true,
        };
        let text = "# Tidy up\nRename the chapters so they sort.\n\n\
            - rename `Stories/One/Chapters/Chapter One.md` -> `01 - Chapter One`\n\
            * **Rename**: Accepted/World/ABC.md → World/Planet ABC.md\n\
            delete Stories/One/Plans/Chapter One.md\n";
        assert_eq!(
            parse(text),
            Ok(vec![
                change(
                    "Stories/One/Chapters/Chapter One.md",
                    Some("Stories/One/Chapters/01 - Chapter One.md")
                ),
                change("World/ABC.md", Some("World/Planet ABC.md")),
                change("Stories/One/Plans/Chapter One.md", None),
            ])
        );
        for wrong in [
            "",
            "Delete nothing.",
            "- delete ../secret.md",
            "- delete Notes/A.md",
            "- rename World/ABC.md",
            "- rename World/ABC.md -> ",
            "- rename World/ABC.md -> Characters/ABC.md",
            "- rename World/ABC.md -> ../ABC",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
