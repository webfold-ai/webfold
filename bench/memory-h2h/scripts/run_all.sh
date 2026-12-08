#!/usr/bin/env bash
# The ONE clean run. Every system x site gets a fresh work dir (deleted first) and, for iotaDB, its own iotadb-server on
# its own IOTADB_DATA_DIR. Nothing is reused between systems or runs. Each result file carries a manifest (argv, harness
# sha256, input sha256s, iotaDB git sha + binary sha256, upstream pins, UTC time). A run whose BUILD fails (crash, crawl
# failure, unreadable archive) is a harness failure and is rerun, not reported; deterministic per-query errors of a system
# under test are part of its result and are counted.
#
# Every run is WORKSPACE-SCOPED: --workspace names the tenant the index lives in (personal, or org:<id>). The iotaDB arm
# enforces it (one table per workspace); the upstream single-tenant baselines RECORD it and say so in their notes.
#
# SYSTEMS selects the arms (default: all of them). ISOLATE=0 skips the workspace isolation control.
#
# memvid configuration: chosen on the dev site (rbe) only, by bench/scripts/run_dev.sh, then frozen here.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${IOTADB_BIN:?set IOTADB_BIN to iotadb-server built from webfold-ai/iotadb at IOTADB_SHA}"
: "${IOTADB_SHA:?}"
read -r pin_src pin_sha < "$(dirname "$IOTADB_BIN")/iotadb-server.pin" || { echo "no pin: run bench/scripts/build_iotadb.sh" >&2; exit 1; }
[ "$pin_src" = "$IOTADB_SHA" ] || { echo "pin $pin_src != IOTADB_SHA $IOTADB_SHA" >&2; exit 1; }
[ "$pin_sha" = "$(sha256sum "$IOTADB_BIN" | cut -d" " -f1)" ] || { echo "binary sha256 differs from the pin" >&2; exit 1; }
export MH2H_IOTADB_SHA=$IOTADB_SHA
export MH2H_UPSTREAM_PINS="memvid-core=2.0.140 maw=1.0.5 screenshot-memory=eadac9c92a5784c5ab76ac3df5dba60c3cf0c457"
OUT=${OUT:-results}
WORKSPACE=${WORKSPACE:-personal}
SYSTEMS=${SYSTEMS:-"iotadb-or iotadb-and control-random control-reversed memvid-tuned memvid-defaults memvid-readme"}
mkdir -p "$OUT"
port=${PORT:-18300}
run() { label=$1; site=$2; shift 2; split=heldout; [ "$site" = rbe ] && split=dev
  rm -rf "work/$label-$site"
  ./bin/memory-h2h run "$@" --workspace "$WORKSPACE" --docs corpus/$site.jsonl --queries queries/$split-$site.jsonl,queries/hand-$site.jsonl \
    --work "work/$label-$site" --out "$OUT/$label.$site.json" > /dev/null
  echo "done $label $site"; }
want() { case " $SYSTEMS " in *" $1 "*) return 0;; *) return 1;; esac; }
for site in rbe blog rfcs; do
  if want iotadb-or; then run iotadb-or     $site --system iotadb --iotadb-bin "$IOTADB_BIN" --port $port --mode or  --build-runs 3; port=$((port+10)); fi
  if want iotadb-and; then run iotadb-and   $site --system iotadb --iotadb-bin "$IOTADB_BIN" --port $port --mode and --build-runs 3; port=$((port+10)); fi
  if want control-random; then run control-random $site --system control-random; fi
  if want control-reversed; then run control-reversed $site --system control-reversed --iotadb-bin "$IOTADB_BIN" --port $port --mode or; port=$((port+10)); fi
  if want memvid-tuned; then run memvid-tuned   $site --system memvid --chunk ${MEMVID_CHUNK:-1200} --or-query --no-sketch --build-runs 3; fi
  if want memvid-defaults; then run memvid-defaults $site --system memvid --chunk ${MEMVID_CHUNK:-1200}; fi
  if want memvid-readme; then run memvid-readme   $site --system memvid --chunk 0 --raw-query; fi
done

# The workspace isolation control: two workspaces, ONE server, two tables, and the cross-hits must be zero.
if [ "${ISOLATE:-1}" = "1" ]; then
  rm -rf work/isolate
  ./bin/memory-h2h isolate --iotadb-bin "$IOTADB_BIN" --port $port \
    --docs-a corpus/rbe.jsonl --docs-b corpus/blog.jsonl \
    --workspace-a personal --workspace-b org:7 --work work/isolate \
    --out "$OUT/isolation.json" > /dev/null
  echo "done isolation"
fi
