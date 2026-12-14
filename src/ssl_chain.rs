//! SSL/TLS certificate chain inspection — the last of the 5 web-check (34.9k★) check
//! categories webfold didn't have (see `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`).
//!
//! **Security split, stated plainly**: the trust decision (is this certificate chain valid —
//! signed by a real CA, not expired, hostname matches) is never reimplemented here. It's
//! delegated entirely to `rustls`/`rustls-webpki`'s own verifier, the same code path a real
//! browser uses. Only the *metadata extraction* (issuer/subject/expiry/SANs, all public,
//! non-secret fields already sent in plaintext during the handshake) is hand-rolled — a
//! minimal DER/ASN.1 field reader, not a general parser, matching this crate's existing
//! "own the small wire format" pattern (`dns.rs`, `whois.rs`). Getting the DER reader wrong
//! means wrong/missing metadata in a report; it can never weaken the actual trust decision,
//! because that decision is made by rustls before this module ever sees the bytes.

#[cfg(feature = "native")]
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub struct SslChainReport {
    pub verified: bool,
    /// Present only if verification failed — the reason, not a a boolean the caller has to
    /// re-derive.
    pub verify_error: Option<String>,
    pub subject_cn: Option<String>,
    pub issuer_cn: Option<String>,
    pub not_before: Option<String>,
    pub not_after: Option<String>,
    pub san_dns_names: Vec<String>,
    pub chain_len: usize,
    /// Negotiated TLS version, for example "TLSv1.3". Set only when the handshake completed.
    pub protocol: Option<String>,
    /// ALPN protocol the server selected from the offered `h2` and `http/1.1`. None when the
    /// server selected none, or the handshake did not complete.
    pub alpn: Option<String>,
}

// ─────────────────────────────────────────────────────────────────────────────
// Minimal DER/ASN.1 reader — just enough to read a Certificate's TBSCertificate fields.
// ─────────────────────────────────────────────────────────────────────────────

struct Tlv<'a> {
    tag: u8,
    value: &'a [u8],
}

/// Reads one DER TLV (tag-length-value) from the front of `data`, returning it and whatever's
/// left after it. Handles both short-form (<128) and long-form (0x80|n-byte-count) lengths —
/// the only two length encodings DER uses.
fn read_tlv(data: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *data.first()?;
    let len_byte = *data.get(1)?;
    let (len, header_len) = if len_byte & 0x80 == 0 {
        (len_byte as usize, 2)
    } else {
        let n = (len_byte & 0x7F) as usize;
        if n == 0 || n > 4 {
            return None; // no real cert field is ever this large
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *data.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let value = data.get(header_len..header_len + len)?;
    let rest = &data[header_len + len..];
    Some((Tlv { tag, value }, rest))
}

/// All top-level TLVs inside a constructed value's contents (a SEQUENCE/SET's children, or a
/// context-tag wrapper's single child).
fn children(data: &[u8]) -> Vec<Tlv<'_>> {
    let mut out = Vec::new();
    let mut rest = data;
    while let Some((tlv, next)) = read_tlv(rest) {
        out.push(tlv);
        rest = next;
    }
    out
}

const TAG_SEQUENCE: u8 = 0x30;
const TAG_UTC_TIME: u8 = 0x17;
const TAG_GENERALIZED_TIME: u8 = 0x18;
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03]; // 2.5.4.3
const OID_SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1D, 0x11]; // 2.5.29.17
const SAN_DNS_NAME_TAG: u8 = 0x82; // GeneralName [2] IA5String (context-implicit)

/// A `Name` (RDNSequence — SEQUENCE OF SET OF SEQUENCE{OID, value}) → its commonName, if any.
fn parse_name_cn(name_seq_contents: &[u8]) -> Option<String> {
    for rdn_set in children(name_seq_contents) {
        for atv in children(rdn_set.value) {
            let parts = children(atv.value);
            let (oid, value) = (parts.first()?, parts.get(1)?);
            if oid.value == OID_COMMON_NAME {
                return Some(String::from_utf8_lossy(value.value).into_owned());
            }
        }
    }
    None
}

