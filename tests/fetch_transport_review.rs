//! C1 transport evidence: the acquisition envelope on the real request path.
//!
//! Everything here runs against a real loopback listener through
//! `NativeFetcher::acquire` — the same per-hop guard, the same pinned transport
//! (rev `f2d67d7`) and the same sockets a production acquisition opens. The
//! fixtures are the fault injections: a redirect loop and an oversize body must
//! both be refused by name, and each refusal is what the mutation control in
//! `tools/webfold/fetch_transport_controls.py` removes.
//!
//! Final URL evidence: webfold owns the redirect loop, so `final_url` is
//! webfold's own last request; `hops[i].transport_url` is what the transport
//! reports for that hop. The test asserts both, and that they agree.

#![cfg(feature = "native")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use webfold::fetch::{
    hop_guard::{set_destination_policy, DestinationPolicy},
    AcquisitionLimits, FetchBackend, FetchOptions,
};

static POLICY_LOCK: Mutex<()> = Mutex::new(());

/// Serialises the tests that drive the real request path through the
/// PROCESS-WIDE destination policy, each leaving the strict default behind.
/// Complexity: O(1).
struct PolicyRun(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl PolicyRun {
    /// A test run's operator authorising its own loopback fixture servers.
    fn fixtures() -> Self {
        let guard = POLICY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_destination_policy(DestinationPolicy { loopback: true });
        Self(guard)
    }
}

impl Drop for PolicyRun {
    fn drop(&mut self) {
        set_destination_policy(DestinationPolicy::default());
    }
}

type Handler = Box<dyn Fn(&str) -> String + Send + 'static>;

/// Serve `handler` on loopback for as many requests as arrive, one connection at
/// a time. Each connection is read to the end of its request head, answered, then
/// drained so the close is a FIN rather than an RST. Complexity: O(request bytes)
/// per connection on one thread.
fn fixture(handler: Handler) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let url = format!("http://{}", listener.local_addr().expect("fixture addr"));
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(mut stream) = connection else { break };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                match stream.read(&mut byte) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => head.push(byte[0]),
                }
            }
            let request = String::from_utf8_lossy(&head).into_owned();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            if stream.write_all(handler(&path).as_bytes()).is_err() {
                continue;
            }
            let _ = stream.flush();
            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
            let mut tail = [0u8; 1024];
            while let Ok(n) = stream.read(&mut tail) {
                if n == 0 {
                    break;
                }
            }
        }
    });
    url
}

fn ok_text(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn redirect_to(location: &str) -> String {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// A head that declares `declared` bytes and then sends nothing — the oversize
/// claim no body ever backs.
fn declared_only(declared: usize) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
    )
}

fn chunked(chunks: &[&str]) -> String {
    let mut out = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    );
    for chunk in chunks {
        out.push_str(&format!("{:x}\r\n{chunk}\r\n", chunk.len()));
    }
    out.push_str("0\r\n\r\n");
    out
}

fn limits(max_body_bytes: usize, stream_body: bool) -> AcquisitionLimits {
    AcquisitionLimits {
        max_body_bytes,
        deadline_ms: 5_000,
        stream_body,
    }
}

fn redirects(max_redirects: u32) -> FetchOptions {
    FetchOptions {
        follow_redirects: true,
        max_redirects,
        ..Default::default()
    }
}

/// The envelope follows a chain to its terminal hop, names every hop, and the
/// terminal URL is the one webfold requested last.
#[tokio::test]
async fn envelope_carries_final_url_and_every_hop() {
    let _run = PolicyRun::fixtures();
    let origin = fixture(Box::new(|path| match path {
        "/start" => redirect_to("/final"),
        _ => ok_text("terminal-bytes"),
    }));

    let envelope = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/start"),
            &redirects(5),
            &limits(4096, false),
        )
        .await
        .expect("a two-hop chain must be acquired");

    assert_eq!(envelope.response.status, 200);
    assert_eq!(envelope.response.body, b"terminal-bytes");
    assert_eq!(envelope.body_bytes, 14);
    assert!(!envelope.streamed, "the buffered route is the default");
    assert_eq!(envelope.requested_url, format!("{origin}/start"));
    assert_eq!(envelope.final_url, format!("{origin}/final"));
    assert_eq!(envelope.hops.len(), 2, "both hops are recorded");
    assert_eq!(envelope.hops[0].status, 302);
    assert_eq!(envelope.hops[0].url, format!("{origin}/start"));
    assert_eq!(envelope.hops[1].status, 200);
    assert_eq!(envelope.hops[1].url, envelope.final_url);
    // The transport reports the URL of the single hop it was asked for, and it
    // agrees with what webfold checked on that hop.
    for hop in &envelope.hops {
        let checked = webfold::fetch::hop_guard::parse_authority(&hop.url)
            .expect("webfold requested a usable URL");
        let observed = webfold::fetch::hop_guard::parse_authority(&hop.transport_url)
            .expect("the transport reported a usable URI");
        assert_eq!(
            observed, checked,
            "the transport must answer the hop webfold checked"
        );
    }
}

