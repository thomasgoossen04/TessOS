//! What covers one monitor: its frozen picture, the area picked on it and the toolbars. The
//! monitors are windows on threads of their own that agree through [`Shared`].

use g1::Mutex;
use g1::ui::{
    Align, Color, Cursor, Cx, DrawCommand, Element, InputEvent, Key, OverlayOptions, Point, Rect,
    Side, Size, View, Waker, canvas, div, label, row,
};
use g1::uic::{
    self, UiIcon, Variant, btn, card, muted, ornate, segmented, tooltip, tr, ui_icon_button,
};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use tess_ui::Appearance;

use crate::capture::Shot;
use crate::marks::{COLORS, Mark, Tool, between};
use crate::output::Job;

/// What a press on the frozen screen picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Area,
    Window,
    Screen,
}

const MODES: [Mode; 3] = [Mode::Area, Mode::Window, Mode::Screen];

impl Mode {
    fn label(self) -> String {
        match self {
            Mode::Area => tr!("Area"),
            Mode::Window => tr!("Window"),
            Mode::Screen => tr!("Screen"),
        }
    }
}

fn tool_label(tool: Tool) -> String {
    match tool {
        Tool::Pen => tr!("Pen"),
        Tool::Highlighter => tr!("Highlighter"),
        Tool::Arrow => tr!("Arrow"),
        Tool::Box => tr!("Box"),
        Tool::Cover => tr!("Cover up"),
    }
}

/// A drag shorter than this, in logical pixels, is a slip.
const SMALLEST: f32 = 4.0;
const DIM: f32 = 0.45;

#[derive(Debug, Clone, Copy)]
struct State {
    mode: Mode,
    /// The monitor the mouse is on.
    pointed: Option<usize>,
    /// The monitor that has the picked area.
    owner: Option<usize>,
    /// The owner has to copy and close.
    finish: bool,
    copied: bool,
    closed: bool,
}

pub(crate) struct Shared {
    state: Mutex<State>,
    wakers: Mutex<Vec<Waker>>,
    jobs: Mutex<Option<Sender<Job>>>,
}

impl Shared {
    pub(crate) fn new(jobs: Sender<Job>) -> Shared {
        Shared {
            state: Mutex::new(State {
                mode: Mode::Area,
                pointed: None,
                owner: None,
                finish: false,
                copied: false,
                closed: false,
            }),
            wakers: Mutex::new(Vec::new()),
            jobs: Mutex::new(Some(jobs)),
        }
    }

    fn state(&self) -> State {
        *self.state.lock()
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock());
        for waker in self.wakers.lock().iter() {
            waker.wake();
        }
    }

    /// Frees the screen.
    pub(crate) fn close(&self) {
        self.change(|s| s.closed = true);
    }

    pub(crate) fn copied(&self) {
        self.change(|s| s.copied = true);
    }

    /// Lets the worker end after the jobs it has.
    pub(crate) fn finish_jobs(&self) {
        *self.jobs.lock() = None;
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &*self.jobs.lock() {
            let _ = jobs.send(job);
        }
    }

    /// Makes the monitor `index` the one with the picked area, unless another was quicker.
    fn claim(&self, index: usize) -> bool {
        let mut claimed = false;
        self.change(|s| {
            claimed = s.owner.is_none();
            if claimed {
                s.owner = Some(index);
                s.copied = false;
            }
        });
        claimed
    }
}

pub(crate) struct Overlay {
    index: usize,
    shot: Shot,
    look: Appearance,
    shared: Arc<Shared>,
    registered: bool,
    area: Option<Rect>,
    marks: Vec<Mark>,
    drawing: Option<Mark>,
    tool: Tool,
    color: Color,
}

impl Overlay {
    pub(crate) fn new(index: usize, shot: Shot, look: Appearance, shared: Arc<Shared>) -> Overlay {
        Overlay {
            index,
            shot,
            look,
            shared,
            registered: false,
            area: None,
            marks: Vec::new(),
            drawing: None,
            tool: Tool::Pen,
            color: COLORS[0].1,
        }
    }

