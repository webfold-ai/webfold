# Local Cubicle QA evidence

The existing Cubicle desktop capture is the source of human-reviewed evidence;
`webfold-qa` is the existing visual regression and report engine. These commands
do not launch a browser, run models, attach secrets, make network requests,
submit issues, or promote a baseline.

After explicitly capturing a PNG screenshot or a WebM recording using Cubicle,
select the local capture directory containing `receipt.json` and its sibling
`evidence.png` or `evidence.webm`. Receipt schema: `cubicle.qa.capture.v1`.
The receipt records an explicit local manual capture, capture ID, UTC timestamp,
SHA-256, size, media type, source, surface and backend, optional region, frame
count and duration; page/build/session context remains user supplied.

```sh
webfold-qa review verify --capture "$HOME/.local/share/cubicle-qa/before"
webfold-qa review import --capture "$HOME/.local/share/cubicle-qa/before" \
  --out "$HOME/.local/share/cubicle-qa/review-before"
webfold-qa review compare \
  --before "$HOME/.local/share/cubicle-qa/review-before" \
  --after "$HOME/.local/share/cubicle-qa/after" \
  --out "$HOME/.local/share/cubicle-qa/review-diff"
webfold-qa visual verify --dir "$HOME/.local/share/cubicle-qa/review-diff"
```

The output parent must exist and the output directory must be new and outside
a Git worktree. Unix outputs use a private directory; copies are created without
overwriting files. Keep all evidence and manifests outside Git. Import stores the
unchanged raw local capture receipt and media, a local verification JSON and the
existing BLAKE3 evidence manifest. Comparison stores the exact two PNGs and their
receipts, the existing visual differ's output PNG, JSON metrics and evidence manifest.

A compare requires two different capture IDs, a nondecreasing before/after
capture timestamp, matching known capture region, source surface/backend, PNG
dimensions, and equal page labels when both labels are supplied. Privacy masking,
window selection and human approval happen before these manual captures, not
in this importer. Compositor-portal imports can have unknown geometry and then
cannot be compared through this strict review entry point. Use the existing
manual `visual` command if you deliberately want to compare arbitrary images.

The receipt is **unsigned**: SHA-256 verifies the bytes against the supplied
receipt, not actor identity, remote storage, a PR/build identity, or a successful
fix. Build and page labels are unverified, and aren't echoed to agent stdout.
PNG is actually decoded after bounding the byte length (16 MiB), dimensions and
pixel count. WebM checks the bounded EBML header and DocType, plus content hash
and declared duration (60 s maximum); it does not decode frames or certify
playback. Recordings stay private and may be manually reviewed with a local
player. The visual difference result is not a pass/fail approval of any PR.
The comparison never updates baseline state. Upload or work-order creation
requires a separate intentional, authenticated operation.

`review verify` returns status 2 on verification failure. A successfully computed
comparison exits zero whether pixels changed or not; inspect its metrics and
`verdict` field. An incomplete output directory (e.g. interrupted write) is not
a valid manifested report.

The existing manifest verifier rejects duplicate, reserved, noncanonical, and
traversal paths, refuses symlinks, and hashes regular files incrementally. Unix
opens each relative component with `openat` / no-follow. These are local evidence
integrity checks, not signatures or protection against an attacker who can
rewrite an entire unsigned evidence bundle.