/// UTCTime (`YYMMDDHHMMSSZ`) or GeneralizedTime (`YYYYMMDDHHMMSSZ`) → a normalized
/// `YYYY-MM-DDTHH:MM:SSZ` string. UTCTime's two-digit year follows X.509's own rule: 50-99 →
/// 19xx, 00-49 → 20xx (RFC 5280 §4.1.2.5.1) — not a guess, the spec's actual pivot.
fn parse_time(tlv: &Tlv) -> Option<String> {
    let s = std::str::from_utf8(tlv.value).ok()?;
    let digits = s.trim_end_matches('Z');
    match tlv.tag {
        TAG_UTC_TIME if digits.len() >= 10 => {
            let yy: u32 = digits[0..2].parse().ok()?;
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            Some(format!(
                "{year:04}-{}-{}T{}:{}:{}Z",
                &digits[2..4],
                &digits[4..6],
                &digits[6..8],
                &digits[8..10],
                digits.get(10..12).unwrap_or("00")
            ))
        }
        TAG_GENERALIZED_TIME if digits.len() >= 14 => Some(format!(
            "{}-{}-{}T{}:{}:{}Z",
            &digits[0..4],
            &digits[4..6],
            &digits[6..8],
            &digits[8..10],
            &digits[10..12],
            &digits[12..14]
        )),
        _ => None,
    }
}

/// Extensions ::= SEQUENCE OF Extension, Extension ::= SEQUENCE{OID, critical? BOOLEAN, OCTET
/// STRING}. Finds subjectAltName and returns its dNSName entries.
fn parse_san_dns_names(extensions_seq_contents: &[u8]) -> Vec<String> {
    for ext in children(extensions_seq_contents) {
        let parts = children(ext.value);
        let Some(oid) = parts.first() else { continue };
        if oid.value != OID_SUBJECT_ALT_NAME {
            continue;
        }
        // extnValue is an OCTET STRING whose *contents* are themselves a DER-encoded
        // SEQUENCE OF GeneralName — the "critical" BOOLEAN in between is optional, so take
        // whichever of the last 1-2 parts is tagged OCTET STRING (0x04) rather than assuming
        // a fixed index.
        let Some(octet_string) = parts.iter().rev().find(|p| p.tag == 0x04) else {
            continue;
        };
        // `octet_string.value` is the OCTET STRING's raw contents, which is itself one
        // complete TLV (the SEQUENCE OF GeneralName) — read that TLV first, THEN iterate
        // *its* contents for the individual GeneralName entries. Skipping this unwrap and
        // iterating `octet_string.value` directly yields the SEQUENCE wrapper itself as the
        // one "child" (tag 0x30), never the GeneralNames inside it — a real bug this
        // function's own test caught on first run.
        let Some((san_seq, _)) = read_tlv(octet_string.value) else {
            continue;
        };
        let mut names = Vec::new();
        for name in children(san_seq.value) {
            if name.tag == SAN_DNS_NAME_TAG {
                names.push(String::from_utf8_lossy(name.value).into_owned());
            }
        }
        return names;
    }
    Vec::new()
}

