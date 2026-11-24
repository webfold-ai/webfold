use super::*;

#[test]
fn engine_creates_pages() {
    let mut engine = Engine::new();
    let _id = engine.new_page("https://example.com/");
    assert_eq!(engine.active_pages(), 1);
}

#[test]
fn engine_closes_pages() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://example.com/");
    engine.close_page(id);
    assert_eq!(engine.active_pages(), 0);
}

#[test]
fn evaluate_simple_expression() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    let result = engine.evaluate(id, "42").unwrap();
    assert_eq!(result, Value::Num(42));
}

#[test]
fn evaluate_arithmetic() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    let result = engine.evaluate(id, "1 + 2").unwrap();
    // (Add 1) 2 = 3 — after fold + eval
    assert_eq!(result, Value::Num(3));
}

#[test]
fn cone_stats_available() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    engine.evaluate(id, "K").unwrap();
    let stats = engine.cone_stats(id);
    assert!(stats.is_some());
    if let Some(s) = stats {
        assert!(s.cone_fraction > 0.0);
    }
}

#[test]
fn script_extraction() {
    let html =
        r#"<html><script>console.log("hello")</script><body onload="setup()"></body></html>"#;
    let scripts = extract_scripts(html);
    assert!(!scripts.is_empty());
}

#[test]
fn blocked_origin_affects_fetch() {
    let mut engine = Engine::new();
    engine.block_origin("https://evil.com");
    let syscall = &engine.syscalls;
    assert!(syscall.blocked_origins.has(&"https://evil.com".to_string()));
}

#[test]
fn engine_fetch_and_render_static_html() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    // We can't actually fetch, but we can check the page structure: a new page shows an empty document, as Chrome's does.
    assert!(engine.page_document(id).is_some());
    assert_eq!(engine.query(id, "body").as_deref(), Some(""));
}

#[test]
fn evaluate_console_log() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    engine.evaluate(id, "console.log(\"test\")").ok();
    let console = engine.console(id);
    assert!(console.is_some());
}

#[test]
fn evaluate_statement_sequence() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    let result = engine.evaluate(id, "var x = 5; x + 3").unwrap();
    assert_eq!(result, Value::Num(8));
}

#[test]
fn evaluate_dom_gets_document_and_navigator() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><head><title>Webfold</title></head><body><main id="app">Hello</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    assert_eq!(
        engine.evaluate(id, "document.title").unwrap(),
        Value::Str("Webfold".to_string())
    );
    match engine.evaluate(id, "navigator.userAgent").unwrap() {
        Value::Str(ua) => assert!(ua.contains("webfold/")),
        other => panic!("expected user-agent string, got {other:?}"),
    }
}

#[test]
fn evaluate_dom_call_and_mutation_through_one_bridge() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><main id="app">Hello</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#app").textContent"##)
            .unwrap(),
        Value::Str("Hello".to_string())
    );
    assert_eq!(
        engine
            .evaluate(
                id,
                r##"document.querySelector("#app").setAttribute("data-ok","yes")"##
            )
            .unwrap(),
        Value::Str("yes".to_string())
    );
    assert_eq!(
        engine
            .evaluate(
                id,
                r##"document.querySelector("#app").getAttribute("data-ok")"##
            )
            .unwrap(),
        Value::Str("yes".to_string())
    );
}

#[test]
fn event_listener_click_mutates_dom() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html =
        r#"<html><body><button id="btn">Go</button><main id="out">Idle</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
            .evaluate(
                id,
                r##"document.querySelector("#btn").addEventListener("click", function(){ document.querySelector("#out").textContent = "Clicked" }); document.querySelector("#btn").click()"##,
            )
            .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#out").textContent"##)
            .unwrap(),
        Value::Str("Clicked".to_string())
    );
}

#[test]
fn arrow_event_listener_click_mutates_dom() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html =
        r#"<html><body><button id="btn">Go</button><main id="out">Idle</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
            .evaluate(
                id,
                r##"document.querySelector("#btn").addEventListener("click", () => { document.querySelector("#out").textContent = "Arrow" }); document.querySelector("#btn").click()"##,
            )
            .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#out").textContent"##)
            .unwrap(),
        Value::Str("Arrow".to_string())
    );
}

#[test]
fn inline_onclick_dispatches_through_event_queue() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><button id="btn" onclick="document.querySelector('#out').textContent = 'Inline'">Go</button><main id="out">Idle</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
        .evaluate(id, r##"document.querySelector("#btn").click()"##)
        .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#out").textContent"##)
            .unwrap(),
        Value::Str("Inline".to_string())
    );
}

#[test]
fn set_timeout_runs_on_tokio_queue() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><main id="out">Idle</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
            .evaluate(
                id,
                r##"setTimeout(function(){ document.querySelector("#out").textContent = "Timed" }, 1)"##,
            )
            .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#out").textContent"##)
            .unwrap(),
        Value::Str("Timed".to_string())
    );
}

#[test]
fn clear_timeout_removes_pending_callback() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><main id="out">Idle</main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
            .evaluate(
                id,
                r##"setTimeout(function(){ document.querySelector("#out").textContent = "Late" }, 10); clearTimeout(1)"##,
            )
            .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#out").textContent"##)
            .unwrap(),
        Value::Str("Idle".to_string())
    );
}

