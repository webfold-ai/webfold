# What is not done, and how to do it properly

**Date:** 2026-11-24. **Branch:** `yokoszn/not-done` (off `origin/main`).
**Companion plans:** `webfold-dag/planning/search-core-plan-v3.md` (the search core),
`webfold-dag/planning/axe-100.md` (the axe port),
`telos/docs/NOMOS-AUTOFA-PLAN.md` (the action guard and the failure analysis).
**Operately:** `axe-core-in-rust-105-of-C3rwf6y3aNl2Pw7u49Pjyy`,
`nomos-and-autofa-in-rust-GvQrGtHoLZ1r6o9fSbNNw3`,
`crw-h2h-pin-fastcrw-crw-a-HvHhyUL7Yyh4m9Id9KeoJd`.

This document is the **gap list with the implementation recipe for each gap**, and every recipe
is derived from the algebra we already own — apeiron's cells and merges, wirefold's canonical
forms, webfold's engine facts. Nothing here is a new idea; every item is an existing law that has
not yet been applied to a specific piece of work.

---

## 0. The basis — five laws, and what each one licenses

### L1 — the two channels: a score with its interval attached

`apeiron::cell::Cell<R>` on the **hyperbolic** face carries two independent channels: `upper = a + b`
and `lower = a − b` (Lean: `Trichotomy.NullBasis.upper_mul`, `lower_mul`). The upper channel is a
**bound**; the lower channel is the **exact** value. `norm_form` is multiplicative
(`Trichotomy.Basic.mul_comm`, `mul_assoc`), so the ranking key of a meet of cells is the product of
the keys — the fold is **order-free**. The idempotents `e+ = (1+j)/2` and `e− = (1−j)/2`
(`Idempotents.idemPlus`, `idemMinus`) project onto one channel each.

*What it licenses:* any quantity that must be **exactly reproducible** and may be **pruned** is a
cell: exact + bound, and the discard is the projection. Concretely — the fused search score
(`src/rrf.rs`), the confidence of a rule's verdict, the cost of a plan.

### L2 — the merge table: what may be split, shared and recombined

`apeiron::map::merge` has four merges, and the property belongs to the **value**, not the face:

| face | merge | identity | order-free |
|---|---|---|---|
| set | `keep` | `false` | **yes** |
| map | `set` | absent | **no** (last write wins) |
| counter | `count` | `Monoid::identity` | **yes** |
| graph | `link` | `[]` | **no** (append is not commutative) |

`count` is order-free only because `Monoid` promises associativity; `f32`/`f64` are
`OrderedMonoid` and count through `approx_count` (`Species::Ordered`, not `Species::Free`).

*What it licenses:* a **ledger** (a sequence of records) is a `link` — directional, not order-free,
so it must be **chained**, not parallel-merged. A **counter of receipts** is a `count` and may be
summed across shards. A **set of applied nonces** is a `keep` and may be unioned. A map of
"doc → score" is a `set` and may **not** be merged by last-write-wins without saying so.

### L3 — one canonical form, validated

`wirefold` gives the syntax surfaces: the codec, the formal syntax, `Error`, `Validate`. The rule
our signed artefacts already follow (`telos-receipt::canonical_hash_of`, `serialize_canonical`,
`content_address`) is the same rule: **one byte sequence per value**, hashed, content-addressed.

*What it licenses:* a Writ, a receipt, a ledger entry and a policy bundle each have **one**
canonical serialization; the signature covers the canonical bytes; the identity of the artefact is
its content address; anything that could be serialized two ways is refused rather than signed
twice.

### L4 — the engine's facts: what a rule may read

