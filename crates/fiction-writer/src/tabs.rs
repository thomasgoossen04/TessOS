//! The open pages and files of the chat as one strip of tabs, and pages shown only to read.

use crate::{
    Place, Writer, document_panel, primary,
    series::{self, page_parts, valid_key},
    sidebar::{ICONS, proposal_name},
};
use g1::doc::{DocumentView, Look};
use g1::ui::{Cx, Edges, Element, ElementId, Visual, column, div, label, row, scroll_x};
use g1::uic::{
    Size, Tone, UiIcon, Variant, badge, current_theme, heading, muted, ui_icon_button,
    ui_icon_muted,
};

const HEIGHT: f32 = 46.;

/// A formatted page, and the text and the state of the series it was made from.
pub(crate) struct Formatted {
    text: String,
    version: u64,
    view: DocumentView,
}

/// Something that is open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tab {
    /// A page of the series, also where the chat shows its copy of it.
    Page(String),
    /// A brief, proposal or other file in the chat's folder.
    File(String),
}

impl Tab {
    fn name(&self) -> &str {
        match self {
            Tab::Page(name) | Tab::File(name) => name,
        }
    }
}

impl Writer {
    /// The page that shows, which is not the edited one while `reading` has another.
    pub(crate) fn open_key(&self) -> &str {
        self.reading.as_deref().unwrap_or(&self.key)
    }

    /// Opens a page, to read only while an AI works on the edited one.
    pub(crate) fn open_page(&mut self, key: String) {
        if key == self.key {
            self.reading = None;
            self.place = Place::Page;
            self.revealed.clear();
        } else if self.job.is_some() {
            self.reading = Some(key);
            self.place = Place::Page;
            self.revealed.clear();
        } else {
            self.select(key);
        }
    }

    fn tab_of(&self, file: &str) -> Tab {
        match file.split_once('/') {
            Some(("Accepted" | "Working", key))
                if valid_key(key) && self.series.as_ref().is_some_and(|s| s.has(key)) =>
            {
                Tab::Page(key.to_owned())
            }
            _ => Tab::File(file.to_owned()),
        }
    }

    /// The tab of what shows.
    pub(crate) fn front_tab(&self) -> Option<Tab> {
        match self.place {
            Place::Page => Some(Tab::Page(self.open_key().to_owned())),
            Place::Chat if self.asked.is_none() => {
                Some(self.tab_of(self.master.as_ref()?.front()?))
            }
            _ => None,
        }
    }

    /// Brings the tabs in line with what is open and what the series still has.
    fn follow_tabs(&mut self) {
        let has = |key: &str| self.series.as_ref().is_some_and(|s| s.has(key));
        if self
            .reading
            .as_ref()
            .is_some_and(|key| *key != self.key && !has(key))
        {
            self.reading = None;
            if self.key.is_empty() && self.place == Place::Page {
                self.place = Place::Home;
            }
        }
        let files = self
            .master
            .as_ref()
            .map_or_else(Vec::new, |m| m.open_files());
        let open: Vec<Tab> = files.iter().map(|file| self.tab_of(file)).collect();
        let mut tabs = std::mem::take(&mut self.tabs);
        tabs.retain(|tab| match tab {
            Tab::Page(key) => *key == self.key || has(key),
            Tab::File(_) => open.contains(tab),
        });
        let front = self.front_tab();
        for tab in open.into_iter().chain(front) {
            if !tab.name().is_empty() && !tabs.contains(&tab) {
                tabs.push(tab);
            }
        }
        self.formatted
            .retain(|key, _| tabs.iter().any(|tab| *tab == Tab::Page(key.clone())));
        self.tabs = tabs;
    }

    /// Keeps the tabs of renamed pages where they are.
    pub(crate) fn rename_tabs(&mut self, renames: &[(String, String)]) {
        let to = |key: &str| {
            let (_, to) = renames.iter().find(|(old, _)| old == key)?;
            Some(to.clone())
        };
        for tab in &mut self.tabs {
            match tab {
                Tab::Page(key) => {
                    if let Some(to) = to(key) {
                        *key = to;
                    }
                }
                Tab::File(file) => {
                    if let Some((folder, key)) = file.split_once('/')
                        && let Some(to) = to(key)
                    {
                        *file = format!("{folder}/{to}");
                    }
                }
            }
        }
        if let Some(to) = self.reading.as_deref().and_then(to) {
            self.reading = Some(to);
        }
    }

