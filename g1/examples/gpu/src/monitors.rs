//! Lists the monitors, then prints each one that comes, changes or goes.

use std::time::Duration;

use g1::gpu::Monitors;

pub(super) fn run() -> Result<(), g1::gpu::Error> {
    let mut monitors = Monitors::open()?;
    for monitor in monitors.list() {
        println!("{monitor:?}");
    }
    let mut events = Vec::new();
    loop {
        monitors.wait_events(&mut events, Duration::from_secs(3600))?;
        for event in events.drain(..) {
            println!("{event:?}");
        }
    }
}
