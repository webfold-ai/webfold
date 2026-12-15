//! A minimal HTTP/1.1 router + server loop for `src/bin/flaresolverr.rs`'s tiny literal-path
//! API (`POST /v1`, `GET /health`, `GET /metrics`) — no dynamic path params, no nesting/merging/
//! layering, no SSE or chunked streaming, no HTTP/2. Bedrock's own `native_lib/router.rs` (the
//! module this replaces) is a full axum-shaped router with all of that; vendoring it whole would
//! have dragged in its h2/SSE/streaming/tower-layer siblings for zero actual callers here. This
//! is scoped to exactly what `flaresolverr.rs` calls: `Router::new()`, `.route()`/
//! `.route_sync()`, `.get()`/`.post()`, `.handle()`, `serve()`.
//!
//! Request/Response/HeaderMap/Method/StatusCode all come from `transport::http_types` — the
//! same wire types the client side (`fetch.rs`) already uses.

use crate::http_header::header_value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, ToSocketAddrs};

use transport::http_types::{header, HeaderMap, HeaderName, HeaderValue, Uri, Version};
pub use transport::http_types::{Method, Request, Response, StatusCode};

type HandlerFuture = Pin<Box<dyn Future<Output = Response> + Send>>;
type BoxHandler = Arc<dyn Fn(Request) -> HandlerFuture + Send + Sync>;

/// Routes as a flat `Vec`, not a map — `Method` has no `Hash` impl in `transport::http_types`,
/// and this router only ever serves a handful of literal routes (flaresolverr's whole API is 3
/// endpoints), so a linear scan on every request is not a real cost, just an honest match for
/// the actual scale instead of fighting a missing trait bound for no benefit.
#[derive(Clone)]
pub struct Router {
    routes: Arc<Vec<(Method, String, BoxHandler)>>,
}

impl Router {
    pub fn new() -> Self {
        Router {
            routes: Arc::new(Vec::new()),
        }
    }

    pub fn route<H, F>(mut self, method: Method, path: impl Into<String>, handler: H) -> Self
    where
        H: Fn(Request) -> F + Send + Sync + 'static,
        F: Future<Output = Response> + Send + 'static,
    {
        let h: BoxHandler = Arc::new(move |req| Box::pin(handler(req)));
        Arc::make_mut(&mut self.routes).push((method, path.into(), h));
        self
    }

    pub fn route_sync<H>(mut self, method: Method, path: impl Into<String>, handler: H) -> Self
    where
        H: Fn(Request) -> Response + Send + Sync + 'static,
    {
        let h: BoxHandler = Arc::new(move |req| Box::pin(std::future::ready(handler(req))));
        Arc::make_mut(&mut self.routes).push((method, path.into(), h));
        self
    }

    pub fn get<H, F>(self, path: impl Into<String>, handler: H) -> Self
    where
        H: Fn(Request) -> F + Send + Sync + 'static,
        F: Future<Output = Response> + Send + 'static,
    {
        self.route(Method::GET, path, handler)
    }

    pub fn post<H, F>(self, path: impl Into<String>, handler: H) -> Self
    where
        H: Fn(Request) -> F + Send + Sync + 'static,
        F: Future<Output = Response> + Send + 'static,
    {
        self.route(Method::POST, path, handler)
    }

    pub async fn handle(&self, req: Request) -> Response {
        let found = self
            .routes
            .iter()
            .find(|(method, path, _)| method == req.method() && path == req.path())
            .map(|(_, _, handler)| handler.clone());
        match found {
            Some(handler) => handler(req).await,
            None => Response::not_found(),
        }
    }
}

impl Default for Router {
    fn default() -> Self {
        Router::new()
    }
}

fn status_reason(status: StatusCode) -> &'static str {
    match status.as_u16() {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ if status.is_success() => "OK",
        _ if status.is_client_error() => "Bad Request",
        _ if status.is_server_error() => "Internal Server Error",
        _ => "Status",
    }
}