/// A body read through the bounded chunk reader arrives whole and in order.
#[tokio::test]
async fn bounded_chunk_reader_reassembles_a_chunked_body() {
    let _run = PolicyRun::fixtures();
    let body = chunked(&["alpha-", "beta-", "gamma"]);
    let origin = fixture(Box::new(move |_| body.clone()));

    let envelope = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/chunked"),
            &redirects(5),
            &limits(64 * 1024, true),
        )
        .await
        .expect("a chunked body under the cap must be acquired");

    assert_eq!(
        envelope.response.body, b"alpha-beta-gamma",
        "three wire chunks must reassemble in order"
    );
    assert_eq!(envelope.body_bytes, 16);
    assert!(envelope.streamed, "the streamed route is recorded as such");
}

/// The streamed route caps memory, not just the returned body: a chunk that would
/// carry the total past the cap is refused mid-read.
#[tokio::test]
async fn oversize_streamed_body_is_refused_mid_read() {
    let _run = PolicyRun::fixtures();
    // A chunked body with no declared length, far larger than the cap.
    let big = "y".repeat(64 * 1024);
    let body = chunked(&[&big, &big, &big, &big]);
    let origin = fixture(Box::new(move |_| body.clone()));

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/flood"),
            &redirects(5),
            &limits(8 * 1024, true),
        )
        .await
        .expect_err("a body past the cap must be refused, not truncated");

    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains(&format!("{}", 8 * 1024)),
        "the refusal must name the cap: got {refused:?}"
    );
}

/// CONTROL: a declared length over the cap is refused from the response head,
/// before the body is read.
#[tokio::test]
async fn oversize_declared_length_is_refused() {
    let _run = PolicyRun::fixtures();
    let origin = fixture(Box::new(|_| declared_only(4 * 1024 * 1024)));

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/huge"),
            &redirects(5),
            &limits(64 * 1024, true),
        )
        .await
        .expect_err("a declared 4 MiB body over a 64 KiB cap must be refused");

    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains("4194304"),
        "the refusal must name the declared length: got {refused:?}"
    );
}

/// The buffered route refuses an over-cap body after `send()` has read it, and only
/// the accumulated check can: a body with no declared length is the case where the
/// response head gives nothing to refuse on. (A declared length is refused earlier
/// by `oversize_declared_length_is_refused`, so a fixture that sets one would leave
/// this control green no matter what the accumulated check did.)
#[tokio::test]
async fn oversize_buffered_body_is_refused() {
    let _run = PolicyRun::fixtures();
    let big = "z".repeat(128 * 1024);
    let body = chunked(&[&big, &big]);
    let origin = fixture(Box::new(move |_| body.clone()));

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/flood"),
            &redirects(5),
            &limits(64 * 1024, false),
        )
        .await
        .expect_err("a 256 KiB undeclared body over a 64 KiB cap must be refused");

    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains(&format!("{}", 256 * 1024)),
        "the refusal must name the byte count: got {refused:?}"
    );
}

/// CONTROL: a redirect loop is refused by name, with the repeated URL and the hop
/// that first requested it.
#[tokio::test]
async fn redirect_loop_is_refused() {
    let _run = PolicyRun::fixtures();
    let origin = fixture(Box::new(|path| match path {
        "/a" => redirect_to("/b"),
        _ => redirect_to("/a"),
    }));

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(&format!("{origin}/a"), &redirects(8), &limits(4096, false))
        .await
        .expect_err("a redirect loop must be refused, not walked to the budget");

    assert!(refused.contains("redirect loop"), "got {refused:?}");
    assert!(
        refused.contains(&format!("{origin}/a")),
        "the refusal must name the URL that repeated: got {refused:?}"
    );
}

