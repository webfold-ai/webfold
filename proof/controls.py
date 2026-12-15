#!/usr/bin/env python3
"""Negative controls for source identity, runtime sharing and empty axiom cones."""
import contextlib
import os
import pathlib
import signal
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def run(command, budget, expected=0, marker=None, env=None):
    result = subprocess.run(command, cwd=ROOT, text=True, capture_output=True, timeout=budget, env=env)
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
             'lean-toolchain', 'audit.py', 'AcquisitionMath.lean',
             'AcquisitionStateMath.lean', 'AcquisitionProofs.lean',
             'AcquisitionAudit.lean', 'MoliSpec.lean', 'MoliProofs.lean')
    with tempfile.TemporaryDirectory(prefix='webfold-clean-proof-') as tmp:
        for filename in files:
            shutil.copyfile(ROOT / 'proof' / filename, pathlib.Path(tmp) / filename)
        result = subprocess.run(['python3', 'audit.py'], cwd=tmp, capture_output=True,
                                text=True, timeout=180)
        if result.returncode or 'AXIOM AUDIT PASS:' not in result.stdout:
            raise RuntimeError(f'Fresh proof build failed:\n{result.stdout}{result.stderr}')
    print('PASS: fresh proof build and audit without cached Webfold modules; pinned package sources permitted.', flush=True)
    audit = ['python3', 'proof/audit.py']
    regen = ['./proof/regen.sh', '--check']
    run(regen, 240)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    # The Template runtime assertion moved out of cargo reach with the crate
    # split (it survives in the harness as proof/extract_algebra.rs::tests).
    acquisition_regen = ['./proof/regen_acquisition.sh', '--check']
    run(acquisition_regen, 180)
    acquisition_source = ROOT / 'src/crates/webfold-core/src/acquisition/core.rs'
    acquisition_model = ROOT / 'proof/AcquisitionMath.lean'
    original_model = acquisition_model.read_bytes()
    try:
        with mutated(acquisition_source, 'remaining > 0 && authorized',
                     'remaining > 1 && authorized'):
            run(['./proof/regen_acquisition.sh'], 180)
            run(audit, 180, expected=1, marker='AcquisitionProofs.lean')
            print('PASS: executing acquisition-source mutation fails fresh refinement.', flush=True)
    finally:
        acquisition_model.write_bytes(original_model)
    run(acquisition_regen, 180)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    coordinator_source = ROOT / 'src/crates/webfold-core/src/acquisition/coordinator.rs'
    formal_logs = ROOT / os.environ.get('WEBFOLD_PROOF_CONTROL_LOGS', 'benchmarks/review/repairs/current-proof-controls')
    formal_logs.mkdir(parents=True, exist_ok=True)
    original_model = acquisition_model.read_bytes()
    try:
        with mutated(coordinator_source,
                     '(Empty, CanNavigate) => OpenApiThenDomNavigation,',
                     '(Empty, CanNavigate) => DomNavigation,'):
            run(['./proof/regen_acquisition.sh'], 180)
            output = run(audit, 180, expected=1, marker='AcquisitionProofs.lean')
            (formal_logs / 'selector-source-mutant.log').write_text(output)
            print('PASS: executing selector mutation fails regenerated refinement.', flush=True)
    finally:
        acquisition_model.write_bytes(original_model)
    run(acquisition_regen, 180)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    # Numeric enum representation is deliberately outside the admitted named-
    # variant model. This equivalent classifier forces an actual integer read.
    with mutated(coordinator_source,
                 'match (kind, capability) {',
                 'let kind = if kind as u8 == 0 { ResponseKind::Clean } else { kind };\n    match (kind, capability) {'):
        output = run(['./proof/regen_acquisition.sh'], 180, expected=1,
                     marker='Unsupported numeric discriminant use')
        (formal_logs / 'numeric-discriminant-mutant.log').write_text(output)
        print('PASS: numeric enum discriminant use fails extraction admission.', flush=True)
    run(acquisition_regen, 180)
    # Invoke the real generator, then corrupt only its emitted scope. These
    # controls exercise the complete-body guard rather than def-name discovery.
    real_aeneas = os.environ.get('WEBFOLD_AENEAS', '/home/socol/Workspace/aeneas/bin/aeneas')
    with tempfile.TemporaryDirectory(prefix='webfold-enum-admission-') as tmp:
        for label, addition in (
                ('trailing-command', '#check Nat'),
                ('unregistered-abbrev', 'abbrev rogue_extra : Type := Nat')):
            wrapper = pathlib.Path(tmp) / (label + '.py')
            wrapper.write_text(
                '#!' + sys.executable + '\n'
                'import pathlib, subprocess, sys\n'
                'args = sys.argv[1:]\n'
                'result = subprocess.run([' + repr(real_aeneas) + ', *args])\n'
                'if result.returncode: raise SystemExit(result.returncode)\n'
                "path = pathlib.Path(args[args.index('-dest') + 1]) / 'WebfoldAcquisition.lean'\n"
                'text = path.read_text()\n'
                "anchor = 'end webfold_acquisition'\n"
                'assert text.count(anchor) == 1\n'
                'path.write_text(text.replace(anchor, ' + repr(addition + '\n') + ' + anchor))\n')
            wrapper.chmod(0o700)
            clean_model = acquisition_model.read_bytes()
            output = run(['./proof/regen_acquisition.sh'], 180, expected=1,
                         marker='Unsupported or unaccounted generated body text',
                         env={**os.environ, 'WEBFOLD_AENEAS': str(wrapper)})
            (formal_logs / (label + '.log')).write_text(output)
            assert acquisition_model.read_bytes() == clean_model, 'Rejected emission changed the checked model'
            print(f'PASS: generated {label} fails complete-body admission.', flush=True)
    run(acquisition_regen, 180)
    with mutated(ROOT / 'proof/AcquisitionProofs.lean',
                 'theorem selector_refusal_witness :',
                 'theorem selector_refusal_witness_removed :'):
        output = run(audit, 180, expected=1, marker='Missing acquisition contract')
        (formal_logs / 'required-selector-witness-deletion.log').write_text(output)
        print('PASS: required selector witness deletion fails audit.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    source = ROOT / 'proof/extract_algebra_parts/core.rs'
    with mutated(source, 'a.wrapping_add(b)', 'a.wrapping_sub(b)'):
        run(regen, 240, expected=1, marker='wrapping_sub')
        print('PASS: shared Rust mutation makes regeneration RED.', flush=True)
    run(regen, 240)
    # The harness copy under proof/ and the production html_extract are separate
    # files since the crate split, so mutating the harness cannot fail a runtime
    # test; the production kernel's runtime controls are Control 3 and the
    # parser controls above.
    aria_policy_runtime = ['cargo', 'test', '--locked', '--test', 'aria_policy_review']
    run(aria_policy_runtime, 180, marker='6 passed')
    with mutated(source, 'explicit_hidden || (aria_hidden_true && !include_aria_hidden)',
                 'explicit_hidden || aria_hidden_true'):
        run(regen, 240, expected=1, marker='else ok aria_hidden_true')
        print('PASS: shared ARIA policy mutation makes regeneration RED.', flush=True)
        run(aria_policy_runtime, 180, expected=101, marker='test result: FAILED')
        print('PASS: same ARIA mutation fails real extraction assertions.', flush=True)
    run(regen, 240)
    run(aria_policy_runtime, 180, marker='6 passed')
    proofs = ROOT / 'proof/WebfoldProofs.lean'
    with mutated(proofs, 'end WebfoldProofs',
                 'theorem audit_control : True := Classical.choice ⟨True.intro⟩\nend WebfoldProofs'):
        output = run(audit, 180, expected=1, marker='AXIOM AUDIT FAILED: WebfoldProofs.audit_control')
        if 'Classical.choice' not in output:
            raise RuntimeError('Axiom mutant did not reach the expected dependency')
        print('PASS: a newly declared axiom-dependent theorem makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    for declaration in (
        '  theorem indented_control : True := Classical.choice ⟨True.intro⟩',
        '@[simp] theorem attributed_control : True := Classical.choice ⟨True.intro⟩',
        'noncomputable instance choice_control : Inhabited (Nonempty Nat → Nat) := ⟨Classical.choice⟩',
    ):
        with mutated(proofs, 'end WebfoldProofs', declaration + '\nend WebfoldProofs'):
            output = run(audit, 180, expected=1, marker='AXIOM AUDIT FAILED:')
            if 'Classical.choice' not in output:
                raise RuntimeError('Declaration-shape mutant did not reach Classical.choice')
            print('PASS: indentation, attributes or instance cannot hide axiom use.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    with mutated(proofs, 'theorem ssrf_cloud_metadata_blocked :',
                 'theorem removed_cloud_contract :'):
        run(audit, 180, expected=1, marker='Missing contracts:')
        print('PASS: deleting a required headline contract makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    with mutated(proofs, 'theorem template_freq_add_assoc_no_overflow ',
                 'theorem removed_frequency_associativity '):
        run(audit, 180, expected=1, marker='Missing contracts: WebfoldProofs.template_freq_add_assoc_no_overflow')
        print('PASS: deleting bounded associativity makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    with mutated(proofs, 'theorem aria_policy_nonvacuous ',
                 'theorem removed_aria_policy_nonvacuous '):
        run(audit, 180, expected=1, marker='Missing contracts: WebfoldProofs.aria_policy_nonvacuous')
        print('PASS: deleting ARIA nonvacuity makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    flow = ROOT / 'proof/WebExtractionFlow.lean'
    with mutated(flow, 'theorem eval_total ', 'theorem removed_eval_total '):
        run(audit, 180, expected=1, marker='Missing contracts: WebExtraction.eval_total')
        print('PASS: deleting a required flow-model contract makes the audit RED.', flush=True)
    run(audit, 180, marker='AXIOM AUDIT PASS:')
    print('PASS: all formal controls restored GREEN.', flush=True)


def terminated(_signum, _frame):
    raise SystemExit('Formal controls interrupted; restoring current mutation.')


if __name__ == '__main__':
    signal.signal(signal.SIGTERM, terminated)
    main()
