# Browser Sandbox Architecture Suite

Five Archify diagrams for the R-1..R-9 work on `registry/site-evidence` + `webfold::registry` + `webfold::workflow_intent` + `webfold::headless::Browser` + `@computesdk/webfold` + the kernel-aligned measurement on egress.

Style: Tasmanian Cloud / hosting-runtime `tc-backstage/ARCHITECTURE.md` plus the archify skill at `~/.claude/skills/archify` (Archify v3.0.1, MIT).

## Diagrams

| File | Type | What it shows |
|---|---|---|
| `architecture-browser-sandbox-20261011-044251/browser-sandbox-architecture.html` | architecture | System topology: ComputeSDK bench, computer-use agent, webfold-view, @computesdk/webfold, webfold cdp, registry, evidence, probe, browser, executor, registry-bench, stealth. Browser Sandbox boundary + CDP boundary. |
| `dataflow-bench-request-20261011-044251/bench-request-dataflow.html` | dataflow | bench request -> @computesdk/webfold -> webfold cdp -> Probe -> site_evidence -> Recommendation, with the kernel-aligned seven-dimension schema in the evidence card. |
| `sequence-lifecycle-20261011-044251/bench-lifecycle-sequence.html` | sequence | ComputeSDK bench lifecycle: create -> connect -> navigate -> release, with the registry fanout as a post-release segment. |
| `workflow-registry-resolve-20261011-044251/registry-resolve-workflow.html` | workflow | registry::resolve process: 30-candidate single-variable-delta fanout, score formula, no-extension safety filter. |
| `lifecycle-browser-session-20261011-044251/browser-session-lifecycle.html` | lifecycle | Browser session state machine: created -> navigating -> verifying -> ready -> released, with awaiting_cdp + blocked_turnstile + blocked_v3 + cancelled + sigkilled + rolled_back terminal exits. |

## How the diagrams trace the code

- **Components** map to `pub mod` names in `webfold/src/lib.rs`: `site_evidence`, `registry`, `registry_bench`, `workflow_intent` (LoopbackExecutor, BrowserExecutor), `headless`, `stealth`, plus the `bin/` binary `registry_bench.rs` and the TS sub-package `computesdk-webfold/`.
- **Connections** map to the actual call graph: `Registry::resolve_with_probe` -> `Probe::probe` -> `Browser::goto_async`; `record_run` -> `site_evidence::record`; the bench lifecycle is the `@computesdk/webfold` adapter's `session.create`/`destroy`.
- **Kernel-anchored schema** in the dataflow card: the seven dimensions (`egress_class`, `headful`, `web_bot_auth_enabled`, `warm_profile`, `retry_granularity`, `solver_class`, `agent_framework`) are the `SiteEvidenceEntry` fields from R-1.
- **Single-variable-delta** in the workflow: the 30 candidates are 1 baseline + 13 stealth bits + 7 profile rotations + 1 tls + 1 wba + 1 warm + 1 solver + 1 retry + 3 egress + 1 headful, every one differing from the baseline in exactly one field.
- **No-extension rule** in the workflow and lifecycle: `apply_safety_filters` drops `SolverClass::ExternalExtension` on `DetectedVendor::RecaptchaV3`; the lifecycle shows this as `blocked_v3` (passive score, no solve).

## Honest boundaries in the diagrams

The lifecycle and architecture cards name the kernel-anchored truth:
- "Stealth flags alone cannot replace a clean IP" (kernel: 6% on datacenter vs low-to-mid 60% on ISP/residential/mobile on protected sites).
- "reCAPTCHA v3: passive score, NO solver; 0% with extension active vs 93% disabled" (kernel measurement).
- "Datacenter egress is measured; ISP/Residential/Mobile require proxy config and label as not-run."

These are the names of the things the diagrams do not claim, by design.

## Reproduce

```sh
node ~/.claude/skills/archify/bin/archify.mjs finalize <type> <candidate.json> <output.html> --quality showcase --json
node ~/.claude/skills/archify/bin/archify.mjs finalize <type> <candidate.json> <output.html> --quality standard --json
```

Each diagram is one `candidate.json` + one `<slug>.html`. The `finalize-summary.json` is the gate receipt; the `.finalize.json` is the full receipt.
