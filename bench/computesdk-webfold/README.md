# @computesdk/webfold

Single-file ComputeSDK `BrowserProvider` adapter for [webfold](https://github.com/webfold-ai/webfold). Spawns `webfold cdp $PORT` and exposes the resulting WebSocket endpoint as a ComputeSDK session, ready for the `computesdk/benchmarks` browser lane.

## Wire contract

Matches the shape every other provider in `computesdk/benchmarks/benchmarks/browser/providers.ts` exports:

```ts
import { webfold } from '@computesdk/webfold';

{
  name: 'webfold',
  requiredEnvVars: ['WEBFOLD_BIN'],
  createBrowserProvider: () => webfold({ binaryPath: process.env.WEBFOLD_BIN! }),
  sessionCreateOptions: { stealth: true },   // no residential proxy
}
```

The bench then calls `chromium.connectOverCDP(session.connectUrl)` against `ws://127.0.0.1:$PORT` and runs the standard create → connect → navigate → release lifecycle. `stealth: true` is the default; the kernel-aligned measurement dimensions (egress, headful, web bot auth, etc.) come from the R-1/R-2 work in the webfold repo, not from this adapter.

## Install / test

```sh
npm install
npm test
```

The test uses a fake "webfold" binary (a shell script that sleeps) to exercise the spawn/destroy path without requiring a real webfold build in the test environment. The test asserts:

- `session.create` returns a `sessionId` and a `connectUrl` matching `ws://127.0.0.1:$PORT`
- `session.destroy` kills the subprocess and is idempotent
- Two `session.create` calls get distinct ports

## What this adapter does NOT do

- No residential proxy routing — the `proxies: false` default is the kernel-aligned answer to "without a residential proxy." Webfold's stealth substrate (the 13 `StealthFlag` patches, JA3 cipher profile, profile rotation) is the substitute, and the kernel-aligned measurement (R-7 in the webfold repo) is the honest report of how far that goes.
- No Web Bot Auth signing — webfold's pinned direct HTTP transport refuses a custom UA, and Web Bot Auth is a net negative on Cloudflare (per the kernel benchmark). Production deployments that need it wrap a custom `Probe` impl on the webfold side.
- No LLM-decision engine — the candidate set is enumerable (`StealthFlag × {0..7 rotation} × TlsProfile × IntentMode` = 30 candidates, single-variable-delta). A learned controller is the wrong primitive when the candidate set is bounded and the measurement loop is the truth.