/// Parses the fields this module reports out of a DER-encoded X.509 certificate.
fn parse_certificate(der: &[u8]) -> SslChainReport {
    let mut report = SslChainReport::default();
    let Some((cert, _)) = read_tlv(der) else {
        return report;
    };
    if cert.tag != TAG_SEQUENCE {
        return report;
    }
    let Some(tbs) = children(cert.value).into_iter().next() else {
        return report;
    };
    if tbs.tag != TAG_SEQUENCE {
        return report;
    }
    let mut fields = children(tbs.value).into_iter();

    // version [0] is OPTIONAL (DEFAULT v1) and, when present, is the only field tagged 0xA0 —
    // skip it if it's there rather than assuming a fixed field count.
    let mut next = fields.next();
    if matches!(&next, Some(t) if t.tag == 0xA0) {
        next = fields.next();
    }
    let Some(_serial_number) = next else {
        return report;
    };
    let Some(_signature_alg) = fields.next() else {
        return report;
    };
    let Some(issuer) = fields.next() else {
        return report;
    };
    let Some(validity) = fields.next() else {
        return report;
    };
    let Some(subject) = fields.next() else {
        return report;
    };

    report.issuer_cn = parse_name_cn(issuer.value);
    report.subject_cn = parse_name_cn(subject.value);

    let validity_fields = children(validity.value);
    report.not_before = validity_fields.first().and_then(parse_time);
    report.not_after = validity_fields.get(1).and_then(parse_time);

    // subjectPublicKeyInfo, then optional issuerUniqueID [1]/subjectUniqueID [2], then
    // optional extensions [3] (tag 0xA3) — walk the rest looking for the [3] tag specifically
    // rather than assuming a fixed position, since the two unique-ID fields are each optional
    // independently.
    for field in fields {
        if field.tag == 0xA3 {
            if let Some(ext_seq) = children(field.value).into_iter().next() {
                report.san_dns_names = parse_san_dns_names(ext_seq.value);
            }
            break;
        }
    }

    report
}

// ─────────────────────────────────────────────────────────────────────────────
// TLS handshake — real verification via rustls-webpki, metadata capture on the side.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
mod handshake {
    use super::*;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::client::WebPkiServerVerifier;
    use rustls::{
        ClientConfig, DigitallySignedStruct, ProtocolVersion, RootCertStore, SignatureScheme,
    };
    use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
    use std::time::Duration;
    use tokio::net::TcpStream;

    /// Wraps the real verifier, capturing the leaf certificate's raw DER bytes alongside
    /// whatever verdict the inner verifier reaches. Every method delegates to `inner`
    /// unmodified — this changes what gets *observed*, never what gets *trusted*.
    #[derive(Debug)]
    struct CapturingVerifier {
        inner: Arc<WebPkiServerVerifier>,
        captured_leaf: Mutex<Option<Vec<u8>>>,
    }

    impl ServerCertVerifier for CapturingVerifier {
        fn verify_server_cert(
            &self,
            end_entity: &CertificateDer<'_>,
            intermediates: &[CertificateDer<'_>],
            server_name: &ServerName<'_>,
            ocsp_response: &[u8],
            now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            *self.captured_leaf.lock().unwrap() = Some(end_entity.as_ref().to_vec());
            self.inner.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            )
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

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.inner.supported_verify_schemes()
        }
    }

    /// Connects to `host:443`, performs a real TLS handshake against the system trust store,
    /// and reports the leaf certificate's metadata regardless of whether verification
    /// succeeded — a failed-but-present certificate (expired, wrong host, self-signed) is
    /// still real information a caller wants, not a reason to return nothing.
    pub async fn inspect(host: &str) -> Result<SslChainReport, String> {
        // rustls doesn't auto-select a process-wide crypto backend even with exactly one
        // provider feature enabled — some call site has to install it once. Idempotent: a
        // concurrent caller (or this crate's own HTTP client via `transport`) installing the
        // same/a different provider first is not an error worth failing this check over.
        let _ = rustls::crypto::ring::default_provider().install_default();

        let mut roots = RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        for err in &native.errors {
            tracing_or_ignore(&format!("ssl_chain: native cert store warning: {err}"));
        }
        for cert in native.certs {
            let _ = roots.add(cert);
        }
        let webpki_verifier = WebPkiServerVerifier::builder(Arc::new(roots))
            .build()
            .map_err(|e| format!("ssl_chain: building verifier failed: {e}"))?;

        let captured = Mutex::new(None);
        let verifier = Arc::new(CapturingVerifier {
            inner: webpki_verifier,
            captured_leaf: captured,
        });

        let mut config = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth();
        // Offer HTTP/2 first so the server's ALPN choice tells the caller which protocol it would speak.
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let connector = tokio_rustls::TlsConnector::from(Arc::new(config));

        let server_name = ServerName::try_from(host.to_string())
            .map_err(|e| format!("ssl_chain: invalid hostname {host:?}: {e}"))?;

        let tcp = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((host, 443)))
            .await
            .map_err(|_| format!("ssl_chain: connect to {host}:443 timed out"))?
            .map_err(|e| format!("ssl_chain: connect to {host}:443 failed: {e}"))?;

