//! Declarative WebMCP tools executed on a live engine page: controls are updated in the page's
//! document, `input` and `change` fire in its JavaScript runtime, and a GET or POST form is
//! submitted over loopback HTTP. The local server records each request it receives.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use webfold::engine::Engine;
use webfold::substrate::Value;
use webfold::webmcp::invoke_declarative;

/// One request the fixture server received.
#[derive(Debug, Clone)]
struct Received {
    request_line: String,
    content_type: String,
    body: String,
}

type Route = dyn Fn(&str, &str) -> (u16, String) + Send + Sync;

/// A loopback HTTP/1.1 server on a thread. `route(method, path)` answers with `(status, html)`.
/// Every request is recorded, in order, before the answer is sent.
fn serve(route: Arc<Route>) -> (String, Arc<Mutex<Vec<Received>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let recorded = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut request_line = String::new();
            reader.read_line(&mut request_line).expect("request line");
            let mut content_length = 0usize;
            let mut content_type = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("header");
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
                if let Some(v) = lower.strip_prefix("content-type:") {
                    content_type = v.trim().to_string();
                }
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).expect("body");
            let request_line = request_line.trim_end().to_string();
            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or_default().to_string();
            let path = parts.next().unwrap_or_default().to_string();
            recorded.lock().unwrap().push(Received {
                request_line,
                content_type,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
            let (status, html) = route(&method, &path);
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                html.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (base, log)
}

async fn open(engine: &mut Engine, url: &str) -> u64 {
    let page = engine.new_page(url);
    engine.goto_async(page, url).await.expect("navigate");
    page
}

const SEARCH_PAGE: &str = r#"<html><body>
  <form toolname="search_products" tooldescription="Search the catalogue" action="/search" method="get">
    <label for="q">Search term</label><input id="q" name="q" required>
    <select name="sort"><option value="price">Price</option><option value="new">Newest</option></select>
    <input id="stock" type="checkbox" name="in_stock" value="yes">
  </form>
  <main id="results">Not searched</main>
</body></html>"#;

#[tokio::test(flavor = "multi_thread")]
async fn get_form_applies_controls_and_navigates_to_the_submission_url() {
    let (base, log) = serve(Arc::new(|_m: &str, path: &str| {
        if path.starts_with("/search") {
            (
                200,
                "<html><body><main id=\"results\">Results found</main></body></html>".into(),
            )
        } else {
            (200, SEARCH_PAGE.into())
        }
    }));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/catalogue")).await;

    let result = invoke_declarative(
        &mut engine,
        page,
        "search_products",
        r#"{"q":"red kettle","sort":"new","in_stock":true}"#,
        true,
    )
    .await
    .expect("invoke");

    assert_eq!(result["method"], "GET");
    assert_eq!(result["submitted"], true);
    let received = log.lock().unwrap().clone();
    let last = received.last().expect("a request reached the server");
    assert_eq!(
        last.request_line,
        "GET /search?q=red+kettle&sort=new&in_stock=yes HTTP/1.1"
    );
    assert_eq!(
        engine
            .evaluate_async(page, r##"document.querySelector("#results").textContent"##)
            .await
            .unwrap(),
        Value::Str("Results found".to_string())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn post_form_sends_an_urlencoded_body_and_loads_the_response() {
    let (base, log) = serve(Arc::new(|method: &str, path: &str| {
        if method == "POST" && path == "/subscribe" {
            (
                200,
                "<html><body><main id=\"done\">Subscribed</main></body></html>".into(),
            )
        } else {
            (
                200,
                r#"<html><body><form toolname="subscribe" tooldescription="Subscribe" method="post" action="/subscribe">
                    <input name="email" type="email" required>
                    <select name="plan"><option value="free">Free</option><option value="pro">Pro</option></select>
                  </form><main id="done">Waiting</main></body></html>"#
                    .into(),
            )
        }
    }));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/signup")).await;

    let result = invoke_declarative(
        &mut engine,
        page,
        "subscribe",
        r#"{"email":"a@b.test","plan":"pro"}"#,
        true,
    )
    .await
    .expect("invoke");

    assert_eq!(result["method"], "POST");
    let received = log.lock().unwrap().clone();
    let post = received.last().expect("POST reached the server");
    assert_eq!(post.request_line, "POST /subscribe HTTP/1.1");
    assert_eq!(post.content_type, "application/x-www-form-urlencoded");
    assert_eq!(post.body, "email=a%40b.test&plan=pro");
    assert_eq!(
        engine
            .evaluate_async(page, r##"document.querySelector("#done").textContent"##)
            .await
            .unwrap(),
        Value::Str("Subscribed".to_string())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn change_listener_in_the_page_observes_the_new_value() {
    let page_html = r##"<html><body>
      <form toolname="note" tooldescription="Leave a note" action="/note" method="get">
        <input id="q" name="q" required>
      </form>
      <main id="seen">none</main>
      <script>document.querySelector("#q").addEventListener("change", function(){ document.querySelector("#seen").textContent = "changed" })</script>
    </body></html>"##;
    let (base, _log) = serve(Arc::new(move |_m: &str, _p: &str| (200, page_html.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/")).await;

    let result = invoke_declarative(&mut engine, page, "note", r#"{"q":"tea"}"#, false)
        .await
        .expect("invoke");

    assert_eq!(result["submitted"], false);
    assert_eq!(
        engine
            .evaluate_async(page, r##"document.querySelector("#seen").textContent"##)
            .await
            .unwrap(),
        Value::Str("changed".to_string())
    );
    let events: Vec<&str> = result["dispatched"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["event"].as_str())
        .collect();
    assert_eq!(events, ["input", "change"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn applied_controls_show_their_new_state_in_the_live_document() {
    let (base, _log) = serve(Arc::new(|_m: &str, _p: &str| (200, SEARCH_PAGE.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/catalogue")).await;

    invoke_declarative(
        &mut engine,
        page,
        "search_products",
        r#"{"q":"kettle","sort":"new","in_stock":true}"#,
        false,
    )
    .await
    .expect("invoke");

    assert_eq!(
        engine
            .evaluate_async(page, r##"document.querySelector("select").value"##)
            .await
            .unwrap(),
        Value::Str("new".to_string())
    );
    assert_eq!(
        engine
            .evaluate_async(
                page,
                r##"document.querySelector("#q").getAttribute("value")"##
            )
            .await
            .unwrap(),
        Value::Str("kettle".to_string())
    );
    assert_eq!(
        engine
            .evaluate_async(page, r##"document.querySelector("#stock").checked"##)
            .await
            .unwrap(),
        Value::Bool(true)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_required_parameter_is_refused_before_anything_changes() {
    let (base, log) = serve(Arc::new(|_m: &str, _p: &str| (200, SEARCH_PAGE.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/catalogue")).await;
    let before = log.lock().unwrap().len();

    let error = invoke_declarative(
        &mut engine,
        page,
        "search_products",
        r#"{"sort":"new"}"#,
        true,
    )
    .await
    .expect_err("required q is missing");

    assert!(error.contains("missing required \"q\""), "{error}");
    assert_eq!(log.lock().unwrap().len(), before, "nothing was submitted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_with_a_missing_required_control_is_not_submitted_live() {
    // Two same-named required inputs are no parameter, so only submission can judge them.
    let page_html = r#"<html><body>
      <form toolname="note" tooldescription="Leave a note" action="/note" method="get">
        <input name="q"><input name="d" required><input name="d" required>
      </form>
    </body></html>"#;
    let (base, log) = serve(Arc::new(move |_m: &str, _p: &str| (200, page_html.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/")).await;
    let before = log.lock().unwrap().len();

    let error = invoke_declarative(&mut engine, page, "note", r#"{"q":"z"}"#, true)
        .await
        .expect_err("a required control is missing");

    assert!(error.contains("not submitted"), "{error}");
    assert_eq!(log.lock().unwrap().len(), before, "nothing was submitted");
}

#[tokio::test(flavor = "multi_thread")]
async fn sanitized_values_are_what_the_page_holds_and_what_is_submitted() {
    let (base, log) = serve(Arc::new(|_m: &str, path: &str| {
        if path.starts_with("/search") {
            (200, "<html><body><main>Results</main></body></html>".into())
        } else {
            (200, SEARCH_PAGE.into())
        }
    }));
    let mut engine = Engine::new();

    // Held: the control keeps the sanitized value (newlines stripped).
    let page = open(&mut engine, &format!("{base}/catalogue")).await;
    invoke_declarative(
        &mut engine,
        page,
        "search_products",
        r#"{"q":"tea\nkettle"}"#,
        false,
    )
    .await
    .expect("invoke");
    assert_eq!(
        engine
            .evaluate_async(
                page,
                r##"document.querySelector("#q").getAttribute("value")"##
            )
            .await
            .unwrap(),
        Value::Str("teakettle".to_string())
    );

    // Submitted: the same sanitized value is in the query string.
    let page = open(&mut engine, &format!("{base}/catalogue")).await;
    let result = invoke_declarative(
        &mut engine,
        page,
        "search_products",
        r#"{"q":"tea\nkettle"}"#,
        true,
    )
    .await
    .expect("invoke");
    assert!(
        result["url"]
            .as_str()
            .unwrap_or_default()
            .contains("q=teakettle"),
        "{result}"
    );
    let requests = log.lock().unwrap();
    assert!(
        requests
            .iter()
            .any(|r| r.request_line.starts_with("GET /search?q=teakettle&")),
        "{:?}",
        requests.iter().map(|r| &r.request_line).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn readonly_required_controls_do_not_block_submission_live() {
    // A readonly required textarea and text input are barred from constraint validation, so the
    // form submits; both are still in the entry list with their (empty) values.
    let page_html = r#"<html><body>
      <form toolname="note" tooldescription="Leave a note" action="/note" method="get">
        <input name="q"><input name="d" readonly required>
        <textarea name="t" readonly required></textarea>
      </form>
    </body></html>"#;
    let (base, log) = serve(Arc::new(move |_m: &str, _p: &str| (200, page_html.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/")).await;

    let result = invoke_declarative(&mut engine, page, "note", r#"{"q":"z"}"#, true)
        .await
        .expect("readonly controls do not block submission");

    assert_eq!(result["submitted"], true);
    let received = log.lock().unwrap().clone();
    assert_eq!(
        received
            .last()
            .expect("a request reached the server")
            .request_line,
        "GET /note?q=z&d=&t= HTTP/1.1"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_author_handler_that_clears_a_required_field_blocks_submission_live() {
    // The author's input handler clears the required field after the update's events, so the
    // form as it stands at submission is missing a required control and is not submitted.
    let page_html = r##"<html><body>
      <form toolname="note" tooldescription="Leave a note" action="/note" method="get">
        <input id="q" name="q" required>
      </form>
      <script>document.querySelector("#q").addEventListener("input", function(){ document.querySelector("#q").setAttribute("value", "") })</script>
    </body></html>"##;
    let (base, log) = serve(Arc::new(move |_m: &str, _p: &str| (200, page_html.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/")).await;
    let before = log.lock().unwrap().len();

    let error = invoke_declarative(&mut engine, page, "note", r#"{"q":"z"}"#, true)
        .await
        .expect_err("the handler left the required field empty");

    assert!(error.contains("not submitted"), "{error}");
    assert_eq!(log.lock().unwrap().len(), before, "nothing was submitted");
    assert_eq!(
        engine
            .evaluate_async(
                page,
                r##"document.querySelector("#q").getAttribute("value")"##
            )
            .await
            .unwrap(),
        Value::Str(String::new())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_author_handler_that_clears_a_field_is_not_an_error_without_submit_live() {
    let page_html = r##"<html><body>
      <form toolname="note" tooldescription="Leave a note" action="/note" method="get">
        <input id="q" name="q" required>
      </form>
      <script>document.querySelector("#q").addEventListener("input", function(){ document.querySelector("#q").setAttribute("value", "") })</script>
    </body></html>"##;
    let (base, _log) = serve(Arc::new(move |_m: &str, _p: &str| (200, page_html.into())));
    let mut engine = Engine::new();
    let page = open(&mut engine, &format!("{base}/")).await;

    let result = invoke_declarative(&mut engine, page, "note", r#"{"q":"z"}"#, false)
        .await
        .expect("applying without submitting is allowed");

    assert_eq!(result["submitted"], false);
}
