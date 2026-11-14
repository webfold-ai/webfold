#!/usr/bin/env python3
"""Finite production call-site controls; restores source even on command failure."""
from pathlib import Path
import hashlib
import subprocess

ROOT = Path(__file__).resolve().parent
SOURCE = ROOT / 'src/session.rs'


def test(name=None, fail=False):
    command = ['cargo', 'test', '--lib', '--locked'] + ([name] if name else [])
    result = subprocess.run(command, cwd=ROOT, text=True, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=180)
    if fail:
        assert result.returncode == 101 and 'test result: FAILED' in result.stdout, result.stdout
        assert name in result.stdout, result.stdout
        assert ('assertion failed' in result.stdout or
                'navigation must release old timer slots' in result.stdout), result.stdout
    else:
        assert result.returncode == 0, result.stdout
    print(next(line for line in result.stdout.splitlines() if line.startswith('test result:')))


def main():
    original = SOURCE.read_text()
    digest = hashlib.sha256(original.encode()).hexdigest()
    test()
    mutants = [
        ('rules::record_eligible(self.open, self.recording, self.epoch, epoch)',
         'rules::record_eligible(self.open, true, self.epoch, epoch)',
         'recording_is_explicit_and_counter_exhaustion_never_wraps'),
        ('self.clear_timers();\n                self.system = System::new(65536, "https://worker.invalid");',
         '// negative control: retain old timer slots\n                self.system = System::new(65536, "https://worker.invalid");',
         'cancellation_navigation_close_and_other_sessions_prevent_old_effects'),
    ]
    try:
        for before, after, target in mutants:
            assert original.count(before) == 1, 'call-site shape drifted: review control'
            SOURCE.write_text(original.replace(before, after))
            test(target, fail=True)
            SOURCE.write_text(original)
    finally:
        SOURCE.write_text(original)
    assert hashlib.sha256(SOURCE.read_bytes()).hexdigest() == digest
    test()
    print('PASS: 2 compiling call-site mutants killed; source restored:', digest)


if __name__ == '__main__':
    main()
