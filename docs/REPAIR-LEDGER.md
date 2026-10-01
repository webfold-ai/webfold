# Repair ledger

Evidence cut: 2026-10-01. The [native trace recovery wave](../benchmarks/review/repairs/recovery-native-trace/README.md) captures 98 runtime source members. All 1,388 saved-input calls remain byte-identical to the accepted preceding coordinator cut. The original frozen 58 cohort remains **47 empty and 11 nonempty**. Separately, fresh acquisition verifies **15 of the original 47 URLs, leaving 32 unresolved** under finite content contracts. Both full aggregate gates exit 0 with 842 Rust test executions and exact source restoration; the preceding rendered candidate passed its check but failed controls at a nonunique fault anchor and was not accepted. All older accepted receipts remain preserved.

All 184 existing finding IDs and their dispositions remain preserved. Their statuses are separate from the fresh recovery counter. This wave retains bounded Chromium capture and adds observed native terminal routes, optional backend metadata and same-execution page/specification source bytes. Independent webpage accuracy and current performance remain uncollected.

## Status counts

| Receipt | Findings | Open current | Open static | Recheck | Fixed verified | Detached | Evidence boundary | Policy/external | Historical unverified | Unmeasured |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| core | 31 | 6 | 0 | 9 | 9 | 7 | 0 | 0 | 0 | 0 |
| runtime | 26 | 24 | 0 | 0 | 2 | 0 | 0 | 0 | 0 | 0 |
| application | 23 | 0 | 18 | 4 | 1 | 0 | 0 | 0 | 0 | 0 |
| harness | 22 | 0 | 18 | 4 | 0 | 0 | 0 | 0 | 0 | 0 |
| cli-harness | 15 | 0 | 11 | 0 | 4 | 0 | 0 | 0 | 0 | 0 |
| Cross-cutting | 67 | 17 | 2 | 0 | 4 | 0 | 10 | 2 | 14 | 18 |

`open_current` means the source hash matches its receipt and the behavior remains open. `open_static` means source-traced without bounded runtime reproduction. `recheck_required` means a source file changed after review. `fixed_verified` closes only the named behavior. Detached findings are outside the built crate path. Evidence boundaries need stronger evidence; policy/external items need a decision or lie outside this repository; historical findings lack current verification; unmeasured items need a named workload and receipt.

## Repair order

1. **Network and service boundaries.** Close APP-SSRF-01/02, APP-PROXY-01, APP-FLARE-01/03, APP-BOUND-01, APP-MCP-01, RT-02/03/04/05/06/21 and CLI-02/05/07. Enforce per-hop address checks, bounded inputs, deadlines, ownership and cleanup on real listeners and fetch callers. Add negative connection and resource controls.
2. **Runtime correctness and bounds.** Work through RT-07/08/10/11/12/13/15/16/17/18/19/20/22/23/24/25/26, CORE-06/08/10..14/17..23 and CLI-03/04/06/09/10/11/12. Use real callers, bounded counterexamples and mutants. Wave4 aggregate controls cover CORE-01..05; revalidate CORE-06 and HARNESS-20 before carrying older findings forward.
3. **Current page counterexamples.** Retain cases 158/208/279/511 as a separate post-hoc set. Repair code literals, empty or unrelated output, missing links/cells, ordering, base resolution and excess content under an explicit page-purpose policy. Converter disagreement does not identify the correct output.
4. **Evidence and portability.** Complete independent annotations and the structural scorer before opening sealed labels. Resolve BUILD-02/03 and EVAL-05 before making current portability or speed claims; the aggregate pass does not close them. Public regression and peer observations do not substitute for holdout evidence.
5. **Formal obligations.** Close PROOF-01..07 with source-connected statements and deletion/fault controls. A model theorem does not close a runtime issue without a correspondence gate.

## Current repair evidence

The [fresh report](../benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json)
binds actual Webfold commands, complete outputs, source observations and immutable
runtime versions. Fifteen finite contracts pass; 26 remain unestablished, five
unavailable and one rejected. Native case977 now binds its actual terminal URI
and exact page/specification responses to the requested operation selector.
Unrelated case345 content remains rejected and further live attempts are blocked
by browser site-safety policy. Authentication, parking and partial previews do
not count as recovered documents.

The [current source cut](../benchmarks/review/repairs/recovery-native-trace/cut/provenance.json)
pins 98 members to `594a0b2f4bd3cfd701893014dd9ed8c84a1aec6198156c6761be8341997e51e9`.
Focused native transport, source and CLI gates passed; four compiling faults
reached assertion failures and returned green after exact source restoration.
The unchanged formal scope contains 149 authored declarations, 64 required
public theorem names and thirteen extracted roots with zero transitive axioms.
Transport and browser effects are tested separately. Both explicit zero targets
remain red. The [current acceptance receipt](../benchmarks/review/repairs/recovery-native-trace/cut/verification.json) binds both full gates, 138 inherited repair faults, 12 acquisition faults, 11 browser faults, two native-header faults, one rendered-CLI fault and four native-trace faults.

### Preceding coordinator evidence

The [coordinator provenance](../benchmarks/review/repairs/coordinator-wave1/cut/provenance.json)
pins 97 runtime/adapter source members to
`358c7934ed36a32713663bd4dd7112c64fd9745c2855df8b2c6a32b818288865`.
Only the library dispatcher and new pure coordinator differ from the preceding
runtime cut. All 54 development fixtures pass 211 assertions and 785 structural
checkpoints. Complete-byte parity finds no changes in 1,388 paired saved-input
calls; the original 58 remain 47 empty and 11 nonempty.

The selector is called by the actual budgeted library entry point. The exhaustive
six-pair test covers the pure table; the selected-operation test covers actual
classification, dispatch, exact requests and exclusion of unrelated operations.
The new selector, capability and dispatcher-bypass faults join the nine existing
acquisition controls. The [current acceptance record](../benchmarks/review/repairs/coordinator-wave1/cut/verification.json)
binds both full gates, 796 Rust test executions, all 138 inherited repair faults
and twelve acquisition faults with exact source restoration. The current CLI
retrieves case977's selected operation and passes four finite content checks.

The source-connected proof audit now covers 149 declarations, thirteen extracted
kernels and 64 required public theorem names with empty transitive axiom sets.
Nine new contracts cover total selection, the table, capability restrictions and
reachable recovery/refusal choices. The reviewed adapter removes exactly three
numeric-discriminant annotations, preserves types/constructors/bodies and rejects
unaccounted generated text; numeric representation operations remain unadmitted.

