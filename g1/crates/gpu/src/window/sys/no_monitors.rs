//! No monitor list and no session lock: opening them fails with an error that says so.

use std::time::Duration;

use crate::error::{Error, Result};
use crate::window::{LockEvent, LockId, Monitor, MonitorEvent};

pub(crate) struct Monitors;

impl Monitors {
    pub(crate) fn open() -> Result<Monitors> {
        Err(Error::Window {
            message: "this platform has no monitor list".into(),
        })
    }

    pub(crate) fn list(&self) -> &[Monitor] {
        &[]
    }

    pub(crate) fn wait_events(&mut self, _: &mut Vec<MonitorEvent>, _: Duration) -> Result<()> {
        Ok(())
    }
}

pub(crate) enum Lock {}

impl Lock {
    pub(crate) fn open() -> Result<Lock> {
        Err(Error::Window {
            message: "this platform has no session lock".into(),
        })
    }

    pub(crate) fn window(&self, _: LockId) -> Option<&crate::window::Window> {
        match *self {}
    }

    pub(crate) fn monitor(&self, _: LockId) -> Option<&Monitor> {
        match *self {}
    }

    pub(crate) fn wait_events(&mut self, _: &mut Vec<LockEvent>, _: Duration) -> Result<()> {
        match *self {}
    }

    pub(crate) fn unlock(self) -> Result<()> {
        match self {}
    }
}

pub(crate) fn compositor_device() -> Option<crate::window::DrmNode> {
    None
}
