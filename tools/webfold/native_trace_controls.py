#!/usr/bin/env python3
"""Compiling faults for observed native routes, exact trace sources and CLI delivery."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / os.environ.get('WEBFOLD_NATIVE_TRACE_CONTROL_OUT', '.bench-out/native-trace-controls')
FAULTS = [
    ('terminal-route', 'src/crates/webfold-core/src/fetch.rs', 'Some(resp.url().to_string())', 'Some(url.to_string())', 'fetch_metadata_review', 'direct_metadata_records_terminal_uri_and_exact_binary_body'),
    ('arc-metadata', 'src/crates/webfold-core/src/fetch.rs', '(**self).fetch_with_metadata(url, options)', 'Box::pin(async move { let response = (**self).fetch(url, options).await?; Ok(FetchedResponse { response, effective_url: None, protocol: None, ttfb_ms: None }) })', 'fetch_metadata_review', 'arc_backend_forwards_actual_metadata_and_legacy_body_stays_exact'),
    ('source-bytes', 'src/lib.rs', 'body_hex.push(HEX[(byte >> 4) as usize] as char);', "body_hex.push('0');", 'native_trace_review', 'trace_contains_same_call_page_and_spec_bytes_and_exact_operation'),
    ('cli-final-route', 'src/acquisition/cli.rs', 'return serde_json::to_string(&trace).map_err(|error| error.to_string());', 'return serde_json::to_value(&trace).and_then(|mut payload| { payload["final_url"] = serde_json::Value::Null; serde_json::to_string(&payload) }).map_err(|error| error.to_string());', 'cli_acquisition_review', 'native_json_cli_retains_terminal_route_and_exact_source_without_refetch'),
]


def descriptor(path):
    data = path.read_bytes()
    return {'path': path.relative_to(ROOT).as_posix(), 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    rows = []
    with open('/tmp/webfold-repair-cargo.lock', 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        originals = {rel: (ROOT / rel).read_bytes() for _, rel, *_ in FAULTS}

        def gate(label, crate, test, expected):
            command = ['cargo', 'test', '--locked', '--test', crate, test, '--', '--exact', '--test-threads=1']
            start = time.monotonic()
            log = OUT / (label + '.log')
            with log.open('wb') as stream:
                run = subprocess.run(command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT, timeout=180)
            output = log.read_text(errors='replace')
            passed = run.returncode == expected
            if expected:
                passed = passed and f'test {test} ... FAILED' in output and 'assertion' in output and 'could not compile' not in output
            else:
                passed = passed and 'test result: ok. 1 passed; 0 failed' in output
            rows.append({'label': label, 'command': command, 'exit_code': run.returncode, 'wall_seconds': time.monotonic()-start, 'passed': passed, 'log': descriptor(log)})
            print(('PASS' if passed else 'FAIL') + ': ' + label + ', exit ' + str(run.returncode), flush=True)
            assert passed, label + ': compile/timeout is not assertion evidence'

        try:
            for label, rel, old, new, crate, test in FAULTS:
                path = ROOT / rel
                clean = originals[rel]
                assert clean.decode().count(old) == 1, label + ': exact source anchor must be unique'
                gate(label + '-before', crate, test, 0)
                try:
                    path.write_text(clean.decode().replace(old, new))
                    gate(label + '-mutant', crate, test, 101)
                finally:
                    path.write_bytes(clean)
                assert path.read_bytes() == clean
                gate(label + '-restored', crate, test, 0)
        finally:
            for rel, clean in originals.items():
                (ROOT / rel).write_bytes(clean)
            record = {'grade': 'tested', 'controls': len(FAULTS), 'restored_exactly': all((ROOT/rel).read_bytes() == clean for rel,clean in originals.items()), 'source_sha256': {rel: hashlib.sha256(clean).hexdigest() for rel,clean in originals.items()}, 'runs': rows}
            (OUT / 'controls.json').write_text(json.dumps(record,indent=2)+'\n')
    assert len(rows) == 3*len(FAULTS) and all(row['passed'] for row in rows)
    print('PASS: native route/source/CLI faults reached assertions; exact sources restored')


if __name__ == '__main__':
    main()
