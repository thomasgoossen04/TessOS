//! The windows as tiles, with the chosen one marked.

use g1::ui::{
    Align, Cx, Element, ElementId, InputEvent, Justify, Key, Shadows, View, Visual, column, div,
    image, label, row,
};
use g1::uic::{card, ornate, ui_icon_styled};
use std::sync::mpsc::Receiver;
use tess_bar::icons::{AppIcon, IconCache};
use tess_ui::Appearance;

use crate::windows::Window;
use crate::{Order, Wake, step};

const COLUMNS: usize = 6;
const ROWS: usize = 3;
const TILE: (f32, f32) = (150.0, 116.0);
const GAP: f32 = 8.0;
/// Room for a full page of tiles, their card and its shadow. What the card leaves is transparent.
pub(crate) const SIZE: (u32, u32) = (1120, 520);
const TILES: ElementId = ElementId::new("tess-switch-tiles");

pub(crate) struct Switcher<'a> {
    windows: Vec<Window>,
    selected: usize,
    /// Whether to go to the selected window; `None` until that is decided.
    go: Option<bool>,
    look: Appearance,
    icons: &'a mut IconCache,
    orders: &'a Receiver<Order>,
    wake: &'a Wake,
}

impl<'a> Switcher<'a> {
    pub(crate) fn new(
        windows: Vec<Window>,
        selected: usize,
        look: Appearance,
        icons: &'a mut IconCache,
        orders: &'a Receiver<Order>,
        wake: &'a Wake,
    ) -> Switcher<'a> {
        Switcher {
            windows,
            selected,
            go: None,
            look,
            icons,
            orders,
            wake,
        }
    }

    pub(crate) fn chosen(&self) -> Option<&Window> {
        self.windows
            .get(self.selected)
            .filter(|_| self.go == Some(true))
    }

    fn end(&mut self, go: bool) {
        self.go.get_or_insert(go);
    }

    fn input(&mut self, cx: &Cx) {
        while let Ok(order) = self.orders.try_recv() {
            if self.go.is_none() {
                self.selected = step(order, self.selected, self.windows.len());
            }
            if order == Order::Done {
                self.end(true);
            }
        }
        let count = self.windows.len();
        for press in cx.key_presses() {
            match press.key {
                Key::Escape => self.end(false),
                Key::Enter | Key::Space => self.end(true),
                Key::Tab if press.modifiers.shift => {
                    self.selected = step(Order::Back, self.selected, count);
                }
                Key::Tab | Key::Right => self.selected = step(Order::Next, self.selected, count),
                Key::Left => self.selected = step(Order::Back, self.selected, count),
                Key::Down => self.selected = (self.selected + COLUMNS).min(count - 1),
                Key::Up => self.selected = self.selected.saturating_sub(COLUMNS),
                _ => {}
            }
        }
        // Hyprland's shortcut says so too, but an owner's config can be without it.
        let let_go = |e: &InputEvent| matches!(e, InputEvent::KeyUp(Key::Alt | Key::Meta));
        if cx.events().iter().any(let_go) {
            self.end(true);
        }
    }

    fn tile(&mut self, index: usize) -> Element {
        let theme = self.look.theme();
        let p = theme.palette;
        let window = &self.windows[index];
        let selected = index == self.selected;
        let (text, muted) = if selected {
            (p.on_accent, p.on_accent.with_alpha(0.8))
        } else {
            (p.text, p.muted)
        };
        let icon = match self.icons.get(&window.class) {
            AppIcon::Image(icon) => image(&icon).size(44.0, 44.0),
            AppIcon::Glyph(glyph) => ui_icon_styled(glyph, 36.0, text),
        };
        let place = if window.minimized {
            "Minimized".to_owned()
        } else {
            format!("Workspace {}", window.workspace)
        };
        let tile = column()
            .id(TILES.child(index as u64))
            .size(TILE.0, TILE.1)
            .shrink(0.0)
            .padding(10.0)
            .gap(5.0)
            .align(Align::Center)
            .justify(Justify::Center)
            .rounded(theme.button_radius())
            .child(
                div()
                    .height(46.0)
                    .justify_center()
                    .child(icon.opacity(if window.minimized { 0.6 } else { 1.0 })),
            )
            .child(
                label(window.title.clone())
                    .max_width(TILE.0 - 20.0)
                    .text_size(12.5)
                    .medium()
                    .text_color(text)
                    .truncate(),
            )
            .child(
                label(place)
                    .max_width(TILE.0 - 20.0)
                    .text_size(10.5)
                    .text_color(muted)
                    .truncate(),
            );
        let tile = if selected {
            tile.background(p.accent).interactive()
        } else {
            tile.hover(Visual::background(theme.control_fill()))
        };
        if tile.clicked() {
            self.selected = index;
            self.end(true);
        }
        tile
    }
}

