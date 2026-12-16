#![cfg(feature = "native")]
use rustls_pki_types::pem::PemObject;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

// Public test-only key/CA. The server is local; the CLI still verifies TLS.
const CA: &str = r#"-----BEGIN CERTIFICATE-----
MIIDJTCCAg2gAwIBAgIUYwEhbNzvkkfoyQVKIcXTgDBTEqswDQYJKoZIhvcNAQEL
BQAwGjEYMBYGA1UEAwwPV2ViZm9sZCB0ZXN0IENBMB4XDTI2MDkzMDIzMDEyMloX
DTM2MDkyNzIzMDEyMlowGjEYMBYGA1UEAwwPV2ViZm9sZCB0ZXN0IENBMIIBIjAN
BgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAu9N6om0n4FPVRAP8UVT/s9UQWOig
D6mfkWKbDUNlo0GuT2j6d3gihrFiiQD7UeDXeWCck0+4N+NkPVPESs4RYUxNms72
spb9GC/wauQLyB5sYk8/TucgSVc9Nx1/FeDUycW0SAnjNMoyA5kXXIqDk7qsPaIO
6Kyj3YO5rMT9avU3aoyPDzbyrkpfQJFXrwhTy4DoyMjYSJ5q/3uZhCQ2JdT8Jo97
n4mU/TtgstLOnDLUDKjO+PHFo+68JTX0G8r1Ibi6h8YO4exirsSRpyj6qwKJIauK
xQk8jYekHSxI7p8B9gN6/Du1RXyIceBDOGve1FsKlmqQwUbShkouLCATlwIDAQAB
o2MwYTAdBgNVHQ4EFgQUp9pyAxug0UtMPVPV6N6VB7Ie1CwwHwYDVR0jBBgwFoAU
p9pyAxug0UtMPVPV6N6VB7Ie1CwwDwYDVR0TAQH/BAUwAwEB/zAOBgNVHQ8BAf8E
BAMCAQYwDQYJKoZIhvcNAQELBQADggEBADiFo2XlFrzbDCCTjhn3MUg7kM8PC1Aj
F6EMN+SXjhtysV5EVD6mj4fqI8luayq8DKJYLQCLQgno3P/ebUH6V0YshRerrzlS
V91MAhmLQd2fDghInAP4jhywCsNhK7quJoKKJXImZLJNeqWX4r8QUvrEmzVQnt/o
9HArlEwhCNSujZnRJYB4SLnj6mqWV2DbyoOIvHAYSj/jRM4A8gQM6wHwp1Y4d/yE
6sJNbuX85LGxhtDnf7PKgNgpP0gGCl7aO3SbR3WdhVeeGTkuRFILtkCS0yeBoI6o
nHsVigYPCY8eElXE3kKUTyb5nV6pSvjczGvv/vXqq/JaoNJpAX2WO7c=
-----END CERTIFICATE-----
"#;