/// One buffered request off the wire — method/URI/version line, headers, and a
/// `Content-Length`-sized body. No chunked-transfer-encoding request bodies (nothing this
/// serves needs to accept one).
async fn read_request_buffered<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<Request, String> {
    let mut line_buf = Vec::new();
    (&mut *reader)
        .take(8193)
        .read_until(b'\n', &mut line_buf)
        .await
        .map_err(|e| e.to_string())?;
    if line_buf.len() > 8192 {
        return Err("request line too large".into());
    }
    if line_buf.is_empty() {
        return Err("empty request".to_string());
    }
    let line = std::str::from_utf8(&line_buf).map_err(|e| e.to_string())?;
    let parts: Vec<&str> = line.trim().splitn(3, ' ').collect();
    if parts.len() < 3 {
        return Err(format!("bad request line: {line}"));
    }

    let method: Method = parts[0]
        .parse()
        .map_err(|e: transport::http_types::Error| e.to_string())?;
    let uri: Uri = parts[1]
        .parse()
        .map_err(|e: transport::http_types::Error| e.to_string())?;
    let _version = match parts[2] {
        "HTTP/1.0" => Version::HTTP_10,
        "HTTP/2.0" => Version::HTTP_2,
        _ => Version::HTTP_11,
    };

    let mut request = Request::new(method, uri);
    let mut content_length = 0usize;
    let mut saw_length = false;
    let mut header_bytes = 0usize;
    loop {
        line_buf.clear();
        (&mut *reader)
            .take(8193)
            .read_until(b'\n', &mut line_buf)
            .await
            .map_err(|e| e.to_string())?;
        header_bytes += line_buf.len();
        if line_buf.len() > 8192 || header_bytes > 32768 {
            return Err("headers too large".into());
        }
        if line_buf == b"\r\n" || line_buf == b"\n" || line_buf.is_empty() {
            break;
        }
        let line = std::str::from_utf8(&line_buf).map_err(|e| e.to_string())?;
        if let Some((n, v)) = line.split_once(':') {
            let name: HeaderName = n
                .parse()
                .map_err(|e: transport::http_types::Error| e.to_string())?;
            let value: HeaderValue = v
                .trim()
                .parse()
                .map_err(|e: transport::http_types::Error| e.to_string())?;
            if name.as_str().eq_ignore_ascii_case("transfer-encoding") {
                return Err("transfer encoding is unsupported".into());
            }
            if name.as_str().eq_ignore_ascii_case(header::CONTENT_LENGTH) {
                if saw_length {
                    return Err("duplicate content length".into());
                }
                saw_length = true;
                content_length = value
                    .to_str()
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid content length")?;
                if content_length > 8 * 1024 * 1024 {
                    return Err("request body too large".into());
                }
            }
            request.headers_mut().insert(name, value);
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .await
            .map_err(|e| e.to_string())?;
    }

    Ok(request.with_body(body))
}

pub async fn serve<A: ToSocketAddrs>(addr: A, router: Router) -> Result<(), String> {
    let listener = TcpListener::bind(addr).await.map_err(|e| e.to_string())?;
    let permits = Arc::new(tokio::sync::Semaphore::new(64));
    loop {
        let permit = permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| e.to_string())?;
        let (stream, peer) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                eprintln!("router: accept failed: {e}");
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let router = router.clone();
        tokio::spawn(async move {
            let _permit = permit;
            serve_connection(stream, router, Some(peer)).await;
        });
    }
}

async fn serve_connection(
    stream: tokio::net::TcpStream,
    router: Router,
    peer_addr: Option<std::net::SocketAddr>,
) {
    let mut reader = BufReader::with_capacity(8192, stream);
    loop {
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            read_request_buffered(&mut reader),
        )
        .await;
        let req = match read.unwrap_or_else(|_| Err("request deadline exceeded".into())) {
            Ok(req) => match peer_addr {
                Some(addr) => req.with_peer_addr(addr),
                None => req,
            },
            Err(_) => break, // connection closed, or an unparseable request — either way, done
        };
        let keep_alive = !connection_close(req.headers());
        let resp =
            match tokio::time::timeout(std::time::Duration::from_secs(125), router.handle(req))
                .await
            {
                Ok(resp) => resp,
                Err(_) => {
                    Response::new(StatusCode::SERVICE_UNAVAILABLE, "request deadline exceeded")
                }
            };
        if write_response(reader.get_mut(), resp).await.is_err() || !keep_alive {
            break;
        }
    }
    let _ = reader.into_inner().shutdown().await;
}

fn connection_close(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("close"))
        .unwrap_or(false)
}

/// Serialize a response as one buffered write — a status line + N header lines + body as
/// separate `write_all` calls is a real latency bug on a non-pipelining client (Nagle holds each
/// small write back waiting for an ack, the peer's delayed-ACK timer holds that ack back waiting
/// to piggyback on its own next write, and the two waits deadlock into one stall per response).
async fn write_response<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    mut response: Response,
) -> Result<(), String> {
    if response.headers().get(header::CONNECTION).is_none() {
        response
            .headers_mut()
            .insert(header::CONNECTION, header_value("keep-alive"));
    }
    let has_content_length = response.headers().get(header::CONTENT_LENGTH).is_some();
    let status = response.status();

    let mut buf = Vec::with_capacity(128);
    buf.extend_from_slice(
        format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status_reason(status)).as_bytes(),
    );
    for (name, value) in response.headers().iter() {
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(b": ");
        buf.extend_from_slice(value.as_bytes());
        buf.extend_from_slice(b"\r\n");
    }

    let body = response.bytes().await;
    if !has_content_length {
        buf.extend_from_slice(format!("{}: {}\r\n", header::CONTENT_LENGTH, body.len()).as_bytes());
    }
    buf.extend_from_slice(b"\r\n");
    buf.extend_from_slice(&body);

    writer.write_all(&buf).await.map_err(|e| e.to_string())?;
    writer.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rejects_oversized_and_ambiguous_requests_before_allocating_body() {
        for headers in [
            "Content-Length: 8388609",
            "Content-Length: 1\r\nContent-Length: 1",
            "Transfer-Encoding: chunked",
            "Content-Length: nope",
        ] {
            let bytes = format!("POST /v1/search HTTP/1.1\r\n{headers}\r\n\r\n");
            assert!(
                read_request_buffered(&mut BufReader::new(bytes.as_bytes()))
                    .await
                    .is_err(),
                "{headers}"
            );
        }
    }
    #[tokio::test]
    async fn accepts_bounded_json_request() {
        let mut reader =
            BufReader::new(&b"POST /v1/search HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}"[..]);
        assert_eq!(
            read_request_buffered(&mut reader).await.unwrap().body(),
            b"{}"
        );
    }
}
