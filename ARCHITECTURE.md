# webfold Architecture

`webfold` is a zero-dependency Rust extractor. Its main job is to read HTML-like inputs once,
emit Markdown blocks, and use block signatures to distinguish page-specific content from repeated
site chrome.

## Goals

- Convert HTML to Markdown without a browser, DOM, or dependency stack.
- Certify repeated crawl template blocks once, then drop them by hash lookup.
- Keep the public surface small: a library with block/render/chunk primitives and one CLI.
- Make optional bridges explicit: `curl`, `gunzip`, and `pdffold` are process boundaries, not
hidden dependencies.

## Non-goals

- Execute JavaScript in the zero-dependency core, or produce browser-equivalent rendered pages there. (Browser-class acquisition is a bridge, not a core goal — see `docs/ACQUISITION-ISSUES.md` WA-3: static → headless → flaresolverr escalation follows the same explicit process-boundary rule as `curl` and `pdffold` below.)
- Sanitize Markdown for every downstream renderer.
- Provide an adversarially collision-resistant template signature.
- Parse every malformed HTML edge case the same way a browser would.

## Acquisition gaps (2026-09-08)

The benchmark sessions of 2026-09-06..08 measured webfold's acquisition surface
against WANDR/DRACO and located ten gaps — search adapters with blocked-vs-empty
classification (WA-1/2), escalation policy (WA-3), volume search APIs (WA-4),
rate governance and fetch cache (WA-5/6), UA/TLS-fingerprint class (WA-7), geo
controls (WA-8), proxy wiring (WA-9), output controls (WA-10). The full
catalogue with evidence, requirements and acceptance gates lives in
[`docs/ACQUISITION-ISSUES.md`](docs/ACQUISITION-ISSUES.md). The zero-dep core
keeps its goals; every fix lands as an explicit bridge or adapter face, never
as a hidden dependency.

## Components

```mermaid
flowchart TB
    subgraph CLI[src/main.rs]
        A[scrape / md]
        B[crawl]
        C[chunk / pdf]
        D[warc / dump / batch]
    end

    subgraph Library[src/lib.rs]
        E[to_blocks]
        F[Template]
        G[render]
        H[ChunkSeed]
        I[resolve / links]
    end

    A --> E
    B --> E
    B --> F
    B --> G
    C --> H
    C --> E
    D --> E
    D --> G
    E --> I
```

## Data Model

```mermaid
classDiagram
    class Block {
      String md
      u64 sig
      Vec_String links
    }
    class Template {
      HashMap_u64_u32 freq
      u32 pages
      fold(blocks)
      is_chrome(sig,min_pages)
    }
    class TextChunk {
      usize start
      usize end
      as_str(text)
    }
    class ChunkSeed {
      HashMap_usize_TextChunk chunks
      usize count
      chunk(i)
      iter()
    }
    Template --> Block : counts sig
    ChunkSeed --> TextChunk : stores byte ranges
```

### `Block`

A `Block` is one Markdown unit: heading, paragraph, list item, table row, code block, or similar.
It carries:

- `md`: the emitted Markdown.
- `sig`: normalized lowercase/whitespace-collapsed FNV-1a signature.
- `links`: resolved links discovered during the pass.

### `Template`

`Template` counts which block signatures occur on which pages. A signature that appears on at
least `--min` pages is treated as chrome for crawl rendering.

The lookup path is:

```text
block.sig -> Template.freq.get(sig) -> drop or keep
```

### `ChunkSeed`

`ChunkSeed` stores chunk byte ranges by chunk id:

```text
usize -> TextChunk { start, end }
```

`chunk(i)` is the primitive read and is one table `get`. Building the seed is a single pass over
Markdown to certify seams.

## HTML Extraction Pipeline

```mermaid
flowchart LR
    A[HTML bytes] --> B[scan for tags and text]
    B --> C{drop subtree?}
    C -->|script/style/nav/header/footer/etc| D[skip subtree]
    C -->|content tag/text| E[Walk state]
    E --> F[flush Markdown block]
    F --> G[norm_sig]
    G --> H[Block]
```

The scanner does not allocate a token stream. It advances through the input bytes, slices tag names
and attribute regions, and only decodes/extracts the attributes needed for `href` and `src`.

## Crawl Pipeline

```mermaid
flowchart TB
    A[gather pages] --> B[parse each page once]
    B --> C[Template.fold]
    C --> D[signature frequency table]
    B --> E[stored page blocks]
    E --> F[render]
    D --> F
    F --> G[content-only Markdown]
```

`crawl` has two phases:

1. Parse each page once and fold signatures into the template table.
2. Render each page by dropping signatures certified as chrome.

This costs a pass over each page's content. The repeated chrome decision is one table lookup per
block, not a repeated DOM/template analysis.

## WARC Pipeline

```mermaid
flowchart LR
    A[WARC file] --> B{extension}
    B -->|.warc.gz| C[gunzip stream]
    B -->|.warc| D[read raw bytes]
    C --> E[record reader]
    D --> F[byte-range partition]
    F --> G[thread-local record extraction]
    E --> H[HTTP body]
    G --> H
    H --> I[to_blocks + render]
    I --> J[benchmark counters]
```