`webfold` computes: the DOM and cascade (`crate::css`), layout (`crate::layout`), the
accessibility tree and accessible names (`crate::a11y::NameComputer` — accname 1.2 with
stylesheet-aware hiding), the ARIA role table (`crate::a11y::roles`), colours
(`crate::a11y::colors`), and the command/file/URL classification (`telos-signature`'s 104 rules).

*What it licenses:* a rule may only claim what the engine can compute. **What it cannot compute is
`Incomplete` with a reason — never `Pass`.** This is the port's honesty rule and it is the rule
that makes an agreement number mean anything.

### L5 — the evidence grades, and the Arc Block

Every claim carries a grade: `tested` (an automated test on the real build path), `measured` (a
benchmark on a named machine, metric and scope), `anchor` (a structural mapping, true as a design
mapping and not a correctness proof). A citation to a document is a pointer, not evidence. Every
change touching `src/` carries an **Arc Block**: SCOPE, REGISTER, REFERENCE, GATE, GRADE.

*What it licenses:* the acceptance line of every item below.

---

## 1. The axe port — what is not done

The state: axe-core **4.14.0** (the version Lighthouse 13.6.0 runs) ships **105** rules.
`src/lighthouse/axe/` implements **66**, and those 66 are exactly the rules Lighthouse's
accessibility category reads — **66 of 66, zero missing**. The other **39** produce no Lighthouse
audit, so no Lighthouse number has ever seen them.

### 1.1 The 39 rules — not ported

| group | file (the owner) | rules | count |
|---|---|---|---|
| ARIA | `src/lighthouse/axe/aria.rs` + `aria/` | `aria-braille-equivalent`, `aria-roledescription`, `aria-tab-name` | 3 |
| names | `src/lighthouse/axe/names.rs` + `names/` | `label-title-only`, `nested-interactive`, `role-img-alt`, `summary-name` | 4 |
| structure | `src/lighthouse/axe/structure.rs` + `structure/` | `duplicate-id`, `duplicate-id-active`, `empty-table-header`, `focus-order-semantics`, `frame-focusable-content`, `frame-tested`, `frame-title-unique`, `hidden-content`, `landmark-banner-is-top-level`, `landmark-complementary-is-top-level`, `landmark-contentinfo-is-top-level`, `landmark-main-is-top-level`, `landmark-no-duplicate-banner`, `landmark-no-duplicate-contentinfo`, `landmark-no-duplicate-main`, `landmark-unique`, `meta-refresh-no-exceptions`, `meta-viewport-large`, `page-has-heading-one`, `p-as-heading`, `region`, `scope-attr-valid`, `scrollable-region-focusable` | 23 |
| visual / media | `src/lighthouse/axe/visual.rs` + `visual/` | `area-alt`, `audio-caption`, `avoid-inline-spacing`, `blink`, `color-contrast-enhanced`, `css-orientation-lock`, `marquee`, `no-autoplay-audio`, `server-side-image-map` | 9 |

**How to implement them properly**

- **The metadata is data, not a decision.** `id`, `impact` and `tags` come **verbatim** from
  axe-core's own `lib/rules/<id>.json` (the source is at
  `/home/ctown/.cache/axe-core-src/axe-core-4.14.0`, the tag `v4.14.0`). The **semantics** come
  from `lib/rules/<id>.js` and `lib/checks/<name>.js`. axe-core is MPL-2.0: read the source,
  **write the Rust yourself**. No upstream code enters the tree.
- **The check is a function over `AxeCx`** — `{ doc, sheet, rects, viewport }` — and nothing else.
  A rule that needs a fact outside that tuple returns `Outcome::Incomplete` with the reason
  (**L4**).
- **The verdict is a cell.** A rule that computes a numeric verdict (contrast ratio, target size,
  tab-order distance) should return the value **with its interval**: `Cell<f32>` on the hyperbolic
  face, exact + bound, and compare against the threshold through the bound (**L1**). A rule with a
  categorical verdict returns the categorical and is not a cell — that is the honest split.
- **The landmark family is one walk.** The nine `landmark-*` rules share one accessibility-tree
  walk; writing the walk nine times is the failure mode, not the fix.
- **The test is one `rule_cases!` entry per rule** — failing HTML with its node count, passing
  HTML, HTML with nothing to select — and a **negative control**: the mutation that turns it red.
- **The acceptance**: `cargo test -p webfold --lib` shows the port's rules green; the count is
  **105**; no file over 1,500 lines; no directory over 12 `.rs` files.

### 1.2 The tag skew — five rules are a version behind

