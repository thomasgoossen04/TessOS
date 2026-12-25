//! Lets X11 programs with a title bar of their own, such as Steam, be dragged by it. They ask the
//! window manager with `_NET_WM_MOVERESIZE`, which Hyprland says it supports and then ignores, so
//! this passes the request on to the title bar plugin.

use std::io;
use std::time::Duration;

use crate::fill::request;
use crate::x11::{Connection, Message};

/// How long Xwayland gets to start again after it ended.
const RESTART: Duration = Duration::from_secs(2);
/// The last direction that means the mouse: 0 to 7 are the edges to resize by, 8 is a move.
const MOVE: u32 = 8;

/// Starts passing on the requests.
pub(crate) fn follow() {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    if display.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        loop {
            let (mut x, kind) = match hear(&display) {
                Ok(hearing) => hearing,
                Err(e) => {
                    eprintln!("tess-shell: X11 programs can't be dragged by their own bars: {e}");
                    return;
                }
            };
            while let Ok(message) = x.next_message() {
                if let Some(lua) = drag(&message, kind)
                    && let Err(e) = request(&lua)
                {
                    eprintln!("tess-shell: can't drag an X11 program: {e}");
                }
            }
            std::thread::sleep(RESTART);
        }
    });
}

fn hear(display: &str) -> io::Result<(Connection, u32)> {
    let mut x = Connection::open(display)?;
    let kind = x.atom("_NET_WM_MOVERESIZE")?;
    x.hear_messages()?;
    Ok((x, kind))
}

/// What to ask Hyprland for `message`. Without the plugin, as in the tiling layouts, nothing happens.
fn drag(message: &Message, kind: u32) -> Option<String> {
    let direction = message.data[2];
    (message.kind == kind && direction <= MOVE).then(|| {
        format!(
            "eval local bars = hl.plugin.tess_titlebars if bars then bars.drag({}, {direction}) end",
            message.window
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drags_with_the_mouse_are_passed_on() {
        let asked = |kind, direction| {
            let message = Message {
                window: 42,
                kind,
                data: [10, 20, direction, 1, 0],
            };
            drag(&message, 7)
        };
        assert!(asked(7, 8).is_some_and(|lua| lua.contains("bars.drag(42, 8)")));
        assert!(asked(7, 0).is_some());
        // With the keyboard, and the end of a drag.
        for direction in 9..=11 {
            assert_eq!(asked(7, direction), None);
        }
        assert_eq!(asked(6, 8), None);
    }
}