/// A chain longer than the acquisition bound is refused before it is walked, even
/// when the caller asks for more hops than the bound allows.
#[tokio::test]
async fn hop_budget_over_the_acquisition_bound_is_refused() {
    let _run = PolicyRun::fixtures();
    let origin = fixture(Box::new(|_| ok_text("never-reached")));

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/start"),
            &redirects(u32::MAX),
            &limits(4096, false),
        )
        .await
        .expect_err("a caller-chosen hop budget over the bound must be refused");

    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains(&webfold::fetch::native::MAX_ACQUISITION_HOPS.to_string()),
        "the refusal must name the bound: got {refused:?}"
    );
}

/// One budget bounds the whole acquisition: a peer that accepts and never answers
/// is refused on time.
#[tokio::test]
async fn deadline_bounds_the_whole_acquisition() {
    let _run = PolicyRun::fixtures();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let url = format!("http://{}", listener.local_addr().expect("fixture addr"));
    std::thread::spawn(move || {
        // Accept, read the head, and answer nothing at all.
        if let Ok((mut stream, _)) = listener.accept() {
            let mut sink = [0u8; 1024];
            let _ = stream.read(&mut sink);
            std::thread::sleep(Duration::from_secs(5));
        }
    });

    let started = Instant::now();
    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{url}/silent"),
            &redirects(5),
            &AcquisitionLimits {
                max_body_bytes: 4096,
                deadline_ms: 400,
                stream_body: false,
            },
        )
        .await
        .expect_err("a silent peer must be refused at the deadline");
    let elapsed = started.elapsed();

    assert!(refused.contains("timeout"), "got {refused:?}");
    assert!(
        refused.contains(&format!("{url}/silent")),
        "got {refused:?}"
    );
    assert!(
        elapsed < Duration::from_millis(3_000),
        "the deadline must fire, not the peer: {elapsed:?}"
    );
}

/// CONTROL: a caller's `Authorization`/`Cookie` are scoped to one origin. A redirect
/// that lands on a DIFFERENT origin is refused by name rather than carrying the
/// credential off-origin, while a same-origin hop keeps it.
///
/// Two loopback listeners on different ports are two different origins, so
/// `/other` here is a real cross-origin hop and not a relabelled same-origin one.
#[tokio::test]
async fn credentials_do_not_cross_to_another_origin() {
    let _run = PolicyRun::fixtures();
    let other = fixture(Box::new(|_| ok_text("other-origin")));
    let landing = other.clone();
    let origin = fixture(Box::new(move |path| match path {
        "/start" => redirect_to(&format!("{landing}/landed")),
        _ => ok_text("same-origin"),
    }));

    let credentials = FetchOptions {
        extra_headers: Some(vec![
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Cookie".to_string(), "session=secret".to_string()),
            ("X-Trace".to_string(), "keep-me".to_string()),
        ]),
        ..redirects(5)
    };

    // Same origin: the caller's own origin keeps its credentials.
    let envelope = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/stay"),
            &credentials,
            &limits(4096, false),
        )
        .await
        .expect("a same-origin hop must keep the caller's credentials");
    assert_eq!(
        envelope.hops[0].credential_origin.as_deref(),
        Some(format!("http://{}", url_authority(&origin)).as_str()),
        "the credential origin is the requested URL's own"
    );
    assert!(
        envelope.hops[0].withheld.is_empty(),
        "a same-origin hop withholds nothing: got {:?}",
        envelope.hops[0].withheld
    );
    assert!(
        envelope.withheld_credentials.is_empty(),
        "no credential is withheld on a same-origin fetch: got {:?}",
        envelope.withheld_credentials
    );

    // Cross origin: the hop is refused, naming the origin the credential belongs to and
    // the one the redirect landed on.
    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire(
            &format!("{origin}/start"),
            &credentials,
            &limits(4096, false),
        )
        .await
        .expect_err("a credential must not cross to another origin");
    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains("credentials belong to"),
        "the refusal must name the origin the credential belongs to: got {refused:?}"
    );
    assert!(
        refused.contains(url_authority(&other)),
        "the refusal must name the origin the redirect landed on: got {refused:?}"
    );

    // Non-vacuity on the other side: the same fetch WITHOUT credentials follows the
    // cross-origin redirect, so the refusal above is the credential scope and not a
    // cross-origin redirect refusal in general.
    let anonymous = redirects(5);
    let envelope = webfold::fetch::native::NativeFetcher::new()
        .acquire(&format!("{origin}/start"), &anonymous, &limits(4096, false))
        .await
        .expect("a cross-origin redirect is fine when no credential is at stake");
    assert_eq!(envelope.response.body, b"other-origin");
    assert_eq!(envelope.hops.len(), 2, "both hops were requested");
    assert!(
        envelope.hops[1].credential_origin.is_none(),
        "with no credential header there is no origin to scope"
    );
}

