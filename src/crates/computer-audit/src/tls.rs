//! HTTPS for the shipping sinks: [`TlsHttp`], an [`HttpTransport`] over rustls (the `ring`
//! provider; no OpenSSL, no C build beyond `ring`'s).
//!
//! # What it guarantees
//!
//! * The server certificate chain and the **name** are always verified (`WebPkiServerVerifier`);
//!   there is no option to turn that off.
//! * Trust anchors are the ones you configure: a **CA bundle** (`ca_bundle`, PEM), the host's
//!   **system roots** (`system_roots`), or both. With neither, the system roots are used. The
//!   public Mozilla list is deliberately not bundled: an audit sink should trust the platform's
//!   private CA, not every public CA.
//! * An optional **SPKI pin**: SHA-256 of the server certificate's `SubjectPublicKeyInfo`. When
//!   pins are configured the leaf must match one of them *in addition to* chain and name
//!   verification, so a certificate from a trusted CA for the right name but an unexpected key is
//!   refused (a mis-issued or substituted certificate).
//! * TLS 1.2 and 1.3 only, rustls's safe cipher suites. The request goes out only after the
//!   handshake; a plain-HTTP answer on an `https://` URL is a handshake error, never a response.
//! * No redirects are followed (the response is returned as is, and the sinks treat 3xx as
//!   refused); no credentials in the URL; no secret-looking query parameters.
//!
//! # What it does not do
//!
//! No client certificates (the receiver authenticates the gateway by bearer token and the
//! Standard Webhooks signature). No DNS pinning or private-address filtering: that is what the
//! platform's `safe-fetch` adds, and the [`HttpTransport`] seam is where an adapter for it goes
//! (see the `http` module). Over TLS the response must be framed by `Content-Length` or chunking;
//! a body that ends at connection close without a TLS `close_notify` is reported as truncated.

use crate::error::AuditError;
use crate::http::{parse_url, HttpRequest, HttpResponse, HttpTransport, PlainHttp};
use crate::util::{b64_decode, hex};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, StreamOwned};
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

fn tls_err(why: impl Into<String>) -> AuditError {
    // A certificate that does not verify is an operator problem that a retry will not fix by
    // itself, but fixing it (installing the CA, renewing the certificate) must resume shipping
    // without a restart, so the failure stays retryable and is loud in the error text.
    AuditError::Http {
        why: why.into(),
        retryable: true,
    }
}

/// Options of [`TlsHttp`].
#[derive(Clone, Debug, Default)]
pub struct TlsOptions {
    /// PEM file with the CA certificate(s) that sign the receiver's certificate (a private CA, or
    /// the receiver's own self-signed certificate).
    pub ca_bundle: Option<PathBuf>,
    /// Also trust the host's root store (`SSL_CERT_FILE`, `/etc/ssl/certs`, ...). Used alone when
    /// no `ca_bundle` is given.
    pub system_roots: bool,
    /// SHA-256 pins of the server certificate's `SubjectPublicKeyInfo`. Empty: no pinning.
    pub spki_sha256_pins: Vec<[u8; 32]>,
    /// Verify the certificate for this DNS name instead of the URL's host (when the URL names an
    /// address and the certificate a name).
    pub server_name: Option<String>,
    /// Timeouts and limits, shared with the plain client.
    pub http: PlainHttp,
}

/// Parses a pin: `sha256/<base64>` (the HPKP form), or 64 hex digits.
pub fn parse_spki_pin(text: &str) -> Result<[u8; 32], AuditError> {
    let bad = || AuditError::Key("an SPKI pin is `sha256/<base64>` or 64 hex digits".into());
    let t = text.trim();
    if let Some(b) = t.strip_prefix("sha256/") {
        return b64_decode(b)
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
            .ok_or_else(bad);
    }
    if t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = [0u8; 32];
        for (i, o) in out.iter_mut().enumerate() {
            *o = u8::from_str_radix(&t[2 * i..2 * i + 2], 16).map_err(|_| bad())?;
        }
        return Ok(out);
    }
    Err(bad())
}

// ---- DER: enough to find the SubjectPublicKeyInfo ----------------------------------------------

