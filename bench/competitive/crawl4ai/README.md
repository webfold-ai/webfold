# Crawl4AI competitive benchmark evidence

This directory reproduces the public Crawl4AI memory benchmark at
`unclecode/crawl4ai@862f6bccb9c063f49b9d42701baa0eea17a4993f`, then compares
real released Webfold computation on an equal local-HTTP derivative. It is a
bounded T1/T2 investigation, not a product-wide scorecard.

## Sources and fixed inputs

- Upstream source is cloned detached at the pinned commit under the task-local
  scratch path. `source-fixture-manifest.sha256` records this benchmark's
  scripts and every frozen fixture file.
- The upstream `test_stress_sdk.py` generator remains untouched. It uses
  unseeded `random`, `secrets.token_hex`, and remote `picsum.photos` images.
  The first lane runs the original quick profile unchanged: 50 URLs, 4 sessions,
  10 URL chunks. Its result must remain separate from matched conclusions.
- `fixtures/hermetic-v1` holds six 50-page blocks. Each page preserves the
  public generator's five 200-word paragraphs and three lazy images, but uses a
  per-page fixed PRNG seed and one local SVG. Both arms receive the same local
  URLs and bytes. Block 00 is warm-up only; blocks 01-05 are the five independent
  measured blocks in the frozen `run-order.json`.

## Contracts and limits

T1 is a Webfold component measurement using the already-built Rust
`content_demo_bench`: `to_blocks + render` only. It excludes file read,
serialization, network, and startup. Crawl4AI's published memory benchmark has
no raw-HTML converter entry point, so this is not a peer performance result.

T2 is the comparable local-HTTP job. Crawl4AI uses the upstream
`AsyncWebCrawler.arun_many`, `MemoryAdaptiveDispatcher(max_session_permit=4)`,
`CacheMode.BYPASS`, and `wait_for_images=False`. Webfold's supplied release
binary has no released batch CLI, so a bounded launcher runs its real `scrape`
command at four requests in flight and includes each subprocess startup. This
adapter does not replace Webfold extraction; its absence as a product batch API
remains a T8 capability gap. The five-block run is complete, but its smoke
quality check and sampled resource boundary keep the result directional.

The runners impose no cgroup quota themselves. The coordinator must issue a
serial timing lease and apply the planned 4 CPU / 4 GiB per-arm limit when
available. Do not run builds or another timed job at the same time.

## Reproduction commands and measured status

Untouched upstream quick lane (external Picsum inputs; preserve every report).
The upstream clone is task-local scratch and is not committed to this
repository, so clone and check out the pin first, then run from inside it:

```bash
git clone https://github.com/unclecode/crawl4ai /path/to/webfold-competitive/crawl4ai/upstream/crawl4ai
git -C /path/to/webfold-competitive/crawl4ai/upstream/crawl4ai checkout --detach 862f6bccb9c063f49b9d42701baa0eea17a4993f
cd /path/to/webfold-competitive/crawl4ai/upstream/crawl4ai
uv run --frozen python bench/tests/memory/test_stress_sdk.py --urls 50 --max-sessions 4 --chunk-size 10 --report-path /path/to/bench/bench/competitive/crawl4ai/raw/upstream-quick --keep-site
```

T1 Webfold component lane (measured Webfold-only; no comparable Crawl4AI raw
HTML lane exists in the pinned upstream benchmark):

Commands below run from the `webfold` repository root. The
`content_demo_bench` adapter binary is not vendored here; build it from the
sibling `webfold` repository:

```bash
cargo build --release --example content_demo_bench --manifest-path /path/to/webfold/Cargo.toml
python3 bench/competitive/crawl4ai/scripts/run_content_adapter.py --fixture-dir bench/competitive/crawl4ai/fixtures/hermetic-v1/block-01 --binary /path/to/webfold/target/release/examples/content_demo_bench --repeats 10 --out bench/competitive/crawl4ai/raw/t1-webfold-block-01.json
```

T2 runs follow `run-order.json`; use a distinct port and raw output per item.
The five measured blocks are in `raw/t2-block-*-{webfold,crawl4ai}.json` with
matching `.resource.txt` files. The `crawl4ai` arm also needs the pinned
upstream clone from the quick lane above:

```bash
bash bench/competitive/crawl4ai/scripts/run_t2_block.sh crawl4ai block-01 18101 bench/competitive/crawl4ai/raw/t2-block-01-crawl4ai.json
bash bench/competitive/crawl4ai/scripts/run_t2_block.sh webfold block-01 18102 bench/competitive/crawl4ai/raw/t2-block-01-webfold.json
```

`bench/scripts/run_t2_block.sh` resolves its root from its own location and takes its two external
inputs from the environment: `WEBFOLD_BIN` for the release binary, and `CRAWL4AI_SCRATCH` for
the pinned clone (revision in `bench/competitive/upstreams.json`). Each arm refuses with
`exit 78` and its own message when its input is unset, the guard checks the path and not only
the variable, and the unknown-arm check runs before the first write so a bad arm cannot leave
a rewritten URL file behind. Neither input exists on a development host, so both arms
terminate in their own refusal rather than running.

The completed five-block result is 250/250 marker checks for both arms. Median
whole-job throughput was 90.55 documents/s for Webfold and 8.19 documents/s for
Crawl4AI 0.9.3 (paired median ratio 11.74x). Timed-command RSS medians were
27,284 KiB and 120,124 KiB. These are directional T2 observations: the marker
is a smoke check rather than independent-gold content quality, RSS is not a
browser process-tree/cgroup peak, and monetary cost is unmeasured. See
[`REPORT.md`](REPORT.md) for the boundary and raw evidence.

## Known capability boundaries

Root's actual T8 CDP probe recorded `Browser.getVersion` responding while
`Page.printToPDF` and `Page.captureScreenshot` returned `-32601`; preserve those
as T3 coverage gaps. Static crawl speed does not establish dynamic workflow,
PDF, or screenshot parity.

`raw-results.json`, `summary.json`, and `REPORT.md` preserve the measured T2
result while keeping T1 peer comparison, whole-stack resource usage and cost
explicitly unmeasured.
