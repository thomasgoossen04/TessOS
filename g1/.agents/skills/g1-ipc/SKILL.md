---
name: g1-ipc
description: Working with g1-ipc (and g1-ipc-macros) - local IPC between processes over Unix domain sockets / Windows named pipes, Listener, Conn, Call (request/reply, streams both ways, cancellation), #[derive(Message)] binary codec, Peer credentials (pid/uid/gid, Windows SID), Fd passing (SCM_RIGHTS / DuplicateHandle) and pair() for handing connections over. Use when using g1::ipc or changing anything in crates/ipc or crates/ipc-macros.
---

# g1-ipc

Local IPC between processes on one machine, with no dependencies outside `g1-core`. Users reach it
as `g1::ipc` (feature `ipc`) or as `g1-ipc`. User docs: `docs/ipc/index.md`; frame and message
format: `docs/ipc/wire-format.md`.

## What's in it

| Item | For | File | Docs |
|---|---|---|---|
| `Listener` | `bind(path)` (stale-socket replace, remove on drop), `accept` | `ipc/src/conn.rs` | `index.md` |
| `Conn` | `connect`, `from_fd`, `open`, `request`, `next_call`, `peer`, `close` | `ipc/src/conn.rs` | `index.md` |
| `Call` | `send`, `send_with_fds`, `reply`, `finish`, `recv`, `recv_with_fds`, `cancel` | `ipc/src/conn.rs` | `index.md` |
| `pair()` | two connected `Fd`s, to hand a connection to another process | `ipc/src/conn.rs` | `index.md` |
| `relay` | a connection to a server over other streams, such as those of `ssh` | `ipc/src/conn.rs` | `index.md` |
| `Message`, `Decoder`, `#[derive(Message)]` | binary codec; derive for structs and enums | `ipc/src/message.rs`, `ipc-macros/src/lib.rs` | `wire-format.md` |
| `Peer` | pid, uid/gid (Unix), sid (Windows) from the OS | `ipc/src/peer.rs` | `index.md` |
| `Fd` | owned descriptor/handle; `From<File>`, `OwnedFd`/`OwnedHandle` | `ipc/src/fd.rs`, `sys/*.rs` | `index.md` |
| `MAX_MESSAGE_BYTES`, `MAX_FDS` | 16 MiB per message, 64 descriptors per message | `ipc/src/frame.rs` | `index.md` |
| `Error` | `g1_core::error!` enum: Io, Closed, Cancelled, NoReply, Decode, TooLarge, TooManyFds, Protocol | `ipc/src/error.rs` | `index.md` |

## When to use what

- One question, one answer: `conn.request(&req)` on the client, `call.recv()` + `call.reply(&resp)`
  on the server.
- A subscription or upload: `conn.open()`, then `send` / `recv` until `None`, `finish` to end your
  direction, `cancel` (or drop the `Call`) to abort.
- The server pushing to a client: the server also calls `conn.open()`; calls run both ways on one
  connection.
- Authorization: check `conn.peer()` (uid/gid on Unix, sid on Windows) before acting; the fields
  that don't apply are `None`, so checks fail closed.
- Introducing two processes: `pair()`, pass one end with `send_with_fds`, both sides
  `Conn::from_fd`.
- Application errors go inside messages (`Result<T, E>` is a `Message`); `Error` is for transport
  failures.

## How it's built

- **Threads (`conn.rs`).** Each `Conn` starts one reader thread (`g1-ipc-reader`) holding
  `Arc<Shared>`. User handles hold `Arc<Handle>`; `Handle::drop` shuts the socket down, which ends
  the reader. `Call` holds a `Conn` clone, so a live call keeps the connection open.
- **State.** All call state is in one `State` (`calls: HashMap<(opened_here, id), CallState>`,
  `incoming`, `buffered`, `closed`) behind one `g1_core::Mutex`, with one `Condvar` that is
  `notify_all`ed on every change. Lock order: `Shared::writer`, then `Shared::state`. The reader
  never writes, or two peers that both send could wait for each other forever.
- **Sending.** `Shared::send_frame` takes `writer`, then decides the frame flags under `state`
  (so the `OPEN` flag goes on the first frame actually written for a call even with concurrent
  senders), then encodes the message straight into the shared write buffer and writes it whole.
  The buffer is dropped back to empty when it grew past 1 MiB.