The [accepted acquisition pilot](../benchmarks/review/repairs/acquisition-pilot/cut/verification.json)
preserves the real CLI retrieval of case977's selected operation, passing gates
and nine acquisition faults under its 96-source identity. Earlier fresh-page
policy captures and the perf-cut remain historical; they were not recollected
for this coordinator wave. Independent webpage accuracy remains uncollected.

## Source-audit findings

Every finding ID from the five source receipts appears below. Exact caller, impact, counterexample, evidence grade, captured/current source hashes and closure gate are in the JSON ledger. Line numbers refer to the review receipt and may move after edits.

### Core and document conversion (31)

| ID | Status | Finding | Source | Evidence |
|---|---|---|---|---|
| CORE-01 | fixed_verified | Literal less-than text is consumed as a tag, losing visible content | `src/html_extract.rs:511` | tested: wave4 aggregate control returns assertion failure on the named mutation; exact source restoration passes |
| CORE-02 | fixed_verified | A self-closing slash on non-void script prevents raw-text skipping; script content appears in Markdown | `src/html_extract.rs:543` | tested: wave4 aggregate control returns assertion failure on the named mutation; exact source restoration passes |
| CORE-03 | fixed_verified | Hydration collected inside dropped navigation can re-enter content when visible output is thin | `src/html_extract.rs:551` | tested: wave4 aggregate control returns assertion failure on the named mutation; exact source restoration passes |
| CORE-04 | fixed_verified | JSON-LD description and articleBody inherit the headline prefix and become headings | `src/html_extract.rs:217` | tested: wave4 aggregate control returns assertion failure on the named mutation; exact source restoration passes |
| CORE-05 | fixed_verified | Whole-figure filtering drops semantic captions and figure content. This is current filtering policy, not an untested parser hypothesis | `src/html_extract.rs:99` | tested: wave4 aggregate control returns assertion failure on the named mutation; exact source restoration passes |
| CORE-06 | recheck_required | Unescaped Markdown punctuation changes the rendered meaning of literal HTML text | `src/html_extract.rs:167` | reproduced: release CLI; format-fidelity limitation |
| CORE-07 | open_current | The active signature arena accepts raw-text close-name prefixes. It exposes nodes inside script text, changing document signatures | `src/htmlfold/dom.rs:180` | reproduced: release CLI |
| CORE-08 | recheck_required | Cloning each complete subtree and repeated graph scans can require quadratic cumulative work/storage on a skewed term. Recursive cloning/collapse has no local depth bound | `src/fold.rs:97` | static: not executed |
| CORE-09 | fixed_verified | Division checks zero but not i64::MIN / -1; this Rust division panics rather than producing a residual or checked result | `src/fold.rs:391` | tested: current scoped gate plus named red/restored control |
| CORE-10 | open_current | append_child accepts self/ancestor cycles and leaves old-parent edges on reparenting. Recursive traversal/serialisation can loop or exhaust the stack | `src/dom.rs:241` | static: not executed |
| CORE-11 | open_current | Attribute/class/id and connectivity bookkeeping can diverge: class parsing appends, id maps are not kept current, child removal does not repair sibling links, set_text clears child edges without disconnecting nodes | `src/dom.rs:149` | static: not executed |
| CORE-12 | open_current | Text and attribute values are emitted without HTML escaping; id may be emitted twice. Serialising and reparsing can change literal data into markup | `src/dom.rs:404` | static: not executed |
| CORE-13 | open_current | Descendant matching selects the nearest matching ancestor without backtracking through later combinators, causing valid selectors to fail | `src/css.rs:235` | static: not executed |
| CORE-14 | open_current | Repeated ID selectors overwrite the previous ID requirement instead of requiring both | `src/css.rs:196` | static: not executed |
| CORE-15 | fixed_verified | Multiline CSV cells are emitted as literal line breaks within Markdown rows. Lone CR row delimiters are ignored | `src/document.rs:98` | tested: focused gate plus named red/restored mutants on the current src/document.rs digest; the historical defect was reproduced on the release CLI |
| CORE-16 | fixed_verified | Every row is padded to the widest row without an output/cell budget. Ragged inputs can cause quadratic output amplification. Archive byte limits do not bound the padded output | `src/document.rs:106` | tested: current scoped gate plus named red/restored control |
| CORE-17 | recheck_required | RTF Unicode handling drops surrogate pairs and does not implement uc fallback counts | `src/document.rs:886` | reproduced: release CLI |
| CORE-18 | recheck_required | DOCX parsing compares literal w: prefixes instead of namespace identities. An equivalent namespace prefix silently loses text | `src/document.rs:211` | reproduced: release CLI |
| CORE-19 | recheck_required | ODF cell cached values are concatenated with visible text; repetition is ignored for nonempty repeated cells | `src/document.rs:555` | reproduced: release CLI |
| CORE-20 | recheck_required | Empty c events are processed as open cells, so reading their value consumes later events. The header separator lacks a terminating newline, and rich inline runs stop at the first t | `src/document.rs:1163` | static: not executed |
| CORE-21 | recheck_required | Tables are buffered until document EOF rather than emitted at their source position; content order and separators diverge from convert_bytes | `src/document.rs:1218` | static: not executed |
| CORE-22 | recheck_required | Cached CSV/XLSX omit empty coordinate cells and do not pad sparse columns. Cached DOCX does not preserve table grids. These paths lack format parity with convert_bytes | `src/document.rs:1776` | static: not executed |
| CORE-23 | recheck_required | Filename sorting substitutes for package relationship/spine order and worksheet names. Valid package order can differ from filename order | `src/document.rs:655` | static: not executed |
| CORE-24 | fixed_verified | The local streaming allocation and cache comments overstate the implementation: CSV materialises all rows, XML entries/shared strings are allocated, DOCX tables are accumulated, and cache identities are caller-supplied u64. The BLAKE3/format collision claim does not describe the active API | `src/document.rs:1033` | tested: current scoped gate plus named red/restored control |
| CORE-25 | detached_boundary | Detached renderer has orphaned code fragments and obsolete font API references. Its tests are not build evidence for the release CLI | `src/htmlfold/emit.rs:43` | static: detached code, not compiled |
| CORE-26 | detached_boundary | Rule-index sorting discards specificity order before merging cached declarations. The detached CSS parser also drops type prefixes in compounds | `src/htmlfold/cascade.rs:335` | static: detached code, not executed |
| CORE-27 | detached_boundary | An unterminated body can slice before the final byte of a multibyte character. Detached colour parsing also slices arbitrary six-byte strings at fixed byte offsets | `src/htmlfold/css.rs:473` | static: detached code, not executed |
| CORE-28 | detached_boundary | Image paths are joined and read without confinement or file-size bounds; table spans and recursive layout lack local budgets | `src/htmlfold/layout.rs:487` | static: detached code, not executed |
| CORE-29 | detached_boundary | Unchecked SFNT offset+length and u16 search arithmetic can overflow. The rebuilt font copies an old checksum adjustment without recomputing the new whole-font adjustment | `src/htmlfold/subset.rs:53` | static: detached code, not executed |
| CORE-30 | detached_boundary | Partial rendering has no include-cycle/depth guard; recursive partials can exhaust the stack if this API is restored. Expression operator scans do not respect quoted literals | `src/pdfcn.rs:1207` | static: detached code, not executed |
| CORE-31 | detached_boundary | Supplementary Unicode CMap entries are not encoded as UTF-16 surrogate pairs; literal UTF-8/base-font text and the simplified font wrapper do not establish Unicode rendering fidelity | `src/htmlfold/emit.rs:170` | static: detached code, not executed |

