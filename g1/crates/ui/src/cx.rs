//! The state a window's UI keeps between frames (`State`), how input changes it, and `Cx`, the
//! handle views use during a frame.
//!
//! While a view renders, `Ui` lends its `State` to a thread-local, so element constructors such as
//! `div()` and `button()` reach it without a context argument. Every access goes through `with`,
//! which borrows the state only for the duration of a closure that never calls back into user code.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Duration;

use g1_core::HashMap;

use crate::element::Element;
use crate::event::{
    Action, Cursor, Drag, DropAction, ElementId, FilesDropped, FilesOver, InputEvent, Key,
    KeyPress, Modifiers, MouseButton, Shortcut, mix,
};
use crate::geom::{Point, Rect, Size};
use crate::kept::Kept;
use crate::theme::Theme;

/// What the pointer and keyboard were on when an element was made; an element compares its own id
/// against these to answer `clicked()`, `hovered()` and the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FrameIds {
    pub(crate) hovered: ElementId,
    pub(crate) pressed: ElementId,
    pub(crate) just_pressed: ElementId,
    pub(crate) clicked: ElementId,
    pub(crate) right_clicked: ElementId,
    pub(crate) focused: ElementId,
}

/// An element that takes pointer input, as laid out in the previous frame. Paint order: the last
/// one containing a point is on top.
#[derive(Clone, Debug)]
pub(crate) struct Hit {
    pub(crate) id: ElementId,
    /// The visible part of the element.
    pub(crate) rect: Rect,
    pub(crate) on_click: Option<Action>,
    pub(crate) focusable: bool,
    pub(crate) takes_text: bool,
    pub(crate) disabled: bool,
    /// The index in the hit list of the nearest ancestor that is in it.
    pub(crate) parent: Option<usize>,
    /// How far a scroll container can scroll; `None` for other elements.
    pub(crate) scroll_max: Option<f32>,
    /// Whether it, or the container of this thumb, scrolls sideways.
    pub(crate) sideways: bool,
    /// Keeps keys such as Tab and the wheel for itself.
    pub(crate) captures: bool,
    /// Set for a scrollbar's thumb.
    pub(crate) thumb: Option<Thumb>,
    /// `None` shows that of the nearest ancestor with one.
    pub(crate) cursor: Option<Cursor>,
}

/// Files to drag out of the window, for [`Cx::start_drag_out`].
#[derive(Clone, Default)]
pub struct DragOut {
    /// A `text/uri-list`: one URI per line, CRLF-ended.
    pub uri_list: String,
    /// Whether the program that gets them may move them, which it then does itself, or only copy.
    pub can_move: bool,
    /// What the mouse carries over every window, drawn once as the drag starts.
    pub icon: Option<Element>,
    /// The size of the icon. It may be see-through.
    pub icon_size: Size,
    /// The point of the icon that is at the mouse.
    pub hotspot: Point,
}

/// How a scrollbar's thumb moves its container.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Thumb {
    pub(crate) scroller: ElementId,
    /// Pixels the container scrolls for each pixel the thumb moves.
    pub(crate) ratio: f32,
    pub(crate) max: f32,
}

/// A thumb held by the mouse: its hit id and where along the scrollbar the mouse was when
/// `scroll` was last set.
#[derive(Clone, Copy, Debug)]
struct ThumbDrag {
    id: ElementId,
    /// Where in the content the drag is, unclamped, so the thumb stays under the mouse when it
    /// comes back from past an end.
    offset: f32,
    mouse: f32,
}

/// Keyboard input of the current frame, in the order it arrived.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TypedInput {
    Key(KeyPress),
    Text(String),
}

#[derive(Clone, Copy, Debug)]
struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    frame: u64,
}

/// Pixels one wheel line scrolls.
pub(crate) const LINE_SCROLL: f32 = 40.0;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) theme: Theme,
    pub(crate) viewport: Size,
    pub(crate) scale: f32,
    /// The view's own magnification, on top of the platform's scale.
    pub(crate) zoom: f32,
    pub(crate) time: f64,
    pub(crate) dt: f32,
    pub(crate) frame: u64,
    pub(crate) mouse: Point,
    pub(crate) mouse_down: bool,
    /// Whether the left button went down in this frame's input.
    mouse_pressed: bool,
    thumb_drag: Option<ThumbDrag>,
    /// The element the left button went down on, until the frame after it came up.
    drag: Option<(ElementId, Drag)>,
    pub(crate) modifiers: Modifiers,
    pub(crate) ids: FrameIds,
    pub(crate) input: Vec<TypedInput>,
    /// This frame's events as they arrived, without those shortcuts took.
    events: Vec<InputEvent>,
    pub(crate) clipboard: Option<String>,
    pub(crate) drag_out: Option<DragOut>,
    /// The system moves files of this window with the mouse.
    dragging_out: bool,
    files_over: Option<FilesOver>,
    files_dropped: Option<FilesDropped>,
    /// What the view does with the files that are held over it.
    pub(crate) accepts: Option<DropAction>,
    pub(crate) paste_requested: bool,
    pub(crate) title: Option<String>,
    window_title: String,
    /// What the view chose; `None` leaves the window as it was opened.
    pub(crate) blur_behind: Option<bool>,
    /// In the pixels `Ui::frame` is given sizes in.
    pub(crate) input_region: Option<Rect>,
    pub(crate) waker: Waker,
    /// What file dialogs are told to stay over; empty when the window has no such name.
    #[cfg(feature = "dialog")]
    pub(crate) parent_window: String,
    pub(crate) hits: Vec<Hit>,
    pub(crate) rects: HashMap<ElementId, Rect>,
    pub(crate) shortcuts: Vec<(Shortcut, Action)>,
    pub(crate) scroll: Kept<f32>,
    pub(crate) values: Kept<f32>,
    springs: Kept<Spring>,
    pub(crate) actions: Vec<Action>,
    pub(crate) redraw: bool,
    pub(crate) animating: bool,
    pub(crate) wake_in: Option<f32>,
    /// When the caret last started blinking anew: at a key, a press or a change of focus.
    caret_from: f64,
    /// The window has lost the keyboard.
    unfocused: bool,
    pub(crate) close: bool,
    seq: u64,
    /// The row being built, whose elements get ids of their own; none outside rows.
    scope: ElementId,
    names: HashMap<ElementId, u64>,
}

