//! The test double of the greeter that `qemu/test.sh` boots: it reports to the serial console
//! when it is ready, how it ended and whether the typed text is `G1_EXPECT`, a made-up value.

use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::Instant;

use example_boot::{Greeter, console_is_text};
use g1::boot::{BootOptions, Keymap, run};
use g1::ui::{Cx, Element, View};

fn report(line: &str) {
    if let Ok(mut serial) = OpenOptions::new().write(true).open("/dev/ttyS0") {
        let _ = writeln!(serial, "probe: {line}");
    }
}

struct Probe {
    greeter: Greeter,
    started: Instant,
    frames: u32,
}

impl View for Probe {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.frames += 1;
        if self.frames == 2 {
            report(&format!(
                "ready after {} ms",
                self.started.elapsed().as_millis()
            ));
        }
        self.greeter.render(cx)
    }
}

fn main() {
    let var = |name: &str| env::var(name).unwrap_or_default();
    let layout = env::var("G1_LAYOUT").unwrap_or_else(|_| "us".into());
    let variant = var("G1_VARIANT");
    let mut probe = Probe {
        greeter: Greeter::new(&var("G1_THEME"), &layout),
        started: Instant::now(),
        frames: 0,
    };
    let options = BootOptions {
        keymap: Keymap::new(&layout, &variant),
        ..BootOptions::default()
    };
    match run(&mut probe, options) {
        Ok(outcome) => report(&format!("outcome {outcome:?}")),
        Err(error) => report(&format!("error {error}")),
    }
    report(match console_is_text() {
        Some(true) => "console in text mode",
        Some(false) => "console left in graphics mode",
        None => "no console",
    });
    report(if probe.greeter.secret.text == var("G1_EXPECT") {
        "text matches"
    } else {
        "text differs"
    });
    probe.greeter.forget();
}
