//! The perception tools reach an agent through the real MCP dispatcher: `view_observe` answers
//! from the fast path with zero model calls, and `view_act` re-identifies the node id it returned.
//!
//! Every case drives `webfold::mcp::ToolSession::dispatch_line` over a hermetic backend, so the
//! code under test is the dispatcher the stdio server uses, not a re-implementation.

#![cfg(feature = "native")]

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

const PAGE_URL: &str = "https://perception.test/page";
const PAGE: &str = "<html><body><button id=\"save\">Save</button><div id=\"chart\" role=\"img\" aria-label=\"a chart\">bars</div></body></html>";

#[derive(Clone)]
struct Page(&'static str);

impl FetchBackend for Page {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "text/html".to_string())],
                body: self.0.as_bytes().to_vec(),
            })
        })
    }
}

async fn dispatch_page(body: &'static str, line: &str) -> serde_json::Value {
    let backend: Arc<dyn FetchBackend> = Arc::new(Page(body));
    let session = webfold::mcp::ToolSession::new(backend);
    let sink: Arc<Mutex<dyn std::io::Write + Send>> = Arc::new(Mutex::new(Vec::new()));
    let response = session
        .dispatch_line(line, sink)
        .await
        .expect("a request always has a response");
    serde_json::from_str(&response).expect("JSON-RPC response")
}

async fn dispatch(line: &str) -> serde_json::Value {
    dispatch_page(PAGE, line).await
}

async fn call(name: &str, arguments: &str) -> serde_json::Value {
    dispatch(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
    ))
    .await
}

#[tokio::test]
async fn the_tool_list_carries_the_perception_tools_with_their_measured_cost() {
    let response = dispatch(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).await;
    let tools = response["result"]["tools"]
        .as_array()
        .expect("a tools array");
    let find = |name: &str| {
        tools
            .iter()
            .find(|t| t.get("name").and_then(|v| v.as_str()) == Some(name))
            .unwrap_or_else(|| panic!("{name} is listed"))
    };
    let observe = find("view_observe");
    let description = observe["description"].as_str().expect("a description");
    assert!(description.contains("ms measured"), "{description}");
    assert!(description.contains("0 model calls"), "{description}");
    assert_eq!(find("view_act")["name"], "view_act");
}

#[tokio::test]
async fn observe_answers_from_the_fast_path_and_act_lands_on_the_same_node() {
    let observed = call(
        "view_observe",
        &format!(r#"{{"url":"{PAGE_URL}","instruction":"press save"}}"#),
    )
    .await;
    let result = &observed["result"];
    assert_eq!(result["path"], "structural");
    assert_eq!(result["receipt"]["spend"]["model_calls"], 0);
    let node_id = result["grounding"]["node_id"]
        .as_str()
        .expect("the fast path grounded a node")
        .to_string();
    let revision = result["revision"]
        .as_str()
        .expect("a revision string")
        .to_string();

    let acted = call(
        "view_act",
        &format!(r#"{{"url":"{PAGE_URL}","node_id":"{node_id}","revision":"{revision}"}}"#),
    )
    .await;
    let target = &acted["result"];
    assert_eq!(target["node_id"], node_id, "act response: {acted}");
    assert!(target["coordinates"].is_null(), "the tree knew the node");
}

#[tokio::test]
async fn act_refuses_a_stale_revision_in_the_shared_vocabulary() {
    let refused = call(
        "view_act",
        &format!(r#"{{"url":"{PAGE_URL}","node_id":"ax:1","revision":0}}"#),
    )
    .await;
    let error = refused["error"]["message"].as_str().expect("an error");
    assert!(error.starts_with("stale_revision:"), "{error}");
}

/// A point-only grounding (the observation named no node) is actionable through the tools:
/// `view_act` takes x/y and resolves the point against the live tree.
#[tokio::test]
async fn act_resolves_a_point_only_grounding() {
    let observed = call(
        "view_observe",
        &format!(r#"{{"url":"{PAGE_URL}","instruction":"press save"}}"#),
    )
    .await;
    let result = &observed["result"];
    let revision = result["revision"].as_str().expect("a revision string");
    let rect = &result["grounding"]["rect"];
    let x = rect["x"].as_f64().expect("rect x") + rect["width"].as_f64().expect("rect w") / 2.0;
    let y = rect["y"].as_f64().expect("rect y") + rect["height"].as_f64().expect("rect h") / 2.0;

    let acted = call(
        "view_act",
        &format!(r#"{{"url":"{PAGE_URL}","revision":"{revision}","x":{x},"y":{y}}}"#),
    )
    .await;
    let target = &acted["result"];
    assert_eq!(target["coordinates"]["x"], x, "act response: {acted}");
    assert_eq!(target["coordinates"]["y"], y, "act response: {acted}");
    assert!(
        target["node_id"].is_string(),
        "the point hit a node: {acted}"
    );
}

#[tokio::test]
async fn act_needs_a_node_id_or_a_point() {
    let refused = call(
        "view_act",
        &format!(r#"{{"url":"{PAGE_URL}","revision":0}}"#),
    )
    .await;
    let error = refused["error"]["message"].as_str().expect("an error");
    assert_eq!(error, "missing node_id or x/y");
}

/// `escalate: false` reaches the observe handler: a silent region is a plain `no_target`,
/// with no vision call, rather than the `vision_unavailable` an escalation would report here.
#[tokio::test]
async fn observe_honours_escalate_false_at_the_tool_boundary() {
    let silent = "<html><body><div role=\"img\" aria-label=\"a chart\">bars</div></body></html>";
    let observed = dispatch_page(
        silent,
        &format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"view_observe","arguments":{{"url":"{PAGE_URL}","instruction":"read","escalate":false}}}}}}"#
        ),
    )
    .await;
    let result = &observed["result"];
    assert_eq!(result["path"], "structural");
    assert_eq!(result["refusal"]["code"], "no_target");
    assert!(result["escalation"].is_null(), "nothing escalated");
    assert_eq!(result["receipt"]["spend"]["model_calls"], 0);
}