impl State {
    pub(crate) fn new(theme: Theme) -> State {
        State {
            theme,
            scale: 1.0,
            zoom: 1.0,
            redraw: true,
            ..State::default()
        }
    }

    pub(crate) fn begin_frame(&mut self, viewport: Size, scale: f32, dt: f32) {
        self.viewport = viewport;
        self.scale = scale;
        self.dt = dt;
        self.time += f64::from(dt);
        self.frame += 1;
        self.seq = 0;
        self.scope = ElementId::NONE;
        self.names.clear();
        self.redraw = false;
        self.animating = false;
        self.wake_in = None;
        self.accepts = None;
    }

    /// After this frame's events: the element under the mouse, and no redraw owed for the input
    /// this frame is about to show.
    pub(crate) fn after_input(&mut self) {
        self.ids.hovered = self.hit_at(self.mouse).map_or(ElementId::NONE, |h| h.id);
        self.redraw = false;
    }

    pub(crate) fn end_frame(&mut self) {
        self.ids.clicked = ElementId::NONE;
        self.ids.right_clicked = ElementId::NONE;
        self.ids.just_pressed = ElementId::NONE;
        self.mouse_pressed = false;
        self.drag = self.drag.filter(|(_, drag)| !drag.released);
        if self.files_dropped.take().is_some() {
            self.files_over = None;
        }
        self.input.clear();
        self.events.clear();
    }

    /// A fresh id for an element made in this frame: the same call order gives the same ids.
    pub(crate) fn next_id(&mut self) -> ElementId {
        self.seq = self.seq.wrapping_add(1);
        ElementId(mix(self.seq ^ 0x5bd1_e995) | 1)
    }

    /// An id for a control named `name`: the same name again in one frame gets the next id of a
    /// sequence, so equal labels stay distinct.
    pub(crate) fn named_id(&mut self, name: &str) -> ElementId {
        let mut base = ElementId::new(name);
        if !self.scope.is_none() {
            base = self.scope.child(base.0);
        }
        let count = self.names.entry(base).or_insert(0);
        *count += 1;
        base.child(*count)
    }

    /// Starts counting ids from `scope`, so what is built next has the same ids whatever was
    /// built before it. Returns what `leave_scope` needs to go back.
    pub(crate) fn enter_scope(&mut self, scope: ElementId) -> (u64, ElementId) {
        let outer = (self.seq, self.scope);
        (self.seq, self.scope) = (scope.0, scope);
        outer
    }

    pub(crate) fn leave_scope(&mut self, outer: (u64, ElementId)) {
        (self.seq, self.scope) = outer;
    }

