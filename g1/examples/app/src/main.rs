//! A small service: its directories, a settings file it follows, logging, signals and systemd.

#![allow(clippy::print_stdout)]

use std::time::Duration;

use g1::app::{
    DeJson, Notice, Paths, SerJson, Settings, Signal, Signals, log_info, log_warn, notify,
    write_atomic,
};

#[derive(SerJson, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Config {
    greeting: String,
    interval_ms: u64,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            greeting: "hello".to_owned(),
            interval_ms: 200,
        }
    }
}

fn main() -> Result<(), g1::app::Error> {
    let paths = Paths::user("g1-example-app")?;
    println!("settings would live in {}", paths.config.display());

    // The demonstration writes its file to a temporary directory instead.
    let dir = std::env::temp_dir().join(format!("g1-example-app-{}", std::process::id()));
    let mut settings = Settings::<Config>::open(dir.join("settings.json"))?;
    settings.save()?;

    let signals = Signals::listen()?;
    notify(Notice::Ready)?;
    for tick in 0..5 {
        if tick == 2 {
            write_atomic(settings.path(), br#"{ "greeting": "good day" }"#)?;
        }
        match settings.reload() {
            Ok(true) => log_info!("settings changed"),
            Ok(false) => {}
            Err(error) => log_warn!("{error}"),
        }
        log_info!("{}", settings.value.greeting);
        match signals.wait_timeout(Duration::from_millis(settings.value.interval_ms)) {
            Some(Signal::Interrupt | Signal::Terminate) => break,
            Some(Signal::Reload) => log_info!("asked to reload"),
            None => {}
        }
    }
    notify(Notice::Stopping)?;
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
