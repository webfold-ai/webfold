#!/usr/bin/env bash
# bench/peer-lanes/verify_darkweb_chain.sh
#
# Verifies the dark-web absorption chain end-to-end by running
# webfold-scanner against each of the four substrate repos that own
# a dark-web piece (sangsec, corpusforge, domain-ontologies,
# webfold itself) with the darkweb-iocs pack, and asserting that
# every expected class lands on every expected repo.
#
# Per bench/peer-lanes/CTI-LANE.md §1 hard-boundary rules:
# no live dark-web collection, no real onion, no real credentials,
# every fixture synthetic.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACK="$SCRIPT_DIR/packs/darkweb-iocs.yaml"

# Resolve the four substrate repos as siblings under the same parent.
# Override with $WEBFOLD_SCANNER_REPOS_DIR for CI.
REPOS_DIR="${WEBFOLD_SCANNER_REPOS_DIR:-$(cd "$SCRIPT_DIR/../../../" && pwd)}"

REPOS=(
    "webfold-ai/sangsec"
    "webfold-ai/corpusforge"
    "webfold-ai/domain-ontologies"
)

# The expected classes per repo. The darkweb-iocs pack classifies
# each repo's *content* against the dark-web absorption chain. A
# repository whose dark-web piece landed correctly should pick up at
# least its own class plus the upstream dependencies.
#
# Mapping (kept in sync with packs/darkweb-iocs.yaml rules):
#   sangsec:               IOC_RULES + STIX_EXPORT + COMPLIANCE_TSV
#   corpusforge:           ORCHESTRATION
#   domain-ontologies:     ONTOLOGY
#   webfold:         (this repo — no class assigned; the
#                          fingerprint pack itself is the artefact)
#
# sangsec is upstream of every other substrate PR — its rule pack and
# STIX bridge feed the corpusforge pipeline. So sangsec's expected
# classification must include everything the downstream repos need.

# Skip gracefully if webfold-scanner isn't built yet. CI builds it
# via cargo; for local runs the operator does the same.
if ! command -v webfold-scanner >/dev/null 2>&1; then
    echo "verify_darkweb_chain: SKIP — webfold-scanner not on PATH" >&2
    exit 2
fi

if [[ ! -f "$PACK" ]]; then
    echo "verify_darkweb_chain: SKIP — pack not found at $PACK" >&2
    exit 2
fi

pass=0
fail=0

check_repo() {
    local repo_name="$1"
    local repo_dir="$REPOS_DIR/${repo_name#Webfold/}"
    local expected_classes_var="$2"
    local -a expected=("${!expected_classes_var}")

    if [[ ! -d "$repo_dir" ]]; then
        echo "  ! $repo_name: not checked out at $repo_dir — skipping" >&2
        return 0
    fi

    # Run the scanner on the repo root with the darkweb-iocs pack.
    # Capture the class labels only.
    local classes
    classes=$(cd "$repo_dir" && webfold-scanner scan . \
        --packs "$PACK" --out /tmp/darkweb-scan.json --meta "$repo_name" \
        2>/dev/null || echo "[]")
    # Classes come as a JSON array in the report.
    local fired_classes
    fired_classes=$(printf '%s' "$classes" | jq -r '
        if type == "array" then
            .[].classification
        else
            []
        end
    ' 2>/dev/null | sort -u)

    local missing=()
    for c in "${expected[@]}"; do
        if ! grep -Fxq "$c" <<<"$fired_classes"; then
            missing+=("$c")
        fi
    done

    if [[ "${#missing[@]}" -eq 0 ]]; then
        printf '  ✓ %-30s  classes: %s\n' "$repo_name" "$(tr '\n' ' ' <<<"$fired_classes")"
        pass=$((pass+1))
    else
        printf '  ✗ %-30s  MISSING: %s   fired: %s\n' \
            "$repo_name" "${missing[*]}" "$(tr '\n' ' ' <<<"$fired_classes")"
        fail=$((fail+1))
    fi
}

# Expected-class declarations per repo. Bash 3.2 array-of-arrays is
# clumsy, so we keep one named-array per repo and call check_repo
# against it.
expected_sangsec=(
    "IOC_RULES"
    "STIX_EXPORT"
    "COMPLIANCE_TSV"
)
expected_corpusforge=(
    "ORCHESTRATION"
)
expected_domain_ontologies=(
    "ONTOLOGY"
)

echo "verify_darkweb_chain: webfold-scanner + darkweb-iocs pack"
echo "                     pack: $PACK"
echo "                     repos dir: $REPOS_DIR"

check_repo "webfold-ai/sangsec"             expected_sangsec
check_repo "webfold-ai/corpusforge"         expected_corpusforge
check_repo "webfold-ai/domain-ontologies"   expected_domain_ontologies

echo
echo "verify_darkweb_chain: $pass passed, $fail failed"
if [[ "$fail" -ne 0 ]]; then
    exit 1
fi
exit 0