    fn hit_at(&self, p: Point) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p))
    }

    fn hit(&self, id: ElementId) -> Option<&Hit> {
        self.hits.iter().find(|h| h.id == id)
    }

    /// What the pointer looks like where it is. A held element keeps its own wherever it goes.
    pub(crate) fn cursor(&self) -> Cursor {
        let held = self.hit(self.ids.pressed);
        let under = held.or_else(|| self.hit_at(self.mouse));
        if under.is_some_and(|h| h.disabled) {
            return Cursor::Default;
        }
        std::iter::successors(under, |h| h.parent.map(|i| &self.hits[i]))
            .find_map(|h| h.cursor)
            .unwrap_or_default()
    }

    fn click(&mut self, id: ElementId) {
        let Some(hit) = self.hit(id) else { return };
        if hit.disabled {
            return;
        }
        let action = hit.on_click;
        self.ids.clicked = id;
        self.actions.extend(action);
    }

    pub(crate) fn handle(&mut self, event: InputEvent) {
        self.redraw = true;
        let moves = matches!(event, InputEvent::MouseMoved(_) | InputEvent::Scroll { .. });
        if !moves || self.mouse_down {
            self.caret_from = self.time;
        }
        // A key press is recorded once no shortcut has taken it.
        if !matches!(event, InputEvent::KeyDown { .. }) {
            self.events.push(event.clone());
        }
        match event {
            InputEvent::FilesOver(over) => {
                self.mouse = over.at;
                self.files_over = Some(over);
            }
            InputEvent::FilesLeft => self.files_over = None,
            InputEvent::FilesDropped(files) => self.files_dropped = Some(files),
            InputEvent::DragOutStarted => {
                self.let_go();
                self.dragging_out = true;
            }
            InputEvent::DragOutEnded => self.dragging_out = false,
            InputEvent::MouseMoved(p) => {
                self.mouse = p;
                if let Some((_, drag)) = self.drag.as_mut().filter(|(_, d)| !d.released) {
                    drag.at = p;
                }
                self.drag_thumb();
            }
            InputEvent::MouseDown(button) => {
                self.dragging_out = false;
                self.mouse_down(button);
            }
            InputEvent::MouseUp(button) => {
                // The button can come up before the system has taken the drag over.
                self.dragging_out = false;
                self.mouse_up(button);
            }
            InputEvent::Scroll { x, y } => self.scroll_by(x * LINE_SCROLL, y * LINE_SCROLL),
            InputEvent::KeyDown { key, repeat } => self.key_down(key, repeat),
            InputEvent::KeyUp(key) => self.set_modifier(key, false),
            // A pasted text lands where a typed one would.
            InputEvent::Text(text) | InputEvent::Paste(text) => {
                if self.hit(self.ids.focused).is_some_and(|h| h.takes_text) {
                    self.input.push(TypedInput::Text(text));
                }
            }
            InputEvent::Focused(focused) => {
                self.unfocused = !focused;
                if !focused {
                    self.let_go();
                    self.modifiers = Modifiers::default();
                }
            }
        }
    }

    /// Forgets the held mouse button without a click.
    fn let_go(&mut self) {
        self.mouse_down = false;
        self.thumb_drag = None;
        self.drag = None;
        self.ids.pressed = ElementId::NONE;
    }

    fn mouse_down(&mut self, button: MouseButton) {
        let under = self.hit_at(self.mouse);
        if let Some((id, thumb, sideways)) =
            under.and_then(|h| h.thumb.map(|t| (h.id, t, h.sideways)))
        {
            // Holding a scrollbar leaves the focus where it is.
            if button == MouseButton::Left {
                self.mouse_down = true;
                self.mouse_pressed = true;
                self.ids.pressed = id;
                self.thumb_drag = Some(ThumbDrag {
                    id,
                    offset: self.scroll.peek(thumb.scroller).unwrap_or(0.0),
                    mouse: self.mouse_along(sideways),
                });
            }
            return;
        }
        let target = under.map(|h| (h.id, h.focusable));
        let holds = under.is_some_and(|h| !h.disabled);
        let (id, focusable) = target.unwrap_or((ElementId::NONE, false));
        if button == MouseButton::Left {
            self.mouse_down = true;
            self.mouse_pressed = true;
            self.ids.pressed = id;
            self.ids.just_pressed = id;
            self.drag = self.rects.get(&id).filter(|_| holds).map(|&from| {
                let drag = Drag {
                    from,
                    start: self.mouse,
                    at: self.mouse,
                    released: false,
                };
                (id, drag)
            });
            self.ids.focused = if focusable { id } else { ElementId::NONE };
        }
    }

    fn mouse_along(&self, sideways: bool) -> f32 {
        if sideways { self.mouse.x } else { self.mouse.y }
    }

    /// Scrolls by how far the mouse moved the thumb it holds.
    fn drag_thumb(&mut self) {
        let Some(mut drag) = self.thumb_drag else {
            return;
        };
        let held = self.hit(drag.id);
        let Some((thumb, sideways)) = held.and_then(|h| h.thumb.map(|t| (t, h.sideways))) else {
            self.thumb_drag = None;
            return;
        };
        let mouse = self.mouse_along(sideways);
        drag.offset += (mouse - drag.mouse) * thumb.ratio;
        drag.mouse = mouse;
        let offset = drag.offset.clamp(0.0, thumb.max);
        self.scroll.insert(thumb.scroller, offset, self.frame);
        self.thumb_drag = Some(drag);
    }

    fn mouse_up(&mut self, button: MouseButton) {
        let under = self.hit_at(self.mouse).map_or(ElementId::NONE, |h| h.id);
        match button {
            MouseButton::Left => {
                self.mouse_down = false;
                self.thumb_drag = None;
                if let Some((_, drag)) = &mut self.drag {
                    drag.released = true;
                }
                let pressed = std::mem::take(&mut self.ids.pressed);
                if !pressed.is_none() && pressed == under {
                    self.click(pressed);
                }
            }
            MouseButton::Right => {
                if self.hit(under).is_some_and(|h| !h.disabled) {
                    self.ids.right_clicked = under;
                }
            }
            MouseButton::Middle => {}
        }
    }

    fn scroll_by(&mut self, x: f32, y: f32) {
        let mouse = self.mouse;
        let top = self.hit_at(mouse);
        if top.is_some_and(|h| h.captures) {
            return;
        }
        let target =
            std::iter::successors(top, |h| h.parent.map(|i| &self.hits[i])).find_map(|h| {
                let max = h.scroll_max.filter(|&max| max > 0.0)?;
                // A wheel that only turns one way scrolls a row too.
                let delta = if h.sideways && x != 0.0 { x } else { y };
                (h.sideways || y != 0.0).then_some((h.id, max, delta))
            });
        if let Some((id, max, delta)) = target {
            let offset = self.scroll.peek(id).unwrap_or(0.0);
            let offset = (offset - delta).clamp(0.0, max);
            self.scroll.insert(id, offset, self.frame);
        }
    }

    fn set_modifier(&mut self, key: Key, down: bool) {
        match key {
            Key::Ctrl => self.modifiers.ctrl = down,
            Key::Shift => self.modifiers.shift = down,
            Key::Alt => self.modifiers.alt = down,
            Key::Meta => self.modifiers.meta = down,
            _ => {}
        }
    }

    fn key_down(&mut self, key: Key, repeat: bool) {
        self.set_modifier(key, true);
        let press = KeyPress {
            key,
            modifiers: self.modifiers,
            repeat,
        };
        if let Some(&(_, action)) = self.shortcuts.iter().rev().find(|(s, _)| s.matches(&press)) {
            self.actions.push(action);
            return;
        }
        self.events.push(InputEvent::KeyDown { key, repeat });
        let focused = self.hit(self.ids.focused).cloned();
        if focused.as_ref().is_some_and(|h| h.captures) {
            self.input.push(TypedInput::Key(press));
            return;
        }
        let typing = focused.as_ref().is_some_and(|h| h.takes_text);
        match key {
            Key::Tab if !press.modifiers.ctrl => self.cycle_focus(press.modifiers.shift),
            Key::Enter | Key::Space if !typing && !repeat => {
                if let Some(hit) = focused {
                    self.click(hit.id);
                }
            }
            _ => {}
        }
        self.input.push(TypedInput::Key(press));
    }

    fn cycle_focus(&mut self, backwards: bool) {
        let focusable: Vec<ElementId> = self
            .hits
            .iter()
            .filter(|h| h.focusable && !h.disabled)
            .map(|h| h.id)
            .collect();
        if focusable.is_empty() {
            return;
        }
        let n = focusable.len();
        let next = match focusable.iter().position(|&id| id == self.ids.focused) {
            Some(i) if backwards => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if backwards => n - 1,
            None => 0,
        };
        self.ids.focused = focusable[next];
    }

    pub(crate) fn animate(&mut self, id: ElementId, target: f32) -> f32 {
        let frame = self.frame;
        let moves = self.theme.motion.spring();
        let settled = Spring {
            value: target,
            velocity: 0.0,
            target,
            frame,
        };
        let Some((stiffness, damping)) = moves else {
            self.springs.insert(id, settled, frame);
            return target;
        };
        let mut spring = self.springs.peek(id).unwrap_or(settled);
        if spring.frame != frame {
            let at_rest = spring.value == spring.target && spring.velocity == 0.0;
            spring.frame = frame;
            spring.target = target;
            if !at_rest {
                let (value, velocity) = step_spring(
                    spring.value,
                    spring.velocity,
                    target,
                    stiffness,
                    damping,
                    self.dt,
                );
                spring.value = value;
                spring.velocity = velocity;
            }
        }
        self.springs.insert(id, spring, frame);
        if spring.value != target {
            self.animating = true;
        }
        spring.value
    }

    /// A spring from `0.0` to `1.0` that starts over whenever `id` was not asked for in the frame
    /// before.
    pub(crate) fn appear(&mut self, id: ElementId) -> f32 {
        let frame = self.frame;
        if self.springs.peek(id).is_none_or(|s| s.frame + 1 < frame) {
            self.springs.insert(
                id,
                Spring {
                    value: 0.0,
                    velocity: 0.0,
                    target: 1.0,
                    frame,
                },
                frame,
            );
        }
        self.animate(id, 1.0)
    }

    /// Whether a blinking caret shows now, asking for a frame when that changes. It stays on after
    /// a while without input and is off in a window without the keyboard, so neither needs frames.
    pub(crate) fn caret(&mut self) -> bool {
        const BLINK: f64 = 0.53;
        const REST: f64 = 10.0;
        let since = self.time - self.caret_from;
        if self.unfocused || since >= REST {
            return !self.unfocused;
        }
        let phase = since % (2.0 * BLINK);
        // Rounding may put the clock just short of the time asked for.
        self.wake_after((BLINK - phase % BLINK) as f32 + 0.001);
        phase < BLINK
    }

    pub(crate) fn wake_after(&mut self, seconds: f32) {
        self.wake_in = Some(self.wake_in.map_or(seconds, |w| w.min(seconds)));
    }
}

