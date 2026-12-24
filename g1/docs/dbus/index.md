# D-Bus

Enable the `dbus` feature of `g1` to call desktop services, serve a name or watch signals.
A single connection keeps its identity and its names across calls.

## Call a service

Use `Connection::session()` for desktop applications and `Connection::system()` for services
such as NetworkManager, BlueZ, logind and UPower. This call reads NetworkManager's state.

```rust,no_run
use g1_dbus::{Connection, Value};

let mut bus = Connection::system()?;
let reply = bus.call(
    "org.freedesktop.NetworkManager",
    "/org/freedesktop/NetworkManager",
    "org.freedesktop.NetworkManager",
    "state",
    &[],
)?;
if let [Value::U32(state)] = reply.as_slice() {
    println!("{state}");
}
# Ok::<(), g1_dbus::Error>(())
```

Each argument is a `Value`. Use `Path` for object paths, `Bytes` for byte arrays and
`Struct` for ordered fields. `Array` takes the [D-Bus signature](https://dbus.freedesktop.org/doc/dbus-specification.html#type-system)
of **one** element so an empty array has a type too. A notification's actions and hints
have signatures `as` and `a{sv}` respectively.

```rust
use g1_dbus::Value;

let actions = Value::Array("s".into(), vec![]);
let urgency = Value::Variant(Box::new(Value::Byte(1)));
let hint = Value::Entry(Box::new((Value::String("urgency".into()), urgency)));
let hints = Value::Array("{sv}".into(), vec![hint]);
```

## Serve a name

`request_name` returns `Error::NameTaken` if another connection owns the name. Dropping
the connection releases its names. Dispatch by path, interface and member, and check the body
before using it. Both reply methods respect the caller's no-reply flag.

```rust,no_run
use g1_dbus::{Connection, Kind};

let mut bus = Connection::session()?;
bus.request_name("org.example.Echo")?;
loop {
    let msg = bus.receive()?;
    if msg.kind != Kind::Call {
        continue;
    }
    if msg.path == "/" && msg.interface == "org.example.Echo" && msg.member == "Echo" {
        bus.reply(&msg, &msg.body)?;
    } else {
        bus.reply_error(&msg, "org.freedesktop.DBus.Error.UnknownMethod", "unknown method")?;
    }
}
# #[allow(unreachable_code)]
# Ok::<(), g1_dbus::Error>(())
```

## Signals and waiting

Use `signal` to broadcast an event. Subscribe with a bus match rule such as
`bus.add_match("type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'")?`.
Check the sender and message fields when dispatching. The bus can also send directed signals
such as `NameAcquired` without a match rule.

A connection handles one blocking call at a time. While waiting it queues up to 1024 incoming
calls and signals for `receive` or `receive_timeout`, then reports `Error::QueueFull`.
The reply wait defaults to 25 seconds and can be set with `call_timeout`.
A timeout leaves the connection usable and late replies are discarded. Remote errors carry
the error name and message in `Error::Remote`. Use a separate thread for a blocking service
loop alongside a UI. See the [echo example](../../examples/dbus/README.md).

## Transport

The session and system constructors read `DBUS_SESSION_BUS_ADDRESS` and
`DBUS_SYSTEM_BUS_ADDRESS`, falling back to `$XDG_RUNTIME_DIR/bus` and
`/run/dbus/system_bus_socket`. `Connection::connect` accepts an explicit address list.
The transport uses EXTERNAL authentication on Unix filesystem sockets and Linux abstract
sockets. Windows reports unsupported transport. Messages carry data only, excluding Unix
file descriptors. The decoder limits each message to one million values including header fields.
