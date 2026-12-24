# g1-ipc

`g1-ipc` connects processes on one machine: a kernel and the services, shells and command-line
tools that talk to it. It uses Unix domain sockets on Linux and macOS and named pipes on Windows,
behind one API. A connection carries any number of calls at once, in both directions. A call is a
request and its reply, or a stream of messages either way, and either side can cancel it. Messages
are plain structs and enums. The operating system says who the peer is (pid, uid, gid), so a server
can decide what a caller may do. Messages can carry open file descriptors.

Enable it through the umbrella crate with `features = ["ipc"]` (`g1::ipc`), or depend on `g1-ipc`
directly. It has no dependencies outside `g1-core`.

- [wire-format.md](wire-format.md): the frames on the socket and the binary encoding of messages.

## Connections

A server binds a `Listener` to a path and accepts clients; a client connects to the same path.
Every `Conn` has a background thread that reads from the socket, so a server usually handles each
connection on its own thread and needs no other threads.

```rust,no_run
use g1_ipc::{Conn, Listener, Message};

#[derive(Message)]
#[ipc(crate = g1_ipc)]
enum Request {
    Uptime,
    Echo(String),
}

#[derive(Message)]
#[ipc(crate = g1_ipc)]
enum Response {
    Seconds(u64),
    Text(String),
}

fn serve(path: &str) -> Result<(), g1_ipc::Error> {
    let listener = Listener::bind(path)?;
    loop {
        let conn = listener.accept()?;
        std::thread::spawn(move || {
            while let Some(call) = conn.next_call() {
                let Ok(Some(request)) = call.recv::<Request>() else { continue };
                let response = match request {
                    Request::Uptime => Response::Seconds(42),
                    Request::Echo(text) => Response::Text(text),
                };
                let _ = call.reply(&response);
            }
        });
    }
}

fn client(path: &str) -> Result<(), g1_ipc::Error> {
    let conn = Conn::connect(path)?;
    let Response::Seconds(uptime) = conn.request(&Request::Uptime)? else {
        return Err(g1_ipc::Error::NoReply);
    };
    assert_eq!(uptime, 42);
    Ok(())
}
```

