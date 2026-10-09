#!/bin/sh
# run-negative-control.sh - digest-mutation RED/GREEN control for warc work.
# Mutates payload_digest in src/warc/records.rs, runs a named test, restores,
# re-runs, and records the exit code at each step.
set -u
LOG=.box-stage/negative-control.log
mkdir -p .box-stage
exec >"$LOG" 2>&1
echo "=== run-negative-control.sh START $(date -u +%Y-%m-%dT%H:%M:%SZ) ==="
echo "HEAD: $(git rev-parse HEAD)"

# The negative control: revert the digest computation so it returns a fixed
# wrong string. The function `payload_digest` in src/warc/records.rs currently
# returns `sha256:<BASE32 of SHA256 of payload>`. We change it to return the
# literal string `sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAA` (a valid-format but
# wrong digest), which the `corrupted_digest_is_detected` test will catch
# because the clean record's own `verify_payload_digest` will fail.
TARGET_FILE=src/warc/records.rs
BACKUP=.box-stage/records.rs.backup
cp "$TARGET_FILE" "$BACKUP"
echo "backup: $BACKUP"

# Apply the mutation with sed: replace the body of `payload_digest` so it
# returns a wrong digest. The function as it stands is:
#     pub(crate) fn payload_digest(payload: &[u8]) -> String {
#         digest_label(&Sha256::digest(payload))
#     }
# We change it to:
#     pub(crate) fn payload_digest(_payload: &[u8]) -> String {
#         "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string()
#     }
python3 - <<'PY'
import re, pathlib
p = pathlib.Path("src/warc/records.rs")
src = p.read_text()
new = re.sub(
    r"pub\(crate\) fn payload_digest\(payload: &\[u8\]\) -> String \{\s*\n\s*digest_label\(&Sha256::digest\(payload\)\)\s*\n\s*\}",
    'pub(crate) fn payload_digest(_payload: &[u8]) -> String {\n    "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_string()\n}',
    src,
    count=1,
)
assert new != src, "mutation pattern did not match"
p.write_text(new)
print("mutation applied")
PY

echo
echo "----- RED step: cargo test payload_digest, with the mutation -----"
date -u +%Y-%m-%dT%H:%M:%SZ
timeout 900 sh -c 'cargo test -p webfold --lib warc::records::corrupted_digest_is_detected 2>&1 | tail -40'
RED_RC=$?
echo "red_exit=$RED_RC"

# Restore.
cp "$BACKUP" "$TARGET_FILE"
echo
echo "----- GREEN step: cargo test payload_digest, restored -----"
date -u +%Y-%m-%dT%H:%M:%SZ
timeout 900 sh -c 'cargo test -p webfold --lib warc::records::corrupted_digest_is_detected 2>&1 | tail -40'
GREEN_RC=$?
echo "green_exit=$GREEN_RC"

# Verify file is back to clean.
if diff -q "$BACKUP" "$TARGET_FILE" >/dev/null; then
  echo "restore_ok=yes"
else
  echo "restore_ok=no"
fi

echo
if [ "$RED_RC" -ne 0 ] && [ "$GREEN_RC" -eq 0 ]; then
  echo "CONTROL: PASS (red=$RED_RC green=$GREEN_RC)"
  echo "=== run-negative-control.sh PASS $(date -u +%Y-%m-%dT%H:%M:%SZ) ==="
  exit 0
else
  echo "CONTROL: FAIL (red=$RED_RC green=$GREEN_RC — expected non-zero / zero)"
  echo "=== run-negative-control.sh FAIL $(date -u +%Y-%m-%dT%H:%M:%SZ) ==="
  exit 1
fi