### Execution and rendering (26)

| ID | Status | Finding | Source | Evidence |
|---|---|---|---|---|
| RT-01 | fixed_verified | Unterminated array causes non-progress allocation loop | `src/lift.rs:1069` | tested_current_source_with_static_reasoning |
| RT-02 | open_current | Origin changes retain prior origin state | `src/engine.rs:134` | static_source |
| RT-03 | open_current | WASM execution lacks fuel and recursion limits | `src/wasm.rs:880` | static_source_and_bounded_diagnostic |
| RT-04 | open_current | WASM ignores declared memory limits | `src/wasm.rs:1068` | tested_current_source |
| RT-05 | open_current | WASM handles are process-global and origin-unbound | `src/syscall.rs:300` | tested_current_source |
| RT-06 | open_current | Router accepts unbounded bodies, headers and connections | `src/router.rs:180` | static_source |
| RT-07 | open_current | Raster work and clip allocations are unbounded | `src/render.rs:395` | static_source |
| RT-08 | open_current | Non-ASCII CSS hex colours panic at byte boundaries | `src/layout.rs:297` | tested_current_source_render_branch_static_layout_branch |
| RT-09 | fixed_verified | Division overflow panics | `src/substrate.rs:291` | tested: current scoped gate plus named red/restored control |
| RT-10 | open_current | Completed if/else retains control frame | `src/wasm.rs:934` | tested_current_source |
| RT-11 | open_current | Float-to-integer conversions do not trap | `src/wasm.rs:1717` | tested_current_source_truncation |
| RT-12 | recheck_required | Supported operators silently change JS semantics | `src/lift.rs:1480` | tested: operator mapping refused at src/lift.rs:1487, scoped gate cargo test --locked --lib r12, unbound-Percent mutant red before the fix; the ternary and local-assignment clauses of the impact still reproduce and are not closed |
| RT-13 | fixed_verified | JS strings corrupt UTF-8 and escapes | `src/lift.rs:185` | tested: cargo test --locked --lib r13 on the current src/lift.rs digest, one-char-per-byte mutant red before the fix; numeric-literal scanning named in the impact is not covered |
| RT-14 | fixed_verified | Public WASM lifting remains unconditional stub | `src/lift.rs:1925` | tested: cargo test --locked --lib r14 on the current src/lift.rs digest, accept-all mutant red before the fix; refusal only, no wasm-to-Term decoder exists and wasm modules do not lift |
| RT-15 | open_current | Inline handler extraction uses relative offset as absolute | `src/engine.rs:2159` | static_source |
| RT-16 | open_current | Unicode lowercasing invalidates script byte offsets | `src/engine.rs:2185` | static_source |
| RT-17 | open_current | Script extraction ignores type, src and errors | `src/engine.rs:2146` | static_source |
| RT-18 | open_current | Proxy response splitting consumes body separators as headers | `src/headless.rs:619` | static_source |
| RT-19 | open_current | Selector misses fall back to unrelated content | `src/headless.rs:393` | static_source |
| RT-20 | open_current | Workflow waits cannot advance timers | `src/workflow.rs:251` | static_source |
| RT-21 | open_current | Navigation bypasses syscall block policy | `src/engine.rs:128` | static_source |
| RT-22 | open_current | innerHTML replacement leaves old arena and indexes | `src/engine.rs:801` | static_source |
| RT-23 | open_current | Relative parent shift does not shift descendant geometry | `src/layout.rs:1230` | static_source |
| RT-24 | open_current | Nested backgrounds force repeated vector shifts | `src/layout.rs:1200` | static_source |
| RT-25 | open_current | Raster flush aliases offscreen X into later rows | `src/render.rs:251` | tested_current_source_diagnostic |
| RT-26 | open_current | Origin parser drops non-default HTTPS port80 | `src/syscall.rs:433` | tested_current_source_selected_case |

### Acquisition, protocol and application (23)

