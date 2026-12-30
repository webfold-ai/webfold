# Cloudflare Browser Run competitive lanes

The existing Rust engine harness is **local** and includes Chromium, Moli, Lightpanda and Blood Browser. Cloudflare Browser Run has managed Chromium and Kitesurf CDP sessions, quick actions and asynchronous crawling. Do not compare a remote session acquisition to a local process spawn without labeling the boundary.

## Crawl arm

On an authorised, dedicated HTTPS fixture directory, publish the same fixed linked corpus for every crawler. Provide a JSON manifest with `seed` (directory URL including trailing slash) and `pages` (map of exact URL to expected unique Markdown marker). All pages must be within the seed directory; no external URLs. Fixture version/content hashes should be frozen by the operator. Use the same limit, depth, render mode, cache settings and crawl policies for all arms. The marker score is smoke correctness, not semantic extraction quality.

```sh
python3 bench/competitive/cloudflare/test_crawl.py
# CF_ACCOUNT_ID and CF_BROWSER_RUN_TOKEN are injected by the approved secret broker.
python3 bench/competitive/cloudflare/run_crawl.py --manifest owned-fixture.json --render false --out new-run/static --confirm-owned-fixture
python3 bench/competitive/cloudflare/run_crawl.py --manifest owned-fixture.json --render true --out new-run/rendered --confirm-owned-fixture
```

Create the parent `new-run` first. Each invocation creates a distinct receipt for a single job (limit 50 pages, depth <=3, bounded polling). A deadline is not evidence that a remote crawl stopped; reconcile the recorded job ID using the account's approved controls before retrying. No automatic submission retry. Record status, unique marker correctness, complete client wall time and provider browser seconds if returned. Record invoice cost separately. Do not enable cache or robot-policy bypass merely to make a baseline faster.

## Session arm (not implemented by this script)

Provision the same owned public fixture as the local engine harness; compare Webfold via the same location and client. For managed sessions, separate setup, CDP attach, navigation, assertion and close timings; collect concurrency, errors and billing, not inferred CPU/RSS. Run Chromium and Kitesurf as distinct options. Use full Lexbench or an explicitly matched publicly reachable subset, with compatibility failures carried as such. Use [CDP](https://developers.cloudflare.com/browser-run/cdp/) and [Kitesurf](https://developers.cloudflare.com/browser-run/kitesurf/) documentation; [crawl docs](https://developers.cloudflare.com/browser-run/quick-actions/crawl-endpoint/) describe the separate comparison lane.

Status: offline scoring/scope test executed; hosted calls, actual fixture deployment, and local Rust engine execution not performed in this change.
