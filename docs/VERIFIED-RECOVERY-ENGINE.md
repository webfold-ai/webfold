# A verified, polymorphic recovery engine

Current merge-review note (2026-10-03): the native-trace acceptance statements below describe the preserved 2026-10-01 cut. The current source has separate receipts under `benchmarks/review/repairs/pr6-merge-ready`; its Webfold/acquisition audit covers 173 declarations. Historical aggregate pass statements must not be inherited by the current tree.

Engine plan · 2026-10-01. Proposed architecture carries grade **anchor**;
implemented pilot results carry grade **tested** and link to their receipts.

The [acquisition pilot](../benchmarks/review/repairs/acquisition-pilot/README.md)
and [typed coordinator](../benchmarks/review/repairs/coordinator-wave1/README.md)
implement source-extracted budget decisions, typed library/CLI dispatch and
selected-operation ReDoc extraction. Nine constructive coordinator contracts
cover the finite response/capability table. The recorded formal scope audits 149
source declarations, 13 extracted kernel roots and 64 required public theorem
names with zero transitive axioms, including `sorryAx`; see
[`proof/README.md`](../proof/README.md). A previously recorded
rendered-candidate `./tools/webfold/check.sh` run exited 0. Its full controls
stopped at a nonunique native timeout fault anchor with exact source restoration.
The selector was corrected. The native-trace controls and both fresh aggregate gates now pass, with
842 Rust test executions; see the [current acceptance receipt](../benchmarks/review/repairs/recovery-native-trace/cut/verification.json). The broader polymorphic engine remains proposed; no
performance improvement is claimed.

## Outcome

Make the supported scraping entry points obtain the requested document, preserve
its identity and structure, and explain a failed acquisition precisely. Build a
bounded strategy coordinator in Rust whose executing decisions are extracted
through Charon/Aeneas and proved constructively in Lean. Extend that coordinator
into a polymorphic engine that composes registered strategies and selects useful
compositions from measured evidence.

Delivery starts with the existing API-document recovery and the real rendering
path. Each implementation wave must deliver a requested-content result or an
attributable rejection on its target case, alongside the relevant proof. The
target remains complete requested-content recovery across the benchmark.

## Grounding and priorities

The frozen conversion cohort remains **58 cases: 47 still empty and 11
nonempty**. That count is distinct from the fresh-acquisition review of those
47 cases. Its immutable wave-one report verifies requested content in 14 and
leaves 33 unresolved: one rejected for forbidden unrelated content, six
unavailable, and 26 with no established content contract. A separate native-v1
receipt for case 977 records actual same-call page/spec bodies and an observed
fragmentless page route. It remains outside immutable wave one; the
[versioned native-trace report](../benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json) now validates its source-tag contract, yielding 15 verified and 32 unresolved. Nonempty is not a completeness label,
and neither denominator changes. The [final report](../benchmarks/review/repairs/recovery-wave1/cumulative-render-final/report.json),
[contracts](../benchmarks/review/repairs/recovery-wave1/cumulative-render-final/contracts.json)
and [verification manifest](../benchmarks/review/repairs/recovery-wave1/cumulative-render-final/verification.json)
keep these populations separate.

The [remaining-source census](../benchmarks/review/repairs/empty-wave6/visibility/frozen47-census.json)
classifies the 47 as 21 client shells, nine challenges, seven redirects, four
chrome-only pages, two authentication shells, and one each of blank, external
specification, outbound link and related-body-only. These are reviewed source
classifications, not proofs that future acquisition cannot succeed. The immutable wave-one
report verifies cases 39, 107, 197, 295, 341, 350, 622, 644, 698, 738, 742,
865, 897 and 916. Cases 155, 232, 457, 469 and 583 were unavailable because
their latest snapshots were not rendered. Case 345 is rejected because
unrelated star-map cards leak into its output. The historic 977 row remains
unavailable because its receipt lacks an effective final URL. A separate
native-v1 candidate records same-call page/spec response bodies and the
fragmentless effective page URL, and passes its versioned source-tag/route contract. The current cumulative result is 15 verified / 32 unresolved. Do not make any further requests to case 345 or use another access
surface; only saved evidence may be used for offline diagnosis.

Important executing seams, read for this plan:

