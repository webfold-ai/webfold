# Technical Specification: Algebraic Web Extraction Engine

**Status:** Canonical Spec · **Version:** 1.0.0 · **Target Engine:** `webfold` + `apeiron` substrate
**Governing Standard:** `AGENTS.md` (Five-Pillar Definition of Done) · **Formal Proof Target:** Aeneas / Lean 4

---

## 1. Architectural Overview & Tiered Execution Model

Webfold replaces the heavy, non-deterministic 300MB headless browser stack with a mathematically closed, three-tier execution hierarchy:

```text
                                 [ Incoming URL / Input Target ]
                                                │
                                                ▼
  ┌───────────────────────────────────────────────────────────────────────────────────────────┐
  │ TIER 0: Streaming Linear Byte Scanner (80% of Web Content)                                │
  │   • Single linear pass over UTF-8 bytes                                                   │
  │   • Strict DropTag containment stack (nav, aside, footer, header, script, style)          │
  │   • mix2 guarded coordinate fold (a - b odd-pair guard)                                   │
  │   • Complexity: O(N) Time, O(D) Space (D ≤ 64 stack depth)                                │
  │   • Latency: ~14 µs per page | Memory: ≤ 5 MB RSS                                         │
  └───────────────────────────────────────────────────────────────────────────────────────────┘
                                                │
                          [ Content Density & Hydration Gate ]
                          Is body text < 50 words OR <div id="root">?
                                                │
                       ┌────────────────────────┴────────────────────────┐
                       ▼ YES                                             ▼ NO
  ┌──────────────────────────────────────────────┐              ┌──────────────────┐
  │ TIER 1: Algebraic Combinator Engine          │              │ Emit Clean       │
  │         & Hydration Harvester (15% of Web)   │              │ Markdown Blocks  │
  │   • Unpack __NEXT_DATA__ / JSON-LD directly  │              └──────────────────┘
  │   • Lift JS challenge scripts to SKI Terms   │
  │   • Bounded combinator reduction in 64KB     │
  │     linear memory arena (System)             │
  │   • Intercept Object.defineProperty and      │
  │     document.cookie via typed syscalls       │
  │   • Complexity: O(1) Memory, O(1) Time-step  │
  │   • Latency: 50–150 ms | Memory: ≤ 15 MB RSS │
  └──────────────────────────────────────────────┘
                       │
             [ Challenge / Render Check ]
             Is challenge solved or content populated?
                       │
         ┌─────────────┴─────────────┐
         ▼ YES                       ▼ NO (Persistent bot wall / complex Canvas/WebGL)
  ┌──────────────┐          ┌────────────────────────────────────────────────────────┐
  │ Mutated DOM  │          │ TIER 2: Headless CDP Safety Valve (5% of Web)          │
  │ to Markdown  │          │   • Full Playwright/Puppeteer CDP protocol server      │
  │ (outer_html) │          │   • Managed Chromium pool for heavy client-only apps   │
  └──────────────┘          │   • Complexity: O(M) DOM render                        │
                            │   • Latency: 1–2 s | Memory: 150–300 MB per tab        │
                            └────────────────────────────────────────────────────────┘
```

---

## 2. Formal Complexity & Algorithmic Bounds

Every pipeline operation MUST satisfy deterministic spatial and temporal complexity guarantees:

| Component | Operation | Time Complexity | Space Complexity | Mathematical Invariant / Bound |
|---|---|---|---|---|
| **Linear Lexer** | Tag slicing & text extraction | $\mathcal{O}(N)$ where $N = \text{bytes}$ | $\mathcal{O}(D)$ where $D \le 64$ | Single linear walk; zero backtracking; advances $\ge 1$ byte/iteration. |
| **DropTag Stack** | Tag containment tracking | $\mathcal{O}(1)$ push / $\mathcal{O}(D)$ pop | $\mathcal{O}(D)$ fixed stack | Close tag only pops to matching open; mismatched close tags cannot leak subtrees. |
| **Block Signatures** | `mix2` guarded coordinate fold | $\mathcal{O}(B)$ where $B = \text{block bytes}$ | $\mathcal{O}(1)$ (two 64-bit words) | Odd-pair guard $(a - b)$ ensures non-zero product and injectivity on zero operands. |
| **Template Dedup** | Monoid accumulation ($T_1 \oplus T_2$) | $\mathcal{O}(1)$ per block lookup | $\mathcal{O}(U)$ where $U = \text{unique blocks}$ | Commutative monoid (`Species::Free`); parallel crawl shards merge with zero lock contention. |
| **Env Addressing** | Scope de Bruijn / Handle slot | $\mathcal{O}(1)$ bijective pack/unpack | $\mathcal{O}(1)$ register storage | Elliptic coordinate packing: `(i32, i32)` bounded to `i21` ($\pm 2^{20}$ slots). |
| **SKI Reducer** | Combinator evaluation step | $\mathcal{O}(1)$ per reduction step | $\mathcal{O}(1)$ (inside 64KB arena) | Reduction step budget $K \le 256$ guarantees strictly terminating evaluation. |
| **Memory Arena** | `conservative_density_step` | $\mathcal{O}(1)$ checked integer flux | $\mathcal{O}(1)$ fixed scalar | Total density strictly conserved; allocation overflow returns `None` (fail-closed refusal). |
| **SSRF Filter** | IPv4/IPv6 octet boundary check | $\mathcal{O}(1)$ boolean decision | $\mathcal{O}(1)$ zero allocation | Unconditional rejection of loopback (`127/8`), cloud metadata (`169.254/16`), private (`10/8`, `172.16/12`, `192.168/16`). |

