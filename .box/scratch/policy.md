# Standing policy from Part 3b §10.2

## §10.2 Owner decisions (recorded for the webfold-exad scaffold)

1. **Pin target for the CocoIndex rev.** Pending.
2. **`serde_json` policy.** Allow `serde_json` inside CocoIndex's connector code; **ban it from our adapter code** (the ~2600 lines in §8.2). Codify in `webfold-exad/AGENTS.md` and add a `cargo-deny` rule that fails the gate on a new `serde_json` import under `crates/webfold-exad/src/**`. (CocoIndex is NOT yet adopted — that decision is the spike — so today the rule simply bans serde_json from this crate entirely. If owner later adopts CocoIndex, the policy becomes "ban it from our adapter code, allow it transitively via CocoIndex's connectors" — that is an explicit owner decision, not something this crate may do silently.)
3. **`reqwest` policy.** Allow `reqwest` in the SDK; our adapters use `transport` only. (Same shape: today CocoIndex is not adopted, so the rule is "no reqwest in this crate at all"; if owner later adopts CocoIndex, the rule becomes "ban it from our adapter code, allow it transitively via CocoIndex.")
4. **Feature flag set.** Leave `fs_live` off; webfold-fleet polls.
5. **GPU pool on day one.** Phase 0 CPU-only.
6. **HelixDB vs Lance tier B.** Manifest bridge writes HelixDB edges as a separate downstream tier.
7. **iotalake S3 URL style.** Lock the URL style in `Settings`.

## Engine-data-plane decision (per architecture doc §3, 2026-10-06)
- iotalake (renamed from lorelake) is the storage
- Lance is the columnar format for captures and derived columns
- **Lance is NOT used in this scaffold** — the owner decided on 2026-10-06 that this scaffold is dep-free beyond the workspace's own crates
- The CocoIndex adoption is still an open decision (the spike is in flight)
