//! The list of what was copied, with its search field.

use g1::ui::{
    Align, Cx, Element, ElementId, Key, Shadows, TextField, View, Visual, column, image, label,
    row, scroll_y, spacer,
};
use g1::uic::{
    Size, UiIcon, Variant, btn, card, empty_state, kbd, muted, ornate, search_input, separator, tr,
    ui_icon_button, ui_icon_styled,
};
use std::sync::mpsc::Sender;
use tess_ui::Appearance;

use crate::history::{Entry, History, Kind};

pub(crate) const SIZE: (u32, u32) = (520, 600);
const LIST: ElementId = ElementId::new("tess-clipboard-list");
/// The height a picture is shown at.
const PICTURE: f32 = 90.0;

pub(crate) struct Panel {
    history: History,
    /// Requests to the process that keeps the history.
    requests: Sender<String>,
    look: Appearance,
    query: TextField,
    /// The id of the selected entry, which it keeps while others come in above it.
    selected: Option<u64>,
    /// The selection moved by a key, so it has to be in sight.
    reveal: bool,
    chosen: Option<(u64, bool)>,
}

impl Panel {
    pub(crate) fn new(history: History, requests: Sender<String>, look: Appearance) -> Panel {
        Panel {
            history,
            requests,
            look,
            query: TextField::default(),
            selected: None,
            reveal: false,
            chosen: None,
        }
    }

    /// The id of the entry to put on the clipboard, and whether to paste it.
    pub(crate) fn chosen(&self) -> Option<(u64, bool)> {
        self.chosen
    }

    fn keys(&mut self, cx: &mut Cx, entries: &[Entry]) {
        let at = |selected: Option<u64>| entries.iter().position(|e| Some(e.id) == selected);
        for press in cx.key_presses() {
            let now = at(self.selected).unwrap_or(0);
            let next = match press.key {
                Key::Escape => {
                    cx.close();
                    return;
                }
                Key::Enter => {
                    let paste = !press.modifiers.shift;
                    self.chosen = entries.get(now).map(|e| (e.id, paste));
                    cx.close();
                    return;
                }
                Key::Delete if self.query.text.is_empty() => {
                    if let Some(entry) = entries.get(now) {
                        self.delete(entries, entry.id);
                    }
                    return;
                }
                Key::Down => now + 1,
                Key::Up => now.saturating_sub(1),
                Key::PageDown => now + 5,
                Key::PageUp => now.saturating_sub(5),
                _ => continue,
            };
            let next = next.min(entries.len().saturating_sub(1));
            self.selected = entries.get(next).map(|e| e.id);
            self.reveal = true;
        }
    }

    /// Deletes an entry; a selected one gives the selection to its neighbour.
    fn delete(&mut self, entries: &[Entry], id: u64) {
        if self.selected == Some(id)
            && let Some(at) = entries.iter().position(|e| e.id == id)
        {
            let near = entries
                .get(at + 1)
                .or_else(|| entries.get(at.checked_sub(1)?));
            self.selected = near.map(|e| e.id);
        }
        self.history.remove(id);
        let _ = self.requests.send(format!("remove {id}"));
    }

    fn entry(&mut self, cx: &mut Cx, entries: &[Entry], entry: &Entry) -> Element {
        let theme = self.look.theme();
        let p = theme.palette;
        let selected = self.selected == Some(entry.id);
        let (text, faint) = if selected {
            (p.on_accent, p.on_accent.with_alpha(0.8))
        } else {
            (p.text, p.muted)
        };
        let icon = match entry.kind {
            Kind::Text => UiIcon::FileText,
            Kind::Files => UiIcon::File,
            Kind::Picture(..) => UiIcon::Image,
        };
        let content = match &entry.kind {
            Kind::Picture(Some(small), _) => {
                let (w, h) = (small.width() as f32, small.height() as f32);
                let fit = (PICTURE / h).min(380.0 / w).min(1.0);
                column()
                    .gap(4.0)
                    .child(image(small).size(w * fit, h * fit).rounded(4.0))
                    .child(
                        label(entry.preview.clone())
                            .text_size(11.0)
                            .text_color(faint),
                    )
            }
            _ => {
                let lines = entry.preview.lines().map(|line| {
                    label(line)
                        .full_width()
                        .text_size(13.0)
                        .text_color(text)
                        .truncate()
                });
                column().gap(1.0).children(lines)
            }
        };
        let row_id = LIST.child(entry.id);
        let mut line = row()
            .id(row_id)
            .full_width()
            .shrink(0.0)
            .align(Align::Center)
            .gap(10.0)
            .padding_xy(10.0, 8.0)
            .rounded(theme.button_radius())
            .child(ui_icon_styled(icon, 15.0, faint).shrink(0.0))
            .child(content.grow(1.0).min_width(0.0));
        let delete_id = format!("delete-{}", entry.id);
        // Only where the mouse is, so the list stays calm. Its row counts as pointed at with it.
        let pointed = cx
            .rect_of(row_id)
            .is_some_and(|r| r.contains(cx.mouse_position()));
        if pointed {
            let delete = ui_icon_button(&delete_id, UiIcon::Trash, Variant::Ghost, Size::Sm);
            if delete.clicked() {
                self.delete(entries, entry.id);
            }
            line = line.child(delete);
        }
        let line = if selected {
            line.background(p.accent).interactive()
        } else {
            line.hover(Visual::background(theme.control_fill()))
        };
        if line.clicked() {
            self.chosen = Some((entry.id, true));
            cx.close();
        }
        line
    }

