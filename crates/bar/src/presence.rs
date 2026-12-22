//! Whether a panel is on the screen, by its mode on an OLED monitor (`tess_ui::oled`): the delays,
//! what Hyprland says about the mouse and the windows, and the small moves of its contents.

use crate::hypr;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tess_bar::Edge;
use tess_ui::oled::{PanelMode, Protection};

/// How often Hyprland is asked, while something has to be known.
const LOOK: Duration = Duration::from_millis(200);
/// How often what a panel holds moves.
const SHIFT: Duration = Duration::from_secs(180);
/// Where it moves, along the edge and across it, in pixels.
const PLACES: [(f32, f32); 8] = [
    (0.0, 0.0),
    (2.0, 0.0),
    (3.0, 1.0),
    (1.0, 1.0),
    (-1.0, 1.0),
    (-3.0, 0.0),
    (-2.0, -1.0),
    (0.0, -1.0),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Show {
    Bright,
    Dimmed,
    Hidden,
}

/// What holds a panel on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Held {
    pub(crate) mouse: bool,
    pub(crate) menu: bool,
    /// A window is where the panel goes.
    pub(crate) covered: bool,
}

pub(crate) struct Presence {
    pub(crate) show: Show,
    target: Show,
    since: Instant,
}

impl Presence {
    pub(crate) fn new(now: Instant) -> Presence {
        Presence {
            show: Show::Bright,
            target: Show::Bright,
            since: now,
        }
    }

    /// How the panel shows at `now`, and when to ask again while a delay runs.
    pub(crate) fn step(
        &mut self,
        now: Instant,
        mode: PanelMode,
        protection: &Protection,
        held: Held,
    ) -> (Show, Option<Duration>) {
        let hide = protection.hide_delay;
        let (target, delay) = match mode {
            PanelMode::Always => (Show::Bright, 0),
            _ if held.menu => (Show::Bright, 0),
            _ if held.mouse && self.show == Show::Hidden => (Show::Bright, protection.reveal_delay),
            _ if held.mouse => (Show::Bright, 0),
            PanelMode::Overlap if !held.covered => (Show::Bright, 0),
            PanelMode::Dim => (Show::Dimmed, hide),
            PanelMode::AutoHide | PanelMode::Overlap => (Show::Hidden, hide),
        };
        if target != self.target {
            self.target = target;
            self.since = now;
        }
        if self.show == target {
            return (target, None);
        }
        let delay = Duration::from_millis(delay.into());
        let waited = now.saturating_duration_since(self.since);
        if waited >= delay {
            self.show = target;
            (target, None)
        } else {
            (self.show, Some(delay - waited))
        }
    }
}

/// The place of a panel on its monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    pub(crate) edge: Edge,
    /// Logical pixels from the edge of the monitor, the margin included.
    pub(crate) depth: f64,
    /// Along the edge, in its middle; the whole edge without it.
    pub(crate) length: Option<f64>,
}

/// `x`, `y`, width and height, in Hyprland's logical pixels.
pub(crate) type Area = [f64; 4];

impl Place {
    pub(crate) fn area(&self, [x, y, width, height]: Area) -> Area {
        let span = |start: f64, room: f64| {
            let length = self.length.unwrap_or(room).min(room);
            (start + (room - length) / 2.0, length)
        };
        match self.edge {
            Edge::Top | Edge::Bottom => {
                let (x, length) = span(x, width);
                let from = if self.edge == Edge::Top {
                    y
                } else {
                    y + height - self.depth
                };
                [x, from, length, self.depth]
            }
            Edge::Left | Edge::Right => {
                let (y, length) = span(y, height);
                let from = if self.edge == Edge::Left {
                    x
                } else {
                    x + width - self.depth
                };
                [from, y, self.depth, length]
            }
        }
    }
}

/// What has to be known about the desktop; nothing is asked while both are none.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Question {
    /// Whether the mouse is here.
    pub(crate) mouse: Option<Place>,
    /// Whether a window is here.
    pub(crate) windows: Option<Place>,
    /// How far a floating window's title bar reaches above it.
    pub(crate) title: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Answer {
    pub(crate) mouse: bool,
    pub(crate) covered: bool,
}

/// Asks Hyprland on a thread of its own. g1 doesn't say when the mouse leaves a surface.
#[derive(Clone, Default)]
pub(crate) struct Watch(Arc<(Mutex<Asked>, Condvar)>);

#[derive(Default)]
struct Asked {
    question: Question,
    /// It was asked again since the last answer, which then counts even when it is the same.
    again: bool,
}

impl Watch {
    pub(crate) fn ask(&self, question: &Question) {
        let mut current = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if current.question != *question {
            current.question.clone_from(question);
            current.again = true;
            self.0.1.notify_all();
        }
    }

    /// Passes on each answer that differs from the last one, with its question. Ends when
    /// `answered` returns false.
    pub(crate) fn start(
        &self,
        monitor: String,
        answered: impl Fn(Question, Answer) -> bool + Send + 'static,
    ) {
        let watch = self.clone();
        std::thread::spawn(move || {
            let mut last = None;
            loop {
                let question = {
                    let mut current = watch.0.0.lock().unwrap_or_else(PoisonError::into_inner);
                    while current.question.mouse.is_none() && current.question.windows.is_none() {
                        current = watch
                            .0
                            .1
                            .wait(current)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                    if std::mem::take(&mut current.again) {
                        last = None;
                    }
                    current.question.clone()
                };
                let answer = hypr::look(&monitor, &question).unwrap_or_default();
                let now = Some((question, answer));
                if now != last {
                    last.clone_from(&now);
                    if let Some((question, answer)) = now
                        && !answered(question, answer)
                    {
                        return;
                    }
                }
                std::thread::sleep(LOOK);
            }
        });
    }
}

/// The small moves of what a panel holds.
pub(crate) struct Shift {
    step: usize,
    at: Instant,
}

impl Shift {
    pub(crate) fn new(now: Instant) -> Shift {
        Shift { step: 0, at: now }
    }

