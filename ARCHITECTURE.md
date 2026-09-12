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

## Complexity Notes

- HTML extraction: O(input bytes) time, output-sized allocation.
- Template lookup: O(1) average per block.
- `ChunkSeed::chunk(i)`: O(1) average table read.
- Emitting all chunks: O(number of chunks + output bytes).
- Streaming `.warc.gz`: O(record) memory.
- Raw parallel `.warc`: O(corpus bytes) memory by design, because the corpus is read once for
  byte-range partitioning.

## Invariants

- A block's `sig` must be derived from normalized visible text, not raw HTML.
- `Template.fold` counts a signature at most once per page.
- `render` must preserve block order.
- `TextChunk` ranges must be valid UTF-8 byte boundaries into the source Markdown.
- `chunk(i)` must remain a table read, not a predecessor search.
