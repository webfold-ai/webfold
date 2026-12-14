use super::*;

#[test]
fn peer_ranges_match_ips_and_cidrs() {
    let loopback = PeerRange::parse("127.0.0.0/8").unwrap();
    assert!(loopback.contains("127.0.0.1".parse().unwrap()));
    assert!(loopback.contains("::ffff:127.0.0.1".parse().unwrap()));
    assert!(!loopback.contains("128.0.0.1".parse().unwrap()));
    let one = PeerRange::parse("172.17.0.2").unwrap();
    assert!(one.contains("172.17.0.2".parse().unwrap()));
    assert!(!one.contains("172.17.0.3".parse().unwrap()));
    let bridge = PeerRange::parse("172.17.0.0/16").unwrap();
    assert!(bridge.contains("172.17.200.9".parse().unwrap()));
    assert!(!bridge.contains("172.18.0.1".parse().unwrap()));
    let v6 = PeerRange::parse("fd00::/8").unwrap();
    assert!(v6.contains("fd12::1".parse().unwrap()));
    assert!(!v6.contains("fe80::1".parse().unwrap()));
    let all = PeerRange::parse("0.0.0.0/0").unwrap();
    assert!(all.contains("8.8.8.8".parse().unwrap()));
    assert!(
        !all.contains("::1".parse().unwrap()),
        "families never cross"
    );
    for bad in ["", "nope", "1.2.3.4/33", "::1/129", "1.2.3.4/x"] {
        assert!(PeerRange::parse(bad).is_err(), "{bad:?}");
    }
}

#[tokio::test]
async fn websocket_endpoints_pass_through_and_tls_is_refused() {
    let (ws, host, port) = browser_endpoint("ws://10.0.0.5:9222/devtools/browser/abc")
        .await
        .unwrap();
    assert_eq!(
        (ws.as_str(), host.as_str(), port),
        ("ws://10.0.0.5:9222/devtools/browser/abc", "10.0.0.5", 9222)
    );
    for bad in [
        "wss://chrome.example/devtools/browser/abc",
        "https://chrome.example:9222",
        "tcp://127.0.0.1:9222",
        "ws://",
        "ws://127.0.0.1:9222/ with space",
    ] {
        assert!(browser_endpoint(bad).await.is_err(), "{bad:?}");
    }
}

#[tokio::test]
async fn http_endpoints_are_discovered_and_the_dialled_authority_wins() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut request = vec![0u8; 4096];
        let n = s.read(&mut request).await.unwrap();
        let request = String::from_utf8_lossy(&request[..n]).to_string();
        // The browser reports an address that is only meaningful inside its own container.
        let body = r#"{"Browser":"Chrome/1","webSocketDebuggerUrl":"ws://localhost:9222/devtools/browser/abc-123"}"#;
        s.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        request
    });
    let (ws, host, found_port) = browser_endpoint(&format!("http://127.0.0.1:{port}"))
        .await
        .unwrap();
    assert_eq!(
        ws,
        format!("ws://127.0.0.1:{port}/devtools/browser/abc-123")
    );
    assert_eq!((host.as_str(), found_port), ("127.0.0.1", port));
    let request = server.await.unwrap();
    assert!(
        request.starts_with("GET /json/version HTTP/1.1\r\n"),
        "{request}"
    );
}

#[tokio::test]
async fn discovery_failures_are_explicit() {
    // Wrong answer shape: not a DevTools endpoint.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = s.read(&mut buf).await;
        let _ = s
            .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n")
            .await;
    });
    let error = browser_endpoint(&format!("http://127.0.0.1:{port}"))
        .await
        .unwrap_err();
    assert!(error.contains("500"), "{error}");
    // Nothing listening.
    let error = browser_endpoint("http://127.0.0.1:1").await.unwrap_err();
    assert!(error.contains("browser endpoint"), "{error}");
}

#[tokio::test]
async fn the_proxy_serves_only_listed_clients() {
    let progress = Arc::new(Mutex::new(String::new()));
    let proxy = Proxy::start(
        false,
        Duration::from_secs(5),
        progress,
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        vec![PeerRange::parse("203.0.113.9").unwrap()],
    )
    .await
    .unwrap();
    // This client is loopback, which is not on the list: it is dropped, not relayed.
    let mut client = TcpStream::connect(proxy.address).await.unwrap();
    let _ = client
        .write_all(b"GET http://93.184.216.34/ HTTP/1.1\r\nHost: x\r\n\r\n")
        .await;
    let mut reply = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), client.read_to_end(&mut reply))
        .await
        .expect("a refused client is closed promptly");
    assert!(reply.is_empty(), "nothing is relayed to an unlisted client");
    assert!(proxy
        .blockers
        .lock()
        .unwrap()
        .iter()
        .any(|b| b == "proxy refused client 127.0.0.1"));
}
