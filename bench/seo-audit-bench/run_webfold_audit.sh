#!/usr/bin/env bash
# Run Webfold Audit over webfold's own surfaces, locally or in CI.
#
# It reads one origin (webfold.ai by default) with the plain reader: no
# Scrape.do, no Firecrawl, no AI platform, no credential. The findings land in
# bench/seo-audit-bench/results/audit-<UTC stamp>/ as findings.json and
# report.md.
#
# Usage:
#   WEBFOLD_AUDIT_DIR=/path/to/webfold-audit bash run_webfold_audit.sh
#   WEBFOLD_AUDIT_DIR=... AUDIT_TARGET=https://webfold.ai AUDIT_MAX_PAGES=20 ...
#
# Environment:
#   WEBFOLD_AUDIT_DIR   a webfold-audit checkout (required)
#   AUDIT_TARGET        origin to audit (default https://webfold.ai)
#   AUDIT_MAX_PAGES     page cap (default 20)
#   EXTRA_ARGS          passed to audit-pages.js (e.g. "--allow-loopback")
#
# Node is needed. On the owner's workstation the harness refuses a local node
# run, so run this inside the estate container (CT 8300) or in CI; the command
# is the same.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$here/../.." && pwd)
audit_dir=${WEBFOLD_AUDIT_DIR:-}
target=${AUDIT_TARGET:-https://webfold.ai}
max_pages=${AUDIT_MAX_PAGES:-20}
cli="$audit_dir/server/src/bin/audit-pages.js"

if [ -z "$audit_dir" ] || [ ! -f "$cli" ]; then
  printf 'WEBFOLD_AUDIT_DIR must point at a webfold-audit checkout with server/src/bin/audit-pages.js\n' >&2
  exit 2
fi

stamp=$(date -u +%Y-%m-%dT%H-%M-%SZ)
out="$here/results/audit-$stamp"
mkdir -p "$out"

# shellcheck disable=SC2086
node "$cli" --url "$target" --max-pages "$max_pages" --out "$out" --quiet ${EXTRA_ARGS:-}

{
  printf '# Webfold Audit local run\n\n'
  printf -- '- target: %s\n' "$target"
  printf -- '- audit: %s\n' "$audit_dir"
  printf -- '- repo: %s\n' "$repo_root"
  printf -- '- when: %s\n' "$stamp"
  printf -- '- network: the target origin only, plain reader, no proxy, no third party\n'
  printf -- '- gating: none; this run reports\n\n'
  printf 'Files: `findings.json` (machine), `report.md` (the same run for a reader).\n'
} > "$out/README.md"

printf 'report: %s\n' "$out/report.md"
