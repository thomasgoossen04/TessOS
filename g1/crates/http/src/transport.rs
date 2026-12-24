//! Transport abstraction for server listeners and client connections.
//!
//! TCP is the built-in implementation. Custom transports (such as TLS with ALPN) implement
//! [`Stream`], [`Acceptor`], and [`Connector`] without changing the HTTP layer.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use g1_core::Mutex;

/// Application protocol selected for a connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Protocol {
    /// Detect the HTTP/2 connection preface automatically; otherwise speak HTTP/1.1.
    #[default]
    Auto,
    Http11,
    Http2,
}

/// Full-duplex byte stream backing a single HTTP connection.
pub trait Stream: Read + Write + Send + 'static {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn split(self: Box<Self>) -> io::Result<(Box<dyn Read + Send>, Box<dyn Write + Send>)>;

    /// Arranges for `abort` to close this connection from any thread, which wakes a blocked
    /// read. Transports without such an operation keep the default, and an abort then takes
    /// effect at the next read.
    fn close_on_abort(&self, abort: &AbortHandle) {
        let _ = abort;
    }
}

/// Aborts a request from any thread: a blocked read returns, and every later read fails. Clones
/// abort the same request; `AbortHandle::default()` makes a new one.
#[derive(Clone, Default)]
pub struct AbortHandle {
    inner: Arc<AbortInner>,
}

#[derive(Default)]
struct AbortInner {
    aborted: AtomicBool,
    close: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl AbortHandle {
    pub fn abort(&self) {
        if self.inner.aborted.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(close) = self.inner.close.lock().as_ref() {
            close();
        }
    }

    pub fn is_aborted(&self) -> bool {
        self.inner.aborted.load(Ordering::Acquire)
    }

    /// Runs `close` when the handle is aborted, or at once if it already was. It replaces the
    /// closure given before; transports call this from [`Stream::close_on_abort`].
    pub fn on_abort(&self, close: impl Fn() + Send + Sync + 'static) {
        let mut slot = self.inner.close.lock();
        if self.is_aborted() {
            close();
        }
        *slot = Some(Box::new(close));
    }

    pub(crate) fn detach(&self) {
        *self.inner.close.lock() = None;
    }
}

impl fmt::Debug for AbortHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AbortHandle")
            .field("aborted", &self.is_aborted())
            .finish()
    }
}

impl Stream for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }

    fn split(self: Box<Self>) -> io::Result<(Box<dyn Read + Send>, Box<dyn Write + Send>)> {
        let writer = self.try_clone()?;
        Ok((self, Box::new(writer)))
    }

    fn close_on_abort(&self, abort: &AbortHandle) {
        if let Ok(stream) = self.try_clone() {
            abort.on_abort(move || {
                let _ = stream.shutdown(Shutdown::Both);
            });
        }
    }
}

/// Accepts incoming server connections.
pub trait Acceptor: Send + 'static {
    fn local_addr(&self) -> io::Result<SocketAddr>;
    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()>;
    /// The stream it returns is a blocking one, whatever `set_nonblocking` made the acceptor.
    fn accept(&self) -> io::Result<(Box<dyn Stream>, SocketAddr, Protocol)>;
}

/// Plain TCP [`Acceptor`] backed by [`TcpListener`].
pub struct TcpAcceptor {
    listener: TcpListener,
}

impl TcpAcceptor {
    pub fn bind(addr: impl ToSocketAddrs) -> io::Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(addr)?,
        })
    }
}

impl Acceptor for TcpAcceptor {
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.listener.set_nonblocking(nonblocking)
    }

    fn accept(&self) -> io::Result<(Box<dyn Stream>, SocketAddr, Protocol)> {
        let (stream, addr) = self.listener.accept()?;
        stream.set_nonblocking(false)?;
        let _ = stream.set_nodelay(true);
        Ok((Box::new(stream), addr, Protocol::Auto))
    }
}

/// Opens outbound client connections.
pub trait Connector: Send + Sync + 'static {
    fn connect(
        &self,
        scheme: &str,
        host: &str,
        port: u16,
        timeout: Option<Duration>,
    ) -> io::Result<(Box<dyn Stream>, Protocol)>;
}

/// Plain TCP [`Connector`] for `http://` URLs.
#[derive(Debug, Default, Clone, Copy)]
pub struct TcpConnector;

impl Connector for TcpConnector {
    fn connect(
        &self,
        scheme: &str,
        host: &str,
        port: u16,
        timeout: Option<Duration>,
    ) -> io::Result<(Box<dyn Stream>, Protocol)> {
        if scheme != "http" {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unsupported scheme `{scheme}` for plain TCP connector"),
            ));
        }
        let mut addrs = (host, port).to_socket_addrs()?;
        let first = addrs.next().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("could not resolve `{host}:{port}`"),
            )
        })?;
        let stream = match timeout {
            Some(dur) => TcpStream::connect_timeout(&first, dur)?,
            None => TcpStream::connect(first)?,
        };
        let _ = stream.set_nodelay(true);
        Ok((Box::new(stream), Protocol::Auto))
    }
}

/// Reader that yields a small buffered prefix before reading from the inner reader.
pub(crate) struct PrefixedReader<R> {
    prefix: Vec<u8>,
    pos: usize,
    inner: R,
}

impl<R: Read> PrefixedReader<R> {
    pub(crate) fn new(prefix: Vec<u8>, inner: R) -> Self {
        Self {
            prefix,
            pos: 0,
            inner,
        }
    }
}

impl<R: Read> Read for PrefixedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.prefix[self.pos..self.pos + n]);
            self.pos += n;
            return Ok(n);
        }
        self.inner.read(buf)
    }
}
