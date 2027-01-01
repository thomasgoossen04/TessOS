//! A top-right layer surface exists only while a panel is visible.

use crate::state::{Notice, Osd, Panel};
use g1::dbus::Value;
use g1::ui::{
    Cx, Element, ElementId, Justify, Shadows, View, Waker, column, label, row, scroll_y, spacer,
};
use g1::uic::{
    Size, Tone, UiIcon, Variant, btn, card, current_theme, ornate, progress_bar, separator,
    switch_toggle, tr, ui_icon, ui_icon_button,
};
use std::sync::{Arc, Condvar, Mutex};
use tess_shell::ThemeWatch;
use tess_ui::Appearance;

#[derive(Default)]
struct Surface {
    panel: Option<Panel>,
    wake: Option<Waker>,
}

#[derive(Default)]
pub(crate) struct Screen {
    surface: Mutex<Surface>,
    ready: Condvar,
}

impl Panel {
    fn size(&self) -> (u32, u32) {
        match self {
            Self::History(..) => (420, 510),
            Self::Popup(_) => (380, 150),
            Self::Display(_) => (340, 96),
        }
    }
}

impl Screen {
    pub(crate) fn publish(&self, panel: Option<Panel>) {
        let mut surface = self.surface.lock().expect("surface");
        surface.panel = panel;
        if let Some(wake) = &surface.wake {
            wake.wake();
        }
        self.ready.notify_one();
    }

    pub(crate) fn run(self: Arc<Self>) -> Result<(), String> {
        loop {
            let size = {
                let surface = self.surface.lock().expect("surface");
                let surface = self
                    .ready
                    .wait_while(surface, |s| s.panel.is_none())
                    .expect("panel");
                surface.panel.as_ref().expect("visible").size()
            };
            let mut view = Overlay {
                screen: self.clone(),
                size,
                theme: ThemeWatch::default(),
                look: Appearance::default(),
            };
            let mut placement = tess_shell::Placement::default();
            placement.set("anchor", "top-right")?;
            placement.set("margin", "16 16")?;
            placement.set("layer", "overlay")?;
            tess_shell::run_with(&mut view, "tess-notifications", size, |window| {
                *window = placement.window("tess-notifications", size);
                window.transparent = true;
            })?;
            self.surface.lock().expect("surface").wake = None;
        }
    }
}

struct Overlay {
    screen: Arc<Screen>,
    size: (u32, u32),
    theme: ThemeWatch,
    look: Appearance,
}

