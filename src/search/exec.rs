//! Executors: how a URL is actually retrieved. Plain HTTP through webfold's own `NativeFetcher`
//! (SSRF hop guard, robots, stealth headers, optional proxy per egress) and a FlareSolverr worker
//! behind the same interface. Direct browser routes use View and return the committed DOM.

use crate::fetch::native::NativeFetcher;
use crate::fetch::{FetchBackend, FetchOptions};
use crate::search::fetch_policy::{Egress, Execution, Route};
use crate::search::route::{ExecFuture, Executor, Raw};
use std::collections::HashMap;

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// `Retry-After` as seconds: either delta-seconds or an HTTP date (dates are read as 30 s, since
/// parsing them needs a clock and the pause is only a floor).
fn retry_after_secs(v: &str) -> Option<u64> {
    let v = v.trim();
    v.parse().ok().or_else(|| (!v.is_empty()).then_some(30))
}

pub struct NativeExecutor {
    fetcher: NativeFetcher,
    /// Proxy URL per non-direct egress. An egress with no entry is unavailable.
    proxies: HashMap<Egress, String>,
    timeout_ms: u64,
}

impl NativeExecutor {
    #[must_use]
    pub fn new(proxies: HashMap<Egress, String>, timeout_ms: u64) -> Self {
        Self {
            fetcher: NativeFetcher::new(),
            proxies,
            timeout_ms,
        }
    }
}

impl Executor for NativeExecutor {
    fn supports(&self, route: Route) -> bool {
        if route.exec == Execution::Browser {
            return cfg!(feature = "view") && route.egress == Egress::Direct;
        }
        route.exec == Execution::Http
            && (route.egress == Egress::Direct || self.proxies.contains_key(&route.egress))
    }

    fn run<'a>(&'a self, url: &'a str, route: Route) -> ExecFuture<'a> {
        Box::pin(async move {
            if !self.supports(route) {
                return Err("unsupported acquisition route".into());
            }
            #[cfg(feature = "view")]
            if route.exec == Execution::Browser {
                let page = crate::cdp::render_once(url, false, None, 1000, self.timeout_ms).await?;
                return Ok(Raw {
                    status: page.status,
                    content_type: Some("text/html; charset=utf-8".into()),
                    retry_after: None,
                    body: page.html.into_bytes(),
                });
            }
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 8,
                timeout_ms: self.timeout_ms,
                proxy: self.proxies.get(&route.egress).cloned(),
                ..FetchOptions::default()
            };
            let r = self.fetcher.fetch(url, &opts).await?;
            Ok(Raw {
                status: r.status,
                content_type: header(&r.headers, "content-type").map(str::to_string),
                retry_after: header(&r.headers, "retry-after").and_then(retry_after_secs),
                body: r.body,
            })
        })
    }
}

/// A FlareSolverr (`POST /v1`) worker. It keeps one named session so clearance cookies carry
/// between requests to the same site. Speaks plain HTTP/1.1 to the worker endpoint, which is a
/// local service by design.
pub struct FlareSolverrExecutor {
    host: String,
    port: u16,
    session: String,
    max_timeout_ms: u64,
}

impl FlareSolverrExecutor {
    /// `endpoint` is `host:port` of the worker, e.g. `127.0.0.1:8191`.
    pub fn new(endpoint: &str, session: &str) -> Result<Self, String> {
        let (host, port) = endpoint
            .rsplit_once(':')
            .ok_or("flaresolverr endpoint must be host:port")?;
        Ok(Self {
            host: host.to_string(),
            port: port.parse().map_err(|_| "bad port")?,
            session: session.to_string(),
            max_timeout_ms: 60_000,
        })
    }

    async fn post(&self, body: &str) -> Result<String, String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|e| format!("flaresolverr connect: {e}"))?;
        let req = format!("POST /v1 HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", self.host, self.port, body.len());
        s.write_all(req.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        s.take(16 << 20)
            .read_to_end(&mut buf)
            .await
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&buf).into_owned();
        text.split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .ok_or_else(|| "flaresolverr: malformed response".into())
    }
}

