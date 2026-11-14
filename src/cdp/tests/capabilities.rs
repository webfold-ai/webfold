use super::*;

// ─── item 1: no silent-success wildcard, capability report, soak ──────────────────────────
//
// Negative mutation controls (tools/webfold/cdp_controls.py): restoring the old catch-all arm
// `_ => Ok(empty())` turns `cdp_unknown_method_is_method_not_found` RED; dropping an entry from
// `caps::NOOP` turns `cdp_every_noop_allowlist_entry_is_acknowledged` RED; dropping an
// implemented method from `caps::IMPLEMENTED` turns `cdp_capability_tables_match_dispatch_arms` RED.

fn fresh_session() -> Session {
    let (event_tx, _event_rx) = mpsc::unbounded_channel();
    Session::new(Arc::new(Mutex::new(Engine::new())), event_tx)
}

#[tokio::test]
async fn cdp_unknown_method_is_method_not_found() {
    let mut session = fresh_session();
    for m in [
        "Foo.bar",
        "Page.nonexistentMethod",
        "Emulation.someFutureMethod",
        "Nonsense",
        "",
    ] {
        let (code, msg) = dispatch(&mut session, m, json!({}))
            .await
            .expect_err(&format!("{m:?} must not succeed"));
        assert_eq!(code, -32601, "method {m:?}");
        assert!(
            msg.contains(m) && msg.contains("not supported"),
            "message {msg:?}"
        );
    }
}

#[tokio::test]
async fn cdp_every_noop_allowlist_entry_is_acknowledged() {
    let mut session = fresh_session();
    for m in caps::NOOP {
        let r = dispatch(&mut session, m, json!({})).await;
        assert!(r.is_ok(), "named no-op {m} must be acknowledged, got {r:?}");
    }
}

#[tokio::test]
async fn cdp_unsupported_list_answers_method_not_found() {
    let mut session = fresh_session();
    for m in caps::UNSUPPORTED {
        let (code, _) = dispatch(&mut session, m, json!({})).await.unwrap_err();
        assert_eq!(code, -32601, "{m}");
    }
}

/// The held methods (`MoliSpec.HeldCdp`) are implemented: none is a silent no-op and none is
/// refused. `Performance.enable` and `Audits.enable` answer `{}` and start their domains.
#[tokio::test]
async fn cdp_held_methods_are_implemented_not_acknowledged() {
    let mut session = fresh_session();
    for m in [
        "Page.enable",
        "Log.enable",
        "Performance.enable",
        "Audits.enable",
        "Emulation.setFocusEmulationEnabled",
        "Browser.setDownloadBehavior",
        "Network.setCacheDisabled",
        "Runtime.runIfWaitingForDebugger",
    ] {
        assert!(
            caps::IMPLEMENTED.contains(&m),
            "{m} not in the implemented list"
        );
        assert!(!caps::NOOP.contains(&m), "{m} still on the no-op allowlist");
        assert!(!caps::UNSUPPORTED.contains(&m), "{m} still refused");
    }
    dispatch(
        &mut session,
        "Browser.setDownloadBehavior",
        json!({"behavior": "deny"}),
    )
    .await
    .expect("deny is a valid behavior");
    dispatch(&mut session, "Performance.enable", json!({}))
        .await
        .expect("Performance.enable succeeds");
    dispatch(&mut session, "Audits.enable", json!({}))
        .await
        .expect("Audits.enable succeeds");
}

#[tokio::test]
async fn cdp_capabilities_report_lists_refused_domains_as_unsupported() {
    let mut session = fresh_session();
    let v = dispatch(&mut session, "webfold.getCapabilities", json!({}))
        .await
        .unwrap();
    let has = |class: &str, m: &str| v[class].as_array().unwrap().iter().any(|x| x == m);
    for m in [
        "Performance.enable",
        "Audits.enable",
        "Log.enable",
        "Page.enable",
    ] {
        assert!(has("implemented", m), "{m} not reported implemented");
        assert!(!has("noop", m), "{m} still reported as noop");
        assert!(!has("unsupported", m), "{m} still reported unsupported");
    }
    for m in ["WebMCP.enable", "WebMCP.listTools", "WebMCP.invokeTool"] {
        assert!(has("implemented", m), "{m} not reported implemented");
    }
}

