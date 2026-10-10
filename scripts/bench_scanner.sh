#!/usr/bin/env bash
# Real-repo bench for the webfold product scanner.
# Fetches known repos, scans with both packs, prints repo/classes/files/time/files-per-sec.
set -euo pipefail
cd "$(dirname "$0")/.."

CACHE=.bench-cache
OUT=.bench-out
BIN=./target/release/webfold-scanner
mkdir -p "$CACHE" "$OUT"

REPOS=(
  lingodotdev/lingo.dev
  tolgee/tolgee-js
  opral/monorepo
  Stirling-Tools/Stirling-PDF
  pocketbase/pocketbase
  apache/devlake
  sharkdp/bat
)

for r in "${REPOS[@]}"; do
  d="$CACHE/${r//\//__}"
  if [ ! -d "$d/.done" ] && [ ! -f "$d/.done" ]; then
    echo "fetch $r ..." >&2
    "$BIN" fetch "$r" --dir "$CACHE" >/dev/null
  fi
done

printf "repo\tclasses\tpriority\tconfidence\tfiles\tsecs\tfiles_per_sec\n"
for r in "${REPOS[@]}"; do
  d="$CACHE/${r//\//__}"
  safe="${r//\//__}"
  start=$(date +%s.%N)
  "$BIN" scan "$d" --packs packs --out "$OUT" --meta "$r" > "$OUT/$safe.scan.txt" 2>&1
  end=$(date +%s.%N)
  secs=$(python3 -c "print(f'{$end-$start:.2f}')")
  python3 - "$OUT/$safe.scan.txt" "$r" "$secs" <<'PY'
import json, sys, re
scan_txt, repo, secs = sys.argv[1], sys.argv[2], sys.argv[3]
line = open(scan_txt).read().strip().splitlines()[-1]
d = re.search(r"→ (.+)$", line).group(1)
rec = json.load(open(f"{d}/record.json"))
n = rec["files_total"]
fps = f"{n/float(secs):,.0f}" if float(secs) > 0 else "?"
print(f"{repo}\t{'+'.join(rec['classes'])}\t{rec['scores']['priority']}\t{rec['confidence']}\t{n}\t{secs}\t{fps}")
PY
done