#[cfg(test)]
thread_local! {
    /// What the views asked for. A test must not reach the owner's own service.
    static SENT: std::cell::RefCell<Vec<(&'static str, Vec<Value>)>> = Default::default();
}

#[cfg(test)]
fn send(member: &'static str, args: Vec<Value>) {
    SENT.with_borrow_mut(|sent| sent.push((member, args)));
}

#[cfg(not(test))]
fn send(member: &'static str, args: Vec<Value>) {
    std::thread::spawn(move || {
        if let Err(e) = crate::bus::control(member, &args) {
            eprintln!("tess-notifications: {e}");
        }
    });
}

fn close_button() -> Element {
    ui_icon_button("close", UiIcon::Close, Variant::Ghost, Size::Sm)
}

fn notice(n: &Notice, popup: bool) -> Element {
    let c = current_theme().colors();
    let mut header = row()
        .align_center()
        .gap(8.0)
        .child(ui_icon(UiIcon::Bell, 16.0))
        .child(
            label(if n.app.is_empty() {
                tr!("Notification")
            } else {
                n.app.clone()
            })
            .text_size(12.0)
            .text_color(c.muted)
            .truncate()
            .grow(1.0),
        );
    if popup {
        let close = close_button();
        if close.clicked() {
            send("Dismiss", vec![Value::U32(n.id)]);
        }
        header = header.child(close);
    }
    let id = ElementId::new("notice").child(u64::from(n.id));
    let mut content = column()
        .id(id)
        .interactive()
        .full_width()
        .gap(4.0)
        .child(header)
        .child(
            label(n.summary.clone())
                .medium()
                .text_color(c.text)
                .truncate(),
        );
    if !n.body.is_empty() {
        content = content.child(label(n.body.clone()).text_color(c.muted).text_size(13.0));
    }
    if content.clicked() {
        send("Activate", vec![Value::U32(n.id)]);
    }
    content
}

fn history(items: &[Notice], mut quiet: bool) -> Element {
    let close = close_button();
    if close.clicked() {
        send("History", vec![]);
    }
    let clear = btn(&tr!("Clear"), Variant::Outline, Size::Sm);
    if clear.clicked() {
        send("Clear", vec![]);
    }
    let toggle = switch_toggle(&tr!("Do not disturb"), &mut quiet);
    if toggle.changed() {
        send("Quiet", vec![]);
    }
    let mut list = scroll_y("notifications").grow(1.0).gap(12.0);
    if items.is_empty() {
        list =
            list.child(label(tr!("No notifications")).text_color(current_theme().colors().muted));
    }
    for item in items {
        list = list
            .child(notice(item, false).shrink(0.0))
            .child(separator());
    }
    column()
        .full_size()
        .gap(12.0)
        .child(
            row()
                .align_center()
                .gap(8.0)
                .child(label(tr!("Notifications")).medium().text_size(18.0))
                .child(spacer())
                .child(clear)
                .child(close),
        )
        .child(toggle)
        .child(separator())
        .child(list)
}

fn display(osd: &Osd) -> Element {
    let icon = match osd.kind.as_str() {
        "light" => UiIcon::Sun,
        "volume" => UiIcon::Volume,
        "mute" => UiIcon::Mute,
        "media" => UiIcon::Music,
        _ => UiIcon::Bell,
    };
    let mut content = column()
        .full_size()
        .justify(Justify::Center)
        .gap(10.0)
        .child(
            row()
                .align_center()
                .gap(10.0)
                .child(ui_icon(icon, 20.0))
                .child(label(osd.text.clone()).medium().truncate().grow(1.0)),
        );
    if let Some(level) = osd.percent {
        content = content.child(progress_bar(level as f32 / 100.0, Tone::Neutral));
    }
    content
}

impl View for Overlay {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let panel = {
            let mut surface = self.screen.surface.lock().expect("surface");
            surface.wake = Some(cx.waker());
            surface.panel.clone()
        };
        let Some(panel) = panel.filter(|p| p.size() == self.size) else {
            cx.close();
            return column();
        };
        self.theme.refresh(cx, &mut self.look);
        tess_ui::use_theme(cx, self.look.theme());
        ornate(|| {
            card()
                .full_size()
                .background(self.look.surface_fill())
                .shadows(Shadows::default())
                .padding(14.0)
                .clip()
                .child(match panel {
                    Panel::Popup(n) => notice(&n, true),
                    Panel::History(items, quiet) => history(&items, quiet),
                    Panel::Display(osd) => display(&osd),
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Theme, Ui};

    /// What a click in the middle of `target` asks of the service.
    fn click(panel: Panel, target: ElementId) -> Vec<(&'static str, Vec<Value>)> {
        let size = panel.size();
        let screen = Arc::new(Screen::default());
        screen.publish(Some(panel));
        let mut view = Overlay {
            screen,
            size,
            theme: ThemeWatch::default(),
            look: Appearance::default(),
        };
        let mut ui = Ui::new(Theme::default());
        let viewport = g1::ui::Size::new(size.0 as f32, size.1 as f32);
        ui.frame(&mut view, viewport, 1.0, 0.0);
        let rect = ui.rect_of(target).expect("target");
        let at = g1::ui::Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        SENT.take();
        for event in [
            InputEvent::MouseMoved(at),
            InputEvent::MouseDown(MouseButton::Left),
            InputEvent::MouseUp(MouseButton::Left),
        ] {
            ui.push_event(event);
            ui.frame(&mut view, viewport, 1.0, 0.016);
        }
        SENT.take()
    }

    #[test]
    fn a_click_asks_for_the_notification_and_the_close_button_only_closes() {
        let now = std::time::Instant::now();
        let item = Notice::new(7, "Example", "A message", "Text", false, 0, now);
        let id = vec![Value::U32(7)];
        let notice = ElementId::new("notice").child(7);
        for panel in [
            Panel::Popup(item.clone()),
            Panel::History(vec![item.clone()], false),
        ] {
            assert_eq!(click(panel, notice), [("Activate", id.clone())]);
        }
        let close = ElementId::new("close").child(1);
        assert_eq!(click(Panel::Popup(item), close), [("Dismiss", id)]);
    }

    #[test]
    fn panels_render_and_release_the_surface_when_hidden() {
        let item = Notice::new(
            1,
            "Example",
            "A message",
            "Some text",
            false,
            0,
            std::time::Instant::now(),
        );
        for panel in [
            Panel::Popup(item.clone()),
            Panel::History(vec![item; 50], false),
            Panel::History(vec![], true),
            Panel::Display(Osd {
                kind: "volume".into(),
                text: "Volume  50%".into(),
                percent: Some(50),
            }),
        ] {
            let size = panel.size();
            let screen = Arc::new(Screen::default());
            screen.publish(Some(panel));
            let mut view = Overlay {
                screen: screen.clone(),
                size,
                theme: ThemeWatch::default(),
                look: Appearance::default(),
            };
            let mut ui = Ui::new(Theme::default());
            let viewport = g1::ui::Size::new(size.0 as f32, size.1 as f32);
            ui.frame(&mut view, viewport, 1.0, 0.0);
            assert!(!ui.close_requested());
            if size.1 > 100 {
                let button = ui
                    .rect_of(g1::ui::ElementId::new("close").child(1))
                    .expect("close button");
                assert!(button.x >= 0.0 && button.x + button.width <= viewport.width);
            }
            screen.publish(None);
            ui.frame(&mut view, viewport, 1.0, 0.016);
            assert!(ui.close_requested());
        }
    }
}
