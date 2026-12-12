//! Behaviour of page scripts' requests and fidelity of the render, each through the collector with an in-memory site.

use super::*;
use crate::fetch::{FetchBackend, FetchResponse};
use crate::seo_probe::AuditOptions;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

const SITE: &str = "https://site.test";

/// One served answer: status, body, and how long the backend takes to answer it.
#[derive(Clone)]
struct Route {
    status: u16,
    body: Vec<u8>,
    delay: Duration,
}

fn route(status: u16, body: &str) -> Route {
    Route {
        status,
        body: body.as_bytes().to_vec(),
        delay: Duration::ZERO,
    }
}

#[derive(Default)]
struct SiteBackend {
    routes: HashMap<String, Route>,
    log: Mutex<Vec<String>>,
}

impl FetchBackend for SiteBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if let Ok(mut log) = self.log.lock() {
                log.push(url.to_string());
            }
            let r = self.routes.get(url).cloned().unwrap_or(Route {
                status: 404,
                body: Vec::new(),
                delay: Duration::ZERO,
            });
            if !r.delay.is_zero() {
                tokio::time::sleep(r.delay).await;
            }
            Ok(FetchResponse {
                status: r.status,
                headers: vec![("content-type".to_string(), "text/plain".to_string())],
                body: r.body,
            })
        })
    }
}

/// Render `html` at `/` of the test site with `routes`, under `options`. Returns the facts and every URL the backend saw.
fn render_with(
    html: &str,
    routes: &[(&str, Route)],
    options: &AuditOptions,
) -> (RenderFacts, Vec<String>) {
    let backend = SiteBackend {
        routes: routes
            .iter()
            .map(|(p, r)| (format!("{SITE}{p}"), r.clone()))
            .collect(),
        log: Mutex::new(Vec::new()),
    };
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &backend,
        start: SITE,
        origin: SITE,
        options,
    };
    let url = format!("{SITE}/");
    let page = CrawledPage {
        final_url: None,
        analysis: crate::seo::analyze(&url, &url, "", html),
        url,
        status: 200,
        html: html.to_string(),
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        fetch_ms: 1,
        ..Default::default()
    };
    let facts = collect(&cx, std::slice::from_ref(&page)).remove(0);
    let asked = backend.log.lock().map(|l| l.clone()).unwrap_or_default();
    (facts, asked)
}

fn live() -> AuditOptions {
    AuditOptions::default()
}

fn page_with(body: &str) -> String {
    format!("<html><head><title>t</title></head><body>{body}</body></html>")
}

fn assert_ran(f: &RenderFacts) {
    assert!(f.ran, "not run: {:?}", f.error);
}

