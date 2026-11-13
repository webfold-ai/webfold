//! SMTP STARTTLS probe for an MX host: is STARTTLS offered, and does the server certificate
//! verify for the MX name? The probe speaks just enough ESMTP (banner, EHLO, STARTTLS) and then
//! hands the socket to rustls, which makes the trust decision.
//!
//! Probes use TCP port 25. Many networks block outbound port 25, and then the outcome is
//! [`SmtpOutcome::Unreachable`]. That is a fact about the probe's network, not about the domain.

#[cfg(feature = "native")]
use std::sync::Arc;
#[cfg(feature = "native")]
use std::time::Duration;

#[cfg(feature = "native")]
use rustls::ClientConfig;
#[cfg(feature = "native")]
use rustls_pki_types::ServerName;
#[cfg(feature = "native")]
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(feature = "native")]
use tokio::net::TcpStream;

#[cfg(feature = "native")]
use super::tls::verified_config;

#[cfg(feature = "native")]
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// Identifies the probe to the server. It names no person and no client.
#[cfg(feature = "native")]
const EHLO_NAME: &str = "webfold-dns-audit";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmtpOutcome {
    /// STARTTLS was offered, and the TLS handshake verified the certificate for the MX name.
    Verified,
    /// STARTTLS was offered, but the handshake or certificate verification failed. The reason is
    /// rustls's own error text.
    TlsFailed(String),
    /// The server answered EHLO without advertising STARTTLS.
    NoStarttls,
    /// The TCP connection to port 25 failed or timed out.
    Unreachable(String),
    /// The server spoke SMTP, but not in the expected sequence.
    Protocol(String),
}

impl SmtpOutcome {
    /// Short label for CSV and summaries.
    pub fn label(&self) -> &'static str {
        match self {
            SmtpOutcome::Verified => "verified",
            SmtpOutcome::TlsFailed(_) => "tls_failed",
            SmtpOutcome::NoStarttls => "no_starttls",
            SmtpOutcome::Unreachable(_) => "unreachable",
            SmtpOutcome::Protocol(_) => "protocol_error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpProbe {
    pub host: String,
    pub preference: u16,
    pub outcome: SmtpOutcome,
}

/// One SMTP reply: its code, and each line's text with the code and separator removed.
#[cfg(feature = "native")]
#[derive(Debug)]
struct Reply {
    code: u16,
    lines: Vec<String>,
}

#[cfg(feature = "native")]
async fn read_reply<S: AsyncBufRead + Unpin>(io: &mut S) -> Result<Reply, String> {
    let mut lines = Vec::new();
    let mut code = None;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(IO_TIMEOUT, io.read_line(&mut line))
            .await
            .map_err(|_| "timed out waiting for an SMTP reply".to_string())?
            .map_err(|e| format!("reading SMTP reply failed: {e}"))?;
        if n == 0 {
            return Err("server closed the connection".to_string());
        }
        let text = line.trim_end();
        if text.len() < 3 || !text.as_bytes()[..3].iter().all(u8::is_ascii_digit) {
            return Err(format!("malformed SMTP reply line {text:?}"));
        }
        let this_code: u16 = text[..3].parse().unwrap_or(0);
        code.get_or_insert(this_code);
        lines.push(text.get(4..).unwrap_or("").to_string());
        // "250-" continues the reply, "250 " ends it (RFC 5321 §4.2.1).
        if text.as_bytes().get(3) != Some(&b'-') {
            break;
        }
    }
    Ok(Reply {
        code: code.unwrap_or(0),
        lines,
    })
}

#[cfg(feature = "native")]
async fn send<S: AsyncWrite + Unpin>(io: &mut S, command: &str) -> Result<(), String> {
    tokio::time::timeout(IO_TIMEOUT, io.write_all(command.as_bytes()))
        .await
        .map_err(|_| format!("timed out sending {command:?}"))?
        .map_err(|e| format!("sending {command:?} failed: {e}"))
}

