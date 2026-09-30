#!/usr/bin/env python3
"""Negative controls for source identity, runtime sharing and empty axiom cones."""
import contextlib
import pathlib
import signal
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def run(command, budget, expected=0, marker=None):
    result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True, timeout=budget)
    output = result.stdout + result.stderr
    if result.returncode != expected or (marker and marker not in output):
        raise RuntimeError(f'{command}: exit {result.returncode}, expected {expected}\n{output}')
    return output


@contextlib.contextmanager
def mutated(path, old, new):
    original = path.read_text()
    if original.count(old) != 1:
        raise RuntimeError(f'Mutation target must be unique: {path}')
    try:
        path.write_text(original.replace(old, new))
        yield
    finally:
        path.write_text(original)


def main():
    # No copied build products: missing module roots must fail on a fresh checkout.
    files = ('Constructive.lean', 'WebfoldMath.lean', 'WebfoldProofs.lean',
             'WebExtractionFlow.lean', 'lakefile.lean', 'lake-manifest.json',
             'lean-toolchain', 'audit.py')
    with tempfile.TemporaryDirectory(prefix='webfold-clean-proof-') as tmp:
        for filename in files:
            shutil.copyfile(ROOT / 'proof' / filename, pathlib.Path(tmp) / filename)
        result = subprocess.run(['python3', 'audit.py'], cwd=tmp, capture_output=True,
                                text=True, timeout=180)
        if result.returncode or 'AXIOM AUDIT PASS:' not in result.stdout:
            raise RuntimeError(f'Fresh proof build failed:\n{result.stdout}{result.stderr}')
    print('PASS: fresh proof build and audit without cached modules or external packages.', flush=True)
    audit = ['python3', 'proof/audit.py']
    regen = ['./proof/regen.sh', '--check']
    runtime = ['cargo', 'test', '--locked', '--lib',
               'html_extract::algebra::tests::template_runtime_uses_modular_kernel', '--', '--exact']
    run(regen, 240)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    run(runtime, 180, marker='1 passed')
    source = ROOT / 'proof/extract_algebra.rs'
    with mutated(source, 'a.wrapping_add(b)', 'a.wrapping_sub(b)'):
        run(regen, 240, expected=1, marker='wrapping_sub')
        print('PASS: shared Rust mutation makes regeneration RED.', flush=True)
        run(runtime, 180, expected=101,
            marker='test html_extract::algebra::tests::template_runtime_uses_modular_kernel ... FAILED')
        print('PASS: same mutation fails the runtime Template assertion.', flush=True)
    run(regen, 240)
    run(runtime, 180, marker='1 passed')
    proofs = ROOT / 'proof/WebfoldProofs.lean'
    with mutated(proofs, 'end WebfoldProofs',
                 'theorem audit_control : True := Classical.choice ⟨True.intro⟩\nend WebfoldProofs'):
        output = run(audit, 180, expected=1, marker='AXIOM AUDIT FAILED: WebfoldProofs.audit_control')
        if 'Classical.choice' not in output:
            raise RuntimeError('Axiom mutant did not reach the expected dependency')
        print('PASS: a newly declared axiom-dependent theorem makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    with mutated(proofs, 'theorem ssrf_cloud_metadata_blocked :',
                 'theorem removed_cloud_contract :'):
        run(audit, 180, expected=1, marker='Missing contracts:')
        print('PASS: deleting a required headline contract makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    print('PASS: all formal controls restored GREEN.', flush=True)


def terminated(_signum, _frame):
    raise SystemExit('Formal controls interrupted; restoring current mutation.')


if __name__ == '__main__':
    signal.signal(signal.SIGTERM, terminated)
    main()
