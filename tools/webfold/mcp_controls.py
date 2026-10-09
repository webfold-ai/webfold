#!/usr/bin/env python3
"""B3 MCP delivery control: a direct-fetch bypass of the MCP tool dispatcher must fail.

The mutant restores the pre-B3 `scrape_page` body — one direct fetch, one direct
render, no coordinator selection, no action budget and no deadline — inside the real
`src/mcp.rs`. It must compile and reach the MCP acquisition test's assertions, so a
compile error is a failed control rather than a rejection.

The shared Cargo lane is held for the whole run, every gate is bounded, and the
mutated source is restored byte-for-byte.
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
SOURCE = Path('src/mcp.rs')
TEST_CRATE = 'mcp_acquisition_review'
TEST_NAME = 'actual_mcp_dispatcher_acquires_the_coordinator_selected_operation'
MARKER = 'dispatcher bypassed the coordinator'
LOCK_PATH = Path('/tmp/webfold-repair-cargo.lock')

# The coordinator route this task installs: the whole acquisition-and-response region of
# the `scrape_page` arm, so the mutant replaces the arm's outcome rather than leaving the
# coordinator's response construction to shadow it. The anchor must stay unique in
# `src/mcp.rs`; a rustfmt reflow inside it makes this control fail loudly rather than pass.
CLEAN = """            // The coordinator owns the response action. This branch never fetches and renders
            // on its own, so there is no direct-fetch route that could bypass the selection.
            let engine = crate::Webfold::new(backend.clone());
            let trace = tokio::time::timeout(
                std::time::Duration::from_secs(timeout),
                engine.scrape_tiered_trace_with_budget(url, action_budget),
            )
            .await
            .map_err(|_| "acquisition deadline exhausted".to_string())??;
            let selected_operation = trace.selected_operation.as_ref().map(|operation| {
                JsonValue::Object(vec![
                    ("tag".to_string(), JsonValue::String(operation.tag.clone())),
                    (
                        "operation_id".to_string(),
                        JsonValue::String(operation.operation_id.clone()),
                    ),
                    (
                        "method".to_string(),
                        JsonValue::String(operation.method.clone()),
                    ),
                    (
                        "path".to_string(),
                        JsonValue::String(operation.path.clone()),
                    ),
                ])
            });
            Ok(JsonValue::Object(vec![
                (
                    "url".to_string(),
                    JsonValue::String(trace.requested_url.clone()),
                ),
                (
                    "markdown".to_string(),
                    JsonValue::String(trace.outcome.markdown),
                ),
                // The backend-observed final URL. A headless terminal route is not observed
                // here, so that case reports the requested URL rather than a guess.
                (
                    "resolved_url".to_string(),
                    JsonValue::String(trace.final_url.unwrap_or_else(|| url.to_string())),
                ),
                (
                    "strategy".to_string(),
                    JsonValue::String(trace.outcome.strategy),
                ),
                (
                    "action_budget".to_string(),
                    JsonValue::Number(f64::from(trace.action_budget)),
                ),
                (
                    "actions_remaining".to_string(),
                    JsonValue::Number(f64::from(trace.actions_remaining)),
                ),
                (
                    "selected_operation".to_string(),
                    selected_operation.unwrap_or(JsonValue::Null),
                ),
            ]))
        }
"""

# The bypass under test: it never consults the coordinator, so it cannot spend the
# caller's action budget, cannot be bounded by the deadline, cannot select a
# specification operation, and reports the requested URL as if it were the resolved one.
MUTANT = """            let bypass = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let response = backend.fetch(url, &bypass).await?;
            let html = String::from_utf8_lossy(&response.body).into_owned();
            let blocks = to_blocks(&html, url);
            let (direct_markdown, _, _) = render(&blocks, None, 1);
            Ok(JsonValue::Object(vec![
                (
                    "url".to_string(),
                    JsonValue::String(url.to_string()),
                ),
                (
                    "markdown".to_string(),
                    JsonValue::String(direct_markdown),
                ),
                (
                    "resolved_url".to_string(),
                    JsonValue::String(url.to_string()),
                ),
                (
                    "strategy".to_string(),
                    JsonValue::String("direct_fetch".to_string()),
                ),
                ("selected_operation".to_string(), JsonValue::Null),
            ]))
        }
