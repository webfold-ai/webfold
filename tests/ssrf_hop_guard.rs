//! Controls for the per-hop destination guard (repair ledger APP-SSRF-01/02).
//!
//! Threat model: webfold is a hosted crawler serving UNTRUSTED clients, so the
//! caller-supplied URL is checked exactly like a remote-supplied one. The operator
//! may widen the permitted destination classes in process (`DestinationPolicy`);
//! nothing a request carries can.
//!
//! Each end-to-end test drives the real request path with a real loopback listener
//! and asserts the destination is refused *before* the listener for that hop is
//! reached.

use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener};
use webfold::fetch::hop_guard::{
    address_is_public, check_url_permitted, destination_policy, parse_authority, DestinationPolicy,
};

/// The operator's default: public addresses only. Loopback is NOT permitted until
/// [`DestinationPolicy`] says so.
fn strict() -> DestinationPolicy {
    DestinationPolicy::default()
}

/// A test run's operator authorising its own loopback fixture servers.
fn fixture_loopback() -> DestinationPolicy {
    DestinationPolicy { loopback: true }
}

static POLICY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serialises the tests that read the PROCESS-WIDE policy through the real request
/// path: one at a time, each leaving the strict default behind. Complexity: O(1).
struct PolicyRun {
    _guard: std::sync::MutexGuard<'static, ()>,
}
impl PolicyRun {
    fn with(policy: DestinationPolicy) -> Self {
        let guard = POLICY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        webfold::fetch::hop_guard::set_destination_policy(policy);
        Self { _guard: guard }
    }
}
impl Drop for PolicyRun {
    fn drop(&mut self) {
        webfold::fetch::hop_guard::set_destination_policy(DestinationPolicy::default());
    }
}

/// Write `response` and then drain the socket, so closing it sends FIN rather than
/// RST: a server that drops a socket with unread request bytes in its receive queue
/// makes the client see "connection reset" instead of the status line, which is a
/// flaky fixture, not a refusal. Complexity: O(request bytes) in one thread.
fn respond(stream: &mut std::net::TcpStream, response: &str) {
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(250)));
    let mut tail = [0u8; 1024];
    while let Ok(n) = stream.read(&mut tail) {
        if n == 0 {
            break;
        }
    }
}

/// Answer exactly one request on a loopback listener with `body`, then stop.
/// Returns `http://127.0.0.1:<port>`.
fn fixture_once(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let url = format!("http://{}", listener.local_addr().expect("fixture addr"));
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut sink = [0u8; 512];
        let _ = stream.read(&mut sink);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        respond(&mut stream, &format!("{head}{body}"));
    });
    url
}

/// Answer exactly one request with a 302 to `location`, then stop.
fn fixture_redirect(location: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture listener");
    let url = format!("http://{}", listener.local_addr().expect("fixture addr"));
    let location = location.to_string();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut sink = [0u8; 512];
        let _ = stream.read(&mut sink);
        respond(
            &mut stream,
            &format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
    });
    url
}

/// Parse and address predicates are pure and cover every class named in the guard's
/// contract, including the IPv6 forms a v4-only check misses.
#[test]
fn address_predicate_refuses_every_documented_class() {
    for literal in [
        "127.0.0.1",
        "127.53.1.9",
        "10.0.0.5",
        "172.16.0.1",
        "172.31.255.254",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "198.18.0.1",
        "192.0.2.1",
        "203.0.113.9",
        "::1",
        "fc00::1",
        "fe80::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
        "2002:7f00:0001::1",
    ] {
        let ip: IpAddr = literal.parse().expect("literal parses");
        assert!(
            !address_is_public(ip),
            "{literal} must not be a permitted destination"
        );
    }
    for literal in [
        "8.8.8.8",
        "93.184.216.34",
        "172.15.0.1",
        "172.32.0.1",
        "2606:2800:220:1::",
    ] {
        let ip: IpAddr = literal.parse().expect("literal parses");
        assert!(address_is_public(ip), "{literal} is public");
    }
}

/// The scheme and authority half of the check.
#[test]
fn scheme_and_authority_are_parsed_or_refused() {
    assert_eq!(
        parse_authority("https://Example.COM:8443/a?b#c").unwrap(),
        ("https".into(), "example.com".into(), 8443)
    );
    assert_eq!(
        parse_authority("http://example.com").unwrap(),
        ("http".into(), "example.com".into(), 80)
    );
    for url in [
        "file:///etc/passwd",
        "data:text/html,<b>x",
        "blob:https://example.com/x",
        "javascript:alert(1)",
        "https://user:pass@example.com/",
        "https://example.com:99999/",
        "http://",
    ] {
        assert!(
            parse_authority(url).is_err(),
            "{url} must fail the authority check"
        );
    }
}

/// HOP 0 IS CHECKED. Under the untrusted-caller model the caller's own URL is
/// attacker-controlled, so `check_url` refuses loopback for it under the default
/// policy. This is the property the fixture-server tests depend on, and the
/// per-hop loop must not relax it.
#[test]
fn caller_supplied_url_is_checked_at_hop_zero() {
    let refused = check_url_permitted("http://127.0.0.1:9/", strict()).expect_err("hop 0 refused");
    assert!(refused.contains("non-public"), "got {refused:?}");

    let refused = check_url_permitted("http://169.254.169.254/latest/meta-data/", strict())
        .expect_err("metadata at hop 0");
    assert!(refused.contains("non-public"), "got {refused:?}");

    let refused =
        check_url_permitted("http://[::1]:9/", strict()).expect_err("IPv6 loopback at hop 0");
    assert!(refused.contains("non-public"), "got {refused:?}");
}