The port took its impacts and tags from axe-core **4.11.0**; the incumbent runs **4.14.0**.
Five of the 66 differ: `aria-hidden-body` and `aria-hidden-focus` (`RGAA-7.1.1` → `RGAA-10.8.1`),
`label-content-name-mismatch` (lost `experimental`), `target-size` (gained `EN-301-549v4`,
`EN-9.2.5.8`), `valid-lang` (`RGAA-8.7.1` → `RGAA-8.8.1`).

**How**: replace the five `tags` arrays with axe-core 4.14.0's, verbatim, in axe's order. Nothing
else changes — the impacts are the same.

### 1.3 The rule-count test — does not exist

Nothing checks that the port implements what axe ships. **How**: a test that reads **axe's own rule
list** (the same 105 ids the bench uses) and asserts the port implements every one; on failure it
**names the missing rules**. Not a number in a comment: a number that can drift is not evidence
(**L5**).

### 1.4 The coverage table — counts the wrong set

`scripts/seo_coverage.py --require-full` maps 1,158 incumbent entries to "a rule webfold emits or an
audit webfold registers". For axe that is **Lighthouse's 66**. It says nothing about axe's other
39, and the document `docs/seo/incumbents/lighthouse-axe.md` does not separate the two sets.

**How**: the doc states two sets — *the rules Lighthouse audits* (66) and *the rules axe ships*
(105) — and the script checks both. The coverage table's claim becomes: "every axe rule is
implemented, and every Lighthouse audit that uses one is emitted".

### 1.5 The direct axe-core bench — does not exist

The 39 rules have **no evidence at all**: Lighthouse never audits them, so no comparison number
can show them right or wrong.

**How**: a bench that, for each of the 105 rules, runs a page built to break that rule through
**axe-core 4.14.0** (the npm package) and through the port, and compares the two verdicts
rule by rule — the same shape as the Lighthouse bench (`webfold-bench` PR #47): same fixtures,
same three runs, same comparison, committed results. The acceptance is that they agree on the
verdict, and that where the port cannot compute the fact it says `Incomplete` **instead of
passing** (**L4**). A page that trips axe and passes the port is a **false pass** and is the
worst outcome in this whole list.

### 1.6 The engine's own gaps — the facts the port cannot have

These are the known, named holes; each needs a decision, not a workaround:

| gap | consequence | the honest answer |
|---|---|---|
| forced reflows are not observed (the runtime does not route `getBoundingClientRect`/`getComputedStyle` through the prototype) | `forced-reflow-insight` errors (48 pairs) | `Incomplete`; or make the runtime route the call — a real change to `src/cdp/pw` |
| layout holds facts for the first elements of the document only | `image-aspect-ratio`, `image-delivery-insight`, `image-size-responsive`, `unsized-images` error on later images | `Incomplete`, or extend the layout's fact table |
| no subresource has a start time | `network-rtt`, `network-server-latency` are not gathered | `Incomplete`, or instrument the transport |
| parse time: 230 ms on a 1 MB script against Chrome's 10 ms | `total-blocking-time`, `bootup-time`, `interactive` are overstated | model lazy parsing, or carry the gap as a stated limit |
| four fixture pages take 7.5–24 s (the resource is fetched several times across collectors) | slow pages | share one response across collectors |
| `bootup-time` is `notApplicable` for webfold (42 pairs) | the pair is undecided, not agreed | it is a coverage row, and it says so |

---

## 2. The action guard and the failure analysis — what is not done

The state: **N1 landed** (`telos-core/src/writ.rs`): the signed, single-use capability — canonical
bytes, content address, Ed25519 signature over the canonical bytes, the risk→lifetime map, the
refusal stages (`Signature`, `TargetAgent`, `Expired`, `NotYetValid`, `Nonce`, `Payload`), and
`issue`/`verify`/`claim_nonce`/`spend` with `claim_nonce` added to the receipt store's trait.
**N2 is in flight** (certified evidence).

### 2.1 The executor (N4) — not done

**What is missing:** peregrine-agent's tool gate still *decides*; it must **run exactly what the
Writ says** — verify (the caller is the Writ's target agent; the signature and the validity window
check out), claim the nonce (atomic set-if-absent, never released), apply the local checks
(`telos-signature`'s 104 rules: allowed directories and tools, denied arguments and paths, blocked
patterns), run the **exact signed command**, and sign a receipt — success or rejection.

**How, from the basis:**

- The **command** is the Writ's argv, never a shell string (**L3**: one canonical form; a shell
  string has two readings and is therefore not canonical).
