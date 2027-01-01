//! The desktop driver: a `g1-gpu` window and device around a `Ui`. It sleeps until input arrives
//! or the UI asks for a frame (animation, redraw, timer) and draws each `DrawList` with the renderer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g1_gpu::{
    Device, DeviceOptions, DragIcon, DropActions, Event, FileDrag, FocusGrab, PowerPreference,
    SurfaceOptions, Window,
};

use crate::Error;
use crate::cx::{Cx, DragOut};
use crate::desktop::renderer::Renderer;
use crate::desktop::shown::Shown;
use crate::desktop::{AppOptions, ImageRenderer, forced_scale, translate};
use crate::element::Element;
use crate::event::{Cursor, DropAction, InputEvent};
use crate::geom::{Rect, Size};
use crate::ui::{Ui, View};

/// How often the view of a window that the compositor shows no frames of is still built, so that it
/// goes on handling input, wakes and timers.
const HIDDEN_FRAME: Duration = Duration::from_millis(100);
/// The same when only an animation or a timer asks for it.
const HIDDEN_MOTION: Duration = Duration::from_secs(1);
/// The time between frames that turn out to look like the one shown. They aren't presented, so no
/// vsync paces them.
const SAME_FRAME: Duration = Duration::from_millis(16);

pub(crate) fn run(view: &mut dyn View, options: AppOptions) -> Result<(), Error> {
    let device = Device::open(DeviceOptions {
        power: PowerPreference::LowPower,
        present: true,
        ..DeviceOptions::default()
    })?;
    let transparent = options.window.transparent;
    let force_close = forced_close(&options);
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
    let mut blur = None;
    let mut region = None;
    // A frame is owed for something other than input, which `ui` keeps track of.
    let mut owed = true;
    // The latest frame was built while nothing could be shown.
    let mut unseen = false;
    let mut shown = Shown::default();
    // The latest frame looked like the one before and wasn't drawn.
    let mut same = false;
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
        } else if due {
            let news = owed || ui.has_news();
            Some(next_frame(now, last_frame, ready, same, news))
        } else {
            wake_at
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
                    if force_close || view.on_close() {
                        return finish(&device);
                    }
                    same = false;
                    owed = true;
                }
                Event::Resized { width, height } => {
                    surface.resize(width, height)?;
                    size = (width, height);
                    scale = forced.unwrap_or_else(|| window.scale());
                    shown.forget();
                    same = false;
                    owed = true;
                }
                other => {
                    // Without a compositor, a window that was covered can come back damaged.
                    if other == Event::Focused(true) {
                        shown.forget();
                    }
                    if !matches!(other, Event::MouseMoved { .. }) {
                        same = false;
                    }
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
        ui.frame(view, logical, scale, dt);
        let list = ui.draw_list();
        unseen = options.vsync && !window.frame_ready();
        same = options.frame_limit.is_none()
            && ui.blur_behind() == blur
            && ui.input_region() == region
            && shown.is(list, ui.animating());
        if !unseen && !same {
            let frame = surface.acquire()?;
            renderer.draw(list, frame.texture(), transparent)?;
            if let Some(blur) = ui.blur_behind() {
                window.set_blur_behind(blur);
            }
            blur = ui.blur_behind();
            if ui.input_region() != region {
                region = ui.input_region();
                // The view's pixels differ from the window's when the scale is forced.
                window.set_input_region(region.map(|r| outwards(r, scale / window.scale())));
            }
            if options.vsync {
                window.request_frame();
            }
            frame.present()?;
            shown.set(list);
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
        window.accept_files(ui.accepted_files().map(|action| match action {
            DropAction::Copy => g1_gpu::DropAction::Copy,
            DropAction::Move => g1_gpu::DropAction::Move,
        }));
        if let Some(drag) = ui.take_drag_out() {
            let icon = drag_icon(&device, &ui, &drag, scale, window.scale());
            let started = window.start_drag(&FileDrag {
                uri_list: drag.uri_list,
                actions: DropActions {
                    copy: true,
                    moves: drag.can_move,
                },
                icon,
            });
            if started {
                ui.push_event(InputEvent::DragOutStarted);
            }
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

/// The picture of a drag, drawn apart from the window. A drag goes on without one that can't be.
/// `scale` is that of the view and `system` that of the window's monitor.
fn drag_icon(
    device: &Device,
    ui: &Ui,
    drag: &DragOut,
    scale: f32,
    system: f32,
) -> Option<DragIcon> {
    struct Icon(Element);
    impl View for Icon {
        fn render(&mut self, _: &mut Cx) -> Element {
            self.0.clone()
        }
    }
    let icon = drag.icon.clone()?;
    // The system's logical pixels for each of the view's, and the pixels drawn for each of those, of
    // which a drag's picture has a whole number.
    let zoom = scale * ui.zoom() / system;
    let whole = system.ceil().max(1.0);
    let size = Size::new(
        (drag.icon_size.width * zoom).ceil() / zoom,
        (drag.icon_size.height * zoom).ceil() / zoom,
    );
    let image = ImageRenderer::with_device(device)
        .and_then(|mut renderer| {
            let mut own = Ui::new(ui.theme());
            renderer.render(&mut own, &mut Icon(icon), size, zoom * whole)
        })
        .ok()?;
    Some(DragIcon {
        pixels: image.pixels().to_vec(),
        size: (image.width(), image.height()),
        scale: whole as u32,
        hotspot: (
            (drag.hotspot.x * zoom).round() as i32,
            (drag.hotspot.y * zoom).round() as i32,
        ),
    })
}

/// Layer surfaces without `FocusGrab::CloseOnClick` close on `Event::CloseRequested` without
/// asking `View::on_close`, since the compositor already withdrew the surface.
fn forced_close(options: &AppOptions) -> bool {
    options
        .window
        .linux
        .layer
        .as_ref()
        .is_some_and(|layer| layer.grab != FocusGrab::CloseOnClick)
}

/// When to build a frame that is due. `ready` is whether the window can show it, `same` whether the
/// latest one looked like the one before, and `news` whether it is for more than an animation or a
/// timer.
fn next_frame(now: Instant, last: Instant, ready: bool, same: bool, news: bool) -> Instant {
    let apart = match (ready, same, news) {
        (true, false, _) => return now,
        (true, true, _) => SAME_FRAME,
        (false, _, true) => HIDDEN_FRAME,
        (false, _, false) => HIDDEN_MOTION,
    };
    (last + apart).max(now)
}

/// The whole pixels `rect` touches once scaled, as `[x, y, width, height]`.
fn outwards(rect: Rect, scale: f32) -> [i32; 4] {
    let (left, top) = ((rect.x * scale).floor(), (rect.y * scale).floor());
    let right = ((rect.x + rect.width) * scale).ceil();
    let bottom = ((rect.y + rect.height) * scale).ceil();
    [left, top, right - left, bottom - top].map(|v| v as i32)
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
        Cursor::Hidden => g1_gpu::Cursor::Hidden,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many frames are built in ten seconds by a view that always wants another.
    fn frames(ready: bool, same: bool, news: bool) -> u32 {
        let start = Instant::now();
        let (mut now, mut last, mut count) = (start, start, 0);
        while now < start + Duration::from_secs(10) && count < 100_000 {
            now = next_frame(now, last, ready, same, news);
            last = now;
            count += 1;
        }
        count
    }

    #[test]
    fn an_input_region_covers_every_pixel_it_touches() {
        let rect = Rect::new(10.4, 20.0, 30.2, 5.0);
        assert_eq!(outwards(rect, 1.0), [10, 20, 31, 5]);
        assert_eq!(outwards(rect, 2.0), [20, 40, 62, 10]);
    }

    #[test]
    fn frames_nobody_sees_are_paced() {
        assert_eq!(frames(true, false, false), 100_000, "vsync paces these");
        assert_eq!(frames(true, true, true), 625);
        assert_eq!(frames(false, false, true), 100);
        assert_eq!(frames(false, true, false), 10);
    }

    #[test]
    fn focus_grab_close_on_click_asks_on_close() {
        use g1_gpu::{LayerOptions, LinuxOptions, WindowOptions};
        assert!(!forced_close(&AppOptions::default()));
        let plain_layer = AppOptions {
            window: WindowOptions {
                linux: LinuxOptions {
                    layer: Some(LayerOptions::default()),
                    ..LinuxOptions::default()
                },
                ..WindowOptions::default()
            },
            ..AppOptions::default()
        };
        assert!(forced_close(&plain_layer));
        let popover = AppOptions {
            window: WindowOptions {
                linux: LinuxOptions {
                    layer: Some(LayerOptions {
                        grab: FocusGrab::CloseOnClick,
                        ..LayerOptions::default()
                    }),
                    ..LinuxOptions::default()
                },
                ..WindowOptions::default()
            },
            ..AppOptions::default()
        };
        assert!(!forced_close(&popover));
    }

    #[test]
    fn the_first_frame_after_a_pause_is_not_held_back() {
        let last = Instant::now();
        let now = last + Duration::from_secs(5);
        for (ready, same) in [(true, true), (true, false), (false, false)] {
            assert_eq!(next_frame(now, last, ready, same, true), now);
        }
    }
}
