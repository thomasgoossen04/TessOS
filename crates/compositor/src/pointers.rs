//! Programs that move the mouse: remote desktops, tests, and games that put it somewhere.

use std::sync::Mutex;

use smithay::backend::input::{Axis, AxisSource};
use smithay::input::pointer::AxisFrame;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::wp::pointer_warp::v1::server::wp_pointer_warp_v1::{
    self as warp, WpPointerWarpV1 as Warp,
};
use smithay::reexports::wayland_protocols_wlr::virtual_pointer::v1::server::{
    zwlr_virtual_pointer_manager_v1::{self as manager, ZwlrVirtualPointerManagerV1 as Manager},
    zwlr_virtual_pointer_v1::{self as mouse, ZwlrVirtualPointerV1 as Mouse},
};
use smithay::reexports::wayland_server::protocol::wl_pointer;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, WEnum};
use smithay::utils::{Logical, Point};

use crate::state::State;
use crate::wayland::Trusted;

/// The name that shortcuts for single devices know it by.
const NAME: &str = "virtual-pointer";

/// A mouse that a program has.
#[derive(Default)]
pub(crate) struct Virtual {
    /// The monitor its places are on, or all of them.
    screen: Option<String>,
    /// The buttons it holds.
    held: Mutex<Vec<u32>>,
    frame: Mutex<Option<AxisFrame>>,
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, Manager, _>(2, Trusted);
    dh.create_global::<State, Warp, _>(1, Trusted);
}
crate::offer_trusted!(Manager, |_, _, _| {});
crate::offer_trusted!(Warp, |_, _, _| {});

fn axis_of(axis: WEnum<wl_pointer::Axis>) -> Axis {
    match axis {
        WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Axis::Horizontal,
        _ => Axis::Vertical,
    }
}

impl State {
    /// The point that lies `x` and `y`, from 0 to 1, into a monitor or into all of them.
    fn point_on(&self, screen: Option<&str>, x: f64, y: f64) -> Point<f64, Logical> {
        let all = self.desk.monitors.iter();
        let mut own = all
            .filter(|m| screen.is_none_or(|name| m.name == name))
            .map(|m| m.rect);
        let Some(first) = own.next() else {
            return self.pointer.current_location();
        };
        let (mut a, mut b) = ((first.x, first.y), (first.right(), first.bottom()));
        for rect in own {
            a = (a.0.min(rect.x), a.1.min(rect.y));
            b = (b.0.max(rect.right()), b.1.max(rect.bottom()));
        }
        let along = |from: i32, to: i32, part: f64| f64::from(from) + f64::from(to - from) * part;
        (along(a.0, b.0, x), along(a.1, b.1, y)).into()
    }

    fn with_frame(&mut self, of: &Virtual, time: u32, with: impl FnOnce(AxisFrame) -> AxisFrame) {
        if let Ok(mut frame) = of.frame.lock() {
            *frame = Some(with(frame.take().unwrap_or_else(|| AxisFrame::new(time))));
        }
    }
}

crate::answer!(Manager, (), |_, _, request, (), init| {
    let (id, output) = match request {
        manager::Request::CreateVirtualPointer { id, .. } => (id, None),
        manager::Request::CreateVirtualPointerWithOutput { id, output, .. } => (id, output),
        _ => return,
    };
    let screen = output
        .and_then(|output| Output::from_resource(&output))
        .map(|o| o.name());
    init.init(
        id,
        Virtual {
            screen,
            ..Virtual::default()
        },
    );
});

crate::answer!(
    Mouse,
    Virtual,
    |state, object, request, own, _| {
        state.input_happened();
        match request {
            mouse::Request::Motion { time, dx, dy } => {
                let by = (dx, dy).into();
                state.move_by(by, by, u64::from(time) * 1000);
            }
            mouse::Request::MotionAbsolute {
                x,
                y,
                x_extent,
                y_extent,
                ..
            } => {
                let part = |at: u32, of: u32| f64::from(at.min(of)) / f64::from(of.max(1));
                let to =
                    state.point_on(own.screen.as_deref(), part(x, x_extent), part(y, y_extent));
                let to = state.keep_on(to);
                state.move_to(to);
            }
            mouse::Request::Button {
                button, state: way, ..
            } => {
                let down = way == WEnum::Value(wl_pointer::ButtonState::Pressed);
                if let Ok(mut held) = own.held.lock() {
                    held.retain(|other| *other != button);
                    held.extend(down.then_some(button));
                }
                state.button(button, down, NAME);
            }
            mouse::Request::Axis { time, axis, value } => {
                state.with_frame(own, time, |frame| frame.value(axis_of(axis), value));
            }
            mouse::Request::AxisDiscrete {
                time,
                axis,
                value,
                discrete,
            } => {
                let axis = axis_of(axis);
                let steps = discrete.saturating_mul(120);
                state.with_frame(own, time, |frame| {
                    frame.value(axis, value).v120(axis, steps)
                });
            }
            mouse::Request::AxisSource { axis_source } => {
                let source = match axis_source {
                    WEnum::Value(wl_pointer::AxisSource::Wheel) => AxisSource::Wheel,
                    WEnum::Value(wl_pointer::AxisSource::Finger) => AxisSource::Finger,
                    WEnum::Value(wl_pointer::AxisSource::Continuous) => AxisSource::Continuous,
                    WEnum::Value(wl_pointer::AxisSource::WheelTilt) => AxisSource::WheelTilt,
                    _ => {
                        object
                            .post_error(mouse::Error::InvalidAxisSource, "there is no such source");
                        return;
                    }
                };
                state.with_frame(own, 0, |frame| frame.source(source));
            }
            mouse::Request::AxisStop { time, axis } => {
                state.with_frame(own, time, |frame| frame.stop(axis_of(axis)));
            }
            mouse::Request::Frame => {
                let frame = own.frame.lock().ok().and_then(|mut frame| frame.take());
                if let Some(frame) = frame {
                    state.wheel([frame.axis.0, frame.axis.1], frame, NAME);
                }
            }
            _ => {}
        }
    },
    |state, _, own| {
        // Buttons of a mouse that is gone would stay down.
        let held = own.held.lock().map(|mut held| std::mem::take(&mut *held));
        for button in held.unwrap_or_default() {
            state.button(button, false, NAME);
        }
    }
);

crate::answer!(Warp, (), |state, _, request, (), _| {
    if let warp::Request::WarpPointer { surface, x, y, .. } = request {
        let has = state
            .pointer
            .current_focus()
            .is_some_and(|focus| crate::shell::root_of(&focus) == crate::shell::root_of(&surface));
        if has && let Some(origin) = state.origin_of(&surface) {
            state.move_to(origin + Point::from((x, y)));
        }
    }
});