| Path | Current behavior | Design consequence |
|---|---|---|
| `src/lib.rs::Webfold::scrape` | Fetch, default conversion, return a string | Outcome and extraction policy need a shared contract |
| `src/lib.rs::Webfold::scrape_tiered` | Delegate to finite-budget acquisition; classify, try eligible ReDoc, then guarded Page navigation | Typed selector implemented; compiled capability means DOM navigation, without JavaScript |
| `src/headless.rs::Page::navigate_async` | Fetch, extract original HTML, build DOM | This call does not execute page scripts |
| `src/engine.rs::Engine::goto_async` | Build DOM, execute supported inline scripts, serialize mutations, extract | This is a separate execution path; unsupported JavaScript remains observable |
| `src/main.rs` scrape/fetch | URL `scrape` calls budgeted acquisition with an outer deadline; file/`md`/`fetch` retain their prior readers | MCP and other acquisition entry points require separate integration |
| `src/mcp.rs` scrape_page | Fetch/default conversion; reports the requested URL as resolved URL | Actual final-URL propagation and integration need their own tests |
| `src/fetch.rs::FetchedResponse` | Wraps the legacy buffered response with optional actual effective URL; unsupported backends return unknown metadata | Per-hop redirect checks and pre-buffer resource enforcement require further transport work |
| `proof/extract_algebra.rs` and `proof/extract_acquisition.rs` | Ten original kernels plus three executing acquisition kernels | Actual selector body included; nine additional constructive contracts |

The [recovery plan](CONTENT-RECOVERY-PLAN.md) records unresolved IDs and next
actions. Fresh acquisition, contract completeness, frozen-input conversion and
the eleven nonempty original outputs remain separate measures.

## 1. One request contract and one coordinator

A request carries a document target, extraction policy, permitted capabilities,
and resource budget. A target can name an article, operation, product or frame;
the URL fragment is retained when it selects a document. The default generic
target can report observed content, but cannot claim a stronger completeness
contract without corresponding checks.

The coordinator has a pure decision core and effectful adapters. The core
chooses a registered action from observed evidence, reserves budget, and accepts
or rejects a returned observation. The adapters fetch, execute, inspect and
capture actual sources. Every library/CLI/MCP scraping adapter calls the same
coordinator; file conversion retains its explicit offline contract.

Introduce an acquisition response envelope rather than adding required fields
to every existing `FetchResponse` literal in one task. Backends supply real
final-route evidence through the new interface; an older adapter can explicitly
report unsupported evidence. Inspect the transport dependency's streaming and
resolver interfaces before promising a three-file network implementation.

Proposed data types:

```text
Request = Target + ExtractionPolicy + CapabilitySet + Budget
Observation = SourceIdentity + Status + ContentFacts + CapabilityResult + Usage
Outcome = AcceptedDocument | PartialDocument | Refused | Unavailable | Exhausted
```

An accepted document includes which finite target obligations passed, the actual
final URL, source/capture identity, selected strategy and complete output.
Partial content carries missing obligations. Refusal and unavailability retain
specific reasons: authentication, policy, challenge, wrong document, unsupported
execution, missing body, deadline or invalid source. A terminal failure never
becomes success because its diagnostic is nonempty.

Typed state transitions enforce the order:

```text
Observe -> Choose -> Reserve -> Execute -> Validate -> Accept / Continue / Stop
```

Opaque consuming Rust permits prevent ordinary callers from executing an action
without the matching reservation. The extracted decision checks remain the
formal authority. Rust privacy does not establish OS isolation or prevent every
possible internal bypass; route integration controls test that boundary.

## 2. Polymorphic components with explicit effects

Use a finite typed graph of capabilities. Polymorphism means strategies can
compose across compatible source/target types and interchangeable backends.
Source adapters declare the capability they actually supply:

| Component | Input/output contract |
|---|---|
| Fetch | Authorized URL and reservation -> response with final URL, redirect evidence and bounded body |
| Direct conversion | Captured HTML and extraction policy -> ordered blocks |
| Supported hydration | Eligible source-backed payload and target -> scoped content or explicit absence |
| Selected OpenAPI recovery | Eligible shell pointer and operation target -> selected operation or error |
| Runtime execution | Captured document and declared script capability -> execution observation and mutated source |
| Readiness | Target checks and bounded observations -> accepted snapshot or unresolved state |
| Frame traversal | Authorized observed frame and remaining budget -> child observation |
| Content admission | Policy and content facts -> admitted blocks and exclusions |
| Render | Ordered admitted blocks -> Markdown |

