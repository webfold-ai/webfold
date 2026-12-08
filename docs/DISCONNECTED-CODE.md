# Code that is written but not connected

`src/lib.rs` allows `dead_code` crate-wide, so rustc never says which functions, fields and constants nothing uses.
This is the result of lifting that allow once (all features, lib target) on `main` at d983c6c: 54 warnings, and what
the history says about each group. It exists so these are **connected or consciously dropped, not deleted by default**.
The method: for each symbol, the commit that introduced it, how many callers that commit had, and the last commit that
changed its caller count (`git log -S`).

| Group | Items | What the history shows | What to do |
|---|---|---|---|
| Written with no caller from the first commit | `nearest_box`, `child_count` (CDP DOM geometry), `sw_fail` (service worker), `user_agent_for` (registry), `warc::VERSION_BODY_ONLY`, `KeyframeDecls`, `pixel_for` | Added next to a feature and never called. | Decide per item: connect it, or remove it with a note. |
| A feature that cannot work yet | `user_agent_for` | `TransportProbe` is meant to send each candidate's Chrome UA, but the pinned direct transport refuses a custom User-Agent (comment in `registry.rs`), so the candidate UA is only recorded. | Custom-UA support in the `transport` crate, then call it. |
| Fields set but never read | `fetch.rs` `NativeFetcher.client`, `headless.rs` `proxy_target`, `engine.rs` `js_cache`, `session.rs` `last_click_*`, WARC `payload_digest` / `target_uri` / `body_sha256_b64`, `idb` `handle` / `index` | State that was meant to drive behaviour. A proxy target nobody reads means a proxy that is never applied on that path; unread WARC digests mean they are not verified on read. | Each is a gap to close, not noise. |
| Superseded, never cleaned up | `cdp_arg_to_sg`, `json_to_sg` (`callFunctionOn` moved to the injected-script interpreter, f1a1a1c), `writeln_warc` (WARC refactor 10676a1) | Callers were removed deliberately. | Safe to delete. |
| Lost in a commit that should not have changed callers | `fnv1a_bytes` | Stopped being referenced in 2f55790, titled "style(cli): format…". | Confirm what replaced it. |
| Live twin elsewhere | `same_origin`, `origin_of`, `find_ci`, `is_void_element` and friends | The behaviour exists in another function. | Deduplicate. |
| Proof kernels | `proof/extract_algebra_parts/core.rs` (10 functions) | Reference functions the Lean proofs are about; the runtime does not call them. | Keep. |


## Status after this change

The lint is now enforced: `src/lib.rs` no longer allows `dead_code`, every remaining case carries
`#[expect(dead_code, reason = "...")]`, and `expect` fails the build as soon as the item gains a caller or loses its
reason. A new unconnected item therefore breaks `cargo clippy -D warnings` (the `check.sh` gate) instead of piling up.

Connected, each with a test that fails without it:
- **A caller's `User-Agent` reaches the wire.** The root cause was `webfold-ai/transport` writing `User-Agent:
  bedrock/0.1.0` itself, so webfold refused every custom agent on the direct path and every direct request announced
  `bedrock/0.1.0` (fixed upstream in transport `30fdaf7`; webfold's pin was older). The pin is bumped and the refusals
  are removed. This connects `registry::user_agent_for` (the probe sends the candidate's agent), the crawler's
  configured `user_agent` (it was cloned into each task and never used), the headless direct path (agent plus the
  matching Chrome client hints; it sent a fixed agent and no hints), and the API search engines' descriptive agent.
  An explicitly set agent wins over the stealth profile's.
- **Geo-targeted proxies.** `ProxyTarget::Country` and `Zip` were resolved to nothing, so the request went direct.
  `residential_proxy` was behind an off-by-default `residential-proxy` feature, so it never compiled or ran in tests.
  It is always compiled now, the country and ZIP are in the provider username instead of `all`, `Provider::from_env`
  reads `WEBFOLD_RESIDENTIAL_*`, and a geo target with no provider is refused instead of sent direct. The provider
  username syntax has not been checked against each provider's current documentation.

Superseded, not a gap: `NativeFetcher.client` (every hop now builds its own address-pinned client).

Sign-in, MFA and sessions are **not** in these groups: `webfold login`, `webfold_login`, `webfold_totp` and the
persistent profile are connected, and `src/cdp/tests/login_flow.rs` drives the whole loop end to end.