/// The first DER element of a buffer: its tag, the whole element, its content and what follows.
struct Der<'a> {
    tag: u8,
    whole: &'a [u8],
    content: &'a [u8],
    rest: &'a [u8],
}

fn der_element(buf: &[u8]) -> Option<Der<'_>> {
    let tag = *buf.first()?;
    if tag & 0x1f == 0x1f {
        return None; // multi-byte tags do not occur in the fields walked here
    }
    let l0 = *buf.get(1)?;
    let (len, hdr) = if l0 < 0x80 {
        (usize::from(l0), 2)
    } else {
        let n = usize::from(l0 & 0x7f);
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | usize::from(*buf.get(2 + i)?);
        }
        (len, 2 + n)
    };
    let end = hdr.checked_add(len)?;
    let whole = buf.get(..end)?;
    Some(Der {
        tag,
        whole,
        content: &whole[hdr..],
        rest: &buf[end..],
    })
}

/// SHA-256 of the `SubjectPublicKeyInfo` (DER, header included) of an X.509 certificate.
pub fn spki_sha256(cert_der: &[u8]) -> Option<[u8; 32]> {
    let cert = der_element(cert_der).filter(|e| e.tag == 0x30)?;
    let tbs = der_element(cert.content).filter(|e| e.tag == 0x30)?;
    let mut rest = tbs.content;
    // [0] EXPLICIT version is optional.
    let first = der_element(rest)?;
    if first.tag == 0xa0 {
        rest = first.rest;
    }
    // serialNumber, signature, issuer, validity, subject
    for _ in 0..5 {
        rest = der_element(rest)?.rest;
    }
    let spki = der_element(rest).filter(|e| e.tag == 0x30)?;
    Some(Sha256::digest(spki.whole).into())
}

// ---- the verifier -----------------------------------------------------------------------------

/// Standard verification, then the pin.
#[derive(Debug)]
struct PinningVerifier {
    inner: Arc<WebPkiServerVerifier>,
    pins: Vec<[u8; 32]>,
}

impl ServerCertVerifier for PinningVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let ok = self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )?;
        let pin = spki_sha256(end_entity.as_ref()).ok_or_else(|| {
            rustls::Error::General("could not read the certificate's public key".into())
        })?;
        if self.pins.contains(&pin) {
            Ok(ok)
        } else {
            Err(rustls::Error::General(format!(
                "the server's public key (sha256/{}) is not one of the pinned keys",
                hex(&pin)
            )))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// The TLS transport. See the module documentation.
pub struct TlsHttp {
    config: Arc<ClientConfig>,
    server_name: Option<String>,
    http: PlainHttp,
}

impl std::fmt::Debug for TlsHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsHttp")
            .field("server_name", &self.server_name)
            .finish_non_exhaustive()
    }
}

fn load_roots(opts: &TlsOptions) -> Result<RootCertStore, AuditError> {
    let mut roots = RootCertStore::empty();
    if let Some(path) = &opts.ca_bundle {
        let certs = CertificateDer::pem_file_iter(path)
            .map_err(|e| AuditError::Key(format!("{}: {e}", path.display())))?;
        let mut n = 0;
        for c in certs {
            let c = c.map_err(|e| AuditError::Key(format!("{}: {e}", path.display())))?;
            roots
                .add(c)
                .map_err(|e| AuditError::Key(format!("{}: {e}", path.display())))?;
            n += 1;
        }
        if n == 0 {
            return Err(AuditError::Key(format!(
                "{}: no certificates found",
                path.display()
            )));
        }
    }
    if opts.system_roots || opts.ca_bundle.is_none() {
        let loaded = rustls_native_certs::load_native_certs();
        for c in loaded.certs {
            // A system store may hold a few certificates rustls cannot use; skip those.
            let _ = roots.add(c);
        }
    }
    if roots.is_empty() {
        return Err(AuditError::Key(
            "no trust anchors: configure ca_bundle, or install the system CA certificates".into(),
        ));
    }
    Ok(roots)
}

