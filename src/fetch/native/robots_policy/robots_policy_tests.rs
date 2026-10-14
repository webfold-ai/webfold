//! Outcome, TTL and redirect cases for the shared robots.txt policy (RFC 9309).

use super::*;
use crate::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
use crate::fetch::native::NativeFetcher;
use crate::fetch::FetchBackend;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const AGENT: &str = "webfold/1.0";
const RULES: &str = "User-agent: *\nDisallow: /private\n";

fn response(status: u16, body: &str) -> FetchResponse {
    FetchResponse {
        status,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    }
}

fn policy(result: Result<FetchResponse, String>) -> RobotsPolicy {
    RobotsPolicy::from_fetch(result)
}

/// A clock the test advances by hand.
struct ManualClock(Arc<Mutex<Instant>>);

impl RobotsClock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
}

fn manual_cache(start: Instant) -> (RobotsCache<ManualClock>, Arc<Mutex<Instant>>) {
    let now = Arc::new(Mutex::new(start));
    (RobotsCache::with_clock(ManualClock(now.clone())), now)
}

#[test]
fn two_hundred_applies_the_parsed_rules() {
    let p = policy(Ok(response(200, RULES)));
    assert!(!p.allows_url(AGENT, "http://h.test/private/a"));
    assert!(p.allows_url(AGENT, "http://h.test/public"));
}

#[test]
fn not_found_allows_every_url() {
    let p = policy(Ok(response(404, "Disallow: /")));
    assert!(p.allows_url(AGENT, "http://h.test/"));
    assert!(p.allows_url(AGENT, "http://h.test/deep/private"));
}

#[test]
fn unauthorized_allows_every_url() {
    let p = policy(Ok(response(401, "")));
    assert!(p.allows_url(AGENT, "http://h.test/anything"));
}

#[test]
fn forbidden_allows_every_url() {
    let p = policy(Ok(response(403, "")));
    assert!(p.allows_url(AGENT, "http://h.test/anything"));
}

#[test]
fn server_error_disallows_every_url() {
    for status in [500, 502, 503, 599] {
        let p = policy(Ok(response(status, "")));
        assert!(!p.allows_url(AGENT, "http://h.test/"), "status {status}");
        assert!(
            !p.allows_url(AGENT, "http://h.test/public"),
            "status {status}"
        );
    }
}

#[test]
fn unreachable_host_disallows_every_url() {
    for failure in [
        "dns: no such host",
        "connect: refused",
        "tls: bad cert",
        "timeout",
    ] {
        let p = policy(Err(failure.to_string()));
        assert!(!p.allows_url(AGENT, "http://h.test/"), "{failure}");
    }
}

#[test]
fn unresolved_redirect_status_disallows_every_url() {
    let p = policy(Ok(response(302, "")));
    assert!(!p.allows_url(AGENT, "http://h.test/public"));
}

#[test]
fn a_url_that_does_not_parse_is_allowed_under_rules() {
    let p = policy(Ok(response(200, RULES)));
    assert!(p.allows_url(AGENT, "not a url"));
}

