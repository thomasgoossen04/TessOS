//! Desktop notification service and media key commands.

#![allow(clippy::print_stderr)]

mod battery;
mod bus;
mod media;
mod open;
mod state;
mod view;

use std::sync::Arc;

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            tess_ui::i18n::init();
            let connection = bus::connect().map_err(|e| e.to_string())?;
            let screen = Arc::new(view::Screen::default());
            let target = Arc::clone(&screen);
            std::thread::spawn(move || {
                if let Err(e) = bus::serve(connection, |panel| target.publish(panel)) {
                    eprintln!("tess-notifications: {e}");
                    std::process::exit(1);
                }
            });
            std::thread::spawn(battery::watch);
            screen.run()
        }
        [command] => match command.as_str() {
            "history" => bus::control("History", &[]),
            "dnd" => bus::control("Quiet", &[]),
            "clear" => bus::control("Clear", &[]),
            "volume-up" | "volume-down" | "mute" | "mic-mute" | "brighter" | "dimmer"
            | "play-pause" | "pause" | "stop" | "previous" | "next" => {
                tess_ui::i18n::init();
                return media::display(command);
            }
            _ => return Err(format!("unknown command {command}")),
        }
        .map_err(|e| e.to_string()),
        _ => Err("expected one command".into()),
    }
}