    fn job(&self, viewport: Size, save: bool) {
        if let Some(area) = self.area {
            self.shared.send(Job {
                save,
                image: self.shot.image.clone(),
                viewport,
                area,
                marks: self.marks.clone(),
            });
        }
    }

    /// Copies the area with its marks and closes. Without marks it was copied when it was picked.
    fn finish(&self, viewport: Size) {
        if !self.marks.is_empty() {
            self.job(viewport, false);
        }
        self.shared.close();
    }

    fn save(&self, viewport: Size) {
        self.job(viewport, true);
        self.shared.close();
    }

    fn restart(&mut self) {
        self.area = None;
        self.marks.clear();
        self.drawing = None;
        self.shared.change(|s| s.owner = None);
    }

    /// The area under the mouse, and picks it when the button comes up.
    fn pick(&mut self, cx: &Cx, mode: Mode) -> Option<Rect> {
        let whole = whole(cx.viewport());
        let drag = cx.drag("screen");
        let at = drag.map_or(cx.mouse_position(), |d| d.at);
        let under = match mode {
            Mode::Area => drag
                .map(|d| between(d.start, d.at).intersect(whole))
                .filter(|r| r.width >= SMALLEST && r.height >= SMALLEST),
            Mode::Window => {
                // The interface is zoomed, so its lengths are not the compositor's.
                let zoom = whole.width / self.shot.size.width.max(1.0);
                let mut windows =
                    self.shot.windows.iter().map(|w| {
                        Rect::new(w.x * zoom, w.y * zoom, w.width * zoom, w.height * zoom)
                    });
                windows.find(|w| w.contains(at))
            }
            Mode::Screen => Some(whole),
        };
        if drag.is_some_and(|d| d.released)
            && let Some(area) = under
            && self.shared.claim(self.index)
        {
            self.area = Some(area);
            self.job(cx.viewport(), false);
        }
        under
    }

    fn mark(&mut self, cx: &Cx, area: Rect) {
        let Some(drag) = cx.drag("screen") else {
            self.drawing = None;
            return;
        };
        if !area.contains(drag.start) {
            // A click beside the area is done with it.
            if drag.released {
                self.finish(cx.viewport());
            }
            return;
        }
        let inside = |p: Point| {
            Point::new(
                p.x.clamp(area.x, area.right()),
                p.y.clamp(area.y, area.bottom()),
            )
        };
        let (tool, color) = (self.tool, self.color);
        let mark = self
            .drawing
            .get_or_insert_with(|| Mark::new(tool, color, inside(drag.start)));
        mark.extend(inside(drag.at));
        if drag.released
            && let Some(mark) = self.drawing.take().filter(Mark::shows)
        {
            self.marks.push(mark);
        }
    }

    fn keys(&mut self, cx: &Cx) {
        for press in cx.key_presses() {
            let ctrl = press.modifiers.ctrl;
            match press.key {
                Key::Escape => self.shared.close(),
                _ if self.area.is_none() => {}
                Key::Enter if !press.repeat => self.finish(cx.viewport()),
                Key::C if ctrl && !press.repeat => self.finish(cx.viewport()),
                Key::S if ctrl && !press.repeat => self.save(cx.viewport()),
                Key::Z if ctrl => drop(self.marks.pop()),
                _ => {}
            }
        }
    }

