#!/usr/bin/env python3
"""Real adapter policy fault: assertions must fail, compile errors/timeouts are inconclusive."""
import argparse
import fcntl
import hashlib
import json
import re
import signal
import subprocess
import time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt',type=Path,required=True)
    args=parser.parse_args()
    if args.receipt.exists():raise ValueError('refusing to overwrite prior control receipt')
    source=ROOT/'tools/corpus_review/main.rs';rows=[]
    command=['cargo','test','--manifest-path','tools/corpus_review/Cargo.toml','--locked','--offline']
    def gate(label,expected):
        start=time.monotonic();r=subprocess.run(command,cwd=ROOT,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=240)
        output=r.stdout.decode(errors='replace');red=('test result: FAILED' in output and 'panicked at' in output and 'error[E' not in output)
        green=bool(re.search(r'test result: ok\. [1-9]\d* passed; 0 failed',output))
        okay=r.returncode==expected and (red if expected else green)
        rows.append(dict(control=label,command=command,exit_code=r.returncode,expected_exit=expected,assertion_failure=red,passed=okay,wall_seconds=time.monotonic()-start,output=output))
        print(f'{"PASS" if okay else "FAIL"}: adapter {label}, exit{r.returncode}',flush=True)
        if not okay:raise RuntimeError(output[-5000:])
    with open('/tmp/webfold-repair-cargo.lock','a') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX);original=source.read_bytes()
        try:
            gate('clean-before',0)
            text=original.decode()
            faults=[
                ('explicit-aria-mode-silently-defaults','aria_hidden: AriaHiddenPolicy::IncludeSubtree','aria_hidden: AriaHiddenPolicy::ExcludeSubtree'),
                ('explicit-form-mode-silently-defaults','form_content: FormContentPolicy::IncludeNonControlText','form_content: FormContentPolicy::ExcludeOrdinaryFormText'),
            ]
            for label,before,after in faults:
                assert text.count(before)==1,label
                source.write_text(text.replace(before,after))
                try:gate(label,101)
                finally:source.write_bytes(original)
            gate('clean-restored',0)
        finally:
            source.write_bytes(original);args.receipt.parent.mkdir(parents=True,exist_ok=True)
            args.receipt.write_text(json.dumps(dict(schema=1,grade='tested',rows=rows,source_path=str(source.relative_to(ROOT)),source_sha256=hashlib.sha256(original).hexdigest(),restored_byte_identical=source.read_bytes()==original),indent=2)+'\n')
    return 0

def interrupted(_signum,_frame):raise SystemExit('Interrupted; restoring adapter source.')
if __name__=='__main__':
    signal.signal(signal.SIGTERM,interrupted)
    raise SystemExit(main())