/// Closed-form step of a damped harmonic oscillator toward `target` over `dt` seconds.
fn step_spring(
    value: f32,
    velocity: f32,
    target: f32,
    stiffness: f32,
    damping: f32,
    dt: f32,
) -> (f32, f32) {
    if !dt.is_finite() || dt <= 0.0 {
        return (value, velocity);
    }
    let t = f64::from(dt);
    let k = f64::from(stiffness);
    let c = f64::from(damping);
    let y0 = f64::from(value) - f64::from(target);
    let v0 = f64::from(velocity);
    let gamma = 0.5 * c;
    let disc = gamma * gamma - k;

    let (y, v) = if disc < -1e-6 {
        let wd = (-disc).sqrt();
        let decay = (-gamma * t).exp();
        let (sin, cos) = (wd * t).sin_cos();
        let b = (v0 + gamma * y0) / wd;
        let y = decay * (y0 * cos + b * sin);
        let v = decay * (v0 * cos - ((k * y0 + gamma * v0) / wd) * sin);
        (y, v)
    } else if disc > 1e-6 {
        let beta = disc.sqrt();
        let r1 = -gamma + beta;
        let r2 = -gamma - beta;
        let c1 = (v0 - r2 * y0) / (2.0 * beta);
        let c2 = (r1 * y0 - v0) / (2.0 * beta);
        let e1 = (r1 * t).exp();
        let e2 = (r2 * t).exp();
        let y = c1 * e1 + c2 * e2;
        let v = c1 * r1 * e1 + c2 * r2 * e2;
        (y, v)
    } else {
        let decay = (-gamma * t).exp();
        let b = v0 + gamma * y0;
        let y = decay * (y0 + b * t);
        let v = decay * (v0 - gamma * b * t);
        (y, v)
    };

    let next_value = (f64::from(target) + y) as f32;
    let next_velocity = v as f32;
    if !next_value.is_finite()
        || !next_velocity.is_finite()
        || ((next_value - target).abs() < 0.001 && next_velocity.abs() < 0.01)
    {
        (target, 0.0)
    } else {
        (next_value, next_velocity)
    }
}

/// Asks a sleeping app for a new frame, from any thread. Headless, it does nothing until
/// `Ui::set_waker` gives it something to call.
#[derive(Clone, Default)]
pub struct Waker(Option<Arc<dyn Fn() + Send + Sync>>);

impl Waker {
    /// `wake` is what gets the next frame built.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Waker {
        Waker(Some(Arc::new(wake)))
    }

    pub fn wake(&self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Box<State>>> = const { RefCell::new(None) };
}

/// Runs `f` with the state of the frame being built on this thread; None outside a frame.
pub(crate) fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        current.as_deref_mut().map(f)
    })
}

/// Moves `state` into the thread-local while `f` runs and back afterwards, also when `f` panics.
pub(crate) fn lend<R>(state: &mut Box<State>, f: impl FnOnce() -> R) -> R {
    struct Return<'a>(&'a mut Box<State>);
    impl Drop for Return<'_> {
        fn drop(&mut self) {
            if let Some(state) = CURRENT.with(|c| c.borrow_mut().take()) {
                *self.0 = state;
            }
        }
    }
    let previous = CURRENT.with(|c| c.borrow_mut().replace(std::mem::take(state)));
    assert!(
        previous.is_none(),
        "a Ui frame is already being built on this thread"
    );
    let _back = Return(state);
    f()
}