    /// The frozen screen, dark except for `bright`.
    fn screen(&self, size: Size, bright: Option<Rect>, accent: Color) -> Element {
        let whole = whole(size);
        let fill = |rect: Rect, color: Color, border: f32| DrawCommand::Rect {
            rect,
            clip: whole,
            color,
            corner_radius: 0.0,
            border_width: border,
            border_color: accent,
        };
        let mut commands = vec![DrawCommand::Image {
            image: self.shot.image.clone(),
            rect: whole,
            clip: whole,
            corner_radius: 0.0,
            opacity: 1.0,
        }];
        let dark = Color::BLACK.with_alpha(DIM);
        let Some(b) = bright else {
            commands.push(fill(whole, dark, 0.0));
            return canvas(commands);
        };
        for around in [
            Rect::new(0.0, 0.0, size.width, b.y),
            Rect::new(0.0, b.bottom(), size.width, size.height - b.bottom()),
            Rect::new(0.0, b.y, b.x, b.height),
            Rect::new(b.right(), b.y, size.width - b.right(), b.height),
        ] {
            if !around.is_empty() {
                commands.push(fill(around, dark, 0.0));
            }
        }
        for mark in self.marks.iter().chain(&self.drawing) {
            mark.draw(Point::default(), 1.0, b, &mut commands);
        }
        // Around the area, or along the monitor's edge where that is outside of it.
        let edge = b.outset(2.0).intersect(whole);
        commands.push(fill(edge, Color::TRANSPARENT, 2.0));
        canvas(commands)
    }

    /// How many pixels the area has, above its corner.
    fn measure(&self, size: Size, area: Rect) -> Element {
        let scale = self.shot.image.width() as f32 / size.width.max(1.0);
        let pixels = |length: f32| (length * scale).round() as u32;
        let above = area.y - 30.0;
        div()
            .absolute(
                area.x + if above < 0.0 { 6.0 } else { 0.0 },
                if above < 0.0 { area.y + 6.0 } else { above },
            )
            .padding_xy(8.0, 4.0)
            .rounded(6.0)
            .background(Color::BLACK.with_alpha(0.75))
            .child(
                label(format!("{} × {}", pixels(area.width), pixels(area.height)))
                    .text_size(12.0)
                    .text_color(Color::WHITE)
                    .nowrap(),
            )
    }

    fn mode_bar(&self, size: Size, mode: Mode) -> Element {
        // A picture file has no windows to pick.
        let modes: Vec<Mode> = MODES
            .into_iter()
            .filter(|m| *m != Mode::Window || !self.shot.monitor.is_empty())
            .collect();
        let labels: Vec<String> = modes.iter().copied().map(Mode::label).collect();
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        let active = modes.iter().position(|m| *m == mode).unwrap_or(0);
        let tabs = segmented("mode", &names, active);
        if let Some(&chosen) = tabs.selected().and_then(|i| modes.get(i)) {
            self.shared.change(|s| s.mode = chosen);
        }
        let hint = match mode {
            Mode::Area => tr!("Drag over what to capture"),
            Mode::Window => tr!("Click a window"),
            Mode::Screen => tr!("Click a screen"),
        };
        let bar = toolbar("modes")
            .child(tabs)
            .child(muted(&hint).nowrap())
            .child(self.close_button());
        row()
            .absolute(0.0, 24.0)
            .width(size.width)
            .justify_center()
            .child(bar)
    }

    fn close_button(&self) -> Element {
        let close = ui_icon_button("close", UiIcon::Close, Variant::Ghost, uic::Size::Sm);
        if close.clicked() {
            self.shared.close();
        }
        tooltip("close-tip", &tr!("Close"), "Esc", close)
    }