/// The method names that have an arm in `dispatch.rs`'s `match method`, read from the source
/// text so the report cannot drift from the dispatcher.
fn dispatch_arm_methods() -> Vec<String> {
    let src = include_str!("../dispatch.rs");
    let start = src.find("match method {").expect("dispatch match");
    let end = src.find("m if caps::is_noop(m)").expect("noop arm");
    let region = &src[start..end];
    let mut out = Vec::new();
    let bytes = region.as_bytes();
    let mut i = 0;
    while let Some(off) = region[i..].find('"') {
        let open = i + off + 1;
        let Some(len) = region[open..].find('"') else {
            break;
        };
        let lit = &region[open..open + len];
        let after = region[open + len + 1..].trim_start();
        let is_arm = after.starts_with("=>") || after.starts_with('|');
        let looks_like_method = lit.contains('.')
            && lit.split('.').count() == 2
            && lit.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
        if is_arm && looks_like_method {
            out.push(lit.to_string());
        }
        i = open + len + 1;
        if i >= bytes.len() {
            break;
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn cdp_capability_tables_match_dispatch_arms() {
    let arms = dispatch_arm_methods();
    assert!(
        arms.len() > 30,
        "arm scan found only {} methods",
        arms.len()
    );
    let listed = |m: &str| {
        caps::IMPLEMENTED.contains(&m) || caps::NOOP.contains(&m) || caps::UNSUPPORTED.contains(&m)
    };
    for m in &arms {
        assert!(
            listed(m),
            "dispatch has an arm for {m} but no capability class"
        );
    }
    for m in caps::IMPLEMENTED {
        assert!(
            arms.iter().any(|a| a == m),
            "IMPLEMENTED {m} has no dispatch arm"
        );
        assert!(
            !caps::NOOP.contains(m) && !caps::UNSUPPORTED.contains(m),
            "{m} in two classes"
        );
    }
    for m in caps::UNSUPPORTED {
        assert!(!caps::NOOP.contains(m), "{m} in two classes");
    }
}

/// `Page.printToPDF` with `params`, the decoded PDF bytes or the CDP error.
async fn print_pdf(session: &mut Session, params: Value) -> Result<Vec<u8>, (i64, String)> {
    let v = dispatch(session, "Page.printToPDF", params).await?;
    let data = v["data"].as_str().expect("data is a base64 string");
    Ok(crate::render::images::base64_decode(data))
}

#[tokio::test]
async fn cdp_print_to_pdf_returns_base64_pdf_with_one_page_per_viewport() {
    // Defaults: US Letter (612x792 pt) with 1 cm margins, so the printable box is 740x980 CSS px.
    // 2500 px of content at 740 px wide displays 1875 pt tall in a 735.3 pt content box, so
    // the document needs ceil(1875 / 735.3) = 3 pages.
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(
        id,
        "<body style='margin:0'><div style='height:2500px;background:#c03'>x</div></body>",
        "https://print.test/",
    )
    .unwrap();
    let engine = Arc::new(Mutex::new(eng));
    let (event_tx, _event_rx) = mpsc::unbounded_channel();
    let mut session = Session::new(engine, event_tx);
    session.target_id = Some(id.to_string());
    let pdf = print_pdf(&mut session, json!({}))
        .await
        .expect("printToPDF");
    assert!(pdf.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Type /Page ").count(), 3);
    assert!(text.contains("/Count 3"));
    assert!(text.contains("/MediaBox [0 0 612 792]"));
    assert!(text.rsplit_once("startxref\n").is_some());

    // Landscape A4 with no margins, second page only.
    let pdf = print_pdf(
        &mut session,
        json!({ "paperWidth": 8.27, "paperHeight": 11.69, "landscape": true,
        "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0, "pageRanges": "2" }),
    )
    .await
    .expect("landscape A4");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Count 1"));
    assert!(text.contains("/MediaBox [0 0 841.68 595.44]"));

    // A page range past the end and an unsupported option are refused, not ignored.
    let err = print_pdf(&mut session, json!({ "pageRanges": "9" }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
    let err = print_pdf(&mut session, json!({ "displayHeaderFooter": true }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
}

/// Throughput of `Page.printToPDF` on one fixed multi-page document, in pages per second
/// (median of five timed runs after one warm-up). Run with:
/// `cargo test --release --lib cdp_print_to_pdf_throughput -- --ignored --nocapture`.
/// DoD round trip for `Page.printToPDF`: the real CDP path writes a PDF, then the poppler tools
/// (`pdfinfo`, `pdftotext`) and `qpdf --check` read it back. Needs `poppler-utils` and `qpdf` on
/// PATH, so it is run explicitly: `cargo test --lib cdp_print_to_pdf_round_trip -- --ignored`.
#[tokio::test]
#[ignore = "needs pdfinfo, pdftotext and qpdf on PATH"]
async fn cdp_print_to_pdf_round_trip_through_pdfinfo_pdftotext_and_qpdf() {
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(
        id,
        "<body style='margin:0;font-family:serif'>\
         <h1>Quarterly Report</h1>\
         <p>Revenue grew by twelve percent across every region this quarter.</p>\
         <table style='border-collapse:collapse'><tr>\
         <td style='border:1px solid #333;padding:6px'>Region North</td>\
         <td style='border:2px dashed #900;background:#fde;padding:6px'>Region South</td>\
         </tr></table>\
         <div style='height:2400px;background:linear-gradient(#fff,#39c)'></div>\
         <p>Closing remarks on page three.</p></body>",
        "https://round-trip.test/",
    )
    .unwrap();
    let engine = Arc::new(Mutex::new(eng));
    let (event_tx, _event_rx) = mpsc::unbounded_channel();
    let mut session = Session::new(engine, event_tx);
    session.target_id = Some(id.to_string());
    let pdf = print_pdf(&mut session, json!({}))
        .await
        .expect("printToPDF");
    let dir = std::env::temp_dir().join(format!("webfold-pdf-rt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.pdf");
    std::fs::write(&path, &pdf).unwrap();
    let run = |tool: &str, args: &[&str]| {
        let out = std::process::Command::new(tool)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("{tool} must be on PATH: {e}"));
        assert!(
            out.status.success(),
            "{tool} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let p = path.to_str().unwrap();

    let info = run("pdfinfo", &[p]);
    let field = |key: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
            .unwrap_or_else(|| panic!("pdfinfo has no {key:?}: {info}"))
    };
    assert_eq!(field("Pages:"), "3");
    assert_eq!(field("Page size:"), "612 x 792 pts (letter)");
    assert_eq!(field("PDF version:"), "1.7");

    let text = run("pdftotext", &[p, "-"]);
    assert!(text.contains("Quarterly Report"), "{text}");
    assert!(text.contains("Revenue grew by twelve percent"), "{text}");
    assert!(text.contains("Region South"), "{text}");
    assert!(text.contains("Closing remarks on page three."), "{text}");

    run("qpdf", &["--check", p]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "timing benchmark; run explicitly in release"]
async fn cdp_print_to_pdf_throughput() {
    let mut body = String::from("<body style='margin:0;font-family:serif'>");
    for i in 0..60 {
        body.push_str(&format!(
            "<h2>Section {i}</h2><p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do \
             eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, \
             quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.</p>\
             <table border='1' style='border-collapse:collapse;width:100%'><tr>\
             <td style='border:1px solid #333;padding:4px'>cell {i}a</td>\
             <td style='border:2px dashed #900;background:#fde'>cell {i}b</td></tr></table>"
        ));
    }
    body.push_str("</body>");
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(id, &body, "https://bench.test/").unwrap();
    let engine = Arc::new(Mutex::new(eng));
    let (event_tx, _event_rx) = mpsc::unbounded_channel();
    let mut session = Session::new(engine, event_tx);
    session.target_id = Some(id.to_string());
    let pages = {
        let pdf = print_pdf(&mut session, json!({}))
            .await
            .expect("printToPDF");
        String::from_utf8_lossy(&pdf)
            .matches("/Type /Page ")
            .count()
    };
    let mut rates = Vec::new();
    for _ in 0..5 {
        let t = std::time::Instant::now();
        print_pdf(&mut session, json!({}))
            .await
            .expect("printToPDF");
        rates.push(pages as f64 / t.elapsed().as_secs_f64());
    }
    rates.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "printToPDF throughput: {pages} pages, median {:.1} pages/s",
        rates[2]
    );
}

#[tokio::test]
async fn cdp_capabilities_method_reports_three_classes() {
    let mut session = fresh_session();
    let v = dispatch(&mut session, "webfold.getCapabilities", json!({}))
        .await
        .unwrap();
    assert_eq!(v["wildcard"], false);
    let has = |class: &str, m: &str| v[class].as_array().unwrap().iter().any(|x| x == m);
    assert!(has("implemented", "Page.navigate"));
    assert!(has("implemented", "Network.setCacheDisabled"));
    assert!(!has("noop", "Network.setCacheDisabled"));
    assert!(has("implemented", "Network.setUserAgentOverride"));
    assert!(has("implemented", "Page.printToPDF"));
    assert!(!has("unsupported", "Page.printToPDF"));
    assert!(capabilities_json().contains("\"implemented\""));
}

async fn start_server() -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral");
    let addr = listener.local_addr().expect("addr");
    let task = tokio::spawn(serve_listener(Engine::new(), listener));
    (addr, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cdp_server_survives_many_sequential_messages_over_one_connection() {
    // Regression for the recursive `message_loop`: on a82bef8 the worker thread overflowed its
    // stack and the process aborted after ~35 messages (debug build).
    use futures_util::{SinkExt, StreamExt};
    let (addr, task) = start_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
        .await
        .expect("connect");
    for id in 1..=600u64 {
        ws.send(WsMessage::Text(
            json!({"id": id, "method": "Browser.getVersion"})
                .to_string()
                .into(),
        ))
        .await
        .expect("send");
        let reply = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("reply within 5s")
            .expect("stream open")
            .expect("frame");
        let v: Value = serde_json::from_str(reply.to_text().expect("text")).expect("json");
        assert_eq!(v["id"], id);
        assert!(v["result"]["product"].is_string());
    }
    // An unknown method over the wire is an error response, not a result.
    ws.send(WsMessage::Text(
        json!({"id": 9001, "method": "Bogus.method"})
            .to_string()
            .into(),
    ))
    .await
    .expect("send");
    let reply = ws.next().await.expect("open").expect("frame");
    let v: Value = serde_json::from_str(reply.to_text().expect("text")).expect("json");
    assert_eq!(v["error"]["code"], -32601);
    assert!(v.get("result").is_none());
    task.abort();
}

#[test]
fn boolean_attributes_do_not_swallow_the_next_attribute() {
    // Regression: `<input readonly value="x">` parsed as `readonly="value=\"x\""`, losing the
    // value (and `<input disabled id=d>` lost its id), which broke focus, typing and forms.
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(
        id,
        r#"<html><body><input id="ro" readonly value="fixed"><input disabled id="d" value="x"></body></html>"#,
        "about:blank",
    )
    .unwrap();
    let (ro, d) = eng
        .with_document(id, |doc| {
            (doc.get_element_by_id("ro"), doc.get_element_by_id("d"))
        })
        .unwrap();
    let ro = ro.expect("id after a boolean attribute");
    let d = d.expect("id after a boolean attribute");
    eng.with_document(id, |doc| {
        assert_eq!(doc.elements[ro].attr("value"), Some("fixed"));
        assert_eq!(doc.elements[ro].attr("readonly"), Some(""));
        assert_eq!(doc.elements[d].attr("disabled"), Some(""));
        assert_eq!(doc.elements[d].attr("value"), Some("x"));
    })
    .unwrap();
}

/// Names that are the left-hand side of match arms (`"a" | "b" => ...`) inside the function
/// that begins at `marker` in `src`, up to the next `marker_end`.
fn arm_names(src: &str, marker: &str, marker_end: &str) -> Vec<String> {
    let start = src.find(marker).expect("function marker");
    let body = &src[start..];
    let end = body[marker.len()..]
        .find(marker_end)
        .map_or(body.len(), |e| e + marker.len());
    let mut out = Vec::new();
    let mut in_pattern = false;
    for line in body[..end].lines() {
        let t = line.trim_start();
        if !(in_pattern || t.starts_with('"') || t.starts_with("| \"")) {
            continue;
        }
        let lhs = match t.split_once("=>") {
            Some((l, _)) => {
                in_pattern = false;
                l
            }
            None => {
                in_pattern = true;
                t
            }
        };
        for alt in lhs.split('|') {
            let a = alt.trim().trim_matches('"');
            if !a.is_empty() && !a.contains(' ') && !a.contains('(') {
                out.push(a.to_string());
            }
        }
    }
    out
}

#[test]
fn cdp_in_page_function_surface_matches_the_native_implementations() {
    use super::pw;
    let injected = include_str!("../pw/injected.rs");
    let mut arms = arm_names(
        injected,
        "fn injected_method(",
        "pub(super) fn eval_source(",
    );
    arms.sort();
    arms.dedup();
    let mut listed: Vec<String> = pw::INJECTED_METHODS
        .iter()
        .map(ToString::to_string)
        .collect();
    listed.sort();
    assert_eq!(
        arms, listed,
        "InjectedScript methods: report vs injected_method arms"
    );
    let mut utils = arm_names(injected, "fn utils_method(", "fn injected_method(");
    utils.sort();
    let mut listed_utils: Vec<String> =
        pw::INJECTED_UTILS.iter().map(ToString::to_string).collect();
    listed_utils.sort();
    assert_eq!(utils, listed_utils, "injected.utils members");
    // every selector engine name is spelled out in the resolver
    for e in pw::SELECTOR_ENGINES {
        assert!(
            injected.contains(&format!("\"{e}\"")),
            "engine {e} is not handled in injected.rs"
        );
    }
    // Puppeteer util members: method arms plus poller constructors
    let pup = include_str!("../pw/puppeteer.rs");
    let mut names = arm_names(pup, "pub(super) fn puppeteer_method(", "\n}\n");
    names.extend(["MutationPoller", "RAFPoller", "IntervalPoller"].map(String::from));
    names.sort();
    names.dedup();
    let mut listed_p: Vec<String> = pw::PUPPETEER_UTIL.iter().map(ToString::to_string).collect();
    listed_p.sort();
    assert_eq!(names, listed_p, "PuppeteerUtil members");
    // the report carries it
    let report = super::caps::capability_report();
    assert_eq!(
        report["inPageFunctions"]["playwright"]["injectedScript"]
            .as_array()
            .map(Vec::len),
        Some(pw::INJECTED_METHODS.len())
    );
    assert!(report["inPageFunctions"]["notSupported"]
        .as_array()
        .is_some_and(|a| !a.is_empty()));
}

// ─── WebMCP: the page's declarative and imperative tools over CDP ───────────

const WEBMCP_PAGE: &str = r#"<html><body>
    <form toolname="search" tooldescription="Search" action="/search" method="get">
      <input id="q" name="q" required>
    </form></body></html>"#;

/// A session on a page with one declarative form and one imperative tool (`greet`), registered
/// through the page's `navigator.modelContext` the way a page script would.
fn webmcp_session() -> (Session, mpsc::UnboundedReceiver<Value>) {
    let (event_tx, event_rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("https://shop.test/");
    eng.set_page_html(id, WEBMCP_PAGE, "https://shop.test/")
        .expect("page html");
    crate::cdp::call_page_function(
        &mut eng,
        id,
        r#"() => { navigator.modelContext.registerTool({name: "greet", description: "Greet",
            execute: async (input) => "hi " + input.who}) }"#,
        &[],
    )
    .expect("register");
    let mut session = Session::new(Arc::new(Mutex::new(eng)), event_tx);
    session.target_id = Some(id.to_string());
    (session, event_rx)
}

#[tokio::test]
async fn cdp_webmcp_enable_emits_the_page_tools() {
    let (mut session, mut events) = webmcp_session();
    dispatch(&mut session, "WebMCP.enable", json!({}))
        .await
        .expect("WebMCP.enable is implemented");

    let update = std::iter::from_fn(|| events.try_recv().ok())
        .find(|msg| msg["method"] == "WebMCP.toolsUpdated")
        .expect("WebMCP.toolsUpdated is emitted on enable");
    let names: Vec<&str> = update["params"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["search", "greet"]);
    assert_eq!(
        update["params"]["tools"][0]["inputSchema"]["required"],
        json!(["q"])
    );
}

#[tokio::test]
async fn cdp_webmcp_list_and_invoke_an_imperative_tool() {
    let (mut session, _events) = webmcp_session();
    let listed = dispatch(&mut session, "WebMCP.listTools", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["tools"][1]["name"], "greet");

    let invoked = dispatch(
        &mut session,
        "WebMCP.invokeTool",
        json!({"toolName": "greet", "input": {"who": "ada"}}),
    )
    .await
    .unwrap();
    assert_eq!(invoked["kind"], "imperative");
    assert_eq!(invoked["result"], "hi ada");
}

#[tokio::test]
async fn cdp_webmcp_invokes_a_declarative_form_without_submitting_when_asked() {
    let (mut session, _events) = webmcp_session();
    let applied = dispatch(
        &mut session,
        "WebMCP.invokeTool",
        json!({"toolName": "search", "input": {"q": "kettle"}, "submit": false}),
    )
    .await
    .unwrap();
    assert_eq!(applied["submitted"], false);
    assert_eq!(applied["tool"], "search");
}

#[tokio::test]
async fn cdp_webmcp_refuses_an_unknown_tool_and_a_missing_name() {
    let (mut session, _events) = webmcp_session();
    let (code, msg) = dispatch(
        &mut session,
        "WebMCP.invokeTool",
        json!({"toolName": "nope", "input": {}}),
    )
    .await
    .expect_err("unknown tool");
    assert_eq!(code, -32000);
    assert!(msg.contains("no"), "{msg}");

    let (code, _) = dispatch(&mut session, "WebMCP.invokeTool", json!({"input": {}}))
        .await
        .expect_err("missing toolName");
    assert_eq!(code, -32602);
}

#[tokio::test]
async fn cdp_webmcp_disable_is_acknowledged() {
    let (mut session, _events) = webmcp_session();
    dispatch(&mut session, "WebMCP.disable", json!({}))
        .await
        .expect("WebMCP.disable answers");
}

/// The three-page document of the page-count tests: 2500 CSS px at the default 740 px width.
async fn three_page_session() -> Session {
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    eng.set_page_html(
        id,
        "<body style='margin:0'><div style='height:2500px;background:#c03'>x</div></body>",
        "https://print.test/",
    )
    .unwrap();
    let engine = Arc::new(Mutex::new(eng));
    let (event_tx, _event_rx) = mpsc::unbounded_channel();
    let mut session = Session::new(engine, event_tx);
    session.target_id = Some(id.to_string());
    session
}

#[tokio::test]
async fn cdp_print_to_pdf_selects_pages_as_the_proven_kernels_do() {
    let mut session = three_page_session().await;
    let count = |pdf: &[u8]| String::from_utf8_lossy(pdf).matches("/Type /Page ").count();

    // D2: a range past the end is cut at the last page, not refused.
    let pdf = print_pdf(&mut session, json!({ "pageRanges": "1-5" }))
        .await
        .expect("1-5 on three pages");
    assert_eq!(count(&pdf), 3);
    // D1: repeats and request order do not print a page twice or out of order.
    let pdf = print_pdf(&mut session, json!({ "pageRanges": "3,1,1" }))
        .await
        .expect("3,1,1");
    assert_eq!(count(&pdf), 2);
    // D4: open ends, empty items and a trailing comma are accepted.
    let pdf = print_pdf(&mut session, json!({ "pageRanges": "1,,3," }))
        .await
        .expect("1,,3,");
    assert_eq!(count(&pdf), 2);
    let pdf = print_pdf(&mut session, json!({ "pageRanges": "2-" }))
        .await
        .expect("2-");
    assert_eq!(count(&pdf), 2);
    // D3: an end above MAX_PAGES is a valid u32 and is capped at the page count.
    let pdf = print_pdf(&mut session, json!({ "pageRanges": "1-20000" }))
        .await
        .expect("1-20000");
    assert_eq!(count(&pdf), 3);
    // A range that names no page is refused with -32602 (code 2), a syntax error too.
    let err = print_pdf(&mut session, json!({ "pageRanges": "9" }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
    assert!(err.1.contains("exceeds page count"), "{}", err.1);
    let err = print_pdf(&mut session, json!({ "pageRanges": "3-1" }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
    assert!(err.1.contains("syntax error"), "{}", err.1);
}

#[tokio::test]
async fn cdp_print_to_pdf_refuses_wrong_types_and_unbounded_lengths() {
    let mut session = three_page_session().await;
    // D8: a number pageRanges and a string landscape are invalid params, not defaults.
    for params in [
        json!({ "pageRanges": 3 }),
        json!({ "landscape": "true" }),
        json!({ "printBackground": "yes" }),
    ] {
        let err = print_pdf(&mut session, params.clone()).await.unwrap_err();
        assert_eq!(err.0, -32602, "{params}");
    }
    // D6: a sheet whose points do not fit in 64 bits is refused, not written with 300 digits.
    let err = print_pdf(&mut session, json!({ "paperWidth": 1e300 }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
    // The scale bounds are checked on the millionths the kernel decides.
    let err = print_pdf(&mut session, json!({ "scale": 2.5 }))
        .await
        .unwrap_err();
    assert_eq!(err.0, -32602);
}