/// Map a FlareSolverr JSON reply to a [`Raw`].
pub fn parse_flaresolverr(body: &str) -> Result<Raw, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("flaresolverr json: {e}"))?;
    if v["status"].as_str() != Some("ok") {
        return Err(format!(
            "flaresolverr: {}",
            v["message"].as_str().unwrap_or("error")
        ));
    }
    let sol = &v["solution"];
    Ok(Raw {
        status: sol["status"].as_u64().unwrap_or(0) as u16,
        content_type: Some("text/html".into()),
        retry_after: None,
        body: sol["response"].as_str().unwrap_or("").as_bytes().to_vec(),
    })
}

impl Executor for FlareSolverrExecutor {
    fn supports(&self, route: Route) -> bool {
        route.exec == Execution::FlareSolverr && route.egress == Egress::Direct
    }

    fn run<'a>(&'a self, url: &'a str, _route: Route) -> ExecFuture<'a> {
        Box::pin(async move {
            let req = serde_json::json!({ "cmd": "request.get", "url": url, "session": self.session, "maxTimeout": self.max_timeout_ms });
            let reply = self.post(&req.to_string()).await?;
            parse_flaresolverr(&reply)
        })
    }
}

/// Dispatches to the first executor that supports a route.
pub struct Composite(pub Vec<Box<dyn Executor>>);

impl Executor for Composite {
    fn supports(&self, route: Route) -> bool {
        self.0.iter().any(|e| e.supports(route))
    }
    fn run<'a>(&'a self, url: &'a str, route: Route) -> ExecFuture<'a> {
        match self.0.iter().find(|e| e.supports(route)) {
            Some(e) => e.run(url, route),
            None => Box::pin(async { Err("no executor supports this route".to_string()) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_numeric_and_date() {
        assert_eq!(retry_after_secs("120"), Some(120));
        assert_eq!(retry_after_secs("Wed, 21 Oct 2026 07:28:00 GMT"), Some(30));
        assert_eq!(retry_after_secs(""), None);
    }

    #[test]
    fn native_supports_http_direct_and_only_configured_proxies() {
        let none = NativeExecutor::new(HashMap::new(), 1000);
        assert!(none.supports(Route::DIRECT));
        assert!(!none.supports(Route {
            exec: Execution::Http,
            egress: Egress::Residential
        }));
        assert_eq!(
            none.supports(Route {
                exec: Execution::Browser,
                egress: Egress::Direct
            }),
            cfg!(feature = "view")
        );
        assert!(!none.supports(Route {
            exec: Execution::Browser,
            egress: Egress::Residential
        }));
        let mut p = HashMap::new();
        p.insert(Egress::Tor, "socks5://127.0.0.1:9050".to_string());
        let tor = NativeExecutor::new(p, 1000);
        assert!(tor.supports(Route {
            exec: Execution::Http,
            egress: Egress::Tor
        }));
    }

    #[test]
    fn flaresolverr_reply_parsing() {
        let ok = parse_flaresolverr(
            r#"{"status":"ok","solution":{"status":200,"response":"<html>hi</html>"}}"#,
        )
        .unwrap();
        assert_eq!(
            (ok.status, ok.body.as_slice()),
            (200, &b"<html>hi</html>"[..])
        );
        assert!(
            parse_flaresolverr(r#"{"status":"error","message":"Timeout"}"#)
                .unwrap_err()
                .contains("Timeout")
        );
        assert!(parse_flaresolverr("nope").is_err());
        let f = FlareSolverrExecutor::new("127.0.0.1:8191", "s").unwrap();
        assert!(f.supports(Route {
            exec: Execution::FlareSolverr,
            egress: Egress::Direct
        }));
        assert!(!f.supports(Route::DIRECT));
        assert!(FlareSolverrExecutor::new("nocolon", "s").is_err());
    }

    #[tokio::test]
    async fn flaresolverr_round_trip_against_a_local_worker() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = s.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            assert!(
                req.starts_with("POST /v1")
                    && req.contains("\"cmd\":\"request.get\"")
                    && req.contains("https://x.test/p")
            );
            let body =
                r#"{"status":"ok","solution":{"status":200,"response":"<html>solved</html>"}}"#;
            s.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        });
        let f = FlareSolverrExecutor::new(&format!("127.0.0.1:{port}"), "sess").unwrap();
        let r = f
            .run(
                "https://x.test/p",
                Route {
                    exec: Execution::FlareSolverr,
                    egress: Egress::Direct,
                },
            )
            .await
            .unwrap();
        assert_eq!(r.body, b"<html>solved</html>");
    }
}
