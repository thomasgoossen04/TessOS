//! The lock screen driver: a `SessionLock` with a `Ui` and renderer for each of its surfaces, all
//! showing one view. Once locked, a surface that fails to draw is made again rather than ending
//! the program, which would leave the session locked with nothing to unlock it.

use std::time::{Duration, Instant};

use g1_gpu::{
    Device, DeviceOptions, Event, LockEvent, LockId, PowerPreference, SessionLock, Surface,
    SurfaceOptions,
};

use super::renderer::Renderer;
use super::shown::Shown;
use super::{forced_scale, translate};
use crate::Error;
use crate::geom::Size;
use crate::theme::Theme;
use crate::ui::{Ui, View};

/// Time between frames while something animates. Surfaces don't wait for vsync: that could hang
/// every monitor on one that is switched off.
const FRAME: Duration = Duration::from_millis(16);
const RETRY: Duration = Duration::from_millis(500);
/// Failures in a row after which a surface's error is returned.
const ATTEMPTS: u32 = 20;

#[derive(Clone, Debug)]
pub struct LockOptions {
    pub theme: Theme,
    /// As [`crate::AppOptions::scale`].
    pub scale: f32,
    /// Called once the compositor confirms that only the lock screen is shown, which is when it
    /// is safe to suspend.
    pub on_locked: Option<fn()>,
    /// As [`crate::AppOptions::storage_id`]; `"g1-lock"` when `None`.
    pub storage_id: Option<String>,
}

impl Default for LockOptions {
    fn default() -> LockOptions {
        LockOptions {
            theme: Theme::dark(),
            scale: 0.0,
            on_locked: None,
            storage_id: None,
        }
    }
}

struct Screen {
    id: LockId,
    ui: Ui,
    gpu: Option<(Surface, Renderer)>,
    shown: Shown,
    failures: u32,
    size: (u32, u32),
    scale: f32,
    /// Changed by something `Ui` doesn't know of: a new surface or input to another screen.
    dirty: bool,
    drawn: Instant,
    wake_at: Option<Instant>,
}

impl Screen {
    /// When this screen next wants a frame.
    fn due(&self, now: Instant) -> Option<Instant> {
        if self.gpu.is_none() {
            return Some(self.drawn + RETRY);
        }
        if self.dirty || self.ui.needs_frame() {
            return Some((self.drawn + FRAME).max(now));
        }
        self.wake_at
    }

    fn draw(
        &mut self,
        lock: &SessionLock,
        device: &Device,
        view: &mut dyn View,
    ) -> Result<(), g1_gpu::Error> {
        let Some(window) = lock.window(self.id) else {
            return Ok(());
        };
        if self.gpu.is_none() {
            let surface = device.create_surface(window, SurfaceOptions { vsync: false })?;
            let renderer = Renderer::new(device, surface.format()?)?;
            self.size = window.size();
            surface.resize(self.size.0, self.size.1)?;
            self.gpu = Some((surface, renderer));
            self.shown.forget();
        }
        let Some((surface, renderer)) = &mut self.gpu else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = (now - self.drawn).as_secs_f32();
        self.drawn = now;
        self.dirty = false;
        let logical = Size::new(
            self.size.0 as f32 / self.scale,
            self.size.1 as f32 / self.scale,
        );
        self.ui.frame(view, logical, self.scale, dt);
        let list = self.ui.draw_list();
        if !self.shown.is(list, self.ui.animating()) {
            let frame = surface.acquire()?;
            renderer.draw(list, frame.texture(), false)?;
            frame.present()?;
            self.shown.set(list);
        }
        self.wake_at = self.ui.wake_in().map(|delay| now + delay);
        Ok(())
    }
}

/// Locks the session and shows `view` on every monitor, also those plugged in while locked, until
/// the view calls `Cx::close`, which unlocks. The view is built once per monitor, with that
/// monitor's size as the viewport; its state is shared. If the program panics, is killed or
/// returns an error after locking, the session stays locked.
pub fn run_lock(view: &mut dyn View, options: LockOptions) -> Result<(), Error> {
    crate::store::set_app_id(options.storage_id.as_deref().unwrap_or("g1-lock"));
    // Everything that can fail for want of a GPU fails before the session is locked.
    let device = Device::open(DeviceOptions {
        power: PowerPreference::LowPower,
        present: true,
        ..DeviceOptions::default()
    })?;
    let mut lock = SessionLock::lock()?;
    let forced = forced_scale(options.scale);
    let mut screens: Vec<Screen> = Vec::new();
    let mut events = Vec::new();
    let mut locked = false;
    loop {
        let now = Instant::now();
        let next = screens.iter().filter_map(|s| s.due(now)).min();
        let timeout = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        });
        lock.wait_events(&mut events, timeout)?;
        let mut input = false;
        for event in events.drain(..) {
            match event {
                LockEvent::Locked => {
                    locked = true;
                    if let Some(notify) = options.on_locked {
                        notify();
                    }
                }
                LockEvent::Opened(id) => {
                    let window = lock.window(id);
                    screens.push(Screen {
                        id,
                        ui: Ui::new(options.theme),
                        gpu: None,
                        shown: Shown::default(),
                        failures: 0,
                        size: window.map_or((0, 0), |w| w.size()),
                        scale: forced.unwrap_or_else(|| window.map_or(1.0, |w| w.scale())),
                        dirty: true,
                        // Due at once.
                        drawn: Instant::now() - RETRY,
                        wake_at: None,
                    });
                }
                LockEvent::Closed(id) => screens.retain(|s| s.id != id),
                LockEvent::Surface(id, event) => {
                    let Some(screen) = screens.iter_mut().find(|s| s.id == id) else {
                        continue;
                    };
                    match event {
                        Event::Resized { width, height } => {
                            screen.size = (width, height);
                            screen.scale = forced
                                .unwrap_or_else(|| lock.window(id).map_or(1.0, |w| w.scale()));
                            screen.dirty = true;
                            screen.shown.forget();
                            if let Some((surface, _)) = &screen.gpu
                                && surface.resize(width, height).is_err()
                            {
                                screen.gpu = None;
                            }
                        }
                        other => {
                            if let Some(translated) = translate(other, screen.scale) {
                                screen.ui.push_event(translated);
                                input = true;
                            }
                        }
                    }
                }
                LockEvent::Finished => {
                    lock.unlock()?;
                    return if locked {
                        Ok(())
                    } else {
                        Err(g1_gpu::Error::Window {
                            message: "the compositor refused to lock the session".into(),
                        }
                        .into())
                    };
                }
            }
        }
        if input {
            // The screen that got the input goes first, so the others show what it changed.
            screens.sort_by_key(|s| !s.ui.needs_frame());
            screens.iter_mut().for_each(|s| s.dirty = true);
        }
        let now = Instant::now();
        for screen in &mut screens {
            if screen.due(now).is_none_or(|at| at > now) {
                continue;
            }
            match screen.draw(&lock, &device, view) {
                Ok(()) => screen.failures = 0,
                Err(error) => {
                    screen.gpu = None;
                    screen.drawn = now;
                    screen.failures += 1;
                    if screen.failures >= ATTEMPTS {
                        return Err(error.into());
                    }
                }
            }
            if screen.ui.close_requested() {
                device.wait_idle()?;
                lock.unlock()?;
                return Ok(());
            }
        }
    }
}