| ID | Status | Finding | Source | Evidence |
|---|---|---|---|---|
| APP-SSRF-01 | open_static | There is no scheme, resolved-address, redirect-hop, or destination-network guard before requesting a host. A tool caller can target loopback/private/link-local services directly, or use a public URL that redirects there. This violates the documented SSRF boundary and can expose local services or metadata to a process with network access | `src/fetch.rs:184` | Static; no request was sent. `src/fetch.rs:279-285` dispatches the URL to the client; caller settings at `src/bin/webfold_mcp.rs:543-556` allow redirects. |
| APP-SSRF-02 | open_static | Sitemap `<loc>` values are fetched recursively through `curl` without scheme, origin, DNS/address, response-size, or total-child limits. A sitemap can direct the process to private endpoints or make it fetch a very large tree. The recursion depth limit of four does not bound nodes or bytes | `src/sitemap.rs:35` | Static; no live crawl/network request. `src/sitemap.rs:49-76` performs the fetch and `src/sitemap.rs:55-58` follows every location. |
| APP-PROXY-01 | open_static | CONNECT bypasses configured URL rules and dials the requested host and port directly, creating a tunnel to private/local services for clients of this unauthenticated local proxy. Plain HTTP requests do apply substring rules, but also forward arbitrary destinations. The proxy parser discards request bodies, so POST semantics are silently lost | `src/proxy.rs:201` | Static; no listener started. CONNECT code at `src/proxy.rs:201-214`; ordinary forwarding and rule checks at `src/proxy.rs:216-235`; request body discarded at `src/proxy.rs:263-286`. |
| APP-FLARE-01 | recheck_required | The service listens on `0.0.0.0:8191` without authentication. `/v1` accepts caller-chosen navigation URLs, POST data, cookies, proxy and persistent sessions. Remote clients on reachable interfaces can use the process as a browser-based SSRF relay and create unbounded non-expiring sessions | `src/bin/flaresolverr.rs:663` | Static; no server started. Host selection `src/bin/flaresolverr.rs:718` via `listener_host` `:50`, loopback by default; route wiring `:737-752`; unauthenticated request/session handlers `:459,669`. |
| APP-FLARE-02 | fixed_verified | The response unconditionally reports `status: ok` and `message: Challenge solved!` for any successful navigation call, including an unresolved challenge or ordinary 403 response. Consumers can accept a blocked page as solved | `src/bin/flaresolverr.rs:529` | tested: cargo test --locked --bin flaresolverr at src/bin/flaresolverr.rs sha256 9a26ab53, 10 passed / 0 failed, the four response tests among them; six named response mutants at exit 101 with a restored pass are bound to the earlier 5da989dd generation in benchmarks/review/repairs/flare-controls.json |
| APP-FETCH-01 | open_static | `ensure_robots` synchronously invokes `Handle::current().block_on(...)` from the async fetch path, and does the same for response bytes. This is a nested blocking runtime operation and can panic or stall when called on an entered Tokio runtime, making the advertised robots/rate-limit path unreliable | `src/fetch.rs:125` | Static call-path analysis only; no cargo/runtime reproduction. `ensure_robots` uses `Handle::current().block_on` at `src/fetch.rs:125-150`, called directly from async `fetch_inner` at `:191-198`. |
| APP-CRAWL-01 | open_static | Three configuration/result contracts are not met: discovered links are queued at `depth + 1` without enforcing `max_depth`; `max_retries > 1` still schedules only one retry; and the returned metrics value is always `CrawlMetrics::default()` while the live metrics are held only in an inaccessible `Arc` | `src/streaming_crawl.rs:88` | Static; no cargo/test run. Queueing `:213-224`; retry logic `:251-258`; return of default metrics `:333`. |
| APP-DIFF-01 | open_static | Both diff functions initialize `modified` as an empty vector and never populate it; the adjacent delete+insert grouping described in comments is absent. API consumers and watch classifications cannot distinguish modified lines through the advertised field | `src/diff.rs:43` | Static. `Record::diff_with` at `src/diff.rs:40-67`; same empty initialization appears in `diff_markdown` at `:72-77`. |
| APP-BOUND-01 | open_static | The effective request timeout is clamped to at least 30 seconds, so callers requesting shorter deadlines do not receive them. After headers, `resp.bytes()` reads the full response without an application-level byte cap, allowing a large response to consume unbounded memory relative to configured page/crawl budgets | `src/fetch.rs:279` | Static; no network test. Timeout floor at `src/fetch.rs:279-285`; full-body collection at `:293-298`. |
| APP-MCP-01 | open_static | Input lines have no byte limit (`BufRead::lines()` allocates the full line), and subprocess stdout/stderr are collected fully by `wait_with_output`; tool schemas do not impose runtime argument caps. A malformed or oversized local MCP request/output can consume unbounded memory | `src/bin/webfold_mcp.rs:70` | Static. Input loop `src/bin/webfold_mcp.rs:70-84`; captured child streams `:1873-1901`. |
| APP-WATCH-01 | open_static | Every check stamps `now` with the literal date `2026-08-30`, so alerts are stale and repeated runs are indistinguishable by time. The locally built `FetchOptions` at `:119-124` is assigned to `_opts` and never passed to `WebSource::fetch`, so its timeout/redirect policy has no effect | `src/watch.rs:134` | Static; no network or clock test. `src/watch.rs:113-135`. |
| APP-CDP-01 | open_static | `DOM.getOuterHTML` discards the supplied node id and always serializes the document root. Element-scoped reads return the whole page, so automation gets a false result for a valid node query | `src/cdp.rs:939` | Static source and caller-contract review; no CDP session was run. The node id is read into `_node_id` and ignored at `src/cdp.rs:939-953`; selector-to-node mapping is written at `:920-936`. |
| APP-CDP-02 | open_static | When the argument array has exactly four entries, `isFunction` is true, and the expression is a string, the handler reads `args[4]` without checking its length. The per-connection handler can panic on a syntactically valid request | `src/cdp.rs:770` | Static; `dispatch` at `src/cdp.rs:379` calls the handler. No runtime reproducer was run. |
| APP-CDP-03 | open_static | The wildcard arm returns an empty success object for every unrecognized method. This contradicts the explicit `unsupported` errors for selected methods and makes clients treat arbitrary unsupported commands as implemented | `src/cdp.rs:432` | Static dispatch review only. |
| APP-JOBS-01 | recheck_required | Tokio `interval` rejects a zero duration by panicking. A valid-looking CLI value terminates the watch command before its first report | `src/jobs.rs:226` | Static caller trace; runtime not run. |
| APP-SOCIAL-01 | recheck_required | The same-community restriction is a substring check, not a parsed hostname/origin comparison. A link such as `https://notreddit.com/` contains `reddit.com`, so a crawl started at `https://reddit.com/` can cross the declared community boundary. This also makes the routing result depend on URL path/query text | `src/social.rs:454` | Static; the MCP caller is `src/bin/webfold_mcp.rs:475-482`. |
| APP-DNS-01 | open_static | The reconstructed buffer contains only this record’s RDATA and zero padding before it. A valid compression pointer in MX/NS RDATA back to the echoed question or a previous answer therefore reads zeros rather than the original name and can return an empty or wrong exchange/name-server value | `src/dns.rs:323` | Static parser trace. The limitation is documented in the source; no network query was made. |
| APP-SSL-01 | open_static | `parse_time` accepts any UTF-8 time bytes, then slices the string at fixed byte offsets. A malformed peer certificate containing a multibyte UTF-8 sequence crossing one of those offsets can panic during metadata extraction. Since the leaf is captured before the verifier returns its rejection, certificate invalidity does not prevent this path | `src/ssl_chain.rs:104` | Static source analysis only; certificate mutation and handshake were not run. |
| APP-SSL-02 | open_static | `chain_len` is never assigned and the verifier stores only the leaf certificate. Every report therefore exposes the default zero, including a successful verified handshake, rather than the chain length its field promises | `src/ssl_chain.rs:27` | Static dataflow only. |
| APP-MCP-02 | open_static | String escaping covers backslash, quote, LF, and tab but omits carriage return and other JSON control characters; object keys and string request IDs are also interpolated without JSON escaping. Tool output containing a CR/control byte or an ID containing a quote can produce invalid JSON-RPC output | `src/mcp.rs:310` | Static; module is public in `src/lib.rs`, but no current `src/main.rs` dispatch was found. |
| APP-MCP-03 | open_static | The child’s stdout and stderr are piped but not drained until `try_wait` says the child has exited. If either pipe fills, the child blocks in write while the parent waits for exit, so a valid high-output command is killed only at its tool timeout (up to hours for WARC) | `src/bin/webfold_mcp.rs:1873` | Static process-I/O control-flow review only. |
| APP-WARC-01 | open_static | When `threads > 1`, the command omits the caller-supplied `limit` and invokes `warc --threads N` without `--max`; the advertised processing bound is ignored and can turn a bounded request into a full-corpus run | `src/bin/webfold_mcp.rs:419` | Static argument-flow review only. |
| APP-FLARE-03 | fixed_verified | The global session map mutex guard was held across `navigate_with_retry(...).await`. A slow or challenged navigation using any session blocked every other session-backed request and session create/list/destroy operations behind network I/O and retry delays | `src/bin/flaresolverr.rs:495` | tested: cargo test --locked --bin flaresolverr in /home/socol/oc-tmp/wf-f3 on src/bin/flaresolverr.rs sha256 9a26ab5332df33c3f2442e86353c57036bd2b9faab0f8a266067d93701bebacc, pre-fix 9 passed / 1 failed exit 101 (a session parked on a listener that accepts and never answers blocked a second session past the 1.5 s bound) to post-fix 10 passed / 0 failed exit 0; a mutant re-holding the map guard is 9 passed / 1 failed exit 101 with the digest restored byte-exact; the working tree did not compile at gate time (src/proxy.rs and src/sitemap.rs mid-edit by other owners), so the gate ran in the copy |

