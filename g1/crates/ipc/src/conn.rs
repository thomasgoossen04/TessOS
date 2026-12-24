//! `Listener`, `Conn` and `Call`: a connection carries any number of calls in both directions at
//! once. Each `Conn` has one reader thread that reads frames and sorts them into the queue of their
//! call; user threads send frames themselves under a writer lock. All per-call state lives in one
//! `State` behind one mutex, and one condition variable wakes every waiter when it changes.
//!
//! Lock order: `Shared::writer`, then `Shared::state`. The reader thread never writes: when both
//! sides wait for the other to read, only the readers can end it. The releases of received
//! descriptors go out from a thread of their own, which starts with the first one.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, MutexGuard, PoisonError};

use g1_core::{HashMap, Mutex};

use crate::error::Error;
use crate::fd::Fd;
use crate::frame::{
    self, CANCEL, DATA, END, HEADER_LEN, Header, MAX_FDS, MAX_MESSAGE_BYTES, MSG, OPEN, OPENER,
    RELEASE_FDS,
};
use crate::message::Message;
use crate::peer::Peer;
use crate::sys;

const MAX_BUFFERED_BYTES: usize = 64 << 20;
const CALL_OVERHEAD_BYTES: usize = 64;
const ITEM_OVERHEAD_BYTES: usize = 64;
const KEEP_WRITE_BUFFER_BYTES: usize = 1 << 20;

/// Accepts connections on a socket path (a named pipe on Windows).
pub struct Listener {
    sys: sys::Listener,
}

impl Listener {
    /// Listens on `path`. A socket file left behind by a process that no longer listens is
    /// replaced; the file is removed again when the `Listener` is dropped. On Windows the path
    /// names the pipe `\\.\pipe\<path>`.
    pub fn bind(path: impl AsRef<Path>) -> Result<Listener, Error> {
        Ok(Listener {
            sys: sys::Listener::bind(path.as_ref())?,
        })
    }

    /// Waits for the next client.
    pub fn accept(&self) -> Result<Conn, Error> {
        Conn::start(self.sys.accept()?)
    }
}

/// Two connected descriptors: pass one to another process (with `Call::send_with_fds` or to a
/// child), and both sides turn theirs into a connection with `Conn::from_fd`.
pub fn pair() -> Result<(Fd, Fd), Error> {
    let (a, b) = sys::pair()?;
    Ok((Fd(a), Fd(b)))
}

