#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! HTTPS shipping against a local TLS server with a throwaway PKI: what is accepted, and the
//! list of ways a connection is refused.

mod common;

use common::server::Resp;
use common::tls::*;
use computer_audit::{
    spki_sha256, AuditError, AuditSink, AutoHttp, HttpAuditSink, HttpRequest, HttpSinkConfig,
    HttpTransport, PlainHttp, TlsHttp, TlsOptions,
};
use sha2::{Digest, Sha256};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

fn get(t: &dyn HttpTransport, url: &str) -> Result<u16, AuditError> {
    t.send(&HttpRequest {
        method: "GET",
        url,
        headers: &[],
        body: b"",
    })
    .map(|r| r.status)
}

fn client(ca_pem_path: &std::path::Path) -> TlsHttp {
    TlsHttp::new(TlsOptions {
        ca_bundle: Some(ca_pem_path.to_path_buf()),
        ..TlsOptions::default()
    })
    .unwrap()
}

fn ok_server(l: &Leaf) -> TlsServer {
    TlsServer::start(l, |_| Resp::Status(200, b"hello".to_vec()))
}

fn refused_with(e: AuditError, needle: &str) {
    match e {
        AuditError::Http { why, .. } => {
            assert!(
                why.to_lowercase().contains(needle),
                "{why:?} lacks {needle:?}"
            )
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_certificate_from_the_configured_ca_for_the_right_name_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["localhost", "127.0.0.1"], -1, 30);
    let srv = ok_server(&l);
    let c = client(&bundle);
    assert_eq!(get(&c, &srv.url("localhost", "/x")).unwrap(), 200);
    // By IP address, against the IP subject alternative name.
    assert_eq!(get(&c, &srv.url("127.0.0.1", "/y")).unwrap(), 200);
    let seen = srv.seen();
    assert_eq!(
        seen.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        ["/x", "/y"]
    );
}

#[test]
fn the_audit_sink_ships_over_https_end_to_end() {
    use computer_takeover::{Config, Principal, Takeover};
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["localhost"], -1, 30);
    let srv = TlsServer::start(&l, |_| Resp::Status(200, Vec::new()));
    let mut sink = HttpAuditSink::new(
        "c-tls",
        HttpSinkConfig {
            url: srv.url("localhost", "/audit"),
            bearer: Some("s3cret-bearer".into()),
            secret: None,
            tenant: Some("acme".into()),
        },
        Box::new(client(&bundle)),
    )
    .unwrap();
    let mut m = Takeover::new("c-tls", Config::default(), 0).unwrap();
    m.request_takeover(1, &Principal::new("alice").unwrap(), "x")
        .unwrap();
    let batch = m.events().to_vec();
    sink.append(&batch).unwrap();
    let seen = srv.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].header("authorization"),
        Some("Bearer s3cret-bearer")
    );
    let body: serde_json::Value = serde_json::from_slice(&seen[0].body).unwrap();
    assert_eq!(body["computer"], "c-tls");
    assert_eq!(body["events"].as_array().unwrap().len(), batch.len());
}

#[test]
fn a_certificate_nobody_we_trust_signed_is_refused_and_no_request_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let (trusted, other) = (ca("trusted CA"), ca("some other CA"));
    let bundle = write_pem(dir.path(), "ca.pem", &trusted.pem);
    let l = leaf(&other, &["localhost"], -1, 30);
    let srv = ok_server(&l);
    let e = get(&client(&bundle), &srv.url("localhost", "/")).unwrap_err();
    refused_with(e, "certificate");
    assert!(
        srv.seen().is_empty(),
        "no request may be sent after a failed verification"
    );
    // The server saw the client abort the handshake.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while srv.failed_handshakes.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(srv.failed_handshakes.load(Ordering::SeqCst) >= 1);
}

#[test]
fn a_certificate_for_a_different_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["audit.elsewhere.example"], -1, 30);
    let srv = ok_server(&l);
    let e = get(&client(&bundle), &srv.url("localhost", "/")).unwrap_err();
    refused_with(e, "not valid for");
    assert!(srv.seen().is_empty());
}

#[test]
fn an_expired_certificate_is_refused_and_a_not_yet_valid_one_too() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    for (start, end, needle) in [(-60, -30, "expired"), (30, 60, "not valid yet")] {
        let l = leaf(&ca, &["localhost"], start, end);
        let srv = ok_server(&l);
        let e = get(&client(&bundle), &srv.url("localhost", "/")).unwrap_err();
        refused_with(e, needle);
        assert!(srv.seen().is_empty());
    }
}

#[test]
fn a_self_signed_certificate_is_refused_unless_it_is_the_configured_trust_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let (l, pem) = self_signed(&["localhost"]);
    let srv = ok_server(&l);
    // With an unrelated bundle: refused.
    let unrelated = write_pem(dir.path(), "other.pem", &ca("unrelated").pem);
    assert!(get(&client(&unrelated), &srv.url("localhost", "/")).is_err());
    // With only the system roots: refused (our throwaway certificate is not installed there).
    let sys = TlsHttp::new(TlsOptions {
        system_roots: true,
        ..TlsOptions::default()
    });
    if let Ok(sys) = sys {
        assert!(get(&sys, &srv.url("localhost", "/")).is_err());
    }
    // Pinning the certificate itself as the trust anchor works.
    let own = write_pem(dir.path(), "own.pem", &pem);
    assert_eq!(get(&client(&own), &srv.url("localhost", "/")).unwrap(), 200);
}

