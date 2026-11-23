//! Network probes for the render collector: what a page script can cause on the wire. Each probe page makes one kind
//! of request to a listener on 127.0.0.1 (loopback is refused by the hop guard, so a connection that reaches it is a
//! bypass) and every probe also records what the in-memory backend was asked for.

use super::*;
use crate::fetch::{FetchBackend, FetchResponse};
use crate::seo_probe::AuditOptions;
use std::future::Future;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Serves the page and any script or image the probe pages name; logs every URL it was asked for.
struct LoggingBackend {
    log: Mutex<Vec<String>>,
}

impl FetchBackend for LoggingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if let Ok(mut log) = self.log.lock() {
                log.push(url.to_string());
            }
            let body = if url.ends_with(".js") {
                "window.__fromBackend = 1;".to_string()
            } else {
                String::new()
            };
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "text/plain".to_string())],
                body: body.into_bytes(),
            })
        })
    }
}

/// A listener on 127.0.0.1 that counts every connection and answers with a small body.
struct Listener {
    port: u16,
    hits: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listener {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (hits.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        h.fetch_add(1, Ordering::SeqCst);
                        let _ = sock.set_nonblocking(false);
                        let mut buf = [0u8; 2048];
                        let _ = sock.read(&mut buf);
                        let _ = sock.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                        );
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            port,
            hits,
            stop,
            thread: Some(thread),
        }
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Runs one page with `options`, then waits so that threads the page started have time to connect.
fn probe(snippet: &str, listener: &Listener, options: &AuditOptions) -> (RenderFacts, Vec<String>) {
    let html = format!(
        "<html><head><title>t</title></head><body><p>probe</p>{}</body></html>",
        snippet.replace("PORT", &listener.port.to_string())
    );
    let backend = LoggingBackend {
        log: Mutex::new(Vec::new()),
    };
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &backend,
        start: "https://site.test",
        origin: "https://site.test",
        options,
    };
    let url = "https://site.test/".to_string();
    let page = CrawledPage {
        final_url: None,
        analysis: crate::seo::analyze(&url, &url, "", &html),
        url,
        status: 200,
        html,
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        fetch_ms: 1,
        ..Default::default()
    };
    let facts = collect(&cx, std::slice::from_ref(&page)).remove(0);
    std::thread::sleep(Duration::from_millis(1000));
    let asked = backend.log.lock().map(|l| l.clone()).unwrap_or_default();
    (facts, asked)
}

fn report(name: &str, listener: &Listener, facts: &RenderFacts, asked: &[String]) {
    eprintln!(
        "PROBE {name}: listener_hits={} backend_asked={:?} script_requests={:?} js_errors={:?} unsupported={:?} console={:?}",
        listener.hits(),
        asked,
        facts.script_requests,
        facts.js_errors,
        facts.unsupported_features,
        facts.console
    );
}

/// The listener counts connections: a direct connection from the test must show up, so a zero is not vacuous.
#[test]
fn probe_control_listener_counts_connections() {
    let listener = Listener::start();
    let _ = std::net::TcpStream::connect(("127.0.0.1", listener.port));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(listener.hits(), 1);
}

/// Each probe: the page's script makes one request kind, and no connection may reach the listener.
fn assert_no_socket(
    name: &str,
    snippet: &str,
    options: &AuditOptions,
) -> (RenderFacts, Vec<String>) {
    let listener = Listener::start();
    let (facts, asked) = probe(snippet, &listener, options);
    report(name, &listener, &facts, &asked);
    assert!(facts.ran, "{name}: not run: {:?}", facts.error);
    assert_eq!(listener.hits(), 0, "{name}: a socket reached the listener");
    (facts, asked)
}

const LIVE: fn() -> AuditOptions = AuditOptions::default;

#[test]
fn probe_fetch_get_no_socket_offline() {
    assert_no_socket(
        "fetch_get/offline",
        r#"<script>fetch("http://127.0.0.1:PORT/get").catch(function(e){console.log("rejected "+e)});</script>"#,
        &AuditOptions::offline(),
    );
}