Ports record source kind, target identity, provenance, partiality and relevant
policy. Effectful nodes also require capability and budget tokens. A full browser
adapter is a separately implemented capability; an in-process DOM builder cannot
advertise it. Native/proxy adapters must report their different guarantees.

The acquisition layer invokes extraction and runtime capabilities through
explicit lower-layer interfaces. Core extraction cannot acquire frames or call
back into the coordinator. Keep graph planning/selection in the application
layer, and retain downward invocation authority.

An illustrative operation strategy is:

```text
Fetch -> ObserveShell -> AuthorizeSpec -> FetchSpec -> SelectOperation -> Render
```

A rendered-document strategy may instead use execution, readiness and an
authorized frame before conversion. This is a proposal grammar, not installed
runtime code. Start with registered straight-line strategies and bounded
branches; loops are represented by the coordinator's explicit remaining fuel.

Use direct Rust enum dispatch and generic adapters first. Component typing and
finite graph validation are sufficient for the first implementation. Typed
combinatory synthesis provides a later search interface. SKI can supply a
semantic lowering once its correspondence is proved. The current substrate's
tree cloning and flow model do not supply that compiler bridge.

Sharing is explicit in an execution DAG. Pure conversion of the same immutable
capture under the same policy may be shared. Network effects, mutable DOM state,
cookies, sessions and budget tokens cannot be duplicated or coalesced merely
because URLs match. Memoization keys include exact registered parameters and
source identity; a hash equality alone is not a semantic equality proof.

## 3. Formal obligations that govern recovery

Extract production Rust definitions by source inclusion in a small harness;
never maintain a second implementation of the decision bodies. New acquisition
roots receive generated Lean definitions and a local specification/refinement
layer. Extend the constructive support only for the operations actually emitted,
preserving generated function bodies and checking support semantics separately.
Keep Webfold's **empty transitive axiom cone**, including no `sorryAx`.

| Obligation | Lean claim | Real-path falsifier |
|---|---|---|
| Budget reservation | Checked subtraction; no reservation exceeds remaining units; overflow refuses | Oversized action or disabled reservation must fail |
| Coordinator progress | Every continuing transition strictly decreases finite fuel; no next action at zero | Self-retry/zero-fuel action must reject |
| Dispatch typing | Accepted graph ports and actions satisfy the registered type/capability rules | Wrong source type or unsupported backend must reject |
| Target acceptance | Acceptance is equivalent to the named decision over supplied identity/content facts | Navigation-only, related operation or wrong product must fail |
| Policy preservation | Every strategy carries the requested ARIA/form policy and preserves other guards | Dropped option or hidden-control leak must fail |
| Frame/redirect authority | Each allowed edge satisfies the declared authority decision and remaining caps | Cross-authority edge, loop or wrong final identity must reject |
| Readiness | A snapshot is accepted only under the registered finite readiness predicate | Stable shell, missing target region or expired deadline must fail |
| Outcome accounting | Each scheduled case contributes once; missing/failed checks receive no success credit | Omission, duplicate case, timeout-as-success must reject |
| Optimization refinement | Equal specified observations/refusals for a candidate rewrite on its admitted domain | Changed output/refusal or vacuous domain must reject |

Provide reachable positive and refusal witnesses for each domain. A theorem
about Boolean facts is conditional on the adapter supplying valid facts. Extend
source correspondence toward identity and content-fact production as each slice
lands; do not present those facts as verified by the core alone.

Progress fuel bounds the number of decisions. Wall-clock termination additionally
requires deadlines on actual effects and process cleanup. Request/byte caps must
be enforced before each request and while reading chunks; a check after buffering
proves a different property. Peak memory, allocation behavior, DNS-to-connection
binding and arbitrary browser semantics retain separate implementation obligations.

Readiness checks combine target identity, required document regions and bounded
stability observations. A DOM digest that stops changing can still be an empty
shell. Stability is evidence under a named readiness policy, not proof that a
page can never mutate again. Unsupported scripts return capability evidence
rather than silently establishing successful rendering.

For broader parser refinement, introduce a source-traced block representation
and a bounded converter returning `Result`. HTML blocks reference capture byte
ranges; hydration blocks reference the eligible captured payload and field
path; executed DOM blocks reference the captured post-execution serialization.
Provenance establishes a source relationship, not that every admitted sentence
is the requested document. Keep target checks separate.

