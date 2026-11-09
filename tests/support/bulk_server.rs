//! A loopback HTTP server for the bulk tests and benchmark: a sitemap and `n` synthetic
//! documentation pages (nav, sidebar, article, code, footer, about 10 KB each).
//! Page `i` is served as `/docs/{i}.html`; every `fail_every`-th page answers 404 and every
//! `empty_every`-th answers 200 with a page that has no article.

use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub struct Fixture {
    pub n: usize,
    pub fail_every: usize,
    pub empty_every: usize,
}

pub fn page(i: usize, empty: bool) -> String {
    let mut html = String::with_capacity(32 * 1024);
    html.push_str("<!doctype html><html><head><title>Doc ");
    html.push_str(&i.to_string());
    html.push_str("</title></head><body><nav>");
    for k in 0..40 {
        html.push_str(&format!(
            "<a href=\"/docs/{}.html\">Navigation link {k}</a> ",
            (i + k) % 997
        ));
    }
    html.push_str("</nav><aside><ul>");
    for k in 0..80 {
        html.push_str(&format!(
            "<li><a href=\"/ref/{k}\">Reference entry number {k}</a></li>"
        ));
    }
    html.push_str("</ul></aside>");
    if !empty {
        html.push_str(&format!("<main><article><h1>Document {i}</h1>"));
        for p in 0..12 {
            html.push_str(&format!(
                "<p>Paragraph {p} of document {i}. The quick brown fox jumps over the lazy dog while the \
                 parser reads a long sentence about <code>element{p}</code> and its behaviour in browsers.</p>"
            ));
        }
        html.push_str("<h2>Example</h2><pre><code>const x = document.querySelector('#id');\nx.addEventListener('click', run);</code></pre>");
        html.push_str("<table><tr><th>Name</th><th>Value</th></tr><tr><td>a</td><td>1</td></tr></table></article></main>");
    }
    html.push_str("<footer>");
    for k in 0..30 {
        html.push_str(&format!(
            "<a href=\"/legal/{k}\">Legal and cookie notice {k}</a> "
        ));
    }
    html.push_str("<p>Copyright Example Ltd. All rights reserved.</p></footer></body></html>");
    html
}

fn response(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

pub async fn spawn(fixture: Fixture) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let fixture = std::sync::Arc::new(fixture);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                continue;
            };
            let fixture = fixture.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") else {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                buffer.extend_from_slice(&chunk[..n]);
                                continue;
                            }
                        }
                    };
                    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
                    buffer.drain(..end + 4);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let host = socket
                        .local_addr()
                        .map(|a| a.to_string())
                        .unwrap_or_default();
                    let reply = if path == "/robots.txt" {
                        response(
                            "200 OK",
                            "text/plain",
                            b"User-agent: *\nDisallow: /docs/3.html\n",
                        )
                    } else if path == "/sitemap.xml" {
                        let mut xml = String::from("<?xml version=\"1.0\"?><urlset>");
                        for i in 0..fixture.n {
                            xml.push_str(&format!(
                                "<url><loc>http://{host}/docs/{i}.html</loc></url>"
                            ));
                        }
                        xml.push_str("</urlset>");
                        response("200 OK", "application/xml", xml.as_bytes())
                    } else if let Some(i) = path
                        .strip_prefix("/docs/")
                        .and_then(|p| p.strip_suffix(".html"))
                        .and_then(|p| p.parse::<usize>().ok())
                    {
                        if fixture.fail_every > 0
                            && i % fixture.fail_every == fixture.fail_every - 1
                        {
                            response("404 Not Found", "text/html", b"<html>gone</html>")
                        } else {
                            let empty = fixture.empty_every > 0
                                && i % fixture.empty_every == fixture.empty_every - 1;
                            response(
                                "200 OK",
                                "text/html; charset=utf-8",
                                page(i, empty).as_bytes(),
                            )
                        }
                    } else {
                        response("404 Not Found", "text/plain", b"no")
                    };
                    if socket.write_all(&reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    addr
}
