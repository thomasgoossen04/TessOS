# D-Bus echo

A D-Bus service owns a name so other processes can call it. This example runs both ends on
the session bus and exits after one exchange.

- Claim a name containing the process ID.
- Receive a call, emit a signal and send the arguments back.
- Print the reply from a second connection.

Run `cargo run -p example-dbus` in a desktop session or use
`dbus-run-session -- cargo run -p example-dbus` for a private bus.
The output is `[String("hello")]`.

See the [D-Bus guide](../../docs/dbus/index.md).