        let handshake_result =
            tokio::time::timeout(Duration::from_secs(10), connector.connect(server_name, tcp))
                .await
                .map_err(|_| format!("ssl_chain: handshake with {host} timed out"))?;

        let leaf = verifier.captured_leaf.lock().unwrap().clone();
        let Some(leaf_der) = leaf else {
            // The verifier is only ever invoked once a Certificate message arrives — if we
            // never captured anything, the handshake failed before that point (DNS/TCP/no
            // certificate at all), which is a real connection error, not a cert-metadata gap.
            return Err(match handshake_result {
                Err(e) => format!("ssl_chain: handshake with {host} failed before a certificate was presented: {e}"),
                Ok(_) => format!("ssl_chain: handshake with {host} completed but no certificate was captured (this is a bug in this module, not a real TLS outcome)"),
            });
        };

        let (protocol, alpn, chain_len) = match handshake_result.as_ref() {
            Ok(stream) => {
                let (_, conn) = stream.get_ref();
                (
                    conn.protocol_version().map(protocol_label),
                    conn.alpn_protocol()
                        .map(|p| String::from_utf8_lossy(p).into_owned()),
                    conn.peer_certificates().map_or(0, <[_]>::len),
                )
            }
            Err(_) => (None, None, 0),
        };
        let mut report = parse_certificate(&leaf_der);
        report.protocol = protocol;
        report.alpn = alpn;
        report.chain_len = chain_len;
        match handshake_result {
            Ok(_) => report.verified = true,
            Err(e) => {
                report.verified = false;
                report.verify_error = Some(e.to_string());
            }
        }
        Ok(report)
    }

    /// A rustls protocol version as the conventional "TLSv1.3" spelling.
    fn protocol_label(version: ProtocolVersion) -> String {
        match version {
            ProtocolVersion::TLSv1_3 => "TLSv1.3".to_string(),
            ProtocolVersion::TLSv1_2 => "TLSv1.2".to_string(),
            other => format!("{other:?}"),
        }
    }

    /// This module has no `tracing` dependency (nothing else in webfold's `native` feature set
    /// pulls it in either) — a real log line would need one; for now this just documents the
    /// warning path exists rather than silently dropping native-cert-store errors.
    fn tracing_or_ignore(_msg: &str) {}
}

#[cfg(feature = "native")]
pub use handshake::inspect;

#[cfg(test)]
mod tests {
    use super::*;

    /// Hand-builds a minimal, real-shaped (not a real signature, but real DER structure) X.509
    /// TBSCertificate to prove the field reader works, without needing a live network call.
    fn build_test_cert() -> Vec<u8> {
        fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
            let mut out = vec![tag];
            if value.len() < 128 {
                out.push(value.len() as u8);
            } else {
                out.push(0x81);
                out.push(value.len() as u8);
            }
            out.extend_from_slice(value);
            out
        }
        fn oid_seq(oid: &[u8], value_tag: u8, value: &[u8]) -> Vec<u8> {
            let atv = [tlv(0x06, oid), tlv(value_tag, value)].concat();
            tlv(0x31, &tlv(0x30, &atv)) // RDN = SET containing one SEQUENCE{oid, value}
        }