- The **nonce claim** is a `set` on a keyed table whose merge is `keep` — a set of claimed nonces
  is order-free and may be unioned across shards (**L2**). It is **not** a `count` (a count can be
  split and recombined, but two claims of the same nonce must not both succeed) and **not** a
  `link` (the order of claims is not the property; the *uniqueness* is).
- The **local checks** call `telos-signature`; the executor does **not** re-implement them
  (**L4**: one owner per fact).
- The **receipt** is signed by the executor's key over its canonical bytes (**L3**).

**Acceptance:** a call without a Writ is refused; a call with a valid Writ runs exactly the signed
command; a replay is refused as a replay; a local check refuses **and spends** the Writ; every
outcome produces a signed receipt. Negative control per behaviour.

### 2.2 Certified evidence (N2) — in flight

**What is missing (as of the plan):** the executor key, the registry of registered-and-enabled
executor keys, and the contradiction rule: a receipt that contradicts the request is a **denial
naming the contradiction**; a state-changing action whose justification rests on a *claim* rather
than an *observation* is denied.

**How, from the basis:** the receipt is `telos-receipt`'s `DecisionReceipt` plus a signature over
its canonical bytes (**L3**); the registry is a trait with an in-memory implementation and a store
implementation, following the crate's existing discipline — **not** a second persistence story; a
disabled key is refused even when the signature is good.

### 2.3 The judge (N3) — not done

**What is missing:** where Nomos uses an LLM council and AutoFA uses an LLM judge, we use the
**admitted decision path**: the distilled model answers only where the split-conformal guard vouches
for the input, and refuses out of distribution instead of guessing. The failure-mode taxonomy it
classifies into separates **model faults** from **harness faults**, and every mode carries the
evidence that decides it.

**How, from the basis:** an **unclassified row is a result** — the guard's refusal is the output,
not a failure of the classifier; the refusal rate is a reported number (**L5**). The taxonomy is
**data**, like the rules' metadata (**L3**): a fixed, enumerated set, versioned, with the
model/harness split as a field. A mode with no evidence to decide it is not a mode.

### 2.4 The ledger chain — not done

**What is missing:** the decisions are recorded but the ledger is not **linked**: there is no
hash-chain, so a gap in the record is invisible.

**How, from the basis:** a ledger is a **`link`** — directional, *not* order-free (**L2**). It must
therefore be a **chain**: each entry carries the previous entry's hash, and the chain is verified
forward. It may not be parallel-merged (that is the `link` law, and it is why the ledger cannot be
sharded like a `count`). Entries are canonical bytes (**L3**), so the hash covers the whole entry.

### 2.5 The risk model — a constant table, not a model

**What is missing:** the risk level is a four-value enum with a fixed lifetime table
(`RISK_LIFETIME_SECONDS`). There is no model behind it: nothing says why a `Rm` action gets 60
seconds and an `Rc` gets 30.

**How, from the basis:** the risk score is a **cell** — the exact score plus the bound that says
how sure the score is (**L1**). Higher risk ⇒ shorter lifetime, and the lifetime must be a
**function of the bound**, not of the point estimate: an action whose risk is uncertain gets a
shorter life than one whose risk is certain and low. The inputs are already in the stack:
`telos-signature`'s categories and severities, the work order's scope and constraints.

### 2.6 The scope vocabulary — does not exist

**What is missing:** Nomos maps an action to permission scopes (`shell:read`, `file:write`, …) and
compares them with the account's role. We have Cedar policy bundles and the signature categories,
but **no action→scope map** and no role comparison.

**How:** the scope map is **data** (**L3**), versioned with the policy bundle; the role comparison
is a **policy** (Cedar), not code — which is the point of having the bundle.