    fn mark_bar(&mut self, viewport: Size, copied: bool) -> Element {
        let small = uic::Size::Sm;
        let mut bar = toolbar("marks");
        for tool in Tool::ALL {
            let variant = if tool == self.tool {
                Variant::Primary
            } else {
                Variant::Ghost
            };
            let button = ui_icon_button(tool.name(), tool.icon(), variant, small);
            if button.clicked() {
                self.tool = tool;
            }
            bar = bar.child(tooltip(
                &format!("{}-tip", tool.name()),
                &tool_label(tool),
                "",
                button,
            ));
        }
        let theme = self.look.theme();
        for (name, color) in COLORS {
            let swatch = div()
                .id(name)
                .size(18.0, 18.0)
                .rounded(9.0)
                .background(color)
                .border(1.0, theme.palette.line)
                .cursor(Cursor::Pointer);
            if swatch.clicked() {
                self.color = color;
            }
            let swatch = if color == self.color {
                swatch.outline(2.0, theme.palette.accent, 2.0)
            } else {
                swatch
            };
            bar = bar.child(swatch);
        }

        let undo = ui_icon_button("undo", UiIcon::Undo2, Variant::Ghost, small)
            .disabled(self.marks.is_empty());
        if undo.clicked() {
            self.marks.pop();
        }
        let again = ui_icon_button("again", UiIcon::Crop, Variant::Ghost, small);
        let save = btn(&tr!("Save"), Variant::Secondary, small);
        if save.clicked() {
            self.save(viewport);
        }
        // The area is on the clipboard from the moment it is picked; marks need another copy.
        let plain = self.marks.is_empty();
        let done_label = if plain { tr!("Done") } else { tr!("Copy") };
        let done = btn(&done_label, Variant::Primary, small);
        if done.clicked() {
            self.finish(viewport);
        }
        if again.clicked() {
            self.restart();
        }
        let status = if plain && copied {
            tr!("Copied")
        } else {
            String::new()
        };
        bar.child(tooltip("undo-tip", &tr!("Undo"), "Ctrl+Z", undo))
            .child(tooltip("again-tip", &tr!("Pick something else"), "", again))
            .child(muted(&status).nowrap().width(48.0))
            .child(tooltip(
                "save-tip",
                &tr!("Save in Pictures"),
                "Ctrl+S",
                save,
            ))
            .child(tooltip("done-tip", &tr!("Copy and close"), "Enter", done))
            .child(self.close_button())
    }
}

fn whole(size: Size) -> Rect {
    Rect::new(0.0, 0.0, size.width, size.height)
}

/// A panel that keeps presses between its buttons from the screen under it.
fn toolbar(id: &str) -> Element {
    card()
        .id(id)
        .direction(g1::ui::Direction::Row)
        .align(Align::Center)
        .padding(8.0)
        .gap(8.0)
        .cursor(Cursor::Default)
}

impl View for Overlay {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.registered {
            self.registered = true;
            self.shared.wakers.lock().push(cx.waker());
        }
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        let size = cx.viewport();

        let moved = |e: &InputEvent| matches!(e, InputEvent::MouseMoved(_));
        if self.shared.state().pointed != Some(self.index) && cx.events().iter().any(moved) {
            self.shared.change(|s| s.pointed = Some(self.index));
        }
        self.keys(cx);

        let state = self.shared.state();
        let mut bright = None;
        if let Some(area) = self.area {
            self.mark(cx, area);
            if state.finish && !state.closed {
                self.finish(size);
            }
            bright = Some(area);
        } else if state.owner.is_none() {
            if state.pointed == Some(self.index) {
                bright = self.pick(cx, state.mode);
            }
        } else if cx.drag("screen").is_some_and(|d| d.released) {
            // The area is on another monitor, and this is a click beside it.
            self.shared.change(|s| s.finish = true);
        }

