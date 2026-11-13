//! The CDP description of a Float16Array, replayed against webfold and compared with the reply Chromium 1243 gives
//! to the same `Runtime.evaluate` (recorded in `tests/fixtures/f16/cdp_typedarray.json`, `objectId` removed).

mod common;
use common::*;
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("fixtures/f16/cdp_typedarray.json");

#[tokio::test(flavor = "multi_thread")]
async fn typed_array_descriptions_match_chromium() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("fixture json");
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    for (expression, want) in fixture.as_object().expect("object") {
        let reply = c
            .page(
                "Runtime.evaluate",
                json!({"expression": expression, "returnByValue": false}),
            )
            .await
            .expect("evaluate");
        let mut got = reply["result"].clone();
        if let Some(o) = got.as_object_mut() {
            o.remove("objectId");
        }
        assert_eq!(&got, want, "CDP reply for {expression}");
    }
}
