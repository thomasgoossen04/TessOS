//! Session history, notification lifetimes and the short-lived media display.

use crate::open::Program;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub(crate) struct Notice {
    pub(crate) id: u32,
    pub(crate) app: String,
    pub(crate) summary: String,
    pub(crate) body: String,
    pub(crate) transient: bool,
    pub(crate) active: bool,
    /// Shown even with Do not disturb on.
    pub(crate) urgent: bool,
    /// It has an action that a click on it asks for.
    pub(crate) clickable_action: bool,
    pub(crate) program: Program,
    /// The sender's name on the bus.
    pub(crate) sender: String,
    deadline: Option<Instant>,
}

#[derive(Clone, Debug)]
pub(crate) struct Osd {
    pub(crate) kind: String,
    pub(crate) text: String,
    pub(crate) percent: Option<u32>,
}

#[derive(Default)]
pub(crate) struct State {
    next: u32,
    notices: VecDeque<Notice>,
    osd: Option<(Osd, Instant)>,
    pub(crate) history: bool,
    pub(crate) quiet: bool,
    pub(crate) closed: Vec<(u32, u32)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Panel {
    Popup(Notice),
    History(Vec<Notice>, bool),
    Display(Osd),
}

impl State {
    pub(crate) fn notify(&mut self, mut notice: Notice) -> u32 {
        if let Some(i) = self
            .notices
            .iter()
            .position(|n| n.active && n.id == notice.id)
        {
            self.notices.remove(i);
        } else {
            loop {
                self.next = self.next.wrapping_add(1).max(1);
                if !self.notices.iter().any(|n| n.id == self.next) {
                    break;
                }
            }
            notice.id = self.next;
        }
        let (id, urgent) = (notice.id, notice.urgent);
        self.notices.push_front(notice);
        if self.notices.len() > LIMIT
            && let Some(old) = self.notices.pop_back()
            && old.active
        {
            self.closed.push((old.id, 4));
        }
        if self.quiet && !urgent || self.history {
            self.close(id, 1);
        }
        id
    }

    pub(crate) fn close(&mut self, id: u32, reason: u32) -> bool {
        let Some(n) = self.notices.iter_mut().find(|n| n.id == id && n.active) else {
            return false;
        };
        n.deadline = None;
        n.active = false;
        self.closed.push((id, reason));
        if n.transient || reason == 3 {
            self.notices.retain(|n| n.id != id);
        }
        true
    }

    /// Keeps who sent a notification, by the name the bus gave them.
    pub(crate) fn sent_by(&mut self, id: u32, sender: &str) {
        if let Some(n) = self.notices.iter_mut().find(|n| n.id == id) {
            n.sender = sender.to_owned();
        }
    }

    /// A click on a notification, on the screen or in history: closes it and the history, and
    /// gives what it was.
    pub(crate) fn activate(&mut self, id: u32) -> Option<Notice> {
        let notice = self.notices.iter().find(|n| n.id == id)?.clone();
        self.history = false;
        self.close(id, 2);
        Some(notice)
    }

    pub(crate) fn dismiss_all(&mut self) {
        while let Some(n) = self.notices.iter().find(|n| n.active) {
            self.close(n.id, 2);
        }
    }