Extract actual cursor/containment/policy transitions first, then prove bounds,
balanced admission and ordered emission by composition. Checked stack/output
limits need an explicit partiality contract; announce their introduction and
gate overflow/refusal instead of silently truncating content. The existing
unbounded `Vec<Block>` converter retains its documented compatibility contract
until a separately accepted migration. Output growth, CSS facts, Unicode/HTML
semantics and hydration parsing each require their own source-connected scope.

## 4. Two candidate admission contracts

**Recovery candidates** satisfy the target specification and guard/resource
contracts, demonstrate reachable additional requested content, and pass the
declared regression floors. They may use more work than the old failing path.
Their selection compares quality first and cost among acceptable alternatives.
The measured improvement domain is stated; no theorem claims arbitrary remote
websites are available or that a semantic gold oracle is infallible.

**Optimization candidates** preserve the existing specified observations and
refusals over an inhabited domain, with non-increasing modeled cost throughout
that domain and strict improvement on a reachable subdomain. Stronger universal
strict improvement may be proved where justified. Actual latency and memory
improvements require matched measurements on the real path.

The candidate cannot edit its checker, target contracts or promotion corpus.
Admission binds source, extraction, certificate, registry and evaluator identity;
the adapter verifies those identities and the exact certificate before promotion.
A kernel-checked certificate is bound to its actual expected type, not a caller's
theorem-name string or Boolean approval. Source races and external IO remain
explicit tested/trusted boundaries, as in the referenced admission work.

Proof checking happens during registration/promotion. A page request selects
already registered components and performs bounded runtime checks; it does not
launch Lean or an unconstrained language-model search per page.

## 5. Evolver loop and performance model

Start with a small finite strategy grammar and deterministic enumeration.
Prune ill-typed, unauthorized and over-budget graphs before execution. Use a
counterexample store to retain every failed target/guard check as development
data. AI agents may propose a graph, a new primitive or a stronger contract;
the protected evaluator and proof path decide promotion.

Record a resource vector in common units: network requests, downloaded bytes,
execution steps, scanned bytes/node visits, output bytes and observed peak
memory. These are different resources; arbitrary weighted sums do not prove
faster execution. Derive compositional bounds from each component's executing
counter/refinement. A bounded graph can be optimal within its enumerated grammar
and declared model; that is distinct from global algorithm or hardware optimality.

Useful first transformations include reusing an immutable fetched response,
sharing a pure conversion, and selecting a valid explicit document source before
rendering a generic client shell. Prove equivalence only on the domains where it
holds. Operation selection and complete browser rendering may expose different
information and require a recovery contract rather than an equality rewrite.

Benchmark clean and candidate builds on identical source/capture schedules.
Separate offline conversion, real acquisition, process startup and browser time.
Report quality, refusal behavior, requests/bytes, latency distribution and peak
memory together. Concurrent agents may implement independent slices; shared
source/proof lanes and performance measurements are serialized.

## 6. Evaluation that rewards the requested outcome

Retain three separate populations: frozen-input conversion, new acquisition of
the original requests, and an independent held-out corpus. All original 58
remain in the acquisition schedule, including unavailable or replaced pages.
The frozen conversion tracker remains 47 empty and 11 nonempty. Separately,
the immutable wave-one fresh-acquisition report evaluates the 47 originally
empty cases: 14 satisfy their requested-content contracts and 33 remain
unresolved. The separate native-v1 trace for977 passes its versioned contract, producing a new15/32 cumulative report while preserving the historic14/33 report. Also
score the eleven nonempty frozen outputs against their requested targets.
Verified refusal can be a correct status result while the requested-content
recovery target remains unmet. Never count it as recovered content.

Each target contract fixes identity and expected fields/structure before a
candidate is evaluated. Use saved HTML/DOM, screenshots, text and relevant public
API payloads to reconcile what the requested page actually presents. Neither
Firecrawl output nor a screenshot alone is automatic gold. Preserve acquisition
timestamps, final routes and disagreements, especially on changing pages.

Use site/template-separated development, selection and sealed evaluation splits.
Publish per-class and per-case outcomes with a fixed denominator. Keep content
recall, structure, unwanted-content leakage and acquisition availability distinct;
unknown gold remains unknown. Capped, missing or crashed cases cannot inflate
quality by disappearing. Reject forged verdicts, changed contracts, copied
reference content and timeout exceptions masquerading as successful refusal.

