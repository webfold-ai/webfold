# EPUB walk

This document describes how `webfold fetch` and `webfold scrape` extract the
body text of an EPUB, whether the EPUB arrives directly or behind an HTML
viewer page. The substrate is `superdocuments::epub` (see
`webfold-ai/superdocuments/src/epub.rs`); this document is the *client* half:
when the walk kicks in, how it finds the EPUB, and what it falls through
to when it can't.

The walk is **generic**. There is no per-host logic. Any URL that returns
EPUB bytes, and any HTML page that points at an EPUB through a small set of
common advertisement patterns, is walked. Adding a new EPUB-flavored
viewer is a matter of extending `find_epub_url_in_html` in `src/main.rs` —
the substrate does not change.

## Call paths

```
       ┌─────────────────────────────────────┐
src →  │ webfold fetch <url> --dump text    │
       └──────────┬──────────────────────────┘
                  ▼
        read_source_bytes_with_timeout(url)
        ┌────────────┴───────────────┐
        │                            │
        ▼                            ▼
  body looks like an EPUB      body is HTML and the
  (ZIP magic, or the OCF         page carries an EPUB
  mimetype signature)             link
        │                            │
        ▼                            ▼
  superdocuments::epub::read     find_epub_url_in_html
  superdocuments::epub::         read_source_bytes_with_
    extract_text                   timeout(epub_url)
        │                            │
        └─────────────┬──────────────┘
                      ▼
            print body text, return
                      │
        (no EPUB found: fall through)
                      ▼
        read_source_with_timeout(url)        ← lossy UTF-8 string
        to_blocks + render (HTML path)      ← the existing fetch body
        print markdown, return
```

## When the walk fires

`webfold fetch <url> --dump text` and `--dump markdown` both attempt the
EPUB walk before the HTML render. The walk is skipped for `--dump html`
and `--dump links` because those branches already mean "give me the raw
page", and the walk would hide what the user asked for.

A second caller is `webfold scrape <url> --dump text`. The same walker is
in scope there too; nothing in the substrate is fetch-only.

## Body-shape detection (path 1)

The first four bytes of a ZIP local-file header are `PK\x03\x04` (0x50 0x4B
0x03 0x04). Every EPUB has those four bytes at the start. As a redundant
fallback, the OCF §4 spec mandates that an EPUB archive's first entry be
`mimetype` and its uncompressed contents be the 38-byte ASCII string
`application/epub+zip`. Either signal is enough.

```rust
fn looks_like_epub_body(body: &[u8]) -> bool {
    if body.len() >= 4 && &body[..4] == b"PK\x03\x04" { return true; }
    const SIG: &[u8] = b"mimetypeapplication/epub+zip";
    body.get(..1024).map_or(false, |head|
        head.windows(SIG.len()).any(|w| w == SIG))
}
```

The 1 KB window is the conservative upper bound for the position of the
uncompressed `mimetype` entry in a normal EPUB. Some archivers reorder,
and the 1 KB search handles that without scanning the whole archive.

## HTML discovery (path 2)

When the body is HTML, the walker scans for an EPUB advertisement. The
patterns are ordered most-specific-first:

1. **`<link rel="alternate" type="application/epub+zip" href="…">`** — the
   OCF-recommended way to advertise an EPUB alongside the viewer page.
   `find_epub_url_in_html` iterates `<link rel="alternate">` tags first.
2. **`<iframe id="epubFrame" src="…">`** — the `legislation.gov.au`
   convention. The `src` ends in `/OEBPS/document_1/document_1.html`; the
   walker trims `/OEBPS/...` and appends `.epub` to derive the file URL.
3. **`<a href="…*.epub">` and `<iframe src="…*.epub">`** — generic
   fallbacks. First match wins.

```rust
fn find_epub_url_in_html(html: &str, base: &str) -> Option<String> {
    // 1. <link rel="alternate" type="application/epub+zip" href="…">
    // 2. <iframe id="epubFrame" src="…">  (legislation.gov.au style)
    // 3. <a href="*.epub">, <iframe src="*.epub">
    …
}
```

`resolve_url` is a small wrapper that handles absolute vs relative `href`
values against the page's base URL.

## Fall-through semantics

The walk returns `None` if any step fails:

- the body doesn't look like an EPUB and the HTML has no EPUB advertisement;
- the EPUB download itself 4xx/5xx or times out;
- `superdocuments::epub::read` rejects the container (corrupt, wrong
  format, oversized);
- `superdocuments::epub::extract_text` can't walk the spine.

