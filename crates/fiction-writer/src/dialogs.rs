//! The questions the app asks: what to make, where to back up and whether to discard.

use crate::{
    Dialog, Writer, button, numbers, primary,
    series::{self, Library, MODES, page_parts},
};
use g1::ui::{Cx, Element, column, label, row};
use g1::uic::{
    alert_dialog, current_theme, dialog_card, field, modal_backdrop, muted, segmented, text_field,
};

const KINDS: [&str; 4] = [
    "Prose of one story.",
    "A place, rule or piece of history that every story shares.",
    "Someone who can appear in every story.",
    "An outline. Name a story, or leave that empty to plan the whole series.",
];

/// The story of the first chapter there is, for a series that has only one.
fn only_story(pages: &Library) -> &str {
    let mut stories = pages
        .keys()
        .filter_map(|key| page_parts(key))
        .map(|(_, story, _)| story)
        .filter(|story| !story.is_empty());
    let Some(first) = stories.next() else {
        return "";
    };
    if stories.all(|story| story == first) {
        first
    } else {
        ""
    }
}

impl Writer {
    /// Asks for the name of a new page. An empty `story` is filled in when there is only one.
    pub(crate) fn ask_new(&mut self, mode: usize, story: &str) {
        let story = match (&self.series, story) {
            (Some(series), "") if mode == 0 => only_story(&series.pages).to_owned(),
            _ => story.to_owned(),
        };
        self.mode = mode;
        self.story.set_text(story);
        self.title.set_text("");
        self.number();
        self.problem.clear();
        self.dialog = Some(Dialog::New);
        self.focus_dialog = true;
    }

    /// Suggests the next chapter as the title, unless the owner typed one.
    fn number(&mut self) {
        if !self.title.text.is_empty() && self.title.text != self.suggested {
            return;
        }
        self.suggested = if self.mode == 0 {
            numbers::suggestion(self.next_chapter())
        } else {
            String::new()
        };
        self.title.set_text(&self.suggested);
    }

    fn next_chapter(&self) -> u32 {
        self.series.as_ref().map_or(1, |series| {
            numbers::next_chapter(series.keys().into_iter(), self.story.text.trim())
        })
    }

    pub(crate) fn overlay(&mut self, cx: &mut Cx) -> Option<Element> {
        match self.dialog? {
            Dialog::New => Some(self.new_page(cx)),
            Dialog::Backup => Some(self.backup_dialog(cx)),
            Dialog::Import => Some(self.import_dialog(cx)),
            Dialog::Picture => Some(self.picture_dialog(cx)),
            Dialog::Rename => Some(self.rename_dialog(cx)),
            Dialog::DeletePage => Some(self.delete_page_dialog(cx)),
            Dialog::Changes(batch) => Some(self.changes_dialog(cx, batch)),
            Dialog::Delete => {
                let mut open = true;
                let dialog = alert_dialog(
                    "delete-dialog",
                    &format!("Delete “{}”?", self.deleting),
                    "All its stories, pages and chat proposals move to the trash, where you can restore them. A backup in an online repository stays there.",
                    "Move to trash",
                    true,
                    &mut open,
                );
                if dialog.changed() {
                    match series::delete(&self.home, &self.store, &self.deleting, series::trash) {
                        Ok(()) => self.say(format!("“{}” is in the trash.", self.deleting)),
                        Err(e) => self.fail(format!("Cannot delete the series: {e}")),
                    }
                }
                if !open {
                    self.dialog = None;
                    cx.request_redraw();
                }
                Some(dialog)
            }
            Dialog::Discard => {
                let mut open = true;
                let dialog = alert_dialog(
                    "discard-dialog",
                    "Discard your changes?",
                    "The page goes back to the version you last saved. Your notes to the AI for this page are removed too.",
                    "Discard changes",
                    true,
                    &mut open,
                );
                if dialog.changed() {
                    self.discard();
                }
                if !open {
                    self.dialog = None;
                    cx.request_redraw();
                }
                Some(dialog)
            }
        }
    }

