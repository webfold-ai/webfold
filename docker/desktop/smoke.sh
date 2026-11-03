#!/usr/bin/env bash
set -euo pipefail

BIN="${BIN:-/usr/local/bin/atspi-kbm-mcp}"

REQS=$(cat <<'EOF'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
EOF
)

OUT=$(printf '%s\n' "$REQS" | timeout 10 "$BIN" 2>/tmp/server.log || true)

if [[ -z "$OUT" ]]; then
    echo "FAIL: empty response"
    echo "--- server.log ---" >&2
    cat /tmp/server.log >&2
    exit 1
fi

INIT_LINE=$(echo "$OUT" | sed -n '1p')
LIST_LINE=$(echo "$OUT" | sed -n '2p')

PROTOCOL=$(echo "$INIT_LINE" | jq -er '.result.protocolVersion')
TOOL_COUNT=$(echo "$LIST_LINE" | jq -er '.result.tools | length')
TOOL_NAMES=$(echo "$LIST_LINE" | jq -r '.result.tools[].name' | sort | tr '\n' ' ')

echo "protocol: $PROTOCOL"
echo "tools ($TOOL_COUNT): $TOOL_NAMES"

EXPECTED="act_burst act_on_desktop expand_element find_elements get_ui_tree observe_desktop session_log "
if [[ "$TOOL_NAMES" != "$EXPECTED" ]]; then
    echo "FAIL: tool list mismatch"
    echo "  expected: $EXPECTED"
    echo "  got:      $TOOL_NAMES"
    exit 1
fi

echo "OK: smoke test passed"