/// Runs the probe over an already-open stream. `config` decides certificate trust, and `host`
/// is the name the certificate must match. Generic over the stream so tests can drive it with
/// an in-memory pipe.
///
/// The stream is unwrapped after the 220 reply to STARTTLS. A compliant server sends nothing
/// more until the TLS ClientHello, so no bytes are lost in the BufReader.
#[cfg(feature = "native")]
pub async fn probe_stream<S>(stream: S, host: &str, config: Arc<ClientConfig>) -> SmtpOutcome
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut io = BufReader::new(stream);

    let banner = match read_reply(&mut io).await {
        Ok(reply) => reply,
        Err(e) => return SmtpOutcome::Protocol(e),
    };
    if banner.code != 220 {
        return SmtpOutcome::Protocol(format!("banner was {}", banner.code));
    }

    if let Err(e) = send(&mut io, &format!("EHLO {EHLO_NAME}\r\n")).await {
        return SmtpOutcome::Protocol(e);
    }
    let ehlo = match read_reply(&mut io).await {
        Ok(reply) => reply,
        Err(e) => return SmtpOutcome::Protocol(e),
    };
    if ehlo.code != 250 {
        return SmtpOutcome::Protocol(format!("EHLO was answered with {}", ehlo.code));
    }
    if !ehlo
        .lines
        .iter()
        .any(|line| line.trim().eq_ignore_ascii_case("STARTTLS"))
    {
        return SmtpOutcome::NoStarttls;
    }

    if let Err(e) = send(&mut io, "STARTTLS\r\n").await {
        return SmtpOutcome::Protocol(e);
    }
    let starttls = match read_reply(&mut io).await {
        Ok(reply) => reply,
        Err(e) => return SmtpOutcome::Protocol(e),
    };
    if starttls.code != 220 {
        return SmtpOutcome::Protocol(format!("STARTTLS was answered with {}", starttls.code));
    }

    let name = match ServerName::try_from(host.to_string()) {
        Ok(name) => name,
        Err(e) => return SmtpOutcome::TlsFailed(format!("invalid MX name {host:?}: {e}")),
    };
    let connector = tokio_rustls::TlsConnector::from(config);
    let stream = io.into_inner();
    match tokio::time::timeout(IO_TIMEOUT, connector.connect(name, stream)).await {
        Ok(Ok(_)) => SmtpOutcome::Verified,
        Ok(Err(e)) => SmtpOutcome::TlsFailed(e.to_string()),
        Err(_) => SmtpOutcome::TlsFailed("TLS handshake timed out".to_string()),
    }
}

/// Connects to `host:25` and runs the probe.
#[cfg(feature = "native")]
pub async fn probe_mx(host: &str, preference: u16) -> SmtpProbe {
    let outcome = match verified_config() {
        Err(reason) => SmtpOutcome::Unreachable(reason),
        Ok(config) => {
            match tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((host, 25))).await {
                Err(_) => SmtpOutcome::Unreachable("connect to port 25 timed out".to_string()),
                Ok(Err(e)) => SmtpOutcome::Unreachable(format!("connect to port 25 failed: {e}")),
                Ok(Ok(tcp)) => probe_stream(tcp, host, config).await,
            }
        }
    };
    SmtpProbe {
        host: host.to_string(),
        preference,
        outcome,
    }
}

/// The `max` lowest-preference MX hosts, in preference order. A domain that publishes several
/// MX hosts is probed only at its primary and first backup.
pub fn primary_hosts(mx: &[(u16, String)], max: usize) -> Vec<(u16, String)> {
    let mut sorted = mx.to_vec();
    sorted.sort_by_key(|(preference, _)| *preference);
    sorted.truncate(max);
    sorted
}