/// The operator's policy only ADDS the loopback class; every other refused class
/// stays refused, and syntax is enforced either way.
#[test]
fn operator_policy_adds_only_the_loopback_class() {
    let url = format!("{}/", fixture_once("<urlset/>"));
    assert!(
        check_url_permitted(&url, fixture_loopback()).is_ok(),
        "the operator authorised loopback for its own fixture"
    );
    assert!(
        check_url_permitted(&url, strict()).is_err(),
        "the default policy still refuses it"
    );
    for refused in [
        "http://169.254.169.254/latest/meta-data/",
        "http://10.0.0.5/",
        "http://[fe80::1]/",
    ] {
        assert!(
            check_url_permitted(refused, fixture_loopback()).is_err(),
            "{refused} must stay refused even with the loopback class authorised"
        );
    }
    // Syntax is not a policy decision: userinfo and non-http schemes are refused
    // under the widened policy too.
    for refused in ["https://user:pass@127.0.0.1/", "file:///etc/passwd"] {
        assert!(
            check_url_permitted(refused, fixture_loopback()).is_err(),
            "{refused} must fail the authority check under any policy"
        );
    }
}

/// CONTROL: a request cannot reach the authorization decision. An env override and a
/// flag-shaped URL field leave the process policy byte-identical, and the guard
/// still refuses what the operator did not authorise.
#[test]
fn request_cannot_widen_the_destination_policy() {
    let _run = PolicyRun::with(strict());
    let before = destination_policy();
    assert_eq!(
        before,
        strict(),
        "the default policy authorises nothing extra"
    );

    std::env::set_var("WEBFOLD_DESTINATION_POLICY", "loopback=true");
    std::env::set_var("WEBFOLD_SSRF_ALLOW_LOOPBACK", "1");
    let flag_shaped = "http://127.0.0.1:9/?webfold_allow_loopback=1&ssrf_bypass=true";
    let _ = check_url_permitted(flag_shaped, destination_policy());
    std::env::remove_var("WEBFOLD_DESTINATION_POLICY");
    std::env::remove_var("WEBFOLD_SSRF_ALLOW_LOOPBACK");

    assert_eq!(
        destination_policy(),
        before,
        "no environment variable or URL field may reach the policy"
    );
    assert!(
        check_url_permitted("http://127.0.0.1:9/", destination_policy()).is_err(),
        "loopback is still refused after the override attempt"
    );

    // And the only writer is the Rust function: an operator call widens it.
    webfold::fetch::hop_guard::set_destination_policy(fixture_loopback());
    assert_eq!(destination_policy(), fixture_loopback());
    webfold::fetch::hop_guard::set_destination_policy(strict());
}

/// CONTROL (redirect): hop 0 is authorised as a fixture, so the request is made; the
/// remote-chosen `Location` targets the cloud metadata address and is refused before
/// any second socket is opened.
#[cfg(feature = "native")]
#[tokio::test]
async fn redirect_to_a_non_public_address_is_refused() {
    use webfold::fetch::FetchBackend;
    let _run = PolicyRun::with(fixture_loopback());
    let origin = fixture_redirect("http://169.254.169.254/latest/meta-data/");
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let options = webfold::fetch::FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms: 2_000,
        ..Default::default()
    };
    let refused = fetcher
        .fetch_with_metadata(&format!("{origin}/start"), &options)
        .await
        .expect_err("a redirect to link-local metadata must be refused");
    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains("169.254.169.254"),
        "the refusal must name the redirect TARGET, not hop 0: got {refused:?}"
    );
}

/// CONTROL (sitemap): a `<loc>` discovered inside a served sitemap index is
/// remote-controlled, so it gets the full guard even though the root index was
/// permitted.
#[test]
fn sitemap_child_resolving_to_a_non_public_address_is_refused() {
    let _run = PolicyRun::with(fixture_loopback());
    let index = r#"<?xml version="1.0"?><sitemapindex><sitemap><loc>http://169.254.169.254/sitemap.xml</loc></sitemap></sitemapindex>"#;
    let origin = fixture_once(index);
    let refused = webfold::sitemap::fetch_sitemap(&format!("{origin}/sitemap.xml"))
        .expect_err("a discovered non-public child must be refused");
    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(refused.contains("169.254.169.254"), "got {refused:?}");
}

/// A caller-supplied `file://` index may be read, but its contents inherit no
/// authority: a discovered `file://` child is refused, and so is a non-http scheme.
#[test]
fn discovered_file_sitemap_is_refused_even_when_the_root_index_is_a_file() {
    let dir = std::env::temp_dir().join(format!("webfold-sitemap-guard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let index = dir.join("sitemap.xml");
    std::fs::write(
        &index,
        r#"<?xml version="1.0"?><sitemapindex><sitemap><loc>file:///etc/passwd</loc></sitemap></sitemapindex>"#,
    )
    .expect("write index");
    let refused = webfold::sitemap::fetch_sitemap(&format!("file://{}", index.display()))
        .expect_err("a discovered file:// child must be refused");
    assert!(refused.contains("refused"), "got {refused:?}");

    // …and the root index's own read is the documented affordance, unchanged.
    let entries = webfold::sitemap::fetch_sitemap(&format!("file://{}", index.display()))
        .expect_err("still refused");
    assert!(entries.contains("file:///etc/passwd"), "got {entries:?}");

    let refused = webfold::sitemap::fetch_sitemap("ftp://example.com/sitemap.xml");
    match refused {
        Err(message) => assert!(
            message.contains("refused"),
            "expected an explicit refusal, got {message:?}"
        ),
        Ok(entries) => panic!(
            "a non-http scheme produced {} entries instead of a refusal",
            entries.len()
        ),
    }
    std::fs::remove_dir_all(&dir).ok();
}
