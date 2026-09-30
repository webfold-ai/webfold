#!/usr/bin/env python3
"""Audit every explicitly declared mathematical root, including private lemmas.

Lean's generated constructor convenience lemmas (e.g. injEq) are not roots;
any dependency on them is still traversed by Lean.collectAxioms. There is no
axiom allowlist. Compilation, missing roots and timeout all fail closed.
"""
import pathlib
import re
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent
FILES = ('Constructive.lean', 'WebfoldMath.lean', 'WebfoldProofs.lean', 'WebExtractionFlow.lean')
KERNELS = set('template_freq_add is_chrome keep_content is_drop_tag to_lowercase_ascii is_safe_public_ipv4 mix2_guard_active retry_step must_escalate'.split())
CONTRACTS = set('template_freq_add_comm template_freq_add_zero chrome_content_orthogonal ssrf_loopback_blocked ssrf_cloud_metadata_blocked ssrf_rfc1918_10_blocked ssrf_rfc1918_192_blocked content_tag_not_dropped mix2_guard_rejects_identical mix2_guard_accepts_distinct retry_step_zero escalate_when_blocked escalate_when_thin no_escalate_when_clean_and_dense'.split())


def without_comments(source):
    depth, i, out = 0, 0, []
    while i < len(source):
        if source.startswith('/-', i):
            depth += 1
            i += 2
        elif depth and source.startswith('-/', i):
            depth -= 1
            i += 2
        elif not depth and source.startswith('--', i):
            end = source.find('\n', i)
            i = len(source) if end < 0 else end
        else:
            out.append(source[i] if not depth or source[i] == '\n' else ' ')
            i += 1
    if depth:
        raise RuntimeError('Unclosed Lean comment')
    return ''.join(out)


def roots():
    names = []
    for filename in FILES:
        namespace = []
        for line in without_comments((ROOT / filename).read_text()).splitlines():
            if m := re.fullmatch(r'namespace ([\w.]+)', line):
                namespace.append(m[1])
            elif m := re.fullmatch(r'end ([\w.]+)', line):
                if not namespace or namespace.pop() != m[1]:
                    raise RuntimeError(f'Unrecognized namespace boundary: {line}')
            elif m := re.match(r'^(?:(?:private|protected|noncomputable|unsafe) )*(?:def|abbrev|theorem|inductive|structure|axiom|opaque) ([\w.]+)', line):
                names.append('.'.join(namespace + [m[1]]))
        if namespace:
            raise RuntimeError(f'Unclosed namespace: {filename}')
    required = {'webfold_math.' + n for n in KERNELS} | {'WebfoldProofs.' + n for n in CONTRACTS}
    if required - set(names):
        raise RuntimeError(f'Missing contracts: {sorted(required - set(names))}')
    if len(names) != len(set(names)):
        raise RuntimeError('Duplicate root names')
    return names


def main():
    names = roots()
    subprocess.run(['lake', 'build'], cwd=ROOT, check=True, timeout=180)
    declarations = ', '.join('`' + name for name in names)
    program = '''import WebfoldProofs
open Lean Elab Command
run_cmd do
  let env ← getEnv
  let names := #[ROOT_NAMES]
  for name in names do
    let candidates := env.constants.toList.filter fun (actual, _) =>
      actual == name || privateToUserName? actual == some name
    unless candidates.length == 1 do throwError "Missing/ambiguous audit root: {name}"
    let actual := candidates.head!.1
    let axioms ← collectAxioms actual
    unless axioms.isEmpty do throwError "AXIOM AUDIT FAILED: {name}: {axioms}"
  logInfo m!"AXIOM AUDIT PASS: {names.size} explicit roots; empty transitive axiom sets (including sorryAx)."
'''.replace('ROOT_NAMES', declarations)
    with tempfile.TemporaryDirectory(prefix='webfold-axioms-') as tmp:
        path = pathlib.Path(tmp) / 'Audit.lean'
        path.write_text(program)
        subprocess.run(['lake', 'env', 'lean', str(path)], cwd=ROOT, check=True, timeout=90)


if __name__ == '__main__':
    main()
