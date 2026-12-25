#!/usr/bin/env python3
"""Finite mutation controls for budgeted, typed tiered acquisition.

Mutants must compile, reach their named integration-test assertion, and exit 101.
Each source file is restored byte-for-byte after its mutant. The shared Cargo lane
is held for the whole run and the complete invocation is bounded to ten minutes.
"""
from __future__ import annotations

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
MAX_WHOLE_INVOCATION_SECONDS = 600
PER_GATE_TIMEOUT_SECONDS = 180
LOCK_PATH = Path('/tmp/webfold-repair-cargo.lock')

# (label, source path, unique clean anchor, mutant replacement, test crate,
#  exact test name, assertion/effect marker)
FAULTS = [
    (
        'selector-empty-prefers-specification',
        'src/crates/webfold-core/src/acquisition/coordinator.rs',
        '(Empty, CanNavigate) => OpenApiThenDomNavigation,',
        '(Empty, CanNavigate) => DomNavigation,',
        'redoc_acquisition_review',
        'strategy_selection_covers_every_response_and_runtime_capability_pair',
        'assertion',
    ),
    (
        'selector-conversion-only-refuses-navigation',
        'src/crates/webfold-core/src/acquisition/coordinator.rs',
        '(Blocked, ConversionOnly) => RefuseBlocked,',
        '(Blocked, ConversionOnly) => DomNavigation,',
        'redoc_acquisition_review',
        'strategy_selection_covers_every_response_and_runtime_capability_pair',
        'assertion',
    ),
    (
        'actual-dispatch-bypasses-selector',
        'src/lib.rs',
        'let strategy = crate::acquisition::coordinator::select_strategy(response_kind, capability);',
        'let strategy = crate::acquisition::coordinator::Strategy::ReturnMarkdown;',
        'redoc_acquisition_review',
        'budgeted_scrape_fetches_and_renders_only_the_selected_operation',
        'dispatcher did not recover requested operation',
    ),
    (
        'budget-zero-threshold',
        'src/crates/webfold-core/src/acquisition/core.rs',
        'remaining > 0 && authorized',
        'remaining > 1 && authorized',
        'acquisition_core_review',
        'scalar_budget_kernels_preserve_unspent_and_unauthorized_budget',
        'assertion',
    ),
    (
        'budget-reservation-charge',
        'src/crates/webfold-core/src/acquisition/core.rs',
        'remaining - 1',
        'remaining',
        'acquisition_core_review',
        'scalar_budget_kernels_preserve_unspent_and_unauthorized_budget',
        'assertion',
    ),
    (
        'initial-budget-guard-placement',
        'src/lib.rs',
        'if !crate::acquisition::core::action_eligible(action_budget, true) {',
        'if false {',
        'acquisition_core_review',
        'action_budget_bounds_initial_and_selected_operation_fetches',
        'zero budget must refuse before the initial backend fetch',
    ),
    (
        'empty-fallback-budget-guard-placement',
        'src/lib.rs',
        '// Non-Redoc empty pages retain the existing client-rendering fallback.\n                        if !crate::acquisition::core::action_eligible(remaining, true) {',
        '// Non-Redoc empty pages retain the existing client-rendering fallback.\n                        if false {',
        'acquisition_core_review',
        'empty_fallback_budget_one_refuses_before_headless_navigation',
        'empty fallback navigation bypassed exhausted action budget',
    ),
    (
        'blocked-fallback-budget-guard-placement',
        'src/lib.rs',
        '// Tier 2 Escalation (Headless Browser with Stealth)\n                #[cfg(feature = "native")]\n                {\n                    used_headless = true;\n                    if !crate::acquisition::core::action_eligible(remaining, true) {',
        '// Tier 2 Escalation (Headless Browser with Stealth)\n                #[cfg(feature = "native")]\n                {\n                    used_headless = true;\n                    if false {',
        'acquisition_core_review',
        'blocked_fallback_budget_one_refuses_before_headless_navigation',
        'blocked fallback navigation bypassed exhausted action budget',
    ),
    (
        'redoc-secondary-budget-guard',
        'src/crates/webfold-core/src/acquisition/redoc.rs',
        'if !crate::acquisition::core::action_eligible(*remaining, true) {',
        'if false {',
        'acquisition_core_review',
        'action_budget_bounds_initial_and_selected_operation_fetches',
        'secondary budget guard allowed an unreserved specification fetch',
    ),
    (
        'initial-request-fragment-strip',
        'src/lib.rs',
        "let request_url = url.split('#').next().unwrap_or(url);\n        let fetched = self.backend.fetch_with_metadata(request_url, &opts).await?;",
        'let request_url = url;\n        let fetched = self.backend.fetch_with_metadata(request_url, &opts).await?;',
        'cli_acquisition_review',
        'selected_scrape_strips_the_fragment_before_the_backend_sees_it',
        'assertion',
    ),
    (
        'cli-tiered-url-route',
        'src/main.rs',
        'if args[1] == "scrape"\n                && (src.starts_with("https://") || src.starts_with("http://"))\n                && !arg_present(&args, "--json")\n            {',
        'if false\n            {',
        'cli_acquisition_review',
        'shipped_cli_refuses_loopback_without_contacting_fixture',
        'tiered URL route must refuse loopback before transport',
    ),
    (
        'cli-deadline-plus-five-seconds',
        'src/acquisition/cli.rs',
        'std::time::Duration::from_secs(u64::from(timeout)),\n            engine.scrape_tiered_with_budget(url, budget),',
        'std::time::Duration::from_secs(u64::from(timeout) + 5),\n            engine.scrape_tiered_with_budget(url, budget),',
        'cli_acquisition_review',
        'actual_cli_deadline_bounds_slow_https_acquisition',
        'CLI deadline must reject late HTTPS content',
    ),
]