    pub(crate) fn with_problem(&self, body: Element) -> Element {
        if self.problem.is_empty() {
            return body;
        }
        let danger = current_theme().palette.danger;
        body.child(label(&self.problem).text_size(12.5).text_color(danger))
    }

    fn new_page(&mut self, cx: &mut Cx) -> Element {
        let kinds = segmented("new-kind", &MODES, self.mode);
        if let Some(mode) = kinds.selected() {
            self.mode = mode;
            self.number();
            cx.request_redraw();
        }
        let mut body = column()
            .gap(14.)
            .full_width()
            .child(row().child(kinds))
            .child(muted(KINDS[self.mode]).text_size(12.5));
        let mut enter = false;
        if matches!(self.mode, 0 | 3) {
            let story = text_field(&mut self.story);
            enter |= story.submitted();
            if story.changed() {
                self.number();
            }
            body = body.child(field(
                "Story",
                if self.mode == 0 {
                    "The name of an existing story, or a new name to start one."
                } else {
                    "Optional."
                },
                story,
            ));
        }
        let title = text_field(&mut self.title);
        enter |= title.submitted();
        body = body.child(field(
            if self.mode == 2 { "Name" } else { "Title" },
            if self.mode == 0 {
                "Chapters are read by number. A title without one gets the next number in front."
            } else {
                ""
            },
            title,
        ));
        if std::mem::take(&mut self.focus_dialog) {
            cx.focus(if self.mode == 0 && self.story.text.is_empty() {
                self.story.id()
            } else {
                self.title.id()
            });
        }
        let cancel = button("Cancel").id("new-no");
        let create = primary("Create page").id("new-yes");
        let mut open = !cancel.clicked();
        if create.clicked() || enter {
            let story = self.story.text.trim();
            let title = self.title.text.trim();
            if self.mode == 0 && story.is_empty() {
                self.problem = "Name the story this chapter belongs to.".into();
            } else if title.is_empty() {
                self.problem = "Give the page a title.".into();
            } else {
                let title = if self.mode == 0 {
                    numbers::numbered(title, self.next_chapter())
                } else {
                    title.to_owned()
                };
                match series::page(self.mode, story, &title) {
                    Ok(key) => {
                        open = false;
                        self.select(key);
                        cx.focus(self.direction.id());
                    }
                    Err(e) => self.problem = e.to_string(),
                }
            }
            cx.request_redraw();
        }
        let card = dialog_card(
            "New page",
            "Nothing is added to the series until you save it.",
            self.with_problem(body),
            row().gap(8.).child(cancel).child(create),
        );
        let dialog = modal_backdrop(card, &mut open);
        if !open {
            self.dialog = None;
            cx.request_redraw();
        }
        dialog
    }

    pub(crate) fn ask_import(&mut self) {
        if self.importing.is_none() {
            self.remote.set_text("");
            self.title.set_text("");
            self.suggested.clear();
        }
        self.problem.clear();
        self.dialog = Some(Dialog::Import);
        self.focus_dialog = true;
    }

