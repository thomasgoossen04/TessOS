//! What the story chat wants to write, add or delete in the series, and the owner's answer to it.

use crate::{
    Compared, DocumentLook, Place, Shown, Writer, button, changes::Change, changes_css,
    document_panel, numbers::order, primary, series, series::page_parts,
};
use g1::ui::{Cx, Element, column, label, row};
use g1::uic::{Size, Variant, btn, muted};

fn title(key: &str) -> &str {
    page_parts(key).map_or(key, |(_, _, title)| title)
}

impl Writer {
    /// Looks at what the chat wants, once its files changed. Something new opens beside the chat.
    pub(crate) fn poll_wants(&mut self) {
        let (Some(master), Some(series)) = (&mut self.master, &self.series) else {
            return;
        };
        if !std::mem::take(&mut master.stale) {
            return;
        }
        let wants = match master.wants(&series.pages) {
            Ok(wants) => wants,
            Err(e) => {
                self.fail(format!("Cannot read what the chat changed: {e}"));
                return;
            }
        };
        let before = std::mem::replace(&mut self.wants, wants);
        let new = self
            .wants
            .iter()
            .find(|(key, text)| before.get(*key) != Some(*text))
            .map(|(key, _)| key.clone());
        match &self.asked {
            Some(key) if self.wants.contains_key(key) => {}
            Some(_) => self.asked = self.wants.keys().next().cloned(),
            None => self.asked = new,
        }
    }

    /// The page the chat asks about, with the answers to give.
    pub(crate) fn permission(&mut self, cx: &mut Cx) -> Option<Element> {
        let key = self.asked.clone()?;
        let wanted = self.wants.get(&key)?.clone();
        let series = self.series.as_ref()?;
        let saved = series.pages.get(&key).map_or("", String::as_str);
        let unsaved = series.drafts.contains_key(&key) || self.key == key && self.dirty();
        let (mode, story, name) = page_parts(&key)?;
        let what = match &wanted {
            None => "delete",
            Some(_) if saved.is_empty() => "add",
            Some(_) => "change",
        };
        let css = changes_css(cx);
        let look = if what == "change" {
            DocumentLook::Changes
        } else {
            DocumentLook::Page
        };
        let text = wanted.as_deref().unwrap_or_default();
        let root = series.root.clone();
        let document = |text: &str| crate::gallery::document(&root, &key, text);
        Compared::update(&mut self.reviewed, saved, text, css, look, &document);
        let compared = self.reviewed.as_mut()?;
        let words = match what {
            "change" => format!(
                "{} words added, {} removed",
                compared.added, compared.removed
            ),
            "add" => format!("{} words", compared.added),
            _ => format!("{} words", compared.removed),
        };
        let about = format!("{} · {words}", series::place(mode, story));
        let later = btn("Later", Variant::Ghost, Size::Sm).id("want-later");
        let mut panel = column()
            .gap(8.)
            .child(
                row()
                    .gap(8.)
                    .align_center()
                    .child(
                        label(format!("The AI wants to {what} “{name}”"))
                            .medium()
                            .truncate()
                            .grow(1.),
                    )
                    .child(later.clone()),
            )
            .child(muted(&about).text_size(12.5).truncate())
            .child(
                document_panel("asked", 0.)
                    .grow(1.)
                    .child(compared.view.view(cx, "asked-page")),
            );
        if unsaved {
            panel = panel.child(
                muted(if wanted.is_none() {
                    "This page has unsaved changes of yours. They are lost when you allow this."
                } else {
                    "This page has unsaved changes of yours. They stay when you allow this."
                })
                .text_size(12.5),
            );
        }
        let busy = self.job.is_some();
        let allow = btn(
            "Allow",
            if wanted.is_none() {
                Variant::Danger
            } else {
                Variant::Primary
            },
            Size::Sm,
        )
        .id("want-yes")
        .disabled(busy);
        let refuse = button("Don’t allow").id("want-no").disabled(busy);
        let edit = button("Edit first").id("want-edit").disabled(busy);
        panel = panel.child(
            row()
                .gap(8.)
                .child(allow.clone())
                .child(refuse.clone())
                .children(wanted.is_some().then(|| edit.clone())),
        );
        let next = button("Next").id("want-next");
        // Pages are only deleted one by one.
        let writes = self
            .wants
            .iter()
            .filter(|(_, text)| text.is_some())
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        let all = primary(&format!("Allow all {}", writes.len()))
            .id("want-all")
            .disabled(busy);
        let at = self.wants.keys().position(|k| *k == key).unwrap_or(0);
        if self.wants.len() > 1 {
            let count = format!("{} of {}", at + 1, self.wants.len());
            panel = panel.child(
                row()
                    .gap(8.)
                    .align_center()
                    .child(muted(&count).text_size(12.5))
                    .child(next.clone())
                    .children((writes.len() > 1).then(|| all.clone())),
            );
        }

        if later.clicked() {
            self.asked = None;
        } else if next.clicked() {
            self.asked = self.wants.keys().nth((at + 1) % self.wants.len()).cloned();
        } else if !busy {
            let done = if allow.clicked() {
                self.allow(cx, vec![key])
            } else if all.clicked() {
                self.allow(cx, writes)
            } else if refuse.clicked() {
                self.refuse(&key)
            } else if edit.clicked() && wanted.is_some() {
                self.edit_wanted(key)
            } else {
                return Some(panel);
            };
            if let Err(e) = done {
                self.fail(e);
            }
            self.poll_wants();
        } else {
            return Some(panel);
        }
        cx.request_redraw();
        Some(panel)
    }