---

## 3. Detailed Component Specifications

### 3.1 Tier 0: Streaming Linear Byte Scanner (`src/html_extract.rs`)

1. **Input:** Raw byte slice `&[u8]`, base URL `&str`.
2. **Output:** `Vec<Block>` where `Block { text: String, heading_level: u8, sig: u64 }`.
3. **Execution Invariants:**
   - **Linearity:** The lexer pointer strictly advances. No multi-pass token buffers; no in-memory DOM arena is constructed.
   - **Containment Stack:** 
     - Dropped tag IDs are pushed to `drop_stack: Vec<DropTag>`.
     - When encountering a closing tag `</T>`, the stack is inspected via `rposition(|&t| t == drop_tag)`. If found, `drop_stack.truncate(pos)` pops to that tag. If not found, the closing tag is discarded with **zero stack mutation**.
   - **Coordinate Digest:** Text blocks are hashed using Apeiron's guarded coordinate fold:
     $$\text{mix2}(a, b) = ((w \gg 64) \oplus (w \ \& \ \text{0xFFFF\_FFFF\_FFFF\_FFFF})) \oplus (a - b)$$
     where $w = a \times b \pmod{2^{128}}$.

### 3.2 Tier 1: Combinator Substrate & Hydration Harvester (`src/engine.rs`, `src/substrate.rs`)

1. **Hydration Harvester:**
   - Detects `<script id="__NEXT_DATA__" type="application/json">` or `<script type="application/ld+json">`.
   - Directly parses the JSON payload into Markdown blocks without invoking JavaScript runtime logic.
2. **Combinator AST Lifter:**
   - Maps JavaScript statements into the closed term calculus:
     $$\text{Term} \Coloneqq \text{Var}(n) \mid K \mid S \mid I \mid \text{Iota} \mid \text{App}(t_1, t_2) \mid \text{Num}(i64) \mid \text{Str}(\text{String}) \mid \text{Prim}(\text{PrimOp})$$
   - Constant subexpressions are folded at parse time via `fold::spectral_fold`.
3. **Term Evaluation & Arena Bounds:**
   - Evaluated in `System::new(65536, origin)`: a flat linear memory arena strictly capped at 64 KB.
   - Reduction step budget: maximum 256 reduction steps. If a script exceeds 256 steps without halting, the engine halts with `EvaluationHalted::StepBudgetExceeded` (guaranteed loop termination).
   - Dynamic properties: `Object.defineProperty` on `navigator` intercepts `.webdriver`, `.platform`, and `.languages` as direct syscall entries.
4. **Mutated DOM Bridge:**
   - After executing page scripts, `engine.rs` MUST serialize the post-mutation DOM tree using `page.document.outer_html(0)` and feed the resulting HTML to `to_blocks`, ensuring all client-injected text is rendered.

### 3.3 Tier 2: Automated Dynamic Escalation Policy (WA-3)

1. **Detection Heuristic:**
   A page triggers escalation from Tier 0/1 to Tier 2 if and only if:
   $$\text{word\_count}(\text{Tier 0 Markdown}) < 50 \quad \land \quad (\text{has\_tag}(\text{"#root"}) \lor \text{has\_tag}(\text{"#app"}) \lor \text{status} \in \{403, 429\})$$
2. **Escalation Path:**
   - Step 1: Attempt Tier 1 Hydration / Substrate run with Cloudflare `flaresolverr` cookie bridge.
   - Step 2: If body text remains $< 50$ words and `--no-escalate` is false, route via CDP WebSocket server (`src/cdp.rs`) to an isolated headless Chromium worker.
   - Return status: The CLI and API response MUST explicitly report `escalation_tier: 0 | 1 | 2`.