    fn open_tab(&mut self, tab: Tab) {
        self.status.clear();
        match tab {
            Tab::Page(key) => self.open_page(key),
            Tab::File(file) => self.show_proposal(&file),
        }
    }

    /// Closes a tab. When it showed, the one beside it opens. Unsaved text is kept.
    fn close_tab(&mut self, at: usize) {
        let was_front = self.front_tab().as_ref() == self.tabs.get(at);
        if was_front && self.place == Place::Page && self.reading.is_none() && !self.remember() {
            return;
        }
        let tab = self.tabs.remove(at);
        if let Some(master) = &mut self.master {
            match &tab {
                Tab::Page(key) => {
                    master.close(&format!("Accepted/{key}"));
                    master.close(&format!("Working/{key}"));
                }
                Tab::File(file) => master.close(file),
            }
        }
        if !was_front {
            return;
        }
        if let Some(next) = self.tabs.get(at.min(self.tabs.len().saturating_sub(1))) {
            self.open_tab(next.clone());
        } else if self.place == Place::Page {
            self.reading = None;
            // The page that an AI works on stays open.
            if self.job.is_none() {
                self.place = Place::Home;
            }
        }
    }

    /// The height that the tabs take from a page.
    pub(crate) fn tabs_height(&self) -> f32 {
        if self.tabs.is_empty() || !matches!(self.place, Place::Page | Place::Chat) {
            0.
        } else {
            HEIGHT
        }
    }

    /// The strip of tabs above a page and the chat.
    pub(crate) fn tab_strip(&mut self, cx: &mut Cx) -> Option<Element> {
        self.series.as_ref()?;
        self.follow_tabs();
        if self.tabs_height() == 0. {
            return None;
        }
        let theme = current_theme();
        let front = self.front_tab();
        let (mut open, mut close) = (None, None);
        // The scrollbar gets the space below the tabs.
        let mut strip = scroll_x("open-tabs")
            .full_width()
            .height(HEIGHT)
            .shrink(0.)
            .gap(4.)
            .padding_edges(Edges {
                left: 12.,
                top: 6.,
                right: 12.,
                bottom: 10.,
            })
            .background(theme.surface_fill());
        for (at, tab) in self.tabs.iter().enumerate() {
            let name = tab.name();
            let active = front.as_ref() == Some(tab);
            let (icon, title, kind) = match tab {
                Tab::Page(key) => {
                    let (mode, _, title) = page_parts(key).unwrap_or((0, "", key));
                    let unsaved = self
                        .series
                        .as_ref()
                        .is_some_and(|s| s.drafts.contains_key(key))
                        || *key == self.key && self.dirty();
                    let kind = if unsaved { "Unsaved" } else { "" };
                    (ICONS[mode], title.to_owned(), kind)
                }
                Tab::File(file) => {
                    let (title, kind) = proposal_name(file);
                    (UiIcon::Sparkles, title, kind)
                }
            };
            let prefix = match tab {
                Tab::Page(_) => "tab",
                Tab::File(_) => "file-tab",
            };
            let x = format!("close-{prefix}-{name}");
            let x = ui_icon_button(&x, UiIcon::Close, Variant::Ghost, Size::Sm)
                .id(ElementId::new(&x))
                .size(20., 20.);
            let working = self.job.is_some() && *tab == Tab::Page(self.key.clone());
            let fill = if active {
                theme.palette.field
            } else {
                theme.palette.field.with_alpha(0.)
            };
            let item = row()
                .id(ElementId::new(&format!("{prefix}-{name}")))
                .height(30.)
                .max_width(260.)
                .shrink(0.)
                .gap(6.)
                .padding_xy(9., 0.)
                .align_center()
                .rounded(theme.style.radius.min(8.))
                .background(fill)
                .hover(Visual::background(theme.palette.field))
                .focusable()
                .child(ui_icon_muted(icon, 13.))
                .child(label(title).text_size(13.).truncate())
                .children((!kind.is_empty()).then(|| muted(kind).text_size(11.).shrink(0.)))
                .child(if working {
                    div().size(4., 20.)
                } else {
                    x.clone().shrink(0.)
                });
            if !working && x.clicked() {
                close = Some(at);
            } else if item.clicked() {
                open = Some(tab.clone());
            }
            strip = strip.child(item);
        }
        self.scroll_to_tab(cx, front);
        if let Some(at) = close {
            self.close_tab(at);
            cx.request_redraw();
        } else if let Some(tab) = open {
            self.open_tab(tab);
            cx.request_redraw();
        }
        Some(strip)
    }

