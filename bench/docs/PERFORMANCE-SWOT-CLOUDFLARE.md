# Performance SWOT — webfold vs. Cloudflare (Kitesurf + Browser Run)

**Reframed 2026-09-20**: per `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`, Cloudflare is
excluded from this product's production dependency graph entirely — an Australian
ownership/legal-control requirement, not a cost or performance judgment. Kitesurf and
Browser Run were never live architecture options for this platform. This document is kept as
an **external performance reference point only** — a sanity check on how light a browser
engine can be, useful for validating webfold's own numbers against *someone's* published
figures — not as a comparison that informs any deployment decision. The real hosting decision
is Tasmania PVE + BinaryLane, documented in `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`.

Companion to the earlier general SWOT (capability/architecture comparison); this one is
narrowly about measured performance. Every number below is labeled with its source — either
measured in this repo (`bench/measured-2026-09-20.md`, this machine, not a standardized
cloud instance) or cited from Cloudflare's own published blog posts (their numbers, not
independently re-measured by us).

## The numbers, side by side

| Metric | webfold | Kitesurf (Cloudflare's own numbers, vs. Chromium) | Source |
|---|---|---|---|
| Peak RSS, one-shot extraction | 14.9 MB (`scrape`, byte-scan path) | not disclosed in absolute terms | measured / blog.cloudflare.com/kitesurf |
| Peak RSS, one-shot DOM+JS engine | 7.1 MB (`headless run`) | 4.7–7.0x *lower* than Chromium (no absolute figure given) | measured / same |
| Idle RSS, warm long-running instance | 5.4–5.5 MB per instance | not disclosed | measured / — |
| CPU, one-shot | ~10–20ms (user+sys) | 3.1–3.8x *lower* than Chromium (no absolute figure) | measured / same |
| Wall time, one-shot | ~90ms | 1.7–1.8x *slower* than Chromium (rasterization/encoding overhead) | measured / same |
| Conformance | none published (no WPT harness run against webfold) | 215,000+ WPT tests passing | — / same |
| Concurrent capacity | untested at scale (fleet pool of 3 validated functionally, not load-tested) | 120 concurrent sessions (Browser Run, up from 30) | — / blog.cloudflare.com/browser-run-for-ai-agents |
| Warm-pool cold-start | ~5s worst case, TCP-probed (`pool.rs`) | "no cold start," described as instant from a warm global pool | measured / same |

**The honest gap in this table**: Kitesurf's numbers are *relative to Chromium*, not
absolute — Cloudflare never published Kitesurf's own MB/ms figures, only the multiplier
against the browser it's replacing. webfold's numbers are absolute but have no equivalent
"vs. Chromium" baseline run in this repo yet — nobody has run Chromium through the identical
harness on the identical machine. **Until that run happens, this table compares two
different baselines, not two systems on one baseline** — flagged per this workspace's own
rule against claims without a shared baseline.

## Strengths (performance-specific)

- **Absolute footprint is tiny by any reading.** Even without a same-machine Chromium
  comparison, 5.4 MB idle / 7–15 MB active per session is far below any published *absolute*
  browser-engine number this research found (Chromium tabs commonly cited in the 100–300 MB
  range in general industry discussion — not independently verified here, flagged as
  uncited).
- **Sub-100ms one-shot wall time** for both the byte-scan and DOM+JS paths — Kitesurf is
  explicitly *slower* than Chromium on wall time (1.7–1.8x) because it pays rasterization
  cost; webfold's byte-scan path never rasterizes at all for the common extraction case.
- **Real, working warm pool today** — not a roadmap item. `Pool::acquire` measurably returns
  a warm instance without spawning when one exists (validated: 3-instance pool held at 0 cold
  starts across repeated `acquire` calls in this session's smoke test).

## Weaknesses (performance-specific)

- **No load-tested concurrency ceiling.** Browser Run publishes 120 concurrent sessions as a
  real, presumably production-validated number. webfold's fleet has been validated
  functionally (3 instances, pool bookkeeping correct) but never pushed to find where it
  breaks — thread count was 17 per idle instance; at what N does context-switching overhead,
  port exhaustion, or FD limits bite? Unknown. This is `bench/docs/SRE-SCALING-RUNBOOK.md`'s job to
  define, and a real k6/load-test pass to answer (blocked this session — see that doc's
  tooling-availability note).
- **No same-machine Chromium baseline** — see the honest gap above. Every "webfold is
  lighter" claim in this document is directional until that run exists.
- **Cold-start is real, if rare.** 5s worst case (`wait_for_ready`'s timeout ceiling) versus
  Browser Run's claimed zero — a session that hits an empty pool pays a real, noticeable
  delay a warm-pooled competitor doesn't.

## Opportunities

- Running Chromium through the same `/usr/bin/time -v` harness on the same machine closes
  the biggest hole in this document in under an hour of work — highest-value next
  measurement.
- A k6 (or hand-rolled tokio) load test against the Docker-composed `webfold` service in this
  repo would produce the first real concurrency-ceiling number, directly comparable in
  *shape* (if not absolute value) to Browser Run's 120-session claim.

## Threats

- If Cloudflare ever publishes Kitesurf's absolute RSS/ms figures (not just Chromium-relative
  multipliers), this comparison gets easy to redo properly — and easy for a reader to redo
  unfavorably if webfold's own numbers stay unmeasured at scale.