        let holding = cx.drag("screen").is_some_and(|d| !d.released);
        let mut view = div().full_size().child(
            self.screen(size, bright, theme.palette.accent)
                .id("screen")
                .absolute(0.0, 0.0)
                .size(size.width, size.height)
                .cursor(Cursor::Crosshair),
        );
        if let Some(area) = bright {
            view = view.child(self.measure(size, area));
        }
        let tools = ornate(|| {
            if let Some(area) = self.area {
                let bar = self.mark_bar(size, state.copied).overlay(
                    "area",
                    OverlayOptions {
                        side: Side::Below,
                        gap: 12.0,
                        viewport_margin: 12.0,
                        ..OverlayOptions::default()
                    },
                );
                Some(
                    div()
                        .id("area")
                        .absolute(area.x, area.y)
                        .size(area.width, area.height)
                        .child(bar),
                )
            } else if state.owner.is_none() && !holding {
                Some(self.mode_bar(size, state.mode))
            } else {
                None
            }
        });
        if let Some(tools) = tools {
            view = view.child(tools);
        }
        if self.shared.state().closed {
            cx.close();
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{Image, MouseButton, Theme, Ui};
    use std::sync::mpsc::{Receiver, channel};

    const SIZE: Size = Size::new(1000.0, 600.0);

    struct Screen {
        ui: Ui,
        view: Overlay,
    }

    impl Screen {
        fn new(index: usize, shared: &Arc<Shared>) -> Screen {
            let shot = Shot {
                monitor: format!("DP-{index}"),
                image: Image::from_rgba(2000, 1200, vec![200; 2000 * 1200 * 4]),
                size: SIZE,
                windows: vec![
                    Rect::new(100.0, 100.0, 300.0, 200.0),
                    Rect::new(0.0, 0.0, 500.0, 600.0),
                ],
            };
            let view = Overlay::new(index, shot, Appearance::default(), Arc::clone(shared));
            let mut screen = Screen {
                ui: Ui::new(Theme::default()),
                view,
            };
            // The theme's zoom applies from the second frame on.
            screen.frame(&[]);
            screen.frame(&[]);
            screen
        }

        /// Pixels of the monitor per pixel of the view.
        fn zoom(&self) -> f32 {
            SIZE.width / self.ui.draw_list().size.width
        }

        fn frame(&mut self, events: &[InputEvent]) {
            for event in events {
                self.ui.push_event(event.clone());
            }
            self.ui.frame(&mut self.view, SIZE, 1.0, 1.0 / 60.0);
        }

        /// Drags between two places on the monitor.
        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.frame(&[InputEvent::MouseMoved(Point::new(from.0, from.1))]);
            self.frame(&[InputEvent::MouseDown(MouseButton::Left)]);
            self.frame(&[InputEvent::MouseMoved(Point::new(to.0, to.1))]);
            self.frame(&[InputEvent::MouseUp(MouseButton::Left)]);
            self.frame(&[]);
        }

        fn click(&mut self, id: &str) {
            // Panels come in with a movement.
            for _ in 0..60 {
                self.frame(&[]);
            }
            let r = self.ui.rect_of(id).unwrap_or_else(|| panic!("no {id}"));
            let zoom = self.zoom();
            let at = ((r.x + r.width / 2.0) * zoom, (r.y + r.height / 2.0) * zoom);
            self.drag(at, at);
        }

        fn press(&mut self, keys: &[Key]) {
            let down = |key: &Key| InputEvent::KeyDown {
                key: *key,
                repeat: false,
            };
            self.frame(&keys.iter().map(down).collect::<Vec<_>>());
            self.frame(
                &keys
                    .iter()
                    .map(|k| InputEvent::KeyUp(*k))
                    .collect::<Vec<_>>(),
            );
        }
    }

    /// The pixels of the capture that a job is about.
    fn picked(job: &Job) -> [f32; 4] {
        let scale = SIZE.width / job.viewport.width;
        let a = job.area;
        [a.x, a.y, a.width, a.height].map(|length| (length * scale).round())
    }

    fn start() -> (Arc<Shared>, Receiver<Job>) {
        let (jobs, queue) = channel();
        (Arc::new(Shared::new(jobs)), queue)
    }

