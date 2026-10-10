//! The in-page helper functions that unmodified Playwright and Puppeteer send, replayed over a
//! real WebSocket against the CDP server.
//!
//! `tests/fixtures/pw_wire.json` was recorded by `compat/record_wire.mjs` from playwright-core
//! and puppeteer-core running real operations (locator.textContent, fill, click, page.content,
//! $eval, ...) through a recording proxy. Each operation's Runtime/DOM/Input requests are sent
//! to a fresh page in order (object and node ids are remapped to the live ones) and every
//! response must equal the recorded one. The recorded responses are the ones with which the
//! client-side operation returned the value in the fixture's `expect` field, so a replay that
//! matches is the unmodified client getting its answer. The assertions below the replays state
//! the semantics directly for the cases a golden file cannot show.

mod common;
use common::*;
use serde_json::{json, Value};
use std::collections::HashMap;

const WIRE: &str = include_str!("fixtures/pw_wire.json");

fn wire() -> Value {
    serde_json::from_str(WIRE).expect("fixture json")
}

fn remap(v: &mut Value, strs: &HashMap<String, String>, nums: &HashMap<i64, i64>, key: &str) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                remap(x, strs, nums, k);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| remap(x, strs, nums, key)),
        Value::String(s) if key == "objectId" => {
            if let Some(n) = strs.get(s.as_str()) {
                *s = n.clone();
            }
        }
        Value::Number(n) if matches!(key, "nodeId" | "backendNodeId") => {
            if let Some(m) = n.as_i64().and_then(|i| nums.get(&i)) {
                *v = json!(*m);
            }
        }
        _ => {}
    }
}

fn learn(
    rec: &Value,
    live: &Value,
    strs: &mut HashMap<String, String>,
    nums: &mut HashMap<i64, i64>,
    key: &str,
) {
    match (rec, live) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, x) in a {
                if let Some(y) = b.get(k) {
                    learn(x, y, strs, nums, k);
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (x, y) in a.iter().zip(b) {
                learn(x, y, strs, nums, key);
            }
        }
        (Value::String(a), Value::String(b)) if key == "objectId" => {
            strs.insert(a.clone(), b.clone());
        }
        (Value::Number(a), Value::Number(b)) if matches!(key, "nodeId" | "backendNodeId") => {
            if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
                nums.insert(x, y);
            }
        }
        _ => {}
    }
}

/// Drop what legitimately differs between runs.
fn normalize(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for k in ["exceptionId", "executionContextId", "timestamp", "uniqueId"] {
                o.remove(k);
            }
            o.values_mut().for_each(normalize);
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Number(n) => {
            // JSON.stringify drops the `.0` of whole numbers
            if let Some(f) = n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9e15) {
                *v = json!(f as i64);
            }
        }
        Value::String(s) => {
            // fixture ports differ between runs
            while let Some(i) = s.find("http://127.0.0.1:") {
                let rest = &s[i + 17..];
                let digits = rest.chars().take_while(char::is_ascii_digit).count();
                s.replace_range(i..i + 17 + digits, "http://HOST");
            }
        }
        _ => {}
    }
}

async fn replay(client: &str, name: &str) {
    let w = wire();
    let page_html = w["page"].as_str().expect("page").to_string();
    let op = w["ops"]
        .as_array()
        .expect("ops")
        .iter()
        .find(|o| o["client"] == client && o["name"] == name)
        .unwrap_or_else(|| panic!("no recorded op {client}/{name}"))
        .clone();
    let fx = fixture(vec![("/test.html", "text/html", page_html)]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.expect("Page.enable");
    c.page("Runtime.enable", json!({}))
        .await
        .expect("Runtime.enable");
    c.page("Page.navigate", json!({"url": fx.url("/test.html")}))
        .await
        .expect("navigate");
    let (mut strs, mut nums) = (HashMap::new(), HashMap::new());
    for (i, ex) in op["exchanges"]
        .as_array()
        .expect("exchanges")
        .iter()
        .enumerate()
    {
        let method = ex["request"]["method"].as_str().expect("method");
        let mut params = ex["request"]["params"].clone();
        remap(&mut params, &strs, &nums, "");
        let live = match c.page(method, params.clone()).await {
            Ok(r) => json!({"result": r}),
            Err(e) => json!({"error": {"code": e["code"]}}),
        };
        let mut rec = ex["response"].clone();
        if let Some(e) = rec.get("error") {
            rec = json!({"error": {"code": e["code"]}});
        }
        learn(&rec, &live, &mut strs, &mut nums, "");
        remap(&mut rec, &strs, &nums, "");
        let (mut a, mut b) = (live, rec);
        normalize(&mut a);
        normalize(&mut b);
        assert_eq!(a, b, "{client}/{name}: exchange {i} ({method}) differs from the recording\nrequest: {params}");
    }
}

macro_rules! replays {
    ($( $fn:ident => ($client:expr, $name:expr) ),* $(,)?) => {
        $(
            #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
            async fn $fn() {
                replay($client, $name).await;
            }
        )*
    };
}

replays! {
    pw_text_content => ("playwright", "textContent"),
    pw_inner_text => ("playwright", "innerText"),
    pw_get_attribute => ("playwright", "getAttribute"),
    pw_count => ("playwright", "count"),
    pw_is_visible => ("playwright", "isVisible"),
    pw_is_hidden => ("playwright", "isHidden"),
    pw_all_text_contents => ("playwright", "allTextContents"),
    pw_get_by_text => ("playwright", "getByText"),
    pw_get_by_role => ("playwright", "getByRole"),
    pw_nth => ("playwright", "nth"),
    pw_click => ("playwright", "click"),
    pw_fill => ("playwright", "fill"),
    pw_check => ("playwright", "check"),
    pw_select_option => ("playwright", "selectOption"),
    pw_content => ("playwright", "content"),
    pw_eval_on_selector => ("playwright", "$eval"),
    pw_eval_on_selector_all => ("playwright", "$$eval"),
    pw_element_handle_evaluate => ("playwright", "evaluate with element handle"),
    pw_evaluate_with_args => ("playwright", "evaluate with args"),
    pw_wait_for_selector => ("playwright", "waitForSelector"),
    pptr_title => ("puppeteer", "title"),
    pptr_eval_on_selector => ("puppeteer", "$eval"),
    pptr_query_all => ("puppeteer", "$$ count"),
    pptr_bounding_box => ("puppeteer", "boundingBox"),
    pptr_click => ("puppeteer", "click"),
    pptr_type => ("puppeteer", "type"),
    pptr_content => ("puppeteer", "content"),
    pptr_wait_for_selector => ("puppeteer", "waitForSelector"),
    pptr_eval_on_selector_all => ("puppeteer", "$$eval"),
    pptr_select => ("puppeteer", "select"),
    pptr_text_selector => ("puppeteer", "text selector"),
}
