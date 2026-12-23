---
name: tess-notifications
description: Desktop notification service, history and media keys. Use when using or changing anything in crates/notifications.
---

# tess-notifications

See [Notifications](../../../docs/notifications/index.md) for keys, commands and session behavior.

- `src/main.rs` starts the service or sends a command. The installer starts one service from
  `files/hyprland.lua`. Keep the bindings and command names in sync.
- `src/bus.rs` owns the session bus connection. Keep its standard methods and signatures aligned
  with `src/notifications.xml`. Wait for the next deadline or message and send close signals
  from that same connection.
  The private interface `org.tessos.Notifications` has `Quiet` (toggle), `SetQuiet(b)` and
  `IsQuiet() -> b`, which `tess_bar::quiet` calls for quick settings.
- `src/state.rs` owns IDs, expiry, bounded in-memory history and the visible panel. Use injected
  instants to test timeouts.
- `src/media.rs` runs fixed command arguments in the key handler process. Only display data
  crosses the bus. Keep the programs in the package dependencies.
- `src/view.rs` wakes a themed layer surface or closes it on size changes. Keep the UI off
  the bus thread and leave keyboard focus with the owner's app.

Run `cargo test -p tess-notifications` and `cargo test -p tess-notifications -- --ignored`
for the private bus test with dbus-run-session and notify-send. Test the actual controls in the
VM. On the installed system, use `tess fork notifications` and start a fresh session.
