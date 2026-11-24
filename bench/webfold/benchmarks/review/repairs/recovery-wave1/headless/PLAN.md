# Headless duplicate User-Agent repair

## Scope

The pinned `transport::http_client` request writer always emits
`User-Agent: bedrock/0.1.0`. The headless direct-navigation helper also appended the
requested or stealth-generated User-Agent, causing the two fields to travel together.
The public IIS targets used in the native acquisition sweep reject this request with
`HTTP Error 400. The request has an invalid header name.`

The direct transport path now relies on transport's one fixed User-Agent and omits
Chrome client-hint fields that would contradict it. DOM and JavaScript stealth remain
local behaviors. A non-default explicit User-Agent is rejected on direct navigation;
curl proxy navigation continues to apply its supplied User-Agent. The transport's
fixed direct User-Agent and limited direct stealth semantics are explicit in the API
documentation.

The focused test uses a local HTTP server to inspect the actual `Browser::goto_async`
wire request and exercises `Webfold::scrape_tiered_with_budget` through its empty-page
headless fallback. It checks the fallback body and exactly one emitted User-Agent per
request. This scope does not claim the original public targets now yield complete
requested bodies; the pinned sweep-v2 receipts preserve those results separately.

## Gate

Run `cargo test --locked --test headless_response_review` from the repository root.
The source mutation control should restore the removed User-Agent insertion in the
headless direct transport helper, rebuild, and observe the one-field local wire
assertion fail; restore the exact clean source and confirm the gate passes. Root owns
the shared mutation/control run.