Migration of Python evaluation decisions to extracted Rust is worthwhile where
it removes a scoring/selection boundary. Existing scripts remain authoritative
until their replacement runs on the same cases and passes adversarial parity
controls. A blanket rewrite would delay the first recovery result.

## 7. Delivery waves and atomic ownership

A1–A4 and B1/B2 have implementations in the current source: budget guards,
source extraction/proofs, typed coordinator dispatch and the URL `scrape` CLI
route. The [final recovery report](../benchmarks/review/repairs/recovery-wave1/cumulative-render-final/report.json)
tracks what those paths actually returned against finite case contracts. A previously recorded
rendered-candidate aggregate check exited 0; its controls stopped at a stale
fault anchor. The current native-trace source/tag controls pass; both full fresh aggregate gates exit 0. Earlier cut receipts remain historical evidence; the
current-source results have their own acceptance receipt. In the task inventory below, A0–A4 and B1/B2 record the
completed pilot slices; C0 onward remains **proposed**, and those gate names are
not installed commands.
The initial implementation task creates its focused gate and records the actual
red condition before editing production behavior. Budgets are whole-invocation
ceilings; a timeout is inconclusive. Each task owns at most three files. A wave
contains only non-conflicting tasks; shared integration files have one writer.

| Task | Owned files / boundary | Focused gate and negative control | Ceiling |
|---|---|---|---:|
| A0 Target contracts | New corpus-review request manifest, validator and its tests | All 58 IDs retained; known available and unavailable witnesses; missing/duplicate/wrong-target rejection | 120s |
| A1 Decision core | New `src/acquisition/core.rs`, `src/lib.rs`, `tests/acquisition_core_review.rs` | Reserve/advance boundaries called by the existing tiered path; disabled reservation fails | 120s |
| A2 Extraction harness | New `proof/extract_acquisition.rs`, `proof/regen_acquisition.sh`, generated `proof/AcquisitionMath.lean` | Fresh extraction of A1 bodies; changed runtime body produces changed extraction | 180s |
| A3 Core proofs | New `proof/AcquisitionProofs.lean`, `proof/AcquisitionAudit.lean`, `proof/lakefile.lean` | Constructive refinement, progress and inhabited domains; mutated guard makes theorem fail | 540s |
| A4 Core gate integration | `proof/audit.py`, `tools/webfold/check.sh`, `tools/webfold/controls.sh` | New roots/contracts cannot disappear; clean-source gate and restored mutation pass | 540s focused |
| B1 Coordinator + ReDoc | New `src/acquisition/coordinator.rs`, `src/lib.rs`, `tests/redoc_acquisition_review.rs` | Case 977 through coordinator; selected operation only; bypass/incorrect target fails | 180s |
| B2 CLI delivery | `src/main.rs`, `tests/cli_review.rs`, CLI control harness | Actual `scrape` invocation obtains selected operation; offline `md` contract holds; bypass route fails | 180s |
| B3 MCP delivery | `src/mcp.rs`, new MCP acquisition test, MCP control harness | Actual tool dispatcher uses coordinator/options/outcome; direct-fetch bypass fails | 180s |
| C0 Transport feasibility | Transport contract record, real dependency probe, probe result | Identify actual final-URL, streaming and resolver capabilities; missing capabilities remain explicit blockers | 120s |
| C1 Transport evidence | `src/fetch.rs`, new fetch contract tests, focused fetch controls | New acquisition envelope; final URL/redirect evidence, bounded chunk reader, timeout; redirect/oversize faults reject | 180s |
| C2 Transport refinement | Acquisition extraction harness, generated model, acquisition proofs | Actual new authority/resource decision roots refine local contracts; over-budget mutation fails | 540s |
| C3 Network authority | New network-policy adapter, fetch integration, policy tests | Every redirect/resolution/connection checked; private IPv4/IPv6, rebinding and credential-forwarding controls reject | 180s |
| D1 Runtime adapter | `src/engine.rs`, coordinator, new runtime acquisition tests | Supported dynamic DOM mutation through coordinator; unsupported execution remains observable | 180s |
| D2 Readiness | New readiness core, coordinator, focused readiness tests | Cases 155/622 and stable-empty-shell controls; disabling target check fails | 180s |
| D3 Readiness proofs | Acquisition extraction harness, generated model, acquisition proofs | Actual readiness acceptance/progress contracts; zero-fuel/stable-shell mutants fail | 540s |
| D4 Frames | New frame core/adapter, coordinator, focused frame tests | Case 39 target; authority/depth/loop/size refusals; frame-edge guard mutation fails | 180s |
| D5 Frame proofs | Acquisition extraction harness, generated model, acquisition proofs | Frame decision/remaining-depth refinement; forbidden-edge mutation fails | 540s |
| E1 Policy delivery | Coordinator, CLI adapter, focused policy integration tests | Cases 295/651 with explicit policies; defaults and other guards preserved; dropped option fails | 180s |
| E2 Visibility | Content policy source, relevant CSS source, focused visibility tests | Case 39 hidden message excluded; case 865 overlay evidence reconciled; CSS suppression mutation fails | 180s |
| E3 Runtime extension decision | Capability manifest, focused browser fixture, adapter design record | Recipe 457/remaining shells identify missing capabilities; real external-browser spike only if required | 180s |
| E4 Bounded extraction | New extraction state core, parser integration, focused extraction tests | Source-traced ordered blocks, explicit depth/output errors; malformed close/overflow mutants fail | 180s |
| E5 Extraction refinement | New extraction harness, generated model, extraction proofs | Actual cursor/containment/policy transitions; source-bound/order/overflow contracts and reachable witnesses | 540s |
| F1 Typed plans | New strategy grammar, graph validator, focused plan tests | Registered types/effects and finite bounds; wrong port/effect duplication rejects | 180s |
| F2 Plan proofs | New plan extraction harness, generated model, plan proofs | Validator soundness and bounded interpretation over real Rust; permissive edge mutant fails | 540s |
| F3 Candidate selection | New Rust evaluator core, selection tests, evaluation protocol | Fixed denominator, quality floors and explicit terminal classes; timeout/omission/forgery rejects | 180s |
| F4 Promotion | Registry, Rust admission adapter, promotion controls | Exact certificate/current identities; stale/wrong-type/vacuous candidate cannot promote | 540s |
| G1 Cost bridge + evaluation | Cost instrumentation, matched benchmark driver, evaluation report | Counter correspondence, preserved target/guard behavior and matched measurements | workload-specific |

