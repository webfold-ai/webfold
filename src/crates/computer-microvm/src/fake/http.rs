//! A tiny HTTP/1.1 server over a unix socket, shaped like the VMMs' API servers: one request at a
//! time, a request-size limit, JSON in and out.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Firecracker's default `--http-api-max-payload-size`.
pub const MAX_PAYLOAD: usize = 51_200;

/// A parsed request.
pub struct Request {
    /// Method.
    pub method: String,
    /// Path (no query handling: the VMMs use none).
    pub path: String,
    /// Body.
    pub body: Vec<u8>,
}

/// A response.
pub struct Response {
    /// Status.
    pub status: u16,
    /// Body (empty for 204).
    pub body: String,
}

impl Response {
    /// 204.
    pub fn no_content() -> Self {
        Self {
            status: 204,
            body: String::new(),
        }
    }
    /// A JSON body with a status.
    pub fn json(status: u16, v: &serde_json::Value) -> Self {
        Self {
            status,
            body: v.to_string(),
        }
    }
    /// Firecracker's error shape.
    pub fn fault(status: u16, msg: &str) -> Self {
        Self::json(status, &serde_json::json!({ "fault_message": msg }))
    }
}

fn reason(s: u16) -> &'static str {
    match s {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        _ => "",
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

fn read_request(s: &mut UnixStream) -> Option<Result<Request, Response>> {
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 16 * 1024 {
            return Some(Err(Response::fault(400, "header too large")));
        }
        match s.read(&mut tmp) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let mut len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().ok()?;
            }
        }
    }
    if len > MAX_PAYLOAD {
        return Some(Err(Response {
            status: 400,
            body: format!(
                "{{ \"error\": \"Request payload with size {len} is larger than the limit of {MAX_PAYLOAD} allowed by server.\nAll previous unanswered requests will be dropped.\" }}"
            ),
        }));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        match s.read(&mut tmp) {
            Ok(0) | Err(_) => return None,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
        }
    }
    body.truncate(len);
    Some(Ok(Request { method, path, body }))
}

/// Serves until `stop` is set. The listener must be non-blocking.
pub fn serve(listener: &UnixListener, stop: &AtomicBool, handler: &dyn Fn(Request) -> Response) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                // Keep-alive: serve requests on the connection until the peer closes.
                while let Some(req) = read_request(&mut s) {
                    let resp = match req {
                        Ok(r) => handler(r),
                        Err(r) => r,
                    };
                    let head = if resp.status == 204 {
                        "HTTP/1.1 204 \r\nServer: Fake API\r\nConnection: keep-alive\r\n\r\n"
                            .to_string()
                    } else {
                        format!(
                            "HTTP/1.1 {} {}\r\nServer: Fake API\r\nConnection: keep-alive\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                            resp.status,
                            reason(resp.status),
                            resp.body.len()
                        )
                    };
                    if s.write_all(head.as_bytes())
                        .and_then(|()| s.write_all(resp.body.as_bytes()))
                        .is_err()
                    {
                        break;
                    }
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Convenience for a shared stop flag.
pub fn stop_flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}
