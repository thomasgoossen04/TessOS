//! The windows as tiles, with the chosen one marked.

use g1::ui::{
    Align, Cx, Element, ElementId, InputEvent, Justify, Key, Shadows, View, Visual, column, div,
    image, label, row,
};
use g1::uic::{card, ornate, tr, ui_icon_styled};
use std::sync::mpsc::Receiver;
use tess_bar::icons::{AppIcon, IconCache};
use tess_ui::Appearance;

use crate::previews::Previews;
use crate::windows::Window;
use crate::{Order, Wake, step};

/// How the tiles are laid out: a few large ones, or more smaller ones.
struct Grid {
    columns: usize,
    rows: usize,
    /// The room for a window's picture.
    picture: (f32, f32),
}

const FEW: Grid = Grid {
    columns: 4,
    rows: 2,
    picture: (254.0, 158.0),
};
const MANY: Grid = Grid {
    columns: 5,
    rows: 3,
    picture: (198.0, 124.0),
};
const PADDING: f32 = 8.0;
/// The height of the title and workspace above a picture.
const NAME: f32 = 34.0;
const GAP: f32 = 8.0;
/// Room for a full page of tiles, their card and its shadow. What the card leaves is transparent.
pub(crate) const SIZE: (u32, u32) = (1268, 676);
const TILES: ElementId = ElementId::new("tess-switch-tiles");

pub(crate) struct Switcher<'a> {
    windows: Vec<Window>,
    selected: usize,
    /// Whether to go to the selected window; `None` until that is decided.
    go: Option<bool>,
    look: Appearance,
    icons: &'a mut IconCache,
    previews: Previews,
    orders: &'a Receiver<Order>,
    wake: &'a Wake,
}

impl<'a> Switcher<'a> {
    pub(crate) fn new(
        windows: Vec<Window>,
        selected: usize,
        look: Appearance,
        icons: &'a mut IconCache,
        previews: Previews,
        orders: &'a Receiver<Order>,
        wake: &'a Wake,
    ) -> Switcher<'a> {
        Switcher {
            windows,
            selected,
            go: None,
            look,
            icons,
            previews,
            orders,
            wake,
        }
    }

    pub(crate) fn chosen(&self) -> Option<&Window> {
        self.windows
            .get(self.selected)
            .filter(|_| self.go == Some(true))
    }

    fn grid(&self) -> &'static Grid {
        if self.windows.len() <= FEW.columns * FEW.rows {
            &FEW
        } else {
            &MANY
        }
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
        let columns = self.grid().columns;
        for press in cx.key_presses() {
            match press.key {
                Key::Escape => self.end(false),
                Key::Enter | Key::Space => self.end(true),
                Key::Tab if press.modifiers.shift => {
                    self.selected = step(Order::Back, self.selected, count);
                }
                Key::Tab | Key::Right => self.selected = step(Order::Next, self.selected, count),
                Key::Left => self.selected = step(Order::Back, self.selected, count),
                Key::Down => self.selected = (self.selected + columns).min(count - 1),
                Key::Up => self.selected = self.selected.saturating_sub(columns),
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
        let icon = self.icons.get(&window.class);
        let icon = |size: f32| match &icon {
            AppIcon::Image(icon) => image(icon).size(size, size).shrink(0.0),
            AppIcon::Glyph(glyph) => ui_icon_styled(*glyph, size * 0.8, text),
        };
        let place = if window.minimized {
            tr!("Minimized")
        } else {
            tr!("Workspace {workspace}", workspace = window.workspace)
        };
        let room = self.grid().picture;
        let picture = match self.previews.get(window) {
            Some(shot) => {
                let (width, height) = (shot.width() as f32, shot.height() as f32);
                let by = (room.0 / width).min(room.1 / height).min(1.0);
                image(shot)
                    .size((width * by).round(), (height * by).round())
                    .rounded(theme.button_radius().min(8.0))
            }
            None => icon(52.0),
        };
        let names = column()
            .min_width(0.0)
            .grow(1.0)
            .child(
                label(window.title.clone())
                    .text_size(12.5)
                    .medium()
                    .text_color(text)
                    .truncate(),
            )
            .child(label(place).text_size(10.5).text_color(muted).truncate());
        let tile = column()
            .id(TILES.child(index as u64))
            .size(
                room.0 + 2.0 * PADDING,
                room.1 + NAME + PADDING + 2.0 * PADDING,
            )
            .shrink(0.0)
            .padding(PADDING)
            .gap(PADDING)
            .rounded(theme.button_radius())
            .child(
                row()
                    .height(NAME)
                    .gap(8.0)
                    .align(Align::Center)
                    .child(icon(24.0))
                    .child(names),
            )
            .child(
                row()
                    .size(room.0, room.1)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(picture.opacity(if window.minimized { 0.6 } else { 1.0 })),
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
        self.previews.poll();
        self.input(cx);

        // The page with the selected window.
        let columns = self.grid().columns;
        let page = columns * self.grid().rows;
        let start = self.selected / page * page;
        let end = (start + page).min(self.windows.len());
        let mut tiles = column().gap(GAP);
        for first in (start..end).step_by(columns) {
            let mut line = row().gap(GAP);
            for index in first..(first + columns).min(end) {
                line = line.child(self.tile(index));
            }
            tiles = tiles.child(line);
        }
        let panel = ornate(|| {
            card()
                .padding(12.0)
                .background(self.look.panel_fill())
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
        let previews = Previews::samples(&samples());
        let mut view = Switcher::new(samples(), 1, look, &mut icons, previews, &orders, &wake);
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
        let previews = Previews::samples(&samples());
        let mut view = Switcher::new(samples(), 0, look, &mut icons, previews, &orders, &wake);
        let mut ui = Ui::new(Theme::default());
        for (key, selected) in [
            (Key::Right, 1),
            (Key::Down, 5),
            (Key::Right, 6),
            (Key::Left, 5),
            (Key::Up, 1),
            (Key::Left, 0),
            (Key::Left, 7),
            (Key::Right, 0),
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
        let previews = Previews::samples(&samples());
        let windows: Vec<Window> = samples().into_iter().cycle().take(20).collect();
        let mut view = Switcher::new(windows, 0, look, &mut icons, previews, &orders, &wake);
        let mut ui = Ui::new(Theme::default());
        frame(&mut ui, &mut view, &[]);
        frame(&mut ui, &mut view, &[]);
        let zoom = SIZE.0 as f32 / ui.draw_list().size.width;
        let last = ui.rect_of(TILES.child(14)).expect("the page's last tile");
        assert!(last.right() * zoom <= SIZE.0 as f32 - 12.0);
        assert!(last.bottom() * zoom <= SIZE.1 as f32 - 12.0);
        assert!(ui.rect_of(TILES.child(15)).is_none());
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
        assert_eq!(view.selected, 14);
        assert!(view.chosen().is_some());
    }
}
