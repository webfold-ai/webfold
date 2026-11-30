# Input to pixels: where the time went, and what was cut

This is the account of the interactive path of a Computer: an input event (a person's key at the
viewer, or an agent's XTEST) until the viewer holds the new pixels, and the frame throughput behind
it. Everything here was measured with the harness in `src/crates/computer-gateway/tests/latency.rs`;
the numbers are real runs on a shared 4 vCPU sandbox VM that other builds were using (load average
5 to 9 during the runs). An idle machine is faster. Where a number is a guess it says so.

## Method

`tests/latency.rs` starts a real gateway on loopback, a real Xvfb, a real X11 client as the workload
(`computer-probe`, which repaints a 300x200 window on a key press) and WebSocket clients speaking RFB.

* A sample is one input (or one X draw) that changes one thing on screen; the clock runs from the
  moment the client hands it to the network until the viewer's decoded framebuffer shows the new
  pixel. The viewer keeps one incremental request outstanding at all times, as noVNC does.
* The gap between samples is varied (xorshift, identical every run): 40 to 90 ms for "a person
  typing", 0 to 4 ms for "faster than the frame cap".
* Hop times come from timestamps left by `computer_display::trace::mark` in the gateway, the RFB server
  and the test client. The marks exist only with the `hop-trace` cargo feature (enabled for the
  gateway's tests; production builds compile them to nothing). Early hops take the first mark after
  the previous one, late hops the last mark before the pixels became visible; offsets are clamped to
  be monotonic.
* n is 200 (60 for the guards), percentiles are nearest-rank. Every table prints the build profile and
  the load average at its start.
* CPU per frame is the process CPU time from `/proc` (10 ms ticks) over a 3 s run divided by frames;
  the throughput client only frames the stream and does not decode, so the gateway column is the
  server; Xvfb is measured separately; the test's own drawer thread is excluded.

Run:

```text
cargo test --release -p computer-gateway --test latency -- --include-ignored --nocapture --test-threads=1
```

(`LATENCY_SAMPLES` changes n; without `--include-ignored` only the two guards run.)

## Where the 36 ms went

The earlier measurement (median 36 ms, back to back) was not compute. In a release build the whole
chain of capture, diff, encode, write and decode for a 300x200 repaint is about 1.5 ms. The time was the
connection **polling**: while a viewer waited for a change, the server probed the X connection once per
frame interval (33 ms at the default 30 fps, and each probe restarted the interval), so a change was
shown after a delay uniform between 0 and 33 ms, plus 2 ms ticks and a thread hand-off per probe.
Before (release, a person typing, hop medians in ms): damage read 19.5 (the polling wait), capture
0.28, diff 0.20, encode 0.49, the rest under 0.3.

## What was cut

| change | where | effect |
|---|---|---|
| The RFB task waits on the X connection's socket (`FrameSource::wake_fd`, a duplicate descriptor registered with the runtime) instead of polling; damage is read inline when it fires | `computer-display/src/server.rs`, `computer-display::x11/src/{connect,frames}.rs` | removes the 0 to 33 ms polling wait and the idle polling (idle viewer CPU about 10 → under 3 ms/s) |
| The frame cap is a token bucket: `max_fps` sustained, `burst` (default 3) updates back to back after a quiet moment | `computer-display/src/pace.rs` | an isolated change is never delayed by the previous update's interval; sustained rate still bounded by `max_fps` (tested) |
| Damage, capture, diff and encode are one blocking step on a worker thread; the connection task keeps reading and applying input and writing the previous message (split read and write halves) | `server.rs` | input is applied while a large update is built or stuck in a slow write (tested with a client that does not read) |
| Damage kept as up to 16 disjoint rectangles (not one bounding box); all `GetImage`/`ShmGetImage` requests sent before the first reply is read | `region.rs`, `frames.rs` | a cursor and a clock in opposite corners no longer capture the screen between them |
| MIT-SHM capture through a `memfd` passed with `ShmAttachFd` (`ShmPolicy::{Auto, Off, Required}`, `X11Frames::capture_mode()`), `pread` out of the segment, plain `GetImage` as the fallback | `computer-display::x11/src/frames.rs` | capture cost, release: 16x16 12 → 9 µs, 300x200 72 → 35 µs, 640x480 567 → 283 µs (median per call) |
| Tile diff compares eight bytes at a time ignoring the pad byte, stops at a tile's first differing row, copies changed rows with plain copies | `computer-display/src/diff.rs` | diff hop 0.20 → 0.12 ms for the repaint |
| ZRLE tiles encoded without allocating, one pass for the palette and one for run sizes, straight out of the capture buffer (no per-rectangle copy); output byte-identical to the original encoder (kept as a test oracle) | `zrle.rs`, `zrle_reference.rs` | encode hop 0.49 → 0.12 ms for the repaint |
| Adaptive encoding: once large writes show the link to be fast (≥ 100 MB/s, from how long the writes took), rectangles of at least 16 K pixels whose neighbouring pixels almost never match (noise, photos, video) go Raw instead of ZRLE; compressible content and slow links stay ZRLE | `server.rs` (`Link`, `looks_incompressible`) | ZRLE of noise: 17.2 → 4.9 ms CPU per frame |
| Bridge reads up to 128 KiB per pass (was 32 KiB) | `computer-gateway/src/stream.rs` | fewer WebSocket messages for large updates |

`TCP_NODELAY` was already set on every accepted socket (`server.rs`, `set_nodelay(true)`), and
`tokio-tungstenite`/axum flush each message; the harness's own client sets it too.

## What was measured and left alone

* **Pointer-move coalescing.** Not done. One pointer event costs 8 to 12 µs through the whole gate
  (parse, rate limit, takeover check, audit counters, XTEST), so a backlog is not where latency
  hides. And the gate rate-limits, counts and audits every event, a refused one included; collapsing
  events before it would change those counts. Every key and pointer event reaches the sink, in order.
* **XTEST flush batching.** `XTestFakeInput` is not a round trip; the cost is one `write(2)` of a few
  dozen bytes per event, inside those 8 to 12 µs. Batching would need the gate to hold events, which
  would change the per-event authorisation it performs; not done.
* **Security checks.** None were removed or weakened. The takeover check, the input rate limit, the
  token re-check and the audit counters run exactly as before; the new code changes only when and on
  which thread frames are built.

## Per-hop floor now

Release, a person typing (40 to 90 ms apart), key at the human's WebSocket, hop medians in ms:

| hop | before | now |
|---|---|---|
| gateway receives the WebSocket message | 0.16 | 0.11 |
| RFB task reads it | 0.014 | 0.014 |
| XTEST written to X (gate + injection) | 0.05 | 0.17 (noisy; 0.05 in lower-load runs) |
| X server + workload repaint until the frame task is woken | (inside the polling wait) | 0.34 |
| damage read | 19.45 (the polling wait) | 0.02 |
| worker thread starts the step | n/a | 0.06 |
| damaged pixels captured | 0.28 | 0.35 (GetImage → MIT-SHM; load-dependent) |
| tiles diffed | 0.20 | 0.12 |
| rectangles encoded | 0.49 | 0.12 |
| update written to the stream | 0.003 | 0.05 |
| bridge hands it to the WebSocket | 0.08 | 0.04 |
| client receives | 0.05 | 0.02 |
| client decodes (the test client, not the product) | 0.22 | 0.36 |
| **end to end, median / p90 / p99 / max** | **21.0 / 33.3 / 36.5 / 37.0** | **2.3 / 4.0 / 6.8 / 7.6** |

What still bounds it: the X server and the workload's own repaint (0.2 to 0.6 ms, the workload's
choice), one thread hand-off (about 0.06 ms) and one capture round trip (0.03 to 0.35 ms), the
encode/diff of the damaged tiles, and the WebSocket hops. About 1 ms of the 2.3 ms is the test
client's own decode and the machine's load. Other release runs of the same code at other loads gave medians between 1.5 and 2.3 ms. Keys faster than the frame cap (0 to 4 ms apart) are held to the cap on purpose:
median 29.9 ms, the sustained `max_fps` of 30 (raise `max_fps` to trade CPU for smoothness).

Other paths (release, n = 200, median / p99 in ms): X client draws 16x16 0.54 / 24.8 (p90 1.6; the
tail is the loaded machine), draws 300x200 1.5 / 6.7, agent XTEST key 2.0 / 11.3, human key with Raw
3.0 / 10.2.

## Throughput and CPU per frame (640x480, `max_fps` 1000, release)

| case | frames/s | gateway CPU per frame | Xvfb CPU per frame | bytes per frame |
|---|---|---|---|---|
| Raw, solid, forced full requests | 210 | 3.8 ms | 0.45 ms | 1200 KiB |
| ZRLE, solid, forced full requests | 557 | 1.5 ms | 0.28 ms | 0.2 KiB |
| Raw, noise, forced full requests | 146 | 4.6 ms | 0.48 ms | 1200 KiB |
| ZRLE offered, noise, forced full requests | 154 | 4.9 ms | 0.52 ms | 1200 KiB (sent Raw: fast link) |
| ZRLE, whole screen repainted continuously, solid | 62 | 3.7 ms | 8.8 ms | 0.2 KiB |
| ZRLE offered, whole screen repainted continuously, noise | 117 | 3.9 ms | 2.1 ms | 617 KiB |

Before (same harness, same machine class): Raw solid 223 / 5.0 ms, ZRLE solid 243 / 3.6 ms, Raw noise
219 / 5.0 ms, ZRLE noise 58 / 17.2 ms, repaint stream solid 106 / 5.2 ms, noise 62 / 13.6 ms. The noise
and ZRLE-solid rows improved; the Raw rows and the repaint-stream rows are within the run-to-run spread
of a loaded VM (the drawer and Xvfb compete with the gateway for the same four CPUs). At the default
`max_fps` of 30 none of these exceed 30 frames/s. Debug-build numbers (unoptimised, unrepresentative of
production, kept for comparison with the earlier builder's table): human key median 15 ms (before: 37),
16x16 draw 1.3 ms (before: 18.8), ZRLE solid full frames 18.5/s (before 19.8/s), ZRLE noise 13/s (before 4.3/s).

## Guards (what fails if this regresses)

* `computer-display/tests/serve.rs`: an isolated change is not delayed by the frame interval; the burst is
  bounded and the cap then applies; a source with a wake descriptor is not polled and is woken at once
  (`a_source_with_a_wake_fd_is_woken_not_polled`); input is applied while an update is stuck being
  written; noise goes Raw only on a fast link; the sustained cap (`frame_rate_is_capped`). These do
  not depend on the build profile or machine load.
* `computer-gateway/tests/latency.rs`, run with the normal suite: 60 typed keys with a median under
  40 ms and p99 under 400 ms, and 60 small draws with a median under 6 ms and p99 under 100 ms (debug
  build on a loaded VM passes; the old code showed 17 to 19 ms medians for the small draw and fails),
  plus the 5 frames/s cap check.
* Mutation checks done by hand: removing the token check in the pacer fails `frame_rate_is_capped` and
  the burst test; dropping key events fails the input tests; removing the pointer clamp fails the
  clamp test; never arming the wake descriptor fails the wake test.

## Shared memory and containers

The segment is a `memfd` (not `/dev/shm`, not SysV), handed to the X server over the X unix socket
with MIT-SHM 1.2 `ShmAttachFd`. It therefore works with a private `/dev/shm` and across IPC
namespaces, as long as the X socket is a real unix socket. A server without MIT-SHM 1.2 or one that
refuses the segment yields `CaptureMode::GetImage` under `Auto` and an error under `Required`;
`Off` never tries. In this sandbox's Xvfb it is `Shm`. Not tested here: the container tier with a
bind-mounted X socket (the OCI tier is another builder's lane); the argument above is why it should
work, and the fallback is the plain path.
