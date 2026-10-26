# The browser tier

webfold does not launch a browser and does not need one. Fetching, extraction, layout, paint and
its own CDP server are all native. The one place a real browser still helps is a page whose content
only exists after its own JavaScript runs; `scrape --render` serves that, and only on request.

`--render` **connects to a Chromium that someone else runs**, over the Chrome DevTools Protocol.
Without an endpoint it fails at once with `browser tier unavailable: no CDP endpoint configured`.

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

The proxy cannot see traffic the browser sends around it. **The browser must not be able to
reach the network except through the proxy** (WebRTC and other UDP are not governed by an HTTP
proxy). Enforce that where the browser runs, with an egress rule or a network that routes
nowhere else; webfold cannot do it from outside.

## Running it

Same host, shared network (the default settings work):

```sh
# the browser, from whatever you use; for kernel-images follow its README
WEBFOLD_BROWSER_CDP_URL=http://127.0.0.1:9222 webfold scrape https://example.com --render
```

Browser in a container on a bridge network: the browser must reach webfold's proxy, and
webfold must serve it.

```sh
export WEBFOLD_BROWSER_CDP_URL=http://127.0.0.1:9222        # published CDP port
export WEBFOLD_BROWSER_PROXY_BIND=0.0.0.0:8899              # listen where the container can dial
export WEBFOLD_BROWSER_PROXY_ADVERTISE=172.17.0.1:8899      # the host as the container sees it
export WEBFOLD_BROWSER_PROXY_PEERS=172.17.0.0/16            # the container network
```

Bind the proxy as narrowly as the network allows: it is only as private as `PROXY_PEERS` and
the interface it listens on.

## Verified

Exercised against a stock Chromium started separately with `--remote-debugging-port=9222`: the
27 tests of `tests/browser_acquisition_review.rs`, including that a private redirect or
subresource cannot escape the proxy. The `kernel-images` container exposes the same protocol on
9222 (per its README) but was not run here.
