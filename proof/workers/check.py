#!/usr/bin/env python3
"""Extract executing Worker lifecycle kernels, preserve bodies, build proofs and audit axioms."""
import argparse
import difflib
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
ROOTS = ['timer_eligible', 'record_eligible', 'next_counter', 'pending_after', 'session_alive']


def run(command, cwd, expected=0):
    p = subprocess.run(command, cwd=cwd, text=True, stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, timeout=120)
    if p.returncode != expected:
        raise RuntimeError(f"{' '.join(map(str, command))}\n{p.stdout}")
    return p.stdout


def extract(root, scratch):
    wrapper = (root / 'proof/extract_workers.rs').read_text()
    assert '#[path = "../src/acquisition/session.rs"]\npub mod session;' in wrapper, 'wrapper must include production source directly'
    charon = os.environ.get('WEBFOLD_CHARON', str(Path.home() / 'Workspace/aeneas/charon/bin/charon'))
    aeneas = os.environ.get('WEBFOLD_AENEAS', str(Path.home() / 'Workspace/aeneas/bin/aeneas'))
    llbc = scratch / 'workers.llbc'
    run([charon, 'rustc', '--sysroot', 'default', '--preset', 'aeneas', '--dest-file', str(llbc),
         *[part for name in ROOTS for part in ['--start-from', f'crate::session::{name}']],
         '--', '--crate-type', 'lib', '--crate-name', 'workers', '--edition=2021',
         'proof/extract_workers.rs'], root)
    output = run([aeneas, '-backend', 'lean', '-namespace', 'workers', '-dest', str(scratch),
                  '-warnings-as-errors', '-no-progress-bar', str(llbc)], root)
    if 'unknown definitions' in output:
        raise RuntimeError(output)
    raw = (scratch / 'Workers.lean').read_text()
    assert raw.count('public import Aeneas') == 1
    assert raw.count('open Aeneas Aeneas.Std Result ControlFlow Error') == 1
    assert re.findall(r'^def session\.(\w+)', raw, re.M) == ROOTS, 'extraction root inventory changed'
    assert len(re.findall(r"Source: 'proof/../src/acquisition/session.rs'", raw)) == len(ROOTS)
    assert not re.search(r'\b(axiom|sorry|opaque|extern|partial_fixpoint|noncomputable)\b', raw)
    assert 'core.' not in raw, 'unexpected external primitive needs review'
    # Only reviewed support import/open and linter commands change. Definition bodies are verbatim.
    adapted = raw.replace('public import Aeneas', 'public import Constructive').replace(
        'open Aeneas Aeneas.Std Result ControlFlow Error',
        'open WebfoldModel WebfoldModel.Std Result Error')
    adapted = '\n'.join(line for line in adapted.split('\n') if not line.startswith('set_option linter.'))
    assert adapted.split('namespace workers\n')[1] == raw.split('namespace workers\n')[1]
    print('Charon sha256:', hashlib.sha256(Path(charon).read_bytes()).hexdigest())
    print('Aeneas sha256:', hashlib.sha256(Path(aeneas).read_bytes()).hexdigest())
    return adapted


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--write', action='store_true')
    mode.add_argument('--check', action='store_true')
    mode.add_argument('--control', action='store_true')
    args = parser.parse_args()
    cache = Path.home() / '.cache/webfold-workers-proof'
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as directory:
        scratch = Path(directory)
        if args.control:
            mutant = scratch / 'mutant'
            (mutant / 'src/acquisition').mkdir(parents=True)
            (mutant / 'proof/workers').mkdir(parents=True)
            source = (ROOT / 'src/acquisition/session.rs').read_text()
            assert source.count('if !open') == 3
            (mutant / 'src/acquisition/session.rs').write_text(source.replace('if !open', 'if open', 1))
            for name in ['Constructive.lean', 'WorkersProofs.lean', 'WorkersAudit.lean', 'extract_workers.rs', 'lean-toolchain']:
                shutil.copy2(ROOT / 'proof' / name, mutant / 'proof' / name)
            shutil.copy2(ROOT / 'proof/workers/lakefile.lean', mutant / 'proof/workers/lakefile.lean')
            (mutant / 'proof/WorkersMath.lean').write_text(extract(mutant, scratch))
            p = subprocess.run(['lake', 'build'], cwd=mutant / 'proof/workers', text=True,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
            assert p.returncode != 0 and 'WorkersProofs.lean' in p.stdout, p.stdout
            print(p.stdout)
            print('PASS: inverting the executing closed-session guard breaks its extracted Lean contract')
            return
        adapted = extract(ROOT, scratch)
        destination = ROOT / 'proof/WorkersMath.lean'
        if args.write:
            destination.write_text(adapted)
        elif destination.read_text() != adapted:
            raise RuntimeError(''.join(difflib.unified_diff(destination.read_text().splitlines(True),
                                                        adapted.splitlines(True))))
        print(run(['lake', 'build'], ROOT / 'proof/workers'))
        print('PASS: fresh production extraction, lifecycle proofs and axiom audit')


if __name__ == '__main__':
    main()
