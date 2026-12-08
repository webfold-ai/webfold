//! A minimal static file server with a single-page-app fallback, for pointing `webfold headless serve` at a built SPA.
//!
//! usage: spa_static <dir> <port> [prefix]
//!
//! Serves `<dir>` under `prefix` (default `/app`) on 127.0.0.1:<port>. A path that is a file is sent as it is; any other
//! path under the prefix gets `<dir>/index.html` (status 200), as the Webfold BFF does for every client-side route.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn handle(mut s: TcpStream, dir: &Path, prefix: &str) {
    let mut buf = [0u8; 4096];
    let n = s.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let target = req
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let (status, file) = match path.strip_prefix(prefix) {
        Some(rest) if !rest.contains("..") => {
            let rel = rest.trim_start_matches('/');
            let f: PathBuf = dir.join(rel);
            if !rel.is_empty() && f.is_file() {
                (200, f)
            } else {
                (200, dir.join("index.html"))
            }
        }
        _ => (404, PathBuf::new()),
    };
    let body = if status == 200 {
        std::fs::read(&file).unwrap_or_default()
    } else {
        b"not found".to_vec()
    };
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        if status == 200 { mime(&file) } else { "text/plain" },
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(&body);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(
        args.get(1)
            .expect("usage: spa_static <dir> <port> [prefix]"),
    );
    let port = args.get(2).expect("port");
    let prefix = args
        .get(3)
        .map(String::as_str)
        .unwrap_or("/app")
        .to_string();
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    eprintln!("spa_static: {} on 127.0.0.1:{port}{prefix}", dir.display());
    for s in l.incoming().flatten() {
        let (d, p) = (dir.clone(), prefix.clone());
        std::thread::spawn(move || handle(s, &d, &p));
    }
}
