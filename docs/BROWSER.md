# The browser tier

webfold does not launch a browser and does not need one. Fetching, extraction, layout, paint and
its own CDP server are all native. The one place a real browser still helps is a page whose content
only exists after its own JavaScript runs; `scrape --render` serves that, and only on request.

`--render` **connects to a Chromium that someone else runs**, over the Chrome DevTools Protocol.
Without an endpoint it fails at once with `browser tier unavailable: no CDP endpoint configured`.

## Native one-shot browser and agent calls

`webfold headless run <url>` (alias `webfold browser run`) and the `webfold_headless` MCP tool
use the same in-process CDP navigation, page-script runtime and live DOM extraction as
`webfold headless serve`. They no longer call the lightweight fetch-only Browser::goto path.
Use `webfold scrape` or the static fetch tools when script execution is not required.

The one-shot observation window defaults to 1,000 ms after navigation and can be set with
`--wait-ms N` (MCP `wait_ms`, 0–10,000); it is bounded by the overall navigation deadline.
A rendered observation is not proof that an arbitrary application has finished loading.
For multi-step interaction, attach to the existing CDP server and retain its page/context.

Native CDP does not yet implement the per-context `proxyServer` transport. A requested
proxy on these one-shot paths fails closed until that capability is implemented; the request
must not silently go direct. This does not change the existing explicit external-CDP
acquisition path described below.

## Choosing a browser, in order

1. **Do not render.** Native extraction first.
2. **A browser you already run**: a sidecar or a shared service, started with
   `--remote-debugging-port`.
3. **Last resort: a `kernel-images` container.** [github.com/kernel/kernel-images](https://github.com/kernel/kernel-images)
   (Apache-2.0) packages Chromium to run as a container, with CDP on port 9222. Build or pull it
   as an OCI image, run it next to webfold, and point webfold at it. webfold never starts it.

## Configuration

| Setting | Flag / environment | Default |
|---|---|---|
| CDP endpoint | `--browser <endpoint>` / `WEBFOLD_BROWSER_CDP_URL` | none |
| Proxy listens on | `WEBFOLD_BROWSER_PROXY_BIND` (`host:port`) | `127.0.0.1:0` |
| Proxy address the browser dials | `WEBFOLD_BROWSER_PROXY_ADVERTISE` (`host:port`) | the bound address |
| Extra proxy clients (IPs or CIDRs, comma-separated) | `WEBFOLD_BROWSER_PROXY_PEERS` | none |

The endpoint is `ws://host:port/devtools/browser/<id>`, or `http://host:port`, which is resolved
through `/json/version`. `wss://` and `https://` are not supported (this build has no TLS for
CDP), so keep the browser on loopback or a private network.

## What stays enforced

Each acquisition creates a **fresh browser context** (`Target.createBrowserContext`) whose proxy is
webfold's validating proxy, and the context is disposed when the connection closes. Nothing is
shared with other pages, saved sessions or profiles. The proxy

- resolves every upstream host itself and refuses non-public addresses (private, loopback,
  link-local, metadata, CGNAT, multicast; loopback only for the test fixtures),
- connects to the address it checked, so a name cannot change meaning between check and use,
- bounds connections, bytes and time,
- serves only loopback, the browser endpoint's own address, and `WEBFOLD_BROWSER_PROXY_PEERS`;
  any other client is dropped and recorded as a blocker.

The proxy cannot see traffic that goes around it (WebRTC and other UDP ignore an HTTP proxy), so
the browser must have no other way out. That comes from where the browser runs, not from anyone
remembering a rule: `deploy/browser/compose.yaml` puts it on an `internal` Docker network, which
has no gateway. The only other member is webfold, so the proxy is the browser's only route and
there is nothing for UDP to reach. Nothing is published to the host.

## Running it

**Locked down (the way to run a kernel-images browser):**

```sh
# build the image once from kernel-images (images/chromium-headful/build-docker.sh), then:
WEBFOLD_BROWSER_IMAGE=<that image> \
  docker compose -f deploy/browser/compose.yaml run --rm webfold scrape https://example.com --render
```

`webfold` joins the internal network and an `egress` network; the proxy listens on its internal
address (`10.89.0.2:8899`) and the browser is reached at `http://browser:9222`. The browser's own
address is allowed as a proxy client automatically, so no peer list is needed.

The container is **not privileged**: all capabilities are dropped, `no-new-privileges` is set, and it
has pid and memory limits. kernel-images' own `run-docker.sh` passes `--privileged`, but the
headless image also bundles Docker-in-Docker tooling, which is the likely reason; Chromium
serving CDP does not need it. If Chromium then reports "No usable sandbox" under Docker's
default seccomp profile, give the container a seccomp profile that allows unprivileged user
namespaces rather than adding privilege. The network, not the browser's own sandbox alone, is
what contains it: there is no route out, and nothing is published.

**Same host, shared network** (a browser you already run, on loopback; the defaults work):

```sh
WEBFOLD_BROWSER_CDP_URL=http://127.0.0.1:9222 webfold scrape https://example.com --render
```

Here the browser has whatever network the host gives it, so the lockdown is only as good as that
host's. Prefer the compose file for anything beyond local testing. For a browser in a container on
an ordinary bridge, set `WEBFOLD_BROWSER_PROXY_BIND`, `..._ADVERTISE` and `..._PEERS` (see the
table), and note that it can then reach whatever that bridge can.

## Verified, and not

Exercised against a stock Chromium started separately with `--remote-debugging-port=9222`: the
27 tests of `tests/browser_acquisition_review.rs`, including that a private redirect or
subresource cannot escape the proxy; unit tests for endpoint discovery, peer ranges and peer
refusal.

Not run: a kernel-images container, and `deploy/browser/compose.yaml` itself (the sandbox this was
written in has no Docker daemon). The compose file parses (`docker compose config`) and uses
documented Docker behaviour (`internal: true` networks have no external route). Not confirmed:
that the kernel-images headless image starts without `--privileged` and with all capabilities
dropped (its entrypoint script could not be read), and that CDP on port 9222 listens on all
interfaces inside it. Try `docker compose run` once, and check that `browser` cannot reach the
internet (`docker compose exec browser curl -m 3 https://example.com` must fail).