The B2 URL `scrape` entry point returns the selected case 977 operation. The
native-v1 trace adds same-call fetch response bodies and observed page/spec
effective URLs, with a nullable headless observation that makes no headless
final-route claim. Case 977 counts only if the separate trace contract binds
the requested selector tag to the captured OpenAPI operation and the cumulative
report passes. Before claiming recovery for the remaining dynamic cohort, D/E
must deliver real requested-body evidence. F uses those working strategies and
measured failures to justify synthesis. The initial vertical slice's registered
actions are limited to those used by the pilot; general grammar and search
infrastructure remain deferred to F.
Each proof slice also updates its required-root audit in a subsequent serialized
task if needed; no generated file or audit update is hidden outside ownership.
If C0 identifies missing dependency capabilities, split their implementation
and integration into separate three-file tasks before claiming C1/C3 complete.
E4/E5 likewise expand into independent containment, emission and bound slices
when the real extraction surface exceeds one task. Keep each new source directory
within the twelve-file limit; proof outputs and harnesses have explicit owners.
No wave is accepted on this table alone: applicable full repository and mutation
gates remain required, with their actual observed durations recorded.

Task Arc template:

```text
SCOPE:      <=3 owned files; named requested-content or decision outcome
REGISTER:   acquisition/parser/runtime/evaluation; exact external boundaries
REFERENCE:  actual production root and pinned target/capture read
GATE:       focused command, cwd, observed red condition, whole-invocation budget
GRADE:      tested or source-refined only after red/restored-green evidence
```

## 8. Runtime extension decision (E3)

Recipe 457 and the remaining unresolved shells identify the capabilities below.
The [capability manifest](runtime-capability-manifest.json)
maps 29 of the 32 unresolved cases in the
[current native-trace report](../benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json)
against the [frozen-source census](../benchmarks/review/repairs/empty-wave6/visibility/frozen47-census.json).
The other three unresolved cases are excluded by name in the manifest: 8 carries a
related-body-only source with no established requested-content contract, 391 is blank
with an unreviewed contract, and 345 is rejected with only its retained evidence
permitted.

The status column is the manifest's recorded status, pinned by
`tests/capability_manifest_review.rs`; the effect column names the coordinator and
adapter surface that exists now.

