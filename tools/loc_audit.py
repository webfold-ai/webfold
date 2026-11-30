#!/usr/bin/env python3
"""Repository size and duplication audit, so reductions can be tracked.

    python3 tools/loc_audit.py [REF]          # default HEAD; reads the git tree, no checkout

Counts Rust lines that are neither blank nor `//` comments, split into product and test code per
top-level unit, the workspace crate count, and the share of lines inside a repeated 10-line window
(copy-paste). Semantic duplication (two implementations of one idea) is invisible to a text scan;
this is the floor, not the whole story.
"""
import collections, hashlib, re, subprocess, sys, tarfile

REF = sys.argv[1] if len(sys.argv) > 1 else "HEAD"
WINDOW = 10
SKIP_TRIVIAL = re.compile(r"^(?:[{}()\[\],;]+|\}\);?|#\[.*\]|use .*|pub use .*|mod \w+;|pub mod \w+;|//.*|else \{|\}\s*else\s*\{|_ => \{\}?,?|Ok\(\(\)\)|None|\.await\?;|\);)$")
DATA_DIRS = ("fixtures/", "benchmarks/", "/bench/", "bench/", "examples/")


def unit(path):
    parts = path.split("/")
    return "/".join(parts[:3]) if parts[:2] == ["src", "crates"] and len(parts) > 2 else parts[0]


def is_test(path):
    return "/tests/" in path or path.startswith("tests/") or "/tests.rs" in path


def main():
    archive = subprocess.Popen(["git", "archive", REF], stdout=subprocess.PIPE)
    tar = tarfile.open(fileobj=archive.stdout, mode="r|")
    code = collections.Counter()
    tests = collections.Counter()
    manifests = []
    cleaned = {}
    lean = 0
    for member in tar:
        if not member.isfile():
            continue
        path = member.name
        if path.endswith("Cargo.toml") and not path.startswith(("tests/", "examples/fixtures/", "benchmarks/")):
            manifests.append(path)
        data = tar.extractfile(member).read().decode("utf-8", "replace")
        if path.endswith(".lean"):
            lean += data.count("\n") + 1
        if not path.endswith(".rs") or any(d in path for d in DATA_DIRS if "fixtures" in d or "benchmarks" in d):
            continue
        lines = [" ".join(l.split()) for l in data.split("\n")]
        significant = [l for l in lines if l and not l.startswith("//")]
        (tests if is_test(path) else code)[unit(path)] += len(significant)
        cleaned[path] = [l for l in lines if l and not SKIP_TRIVIAL.match(l)]
    seen = collections.defaultdict(list)
    for path, lines in cleaned.items():
        for i in range(len(lines) - WINDOW + 1):
            key = hashlib.blake2b("\n".join(lines[i:i + WINDOW]).encode(), digest_size=8).digest()
            seen[key].append((path, i))
    covered = collections.defaultdict(set)
    for hits in seen.values():
        if len(hits) > 1:
            for path, i in hits:
                covered[path].update(range(i, i + WINDOW))
    total = sum(len(v) for v in cleaned.values())
    repeated = sum(len(v) for v in covered.values())
    print(f"ref {REF}")
    print(f"Rust product lines: {sum(code.values()):>9,}")
    print(f"Rust test lines:    {sum(tests.values()):>9,}")
    print(f"Lean lines:         {lean:>9,}")
    print(f"Cargo manifests:    {len(manifests):>9}")
    print(f"in a repeated {WINDOW}-line window: {repeated:,} of {total:,} ({100 * repeated / max(total, 1):.1f}%)")
    print("\nproduct lines by unit (top 15):")
    for name, n in code.most_common(15):
        print(f"  {n:>8,}  {name}")


if __name__ == "__main__":
    main()
