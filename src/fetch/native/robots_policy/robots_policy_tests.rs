//! Outcome, TTL and redirect cases for the shared robots.txt policy (RFC 9309).

use super::*;
use crate::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
use crate::fetch::FetchBackend;
use std::io::{Read, Write};
use std::net::TcpListener;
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
        .policy_for("http://h.test", fetch(calls.clone()))
        .await;
    assert!(fetched);
    assert!(!first.allows_url(AGENT, "http://h.test/private"));

    *now.lock().unwrap() = start + Duration::from_secs(60 * 60);
    let (second, fetched) = cache
        .policy_for("http://h.test", fetch(calls.clone()))
        .await;
    assert!(!fetched, "a lookup within the TTL must not refetch");
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    *now.lock().unwrap() = start + ROBOTS_TTL - Duration::from_secs(1);
    let (_, fetched) = cache
        .policy_for("http://h.test", fetch(calls.clone()))
        .await;
    assert!(!fetched, "one second before expiry is still within the TTL");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    *now.lock().unwrap() = start + ROBOTS_TTL;
    let (_, fetched) = cache
        .policy_for("http://h.test", fetch(calls.clone()))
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
        .policy_for("http://down.test", unreachable(calls.clone()))
        .await;
    assert!(fetched);
    assert!(!down.allows_url(AGENT, "http://down.test/"));

    *now.lock().unwrap() = start + Duration::from_secs(23 * 60 * 60);
    let (_, fetched) = cache
        .policy_for("http://down.test", unreachable(calls.clone()))
        .await;
    assert!(!fetched, "an unreachable outcome is cached within the TTL");

    *now.lock().unwrap() = start + ROBOTS_TTL + Duration::from_secs(1);
    let (_, fetched) = cache
        .policy_for("http://down.test", unreachable(calls.clone()))
        .await;
    assert!(fetched, "an unreachable outcome is refetched after the TTL");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn outcomes_are_kept_per_origin() {
    let cache = RobotsCache::new();
    let (_, a_fetched) = cache
        .policy_for("http://a.test", |_| async { Ok(response(404, "")) })
        .await;
    let (b, b_fetched) = cache
        .policy_for("http://b.test", |url| async move {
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
        .policy_for(origin, |robots_url| async move {
            fetcher.fetch(&robots_url, &robots_fetch_options()).await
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
    assert_eq!(robots_fetch_options().max_redirects, 5);
    assert!(robots_fetch_options().follow_redirects);
}