### Harness and benchmark infrastructure (22)

| ID | Status | Finding | Source | Evidence |
|---|---|---|---|---|
| HARNESS-01 | recheck_required | Per-fixture bytes_per_sec_min treats elapsed seconds as milliseconds, overstating throughput by 1000x. The aggregate KiB/s branch uses seconds correctly, so receipt fields contradict each other | `benchmarks/competitive/openserp/scripts/run_perf.sh:55` | reproduced: bounded arithmetic |
| HARNESS-02 | recheck_required | CLI and Go benchmark failures are discarded. Failed commands can contribute latency samples and the reporting script can exit successfully | `benchmarks/competitive/openserp/scripts/run_perf.sh:48` | static: source trace only |
| HARNESS-03 | recheck_required | CLI process timing includes startup, fixture I/O and shell clock overhead, while Go benchmarks measure in-process parser work. Fixture selection is search_* for the shell versus benchmark-selected inputs upstream. No matched parser speedup follows from these arms | `benchmarks/competitive/openserp/scripts/run_perf.sh:44` | static: source trace only |
| HARNESS-04 | open_static | Linux /proc stat RSS is resident pages; dividing that count by 1024 labels it KiB without multiplying by system page size. This underreports RSS by roughly the page byte count. Raw whitespace splitting also misparses process names with spaces | `benchmarks/competitive/robustness/load/monitor_process_tree.py:16` | reproduced: current process through snapshot |
| HARNESS-05 | open_static | Final failure selection ignores false assertions when a row has an explicit unsupported verdict. The reverse-rule case can violate its asserted contract without failing this gate | `benchmarks/competitive/contract_checks/run_workflow_contracts.py:428` | reproduced: real row and selection functions on synthetic input |
| HARNESS-06 | open_static | Registration detection accepts a failure diagnostic containing the server name after masking the command status. Missing-registration text can pass the registration check | `scripts/mcp-health-check.sh:62` | reproduced: real check function with local command fixture |
| HARNESS-07 | open_static | The compatibility matrix exits 0 after connection failure and leaves successful process status after recorded operation failures. PASS means promise resolution rather than matching an expected value. This is a recorder, not a reliable exit-code gate | `compat/parity.mjs:14` | static: source trace only |
| HARNESS-08 | open_static | select checks initial pipe readability, but blocking text readline can exceed the request deadline on a partial line. Undrained stderr can fill and block the child. MCP isError and envelope/schema checks are incomplete | `scripts/mcp-smoke.py:93` | static: source trace only |
| HARNESS-09 | open_static | A caller-supplied existing index path is unlinked before checks; the default path is disposable but the override has no disposable-path guard. Fetch assertion also admits status 0 with empty Markdown | `scripts/mcp-smoke.py:162` | static: source trace only |
| HARNESS-10 | open_static | Adapter records child returncode but returns successful process status without validating expected row count or content. Empty fixture glob or nonzero child with empty stdout can produce an apparently valid empty timing receipt | `benchmarks/competitive/crawl4ai/scripts/run_content_adapter.py:22` | static: source trace only |
| HARNESS-11 | open_static | zip(urls,results) silently drops unmatched requests when fewer results are returned and assumes result order matches request order. Neither arm runner asserts completeness, marker correctness or successful row statuses before returning 0 | `benchmarks/competitive/crawl4ai/scripts/run_crawl4ai_job.py:33` | static: source trace only |
| HARNESS-12 | open_static | Replay copies fixture hashes/lengths from the oracle without hashing opened fixture bytes. It labels attempted CLI execution MEASURED even after nonzero status/invalid JSON, without comparing normalised fields to the oracle | `benchmarks/competitive/openserp/scripts/run_webfold_probe.py:39` | static: source trace only |
| HARNESS-13 | open_static | Missing engine directories or unreadable fixtures are skipped, allowing empty or incomplete output with success status. Parser errors are recorded, not fatal; only final repeat result/error is retained | `benchmarks/competitive/openserp/scripts/bench-openserp/main.go:96` | static: source trace only |
| HARNESS-14 | open_static | Workflow errors are recorded but do not change exit status; zero/invalid repeats can produce no rows. API calls have no outer deadline. A separately qualified receipt is required | `benchmarks/competitive/steel/scripts/run_t3.mjs:46` | static: source trace only |
| HARNESS-15 | open_static | Timeout requests Target.closeTarget but has no hard stop if that close reply never arrives. The declared operation timeout is not a complete socket lifetime bound | `benchmarks/competitive/robustness/load/webfold_cdp.js:99` | static: source trace only |
| HARNESS-16 | open_static | Capabilities report successful protocol responses without validating rendering bytes or emitted content. The source correctly labels tool presence and performance limits, but process exit alone does not signal all checks passed | `benchmarks/competitive/capabilities/probe.py:44` | static: source trace only |
| HARNESS-17 | open_static | The deployed-binary example ignores child status and treats last-line substring presence as fetch success. It has no request/process deadline and does not prove listing schema or nonempty content | `examples/mcp_probe.rs:33` | static: source trace only |
| HARNESS-18 | open_static | The concurrent-throughput test is a sequential synthetic loop. No memory measurements or peer runs support its concurrency, memory or comparative performance prose. Other timing comments specify different thresholds from assertions | `tests/dynamic_hydration_bench.rs:273` | static: source trace only |
| HARNESS-19 | open_static | Stealth parity assertions check generated script substrings, not execution/reflection/client-hint behaviour. These tests cannot establish actual browser stealth or peer parity | `tests/red_team_stress.rs:536` | static: source trace only |
| HARNESS-20 | recheck_required | Table tests preserve labels and pipe presence without verifying a valid Markdown table/grid. Named parity tests replay copied fixtures against Webfold only, not a current peer build | `tests/firecrawl_compat.rs:408` | static: source trace only |
| HARNESS-21 | open_static | One 1 MB/5 MB synthetic extraction pair, with an optional warm retry and a generous ratio threshold, does not prove linear complexity, repeatable throughput or memory bounds. The suite does not perform an actual network crawl | `tests/real_world_stress.rs:841` | static: source trace only |
| HARNESS-22 | open_static | Scanner timing uses one rounded sample per mutable fetched repository with no revision/hash pin and no binary identity in output. Classification labels are printed without a gold oracle | `scripts/bench_scanner.sh:37` | static: source trace only |