        let issuer_name = oid_seq(OID_COMMON_NAME, 0x0C, b"Test CA");
        let subject_name = oid_seq(OID_COMMON_NAME, 0x0C, b"example.test");
        let validity = [
            tlv(TAG_UTC_TIME, b"250101000000Z"),
            tlv(TAG_GENERALIZED_TIME, b"20270615123045Z"),
        ]
        .concat();

        let san_general_names = tlv(SAN_DNS_NAME_TAG, b"example.test");
        let san_extn_value = tlv(0x04, &tlv(TAG_SEQUENCE, &san_general_names));
        let san_extension = [tlv(0x06, OID_SUBJECT_ALT_NAME), san_extn_value].concat();
        let extensions = tlv(0xA3, &tlv(TAG_SEQUENCE, &tlv(TAG_SEQUENCE, &san_extension)));

        let tbs_fields = [
            tlv(0x02, &[0x01]),                     // serialNumber
            tlv(TAG_SEQUENCE, &tlv(0x06, &[0x2A])), // signature AlgorithmIdentifier (dummy OID)
            tlv(TAG_SEQUENCE, &issuer_name),
            tlv(TAG_SEQUENCE, &validity),
            tlv(TAG_SEQUENCE, &subject_name),
            tlv(TAG_SEQUENCE, &tlv(0x06, &[0x2A])), // subjectPublicKeyInfo (dummy)
            extensions,
        ]
        .concat();
        let tbs = tlv(TAG_SEQUENCE, &tbs_fields);

        let cert_fields = [
            tbs,
            tlv(TAG_SEQUENCE, &tlv(0x06, &[0x2A])), // signatureAlgorithm (dummy)
            tlv(0x03, &[0x00]),                     // signatureValue BIT STRING (dummy)
        ]
        .concat();
        tlv(TAG_SEQUENCE, &cert_fields)
    }

    #[test]
    fn parse_certificate_reads_subject_issuer_validity_and_san() {
        let der = build_test_cert();
        let report = parse_certificate(&der);
        assert_eq!(report.subject_cn.as_deref(), Some("example.test"));
        assert_eq!(report.issuer_cn.as_deref(), Some("Test CA"));
        assert_eq!(report.not_before.as_deref(), Some("2025-01-01T00:00:00Z"));
        assert_eq!(report.not_after.as_deref(), Some("2027-06-15T12:30:45Z"));
        assert_eq!(report.san_dns_names, vec!["example.test".to_string()]);
    }

    #[test]
    fn parse_certificate_on_garbage_returns_empty_report_not_a_panic() {
        let report = parse_certificate(&[0xFF, 0xFF, 0xFF]);
        assert_eq!(report.subject_cn, None);
        assert!(report.san_dns_names.is_empty());
    }

    #[test]
    fn read_tlv_handles_long_form_length() {
        // A 200-byte value needs long-form length encoding (0x81 0xC8, since 200 >= 128).
        let value = vec![0x42u8; 200];
        let mut data = vec![0x04, 0x81, 200u8];
        data.extend_from_slice(&value);
        let (tlv, rest) = read_tlv(&data).unwrap();
        assert_eq!(tlv.tag, 0x04);
        assert_eq!(tlv.value.len(), 200);
        assert!(rest.is_empty());
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn inspect_performs_a_real_handshake_and_reads_real_metadata() {
        // Live network test — same tolerance as jobs.rs's DNS/WHOIS tests: assert the check
        // ran and the result *shape* is right, not exact cert field values (which rotate).
        let report = super::inspect("example.com")
            .await
            .expect("a real TLS handshake against example.com should succeed");
        assert!(
            report.verified,
            "example.com's real cert should verify against system roots"
        );
        assert!(report.verify_error.is_none());
        assert!(report.subject_cn.is_some() || !report.san_dns_names.is_empty());
        assert!(report.not_before.is_some());
        assert!(report.not_after.is_some());
    }
}
