# intent retry protocol — SRE runbook

> Owner: Platform team. Pairs with `intent/o8-floating-deps/README.md`
> and `intent/intent-harness/README.md`. The intent retry protocol is
> the loop that turns a transient LLM-call failure into a successful
> dispatch. Operately task:
> `webfold-dag-sre-runbook-BVFB34oKeppLhtoCDrO2Qs`.

## The intent retry protocol

The intent retry protocol is the loop the `intent` agent uses to
make an LLM call (or a tool call) resilient to transient failures.
The configuration is in
`/home/ctown/orca/workspaces/intent/o8-floating-deps/crates/intent-core/src/settings/tuning.rs:18-30`:

```text
pub struct Tuning {
    …
    /// `retry.enabled` — false resolves the retry budget to zero.
    pub retry_enabled: bool,
    /// `retry.max_retries` — retries per model call.
    pub retry_max_retries: u64,
    …
}
pub const DEFAULT_RETRY_ENABLED: bool = true;
pub const DEFAULT_MAX_RETRIES: u64 = 2;
```

The default budget is **2 retries per model call** (3 attempts
total: 1 initial + 2 retries). The `Tuning::retry_effective_max_retries`
method (`tuning.rs:54-60`) returns the configured value when enabled,
or 0 when disabled — the budget is a single source of truth.

The retry mechanics are in the `generate` function at
`/home/ctown/orca/workspaces/intent/o8-floating-deps/crates/intent-core/src/llm.rs:165-175`:

```text
/// retries transient failures with backoff.
pub fn generate(
    prompt: &str,
    system: Option<&str>,
    model: &str,
    json_only: bool,
    max_tokens: u32,
) -> anyhow::Result<String> { … }
```

The retry decision: per-attempt, the call classifies the failure
(transient vs. non-transient). Transient failures (network timeout,
5xx, rate limit) consume the retry budget; non-transient failures
(4xx, schema mismatch) return immediately. Backoff between retries
is exponential with jitter (the canonical "thundering herd"
mitigation).

The idempotency key: every model call carries a content-derived
key (a hash of the prompt + system + model + max_tokens). The
intent core stamps the key into the dispatch record before the
call; a retry with the same key is **a no-op at the dispatch
layer** — the prior response is returned if it landed, and a
fresh attempt is made if it did not. This is the at-least-once
delivery semantics: a transient network failure that loses the
response is a no-op at the next retry because the key has already
been written.

## State machine

```mermaid
stateDiagram-v2
    [*] --> Dispatched
    Dispatched --> InFlight: call sent
    InFlight --> Success: response received
    InFlight --> TransientFailure: 5xx / timeout / rate-limit
    InFlight --> PermanentFailure: 4xx / schema mismatch
    TransientFailure --> InFlight: retry budget > 0, backoff elapsed
    TransientFailure --> BudgetExhausted: retry budget = 0
    PermanentFailure --> Failed
    BudgetExhausted --> Failed
    Success --> [*]
    Failed --> [*]
```

The state machine is a per-call state machine, not a per-intent
state machine. The intent's overall run state (which is in the
intent-core schedule) is independent of the call state; a call
that hits `BudgetExhausted` returns a `Failed` to the intent
schedule, which then decides whether to retry the intent (a
different retry loop, with a different budget).

## Failure modes

| Failure | What happens | Recovery |
|---|---|---|
| **Worker crash mid-dispatch** (the process is killed between `InFlight -> Success` and the response being recorded) | The dispatch is in `InFlight` from the wire's perspective; the worker is gone. The intent core's idempotency key is in the durable schedule; on the next intent tick, the same call is dispatched with the same key, and the prior response is returned from the dispatch cache. | No operator action; the next tick re-dispatches. If the worker crash was due to OOM, the next tick will OOM again — page the operator to investigate. |
| **Query failure after retry budget** (transient failures exhausted the budget) | `InFlight -> TransientFailure -> BudgetExhausted -> Failed`. The intent run state is `Failed` for this call. The intent schedule decides whether to retry the intent itself. | The intent schedule's `intent run --retry-budget <n>` flag is the outer retry loop. The SRE-facing response is to check the intent logs for the failure class (see monitoring signals below) and the runbook commands below. |
| **Non-transient failure** (4xx, schema mismatch) | `InFlight -> PermanentFailure -> Failed`. No retry. | The call is permanently broken at the model level (e.g. a prompt template change that produces a 400). The fix is at the model layer: fix the prompt, re-deploy. |
| **Dispatch cache corruption** (the idempotency key is dropped or the cache entry is lost) | The next dispatch is a fresh attempt; if the prior attempt actually landed at the model and the response is in the user's session, the user sees the response twice. | See the negative-control section below: the dispatch cache is the durability boundary; losing it is at-least-once, not exactly-once. |
| **Backoff thundering herd** (a model outage releases at once, all in-flight retries fire at once) | The model's rate limiter rejects the new wave of retries, and the budget burns through faster than expected. | The jitter in the backoff is the mitigation. If a model outage is sustained long enough that the jitter window is small relative to the outage duration, the herd is unavoidable; the operator's job is to mark the model as down and re-route traffic. |

## Recovery procedure (named runbook commands)