BASELINE_TESTS = [
    'redoc_acquisition_review',
    'acquisition_core_review',
    'cli_acquisition_review',
    'cli_review',
]


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def cargo_command(test_crate: str, test_name: str | None = None) -> list[str]:
    command = ['cargo', 'test', '--locked', '--test', test_crate]
    if test_name:
        command.extend([test_name, '--', '--exact'])
    return command


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path)
    parser.add_argument(
        '--max-seconds', type=int, default=MAX_WHOLE_INVOCATION_SECONDS,
        help=f'whole-run wall bound, at most {MAX_WHOLE_INVOCATION_SECONDS}',
    )
    args = parser.parse_args()
    if not 1 <= args.max_seconds <= MAX_WHOLE_INVOCATION_SECONDS:
        parser.error(f'--max-seconds must be between 1 and {MAX_WHOLE_INVOCATION_SECONDS}')

    paths = {ROOT / fault[1] for fault in FAULTS}
    originals: dict[Path, bytes] = {}
    originals_sha: dict[str, str] = {}
    rows: list[dict[str, object]] = []
    started = time.monotonic()
    deadline = started + args.max_seconds
    lock_acquired = False
    log_dir = (
        args.receipt.with_suffix(args.receipt.suffix + '.logs')
        if args.receipt
        else Path('/tmp') / f'webfold-acquisition-controls-{os.getpid()}.logs'
    )
    log_dir.mkdir(parents=True, exist_ok=True)

    def run_gate(label: str, command: list[str], expected_exit: int,
                 test_name: str | None = None, marker: str | None = None,
                 source_path: Path | None = None, source_before: bytes | None = None,
                 source_mutant: bytes | None = None) -> None:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError('whole acquisition-control invocation deadline exhausted')
        timeout = min(PER_GATE_TIMEOUT_SECONDS, remaining)
        gate_started = time.monotonic()
        try:
            result = subprocess.run(
                command,
                cwd=ROOT,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=timeout,
            )
            output_bytes = result.stdout
            output = output_bytes.decode(errors='replace')
            test_failed = bool(test_name and f'test {test_name} ... FAILED' in output)
            compile_error = 'error[E' in output or 'could not compile' in output
            assertion_red = (
                result.returncode == 101
                and test_failed
                and not compile_error
                and 'panicked at' in output
                and marker is not None
                and marker in output
            )
            green = result.returncode == 0 and 'test result: ok.' in output
            passed = (assertion_red if expected_exit == 101 else green)
            row: dict[str, object] = {
                'label': label,
                'command': command,
                'exit_code': result.returncode,
                'expected_exit': expected_exit,
                'test_name': test_name,
                'failure_marker': marker,
                'test_failed': test_failed,
                'compile_error': compile_error,
                'assertion_red': assertion_red,
                'passed': passed,
                'elapsed_seconds': time.monotonic() - gate_started,
                'log_sha256': sha256(result.stdout),
                'output_tail': output[-5000:],
            }
        except subprocess.TimeoutExpired as error:
            output_bytes = error.stdout or b''
            if isinstance(output_bytes, str):
                output_bytes = output_bytes.encode()
            output = output_bytes.decode(errors='replace')
            row = {
                'label': label,
                'command': command,
                'exit_code': None,
                'expected_exit': expected_exit,
                'test_name': test_name,
                'failure_marker': marker,
                'test_failed': False,
                'compile_error': False,
                'assertion_red': False,
                'passed': False,
                'timed_out': True,
                'elapsed_seconds': time.monotonic() - gate_started,
                'log_sha256': sha256(output_bytes),
                'output_tail': output[-5000:],
            }
        log_path = log_dir / f'{len(rows):02d}-{label}.log'
        log_path.write_bytes(output_bytes)
        row['log_path'] = str(log_path)
        row['log_sha256'] = sha256(output_bytes)
        row['log_bytes'] = len(output_bytes)
        if source_path is not None and source_before is not None:
            current = source_path.read_bytes()
            row['source'] = str(source_path.relative_to(ROOT))
            row['source_before_sha256'] = sha256(source_before)
            row['source_mutant_sha256'] = sha256(source_mutant or b'')
            row['source_after_gate_sha256'] = sha256(current)
            row['source_at_gate_matches_mutant'] = current == (source_mutant or b'')
        rows.append(row)
        print(f"{'PASS' if row['passed'] else 'FAIL'}: {label}, exit {row['exit_code']}",
              flush=True)
        if not row['passed']:
            raise RuntimeError(
                f'{label} did not reach its required gate result\n{row["output_tail"]}'
            )

    lock = LOCK_PATH.open('a')
    restored = False
    try:
        try:
            while True:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    lock_acquired = True
                    break
                except BlockingIOError:
                    if time.monotonic() >= deadline:
                        raise TimeoutError('timed out waiting for shared Cargo lane lock')
                    time.sleep(min(0.1, max(0.0, deadline - time.monotonic())))

            # Snapshot only after exclusive ownership, so cleanup cannot overwrite
            # another task's source changes made while this process waited.
            originals = {path: path.read_bytes() for path in paths}
            originals_sha = {
                str(path.relative_to(ROOT)): sha256(source)
                for path, source in originals.items()
            }

            for test_crate in BASELINE_TESTS:
                run_gate(f'clean-before:{test_crate}', cargo_command(test_crate), 0)

            for (label, relative, before, after, test_crate, test_name,
                 marker) in FAULTS:
                path = ROOT / relative
                clean = originals[path]
                clean_text = clean.decode()
                if clean_text.count(before) != 1:
                    raise ValueError(f'{label}: unique source anchor changed')
                mutant = clean_text.replace(before, after).encode()
                if mutant == clean:
                    raise ValueError(f'{label}: mutation did not change source bytes')
                path.write_bytes(mutant)
                try:
                    command = cargo_command(test_crate, test_name)
                    run_gate(label, command, 101, test_name, marker,
                             path, clean, mutant)
                finally:
                    path.write_bytes(clean)
                    if path.read_bytes() != clean:
                        raise RuntimeError(f'{label}: exact source restoration failed')
                    if rows and rows[-1].get('label') == label:
                        rows[-1]['source_restored_after_gate'] = path.read_bytes() == clean

            for test_crate in BASELINE_TESTS:
                run_gate(f'clean-restored:{test_crate}', cargo_command(test_crate), 0)
        finally:
            if lock_acquired:
                for path, source in originals.items():
                    path.write_bytes(source)
            restored = bool(lock_acquired) and all(
                path.read_bytes() == source for path, source in originals.items()
            )
            receipt = {
                'schema': 1,
                'elapsed_seconds': time.monotonic() - started,
                'whole_invocation_limit_seconds': args.max_seconds,
                'per_gate_timeout_seconds': PER_GATE_TIMEOUT_SECONDS,
                'cargo_lock': str(LOCK_PATH),
                'mutant_count': len(FAULTS),
                'rows': rows,
                'source_sha256_before': originals_sha,
                'source_sha256_after': {
                    str(path.relative_to(ROOT)): sha256(path.read_bytes())
                    for path in originals
                },
                'log_directory': str(log_dir),
                'restored_byte_identical': restored,
            }
            if args.receipt:
                args.receipt.parent.mkdir(parents=True, exist_ok=True)
                args.receipt.write_text(json.dumps(receipt, indent=2) + '\n')
            if not restored:
                raise RuntimeError('one or more source files did not restore byte-for-byte')
    finally:
        if lock_acquired:
            fcntl.flock(lock, fcntl.LOCK_UN)
        lock.close()

    print(f'PASS: {len(FAULTS)} acquisition mutants rejected; sources restored', flush=True)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
