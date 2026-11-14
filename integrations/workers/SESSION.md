# Worker session lifecycle and DOM recording

`GET /session` with a WebSocket upgrade and the existing `x-webfold-key` creates one connection-owned
session. No native host binding, isolate-global session map, durable object or parallel recording store
is involved. Closing/disconnecting discards its document, recording state, timers and SDK listeners.
Every output carries a fresh `session` UUID; document epochs and recording sequences never wrap.

This is `webfold.session.v1`, not CDP. Deferred callbacks and `eval_js` run arbitrary lifted
JavaScript through the lifter/spectral-fold/substrate pipeline — the same statement discipline as
the native engine's `evaluate_once` (`var` binds locals that persist across entries within one
document epoch; mid-script control flow is a named refusal). DOM coverage is explicit:
`document.title`, `document.body.textContent`, and
`document.getElementById(<id>).textContent/.innerHTML` (get) / `.textContent` (set). Every other
DOM path — `document.cookie`, `querySelector`, method calls, `navigator.*` — is a named refusal,
never a placeholder. Timers can carry either a `set_text` payload or a full lifted script
(`schedule_js`). The DOM recording stream captures every one of these mutations.

## Durability (opt-in KV)

With an operator-provisioned `STORE` KV namespace binding, transport-level `checkpoint` and
`restore` messages persist and reload document snapshots:

```json
{"id":1,"op":"checkpoint","epoch":2,"key":"snap-1"}
{"id":2,"op":"restore","key":"snap-1"}
```

A checkpoint stores `{epoch, sequence, recording, html}`; restore advances the epoch exactly like
`Load`, so outstanding timers and commands stay stale. A missing binding or key is a named error,
never silent data loss. Only the latest snapshot is persisted — the recording stream itself is
not durably retained, and no cross-request session resurrection is claimed: checkpoints are
named, caller-visible documents, not hidden state.

## Protocol

Requests have an arbitrary request `id` plus a typed `command`; replies echo the id with `result` or
`error`. A successful mutation may additionally emit a recording event. For example:

```json
{"id":1,"command":{"op":"load","html":"<html><body><p>before</p></body></html>","recording":true}}
{"id":2,"command":{"op":"schedule","epoch":1,"node":2,"text":"after","delay_ms":100}}
{"id":3,"command":{"op":"cancel","epoch":1,"timer":1}}
{"id":4,"command":{"op":"set_text","epoch":1,"node":2,"text":"immediate"}}
{"id":5,"command":{"op":"recording","epoch":1,"enabled":false}}
{"id":6,"command":{"op":"snapshot"}}
{"id":7,"command":{"op":"close"}}
```

Element indices are those of the shared Webfold DOM builder. A valid load increments the epoch and
cancels all old timers. Stale epoch commands fail. Timers are consumed before mutation and fire at most
once. Cancel, close and navigation remove pending slots. Recording defaults off. Enabling recording
emits a new full snapshot, including edits made while recording was disabled.

Recording events have `event: "dom.snapshot"`, `session`, `epoch`, strictly increasing `sequence`,
`time_ms`, `cause`, and the actual `Document::serialize_html()` result. Timer events also include their
`timer` id. Replay of this full-snapshot format takes the last contiguous snapshot for that session;
clients decide where to persist the stream. This endpoint makes no durability claim and retains no
server-side history. Full snapshots deliberately avoid claiming a new incremental-delta codec.

## Bounds and expiry

- One document and 32 pending one-shot timers per connection; delay at most 10 seconds.
- 60-second absolute lifetime, 15-second idle deadline; input at/after expiry cannot revive it.
- 1,024 inbound commands and 4 MiB cumulative outbound data per session.
- 128 KiB inbound frame, 64 KiB HTML, 2,048 elements, 4,096-byte mutation text, 128 KiB serialized DOM.
- Worker clock samples are clamped against backwards movement. Worker `Delay` is cancelled on drop;
  no callback independently owns the document. No hibernation/reconnect persistence is claimed.
- SDK/platform inbound queueing, isolate CPU/memory limits and network backpressure are outside the
  scalar proofs; these are bounds on this adapter's admitted processing/output, not a proved RSS cap.

## Verification

```
cargo test --lib --locked
cargo clippy --lib --target wasm32-unknown-unknown --no-deps -- -D warnings
worker-build --release
npm run test:session
python3 controls.py
python3 ../../proof/workers/check.py --check
python3 ../../proof/workers/check.py --control
```

`session-smoke.mjs` runs the actual WASM in workerd with no host binding. It verifies firing once,
cancellation, navigation invalidation, stale commands, two-session isolation, recording pause/resume,
contiguous replay matching the live DOM, close cancellation and actual idle expiry.

The proof pipeline extracts the executing `src/acquisition/session.rs` through Charon and Aeneas.
Five scalar kernels and 18 required contracts compile in Lean. The audit checks 66 source declarations,
including the shared Constructive carrier, with empty transitive axiom sets. See `proof/workers/README.md`
for the exact model boundary. The fresh-regeneration check and compiling negative controls are wired
into the existing repository check/control commands. This scoped verification does not mean the entire
repository gate, production deployment or full browser interpreter has been verified.
