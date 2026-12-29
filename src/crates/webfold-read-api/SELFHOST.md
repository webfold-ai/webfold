# Webfold native private homepage read API

Real URL input, actual `webfold-core::fetch::native::NativeFetcher::acquire` and `to_blocks/render`, and Servelet HTTP/1.1. No HTML-paste or stored sample response API. This is a bounded **stateless private read**, not the full SEO audit, browser render, crawl, search, or public unrestricted service. It never runs the full `seo-audit`, active API/security probes, JavaScript, arbitrary linked URLs, external paid engines, customer DB writes or billing. No authorization or cookies are forwarded to the requested site. The separate existing Webfold search/data-plane binary remains the iotaDB-backed `/v1/search`; this does not replace it. The existing webfold-audit hero `REVIEWED_RELEASE=false` gate is unaffected.

## Native local service

From this directory on a build host with Rust 1.97 (qualified) and system C toolchain:

```
cargo fetch --locked
cargo test --locked --offline
cargo build --release --locked --offline
```

Run as a non-root dedicated service user. Supply a distinct generated 32–256 printable ASCII token through a restricted environment/secret file (never commit or put the secret in a shell history). Explicitly configure operator-authorized canonical HTTPS homepages, 1–16 exact hosts; no wildcard, no query/custom port/IP literal/private hostname. This is a private selfhost admission authority, not a claim that any supplied URL is owned by anyone. For one's own site only, example configuration keys:

```
WEBFOLD_NATIVE_READ_MODE=operator-exact-homepage
WEBFOLD_NATIVE_READ_TARGETS=["https://your-authorized-domain.com/"]
WEBFOLD_NATIVE_READ_PORT=8789
WEBFOLD_NATIVE_READ_TOKEN=<generated dedicated secret from protected store>
```

`target/release/webfold-read-api` refuses startup without mode/token/targets and binds only 127.0.0.1. Authenticated `GET /ready` means configured, not a successful live target scan. `POST /v1/web/scrape` JSON `{"url":"https://your-authorized-domain.com/"}` with `Authorization: Bearer <dedicated token>` returns inert JSON with exact URL/source, raw source SHA256/bytes, status, source-derived Markdown, block count, one streamed acquisition, no redirects/access to linked pages, explicit `full_audit/browser_render=not_executed`, `billing_status=not_committed`. Content may be empty (observed=false), not an assertion about rendered website contents. On unknown target returns403, auth401, malformed400, busy429, unconfirmed native acquisition502. No invented score. Caller URL may omit the trailing slash and is canonicalized; approved configuration requires canonical URLs. Only UTF-8 HTML accepted without lossy decoding; unsupported or non-2xx responses refuse.

The admission allows one active child and at most six requests/minute and forty/hour per process. Do not scale replicas without a durable shared admission authority. Each peer request wire is bounded to 2KiB body, 8KiB headers, 32 headers, 1KiB request line and 5s read; at most16 connections, 24s outer connection lifespan. Child receives only canonical URL and LANG, no credential/proxy environment; 16s outer child deadline including DNS, 12s native acquisition, 512KiB raw source, 256KiB output Markdown, 512KiB serialized receipt. Native core checks all DNS results and dials the pinned verified address via corrected Transport v0.5.1 `7385a1622b5e619ff6d55961b738947fbd6e3f3e`; no redirects are followed. Separate egress network policy and isolated deployment verification are still necessary before any broader public release. A source-level test is not deployment or external network policy proof.

## Docker and Kubernetes

`Dockerfile` is source-only. Supply digest-pinned Rust build and glibc-compatible runtime images from your reviewed registry, e.g. `docker build --build-arg BUILD_IMAGE=<reviewed-rust-image@sha256:...> --build-arg RUNTIME_IMAGE=<reviewed-runtime-image@sha256:...> -t webfold-read-api:review .`. It uses actual locked Cargo build, no model weights. Runtime must supply CA roots and ordinary system resolver. Do not publish a registry image before qualification. Use read-only root fs, unprivileged user, no capabilities/no-new-privileges, a dedicated private network with enforcing egress policy (public HTTPS only, approved DNS; deny metadata, loopback-to-host, RFC1918, CGNAT, link-local, private IPv6, management/control plane). No host network or Docker socket. Provide secrets by protected environment file. Bind is always inner network-namespace loopback; do not map a public host port. A private tunnel/sidecar shares its network namespace and relays only to 127.0.0.1:8789. For local testing, use `docker exec` an operator-approved client inside that namespace or run the native host binary directly.

Kubernetes: a singleton Deployment with container image pinned by digest, `runAsNonRoot: true`, `runAsUser: 65532`, `allowPrivilegeEscalation: false`, `readOnlyRootFilesystem: true`, `capabilities.drop: [ALL]`, CPU/memory limits, protected Secret refs, no public Service/Ingress. A same-Pod private ingress/tunnel sidecar reaches loopback; operator-only `kubectl port-forward pod/... 8789:8789` for local qualification. Egress network policy must match the actual cluster DNS and CNI, deny metadata/private/control-plane address families regardless of DNS; verify real egress denials and DNS/TLS pin behavior on deployment infrastructure before allowing public targets. No universal `NetworkPolicy` manifest is claimed to enforce every CNI. Container and cluster deployment are not executed by this package's local tests.

## Private Cloudflare/Workerd relay

`relay/worker.mjs` is the fixed-origin relay; `relay/wrangler.example.jsonc` has no routes, preview URL or workers.dev and mode disabled. It authenticates a separate caller token and uses a separate private native origin token. Configure `WEBFOLD_READ_RELAY_MODE=operator-selfhost-v1`, protected `READ_CALLER_TOKEN` and `READ_ORIGIN_TOKEN` (MUST be different; latter exactly native token), either private binding `NATIVE_READ_SERVICE` (adapter for an operator-reviewed tunnel to native) OR `READ_NATIVE_ORIGIN` fixed canonical HTTPS origin (the trusted privately authenticated ingress). Never both; no caller authority over origin. Native request still checks configured target and credentials. Relay validates bounded exact native receipt, does not forward cookies, raw provider errors, redirects or a supplied target as the Relay's own fetch destination. No Cloudflare route deployed. Use a reviewed existing Webfold platform auth/entitlement boundary to authorize a tenant before handing the scoped relay token to a service-binding caller; do not expose native token or change Ory scopes. This selfhost token contract is explicit and currently independent of auth.webfold.ai, not proof of its live authentication integration. `node --test relay/worker.test.mjs` tests named synthetic binding and malformed receipts, not a live provider or native scan.

## Reproducibility

Webfold core exact source 986a2159075e1221196e589be979919063ecd6dd; Servelet exact 014381cab2ebe932e3d8fedc909d86e7615998e3; `Cargo.lock` pins the corrected Transport, existing Superdocuments and Wirefold/Apeiron dependencies. The isolated test fixture uses real native GET to operator-created loopback HTTP listener with test-only process DestinationPolicy; production URL parser rejects loopback and cannot widen that policy. Deterministic injected resolver tests exercise actual native mixed-address/rebinding gate without external sockets. These do not substitute for platform network-namespace or CNI acceptance.
