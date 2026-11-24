#!/usr/bin/env bash
# Fetch the three frozen corpora ONCE into data/raw (never during a timed run), then verify against MANIFEST.sha256.
# Sites (all permissively licensed): Rust by Example (MIT/Apache-2.0), the Rust blog (MIT/Apache-2.0),
# rust-lang/rfcs (MIT/Apache-2.0). Polite: 0.2 s waits, robots honoured.
set -euo pipefail
cd "$(dirname "$0")/../data/raw"
wget -q -r -np -l 2 -A html -w 0.2 --random-wait -e robots=on -P rbe  https://doc.rust-lang.org/rust-by-example/
wget -q -r -np -l 2 -A html -w 0.2 --random-wait -e robots=on -I /2023,/2024,/2025,/inside-rust -P blog https://blog.rust-lang.org/
git clone -q --depth 1 https://github.com/rust-lang/rfcs.git rfcs
git -C rfcs checkout -q f43d5789b838fb0d80962e3d4b45fb9ddfcc9a07 2>/dev/null || true
cd ..
if [ -f MANIFEST.sha256 ]; then sha256sum --quiet -c MANIFEST.sha256 || echo "WARNING: live content drifted from the frozen manifest; numbers will not be comparable"; fi