/// Probes the [`primary_hosts`] of `mx`, in preference order.
#[cfg(feature = "native")]
pub async fn probe_mx_hosts(mx: &[(u16, String)], max: usize) -> Vec<SmtpProbe> {
    let mut out = Vec::new();
    for (preference, host) in primary_hosts(mx, max) {
        out.push(probe_mx(&host, preference).await);
    }
    out
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use tokio::io::duplex;

    /// Config for the protocol tests. Only the handshake step reads it, and the scripted servers
    /// never send a real ServerHello, so verification never completes.
    fn config() -> Arc<ClientConfig> {
        verified_config().expect("system roots are needed to build the probe configuration")
    }

    /// Plays a scripted SMTP server over an in-memory pipe. Each element is written after the
    /// client's next line. The first element is the banner.
    async fn scripted(replies: Vec<&'static str>) -> tokio::io::DuplexStream {
        let (client, server) = duplex(4096);
        tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server);
            let mut lines = BufReader::new(read_half).lines();
            let mut replies = replies.into_iter();
            if let Some(banner) = replies.next() {
                let _ = write_half.write_all(banner.as_bytes()).await;
            }
            while let Ok(Some(_)) = lines.next_line().await {
                match replies.next() {
                    Some(reply) => {
                        let _ = write_half.write_all(reply.as_bytes()).await;
                    }
                    None => break,
                }
            }
        });
        client
    }

    #[tokio::test]
    async fn no_starttls_when_ehlo_does_not_advertise_it() {
        let stream = scripted(vec![
            "220 mx.example.test ESMTP\r\n",
            "250-mx.example.test\r\n250-PIPELINING\r\n250 SIZE 10240000\r\n",
        ])
        .await;
        assert_eq!(
            probe_stream(stream, "mx.example.test", config()).await,
            SmtpOutcome::NoStarttls
        );
    }

    #[tokio::test]
    async fn protocol_error_when_starttls_is_refused() {
        let stream = scripted(vec![
            "220 mx.example.test ESMTP\r\n",
            "250-mx.example.test\r\n250 STARTTLS\r\n",
            "454 TLS not available due to temporary reason\r\n",
        ])
        .await;
        match probe_stream(stream, "mx.example.test", config()).await {
            SmtpOutcome::Protocol(reason) => assert!(reason.contains("454"), "got: {reason}"),
            other => panic!("expected protocol error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn protocol_error_when_banner_is_not_220() {
        let stream = scripted(vec!["554 no service here\r\n"]).await;
        assert!(matches!(
            probe_stream(stream, "mx.example.test", config()).await,
            SmtpOutcome::Protocol(_)
        ));
    }

    #[tokio::test]
    async fn tls_failure_when_server_does_not_speak_tls_after_220() {
        // The server accepts STARTTLS, then sends plaintext where the TLS ServerHello belongs.
        // The handshake must fail, and the outcome must say so rather than report success.
        let (client, server) = duplex(4096);
        tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server);
            let mut lines = BufReader::new(read_half).lines();
            let _ = write_half.write_all(b"220 ready\r\n").await;
            let _ = lines.next_line().await; // EHLO
            let _ = write_half
                .write_all(b"250-mx.example.test\r\n250 STARTTLS\r\n")
                .await;
            let _ = lines.next_line().await; // STARTTLS
            let _ = write_half
                .write_all(b"220 go ahead\r\nnot a tls record\r\n")
                .await;
        });
        match probe_stream(client, "mx.example.test", config()).await {
            SmtpOutcome::TlsFailed(_) => {}
            other => panic!("expected TLS failure, got {other:?}"),
        }
    }

    #[test]
    fn primary_hosts_orders_by_preference_before_truncating() {
        let mx = vec![
            (20u16, "backup.example.test".to_string()),
            (10u16, "primary.example.test".to_string()),
            (30u16, "tertiary.example.test".to_string()),
        ];
        let first_two = primary_hosts(&mx, 2);
        assert_eq!(
            first_two,
            vec![
                (10, "primary.example.test".to_string()),
                (20, "backup.example.test".to_string()),
            ]
        );
    }

    #[test]
    fn outcome_labels_are_stable_csv_tokens() {
        assert_eq!(SmtpOutcome::Verified.label(), "verified");
        assert_eq!(SmtpOutcome::NoStarttls.label(), "no_starttls");
        assert_eq!(
            SmtpOutcome::Unreachable(String::new()).label(),
            "unreachable"
        );
    }
}