#[test]
fn create_append_and_remove_child_with_local_node_refs() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><main id="root"></main></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
        .evaluate(
            id,
            r##"
                var el = document.createElement("section");
                el.id = "made";
                el.className = "card";
                el.classList.add("active");
                var text = document.createTextNode("Hydrated");
                el.appendChild(text);
                document.querySelector("#root").appendChild(el)
                "##,
        )
        .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#made").textContent"##)
            .unwrap(),
        Value::Str("Hydrated".to_string())
    );
    assert_eq!(
        engine
            .evaluate(
                id,
                r##"document.querySelector("#made").classList.contains("active")"##
            )
            .unwrap(),
        Value::Bool(true)
    );

    engine
        .evaluate(
            id,
            r##"
                var root = document.querySelector("#root");
                var made = document.querySelector("#made");
                root.removeChild(made)
                "##,
        )
        .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#root").textContent"##)
            .unwrap(),
        Value::Str(String::new())
    );
}

#[test]
fn document_body_append_child_is_resolved_path_data() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
        .evaluate(
            id,
            r##"
                var el = document.createElement("main");
                el.id = "app";
                el.textContent = "Body mount";
                document.body.appendChild(el)
                "##,
        )
        .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"document.querySelector("#app").textContent"##)
            .unwrap(),
        Value::Str("Body mount".to_string())
    );
}

#[test]
fn dynamic_script_dom_mutation_renders_into_markdown() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let html = r#"<html><body><div id="root"></div></body></html>"#;
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(html, "https://site.test/"));

    engine
        .evaluate(
            id,
            r##"
                var p = document.createElement("p");
                p.textContent = "Hydrated dynamic content from algebraic engine";
                document.querySelector("#root").appendChild(p);
                "##,
        )
        .unwrap();

    let page = engine.pages.get(&id).unwrap();
    let rendered_html = page
        .document
        .as_ref()
        .map(crate::dom::Document::serialize_html)
        .unwrap();
    assert!(rendered_html.contains("Hydrated dynamic content from algebraic engine"));

    let blocks = crate::to_blocks(&rendered_html, "https://site.test/");
    let (md, _, _) = crate::render(&blocks, None, 1);
    assert!(md.contains("Hydrated dynamic content from algebraic engine"));
}

#[test]
fn storage_cookie_and_history_are_page_state() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/app/index.html");
    engine.pages.get_mut(&id).unwrap().document = Some(build_dom_tree(
        "<html><body></body></html>",
        "https://site.test/app/",
    ));

    engine
        .evaluate(
            id,
            r##"
                localStorage.setItem("token", "abc");
                sessionStorage.setItem("route", "home");
                document.cookie = "sid=42; path=/";
                history.pushState({}, "", "/dashboard");
                localStorage.getItem("token")
                "##,
        )
        .unwrap();

    assert_eq!(
        engine
            .evaluate(id, r##"localStorage.getItem("token")"##)
            .unwrap(),
        Value::Str("abc".to_string())
    );
    assert_eq!(
        engine
            .evaluate(id, r##"sessionStorage.getItem("route")"##)
            .unwrap(),
        Value::Str("home".to_string())
    );
    assert_eq!(
        engine.evaluate(id, "document.cookie").unwrap(),
        Value::Str("sid=42".to_string())
    );
    assert_eq!(
        engine.evaluate(id, "location.pathname").unwrap(),
        Value::Str("/dashboard".to_string())
    );
    assert_eq!(
        engine.evaluate(id, "history.length").unwrap(),
        Value::Num(2)
    );

    engine.evaluate(id, "history.back()").unwrap();
    assert_eq!(
        engine.evaluate(id, "location.pathname").unwrap(),
        Value::Str("/app/index.html".to_string())
    );

    engine
        .evaluate(id, r##"location.replace("/replaced")"##)
        .unwrap();
    assert_eq!(
        engine.evaluate(id, "location.pathname").unwrap(),
        Value::Str("/replaced".to_string())
    );
    assert_eq!(
        engine.evaluate(id, "history.length").unwrap(),
        Value::Num(2)
    );
}

#[test]
fn wasm_sandbox_hook_registers_through_syscall() {
    // `wasm.instantiate` parses and executes real WASM bytecode (previously a
    // placeholder regardless of input). This is the minimal
    // `(param i32 i32) (result i32) local.get 0; local.get 1; i32.add` module.
    let module_hex: String = [
        0x00u8, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7F, 0x7F,
        0x01, 0x7F, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00,
        0x0A, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6A, 0x0B,
    ]
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();

    let mut engine = Engine::new();
    let id = engine.new_page("https://site.test/");
    let handle = engine.wasm_sandbox(id, &module_hex).unwrap();
    assert!(handle.starts_with("wasm_inst_"), "got {handle:?}");

    let result = engine
        .syscalls
        .invoke(
            "wasm.call",
            &[handle, "add".into(), "i32:3".into(), "i32:4".into()],
            "https://site.test/",
        )
        .unwrap();
    assert_eq!(
        result, "i32:7",
        "the registered instance must actually execute, not echo a placeholder"
    );

    let effects = engine.effect_log();
    assert!(effects.iter().any(
        |e| matches!(e, crate::syscall::SyscallEffect::Wasm { module, .. } if module == &module_hex)
    ));
}

#[test]
fn document_state_that_clients_poll_is_defined() {
    let mut engine = Engine::new();
    let id = engine.new_page("about:blank");
    assert_eq!(
        engine.evaluate(id, "document.readyState").unwrap(),
        Value::Str("complete".into())
    );
    assert_eq!(
        engine.evaluate(id, "document.visibilityState").unwrap(),
        Value::Str("visible".into())
    );
    assert_eq!(
        engine.evaluate(id, "document.contentType").unwrap(),
        Value::Str("text/html".into())
    );
}