- **Call ids.** Each side counts from 1; the `OPENER` flag on a frame tells the receiver which
  side's numbering it is. `deliver` rejects `OPEN` on a key that exists or that claims to be ours.
- **Cancellation.** `cancel` marks the call and sends `CANCEL` only if the peer knows the call
  (`open_sent`) and it isn't finished both ways. `Call::drop` = `cancel` + removing the state.
  Frames for unknown keys are dropped (the call was dropped here).
- **Backpressure.** Queued items count `payload + 64` bytes, a pending incoming call 64 bytes,
  against 64 MiB per connection; above it `deliver` waits on the condvar. Every removal from a
  queue must subtract the same cost (`Item::cost`) and notify.
- **Codec (`message.rs`).** Fixed-width LE numbers, LEB128 lengths/tags. `Decoder::read_len`
  rejects lengths above the bytes left; `Vec`, `Box`, `BTreeMap` decode inside `nested`, capped at
  depth 128 (every recursive type goes through one of them). `Vec<u8>` uses the hidden
  `encode_items`/`decode_items` overrides on `u8` for bulk copies.
- **Derive (`ipc-macros`).** Hand-written over `proc_macro`; emits `impl Message` as a string.
  Default path `::g1::ipc`, `#[ipc(crate = path)]` to override. Uses hidden `__encode_tag`,
  `Decoder::tag` and `Decoder::unknown_variant`. Rejects generics and `where` clauses.
- **Unix (`sys/unix.rs` + `linux.rs`/`macos.rs`).** std `UnixStream`/`UnixListener`; hand-declared
  `sendmsg`/`recvmsg`. `linux.rs`/`macos.rs` hold the struct layouts (`msghdr`, `cmsghdr` differ:
  `usize` vs `u32` lengths, 8- vs 4-byte cmsg alignment), flags (`MSG_NOSIGNAL`/`MSG_CMSG_CLOEXEC`
  on Linux; `SO_NOSIGPIPE` and per-fd `FD_CLOEXEC` on macOS) and peer credentials. Received
  descriptors go into a FIFO; each frame takes `header.fds` from the front (`import_fds`). The
  frame's fd slots are zero on Unix. Control buffers are `u64` arrays for alignment.
- **Releases.** Where `RELEASES_FDS` is set (macOS and Windows), the sender keeps descriptors in
  `pending`, put there before the frame is written, until the receiver's `RELEASE_FDS` frame. On
  macOS a socket that no process has open while it is on its way can arrive broken. The receiver
  counts what it owes in `State::releases`, and the `g1-ipc-release` thread, started with the first
  one, sends them.
- **Windows (`sys/windows.rs`).** Byte-mode named pipes with `FILE_FLAG_OVERLAPPED` (synchronous
  handles would serialize the reader's pending read with writes). Each read/write waits on its own
  event via `GetOverlappedResult`. Descriptors: sender writes its handle values into the slots and
  keeps the handles in `pending`; receiver `DuplicateHandle`s from the
  peer process opened at connect. Shutdown: set `closing`, `CancelIoEx`; the reader re-checks
  `closing` after starting each read. The peer's SID: a server impersonates the pipe's client for a
  moment (`client_sid`), since it can't open the process of an elevated one; a client opens the
  server's process.
- **Platform contract.** `sys/mod.rs` lists the items every backend provides; `#[cfg]` appears
  only under `sys/`.

## Changing it

- The Windows and macOS backends are type-checked by `cargo xtask check` but their tests run only
  on a macOS or Windows machine (`check --quick` there, or the CI runners when started by hand). Say so in your report when you change them.
- A change to frame layout, flags or the message encoding changes the wire format: update
  `docs/ipc/wire-format.md` and the frame/message tests together.
- Any new place that removes items from a call queue must subtract `Item::cost` from `buffered`
  and `notify_all`, or the reader can block forever.
- Never hold `state` and then take `writer`.
- Decoding must stay safe on hostile input: no allocation sized from the wire beyond the bytes
  left, no recursion outside `Decoder::nested`. Add a test with forged input for any new impl.
- Tests that use a socket path put it under `std::env::temp_dir()` with the process id in the name.
- Tests in `conn.rs` (unit) and `tests/ipc.rs` (derive, listener, fd passing, handoff, threads,
  size limits, cancellation); the example `examples/ipc` runs a real second process.
