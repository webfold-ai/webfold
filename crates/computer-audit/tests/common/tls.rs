#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A throwaway PKI (rcgen) and a local HTTPS server (rustls) for the TLS tests.

use super::server::{Req, Resp};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub struct Ca {
    pub pem: String,
    pub der: Vec<u8>,
    issuer: Issuer<'static, KeyPair>,
}

pub struct Leaf {
    pub chain: Vec<CertificateDer<'static>>,
    pub key: PrivateKeyDer<'static>,
    pub cert_der: Vec<u8>,
    pub cert_pem: String,
    pub key_pem: String,
}

pub fn ca(name: &str) -> Ca {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, name);
    params.distinguished_name = dn;
    let cert = params.self_signed(&key).unwrap();
    Ca {
        pem: cert.pem(),
        der: cert.der().to_vec(),
        issuer: Issuer::new(params, key),
    }
}

/// A leaf for `names` (DNS names or IP literals) signed by `ca`, valid for `days_from_now` days
/// around the present (negative `end_days`: already expired).
pub fn leaf(ca: &Ca, names: &[&str], start_days: i64, end_days: i64) -> Leaf {
    let key = KeyPair::generate().unwrap();
    let mut params =
        CertificateParams::new(names.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()).unwrap();
    let now = time_now();
    params.not_before = now + time::Duration::days(start_days);
    params.not_after = now + time::Duration::days(end_days);
    let cert = params.signed_by(&key, &ca.issuer).unwrap();
    Leaf {
        cert_der: cert.der().to_vec(),
        chain: vec![cert.der().clone()],
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
    }
}

fn time_now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

/// A self-signed leaf (its own trust anchor).
pub fn self_signed(names: &[&str]) -> (Leaf, String) {
    let key = KeyPair::generate().unwrap();
    let params =
        CertificateParams::new(names.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()).unwrap();
    let cert = params.self_signed(&key).unwrap();
    (
        Leaf {
            cert_der: cert.der().to_vec(),
            chain: vec![cert.der().clone()],
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        },
        cert.pem(),
    )
}

pub fn write_pem(dir: &Path, name: &str, pem: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, pem).unwrap();
    p
}

pub struct TlsServer {
    pub addr: SocketAddr,
    pub requests: Arc<Mutex<Vec<Req>>>,
    /// TLS handshakes that failed on the server side (a client that refused the certificate shows
    /// up here, with no request ever read).
    pub failed_handshakes: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

fn read_req<S: Read>(s: &mut S) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some(Req {
        method,
        path,
        headers,
        body,
    })
}

impl TlsServer {
    pub fn start(leaf: &Leaf, handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> TlsServer {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = Arc::new(
            ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(leaf.chain.clone(), leaf.key.clone_key())
                .unwrap(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let failed = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (rq, sp, fh) = (requests.clone(), stop.clone(), failed.clone());
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((tcp, _)) => {
                        tcp.set_nonblocking(false).unwrap();
                        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        let conn = ServerConnection::new(config.clone()).unwrap();
                        let mut s = StreamOwned::new(conn, tcp);
                        // Handshake first, so a client that refuses us is counted, not read.
                        while s.conn.is_handshaking() {
                            if s.conn.complete_io(&mut s.sock).is_err() {
                                fh.fetch_add(1, Ordering::SeqCst);
                                break;
                            }
                        }
                        if s.conn.is_handshaking() {
                            continue;
                        }
                        let Some(req) = read_req(&mut s) else {
                            continue;
                        };
                        rq.lock().unwrap().push(req.clone());
                        match handler(&req) {
                            Resp::Status(code, body) => {
                                let head = format!(
                                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len()
                                );
                                let _ = s.write_all(head.as_bytes());
                                let _ = s.write_all(&body);
                            }
                            Resp::Raw(bytes) => {
                                let _ = s.write_all(&bytes);
                            }
                            Resp::Hang => std::thread::sleep(Duration::from_millis(200)),
                        }
                        s.conn.send_close_notify();
                        let _ = s.conn.complete_io(&mut s.sock);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        TlsServer {
            addr,
            requests,
            failed_handshakes: failed,
            stop,
            handle: Some(handle),
        }
    }

    pub fn url(&self, host: &str, path: &str) -> String {
        format!("https://{host}:{}{path}", self.addr.port())
    }

    pub fn seen(&self) -> Vec<Req> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// A plain-HTTP server listening where a client expects TLS.
pub fn plain_on_tls_port() -> super::server::Server {
    super::server::Server::start(|_| Resp::Status(200, b"plain".to_vec()))
}