    /// Scrolls so that the selected entry is in sight.
    fn scroll(&mut self, cx: &mut Cx) {
        if !std::mem::take(&mut self.reveal) {
            return;
        }
        let row = self.selected.and_then(|id| cx.rect_of(LIST.child(id)));
        let (Some(list), Some(row)) = (cx.rect_of(LIST), row) else {
            return;
        };
        let offset = cx.scroll_offset(LIST);
        if row.y < list.y {
            cx.set_scroll_offset(LIST, offset - (list.y - row.y));
        } else if row.bottom() > list.bottom() {
            cx.set_scroll_offset(LIST, offset + row.bottom() - list.bottom());
        }
    }
}

impl View for Panel {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        cx.focus(self.query.id());

        let mut entries = self.history.find(&self.query.text);
        self.keys(cx, &entries);
        let before = self.query.text.clone();
        self.query.placeholder = tr!("Search what you copied");
        let search = ornate(|| search_input("search", &mut self.query, "Esc"));
        if self.query.text != before {
            self.selected = None;
            cx.set_scroll_offset(LIST, 0.0);
        }
        entries.clear();
        entries.extend(self.history.find(&self.query.text));
        if !entries.iter().any(|e| Some(e.id) == self.selected) {
            self.selected = entries.first().map(|e| e.id);
        }
        self.scroll(cx);

        let empty = self.history.is_empty();
        let list = if entries.is_empty() {
            let (title, text) = if empty {
                (
                    tr!("Nothing copied"),
                    tr!("Text, pictures and files you copy show up here."),
                )
            } else {
                (
                    tr!("Nothing found"),
                    tr!("Nothing you copied has these words."),
                )
            };
            column()
                .grow(1.0)
                .justify_center()
                .child(empty_state(&title, &text, None))
        } else {
            let mut list = scroll_y(LIST).grow(1.0).min_height(0.0).gap(2.0);
            for entry in &entries {
                list = list.child(self.entry(cx, &entries, entry));
            }
            list
        };

        let hint = |keys: &str, does: &str| {
            row()
                .gap(5.0)
                .align_center()
                .child(kbd(keys))
                .child(muted(does).text_size(11.0).nowrap())
        };
        let mut footer = row()
            .shrink(0.0)
            .gap(12.0)
            .align_center()
            .child(hint("↵", &tr!("Paste")))
            .child(hint("Shift+↵", &tr!("Copy")))
            .child(hint("Del", &tr!("Delete")))
            .child(spacer());
        let clear = btn(&tr!("Clear all"), Variant::Ghost, Size::Sm).disabled(empty);
        if clear.clicked() {
            self.history.clear();
            let _ = self.requests.send("clear".into());
            cx.request_redraw();
        }
        footer = footer.child(clear);

