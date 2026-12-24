//! Multi-threaded blocking HTTP server with configurable limits and graceful shutdown.

use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::transport::{Acceptor, PrefixedReader, Protocol, Stream, TcpAcceptor};
use crate::{Error, Method, Response, Router, Status, h1, h2};

/// Configuration for [`Server`].
#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub addr: String,
    pub max_connections: usize,
    pub worker_threads: usize,
    pub read_timeout: Option<Duration>,
    pub write_timeout: Option<Duration>,
    pub max_header_bytes: usize,
    pub max_body_bytes: usize,
}

impl Default for ServerOptions {
    fn default() -> Self {
        let workers = thread::available_parallelism()
            .map(|n| n.get() * 2)
            .unwrap_or(8);
        Self {
            addr: "127.0.0.1:8080".to_string(),
            max_connections: 256,
            worker_threads: workers,
            read_timeout: Some(Duration::from_secs(30)),
            write_timeout: Some(Duration::from_secs(30)),
            max_header_bytes: 64 * 1024,
            max_body_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Blocking HTTP/1.1 and HTTP/2 server.
pub struct Server {
    router: Arc<Router>,
    options: ServerOptions,
}

impl Server {
    pub fn new(router: Router, options: ServerOptions) -> Self {
        Self {
            router: Arc::new(router),
            options,
        }
    }

    /// Binds to `options.addr` and runs the server until an unrecoverable error occurs.
    pub fn serve(self) -> Result<(), Error> {
        let acceptor = TcpAcceptor::bind(&self.options.addr)?;
        self.serve_with(Box::new(acceptor))
    }

    /// Binds to `options.addr` and starts serving on a background thread.
    pub fn spawn(self) -> Result<ServerHandle, Error> {
        let acceptor = TcpAcceptor::bind(&self.options.addr)?;
        self.spawn_with(Box::new(acceptor))
    }

    /// Runs the server using a custom [`Acceptor`] (for example, a TLS listener).
    pub fn serve_with(self, acceptor: Box<dyn Acceptor>) -> Result<(), Error> {
        let mut handle = self.spawn_with(acceptor)?;
        if let Some(thread) = handle.accept_thread.take() {
            let _ = thread.join();
        }
        Ok(())
    }

    /// Binds a UDP socket to `options.addr` and runs an HTTP/3 (QUIC + TLS 1.3) server.
    #[cfg(feature = "http3")]
    pub fn serve_http3(self, tls: crate::TlsServerConfig) -> Result<(), Error> {
        let mut handle = self.spawn_http3(tls)?;
        if let Some(thread) = handle.accept_thread.take() {
            let _ = thread.join();
        }
        Ok(())
    }

    /// Binds a UDP socket to `options.addr` and starts serving HTTP/3 on a background thread.
    #[cfg(feature = "http3")]
    pub fn spawn_http3(self, tls: crate::TlsServerConfig) -> Result<ServerHandle, Error> {
        let (socket, addr) = crate::h3::bind_udp(&self.options.addr)?;
        let _ = tls.build_rustls(vec![b"h3".to_vec()])?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_loop = Arc::clone(&stop);
        let router = self.router;
        let max_body = self.options.max_body_bytes;
        let thread = thread::spawn(move || {
            crate::h3::serve_loop(socket, router, tls, max_body, stop_loop);
        });
        Ok(ServerHandle {
            addr,
            stop,
            accept_thread: Some(thread),
        })
    }

    /// Starts the server on a background thread using a custom [`Acceptor`].
    pub fn spawn_with(self, acceptor: Box<dyn Acceptor>) -> Result<ServerHandle, Error> {
        let addr = acceptor.local_addr()?;
        acceptor.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_loop = Arc::clone(&stop);
        let shared = Arc::new(Shared {
            router: self.router,
            limits: h1::Limits {
                max_header_bytes: self.options.max_header_bytes,
                max_body_bytes: self.options.max_body_bytes,
            },
            read_timeout: self.options.read_timeout,
            write_timeout: self.options.write_timeout,
            max_connections: self.options.max_connections.max(1),
            active_connections: AtomicUsize::new(0),
            pool: ThreadPool::new(self.options.worker_threads.max(1)),
        });

        let accept_thread = thread::spawn(move || {
            accept_loop(acceptor, shared, stop_loop);
        });

        Ok(ServerHandle {
            addr,
            stop,
            accept_thread: Some(accept_thread),
        })
    }
}

/// Handle to a running background [`Server`].
pub struct ServerHandle {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl ServerHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Signals the accept loop to stop and waits for it to exit.
    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) struct Shared {
    pub(crate) router: Arc<Router>,
    pub(crate) limits: h1::Limits,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
    max_connections: usize,
    active_connections: AtomicUsize,
    pub(crate) pool: ThreadPool,
}

fn accept_loop(acceptor: Box<dyn Acceptor>, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        match acceptor.accept() {
            Ok((stream, peer, protocol)) => {
                if shared.active_connections.load(Ordering::Acquire) >= shared.max_connections {
                    let mut stream = stream;
                    let _ = h1::write_response(
                        &mut stream,
                        &Response::text(Status::SERVICE_UNAVAILABLE, "too many connections"),
                        false,
                        false,
                    );
                    continue;
                }
                shared.active_connections.fetch_add(1, Ordering::AcqRel);
                let shared = Arc::clone(&shared);
                thread::spawn(move || {
                    let _guard = ConnectionGuard(&shared.active_connections);
                    handle_connection(stream, peer, protocol, &shared);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

struct ConnectionGuard<'a>(&'a AtomicUsize);

impl Drop for ConnectionGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn handle_connection(
    stream: Box<dyn Stream>,
    peer: SocketAddr,
    protocol: Protocol,
    shared: &Arc<Shared>,
) {
    let _ = stream.set_read_timeout(shared.read_timeout);
    let _ = stream.set_write_timeout(shared.write_timeout);
    let Ok((reader, writer)) = stream.split() else {
        return;
    };
    match protocol {
        Protocol::Http11 => {
            serve_h1(reader, writer, peer, shared);
        }
        Protocol::Http2 => {
            h2::serve(reader, writer, peer, shared);
        }
        Protocol::Auto => {
            let mut reader = reader;
            let mut probe = Vec::with_capacity(h2::CLIENT_PREFACE.len());
            let mut byte = [0u8; 1];
            let mut is_h2 = true;
            while probe.len() < h2::CLIENT_PREFACE.len() {
                match reader.read(&mut byte) {
                    Ok(0) => {
                        is_h2 = false;
                        break;
                    }
                    Ok(_) => {
                        probe.push(byte[0]);
                        if !h2::CLIENT_PREFACE.starts_with(&probe) {
                            is_h2 = false;
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => return,
                }
            }
            if probe.is_empty() {
                return;
            }
            let combined = PrefixedReader::new(probe, reader);
            if is_h2 {
                h2::serve(combined, writer, peer, shared);
            } else {
                serve_h1(combined, writer, peer, shared);
            }
        }
    }
}

pub(crate) fn serve_h1<R: Read, W: Write>(
    reader: R,
    mut writer: W,
    peer: SocketAddr,
    shared: &Shared,
) {
    let mut buf_reader = BufReader::new(reader);
    loop {
        match h1::read_request(&mut buf_reader, shared.limits) {
            Ok(Some(mut parsed)) => {
                parsed.request.peer_addr = Some(peer);
                let is_head = parsed.request.method == Method::Head;
                let resp = shared.router.dispatch(parsed.request);
                let keep_alive = parsed.keep_alive
                    && !resp
                        .headers
                        .get_all("connection")
                        .any(|v| v.eq_ignore_ascii_case("close"));
                if h1::write_response(&mut writer, &resp, keep_alive, is_head).is_err() {
                    break;
                }
                if !keep_alive {
                    break;
                }
            }
            Ok(None) | Err(Error::ConnectionClosed) => break,
            Err(Error::Io { .. }) => break,
            Err(err) => {
                let status = match err {
                    Error::HeadersTooLarge => Status::REQUEST_HEADER_FIELDS_TOO_LARGE,
                    Error::BodyTooLarge => Status::PAYLOAD_TOO_LARGE,
                    _ => Status::BAD_REQUEST,
                };
                let _ = h1::write_response(
                    &mut writer,
                    &Response::text(status, err.to_string()),
                    false,
                    false,
                );
                break;
            }
        }
    }
}

type Task = Box<dyn FnOnce() + Send + 'static>;

struct PoolInner {
    queue: Mutex<VecDeque<Task>>,
    notify: Condvar,
    closed: AtomicBool,
}

pub(crate) struct ThreadPool {
    inner: Arc<PoolInner>,
    workers: Vec<JoinHandle<()>>,
}

impl ThreadPool {
    fn new(count: usize) -> Self {
        let inner = Arc::new(PoolInner {
            queue: Mutex::new(VecDeque::new()),
            notify: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let mut workers = Vec::with_capacity(count);
        for _ in 0..count {
            let inner = Arc::clone(&inner);
            workers.push(thread::spawn(move || worker_loop(&inner)));
        }
        Self { inner, workers }
    }

    pub(crate) fn execute(&self, task: impl FnOnce() + Send + 'static) {
        if let Ok(mut queue) = self.inner.queue.lock() {
            queue.push_back(Box::new(task));
            self.inner.notify.notify_one();
        }
    }
}

impl Drop for ThreadPool {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.notify.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker_loop(inner: &PoolInner) {
    loop {
        let task = {
            let Ok(mut queue) = inner.queue.lock() else {
                return;
            };
            loop {
                if let Some(task) = queue.pop_front() {
                    break task;
                }
                if inner.closed.load(Ordering::Acquire) {
                    return;
                }
                queue = match inner.notify.wait(queue) {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
        };
        task();
    }
}
