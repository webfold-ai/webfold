#!/usr/bin/env bash
# install.sh - repo-native install for the webfold seo-suite skill package
# (item 782 adaptation of the upstream installer).
#
# Copies this package into the skill discovery paths of the supported hosts:
#   1. the project's .claude/skills/  (project-scoped, Claude Code)
#   2. ~/.claude/skills/              (user-scoped, Claude Code)
#
# AGENTS.md-standard hosts run the scripts from the repository path
# directly; no copy needed (see HOSTS.md).
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PKG_NAME="seo-suite"

DEST=""
if [ "${1:-}" = "--project" ] || [ -d ".claude" ]; then
  DEST=".claude/skills/${PKG_NAME}"
else
  DEST="${HOME}/.claude/skills/${PKG_NAME}"
fi

mkdir -p "$(dirname "$DEST")"
rm_conflict() {
  if [ -e "$DEST" ]; then
    echo "install.sh: refusing to overwrite existing $DEST" >&2
    exit 2
  fi
}
rm_conflict
mkdir -p "$DEST"
cp -R "$HERE/." "$DEST/"

echo "installed: $DEST"
echo "verify:    python3 $DEST/scripts/self_check.py"
echo "note:      AGENTS.md-standard hosts can run the package in place at $HERE"
