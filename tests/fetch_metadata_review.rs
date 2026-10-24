#![cfg(feature = "native")]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use webfold::fetch::{FetchBackend, FetchOptions};

const BODY: &[u8] = b"binary\0\xff\nwebfold-effective-uri:body-content\n";

struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Server {
    /// Binds a loopback fixture listener and, as the operator of this test run,
    /// authorises the loopback destination class for the process. This is the
    /// server-side authorization the untrusted-caller guard requires: it is set
    /// from test setup, in process, by a Rust call — no request field, CLI flag or
    /// environment variable reaches it, and `hop_guard`'s default (loopback
    /// refused) is what production runs with.
    fn start(handler: impl Fn(TcpStream) + Send + Sync + 'static) -> Self {
        webfold::fetch::hop_guard::set_destination_policy(
            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let handler = Arc::new(handler);
        let worker = std::thread::spawn(move || {
            let mut children = Vec::new();
            while !stopping.load(Ordering::Relaxed) && children.len() < 32 {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        stream
                            .set_write_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let handle = handler.clone();
                        children.push(std::thread::spawn(move || handle(stream)));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("fixture listener: {error}"),
                }
            }
            for child in children {
                child.join().unwrap();
            }
        });
        Self {
            address,
            stop,
            worker: Some(worker),
        }
    }
    fn url(&self) -> String {
        format!("http://{}", self.address)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn headers(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while bytes.len() < 16_384 && !bytes.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            break;
        }
        bytes.push(byte[0]);
    }
    bytes
}
fn origin() -> (Server, Arc<Mutex<Vec<String>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = requests.clone();
    let server = Server::start(move |mut stream| {
        let bytes = headers(&mut stream);
        let request = String::from_utf8_lossy(&bytes);
        let path = request.split_whitespace().nth(1).unwrap_or("");
        observed.lock().unwrap().push(path.to_string());
        let (status, location) = match path {
            "/start" => (302, Some("/middle")),
            "/middle" => (307, Some("/final?sort=1")),
            "/failure" => (404, None),
            _ => (201, None),
        };
        let location = location
            .map(|s| format!("Location: {s}\r\n"))
            .unwrap_or_default();
        let head = format!(
            "HTTP/1.1 {status} Fixture\r\n{location}Content-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            BODY.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(BODY).unwrap();
    });
    (server, requests)
}
fn options(follow_redirects: bool) -> FetchOptions {
    FetchOptions {
        follow_redirects,
        max_redirects: 10,
        timeout_ms: 2_000,
        ..Default::default()
    }
}

#[tokio::test]
async fn direct_metadata_records_terminal_uri_and_exact_binary_body() {
    let (site, requests) = origin();
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let url = format!("{}/start", site.url());
    let result = fetcher
        .fetch_with_metadata(&url, &options(true))
        .await
        .unwrap();
    assert_eq!(
        result.effective_url,
        Some(format!("{}/final?sort=1", site.url())),
        "metadata must follow the actual response URI, not the original request"
    );
    assert_eq!(result.response.status, 201);
    assert_eq!(result.response.body, BODY);
    assert!(result
        .response
        .headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v == "application/octet-stream"));
    assert_eq!(
        *requests.lock().unwrap(),
        ["/start", "/middle", "/final?sort=1"]
    );
}

#[tokio::test]
async fn no_follow_metadata_retains_actual_redirect_response() {
    let (site, requests) = origin();
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let url = format!("{}/start", site.url());
    let result = fetcher
        .fetch_with_metadata(&url, &options(false))
        .await
        .unwrap();
    assert_eq!(result.effective_url, Some(url));
    assert_eq!(result.response.status, 302);
    assert_eq!(result.response.body, BODY);
    assert_eq!(*requests.lock().unwrap(), ["/start"]);
}

#[tokio::test]
async fn arc_backend_forwards_actual_metadata_and_legacy_body_stays_exact() {
    let (site, _) = origin();
    let fetcher: Arc<dyn FetchBackend> = Arc::new(webfold::fetch::native::NativeFetcher::new());
    let url = format!("{}/start", site.url());
    let traced = fetcher
        .fetch_with_metadata(&url, &options(true))
        .await
        .unwrap();
    assert_eq!(
        traced.effective_url,
        Some(format!("{}/final?sort=1", site.url())),
        "Arc delegation must not erase observed metadata"
    );
    let legacy = fetcher.fetch(&url, &options(true)).await.unwrap();
    assert_eq!(legacy.status, traced.response.status);
    assert_eq!(legacy.body, traced.response.body);
}