    /// Do not disturb: what is on the screen goes to history too.
    pub(crate) fn set_quiet(&mut self, on: bool) {
        self.quiet = on;
        if on {
            self.dismiss_all();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.dismiss_all();
        self.notices.clear();
    }

    pub(crate) fn display(&mut self, osd: Osd, now: Instant) {
        self.osd = Some((osd, now + Duration::from_millis(1500)));
    }

    pub(crate) fn expire(&mut self, now: Instant) {
        if self.osd.as_ref().is_some_and(|(_, end)| *end <= now) {
            self.osd = None;
        }
        while let Some(n) = self
            .notices
            .iter()
            .find(|n| n.deadline.is_some_and(|end| end <= now))
        {
            self.close(n.id, 1);
        }
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.notices
            .iter()
            .filter_map(|n| n.deadline)
            .chain(self.osd.as_ref().map(|(_, end)| *end))
            .min()
    }

    pub(crate) fn panel(&self) -> Option<Panel> {
        if let Some((osd, _)) = &self.osd {
            return Some(Panel::Display(osd.clone()));
        }
        if self.history {
            return Some(Panel::History(
                self.notices.iter().cloned().collect(),
                self.quiet,
            ));
        }
        self.notices
            .iter()
            .find(|n| n.active)
            .cloned()
            .map(Panel::Popup)
    }
}

impl Notice {
    pub(crate) fn new(
        id: u32,
        app: &str,
        summary: &str,
        body: &str,
        transient: bool,
        timeout: i32,
        now: Instant,
    ) -> Self {
        let millis = if timeout < 0 { 5000 } else { timeout as u64 };
        Self {
            id,
            app: app.chars().take(80).collect(),
            summary: summary.chars().take(256).collect(),
            body: body.chars().take(2048).collect(),
            transient,
            active: true,
            urgent: false,
            clickable_action: false,
            program: Program {
                name: app.to_owned(),
                ..Program::default()
            },
            sender: String::new(),
            deadline: (millis != 0).then(|| now + Duration::from_millis(millis)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_closes_the_notification_and_the_history() {
        let now = Instant::now();
        let mut state = State::default();
        let id = state.notify(Notice::new(0, "app", "message", "", false, 0, now));
        assert_eq!(
            state.activate(id).map(|n| n.summary).as_deref(),
            Some("message")
        );
        assert!(state.panel().is_none());
        assert_eq!(state.closed, [(id, 2)]);
        // Again from history, where it stays.
        state.history = true;
        assert!(state.activate(id).is_some());
        assert!(!state.history);
        assert_eq!(state.closed, [(id, 2)]);
        assert!(state.activate(id + 1).is_none());
    }

    #[test]
    fn replacement_resets_deadline_and_preserves_id() {
        let now = Instant::now();
        let mut state = State::default();
        let id = state.notify(Notice::new(0, "app", "first", "", false, 100, now));
        assert_ne!(id, 0);
        assert_eq!(
            state.notify(Notice::new(id, "app", "second", "", false, -1, now)),
            id
        );
        assert_eq!(state.notices.len(), 1);
        state.expire(now + Duration::from_secs(1));
        assert!(matches!(state.panel(), Some(Panel::Popup(n)) if n.summary == "second"));
        state.expire(now + Duration::from_secs(5));
        assert!(state.panel().is_none());
        assert_eq!(state.closed, [(id, 1)]);
        assert!(!state.close(id, 3));
        assert_eq!(state.notices.len(), 1);
    }

    #[test]
    fn persistent_popup_returns_after_media_and_transient_leaves_no_history() {
        let now = Instant::now();
        let mut state = State::default();
        let id = state.notify(Notice::new(0, "app", "persistent", "", false, 0, now));
        let other = state.notify(Notice::new(0, "app", "short", "", true, 500, now));
        state.display(
            Osd {
                kind: "volume".into(),
                text: "Volume".into(),
                percent: Some(40),
            },
            now,
        );
        assert!(matches!(state.panel(), Some(Panel::Display(_))));
        state.expire(now + Duration::from_secs(10));
        assert!(matches!(state.panel(), Some(Panel::Popup(n)) if n.id == id));
        assert_eq!(state.closed, [(other, 1)]);
        assert_eq!(state.notices.len(), 1);
        assert!(state.close(id, 2));
        assert!(state.deadline().is_none());
    }

    #[test]
    fn quiet_keeps_bounded_history_and_media_feedback() {
        let now = Instant::now();
        let mut state = State {
            quiet: true,
            ..Default::default()
        };
        for _ in 0..LIMIT + 3 {
            state.notify(Notice::new(0, "app", "quiet", "", false, -1, now));
        }
        assert!(state.panel().is_none());
        let mut urgent = Notice::new(0, "app", "urgent", "", false, 0, now);
        urgent.urgent = true;
        let id = state.notify(urgent);
        assert!(matches!(state.panel(), Some(Panel::Popup(n)) if n.id == id));
        assert!(state.close(id, 2));
        assert!(state.panel().is_none());
        state.history = true;
        assert!(matches!(state.panel(), Some(Panel::History(items, true)) if items.len() == LIMIT));
        state.clear();
        assert!(state.notices.is_empty());
        state.display(
            Osd {
                kind: "media".into(),
                text: "Paused".into(),
                percent: None,
            },
            now,
        );
        assert!(matches!(state.panel(), Some(Panel::Display(_))));
    }
}