#[tokio::test]
async fn second_lookup_within_the_ttl_does_not_refetch_and_expiry_does() {
    let start = Instant::now();
    let (cache, now) = manual_cache(start);
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = |calls: Arc<AtomicUsize>| {
        move |url: String| {
            calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url, "http://h.test/robots.txt");
            async { Ok(response(200, RULES)) }
        }
    };

    let (first, fetched) = cache
        .policy_for("http://h.test", None, fetch(calls.clone()))
        .await;
    assert!(fetched);
    assert!(!first.allows_url(AGENT, "http://h.test/private"));

    *now.lock().unwrap() = start + Duration::from_secs(60 * 60);
    let (second, fetched) = cache
        .policy_for("http://h.test", None, fetch(calls.clone()))
        .await;
    assert!(!fetched, "a lookup within the TTL must not refetch");
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    *now.lock().unwrap() = start + ROBOTS_TTL - Duration::from_secs(1);
    let (_, fetched) = cache
        .policy_for("http://h.test", None, fetch(calls.clone()))
        .await;
    assert!(!fetched, "one second before expiry is still within the TTL");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    *now.lock().unwrap() = start + ROBOTS_TTL;
    let (_, fetched) = cache
        .policy_for("http://h.test", None, fetch(calls.clone()))
        .await;
    assert!(fetched, "a lookup after the TTL must refetch");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn failures_are_cached_for_the_same_ttl() {
    let start = Instant::now();
    let (cache, now) = manual_cache(start);
    let calls = Arc::new(AtomicUsize::new(0));
    let unreachable = |calls: Arc<AtomicUsize>| {
        move |_url: String| {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<FetchResponse, String>("connect: refused".to_string()) }
        }
    };
    let (down, fetched) = cache
        .policy_for("http://down.test", None, unreachable(calls.clone()))
        .await;
    assert!(fetched);
    assert!(!down.allows_url(AGENT, "http://down.test/"));

    *now.lock().unwrap() = start + Duration::from_secs(23 * 60 * 60);
    let (_, fetched) = cache
        .policy_for("http://down.test", None, unreachable(calls.clone()))
        .await;
    assert!(!fetched, "an unreachable outcome is cached within the TTL");

    *now.lock().unwrap() = start + ROBOTS_TTL + Duration::from_secs(1);
    let (_, fetched) = cache
        .policy_for("http://down.test", None, unreachable(calls.clone()))
        .await;
    assert!(fetched, "an unreachable outcome is refetched after the TTL");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn outcomes_are_kept_per_origin() {
    let cache = RobotsCache::new();
    let (_, a_fetched) = cache
        .policy_for("http://a.test", None, |_| async { Ok(response(404, "")) })
        .await;
    let (b, b_fetched) = cache
        .policy_for("http://b.test", None, |url| async move {
            assert_eq!(url, "http://b.test/robots.txt");
            Ok(response(200, RULES))
        })
        .await;
    assert!(a_fetched && b_fetched);
    assert!(!b.allows_url(AGENT, "http://b.test/private"));
}

/// Serves `/robots.txt` and `/hop/<k>`: each request redirects to the next hop until
/// `redirects` redirects have been issued, then answers 200 with [`RULES`].
fn redirect_chain_server(redirects: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().take(redirects + 2) {
            let Ok(mut stream) = stream else { return };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&request);
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let hop = match path.strip_prefix("/hop/") {
                Some(k) => k.parse::<usize>().unwrap_or(0),
                None => 0,
            };
            let reply = if hop < redirects {
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: /hop/{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    hop + 1
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{RULES}",
                    RULES.len()
                )
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    origin
}

async fn fetch_policy_over_loopback(origin: &str) -> RobotsPolicy {
    let fetcher = crate::fetch::native::NativeFetcher::new();
    let (policy, fetched) = RobotsCache::new()
        .policy_for(origin, None, |robots_url| async move {
            fetcher
                .fetch(&robots_url, &robots_fetch_options(None))
                .await
        })
        .await;
    assert!(fetched);
    Arc::try_unwrap(policy).expect("the cache holds the only other reference")
}

#[tokio::test]
async fn redirect_chain_of_five_hops_reaches_the_rules() {
    set_destination_policy(DestinationPolicy { loopback: true });
    let origin = redirect_chain_server(5);
    let policy = fetch_policy_over_loopback(&origin).await;
    assert!(matches!(policy, RobotsPolicy::Rules(_)), "{policy:?}");
    assert!(!policy.allows_url(AGENT, &format!("{origin}/private")));
}

#[tokio::test]
async fn redirect_chain_longer_than_five_hops_disallows_every_url() {
    set_destination_policy(DestinationPolicy { loopback: true });
    let origin = redirect_chain_server(6);
    let policy = fetch_policy_over_loopback(&origin).await;
    assert!(matches!(policy, RobotsPolicy::DisallowAll), "{policy:?}");
    assert!(!policy.allows_url(AGENT, &format!("{origin}/public")));
}

#[tokio::test]
async fn connection_refused_disallows_every_url() {
    // Loopback is authorised for the fixture servers above. A port with no listener
    // refuses the connection: an unreachable origin, so the host is disallowed.
    set_destination_policy(DestinationPolicy { loopback: true });
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("bind to reserve a port")
        .local_addr()
        .unwrap()
        .port();
    let origin = format!("http://127.0.0.1:{port}");
    let policy = fetch_policy_over_loopback(&origin).await;
    assert!(matches!(policy, RobotsPolicy::DisallowAll), "{policy:?}");
    assert!(!policy.allows_url(AGENT, &format!("{origin}/")));
}

#[test]
fn robots_fetches_follow_at_most_five_redirects() {
    assert_eq!(robots_fetch_options(None).max_redirects, 5);
    assert!(robots_fetch_options(None).follow_redirects);
}

/// A loopback HTTP/1.1 fixture. `handler` maps the path (and query) of each request to a
/// status and body. `seen` records every request target as it arrived on the wire, so a test
/// can show what was requested, and what never was.
struct Fixture {
    origin: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Fixture {
    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(handler: impl Fn(&str) -> (u16, String) + Send + Sync + 'static) -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler = Arc::new(handler);
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let handler = handler.clone();
            let log = log.clone();
            std::thread::spawn(move || answer(stream, &*handler, &log));
        }
    });
    Fixture { origin, seen }
}

