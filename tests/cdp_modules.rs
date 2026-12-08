//! ES modules in the CDP page runtime: external and inline `<script type="module">`, static import graphs fetched from a
//! loopback fixture, dynamic `import()`, `import.meta.url`, scoping, caching, cycles and live bindings.

mod common;
use common::*;
use serde_json::json;

fn html(body: &str) -> String {
    format!("<!doctype html><html><head><title>m</title></head><body>{body}</body></html>")
}

async fn open(routes: Vec<(&'static str, &'static str, String)>) -> (Cdp, Fixture) {
    let fx = fixture(routes);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p.html")}))
        .await
        .unwrap();
    c.settle(300).await;
    (c, fx)
}

async fn attr(c: &mut Cdp, name: &str) -> String {
    c.eval_value(&format!(
        "document.body.getAttribute({name:?}) === null ? 'MISSING' : document.body.getAttribute({name:?})"
    ))
    .await
    .as_str()
    .unwrap_or("?")
    .to_string()
}

fn js(path: &'static str, body: &str) -> (&'static str, &'static str, String) {
    (path, "text/javascript", body.to_string())
}

fn page(body: &str) -> (&'static str, &'static str, String) {
    ("/p.html", "text/html", html(body))
}

fn exceptions(c: &Cdp) -> Vec<String> {
    c.events_named("Runtime.exceptionThrown")
        .iter()
        .map(|e| {
            e["params"]["exceptionDetails"]["exception"]["description"]
                .as_str()
                .or(e["params"]["exceptionDetails"]["text"].as_str())
                .unwrap_or("?")
                .to_string()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_external_module_imports_a_graph_and_runs() {
    let (mut c, fx) = open(vec![
        page(r#"<script type="module" src="/main.js"></script>"#),
        js(
            "/main.js",
            r#"import f, { x, y as why } from "./dep.js";
               import * as ns from "./dep.js";
               document.body.setAttribute("data-a", f() + ":" + x + ":" + why + ":" + Object.keys(ns).sort().join(","));"#,
        ),
        js(
            "/dep.js",
            r#"export const x = 41; const y = 7; export { y }; export default function f(){ return x + 1 }"#,
        ),
    ])
    .await;
    assert_eq!(
        attr(&mut c, "data-a").await,
        "42:41:7:default,x,y",
        "{:?}",
        exceptions(&c)
    );
    let seen = fx.requests.lock().unwrap().clone();
    assert!(seen.iter().any(|r| r.contains("/main.js")), "{seen:?}");
    assert!(seen.iter().any(|r| r.contains("/dep.js")), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dynamic_import_from_a_classic_script_resolves_the_namespace() {
    let (mut c, _fx) = open(vec![
        page(
            r#"<script>import("/m.js").then(function(m){ document.body.setAttribute("data-dyn", m.default() + ":" + m.n); }).catch(function(e){ document.body.setAttribute("data-dyn-err", String(e)); });</script>"#,
        ),
        js("/m.js", "export const n = 41; export default function(){ return 'ok'; }"),
    ])
    .await;
    assert_eq!(
        attr(&mut c, "data-dyn").await,
        "ok:41",
        "{:?}",
        exceptions(&c)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dynamic_import_rejects_a_missing_module_and_a_bare_specifier() {
    let (mut c, _fx) = open(vec![page(
        r#"<script>
        import("/nope.js").catch(function(e){ document.body.setAttribute("data-missing", e.name); });
        import("bare-module").catch(function(e){ document.body.setAttribute("data-bare", e.name); });
        </script>"#,
    )])
    .await;
    assert_eq!(attr(&mut c, "data-missing").await, "TypeError");
    assert_eq!(attr(&mut c, "data-bare").await, "TypeError");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn import_meta_url_is_the_module_url() {
    let (mut c, fx) = open(vec![
        page(r#"<script type="module" src="/sub/meta.js"></script><script type="module">document.body.setAttribute("data-inline-meta", import.meta.url);</script>"#),
        js("/sub/meta.js", r#"document.body.setAttribute("data-meta", import.meta.url);"#),
    ])
    .await;
    assert_eq!(attr(&mut c, "data-meta").await, fx.url("/sub/meta.js"));
    assert_eq!(attr(&mut c, "data-inline-meta").await, fx.url("/p.html"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn module_top_level_names_stay_out_of_window_classic_ones_do_not() {
    let (mut c, _fx) = open(vec![page(
        r#"<script>var classicVar = 1; function classicFn(){}</script>
           <script type="module">var modVar = 1; let modLet = 2; function modFn(){} document.body.setAttribute("data-cs", String(document.currentScript));</script>
           <script>document.body.setAttribute("data-scope", [typeof window.classicVar, typeof window.classicFn, typeof window.modVar, typeof window.modFn, typeof modLet].join());</script>"#,
    )])
    .await;
    assert_eq!(
        attr(&mut c, "data-scope").await,
        "number,function,undefined,undefined,undefined"
    );
    assert_eq!(attr(&mut c, "data-cs").await, "null");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn module_scripts_run_after_the_classic_scripts_of_the_document() {
    let (mut c, _fx) = open(vec![page(
        r#"<script type="module">document.body.setAttribute("data-order", (document.body.getAttribute("data-order") || "") + "m1");</script>
           <script>document.body.setAttribute("data-order", (document.body.getAttribute("data-order") || "") + "c");</script>
           <script type="module">document.body.setAttribute("data-order", (document.body.getAttribute("data-order") || "") + "m2");</script>"#,
    )])
    .await;
    assert_eq!(attr(&mut c, "data-order").await, "cm1m2");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_is_fetched_and_evaluated_once_however_often_it_is_imported() {
    let (mut c, fx) = open(vec![
        page(r#"<script>window.__runs = 0;</script><script type="module" src="/a.js"></script><script type="module" src="/b.js"></script>"#),
        js("/a.js", r#"import "./shared.js"; import "./shared.js";"#),
        js("/b.js", r#"import "./shared.js"; document.body.setAttribute("data-runs", String(window.__runs));"#),
        js("/shared.js", "window.__runs += 1;"),
    ])
    .await;
    assert_eq!(attr(&mut c, "data-runs").await, "1", "{:?}", exceptions(&c));
    let n = fx
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.contains("/shared.js"))
        .count();
    assert_eq!(n, 1, "shared.js fetched {n} times");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cycle_between_modules_completes_and_bindings_are_live() {
    let (mut c, _fx) = open(vec![
        page(r#"<script type="module" src="/a.js"></script>"#),
        js(
            "/a.js",
            r#"import { b, bumpB } from "./b.js";
               export let a = "a0";
               export function bumpA(){ a = "a1"; }
               bumpB();
               document.body.setAttribute("data-cycle", a + "|" + b);"#,
        ),
        js(
            "/b.js",
            r#"import { a, bumpA } from "./a.js";
               export let b = "b0";
               export function bumpB(){ b = "b1"; }
               export function readA(){ return typeof a; }
               document.body.setAttribute("data-b-saw", readA());"#,
        ),
    ])
    .await;
    // b ran first (a is mid-evaluation, its `a` not yet initialised); a then sees b's updated binding
    assert_eq!(
        attr(&mut c, "data-cycle").await,
        "a0|b1",
        "{:?}",
        exceptions(&c)
    );
    assert_eq!(attr(&mut c, "data-b-saw").await, "undefined");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn export_forms_and_reexports() {
    let (mut c, _fx) = open(vec![
        page(r#"<script type="module" src="/main.js"></script>"#),
        js(
            "/main.js",
            r#"import Def, { renamed, fromStar, ns, K } from "./hub.js";
               document.body.setAttribute("data-forms", [Def(), renamed, fromStar, Object.keys(ns).join("+"), new K().v].join(","));"#,
        ),
        js(
            "/hub.js",
            r#"export { default } from "./def.js";
               export { x as renamed } from "./leaf.js";
               export * from "./star.js";
               export * as ns from "./leaf.js";
               export class K { constructor(){ this.v = "K"; } }"#,
        ),
        js("/def.js", "export default function(){ return 'D'; }"),
        js("/leaf.js", "export const x = 'X';"),
        js("/star.js", "export const fromStar = 'S'; export default 'ignored-by-star';"),
    ])
    .await;
    assert_eq!(
        attr(&mut c, "data-forms").await,
        "D,X,S,x,K",
        "{:?}",
        exceptions(&c)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_export_fails_the_import_before_anything_runs() {
    let (mut c, _fx) = open(vec![
        page(r#"<script type="module" src="/main.js"></script>"#),
        js(
            "/main.js",
            r#"import { nope } from "./dep.js"; document.body.setAttribute("data-ran", "yes");"#,
        ),
        js(
            "/dep.js",
            r#"document.body.setAttribute("data-dep", "ran"); export const x = 1;"#,
        ),
    ])
    .await;
    let errs = exceptions(&c).join("\n");
    assert!(
        errs.contains("does not provide an export named 'nope'"),
        "{errs}"
    );
    assert_eq!(attr(&mut c, "data-ran").await, "MISSING");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_that_fails_to_load_is_an_error_and_the_page_goes_on() {
    let (mut c, _fx) = open(vec![page(
        r#"<script type="module" src="/gone.js"></script><script>document.body.setAttribute("data-classic", "ran");</script>"#,
    )])
    .await;
    assert_eq!(attr(&mut c, "data-classic").await, "ran");
    assert!(
        exceptions(&c).iter().any(|e| e.contains("Failed to fetch")),
        "{:?}",
        exceptions(&c)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_inline_module_imports_relative_to_the_document() {
    let (mut c, _fx) = open(vec![
        page(r#"<script type="module">import { v } from "./lib/v.js"; document.body.setAttribute("data-inline", v);</script>"#),
        js("/lib/v.js", "export const v = 'V';"),
    ])
    .await;
    assert_eq!(
        attr(&mut c, "data-inline").await,
        "V",
        "{:?}",
        exceptions(&c)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_script_inserted_by_script_runs() {
    let (mut c, _fx) = open(vec![
        page(r#"<script>var s = document.createElement("script"); s.type = "module"; s.src = "/late.js"; document.body.appendChild(s);</script>"#),
        js("/late.js", r#"import { w } from "./w.js"; document.body.setAttribute("data-late", w);"#),
        js("/w.js", "export const w = 'W';"),
    ])
    .await;
    assert_eq!(attr(&mut c, "data-late").await, "W", "{:?}", exceptions(&c));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_error_made_in_a_module_names_the_module_and_line() {
    let (mut c, fx) = open(vec![
        page(r#"<script type="module" src="/main.js"></script>"#),
        js(
            "/main.js",
            "import { boom } from \"./m.js\";\ntry { boom(); } catch (e) { document.body.setAttribute(\"data-mstack\", e.stack.replace(/\\n/g, \"|\")); }\n",
        ),
        js("/m.js", "export function boom() {\n  throw new Error(\"in module\");\n}\n"),
    ])
    .await;
    let stack = attr(&mut c, "data-mstack").await;
    let m = fx.url("/m.js");
    assert!(
        stack.starts_with(&format!(
            "Error: in module|    at boom ({m}:2)|    at <script> ({}:",
            fx.url("/main.js")
        )),
        "{stack}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_imported_binding_can_be_exported_again() {
    // `import { f } from "./leaf.js"; export { f }` (SvelteKit's entry modules do this): the namespace and further
    // importers must see the leaf's value, not `undefined`
    let (mut c, _fx) = open(vec![
        page(r#"<script type="module" src="/main.js"></script>"#),
        js(
            "/main.js",
            r#"import * as mid from "./mid.js"; import { f } from "./mid.js";
               document.body.setAttribute("data-reexp", typeof mid.f + ":" + f() + ":" + mid.g());"#,
        ),
        js("/mid.js", r#"import { f } from "./leaf.js"; export { f }; export function g(){ return 'g' + f(); }"#),
        js("/leaf.js", "export function f(){ return 'F'; }"),
    ])
    .await;
    assert_eq!(
        attr(&mut c, "data-reexp").await,
        "function:F:gF",
        "{:?}",
        exceptions(&c)
    );
}
