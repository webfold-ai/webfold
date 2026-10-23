# Operating the Computer gateway

## Running

```sh
cargo build --release -p computer-gateway        # builds computer-gateway and computer-probe
computer-gateway --config /etc/computer-gateway.json
computer-gateway --print-default-config          # a starting point
```

Needs, on the host: `Xvfb` (default `/usr/bin/Xvfb`), a writable `session_dir` on a filesystem with
unix-socket and `0700` support, and for confinement a kernel with Landlock (Linux 5.13+, enabled at
boot; the status endpoint reports what the kernel really gave). The gateway runs as an unprivileged
user. It listens on loopback by default; put the platform proxy in front.

**The proxy contract.** The gateway trusts the tenant header and `X-Forwarded-For` **only** from the
addresses in `trusted_proxies`. The proxy must authenticate the user, set the tenant header
(overwriting any client value), append the client address to `X-Forwarded-For`, terminate TLS, pass
WebSocket upgrades unchanged (including `Origin` and `Sec-WebSocket-Protocol`), and decide which
users may mint which scope of token. The gateway never authenticates a human; it authorises
capability tokens.

On start it removes sessions left by a previous gateway that died (`reap_stale`: pid and start time
must both match before anything is signalled). On `SIGINT` it stops accepting and closes every
Computer.

## Configuration (JSON; every field optional; unknown fields are rejected)

| field | default | meaning |
|---|---|---|
| `listen` | `127.0.0.1:8099` | bind address |
| `session_dir` | `/var/lib/computer-gateway/sessions` | per-Computer directories (created `0700`; refused if group/other accessible or not owned by the gateway user) |
| `xvfb` | `/usr/bin/Xvfb` | Xvfb binary |
| `trusted_proxies` | loopback | peers whose tenant header and `X-Forwarded-For` are believed (must not be empty) |
| `tenant_header` | `x-ptyktos-tenant` | header the proxy sets |
| `allowed_origins` | `[]` | exact origins allowed to open a stream; empty means no browser can; no wildcards |
| `allow_missing_origin` | `false` | accept a stream upgrade with no Origin (non-browser clients) |
| `max_body_bytes` | 16384 | request body limit (max 1 MiB) |
| `max_ws_frame_bytes` / `max_ws_message_bytes` | 65536 / 262144 | WebSocket limits |
| `max_streams_per_computer` / `_per_tenant` / `_total` | 4 / 8 / 128 | concurrent streams |
| `max_connections` / `max_connections_per_ip` | 1024 / 64 | TCP connections |
| `rate_requests` | 30/s burst 60 | per client address, ordinary requests |
| `rate_upgrades` | 2/s burst 10 | per client address, stream upgrade attempts |
| `rate_input` | 600/s burst 300 | per stream, key and pointer events (excess dropped) |
| `header_read_timeout_ms` | 10000 | slowloris guard |
| `body_read_timeout_ms` | 5000 | body must arrive within this |
| `stream_idle_timeout_ms` | 60000 | a stream silent for this long (pongs count) is closed |
| `ping_interval_ms` | 15000 | WebSocket ping |
| `reauth_interval_ms` | 1000 | how often an open stream re-checks its token and the Computer (max 5000) |
| `max_token_ttl_secs` | 3600 | longest token lifetime; requests are clamped |
| `max_computers`, `max_computers_per_tenant` | 32, 4 | admission |
| `landlock` | `best_effort` | `off`, `best_effort`, `required` (refuse to start a workload without full enforcement) |
| `max_fps` | 30 | update ceiling per stream |
| `workloads` | `{}` | named presets: `{"name": {"program": "/abs/path", "args": [], "env": {}}}`; the only programs an API caller can start |

Per-Computer defaults (in `ComputerSpec`, overridable in the create body within bounds): 1280x800,
`max_lifetime` 4 h (at most 24 h), `idle_timeout` 30 min, takeover idle timeout 5 min, longest
takeover 30 min, workload limits: 1 h CPU, 4 GiB address space, 1024 files, 512 processes, 1 GiB per file.

## Metrics (`GET /metrics`, trusted peers only)

Counters (`computer_gateway_*_total`): `requests`, `rate_limited`, `unauthorized`, `untrusted_peer`,
`not_found`, `computers_created`, `computers_destroyed`, `takeovers`, `handbacks`, `streams_opened`,
`streams_rejected_origin`, `streams_rejected_auth`, `streams_rejected_limit`,
`streams_closed_revoked`, `streams_closed_idle`, `input_rate_dropped`, `ws_protocol_violations`.
Gauges: `computers_live`, `streams_open`, and (summed over live Computers) `human_input_accepted`,
`human_input_refused`, `view_input_dropped`, `agent_actions_accepted`, `agent_actions_refused`.
No label carries a token, tenant text or address. A rising `unauthorized` or `rate_limited` is
probing; a rising `streams_closed_revoked` is normal expiry; `human_input_refused` growing while a
human is "stuck" means they never took over, or lost control.

## Runbook

* **A Computer is misbehaving**: `POST …/suspend` with an operator token freezes all input (nobody can
  inject); `POST …/revoke` removes a human holder; `DELETE /v1/computers/{id}` kills it.
* **A token leaked**: it expires within `max_token_ttl_secs`; revoking by id is available in-process
  (`Computer::revoke_token`); an HTTP revoke endpoint is not built yet. Closing the Computer revokes all.
* **Read the audit trail**: `GET …/audit` (operator). Verify with `computer_takeover::verify_chain(context, events)`
  and compare the head with one you stored earlier; without a stored head, tail truncation is invisible.
* **Landlock reported `unavailable`**: the workload runs without filesystem confinement. Use `required` to
  refuse instead. Check `cat /sys/kernel/security/lsm` for `landlock`.
* **Stale files after a crash**: restart the gateway (`reap_stale`), or remove `session_dir/<id>` after
  killing the pids in its `pids` file. X sockets are `/tmp/.X11-unix/X<n>`, lock files `/tmp/.X<n>-lock`.
* **Display numbers** are drawn from 1000-59000 (client libraries overflow above 59535).

## Sizing (measured, debug build, 4 vCPU sandbox VM; release will be faster)

| measurement | result |
|---|---|
| input to visible pixels (key at the human's WebSocket → viewer's pixels), loopback, 640x480 | median 36 ms, max 46 ms (n = 20) |
| token revoked → open stream closed | 0.94 s (default 1 s interval) |
| token expiry → stream closed | 55 ms after expiry |
| full-frame 640x480, back to back, Raw | 11.9 frames/s |
| full-frame 640x480, back to back, ZRLE | 24.5 frames/s |
| 5000 pointer events flooded at one stream | 54 injected, 4946 dropped, stream stayed up |

Each stream costs one X connection for frames (with DAMAGE), one tokio task pair and a 256 KiB pipe;
the Computer shares one injector connection. Memory per stream is dominated by the shadow
framebuffer (width × height × 4). These are single-run numbers on a shared VM, not a benchmark.