/// Runs `f` with the frame's `Cx` on this thread; returns `None` outside a frame.
pub fn with_cx<R>(f: impl FnOnce(&mut Cx) -> R) -> Option<R> {
    let active = CURRENT.with(|c| c.borrow().is_some());
    if !active {
        return None;
    }
    let mut cx = Cx::new();
    Some(f(&mut cx))
}

/// The UI's side of a frame, given to `View::render` and `View::on_action`.
pub struct Cx {
    _not_send: PhantomData<*const ()>,
}

impl Cx {
    pub(crate) fn new() -> Cx {
        Cx {
            _not_send: PhantomData,
        }
    }

    fn state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        with(f).expect("a Cx exists only while its frame is being built")
    }

    pub fn theme(&self) -> Theme {
        self.state(|s| s.theme)
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.state(|s| {
            // A view may set its theme every frame; only a new one is worth another frame.
            if s.theme != theme {
                s.theme = theme;
                s.redraw = true;
            }
        });
    }

    /// Queues `action` for `View::on_action`, which receives it within this frame.
    pub fn dispatch(&mut self, action: Action) {
        self.state(|s| s.actions.push(action));
    }

    /// Asks for another frame right after this one, for changes made outside of input handling.
    pub fn request_redraw(&mut self) {
        self.state(|s| s.redraw = true);
    }

    /// Asks for a frame after `delay` even without input, such as for a clock.
    pub fn request_redraw_after(&mut self, delay: Duration) {
        self.state(|s| s.wake_after(delay.as_secs_f32()));
    }

    /// Whether the caret of a focused text control shows in this frame. It blinks for ten seconds
    /// after the latest key or press, then stays on, and is off while the window doesn't have the
    /// keyboard. Asks for the frame that changes it.
    pub fn caret_shown(&mut self) -> bool {
        self.state(State::caret)
    }

    /// Moves `key` toward `target` on a spring, one step per frame, and returns where it is now.
    /// The first call for a key starts at `target`. Frames keep coming until it settles.
    pub fn animate(&mut self, key: impl Into<ElementId>, target: f32) -> f32 {
        let key = key.into();
        self.state(|s| s.animate(key, target))
    }

    /// How far what `key` names has come in: `0.0` in the first frame it is asked for, then on a
    /// spring to `1.0`, and from the start again after a frame without the call.
    pub fn appear(&mut self, key: impl Into<ElementId>) -> f32 {
        let key = key.into();
        self.state(|s| s.appear(key))
    }

    /// Where the element with `id` was laid out in the previous frame.
    pub fn rect_of(&self, id: impl Into<ElementId>) -> Option<Rect> {
        let id = id.into();
        self.state(|s| s.rects.get(&id).copied())
    }

    pub fn mouse_position(&self) -> Point {
        self.state(|s| s.mouse)
    }

    pub fn modifiers(&self) -> Modifiers {
        self.state(|s| s.modifiers)
    }

    /// Keys pressed since the previous frame, in order.
    pub fn key_presses(&self) -> Vec<KeyPress> {
        self.state(|s| {
            s.input
                .iter()
                .filter_map(|i| match i {
                    TypedInput::Key(press) => Some(*press),
                    TypedInput::Text(_) => None,
                })
                .collect()
        })
    }

    pub fn focused(&self) -> ElementId {
        self.state(|s| s.ids.focused)
    }

    pub fn focus(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.state(|s| {
            if s.ids.focused != id {
                s.redraw = true;
                s.caret_from = s.time;
            }
            s.ids.focused = id;
        });
    }

    pub fn blur(&mut self) {
        self.state(|s| s.ids.focused = ElementId::NONE);
    }

    /// Seconds since the UI started, advanced once per frame.
    pub fn time(&self) -> f64 {
        self.state(|s| s.time)
    }

    /// Seconds since the previous frame.
    pub fn delta_time(&self) -> f32 {
        self.state(|s| s.dt)
    }

    /// The window's size in logical pixels.
    pub fn viewport(&self) -> Size {
        self.state(|s| s.viewport)
    }

    /// How much the view magnifies itself; see [`Cx::set_zoom`].
    pub fn zoom(&self) -> f32 {
        self.state(|s| s.zoom)
    }

    /// Draws everything `zoom` times as large from the next frame on, clamped to `0.5..=3.0`, on
    /// top of the platform's scale. The viewport, element rectangles and the mouse position stay
    /// in the view's own pixels, so the viewport shrinks as the zoom grows.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.state(|s| {
            let zoom = if zoom.is_finite() {
                zoom.clamp(0.5, 3.0)
            } else {
                1.0
            };
            if zoom != s.zoom {
                let ratio = s.zoom / zoom;
                s.mouse = Point::new(s.mouse.x * ratio, s.mouse.y * ratio);
                s.zoom = zoom;
                s.redraw = true;
            }
        });
    }

    /// Target pixels per pixel of the view: the platform's scale times the zoom.
    pub fn scale(&self) -> f32 {
        self.state(|s| s.scale)
    }

    /// A deterministic id for a control named `name`, distinguishing duplicates within one frame.
    pub fn named_id(&mut self, name: &str) -> ElementId {
        self.state(|s| s.named_id(name))
    }

    /// Reads a scalar value stored under `key` between frames, or `default` when absent.
    pub fn get_state(&self, key: impl Into<ElementId>, default: f32) -> f32 {
        let key = key.into();
        self.state(|s| s.values.get(key, s.frame).unwrap_or(default))
    }

    /// Stores a scalar value under `key` for subsequent frames. Values, springs and scroll offsets
    /// that no frame uses are forgotten, oldest first, once there are thousands of them.
    pub fn set_state(&mut self, key: impl Into<ElementId>, value: f32) {
        let key = key.into();
        self.state(|s| {
            s.values.insert(key, value, s.frame);
        });
    }

    /// Text strings typed or pasted since the previous frame, in order. Pasted ones can have line
    /// breaks.
    pub fn text_inputs(&self) -> Vec<String> {
        self.state(|s| {
            s.input
                .iter()
                .filter_map(|i| match i {
                    TypedInput::Text(text) => Some(text.clone()),
                    TypedInput::Key(_) => None,
                })
                .collect()
        })
    }

    /// The element the primary pointer button went down on this frame, if any.
    pub fn just_pressed(&self) -> ElementId {
        self.state(|s| s.ids.just_pressed)
    }

    /// Whether the primary pointer button went down since the previous frame, over an element or
    /// not; with [`Cx::mouse_position`] and [`Cx::rect_of`] this tells a press outside something.
    pub fn mouse_just_pressed(&self) -> bool {
        self.state(|s| s.mouse_pressed)
    }

    /// How the mouse drags the element with `id`, from the press on it to the frame of its release.
    /// `None` when it doesn't, or when the window lost focus meanwhile.
    pub fn drag(&self, id: impl Into<ElementId>) -> Option<Drag> {
        let id = id.into();
        self.state(|s| s.drag.filter(|(held, _)| *held == id).map(|(_, drag)| drag))
    }

    /// Whether the primary pointer button is currently held down.
    pub fn mouse_down(&self) -> bool {
        self.state(|s| s.mouse_down)
    }

    pub fn is_clicked(&self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        !id.is_none() && self.state(|s| s.ids.clicked == id)
    }

    pub fn is_hovered(&self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        !id.is_none() && self.state(|s| s.ids.hovered == id)
    }

    pub fn is_pressed(&self, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        !id.is_none() && self.state(|s| s.ids.pressed == id)
    }

    /// Scroll offset stored for `id`.
    pub fn scroll_offset(&self, id: impl Into<ElementId>) -> f32 {
        let id = id.into();
        self.state(|s| s.scroll.peek(id).unwrap_or(0.0))
    }

    /// Sets the scroll offset stored for `id`.
    pub fn set_scroll_offset(&mut self, id: impl Into<ElementId>, offset: f32) {
        let id = id.into();
        self.state(|s| {
            s.scroll.insert(id, offset.max(0.0), s.frame);
        });
    }

    /// Asks the app to close after this frame.
    pub fn close(&mut self) {
        self.state(|s| s.close = true);
    }

    /// The events since the previous frame, in order, for elements that handle input themselves.
    /// Key presses taken by a shortcut are left out.
    pub fn events(&self) -> Vec<InputEvent> {
        self.state(|s| s.events.clone())
    }

    /// Puts `text` on the system clipboard after this frame.
    pub fn set_clipboard(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.state(|s| s.clipboard = Some(text));
    }

    /// Starts dragging files with the held mouse button after this frame, to any window, this one
    /// too. Call it once, when the mouse has moved far enough from the press. From the next frame on
    /// [`Cx::dragging_out`] is true and the mouse belongs to the drag: no button is held, and what is
    /// over this window comes through [`Cx::files_over`]. Only Wayland does this; elsewhere nothing
    /// changes, and the view can go on with the mouse it holds.
    pub fn start_drag_out(&mut self, drag: DragOut) {
        self.state(|s| s.drag_out = Some(drag));
    }

    /// Whether files of this window are being dragged, over this window or elsewhere.
    pub fn dragging_out(&self) -> bool {
        self.state(|s| s.dragging_out)
    }

    /// The files that are held over the window, from this or another program. [`Cx::mouse_position`]
    /// follows them.
    pub fn files_over(&self) -> Option<FilesOver> {
        self.state(|s| s.files_over)
    }

    /// Says what letting go of the files over the window would do in this place, which the system
    /// shows at the pointer. Call it in every frame that takes them: without it they are refused.
    /// Files that can't be moved are copied instead.
    pub fn accept_files(&mut self, action: DropAction) {
        self.state(|s| s.accepts = Some(action));
    }

    /// The files that were let go of over the window, in one frame, at [`Cx::mouse_position`]. The
    /// view moves or copies them itself.
    pub fn files_dropped(&self) -> Option<FilesDropped> {
        self.state(|s| s.files_dropped.clone())
    }

    /// Asks for the system clipboard's text, which arrives as `InputEvent::Paste` in a later
    /// frame. No event comes when the clipboard holds no text.
    pub fn request_paste(&mut self) {
        self.state(|s| s.paste_requested = true);
    }

    /// Renames the window. Calling it with the same title every frame costs nothing.
    pub fn set_window_title(&mut self, title: &str) {
        self.state(|s| {
            if s.window_title != title {
                title.clone_into(&mut s.window_title);
                s.title = Some(title.to_owned());
            }
        });
    }

    /// Turns the blur of what shows through a transparent window on or off, from this frame on, as
    /// `WindowOptions::blur_behind` does when it opens. Calling it every frame costs nothing.
    pub fn set_blur_behind(&mut self, blur: bool) {
        self.state(|s| s.blur_behind = Some(blur));
    }

    /// Limits the part of the window that takes the mouse, from this frame on; a press elsewhere
    /// goes to what is below. `None`, the default, is all of it. For a panel on a transparent surface
    /// that is larger than it; see `g1_gpu::Window::set_input_region` for where it works.
    pub fn set_input_region(&mut self, region: Option<Rect>) {
        self.state(|s| {
            let zoom = s.zoom;
            s.input_region =
                region.map(|r| Rect::new(r.x * zoom, r.y * zoom, r.width * zoom, r.height * zoom));
        });
    }

    /// A handle other threads use to ask for a frame.
    pub fn waker(&self) -> Waker {
        self.state(|s| s.waker.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, rect: Rect) -> Hit {
        Hit {
            id: ElementId::new(name),
            rect,
            on_click: None,
            focusable: true,
            takes_text: false,
            disabled: false,
            parent: None,
            scroll_max: None,
            sideways: false,
            captures: false,
            thumb: None,
            cursor: None,
        }
    }

    fn state_with(hits: Vec<Hit>) -> State {
        State {
            hits,
            ..State::new(Theme::dark())
        }
    }

    #[test]
    fn a_press_and_release_on_one_element_clicks_it() {
        let mut s = state_with(vec![hit("a", Rect::new(0.0, 0.0, 10.0, 10.0))]);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert_eq!(s.ids.clicked, ElementId::new("a"));
        assert_eq!(s.ids.focused, ElementId::new("a"));
    }

    #[test]
    fn a_drag_the_system_takes_over_ends_the_press_without_a_click() {
        let mut s = state_with(vec![hit("a", Rect::new(0.0, 0.0, 10.0, 10.0))]);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::DragOutStarted);
        assert!(s.dragging_out && !s.mouse_down);
        s.handle(InputEvent::DragOutEnded);
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert!(!s.dragging_out && s.ids.clicked.is_none());
        // Let go of before the system took it: nothing is dragged anymore.
        s.handle(InputEvent::DragOutStarted);
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert!(!s.dragging_out);
    }

    #[test]
    fn files_over_the_window_move_the_mouse_until_they_are_dropped() {
        let mut s = state_with(Vec::new());
        let over = FilesOver {
            at: Point::new(7.0, 8.0),
            can_copy: true,
            can_move: false,
        };
        s.handle(InputEvent::FilesOver(over));
        assert_eq!((s.mouse, s.files_over), (over.at, Some(over)));
        s.end_frame();
        s.accepts = Some(DropAction::Copy);
        s.begin_frame(Size::new(100.0, 100.0), 1.0, 0.1);
        assert!(s.accepts.is_none() && s.files_over.is_some());
        let files = FilesDropped {
            uri_list: "file:///a\r\n".into(),
            action: DropAction::Copy,
        };
        s.handle(InputEvent::FilesDropped(files.clone()));
        assert_eq!(s.files_dropped, Some(files));
        assert!(s.files_over.is_some());
        s.end_frame();
        assert!(s.files_dropped.is_none() && s.files_over.is_none());
    }

    #[test]
    fn a_drag_lasts_from_the_press_to_the_frame_of_the_release() {
        let id = ElementId::new("a");
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let mut s = state_with(vec![hit("a", rect)]);
        s.rects.insert(id, rect);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.end_frame();
        s.handle(InputEvent::MouseMoved(Point::new(90.0, 7.0)));
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        s.handle(InputEvent::MouseMoved(Point::new(200.0, 7.0)));
        let (held, drag) = s.drag.expect("the drag ends after this frame");
        assert_eq!((held, drag.from, drag.released), (id, rect, true));
        assert_eq!(drag.moved(), Point::new(85.0, 2.0));
        s.end_frame();
        assert!(s.drag.is_none());
    }

    #[test]
    fn a_disabled_element_and_a_window_without_focus_have_no_drag() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let mut s = state_with(vec![hit("a", rect)]);
        s.rects.insert(ElementId::new("a"), rect);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::Focused(false));
        assert!(s.drag.is_none());
        s.hits[0].disabled = true;
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        assert!(s.drag.is_none());
    }

    #[test]
    fn the_cursor_is_that_of_the_held_element_or_of_the_nearest_ancestor_with_one() {
        let mut outer = hit("outer", Rect::new(0.0, 0.0, 50.0, 50.0));
        outer.cursor = Some(Cursor::ResizeRow);
        let mut inner = hit("inner", Rect::new(0.0, 0.0, 10.0, 10.0));
        inner.parent = Some(0);
        let mut s = state_with(vec![outer, inner]);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        assert_eq!(s.cursor(), Cursor::ResizeRow);
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::MouseMoved(Point::new(500.0, 5.0)));
        assert_eq!(s.cursor(), Cursor::ResizeRow);
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert_eq!(s.cursor(), Cursor::Default);
    }

    #[test]
    fn releasing_elsewhere_does_not_click() {
        let mut s = state_with(vec![hit("a", Rect::new(0.0, 0.0, 10.0, 10.0))]);
        s.handle(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::MouseMoved(Point::new(50.0, 5.0)));
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert!(s.ids.clicked.is_none());
    }

    #[test]
    fn the_topmost_element_takes_the_click() {
        let mut s = state_with(vec![
            hit("below", Rect::new(0.0, 0.0, 10.0, 10.0)),
            hit("above", Rect::new(0.0, 0.0, 10.0, 10.0)),
        ]);
        s.handle(InputEvent::MouseDown(MouseButton::Left));
        s.handle(InputEvent::MouseUp(MouseButton::Left));
        assert_eq!(s.ids.clicked, ElementId::new("above"));
    }

    #[test]
    fn tab_cycles_focus_both_ways() {
        let mut s = state_with(vec![
            hit("a", Rect::new(0.0, 0.0, 1.0, 1.0)),
            hit("b", Rect::new(0.0, 0.0, 1.0, 1.0)),
        ]);
        let tab = |s: &mut State| {
            s.handle(InputEvent::KeyDown {
                key: Key::Tab,
                repeat: false,
            })
        };
        tab(&mut s);
        assert_eq!(s.ids.focused, ElementId::new("a"));
        tab(&mut s);
        assert_eq!(s.ids.focused, ElementId::new("b"));
        s.handle(InputEvent::KeyDown {
            key: Key::Shift,
            repeat: false,
        });
        tab(&mut s);
        assert_eq!(s.ids.focused, ElementId::new("a"));
    }

    #[test]
    fn shortcuts_dispatch_their_action_instead_of_typing() {
        let mut s = state_with(Vec::new());
        let save = Action::new(7);
        s.shortcuts
            .push((Shortcut::parse("Ctrl+S").expect("valid"), save));
        for key in [Key::Ctrl, Key::S] {
            s.handle(InputEvent::KeyDown { key, repeat: false });
        }
        assert_eq!(s.actions, [save]);
        assert!(
            !s.input
                .iter()
                .any(|i| matches!(i, TypedInput::Key(p) if p.key == Key::S))
        );
    }

    #[test]
    fn the_wheel_scrolls_the_container_under_the_mouse_within_its_range() {
        let mut container = hit("list", Rect::new(0.0, 0.0, 100.0, 100.0));
        container.scroll_max = Some(50.0);
        let mut s = state_with(vec![container]);
        s.handle(InputEvent::MouseMoved(Point::new(10.0, 10.0)));
        s.handle(InputEvent::Scroll { x: 0.0, y: -1.0 });
        assert_eq!(s.scroll.peek(ElementId::new("list")), Some(40.0));
        s.handle(InputEvent::Scroll { x: 0.0, y: -1.0 });
        assert_eq!(s.scroll.peek(ElementId::new("list")), Some(50.0));
    }

    #[test]
    fn either_direction_of_the_wheel_scrolls_a_row_and_only_one_a_column() {
        let list = hit("list", Rect::new(0.0, 0.0, 100.0, 100.0));
        let tabs = Hit {
            parent: Some(0),
            sideways: true,
            scroll_max: Some(500.0),
            ..hit("tabs", Rect::new(0.0, 0.0, 100.0, 20.0))
        };
        let list = Hit {
            scroll_max: Some(500.0),
            ..list
        };
        let mut s = state_with(vec![list, tabs]);
        let at = |s: &State| ["tabs", "list"].map(|id| s.scroll.peek(ElementId::new(id)));
        s.handle(InputEvent::MouseMoved(Point::new(10.0, 10.0)));
        s.handle(InputEvent::Scroll { x: 0.0, y: -1.0 });
        s.handle(InputEvent::Scroll { x: -1.0, y: 0.0 });
        assert_eq!(at(&s), [Some(80.0), None]);
        s.handle(InputEvent::MouseMoved(Point::new(10.0, 50.0)));
        s.handle(InputEvent::Scroll { x: -1.0, y: 0.0 });
        s.handle(InputEvent::Scroll { x: 0.0, y: -1.0 });
        assert_eq!(at(&s), [Some(80.0), Some(40.0)]);
    }

    #[test]
    fn springs_move_toward_their_target_and_settle() {
        let mut s = State::new(Theme::dark());
        let id = ElementId::new("knob");
        s.begin_frame(Size::default(), 1.0, 1.0 / 60.0);
        assert_eq!(s.animate(id, 0.0), 0.0);
        let mut value = 0.0;
        for _ in 0..240 {
            s.begin_frame(Size::default(), 1.0, 1.0 / 60.0);
            value = s.animate(id, 1.0);
        }
        assert_eq!(value, 1.0);
        assert!(!s.animating);
    }

    #[test]
    fn springs_are_independent_of_frame_rate() {
        for motion in [crate::style::Motion::Subtle, crate::style::Motion::Fluid] {
            let (k, c) = motion.spring().expect("motion has spring");
            let (v1, vel1) = step_spring(0.0, 0.0, 100.0, k, c, 0.1);
            let mut v6 = 0.0;
            let mut vel6 = 0.0;
            for _ in 0..6 {
                (v6, vel6) = step_spring(v6, vel6, 100.0, k, c, 0.1 / 6.0);
            }
            let mut v100 = 0.0;
            let mut vel100 = 0.0;
            for _ in 0..100 {
                (v100, vel100) = step_spring(v100, vel100, 100.0, k, c, 0.001);
            }
            assert!((v1 - v6).abs() < 1e-3, "{motion:?}: {v1} vs {v6}");
            assert!((v1 - v100).abs() < 1e-3, "{motion:?}: {v1} vs {v100}");
            assert!(
                (vel1 - vel100).abs() < 1e-2,
                "{motion:?}: {vel1} vs {vel100}"
            );
        }
    }

    #[test]
    fn springs_do_not_overshoot_or_diverge_on_lag_spikes() {
        let mut s = State::new(Theme::dark());
        let id = ElementId::new("pill");
        s.begin_frame(Size::default(), 1.0, 0.016);
        assert_eq!(s.animate(id, 0.0), 0.0);
        // First frame after target change starts from rest.
        s.begin_frame(Size::default(), 1.0, 0.25);
        assert_eq!(s.animate(id, 100.0), 0.0);
        assert!(s.animating);

        let mut max_seen = 0.0f32;
        for dt in [0.05, 0.05, 0.1, 0.25, 1.0, 10.0] {
            s.begin_frame(Size::default(), 1.0, dt);
            let v = s.animate(id, 100.0);
            assert!(v >= 0.0, "spring bounced below start: {v}");
            max_seen = max_seen.max(v);
        }
        assert!(max_seen <= 100.2, "subtle spring overshot: {max_seen}");
        assert_eq!(s.animate(id, 100.0), 100.0);
        assert!(!s.animating);
    }

    #[test]
    fn step_spring_handles_critically_damped_and_overdamped_cases() {
        for (k, c) in [(100.0, 20.0), (100.0, 30.0)] {
            let (v_one, vel_one) = step_spring(0.0, 0.0, 100.0, k, c, 0.2);
            let (v_half, vel_half) = step_spring(0.0, 0.0, 100.0, k, c, 0.1);
            let (v_two, vel_two) = step_spring(v_half, vel_half, 100.0, k, c, 0.1);
            assert!((v_one - v_two).abs() < 1e-3, "{v_one} vs {v_two}");
            assert!((vel_one - vel_two).abs() < 1e-2, "{vel_one} vs {vel_two}");
            assert!(v_one > 0.0 && v_one <= 100.0);
        }
    }

    #[test]
    fn lend_returns_the_state_after_a_panic() {
        let mut state = Box::new(State::new(Theme::light()));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lend(&mut state, || panic!("view failed"));
        }));
        assert!(result.is_err());
        assert!(!state.theme.dark);
        assert!(with(|_| ()).is_none());
    }
}