### CLI, build and configuration (15)

| ID | Status | Finding | Source | Evidence |
|---|---|---|---|---|
| CLI-01 | fixed_verified | CLI curl failures returned successful empty output | `` | Real release baseline unreachable port: exit0 and empty stdout/stderr. Current focused gate3/3 and finite ignored-status mutant exit101. |
| CLI-02 | open_static | Sitemap recursion has no cycle/depth/total-byte budget | `` | Static call-path review; no live network probe. |
| CLI-03 | open_static | Sitemap XML scanner increments byte offsets before UTF8 slicing | `` | Trailing non-ASCII text can place the next slice inside a code point; static finding. |
| CLI-04 | open_static | Batch concurrency zero never acquires semaphore; task creation/output buffering scale with all URLs | `` | Static review of public API; concurrency bounds do not bound allocation. |
| CLI-05 | open_static | Default live crawl multiplies usize::MAX by four; same-host parsing is string-based | `` | Debug overflow and release wraparound affect the default frontier bound. Vec::pop gives DFS while comments say BFS. Static finding. |
| CLI-06 | open_static | WARC declared lengths and header lines allocate without limits; malformed reads silently stop | `` | Static source review; no hostile large allocations executed. |
| CLI-07 | open_static | Waiting for gunzip after early record limit can leave its unread pipe full | `` | Static process-lifecycle finding; no blocking probe executed. |
| CLI-08 | fixed_verified | CLI reports current VmRSS as peak and extrapolates million-page throughput; signature filtering described as certified constant work | `` | Prose/output corrected; this does not supply a resource/complexity proof. |
| CLI-09 | open_static | Batch file throughput counts unreadable/nonUTF8 files as completed | `` | Static denominator finding. |
| CLI-10 | open_static | Several subcommands index missing arguments and panic | `` | Static argument-path inspection. |
| CLI-11 | open_static | Note export lexical folder check does not stop symlink escape or atomically reserve output | `` | Static filesystem boundary finding; no external files written. |
| CLI-12 | open_static | Scrape ignores supplied positional base; redirect destinations/status are not carried through conversion | `` | Static fidelity/status finding. |
| CLI-13 | fixed_verified | Diagnostic dataset CSV reader drops delimiters, corrupts UTF8 and accepts malformed records; scores exclude failed fetches | `` | Baseline4 failing unit fixtures; strict UTF8/quote parser, non-vacuous scoring, all eligible attempts retained;10 focused tests pass and3 finite controls fail assertions on the recorded CLI source. The current wave4 aggregate gate passed; this closes only the named behavior. |
| CLI-14 | open_static | GitLab pipeline invokes formal controls without installing Lean/Charon/Aeneas | `` | GitHub provisioning updated separately; hosted execution unverified. |
| CLI-15 | fixed_verified | README headless serve example passes --stealth as port | `` | Corrected example gives explicit9222; source CLI positional parsing unchanged. |

## Cross-cutting obligations and boundaries

