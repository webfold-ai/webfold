#!/usr/bin/env bash
set -euo pipefail

# Registration checks against each agent CLI's MCP list. webfold's own registration is the only
# thing that fails this script (its exit code is "webfold MCP health check passed/failed") --
# arxiv-search/youtube-transcript are checked too, but only as an advisory signal that this CLI's
# MCP config is intact in general. A peer MCP breaking must not read as "webfold is unhealthy".

check_has_name() {
  local name_re="$1" output="$2"
  grep -Eiq "(^|[^[:alnum:]_-])(${name_re})([^[:alnum:]_-]|$)" <<<"$output"
}

check_peer_registrations() {
  local label="$1" output="$2"
  local missing=()
  check_has_name 'arxiv-search|arxiv' "$output" || missing+=(arxiv)
  check_has_name 'youtube-transcript|youtube' "$output" || missing+=(youtube)
  if ((${#missing[@]})); then
    printf '%s missing peer registrations (advisory, not blocking): %s\n' "$label" "${missing[*]}" >&2
  fi
}

check_codex() {
  if ! command -v codex >/dev/null 2>&1; then
    printf 'codex CLI not found, skipping\n' >&2
    return 2
  fi
  local output
  output="$(codex mcp list)"
  check_peer_registrations codex "$output"
  if ! check_has_name 'webfold' "$output"; then
    printf 'codex missing webfold registration\n' >&2
    return 1
  fi
}

check_opencode() {
  if ! command -v opencode >/dev/null 2>&1; then
    printf 'opencode CLI not found, skipping\n' >&2
    return 2
  fi
  local output
  output="$(opencode mcp list)"
  check_peer_registrations opencode "$output"
  if ! check_has_name 'webfold' "$output"; then
    printf 'opencode missing webfold registration\n' >&2
    return 1
  fi
}

# claude registers each server individually, so (unlike codex/opencode's one combined listing)
# each name is checked against its OWN `claude mcp get <name>` call's own output -- a silently
# failed call for one name can no longer hide behind another call's text mentioning that name.
check_claude() {
  if ! command -v claude >/dev/null 2>&1; then
    printf 'claude CLI not found, skipping\n' >&2
    return 2
  fi

  local webfold_output
  webfold_output="$(claude mcp get webfold 2>&1 || true)"
  local fail=0
  if ! check_has_name 'webfold' "$webfold_output"; then
    printf 'claude missing webfold registration\n' >&2
    fail=1
  fi

  local name name_re label peer_output
  for name in arxiv-search youtube-transcript; do
    case "$name" in
      arxiv-search) name_re='arxiv-search|arxiv'; label=arxiv ;;
      youtube-transcript) name_re='youtube-transcript|youtube'; label=youtube ;;
    esac
    peer_output="$(claude mcp get "$name" 2>&1 || true)"
    check_has_name "$name_re" "$peer_output" \
      || printf 'claude missing %s registration (advisory, not blocking)\n' "$label" >&2
  done

  return "$fail"
}

main() {
  local script_dir fn status fail=0
  script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

  for fn in check_codex check_opencode check_claude; do
    status=0
    "$fn" || status=$?
    # status 2 = the CLI itself isn't installed -- a skip, not a webfold-registration failure.
    if [ "$status" -eq 1 ]; then
      fail=1
    fi
  done

  if [ "$fail" -ne 0 ]; then
    printf 'webfold MCP health check failed: see missing webfold registrations above\n' >&2
    exit 1
  fi

  "$script_dir/mcp-smoke.py" "$@"

  printf 'webfold MCP health check passed\n'
}

main "$@"