    /// The offset right and down at `now`, and when to ask again. It waits while the panel is
    /// `used`, and stays within `room`, the padding right and down.
    pub(crate) fn offset(
        &mut self,
        now: Instant,
        used: bool,
        vertical: bool,
        room: (f32, f32),
    ) -> ((f32, f32), Option<Duration>) {
        if !used && now.saturating_duration_since(self.at) >= SHIFT {
            self.step = (self.step + 1) % PLACES.len();
            self.at = now;
        }
        let (along, across) = PLACES[self.step];
        let (x, y) = if vertical {
            (across, along)
        } else {
            (along, across)
        };
        let left = SHIFT.saturating_sub(now.saturating_duration_since(self.at));
        let within = |v: f32, room: f32| v.clamp(-room.max(0.0), room.max(0.0));
        // Once it is due, the mouse leaving brings the next frame.
        let again = (!left.is_zero()).then_some(left);
        ((within(x, room.0), within(y, room.1)), again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const MOUSE: Held = Held {
        mouse: true,
        menu: false,
        covered: false,
    };
    const COVERED: Held = Held {
        mouse: false,
        menu: false,
        covered: true,
    };

    #[test]
    fn a_hidden_panel_waits_for_both_delays() {
        let start = Instant::now();
        let p = Protection::default();
        let mut presence = Presence::new(start);
        let mut at = |ms: u32, held| presence.step(start + MS * ms, PanelMode::AutoHide, &p, held);
        assert_eq!(at(0, Held::default()), (Show::Bright, Some(MS * 800)));
        // The mouse came by, so the wait starts again.
        assert_eq!(at(700, MOUSE), (Show::Bright, None));
        assert_eq!(at(900, Held::default()), (Show::Bright, Some(MS * 800)));
        assert_eq!(at(1700, Held::default()), (Show::Hidden, None));
        assert_eq!(at(2000, MOUSE), (Show::Hidden, Some(MS * 150)));
        assert_eq!(at(2100, Held::default()), (Show::Hidden, None));
        assert_eq!(at(3000, MOUSE), (Show::Hidden, Some(MS * 150)));
        assert_eq!(at(3150, MOUSE), (Show::Bright, None));
    }

    #[test]
    fn an_open_menu_keeps_a_panel_and_windows_only_hide_one_that_makes_way() {
        let start = Instant::now();
        let p = Protection::default();
        let later = start + MS * 5000;
        let menu = Held {
            menu: true,
            ..COVERED
        };
        for (mode, held, show) in [
            (PanelMode::Always, COVERED, Show::Bright),
            (PanelMode::Dim, Held::default(), Show::Dimmed),
            (PanelMode::Dim, MOUSE, Show::Bright),
            (PanelMode::Overlap, Held::default(), Show::Bright),
            (PanelMode::Overlap, COVERED, Show::Hidden),
            (PanelMode::Overlap, menu, Show::Bright),
            (PanelMode::AutoHide, menu, Show::Bright),
        ] {
            let mut presence = Presence::new(start);
            presence.step(start, mode, &p, held);
            assert_eq!(presence.step(later, mode, &p, held).0, show, "{mode:?}");
        }
    }

    #[test]
    fn places_lie_along_their_edge() {
        let monitor = [1920.0, 100.0, 1000.0, 500.0];
        let area = |edge, length| {
            Place {
                edge,
                depth: 40.0,
                length,
            }
            .area(monitor)
        };
        assert_eq!(area(Edge::Top, None), [1920.0, 100.0, 1000.0, 40.0]);
        let dock = area(Edge::Bottom, Some(200.0));
        assert_eq!(dock, [2320.0, 560.0, 200.0, 40.0]);
        assert_eq!(area(Edge::Left, Some(900.0)), [1920.0, 100.0, 40.0, 500.0]);
        assert_eq!(area(Edge::Right, None), [2880.0, 100.0, 40.0, 500.0]);
    }

    #[test]
    fn contents_move_within_the_padding_and_not_while_used() {
        let start = Instant::now();
        let mut shift = Shift::new(start);
        let room = (10.0, 0.5);
        let still = shift.offset(start + SHIFT / 2, false, false, room);
        assert_eq!(still, ((0.0, 0.0), Some(SHIFT / 2)));
        let used = shift.offset(start + SHIFT * 2, true, false, room);
        assert_eq!(used, ((0.0, 0.0), None));
        let mut now = start + SHIFT * 2;
        let mut seen = Vec::new();
        for _ in PLACES {
            let ((x, y), again) = shift.offset(now, false, true, room);
            assert!(x.abs() <= 3.0 && y.abs() <= 0.5);
            assert_eq!(again, Some(SHIFT));
            seen.push((x, y));
            now += SHIFT;
        }
        assert_eq!(seen.last(), Some(&(0.0, 0.0)));
        assert!(seen.iter().any(|place| *place != (0.0, 0.0)));
    }
}
