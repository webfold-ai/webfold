# webfold-dag — Diagrams

> **PROPOSAL, not a shipped engine.** This is a design index for a planned trichotomy-collapse DAG machine and K=4 executor; the compiler, planner, executor, and cross-crate integration are not implemented here.
> Pairs with [`diagrams-engine.md`](./diagrams-engine.md). External algorithm references are linked below where a stable public URL exists.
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

References:

- [Aeneas](https://github.com/AeneasVerif/aeneas) (Rust → Lean extraction).
- [Apeiron](https://github.com/Ptyktos/apeiron) (public repository; cited primitives must be checked against the pinned revision before use).
- The previously cited `fold-memory/` and `consolidate-and-rename/` files are not present in this repository and are intentionally not linked or treated as proof authorities.