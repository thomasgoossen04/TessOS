//! The bars around the list: tabs, buttons with the path, the search, the preview, what is
//! selected, and the picker's name and buttons.

use std::path::Path;

use g1::ui::{
    Color, Cx, Element, ElementId, Visual, column, div, image, label, row, scroll_y, spacer,
};
use g1::uic::{
    Size, UiIcon, Variant, btn, checkbox, current_theme, heading, kv_text, link_text, muted,
    search_input, segmented, select_scrolling, separator, status_bar, text_field, tr, ui_icon,
    ui_icon_button, ui_icon_muted, ui_icon_styled,
};

use super::{Act, Files, Where, folder_name, menu::Menu, selection};
use crate::entry;
use crate::ops::items;
use crate::pick::Pick;
use crate::{paths, sys};

fn tab_id(tab: u64) -> ElementId {
    ElementId::new(&format!("files-tab-{tab}"))
}

impl Files {
    pub(super) fn tab_bar(&mut self, cx: &mut Cx) -> Element {
        for n in 0..self.tabs.len() {
            self.spring(cx, tab_id(self.tabs[n].id), n);
        }
        let t = current_theme();
        let mut bar = row()
            .height(t.dense(34.0))
            .padding_xy(8.0, 3.0)
            .gap(4.0)
            .align_center()
            .shrink(0.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur());
        for (n, tab) in self.tabs.iter().enumerate() {
            let on = n == self.tab;
            let close = ui_icon_button(
                &format!("files-close-{}", tab.id),
                UiIcon::Close,
                Variant::Ghost,
                Size::Sm,
            )
            .size(20.0, 20.0)
            .shrink(0.0);
            if close.clicked() {
                self.acts.push(Act::CloseTab(n));
            }
            let item = row()
                .id(tab_id(tab.id))
                .full_height()
                .padding_xy(10.0, 0.0)
                .gap(6.0)
                .align_center()
                .max_width(200.0)
                .grow(1.0)
                .rounded(t.style.radius.min(8.0))
                .background(if on {
                    selection(&t)
                } else {
                    Color::TRANSPARENT
                })
                .hover(Visual::background(if on {
                    selection(&t)
                } else {
                    t.palette.field
                }))
                .interactive()
                .child(
                    label(tab.title())
                        .text_size(12.5)
                        .text_color(if on { t.palette.text } else { t.palette.muted })
                        .truncate()
                        .min_width(0.0)
                        .grow(1.0),
                )
                .child(close);
            if item.clicked() && !on {
                self.acts.push(Act::ShowTab(n));
            }
            bar = bar.child(item);
        }
        bar
    }

    fn button(&mut self, id: &str, icon: UiIcon, on: bool, act: Act) -> Element {
        let button = ui_icon_button(id, icon, Variant::Ghost, Size::Md)
            .id(id)
            .shrink(0.0)
            .disabled(!on);
        if button.clicked() {
            self.acts.push(act);
        }
        button
    }

