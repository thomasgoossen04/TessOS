//! TLS 1.3 configuration backed by `rustls` and `rustls-graviola-quic`.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};

use crate::Error;

/// TLS server certificate chain and private key (DER-encoded).
#[derive(Debug, Clone)]
pub struct TlsServerConfig {
    pub cert_chain_der: Vec<Vec<u8>>,
    pub private_key_der: Vec<u8>,
}

impl TlsServerConfig {
    pub fn from_der(cert_chain_der: Vec<Vec<u8>>, private_key_der: Vec<u8>) -> Self {
        Self {
            cert_chain_der,
            private_key_der,
        }
    }

    /// Parses one or more `CERTIFICATE` blocks and a `PRIVATE KEY` block from PEM text.
    pub fn from_pem(cert_pem: &str, key_pem: &str) -> Result<Self, Error> {
        let certs = parse_pem_blocks(cert_pem, "CERTIFICATE")?;
        if certs.is_empty() {
            return Err(Error::tls("no CERTIFICATE block found in PEM"));
        }
        let mut keys = parse_pem_blocks(key_pem, "PRIVATE KEY")?;
        if keys.is_empty() {
            keys = parse_pem_blocks(key_pem, "EC PRIVATE KEY")?;
        }
        if keys.is_empty() {
            keys = parse_pem_blocks(key_pem, "RSA PRIVATE KEY")?;
        }
        let key = keys
            .into_iter()
            .next()
            .ok_or_else(|| Error::tls("no PRIVATE KEY block found in PEM"))?;
        Ok(Self {
            cert_chain_der: certs,
            private_key_der: key,
        })
    }

    pub(crate) fn build_rustls(&self, alpn: Vec<Vec<u8>>) -> Result<Arc<ServerConfig>, Error> {
        let provider = Arc::new(crypto_provider());
        let certs: Vec<CertificateDer<'static>> = self
            .cert_chain_der
            .iter()
            .cloned()
            .map(CertificateDer::from)
            .collect();
        let key = PrivateKeyDer::try_from(self.private_key_der.clone())
            .map_err(|e| Error::tls(format!("invalid private key: {e}")))?;
        let mut cfg = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| Error::tls(e.to_string()))?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| Error::tls(e.to_string()))?;
        cfg.alpn_protocols = alpn;
        Ok(Arc::new(cfg))
    }
}

/// TLS client trust store configuration.
#[derive(Debug, Clone, Default)]
pub struct TlsClientConfig {
    pub root_certs_der: Vec<Vec<u8>>,
    /// Disables server certificate verification. Use only for local testing.
    pub danger_skip_verify: bool,
}

impl TlsClientConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_root_cert_der(mut self, der: Vec<u8>) -> Self {
        self.root_certs_der.push(der);
        self
    }

    pub fn with_root_cert_pem(mut self, pem: &str) -> Result<Self, Error> {
        let certs = parse_pem_blocks(pem, "CERTIFICATE")?;
        if certs.is_empty() {
            return Err(Error::tls("no CERTIFICATE block found in PEM"));
        }
        self.root_certs_der.extend(certs);
        Ok(self)
    }

    pub(crate) fn build_rustls(&self, alpn: Vec<Vec<u8>>) -> Result<Arc<ClientConfig>, Error> {
        let provider = Arc::new(crypto_provider());
        let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| Error::tls(e.to_string()))?;
        let mut cfg = if self.danger_skip_verify {
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(NoVerify(provider)))
                .with_no_client_auth()
        } else {
            let mut roots = RootCertStore::empty();
            for der in &self.root_certs_der {
                roots
                    .add(CertificateDer::from(der.clone()))
                    .map_err(|e| Error::tls(format!("invalid root certificate: {e}")))?;
            }
            builder.with_root_certificates(roots).with_no_client_auth()
        };
        cfg.alpn_protocols = alpn;
        Ok(Arc::new(cfg))
    }
}

pub(crate) fn crypto_provider() -> CryptoProvider {
    rustls_graviola_quic::default_provider()
}

pub(crate) fn initial_suite() -> Result<rustls::quic::Suite, Error> {
    let provider = crypto_provider();
    for suite in provider.cipher_suites {
        if let rustls::SupportedCipherSuite::Tls13(tls13) = suite
            && tls13.common.suite == rustls::CipherSuite::TLS13_AES_128_GCM_SHA256
            && let Some(quic) = tls13.quic
        {
            return Ok(rustls::quic::Suite { suite: tls13, quic });
        }
    }
    Err(Error::tls(
        "TLS13_AES_128_GCM_SHA256 QUIC suite unavailable",
    ))
}

#[derive(Debug)]
struct NoVerify(Arc<CryptoProvider>);

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn parse_pem_blocks(pem: &str, label: &str) -> Result<Vec<Vec<u8>>, Error> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut blocks = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(&begin) {
        let after = &rest[start + begin.len()..];
        let Some(stop) = after.find(&end) else {
            return Err(Error::tls(format!("unclosed PEM block `{label}`")));
        };
        let b64: String = after[..stop]
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        blocks.push(base64_decode(&b64)?);
        rest = &after[stop + end.len()..];
    }
    Ok(blocks)
}

fn base64_decode(input: &str) -> Result<Vec<u8>, Error> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err(Error::tls("invalid base64 length in PEM"));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.as_chunks::<4>().0 {
        let v0 = b64_val(chunk[0])?;
        let v1 = b64_val(chunk[1])?;
        let v2 = if chunk[2] == b'=' {
            0
        } else {
            b64_val(chunk[2])?
        };
        let v3 = if chunk[3] == b'=' {
            0
        } else {
            b64_val(chunk[3])?
        };
        let triple = ((v0 as u32) << 18) | ((v1 as u32) << 12) | ((v2 as u32) << 6) | (v3 as u32);
        out.push(((triple >> 16) & 0xff) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xff) as u8);
        }
    }
    Ok(out)
}

fn b64_val(b: u8) -> Result<u8, Error> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(Error::tls("invalid base64 character in PEM")),
    }
}
