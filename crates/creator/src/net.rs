//! Downloads over HTTPS. TLS is rustls on g1's cryptography, and trusts only the authorities in
//! `roots/roots.pem`: those of GitHub and Arch, and the other large ones they could move to.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use g1::http::{
    AbortHandle, Client, ClientOptions, Connector, Method, Protocol, Request, ResponseReader,
    Status, Stream,
};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};

const ROOTS: &[u8] = include_bytes!("../roots/roots.pem");
const PATIENCE: Duration = Duration::from_secs(30);
/// The largest answer that is kept in memory: a page of GitHub's list of releases.
const MAX_TEXT: usize = 64 << 20;

/// A client for `http://` and `https://` addresses.
pub(crate) fn client() -> Result<Client, String> {
    let options = ClientOptions {
        connect_timeout: Some(PATIENCE),
        read_timeout: Some(PATIENCE),
        write_timeout: Some(PATIENCE),
        max_body_bytes: MAX_TEXT,
        ..ClientOptions::default()
    };
    Ok(Client::with_connector(options, Tls(config()?)))
}

/// Starts reading `url` at byte `from`, and says where the answer starts: servers may ignore `from`.
pub(crate) fn open(client: &Client, url: &str, from: u64) -> Result<(ResponseReader, u64), String> {
    let mut request = Request::new(Method::Get, "/")
        .header("user-agent", "tess-creator")
        .header("accept", "*/*");
    if from > 0 {
        request = request.header("range", format!("bytes={from}-"));
    }
    let answer = client
        .open(url, request, &AbortHandle::default())
        .map_err(|e| format!("{}: {e}", host(url)))?;
    match answer.status {
        Status(200) => Ok((answer, 0)),
        Status(206) if from > 0 => Ok((answer, from)),
        Status(403 | 429) => Err(format!("{} refuses more requests for now", host(url))),
        Status(code) => Err(format!("{} answered with error {code}", host(url))),
    }
}

/// The whole answer of `url`.
pub(crate) fn get(client: &Client, url: &str) -> Result<Vec<u8>, String> {
    let (mut answer, _) = open(client, url, 0)?;
    answer
        .read_body(MAX_TEXT)
        .map_err(|e| format!("{}: {e}", host(url)))
}

fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or(url)
}

fn config() -> Result<Arc<ClientConfig>, String> {
    let mut roots = RootCertStore::empty();
    for root in CertificateDer::pem_slice_iter(ROOTS) {
        let root = root.map_err(|e| format!("can't read the root certificates: {e}"))?;
        roots
            .add(root)
            .map_err(|e| format!("can't use a root certificate: {e}"))?;
    }
    let provider = Arc::new(rustls_graviola_quic::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| format!("can't set up TLS: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

struct Tls(Arc<ClientConfig>);

impl Connector for Tls {
    fn connect(
        &self,
        scheme: &str,
        host: &str,
        port: u16,
        timeout: Option<Duration>,
    ) -> io::Result<(Box<dyn Stream>, Protocol)> {
        let tcp = dial(host, port, timeout.unwrap_or(PATIENCE))?;
        if scheme == "http" {
            return Ok((Box::new(tcp), Protocol::Http11));
        }
        let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
        let session = ClientConnection::new(self.0.clone(), name).map_err(io::Error::other)?;
        let socket = tcp.try_clone()?;
        let stream = Secure {
            tls: Arc::new(Mutex::new(StreamOwned::new(session, tcp))),
            socket,
        };
        Ok((Box::new(stream), Protocol::Http11))
    }
}

/// Connects to the first address of `host` that answers.
fn dial(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "the server has no address");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// A TLS connection, whose halves share the session: HTTP/1.1 never reads and writes at once.
struct Secure {
    tls: Arc<Mutex<StreamOwned<ClientConnection, TcpStream>>>,
    socket: TcpStream,
}

impl Read for Secure {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        tls.read(buf)
    }
}

impl Write for Secure {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        tls.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut tls = self.tls.lock().unwrap_or_else(PoisonError::into_inner);
        tls.flush()
    }
}

impl Stream for Secure {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.socket.set_read_timeout(timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.socket.set_write_timeout(timeout)
    }

    fn split(self: Box<Self>) -> io::Result<(Box<dyn Read + Send>, Box<dyn Write + Send>)> {
        let writer = Secure {
            tls: self.tls.clone(),
            socket: self.socket.try_clone()?,
        };
        Ok((self, Box::new(writer)))
    }

    fn close_on_abort(&self, abort: &AbortHandle) {
        if let Ok(socket) = self.socket.try_clone() {
            abort.on_abort(move || drop(socket.shutdown(Shutdown::Both)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_certificates_can_be_used() {
        assert!(config().is_ok());
        assert_eq!(CertificateDer::pem_slice_iter(ROOTS).count(), 13);
    }
}
