//! A form submit must not come back as a refusal that already had a side effect.
//!
//! Measured on the native agent browser against `agentbench`'s hand-rolled fixture: the request
//! arrived, the server recorded it, and the act was still returned as `disconnected` with no
//! effect. A refusal that already changed something is the one failure this contract exists to
//! prevent.
//!
//! The fixture itself was cleared first: a plain `GET` of the same URL returns the results, and
//! the response it writes is well-formed HTTP/1.1. So this test serves **that exact framing** from
//! a raw socket and drives the real transport at it. If the transport rejects it, the framing is
//! the defect and the fixture is only its messenger.

use std::io::{Read, Write};
use std::net::TcpListener;

/// Serve `body` with `framing`, then return everything the client sent.
fn serve(framing: &'static str, body: &'static str) -> (u16, String, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .ok();
        let mut request = Vec::new();
        let mut chunk = [0u8; 2048];
        loop {
            match socket.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    request.extend_from_slice(&chunk[..n]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
        let response = framing.replace("{len}", &body.len().to_string()).replace("{body}", body);
        let _ = socket.write_all(response.as_bytes());
        let _ = socket.flush();
        String::from_utf8_lossy(&request).into_owned()
    });

    let mut browser = webfold::headless::Browser::new(webfold::headless::BrowserConfig::default());
    let page_id = browser.new_page();
    let result = {
        let page = browser.page_mut(page_id).expect("page");
        // `goto` borrows the page for the returned `&str`; own the answer so the borrow ends.
        page.goto(&format!("http://127.0.0.1:{port}/search?q=Lisbon"))
            .map(str::to_string)
            .map_err(|e| e)
    };
    // Read the status while the mutable borrow of `page` is still in scope.
    let status = {
        let page = browser.page_mut(page_id).expect("page");
        page.status
    };
    let request = handle.join().unwrap_or_default();
    (status, request, result.err().unwrap_or_default())
}

const BODY: &str = "<!doctype html><html><head><title>Stays</title></head><body><h1>Stays</h1>\
<button type=\"submit\">Open Casa Flora</button></body></html>";

/// HTTP/1.1 with `Connection: close` — what agentbench's fixture writes.
const HTTP11_CLOSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
Content-Length: {len}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}";

/// HTTP/1.1 without `Connection: close`.
const HTTP11_KEEPALIVE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
Content-Length: {len}\r\n\r\n{body}";

/// HTTP/1.0 — what `python3 -m http.server` writes, and what has always worked.
const HTTP10: &str = "HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
Content-Length: {len}\r\n\r\n{body}";

#[test]
fn http11_with_connection_close_is_accepted() {
    let (status, request, error) = serve(HTTP11_CLOSE, BODY);
    assert!(
        error.is_empty(),
        "the transport rejected a well-formed HTTP/1.1 response that closes.\n\
         request the client sent:\n{request}\nerror: {error}"
    );
    assert_eq!(status, 200);
    assert!(
        request.starts_with("GET /search?q=Lisbon"),
        "the request the transport actually sent: {request}"
    );
}

#[test]
fn http11_keepalive_is_accepted() {
    let (_status, _request, error) = serve(HTTP11_KEEPALIVE, BODY);
    assert!(error.is_empty(), "HTTP/1.1 without Connection: close was rejected: {error}");
}

#[test]
fn http10_is_accepted() {
    let (_status, _request, error) = serve(HTTP10, BODY);
    assert!(error.is_empty(), "HTTP/1.0 was rejected: {error}");
}