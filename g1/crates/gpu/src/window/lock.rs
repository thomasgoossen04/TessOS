//! `SessionLock`: locks the desktop session and owns a lock surface on every monitor.

use std::time::Duration;

use super::{Event, Monitor, Window, sys};
use crate::error::Result;

/// One lock surface of a `SessionLock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LockId(pub(crate) u32);

#[derive(Clone, Debug, PartialEq)]
pub enum LockEvent {
    /// The compositor shows nothing but the lock surfaces from now on.
    Locked,
    /// A lock surface is ready to be drawn: one for each monitor, also those plugged in later.
    Opened(LockId),
    /// Its monitor is gone. Drop the `Surface` made for it.
    Closed(LockId),
    /// Input or a new size for one surface.
    Surface(LockId, Event),
    /// The compositor ended the lock itself; call `unlock`.
    Finished,
}

/// A locked session (`ext-session-lock-v1`). Only [`SessionLock::unlock`] unlocks it: dropping
/// this value, a panic or the program dying leaves the session locked.
pub struct SessionLock {
    sys: sys::Lock,
}

impl SessionLock {
    /// Asks the compositor to lock. `Error::Window` when it can't: no Wayland compositor, one
    /// without the protocol, or another lock holding the session. `LockEvent::Locked` follows,
    /// which the compositor may hold back until the surfaces have been drawn.
    pub fn lock() -> Result<SessionLock> {
        Ok(SessionLock {
            sys: sys::Lock::open()?,
        })
    }

    /// Appends the events that arrived, without waiting.
    pub fn poll_events(&mut self, out: &mut Vec<LockEvent>) -> Result<()> {
        self.sys.wait_events(out, Duration::ZERO)
    }

    /// Like `poll_events`, but sleeps until at least one event arrives or `timeout` passes.
    pub fn wait_events(&mut self, out: &mut Vec<LockEvent>, timeout: Duration) -> Result<()> {
        self.sys.wait_events(out, timeout)
    }

    /// The surface as a window, for `Device::create_surface`, `size` and `scale`. `None` once
    /// closed.
    pub fn window(&self, id: LockId) -> Option<&Window> {
        self.sys.window(id)
    }

    /// The monitor the surface covers.
    pub fn monitor(&self, id: LockId) -> Option<&Monitor> {
        self.sys.monitor(id)
    }

    /// Unlocks the session and returns once the compositor has done so.
    pub fn unlock(self) -> Result<()> {
        self.sys.unlock()
    }
}
