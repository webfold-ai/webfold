#!/usr/bin/env bash
# Provenance: adapted from tapflow's packages/android-agent/scripts/build-uidump.sh
# (https://github.com/jo-duchan/tapflow, commit b701b84cf8125c64151d41ee3becb2552b306b73; MIT,
# Copyright (c) 2026 tapflow contributors, see THIRD_PARTY/tapflow-MIT.txt).
#
# Builds the TreeDump helper jar from uidump/src. The jar is NOT committed: it is built here, from
# source, and published to the platform's artifact store, which the device driver pushes it from.
#
# Needs a JDK (javac) and the Android SDK's build-tools (d8) and a platform (android.jar). Set
# ANDROID_HOME (or ANDROID_SDK_ROOT), or ANDROID_JAR and D8 directly. This workspace's CI host has
# neither SDK nor d8, so the build has only been compile-checked there against stub classes (see
# docs/computers/mobile.md); producing the real jar is NOT RUN here.
#
# Usage: build-uidump.sh <output-dir>
set -euo pipefail
out="${1:?usage: build-uidump.sh <output-dir>}"
here="$(cd "$(dirname "$0")/.." && pwd)"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "${ANDROID_JAR:-}" ]; then
  [ -n "$sdk" ] || { echo "set ANDROID_HOME, or ANDROID_JAR and D8" >&2; exit 2; }
  # Numeric versions only: `sort -V` ranks a preview (android-Baklava, 36.0.0-rc1) above every release.
  ANDROID_JAR="$(ls -d "$sdk"/platforms/android-[0-9]*/ | sort -V | tail -1)android.jar"
fi
if [ -z "${D8:-}" ]; then
  [ -n "$sdk" ] || { echo "set ANDROID_HOME, or ANDROID_JAR and D8" >&2; exit 2; }
  D8="$(ls -d "$sdk"/build-tools/[0-9]*/ | grep -v -- '-rc' | sort -V | tail -1)d8"
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"
javac --release 8 -Xlint:-options -cp "$ANDROID_JAR" -d "$work/classes" $(find "$here/uidump/src" -name '*.java')
"$D8" --min-api 24 --output "$work" $(find "$work/classes" -name '*.class')
# A fixed timestamp, so rebuilding unchanged source with the same tools gives the same jar.
touch -t 198001010000 "$work/classes.dex"
(cd "$work" && TZ=UTC zip -q -X tc-uidump.jar classes.dex)
cp "$work/tc-uidump.jar" "$out/tc-uidump.jar"
# What the jar was built from, so a store entry can be matched to a source revision.
find "$here/uidump/src" -name '*.java' | sort | xargs cat | sha256sum | cut -d' ' -f1 > "$out/tc-uidump.source-sha256"
echo "built $out/tc-uidump.jar ($(wc -c < "$out/tc-uidump.jar" | tr -d ' ') bytes)"