| Row | Status | Effect on the unresolved cases |
|---|---|---|
| `coordinator.browser_render_capability` | missing | `RuntimeCapability` names `DomNavigation` and `ConversionOnly` only and `select_strategy` is the closed six-cell table over them; `DomNavigation` is served by the in-process runtime, which does not fetch or execute external script elements. The coordinator now carries the rendered adapter's typed capability, `BrowserRenderCapability::{Held, Absent}` (`of_target`, `name()`), held exactly when the request registers a target literal; it is a selection surface beside `RuntimeCapability`, not a variant of it, and no strategy row selects it — `src/lib.rs` still dispatches on `DomNavigation`/`ConversionOnly` and keeps its `RefuseBlocked`/`PreserveEmpty` arms. 20 cases still need a classified route to the Chromium adapter. |
| `coordinator.rendered_target_acceptance` | partial | The adapter's target acceptance is now the coordinator's rendered readiness route: `select_rendered_readiness` is `select_readiness_route(ReadinessRoute::Rendered, ..)` when the capability is held and `None` when it is absent, and `BrowserSnapshot.readiness_route: Option<String>` records the outcome name. `src/acquisition/readiness.rs` still owns the bounded target predicate, and a settled empty shell is refused by name (`stable_empty_shell`) rather than accepted as content. The status stays `partial` because the binding is the adapter's readiness route, not the `Strategy` table row above. |
| `challenge.resolution` | refused | Six challenge-classified cases; challenge and WAF pages stay `BrowserState::Challenge` and are never solved. |
| `session.authentication` | refused | Two authentication cases plus the case-938 eligibility gate; no credentials, cookies or saved profile are used. |

Case 457 fixes the recipe evidence: the frozen input is 44,171 bytes of a Next.js
shell with 105 script tags, no `Ingredients:` text and no ingredient literal; the
saved later browser observation contains all eight ingredient items and six
preparation steps. The script-execution, dynamic-DOM, guarded-proxy, frame, scroll,
disclosure, document-scope, link-label, readiness and screenshot capabilities are
implemented in `src/acquisition/browser.rs` and covered by committed suites. The
acceptance binding landed and is named below; the classified strategy-table route is
the open work, not a new browser engine.

### Adapter design

- The coordinator carries one typed capability, `BrowserRenderCapability`
  (`Held`/`Absent`), held exactly when the request registers at least one target
  literal; `of_target` is one emptiness check and `name()` records `browser_render` /
  `browser_render_absent`. `ConversionOnly` keeps every current refusal, and the
  capability is a selection surface beside `RuntimeCapability` rather than a new
  variant of it.
- `select_rendered_readiness` is the adapter's only acceptance decision: held, it
  routes the registered literals through
  `select_readiness_route(ReadinessRoute::Rendered, ..)` over a four-observation
  window — `ReadinessPolicy::new(ready_text ++ ready_texts, 4, 8)`, which restates
  `stable >= 3` as four equal observations and keeps the read bound above the window,
  so an unsettled page records `shell_unstable` rather than a consumed budget.
  Absent, it returns `None` and the caller's existing acceptance stands; no second
  rule is invented for a request that registered no target. The adapter reserves one
  action for navigation, and scroll moves and disclosure activations consume the
  shared `max_ui_actions` fuel through the existing action counter.
- Not landed: a `Strategy` row selecting browser rendering for a classified `Empty` or
  `Blocked` response. `select_strategy` remains the closed table over
  `RuntimeCapability::{DomNavigation, ConversionOnly}` — pinned as exactly those six
  pairs by `tests/redoc_acquisition_review.rs`
  (`strategy_selection_covers_every_response_and_runtime_capability_pair`) — and
  `src/lib.rs` keeps its `RefuseBlocked` and `PreserveEmpty` arms. The rendered
  adapter is reachable only through the separate rendered route; no blocked or empty
  response reaches the Chromium adapter through the tiered dispatcher.
- The adapter keeps its executed contract: `acquire(url, &BrowserOptions)` returns a
  `BrowserSnapshot` with state `Rendered | Empty | Challenge | Authentication |
  HttpError | ReadinessUnmet`, the observed final URL, bounded root/frame/disclosure
  fragments and named blockers, plus `readiness_route: Option<String>` —
  `readiness_rendered_accepted_target_visible` or
  `readiness_rendered_refused_<name>`, and `None` when no target was registered;
  conversion runs only for `Rendered`, under the request's `ExtractionOptions`, on
  the rendered route.
