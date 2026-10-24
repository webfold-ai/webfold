//! A minimal HTTP/1.1 client for the VMMs' unix-socket APIs.
//!
//! Firecracker and cloud-hypervisor both serve a small JSON API on a unix socket. This client sends
//! one request per connection with `Connection: close`, bounds the size of everything it reads, and
//! applies a deadline to the whole exchange. It speaks to a *trusted* local process but still
//! refuses chunked or oversized replies rather than guess.

use super::error::MicroVmError;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Largest response head we accept.
const MAX_HEAD: usize = 8 * 1024;
/// Largest response body we accept.
const MAX_BODY: usize = 1 << 20;

/// A VMM API endpoint.
#[derive(Clone, Debug)]
pub struct ApiClient {
    sock: PathBuf,
    timeout: Duration,
}

/// One response.
#[derive(Clone, Debug)]
pub struct ApiResponse {
    /// HTTP status.
    pub status: u16,
    /// Body bytes.
    pub body: Vec<u8>,
    /// The request this answers, for error messages (`PUT /boot-source`).
    pub request: String,
}

impl ApiResponse {
    /// The VMM's error text: Firecracker's `fault_message`, cloud-hypervisor's plain body.
    pub fn fault(&self) -> String {
        let text = serde_json::from_slice::<Value>(&self.body)
            .ok()
            .and_then(|v| {
                v.get("fault_message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| String::from_utf8_lossy(&self.body).into_owned());
        text.chars().take(300).collect()
    }

    /// Fails unless the status is 2xx.
    pub fn ok(self) -> Result<ApiResponse, MicroVmError> {
        if (200..300).contains(&self.status) {
            Ok(self)
        } else {
            Err(MicroVmError::Api {
                status: self.status,
                fault: format!("{}: {}", self.request, self.fault()),
            })
        }
    }

    /// The body as JSON.
    pub fn json(&self) -> Result<Value, MicroVmError> {
        serde_json::from_slice(&self.body)
            .map_err(|e| MicroVmError::ApiTransport(format!("reply is not JSON: {e}")))
    }
}

impl ApiClient {
    /// An endpoint at `sock` with a per-request deadline.
    pub fn new(sock: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            sock: sock.into(),
            timeout,
        }
    }

    /// The socket path.
    pub fn path(&self) -> &Path {
        &self.sock
    }

    /// Sends one request.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<ApiResponse, MicroVmError> {
        let payload = match body {
            Some(v) => serde_json::to_vec(v)
                .map_err(|e| MicroVmError::ApiTransport(format!("cannot encode body: {e}")))?,
            None => Vec::new(),
        };
        let deadline = Instant::now() + self.timeout;
        let mut s = UnixStream::connect(&self.sock).map_err(|e| {
            MicroVmError::ApiTransport(format!("connect {}: {e}", self.sock.display()))
        })?;
        let io = |e: std::io::Error| {
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) {
                MicroVmError::Timeout("VMM API request")
            } else {
                MicroVmError::ApiTransport(e.to_string())
            }
        };
        s.set_write_timeout(Some(self.timeout)).map_err(io)?;
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n"
        );
        if body.is_some() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                payload.len()
            ));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).map_err(io)?;
        s.write_all(&payload).map_err(io)?;

        let mut buf = Vec::with_capacity(512);
        let mut tmp = [0u8; 4096];
        let head_end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i;
            }
            if buf.len() > MAX_HEAD {
                return Err(MicroVmError::ApiTransport("response head too large".into()));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(MicroVmError::Timeout("VMM API response"));
            }
            s.set_read_timeout(Some(left)).map_err(io)?;
            match s.read(&mut tmp).map_err(io)? {
                0 => {
                    return Err(MicroVmError::ApiTransport(
                        "connection closed before the response head".into(),
                    ))
                }
                n => buf.extend_from_slice(&tmp[..n]),
            }
        };
        let head = std::str::from_utf8(&buf[..head_end])
            .map_err(|_| MicroVmError::ApiTransport("response head is not UTF-8".into()))?
            .to_owned();
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let status = status_line
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|_| status_line.starts_with("HTTP/1."))
            .ok_or_else(|| MicroVmError::ApiTransport("bad status line".into()))?;
        let mut content_length = None;
        for l in lines {
            let Some((k, v)) = l.split_once(':') else {
                return Err(MicroVmError::ApiTransport("bad header line".into()));
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if k == "transfer-encoding" {
                return Err(MicroVmError::ApiTransport(
                    "chunked responses are not supported".into(),
                ));
            }
            if k == "content-length" {
                let n: usize = v
                    .parse()
                    .map_err(|_| MicroVmError::ApiTransport("bad Content-Length".into()))?;
                if n > MAX_BODY {
                    return Err(MicroVmError::ApiTransport("response body too large".into()));
                }
                content_length = Some(n);
            }
        }
        let mut body_bytes = buf[head_end + 4..].to_vec();
        let want = content_length.unwrap_or(0);
        while body_bytes.len() < want {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(MicroVmError::Timeout("VMM API response body"));
            }
            s.set_read_timeout(Some(left)).map_err(io)?;
            match s.read(&mut tmp).map_err(io)? {
                0 => {
                    return Err(MicroVmError::ApiTransport(
                        "connection closed inside the body".into(),
                    ))
                }
                n => body_bytes.extend_from_slice(&tmp[..n]),
            }
        }
        body_bytes.truncate(want);
        Ok(ApiResponse {
            status,
            body: body_bytes,
            request: format!("{method} {path}"),
        })
    }

    /// `PUT path` with a JSON body, failing on a non-2xx answer.
    pub fn put(&self, path: &str, body: &Value) -> Result<ApiResponse, MicroVmError> {
        self.call("PUT", path, Some(body))?.ok()
    }

    /// `PUT path` with no body (cloud-hypervisor's action endpoints).
    pub fn put_empty(&self, path: &str) -> Result<ApiResponse, MicroVmError> {
        self.call("PUT", path, None)?.ok()
    }

    /// `GET path`, failing on a non-2xx answer.
    pub fn get(&self, path: &str) -> Result<ApiResponse, MicroVmError> {
        self.call("GET", path, None)?.ok()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn serve_once(
        reply: &'static [u8],
    ) -> (tempfile::TempDir, PathBuf, std::thread::JoinHandle<Vec<u8>>) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s");
        let l = UnixListener::bind(&p).unwrap();
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut tmp = [0u8; 1024];
            c.set_read_timeout(Some(Duration::from_millis(300)))
                .unwrap();
            while let Ok(n) = c.read(&mut tmp) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&tmp[..n]);
                if find(&got, b"\r\n\r\n").is_some() && got.ends_with(b"}") {
                    break;
                }
            }
            c.write_all(reply).unwrap();
            got
        });
        (dir, p, h)
    }

    #[test]
    fn a_json_put_and_a_204() {
        let (_d, p, h) = serve_once(b"HTTP/1.1 204 No Content\r\nServer: x\r\n\r\n");
        let c = ApiClient::new(&p, Duration::from_secs(2));
        let r = c.put("/boot-source", &serde_json::json!({"a": 1})).unwrap();
        assert_eq!(r.status, 204);
        let sent = String::from_utf8(h.join().unwrap()).unwrap();
        assert!(sent.starts_with("PUT /boot-source HTTP/1.1\r\n"));
        assert!(sent.contains("Content-Length: 7\r\n"));
        assert!(sent.contains("Connection: close\r\n"));
        assert!(sent.ends_with("{\"a\":1}"));
    }

    #[test]
    fn a_400_carries_the_fault_message() {
        let body = br#"{"fault_message":"nope"}"#;
        let reply: &'static [u8] = Box::leak(
            [
                format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
                &body[..],
            ]
            .concat()
            .into_boxed_slice(),
        );
        let (_d, p, _h) = serve_once(reply);
        let c = ApiClient::new(&p, Duration::from_secs(2));
        match c.put("/x", &serde_json::json!({})) {
            Err(MicroVmError::Api { status: 400, fault }) => assert_eq!(fault, "PUT /x: nope"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hostile_responses_are_refused() {
        for reply in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"[..],
            &b"garbage\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nbadheader\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort"[..],
        ] {
            let r: &'static [u8] = Box::leak(reply.to_vec().into_boxed_slice());
            let (_d, p, _h) = serve_once(r);
            let c = ApiClient::new(&p, Duration::from_millis(800));
            assert!(c.get("/x").is_err(), "{:?}", String::from_utf8_lossy(reply));
        }
    }

    #[test]
    fn a_silent_server_times_out() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s");
        let l = UnixListener::bind(&p).unwrap();
        let _h = std::thread::spawn(move || {
            let c = l.accept();
            std::thread::sleep(Duration::from_secs(2));
            drop(c);
        });
        let c = ApiClient::new(&p, Duration::from_millis(200));
        let t = Instant::now();
        let r = c.get("/x");
        assert!(matches!(r, Err(MicroVmError::Timeout(_))), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_missing_socket_is_a_transport_error() {
        let c = ApiClient::new("/nonexistent/sock", Duration::from_millis(100));
        assert!(matches!(c.get("/x"), Err(MicroVmError::ApiTransport(_))));
    }
}