/// The path of a request target, whether origin-form (`/p`) or absolute-form (`http://h/p`,
/// which a proxy receives).
fn request_path(target: &str) -> String {
    match target.find("://") {
        Some(scheme) => match target[scheme + 3..].find('/') {
            Some(slash) => target[scheme + 3 + slash..].to_string(),
            None => "/".to_string(),
        },
        None => target.to_string(),
    }
}

fn answer(
    mut stream: TcpStream,
    handler: &dyn Fn(&str) -> (u16, String),
    log: &Mutex<Vec<String>>,
) {
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(&buf[..n]),
        }
    }
    let head = String::from_utf8_lossy(&request);
    let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    log.lock().unwrap().push(target.clone());
    let (status, body) = handler(&request_path(&target));
    let reply = format!(
        "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

fn fetcher() -> NativeFetcher {
    // Robots enforcement runs only when a politeness delay is set (`fetch_inner`).
    set_destination_policy(DestinationPolicy { loopback: true });
    NativeFetcher::new().with_rate_limit(1)
}

fn proxied(proxy: &str) -> FetchOptions {
    FetchOptions {
        proxy: Some(proxy.to_string()),
        ..Default::default()
    }
}

/// An origin whose address is public (so the hop guard admits it without a lookup) and whose
/// host the environment's `NO_PROXY` does not list, so curl sends it through the proxy. A
/// loopback origin would be sent direct: `NO_PROXY` commonly lists `127.0.0.1`. The origin is
/// never contacted directly: the proxy fixture answers for it.
const PROXIED_ORIGIN: &str = "http://93.184.216.34";

#[test]
fn origin_key_drops_query_fragment_and_credentials() {
    use crate::fetch::origin_key;
    assert_eq!(origin_key("http://h.test/a/b?q=1#f"), "http://h.test");
    assert_eq!(origin_key("http://h.test?x=1"), "http://h.test");
    assert_eq!(origin_key("https://h.test#frag"), "https://h.test");
    assert_eq!(
        origin_key("http://u:pw@h.test:8080/a"),
        "http://h.test:8080"
    );
    assert_eq!(origin_key("http://h.test:8080"), "http://h.test:8080");
}

#[tokio::test]
async fn native_fetcher_refuses_a_path_its_robots_txt_disallows() {
    let server = serve(|path| match path {
        "/robots.txt" => (200, "User-agent: *\nDisallow: /private\n".to_string()),
        _ => (200, "page".to_string()),
    });
    let fetcher = fetcher();
    let refused = fetcher
        .fetch(
            &format!("{}/private", server.origin),
            &FetchOptions::default(),
        )
        .await;
    let error = refused.expect_err("robots.txt disallows /private");
    assert!(error.contains("blocked by robots.txt"), "{error}");
    let allowed = fetcher
        .fetch(
            &format!("{}/public", server.origin),
            &FetchOptions::default(),
        )
        .await
        .expect("robots.txt allows /public");
    assert_eq!(allowed.status, 200);
    let seen = server.seen();
    assert!(seen.iter().any(|t| t == "/public"), "{seen:?}");
    assert!(!seen.iter().any(|t| t == "/private"), "{seen:?}");
}

#[tokio::test]
async fn native_fetcher_refuses_every_path_when_robots_txt_is_a_server_error() {
    let server = serve(|path| match path {
        "/robots.txt" => (503, "maintenance".to_string()),
        _ => (200, "page".to_string()),
    });
    let fetcher = fetcher();
    let error = fetcher
        .fetch(&format!("{}/page", server.origin), &FetchOptions::default())
        .await
        .expect_err("a 503 robots.txt disallows every path");
    assert!(error.contains("blocked by robots.txt"), "{error}");
    assert!(
        !server.seen().iter().any(|t| t == "/page"),
        "the page must never be requested: {:?}",
        server.seen()
    );
}

#[tokio::test]
async fn native_fetcher_fetches_a_path_when_robots_txt_is_not_found() {
    let server = serve(|path| match path {
        "/robots.txt" => (404, String::new()),
        _ => (200, "page".to_string()),
    });
    let page = fetcher()
        .fetch(&format!("{}/page", server.origin), &FetchOptions::default())
        .await
        .expect("a 404 robots.txt restricts nothing");
    assert_eq!(page.status, 200);
    assert!(server.seen().iter().any(|t| t == "/page"));
}

#[tokio::test]
async fn robots_txt_is_read_from_the_origin_root_whatever_the_page_query() {
    // Defect D4: `http://h?x=1` used to read `/?x=1/robots.txt`, which answers the home page
    // and never sees the Disallow.
    let server = serve(|path| match path {
        "/robots.txt" => (200, "User-agent: *\nDisallow: /\n".to_string()),
        _ => (200, "home page".to_string()),
    });
    let error = fetcher()
        .fetch(&format!("{}?x=1", server.origin), &FetchOptions::default())
        .await
        .expect_err("robots.txt disallows the whole origin");
    assert!(error.contains("blocked by robots.txt"), "{error}");
    let seen = server.seen();
    assert!(seen.iter().any(|t| t == "/robots.txt"), "{seen:?}");
    assert!(
        seen.iter()
            .all(|t| !t.contains("robots.txt?") && !t.contains("x=1/robots.txt")),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_proxied_request_is_judged_by_robots_txt_fetched_through_the_proxy() {
    // Defect D1: a direct robots.txt fetch would have judged the proxied request. Only the
    // proxy's robots.txt is consulted, and it allows /public and disallows /private.
    let proxy = serve(|path| match path {
        "/robots.txt" => (200, "User-agent: *\nDisallow: /private\n".to_string()),
        _ => (200, "proxied page".to_string()),
    });
    let fetcher = fetcher();
    let page = fetcher
        .fetch(&format!("{PROXIED_ORIGIN}/public"), &proxied(&proxy.origin))
        .await
        .expect("the proxy's robots.txt allows /public");
    assert_eq!(page.status, 200);
    assert_eq!(page.body, b"proxied page");
    let refused = fetcher
        .fetch(
            &format!("{PROXIED_ORIGIN}/private"),
            &proxied(&proxy.origin),
        )
        .await
        .expect_err("the proxy's robots.txt disallows /private");
    assert!(refused.contains("blocked by robots.txt"), "{refused}");
    let seen = proxy.seen();
    assert!(
        seen.iter()
            .any(|t| t == &format!("{PROXIED_ORIGIN}/robots.txt")),
        "robots.txt is read through the proxy, in absolute form: {seen:?}"
    );
    assert!(
        seen.iter()
            .any(|t| t == &format!("{PROXIED_ORIGIN}/public")),
        "the allowed page is fetched through the proxy: {seen:?}"
    );
    assert!(
        !seen.iter().any(|t| t.ends_with("/private")),
        "the disallowed page must never reach the proxy: {seen:?}"
    );
}

#[tokio::test]
async fn a_proxied_robots_txt_server_error_disallows_through_the_proxy() {
    let proxy = serve(|path| match path {
        "/robots.txt" => (503, "gateway trouble".to_string()),
        _ => (200, "page".to_string()),
    });
    let error = fetcher()
        .fetch(&format!("{PROXIED_ORIGIN}/page"), &proxied(&proxy.origin))
        .await
        .expect_err("a 503 robots.txt through the proxy disallows every path");
    assert!(error.contains("blocked by robots.txt"), "{error}");
    let seen = proxy.seen();
    assert!(
        seen.iter()
            .any(|t| t == &format!("{PROXIED_ORIGIN}/robots.txt")),
        "{seen:?}"
    );
    assert!(!seen.iter().any(|t| t.ends_with("/page")), "{seen:?}");
}

#[tokio::test]
async fn a_proxied_page_reports_the_status_the_origin_returned() {
    // Defect D3: a proxied page used to be reported as 200 whatever its status.
    let proxy = serve(|path| match path {
        "/robots.txt" => (404, String::new()),
        "/missing" => (503, "down".to_string()),
        _ => (200, "page".to_string()),
    });
    let page = fetcher()
        .fetch(
            &format!("{PROXIED_ORIGIN}/missing"),
            &proxied(&proxy.origin),
        )
        .await
        .expect("a 5xx page is a response, not a transport failure");
    assert_eq!(page.status, 503);
    assert!(
        proxy
            .seen()
            .iter()
            .any(|t| t == &format!("{PROXIED_ORIGIN}/missing")),
        "the page travelled through the proxy: {:?}",
        proxy.seen()
    );
}

#[tokio::test]
async fn a_proxies_own_407_is_no_answer_from_the_origin() {
    // RFC 9110 15.5.8: a 407 comes from the proxy, so it is no definitive answer.
    let proxy = serve(|path| match path {
        "/robots.txt" => (404, String::new()),
        _ => (407, "proxy auth".to_string()),
    });
    let error = fetcher()
        .fetch(&format!("{PROXIED_ORIGIN}/page"), &proxied(&proxy.origin))
        .await
        .expect_err("a proxy 407 is not the origin's page");
    assert!(error.contains("no definitive answer"), "{error}");
}

#[tokio::test]
async fn a_direct_outcome_is_not_reused_on_a_proxy_route() {
    // Defect D2: a direct 'unreachable' must not block a request through a proxy, and a
    // proxy's answer must not be read back as the direct route's.
    let cache = RobotsCache::new();
    let (direct, fetched) = cache
        .policy_for("http://h.test", None, |_| async {
            Err::<FetchResponse, String>("connect: refused".to_string())
        })
        .await;
    assert!(fetched);
    assert!(!direct.allows_url(AGENT, "http://h.test/public"));

    let (proxied_policy, fetched) = cache
        .policy_for(
            "http://h.test",
            Some("http://proxy.test:3128"),
            |url| async move {
                assert_eq!(url, "http://h.test/robots.txt");
                Ok(response(200, RULES))
            },
        )
        .await;
    assert!(
        fetched,
        "a proxied request must not reuse the direct outcome"
    );
    assert!(proxied_policy.allows_url(AGENT, "http://h.test/public"));

    let (_, fetched) = cache
        .policy_for("http://h.test", None, |_| async {
            Ok(response(200, RULES))
        })
        .await;
    assert!(
        !fetched,
        "the direct outcome is still stored for the direct route"
    );
    let (_, fetched) = cache
        .policy_for("http://h.test", Some("http://proxy.test:3128"), |_| async {
            Ok(response(200, RULES))
        })
        .await;
    assert!(!fetched, "the proxied outcome is stored for its own route");
}
