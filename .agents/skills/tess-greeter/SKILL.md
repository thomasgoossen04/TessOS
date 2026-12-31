---
name: tess-greeter
description: The TessOS login screen, a greetd greeter in the owner's theme. Use when using or changing anything in crates/greeter.
---

# tess-greeter

What it does and how greetd runs it: `docs/greeter/index.md`.

## Modules

- `src/view.rs`: the screen, the confirmation dialog and the login thread.
- `src/power.rs`: shutting down and restarting through `systemctl`.
- `src/accounts.rs`: the users, the Wayland sessions and the last login.
- `src/greetd.rs`: greetd's protocol, tested against a fake greetd.
- `src/session.rs`: `tess-greeter session`, the parent of a TessOS session. `after` decides what comes
  when a compositor ends, `step` when Tess Compositor has proven itself, `clear` ends what is left of the old session by its cgroup, never its own
  ancestors. `orders` turns the apps Settings wrote down into `hyprctl` requests, and `reopen`
  gives them to the next compositor once its socket answers.
- `src/main.rs`: `--simulate` and `session`.

It reads `/etc/tessos/theme.conf` (through `tess-ui`), `/etc/passwd`, the session folders, `/var/lib/tess-greeter/last` and `GREETD_SOCK`. The installer
writes `/etc/greetd/config.toml` and `/etc/tessos/greeter.lua`
(`crates/installer/files/greeter.lua`).

## Invariants

- The password goes to greetd only: never to a log, a file or a command line.
- Nothing shuts down or restarts without the dialog, and never in `--simulate`. The dialog starts
  on Cancel, and Enter behind it does not log in.
- The greeter exits after a successful login; greetd waits for that to start the session.
- The stored session is Hyprland, on the disk, before Tess Compositor starts, and stays so until the
  owner saw its screen. Test a change by stopping it with `SIGSTOP` in the VM and resetting the machine.
- `tess-greeter session` is what owners' sessions run in, so an update can meet an old one of itself:
  keep the names of the files it reads and writes.
- A greeter that can't start leaves no way to log in graphically, so test a change with
  `--simulate` and in the VM before installing it.

## Changing it

`cargo test -p tess-greeter`, `cargo run -p tess-greeter -- --simulate`, then the VM. On an installed
system, build with `cargo build --release -p tess-greeter` and copy the binary to `/usr/bin`; it is
used at the next login.
