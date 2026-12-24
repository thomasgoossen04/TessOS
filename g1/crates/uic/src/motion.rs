//! How overlays come and go: `presence` keeps something on screen while it leaves, and the
//! overlay components read how far in they are from it.

use std::cell::Cell;

use g1_ui::{Element, ElementId, Key, Motion, with_cx};

#[derive(Clone, Copy)]
pub(crate) struct Phase {
    /// `0.0` gone, `1.0` in place; a fluid spring passes `1.0` for a moment.
    pub(crate) progress: f32,
    pub(crate) leaving: bool,
}

thread_local! {
    static PRESENCE: Cell<Option<Phase>> = const { Cell::new(None) };
}

/// Builds an overlay while it is `open` and for as long after as it takes to animate out. Call it
/// every frame, open or not: drawers, dialogs and the command palette built inside follow it.
pub fn presence(id: &str, open: bool, build: impl FnOnce() -> Element) -> Option<Element> {
    let key = ElementId::new(id);
    let target = if open { 1.0 } else { 0.0 };
    let progress = with_cx(|cx| cx.animate(key, target)).unwrap_or(target);
    if !open && progress < 0.02 {
        return None;
    }
    let _restore = Restore(PRESENCE.replace(Some(Phase {
        progress,
        leaving: !open,
    })));
    Some(build())
}

struct Restore(Option<Phase>);

impl Drop for Restore {
    fn drop(&mut self) {
        PRESENCE.set(self.0);
    }
}

/// The phase of the overlay being built: from `presence`, or coming in under `name`.
pub(crate) fn phase(name: &str) -> Phase {
    PRESENCE.get().unwrap_or_else(|| Phase {
        progress: with_cx(|cx| {
            let key = cx.named_id(name);
            cx.appear(key)
        })
        .unwrap_or(1.0),
        leaving: false,
    })
}

thread_local! {
    static PERSISTENT: Cell<bool> = const { Cell::new(false) };
    static ESCAPE_TAKEN: Cell<u64> = const { Cell::new(0) };
}

/// Builds overlays that Escape and a click outside leave open, for questions that need an answer:
/// `persistent(|| alert_dialog(..))`.
pub fn persistent<R>(build: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            PERSISTENT.set(self.0);
        }
    }
    let _restore = Restore(PERSISTENT.replace(true));
    build()
}

/// Whether Escape was pressed and nothing built earlier in this frame has used it, so that one
/// press closes one thing, the innermost first.
pub(crate) fn take_escape() -> bool {
    let Some((frame, pressed)) = with_cx(|cx| {
        let pressed = cx.key_presses().iter().any(|k| k.key == Key::Escape);
        (cx.time().to_bits(), pressed)
    }) else {
        return false;
    };
    pressed && ESCAPE_TAKEN.replace(frame) != frame
}

/// Closes an overlay on Escape or a click on `outside`, unless it is persistent or leaving.
pub(crate) fn dismiss(outside: ElementId, leaving: bool, open: &mut bool) {
    if leaving || PERSISTENT.get() {
        return;
    }
    let clicked = with_cx(|cx| cx.is_clicked(outside)).unwrap_or(false);
    if clicked || take_escape() {
        *open = false;
        with_cx(|cx| cx.request_redraw());
    }
}

/// How far something travels on its way in.
pub(crate) fn travel(subtle: f32, fluid: f32) -> f32 {
    match with_cx(|cx| cx.theme().motion).unwrap_or_default() {
        Motion::Off => 0.0,
        Motion::Subtle => subtle,
        Motion::Fluid => fluid,
    }
}

/// `body` revealed by height as `shown` goes from `0.0` to `1.0`; `None` while fully closed.
pub(crate) fn reveal(id: ElementId, shown: bool, body: Element) -> Option<Element> {
    let target = if shown { 1.0 } else { 0.0 };
    let progress = with_cx(|cx| cx.animate(id, target)).unwrap_or(target);
    if !shown && progress < 0.02 {
        return None;
    }
    let content = id.child(1);
    let body = g1_ui::column().id(content).shrink(0.0).child(body);
    let clip = g1_ui::column().clip().shrink(0.0).child(body);
    if shown && (progress - 1.0).abs() < 0.001 {
        return Some(clip);
    }
    let natural = with_cx(|cx| cx.rect_of(content))
        .flatten()
        .map_or(0.0, |r| r.height);
    Some(
        clip.height((natural * progress).max(0.0))
            .opacity(progress.clamp(0.0, 1.0)),
    )
}