/// Carries a connection to the server at `path` over a byte stream, such as the standard streams of
/// a program that was started over SSH: the far end of the stream has the `Conn`. Returns when
/// either side closes. Descriptors don't pass.
pub fn relay(
    path: impl AsRef<Path>,
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
) -> Result<(), Error> {
    let socket = Arc::new(sys::Socket::connect(path.as_ref())?);
    let sending = Arc::clone(&socket);
    std::thread::Builder::new()
        .name("g1-ipc-relay".into())
        .spawn(move || {
            let mut bytes = vec![0; 64 << 10];
            loop {
                match input.read(&mut bytes) {
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if sending
                            .write_frame(&mut bytes[..read], 0, Vec::new())
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            sending.shutdown();
        })?;
    let mut bytes = vec![0; 64 << 10];
    let relayed = loop {
        match socket.read(&mut bytes) {
            Ok(0) => break Ok(()),
            Ok(read) => {
                if let Err(err) = output
                    .write_all(&bytes[..read])
                    .and_then(|()| output.flush())
                {
                    break Err(err.into());
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => break Err(err.into()),
        }
    };
    socket.shutdown();
    relayed
}

/// One connection to a peer process. Cloning gives another handle to the same connection; it
/// closes when the last handle and the last `Call` on it are dropped, or on `close`.
#[derive(Clone)]
pub struct Conn {
    handle: Arc<Handle>,
}

struct Handle {
    shared: Arc<Shared>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.close();
    }
}

type Key = (bool, u64);

struct Shared {
    socket: sys::Socket,
    peer: Peer,
    next_call: AtomicU64,
    writer: Mutex<Vec<u8>>,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    closed: bool,
    calls: HashMap<Key, CallState>,
    incoming: VecDeque<u64>,
    buffered: usize,
    /// `RELEASE_FDS` frames to send.
    releases: usize,
    release_thread: bool,
}

#[derive(Default)]
struct CallState {
    queue: VecDeque<Item>,
    open_sent: bool,
    finished: bool,
    peer_done: bool,
    cancelled: bool,
}

struct Item {
    payload: Vec<u8>,
    fds: Vec<Fd>,
}

impl Item {
    /// What the item counts against `MAX_BUFFERED_BYTES`.
    fn cost(&self) -> usize {
        self.payload.len() + ITEM_OVERHEAD_BYTES
    }
}

impl Conn {
    pub fn connect(path: impl AsRef<Path>) -> Result<Conn, Error> {
        Conn::start(sys::Socket::connect(path.as_ref())?)
    }

    /// Makes a connection from one end of a `pair`.
    pub fn from_fd(fd: Fd) -> Result<Conn, Error> {
        Conn::start(sys::Socket::from_fd(fd.0)?)
    }

    fn start(socket: sys::Socket) -> Result<Conn, Error> {
        let shared = Arc::new(Shared {
            peer: socket.peer()?,
            socket,
            next_call: AtomicU64::new(1),
            writer: Mutex::new(Vec::new()),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        });
        let reader = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("g1-ipc-reader".into())
            .spawn(move || reader.read_until_closed())?;
        Ok(Conn {
            handle: Arc::new(Handle { shared }),
        })
    }

    pub fn peer(&self) -> &Peer {
        &self.shared().peer
    }

    /// Starts a call. Nothing is sent until the first `send`, `reply` or `finish`.
    pub fn open(&self) -> Call {
        let id = self.shared().next_call.fetch_add(1, Ordering::Relaxed);
        let key = (true, id);
        self.shared().lock().calls.insert(key, CallState::default());
        Call {
            conn: self.clone(),
            key,
        }
    }

    /// Sends `request` as a call of its own and waits for the first message the peer sends back.
    pub fn request<Req: Message, Resp: Message>(&self, request: &Req) -> Result<Resp, Error> {
        let call = self.open();
        call.reply(request)?;
        call.recv()?.ok_or(Error::NoReply)
    }

    /// Waits for the next call the peer opens; `None` once the connection is closed.
    pub fn next_call(&self) -> Option<Call> {
        let shared = self.shared();
        let mut state = shared.lock();
        loop {
            if let Some(id) = state.incoming.pop_front() {
                state.buffered -= CALL_OVERHEAD_BYTES;
                shared.changed.notify_all();
                return Some(Call {
                    conn: self.clone(),
                    key: (false, id),
                });
            }
            if state.closed {
                return None;
            }
            state = shared.wait(state);
        }
    }

    /// Closes the connection now: calls waiting on either side fail with `Error::Closed`.
    pub fn close(&self) {
        self.shared().close();
    }

    pub fn is_closed(&self) -> bool {
        self.shared().lock().closed
    }

    fn shared(&self) -> &Shared {
        &self.handle.shared
    }
}

/// One exchange on a connection: any number of messages in each direction, each side ending its
/// own direction with `finish` (or `reply`), either side able to `cancel` the whole call.
///
/// Dropping a call that isn't finished in both directions cancels it, so a peer waiting on it
/// never hangs. Methods take `&self`: another thread can `cancel` a call that one is waiting on.
pub struct Call {
    conn: Conn,
    key: Key,
}

impl Call {
    pub fn send<M: Message>(&self, message: &M) -> Result<(), Error> {
        self.send_message(&mut |out| message.encode(out), Vec::new(), false)
    }

    /// Sends a message with descriptors attached (at most `MAX_FDS`).
    pub fn send_with_fds<M: Message>(&self, message: &M, fds: Vec<Fd>) -> Result<(), Error> {
        self.send_message(&mut |out| message.encode(out), fds, false)
    }

    /// Sends a last message and finishes this side of the call: the answer to a request.
    pub fn reply<M: Message>(&self, message: &M) -> Result<(), Error> {
        self.send_message(&mut |out| message.encode(out), Vec::new(), true)
    }

    /// Ends this side of the call: the peer's `recv` returns `None` after the messages sent so far.
    /// Finishing twice does nothing.
    pub fn finish(&self) -> Result<(), Error> {
        self.conn
            .shared()
            .send_frame(self.key, DATA, Vec::new(), &mut |_| {}, &mut |call| {
                if call.finished {
                    return Ok(None);
                }
                let flags = END | open_flag(call);
                call.finished = true;
                Ok(Some(flags))
            })
    }

    /// The next message from the peer, or `None` once the peer has finished its side.
    pub fn recv<M: Message>(&self) -> Result<Option<M>, Error> {
        let Some(item) = self.recv_item()? else {
            return Ok(None);
        };
        M::from_bytes(&item.payload).map(Some)
    }

    /// Like `recv`, with the descriptors attached to the message.
    pub fn recv_with_fds<M: Message>(&self) -> Result<Option<(M, Vec<Fd>)>, Error> {
        let Some(item) = self.recv_item()? else {
            return Ok(None);
        };
        let message = M::from_bytes(&item.payload)?;
        Ok(Some((message, item.fds)))
    }

    /// Aborts the call on both sides: from now on `send` and `recv` fail with `Error::Cancelled`
    /// here and at the peer. Messages not yet received are dropped.
    pub fn cancel(&self) {
        let _ =
            self.conn
                .shared()
                .send_frame(self.key, CANCEL, Vec::new(), &mut |_| {}, &mut |call| {
                    if call.cancelled || (call.finished && call.peer_done) {
                        return Ok(None);
                    }
                    call.cancelled = true;
                    Ok(call.open_sent.then_some(0))
                });
        self.conn.shared().changed.notify_all();
    }

    /// Whether either side cancelled the call or the connection is gone.
    pub fn is_cancelled(&self) -> bool {
        let state = self.conn.shared().lock();
        let call = state.calls.get(&self.key);
        state.closed || call.is_some_and(|call| call.cancelled)
    }

    pub fn peer(&self) -> &Peer {
        self.conn.peer()
    }

    fn send_message(
        &self,
        body: &mut dyn FnMut(&mut Vec<u8>),
        fds: Vec<Fd>,
        last: bool,
    ) -> Result<(), Error> {
        if fds.len() > MAX_FDS {
            return Err(Error::TooManyFds { count: fds.len() });
        }
        self.conn
            .shared()
            .send_frame(self.key, DATA, fds, body, &mut |call| {
                assert!(
                    !call.finished,
                    "message sent on a call after finish or reply"
                );
                let mut flags = MSG | open_flag(call);
                if last {
                    flags |= END;
                    call.finished = true;
                }
                Ok(Some(flags))
            })
    }

    fn recv_item(&self) -> Result<Option<Item>, Error> {
        let shared = self.conn.shared();
        let mut state = shared.lock();
        loop {
            let closed = state.closed;
            let call = state
                .calls
                .get_mut(&self.key)
                .expect("a live Call has a state");
            if call.cancelled {
                return Err(Error::Cancelled);
            }
            if let Some(item) = call.queue.pop_front() {
                state.buffered -= item.cost();
                shared.changed.notify_all();
                return Ok(Some(item));
            }
            if call.peer_done {
                return Ok(None);
            }
            if closed {
                return Err(Error::Closed);
            }
            state = shared.wait(state);
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.cancel();
        let shared = self.conn.shared();
        let mut state = shared.lock();
        if let Some(call) = state.calls.remove(&self.key) {
            let queued: usize = call.queue.iter().map(Item::cost).sum();
            state.buffered -= queued;
        }
        shared.changed.notify_all();
    }
}

fn open_flag(call: &mut CallState) -> u8 {
    if call.open_sent {
        return 0;
    }
    call.open_sent = true;
    OPEN
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }

    fn wait<'a>(&self, guard: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(guard)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.socket.shutdown();
        self.lock().closed = true;
        self.changed.notify_all();
    }

    /// Writes one frame for the call `key`. `decide` sees the call's state under the lock and
    /// returns the frame's flags, or `None` to send nothing.
    fn send_frame(
        &self,
        key: Key,
        kind: u8,
        fds: Vec<Fd>,
        body: &mut dyn FnMut(&mut Vec<u8>),
        decide: &mut dyn FnMut(&mut CallState) -> Result<Option<u8>, Error>,
    ) -> Result<(), Error> {
        let mut out = self.writer.lock();
        let flags = {
            let mut state = self.lock();
            let closed = state.closed;
            let call = state.calls.get_mut(&key).expect("a live Call has a state");
            if call.cancelled && kind != CANCEL {
                return Err(Error::Cancelled);
            }
            if closed {
                return if kind == CANCEL {
                    Ok(())
                } else {
                    Err(Error::Closed)
                };
            }
            match decide(call)? {
                Some(flags) => flags,
                None => return Ok(()),
            }
        };
        let result = self.write_frame(&mut out, key, kind, flags, fds, body);
        if out.capacity() > KEEP_WRITE_BUFFER_BYTES {
            *out = Vec::new();
        }
        result
    }

    fn write_frame(
        &self,
        out: &mut Vec<u8>,
        key: Key,
        kind: u8,
        flags: u8,
        fds: Vec<Fd>,
        body: &mut dyn FnMut(&mut Vec<u8>),
    ) -> Result<(), Error> {
        let fd_bytes = fds.len() * 8;
        out.clear();
        out.resize(HEADER_LEN + fd_bytes, 0);
        body(out);
        let len = out.len() - HEADER_LEN - fd_bytes;
        if len > MAX_MESSAGE_BYTES {
            return Err(Error::TooLarge { len });
        }
        let header = Header {
            len: len as u32,
            fds: fds.len() as u16,
            kind,
            flags: if key.0 { flags | OPENER } else { flags },
            call: key.1,
        };
        let mut header_bytes = Vec::with_capacity(HEADER_LEN);
        header.encode(&mut header_bytes);
        out[..HEADER_LEN].copy_from_slice(&header_bytes);
        let fds = fds.into_iter().map(|fd| fd.0).collect();
        self.socket
            .write_frame(out, HEADER_LEN, fds)
            .map_err(|err| self.write_error(err))
    }

    fn write_error(&self, err: io::Error) -> Error {
        let closed = self.lock().closed;
        if closed
            || matches!(
                err.kind(),
                io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::NotConnected
            )
        {
            return Error::Closed;
        }
        Error::Io { source: err }
    }

    fn queue_release(self: &Arc<Self>) -> Result<(), Error> {
        let mut state = self.lock();
        state.releases += 1;
        if !state.release_thread {
            let shared = Arc::clone(self);
            std::thread::Builder::new()
                .name("g1-ipc-release".into())
                .spawn(move || shared.send_releases())?;
            state.release_thread = true;
        }
        self.changed.notify_all();
        Ok(())
    }

    fn send_releases(&self) {
        loop {
            let mut state = self.lock();
            while state.releases == 0 && !state.closed {
                state = self.wait(state);
            }
            if state.closed {
                return;
            }
            state.releases -= 1;
            drop(state);
            if self.send_release().is_err() {
                return;
            }
        }
    }

    fn send_release(&self) -> Result<(), Error> {
        let mut out = self.writer.lock();
        let header = Header {
            len: 0,
            fds: 0,
            kind: RELEASE_FDS,
            flags: 0,
            call: 0,
        };
        out.clear();
        header.encode(&mut out);
        self.socket
            .write_frame(&mut out, HEADER_LEN, Vec::new())
            .map_err(|err| self.write_error(err))
    }

    fn read_until_closed(self: &Arc<Self>) {
        let _ = self.read_frames();
        self.socket.shutdown();
        let mut state = self.lock();
        state.closed = true;
        self.changed.notify_all();
    }

    fn read_frames(self: &Arc<Self>) -> Result<(), Error> {
        let mut input = Input::default();
        loop {
            if !input.fill(&self.socket, HEADER_LEN)? {
                return Ok(());
            }
            let header = Header::decode(input.take(HEADER_LEN).try_into().expect("16 bytes"))?;
            let fd_bytes = header.fds as usize * 8;
            if !input.fill(&self.socket, fd_bytes + header.len as usize)? {
                return Err(frame::protocol("connection ended inside a frame".into()));
            }
            let values: Vec<u64> = input
                .take(fd_bytes)
                .as_chunks::<8>()
                .0
                .iter()
                .map(|chunk| u64::from_le_bytes(*chunk))
                .collect();
            let payload = input.take(header.len as usize).to_vec();
            match header.kind {
                DATA => {
                    let fds = self.import_fds(&values)?;
                    self.deliver(header, payload, fds)?;
                }
                CANCEL => self.cancelled_by_peer(header),
                _ => self.socket.release_fds(),
            }
        }
    }

    fn import_fds(self: &Arc<Self>, values: &[u64]) -> Result<Vec<Fd>, Error> {
        if values.is_empty() {
            return Ok(Vec::new());
        }
        let fds = self.socket.import_fds(values);
        if sys::RELEASES_FDS {
            self.queue_release()?;
        }
        Ok(fds?.into_iter().map(Fd).collect())
    }

    fn deliver(&self, header: Header, payload: Vec<u8>, fds: Vec<Fd>) -> Result<(), Error> {
        let key = (header.flags & OPENER == 0, header.call);
        let mut state = self.lock();
        while state.buffered >= MAX_BUFFERED_BYTES && !state.closed {
            state = self.wait(state);
        }
        if header.flags & OPEN != 0 {
            if key.0 || state.calls.contains_key(&key) {
                return Err(frame::protocol(format!("call {} opened twice", key.1)));
            }
            let call = CallState {
                open_sent: true,
                ..CallState::default()
            };
            state.calls.insert(key, call);
            state.incoming.push_back(key.1);
            state.buffered += CALL_OVERHEAD_BYTES;
        }
        let mut added = 0;
        if let Some(call) = state.calls.get_mut(&key)
            && !call.cancelled
        {
            if header.flags & MSG != 0 {
                let item = Item { payload, fds };
                added = item.cost();
                call.queue.push_back(item);
            }
            if header.flags & END != 0 {
                call.peer_done = true;
            }
        }
        state.buffered += added;
        self.changed.notify_all();
        Ok(())
    }

    fn cancelled_by_peer(&self, header: Header) {
        let key = (header.flags & OPENER == 0, header.call);
        let mut state = self.lock();
        let Some(call) = state.calls.get_mut(&key) else {
            return;
        };
        call.cancelled = true;
        let queued: usize = call.queue.drain(..).map(|item| item.cost()).sum();
        state.buffered -= queued;
        self.changed.notify_all();
    }
}

/// The reader thread's receive buffer: bytes `start..end` of `buf` are read but not yet used.
#[derive(Default)]
struct Input {
    buf: Vec<u8>,
    start: usize,
    end: usize,
}

impl Input {
    /// Reads until `n` bytes are available; `false` if the connection ended first.
    fn fill(&mut self, socket: &sys::Socket, n: usize) -> Result<bool, Error> {
        if self.end - self.start >= n {
            return Ok(true);
        }
        self.buf.copy_within(self.start..self.end, 0);
        self.end -= self.start;
        self.start = 0;
        let wanted = n.max(64 << 10);
        if self.buf.len() < wanted {
            self.buf.resize(wanted, 0);
        }
        while self.end < n {
            let read = match socket.read(&mut self.buf[self.end..]) {
                Ok(read) => read,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err.into()),
            };
            if read == 0 {
                return Ok(false);
            }
            self.end += read;
        }
        Ok(true)
    }

    fn take(&mut self, n: usize) -> &[u8] {
        let slice = &self.buf[self.start..self.start + n];
        self.start += n;
        slice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> (Conn, Conn) {
        let (a, b) = pair().expect("pair");
        (
            Conn::from_fd(a).expect("conn a"),
            Conn::from_fd(b).expect("conn b"),
        )
    }

    #[test]
    fn request_gets_its_reply() {
        let (client, server) = connected();
        let worker = std::thread::spawn(move || {
            let call = server.next_call().expect("a call");
            let n: u32 = call.recv().expect("recv").expect("a message");
            call.reply(&(n * 2)).expect("reply");
        });
        let doubled: u32 = client.request(&21u32).expect("request");
        assert_eq!(doubled, 42);
        worker.join().expect("server thread");
    }

    #[test]
    fn calls_run_in_both_directions() {
        let (a, b) = connected();
        let echo = |conn: Conn| {
            std::thread::spawn(move || {
                while let Some(call) = conn.next_call() {
                    let text: String = call.recv().expect("recv").expect("a message");
                    call.reply(&text).expect("reply");
                }
            })
        };
        let (a_server, b_server) = (echo(a.clone()), echo(b.clone()));
        assert_eq!(
            a.request::<_, String>(&"from a".to_string()).expect("a"),
            "from a"
        );
        assert_eq!(
            b.request::<_, String>(&"from b".to_string()).expect("b"),
            "from b"
        );
        a.close();
        a_server.join().expect("a server");
        b_server.join().expect("b server");
    }

    #[test]
    fn streams_end_with_none() {
        let (client, server) = connected();
        let worker = std::thread::spawn(move || {
            let call = server.next_call().expect("a call");
            let mut sum = 0u64;
            while let Some(n) = call.recv::<u64>().expect("recv") {
                sum += n;
            }
            for i in 0..3u64 {
                call.send(&(sum + i)).expect("send");
            }
            call.finish().expect("finish");
        });
        let call = client.open();
        for n in 1..=4u64 {
            call.send(&n).expect("send");
        }
        call.finish().expect("finish");
        let mut got = Vec::new();
        while let Some(n) = call.recv::<u64>().expect("recv") {
            got.push(n);
        }
        assert_eq!(got, [10, 11, 12]);
        worker.join().expect("server thread");
    }

    #[test]
    fn cancel_reaches_the_peer() {
        let (client, server) = connected();
        let call = client.open();
        call.send(&1u8).expect("send");
        let incoming = server.next_call().expect("a call");
        call.cancel();
        assert!(matches!(call.recv::<u8>(), Err(Error::Cancelled)));
        loop {
            match incoming.recv::<u8>() {
                Ok(Some(_)) => continue,
                Err(Error::Cancelled) => break,
                other => panic!("expected Cancelled, got {:?}", other.map(|_| ())),
            }
        }
        assert!(incoming.is_cancelled());
    }

    #[test]
    fn dropping_an_unanswered_call_cancels_it() {
        let (client, server) = connected();
        let worker = std::thread::spawn(move || drop(server.next_call()));
        assert!(matches!(
            client.request::<_, u8>(&1u8),
            Err(Error::Cancelled)
        ));
        worker.join().expect("server thread");
    }

    #[test]
    fn closing_wakes_waiting_calls() {
        let (client, server) = connected();
        let call = client.open();
        call.send(&1u8).expect("send");
        drop(server);
        assert!(matches!(call.recv::<u8>(), Err(Error::Closed)));
        assert!(client.next_call().is_none());
    }

    #[test]
    fn peer_is_this_process_for_a_pair() {
        let (a, _b) = connected();
        assert_eq!(a.peer().pid, std::process::id());
    }

    #[test]
    fn too_many_fds_are_refused() {
        let (client, _server) = connected();
        let file =
            || Fd::from(std::fs::File::open(std::env::current_exe().expect("exe")).expect("open"));
        let fds: Vec<Fd> = (0..=MAX_FDS).map(|_| file()).collect();
        assert!(matches!(
            client.open().send_with_fds(&(), fds),
            Err(Error::TooManyFds { .. })
        ));
    }
}
