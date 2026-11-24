# Webfold robustness and CDP load harness

This suite drives only the real `webfold headless serve <port>` CDP WebSocket.
The Python server supplies deterministic loopback input pages; it is not a
Webfold replacement and its timing is never reported as Webfold timing.  Each
iteration uses `Target.createTarget`, `Page.navigate`, `Runtime.evaluate` of
`#marker`, and `Target.closeTarget` on the supplied Webfold binary.

## Run commands

`load/vendor/k6` is a task-local Grafana k6 v1.7.1 Linux binary, downloaded
from the official release and verified against its published checksum. It is
not committed, so a fresh clone must fetch it first, which needs network
access:

```bash
bash bench/competitive/robustness/load/bootstrap_k6.sh
```

Select an already-built real Webfold binary. This suite neither builds Webfold
nor starts a product stub. No Webfold binary is vendored in `webfold`;
build one from the sibling `webfold` repository (`cargo build --release`,
yielding `target/release/webfold`) and pass that path as `WEBFOLD_BIN`. The
scripts are committed mode 644, so invoke them through `bash`:

```bash
WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh smoke
WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh normal
WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh spike
WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh stability
WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh recovery
```

The configured workload for smoke, normal, spike, stability, and recovery is
respectively at most 30, 65, 50, 75, and 65 seconds. A full production soak is
separate and requires an explicit opt-in:

```bash
ALLOW_FULL_SOAK=1 WEBFOLD_BIN=/path/to/webfold/target/release/webfold bash bench/competitive/robustness/load/run.sh full-soak
```

## Fixture contract and failure thresholds

| Fixture | Observed fixture HTTP result | Expected CDP task result | Required assertion |
|---|---:|---|---|
| `/ok`, `/redirect`, `/slow`, `/malformed` | 200 | success | `#marker` exactly matches the case marker |
| `/rate429`, `/unavailable503` | 429, 503 | success | status and error-page marker both match |
| `/truncated` | 200 with false `Content-Length` | failure | CDP task reports an error; silent partial success fails |

Before every run, k6 declares these fatal thresholds: at least one completed
navigation; every task/content/status/error expectation true; p95 CDP operation
under 2.5 s; zero WebSocket and malformed-protocol errors; and zero dropped
iterations. The recovery profile repeats the task and p95 gates specifically on
its recovery phase.  The suite records task success and fixture HTTP status as
different metrics because Webfold intentionally permits 429/503 navigation
bodies to be inspected.

## Evidence and boundary

Runs write `results/<UTC>-<profile>/` with the command context, UTC, source
revision, binary SHA-256, k6 version, raw k6 events, checked summary, fixture
and CDP logs, final state, and one-second Webfold process-tree samples (RSS,
file descriptors, process count). Startup-blocked, signal-aborted, failed, and
completed outcomes remain distinct. Per-file and post-run checks cap result
artifacts at 100 MiB.

Webfold has a direct CDP WebSocket endpoint, not a stable HTTP extraction API;
CDP navigation does not return the final HTTP status. The fixture audit supplies
that independent status observation. These measurements therefore cover the
real CDP extraction path only and make no claim about an absent HTTP API or
unsupported rendering features.