impl View for Switcher<'_> {
    fn render(&mut self, cx: &mut Cx) -> Element {
        *self.wake.lock() = cx.waker();
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        self.icons.poll();
        self.input(cx);

        // The page with the selected window.
        let page = COLUMNS * ROWS;
        let start = self.selected / page * page;
        let end = (start + page).min(self.windows.len());
        let mut tiles = column().gap(GAP);
        for first in (start..end).step_by(COLUMNS) {
            let mut line = row().gap(GAP);
            for index in first..(first + COLUMNS).min(end) {
                line = line.child(self.tile(index));
            }
            tiles = tiles.child(line);
        }
        let fill = theme.surface_fill();
        let panel = ornate(|| {
            card()
                .padding(12.0)
                .background(fill.with_alpha(fill.a.max(0.86)))
                .shadows(Shadows::default())
                .child(tiles)
        });
        if self.go.is_some() {
            cx.close();
        }
        div()
            .full_size()
            .align_center()
            .justify_center()
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::samples;
    use g1::ui::{MouseButton, Point, Size, Theme, Ui};
    use std::sync::mpsc::channel;

    fn frame(ui: &mut Ui, view: &mut Switcher, events: &[InputEvent]) {
        for event in events {
            ui.push_event(event.clone());
        }
        ui.frame(
            view,
            Size::new(SIZE.0 as f32, SIZE.1 as f32),
            1.0,
            1.0 / 60.0,
        );
    }

    fn down(key: Key) -> InputEvent {
        InputEvent::KeyDown { key, repeat: false }
    }

    #[test]
    fn orders_move_on_and_letting_go_chooses() {
        let (send, orders) = channel();
        let (mut icons, wake) = (IconCache::default(), Wake::default());
        let look = Appearance::default();
        let mut view = Switcher::new(samples(), 1, look, &mut icons, &orders, &wake);
        let mut ui = Ui::new(Theme::default());
        for order in [Order::Next, Order::Next, Order::Back] {
            send.send(order).expect("open");
        }
        frame(&mut ui, &mut view, &[]);
        assert!(!ui.close_requested() && view.chosen().is_none());
        send.send(Order::Done).expect("open");
        frame(&mut ui, &mut view, &[]);
        assert!(ui.close_requested());
        assert_eq!(view.chosen(), samples().get(2));
    }

    #[test]
    fn keys_move_and_escape_stays() {
        let (_send, orders) = channel();
        let (mut icons, wake) = (IconCache::default(), Wake::default());
        let look = Appearance::default();
        let mut view = Switcher::new(samples(), 0, look, &mut icons, &orders, &wake);
        let mut ui = Ui::new(Theme::default());
        for (key, selected) in [
            (Key::Right, 1),
            (Key::Down, 7),
            (Key::Right, 0),
            (Key::Left, 7),
            (Key::Up, 1),
        ] {
            frame(&mut ui, &mut view, &[down(key)]);
            assert_eq!(view.selected, selected, "{key:?}");
        }
        frame(&mut ui, &mut view, &[down(Key::Escape)]);
        assert!(ui.close_requested() && view.chosen().is_none());
    }

    #[test]
    fn a_click_chooses_and_a_full_page_fits() {
        let (_send, orders) = channel();
        let (mut icons, wake) = (IconCache::default(), Wake::default());
        let look = Appearance::default();
        let windows: Vec<Window> = samples().into_iter().cycle().take(20).collect();
        let mut view = Switcher::new(windows, 0, look, &mut icons, &orders, &wake);
        let mut ui = Ui::new(Theme::default());
        frame(&mut ui, &mut view, &[]);
        frame(&mut ui, &mut view, &[]);
        let zoom = SIZE.0 as f32 / ui.draw_list().size.width;
        let last = ui.rect_of(TILES.child(17)).expect("the page's last tile");
        assert!(last.right() * zoom <= SIZE.0 as f32 - 12.0);
        assert!(last.bottom() * zoom <= SIZE.1 as f32 - 12.0);
        assert!(ui.rect_of(TILES.child(18)).is_none());
        let at = Point::new(
            (last.x + last.width / 2.0) * zoom,
            (last.y + last.height / 2.0) * zoom,
        );
        frame(&mut ui, &mut view, &[InputEvent::MouseMoved(at)]);
        frame(
            &mut ui,
            &mut view,
            &[InputEvent::MouseDown(MouseButton::Left)],
        );
        frame(
            &mut ui,
            &mut view,
            &[InputEvent::MouseUp(MouseButton::Left)],
        );
        assert_eq!(view.selected, 17);
        assert!(view.chosen().is_some());
    }
}