#[tokio::test]
async fn proxy_metadata_uses_same_curl_transfer_without_corrupting_body() {
    let (site, requests) = origin();
    let upstream = site.address;
    // The origin authority is the fixture listener's own loopback address, not a
    // reserved `.invalid` name: `hop_guard::check_url` resolves the caller's URL and
    // refuses a name that does not resolve, so a placeholder host never reaches the
    // proxy branch at all. `Server::start` authorised the loopback destination class
    // in-process, so this literal is permitted, and the origin still travels through
    // the local proxy as a separate authority on a separate port.
    let authority = format!("127.0.0.1:{}", upstream.port());
    let prefix = format!("http://{authority}");
    let forwarded = Arc::new(Mutex::new(Vec::new()));
    let observed = forwarded.clone();
    let proxy_prefix = prefix.clone();
    let proxy = Server::start(move |mut client| {
        let raw = headers(&mut client);
        let request = String::from_utf8(raw).unwrap();
        let (line, rest) = request.split_once("\r\n").unwrap();
        let mut words = line.split_whitespace();
        let method = words.next().unwrap();
        let target = words.next().unwrap();
        let path = target
            .strip_prefix(&proxy_prefix)
            .expect("fixture proxy accepts only its declared origin");
        observed.lock().unwrap().push(target.to_string());
        let mut socket = TcpStream::connect_timeout(&upstream, Duration::from_secs(2)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        socket
            .write_all(format!("{method} {path} HTTP/1.1\r\n{rest}").as_bytes())
            .unwrap();
        let mut response = Vec::new();
        socket.take(65_536).read_to_end(&mut response).unwrap();
        client.write_all(&response).unwrap();
    });
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let settings = FetchOptions {
        proxy: Some(proxy.url()),
        user_agent: Some("fixture-agent/1".into()),
        ..options(false)
    };
    let url = format!("{prefix}/plain");
    let traced = fetcher.fetch_with_metadata(&url, &settings).await.unwrap();
    assert_eq!(
        traced.effective_url,
        Some(url.clone()),
        "curl must report the URI of the transfer it actually made"
    );
    assert_eq!(
        traced.response.body, BODY,
        "metadata must never be appended to stdout body"
    );
    // The proxy route reports the origin's own status (curl's `%{http_code}`; the fixture
    // answers 201 for /plain), not a synthetic 200. It still carries no headers.
    assert_eq!(traced.response.status, 201);
    assert!(traced.response.headers.is_empty());
    assert_eq!(*requests.lock().unwrap(), ["/plain"]);
    assert_eq!(
        forwarded.lock().unwrap().len(),
        1,
        "the actual local proxy must carry the transfer"
    );
    // The proxy route spawns curl without `--location` and cannot check a redirect
    // target per hop, so a 3xx is refused rather than followed or reported as 200.
    for redirect in ["/start", "/middle"] {
        let refusal = fetcher
            .fetch_with_metadata(&format!("{prefix}{redirect}"), &settings)
            .await
            .expect_err("a redirect through the proxy route must be refused");
        assert!(
            refusal.starts_with("refused: destination ")
                && refusal.contains("cannot check a redirect target"),
            "unexpected refusal text: {refusal}"
        );
    }
    assert_eq!(
        *requests.lock().unwrap(),
        ["/plain", "/start", "/middle"],
        "only the refused single hops reach the origin"
    );
    let failure = format!("{prefix}/failure");
    let legacy_failure = fetcher
        .fetch_with_metadata(&failure, &settings)
        .await
        .unwrap();
    assert_eq!(
        legacy_failure.response.status, 404,
        "the proxy route reports the origin's error status, not a synthetic 200"
    );
    assert_eq!(legacy_failure.effective_url, Some(failure));
    assert_eq!(legacy_failure.response.body, BODY);
}
