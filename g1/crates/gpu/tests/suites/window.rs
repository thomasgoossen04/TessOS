//! Presenting to real windows. These open windows on the desktop, so they run only when
//! `G1_GPU_WINDOW_TESTS=1` is set and a display and a GPU for the backend exist.

use std::time::Duration;

use g1_gpu::{
    Anchor, ColorAttachment, Device, DeviceOptions, Error, Event, FocusGrab, KeyboardInteractivity,
    Layer, LayerOptions, LinuxOptions, LoadOp, Monitors, RenderPass, SurfaceOptions, Window,
    WindowOptions,
};

use super::BACKEND;

fn setup(x11: bool) -> Option<(Device, Window)> {
    open(WindowOptions {
        title: "g1-gpu test".into(),
        size: (320, 200),
        linux: LinuxOptions {
            x11,
            ..Default::default()
        },
        ..Default::default()
    })
}

#[allow(clippy::print_stderr)]
fn open(options: WindowOptions) -> Option<(Device, Window)> {
    if std::env::var("G1_GPU_WINDOW_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set G1_GPU_WINDOW_TESTS=1 to open test windows");
        return None;
    }
    let device = match Device::open(DeviceOptions {
        backend: BACKEND,
        validation: true,
        ..Default::default()
    }) {
        Ok(device) => device,
        Err(Error::NoBackend { reason }) => {
            eprintln!("skipped: {reason}");
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    match Window::open(options) {
        Ok(window) => Some((device, window)),
        Err(Error::Window { message }) => {
            eprintln!("skipped: {message}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn present_frames(device: &Device, window: &mut Window) {
    let surface = device
        .create_surface(window, SurfaceOptions::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let mut events = Vec::new();
    for frame_number in 0..20 {
        window
            .wait_events(&mut events, Duration::from_millis(5))
            .unwrap_or_else(|e| panic!("{e}"));
        for event in events.drain(..) {
            if let Event::Resized { width, height } = event {
                surface
                    .resize(width, height)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
        }
        let frame = surface.acquire().unwrap_or_else(|e| panic!("{e}"));
        let shade = frame_number as f32 / 20.0;
        let mut commands = device.begin_commands();
        commands.begin_render(RenderPass {
            colors: vec![ColorAttachment {
                texture: frame.texture().clone(),
                load: LoadOp::Clear([shade, 0.2, 1.0 - shade, 1.0]),
            }],
            depth: None,
        });
        commands.end_render();
        device.submit(&commands).unwrap_or_else(|e| panic!("{e}"));
        frame.present().unwrap_or_else(|e| panic!("{e}"));
    }
    device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
    let messages = device.validation_messages();
    assert!(
        messages.is_empty(),
        "validation errors:\n{}",
        messages.join("\n")
    );
}

#[test]
fn presents_frames_to_the_default_window_system() {
    let Some((device, mut window)) = setup(false) else {
        return;
    };
    let pixels = |logical: f32| (logical * window.scale()).round() as u32;
    assert_eq!(window.size(), (pixels(320.0), pixels(200.0)));
    present_frames(&device, &mut window);
}

#[test]
fn presents_frames_to_an_x11_window() {
    let Some((device, mut window)) = setup(true) else {
        return;
    };
    present_frames(&device, &mut window);
}

fn surface_taking(device: &Device, window: Window) -> g1_gpu::Surface {
    device
        .create_surface(&window, SurfaceOptions::default())
        .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn a_window_outlives_its_handle_while_a_surface_uses_it() {
    let Some((device, window)) = setup(false) else {
        return;
    };
    let surface = surface_taking(&device, window);
    let frame = surface.acquire().unwrap_or_else(|e| panic!("{e}"));
    frame.present().unwrap_or_else(|e| panic!("{e}"));
    device.wait_idle().unwrap_or_else(|e| panic!("{e}"));
}

/// Skips on compositors without layer-shell.
#[test]
fn presents_frames_to_a_layer_surface_stretched_between_two_edges() {
    let layer = LayerOptions {
        anchor: Anchor {
            top: true,
            left: true,
            right: true,
            ..Anchor::default()
        },
        namespace: "g1-gpu-test".into(),
        ..LayerOptions::default()
    };
    let Some((device, mut window)) = open(WindowOptions {
        size: (0, 24),
        linux: LinuxOptions {
            layer: Some(layer),
            ..LinuxOptions::default()
        },
        ..Default::default()
    }) else {
        return;
    };
    let (width, height) = window.size();
    assert!(width > 0);
    assert_eq!(height, (24.0 * window.scale()).round() as u32);
    present_frames(&device, &mut window);
}

/// Skips on compositors without layer-shell.
#[test]
fn a_layer_surface_covers_the_monitor_it_names() {
    if std::env::var("G1_GPU_WINDOW_TESTS").as_deref() != Ok("1") {
        return;
    }
    let Ok(monitors) = Monitors::open() else {
        return;
    };
    assert!(!monitors.list().is_empty());
    for monitor in monitors.list() {
        let Some((device, mut window)) = open(covering(&monitor.name)) else {
            return;
        };
        assert_eq!(window.size(), monitor.pixel_size, "{}", monitor.name);
        present_frames(&device, &mut window);
    }
    match Window::open(covering("no-such-monitor")) {
        Err(Error::Window { message }) => assert!(message.contains("no-such-monitor")),
        Err(error) => panic!("{error}"),
        Ok(_) => panic!("opened on a monitor that doesn't exist"),
    }
}

fn covering(monitor: &str) -> WindowOptions {
    WindowOptions {
        size: (0, 0),
        linux: LinuxOptions {
            layer: Some(LayerOptions {
                anchor: Anchor {
                    top: true,
                    bottom: true,
                    left: true,
                    right: true,
                },
                exclusive_zone: -1,
                namespace: "g1-gpu-test".into(),
                monitor: Some(monitor.into()),
                ..LayerOptions::default()
            }),
            ..LinuxOptions::default()
        },
        ..Default::default()
    }
}

/// Skips on compositors without layer-shell.
#[test]
fn a_layer_surface_grabs_the_focus_and_limits_where_it_takes_the_mouse() {
    for grab in [FocusGrab::UntilClick, FocusGrab::CloseOnClick] {
        let Some((device, mut window)) = open(WindowOptions {
            size: (64, 64),
            transparent: true,
            linux: LinuxOptions {
                layer: Some(LayerOptions {
                    layer: Layer::Overlay,
                    keyboard: KeyboardInteractivity::OnDemand,
                    grab,
                    namespace: "g1-gpu-test".into(),
                    ..LayerOptions::default()
                }),
                ..LinuxOptions::default()
            },
            ..Default::default()
        }) else {
            return;
        };
        for region in [Some([8, 8, 16, 16]), None, Some([0, 0, 32, 32])] {
            window.set_input_region(region);
            window.request_frame();
            present_frames(&device, &mut window);
            let mut events = Vec::new();
            for _ in 0..20 {
                window
                    .wait_events(&mut events, Duration::from_millis(5))
                    .unwrap_or_else(|e| panic!("{e}"));
            }
        }
    }
}

#[test]
fn presents_to_a_transparent_window() {
    for x11 in [false, true] {
        let Some((device, mut window)) = open(WindowOptions {
            title: "g1-gpu test".into(),
            size: (320, 200),
            transparent: true,
            linux: LinuxOptions {
                x11,
                ..Default::default()
            },
            ..Default::default()
        }) else {
            continue;
        };
        assert!(window.native_window().transparent);
        present_frames(&device, &mut window);
    }
}

#[test]
fn blur_behind_switches_while_the_window_is_open() {
    for x11 in [false, true] {
        let Some((device, mut window)) = open(WindowOptions {
            title: "g1-gpu test".into(),
            size: (320, 200),
            transparent: true,
            blur_behind: true,
            linux: LinuxOptions {
                x11,
                ..Default::default()
            },
            ..Default::default()
        }) else {
            continue;
        };
        present_frames(&device, &mut window);
        for blur in [true, false, false, true] {
            window.set_blur_behind(blur);
            present_frames(&device, &mut window);
        }
    }
}

#[test]
fn a_window_keeps_one_portal_handle_and_a_layer_surface_has_none() {
    for (x11, prefix) in [(false, "wayland:"), (true, "x11:")] {
        let Some((device, mut window)) = setup(x11) else {
            continue;
        };
        // Without `zxdg_exporter_v2` a Wayland window has none.
        if let Some(handle) = window.portal_handle() {
            assert!(handle.len() > prefix.len() && handle.starts_with(prefix));
            present_frames(&device, &mut window);
            assert_eq!(window.portal_handle(), Some(handle));
        }
        present_frames(&device, &mut window);
    }
    let mut options = covering("");
    options.linux.layer.as_mut().expect("a layer").monitor = None;
    if let Some((device, mut window)) = open(options) {
        assert_eq!(window.portal_handle(), None);
        present_frames(&device, &mut window);
    }
}