| ID | Status | Finding | Priority | Closure condition |
|---|---|---|---:|---|
| PROOF-01 | open_current | Full modular frequency associativity | P1 | Prove grouping equality for all BitVec 32 inputs with empty transitive axiom sets and deletion/false-premise controls. |
| PROOF-02 | open_current | Whole-map template fold refinement | P1 | Define the map operation and absent/present-zero semantics; prove runtime refinement and add source-drift and deletion controls. |
| PROOF-03 | open_current | Carrier equivalence for Aeneas interaction trees | P2 | Prove the required carrier relation or keep the carrier change and claim boundary explicit. |
| PROOF-04 | open_current | Source-connected parser model | P1 | Derive parser transitions from runtime structures and prove containment/delimiter properties; mutate close matching and hidden-subtree transitions. |
| PROOF-05 | open_current | Runtime flow simulation and cost correspondence | P1 | Relate lifter, DOM, substrate and flow operations; account for allocations/recursion; mutate a runtime operation. |
| PROOF-06 | open_current | Network predicates are not enforced network policy | P1 | Enforce scheme/address policy at each connection and redirect hop; test loopback/private/link-local IPv4/IPv6 through native, proxy and sitemap paths with connection-level mutants. |
| PROOF-07 | open_current | Translator/build trusted perimeter | P2 | Pin translator source/binaries and build inputs; retain regen diffs; execute hosted workflow and retain logs. |
| EVAL-01 | unmeasured | Independent dataset remains empty | P1 | Run the 60-page/12-domain pilot; then collect 1,200 pages across six strata and 120 domains with 300/900 domain-grouped split; retain every acquisition failure; release gate must exit 0. |
| EVAL-02 | policy_or_external | Independent annotation and adjudication are not performed | P1 | Freeze source-first instructions; annotate without output exposure; recompute agreement; adjudicate every disagreement; retain role receipts/hashes. |
| EVAL-03 | unmeasured | Structural Markdown scorer is absent | P1 | Specify parser/normalisation and full-output scorer before sealed labels open; require corruption mutants red and valid outputs green. |
| EVAL-04 | unmeasured | Sealed evaluation and permissions need independent controls | P1 | Keep labels outside development checkout; document access boundary; manually review permission evidence; exclude records without a public redistribution basis from public release. |
| EVAL-05 | open_current | Controlled paired timing acceptance | P1 | Rebuild clean pinned source; run randomised paired rounds with host load/affinity receipts; compute declared paired intervals; withdraw speed claims if gate fails. |
| EVAL-06 | evidence_boundary | Historical 54-fixture corpus is development data | P2 | Keep as regression data; exclude from independent holdout and population claims. |
| EVAL-07 | evidence_boundary | Historical Firecrawl labels are partial and sometimes contradictory | P2 | Use only as historical selection context; do not score current output as full gold; keep source changes and acquisition outcomes separate. |
| EVAL-08 | evidence_boundary | Current acquisition counts are harness outcomes, not product coverage | P1 | For product acquisition claims, run each product under a frozen common request policy and retain per-product status/failure denominators. |
| EVAL-09 | evidence_boundary | Visual pilot cannot establish screenshot-aligned quality | P1 | Use same-input complete DOM pairs for converter evidence; treat screenshot judgements as anchor; do not score inaccessible requested content. |
| EVAL-10 | open_current | Independent contracts needed for code, links, tables and excess content | P2 | Define page-purpose and visibility policy, code literal/order, table/link/base and excess-content contracts; obtain independent labels and finite corruption controls. |
| EVAL-11 | unmeasured | Literature, novelty and authorship remain unsettled | P2 | Complete literature/novelty review and agree venue/authorship from documented contributions before submission. |
| EVAL-12 | unmeasured | External benchmark rights and overlap are unchecked | P2 | Pin candidates; review source rights and duplication against development data; retain report before comparison. |
| EVAL-13 | unmeasured | Domain bootstrap and per-stratum intervals are unavailable | P2 | After freeze, compute page/domain, per-stratum results and declared domain-bootstrap intervals; report refusals and empty output. |
| EVAL-14 | evidence_boundary | Static and rendered acquisition lanes must remain separate | P2 | Keep separate denominators, versions, readiness and same-input arm receipts; do not aggregate acquisition outcomes as converter accuracy. |
| BUILD-01 | fixed_verified | No-default-features build failure | P2 | Keep the bench binary behind the native feature and rerun both clean checks plus the compile-domain mutant after Cargo target changes. |
| BUILD-02 | open_current | GitLab formal job lacks tool provisioning | P2 | Provision pinned tools or explicitly fail closed; run hosted GitHub/GitLab jobs and retain logs. |
| BUILD-03 | open_current | Build and benchmark provenance is not fully relocatable | P2 | Archive exact source/tool/runner/input pins and reproduce from a fresh checkout plus hosted CI; reject missing or changed inputs. |
| BUILD-04 | unmeasured | External dependency/helper audit remains open | P2 | Pin provenance and versions; audit trusted perimeter and retain SBOM/integration controls. |
| BUILD-05 | open_current | Runtime resource bounds remain unproved | P1 | Define and enforce input/depth/step/output/queue bounds per entrypoint; test hostile scaling and resource caps; remove unsupported claims. |
| BUILD-06 | evidence_boundary | Legacy source size/fanout exemptions remain | P3 | Keep exemptions accurate; reduce with bounded modularisation; do not claim unexempted perimeter compliance. |
| VIS-01 | open_current | Visible service and AI-solutions content disappears | P1 | Add frozen-source page-purpose contracts and repair active scanner; assert visible core material is not replaced by empty/unrelated output. |
| VIS-02 | open_current | Highlighted code loses identifiers and literal fidelity | P1 | Preserve typed code literals; assert identifiers/order/punctuation/whitespace/language; inject removal/reorder mutants. |
| VIS-03 | open_current | Useful links and table values are omitted or degraded | P1 | Add source-grounded link-target and table-cell contracts for 6/18/30/43/64/65; test visibility/purpose policy and deletion mutants. |
| VIS-04 | open_current | Inline styled text ordering changes | P2 | Assert ordered inline tokens on frozen inputs; reject reorder mutants. |
| VIS-05 | open_current | Large navigation and promotion content remains | P2 | Specify page-purpose/visibility policy and retain both core-loss and excess-chrome controls; do not prune by recurrence alone. |
| VIS-06 | fixed_verified | Declared HTML base is ignored in a live path | P2 | Preserve declared, final and request URL precedence with live URL tests and finite mutants when URL resolution changes. |
| VIS-07 | evidence_boundary | Exploratory visual judgements are not gold | P2 | Keep as counterexamples; require independently annotated sealed pages before quality claims. |
| COMP-01 | historical_unverified | standalone-build-missing-ruler-modules | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-02 | evidence_boundary | canonical-binary-dirty-fold-dependency-patches | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-03 | historical_unverified | bedrock-htmlfold-enospc | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-04 | historical_unverified | wayback-http-429 | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-05 | historical_unverified | heritrix-host-constraints | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-06 | evidence_boundary | maxun-fixture-status-only | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-07 | evidence_boundary | openserp-public-regression-corpus | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-08 | fixed_verified | full-suite-plain-text-hang | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| COMP-09 | unmeasured | k6-load-not-run | P2 | Repeat only when making this peer claim, with matched workload/build, full denominator and independent quality contract. |
| ROB-01 | unmeasured | malformed-inputs | P1 | Malformed HTML, UTF-8, JSON, WARC, SERP, sitemap and workflow inputs produce bounded errors or explicit classifications without panic or false success. |
| ROB-02 | unmeasured | timeouts | P1 | Per-request and whole-job deadlines terminate work, report timeout stage, and leave no orphan process or task. |
| ROB-03 | unmeasured | retry-storm | P2 | 429/5xx/connection failures honour retry limits/backoff and do not amplify requests; Retry-After handling is recorded. |
| ROB-04 | unmeasured | isolation | P1 | Concurrent sessions cannot leak cookies, DOM, headers, records, or output paths across tenants/jobs. |
| ROB-05 | unmeasured | cancel | P1 | Cancellation interrupts fetch, browser, WARC, batch and MCP work and returns a terminal cancellation result. |
| ROB-06 | unmeasured | restart-recovery | P2 | Process/service restart leaves no corrupted index or partial-success ambiguity; resumable lanes identify completed work. |
| ROB-07 | unmeasured | soak-stability | P2 | Declared duration and request volume complete with bounded error rate, latency drift, RSS growth and file-descriptor growth. |
| ROB-08 | unmeasured | resource-limits | P1 | CPU, memory, disk, file descriptors and child-process limits yield explicit resource errors before host exhaustion. |
| ROB-09 | unmeasured | oom-behaviour | P1 | Large pages, WARC records, queues and browser jobs remain bounded or fail with retained evidence; no silent truncation. |
| ROB-10 | unmeasured | protocol-stress | P1 | Malformed/fragmented/oversized MCP JSON-RPC and CDP messages receive protocol errors and preserve server liveness. |
| LEGACY-WA-01 | historical_unverified | CLI search adapter and normalized SERP output | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-02 | historical_unverified | Blocked-versus-empty acquisition classification | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-03 | historical_unverified | Static-to-browser/challenge escalation | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-04 | historical_unverified | High-volume identity and rotating egress | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-05 | historical_unverified | Per-domain pacing and retry governance | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-06 | historical_unverified | Content-addressed fetch cache | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-07 | historical_unverified | User-agent and TLS fingerprint strategy | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-08 | historical_unverified | Geo/market controls | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-09 | historical_unverified | CLI proxy/profile wiring | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| LEGACY-WA-10 | historical_unverified | Scrape output limits and structured selection | P3 | Re-triage against current product scope and safe network policy before assigning implementation. Do not adopt fingerprint, egress rotation or volume targets without review. |
| EVAL-15 | policy_or_external | Publisher and template-family grouping requires manual rationale | P2 | Retain a source-grounded grouping rationale for every publisher/template family; independently audit split grouping before freeze. Do not treat string equality as proof that related domains were grouped. |
| DATA-VALIDATOR-01 | open_static | Adjudication role is not bound to an adjudication artifact | P1 | Add a hashed adjudication receipt with page_id, independent role_id, decision and ordered blocks; require its blocks to equal gold. Add missing-artifact, wrong-page, reused-role and gold-mismatch mutants; all must fail, restored synthetic clean and full gates pass. |
| DATA-VALIDATOR-02 | open_static | Annotation and gold artifact byte counts are not checked | P2 | Validate bytes against every present artifact descriptor, including suffix-list, annotations, gold and input. Mutate each descriptor length and require failure, then restore the complete synthetic clean gate. |
| CACHE-01 | fixed_verified | Document cache hits require exact source and format equality; retention limits count payload only | P2 | Keep exact-byte and format checks, bounded entry/payload retention, and all four mutation controls on the active cache path. Treat memory figures only as accounted retained payload, not RSS or a whole-conversion bound. |