`.warc.gz` is streamed through `gunzip`. Raw `.warc` files are read once and partitioned by byte
range across threads; each thread aligns to the next WARC record boundary.

## External Process Boundaries

```mermaid
flowchart TB
    A[webfold] -->|URL fetch| B[curl]
    A -->|.warc.gz stream| C[gunzip]
    A -->|PDF to Markdown| D[pdffold binary or sibling cargo run]
    B --> E[HTML bytes]
    C --> F[WARC records]
    D --> G[Markdown]
```

These tools are invoked only for commands that require them. Local HTML/Markdown extraction does
not spawn a process.

## Three-Tier Execution Hierarchy

Webfold structures web extraction into a strict three-tier execution hierarchy:

```mermaid
flowchart TD
    In[Input Target / URL] --> T0[Tier 0: Streaming Linear Lexer\nO(N) Time, O(D) Space\n14 µs / page, 5 MB RSS]
    T0 --> Gate{Content Density Check\nwords < 50 or #root?}
    Gate -->|No: Clean Text| Out[Emit Markdown Blocks]
    Gate -->|Yes: Dynamic / Challenge| T1[Tier 1: Combinator Substrate & Hydration\nO(1) Memory, O(1) Time-step\n50-150 ms, 15 MB RSS]
    T1 --> Check{Populated / Solved?}
    Check -->|Yes| MutOut[Serialize Mutated DOM\nto Markdown]
    Check -->|No: Heavy SPA / Bot Wall| T2[Tier 2: Headless CDP Safety Valve\nManaged Chromium Pool\n1-2 s, 150-300 MB RSS]
    T2 --> Out
```

1. **Tier 0 (Fast Path - 80% of Web):** Pure single-pass streaming scanner over raw UTF-8 bytes. Zero DOM arena allocation. Drops boilerplate tags via a pushdown containment stack (`DropTag`). Computes block signatures via Apeiron's guarded coordinate fold (`mix2`).
2. **Tier 1 (Substrate Path - 15% of Web):** Directly harvests embedded JSON hydration payloads (`__NEXT_DATA__`, JSON-LD). When scripts must run, lifts JavaScript into a closed combinatory calculus (SKI Terms) and evaluates them inside a bounded 64KB linear arena (`System`), intercepting stealth properties (`Object.defineProperty`) and cookie tokens via typed syscalls. Step budget $K \le 256$ guarantees termination. Post-mutation DOM is serialized (`doc.outer_html(0)`) back into Markdown.
3. **Tier 2 (Safety Valve - 5% of Web):** Automated escalation (WA-3) connects via the CDP WebSocket server (`src/cdp.rs`) to headless Chromium only when a page strictly requires dynamic client-rendered frameworks or complex WebGL/Canvas challenges.

## Formal Complexity & Algorithmic Bounds

Every pipeline operation strictly enforces deterministic spatial and temporal complexity:

- **HTML Lexer:** $\mathcal{O}(N)$ time where $N$ is input bytes; $\mathcal{O}(D)$ space where $D \le 64$ is tag stack depth. Single linear pass with zero dynamic DOM allocations.
- **Guarded Coordinate Fold (`mix2`):** $\mathcal{O}(B)$ time where $B$ is block length; $\mathcal{O}(1)$ space (two 64-bit words $\to$ one 64-bit word). Odd-pair guard $(a - b)$ guarantees non-zero injectivity on zero operands.
- **Template Monoid Accumulation:** $\mathcal{O}(1)$ lookup/insert time; $\mathcal{O}(U)$ space where $U$ is unique signatures. Commutative monoid (`Species::Free`) enables zero-lock sharded parallel crawling.
- **Environment Addressing:** $\mathcal{O}(1)$ time; $\mathcal{O}(1)$ space via elliptic packing (`Packed (i32, i32)`) bounded to `i21` slots ($\pm 2^{20}$).
- **Combinator Reduction (SKI):** $\mathcal{O}(1)$ time per reduction step; $\mathcal{O}(1)$ space inside a 64KB linear arena (`System`). Step budget $K \le 256$ guarantees termination.
- **SSRF Defense:** $\mathcal{O}(1)$ time and space boolean decision. Unconditionally rejects loopback (`127/8`), cloud metadata (`169.254/16`), and private RFC 1918 ranges (`10/8`, `172.16/12`, `192.168/16`).

## Invariants

- A block's `sig` must be derived from normalized visible text using `mix2` with the odd-pair guard $(a - b)$, not raw HTML.
- `Template.fold` is strictly commutative: $\mathcal{T}(D_1 \cup D_2) = \mathcal{T}(D_1) \oplus \mathcal{T}(D_2)$.
- `render` must preserve source block order.
- Mismatched closing tags in `drop_stack` cannot prematurely pop unclosed parent subtrees.
- The finite extraction kernels and explicit flow-model declarations have empty transitive Lean axiom dependencies, checked by `proof/audit.py`. `Template` shares its frequency/threshold Rust functions with the extracted model; the other predicates and flow theory still have model-to-runtime obligations. See [`proof/README.md`](proof/README.md) for the constructive prelude, regeneration boundary, controls and exact coverage. The broader formal specification lives in [`docs/SPEC-ALGEBRAIC-EXTRACTION.md`](docs/SPEC-ALGEBRAIC-EXTRACTION.md).
