//! Actual CLI loopback fixture: the native render mode must use the existing
//! destination guard, preserve the legacy fast route and execute only initial
//! inline document scripts. No network other than this authored local site.
#![cfg(feature = "native")]

use std::{
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Output},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

struct Site {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Site {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (requests, stopping) = (Arc::clone(&seen), Arc::clone(&stop));
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(e) => panic!("fixture listener: {e}"),
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while request.len() < 8_192 && !request.ends_with(b"\r\n\r\n") {
                    if stream.read_exact(&mut byte).is_err() {
                        break;
                    }
                    request.push(byte[0]);
                }
                let request = String::from_utf8_lossy(&request);
                let Some(path) = request.split_whitespace().nth(1) else {
                    continue;
                };
                requests.lock().unwrap().push(path.to_string());
                let (status, mime, extra, body) = match path {
                    "/static" => ("200 OK", "text/html", "", "<main><h1>Field notes</h1><p>Local orchard harvest</p></main>"),
                    "/dynamic" => ("200 OK", "text/html", "", "<h1>Score</h1><p id='probe'>Old</p><script>document.getElementById('probe').textContent='Ready';</script>"),
                    "/append" => ("200 OK", "text/html", "", "<main><h1>Task list</h1><ul id='items'></ul></main><script>var item=document.createElement('li');item.textContent='Harvest';document.getElementById('items').appendChild(item);</script>"),
                    "/redirect" => ("302 Found", "text/html", "Location: /dynamic\r\n", ""),
                    "/csp" => ("200 OK", "text/html", "Content-Security-Policy: script-src 'none'\r\n", "<p id='probe'>Old</p><script>document.getElementById('probe').textContent='Ready';</script>"),
                    "/external" => ("200 OK", "text/html", "", "<p>Local readable text</p><script src='/never.js'></script><link rel='stylesheet' href='/never.css'><img src='/never.png'>"),
                    "/refresh" => ("200 OK", "text/html", "", "<meta http-equiv='refresh' content='0;url=/never'><p>Old</p>"),
                    "/denied" => ("403 Forbidden", "text/html", "", "<p>Forbidden</p>"),
                    "/partial" => ("206 Partial Content", "text/html", "Content-Range: bytes 0-4/12\r\n", "<p>partial"),
                    "/pdf" => ("200 OK", "application/pdf", "", "%PDF-fixture"),
                    _ => ("404 Not Found", "text/plain", "", "No resource"),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}; charset=utf-8\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}", body.len());
                let _ = stream.flush();
            }
        });
        Self {
            port,
            seen,
            stop,
            worker: Some(worker),
        }
    }

    fn cli(&self, path: &str, flags: &[&str]) -> (Output, Vec<String>) {
        let start = self.seen.lock().unwrap().len();
        let result = Command::new(env!("CARGO_BIN_EXE_webfold"))
            .args([
                "headless",
                "run",
                &format!("http://127.0.0.1:{}{path}", self.port),
            ])
            .args(flags)
            .env_remove("WEBFOLD_ALLOW_LOOPBACK")
            .output()
            .expect("actual CLI process");
        let requests = self.seen.lock().unwrap()[start..].to_vec();
        (result, requests)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

#[test]
fn native_render_is_explicit_guarded_initial_dom_and_never_follows_page_requests() {
    let site = Site::new();
    let (denied, requests) = site.cli("/static", &["--render"]);
    assert!(!denied.status.success() && requests.is_empty());
    let (static_old, _) = site.cli("/dynamic", &["--allow-loopback"]);
    assert!(static_old.status.success());
    assert!(String::from_utf8_lossy(&static_old.stdout).contains("Old"));
    let render = ["--render", "--allow-loopback"];
    for (path, expected) in [
        ("/static", "Local orchard harvest"),
        ("/dynamic", "Ready"),
        ("/append", "Harvest"),
        ("/csp", "Old"),
        ("/external", "Local readable text"),
    ] {
        let (out, requests) = site.cli(path, &render);
        assert!(
            out.status.success(),
            "{path}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let markdown = String::from_utf8_lossy(&out.stdout);
        assert!(markdown.contains(expected), "{path}: {markdown}");
        if path == "/dynamic" {
            assert!(!markdown.contains("Old"));
        }
        if path == "/csp" {
            assert!(!markdown.contains("Ready"));
        }
        assert_eq!(requests, [path], "{path}: no external resource request");
    }
    let (redirect, requests) = site.cli("/redirect", &render);
    assert!(redirect.status.success());
    assert!(String::from_utf8_lossy(&redirect.stdout).contains("Ready"));
    assert_eq!(requests, ["/redirect", "/dynamic"]);
    for path in ["/refresh", "/denied", "/partial", "/pdf"] {
        let (out, requests) = site.cli(path, &render);
        assert!(!out.status.success() && out.stdout.is_empty(), "{path}");
        assert_eq!(requests, [path], "{path}: no additional request");
    }
    for flags in [
        vec![
            "--render",
            "--allow-loopback",
            "--proxy",
            "unused.invalid:1",
        ],
        vec!["--render", "--allow-loopback", "--stealth"],
    ] {
        let (out, requests) = site.cli("/static", &flags);
        assert!(!out.status.success() && requests.is_empty());
    }
}