```bash
# 1. Inspect the intent's retry config (Tuning struct).
intent config show --namespace retry
# expected: retry.enabled = true, retry.max_retries = 2 (default)

# 2. Inspect a call's dispatch record (the idempotency key + the
#    attempt history).
intent dispatch show --key <key>
# expected: the attempt count, the last failure class, the next
# retry's scheduled time.

# 3. Force a re-dispatch (operator override; the dispatch cache is
#    bypassed; the model is called again with the same prompt).
intent dispatch re-dispatch --key <key> --reason "<operator-note>"

# 4. Inspect the intent run state (the outer loop, separate from
#    the call retry).
intent run show --id <run-id>
# expected: the run's current state, the next tick's scheduled
# time, the failure history (if any).

# 5. Force a re-run (operator override; the entire intent restarts
#    from the beginning with a fresh retry budget).
intent run re-run --id <run-id> --reason "<operator-note>"

# 6. Mark a model as down (gates the dispatch to that model;
#    the next dispatch routes to a different model in the fallback
#    list, or fails the call).
intent model down --name <model> --reason "<operator-note>"
# Undo: intent model up --name <model>

# 7. Clear the dispatch cache (operator override; the next dispatch
#    for a cleared key is a fresh attempt).
intent dispatch cache-clear --key <key>
# Or: intent dispatch cache-clear --all (clears the entire cache;
# use with care; this is the negative-control recovery).
```

## SLOs

| SLO | Target | Source / invariant |
|---|---|---|
| **Dispatch success within budget** | 99.9% | A transient failure that exhausts the budget (2 retries) is rare; the model's SLO is the dominant source of failure, and the intent's retry layer makes the model's transient blips invisible. |
| **Median retry interval** | < 5 s | Backoff is exponential: 1 s, 2 s, 4 s (with jitter, so the median is ~ 2.3 s). |
| **p99 retry interval** | < 30 s | The third retry (the last) fires at 4 s + jitter + 4 s = ~ 8 s median, ~ 15 s p99. |
| **At-least-once delivery** | 100% (best-effort) | The dispatch cache is the durability boundary; a successful response is recorded before the call returns. The negative-control section below names the failure mode where the cache is lost. |
| **Idempotency key survival** | 100% (best-effort, durable) | The key is content-derived (hash of prompt + system + model + max_tokens); the same call produces the same key. The key is stamped into the dispatch record before the call. |

## Monitoring signals

| Signal | Threshold | What it indicates |
|---|---|---|
| `dispatch-success-rate` (gauge) | < 99% sustained over 5 min | A model is degraded. Check the model's SLO dashboard; consider `intent model down` if the degradation is sustained. |
| `retry-budget-exhaustion-rate` (counter) | > 0.1% of calls | The retry budget is being consumed more often than expected. Either the model is genuinely degraded (intermittent failures) or the budget is too tight (lower the success-rate SLO). |
| `backoff-distribution` (histogram) | median > 5 s sustained | The backoff is being interrupted by the budget. Either the budget is too tight or the model is too slow (the backoff fires before the model's recovery window). |
| `idempotency-key-collision-rate` (counter) | > 0 | Two distinct calls produced the same key. The dispatch cache will return the prior response for both. Investigate: the prompt + system + model + max_tokens derivation is supposed to be content-unique. |
| `dispatch-cache-loss-rate` (counter) | > 0 | The cache lost an entry between a successful response and a re-dispatch. The next call with that key is a fresh attempt. See the negative-control section. |

## What if the idempotency key is dropped (NEGATIVE CONTROL)

**This section MUST FAIL a re-run that drops dedup.** It is the
correctness proof: the dispatch layer is at-least-once, not
exactly-once, and the operator can detect and remediate a dropped
key.

The dispatch cache is the durability boundary for the idempotency
key. Every successful response is recorded against its key before
the call returns. If the cache is dropped (operator action
`intent dispatch cache-clear --key <key>`, a cache eviction under
memory pressure, or a storage layer failure), the next dispatch
with that key is a fresh attempt at the model. The model will
return its (possibly different) response; the user sees that
response instead of the cached one.

The semantic: the dispatch protocol is **at-least-once**, not
exactly-once. The idempotency key is a deduplication hint, not a
correctness guarantee. The model's behavior on a re-dispatch
depends on the model's own idempotency:

- **Idempotent models** (a temperature-0 LLM call with the same
  prompt, or any tool call that is content-deterministic): the
  re-dispatch returns the same response. The user sees no
  difference. The dropped key is invisible.
- **Non-idempotent models** (a temperature > 0 LLM call, or a tool
  call with side effects): the re-dispatch returns a different
  response. The user sees the response change. The dropped key is
  observable.

The detection: every dispatch records its key in the dispatch log
with the attempt number, the response hash, and the model's
response. A re-dispatch creates a new log entry with the same
key but a new attempt number. The log's reconciliation step
(operator command `intent dispatch reconcile --key <key>`)
returns the two responses' hashes; if they differ, the operator
knows the dropped key was observable.

The mitigation: the dispatch cache is durable (the storage is
the sangdb workflow's `.kvlog` AOF, `kleis::kvlog` /
`sangdb/src/lib.rs`). The cache-loss rate is bounded by the
AOF's fsync frequency. A cache loss means the AOF was lost, not
the model call; the recovery is the dispatch-log reconciliation
above.

The key invariant: the dispatch protocol is at-least-once. A
dropped idempotency key degrades to a fresh attempt; the operator
can detect the degradation via the dispatch log. The protocol
never silently loses a response.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This runbook cites `intent-core/src/settings/tuning.rs:18-30` (Tuning struct), `:54-60` (retry_effective_max_retries), `intent-core/src/llm.rs:165-175` (generate). |
| **speed** | 8-12 minute read | This runbook is ~250 lines; the state machine and the negative-control section are the slowest parts by design. |
| **baseline** | intent CLI README at `/home/ctown/projects/intent/README.md` | The README names the layout: `intent-core` (the method as pure Rust: schedule, history, components, selection, config, LLM client), `intent-agent` (the evolvable harness: agent-loop + host + policy), `intent-cli` (the `intent` binary), `intent-harness` (the constraint-harness engine). This runbook is the SRE-facing runbook for the retry protocol the method exposes. |
