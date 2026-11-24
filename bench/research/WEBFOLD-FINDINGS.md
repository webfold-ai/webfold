# webfold findings migrated from Ptyktos/research

**Provenance note**: copied, not moved. Source is the local clone of
`git@gitlab.tas.twn.network:twn/RnD/research.git` (`/home/ctown/projects/research`), a
broad multi-topic TWN R&D vault (physics/math proofs, persona-driven benchmark experiments,
PMF testing) — not a webfold-specific repo. Only the genuinely webfold-specific findings are
copied here; the multi-crate catalogue mentions (`fold-crates.md`, `subsume.md`,
`intertwined.md`, `INDEX.md` — webfold listed alongside pdffold/textfold/transcode/etc. in
comparison tables) were left in place as they document the fold family generally, not
webfold specifically. Actual deletion from the source repo is a separate decision for
@ctown — not done here (no GitLab push access this session regardless: the
`gitlab.tas.twn.network` token was invalid).

## Measured performance (persona-8b-matraix experiment harness)

Source: `persona-8b-matraix/P0_MEASUREMENTS.md` (as of commit `d7f495a`, "research drafts
refresh"):

> Webfold: accepted-result rate `1.0`, p95 wall `2.939 ms`; baseline raw HTML marker rate `0.0`.

Source: `persona-8b-matraix/HANDOFF.md`, same commit:

> Webfold: accepted-result rate `1.0` on `n=6`, p95 wall `2.939 ms`, raw-HTML baseline `0.0`.
>
> Webfold summarizer: `2 passed; 173 filtered`; the full lib suite exceeded 120 seconds.

**Note on comparability**: this `p95 wall 2.939 ms` figure is from a different measurement
harness (persona-8b-matraix's own pilot framework) than this repo's `bench/
measured-2026-09-20.md` (raw `/usr/bin/time -v` against the CLI binary) — the two are not
directly comparable without knowing exactly what persona-8b-matraix's harness measured
(likely a library-level call, not process spawn + full CLI overhead, which would explain the
sub-millisecond-adjacent figure vs. this repo's ~90ms wall-clock CLI figure). Flagged as an
open reconciliation, not resolved here.

## PMF gap finding

Source: `pmf-testing/GAP-REGISTER.md`:

> Webfold price records | Missing currency and stale `as_of` are rejected; fresh USD record
> is accepted with provenance. | `UNVERIFIED` — Webfold was not invoked. | Connect source
> extraction to a typed price record and preserve source timestamp/currency. |
> Representative recurring workflow, accepted-result rate, operator minutes, incumbent
> comparison, paid shadow pilot.

This is a real, still-open product gap: a price-record extraction path with currency/staleness
validation was speced but never actually exercised against webfold (`UNVERIFIED`). Relevant
to the "structured report" asset kinds of the customer asset index (an internal planning document, not published) — a typed price record
would be a natural addition alongside the SEO/a11y/scanner reports already catalogued there.

## Value-proof status

Source: `persona-8b-matraix/PORTFOLIO_VALUE_REVIEW.md`:

> `webfold`: extraction speed is measured. The next value proof is accepted-result rate and
> operator minutes saved on one customer-shaped workflow.

Consistent with this repo's own framing: raw performance (this repo's `bench/` numbers,
Kitesurf/Browser Run comparison in `bench/docs/PERFORMANCE-SWOT-CLOUDFLARE.md`) is one axis;
customer-workflow value proof is a separate, still-open axis this research vault had already
identified before this repo existed.
