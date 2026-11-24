# PROGRESS (formats-fidelity-v1)

Updated 2026-11-12. Work dir for downloads/outputs: `/tmp/fmt-work` (not committed).

## Done (committed, resume checkpoint 9572a19)
- Harness: `harness/{sources,fetch_corpus,gen_corpus,fmtlib,reference,adapters,run_fidelity,speed}.py`
- Public corpus manifest (668 files, pinned commits, SHA-256) + 8..10 generated files per format with truth JSON
- docx "before" run on generated files only (results/docx.*.before.json)

## In progress
- Materialise public corpus (`fetch_corpus.py`), run fidelity for all formats, speed, disagreements
- README (metrics defined before results), SOURCES.md, entries/*.json, fixes in sd-formats

## Resource rules in force
nice -n 10; CARGO_BUILD_JOBS=2; LibreOffice <= 2 at a time; release builds only into the shared scratch target; df before downloads.

## Governing protocols (owner requirement, received mid-task)
- Method: `superdocuments/benches/latex-vs-pandoc` @ 9c8d947 (run_benchmark.py docstring + disagreements.txt/explanations.txt).
  Followed: guarded external tools (ulimit -v + timeout), one core via taskset, median of N runs with process start-up
  included plus in-process time, every disagreement written to a file, explanations written by hand after reading the source.
  Deviations (reported in the final record): score-based metrics (F1) instead of counts, because the expected documents
  come from many suites; N runs per timing is 7 (not 20) because the machine is shared (load 15-20 on 4 cores); the disagreement
  file is per format (`results/disagreements.<fmt>.*`) with explanations in `harness/annotations.json` -> rendered into the .md.
- Website data: `entries/<page>.json` = `{slug, measured: MeasuredBlock[]}` with exactly the fields of
  webfold-website `src/lib/marketing/types.ts` `MeasuredBlock` (read only; website not edited).
- Loop: baseline -> isolate -> regression test -> fix -> rerun -> compare -> collateral check -> retain evidence -> update claims.
