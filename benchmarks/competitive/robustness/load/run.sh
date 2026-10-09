#!/usr/bin/env bash
# Run a bounded Webfold CDP profile against deterministic loopback inputs.
set -euo pipefail
root_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../../" && pwd)
suite_dir="$root_dir/benchmarks/competitive/robustness"
load_dir="$suite_dir/load"
profile=${PROFILE:-smoke}
webfold_bin=${WEBFOLD_BIN:-}
k6_bin=${K6_BIN:-"$load_dir/vendor/k6"}
if [[ $# -gt 1 ]]; then printf 'usage: %s [smoke|normal|spike|stability|recovery|full-soak]\n' "$0" >&2; exit 64; fi
[[ $# -eq 0 ]] || profile=$1
if [[ -z "$webfold_bin" || ! -x "$webfold_bin" ]]; then printf 'BLOCKED: WEBFOLD_BIN must name a real executable Webfold binary.\n' >&2; exit 78; fi
if [[ ! -x "$k6_bin" ]]; then printf 'BLOCKED: task-local k6 is absent; run bootstrap_k6.sh.\n' >&2; exit 78; fi
case "$profile" in
  smoke|normal|spike|stability|recovery) ;;
  full-soak) [[ ${ALLOW_FULL_SOAK:-} == 1 ]] || { printf 'BLOCKED: full-soak needs ALLOW_FULL_SOAK=1.\n' >&2; exit 78; } ;;
  *) printf 'unknown profile: %s\n' "$profile" >&2; exit 64 ;;
esac
run_utc=$(date -u +%Y%m%dT%H%M%SZ)
result_dir="$suite_dir/results/$run_utc-$profile"
mkdir -p "$result_dir"
fixture_pid='' webfold_pid='' monitor_pid='' state=running
cleanup() {
  rc=$?
  [[ $state == running ]] && state=aborted
  for pid in "$monitor_pid" "$webfold_pid" "$fixture_pid"; do [[ -z $pid ]] || kill "$pid" 2>/dev/null || true; done
  for pid in "$monitor_pid" "$webfold_pid" "$fixture_pid"; do [[ -z $pid ]] || wait "$pid" 2>/dev/null || true; done
  python3 -c 'import json,sys; from datetime import datetime,timezone; print(json.dumps({"utc":datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),"state":sys.argv[2],"exit_code":int(sys.argv[3]),"aborted":sys.argv[2]=="aborted","blocked":sys.argv[2]=="blocked"},indent=2))' "$result_dir/run-status.json" "$state" "$rc" >"$result_dir/run-status.json.tmp"
  mv "$result_dir/run-status.json.tmp" "$result_dir/run-status.json"
  trap - EXIT INT TERM
  exit "$rc"
}
trap cleanup EXIT INT TERM

python3 "$suite_dir/fixture_server.py" --ready-file "$result_dir/fixture.port" >"$result_dir/fixture.log" 2>&1 & fixture_pid=$!
for _ in $(seq 1 50); do [[ -s "$result_dir/fixture.port" ]] && break; sleep 0.1; done
if [[ ! -s "$result_dir/fixture.port" ]]; then state=blocked; printf 'BLOCKED: fixture server readiness failed.\n' >&2; exit 78; fi
fixture_port=$(<"$result_dir/fixture.port")
cdp_port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')
"$webfold_bin" headless serve "$cdp_port" >"$result_dir/webfold-cdp.log" 2>&1 & webfold_pid=$!
for _ in $(seq 1 50); do
  python3 -c 'import socket,sys; s=socket.socket(); s.settimeout(.1); rc=s.connect_ex(("127.0.0.1",int(sys.argv[1]))); s.close(); sys.exit(rc != 0)' "$cdp_port" && break
  sleep 0.1
done
if ! kill -0 "$webfold_pid" 2>/dev/null; then state=blocked; printf 'BLOCKED: Webfold CDP exited; inspect webfold-cdp.log.\n' >&2; exit 78; fi
python3 "$load_dir/monitor_process_tree.py" --pid "$webfold_pid" --out "$result_dir/webfold-resources.jsonl" & monitor_pid=$!
git_rev=$(git -C "$root_dir" rev-parse HEAD)
bin_sha=$(sha256sum "$webfold_bin" | awk '{print $1}')
k6_version=$($k6_bin version | head -n1)
python3 -c 'import json,sys; print(json.dumps(dict(zip(["profile","workload_utc","cdp_endpoint","fixture_base","webfold_binary","webfold_git_revision","webfold_binary_sha256","k6_version"],sys.argv[1:])),indent=2))' "$profile" "$run_utc" "ws://127.0.0.1:$cdp_port" "http://127.0.0.1:$fixture_port" "$webfold_bin" "$git_rev" "$bin_sha" "$k6_version" >"$result_dir/run.json"

# Cap every generated artifact at 100 MiB and reject a larger result directory.
ulimit -f 102400
set +e
PROFILE="$profile" CDP_ENDPOINT="ws://127.0.0.1:$cdp_port" FIXTURE_BASE="http://127.0.0.1:$fixture_port" K6_SUMMARY_PATH="$result_dir/summary.json" WORKLOAD_UTC="$run_utc" WEBFOLD_GIT_REV="$git_rev" WEBFOLD_BIN_SHA256="$bin_sha" K6_VERSION="$k6_version" RUN_ARGUMENTS="$*" "$k6_bin" run --out "json=$result_dir/raw-k6.json" "$load_dir/webfold_cdp.js"
k6_rc=$?
set -e
if (( $(du -sb "$result_dir" | awk '{print $1}') > 104857600 )); then state=failed-artifact-cap; printf 'FAILED: result artifacts exceed 100 MiB.\n' >&2; exit 1; fi
if [[ $k6_rc -ne 0 ]]; then state=failed; exit "$k6_rc"; fi
state=completed
