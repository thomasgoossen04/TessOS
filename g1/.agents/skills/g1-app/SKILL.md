---
name: g1-app
description: Running as a program or service with g1-app - XDG and system Paths, a JSON Settings file with atomic writes and reload, log_error!/log_warn!/log_info!/log_debug! to stderr and the journal, Signals (stop and reload), sd_notify. Use when writing a daemon, service or app that needs these (instead of dirs, log, signal-hook or sd-notify), or when changing anything in crates/app.
---

# g1-app

Read [the guide](../../../docs/app/index.md) for the behaviour of each part.

## What's in it

| Item | For | File |
| --- | --- | --- |
| `Paths::user`, `Paths::system` | where files go | `src/paths.rs`, `src/sys/*` |
| `Settings<T>` (and `write_atomic` from `g1-fs`) | a struct in a JSON file, crash-safe writes | `src/settings.rs`, `src/json.rs` |
| `log_*!`, `log`, `log_enabled`, `set_log_level`, `Level` | stderr and journal logging | `src/log.rs` |
| `Signals`, `Signal` | stop and reload requests | `src/signals.rs`, `src/sys/unix.rs`, `windows.rs` |
| `notify`, `Notice`, `watchdog_interval` | systemd | `src/notify.rs`, `src/sys/linux.rs` |

The log macros are prefixed because `g1::error!` declares error enums.

## How it's built

- `json.rs` splits an object into fields without interpreting values. `Settings` lays the file over
  `T::default().serialize_json()` and hands the result to `nanoserde`, whose error positions then
  refer to the merged text, so only the reason is reported.
- `reload` compares a `sys::Stamp` of metadata, then the text.
- The Unix handler writes the signal number to a socket pair that a thread reads. It may only make
  async-signal-safe calls. The `extern` declarations replace `libc`.
- The environment is passed to the path functions as `paths::Env`, so tests need not set variables.

## Changing it

- Platform code goes in `sys/`, with the same functions in `linux.rs`, `macos.rs` and `windows.rs`.
  Only Linux runs its tests; the others are type-checked by `cargo xtask check`.
- Listening for signals is process-wide: `tests/signals.rs` holds one test.
- Run `cargo test -p g1-app` and `cargo run -p example-app`.
