# Desktop perception lane: AT-SPI2-cua evaluation

Status: design note only. No Rust code is added to webfold. Source read from the read-only clone at `/home/user/AT-SPI2-cua`.

## What AT-SPI2-cua does

A Linux/GNOME MCP server (stdio, JSON-RPC 2.0) that gives LLM agents a structural view of desktop apps.

- **Perception**: `crates/atspi-perception` reads the AT-SPI2 tree over `org.a11y.Bus`. Nodes carry role, state, bounds and an opaque handle. Handles are minted against a fingerprint of role/name/bounds and re-validated before any action.
- **Action**: prefers AT-SPI interfaces. Synthesized input via `/dev/uinput` (`crates/uinput-action`) is a fallback used only when that device is writable.
- **Tools**: the README lists five (`get_ui_tree`, `find_elements`, `expand_element`, `click_element`, `type_text`). `crates/mcp-server/src/tools.rs` registers seven, adding `observe_desktop` and `act_on_desktop`, which refuse to run without an explicit allowlist. README and code disagree; the code is the current surface.

## What it does not do

- No screenshots and no vision path.
- No scroll, drag or modifier-key input (README "Status").
- No post-action re-observation and no session audit trail (README).
- It does not see web DOM through CDP. Web content is visible only as far as the desktop accessibility bridge exposes it.
- Not cross-platform. AT-SPI2 and uinput are Linux-only. I found no `cfg(target_os)` gating in the crates, so Linux-only is implied by dependencies, not enforced in code.

## Test result

`cargo test --workspace` in `/home/user/AT-SPI2-cua`:

- Build succeeded. No missing system package was needed.
- Unit suites: 69 passed (atspi-perception 36, atspi-ego-lite 7, atspi-kbm-mcp 14, cua-adapter 2, uinput-action 10).
- `crates/atspi-perception/tests/live_desktop.rs`: 0 passed, 12 failed. Each fails with `cannot open the live-suite lock /run/user/1000/atspi-cua-live-suite.lock: No such file or directory`.
- Cargo stops at the live suite, so `make test` (same command) exits nonzero here. The README calls `make test` unit-only; the Makefile does not match.

## Fit beside webfold

- **CDP server** (`src/cdp.rs`, `docs/CDP-CONFORMANCE.md`): drives web pages through webfold's own lifted-JS engine and render pipeline. No real browser is involved. It is a web lane.
- **AT-SPI2-cua**: covers native desktop apps. It would be a sibling lane, not a CDP backend.
- **webfold-view**: referenced in `src/workflow_intent.rs` as a separate crate holding the workflow executor. Not in this checkout, so unread. One possible shape (a hypothesis, not verified): the executor dispatches web steps to the CDP lane and desktop steps to an AT-SPI lane, sharing one observe, act, verify contract. `ActRequest`/`Observation` in `crates/atspi-perception/src/agent.rs` resemble that contract.

## Reusable parts

- `agent.rs` types: `Observation`, `BackendIdentity`, `ActRequest`/`ActResponse`, and `ActError` codes that separate refusal from failure.
- Handle staleness checking (`session.rs`, `registry.rs`).
- Fail-closed tests (36 unit tests in atspi-perception).
- `UinputActuator` trait: keeps uinput out of the perception crate and lets it be tested without a device.

## Risks

- **uinput**: synthesized kernel input bypasses app-level checks. A runaway agent can click anything in the user's session. Access needs the `uinput` group or `CAP_SYS_ADMIN`, which is a privilege decision. The README says never run tests on a host.
- **Read scope**: the accessibility bus exposes UI text from running apps to session-bus processes. `allowlist_from` in `tools.rs` is the only scoping I saw; its adequacy is unreviewed.
- **Surface drift**: README tool list does not match the code.
- **Test gap**: the live suite needs a GNOME session and a lock file, so CI cannot run it as-is.
- **Licensing**: AT-SPI2-cua is MIT (`Cargo.toml` workspace package). webfold is Apache-2.0 (`Cargo.toml`). Incorporating MIT code is possible but needs attribution and a decision on vendoring.

## Open questions for a human

1. Is a Linux desktop lane in scope for webfold, or is this research only?
2. Who may hold `/dev/uinput` rights in deployment? Is a container with that device acceptable?
3. Should desktop observation be allowlisted per application by default, and who sets the list?
4. Which of the seven tools is the supported surface, and will the README be corrected?
5. Must webfold-view's executor be read before the integration shape is decided?
6. Vendor the crates, depend on them, or reimplement only the contract?
7. Where does the live suite run in CI (a container with a desktop session)?
8. Is MIT-licensed code acceptable alongside webfold's Apache-2.0 license?
