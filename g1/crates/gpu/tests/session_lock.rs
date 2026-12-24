//! `SessionLock` against a real compositor. It locks the session, and a failure leaves it locked,
//! so it runs only with `G1_GPU_LOCK_TESTS=1`: set that on a throwaway compositor, never on the
//! desktop in use.

use std::time::{Duration, Instant};

use g1_gpu::{
    BackendKind, ColorAttachment, Device, DeviceOptions, LoadOp, LockEvent, RenderPass,
    SessionLock, SurfaceOptions,
};

#[test]
#[allow(clippy::print_stderr)]
fn locks_draws_a_surface_per_monitor_and_unlocks() {
    if std::env::var("G1_GPU_LOCK_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set G1_GPU_LOCK_TESTS=1 on a throwaway compositor");
        return;
    }
    for backend in [BackendKind::Vulkan, BackendKind::OpenGl] {
        lock_once(backend);
    }
}

fn lock_once(backend: BackendKind) {
    let monitors = g1_gpu::Monitors::open().expect("monitors");
    let device = Device::open(DeviceOptions {
        backend,
        validation: true,
        ..Default::default()
    })
    .expect("a device");
    let mut lock = SessionLock::lock().expect("locks");
    assert!(SessionLock::lock().is_err(), "one lock at a time");

    let mut events = Vec::new();
    let mut surfaces = Vec::new();
    let mut locked = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(locked && surfaces.len() == monitors.list().len()) {
        assert!(Instant::now() < deadline, "locked: {locked}");
        lock.wait_events(&mut events, Duration::from_millis(100))
            .expect("events");
        for event in events.drain(..) {
            match event {
                LockEvent::Locked => locked = true,
                LockEvent::Opened(id) => {
                    let window = lock.window(id).expect("open");
                    let monitor = lock.monitor(id).expect("open");
                    assert_eq!(window.size(), monitor.pixel_size);
                    let surface = device
                        .create_surface(window, SurfaceOptions { vsync: false })
                        .expect("a surface");
                    let frame = surface.acquire().expect("a frame");
                    let mut commands = device.begin_commands();
                    commands.begin_render(RenderPass {
                        colors: vec![ColorAttachment {
                            texture: frame.texture().clone(),
                            load: LoadOp::Clear([0.1, 0.2, 0.3, 1.0]),
                        }],
                        depth: None,
                    });
                    commands.end_render();
                    device.submit(&commands).expect("submits");
                    frame.present().expect("presents");
                    surfaces.push(surface);
                }
                LockEvent::Surface(..) => {}
                LockEvent::Closed(_) | LockEvent::Finished => panic!("{event:?}"),
            }
        }
    }
    device.wait_idle().expect("idle");
    lock.unlock().expect("unlocks");
    drop(surfaces);
    SessionLock::lock()
        .expect("the session was unlocked")
        .unlock()
        .expect("unlocks");
    assert_eq!(device.validation_messages(), Vec::<String>::new());
}
