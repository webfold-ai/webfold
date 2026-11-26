#!/usr/bin/env bash
# The bench's negative controls: the mutations that must turn the measurement red.
#
#   bash axe-bench/negative-controls.sh [work_dir]
#
# Each control mutates one thing, runs the bench on a subset of the rules, and checks that the
# report says what it must. The fixtures are generated, so the one control that changes a fixture
# puts it back; the repository is not touched.
set -uo pipefail
cd "$(dirname "$0")"
WORK="${1:-/tmp/axe-bench-negative-controls}"
rm -rf "$WORK"
mkdir -p "$WORK"
FAIL=0

check() {
    if grep -qF "$2" "$1"; then
        echo "  OK: $3"
    else
        echo "  FAILED: $3 (the report does not say it)"
        FAIL=1
    fi
}

echo "NC-A: the fixture no longer breaks its rule"
# The mutation: the image gets an alt, so the page satisfies image-alt instead of breaking it.
cp fixtures/image-alt/index.html "$WORK/image-alt-index.html"
python3 - <<'EOF'
from pathlib import Path
page = Path("fixtures/image-alt/index.html")
page.write_text(page.read_text(encoding="utf-8").replace(
    '<img src="picture.png">', '<img src="picture.png" alt="A picture">'), encoding="utf-8")
EOF
python3 run_bench.py --rules image-alt --out "$WORK/nc-a" > "$WORK/nc-a.log" 2>&1
check "$WORK/nc-a/report.md" "fixtures that did not break their rule" \
      "the report lists the fixture that no longer breaks its rule"
check "$WORK/nc-a/report.md" "| \`image-alt\` | pass" \
      "the rule's own row now says axe-core passed it"
cp "$WORK/image-alt-index.html" fixtures/image-alt/index.html

echo "NC-B: the webfold side reports nothing wrong"
# The mutation: a stub runner that passes every rule, so every rule disagrees with axe-core.
cat > "$WORK/stub_dump.py" <<'EOF'
import json, sys
args = sys.argv[1:]
out = None
if "--output" in args:
    out = args[args.index("--output") + 1]
rules = list(json.load(open(args[0]))["rules"])
payload = {"version": "stub", "violations": [], "incomplete": [], "passes": rules,
           "not_applicable": []}
text = json.dumps(payload)
if out:
    with open(out, "w", encoding="utf-8") as handle:
        handle.write(text)
else:
    print(text)
EOF
python3 - <<EOF
import json
from pathlib import Path
truth = json.loads(Path("fixtures/ground_truth.json").read_text(encoding="utf-8"))
Path("$WORK/rules.json").write_text(json.dumps({"rules": list(truth["rules"])}), encoding="utf-8")
EOF
cat > "$WORK/stub_runner.sh" <<EOF
#!/usr/bin/env bash
exec python3 "$WORK/stub_dump.py" "$WORK/rules.json" "\$@"
EOF
chmod +x "$WORK/stub_runner.sh"
WEBFOLD_AXE_BIN="$WORK/stub_runner.sh" python3 run_bench.py --rules image-alt --out "$WORK/nc-b" \
    > "$WORK/nc-b.log" 2>&1
check "$WORK/nc-b/report.md" "Disagreed | 1" \
      "the rule the stub passed and axe-core failed is counted as a disagreement"
check "$WORK/nc-b/report.md" "webfold did not detect what axe-core detected" \
      "the report names the kind of difference"

echo
if [ "$FAIL" = 0 ]; then
    echo "both negative controls fired: the measurement turns red when it should"
else
    echo "a negative control did NOT fire: the measurement is not sensitive to the mutation"
fi
exit "$FAIL"