        ornate(|| {
            card()
                .full_size()
                .background(self.look.panel_fill())
                .shadows(Shadows::default())
                .gap(8.0)
                .child(search)
                .child(separator())
                .child(list)
                .child(separator())
                .child(footer)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::samples;
    use g1::ui::{InputEvent, MouseButton, Point, Theme, Ui};
    use std::sync::mpsc::{Receiver, channel};

    struct Screen {
        ui: Ui,
        panel: Panel,
        requests: Receiver<String>,
    }

    impl Screen {
        fn new(history: History) -> Screen {
            let (send, requests) = channel();
            let mut screen = Screen {
                ui: Ui::new(Theme::default()),
                panel: Panel::new(history, send, Appearance::default()),
                requests,
            };
            screen.frame(&[]);
            screen.frame(&[]);
            screen
        }

        fn frame(&mut self, events: &[InputEvent]) {
            for event in events {
                self.ui.push_event(event.clone());
            }
            let size = g1::ui::Size::new(SIZE.0 as f32, SIZE.1 as f32);
            self.ui.frame(&mut self.panel, size, 1.0, 1.0 / 60.0);
        }

        fn press(&mut self, keys: &[Key]) {
            for key in keys {
                self.frame(&[InputEvent::KeyDown {
                    key: *key,
                    repeat: false,
                }]);
            }
            for key in keys {
                self.frame(&[InputEvent::KeyUp(*key)]);
            }
        }

        fn chosen(&self) -> Option<(String, bool)> {
            assert!(self.ui.close_requested());
            let (id, paste) = self.panel.chosen()?;
            Some((self.panel.history.get(id)?.preview, paste))
        }
    }

    #[test]
    fn enter_pastes_and_shift_enter_copies() {
        let mut screen = Screen::new(samples());
        screen.press(&[Key::Enter]);
        let meet = "Meet at the station at half past nine".to_owned();
        assert_eq!(screen.chosen(), Some((meet, true)));

        let mut screen = Screen::new(samples());
        screen.press(&[Key::Down]);
        screen.press(&[Key::Shift, Key::Enter]);
        assert_eq!(screen.chosen(), Some(("Picture, 1920 × 960".into(), false)));

        let mut screen = Screen::new(samples());
        screen.press(&[Key::Escape]);
        assert_eq!(screen.chosen(), None);
    }

    #[test]
    fn typing_searches_and_enter_takes_the_first() {
        let mut screen = Screen::new(samples());
        screen.press(&[Key::Down]);
        screen.frame(&[InputEvent::Text("btrfs".into())]);
        screen.press(&[Key::Enter]);
        let link = "https://wiki.archlinux.org/title/Btrfs".to_owned();
        assert_eq!(screen.chosen(), Some((link, true)));
    }

    #[test]
    fn delete_goes_on_to_the_next() {
        let mut screen = Screen::new(samples());
        screen.press(&[Key::Down]);
        let id = screen.panel.selected.expect("a selection");
        screen.press(&[Key::Delete]);
        assert_eq!(screen.requests.try_recv(), Ok(format!("remove {id}")));
        assert_eq!(screen.panel.history.find("").len(), 4);
        screen.press(&[Key::Enter]);
        assert_eq!(
            screen.chosen(),
            Some(("Holiday plan.odt\nmap.pdf".into(), true))
        );
    }

    #[test]
    fn the_selection_stays_in_sight() {
        let mut history = History::default();
        for i in 0..60 {
            history.add(Kind::Text, "text/plain", format!("entry {i}").into());
        }
        let mut screen = Screen::new(history);
        for _ in 0..40 {
            screen.press(&[Key::Down]);
        }
        screen.frame(&[]);
        let selected = screen.panel.selected.expect("a selection");
        let row = screen.ui.rect_of(LIST.child(selected)).expect("its row");
        let list = screen.ui.rect_of(LIST).expect("the list");
        assert!(row.y >= list.y - 1.0 && row.bottom() <= list.bottom() + 1.0);
    }

    #[test]
    fn a_click_pastes_and_the_bin_deletes() {
        let mut screen = Screen::new(samples());
        let zoom = SIZE.0 as f32 / screen.ui.draw_list().size.width;
        let id = screen.panel.history.find("btrfs")[0].id;
        let row = screen.ui.rect_of(LIST.child(id)).expect("a row");
        let click = |screen: &mut Screen, x: f32| {
            let at = Point::new(x * zoom, (row.y + row.height / 2.0) * zoom);
            screen.frame(&[InputEvent::MouseMoved(at)]);
            screen.frame(&[]);
            screen.frame(&[InputEvent::MouseDown(MouseButton::Left)]);
            screen.frame(&[InputEvent::MouseUp(MouseButton::Left)]);
        };
        click(&mut screen, row.right() - 22.0);
        assert!(!screen.ui.close_requested());
        assert_eq!(screen.panel.history.find("").len(), 4);

        let mut screen = Screen::new(samples());
        click(&mut screen, row.x + 60.0);
        assert!(
            screen
                .chosen()
                .is_some_and(|(text, _)| text.contains("Btrfs"))
        );
    }
}
