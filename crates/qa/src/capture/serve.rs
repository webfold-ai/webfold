//! A minimal static-file HTTP server so local HTML files, static-site builds and Storybook
//! builds can be loaded over `http://` by a capture backend (a CDP browser cannot read this
//! process's filesystem, and relative URLs need an origin).
//!
//! GET/HEAD only, `Connection: close`, no directory listings, and requests are confined to the
//! served root (`..`, absolute paths and symlinks that leave the root are refused).

use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

/// A running server. Dropping it stops accepting new connections.
pub struct StaticServer {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
}

impl StaticServer {
    /// Binds `bind` (use port 0 for an ephemeral port) and serves `root`.
    pub async fn start(root: &Path, bind: SocketAddr) -> std::io::Result<Self> {
        let root = tokio::fs::canonicalize(root).await?;
        let listener = TcpListener::bind(bind).await?;
        let addr = listener.local_addr()?;
        let (tx, mut rx) = oneshot::channel();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { continue };
                        let root = root.clone();
                        tokio::spawn(async move {
                            let _ = handle(stream, &root).await;
                        });
                    }
                }
            }
        });
        Ok(Self {
            addr,
            shutdown: Some(tx),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://host:port` for the bound address, using `host` as the advertised name.
    pub fn base_url(&self, host: &str) -> String {
        format!("http://{}:{}", host, self.addr.port())
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

pub(crate) fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Maps a request target to a path inside `root`, or `None` if it would escape.
pub(crate) fn resolve(root: &Path, target: &str) -> Option<PathBuf> {
    let path_part = target.split(['?', '#']).next().unwrap_or("");
    let decoded = percent_decode(path_part)?;
    if decoded.contains('\0') {
        return None;
    }
    let mut out = root.to_path_buf();
    for comp in Path::new(decoded.trim_start_matches('/')).components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

async fn respond(
    stream: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &[u8],
    head_only: bool,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if !head_only {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

async fn handle(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    let mut buf = vec![0u8; 8192];
    let mut n = 0;
    // Read until the end of the request head (or the buffer fills).
    loop {
        let r = stream.read(&mut buf[n..]).await?;
        if r == 0 {
            break;
        }
        n += r;
        if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") || n == buf.len() {
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..n]);
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let head_only = method == "HEAD";
    if method != "GET" && !head_only {
        return respond(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            b"method not allowed",
            false,
        )
        .await;
    }
    let Some(mut path) = resolve(root, target) else {
        return respond(
            &mut stream,
            "400 Bad Request",
            "text/plain",
            b"bad path",
            head_only,
        )
        .await;
    };
    if path.is_dir() {
        path.push("index.html");
    }
    // Canonicalise to defeat symlinks that point outside the root.
    let Ok(real) = tokio::fs::canonicalize(&path).await else {
        return respond(
            &mut stream,
            "404 Not Found",
            "text/plain",
            b"not found",
            head_only,
        )
        .await;
    };
    if !real.starts_with(root) {
        return respond(
            &mut stream,
            "403 Forbidden",
            "text/plain",
            b"forbidden",
            head_only,
        )
        .await;
    }
    match tokio::fs::read(&real).await {
        Ok(body) => respond(&mut stream, "200 OK", content_type(&real), &body, head_only).await,
        Err(_) => {
            respond(
                &mut stream,
                "404 Not Found",
                "text/plain",
                b"not found",
                head_only,
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_confines_requests_to_the_root() {
        let root = Path::new("/srv/site");
        assert_eq!(
            resolve(root, "/a/b.html?x=1#f"),
            Some(root.join("a/b.html"))
        );
        assert_eq!(resolve(root, "/"), Some(root.to_path_buf()));
        assert_eq!(resolve(root, "/a%20b.html"), Some(root.join("a b.html")));
        assert_eq!(resolve(root, "/../etc/passwd"), None);
        assert_eq!(resolve(root, "/a/%2e%2e/%2e%2e/x"), None);
        assert_eq!(resolve(root, "/%00"), None);
        assert_eq!(resolve(root, "/%zz"), None);
    }

    async fn get(addr: SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn serves_files_and_refuses_traversal_and_symlink_escape() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("site");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("index.html"), "<p>home</p>").unwrap();
        std::fs::write(root.join("sub/page.html"), "<p>sub</p>").unwrap();
        std::fs::write(dir.path().join("secret.txt"), "TOPSECRET").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("leak.txt")).unwrap();

        let srv = StaticServer::start(&root, "127.0.0.1:0".parse().unwrap())
            .await
            .unwrap();
        let a = srv.addr();

        let r = get(a, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 200 OK"), "{r}");
        assert!(r.contains("text/html") && r.ends_with("<p>home</p>"));
        let r = get(a, "GET /sub/page.html HTTP/1.1\r\n\r\n").await;
        assert!(r.ends_with("<p>sub</p>"), "{r}");
        let r = get(a, "HEAD /sub/page.html HTTP/1.1\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 200") && !r.contains("<p>sub</p>"));

        let r = get(a, "GET /missing.html HTTP/1.1\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
        let r = get(a, "GET /../secret.txt HTTP/1.1\r\n\r\n").await;
        assert!(
            r.starts_with("HTTP/1.1 400") && !r.contains("TOPSECRET"),
            "{r}"
        );
        let r = get(a, "GET /%2e%2e/secret.txt HTTP/1.1\r\n\r\n").await;
        assert!(!r.contains("TOPSECRET"), "{r}");
        #[cfg(unix)]
        {
            let r = get(a, "GET /leak.txt HTTP/1.1\r\n\r\n").await;
            assert!(
                r.starts_with("HTTP/1.1 403") && !r.contains("TOPSECRET"),
                "{r}"
            );
        }
        let r = get(a, "POST / HTTP/1.1\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 405"), "{r}");
    }
}
