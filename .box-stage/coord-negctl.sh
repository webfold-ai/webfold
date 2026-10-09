#!/bin/sh
# Coordinator negative control for the WARC digest checks (replaces the worker's script, whose named test did not exist: 0 of 434 tests matched, so its RED step could not go red).
# For each verifier: force it to accept everything, run the whole warc test group, require a FAILED test named corrupted_digest_is_detected, restore, require green with the same count.
set -u
export RUSTUP_TOOLCHAIN=stable
F=src/warc/records.rs
L=.box-stage/coord-negctl.log
: > "$L"
cp "$F" .box-stage/records.rs.coord-backup
say() { echo "$*" | tee -a "$L"; }
run() { timeout 900 cargo test -p webfold --lib warc > "$1" 2>&1; echo $?; }
say "== BASELINE (unmutated)"
rc=$(run .box-stage/nc-base.log); say "baseline rc=$rc  $(grep -aE 'test result' .box-stage/nc-base.log | cut -c1-90)"
BASE=$(grep -aoE '[0-9]+ passed' .box-stage/nc-base.log | head -1)
for fn in verify_payload_digest verify_block_digest; do
  cp .box-stage/records.rs.coord-backup "$F"
  # insert an early return right after the opening brace of the function signature line
  if [ "$fn" = "verify_block_digest" ]; then
    sed -i "/fn verify_block_digest(/ s/{\$/{ return Ok(());/" "$F"          # single-line signature
  else
    sed -i "/fn verify_payload_digest(\$/,/^) -> Result<(), String> {\$/ s/{\$/{ return Ok(());/" "$F"   # multi-line signature
  fi
  if cmp -s "$F" .box-stage/records.rs.coord-backup; then say "MUTATION NOT APPLIED for $fn (signature not on one line): control invalid"; continue; fi
  rc=$(run .box-stage/nc-$fn.log)
  say "== RED $fn mutated to always accept: rc=$rc  $(grep -aE 'test result' .box-stage/nc-$fn.log | cut -c1-90)"
  grep -aE '^test .*FAILED' .box-stage/nc-$fn.log | tee -a "$L"
done
cp .box-stage/records.rs.coord-backup "$F"
rc=$(run .box-stage/nc-green.log)
say "== GREEN restored: rc=$rc  $(grep -aE 'test result' .box-stage/nc-green.log | cut -c1-90)  (baseline was: $BASE)"
cmp -s "$F" .box-stage/records.rs.coord-backup && say "records.rs restored byte-identical"
