//! Local IPC between processes on one machine: Unix domain sockets on Linux and macOS, named pipes
//! on Windows. A `Conn` carries any number of `Call`s at once in both directions: a request and its
//! reply, or a stream of messages either way, each cancellable. Messages are plain structs and
//! enums with `#[derive(Message)]`; the peer's pid, uid and gid come from the operating system; and
//! messages can carry open file descriptors. See `docs/ipc/`.

mod conn;
mod error;
mod fd;
mod frame;
mod message;
mod peer;
mod sys;

pub use conn::{Call, Conn, Listener, pair, relay};
pub use error::Error;
pub use fd::Fd;
pub use frame::{MAX_FDS, MAX_MESSAGE_BYTES};
pub use g1_ipc_macros::Message;
pub use message::{Decoder, Message};
pub use peer::Peer;

#[doc(hidden)]
pub use message::encode_tag as __encode_tag;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ipc/index.md")]
struct DocsIpc;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/ipc/wire-format.md")]
struct DocsWireFormat;