#[test]
fn fetch_get_goes_through_the_backend_and_renders_its_content() {
    let html = page_with(
        r#"<div id="out"></div><script>fetch("/data.json").then(function(r){return r.json()}).then(function(d){
          var p = document.createElement("p"); p.textContent = "ITEM " + d.item; document.getElementById("out").appendChild(p);
        });</script>"#,
    );
    let (f, asked) = render_with(
        &html,
        &[("/data.json", route(200, r#"{"item":"alpha"}"#))],
        &live(),
    );
    assert_ran(&f);
    assert!(asked.contains(&format!("{SITE}/data.json")), "{asked:?}");
    assert!(
        f.rendered_html.contains("ITEM alpha"),
        "{}",
        f.rendered_html
    );
    assert_eq!(f.script_requests.len(), 1);
    assert_eq!(f.script_requests[0].kind, "fetch");
    assert_eq!(f.script_requests[0].blocked, None);
}

#[test]
fn xhr_get_callback_content_reaches_the_rendered_dom() {
    let html = page_with(
        r#"<div id="out"></div><script>var x = new XMLHttpRequest(); x.open("GET", "/xhr.txt");
        x.onload = function(){ var p = document.createElement("p"); p.textContent = "XHR " + x.responseText; document.getElementById("out").appendChild(p); };
        x.send();</script>"#,
    );
    let (f, asked) = render_with(&html, &[("/xhr.txt", route(200, "hello"))], &live());
    assert_ran(&f);
    assert!(asked.contains(&format!("{SITE}/xhr.txt")), "{asked:?}");
    assert!(f.rendered_html.contains("XHR hello"), "{}", f.rendered_html);
    assert!(f
        .script_requests
        .iter()
        .any(|r| r.kind == "xhr" && r.blocked.is_none()));
}

#[test]
fn xhr_post_is_not_sent_and_the_page_gets_an_error() {
    let html = page_with(
        r#"<script>var x = new XMLHttpRequest(); x.open("POST", "/save"); x.onerror = function(){ document.body.setAttribute("data-err", "1"); }; x.send("a=1");</script>"#,
    );
    let (f, asked) = render_with(&html, &[("/save", route(200, "ok"))], &live());
    assert_ran(&f);
    assert!(!asked.iter().any(|u| u.ends_with("/save")), "{asked:?}");
    assert!(
        f.rendered_html.contains("data-err=\"1\""),
        "{}",
        f.rendered_html
    );
    assert!(f
        .script_requests
        .iter()
        .any(|r| r.kind == "xhr" && r.blocked == Some("method")));
}

#[test]
fn fetch_post_is_not_sent_by_default() {
    let html = page_with(
        r#"<script>fetch("/api", {method: "POST", body: "x=1"}).catch(function(e){ document.body.setAttribute("data-err", "1"); });</script>"#,
    );
    let (f, asked) = render_with(&html, &[("/api", route(200, "ok"))], &live());
    assert_ran(&f);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(f.rendered_html.contains("data-err=\"1\""));
    assert!(f
        .script_requests
        .iter()
        .any(|r| r.blocked == Some("method")));
}

#[test]
fn put_patch_and_delete_are_never_sent_even_with_script_post() {
    let mut options = AuditOptions::offline();
    options.script_post = true;
    let html = page_with(
        r#"<script>["PUT", "PATCH", "DELETE"].forEach(function(m){ fetch("/r", {method: m}).catch(function(){}); });</script>"#,
    );
    let (f, asked) = render_with(&html, &[("/r", route(200, "ok"))], &options);
    assert_ran(&f);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(
        f.script_requests
            .iter()
            .filter(|r| r.blocked == Some("method"))
            .count(),
        3
    );
}

#[test]
fn post_with_script_post_and_no_live_network_is_not_sent() {
    let mut options = AuditOptions::offline();
    options.script_post = true;
    let html = page_with(
        r#"<script>fetch("/api", {method: "POST", body: "x"}).catch(function(){});</script>"#,
    );
    let (f, asked) = render_with(&html, &[("/api", route(200, "ok"))], &options);
    assert_ran(&f);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(
        f.script_requests[0].blocked, None,
        "allowed method, refused by the network policy"
    );
}

#[test]
fn dynamically_inserted_script_runs_and_its_content_appears() {
    let html = page_with(
        r#"<div id="out"></div><script>var s = document.createElement("script"); s.src = "/late.js"; document.body.appendChild(s);</script>"#,
    );
    let (f, asked) = render_with(
        &html,
        &[(
            "/late.js",
            route(
                200,
                r#"document.getElementById("out").textContent = "LATE RAN";"#,
            ),
        )],
        &live(),
    );
    assert_ran(&f);
    assert!(asked.contains(&format!("{SITE}/late.js")), "{asked:?}");
    assert!(f.rendered_html.contains("LATE RAN"), "{}", f.rendered_html);
}

#[test]
fn two_classic_scripts_share_functions_and_vars() {
    let html = page_with(
        r#"<script>function greet(){ return "hi"; } var x = 1;</script><script>document.body.setAttribute("data-g", greet() + x);</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-g=\"hi1\""),
        "{}",
        f.rendered_html
    );
}

#[test]
#[ignore = "runtime gap: top-level let/const/class are also properties of window (src/cdp/pw)"]
fn top_level_let_const_class_are_visible_later_but_not_on_window() {
    let html = page_with(
        r#"<script>let a = 1; const b = 2; class C {}</script><script>document.body.setAttribute("data-s", String(a + b) + (typeof C) + (typeof window.a) + (typeof window.b) + (typeof window.C));</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html
            .contains("data-s=\"3functionundefinedundefined\""),
        "{}",
        f.rendered_html
    );
}

#[test]
#[ignore = "runtime gap: document.readyState has no 'interactive' (src/cdp/pw/host_window.rs)"]
fn ready_state_and_lifecycle_events_run_in_browser_order() {
    let html = page_with(
        r#"<script>document.body.setAttribute("data-rs", document.readyState);
        document.addEventListener("DOMContentLoaded", function(){ document.body.setAttribute("data-dcl", document.readyState); });
        window.addEventListener("load", function(){ document.body.setAttribute("data-load", document.readyState); });</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-rs=\"loading\""),
        "{}",
        f.rendered_html
    );
    assert!(
        f.rendered_html.contains("data-dcl=\"interactive\""),
        "{}",
        f.rendered_html
    );
    assert!(
        f.rendered_html.contains("data-load=\"complete\""),
        "{}",
        f.rendered_html
    );
}

#[test]
fn document_current_script_is_the_running_script_element() {
    let html = page_with(
        r#"<script id="s1">document.body.setAttribute("data-cs", document.currentScript.id);</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-cs=\"s1\""),
        "{}",
        f.rendered_html
    );
}

fn has(f: &RenderFacts, needle: &str) {
    assert!(
        f.rendered_html.contains(needle),
        "missing {needle}: {}",
        f.rendered_html
    );
}

#[test]
fn current_script_is_the_external_script_element_while_it_runs() {
    let html = page_with(r#"<script id="ext1" src="/ext.js"></script>"#);
    let (f, _) = render_with(
        &html,
        &[(
            "/ext.js",
            route(
                200,
                r#"document.body.setAttribute("data-ext", document.currentScript ? document.currentScript.tagName : "none");"#,
            ),
        )],
        &live(),
    );
    assert_ran(&f);
    has(&f, "data-ext=\"SCRIPT\"");
}

#[test]
fn current_script_is_the_dynamic_inline_script_and_the_outer_one_is_restored() {
    // the inner script is inserted while the outer one runs: it sees itself, and the outer script sees itself again
    // once the inner one is done
    let html = page_with(
        r#"<script id="outer">
        var inner = document.createElement("script");
        inner.id = "inner";
        inner.text = 'document.body.setAttribute("data-in", document.currentScript.id)';
        document.body.setAttribute("data-before", document.currentScript.id);
        document.body.appendChild(inner);
        document.body.setAttribute("data-after", document.currentScript.id);
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    has(&f, "data-before=\"outer\"");
    has(&f, "data-in=\"inner\"");
    has(&f, "data-after=\"outer\"");
}

#[test]
fn current_script_is_null_for_a_module_script() {
    let html = page_with(
        r#"<script type="module">document.body.setAttribute("data-mod", String(document.currentScript));</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    has(&f, "data-mod=\"null\"");
}

#[test]
fn current_script_is_null_in_callbacks_that_run_after_the_script() {
    let html = page_with(
        r#"<script id="s">
        document.body.setAttribute("data-now", String(document.currentScript && document.currentScript.id));
        setTimeout(function(){ document.body.setAttribute("data-timer", String(document.currentScript)); }, 0);
        Promise.resolve().then(function(){ document.body.setAttribute("data-job", String(document.currentScript)); });
        document.addEventListener("DOMContentLoaded", function(){ document.body.setAttribute("data-dcl", String(document.currentScript)); });
        </script>
        <script>document.body.setAttribute("data-top", String(document.currentScript === null));</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    has(&f, "data-now=\"s\"");
    has(&f, "data-job=\"null\"");
    has(&f, "data-timer=\"null\"");
    has(&f, "data-dcl=\"null\"");
    has(&f, "data-top=\"false\"");
}

#[test]
fn sveltekit_boot_snippet_reads_current_script_parent_element() {
    // The shape SvelteKit writes into every page: a block that finds its mount point from the script's own position.
    let html = page_with(
        r#"<div id="svelte-host" style="display: contents"><script>
        {
          const element = document.currentScript.parentElement;
          element.setAttribute("data-booted", element.id);
          globalThis.__sveltekit_boot = { base: "", element };
        }
        </script></div>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-booted=\"svelte-host\"");
}

#[test]
fn module_script_imports_through_the_audit_backend() {
    let html = page_with(
        r#"<script type="module" src="/main.mjs"></script><script type="module">import { v } from "/lib.mjs"; document.body.setAttribute("data-inline-mod", v);</script>"#,
    );
    let (f, asked) = render_with(
        &html,
        &[
            (
                "/main.mjs",
                route(
                    200,
                    r#"import { v } from "./lib.mjs"; document.body.setAttribute("data-ext-mod", v + ":" + String(document.currentScript));"#,
                ),
            ),
            ("/lib.mjs", route(200, r#"export const v = "lib";"#)),
        ],
        &live(),
    );
    assert_ran(&f);
    has(&f, "data-ext-mod=\"lib:null\"");
    has(&f, "data-inline-mod=\"lib\"");
    assert!(asked.contains(&format!("{SITE}/lib.mjs")), "{asked:?}");
}

#[test]
fn an_undeclared_name_assigned_in_a_block_or_function_is_a_global() {
    // SvelteKit's boot script writes `__sveltekit_x = {...}` as the first statement of a `{ }` block, and its modules
    // read it back as `globalThis.__sveltekit_x`
    let html = page_with(
        r#"<script>{ blockGlobal = {a: 1}; } (function(){ fnGlobal = 2; })();</script>
           <script>document.body.setAttribute("data-g", [typeof globalThis.blockGlobal, typeof window.fnGlobal, typeof blockGlobal].join());</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    has(&f, "data-g=\"object,number,object\"");
}

#[test]
fn storage_is_a_property_of_window_as_well_as_a_global() {
    let html = page_with(
        r#"<script>window.localStorage.setItem("k", "v"); document.body.setAttribute("data-st", [window.localStorage.getItem("k"), typeof globalThis.sessionStorage, localStorage === window.localStorage].join());</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-st=\"v,object,true\"");
}

#[test]
fn a_url_converts_to_its_href_so_new_url_accepts_a_url() {
    // SvelteKit's router does `new URL(url)` on a `URL` before it matches a route
    let html = page_with(
        r#"<script>var u = new URL("/a/b?x=1#h", "https://site.test/base");
        var v = new URL(u); var w = new URL("c", u);
        document.body.setAttribute("data-u", [v.href, w.href, String(u), `${u}`, u + ""].join("|"));</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(
        &f,
        "data-u=\"https://site.test/a/b?x=1#h|https://site.test/a/c|https://site.test/a/b?x=1#h|https://site.test/a/b?x=1#h|https://site.test/a/b?x=1#h\"",
    );
}

#[test]
fn a_stylesheet_link_inserted_by_script_fires_load_or_error() {
    // Vite's preload helper awaits the `load` of a CSS `<link>` before it runs a route's module; without the event the
    // promise never settles and the app never mounts
    let html = page_with(
        r#"<script>
        function add(href, name) {
          var l = document.createElement("link"); l.rel = "stylesheet"; l.href = href;
          l.addEventListener("load", function(){ document.body.setAttribute(name, "load"); });
          l.addEventListener("error", function(){ document.body.setAttribute(name, "error"); });
          document.head.appendChild(l);
        }
        add("/ok.css", "data-ok"); add("/missing.css", "data-missing");
        </script>"#,
    );
    let (f, asked) = render_with(
        &html,
        &[("/ok.css", route(200, "body { color: red }"))],
        &live(),
    );
    assert_ran(&f);
    has(&f, "data-ok=\"load\"");
    has(&f, "data-missing=\"error\"");
    assert!(asked.contains(&format!("{SITE}/ok.css")), "{asked:?}");
}

#[test]
fn calling_an_array_element_or_a_computed_property_that_holds_a_function() {
    // `nodes[0]()` is how SvelteKit loads a route's component; it was `TypeError: 0 is not a function`
    let html = page_with(
        r#"<script>
        var out = [];
        var a = [function(){ return "A" + (this === a); }, () => "arrow"];
        out.push(a[0](), a[1]());
        var k = 0; out.push(a[k]());
        var o = { er: a, m: function(){ return "m" + (this === o); } };
        out.push(o.er[0](), o["m"]());
        var xs = [1]; xs["push"](2); out.push(xs.length);
        try { a[5](); } catch (e) { out.push(e.name); }
        document.body.setAttribute("data-call", out.join("|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    has(
        &f,
        "data-call=\"Atrue|arrow|Atrue|Atrue|mtrue|2|TypeError\"",
    );
}

#[test]
fn a_primitive_has_its_wrapper_constructor() {
    // a deep-clone helper in the GUI reads `value.constructor.name` for every value, strings included
    let html = page_with(
        r#"<script>document.body.setAttribute("data-ctor", ["".constructor.name, (1).constructor.name, true.constructor.name, "x".constructor === String, (2).constructor === Number, (10n).constructor.name].join());</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-ctor=\"String,Number,Boolean,true,true,BigInt\"");
}

#[test]
fn match_media_and_document_fonts_have_the_listener_apis_pages_use() {
    // the GUI's layout does `"addEventListener" in mql ? mql.addEventListener("change", f) : mql.addListener(f)` and
    // reads `document.fonts`
    let html = page_with(
        r#"<script>
        var mq = matchMedia("(min-width: 1px)");
        var out = [mq.matches, "addEventListener" in mq, typeof mq.addListener];
        mq.addEventListener("change", function(){}); mq.addListener(function(){}); mq.removeListener(function(){});
        out.push(matchMedia("(max-width: 1px)").matches);
        document.fonts.addEventListener("loadingdone", function(){});
        out.push(document.fonts.check("12px x"), document.fonts === document.fonts);
        document.fonts.ready.then(function(){ document.body.setAttribute("data-fonts", "ready"); });
        document.body.setAttribute("data-mm", out.join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-mm=\"true,true,function,false,true,true\"");
    has(&f, "data-fonts=\"ready\"");
}

#[test]
fn error_stack_lists_the_functions_that_were_running() {
    let html = page_with(
        r#"<script>
        function a(){ b(); } function b(){ c(); } function c(){ throw new Error("deep"); }
        try { a(); } catch (e) { document.body.setAttribute("data-stack", e.stack.replace(/\n/g, "|")); }
        var anon = function(){ return new Error("anon").stack; };
        document.body.setAttribute("data-anon", anon().replace(/\n/g, "|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    // (the render path evaluates each script inside one wrapper function, which is the last frame)
    has(&f, "data-stack=\"Error: deep|    at c|    at b|    at a|");
    // a function assigned to a variable has no name of its own in this engine; the frame says so
    has(&f, "data-anon=\"Error: anon|    at <anonymous>|");
}

#[test]
fn a_promise_rejected_with_no_handler_is_reported_as_uncaught_in_promise() {
    let html = page_with(
        r#"<script>
        Promise.reject(new Error("lost"));
        Promise.reject(new Error("caught-later")).catch(function(){});
        Promise.resolve(1).then(function(){ throw new Error("chain"); });
        (async function(){ throw new Error("async-lost"); })();
        (async function(){ try { await Promise.reject(new Error("awaited")); } catch (e) {} })();
        var late = Promise.reject(new Error("handled-in-same-turn")); late.then(null, function(){});
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    let errs = f.js_errors.join("\n");
    for expected in ["lost", "chain", "async-lost"] {
        assert!(
            errs.contains(&format!("Uncaught (in promise) Error: {expected}")),
            "{expected} missing: {errs}"
        );
    }
    for handled in ["caught-later", "awaited", "handled-in-same-turn"] {
        assert!(!errs.contains(handled), "{handled} was handled: {errs}");
    }
}

#[test]
fn dom_accessors_can_be_fetched_from_the_prototype_and_called_on_nodes() {
    // Svelte does `Object.getOwnPropertyDescriptor(Node.prototype, "firstChild").get` once and `.call(node)` for every
    // node it walks; without it `get` of undefined stopped the whole GUI
    let html = page_with(
        r#"<script>
        var first = Object.getOwnPropertyDescriptor(Node.prototype, "firstChild").get;
        var next = Object.getOwnPropertyDescriptor(Node.prototype, "nextSibling").get;
        var d = document.createElement("div");
        d.appendChild(document.createElement("span")); d.appendChild(document.createElement("b"));
        var set = Object.getOwnPropertyDescriptor(Element.prototype, "className").set;
        set.call(d, "x y");
        document.body.setAttribute("data-acc", [typeof first, first.call(d).tagName, next.call(first.call(d)).tagName, next.call(d.lastChild) === null, d.className].join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-acc=\"function,SPAN,B,true,x y\"");
}

#[test]
fn comment_nodes_are_comments() {
    // Svelte makes anchors with `document.createComment("")` and tests `node instanceof Comment && node.data === ""`
    let html = page_with(
        r#"<script>
        var c = document.createComment("note"), t = document.createTextNode("txt"), d = document.createElement("div");
        d.appendChild(c); d.appendChild(t);
        document.body.setAttribute("data-cm", [c instanceof Comment, t instanceof Comment, c instanceof Text, t instanceof Text,
          c instanceof Node, c.nodeType, c.nodeName, c.data, d.innerHTML, d.textContent, typeof CharacterData].join("|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(
        &f,
        "data-cm=\"true|false|false|true|true|8|#comment|note|<!--note-->txt|txt|function\"",
    );
}

#[test]
fn array_methods_work_on_a_proxy_of_an_array_and_a_handler_may_omit_traps() {
    // Svelte's `$state([])` is a Proxy over an array, with only some traps; its consumers call `filter`, `map`, `push`
    let html = page_with(
        r#"<script>
        var out = [], log = [], arr = [1, 2, 3, 0];
        var plain = new Proxy(arr, {});
        out.push(plain.filter(function(x){ return x > 0; }).length, plain.map(function(x){ return x * 2; }).join("+"), plain.length, plain[1]);
        var spy = new Proxy(arr, { get: function(t, k, r){ log.push(String(k)); return Reflect.get(t, k, r); },
                                   set: function(t, k, v){ log.push("set:" + k); t[k] = v; return true; } });
        out.push(spy.filter(function(x){ return x > 1; }).length, Array.prototype.slice.call(spy, 1).join(), Reflect.get(arr, "length", arr));
        spy.push(9); out.push(arr.length, arr[4], log.filter(function(k){ return k.indexOf("set:") === 0; }).join());
        var fn = new Proxy(function(a){ return a + 1; }, {}); out.push(fn(1));
        spy.reverse(); out.push(arr.join());
        document.body.setAttribute("data-px", out.join("|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(
        &f,
        "data-px=\"3|2+4+6+0|4|2|2|2,3,0|4|5|9|set:4,set:length|2|9,0,3,2,1\"",
    );
}

#[test]
fn markup_given_to_the_dom_by_script_keeps_whitespace_text_and_comments() {
    // Svelte builds a template with `innerHTML`, clones it, then walks it with `firstChild` / `nextSibling`: the walk
    // counts the whitespace text nodes and the `<!>` anchors a browser puts there
    let html = page_with(
        r#"<script>
        var tp = document.createElement("template");
        tp.innerHTML = "<div> <span>a</span> <!----> <b>b</b><!> </div>";
        var d = tp.content.firstChild;
        var kinds = Array.from(d.childNodes).map(function(n){ return n.nodeType + (n.nodeType === 8 ? "c" : ""); }).join(",");
        var clone = d.cloneNode(true);
        var kinds2 = Array.from(clone.childNodes).map(function(n){ return n.nodeType; }).join(",");
        var el = document.createElement("p"); el.innerHTML = "<i>x</i>\n<i>y</i>";
        document.body.setAttribute("data-ws", [kinds, kinds2, el.childNodes.length, JSON.stringify(el.childNodes[1].data), d.innerHTML.indexOf("<!---->") > 0].join("|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(
        &f,
        "data-ws=\"3,1,3,8c,3,1,8c,3|3,1,3,8,3,1,8,3|3|&quot;\\n&quot;|true\"",
    );
}

#[test]
fn text_and_comment_nodes_have_the_child_node_methods() {
    // Svelte inserts before an anchor that is often a comment or text node: `anchor.before(node)`
    let html = page_with(
        r#"<script>
        var host = document.createElement("div");
        var c = document.createComment("a"), t = document.createTextNode("t");
        host.appendChild(c); host.appendChild(t);
        c.before(document.createElement("i"), "s");
        t.after(document.createElement("b"));
        var e = document.createElement("u"); c.replaceWith(e);
        var out = [host.innerHTML, host.childNodes.length, document.createComment("k").cloneNode(false).nodeType];
        document.body.setAttribute("data-cn", out.join("|"));
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-cn=\"<i></i>s<u></u>t<b></b>|5|8\"");
}

#[test]
fn abstract_html_interfaces_exist_for_instanceof_checks() {
    let html = page_with(
        r#"<script>
        var v = document.createElement("video"), d = document.createElement("div");
        document.body.setAttribute("data-if", [typeof HTMLMediaElement, v instanceof HTMLMediaElement, d instanceof HTMLMediaElement, document.createElement("picture") instanceof HTMLPictureElement].join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-if=\"function,true,false,true\"");
}

#[test]
fn style_declarations_report_priority_and_names() {
    let html = page_with(
        r#"<div id="d" style="color: red !important; margin: 1px"></div><script>
        var s = document.getElementById("d").style;
        document.body.setAttribute("data-sty", [s.getPropertyPriority("color"), s.getPropertyPriority("margin") === "", s.item(0), s.item(1), s.length, typeof getComputedStyle(document.body).getPropertyPriority].join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-sty=\"important,true,color,margin,2,function\"");
}

#[test]
fn a_data_property_descriptor_has_no_get_or_set() {
    // Svelte's state proxy does `desc?.set && desc.set.call(receiver, value)` on every assignment
    let html = page_with(
        r#"<script>
        var d = Reflect.getOwnPropertyDescriptor({ a: 1 }, "a");
        var m = new Map(); m.set("k", 1);
        document.body.setAttribute("data-desc", [typeof d.get, typeof d.set, d.value, typeof m.set, typeof m.get, ({}).hasOwnProperty("x")].join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(
        &f,
        "data-desc=\"undefined,undefined,1,function,function,false\"",
    );
}

#[test]
fn history_scroll_restoration_can_be_set_and_read_back() {
    let html = page_with(
        r#"<script>
        var before = history.scrollRestoration; history.scrollRestoration = "manual"; history.scrollRestoration = "nonsense";
        document.body.setAttribute("data-sr", before + "," + history.scrollRestoration);
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-sr=\"auto,manual\"");
}

#[test]
fn svg_interfaces_exist_and_match_svg_elements() {
    // SvelteKit's link-click handler tests `a instanceof SVGAElement`
    let html = page_with(
        r#"<script>
        var ns = "http://www.w3.org/2000/svg";
        var sa = document.createElementNS(ns, "a"), ha = document.createElement("a"), sp = document.createElementNS(ns, "path");
        document.body.setAttribute("data-svg", [typeof SVGAElement, sa instanceof SVGAElement, ha instanceof SVGAElement, sa instanceof SVGGraphicsElement, sp instanceof SVGPathElement, sp instanceof SVGAElement, sa instanceof SVGElement].join());
        </script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(f.js_errors.is_empty(), "{:?}", f.js_errors);
    has(&f, "data-svg=\"function,true,false,true,true,false,true\"");
}

#[test]
fn inline_module_runs_and_nomodule_does_not() {
    let html = page_with(
        r#"<script type="module">document.body.setAttribute("data-mod", "1");</script><script nomodule>document.body.setAttribute("data-nomod", "1");</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-mod=\"1\""),
        "{}",
        f.rendered_html
    );
    assert!(
        !f.rendered_html.contains("data-nomod=\"1\""),
        "{}",
        f.rendered_html
    );
}

#[test]
fn a_throwing_script_does_not_stop_later_scripts() {
    let html = page_with(
        r#"<script>throw new Error("boom");</script><script>document.body.setAttribute("data-after", "1");</script>"#,
    );
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        f.js_errors.iter().any(|e| e.contains("boom")),
        "{:?}",
        f.js_errors
    );
    assert!(f.rendered_html.contains("data-after=\"1\""));
}

#[test]
fn an_infinite_loop_is_cut_by_the_budget_and_the_content_before_it_is_kept() {
    let html = page_with(
        r#"<script>document.body.setAttribute("data-before", "1"); while (true) {}</script>"#,
    );
    let started = Instant::now();
    let (f, _) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "loop was not cut"
    );
    assert!(
        f.rendered_html.contains("data-before=\"1\""),
        "{}",
        f.rendered_html
    );
}

#[test]
fn script_navigations_are_recorded_and_nothing_is_fetched() {
    let html = page_with(
        r#"<form id="f" action="/submit" method="post"><input name="a" value="1"></form>
        <script>document.getElementById("f").submit();</script>
        <script>window.open("/popup");</script>
        <script>location.href = "/elsewhere";</script>"#,
    );
    let (f, asked) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(
        f.script_navigations.iter().any(|u| u.ends_with("/submit")),
        "{:?}",
        f.script_navigations
    );
    assert!(
        f.script_navigations
            .iter()
            .any(|u| u.ends_with("/elsewhere")),
        "{:?}",
        f.script_navigations
    );
}

#[test]
fn request_count_is_bounded_at_fifty() {
    let html = page_with(
        r#"<script>for (var i = 0; i < 60; i++) { fetch("/n" + i).catch(function(){}); }</script>"#,
    );
    let (f, asked) = render_with(&html, &[], &live());
    assert_ran(&f);
    assert_eq!(asked.len(), 50, "{}", asked.len());
    assert!(f.script_request_budget_exhausted);
    assert_eq!(f.script_requests.len(), 50);
}

#[test]
fn a_response_over_two_megabytes_is_refused() {
    let big = "x".repeat(3 * 1024 * 1024);
    let html = page_with(
        r#"<script>fetch("/big").then(function(){ document.body.setAttribute("data-ok", "1"); }, function(){ document.body.setAttribute("data-err", "1"); });</script>"#,
    );
    let (f, _) = render_with(&html, &[("/big", route(200, &big))], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-err=\"1\""),
        "{}",
        f.rendered_html.len()
    );
}

#[test]
fn network_wait_does_not_cost_the_script_budget() {
    // A 4 s answer is longer than the 3 s script budget. The script after it must still run.
    let slow = Route {
        status: 200,
        body: b"ok".to_vec(),
        delay: Duration::from_millis(4000),
    };
    let html = page_with(
        r#"<script>fetch("/slow").then(function(){ document.body.setAttribute("data-first", "1"); });</script><script>document.body.setAttribute("data-second", "1");</script>"#,
    );
    let (f, _) = render_with(&html, &[("/slow", slow)], &live());
    assert_ran(&f);
    assert!(
        f.rendered_html.contains("data-first=\"1\""),
        "{}",
        f.rendered_html
    );
    assert!(
        f.rendered_html.contains("data-second=\"1\""),
        "{}",
        f.rendered_html
    );
    assert!(!f.script_budget_exhausted);
}

#[test]
fn ten_seconds_of_network_time_exhausts_the_request_budget() {
    let slow = Route {
        status: 200,
        body: b"ok".to_vec(),
        delay: Duration::from_millis(3000),
    };
    let html = page_with(
        r#"<script>for (var i = 0; i < 6; i++) { fetch("/slow" + i).catch(function(){}); }</script>"#,
    );
    let routes: Vec<(String, Route)> = (0..6)
        .map(|i| (format!("/slow{i}"), slow.clone()))
        .collect();
    let refs: Vec<(&str, Route)> = routes
        .iter()
        .map(|(p, r)| (p.as_str(), r.clone()))
        .collect();
    let (f, asked) = render_with(&html, &refs, &live());
    assert_ran(&f);
    assert!(f.script_request_budget_exhausted, "asked {}", asked.len());
    assert!(asked.len() < 6, "{}", asked.len());
}