`Listener::bind` replaces a socket file that a crashed server left behind (nothing accepts on it),
refuses a path a live server is using, and removes the file when the `Listener` is dropped. On
Windows the path names the pipe `\\.\pipe\<path>` (with `/` and `\` turned into `-`); a name that
already starts with `\\.\pipe\` is used as is. Clients on other machines are refused.

`Conn` is a handle: clones share one connection, which closes when the last clone and the last
`Call` on it are dropped, or at once with `close`. When it closes, waiting calls fail with
`Error::Closed` and `next_call` returns `None`.

## Calls

`conn.open()` starts a call, and the peer receives it from `next_call`. Each side sends any number
of messages and ends its own direction with `finish`; `recv` returns `None` once the peer has
finished. `reply` sends a last message and finishes in one frame. `conn.request(&message)` opens a
call, sends one message and waits for one back.

Either side can `cancel` a call: messages not yet received are dropped, and from then on `send` and
`recv` return `Error::Cancelled` on both sides. Dropping a call that isn't finished in both
directions cancels it. A server that returns early or panics while handling a call therefore never
leaves its client waiting. All `Call` methods take `&self`, so one thread can cancel a call another
thread is waiting on.

```rust
use g1_ipc::{Conn, Error, pair};

let (a, b) = pair()?;
let (client, server) = (Conn::from_fd(a)?, Conn::from_fd(b)?);

let producer = std::thread::spawn(move || {
    let call = server.next_call().expect("a call");
    let mut tick = 0u64;
    while call.send(&tick).is_ok() {
        tick += 1;
    }
});

let ticks = client.open();
ticks.finish()?;
for expected in 0..3u64 {
    assert_eq!(ticks.recv::<u64>()?, Some(expected));
}
ticks.cancel();
assert!(matches!(ticks.recv::<u64>(), Err(Error::Cancelled)));
producer.join().expect("producer");
# Ok::<(), g1_ipc::Error>(())
```

Calls in both directions share the connection, so a server can open calls to its client (to push
events, or to ask it something) while the client's own calls go on.

## Messages

Anything that implements `Message` can be sent. `#[derive(Message)]` implements it for structs and
enums whose fields are `Message`. The trait is implemented for integers, floats, `bool`, `char`,
`()`, `String`, `Vec<T>`, `[T; N]`, `Option<T>`, `Result<T, E>`, `Box<T>`, `BTreeMap<K, V>` and
tuples of up to four. Generic types can't be derived. The derive refers to the crate as `::g1::ipc`;
with `g1-ipc` as a direct dependency, add `#[ipc(crate = g1_ipc)]`.

```rust
use g1_ipc::Message;

#[derive(Debug, PartialEq, Message)]
#[ipc(crate = g1_ipc)]
struct Spawn {
    program: String,
    args: Vec<String>,
    env: Option<Vec<(String, String)>>,
}

let spawn = Spawn { program: "shell".into(), args: vec!["-l".into()], env: None };
assert_eq!(Spawn::from_bytes(&spawn.to_bytes())?, spawn);
# Ok::<(), g1_ipc::Error>(())
```

The encoding is compact and positional (see [wire-format.md](wire-format.md)): fields carry no
names, so both sides must be built from the same definitions. A new enum variant at the end is
compatible as long as old peers never receive it. Any other change to a message type is a new
protocol. A message that doesn't decode gives `Error::Decode` for that `recv` only; the call and
the connection go on.

## Over another stream

`relay(path, input, output)` carries a connection to the server at `path` over any byte stream. A
program that runs it with its standard streams makes the server reachable for whoever started the
program, for example over SSH. The far side turns its end of the stream into the `Conn`; with one end
of a `pair()` as the standard streams of `ssh`, that is `Conn::from_fd` with the other end.

Descriptors don't pass, and the server's `peer()` is the program that relays.

## Peer credentials

`conn.peer()` returns the `Peer` the operating system recorded when the connection was made: on
Linux `SO_PEERCRED`, on macOS `getpeereid` and `LOCAL_PEERPID`, on Windows the pipe's client or
server process id and the security identifier (SID) of its user. A server gets the SID of a client
from the pipe, so also of one that runs with administrator rights the server doesn't have; a client
gets `None` for such a server. The peer can't forge it, so it is what a server checks before acting on a request:

```rust
use g1_ipc::Conn;

fn may_shut_down(conn: &Conn, owner_uid: u32) -> bool {
    let peer = conn.peer();
    peer.uid == Some(0) || peer.uid == Some(owner_uid)
}
```

`uid` and `gid` are `None` on Windows and `sid` is `None` elsewhere, so a check written for one
platform fails closed on the other. For a connection made from a `pair`, the peer is the process
that called `pair`, wherever the descriptor went afterwards.

## Passing descriptors

`send_with_fds` attaches up to `MAX_FDS` open descriptors (`Fd`) to a message, and
`recv_with_fds` returns them with it. The receiver gets its own descriptors for the same open
files, sockets or pipes. `Fd` converts from and to `File`, `OwnedFd` (Unix) and `OwnedHandle`
(Windows).

`pair()` makes two connected descriptors. Passing one end to another process gives two parties a
direct connection that a third one set up: a kernel can introduce a shell to a service without
either of them binding a path.

```rust
use std::io::{Read, Seek, Write};

use g1_ipc::{Conn, Fd, pair};

let (a, b) = pair()?;
let (sender, receiver) = (Conn::from_fd(a)?, Conn::from_fd(b)?);

let path = std::env::temp_dir().join(format!("g1-ipc-docs-{}", std::process::id()));
let mut file = std::fs::File::create(&path)?;
file.write_all(b"handed over")?;
let file = std::fs::File::open(&path)?;
std::fs::remove_file(&path)?;

let call = sender.open();
call.send_with_fds(&"log".to_string(), vec![Fd::from(file)])?;
call.finish()?;

let incoming = receiver.next_call().expect("a call");
let (name, mut fds) = incoming.recv_with_fds::<String>()?.expect("a message");
let mut text = String::new();
let mut file = std::fs::File::from(fds.remove(0));
file.rewind()?;
file.read_to_string(&mut text)?;
assert_eq!((name.as_str(), text.as_str()), ("log", "handed over"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

On Linux and macOS descriptors travel as `SCM_RIGHTS`. On macOS and Windows the sender's copies stay
open until the receiver has taken its own, so keep the connection open until then; a reply from the
receiver shows that it has. On Windows the receiver duplicates each
handle out of the sender's process. That needs `PROCESS_DUP_HANDLE` access to the sender, which a
process has for others running as the same user but not for a more privileged one. On Windows,
handles also work only on connections whose peer is the process that sends them, which isn't the
case for a `pair` end passed to a third process.

## Limits

- A message is at most `MAX_MESSAGE_BYTES` (16 MiB) encoded; `send` returns `Error::TooLarge` for
  a bigger one. A peer that sends a bigger frame breaks the protocol, and the connection closes.
- At most `MAX_FDS` (64) descriptors go with one message.
- Received messages that no `recv` has taken yet are buffered per connection up to 64 MiB. Above
  that, the reader thread stops reading until calls are drained or dropped, and the peer's sends
  block. So a peer can't make a process buffer without bound, and a reader that never drains a
  call holds up the others on the same connection.
- Decoding never trusts a length from the wire: lengths are checked against the bytes received,
  and nesting through `Vec`, `Box` and maps stops at 128 levels. A hostile peer can make a decode
  fail, but can't make it allocate more than its message size or overflow the stack.
