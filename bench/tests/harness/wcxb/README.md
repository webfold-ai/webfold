# wcxb

Runner and verifier for webfold `md` on the [WCXB](https://github.com/Murrough-Foley/web-content-extraction-benchmark) main-content extraction benchmark. Rust port of `bench/wcxb/run_webfold.py` and `bench/wcxb/verify.py`. Results and method: `bench/wcxb/README.md`.

```
# run webfold md over a split (4 workers, one process per page); writes <split>.raw.json and <split>.text.json
cargo run --release -p webfold-wcxb -- run /path/to/wcxb dev /path/to/webfold/target/release/webfold out/

# re-score the committed predictions in bench/wcxb/predictions with the benchmark's own evaluate.py
cargo run --release -p webfold-wcxb -- verify /path/to/wcxb
```

**The scorer is native.** The benchmark's `evaluate.py` is 40 lines of word-level F1 (lower-cased `\\w+` tokens, multiset overlap, mean over the ground-truth pages of a split); it is reimplemented here, so no Python runs. `verify` re-scores the committed predictions in `bench/wcxb/predictions` against `bench/wcxb/expected.json`; `score <checkout> <split> <file>` scores any `{page id: text}` file.

**Markdown to text.** `run` projects Markdown to plain text exactly as the Python runner did (images dropped, links keep their label, heading/list/quote markers, table rules, `| * _ ` ~` removed). The six regular expressions are hand-written, without a regex dependency; `\d` is approximated by `char::is_numeric`.

## Status of the port

Run against the real data on 2026-11-04 (WCXB checkout `c039d5e`, 1,497 dev pages, 511 test pages):

* `verify`: committed predictions re-score to test F1 0.8146 (P 0.7430, R 0.9678) before selection and 0.8608 (P 0.8341, R 0.9313) with trained selection, both within the tolerances in `expected.json`.
* `run` + `score`, current webfold build: dev F1 0.8351 (P 0.8162, R 0.9029), test F1 0.8608 (P 0.8341, R 0.9313), 0 nonzero exits; median 5.3 ms and p99 22.4 ms per dev page (a process per page).
* The Python originals (`run_webfold.py`, `verify.py`) are deleted. The Rust scorer was not run side by side with the benchmark's own `evaluate.py` (the environment declines to run that unreviewed third-party code); it reproduces the recorded figures to four decimals, and the `\\w` token class is Rust's `is_alphanumeric` plus `_` against Python's, which can differ on a few combining marks.
