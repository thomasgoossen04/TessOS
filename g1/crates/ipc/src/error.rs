//! The crate's error enum.

g1_core::error! {
    /// What can go wrong on an IPC connection.
    pub enum Error {
        /// The operating system refused a socket or pipe operation.
        Io { source: std::io::Error } => "ipc i/o failed: {source}",
        /// The connection ended, or `Conn::close` was called.
        Closed => "the ipc connection is closed",
        /// This side or the peer cancelled the call.
        Cancelled => "the call was cancelled",
        /// The peer finished a request without sending a response.
        NoReply => "the peer finished the call without a reply",
        /// A message's bytes don't match the type it was decoded as.
        Decode { detail: String } => "can't decode ipc message: {detail}",
        /// An encoded message is larger than `MAX_MESSAGE_BYTES`.
        TooLarge { len: usize } => "ipc message of {len} bytes is over the size limit",
        /// More than `MAX_FDS` descriptors were attached to one message.
        TooManyFds { count: usize } => "{count} descriptors attached to one ipc message is over the limit",
        /// The peer broke the wire protocol; the connection is closed.
        Protocol { detail: String } => "ipc protocol error: {detail}",
    }
}