### 2.7 AutoFA's two lenses over our runs (A1) — not done

**What is missing:** the discovery lens (detectors over our own completed runs, each with coverage
and evidence, in Rust — not Python detector scripts), the classification lens (one taxonomy mode per
failed rollout, model vs harness fault, decided by N3's judge), the preflight screen (rollouts that
gamed the evaluation), and the measurement table (tokens, context, turns, tool use, cost between
correct and incorrect rollouts).

**How, from the basis:** the run set is **pinned** (a content address, per **L3**) — a measurement
over an unpinned set is not a measurement. The detectors report **coverage and the evidence that
supports each**, so a detector that fires on nothing is visible rather than silent. The measurement
table's numbers are `measured` grade and carry the machine, the set and the scope (**L5**).

---

## 3. The search core — what is not done

The state: PR #195 (branch `yokoszn/crw-search-query-plan-v2`) holds the planner, the registry, the
pipeline, the exact fusion, the CLI. P1–P3 landed and were verified independently (2056 passed /
90 failed against the base's 1843 / 90 — the same 90, in `layout`/`render`/`pdf_out`/`cdp`).

### 3.1 The CLI still has a second meta implementation — not done

**What is missing:** `src/cli/search.rs` has its **own** fan-out for `--consensus`/`--profile`:
its own threads, a 500 ms retry sleep, **no per-engine deadline and no breaker**. The service path
(`src/search/service/meta.rs`) was fixed (p95 8,020 ms → 2,510 ms, bounded by the global deadline);
**the CLI keeps the defect**. The "profile" numbers in the plan are the CLI's numbers.

**How:** the CLI calls the service path, or at least the same deadline and the same breaker. The
breaker's state lives in the registry (`src/search/engine/mod.rs`: cooldown 120 s, threshold 2) —
**use it, do not re-implement it** (**L4**). The file is at 1,498 lines with a 1,500 ceiling, so
the change must make it **shorter**: removing the second implementation is how.

### 3.2 `FusionReport` is not `Serialize` — not done

**What is missing:** the service path cannot report the fusion's own report; it builds a smaller
summary type instead. **How:** derive `Serialize` on `src/rrf.rs::FusionReport` — one line — so the
answer carries the report (how many arm positions were read, how many were discarded).

### 3.3 The plan is still chosen from the question's shape, not from statistics — not done

**What is missing:** the iotadb direction says **plan from statistics** — from the document
frequencies the postings already carry. The webfold planner chooses its first rung from the
question's *shape* (the classifier) and never from the **observed** statistics of what came back.

**How:** after the first rung returns, the arms' results are the statistics: how many results,
how many carry the anchor, how many are shared between arms. The next rung should be chosen from
those numbers. The scoring is a **cell** — exact plus bound (**L1**) — so a rung can be dropped
when its bound cannot reach the k-th best; and the accumulation is a **counter** (`count`, order-free,
**L2**) so the per-arm partials merge exactly across shards.

### 3.4 The LLM planner arm — blocked, not done

**What is missing:** the fourth arm. There is **no reachable LLM endpoint** on this host (the
ai-gateway on :3000 has a **mock** upstream). The arm exists in the harness and does not run.

**How:** the arm stays in the harness and its absence is **named**, not filled with a mock's
output. When an endpoint exists, the arm's plan is the **same intermediate representation** the
deterministic planners emit, so the compiler, the executor, the reranker and the fusion are
identical for both arms and the only variable is who wrote the plan.

### 3.5 The full 191-question live run — blocked, not done

**What is missing:** the live ArXivQA run with the three clients of one API. It was measured on 12
questions (stopword 8.3%, rake 8.3%, chunker 16.7% — the published scorer, fastCRW's own) and on
191 questions in plan-only mode (the same coverage for 36% fewer terms). **arXiv rate-limits this
host** (HTTP 429 even for `all:electron`), so a third of the requests fail.

**How:** the run goes through the shared 3.2 s arXiv slot; a 429 is recorded as a 429, never as an
empty answer; the run is repeated until the refusal rate is low enough to say what it says.

### 3.6 The p95 on the reconstructed 100-query set — not done

**What is missing:** P2 measured the p95 on a **10-query** set on this host. The lane's
**reconstructed 100-query** set (the one CRW's own page is measured on) has not been run against
the new path. The reconstruction is labelled reconstructed everywhere, because CRW's own
`benchmarks/triple-bench.ts` is not in the public repo.

**How:** current `main`, a single engine, and the new path, on the same set and the same host,
with quality (nDCG@10, MRR from `src/search/eval.rs`), speed (median, p95) and the baseline
beside them. The acceptance is that the p95 is bounded by the global deadline plus overhead
rather than by the slowest engine, **with quality not worse than the baseline on the same set**.

### 3.7 The fixtures' licence — not checked

**What is missing:** `fixtures/search/engines/` holds ~100 captured third-party HTML/JSON answers
(19 with goldens). They are committed to the repo. Whether they may ship is **the owner's call**:
a licence/ToS check has not been done.

**How:** one answer per engine is the cap (already the rule); the owner signs off the set, or the
set is replaced with synthesised fixtures of the same shape.

### 3.8 The engine registry's reachability — not measured

**What is missing:** the registry **registers 240** engines; ~19 have captured fixtures and goldens;
the rest are **captcha-blocked from this host** (DuckDuckGo, Ecosia, Bing's decoy page) and are
deferred. A registered engine is not a reachable one.

**How:** the report says how many are enabled, how many have fixtures, how many answered, and how
many are blocked — and never conflates the registry's size with reachability.

### 3.9 Two PRs are open against each other — not resolved

`#195` (the search core) and `#191` (the SEO audit + the Lighthouse rebuild) both touch
`src/main.rs` — a ~29-line conflict — and **#191 adds 7 files to `src/cli/`**, which is 15 files on
main and therefore already over the 12-file perimeter ceiling. The merge needs either a
`dir-fanout` exemption for `src/cli` or the CLI files moved.

---

## 4. What is **not** a gap — do not rebuild these

| thing | where it already is |
|---|---|
| the written-policy gate, the verdict, the audit log | `telos-policy`, `telos-core` (Cedar bundles, `AuthorizerVerdict`) |
| the executor's local checks (104 rules over command/file/URL text) | `telos-signature` |
| receipts, canonical hashing, content addressing, the store | `telos-receipt` |
| the agent's context: scope, evidence, constraints, output contract | `telos-workorder` |
| the admission guard, the distilled decision path, the determinism census, the ratchet, the contract gate | `autofold` (`guardfold`, `boostfold`) |
| the hash-linked table primitive (four merges) | `hashtrinity` |
| the exact fusion: fixed-point integers, two channels, exact pruning | `webfold/src/rrf.rs` |
| the reranker (TF-IDF, from arxiv-search) | `webfold/src/search/rerank.rs` |
| the compiler that sends an expression as written | `webfold/src/search/plan/compile.rs` |
| the operator parse (`+term`, `-term`, `"phrase"`) | `webfold/src/search/plan/parse.rs` |
| the accessible-name computation (accname 1.2), the ARIA role table | `webfold/src/a11y/` |
| the build lane (one cargo at a time, a 3.5 GB scope, polite) | `cargo-slot`; the box (`box-run`) for anything bigger |
| the disk accounting (persistent scans) | `sdirstat`; `~/.claude/bin/space` |

## 5. The order, and the load discipline

1. **One agent at a time**, and `~/.claude/bin/space report` in front of each: this laptop is 15 GB
   with the swap already full of other sessions' agents. Six parallel crate builds took it to a
   load of 69 on 2026-11-24. **Build on the box** (`box-run`), not here.
2. The axe port: the rules first (the session that owns it), then the count test, then the bench.
3. The action guard: N2 (in flight) → N3 → N4 → the ledger chain → the scope vocabulary.
4. The failure analysis: A1, once N3's judge exists (the taxonomy is decided by the judge).
5. The search core: 3.1, 3.2, then 3.3, then 3.5 and 3.6 with the box as the build.
6. The owner's decisions: 3.7 (the fixtures' licence) and 3.9 (the two PRs).
