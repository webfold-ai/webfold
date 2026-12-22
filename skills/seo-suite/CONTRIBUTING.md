# Contributing to seo-suite (webfold skills package)

1. **Every capability change is a row change.** Add or edit the row in
   `data/capability-matrix.json` in the same PR as its file and its test.
   The parity test blocks file-without-row and row-without-file.
2. **Tests shape the contract.** New script behavior gets golden cases in
   `tests/` (stdlib unittest, synthetic fixtures, zero network). Run the
   suite: `python3 tests/run_tests.py`.
3. **The voice gate is law.** Agent-facing markdown passes
   `work/bin/copy_voice_gate.py` (exit 0) before the PR opens; CI enforces
   it.
4. **Attribution travels.** Files adapted from the upstream carry the
   attribution header; package-level notices live in `NOTICE`; the ledger
   (`LEDGER.md`) gains a row for every new carried file.
5. **Versions follow GOVERNANCE.md** (patch/minor/major, `VERSION` +
   `CHANGELOG.md`, checks green).
6. **Commits**: conventional subjects (`feat(skills): ...`,
   `fix(skills): ...`), DCO `Signed-off-by:` line, and the Operately task
   reference in the body.
7. **English house voice** for authored surfaces; carried upstream notes
   keep their source language with their attribution header, and the ledger
   names that state per file.
