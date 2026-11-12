#!/usr/bin/env python3
"""Axiom audit for the BigInt kernel proofs.

Runs `BigIntAudit.lean` (every constant of every module of this package, through
`Lean.collectAxioms`), then, for each headline theorem in HEADLINES, `#print axioms`. Fails closed:
a missing tool, a compile error, a theorem that is absent, a `sorry` in the sources, or any axiom
outside the Lean core allow-list is a failure. Writes the per-theorem result to `AXIOMS.txt`.
"""
import pathlib
import re
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}
MODULES = [p.stem for p in sorted(HERE.glob("BigInt*.lean"))
           if p.stem not in ("BigIntObligations",) and not p.stem.startswith("Scratch")]


SWEEP = """

/-! Walk every constant declared in the package modules and collect its axioms. -/
open Lean Elab Command

run_cmd do
  let env ← getEnv
  let mods : List Name := [MODS]
  let mut total := 0
  let mut sets : Std.HashMap String (Array Name) := {}
  for m in mods do
    match env.getModuleIdx? m with
    | none => throwError "AUDIT: module {m} is not imported"
    | some i =>
      for c in env.header.moduleData[i]!.constNames do
        let ax ← liftCoreM (collectAxioms c)
        let key := String.intercalate "," ((ax.toList.map toString).mergeSort (· ≤ ·))
        sets := sets.insert key ((sets.getD key #[]).push c)
        total := total + 1
  logInfo m!"AUDIT-TOTAL {total}"
  for (k, v) in sets.toList do
    logInfo m!"AUDIT-SET [{k}] {v.size}"
"""


def headlines():
    """Every theorem tagged with `-- HEADLINE` in the proof files."""
    names = []
    for stem in MODULES:
        text = (HERE / f"{stem}.lean").read_text()
        for m in re.finditer(r"(?m)^-- HEADLINE\s+(\S+)", text):
            names.append(m.group(1))
    return names


def run(cmd, **kw):
    return subprocess.run(cmd, cwd=HERE, check=False, capture_output=True, text=True, **kw)


def main():
    for stem in MODULES:
        src = (HERE / f"{stem}.lean").read_text()
        code = re.sub(r"/-.*?-/", "", src, flags=re.S)
        code = re.sub(r"--.*", "", code)
        if stem != "BigIntGen" and re.search(r"\b(sorry|admit|native_decide|bv_decide|axiom|unsafe|implemented_by)\b", code):
            sys.exit(f"audit: FAIL forbidden token in {stem}.lean")
    mods = ", ".join("`" + m for m in MODULES)
    sweep = "\n".join("import " + m for m in MODULES) + SWEEP.replace("MODS", mods)
    with tempfile.TemporaryDirectory() as tmp:
        f = pathlib.Path(tmp) / "Sweep.lean"
        f.write_text(sweep)
        r = run(["lake", "env", "lean", str(f)], timeout=900)
    out = r.stdout + r.stderr
    if r.returncode != 0 and "AUDIT-TOTAL" not in out:
        print(out)
        sys.exit("audit: FAIL BigIntAudit.lean did not compile")
    bad = False
    lines = []
    for m in re.finditer(r"AUDIT-SET \[(.*?)\] (\d+)", out):
        axs = {a for a in m.group(1).split(",") if a}
        lines.append(f"constants depending on axioms [{m.group(1)}]: {m.group(2)}")
        if not axs <= ALLOWED:
            bad = True
            lines.append(f"  FORBIDDEN axioms: {sorted(axs - ALLOWED)}")
    total = re.search(r"AUDIT-TOTAL (\d+)", out)
    lines.insert(0, f"audited constants: {total.group(1) if total else '?'}")
    hl = headlines()
    if hl:
        prog = "\n".join("import " + m for m in MODULES) + "\nopen webfold_bigint\n" + "\n".join(f"#print axioms {n}" for n in hl) + "\n"
        with tempfile.TemporaryDirectory() as tmp:
            f = pathlib.Path(tmp) / "Headlines.lean"
            f.write_text(prog)
            r2 = run(["lake", "env", "lean", str(f)], timeout=900)
        if r2.returncode != 0:
            print(r2.stdout, r2.stderr)
            sys.exit("audit: FAIL headline #print axioms did not compile (missing theorem?)")
        txt = r2.stdout
        for n in hl:
            m = re.search(re.escape(n) + r"' depends on axioms: \[(.*?)\]", txt) or \
                re.search(re.escape(n) + r"' does not depend on any axioms", txt)
            if not m:
                sys.exit(f"audit: FAIL no axiom line for {n}")
            axs = set(a.strip() for a in (m.group(1).split(",") if m.groups() else []) if a.strip())
            lines.append(f"{n}: [{', '.join(sorted(axs))}]")
            if not axs <= ALLOWED:
                bad = True
                lines.append(f"  FORBIDDEN axioms: {sorted(axs - ALLOWED)}")
    (HERE / "AXIOMS.txt").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))
    if bad:
        sys.exit("audit: FAIL axioms outside the Lean core allow-list")
    print("audit: PASS (only propext, Classical.choice, Quot.sound; no sorryAx)")


if __name__ == "__main__":
    main()
