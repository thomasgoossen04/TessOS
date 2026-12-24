# g1-ipc example

`g1-ipc` connects processes on one machine over Unix domain sockets (named pipes on Windows). A
connection carries requests, replies and streams in both directions. Each side knows who the
other is from the operating system, and messages can carry open files. It replaces a hand-rolled
socket protocol, a serialization crate and the platform code for credentials and descriptor
passing.

This example runs a tiny "kernel" that starts itself again as a "shell" process. It demonstrates:

- Binding a `Listener` and connecting with `Conn::connect` from a second process.
- Messages as plain enums with `#[derive(Message)]`.
- A request and its reply with `Conn::request` and `Call::reply`.
- A stream of events from the kernel that the shell cancels after three.
- The shell's pid and uid as the operating system reports them, through `Conn::peer`.
- Handing the shell an open file with `Call::send_with_fds`.

Run it with:

```sh
cargo run -p example-ipc
```

See [docs/ipc/index.md](../../docs/ipc/index.md) for the full guide.
