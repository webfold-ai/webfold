# bench/stealth/PROBES — how every number in SURFACES.md / RESULTS.md was produced

Every script here either gets a real answer from a real running engine, or
the corresponding result file/row in `../RESULTS.md` says BLOCKED/UNMEASURED
with the exact reason. Nothing is faked.

During this investigation this directory was repeatedly overwritten by a
concurrent process working the same non-isolated checkout (see the
operational note at the end of `../RESULTS.md`) — some bench/scripts/results
described in earlier drafts of this README no longer exist on disk. What
follows describes what this session itself verified is present and correct
as of the final commit.

## Reproducing the headline results

```sh
# webfold's own CDP server, stealth on
webfold headless serve 9222 --stealth &

# real Chromium reference baseline
chromium --headless=new --remote-debugging-port=9333 --no-sandbox --disable-gpu about:blank &
WS=$(curl -s http://127.0.0.1:9333/json/version | python3 -c "import sys,json;print(json.load(sys.stdin)['webSocketDebuggerUrl'])")

# generic CDP client: Target.createTarget -> attachToTarget -> Runtime.evaluate
# against either endpoint above, evaluate a fingerprint-relevant JS battery

# the exact SyntaxError in webfold's own generated stealth script:
node --check navigator_spoof_only.js
# where navigator_spoof_only.js contains exactly the literal from stealth.rs:204-211

# TLS ClientHello capture: bind a raw TCP listener, read the first TLS
# record off the wire before any handshake completes, parse cipher
# suites/extensions/curves/point-formats by hand, strip GREASE, compute JA3.
# Point curl at it:
curl -sk --max-time 3 https://127.0.0.1:<listener-port>/

# the literal, as-implemented webfold TlsProfile::chrome_145().curl_args() invocation:
curl -sk --ciphers="TLS_AES_128_GCM_SHA256:TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES256-GCM-SHA384:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-CHACHA20-POLY1305:ECDHE-RSA-CHACHA20-POLY1305:ECDHE-RSA-AES128-SHA:ECDHE-RSA-AES256-SHA:AES128-GCM-SHA256:AES256-GCM-SHA384:AES128-SHA:AES256-SHA" \
  --curves="X25519:secp256r1:secp384r1" https://target/
# -> curl: option --ciphers=...: is unknown   (reproduced three times this session)
```

## Lightpanda

A prebuilt `1.0.0-nightly.9909+f086b75d5` nightly binary was downloaded and
run locally (`lightpanda serve --host 127.0.0.1 --port <port>`) rather than
building from source (`zig` 0.15.2 not installed — see `RESULTS.md`'s
BLOCKED table). Download:

```sh
curl -L -o bin/lightpanda \
  https://github.com/lightpanda-io/browser/releases/download/nightly/lightpanda-x86_64-linux
chmod +x bin/lightpanda
```

The binary itself is **not committed** (178MB; `bin/` is gitignored at the
repo root). `lightpanda help serve` documents a CLI-enforced
anti-impersonation policy on `--user-agent` ("Must not impersonate other
browsers; any value containing 'Mozilla' is forbidden") — live-verified
this session.

## What's NOT here

- **HTTP/2 pseudo-header order** — would need a TLS-terminating h2 server
  with a trusted cert. Not attempted; UNMEASURED, not faked.
- **Obscura** — not checked out as a running binary in this environment;
  its stealth surface in `SURFACES.md` is characterized from
  `obscura-benchmark`'s own `stealth-bench/run.py` source, not live-probed.
- **webfold's no-proxy (rustls) TLS ClientHello** — would require compiling
  the `webfold`/`transport` crates from source just to issue one request;
  judged out of scope this pass (the claim it settles — that this path
  never calls `TlsProfile` at all — is already established by source
  trace, `headless.rs:453-479`).
- A `.chrome-profile/` Chrome user-data-dir was created and deleted during
  this investigation (browser cache/component-updater scratch, not
  evidence) — don't commit anything like it if you rerun
  `chromium --user-data-dir=...` locally.