    pub(super) fn toolbar(&mut self, cx: &mut Cx) -> Element {
        let t = current_theme();
        let (back, forward) = (
            !self.here().back.is_empty(),
            !self.here().forward.is_empty(),
        );
        let up = self.here().folder().is_some_and(|d| d.parent().is_some());
        let grid = self.settings.grid;
        let mut bar = row()
            .height(t.dense(48.0))
            .padding_xy(8.0, 0.0)
            .gap(4.0)
            .align_center()
            .shrink(0.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .child(self.button("files-back", UiIcon::ArrowLeft, back, Act::Back))
            .child(self.button("files-forward", UiIcon::ArrowRight, forward, Act::Forward))
            .child(self.button("files-up", UiIcon::ArrowUp, up, Act::Up))
            .child(self.path_part(cx));

        self.here_mut().query.placeholder = tr!("Search");
        let search = search_input("files-search", &mut self.here_mut().query, "Ctrl+F");
        if search.changed() {
            self.find();
        }
        // Enter goes from the words to what they found.
        let id = self.here().query.id();
        let enter = cx
            .key_presses()
            .iter()
            .any(|k| matches!(k.key, g1::ui::Key::Enter | g1::ui::Key::Down));
        if enter && cx.focused() == id && !self.here().shown.is_empty() {
            cx.blur();
            self.point_at(0, false);
        }
        let width = (cx.viewport().width * 0.22).clamp(130.0, 260.0);
        bar = bar.child(search.width(width).shrink(0.0));
        if self.here().at == Where::Trash {
            let empty = btn(&tr!("Empty the trash"), Variant::Outline, Size::Sm)
                .id("files-empty")
                .shrink(0.0);
            if empty.clicked() {
                self.acts.push(Act::EmptyTrash);
            }
            bar = bar.child(empty);
        } else if self.in_archive().is_some() {
            bar = bar.children(self.extract_button());
        } else {
            bar = bar.children(self.extract_button());
            bar = bar.child(self.button("files-new", UiIcon::FolderPlus, true, Act::NewFolder));
        }
        let (icon, other) = if grid {
            (UiIcon::List, false)
        } else {
            (UiIcon::Grid, true)
        };
        bar = bar
            .child(self.button("files-view", icon, true, Act::Grid(other)))
            .child(self.button(
                "files-more",
                UiIcon::MoreVertical,
                true,
                Act::Menu(Menu::Sort),
            ));
        column().shrink(0.0).child(bar).child(line())
    }

    /// The folders above the open one, or a field to type a path in.
    fn path_part(&mut self, cx: &mut Cx) -> Element {
        let t = current_theme();
        if let Some(field) = &mut self.path_field {
            let input = text_field(field);
            let (entered, text) = (input.submitted(), field.text.clone());
            if entered {
                let here = self
                    .here()
                    .folder()
                    .map_or_else(paths::home, Path::to_owned);
                let path = paths::typed(&text, &here);
                self.path_field = None;
                cx.blur();
                if path.is_file() {
                    let folder = path.parent().map(Path::to_owned).unwrap_or_default();
                    self.go(Where::Folder(folder), cx);
                    self.here_mut().select = vec![path];
                } else if path.is_dir() {
                    self.acts.push(Act::Go(Where::Folder(path)));
                } else {
                    self.fail(&tr!("No such folder"), paths::short(&path));
                }
            }
            return input.grow(1.0).min_width(0.0);
        }
        let mut crumbs: Vec<(String, Option<Where>)> = Vec::new();
        let above = |dir: &Path, crumbs: &mut Vec<(String, Option<Where>)>| {
            let home = paths::home();
            let first = crumbs.len();
            for above in dir.ancestors() {
                let to = Where::Folder(above.to_owned());
                crumbs.push((folder_name(above), Some(to)));
                if above == home {
                    break;
                }
            }
            crumbs[first..].reverse();
        };
        match &self.here().at {
            Where::Trash => crumbs.push((tr!("Trash"), None)),
            Where::Folder(dir) => above(dir, &mut crumbs),
            Where::Archive(file, inside) => {
                above(file.parent().unwrap_or(Path::new("/")), &mut crumbs);
                let to = |inside: &str| Some(Where::Archive(file.clone(), inside.to_owned()));
                crumbs.push((folder_name(file), to("")));
                let ends = inside.match_indices('/').map(|(at, _)| at);
                for end in ends.chain([inside.len()]).filter(|end| *end > 0) {
                    let part = &inside[..end];
                    let name = part.rsplit('/').next().unwrap_or(part);
                    crumbs.push((name.to_owned(), to(part)));
                }
            }
        }
        let most = ((cx.viewport().width - 620.0) / 120.0).clamp(1.0, 7.0) as usize;
        let skipped = crumbs.len().saturating_sub(most);
        let mut part = row()
            .id("files-path")
            .height(t.dense(32.0))
            .padding_xy(6.0, 0.0)
            .gap(1.0)
            .align_center()
            .grow(1.0)
            .min_width(0.0)
            .clip()
            .rounded(t.style.radius)
            .background(t.palette.field)
            .interactive();
        if skipped > 0 {
            part = part.child(muted("…").text_size(13.0));
        }
        let last = crumbs.len() - 1;
        for (n, (name, to)) in crumbs.into_iter().enumerate().skip(skipped) {
            if n > skipped || skipped > 0 {
                part = part.child(ui_icon_muted(UiIcon::ChevronRight, 12.0).shrink(0.0));
            }
            let id = ElementId::new(&format!("files-crumb-{n}"));
            let dropping = match &to {
                Some(Where::Folder(path)) => self.drop_here(cx, id, path),
                _ => false,
            };
            let crumb = row()
                .id(id)
                .height(t.dense(26.0))
                .padding_xy(7.0, 0.0)
                .align_center()
                .shrink(if n == last { 1.0 } else { 0.5 })
                .min_width(0.0)
                .rounded(t.style.radius.min(6.0))
                .background(if dropping {
                    selection(&t)
                } else {
                    Color::TRANSPARENT
                })
                .hover(Visual::background(t.control_fill()))
                .interactive()
                .child(
                    label(name)
                        .text_size(13.0)
                        .text_color(if n == last {
                            t.palette.text
                        } else {
                            t.palette.muted
                        })
                        .truncate(),
                );
            if crumb.clicked()
                && let Some(to) = to
            {
                self.acts.push(Act::Go(to));
            }
            part = part.child(crumb);
        }
        if part.clicked() {
            self.acts.push(Act::EditPath);
        }
        part
    }

    /// Where the search looks and what it has found.
    pub(super) fn find_bar(&mut self) -> Element {
        let t = current_theme();
        let mut bar = row()
            .height(t.dense(40.0))
            .padding_xy(14.0, 0.0)
            .gap(12.0)
            .align_center()
            .shrink(0.0);
        if self.here().folder().is_some_and(|d| d != paths::home()) {
            let place = segmented(
                "files-where",
                &[&tr!("This folder"), &tr!("Everywhere")],
                usize::from(self.here().everywhere),
            );
            if let Some(at) = place.selected() {
                self.here_mut().everywhere = at == 1;
                self.find();
            }
            bar = bar.child(place.shrink(0.0));
        }
        let tab = self.here();
        let count = tab.split.unwrap_or(tab.shown.len());
        let text = match (tab.searching, count) {
            (true, 0) => tr!("Searching"),
            (true, n) => tr!("{n} by name so far", n = n),
            (false, crate::search::MOST) => tr!("The best {count} by name", count = count),
            (false, n) => tr!("{n} by name", n = n),
        };
        bar = bar.child(muted(&text).text_size(12.5));
        if !tab.note.is_empty() {
            bar = bar.child(muted(&tab.note.clone()).text_size(12.5).truncate());
        }
        bar = bar.child(spacer());
        if !self.meaning.on && self.here().folder().is_some() && self.picker.is_none() {
            let on = link_text("files-meaning", &tr!("Search by meaning too"));
            if on.clicked() {
                self.acts.push(Act::Meaning);
            }
            bar = bar.child(on.shrink(0.0));
        }
        column().shrink(0.0).child(bar).child(line())
    }

    /// The selected file, or the folder.
    pub(super) fn preview(&mut self) -> Element {
        let t = current_theme();
        let panel = scroll_y("files-preview")
            .width(272.0)
            .full_height()
            .shrink(0.0)
            .padding(16.0)
            .gap(12.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur());
        let chosen: Vec<entry::Entry> = self.here().chosen().cloned().collect();
        let [entry] = chosen.as_slice() else {
            let size: u64 = chosen.iter().map(|e| e.size).sum();
            let text = if chosen.is_empty() {
                tr!("Select a file to see it here.")
            } else {
                format!("{}, {}", items(chosen.len()), entry::size_text(size))
            };
            return panel.child(muted(&text));
        };
        self.read_peek(entry);
        let kind = tess_preview::kind::Kind::of(&entry.name);
        // The start of a text is below, where it can be read.
        let is_text = matches!(kind, Some(tess_preview::kind::Kind::Text(_)));
        let preview = if is_text {
            None
        } else {
            self.thumbs.get(entry)
        };
        let picture = match preview {
            Some(picture) => image(&picture).size(224.0, 224.0).rounded(6.0),
            None => ui_icon_styled(entry.icon(), 72.0, t.palette.muted),
        };
        let text = self
            .peek
            .as_ref()
            .filter(|p| p.0 == entry.path && !p.2.is_empty())
            .map(|p| p.2.lines().take(28).collect::<Vec<_>>());
        let mut body = panel
            .child(row().justify_center().shrink(0.0).child(picture))
            .child(heading(&entry.name, 4))
            .child(kv_small(&tr!("Type"), &entry.kind.title()));
        if !entry.dir {
            body = body.child(kv_small(&tr!("Size"), &entry::size_text(entry.size)));
        }
        body = body.child(kv_small(
            &tr!("Modified"),
            &entry::date_text(entry.modified, sys::now()),
        ));
        if let Some(lines) = text {
            let mut page = column()
                .padding(8.0)
                .rounded(6.0)
                .background(t.palette.field)
                .clip()
                .shrink(0.0);
            for line in lines {
                let line = if line.is_empty() { " " } else { line };
                page = page.child(
                    label(line.chars().take(80).collect::<String>())
                        .font(t.style.mono_font)
                        .text_size(10.5)
                        .text_color(t.palette.text)
                        .nowrap(),
                );
            }
            body = body.child(page);
        }
        if !entry.dir && kind.is_some() && self.picker.is_none() && entry.mode != 0 {
            let show = btn(&tr!("Open in Preview"), Variant::Outline, Size::Sm)
                .id("files-show")
                .shrink(0.0);
            if show.clicked() {
                self.acts.push(Act::Show(entry.path.clone()));
            }
            body = body.child(show);
        }
        if self.in_archive().is_some() {
            return body;
        }
        let more = btn(&tr!("Properties"), Variant::Outline, Size::Sm)
            .id("files-properties")
            .shrink(0.0);
        if more.clicked() {
            self.acts.push(Act::Properties(entry.path.clone()));
        }
        body.child(more)
    }

    pub(super) fn status(&mut self) -> Element {
        let tab = self.here();
        let small = |text: &str| muted(text).text_size(12.0).nowrap();
        let mut left = Vec::new();
        if tab.loading {
            left.push(small(&tr!("Reading the folder")));
        } else if tab.selected.is_empty() {
            left.push(small(&items(tab.shown.len())));
        } else {
            let size: u64 = tab.chosen().map(|e| e.size).sum();
            let folders = tab.chosen().any(|e| e.dir);
            let count = tr!("{items} selected", items = items(tab.selected.len()));
            // What is in a folder isn't counted, so its size would be a wrong one.
            left.push(small(&if folders {
                count
            } else {
                format!("{count}, {}", entry::size_text(size))
            }));
        }
        let mut right = Vec::new();
        if let Some(status) = self.meaning.status.as_ref().filter(|s| s.waiting > 0) {
            right.push(small(&tr!("Learning {n} files", n = status.waiting)));
        }
        if let Some((free, _)) = tab.space {
            right.push(small(&tr!("{size} free", size = entry::size_text(free))));
        }
        if !self.undo.is_empty() && self.running.is_empty() {
            let undo = link_text("files-undo", &tr!("Undo"));
            if undo.clicked() {
                self.acts.push(Act::Undo);
            }
            right.insert(0, undo);
        }
        status_bar(left, right).shrink(0.0)
    }

    /// Whether something on screen changes by itself.
    pub(super) fn busy(&self) -> bool {
        self.meaning.setup.is_some()
    }

    pub(super) fn picker_bar(&mut self, cx: &mut Cx) -> Element {
        let t = current_theme();
        let ready = {
            let mut chosen = self.here().chosen();
            match self.picker.as_ref().map(|p| (p.request.pick, &p.name.text)) {
                Some((Pick::Open, _)) => chosen.next().is_some(),
                Some((Pick::Save, name)) => !name.trim().is_empty(),
                _ => true,
            }
        };
        let title = self.picker.as_ref().map(|p| p.request.title.clone());
        let Some(picker) = &mut self.picker else {
            return div();
        };
        let mut panel = column()
            .padding(12.0)
            .gap(10.0)
            .shrink(0.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur());
        let mut entered = false;
        let mut filtered = false;
        if picker.request.pick == Pick::Save {
            picker.name.placeholder = tr!("Name");
            let name = text_field(&mut picker.name);
            entered = name.submitted();
            panel = panel.child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(muted(&tr!("Name")))
                    .child(name.grow(1.0).min_width(0.0)),
            );
        }
        for (n, choice) in picker.request.choices.iter().enumerate() {
            let (at, on) = &mut picker.choices[n];
            if choice.options.is_empty() {
                panel = panel.child(checkbox(&choice.label, on));
                continue;
            }
            let labels: Vec<&str> = choice.options.iter().map(|(_, l)| l.as_str()).collect();
            let options = segmented(&format!("files-choice-{n}"), &labels, *at);
            if let Some(chosen) = options.selected() {
                *at = chosen;
            }
            panel = panel.child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(muted(&choice.label))
                    .child(options),
            );
        }
        let mut buttons = row().gap(8.0).align_center().child(
            label(title.unwrap_or_default())
                .text_size(13.0)
                .text_color(t.palette.text)
                .truncate()
                .min_width(0.0)
                .grow(1.0),
        );
        if picker.request.filters.len() > 1 {
            let names: Vec<&str> = picker
                .request
                .filters
                .iter()
                .map(|f| f.name.as_str())
                .collect();
            let filter = select_scrolling(
                "files-filter",
                &names,
                &mut picker.filter,
                &mut picker.filter_open,
                8,
            );
            filtered = filter.changed();
            buttons = buttons.child(filter.width(200.0).shrink(0.0));
        }
        let word = match picker.request.pick {
            _ if !picker.request.accept.is_empty() => picker.request.accept.clone(),
            Pick::Open => tr!("Open"),
            Pick::Folder => tr!("Choose this folder"),
            Pick::Save | Pick::SaveAll => tr!("Save"),
        };
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md).id("files-cancel");
        let accept = btn(&word, Variant::Primary, Size::Md)
            .id("files-accept")
            .disabled(!ready);
        if cancel.clicked() {
            self.acts.push(Act::Cancel);
        }
        if ready && (accept.clicked() || entered) && self.dialog.is_none() {
            self.acts.push(Act::Accept);
        }
        if filtered {
            self.arrange(self.tab);
            cx.request_redraw();
        }
        column()
            .shrink(0.0)
            .child(line())
            .child(panel.child(buttons.child(cancel).child(accept)))
    }
}

fn line() -> Element {
    separator().shrink(0.0)
}

fn kv_small(key: &str, value: &str) -> Element {
    row()
        .gap(8.0)
        .shrink(0.0)
        .child(muted(key).text_size(12.0).width(64.0).shrink(0.0))
        .child(label(value).text_size(12.0).min_width(0.0).grow(1.0))
}

/// A line of the properties, with an icon where it helps.
pub(super) fn fact(key: &str, value: &str) -> Element {
    kv_text(key, value)
}

pub(super) fn info(text: &str) -> Element {
    row()
        .gap(8.0)
        .child(ui_icon(UiIcon::Info, 14.0).shrink(0.0))
        .child(muted(text).text_size(12.5).min_width(0.0).grow(1.0))
}