/// The `host:port` of a fixture URL, so a test can name its origin.
fn url_authority(url: &str) -> &str {
    url.strip_prefix("http://")
        .expect("a fixture URL over http")
}

/// The proxy route cannot check a redirect target per hop, so the envelope
/// refuses it instead of silently taking a route with no per-hop guard.
#[tokio::test]
async fn proxy_route_is_refused_by_the_envelope() {
    let _run = PolicyRun::fixtures();
    let options = FetchOptions {
        proxy: Some("http://127.0.0.1:9".to_string()),
        ..redirects(5)
    };

    let refused = webfold::fetch::native::NativeFetcher::new()
        .acquire("http://127.0.0.1:9/x", &options, &limits(4096, false))
        .await
        .expect_err("the proxy route must be refused by the envelope");

    assert!(refused.contains("refused"), "got {refused:?}");
}

/// The proxy route forwards no caller header — `proxy_fetch` builds its curl argv
/// from `-A` and the URL alone — so a caller-supplied credential has no hop scope to
/// enforce there and would be dropped silently. `fetch_inner` refuses it by name
/// before curl is spawned; the identical proxy route without a credential still
/// reaches the proxy, so the refusal is the credential and not the route.
#[tokio::test]
async fn proxy_route_refuses_a_caller_credential_rather_than_dropping_it() {
    let _run = PolicyRun::fixtures();
    // A live listener stands in for the proxy and counts the transfers that reach
    // it, so "curl was never spawned" is an observed fact rather than an inference.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture proxy");
    let proxy = format!("http://{}", listener.local_addr().expect("proxy addr"));
    let arrived = Arc::new(Mutex::new(0usize));
    let counter = arrived.clone();
    std::thread::spawn(move || {
        listener
            .set_nonblocking(true)
            .expect("fixture proxy is pollable");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    *counter.lock().unwrap() += 1;
                    let _ = stream.set_nonblocking(false);
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                        match stream.read(&mut byte) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => head.push(byte[0]),
                        }
                    }
                    let _ = stream.write_all(ok_text("proxy-answer").as_bytes());
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() > deadline {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return,
            }
        }
    });

    let target = "http://127.0.0.1:9/x";
    let fetcher = webfold::fetch::native::NativeFetcher::new();

    // Non-vacuity: with no credential, this same proxy route does reach curl.
    let anonymous = FetchOptions {
        proxy: Some(proxy.clone()),
        ..redirects(5)
    };
    let fetched = fetcher
        .fetch_with_metadata(target, &anonymous)
        .await
        .expect("the proxy route itself is supported without a caller credential");
    assert_eq!(fetched.response.body, b"proxy-answer");
    assert_eq!(*arrived.lock().unwrap(), 1, "curl made the transfer");

    // With a caller credential, the route refuses before curl is spawned.
    let credentialed = FetchOptions {
        proxy: Some(proxy.clone()),
        extra_headers: Some(vec![
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Cookie".to_string(), "session=secret".to_string()),
            ("X-Trace".to_string(), "keep-me".to_string()),
        ]),
        ..redirects(5)
    };
    let refused = match fetcher.fetch_with_metadata(target, &credentialed).await {
        Err(refused) => refused,
        Ok(_) => panic!(
            "the proxy route must refuse a caller credential rather than dropping it silently"
        ),
    };
    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains("authorization"),
        "the refusal must name the credential field: got {refused:?}"
    );
    assert!(
        refused.contains("cookie"),
        "the refusal must name every credential field: got {refused:?}"
    );
    // No second transfer reached the proxy: curl never ran.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        *arrived.lock().unwrap(),
        1,
        "the credential refusal must fire before curl is spawned"
    );
}