    #[test]
    fn dragging_copies_an_area_and_enter_leaves() {
        let (shared, queue) = start();
        let mut screen = Screen::new(0, &shared);
        screen.drag((400.0, 300.0), (200.0, 200.0));
        let job = queue.try_recv().expect("a copy");
        assert_eq!(picked(&job), [200.0, 200.0, 200.0, 100.0]);
        assert!(!job.save && job.marks.is_empty());
        assert!(!shared.state().closed);
        screen.press(&[Key::Enter]);
        assert!(shared.state().closed && screen.ui.close_requested());
        assert!(queue.try_recv().is_err(), "it was already copied");
    }

    #[test]
    fn a_slip_picks_nothing_and_escape_leaves() {
        let (shared, queue) = start();
        let mut screen = Screen::new(0, &shared);
        screen.drag((400.0, 300.0), (401.0, 301.0));
        assert!(shared.state().owner.is_none());
        screen.press(&[Key::Escape]);
        assert!(shared.state().closed && queue.try_recv().is_err());
    }

    #[test]
    fn a_drawing_is_copied_or_saved_with_the_area() {
        for save in [false, true] {
            let (shared, queue) = start();
            let mut screen = Screen::new(0, &shared);
            screen.drag((200.0, 200.0), (600.0, 400.0));
            queue.try_recv().expect("the plain copy");
            screen.drag((250.0, 250.0), (300.0, 300.0));
            screen.click("Arrow-tip");
            screen.drag((300.0, 250.0), (350.0, 900.0));
            assert_eq!(screen.view.marks.len(), 2);
            screen.press(&[Key::Ctrl, Key::Z]);
            assert_eq!(screen.view.marks.len(), 1);
            if save {
                screen.press(&[Key::Ctrl, Key::S]);
            } else {
                screen.drag((20.0, 20.0), (20.0, 20.0));
            }
            let job = queue.try_recv().expect("the marked picture");
            assert_eq!((job.save, job.marks.len()), (save, 1));
            assert!(shared.state().closed);
        }
    }

    #[test]
    fn a_click_picks_the_topmost_window_or_the_screen() {
        for (mode, area) in [
            (Mode::Window, [100.0, 100.0, 300.0, 200.0]),
            (Mode::Screen, [0.0, 0.0, 1000.0, 600.0]),
        ] {
            let (shared, queue) = start();
            let mut screen = Screen::new(0, &shared);
            shared.change(|s| s.mode = mode);
            screen.drag((150.0, 150.0), (150.0, 150.0));
            assert_eq!(picked(&queue.try_recv().expect("a copy")), area);
            // The toolbar stays on the screen, also when the area fills it.
            screen.frame(&[]);
            let bar = screen.ui.rect_of("marks").expect("a toolbar");
            assert!(
                bar.y >= 0.0 && bar.bottom() * screen.zoom() <= SIZE.height,
                "{bar:?}"
            );
            assert!(
                bar.x >= 0.0 && bar.right() * screen.zoom() <= SIZE.width,
                "{bar:?}"
            );
        }
    }

    #[test]
    fn one_monitor_has_the_area_and_a_click_on_another_is_done() {
        let (shared, queue) = start();
        let (mut one, mut two) = (Screen::new(0, &shared), Screen::new(1, &shared));
        one.drag((200.0, 200.0), (600.0, 400.0));
        queue.try_recv().expect("a copy");
        two.drag((200.0, 200.0), (600.0, 400.0));
        assert!(two.view.area.is_none() && queue.try_recv().is_err());
        one.frame(&[]);
        two.frame(&[]);
        assert!(one.ui.close_requested() && two.ui.close_requested());
    }

    #[test]
    fn picking_again_drops_the_drawing() {
        let (shared, queue) = start();
        let mut screen = Screen::new(0, &shared);
        screen.drag((200.0, 200.0), (600.0, 400.0));
        screen.drag((250.0, 250.0), (300.0, 300.0));
        screen.click("again-tip");
        assert!(screen.view.marks.is_empty() && shared.state().owner.is_none());
        screen.drag((100.0, 200.0), (300.0, 400.0));
        assert_eq!(queue.try_iter().count(), 2);
    }
}