---

## 4. Aeneas & Lean 4 Formal Proof Requirements

All core algebraic operations and invariants MUST verify in Lean 4 via Aeneas (`proof/lake build`) under a fail-closed cone with **0 axioms** and **0 sorries**:

### Required Theorems in `proof/WebfoldProofs.lean`

```lean
-- 1. Commutativity of Template Deduplication
theorem template_freq_add_comm (a b : Std.U32) :
    template_freq_add a b = template_freq_add b a

-- 2. Identity of Template Frequency Monoid
theorem template_freq_add_zero (a : Std.U32) :
    template_freq_add a 0#u32 = ok a

-- 3. Idempotent Hyperbolic Separation (Content/Chrome Orthogonality)
theorem chrome_content_orthogonal (freq min_pages : Std.U32) :
    (is_chrome freq min_pages = ok true) ↔ (keep_content freq min_pages = ok false)

-- 4. Kernel SSRF Loopback Defense Invariant
theorem ssrf_loopback_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 127#u8 o1 = ok false

-- 5. Kernel SSRF Cloud Metadata Defense Invariant
theorem ssrf_cloud_metadata_blocked :
    is_safe_public_ipv4 169#u8 254#u8 = ok false

-- 6. Kernel SSRF Private RFC1918 (10/8, 192.168/16) Invariants
theorem ssrf_rfc1918_10_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 10#u8 o1 = ok false
theorem ssrf_rfc1918_192_blocked :
    is_safe_public_ipv4 192#u8 168#u8 = ok false

-- 7. Content Tag Non-Containment Invariant
theorem content_tag_not_dropped :
    is_drop_tag 0#u8 = ok false

-- 8. Bounded Step Term Reduction Halting Invariant
theorem combinator_bounded_step_terminates (step_budget : Std.U32) (t : Term) :
    ∃ (final_term : Term) (steps_used : Std.U32), 
    eval_bounded step_budget t = ok (final_term, steps_used) ∧ steps_used ≤ step_budget

-- 9. Linear Arena Memory Non-Exhaustion Invariant
theorem arena_density_conserved (density alloc freed : Std.U64) :
    alloc ≤ density → 
    conservative_density_step density alloc freed = ok (density - alloc + freed)
```

---

## 5. Falsifiable Verification Gates & Negative Mutation Controls

Every technical requirement is paired with an automated negative mutation control in `tools/webfold/controls.sh`:

| ID | Verified Contract | Injected Mutant | Expected Gate Outcome |
|---|---|---|---|
| **MC-1** | DropTag Stack Containment | Replace `truncate(pos)` with `clear()` on closing tag. | **RED:** `mismatched_drop_close_tags_do_not_leak_subtrees` fails. |
| **MC-2** | URL Scheme Traversal & SSRF | Disable dangerous scheme check; resolve `javascript:` as HTTP path. | **RED:** `resolve_preserves_dangerous_and_non_http_schemes` fails. |
| **MC-3** | `mix2` Guarded Coordinate Fold | Replace `a - b` guard with `0` (bare folded multiply). | **RED:** `firecrawl_parity::test_firecrawl_complex_html` and collision checks fail. |
| **MC-4** | Combinator Termination Budget | Set step budget to $\infty$ on recursive `Iota` self-application. | **RED:** Substrate evaluation timeout test fails. |
| **MC-5** | Arena Bounds Refusal | Disable negative check in `conservative_density_step`; allow negative free bytes. | **RED:** `bounded_arena_refuses_overallocation` fails. |

---

## 6. Definition of Done (DoD) Checklist for Extraction Features

No pull request affecting extraction or execution may merge unless:
1. **Pillar 1 (Code Grounding):** Real implementation in `src/` actively called by public APIs; no stubs.
2. **Pillar 2 (Contracts & Complexity):** Complexity adheres strictly to the $O(1)$, $O(D)$, or $O(N)$ bounds in §2.
3. **Pillar 3 (Formal Proofs):** Lean 4 proofs pass `lake build` with **0 axioms** and **0 sorries**.
4. **Pillar 4 (Mutation Controls):** Baseline is GREEN $\to$ Mutant turns RED $\to$ Restored source returns GREEN.
5. **Pillar 5 (System Pass & Ratchets):** `./tools/webfold/check.sh` exits 0 with zero clippy warnings and zero unacknowledged entries in `exempt.txt`.
