//! `example-boot [layout] [variant] [theme]`. Exits with 0 once a passphrase was entered, 1 when
//! cancelled and 2 when it could not run. The passphrase is neither printed nor stored.

use std::process::ExitCode;

use example_boot::Greeter;
use g1::boot::{BootOptions, Keymap, Outcome, run};

#[allow(clippy::print_stderr)]
fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let layout = args.next().unwrap_or_else(|| "us".into());
    let variant = args.next().unwrap_or_default();
    let theme = args.next().unwrap_or_default();
    let mut greeter = Greeter::new(&theme, &format!("{layout} {variant}"));
    let options = BootOptions {
        keymap: Keymap::new(&layout, &variant),
        ..BootOptions::default()
    };
    let outcome = run(&mut greeter, options);
    greeter.forget();
    match outcome {
        Ok(Outcome::Closed) => ExitCode::SUCCESS,
        Ok(Outcome::Cancelled) => ExitCode::from(1),
        Err(error) => {
            eprintln!("greeter: {error}");
            ExitCode::from(2)
        }
    }
}
