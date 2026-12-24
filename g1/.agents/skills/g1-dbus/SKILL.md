---
name: g1-dbus
description: Blocking D-Bus client calls, name ownership, service replies and signals. Use when using g1::dbus or changing crates/dbus.
---

# g1-dbus

See [the guide](../../../docs/dbus/index.md) for the public API.

- `Connection`, `Message`, `Kind`, `Error` and `Result` in `src/lib.rs` handle routing. Use
  `call` for one reply, `receive` for service calls and subscribed signals. Preserve unrelated
  calls and signals in arrival order while waiting for a matching reply serial.
- `Value` in `src/value.rs` preserves D-Bus types including empty array element signatures.
  Keep signature validation, alignment, encoding and decoding in sync. Bound recursive variants
  independently of static signature nesting.
- `src/wire.rs` frames messages. Header field lengths exclude final body padding. Array lengths
  exclude initial element padding. Read either byte order and write little endian.
- `src/transport.rs` authenticates with EXTERNAL and retains partial frames across timeouts.
  Keep OS socket and identity handling in `src/sys/`.

Run `cargo test -p g1-dbus` and `dbus-run-session -- cargo run -p example-dbus`.
Exercise new types through a real bus as well as local round trips.
