#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The HTTP egress policy, offline: parsing, the allow-list, the SSRF rules on every resolved
//! address, the single resolution that defeats rebinding, redirects, and the caps. The network is
//! replaced by a recording connector, so each refusal is shown to happen before any connection.

use computer_exec::wasm::egress::*;
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Recorder {
    seen: Mutex<Vec<(SocketAddr, String, bool)>>,
    reply: Vec<u8>,
}

impl Connector for Recorder {
    fn exchange(&self, t: &Target, _req: &[u8], _l: &FetchLimits) -> io::Result<Vec<u8>> {
        self.seen
            .lock()
            .unwrap()
            .push((t.addr, t.host.clone(), t.tls));
        Ok(self.reply.clone())
    }
}

struct CountingResolver {
    answers: Vec<IpAddr>,
    calls: Mutex<usize>,
}

impl Resolver for CountingResolver {
    fn resolve(&self, _host: &str) -> io::Result<Vec<IpAddr>> {
        *self.calls.lock().unwrap() += 1;
        Ok(self.answers.clone())
    }
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

fn svc(answers: &[&str], reply: &[u8]) -> (Egress, Arc<Recorder>, Arc<CountingResolver>) {
    let policy = EgressPolicy::new(vec![
        HostRule::new("api.example.com", &[80, 443]).unwrap(),
        HostRule::new("cdn.example.org", &[443]).unwrap(),
    ])
    .unwrap();
    let rec = Arc::new(Recorder {
        seen: Mutex::new(vec![]),
        reply: reply.to_vec(),
    });
    let res = Arc::new(CountingResolver {
        answers: answers.iter().map(|a| ip(a)).collect(),
        calls: Mutex::new(0),
    });
    let e = Egress::new(
        policy,
        res.clone(),
        rec.clone(),
        FetchLimits {
            timeout: Duration::from_secs(2),
            max_body: 1024,
        },
    );
    (e, rec, res)
}

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi";

#[test]
fn an_allowed_name_on_an_allowed_port_is_fetched_at_its_checked_address() {
    let (e, rec, res) = svc(&["93.184.216.34"], OK);
    let f = e.fetch("http://api.example.com/v1/x?q=1").unwrap();
    assert_eq!(
        f,
        Fetched {
            status: 200,
            body: b"hi".to_vec()
        }
    );
    assert_eq!(*res.calls.lock().unwrap(), 1, "resolved more than once");
    let seen = rec.seen.lock().unwrap();
    assert_eq!(
        seen[0].0,
        "93.184.216.34:80".parse().unwrap(),
        "connected to a different address"
    );
    assert!(!seen[0].2);
}

#[test]
fn https_is_connected_with_tls_and_the_name_for_verification() {
    let (e, rec, _) = svc(&["93.184.216.34"], OK);
    e.fetch("https://cdn.example.org/a.js").unwrap();
    let seen = rec.seen.lock().unwrap();
    assert_eq!(seen[0].1, "cdn.example.org");
    assert!(seen[0].2);
    assert_eq!(seen[0].0.port(), 443);
}

#[test]
fn a_name_not_on_the_list_is_refused_without_resolving_it() {
    let (e, rec, res) = svc(&["93.184.216.34"], OK);
    assert_eq!(
        e.fetch("http://evil.example.net/").unwrap_err(),
        FetchError::Denied("not on the allow-list")
    );
    assert_eq!(*res.calls.lock().unwrap(), 0);
    assert!(rec.seen.lock().unwrap().is_empty());
}

#[test]
fn an_allowed_name_on_an_unlisted_port_is_refused() {
    let (e, _, _) = svc(&["93.184.216.34"], OK);
    assert!(matches!(
        e.fetch("http://cdn.example.org:80/"),
        Err(FetchError::Denied(_))
    ));
    assert!(matches!(
        e.fetch("http://api.example.com:8080/"),
        Err(FetchError::Denied(_))
    ));
}

#[test]
fn a_name_that_resolves_to_loopback_private_metadata_or_mapped_private_space_is_refused() {
    for bad in [
        "127.0.0.1",
        "10.1.2.3",
        "172.20.0.9",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.1.1",
        "0.0.0.0",
        "224.0.0.1",
        "::1",
        "fe80::1",
        "fc00::5",
        "::ffff:10.0.0.5",
        "::ffff:127.0.0.1",
        "2002:0a00:0001::1",
        "2001:db8::1",
        "::",
    ] {
        let (e, rec, _) = svc(&[bad], OK);
        assert_eq!(
            e.fetch("http://api.example.com/").unwrap_err(),
            FetchError::Denied("resolves to reserved or private space"),
            "{bad}"
        );
        assert!(rec.seen.lock().unwrap().is_empty(), "connected to {bad}");
    }
}

#[test]
fn one_private_answer_among_public_ones_refuses_the_whole_request() {
    let (e, rec, _) = svc(&["93.184.216.34", "10.0.0.7"], OK);
    assert!(e.fetch("http://api.example.com/").is_err());
    assert!(rec.seen.lock().unwrap().is_empty());
}

#[test]
fn an_ipv6_public_address_is_allowed_by_the_policy() {
    let (e, rec, _) = svc(&["2606:4700:4700::1111"], OK);
    e.fetch("http://api.example.com/").unwrap();
    assert_eq!(
        rec.seen.lock().unwrap()[0].0.ip(),
        ip("2606:4700:4700::1111")
    );
}

#[test]
fn numeric_and_ip_literal_hosts_never_reach_the_resolver() {
    let (e, rec, res) = svc(&["93.184.216.34"], OK);
    for url in [
        "http://127.0.0.1/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://0x7f.0.0.1/",
        "http://127.1/",
        "http://017700000001/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://2130706433.example.com/",
        "http://api.example.com.127.0.0.1.nip.io/",
    ] {
        assert!(e.fetch(url).is_err(), "{url}");
    }
    assert_eq!(
        *res.calls.lock().unwrap(),
        0,
        "a numeric host reached the resolver"
    );
    assert!(rec.seen.lock().unwrap().is_empty());
}

#[test]
fn userinfo_tricks_crlf_and_odd_schemes_are_refused() {
    let (e, _, _) = svc(&["93.184.216.34"], OK);
    for url in [
        "http://api.example.com@127.0.0.1/",
        "http://api.example.com:80@127.0.0.1/",
        "http://api.example.com/\r\nHost: evil",
        "http://api.example.com/ x",
        "http://api.example.com/\0",
        "file:///etc/passwd",
        "gopher://api.example.com:70/",
        "ftp://api.example.com/",
        "http://api.example.com:0/",
        "http://api.example.com:99999/",
        "http://",
        "api.example.com/",
    ] {
        assert!(e.fetch(url).is_err(), "{url:?}");
    }
    let long = format!("http://api.example.com/{}", "a".repeat(3000));
    assert!(e.fetch(&long).is_err());
}

#[test]
fn a_redirect_is_returned_to_the_guest_and_never_followed() {
    let (e, rec, _) = svc(
        &["93.184.216.34"],
        b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/admin\r\nContent-Length: 0\r\n\r\n",
    );
    let f = e.fetch("http://api.example.com/").unwrap();
    assert_eq!(f.status, 302);
    assert_eq!(rec.seen.lock().unwrap().len(), 1, "a redirect was followed");
}

#[test]
fn chunked_bodies_and_oversized_bodies_are_refused_as_upstream_errors() {
    let (e, _, _) = svc(
        &["93.184.216.34"],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
    );
    assert!(matches!(
        e.fetch("http://api.example.com/"),
        Err(FetchError::Upstream(_))
    ));
    let mut big = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    big.extend(std::iter::repeat_n(b'x', 2000));
    let (e, _, _) = svc(&["93.184.216.34"], &big);
    assert!(matches!(
        e.fetch("http://api.example.com/"),
        Err(FetchError::Upstream(_))
    ));
}

#[test]
fn garbage_is_not_an_http_response() {
    for raw in [
        &b""[..],
        b"SSH-2.0-OpenSSH\r\n\r\n",
        b"HTTP/2 200\r\n\r\n",
        b"HTTP/1.1 999 X\r\n\r\n",
        b"HTTP/1.1 200 OK\r\n",
    ] {
        let (e, _, _) = svc(&["93.184.216.34"], raw);
        assert!(
            matches!(
                e.fetch("http://api.example.com/"),
                Err(FetchError::Upstream(_))
            ),
            "{raw:?}"
        );
    }
}

#[test]
fn a_dns_failure_is_reported_as_dns() {
    struct Nope;
    impl Resolver for Nope {
        fn resolve(&self, _: &str) -> io::Result<Vec<IpAddr>> {
            Err(io::Error::new(io::ErrorKind::NotFound, "nxdomain"))
        }
    }
    let policy = EgressPolicy::new(vec![HostRule::new("api.example.com", &[80]).unwrap()]).unwrap();
    let e = Egress::new(
        policy,
        Arc::new(Nope),
        Arc::new(Recorder {
            seen: Mutex::new(vec![]),
            reply: vec![],
        }),
        FetchLimits::default(),
    );
    assert!(matches!(
        e.fetch("http://api.example.com/"),
        Err(FetchError::Dns(_))
    ));
}

#[test]
fn the_guest_visible_codes_are_negative_and_distinct() {
    assert_eq!(FetchError::Denied("x").code(), -1);
    assert_eq!(FetchError::Dns("x".into()).code(), -2);
    assert_eq!(FetchError::Upstream("x".into()).code(), -3);
}

#[test]
fn the_policy_rejects_unsafe_rules_at_construction() {
    for (h, ports) in [
        ("*.example.com", vec![443]),
        (".example.com", vec![443]),
        ("localhost", vec![80]),
        ("db.internal", vec![80]),
        ("host.corp", vec![80]),
        ("93.184.216.34", vec![80]),
        ("example", vec![80]),
        ("example.com", vec![]),
        ("example.com", vec![0]),
        ("example.com", vec![1; 17]),
        ("bad_label.example.com", vec![80]),
        ("-x.example.com", vec![80]),
    ] {
        assert!(HostRule::new(h, &ports).is_err(), "{h} {ports:?}");
    }
    let too_many: Vec<HostRule> = (0..65)
        .map(|i| HostRule::new(&format!("h{i}.example.com"), &[443]).unwrap())
        .collect();
    assert!(EgressPolicy::new(too_many).is_err());
}

#[test]
fn an_empty_policy_allows_nothing() {
    assert!(!EgressPolicy::default().allows("api.example.com", 443));
}

#[test]
fn the_real_connector_enforces_its_time_cap_on_a_silent_peer() {
    use std::net::TcpListener;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        std::thread::sleep(Duration::from_secs(3));
        drop(s);
    });
    let t = std::time::Instant::now();
    let target = Target {
        addr,
        host: "localhost".into(),
        tls: false,
    };
    let lim = FetchLimits {
        timeout: Duration::from_millis(300),
        max_body: 1024,
    };
    let r = TcpConnector.exchange(&target, b"GET / HTTP/1.1\r\n\r\n", &lim);
    assert!(r.is_err());
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    h.join().unwrap();
}

#[test]
fn the_real_connector_refuses_a_body_past_its_cap() {
    use std::io::Write;
    use std::net::TcpListener;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.write_all(&vec![b'a'; 200 * 1024]);
    });
    let target = Target {
        addr,
        host: "localhost".into(),
        tls: false,
    };
    let lim = FetchLimits {
        timeout: Duration::from_secs(5),
        max_body: 1024,
    };
    assert!(TcpConnector
        .exchange(&target, b"GET / HTTP/1.1\r\n\r\n", &lim)
        .is_err());
    h.join().unwrap();
}

#[test]
fn a_static_resolver_answers_only_what_it_was_given() {
    let mut m = HashMap::new();
    m.insert("a.example.com".to_string(), vec![ip("93.184.216.34")]);
    let r = StaticResolver(m);
    assert!(r.resolve("a.example.com").is_ok());
    assert!(r.resolve("b.example.com").is_err());
}
