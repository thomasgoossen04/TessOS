//! The story chat pinned left of the overview, the pages and the book.

use crate::{Place, Writer, button, series::page_parts};
use g1::ui::{Cx, Element, column, row, spacer};
use g1::uic::{Size, Variant, btn, heading, resizable_split, segmented};
use std::{fs, io, path::Path};

/// The file in the app's folder that is there while the chat is pinned.
const FILE: &str = ".pinned-chat";

pub(crate) fn load(store: &Path) -> bool {
    store.join(FILE).exists()
}

fn keep(store: &Path, pinned: bool) -> io::Result<()> {
    if pinned {
        fs::create_dir_all(store)?;
        fs::write(store.join(FILE), "")
    } else {
        match fs::remove_file(store.join(FILE)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// The button that pins the chat or lets it go.
pub(crate) fn pin_button(pinned: bool) -> Element {
    let text = if pinned { "Unpin" } else { "Pin beside pages" };
    btn(text, Variant::Outline, Size::Sm).id("chat-pin")
}

impl Writer {
    /// Whether the chat shows beside what is open.
    pub(crate) fn chat_beside(&self) -> bool {
        self.pinned
            && self.place != Place::Chat
            && self.master.as_ref().is_some_and(|m| m.terminal.is_some())
    }

    pub(crate) fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        self.ask_beside = false;
        if let Err(e) = keep(&self.store, self.pinned) {
            self.fail(format!("Cannot remember the pin: {e}"));
        }
    }

    /// The width of what is left of the pinned chat.
    pub(crate) fn page_width(&self, cx: &Cx) -> f32 {
        (cx.viewport().width - 272.) * (1. - self.share())
    }

    /// The chat's share of the width, the same as beside its own pages.
    fn share(&self) -> f32 {
        self.master.as_ref().map_or(0.5, |m| m.ratio)
    }

    /// The open page with the chat on its left, where the chat's own view has it too.
    pub(crate) fn with_chat(&mut self, cx: &mut Cx, page: Element) -> Element {
        let mode = page_parts(&self.key)
            .filter(|_| self.place == Place::Page && self.reading.is_none())
            .map(|(mode, ..)| mode);
        let asks = !self.wants.is_empty() || self.script_waits();
        let full = button(if asks { "Answer the AI" } else { "Full view" }).id("chat-full");
        let pin = pin_button(true);
        let mut head = row().gap(8.).align_center();
        head = match mode {
            Some(_) => {
                let tabs = segmented(
                    "beside-tabs",
                    &["Story chat", "Ask the AI"],
                    usize::from(self.ask_beside),
                );
                if let Some(i) = tabs.selected() {
                    self.ask_beside = i == 1;
                    cx.request_redraw();
                }
                head.child(tabs)
            }
            None => head.child(heading("Story chat", 3)),
        };
        head = head.child(spacer()).child(full.clone()).child(pin.clone());
        let width = (cx.viewport().width - 272.) * self.share() - 24.;
        let height =
            (cx.viewport().height - 72. - self.tabs_height() - self.notice_height()).max(240.);
        let body = match mode {
            Some(mode) if self.ask_beside => self.assistant(cx, mode, height, width.max(240.)),
            _ => match self.master.as_mut().and_then(|m| m.terminal.as_mut()) {
                Some(terminal) => terminal.view(cx, "master-terminal"),
                None => column(),
            },
        };
        if full.clicked() {
            self.status.clear();
            self.place = Place::Chat;
            cx.request_redraw();
        } else if pin.clicked() {
            self.toggle_pin();
            cx.request_redraw();
        }
        let side = column()
            .padding(12.)
            .gap(10.)
            .child(head)
            .child(body.grow(1.));
        let mut share = self.share();
        let split = resizable_split("beside-split", &mut share, false, side, page);
        if let Some(master) = &mut self.master {
            master.ratio = share;
        }
        split.grow(1.)
    }
}
