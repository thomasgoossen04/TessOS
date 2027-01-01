//! `View` and `Ui`. A `Ui` runs frames of a view without knowing about windows or GPUs: it takes
//! input events and a viewport, and produces a `DrawList`. Platform drivers (`run` for desktop
//! windows) feed it and draw what it produces; tests drive it directly.

use std::time::Duration;

use crate::cx::{self, Cx, DragOut, State, Waker};
use crate::element::Element;
use crate::event::{Action, Cursor, DropAction, ElementId, FilesOver, InputEvent};
use crate::geom::{Point, Rect, Size};
use crate::layout::layout;
use crate::paint::{DrawList, paint};
use crate::style::ResolvedText;
use crate::theme::Theme;

/// An application's UI: state it owns, a tree it builds from that state every frame, and the
/// actions it handles.
pub trait View {
    /// Builds this frame's element tree. Controls such as `checkbox` change the state they are
    /// given here, and elements report clicks through `clicked()`.
    fn render(&mut self, cx: &mut Cx) -> Element;

    /// Handles an action from `on_click`, a shortcut or `Cx::dispatch`.
    fn on_action(&mut self, action: Action, cx: &mut Cx) {
        let _ = (action, cx);
    }

    /// Whether the window closes when the desktop asks it to, with its close button or a shortcut.
    /// After `false` it stays and draws a frame, in which the view can ask what to do and then call
    /// `Cx::close`, which always closes. A logout or shutdown doesn't wait for an answer.
    fn on_close(&mut self) -> bool {
        true
    }
}

/// Runs the frames of one view: input in, `DrawList` out.
pub struct Ui {
    state: Box<State>,
    events: Vec<InputEvent>,
    draw: DrawList,
}

impl Ui {
    pub fn new(theme: Theme) -> Ui {
        Ui {
            state: Box::new(State::new(theme)),
            events: Vec::new(),
            draw: DrawList::default(),
        }
    }

    /// Queues an event for the next frame.
    pub fn push_event(&mut self, event: InputEvent) {
        self.events.push(event);
    }

    /// Builds, lays out and paints one frame of `view` in a viewport of `size` logical pixels.
    /// `scale` is target pixels per logical pixel and `dt` the seconds since the previous frame.
    /// The view's zoom ([`Cx::set_zoom`]) divides `size` and pointer positions and multiplies
    /// `scale`.
    pub fn frame(&mut self, view: &mut dyn View, size: Size, scale: f32, dt: f32) -> &DrawList {
        let zoom = self.state.zoom;
        let size = Size::new(size.width / zoom, size.height / zoom);
        self.state.begin_frame(size, scale * zoom, dt);
        for mut event in self.events.drain(..) {
            if let InputEvent::MouseMoved(p) | InputEvent::FilesOver(FilesOver { at: p, .. }) =
                &mut event
            {
                *p = Point::new(p.x / zoom, p.y / zoom);
            }
            self.state.handle(event);
        }
        self.state.after_input();
        let mut root = cx::lend(&mut self.state, || {
            let mut cx = Cx::new();
            deliver_actions(view, &mut cx);
            let root = view.render(&mut cx);
            if deliver_actions(view, &mut cx) {
                cx.request_redraw();
            }
            root
        });
        let theme = self.state.theme;
        let text = ResolvedText {
            size: theme.text_size,
            color: theme.text,
            font: theme.font,
            line_height: theme.line_height,
        };
        layout(&mut root, size, text, &self.state.scroll);
        paint(&root, text, &mut self.state, &mut self.draw);
        self.state.end_frame();
        &self.draw
    }

    /// Whether a frame is due without new input: something changed, asked for a redraw or is
    /// animating.
    pub fn needs_frame(&self) -> bool {
        self.has_news() || self.state.animating
    }

    /// Whether a frame is due for more than an animation: input, or a redraw a view asked for.
    pub(crate) fn has_news(&self) -> bool {
        self.state.redraw || !self.events.is_empty()
    }

    pub(crate) fn animating(&self) -> bool {
        self.state.animating
    }

    /// How long until a frame asked for with `Cx::request_redraw_after` is due.
    pub fn wake_in(&self) -> Option<Duration> {
        self.state
            .wake_in
            .map(|s| Duration::from_secs_f32(s.max(0.0)))
    }

    /// Whether the view called `Cx::close`.
    pub fn close_requested(&self) -> bool {
        self.state.close
    }

    pub fn theme(&self) -> Theme {
        self.state.theme
    }

    /// Where the element with `id` was laid out in the latest frame.
    pub fn rect_of(&self, id: impl Into<ElementId>) -> Option<Rect> {
        self.state.rects.get(&id.into()).copied()
    }

    /// Sets what `Cx::waker` handles call.
    pub fn set_waker(&mut self, waker: Waker) {
        self.state.waker = waker;
    }

    /// Sets the window that file dialogs stay over, as `g1_gpu::Window::portal_handle` names it.
    #[cfg(feature = "dialog")]
    pub fn set_parent_window(&mut self, handle: impl Into<String>) {
        self.state.parent_window = handle.into();
    }

    /// The text a view put on the clipboard, for the driver to deliver.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.state.clipboard.take()
    }

    /// The files a view wants to drag out, for the driver to start; it answers with
    /// `InputEvent::DragOutStarted` if it could.
    pub fn take_drag_out(&mut self) -> Option<DragOut> {
        self.state.drag_out.take()
    }

    /// What the view does with the files held over it, for the driver to tell the system.
    pub fn accepted_files(&self) -> Option<DropAction> {
        self.state.accepts
    }

    /// The view's own magnification; see [`Cx::set_zoom`].
    pub fn zoom(&self) -> f32 {
        self.state.zoom
    }

    /// A title a view gave the window, for the driver to set.
    pub fn take_window_title(&mut self) -> Option<String> {
        self.state.title.take()
    }

    /// Whether the view wants what is behind the window blurred, for the driver to set before it
    /// shows the frame; `None` until the view says.
    pub fn blur_behind(&self) -> Option<bool> {
        self.state.blur_behind
    }

    /// The part of the window that takes the mouse, for the driver to set before it shows the frame;
    /// `None` is all of it.
    pub fn input_region(&self) -> Option<Rect> {
        self.state.input_region
    }

    /// What the mouse pointer looks like over the latest frame, for the driver to show.
    pub fn cursor(&self) -> Cursor {
        self.state.cursor()
    }

    /// Whether a view asked for the clipboard; the driver answers with `InputEvent::Paste`.
    pub fn take_paste_request(&mut self) -> bool {
        std::mem::take(&mut self.state.paste_requested)
    }

    pub fn draw_list(&self) -> &DrawList {
        &self.draw
    }
}

/// Hands every queued action to the view, including ones it queues meanwhile. True if any.
fn deliver_actions(view: &mut dyn View, cx: &mut Cx) -> bool {
    let mut any = false;
    loop {
        let actions = cx::with(|s| std::mem::take(&mut s.actions)).unwrap_or_default();
        if actions.is_empty() {
            return any;
        }
        any = true;
        for action in actions {
            view.on_action(action, cx);
        }
    }
}
