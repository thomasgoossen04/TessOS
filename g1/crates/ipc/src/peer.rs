//! `Peer`: who is on the other end of a connection, as the operating system reports it.

/// The process on the other end of a connection.
///
/// The operating system fills it in when the connection is made, so the peer can't lie about it.
/// For an end of a `pair`, it is the process that called `pair`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
    /// The effective user id on Linux and macOS; `None` on Windows, which identifies users by
    /// `sid`.
    pub uid: Option<u32>,
    /// The effective group id on Linux and macOS; `None` on Windows.
    pub gid: Option<u32>,
    /// The security identifier of the peer's user (`S-1-5-21-...`) on Windows; `None` elsewhere,
    /// and on Windows when the peer's process can't be queried.
    pub sid: Option<String>,
}