    /// Scrolls to the tab of what shows, once each time something else does.
    fn scroll_to_tab(&mut self, cx: &mut Cx, front: Option<Tab>) {
        if self.front != front {
            self.front = front;
            self.scroll_to_front = true;
            cx.request_redraw();
            return;
        }
        let id = match &self.front {
            Some(Tab::Page(key)) => format!("tab-{key}"),
            Some(Tab::File(file)) => format!("file-tab-{file}"),
            None => return,
        };
        if self.scroll_to_front
            && let Some(strip) = cx.rect_of("open-tabs")
            && let Some(tab) = cx.rect_of(&*id)
        {
            self.scroll_to_front = false;
            let (left, right) = (strip.x + 12., strip.x + strip.width - 12.);
            let by = if tab.x < left {
                tab.x - left
            } else {
                (tab.x + tab.width - right).max(0.)
            };
            if by != 0. {
                let offset = cx.scroll_offset("open-tabs");
                cx.set_scroll_offset("open-tabs", offset + by);
                cx.request_redraw();
            }
        }
    }

    /// A page with its Markdown formatted, scrolled to where it was for as long as its tab is open.
    pub(crate) fn formatted(&mut self, cx: &mut Cx, key: &str, text: &str, height: f32) -> Element {
        let version = self.book.version();
        let root = self.series.as_ref().map(|series| series.root.clone());
        let root = root.unwrap_or_default();
        let document = || crate::gallery::document(&root, key, text);
        let shown = self.formatted.entry(key.to_owned()).or_insert_with(|| {
            let mut view = DocumentView::new(document());
            view.look = Look::Reader;
            Formatted {
                text: text.to_owned(),
                version,
                view,
            }
        });
        if shown.text != text || shown.version != version {
            text.clone_into(&mut shown.text);
            shown.version = version;
            shown.view.update_document(document());
        }
        document_panel("formatted", height).child(shown.view.view(cx, "formatted-page"))
    }

    /// A page beside the one that an AI works on, to read only.
    pub(crate) fn reading(&mut self, cx: &mut Cx, key: String) -> Element {
        let text = self.series.as_ref().and_then(|s| {
            let draft = s.drafts.get(&key).map(|draft| &draft.text);
            draft.or_else(|| s.pages.get(&key)).cloned()
        });
        let text = text.unwrap_or_default();
        let (mode, story, title) = page_parts(&key).unwrap_or_default();
        let edit = primary("Edit").id("edit-page").disabled(self.job.is_some());
        let header = row()
            .gap(8.)
            .align_center()
            .child(
                column()
                    .grow(1.)
                    .gap(2.)
                    .child(heading(title, 2).truncate())
                    .child(
                        row()
                            .gap(8.)
                            .align_center()
                            .child(muted(&series::place(mode, story)).truncate())
                            .child(badge("Read only", Tone::Neutral)),
                    ),
            )
            .child(edit.clone());
        let around = 176. + self.tabs_height() + self.notice_height();
        let height = (cx.viewport().height - around).max(240.);
        let page = self.formatted(cx, &key, &text, height);
        let about = if self.job.is_some() {
            "You can edit this page once the AI is done."
        } else {
            "The AI is done. Choose Edit to change this page."
        };
        if edit.clicked() {
            self.select(key);
            cx.request_redraw();
        }
        column()
            .padding(20.)
            .gap(12.)
            .child(header)
            .child(page)
            .child(
                row()
                    .height(30.)
                    .align_center()
                    .child(muted(about).text_size(12.)),
            )
    }
}