impl TlsHttp {
    /// Builds the transport, reading the CA bundle and the system roots now.
    pub fn new(opts: TlsOptions) -> Result<Self, AuditError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = Arc::new(load_roots(&opts)?);
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| AuditError::Key(format!("TLS: {e}")))?;
        let config = if opts.spki_sha256_pins.is_empty() {
            builder.with_root_certificates(roots).with_no_client_auth()
        } else {
            let inner = WebPkiServerVerifier::builder_with_provider(roots, provider)
                .build()
                .map_err(|e| AuditError::Key(format!("TLS verifier: {e}")))?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(PinningVerifier {
                    inner,
                    pins: opts.spki_sha256_pins.clone(),
                }))
                .with_no_client_auth()
        };
        Ok(Self {
            config: Arc::new(config),
            server_name: opts.server_name,
            http: opts.http,
        })
    }

    /// The CA bundle path, for messages.
    pub fn describe(path: &Path) -> String {
        path.display().to_string()
    }
}

impl HttpTransport for TlsHttp {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        if !matches!(req.method, "GET" | "POST") {
            return Err(AuditError::Http {
                why: "unsupported method".into(),
                retryable: false,
            });
        }
        let u = parse_url(req.url)?;
        if !u.https {
            return Err(AuditError::Http {
                why: "TlsHttp serves https:// URLs only".into(),
                retryable: false,
            });
        }
        let deadline = Instant::now() + self.http.total_timeout;
        let name = self.server_name.as_deref().unwrap_or(&u.host);
        let name = ServerName::try_from(name.to_string())
            .map_err(|_| tls_err("the host is not a valid TLS server name"))?;
        let tcp = self.http.connect(&u.host, u.port)?;
        let conn = ClientConnection::new(self.config.clone(), name)
            .map_err(|e| tls_err(format!("TLS: {e}")))?;
        let mut s = StreamOwned::new(conn, tcp);
        // Drive the handshake to completion before sending anything, so a certificate failure
        // is reported as one (and no request bytes leave on a connection that failed to verify).
        while s.conn.is_handshaking() {
            if Instant::now() > deadline {
                return Err(tls_err("TLS handshake timed out"));
            }
            s.conn.complete_io(&mut s.sock).map_err(|e| {
                tls_err(format!("TLS handshake with {}: {}", u.host, tls_reason(&e)))
            })?;
        }
        self.http
            .exchange(&mut s, &u.host, u.port, &u.path, req, deadline)
    }
}

/// A rustls error nested in an `io::Error`, as text.
fn tls_reason(e: &std::io::Error) -> String {
    match e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()) {
        Some(r) => r.to_string(),
        None => e.to_string(),
    }
}

/// Dispatches by URL scheme: `http://` to [`PlainHttp`], `https://` to [`TlsHttp`] (when one is
/// configured; otherwise `https://` is refused, never downgraded).
pub struct AutoHttp {
    plain: PlainHttp,
    tls: Option<TlsHttp>,
}

impl AutoHttp {
    /// A dispatcher.
    pub fn new(plain: PlainHttp, tls: Option<TlsHttp>) -> Self {
        Self { plain, tls }
    }
}

impl HttpTransport for AutoHttp {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        if req.url.starts_with("https://") {
            match &self.tls {
                Some(t) => t.send(req),
                None => Err(AuditError::Http {
                    why: "https:// URL but no TLS options are configured".into(),
                    retryable: false,
                }),
            }
        } else {
            self.plain.send(req)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn pins_parse_in_both_forms() {
        let want = [7u8; 32];
        let b64 = crate::util::b64_encode(&want);
        assert_eq!(parse_spki_pin(&format!("sha256/{b64}")).unwrap(), want);
        assert_eq!(parse_spki_pin(&hex(&want)).unwrap(), want);
        for bad in ["", "sha256/", "sha256/AAAA", "zz", &hex(&[1u8; 31])] {
            assert!(parse_spki_pin(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn der_lengths_and_truncation_are_handled() {
        assert!(spki_sha256(&[]).is_none());
        assert!(spki_sha256(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]).is_none());
        assert!(spki_sha256(&[0x30, 0x03, 0x30, 0x01]).is_none());
        assert!(
            der_element(&[0x30, 0x80]).is_none(),
            "indefinite length is not DER"
        );
    }
}