- Acceptance binds the `ReadinessPolicy` target literals to the snapshot text after
  the settled-observation window; `target_absent`, `stable_empty_shell`,
  `shell_unstable` and `observation_budget_exhausted` stay named refusals, and the
  `BrowserState` mapping is unchanged, so a settled shell still waits out its
  deadline. Readiness evidence remains a bounded observation, not a proof that a page
  cannot mutate again.
- The trust boundary is unchanged: all browser traffic resolves through the validating
  proxy, private and metadata addresses refuse before connect, the profile is
  ephemeral, challenge and sign-in walls are reported and not bypassed, and no remote
  browser service is used. Chromium semantics, rustc/LLVM codegen and the `unsafe`
  surface remain outside the evidence.

The focused fixture `tests/capability_manifest_review.rs` reads the real artifact,
the frozen recipe input, the later observation and the acceptance report; it checks
every declared capability's evidence resolves, every case requirement resolves,
blocking rows equal the non-available requirements, and the two missing rows stay
named. Its mutation control removes one declared capability from a throwaway manifest
copy and must redden the run (`cargo test --locked --offline --test
capability_manifest_review`). No external-browser spike is required: the local
headless Chromium adapter is the executing browser. The next bounded steps are the
`Strategy` row named above, in `src/lib.rs`, and the manifest status refresh that
moves `coordinator.rendered_target_acceptance` off `partial` and repoints its
evidence at the coordinator symbols; the refresh edits the manifest and its fixture
together and is outside this documentation-only slice. This section installs no
runtime behaviour and establishes no fresh rendering result.

The route binding above is pinned by `tests/readiness_review.rs`
(`readiness_route_accepts_the_recorded_case_snapshots` over the frozen case 155 and
622 observations, `readiness_route_refuses_the_stable_empty_shell_through_the_coordinator`,
`readiness_route_keeps_every_core_refusal_name`) and by
`tests/browser_acquisition_review.rs`
(`rendered_target_acceptance_routes_through_the_coordinator_readiness_selection`). On
the local fixture the target-present path `/policy` records
`readiness_rendered_accepted_target_visible` with state `Rendered`; the settled
target-absent path `/loading` records `readiness_rendered_refused_target_absent`; the
`/empty-shell` path, which retains no text, records
`readiness_rendered_refused_stable_empty_shell`. Both refusals carry
`ReadinessUnmet`. Grade `tested` on those fixture paths, which fixes the recorded
decision and its name, not the behaviour of a blocked or empty production page. The
wiring bypass control — the adapter checking the literals directly and recording no
route outcome — is recorded in `/home/socol/oc-tmp/wf-d3wire/receipt.md`; it was not
re-run in this documentation-only slice.

## Research transfer and paper direction

The referenced chats, **Review Apeiron proof architecture** and **Review Evolver
evaluation changes**, supply useful source-connected admission and evaluation
patterns. The local Rust admission core/refinement and Intent evaluation source
were read. Their allowed classical axiom cone does not meet Webfold's zero-axiom
contract unchanged; transfer the design and reconstruct the needed finite proofs
within Webfold's constructive support. Neither track supplies an implemented
general synthesis compiler or a production Webfold strategy certificate.

Typed composition is informed by
[bounded combinatory composition synthesis](https://arxiv.org/abs/1307.8203)
and [CLS-SMT](https://arxiv.org/abs/1908.09481). They motivate searching typed
component libraries and adding domain constraints. The recovery grammar,
effect/resource contracts and constructive source refinement above are our
proposed application; those papers do not prove this engine.

If realized, the paper's stronger contribution becomes constructive verification
of source-connected recovery decisions and constrained synthesis of document
acquisition strategies, evaluated for requested-content retention and cost.
Keep that as a research direction until executing code, proofs and independent
results exist. The current paper continues to report its completed contributions.

## Current native-trace acceptance cut

The [versioned requested-content report](../benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json) verifies **15 of the original 47 cases and leaves 32 unresolved**. Case 977 now passes the actual terminal-route, same-execution page/specification bytes, original selector, operation tag, method/path, response schema and exact action-counter contract. The older rendered report remains immutable 14/33; its descriptions above refer to that historical evidence. The current 32 are the same older 33 minus 977. The frozen 58 remain 47 empty / 11 nonempty. Both current full aggregate gates exit 0, with 842 Rust test executions and exact source restoration.
