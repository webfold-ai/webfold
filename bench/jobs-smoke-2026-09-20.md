# webfold jobs — smoke test log (2026-09-20)

Real runs against a live site, not just `cargo test`. Binary: debug build,
`/dev/shm/cargo-target-1000/debug/webfold` (this dev machine's shared target dir).

## `cargo test --lib jobs::`

```
running 2 tests
test jobs::tests::check_kind_parse_round_trips_through_label ... ok
test jobs::tests::run_job_executes_all_requested_checks_from_one_fetch ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 214 filtered out; finished in 0.02s
```

## `webfold job run https://example.com`

```
job: https://example.com
  [seo] title="Example Domain" meta_description_len=0 h1s=1 links=1
  [tells] density=0.00/100w total=0 words=20
  [pii] 0 finding(s):
  [brand] primary_color=None fonts=1 favicon=Some("https://example.com/data:,")
```

**Real bug surfaced, not hidden**: the favicon value is wrong — `brand::extract_brand` is
prepending the base URL to what's actually a `data:` URI favicon, producing a nonsensical
`https://example.com/data:,` instead of leaving the data URI as-is. Pre-existing bug in
`brand.rs`, not introduced by `jobs.rs` — found by running the tool for real against a real
site rather than stopping at synthetic unit tests. Not fixed in this pass.

## `webfold job watch https://example.com --interval 3 --checks seo,pii` (8s window)

```
watching https://example.com every 3s — checks: seo,pii
job: https://example.com
  [seo] title="Example Domain" meta_description_len=0 h1s=1 links=1
  [pii] 0 finding(s):
job: https://example.com
  [seo] title="Example Domain" meta_description_len=0 h1s=1 links=1
  [pii] 0 finding(s):
job: https://example.com
  [seo] title="Example Domain" meta_description_len=0 h1s=1 links=1
  [pii] 0 finding(s):
```

Three runs at the requested 3s interval within an 8s window, custom check selection (`seo,pii`
only, `tells`/`brand` correctly excluded) respected. This is the actual differentiator against
web-check (request-only, per its own docs) — verified running, not just designed.
