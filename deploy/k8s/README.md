# Kubernetes manifests: webfold flaresolverr-compatible service

Status: **unverified.** No manifest has been applied to a cluster. YAML structure was checked with
PyYAML only. `kubectl kustomize`, kubeconform and a real rollout were not run (no cluster and no
kubectl in the authoring environment).

## What runs

One binary: `flaresolverr` (`src/bin/flaresolverr.rs`, Cargo `[[bin]] name = "flaresolverr"`).

| Item | Value | Evidence |
|---|---|---|
| Listen address | `HOST` (default `127.0.0.1`; manifests set `0.0.0.0`) | `src/bin/flaresolverr.rs`, `listener_host` and `main` |
| API port | `PORT`, default `8191` | `src/bin/flaresolverr.rs`, `main` |
| API | `POST /v1` (JSON `cmd`: `request.get`, `sessions.create`, and others) | `src/bin/flaresolverr.rs`, `handle_v1` route |
| Health | `GET /health` returns `OK` | `src/bin/flaresolverr.rs`, `route_sync(Method::GET, "/health", ...)` |
| Metrics (off) | `PROMETHEUS_ENABLED=true` starts `GET /metrics` on `PROMETHEUS_PORT`, default `8192`, same host | `src/bin/flaresolverr.rs`, `main` |
| Startup self-check (off) | `TEST_URL` makes one outbound request before serving | `src/bin/flaresolverr.rs`, `startup_self_check` |
| Outbound | HTTPS to target sites; `curl` shell-out only when a proxy is configured | `src/headless.rs`, `src/fetch.rs` |

The binary does not start a browser. The engine is native (`src/engine.rs`, `src/headless.rs`).

Not deployed here, and why:
- `webfold headless serve` (CDP WebSocket) binds `127.0.0.1` in code (`src/main.rs`, `headless` `serve`), so a Service cannot reach it without a source change. Out of scope.
- `webfold proxy` binds `127.0.0.1` in code (`src/main.rs`, `proxy`). Same reason.
- `webfold-mcp` (`src/bin/webfold_mcp.rs`) is a stdio JSON-RPC loop with no listener (`fn main` reads stdin). No Service.
- `webfold-scanner` (`src/bin/webfold_scanner.rs`) is a CLI with `fetch`, `scan` and `discover`. Run as a Job if needed.

## Layout

```
deploy/k8s/
  base/                 Namespace, ServiceAccount, ConfigMap, Deployment, Service,
                        NetworkPolicy (x3), PodDisruptionBudget, kustomization.yaml
  optional/hpa.yaml     HorizontalPodAutoscaler (needs metrics-server; not in base)
  overlays/example/     example overlay: image and replicas
  secret.example.yaml   Secret TEMPLATE, placeholder only, not in the kustomization
```

## Apply

Image: the base references `webfold-flaresolverr:0.1.0`. Build and push the image from
`deploy/docker/Dockerfile` first, then set the real registry in an overlay.

```sh
# Kustomize
kubectl apply -k deploy/k8s/overlays/example      # or deploy/k8s/base

# Optional secret (fill in outside the repo; do not commit)
kubectl apply -f <path-to-your-filled-secret.yaml>

# Optional autoscaling
kubectl apply -f deploy/k8s/optional/hpa.yaml
```

Label the namespaces that may call the API so the NetworkPolicy admits them:

```sh
kubectl label namespace <client-namespace> webfold.dev/ingress-client=true
```

## Security settings in the manifests

- Namespace uses Pod Security Admission `restricted`.
- ServiceAccount and pod: `automountServiceAccountToken: false`.
- Pod: `runAsNonRoot`, UID/GID `10001`, `seccompProfile: RuntimeDefault`.
- Container: `allowPrivilegeEscalation: false`, `readOnlyRootFilesystem: true`, `capabilities.drop: [ALL]`.
- Writable paths: one `emptyDir` at `/tmp` (512Mi limit). `TMPDIR=/tmp` is set in the ConfigMap.
- NetworkPolicy:
  - `default-deny-ingress` for all pods in the namespace.
  - `allow-ingress-from-labelled-namespaces`: TCP 8191 from namespaces labelled `webfold.dev/ingress-client=true`.
  - `allow-egress-dns-and-https`: UDP and TCP 53, and TCP 443 to any destination except `169.254.169.254/32`.
- The API has no authentication, and the egress rule cannot filter by hostname, so 443 to private
  ranges is allowed. Application-level SSRF checks are the control for that.

## Probes and resources

- startup, liveness and readiness all use `httpGet /health` on the named port `http`.
- The startup probe allows about 60 seconds (30 × 2s). This covers `TEST_URL`, which runs before the
  listener binds (`src/bin/flaresolverr.rs`, `main`).
- Resource requests and limits (250m/256Mi request, 2 CPU/1Gi limit) are placeholders, not measured.

## Known gaps and unverified points

- **Kubelet probes and NetworkPolicy.** Some CNIs do not exempt kubelet probe traffic from
  `default-deny-ingress`. If probes fail after applying the policies, add an ingress rule for the
  node CIDR on TCP 8191 for your CNI. This has not been tested.
- **Musl DNS.** The Alpine image uses musl's resolver. Test lookups inside the cluster
  (`ndots:5`, search domains) before relying on the service for crawling.
- **Metrics.** Disabled. To enable, set `PROMETHEUS_ENABLED: "true"` and add a container port and a
  scrape config for 8192. The metrics listener is not covered by the NetworkPolicy above.
- **Secret.** The binary reads no secret environment variables. The Secret exists as a wiring point only.
- **Image tag.** `0.1.0` is the crate version in `Cargo.toml`. No image was published.
- The Service is ClusterIP only. Exposure outside the cluster is left to your ingress or gateway.
