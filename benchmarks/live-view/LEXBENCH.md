# Webfold View independent run, 2 January 2027

**1,750 of 1,928 tasks passed all three attempts. The gate failed.** The runner finished 5,784 rows in 27m28s with seven workers. All three historical regressions passed 3/3 in the full run. There were 5,268 passing attempts, 274 failed, 236 infrastructure errors, four crashes and two timeouts.

| Partition | Tasks | Passed all three | Evidence |
| --- | ---: | ---: | --- |
| Agent-browser tools | 78 | 0 | 234 infrastructure errors at daemon startup |
| Agent-browser scenarios | 89 | 0 | 267 graded failures with daemon startup errors in the driver logs |
| Raw CDP | 375 | 374 | One debugger resume timeout |
| Selenium | 87 | 77 | Seven failed attempts, two infrastructure errors, four crashes and one timeout |
| All remaining subsets | 1,299 | 1,299 | Includes all 182 web platform cases |

The environment refused Unix sockets. All 501 agent-browser attempts reported daemon startup failure. A working driver host is required to distinguish browser behaviour on those cases. They remain in the denominator. The other 11 tasks passed 33/33 attempts in an isolated single-worker rerun on the same binary. This is evidence of inconsistent results under different execution conditions. It does not identify a cause or change the original score.

* tasks.tsv retains every task, attempt status and elapsed time in ms. lexbench.jsonl contains the Rust gate summary, input digests and every non-passing task. retry.tsv is the separate diagnostic run, with raw input SHA-256 6ab9efd223e9e35ebd9c2b62143193394652eeebed1ed7733dafc44f4ce688f0.
* The full and diagnostic runs used the earlier native engine build with SHA-256 efd5cc3bb092ca64c206b59e9ac7d0c9e86d3d39fdeff7d3deb33386f9335730. The later operator API and login checks are covered by the separate final build in README.md.
* This is a Webfold-only diagnostic under Agent Browser Bench 0.4.2, harness 0.1.0. The harness marks it ineligible for an official multi-engine score. The four-engine comparison covers only the separate local journey. No Chrome baseline or fallback participated in the full run.

With the pinned corpus, fixture dependencies and active Webfold binary installed, run from bench/tests/lexbench on an isolated fixture host.

```sh
WEBFOLD_ALLOW_LOOPBACK=1 python3 -m runner.run run --engines webfold --score-mode independent --chrome-baseline off --seed official20260709 --k 3 --jobs 7 --host-telemetry on --run-id view-check --provenance-level minimal --no-progress --color never
node ../../../benchmarks/live-view/lexbench.mjs runs/view-check > report.jsonl
```

Set WEBFOLD_BIN for the second command. See OPERATOR.md for scorer checks. For a diagnostic rerun use a fresh run ID, one worker and repeat --task for each ID in retry.tsv.