    /// Whether the files still hold what the owner saw.
    fn seen(&mut self, keys: &[String]) -> Result<(), String> {
        let Some(master) = &mut self.master else {
            return Err("The story chat isn’t available.".into());
        };
        for key in keys {
            if self.wants.get(key) != Some(&master.wanted(key)) {
                master.stale = true;
                return Err(format!(
                    "The AI just changed “{}” again. Look at the new version first.",
                    title(key)
                ));
            }
        }
        Ok(())
    }

    /// Puts what the chat wants in the series.
    fn allow(&mut self, cx: &Cx, mut keys: Vec<String>) -> Result<(), String> {
        self.seen(&keys)?;
        if let [key] = &*keys
            && self.wants.get(key) == Some(&None)
        {
            let key = key.clone();
            let change = Change {
                key: key.clone(),
                to: None,
                on: true,
            };
            self.apply(cx, &[change])?;
            return self.tell_chat(&format!("allowed: delete {key}"));
        }
        if !self.remember() {
            return Err(self.status.clone());
        }
        keys.sort_by_cached_key(|key| order(key));
        let mut apart = Vec::new();
        let mut open = false;
        let mut done = 0;
        let mut failed = None;
        for old in &keys {
            match self.allow_one(old) {
                Ok((key, conflict)) => {
                    done += 1;
                    open |= key == self.key;
                    if conflict {
                        apart.push(title(&key).to_owned());
                    }
                }
                Err(e) => {
                    failed = Some(format!("Cannot save “{}”: {e}", title(old)));
                    break;
                }
            }
        }
        if open {
            self.load(self.key.clone());
        }
        if done > 0 {
            self.book.changed();
            self.back_up(cx);
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if !apart.is_empty() {
            return Err(format!(
                "Saved. You and the AI changed the same part of {}. Your version is kept as unsaved text, and Changes on the page shows the difference.",
                apart.join(", ")
            ));
        }
        match &*keys {
            [key] => self.say(format!("Saved “{}” to your series.", title(key))),
            _ => self.say(format!("Saved {done} pages to your series.")),
        }
        Ok(())
    }

    /// Saves one page of the chat. Returns its path, and whether unsaved text of the owner conflicts.
    fn allow_one(&mut self, old: &str) -> Result<(String, bool), String> {
        let key = self.numbered_proposal(old.to_owned())?;
        let (Some(series), Some(master)) = (&mut self.series, &mut self.master) else {
            return Err("No series is open.".into());
        };
        // A page before this one may have got a number, which links to it follow.
        let text = master.wanted(&key).ok_or("The page is gone.")?;
        let conflict = series.accept(&key, &text).map_err(|e| e.to_string())?;
        master
            .bring(&series.pages)
            .and_then(|()| master.saved(&key, &text))
            .map_err(|e| format!("The page is saved, but the chat is not up to date: {e}"))?;
        self.tell_chat(&if key == old {
            format!("allowed: {key}")
        } else {
            format!("allowed: {old}, which is now {key}")
        })?;
        Ok((key, conflict))
    }

    fn refuse(&mut self, key: &str) -> Result<(), String> {
        self.seen(&[key.to_owned()])?;
        self.put_back(key)?;
        self.tell_chat(&format!("not allowed: {key}"))?;
        self.say(format!(
            "“{}” stays as it was. Tell the chat what you want instead.",
            title(key)
        ));
        Ok(())
    }

    fn put_back(&mut self, key: &str) -> Result<(), String> {
        let (Some(series), Some(master)) = (&self.series, &mut self.master) else {
            return Err("No series is open.".into());
        };
        master
            .put_back(key, series.pages.get(key).map(String::as_str))
            .map_err(|e| e.to_string())
    }

    /// Opens the chat's version as unsaved text.
    fn edit_wanted(&mut self, key: String) -> Result<(), String> {
        self.seen(std::slice::from_ref(&key))?;
        if !self.remember() {
            return Err(self.status.clone());
        }
        let key = self.numbered_proposal(key)?;
        let text = self.master.as_ref().and_then(|m| m.wanted(&key));
        let text = text.ok_or("The page is gone.")?;
        self.put_back(&key)?;
        self.load(key);
        self.reading = None;
        self.place = Place::Page;
        self.shown = Shown::Edit;
        self.previous = Some(self.draft.text.clone());
        self.draft.set_text(&text);
        self.tell_chat(&format!("opened in the editor by the human: {}", self.key))?;
        self.say("This is the AI’s version. Change what you like, then save it to your series.");
        Ok(())
    }

    fn tell_chat(&mut self, line: &str) -> Result<(), String> {
        self.master
            .as_ref()
            .map_or(Ok(()), |master| master.answer(line))
            .map_err(|e| format!("The chat can’t be told your answer: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Series,
        master::Master,
        tests::{click, frames},
    };
    use g1::ui::{Theme, Ui};
    use std::{fs, io, path::PathBuf};

    const ABC: &str = "World/ABC.md";
    const MARA: &str = "Characters/Mara.md";
    const PLAN: &str = "Plans/Acts.md";

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn app(id: &str) -> io::Result<(Temp, Writer, PathBuf)> {
        let dir = Temp(std::env::temp_dir().join(format!("asks-{id}-{}", std::process::id())));
        fs::create_dir(&dir.0)?;
        let mut series = Series::open(&dir.0.join("Fiction"), "Night")?;
        series.save(ABC, "Dark.\n\nCold.\n\nEmpty.")?;
        series.save(MARA, "A boxer.")?;
        series.save(PLAN, "Three acts.")?;
        let master = Master::open(&dir.0.join("store"), "Night", &series.pages)?;
        let app = Writer {
            series: Some(series),
            master: Some(master),
            place: Place::Chat,
            ..Default::default()
        };
        let desk = dir.0.join("store/Night/Desk");
        Ok((dir, app, desk))
    }

    fn look(app: &mut Writer) {
        app.master.as_mut().expect("chat").stale = true;
        app.poll_wants();
    }

    fn saved<'a>(app: &'a Writer, key: &str) -> Option<&'a str> {
        let pages = &app.series.as_ref().expect("series").pages;
        pages.get(key).map(String::as_str)
    }

    #[test]
    fn the_chat_changes_pages_only_when_allowed() -> io::Result<()> {
        let (_dir, mut app, desk) = app("clicks")?;
        let mut ui = Ui::new(Theme::dark());
        frames(&mut ui, &mut app);
        assert!(app.wants.is_empty() && app.asked.is_none());

        let chapter = "Stories/Rain/Chapters/The Bar.md";
        fs::write(desk.join("Accepted").join(ABC), "Dark.\n\nWarm.\n\nEmpty.")?;
        fs::create_dir_all(desk.join("Accepted/Stories/Rain/Chapters"))?;
        fs::write(desk.join("Accepted").join(chapter), "Mara fell.")?;
        fs::write(desk.join("Accepted").join(MARA), "A baker.")?;
        fs::remove_file(desk.join("Accepted").join(PLAN))?;
        look(&mut app);
        assert_eq!(app.wants.len(), 4);
        assert_eq!(app.wants[PLAN], None);
        assert_eq!(app.asked.as_deref(), Some(MARA));
        assert_eq!(saved(&app, ABC), Some("Dark.\n\nCold.\n\nEmpty."));

        click(&mut ui, &mut app, "want-no");
        assert_eq!(saved(&app, MARA), Some("A boxer."));
        assert_eq!(
            fs::read_to_string(desk.join("Accepted").join(MARA))?,
            "A boxer."
        );
        let taken = desk.join("Taken/Accepted").join(MARA);
        assert_eq!(fs::read_to_string(taken)?, "A baker.");

        click(&mut ui, &mut app, "want-all");
        assert!(!app.failed, "{}", app.status);
        assert_eq!(saved(&app, ABC), Some("Dark.\n\nWarm.\n\nEmpty."));
        let numbered = "Stories/Rain/Chapters/01 - The Bar.md";
        assert_eq!(saved(&app, numbered), Some("Mara fell."));
        assert!(!desk.join("Accepted").join(chapter).exists());
        assert!(saved(&app, PLAN).is_some(), "deleting is asked on its own");
        assert_eq!(app.asked.as_deref(), Some(PLAN));

        click(&mut ui, &mut app, "want-later");
        assert!(app.asked.is_none() && app.wants.len() == 1);
        click(&mut ui, &mut app, &format!("wants-{PLAN}"));
        click(&mut ui, &mut app, "want-yes");
        assert!(saved(&app, PLAN).is_none() && app.wants.is_empty());
        let answers = fs::read_to_string(desk.join("Answers.txt"))?;
        assert_eq!(
            answers.lines().collect::<Vec<_>>(),
            [
                &format!("not allowed: {MARA}"),
                &format!("allowed: {chapter}, which is now {numbered}"),
                &format!("allowed: {ABC}"),
                &format!("allowed: delete {PLAN}"),
            ]
        );
        Ok(())
    }

    #[test]
    fn no_text_is_lost_when_both_write() -> io::Result<()> {
        let (dir, mut app, desk) = app("both")?;
        let file = desk.join("Accepted").join(ABC);
        app.select(ABC.into());
        app.draft.set_text("Dark.\n\nCold.\n\nEmpty, almost.");
        fs::write(&file, "Darker.\n\nCold.\n\nEmpty.")?;
        look(&mut app);
        let mut ui = Ui::new(Theme::dark());
        app.place = Place::Chat;
        click(&mut ui, &mut app, "want-yes");
        assert_eq!(saved(&app, ABC), Some("Darker.\n\nCold.\n\nEmpty."));
        assert_eq!(app.draft.text, "Darker.\n\nCold.\n\nEmpty, almost.");

        fs::write(&file, "Darker.\n\nCold.\n\nFull.")?;
        look(&mut app);
        click(&mut ui, &mut app, "want-yes");
        assert!(app.failed && app.status.contains("ABC"), "{}", app.status);
        assert_eq!(app.draft.text, "Darker.\n\nCold.\n\nEmpty, almost.");
        assert_eq!(saved(&app, ABC), Some("Darker.\n\nCold.\n\nFull."));

        // The owner saves a page the chat has changed, and closes the app before answering.
        fs::write(&file, "Darkest.\n\nCold.\n\nFull.")?;
        let series = app.series.as_mut().expect("series");
        series.save(ABC, "Darker.\n\nCold.\n\nFull of life.")?;
        app.master.as_mut().expect("chat").bring(&series.pages)?;
        let both = "Darkest.\n\nCold.\n\nFull of life.";
        assert_eq!(fs::read_to_string(&file)?, both);
        app.master = None;
        let pages = &app.series.as_ref().expect("series").pages;
        app.master = Some(Master::open(&dir.0.join("store"), "Night", pages)?);
        look(&mut app);
        assert_eq!(app.wants[ABC].as_deref(), Some(both));

        // What the owner saw is not what the file says any more.
        fs::write(&file, "Something else.")?;
        assert!(app.refuse(ABC).is_err());
        assert_eq!(fs::read_to_string(&file)?, "Something else.");
        look(&mut app);
        app.edit_wanted(ABC.into()).expect("edit");
        assert_eq!(app.draft.text, "Something else.");
        assert!(app.place == Place::Page && app.dirty());
        look(&mut app);
        assert!(app.wants.is_empty());
        Ok(())
    }

    #[test]
    fn a_changed_page_is_renamed_and_deleted_with_its_change() -> io::Result<()> {
        let (_dir, mut app, desk) = app("moves")?;
        let file = |key: &str| desk.join("Accepted").join(key);
        fs::write(file(ABC), "Bright.")?;
        fs::write(file(MARA), "A baker.")?;
        let new = "World/Planet ABC.md";
        let series = app.series.as_mut().expect("series");
        let (deletes, renames) = ([MARA.to_owned()], [(ABC.to_owned(), new.to_owned())]);
        series.change(&deletes, &renames)?;
        let master = app.master.as_mut().expect("chat");
        master.changed(&deletes, &renames, &series.pages)?;
        look(&mut app);
        assert_eq!(app.wants.keys().collect::<Vec<_>>(), [new]);
        assert_eq!(app.wants[new].as_deref(), Some("Bright."));
        assert!(!file(ABC).exists() && !file(MARA).exists());
        let taken = desk.join("Taken/Accepted").join(MARA);
        assert_eq!(fs::read_to_string(taken)?, "A baker.");
        Ok(())
    }
}