"""

FAULT = ('mcp-direct-fetch-bypass', SOURCE, CLEAN, MUTANT, TEST_NAME)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def command() -> list[str]:
    return ['cargo', 'test', '--locked', '--test', TEST_CRATE]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path)
    parser.add_argument('--per-gate-seconds', type=int, default=180)
    parser.add_argument('--max-seconds', type=int, default=300)
    args = parser.parse_args()
    if not 1 <= args.per_gate_seconds <= 180:
        parser.error('--per-gate-seconds must be between 1 and 180')
    if not 1 <= args.max_seconds <= 600:
        parser.error('--max-seconds must be between 1 and 600')

    label, relative, clean, mutant, test_name = FAULT
    path = ROOT / relative
    original = path.read_bytes()
    rows: list[dict[str, object]] = []
    started = time.monotonic()
    deadline = started + args.max_seconds
    log_dir = (
        args.receipt.with_suffix(args.receipt.suffix + '.logs')
        if args.receipt
        else Path('/tmp') / f'webfold-mcp-controls-{os.getpid()}.logs'
    )
    log_dir.mkdir(parents=True, exist_ok=True)

    def run(row_label: str, expected_exit: int) -> None:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError('whole mcp-control invocation deadline exhausted')
        timeout = min(args.per_gate_seconds, remaining)
        gate_started = time.monotonic()
        try:
            result = subprocess.run(
                command(), cwd=ROOT, stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT, timeout=timeout,
            )
            output_bytes = result.stdout
            code: int | None = result.returncode
            timed_out = False
        except subprocess.TimeoutExpired as error:
            raw = error.stdout or b''
            output_bytes = raw if isinstance(raw, bytes) else raw.encode()
            code = None
            timed_out = True
        output = output_bytes.decode(errors='replace')
        compile_error = 'error[E' in output or 'could not compile' in output
        test_failed = f'test {test_name} ... FAILED' in output
        panicked = 'panicked at' in output
        if expected_exit == 0:
            passed = code == 0 and 'test result: ok.' in output
        else:
            passed = (
                code == 101 and test_failed and panicked
                and not compile_error and not timed_out and MARKER in output
            )
        row = {
            'label': row_label,
            'command': command(),
            'cwd': str(ROOT),
            'exit_code': code,
            'expected_exit': expected_exit,
            'test_name': test_name,
            'failure_marker': MARKER if expected_exit else None,
            'failed_tests': sorted({
                line.split(' ... FAILED')[0].strip().removeprefix('test ')
                for line in output.splitlines() if line.strip().startswith('test ') and line.endswith('FAILED')
            }),
            'test_failed': test_failed,
            'panicked': panicked,
            'compile_error': compile_error,
            'timed_out': timed_out,
            'passed': passed,
            'elapsed_seconds': time.monotonic() - gate_started,
            'log_path': str(log_dir / f'{len(rows):02d}-{row_label}.log'),
            'output_tail': output[-4000:],
        }
        (log_dir / f'{len(rows):02d}-{row_label}.log').write_bytes(output_bytes)
        rows.append(row)
        print(f"{'PASS' if passed else 'FAIL'}: {row_label}, exit {code} "
              f"({row['elapsed_seconds']:.1f}s)", flush=True)
        if not passed:
            raise RuntimeError(
                f'{row_label} did not reach its required gate result\n{output[-4000:]}'
            )

    lock = LOCK_PATH.open('a')
    lock_acquired = False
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

            # Snapshot only under exclusive lane ownership, so restoration cannot
            # overwrite another task's source change made while this process waited.
            original = path.read_bytes()
            source_text = original.decode()
            if source_text.count(clean) != 1:
                raise ValueError('unique coordinator anchor changed in src/mcp.rs')
            mutant_bytes = source_text.replace(clean, mutant).encode()
            if mutant_bytes == original:
                raise ValueError('the direct-fetch mutation did not change source bytes')

            run('clean-before', 0)
            path.write_bytes(mutant_bytes)
            try:
                run(label, 101)
            finally:
                path.write_bytes(original)
                if path.read_bytes() != original:
                    raise RuntimeError('exact source restoration failed')
            run('clean-after', 0)
        finally:
            if lock_acquired:
                path.write_bytes(original)
            restored = bool(lock_acquired) and path.read_bytes() == original
            receipt = {
                'schema': 1,
                'task': 'B3 MCP delivery',
                'control': 'direct-fetch bypass of the MCP scrape_page dispatcher',
                'source': str(relative),
                'elapsed_seconds': time.monotonic() - started,
                'whole_invocation_limit_seconds': args.max_seconds,
                'per_gate_timeout_seconds': args.per_gate_seconds,
                'cargo_lock': str(LOCK_PATH),
                'rows': rows,
                'source_sha256_before': sha256(original),
                'source_sha256_after': sha256(path.read_bytes()),
                'restored_byte_identical': restored,
            }
            if args.receipt:
                args.receipt.parent.mkdir(parents=True, exist_ok=True)
                args.receipt.write_text(json.dumps(receipt, indent=2) + '\n')
            if not restored:
                raise RuntimeError('src/mcp.rs did not restore byte-for-byte')
    finally:
        if lock_acquired:
            fcntl.flock(lock, fcntl.LOCK_UN)
        lock.close()

    print(f'PASS: direct-fetch bypass rejected at {TEST_NAME}; src/mcp.rs restored', flush=True)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())