const CERT: &str = r#"-----BEGIN CERTIFICATE-----
MIIDSTCCAjGgAwIBAgIUVg3eP/hkIf4WvEjDLoOofqd50tQwDQYJKoZIhvcNAQEL
BQAwGjEYMBYGA1UEAwwPV2ViZm9sZCB0ZXN0IENBMB4XDTI2MDkzMDIzMDEyMloX
DTM2MDkyNzIzMDEyMlowFDESMBAGA1UEAwwJbG9jYWxob3N0MIIBIjANBgkqhkiG
9w0BAQEFAAOCAQ8AMIIBCgKCAQEAs5U3gP2i4pvRRp6Zs526RmpdsYjL68fXiH+P
A7EZAr8SxOksdcPBepoxxAlVgDpNfeWTOjhKaTE9xuhkf/VIyIOeoZUwGiWftoC8
wIbs+j1aTvtJzp+/Z9VOBTKC4cIb3eCP0eMK6f8iDEgli8jxV8mc4j39dtVly0Sp
7NdtyROZ1ypM2ZUunFaSmER5Itjq4qtu08UxCVTQdO5jSl/ph0TKSCIVhIO0auwX
F3Gx+aejcrizKbS+JnKlCS542FhkqYU29TjnHfUgVK6ZAU34oIV40JCIgFXqPRhw
Ol/Qzcq5aYqdP01pobqwtmFYutUhfauduDeHuhlXXzFxAvwUqQIDAQABo4GMMIGJ
MBQGA1UdEQQNMAuCCWxvY2FsaG9zdDAMBgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQE
AwIFoDATBgNVHSUEDDAKBggrBgEFBQcDATAdBgNVHQ4EFgQUD9LhS2wHSu5fZqcY
n1sqAiym8akwHwYDVR0jBBgwFoAUp9pyAxug0UtMPVPV6N6VB7Ie1CwwDQYJKoZI
hvcNAQELBQADggEBAA3mZw9a/BxfkGYmOmy37ilt8L8ulVIZH4v0THJfBOHwH9qi
PMRJyRnBQE0kBo8EEgKSvepcPPpVd8oXazt2z+ABSSRJuo6wU8XeFyzgvQDhpBbp
PkW0dm9yYLQdUtl4gDFTDS+eLSYCr3+0HPl+lgCYfXCfRfYUlx5kmbxJupO/TrZz
ZICjHfL/muPH43x6VOWzNGKXMCWiA98/EGx16AsTukHtbUVNZh3yNo4XwLmzBoIA
QkiRBU07LDWptjT3wj49F8NUDZrdRxyWJlqAXnrasUJSf3OMNA3IvstRlUDnsiJK
8oVThOnNRLd3mH5l9OJDZ1Zsiyv0C7vhYAmo1Ms=
-----END CERTIFICATE-----
"#;

const KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCzlTeA/aLim9FG
npmznbpGal2xiMvrx9eIf48DsRkCvxLE6Sx1w8F6mjHECVWAOk195ZM6OEppMT3G
6GR/9UjIg56hlTAaJZ+2gLzAhuz6PVpO+0nOn79n1U4FMoLhwhvd4I/R4wrp/yIM
SCWLyPFXyZziPf121WXLRKns123JE5nXKkzZlS6cVpKYRHki2Oriq27TxTEJVNB0
7mNKX+mHRMpIIhWEg7Rq7BcXcbH5p6NyuLMptL4mcqUJLnjYWGSphTb1OOcd9SBU
rpkBTfighXjQkIiAVeo9GHA6X9DNyrlpip0/TWmhurC2YVi61SF9q524N4e6GVdf
MXEC/BSpAgMBAAECggEAMzqceEwilMF9fEdPMmmK036RVs1e2taJ+jLlUdjJ+ToX
uRuJZtjej0KActt0zB0VsRX2H3Qiagq1hFIUJVqMFkNR0+dyrurPumjUL5nt7V7m
LcTKo8p3eD/lv17O7mcIuw1OCcJagTEafeVw7IT4sCHgArxLW4R5wvhF/z3fYC4g
QPjw4HpJf57veog8TBCt8KXcpEMfsKIiCdc/2WrDOREPlCa2wOjYZk1X98leRdI7
m6hbox/AewjCNTpIDmMwsJFSyJUM+TXkK0S2RtQ/2BZ1V8NvA/D/3hhoQdJaLcMe
Q0Ms2qLnn5+xhX1ksdm1L8Krc3GbZ/f/ZBlBqAC+9wKBgQDiQvGEh81K5/KrPAAH
sCOryrUuaHxGiyh+IoVBLeT9F3Q9SncjJVPRWZDBxNzBOu2acpvjldCFGg89X45g
G1Fl0erTVR8hs2sF16bg1w8lemOjroXyIHZMbcdIZuLhk49Iyv4r8AJV0vD329MY
oNFjJQtW1mYRmHHDohJ/wiiRvwKBgQDLL6uivyHHQ+itiOWuoblD7DxQwNe+Lajw
wHje83Q5yOe3sKWPUGIoN1MSmBqlbiD7Kj8tNGrp93R/W9d3wLNX0tEw7Yfge+I4
bt+CRm6v0OimpgoVctFYDkK2GfxSW3tdsLFfFHUJU0WFDNMHStT84hfq8eEkY6Zl
AnX8dR8jlwKBgQDMLEKLKIytcn892+ffCCg4RrSWSz0R31NL91SuC38ekAKZqE+3
zGBFgwAoir/2MnnkrFVV2oQPCAQGiusMeLpMGlBAIgj0vVXvMLnrHMYTOM0fEEbY
xkhaEZoKEKXdju12b49LEMrarX46/AgSqlQolm4UD2aNrDXEpsTwusEnOwKBgDAK
7YJlvw7mt7WQkP5hrvSofvp5HooRMcj7OZk951Vic6ezVPI2B3+K1VGoNWS4TYQV
0SpXIpB/ukQC60edgMpbRqtS/rXNlQfS73ZWQQXBV8FPsUKxC17OwGdebZLrnpfg
l4/rvmCeF+oFxkALKaFBtHYRCzMXfNiVZGB1MQ+xAoGBAJB5lTt6W4pgLOx3Fb9q
rHgdZ2YVwg2cyVj9yey9p9pIqUxOA4P8WQ3Rd5GbNbEFTOMPad8Aa2GgKYRG+VGd
cCAitEhOHpQV/vor4qgSaNbh9cueuqb7EQK2o9ualflQaTKKUDWPDsi19IvPn84+
IAL59GYPt+Mb2NthTiEOwe7D
-----END PRIVATE KEY-----
"#;