## Dataset and evaluation boundaries

- The pinned upstream CSV has 1,000 historical snippet rows. It has no frozen HTML or complete Markdown gold. Do not treat blank labels, old errors or changed current pages as extraction truth.
- The current HTTP capture retains all 1,000 URL outcomes. It completed 646 common-input converter pairs and retains 354 non-success or unsupported outcomes. These are harness counts, not per-product acquisition coverage.
- The visual archive has 20 cases selected before output review and four post-hoc cases. Both converters processed all 48 DOM snapshots. Screenshot alignment is uncertain in 20 cases. AI reviews are anchor evidence, not independent human gold.
- The independent release targets 1,200 pages across 120 domains and six strata, with 300 development and 900 sealed test pages. The manifest has zero collected pages. The normal manifest gate exits 0 for zero rows; the release gate exits 1. Its first diagnostic combines frozen status and suffix pin, while the current manifest is `planned` and contains the pinned suffix list.
- Eleven synthetic dataset mutants are rejected and a synthetic complete release passes. These controls validate receipt checks, not legal permission, gold truth, manual publisher grouping or access control. The current validator also accepts a distinct adjudicator role string without a hashed adjudication artifact, and does not compare byte counts for annotation/gold artifacts.
- CORE-15 and CORE-16 have focused document regressions and four assertion-failing mutants recorded in the repair lane. CORE-22 only closes cached CSV handling; cached XLSX/DOCX remain open. CORE-24 and CACHE-01 have four passing cache tests and four assertion-failing cache mutants in `benchmarks/review/repairs/cache-controls.json`; the payload cap is not an RSS bound. See per-row evidence in the JSON ledger.

## Historical acquisition requirements

The ten `LEGACY-WA-*` records come from a dated 2026-09-08 catalogue whose original evidence is unavailable. They are historical proposals, not current verified defects. Re-triage against current scope and safe network policy before implementation. Login, CAPTCHA, geo blocking, rotating egress and fingerprint impersonation are not automatically valid acceptance targets.

## Verification rule

A row closes only after its named current-source gate passes, its finite negative control fails on mutation, and the restored clean gate passes. Prose edits, changed source without re-review, timeouts, synthetic-only release data and successful invocation alone do not close product behavior.

Run `python3 tools/webfold/check_repair_ledger.py --controls` to verify frozen source hashes, all source IDs, source references and summary counts. The controls reject a dropped finding, duplicate finding, changed source hash, missing source coverage entry and undisposed unavailable reference.
