# webfold-dag — Diagrams

> Visual index for the webfold-dag engine (trichotomy-collapse DAG machine, port of the Omnigraph algorithms, K=4 combinator executor).
> Owner: Webfold-exad engine team. Reviewed when any cross-crate contract changes.
> Pairs with [`diagrams-engine.md`](./diagrams-engine.md), the host substrate docs (PLANNER A Parts 1–6), [`../../fold-memory/bedrock/proof/cross_universe/Cross_Universe_Hom.s`](../../fold-memory/bedrock/proof/cross_universe/Cross_Universe_Hom.s), and [`../../tim/apeiron/AGENTS.md`](../../tim/apeiron/AGENTS.md).
>
> Where a normative claim appears, RFC 2119 keywords (MUST, MUST NOT, SHOULD, SHOULD NOT, MAY, REQUIRED) carry their RFC meaning.

## Format

- Every diagram is a `mermaid` fenced code block.
- Numbered `## N. Title` sections, one diagram each.
- Each diagram has a **Reading rules** subsection with RFC 2119 normative claims.
- `classDef` styling for subgraphs with stable colour codes (see below).
- Pairings at top of each file (other docs that cross-reference this one).
- Cross-references at bottom of each section (`file:line`).

## Stable colour codes (apply across all webfold-dag diagrams)

| Colour | Meaning |
|---|---|
| `fed` (warm) | Rust crates owned by webfold-dag |
| `dde` (cool) | K=4 combinator nodes / executor internals |
| `ef` (green) | iotaDB substrate faces (row / column / posting / vector / edge) |
| `eef` (cool green) | iotaDB lake / iotalake |
| `fef` (cool yellow) | Crypto / kleis identity |
| `def` (cyan) | Trichotomy collapse primitives (channels, fixed-point) |
| `gray` | External / unowned substrate (apeiron, song) |

## Diagram type conventions

- **`flowchart TD/LR/BT`** for data-flow / call-graph / pipeline diagrams; direction picked per diagram.
- **`stateDiagram-v2`** for state machines; **transitions MUST be pure-functional** (the decision function `state::decide_next` is its own crate).
- **`sequenceDiagram`** for protocol exchanges between two participants.
- **`erDiagram`** for typed entity-relationship diagrams (matches the iotaDB row-face types).
- **`graph`** for theorem-proof diagrams (one node per theorem, edges = "uses" / "refines").

## What each diagram pins

Each diagram MUST pin exactly one cross-crate contract. The prose MUST NOT introduce new constraints beyond what the diagram shows. The prose MUST cite at least one diagram (sub-section "Reading rules").

## Cross-references

This doc cross-references:

- [PLANNER A Part 1 — What lorelaiake already guarantees](../consolidate-and-rename/EURFkZEFMhfAtBFxXCLCG1)
- [PLANNER A Part 2 — Typed three-way row merge](../consolidate-and-rename/C85ZgHQFeWgTBvK9DpQB8a)
- [PLANNER A Part 3 — as_of(timestamp) and the ref log](../consolidate-and-rename/E5tLk899hQslVQP71s4l6M)
- [PLANNER A Part 4 — Git compatibility](../consolidate-and-rename/E1hNs4shPrSRrEljTwlax5)
- [PLANNER A Part 5 — CRDT and op-log](../consolidate-and-rename/FDOb7Xms1amQ9YbHmN37uR)
- [PLANNER A Part 6 — What-if branches for speculative context management](../consolidate-and-rename/qYKmT3X7T1pBFPK8dXBUG)
- [B.6 Staged merge plan](../consolidate-and-rename/EjcbsMj590NPLltPREgV9X)
- [JUDGE B verdict](../consolidate-and-rename/BGG2A4WSAevLtPxMgJT2WB)
- [`../../tim/apeiron/src/cell.rs:55-65`](../../tim/apeiron/src/cell.rs) (Sigma channels)
- [`../../fold-memory/bedrock/proof/cross_universe/Cross_Universe_Hom.s`](../../fold-memory/bedrock/proof/cross_universe/Cross_Universe_Hom.s) (UniverseHom)
- [`../../fold-memory/song/Song/PostingIndex.lean`](../../fold-memory/song/Song/PostingIndex.lean) (T1/T2/T8)
- [`../../fold-memory/song/Song/PostingCodec.lean`](../../fold-memory/song/Song/PostingCodec.lean) (T4a/T4b)
- [`../../fold-memory/song/Song/PostingQuery.lean`](../../fold-memory/song/Song/PostingQuery.lean) (T9a/T9b/T9c/T10)
- [Aeneas docs](https://github.com/AeneasVerif/aeneas) (Rust → Lean extraction)