#[test]
fn an_spki_pin_is_checked_in_addition_to_the_chain_and_matches_an_independent_computation() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["localhost"], -1, 30);
    let srv = ok_server(&l);
    let pin = spki_sha256(&l.cert_der).unwrap();

    // The pin is what `openssl` computes from the same certificate.
    let cert_path = dir.path().join("leaf.der");
    std::fs::write(&cert_path, &l.cert_der).unwrap();
    let pubkey = Command::new("openssl")
        .args(["x509", "-inform", "DER", "-in"])
        .arg(&cert_path)
        .args(["-pubkey", "-noout"])
        .output()
        .unwrap();
    assert!(
        pubkey.status.success(),
        "{}",
        String::from_utf8_lossy(&pubkey.stderr)
    );
    let mut der = Command::new("openssl")
        .args(["pkey", "-pubin", "-outform", "DER"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut der.stdin.take().unwrap(), &pubkey.stdout).unwrap();
    let spki_der = der.wait_with_output().unwrap().stdout;
    let independent: [u8; 32] = Sha256::digest(&spki_der).into();
    assert_eq!(pin, independent, "the DER walker agrees with openssl");

    let with = |pins: Vec<[u8; 32]>| {
        TlsHttp::new(TlsOptions {
            ca_bundle: Some(bundle.clone()),
            spki_sha256_pins: pins,
            ..TlsOptions::default()
        })
        .unwrap()
    };
    assert_eq!(
        get(&with(vec![pin]), &srv.url("localhost", "/")).unwrap(),
        200
    );
    assert_eq!(
        get(&with(vec![[0u8; 32], pin]), &srv.url("localhost", "/")).unwrap(),
        200,
        "any of several pins (a rotation overlap)"
    );
    let e = get(&with(vec![[9u8; 32]]), &srv.url("localhost", "/")).unwrap_err();
    refused_with(e, "pinned");
    assert_eq!(
        srv.seen().len(),
        2,
        "the mismatching connection sent nothing"
    );
    // A pin never replaces the chain check: the right key from an untrusted CA is still refused.
    let other_ca = ca_other();
    let l2 = leaf(&other_ca, &["localhost"], -1, 30);
    let srv2 = ok_server(&l2);
    let p2 = spki_sha256(&l2.cert_der).unwrap();
    assert!(get(&with(vec![p2]), &srv2.url("localhost", "/")).is_err());
}

fn ca_other() -> Ca {
    ca("another CA")
}

#[test]
fn the_server_name_override_lets_an_address_url_verify_against_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["audit.internal.example"], -1, 30);
    let srv = ok_server(&l);
    assert!(get(&client(&bundle), &srv.url("127.0.0.1", "/")).is_err());
    let c = TlsHttp::new(TlsOptions {
        ca_bundle: Some(bundle),
        server_name: Some("audit.internal.example".into()),
        ..TlsOptions::default()
    })
    .unwrap();
    assert_eq!(get(&c, &srv.url("127.0.0.1", "/")).unwrap(), 200);
}

#[test]
fn plain_http_where_tls_is_expected_and_the_reverse_are_refused_not_downgraded() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let plain = plain_on_tls_port();
    let url = format!("https://127.0.0.1:{}/", plain.addr.port());
    assert!(get(&client(&bundle), &url).is_err());
    assert!(plain.seen().is_empty() || plain.seen().iter().all(|r| r.path != "/x"));
    // TlsHttp serves https only; PlainHttp serves http only; AutoHttp refuses https it cannot do.
    assert!(get(&client(&bundle), &plain.url("/")).is_err());
    let l = leaf(&ca, &["localhost"], -1, 30);
    let srv = ok_server(&l);
    assert!(get(&PlainHttp::default(), &srv.url("localhost", "/")).is_err());
    let auto_without_tls = AutoHttp::new(PlainHttp::default(), None);
    assert!(get(&auto_without_tls, &srv.url("localhost", "/")).is_err());
    assert_eq!(get(&auto_without_tls, &plain.url("/")).unwrap(), 200);
    let auto = AutoHttp::new(PlainHttp::default(), Some(client(&bundle)));
    assert_eq!(get(&auto, &srv.url("localhost", "/")).unwrap(), 200);
    assert_eq!(get(&auto, &plain.url("/")).unwrap(), 200);
}

#[test]
fn redirects_are_not_followed_and_secrets_in_the_url_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let ca = ca("test CA");
    let bundle = write_pem(dir.path(), "ca.pem", &ca.pem);
    let l = leaf(&ca, &["localhost"], -1, 30);
    let srv = TlsServer::start(&l, |_| {
        Resp::Raw(b"HTTP/1.1 301 Moved\r\nLocation: http://evil.example/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec())
    });
    let c = client(&bundle);
    assert_eq!(get(&c, &srv.url("localhost", "/")).unwrap(), 301);
    assert_eq!(
        srv.seen().len(),
        1,
        "exactly one request: the redirect was not chased"
    );
    for bad in [
        srv.url("localhost", "/?token=abc"),
        srv.url("localhost", "/?a=1&api_key=abc"),
        format!("https://user:pw@localhost:{}/", srv.addr.port()),
    ] {
        assert!(get(&c, &bad).is_err(), "{bad}");
    }
    assert_eq!(srv.seen().len(), 1);
}

#[test]
fn misconfiguration_is_reported_when_the_transport_is_built() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.pem");
    assert!(TlsHttp::new(TlsOptions {
        ca_bundle: Some(missing),
        ..TlsOptions::default()
    })
    .is_err());
    let empty = write_pem(dir.path(), "empty.pem", "not a certificate\n");
    assert!(TlsHttp::new(TlsOptions {
        ca_bundle: Some(empty),
        ..TlsOptions::default()
    })
    .is_err());
}
