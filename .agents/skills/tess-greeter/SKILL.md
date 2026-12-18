---
name: tess-greeter
description: The TessOS login screen, a greetd greeter in the owner's theme. Use when using or changing anything in crates/greeter.
---

# tess-greeter

What it does and how greetd runs it: `docs/greeter/index.md`.

## Modules

- `src/view.rs`: the screen and the login thread.
- `src/accounts.rs`: the users, the Wayland sessions and the last login.
- `src/greetd.rs`: greetd's protocol, tested against a fake greetd.
- `src/main.rs`: `--simulate`.

It reads `/etc/tessos/theme.conf` (through `tess-ui`), `/etc/passwd`, the session folders, `/var/lib/tess-greeter/last` and `GREETD_SOCK`. The installer
writes `/etc/greetd/config.toml` and `/etc/tessos/greeter.lua`
(`crates/installer/files/greeter.lua`).

## Invariants

- The password goes to greetd only: never to a log, a file or a command line.
- The greeter exits after a successful login; greetd waits for that to start the session.
- A greeter that can't start leaves no way to log in graphically, so test a change with
  `--simulate` and in the VM before installing it.

## Changing it

`cargo test -p tess-greeter`, `cargo run -p tess-greeter -- --simulate`, then the VM. On an installed
system, build with `cargo build --release -p tess-greeter` and copy the binary to `/usr/bin`; it is
used at the next login.
