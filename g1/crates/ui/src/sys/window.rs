//! The desktop driver: a `g1-gpu` window and device around a `Ui`. It sleeps until input arrives
//! or the UI asks for a frame (animation, redraw, timer) and draws each `DrawList` with the renderer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g1_gpu::{Device, DeviceOptions, Event, PowerPreference, SurfaceOptions, Window};

use crate::Error;
use crate::desktop::renderer::Renderer;
use crate::desktop::{AppOptions, forced_scale, translate};
use crate::event::{Cursor, InputEvent};
use crate::geom::Size;
use crate::ui::{Ui, View};

/// How often the view of a window that the compositor shows no frames of is still built, so that it
/// goes on handling input, wakes and timers.
const HIDDEN_FRAME: Duration = Duration::from_millis(100);

pub(crate) fn run(view: &mut dyn View, options: AppOptions) -> Result<(), Error> {
    let device = Device::open(DeviceOptions {
        power: PowerPreference::LowPower,
        present: true,
        ..DeviceOptions::default()
    })?;
    let transparent = options.window.transparent;
    let is_layer = options.window.linux.layer.is_some();
    let mut window = Window::open(options.window.clone())?;
    let surface = device.create_surface(
        &window,
        SurfaceOptions {
            vsync: options.vsync,
        },
    )?;
    let mut renderer = Renderer::new(&device, surface.format()?)?;
    let forced = forced_scale(options.scale);
    let mut scale = forced.unwrap_or_else(|| window.scale());
    let mut ui = Ui::new(options.theme);
    let woken = Arc::new(AtomicBool::new(false));
    let (flag, waker) = (woken.clone(), window.waker());
    ui.set_waker(crate::Waker::new(move || {
        flag.store(true, Ordering::Release);
        waker.wake();
    }));
    #[cfg(feature = "dialog")]
    ui.set_parent_window(window.portal_handle().unwrap_or_default());
    let mut events = Vec::new();
    let mut size = window.size();
    let mut last_frame = Instant::now();
    let mut wake_at: Option<Instant> = None;
    let mut frames = 0u64;
    let mut cursor = Cursor::default();
    // A frame is owed for something other than input, which `ui` keeps track of.
    let mut owed = true;
    // The latest frame was built while nothing could be shown.
    let mut unseen = false;
    loop {
        let now = Instant::now();
        let ready = !options.vsync || window.frame_ready();
        owed |= woken.swap(false, Ordering::AcqRel);
        let due = options.frame_limit.is_some()
            || owed
            || ui.needs_frame()
            || (unseen && ready)
            || wake_at.is_some_and(|at| at <= now);
        let next = if size.0 == 0 || size.1 == 0 {
            None
        } else if !due {
            wake_at
        } else if ready {
            Some(now)
        } else {
            Some(last_frame + HIDDEN_FRAME)
        };
        let draws = next.is_some_and(|at| at <= now);
        if draws {
            window.poll_events(&mut events)?;
        } else {
            let timeout = next.map_or(Duration::from_secs(3600), |at| at - now);
            window.wait_events(&mut events, timeout)?;
        }
        for event in events.drain(..) {
            match event {
                Event::CloseRequested => {
                    if is_layer || view.on_close() {
                        return finish(&device);
                    }
                    owed = true;
                }
                Event::Resized { width, height } => {
                    surface.resize(width, height)?;
                    size = (width, height);
                    scale = forced.unwrap_or_else(|| window.scale());
                    owed = true;
                }
                other => {
                    if let Some(input) = translate(other, scale) {
                        ui.push_event(input);
                    }
                }
            }
        }
        if !draws || size.0 == 0 || size.1 == 0 {
            continue;
        }
        let now = Instant::now();
        let dt = (now - last_frame).as_secs_f32();
        last_frame = now;
        owed = false;
        let logical = Size::new(size.0 as f32 / scale, size.1 as f32 / scale);
        let list = ui.frame(view, logical, scale, dt);
        unseen = options.vsync && !window.frame_ready();
        if !unseen {
            let frame = surface.acquire()?;
            renderer.draw(list, frame.texture(), transparent)?;
            if let Some(blur) = ui.blur_behind() {
                window.set_blur_behind(blur);
            }
            if options.vsync {
                window.request_frame();
            }
            frame.present()?;
        }
        if let Some(title) = ui.take_window_title() {
            window.set_title(&title);
        }
        if ui.cursor() != cursor {
            cursor = ui.cursor();
            window.set_cursor(cursor_of(cursor));
        }
        if let Some(text) = ui.take_clipboard() {
            window.set_clipboard(&text);
        }
        if ui.take_paste_request()
            && let Some(text) = window.clipboard()
        {
            ui.push_event(InputEvent::Paste(text));
        }
        wake_at = ui.wake_in().map(|delay| Instant::now() + delay);
        frames += 1;
        if ui.close_requested() || options.frame_limit.is_some_and(|limit| frames >= limit) {
            return finish(&device);
        }
    }
}

fn finish(device: &Device) -> Result<(), Error> {
    device.wait_idle()?;
    Ok(())
}

fn cursor_of(cursor: Cursor) -> g1_gpu::Cursor {
    match cursor {
        Cursor::Default => g1_gpu::Cursor::Default,
        Cursor::Pointer => g1_gpu::Cursor::Pointer,
        Cursor::Text => g1_gpu::Cursor::Text,
        Cursor::Crosshair => g1_gpu::Cursor::Crosshair,
        Cursor::Move => g1_gpu::Cursor::Move,
        Cursor::Grab => g1_gpu::Cursor::Grab,
        Cursor::Grabbing => g1_gpu::Cursor::Grabbing,
        Cursor::NotAllowed => g1_gpu::Cursor::NotAllowed,
        Cursor::ResizeColumn => g1_gpu::Cursor::ResizeColumn,
        Cursor::ResizeRow => g1_gpu::Cursor::ResizeRow,
    }
}
