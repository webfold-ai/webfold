# Extraction pipeline

This document describes the current call paths. Earlier feature proposals and
module names can be recovered from Git history; they are not an implementation
inventory.

## HTML to Markdown

1. `to_blocks` in `src/html_extract.rs` scans HTML bytes, skips selected raw-text
   regions, reads relevant attributes and updates extraction stacks.
2. `Walk` buffers Markdown and links, flushing them to `Block` values at
   structural boundaries. Headings, lists, quotations and code fences have
   specialized handling.
3. Thin initial output can be supplemented from selected embedded hydration
   payloads. Native builds parse those payloads through JSON support.
4. `render` preserves block order and optionally omits signatures classified
   by a `Template` built from multiple pages.

The scanner operates on a complete `&str` and returns allocated blocks; the
name “streaming” describes its scan, not a bounded incremental input API.
Growable stacks, output buffers and hydration data contribute memory.
The [adversarial review](ADVERSARIAL-REVIEW.md) records malformed/raw-text,
attribute, case and hidden-element counterexamples. Passing existing fixtures
does not establish HTML5 tree-building conformance.

`to_blocks_with_options` accepts independent `AriaHiddenPolicy` and
`FormContentPolicy` fields. Defaults exclude ARIA-hidden subtrees and ordinary
form text. Explicit inclusion retains literal ARIA text or non-control form
text; it does not calculate visual visibility. HTML/CSS hiding and structural
chrome exclusions still apply. Ordinary form controls remain excluded under
form inclusion. Hydration beneath ARIA-hidden ancestry or an ordinary form stays
excluded independently of either option. The existing ASP.NET form exception
retains its previous behavior. Focused native and fallback tests cover these
boundaries; the ARIA exclusion Boolean also shares its Rust source with an
extracted Lean kernel.

NextData hydration accepts direct per-page title/body aliases and section
heading/text fields. Nested theme and localization configuration do not become
page content. JSON-LD retains body/description handling and suppresses a heading
already present in visible output. The no-default lexical NextData fallback
supports flat scalar fields only, checks selected object ancestry/type and caps
skipped-container depth at64; it is not a full JSON grammar or native parity.

Containment stores short lexical tag names inline and owns longer names in a
separate buffer. Closing tags compare the complete name; an unmatched close
cannot release hidden or chrome ancestry. This removes separate tag-name
allocations for short names without bounding the whole DOM/output allocation.

## Acquisition

`Webfold::scrape` uses a `FetchBackend` then converts the response.
`NativeFetcher` uses `transport` for direct requests and `curl` for the proxy
route. URL `scrape` commands invoke `scrape_tiered_with_budget`, with three
acquisition actions and a 20-second outer deadline by default. `--action-budget`
and `--timeout` configure these limits. Initial fetch, eligible specification
fetch and fallback navigation reserve an action before execution. Transport
redirects, retries and robots requests are outside this action count. Initial
HTTP requests omit fragments; the complete URL remains the extraction selector.
The actual dispatcher calls the typed selector for Clean/Blocked/Empty responses
and the compiled DOM-navigation or conversion-only capability. Conversion-only
returns clean or empty output and refuses blocked responses. With DOM navigation,
the fallback fetches and builds a DOM for selected blocked or empty outcomes.
These paths require
separate tests: classification, acquisition success and extracted content are
different outcomes.

On a successful empty native response, `scrape_tiered` first checks for a literal,
eligible Redoc `spec-url` pointer. Recognized same-origin HTTPS specifications
are fetched without secondary redirects or forwarded extra headers, validated
for status, JSON MIME, UTF-8 and supported OpenAPI identity, then rendered for the
exact requested tag/operation. Pointer, field, reference, depth and output limits
bound this partial renderer. It does not fetch external references or reproduce
all schema fields. The response-size check occurs after the backend buffers the
body; it does not bound total network allocation. Host syntax checks are not DNS
address pinning. Unrecognized shells keep the existing fallback path; recognized
invalid specifications return an error. Local-file and `md` conversion remain
separate from URL acquisition.

## Explicit Chromium acquisition

Native URL scraping also offers `--render`. It needs a CDP endpoint of a Chromium that
someone else runs (`WEBFOLD_BROWSER_CDP_URL` or `--browser <endpoint>`; webfold never
launches one, see [BROWSER.md](BROWSER.md)). Each request uses a fresh isolated browser
context whose only route out is a validating upstream proxy. `--timeout` bounds the request; the browser
accepts positive deadlines up to 60 seconds. The default action budget remains 3.
`--wait-for` is repeatable, and `--wait-selector` names a required DOM region.
Readiness text is derived from computed-visible serialized content rather than
raw `innerText`. Same-origin frame bodies are converted after the main document.

`--scroll-document` performs at most 16 actual viewport moves.
`--expand-disclosures` names eligible closed ordinary FAQ controls and permits at
most 16 activations. Navigation, moves and activations share the finite budget;
an insufficient disclosure batch refuses before its first click. Captured
header/panel pairs preserve each observed answer before subsequent activations
close earlier panels. Both controls and their panels must be within an explicit
scope when one is requested. Forms, links, consent and access controls are
ineligible for disclosure activation.

`--document-selector` selects an observed union of at most 16 eligible root
regions in DOM order, deduplicating selected descendants. Late or temporarily invisible regions are observed within the existing
deadline. A scope still absent or invisible at that deadline refuses; invalid,
over-budget and policy-context-losing selections refuse without fallback. Scoped frames need a
retained owner. Physical frame inventory remains bounded independently of the
retained-frame budget. Separately appended frame/disclosure documents have their
own source order; this does not establish global inter-document ordering.

`--include-link-labels` explicitly retains the escaped observed value of a
computed-visible input[type=button] value or button[type=button] child text
beneath a HTTP(S) link outside a form. It
contributes to visible readiness and Markdown. Other input values and controls
remain omitted; no button or link is activated. The normal scanner's policies
are unchanged. `--include-aria-hidden` and `--include-form-text` carry the existing
independent extraction options into rendered conversion.

`--recovery-json` returns the intact snapshot, Markdown, budget and remaining
fuel; `--screenshot` includes the actual Chromium viewport capture. Rendered,
empty, challenge, authentication, HTTP-error and readiness-unmet states remain
explicit. Target contracts determine whether returned content is the requested
document. A nonempty shell or diagnostic alone supplies no recovery credit.

## Headless and CDP

`headless::Page::goto_async` fetches, converts and builds a DOM without executing
JavaScript. The separate `Engine::goto_async` executes supported inline scripts
through the lifter/substrate. Neither path is a Chromium controller.
`src/cdp.rs` implements a protocol subset and documents unsupported and no-op
methods. Screenshots use Webfold layout/paint/rasterization; PDF printing is
unsupported. Browser clients must be validated against their actual workflow.

## Other surfaces

[Structured conversion](STRUCTURED-CONVERSION.md) lists document, SERP,
workflow, index and metadata entry points. [Architecture](../ARCHITECTURE.md)
describes ownership and allocation boundaries. [Acquisition issues](ACQUISITION-ISSUES.md)
preserves the dated requirements ledger; its statuses are not current acceptance evidence.

## Verification

Use `tools/webfold/check.sh` and `tools/webfold/controls.sh` from the repository
root. Formal coverage is defined in [proof/README.md](../proof/README.md).
Fixture parity, parser robustness, dynamic behavior and live acquisition each
need their own falsifiable contract and retained results.