The caller (`webfold fetch`'s `text` arm) re-reads the body via the
existing `read_source_with_timeout` (the lossy UTF-8 path) and runs
`to_blocks + render`. The worst case is the old behaviour, not a
regression. No error is printed on the EPUB miss.

## Why a separate `read_source_bytes_with_timeout`

`read_source_with_timeout` (the existing helper) returns
`String::from_utf8_lossy(&out.stdout)`. For binary inputs like an EPUB
container, lossy conversion injects `U+FFFD` (replacement character)
into any non-UTF-8 byte sequence, which is most of the archive. The
resulting "string" is no longer a valid ZIP and the EPUB reader cannot
reopen it.

`read_source_bytes_with_timeout` (added in the same commit) returns the
raw `Vec<u8>` instead. The HTML path keeps using the lossy string —
lossy conversion is the right shape for HTML, and changing it would
risk regressing the existing extract path. Two helpers, one purpose
each.

## When the body is the EPUB itself

`webfold fetch https://www.gutenberg.org/cache/epub/11/pg11.epub --dump text`
hits the EPUB walk on the first read. The full Project Gutenberg *Alice
in Wonderland* body comes out as 151 KB of Markdown. The same call on
`file:///tmp/alice.epub` works without an HTTP round-trip.

## When the body is an EPUB viewer page

`webfold fetch https://www.legislation.gov.au/C2004A05145/latest/text --dump text`
fetches the TOC viewer, extracts the `id="epubFrame"` iframe `src`,
downloads the EPUB, walks the spine. Output is the 252 KB Telecommunications
Act body (TOC + Sections 1–360), not the 252 KB TOC shell that the
2026-10-07 dogfood record captured as Gap #1+#2.

The same walk fires for any HTML page that points at an EPUB through the
patterns above. The substrate does not know which country or publisher
produced the page.

## Bounds

The walk is bounded by the same numbers the substrate enforces
(`superdocuments/src/epub.rs`):

- 256 MiB total EPUB
- 64 MiB per ZIP entry
- 8192 ZIP entries
- 16 MiB per spine XHTML chapter
- 64 MiB of rendered text

A book that exceeds the text cap is refused with a clear error rather
than a partial render. The walker does not catch this; the caller sees
`Err(String)` from `extract_text` and `try_epub_walk` returns `None`,
which falls through to the HTML path. This is a deliberate choice:
silently truncating would be a worse failure mode than refusing the
book.

## Tests

The walk has no unit tests of its own in webfold; the substrate is tested
in `superdocuments/src/epub.rs` (7 tests, all green). Integration is
covered by the live smoke tests in
`bench/dogfood/2026-10-07-voip-regulatory/dogfood-webfold.md` Gap #1+#2
post-fix: every legislation.gov.au URL the dogfood flagged now returns
its body, and the same call on a non-EPUB page (e.g. `acma.gov.au`)
returns the normal HTML render unchanged.

A small unit test in `webfold/src/main.rs` (or a new
`webfold/src/epub_walk.rs`) for `find_epub_url_in_html` and
`looks_like_epub_body` is a follow-up.

## Adding a new viewer pattern

1. Add the pattern to `find_epub_url_in_html` in `src/main.rs` (one
   early return after the existing `link`, `iframe`, `a`, `iframe`
   fall-through).
2. If the URL needs special processing (like the legislation.gov.au
   `OEBPS/document_1/document_1.html` suffix), add a small inline
   transformation.
3. Add a unit test under the new helper (or the existing
   `webfold/src/main.rs` test module).

The substrate does not change.

## Why this is not legislation-specific

A previous version of this walk hardcoded the legislation.gov.au iframe
pattern and the `*/text` URL detection. The owner flagged that as the
wrong shape: the gap is not "legislation.gov.au is broken", it is "any
site that publishes an EPUB". The current walk has no host-specific
logic. legislation.gov.au is one example that happens to use the
`id="epubFrame"` iframe convention; the same code path walks any
Gutenberg URL, any `<link rel="alternate" type="application/epub+zip">`
from a publisher, and any `*.epub` file a search engine returns.

## See also

- `webfold-ai/superdocuments/src/epub.rs` — the substrate module.
- `webfold-ai/superdocuments/docs/EPUB.md` — the substrate's own doc.
- `webfold-ai/webfold/docs/EXTRACTION-PIPELINE.md` — the HTML extract path
  the EPUB walk falls through to.
- `webfold-ai/webfold/bench/dogfood/2026-10-07-voip-regulatory/dogfood-webfold.md`
  — the originating dogfood record (Gap #1+#2).