    fn import_dialog(&mut self, cx: &mut Cx) -> Element {
        let busy = self.importing.is_some();
        let address = text_field(&mut self.remote);
        if address.changed() && (self.title.text.is_empty() || self.title.text == self.suggested) {
            self.suggested = series::name_in(&self.remote.text).to_owned();
            self.title.set_text(&self.suggested);
        }
        let title = text_field(&mut self.title);
        let enter = address.submitted() || title.submitted();
        if std::mem::take(&mut self.focus_dialog) {
            cx.focus(self.remote.id());
        }
        let body = column()
            .gap(14.)
            .full_width()
            .child(field(
                "Repository address",
                "The one in the backup settings on the other device. Sign in with Git or an SSH key, never in the address.",
                address,
            ))
            .child(field("Name", "What the series is called on this device.", title));
        let close = button(if busy { "Close" } else { "Cancel" }).id("import-no");
        let import = primary(if busy { "Importing…" } else { "Import" })
            .id("import-yes")
            .disabled(busy);
        let mut open = !close.clicked();
        if !busy && (import.clicked() || enter) {
            let name = self.title.text.trim().to_owned();
            let url = self.remote.text.trim().to_owned();
            match series::importable(&self.home, &name, &url) {
                Ok(()) => {
                    self.problem.clear();
                    self.import(cx, name, url);
                }
                Err(e) => self.problem = e.to_string(),
            }
            cx.request_redraw();
        }
        let card = dialog_card(
            "Import a series",
            "Downloads its pages and history. Both devices then share what they save.",
            self.with_problem(body),
            row().gap(8.).child(close).child(import),
        );
        let dialog = modal_backdrop(card, &mut open);
        if !open {
            self.dialog = None;
            cx.request_redraw();
        }
        dialog
    }

    fn backup_dialog(&mut self, cx: &mut Cx) -> Element {
        let mut body = column().gap(14.).full_width();
        if let Some(origin) = &self.origin {
            // An address can hold a name and password in front of the host.
            let shown = origin.rsplit_once('@').map_or(&**origin, |(_, host)| host);
            body = body.child(label(format!("Backing up to {shown}")).text_size(13.));
        }
        if let Some(error) = &self.backup_error {
            let danger = current_theme().palette.danger;
            body = body
                .child(label(format!("The last backup failed: {error}")).text_color(danger))
                .child(muted("Your pages are still saved on this computer."));
        }
        let address = text_field(&mut self.remote);
        let enter = address.submitted();
        body = body.child(field(
            if self.origin.is_some() {
                "Use another repository"
            } else {
                "Repository address"
            },
            "Make an empty private repository, such as on GitHub, and paste its SSH or HTTPS address. Sign in with Git or an SSH key, never in the address.",
            address,
        ));
        let close = button("Close").id("backup-no");
        let connect = if self.origin.is_some() {
            button("Change")
        } else {
            primary("Turn on")
        }
        .id("backup-yes");
        let mut open = !close.clicked();
        let mut footer = row().gap(8.).child(close);
        if (connect.clicked() || enter)
            && let Some(series) = &self.series
        {
            match series::connect(&series.root, self.remote.text.trim()) {
                Ok(()) => {
                    self.origin = series::origin(&series.root);
                    self.remote.set_text("");
                    self.problem.clear();
                    self.backup_error = None;
                    if series.pages.is_empty() {
                        self.say("Backup is on. It starts with the first page you save.");
                        open = false;
                    }
                    self.back_up(cx);
                }
                Err(e) => self.problem = e.to_string(),
            }
            cx.request_redraw();
        }
        footer = footer.child(connect);
        if self.origin.is_some() {
            let now = primary(if self.backup.is_some() {
                "Backing up…"
            } else {
                "Back up now"
            })
            .id("backup-now")
            .disabled(self.backup.is_some());
            if now.clicked() {
                self.back_up(cx);
                cx.request_redraw();
            }
            footer = footer.child(now);
        }
        let card = dialog_card(
            "Backup",
            "Every page you save is already kept on this computer with its history. A backup also sends it to a Git repository of yours, and brings in what your other devices saved there. To write on another device, choose Import a series there and use the same address.",
            self.with_problem(body),
            footer,
        );
        let dialog = modal_backdrop(card, &mut open);
        if !open {
            self.dialog = None;
            cx.request_redraw();
        }
        dialog
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_only_story_is_filled_in() {
        let pages: Library = [
            "Stories/One/Chapters/01 Rain.md",
            "Stories/One/Chapters/09.md",
            "Stories/One/Plans/40.md",
            "World/12.md",
        ]
        .map(|key| (key.to_owned(), String::new()))
        .into();
        assert_eq!(only_story(&pages), "One");
    }
}