#[path = "../src/acquisition/cli.rs"]
mod acquisition_cli;

// The shipped binary always refuses loopback. Only the in-process production
// adapter tests grant operator authority, serialized and restored by this guard.
static POLICY_LOCK: Mutex<()> = Mutex::new(());
struct FixturePolicy(std::sync::MutexGuard<'static, ()>);
impl FixturePolicy {
    fn new() -> Self {
        let guard = POLICY_LOCK.lock().unwrap();
        webfold::fetch::hop_guard::set_destination_policy(
            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
        Self(guard)
    }
}
impl Drop for FixturePolicy {
    fn drop(&mut self) {
        let _ = &self.0;
        webfold::fetch::hop_guard::set_destination_policy(Default::default());
    }
}

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Site {
    port: u16,
    root: std::path::PathBuf,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Site {
    fn new() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let cert = rustls_pki_types::CertificateDer::from_pem_slice(CERT.as_bytes()).unwrap();
        let key = rustls_pki_types::PrivateKeyDer::from_pem_slice(KEY.as_bytes()).unwrap();
        let config = Arc::new(
            rustls::ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![cert], key)
                .unwrap(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        // `localhost` may resolve to ::1; serve it too where the host has IPv6 at all.
        let mut listeners = vec![listener];
        if let Ok(ipv6) = TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, port)) {
            ipv6.set_nonblocking(true).unwrap();
            listeners.push(ipv6);
        }
        let root = std::env::temp_dir().join(format!(
            "webfold-cli-tls-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("ca.pem"), CA).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let recorded = requests.clone();
        let stopping = stop.clone();
        let worker = std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                let Some(socket) = listeners
                    .iter()
                    .find_map(|listener| match listener.accept() {
                        Ok((socket, _)) => Some(socket),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
                        Err(e) => panic!("listener: {e}"),
                    })
                else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let session = rustls::ServerConnection::new(config.clone()).unwrap();
                let mut stream = rustls::StreamOwned::new(session, socket);
                let mut request = Vec::new();
                let mut byte = [0];
                while request.len() < 8192 && !request.ends_with(b"\r\n\r\n") {
                    if stream.read_exact(&mut byte).is_err() {
                        break;
                    }
                    request.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&request);
                let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
                if path.is_empty() {
                    continue;
                }
                recorded.lock().unwrap().push(path.clone());
                if path == "/redirect" {
                    let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: /ordinary?identity=target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = stream.flush();
                    continue;
                }
                // Binary and non-UTF-8 responses (Firecrawl scrape-content-dataset-v1 regressions).
                if matches!(
                    path.as_str(),
                    "/doc.pdf" | "/octet-doc" | "/sjis" | "/missing"
                ) {
                    let (status, mime, body): (&str, &str, Vec<u8>) = match path.as_str() {
                        "/doc.pdf" => (
                            "200 OK",
                            "application/pdf",
                            include_bytes!("../examples/fixtures/cli-examples/doc.pdf").to_vec(),
                        ),
                        // A PDF served with a generic type and no .pdf in the path.
                        "/octet-doc" => (
                            "200 OK",
                            "application/octet-stream",
                            include_bytes!("../examples/fixtures/cli-examples/doc.pdf").to_vec(),
                        ),
                        "/sjis" => {
                            let text = "<html><head><title>t</title></head><body><main><p>".to_string()
                                + &"\u{65e5}\u{672c}\u{8a9e} \u{306e} \u{30c6}\u{30b9}\u{30c8} \u{672c}\u{6587} \u{3067}\u{3059} "
                                    .repeat(40)
                                + "</p></main></body></html>";
                            (
                                "200 OK",
                                "text/html; charset=Shift_JIS",
                                encoding_rs::SHIFT_JIS.encode(&text).0.into_owned(),
                            )
                        }
                        _ => (
                            "404 Not Found",
                            "text/html",
                            b"<html><body><h1>404</h1><p>not here</p></body></html>".to_vec(),
                        ),
                    };
                    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                    continue;
                }
                let (mime, body) = match path.as_str() {
                    "/docs" => (
                        "text/html",
                        "<html><body><redoc spec-url='/api.json'></redoc></body></html>",
                    ),
                    "/api.json" => (
                        "application/json",
                        r#"{"openapi":"3.0.3","paths":{"/transports/{uid}/":{"get":{"operationId":"readTransport","tags":["Transports"],"summary":"Read a transport","responses":{"200":{"description":"Transport result"}}}},"/unrelated":{"get":{"operationId":"otherOperation","tags":["Other"],"summary":"Never include unrelated operation","responses":{"200":{"description":"Other"}}}}}}"#,
                    ),
                    "/slow" => {
                        std::thread::sleep(Duration::from_millis(1500));
                        ("text/html", "<p>Late content</p>")
                    }
                    _ => ("text/html", "<p>Ordinary document content</p>"),
                };
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });
        Self {
            port,
            root,
            requests,
            stop,
            worker: Some(worker),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("https://localhost:{}{path}", self.port)
    }
    fn acquire(&self, url: &str, extra: &[&str]) -> Result<String, String> {
        let _policy = FixturePolicy::new();
        let previous_file = std::env::var_os("SSL_CERT_FILE");
        let previous_dir = std::env::var_os("SSL_CERT_DIR");
        std::env::set_var("SSL_CERT_FILE", self.root.join("ca.pem"));
        std::env::set_var("SSL_CERT_DIR", &self.root);
        let result = acquisition_cli::scrape(
            url,
            &extra.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        );
        for (name, old) in [
            ("SSL_CERT_FILE", previous_file),
            ("SSL_CERT_DIR", previous_dir),
        ] {
            if let Some(value) = old {
                std::env::set_var(name, value);
            } else {
                std::env::remove_var(name);
            }
        }
        result
    }
    fn paths(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.take().unwrap().join().unwrap();
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn actual_https_cli_enforces_budget_and_separates_http_target() {
    let site = Site::new();
    let url = site.url("/ordinary#selected-document");
    let zero = site.acquire(&url, &["--action-budget", "0"]).unwrap_err();
    assert!(zero.contains("budget exhausted"));
    assert!(
        site.paths().is_empty(),
        "zero budget made a network request"
    );
    let one = site.acquire(&url, &["--action-budget", "1"]).unwrap();
    assert!(one.contains("Ordinary document content"));
    assert_eq!(site.paths(), ["/ordinary"]);
    // ReDoc authority remains strict even for an operator-authorized fixture.
    let refused = site
        .acquire(
            &site.url("/docs#tag/Transports/operation/readTransport"),
            &["--action-budget", "2"],
        )
        .unwrap_err();
    assert!(refused.contains("default HTTPS port 443"));
    assert_eq!(site.paths(), ["/ordinary", "/docs"]);
}

#[test]
fn tiered_acquisition_converts_a_pdf_response_instead_of_reading_it_as_html() {
    // Firecrawl scrape-content-dataset-v1: 17 of 850 labelled pages are PDFs; the HTML path returned
    // an empty page (or 70 KB of replacement characters) for every one of them.
    let site = Site::new();
    for path in ["/doc.pdf", "/octet-doc"] {
        let markdown = site.acquire(&site.url(path), &[]).unwrap();
        assert!(
            markdown.contains("The Streaming Law"),
            "{path}: {markdown:?}"
        );
        assert!(
            !markdown.contains('\u{fffd}'),
            "{path}: replacement characters in {markdown:?}"
        );
    }
    let trace = site
        .acquire(&site.url("/doc.pdf"), &["--recovery-json"])
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&trace).unwrap();
    assert_eq!(v["outcome"]["strategy"], "document_conversion");
    assert_eq!(v["observations"]["page"]["status"], 200);
}

#[test]
fn tiered_acquisition_decodes_the_declared_charset_not_lossy_utf8() {
    // A Shift_JIS page (http://xn--ruqp9oinnkha258i.com/ in the dataset) came back as U+FFFD runs.
    let site = Site::new();
    let markdown = site.acquire(&site.url("/sjis"), &[]).unwrap();
    assert!(
        markdown.contains("\u{65e5}\u{672c}\u{8a9e}"),
        "{markdown:?}"
    );
    assert!(!markdown.contains('\u{fffd}'), "{markdown:?}");
}

#[test]
fn tiered_trace_reports_the_http_status_of_an_error_page() {
    // `scrape --json` used to drop the status and report a 404 body as a successful scrape.
    let site = Site::new();
    match site.acquire(&site.url("/missing"), &["--recovery-json"]) {
        Ok(trace) => {
            let v: serde_json::Value = serde_json::from_str(&trace).unwrap();
            assert_eq!(v["observations"]["page"]["status"], 404, "{trace}");
        }
        Err(error) => assert!(
            error.contains("404") || error.contains("empty") || error.contains("blocked"),
            "{error}"
        ),
    }
}

#[test]
fn actual_cli_deadline_bounds_slow_https_acquisition() {
    let site = Site::new();
    let start = std::time::Instant::now();
    let result = site.acquire(&site.url("/slow"), &["--timeout", "1"]);
    assert!(
        result.is_err(),
        "CLI deadline must reject late HTTPS content: {result:?}"
    );
    let error = result.unwrap_err();
    assert!(error.contains("deadline exhausted"));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn shipped_cli_refuses_loopback_without_contacting_fixture() {
    let site = Site::new();
    for extra in [
        vec![],
        vec!["--json"],
        vec!["--recovery-json"],
        vec!["--action-budget", "0"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_webfold"))
            .args(["scrape", &site.url("/ordinary")])
            .args(&extra)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(1),
            "tiered URL route must refuse loopback before transport"
        );
        assert!(
            output.stdout.is_empty(),
            "tiered URL route must refuse loopback before transport"
        );
        let error = String::from_utf8_lossy(&output.stderr);
        if extra.contains(&"0") {
            assert!(error.contains("budget exhausted"), "{error}");
        } else {
            assert!(
                error.contains("not a permitted destination"),
                "tiered URL route must refuse loopback before transport: {error}"
            );
        }
    }
    assert!(
        site.paths().is_empty(),
        "tiered URL route must refuse loopback before transport: fixture was contacted"
    );
}

#[test]
fn local_scrape_and_md_keep_offline_conversion() {
    let root = std::env::temp_dir().join(format!("webfold-cli-local-{}", std::process::id()));
    std::fs::write(&root, "<h1>Local document</h1><p>Body</p>").unwrap();
    for command in ["scrape", "md"] {
        let output = Command::new(env!("CARGO_BIN_EXE_webfold"))
            .args([command, root.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("# Local document"));
    }
    std::fs::remove_file(root).unwrap();
}

#[test]
#[ignore = "bounded public-page acquisition, separate from hermetic gates"]
fn live_case977_cli_acquires_selected_operation() {
    let output = Command::new(env!("CARGO_BIN_EXE_webfold"))
        .args([
            "scrape",
            "https://www.dashdoc.eu/api/v4/docs/#tag/Transports/operation/readTransport",
            "--action-budget",
            "2",
            "--timeout",
            "30",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let markdown = String::from_utf8(output.stdout).unwrap();
    assert!(markdown.contains("GET /transports/{uid}/"));
    assert!(markdown.contains("readTransport"));
}

#[test]
fn native_json_cli_retains_terminal_route_and_exact_source_without_refetch() {
    let site = Site::new();
    let url = site.url("/redirect#selected-document");
    let output = site
        .acquire(&url, &["--recovery-json", "--action-budget", "1"])
        .unwrap();
    let trace: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(trace["schema"], "webfold.native-acquisition-trace.v1");
    assert_eq!(trace["requested_url"], url);
    assert_eq!(trace["initial_request_url"], site.url("/redirect"));
    assert_eq!(trace["selector_fragment"], "selected-document");
    assert_eq!(trace["final_url"], site.url("/ordinary?identity=target"));
    assert_eq!(trace["action_budget"], 1);
    assert_eq!(trace["actions_remaining"], 0);
    let page = &trace["observations"]["page"];
    assert_eq!(page["request_url"], site.url("/redirect"));
    assert_eq!(page["effective_url"], site.url("/ordinary?identity=target"));
    assert_eq!(page["status"], 200);
    assert_eq!(page["body_encoding"], "hex");
    let hex = page["body_hex"].as_str().unwrap();
    let body: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(body, b"<p>Ordinary document content</p>");
    assert_eq!(page["body_bytes"], body.len());
    assert!(page["headers"].as_array().unwrap().iter().any(|p| p[0]
        .as_str()
        .unwrap()
        .eq_ignore_ascii_case("content-type")
        && p[1] == "text/html"));
    assert!(trace["observations"]["openapi"].is_null());
    assert!(trace["observations"]["headless"].is_null());
    assert!(trace["selected_operation"].is_null());
    assert_eq!(
        site.paths(),
        ["/redirect", "/ordinary?identity=target"],
        "trace refetched source"
    );
    let markdown = trace["outcome"]["markdown"].as_str().unwrap();
    let plain = site
        .acquire(
            &site.url("/ordinary?identity=target"),
            &["--action-budget", "1"],
        )
        .unwrap();
    assert_eq!(plain, markdown, "native trace changed default Markdown");
}

/// The fragment is client-side: the fixture server can never observe it, so the
/// HTTPS CLI test cannot tell whether `scrape_selected` stripped it. This gate
/// records what the backend is actually handed.
#[tokio::test]
async fn selected_scrape_strips_the_fragment_before_the_backend_sees_it() {
    use std::sync::{Arc, Mutex};
    use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse, FetchedResponse};
    use webfold::Webfold;

    #[derive(Clone, Default)]
    struct Recording(Arc<Mutex<Vec<String>>>);
    impl FetchBackend for Recording {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _options: &'a FetchOptions,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>,
        > {
            Box::pin(async {
                Ok(FetchResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: b"<p>hello</p>".to_vec(),
                })
            })
        }
        fn fetch_with_metadata<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<FetchedResponse, String>> + Send + 'a>,
        > {
            Box::pin(async move {
                self.0.lock().unwrap().push(url.to_string());
                Ok(FetchedResponse {
                    response: FetchResponse {
                        status: 200,
                        headers: Vec::new(),
                        body: b"<p>hello</p>".to_vec(),
                    },
                    effective_url: Some(url.to_string()),
                    protocol: None,
                    ttfb_ms: None,
                })
            })
        }
    }

    let recording = Recording::default();
    let seen = recording.0.clone();
    let webfold = Webfold::new(recording);
    let _ = webfold
        .scrape_selected("https://example.test/page#section", 0.1)
        .await;
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["https://example.test/page"],
        "the backend was handed the fragment"
    );
}
