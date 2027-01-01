//! Art in the sidebar: the pictures and models of the series, and adding a picture to a page.

use crate::{
    Dialog, Place, Shown, Writer,
    art::{self, Fit},
    button,
    changes::{Change, Menu},
    document_panel, primary, series,
    series::page_parts,
    sidebar::proposal_name,
    studio,
};
use g1::doc::Document;
use g1::ui::{
    Cx, DropAction, Element, ElementId, FileDialog, FileDialogHandle, FileFilter, Point, TextField,
    column, label, row, scroll_y, spacer,
};
use g1::uic::{
    Tone, UiIcon, banner, callout, code_block_highlighted, dialog_card, field, heading, lead,
    modal_backdrop, muted, overline, segmented, select_scrolling, sidebar_item_ui_icon, text_field,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};
use tess_code::models::Making;

/// What the first line of the menu of pictures is.
const NEW: &str = "A new picture from a file";

/// The ending of a picture and its bytes, or why there is none.
type Made = Result<(&'static str, Vec<u8>), String>;

/// A picture that the owner is adding to the series, to a page or both.
#[derive(Default)]
pub(crate) struct Adding {
    pub file: Option<PathBuf>,
    /// The picture of the series that is chosen, or 0 for a new one.
    pub chosen: usize,
    menu: bool,
    pub name: TextField,
    pub about: TextField,
    pub caption: TextField,
    pub fit: usize,
    /// Where in the text of the open page it goes, or nothing to only keep it.
    pub at: Option<usize>,
    chooser: Option<FileDialogHandle>,
    /// The picture as the series keeps it, once it is made.
    making: Option<Receiver<Made>>,
}

/// A page on the screen with its pictures, each of which is read from `root`, the folder that has the
/// pictures of the series.
pub(crate) fn document(root: &Path, page: &str, text: &str) -> Document {
    let html = crate::book::formatted(text, &mut |figure| {
        let Some(key) = figure.key(page) else {
            return Err(format!("{} isn’t a picture of the series.", figure.address));
        };
        let title = art::title(&key).to_owned();
        match art::read(root, &key) {
            Ok(bytes) if art::kind(&bytes).is_some() => Ok(()),
            Ok(_) => Err(format!("The picture “{title}” is damaged.")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(format!("The picture “{title}” is missing."))
            }
            Err(e) => Err(format!("The picture “{title}” can’t be read. {e}")),
        }
    });
    Document::html_with(&html, &mut |resource| {
        let figure = art::Figure::new(resource.url.clone(), String::new(), String::new());
        art::read(root, &figure.key(page)?).ok()
    })
}

/// Where a picture goes into a text: after the paragraph around `at`.
fn after_paragraph(text: &str, at: usize) -> usize {
    let at = (at.min(text.len())..=text.len())
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(text.len());
    text[at..].find("\n\n").map_or(text.len(), |end| at + end)
}

fn insert(text: &str, at: usize, picture: &str) -> String {
    let (before, after) = text.split_at(at);
    [before.trim_end(), picture, after.trim_start()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The first file of a dropped list.
fn dropped(list: &str) -> Option<PathBuf> {
    let line = list.lines().find(|line| !line.starts_with('#'))?;
    Some(art::decode(line.trim().strip_prefix("file://")?).into())
}

/// Whether two pictures have the same name, whatever their kind.
fn same_title(a: &str, b: &str) -> bool {
    art::title(a).eq_ignore_ascii_case(art::title(b))
}

impl Writer {
    /// The pictures of the series, in order.
    fn pictures(&self) -> Vec<String> {
        let series = self.series.iter();
        series
            .flat_map(|series| &series.art)
            .filter(|key| art::is_picture(key))
            .cloned()
            .collect()
    }

    /// Asks which picture to add. With `page` it goes on the open page, and into the series without.
    pub(crate) fn ask_picture(&mut self, page: bool, file: Option<PathBuf>, picture: Option<&str>) {
        if self.job.is_some() {
            self.say("Wait for the AI to finish, or stop it first.");
            return;
        }
        let text = &self.draft.text;
        let at = if self.shown == Shown::Edit {
            after_paragraph(text, self.draft.selection().end)
        } else {
            text.len()
        };
        let chosen = self
            .pictures()
            .iter()
            .position(|key| Some(&**key) == picture);
        self.adding = Adding {
            at: page.then_some(at),
            chosen: chosen.map_or(0, |at| at + 1),
            about: TextField::default()
                .with_placeholder("A grey ship in a hangar, seen from the left"),
            ..Adding::default()
        };
        if let Some(file) = file {
            self.adding.take(file);
        }
        self.problem.clear();
        self.dialog = Some(Dialog::Picture);
    }

    /// Takes a picture that is dropped on a page or on Art.
    pub(crate) fn take_drop(&mut self, cx: &mut Cx) {
        let page = match self.place {
            Place::Page if self.reading.is_none() => true,
            Place::Art => false,
            _ => return,
        };
        if self.dialog.is_some() || self.series.is_none() {
            return;
        }
        if cx.files_over().is_some() {
            cx.accept_files(DropAction::Copy);
        }
        if let Some(file) = cx
            .files_dropped()
            .and_then(|files| dropped(&files.uri_list))
        {
            self.ask_picture(page, Some(file), None);
            cx.request_redraw();
        }
    }

    pub(crate) fn picture_dialog(&mut self, cx: &mut Cx) -> Element {
        let pictures = self.pictures();
        let adding = &mut self.adding;
        if let Some(answer) = adding.chooser.as_mut().and_then(FileDialogHandle::poll) {
            adding.chooser = None;
            match answer {
                Ok(Some(files)) => files.into_iter().take(1).for_each(|file| adding.take(file)),
                Ok(None) => {}
                Err(e) => self.problem = format!("Cannot show the files: {e}"),
            }
        }
        let making = adding.making.is_some();
        let mut body = column().gap(12.).full_width();
        if adding.at.is_some() && !pictures.is_empty() {
            let names = [NEW]
                .into_iter()
                .chain(pictures.iter().map(|key| art::title(key)));
            let names = names.collect::<Vec<_>>();
            let menu = select_scrolling(
                "picture-from",
                &names,
                &mut adding.chosen,
                &mut adding.menu,
                8,
            );
            body = body.child(field("Picture", "", menu));
        }
        if adding.chosen == 0 {
            let choose = button("Choose a file…")
                .id("picture-file")
                .disabled(adding.chooser.is_some() || making);
            if choose.clicked() {
                let patterns = ["png", "jpg", "jpeg", "gif", "bmp", "svg"];
                let patterns = patterns
                    .iter()
                    .flat_map(|end| [format!("*.{end}"), format!("*.{}", end.to_uppercase())]);
                adding.chooser = Some(cx.open_dialog(FileDialog {
                    title: "Choose a picture".into(),
                    filters: vec![FileFilter {
                        name: "Pictures".into(),
                        patterns: patterns.collect(),
                        ..FileFilter::default()
                    }],
                    ..FileDialog::default()
                }));
            }
            let file = adding.file.as_ref().and_then(|file| file.file_name());
            let file = file.map_or("PNG, JPEG, GIF, BMP or SVG.".into(), |file| {
                file.to_string_lossy()
            });
            body = body
                .child(
                    row()
                        .gap(10.)
                        .align_center()
                        .child(choose)
                        .child(muted(&file).truncate().grow(1.)),
                )
                .child(field("Name", "", text_field(&mut adding.name)));
        }
        if adding.at.is_some() {
            let fits = segmented("picture-fit", &Fit::NAMES, adding.fit);
            if let Some(fit) = fits.selected() {
                adding.fit = fit;
            }
            body = body
                .child(field(
                    "What it shows",
                    "Read aloud to people who can’t see it.",
                    text_field(&mut adding.about),
                ))
                .child(field(
                    "Caption",
                    "Optional.",
                    text_field(&mut adding.caption),
                ))
                .child(field("Size", "", row().child(fits)));
        }
        let cancel = button("Cancel").id("picture-no");
        let add = primary(if making { "Adding…" } else { "Add picture" })
            .id("picture-yes")
            .disabled(making);
        let mut open = !cancel.clicked();
        if add.clicked() {
            self.add_picture(cx, &pictures);
            cx.request_redraw();
        }
        if let Some(done) = self.adding.made() {
            match done.and_then(|made| self.keep_picture(cx, made)) {
                Ok(()) => open = false,
                Err(e) => self.problem = e,
            }
            cx.request_redraw();
        }
        if self.dialog.is_none() {
            open = false;
        }
        let about = if self.adding.at.is_some() {
            "The page shows it once you save the page."
        } else {
            "It is saved in the series, and you can put it on any page."
        };
        let card = dialog_card(
            "Add a picture",
            about,
            self.with_problem(body),
            row().gap(8.).child(cancel).child(add),
        );
        let dialog = modal_backdrop(card, &mut open);
        if !open {
            self.dialog = None;
            self.adding = Adding::default();
            cx.request_redraw();
        }
        dialog
    }

    /// Puts a picture of the series on the page, or starts to make a new one ready.
    fn add_picture(&mut self, cx: &Cx, pictures: &[String]) {
        self.problem.clear();
        if let Some(key) = self
            .adding
            .chosen
            .checked_sub(1)
            .and_then(|at| pictures.get(at))
        {
            self.place_picture(key);
            self.dialog = None;
            return;
        }
        let Some(file) = self.adding.file.clone() else {
            self.problem = "Choose the file of the picture first.".into();
            return;
        };
        let title = self.adding.name.text.trim();
        if let Err(e) = art::picture(title, "jpg")
            .map_err(|e| e.to_string())
            .and_then(|_| self.free(title))
        {
            self.problem = e;
            return;
        }
        let (send, receive) = mpsc::channel();
        let wake = cx.waker();
        self.adding.making = Some(receive);
        std::thread::spawn(move || {
            let read = || -> io::Result<Vec<u8>> {
                let info = fs::metadata(&file)?;
                if !info.is_file() || info.len() > art::LARGEST {
                    return Err(io::Error::other("it isn’t a file of up to 64 MB"));
                }
                fs::read(&file)
            };
            let made = read()
                .map_err(|e| format!("Cannot read the file: {e}"))
                .and_then(|bytes| art::compact(&bytes));
            let _ = send.send(made);
            wake.wake();
        });
    }

    /// Whether no picture of the series has this title.
    pub(crate) fn free(&self, title: &str) -> Result<(), String> {
        let taken = self.series.as_ref().is_some_and(|series| {
            let mut pictures = series.art.iter().filter(|key| key.starts_with("Pictures/"));
            pictures.any(|key| art::title(key).eq_ignore_ascii_case(title))
        });
        if taken {
            return Err(format!(
                "The series already has a picture “{title}”. Choose another name."
            ));
        }
        Ok(())
    }

    fn keep_picture(&mut self, cx: &Cx, (end, bytes): (&str, Vec<u8>)) -> Result<(), String> {
        let title = self.adding.name.text.trim().to_owned();
        let key = art::picture(&title, end).map_err(|e| e.to_string())?;
        self.save_art(cx, &[(&key, &bytes)], false)?;
        if self.adding.at.is_some() {
            self.place_picture(&key);
        } else {
            self.show_art(&key);
            self.say(format!("“{title}” is saved in the series."));
        }
        Ok(())
    }

    /// Saves pictures and models, and shows them to the chat and the backup.
    pub(crate) fn save_art(
        &mut self,
        cx: &Cx,
        files: &[(&str, &[u8])],
        replace: bool,
    ) -> Result<(), String> {
        let series = self.series.as_mut().ok_or("No series is open.")?;
        series.save_art(files, replace).map_err(|e| e.to_string())?;
        self.book.changed();
        self.share_art();
        self.back_up(cx);
        Ok(())
    }

    /// Gives the chat the pictures and models of the series.
    pub(crate) fn share_art(&mut self) {
        let (Some(master), Some(series)) = (&mut self.master, &self.series) else {
            return;
        };
        if let Err(e) = master.bring_art(&series.root, &series.art) {
            self.fail(format!(
                "The story chat can’t see the art of the series: {e}"
            ));
        }
    }

    fn place_picture(&mut self, key: &str) {
        let Some(at) = self.adding.at else { return };
        let fit = Fit::from_index(self.adding.fit);
        let (about, caption) = (
            self.adding.about.text.trim(),
            self.adding.caption.text.trim(),
        );
        let picture = art::markdown(&self.key, key, about, caption, fit);
        let at = if fit == Fit::Opener {
            0
        } else {
            at.min(self.draft.text.len())
        };
        let text = insert(&self.draft.text, at, &picture);
        self.draft.set_text(&text);
        self.place = Place::Page;
        if self.shown == Shown::Changes {
            self.shown = Shown::Read;
        }
        self.say("The picture is on the page. Save the page to keep it there.");
    }

    /// Shows a picture or model of the series.
    pub(crate) fn show_art(&mut self, key: &str) {
        let Some(series) = &self.series else { return };
        self.place = Place::Art;
        self.art.close(None);
        let shown = art::file(&series.root, key)
            .map_err(|e| e.to_string())
            .and_then(|file| self.art.show(&series.root, &file));
        match shown {
            Ok(()) => self.art_key = key.to_owned(),
            Err(e) => self.fail(format!("Cannot show “{}”: {e}", art::title(key))),
        }
    }

    pub(crate) fn art_page(&mut self, cx: &mut Cx) -> Element {
        let Some(series) = &self.series else {
            return column();
        };
        let locked = self.job.is_some();
        let keys = series.art.clone();
        // The model that a picture was made from shows with it.
        let pictures = keys
            .iter()
            .filter(|key| art::is_picture(key))
            .collect::<Vec<_>>();
        let models = keys
            .iter()
            .filter(|key| key.starts_with(art::MODELS))
            .collect::<Vec<_>>();
        if !keys.contains(&self.art_key) {
            self.art_key.clear();
            self.art.close(None);
        }
        let add = primary("Add picture").id("art-add").disabled(locked);
        if add.clicked() {
            self.ask_picture(false, None, None);
            cx.request_redraw();
        }
        let head = row()
            .gap(8.)
            .align_center()
            .child(
                column()
                    .grow(1.)
                    .gap(2.)
                    .child(heading("Art", 2))
                    .child(muted("The pictures and 3D models of the series.").truncate()),
            )
            .child(add);
        let around = 92. + self.tabs_height() + self.notice_height();
        let height = (cx.viewport().height - around).max(240.);
        let mut body = column().padding(20.).gap(12.).child(head);
        let missing = (!tess_code::has_blender()).then(|| {
            callout(
                "Blender isn’t installed",
                "Pictures work without it. To make models and draw them, install it with `sudo pacman -S blender`.",
                Tone::Neutral,
            )
            .id(ElementId::new("art-no-blender"))
        });
        if pictures.is_empty() && models.is_empty() {
            return body
                .child(lead("There is no art yet. Add a picture, drop one here, or ask the story chat to make a model and draw it."))
                .children(missing);
        }
        let mut list = scroll_y("art-list")
            .width(220.)
            .height(height)
            .shrink(0.)
            .gap(2.);
        let mut open = None;
        for (title, icon, keys) in [
            ("Pictures", UiIcon::Image, &pictures),
            ("Models", UiIcon::Box, &models),
        ] {
            if keys.is_empty() {
                continue;
            }
            list = list.child(row().padding_xy(8., 4.).child(overline(title)));
            for key in keys {
                let id = format!("art-{key}");
                let item =
                    sidebar_item_ui_icon(&id, icon, art::title(key), **key == self.art_key, "");
                if item.clicked() {
                    open = Some((*key).clone());
                } else if item.right_clicked() && !locked {
                    let Point { x, y } = cx.mouse_position();
                    self.open_menu(Menu::Art((*key).clone()), Point::new(x, y));
                }
                list = list.child(item);
            }
        }
        list = list.children(missing);
        if let Some(key) = open {
            self.show_art(&key);
            cx.request_redraw();
        }
        let shown = if self.art_key.is_empty() {
            column()
                .grow(1.)
                .height(height)
                .justify_center()
                .align_center()
                .child(muted("Choose a picture or a model on the left."))
        } else {
            self.art_shown(cx, height)
        };
        body = body.child(row().gap(16.).child(list).child(shown));
        body
    }

    /// The chosen picture or model with what can be done with it.
    fn art_shown(&mut self, cx: &mut Cx, height: f32) -> Element {
        let locked = self.job.is_some();
        let key = self.art_key.clone();
        let picture = art::is_picture(&key);
        let pages = self.series.as_ref().map(|series| &series.pages);
        let about = if picture {
            let on = pages.map_or_else(Vec::new, |pages| art::shown_on(pages, &key));
            let titles = on
                .iter()
                .filter_map(|key| page_parts(key))
                .map(|(_, _, title)| title)
                .collect::<Vec<_>>();
            if titles.is_empty() {
                "On no saved page.".to_owned()
            } else {
                format!("On {}.", titles.join(", "))
            }
        } else {
            match art::page_of(&key) {
                Some(page) if pages.is_some_and(|pages| pages.contains_key(&page)) => {
                    format!("The model of “{}”.", art::title(&key))
                }
                _ => "A model without a page.".into(),
            }
        };
        let mut actions = row().gap(8.).align_center();
        let id = ElementId::new;
        if picture && !self.key.is_empty() {
            let title = page_parts(&self.key)
                .map_or("", |(_, _, title)| title)
                .to_owned();
            let put = button("Put on page").id(id("art-put")).disabled(locked);
            if put.clicked() {
                self.ask_picture(true, None, Some(&key));
                cx.request_redraw();
            }
            actions = actions
                .child(put)
                .child(muted(&title).text_size(12.).truncate().grow(1.));
        } else if let Some(page) = art::page_of(&key)
            && pages.is_some_and(|pages| pages.contains_key(&page))
        {
            let open = button("Open its page").id(id("art-open"));
            if open.clicked() {
                self.open_page(page);
                cx.request_redraw();
            }
            actions = actions.child(open).child(spacer());
        } else {
            actions = actions.child(spacer());
        }
        let original = key.strip_suffix(".blend").and_then(|stem| {
            let (stem, _) = stem.rsplit_once(series::OTHER)?;
            Some(format!("{stem}.blend"))
        });
        if let Some(original) = original {
            let use_it = button("Use this version")
                .id(id("art-use"))
                .disabled(locked);
            if use_it.clicked() {
                self.use_version(cx, &key, &original);
                cx.request_redraw();
            }
            actions = actions.child(use_it);
        }
        let rename = button("Rename…")
            .id(id("art-rename"))
            .disabled(locked || !picture);
        let delete = button("Delete…").id(id("art-delete")).disabled(locked);
        if rename.clicked() {
            self.ask_rename_art(key.clone());
            cx.request_redraw();
        } else if delete.clicked() {
            self.ask_delete_art(key.clone());
            cx.request_redraw();
        }
        let discuss = button("Discuss").id(id("art-discuss"));
        if discuss.clicked() {
            let file = format!("Accepted/{key}");
            if let Some(Err(e)) = self.master.as_mut().map(|m| m.show(&file)) {
                self.fail(e);
            } else {
                self.asked = None;
                self.say_in_chat(cx, &file);
            }
        }
        actions = actions
            .child(discuss)
            .children(picture.then_some(rename))
            .child(delete);
        let view = match self.art.view(cx, "art-view") {
            Ok(view) => view.unwrap_or_else(column),
            Err(e) => {
                self.fail(e);
                column()
            }
        };
        if let Some((path, part)) = self.art.take_mention() {
            self.mention_part(cx, &path, &part);
        }
        let view = document_panel("art-shown", height - 84.).child(view);
        column()
            .grow(1.)
            .gap(8.)
            .child(view)
            .child(muted(&about).truncate())
            .child(actions)
    }

    /// What Blender does for the chat, oldest first.
    pub(crate) fn art_busy(&self) -> Vec<Making> {
        let master = self.master.as_ref();
        master.map_or_else(Vec::new, |master| studio::busy(master.root()))
    }

    /// The same, as long as nothing else needs the bar.
    pub(crate) fn drawing(&self) -> Option<Making> {
        let problem = self.failed && !self.status.is_empty();
        if problem {
            return None;
        }
        self.art_busy().into_iter().next()
    }

    pub(crate) fn drawing_bar(&mut self, cx: &mut Cx, made: &Making) -> Element {
        let file = made.picture.as_ref().unwrap_or(&made.model);
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let stop = button("Stop").id("art-stop");
        if stop.clicked() {
            made.stop();
            cx.request_redraw();
        }
        cx.request_redraw_after(Duration::from_millis(300));
        banner(
            &format!("{name}: {}", made.says()),
            Tone::Neutral,
            Some(stop),
        )
    }

    /// Whether the chat waits for an answer about a script.
    pub(crate) fn script_waits(&self) -> bool {
        let studio = self.master.as_ref().and_then(|m| m.studio.as_ref());
        studio.is_some_and(|studio| studio.wish().is_some())
    }

    /// The script that the chat wants to run, with the answers to give.
    pub(crate) fn script_asked(&mut self, cx: &mut Cx) -> Option<Element> {
        let studio = self.master.as_ref()?.studio.as_ref()?;
        let wish = studio.wish()?;
        let allow = primary("Allow").id("script-yes");
        let refuse = button("Don’t allow").id("script-no");
        if allow.clicked() || refuse.clicked() {
            studio.answer(allow.clicked());
            cx.request_redraw();
        }
        let (name, _) = proposal_name(&wish.file);
        let lines = wish.script.lines().collect::<Vec<_>>();
        let script = code_block_highlighted("script-code", "python", &lines, false);
        Some(
            column()
                .gap(8.)
                .child(label(format!("The AI wants to work on “{name}” in Blender")).medium())
                .child(
                    muted("This script makes or changes the model. It runs as a program on this computer and can do what you can, so allow it only when it looks right.")
                        .text_size(12.5),
                )
                .child(
                    document_panel("script", 0.)
                        .grow(1.)
                        .child(scroll_y("script-text").grow(1.).height(0.).padding(12.).child(script)),
                )
                .child(row().gap(8.).child(allow).child(refuse)),
        )
    }

    /// Puts a part that the owner clicked in the prompt of the chat.
    pub(crate) fn mention_part(&mut self, cx: &mut Cx, path: &Path, part: &str) {
        let model = path.file_stem().unwrap_or_default().to_string_lossy();
        self.say_in_chat(cx, &format!("the part {part} of {model}"));
    }

    /// Goes to the chat with these words in its prompt.
    fn say_in_chat(&mut self, cx: &mut Cx, words: &str) {
        self.place = Place::Chat;
        if self.master.as_mut().is_some_and(|m| m.mention(words)) {
            self.status.clear();
            cx.focus(ElementId::new("master-terminal"));
        } else {
            self.say("Start the chat first, then tell it what you want.");
        }
        cx.request_redraw();
    }

    /// What can be done with the model or picture of the chat that is in front.
    pub(crate) fn art_actions(&mut self, cx: &mut Cx) -> Option<Element> {
        let master = self.master.as_ref()?;
        let file = master.front().filter(|file| file.starts_with("Art/"))?;
        let file = file.to_owned();
        let root = master.root().to_owned();
        let series = self.series.as_ref()?;
        let locked = self.job.is_some() || !studio::busy(&root).is_empty();
        let (title, kind) = proposal_name(&file);
        let key = art::saved_as(&file);
        let there = key.is_some_and(|key| {
            let same = |saved: &String| {
                saved == key
                    || art::is_picture(saved) && art::is_picture(key) && same_title(saved, key)
            };
            series.art.iter().any(same)
        });
        let page = key.and_then(art::page_of);
        let about = match (key, &page) {
            (None, _) if kind == "Drawing" => "What a picture is drawn from. Ask the chat to make the picture. They are saved together.".to_owned(),
            (None, _) if kind == "Scene" => "The scene of a picture. It is saved together with that picture.".to_owned(),
            (None, _) => "A try, which stays out of your series. Tell the chat what you like about it.".to_owned(),
            (_, Some(page)) if !series.pages.contains_key(page) => {
                format!("Your series has no page “{title}” yet. Save that page first, and the model can go with it.")
            }
            (_, Some(_)) if there => "Your series has a model of this page. Replacing it changes what later pictures show. Pictures you have stay as they are.".to_owned(),
            (_, Some(_)) => format!("This isn’t part of your series yet. It becomes the model of “{title}”, and the chat uses it in later pictures."),
            (_, None) if there => "Your series has a picture with this name. Replacing it changes every page that shows it.".to_owned(),
            (_, None) => "This isn’t part of your series yet. Once it is saved, you can put it on any page.".to_owned(),
        };
        let fits = page.is_none_or(|page| series.pages.contains_key(&page));
        let save = if there {
            button("Replace in series")
        } else {
            primary("Save to series")
        };
        let save = save.id("art-save").disabled(locked || !fits);
        let undo = button("Undo last change")
            .id("art-undo")
            .disabled(locked || !studio::undoes(&root, &file));
        let done = if save.clicked() && key.is_some() {
            self.save_draft(cx, &file)
        } else if undo.clicked() {
            self.undo_draft(&file)
        } else {
            Ok(())
        };
        if save.clicked() || undo.clicked() {
            cx.request_redraw();
        }
        if let Err(e) = done {
            self.fail(e);
        }
        Some(
            column()
                .gap(8.)
                .child(label(format!("{kind}: {title}")).medium().truncate())
                .child(muted(&about).text_size(12.5))
                .child(row().gap(8.).children(key.map(|_| save)).child(undo)),
        )
    }

    /// Takes back the last change of the chat to a model or a picture.
    fn undo_draft(&mut self, file: &str) -> Result<(), String> {
        let master = self.master.as_ref().ok_or("The chat isn’t available.")?;
        studio::undo(master.root(), file)?;
        if let Some(studio) = &master.studio {
            studio.tell(format!("The owner took back your last change of {file}."));
        }
        master
            .answer(&format!("undone: {file}"))
            .map_err(|e| e.to_string())?;
        self.say("It is as it was before the last change.");
        Ok(())
    }

    /// Puts a model or a picture of the chat in the series, a picture with the model it was made from.
    fn save_draft(&mut self, cx: &Cx, file: &str) -> Result<(), String> {
        let key = art::saved_as(file).ok_or("This is a try. Ask the chat for the real one.")?;
        let (master, series) = match (&self.master, &self.series) {
            (Some(master), Some(series)) => (master, series),
            _ => return Err("No series is open.".into()),
        };
        let root = master.root().to_owned();
        let read = |path: &Path, key: &str| {
            art::read(path, key).map_err(|e| format!("Cannot read “{}”: {e}", art::title(key)))
        };
        let bytes = read(&root.join(studio::WORK), key)?;
        let title = art::title(key).to_owned();
        let mut alone = false;
        let saved = if let Some(page) = art::page_of(key) {
            if !series.pages.contains_key(&page) {
                return Err(format!("Save the page “{title}” first."));
            }
            self.save_art(cx, &[(key, &bytes)], true)?;
            key.to_owned()
        } else {
            let (end, mut bytes) = art::compact(&bytes)?;
            let same = series
                .art
                .iter()
                .find(|saved| art::is_picture(saved) && same_title(saved, key));
            let saved = match same {
                // The pages that show it know it with this ending.
                Some(saved) if !saved.ends_with(".png") => {
                    if end == "png" {
                        let image = g1::doc::decode_image(&bytes).map_err(|e| e.to_string())?;
                        bytes = art::jpeg(&image)?;
                    }
                    saved.clone()
                }
                Some(_) if end != "png" => {
                    return Err(format!(
                        "The series has a PNG picture “{title}”. Ask the chat to write this one to a .png file, or to give it another name."
                    ));
                }
                Some(saved) => saved.clone(),
                None => art::picture(&title, end).map_err(|e| e.to_string())?,
            };
            let scene = studio::source(&root, file).and_then(|source| {
                let small = source
                    .metadata()
                    .is_ok_and(|info| info.len() <= art::LARGEST);
                let bytes = small.then(|| fs::read(&source).ok()).flatten()?;
                let end = source.extension()?.to_str()?.to_owned();
                let bytes = match String::from_utf8(bytes) {
                    Ok(text) if end == "svg" => art::settled(&text, &series.art).into_bytes(),
                    Ok(text) => text.into_bytes(),
                    Err(e) => e.into_bytes(),
                };
                Some((end, bytes))
            });
            alone = scene.is_none();
            let stem = saved.rsplit_once('.').map_or(&*saved, |(stem, _)| stem);
            let (name, scene) = match scene {
                Some((end, bytes)) => (format!("{stem}.{end}"), Some(bytes)),
                None => (String::new(), None),
            };
            let mut files = vec![(&*saved, &*bytes)];
            files.extend(scene.as_deref().map(|scene| (&*name, scene)));
            self.save_art(cx, &files, true)?;
            saved
        };
        let Some(master) = &mut self.master else {
            return Ok(());
        };
        // The chat goes on from what is saved.
        let told = master
            .dismiss(file)
            .and_then(|()| {
                let mut sources = art::sources_of(key).into_iter();
                sources.try_for_each(|file| master.dismiss(&format!("{}/{file}", studio::WORK)))
            })
            .and_then(|()| master.show(&format!("Accepted/{saved}")))
            .and_then(|()| master.answer(&format!("saved: {saved}")));
        if let Some(studio) = &master.studio {
            studio.tell(format!(
                "The owner saved {file} in the series. It is Accepted/{saved} now."
            ));
        }
        told.map_err(|e| format!("Saved, but the story chat is not up to date: {e}"))?;
        self.say(if alone {
            format!("Saved “{title}” to your series. What it was made from is gone or too large, so it isn’t with it.")
        } else {
            format!("Saved “{title}” to your series.")
        });
        Ok(())
    }

    pub(crate) fn ask_rename_art(&mut self, key: String) {
        self.problem.clear();
        self.title.set_text(art::title(&key));
        self.changing = key;
        self.dialog = Some(Dialog::Rename);
        self.focus_dialog = true;
    }

    pub(crate) fn ask_delete_art(&mut self, key: String) {
        self.problem.clear();
        self.changing = key;
        self.dialog = Some(Dialog::DeletePage);
    }

    /// Makes the model that another device replaced the one of its page again.
    fn use_version(&mut self, cx: &Cx, key: &str, original: &str) {
        let Some(series) = &self.series else { return };
        let bytes = art::read(&series.root, key).map_err(|e| e.to_string());
        let done = bytes
            .and_then(|bytes| self.save_art(cx, &[(original, &bytes)], true))
            .and_then(|()| {
                let change = Change {
                    key: key.to_owned(),
                    to: None,
                    on: true,
                };
                self.apply(cx, &[change])
            });
        match done {
            Ok(()) => {
                self.show_art(original);
                self.say("This version is in use. The other one stays in the series history.");
            }
            Err(e) => self.fail(e),
        }
    }

    /// What deleting a picture or a model means.
    pub(crate) fn delete_art_text(&self, key: &str) -> String {
        let pages = self.series.as_ref().map(|series| &series.pages);
        let on = pages.map_or(0, |pages| art::shown_on(pages, key).len());
        let shown = match on {
            0 => String::new(),
            1 => " One page shows it, and will say that it is missing.".to_owned(),
            on => format!(" {on} pages show it, and will say that it is missing."),
        };
        format!(
            "It leaves your series.{shown} The file stays in the series history, from which it can be restored."
        )
    }
}

impl Adding {
    fn take(&mut self, file: PathBuf) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        if self.name.text.trim().is_empty() {
            self.name.set_text(&*name);
        }
        self.chosen = 0;
        self.file = Some(file);
    }

    /// The picture that was being made ready, once.
    fn made(&mut self) -> Option<Made> {
        let done = match self.making.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Reading the picture stopped.".into()),
            Ok(done) => done,
        };
        self.making = None;
        Some(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_after_the_paragraph_that_is_written() {
        let text = "One é.\n\nTwo.\n\nThree.";
        assert_eq!(
            insert(text, after_paragraph(text, 5), "P"),
            "One é.\n\nP\n\nTwo.\n\nThree."
        );
        assert_eq!(
            insert(text, after_paragraph(text, 99), "P"),
            format!("{text}\n\nP")
        );
        assert_eq!(insert("", 0, "P"), "P");
        let list = "# from a browser\r\nfile:///a/The%20Merlin.png\r\n";
        assert_eq!(dropped(list), Some("/a/The Merlin.png".into()));
        assert_eq!(dropped("https://a.b/c.png"), None);
    }
}
