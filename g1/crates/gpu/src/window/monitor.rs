//! `Monitors`: the monitors of the desktop, and when they come, go and change.

use std::time::Duration;

use super::sys;
use crate::error::Result;

/// One monitor as the desktop lays it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// The connector name, such as `DP-1`: what [`crate::LayerOptions::monitor`] takes. It stays
    /// the same when the same monitor is plugged into the same connector again.
    pub name: String,
    /// What the monitor calls itself, for showing to people.
    pub description: String,
    /// Top left corner in the desktop, in logical pixels.
    pub position: (i32, i32),
    /// Size in logical pixels, after rotation: what a surface covering the monitor has.
    pub size: (u32, u32),
    /// Size in the monitor's own pixels, after rotation.
    pub pixel_size: (u32, u32),
    /// Pixels per logical pixel.
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MonitorEvent {
    Added(Monitor),
    /// The monitor's name is unchanged and something else about it isn't.
    Changed(Monitor),
    Removed(Monitor),
}

/// A connection that keeps the list of monitors up to date.
pub struct Monitors {
    sys: sys::Monitors,
}

impl Monitors {
    /// Fails with `Error::Window` where monitors can't be listed: without a Wayland compositor.
    pub fn open() -> Result<Monitors> {
        Ok(Monitors {
            sys: sys::Monitors::open()?,
        })
    }

    /// The monitors as of the last `open`, `poll_events` or `wait_events`.
    pub fn list(&self) -> &[Monitor] {
        self.sys.list()
    }

    /// Appends what changed since the last call, without waiting.
    pub fn poll_events(&mut self, out: &mut Vec<MonitorEvent>) -> Result<()> {
        self.sys.wait_events(out, Duration::ZERO)
    }

    /// Like `poll_events`, but sleeps until something changes or `timeout` passes.
    pub fn wait_events(&mut self, out: &mut Vec<MonitorEvent>, timeout: Duration) -> Result<()> {
        self.sys.wait_events(out, timeout)
    }
}
