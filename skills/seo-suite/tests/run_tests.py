#!/usr/bin/env python3
"""seo-suite golden test runner for the webfold port (item 782).

stdlib unittest, synthetic fixtures, zero network. Discovers tests/test_*.py
from this directory, runs them, exits 0 all green and non-zero on any failure.
scripts/self_check.py consumes this runner; CI (skills-governance workflow)
runs it on every push and pull request.
"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)


def main():
    loader = unittest.TestLoader()
    suite = loader.discover(HERE, pattern="test_*.py", top_level_dir=HERE)
    runner = unittest.TextTestRunner(verbosity=1)
    result = runner.run(suite)
    failed = len(result.failures) + len(result.errors)
    print("seo-suite port tests: %d run, %d failed, %d errors"
          % (result.testsRun, len(result.failures), len(result.errors)))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