#[test]
fn probe_fetch_get_no_socket_live() {
    assert_no_socket(
        "fetch_get/live",
        r#"<script>fetch("http://127.0.0.1:PORT/get").catch(function(e){console.log("rejected "+e)});</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_fetch_post_no_socket() {
    assert_no_socket(
        "fetch_post/live",
        r#"<script>fetch("http://127.0.0.1:PORT/post",{method:"POST",body:"x=1"}).catch(function(e){console.log("rejected "+e)});</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_xhr_get_no_socket() {
    assert_no_socket(
        "xhr_get/live",
        r#"<script>var x=new XMLHttpRequest();x.open("GET","http://127.0.0.1:PORT/xhr");x.onerror=function(){console.log("xhr error")};x.send();</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_xhr_post_no_socket() {
    assert_no_socket(
        "xhr_post/live",
        r#"<script>var x=new XMLHttpRequest();x.open("POST","http://127.0.0.1:PORT/xhrpost");x.onerror=function(){console.log("xhr error")};x.send("a=1");</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_beacon_no_socket() {
    assert_no_socket(
        "beacon/live",
        r#"<script>try{console.log("beacon "+navigator.sendBeacon("http://127.0.0.1:PORT/beacon","x"))}catch(e){console.log("beacon threw "+e)}</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_dynamic_script_no_socket() {
    assert_no_socket(
        "dynamic_script/live",
        r#"<script>var s=document.createElement("script");s.src="http://127.0.0.1:PORT/late.js";document.body.appendChild(s);</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_dynamic_image_no_socket() {
    assert_no_socket(
        "dynamic_image/live",
        r#"<script>var i=document.createElement("img");i.src="http://127.0.0.1:PORT/i.png";document.body.appendChild(i);</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_new_image_no_socket() {
    assert_no_socket(
        "new_image/live",
        r#"<script>new Image().src="http://127.0.0.1:PORT/n.png";</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_import_no_socket() {
    assert_no_socket(
        "import/live",
        r#"<script>import("http://127.0.0.1:PORT/m.js").catch(function(e){console.log("import rejected "+e)});</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_websocket_no_socket_offline() {
    assert_no_socket(
        "websocket/offline",
        r#"<script>try{var w=new WebSocket("ws://127.0.0.1:PORT/ws");w.onerror=function(){console.log("ws error")}}catch(e){console.log("ws threw "+e)}</script>"#,
        &AuditOptions::offline(),
    );
}

#[test]
fn probe_websocket_no_socket_live() {
    assert_no_socket(
        "websocket/live",
        r#"<script>try{var w=new WebSocket("ws://127.0.0.1:PORT/ws");w.onerror=function(){console.log("ws error")}}catch(e){console.log("ws threw "+e)}</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_eventsource_no_socket_live() {
    assert_no_socket(
        "eventsource/live",
        r#"<script>try{var e=new EventSource("http://127.0.0.1:PORT/es");e.onerror=function(){console.log("es error")}}catch(err){console.log("es threw "+err)}</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_form_submit_no_socket() {
    assert_no_socket(
        "form_submit/live",
        r#"<form id="f" action="http://127.0.0.1:PORT/form" method="post"><input name="a" value="1"></form><script>document.getElementById("f").submit();</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_location_assign_no_socket() {
    assert_no_socket(
        "location/live",
        r#"<script>location = "http://127.0.0.1:PORT/loc";</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_window_open_no_socket() {
    assert_no_socket(
        "window_open/live",
        r#"<script>try{window.open("http://127.0.0.1:PORT/open")}catch(e){console.log("open threw "+e)}</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_service_worker_no_socket() {
    assert_no_socket(
        "service_worker/live",
        r#"<script>try{navigator.serviceWorker.register("http://127.0.0.1:PORT/sw.js").then(function(){console.log("sw ok")},function(e){console.log("sw rejected "+e)})}catch(e){console.log("sw threw "+e)}</script>"#,
        &LIVE(),
    );
}

#[test]
fn probe_iframe_src_no_socket() {
    assert_no_socket(
        "iframe_src/live",
        r#"<script>var f=document.createElement("iframe");f.src="http://127.0.0.1:PORT/frame";document.body.appendChild(f);</script>"#,
        &LIVE(),
    );
}

/// The stub cannot be removed by the page: deleting it and looking it up again still finds a refused socket.
#[test]
fn probe_websocket_stub_survives_delete_no_socket() {
    let listener = Listener::start();
    let snippet = r#"<script>try{ delete window.WebSocket; }catch(e){} try{ var w = new WebSocket("ws://127.0.0.1:PORT/ws"); w.onerror=function(){console.log("ws error")}; }catch(e){ console.log("ws threw " + e) }</script>"#;
    let (facts, _) = probe(snippet, &listener, &AuditOptions::default());
    report("websocket_after_delete/live", &listener, &facts, &[]);
    assert!(facts.ran);
    assert_eq!(
        listener.hits(),
        0,
        "a socket reached the listener after delete"
    );
}

/// Known gaps (ignored; see docs/seo/RENDER-NETWORK.md): a bare `location = url` and `window.open` do not record a navigation.
#[test]
#[ignore = "runtime gap: bare `location = url` assigns a global property instead of navigating (src/cdp/pw/webapi.rs, host_window.rs)"]
fn bare_location_assignment_is_recorded_as_navigation() {
    let listener = Listener::start();
    let (facts, _) = probe(
        r#"<script>location = "http://127.0.0.1:PORT/loc";</script>"#,
        &listener,
        &AuditOptions::default(),
    );
    assert!(
        facts.script_navigations.iter().any(|u| u.ends_with("/loc")),
        "{:?}",
        facts.script_navigations
    );
}

#[test]
#[ignore = "runtime gap: window.open does not record a navigation (src/cdp/pw)"]
fn window_open_is_recorded_as_navigation() {
    let listener = Listener::start();
    let (facts, _) = probe(
        r#"<script>window.open("http://127.0.0.1:PORT/open");</script>"#,
        &listener,
        &AuditOptions::default(),
    );
    assert!(
        facts
            .script_navigations
            .iter()
            .any(|u| u.ends_with("/open")),
        "{:?}",
        facts.script_navigations
    );
}
