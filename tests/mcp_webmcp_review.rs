//! The MCP server's WebMCP tools through the real JSON-RPC dispatcher
//! (`webfold::mcp::ToolSession::dispatch_line`), over an in-memory backend.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

const PAGE_URL: &str = "https://shop.test/catalogue/";

struct Page;

impl FetchBackend for Page {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if url != PAGE_URL {
                return Err(format!("unexpected request: {url}"));
            }
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/html".into())],
                body: br#"<html><body>
                    <form toolname="search_products" tooldescription="Search the catalogue" action="/search">
                      <label for="q">Search term</label><input id="q" name="q" required>
                    </form></body></html>"#
                    .to_vec(),
            })
        })
    }
}

async fn rpc(line: &str) -> serde_json::Value {
    let backend: Arc<dyn FetchBackend> = Arc::new(Page);
    let session = webfold::mcp::ToolSession::new(backend);
    let sink: Arc<Mutex<dyn std::io::Write + Send>> = Arc::new(Mutex::new(Vec::new()));
    let response = session
        .dispatch_line(line, sink)
        .await
        .expect("a request with an id has a response");
    serde_json::from_str(&response).expect("response is JSON")
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_tools_are_listed_discovered_and_planned() {
    let list = rpc(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"webmcp_tools") && names.contains(&"webmcp_plan"));

    let tools = rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"webmcp_tools","arguments":{{"url":"{PAGE_URL}"}}}}}}"#
    ))
    .await;
    let found = &tools["result"]["tools"][0];
    assert_eq!(found["name"], "search_products");
    assert_eq!(found["description"], "Search the catalogue");
    assert_eq!(found["inputSchema"]["required"][0], "q");

    let plan = rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"webmcp_plan","arguments":{{"url":"{PAGE_URL}","tool":"search_products","input":{{"q":"red kettle"}}}}}}}}"#
    ))
    .await;
    assert_eq!(
        plan["result"]["submission_url"],
        "https://shop.test/search?q=red+kettle"
    );

    let refused = rpc(&format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"webmcp_plan","arguments":{{"url":"{PAGE_URL}","tool":"search_products","input":{{"other":1}}}}}}}}"#
    ))
    .await;
    assert!(refused["error"]["message"]
        .as_str()
        .unwrap()
        .contains("does not satisfy"));
}

/// Error messages with quotes, backslashes and control characters stay valid JSON-RPC.
#[tokio::test(flavor = "multi_thread")]
async fn error_messages_are_escaped() {
    let response = rpc(
        r#"{"jsonrpc":"2.0","id":"a\"b","method":"tools/call","params":{"name":"webmcp_plan","arguments":{"url":"https://shop.test/catalogue/","tool":"no \"such\" tool\\\r","input":{}}}}"#,
    )
    .await;
    assert_eq!(response["id"], "a\"b");
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no \\\"such\\\" tool"));
}

/// Commas, brackets and escaped quotes inside string arguments survive request parsing.
#[tokio::test(flavor = "multi_thread")]
async fn string_arguments_keep_their_escapes() {
    let response = rpc(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"webmcp_plan","arguments":{"url":"https://shop.test/catalogue/","tool":"search_products","input":{"q":"a, \"b\" [c] {d}"}}}}"#,
    )
    .await;
    assert_eq!(
        response["result"]["submission_url"],
        "https://shop.test/search?q=a%2C+%22b%22+%5Bc%5D+%7Bd%7D"
    );
}
