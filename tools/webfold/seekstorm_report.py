#!/usr/bin/env python3
"""tools/webfold/seekstorm_report.py: the three columns for the seekstorm protocol run.

Reads the harness's results files (one per arm, the shape the reference's client writes)
and the reference's own results file, and prints the report's table: for every arm and
every command, the **quality** (the agreement with the reference engine's counts), the
**speed** (the median and the p95 of the measured latencies, with n), and the **baseline**
(the reference engines on the same corpus, the same queries, the same host).

Usage:
    tools/webfold/seekstorm_report.py --baseline results-baseline.json \
        --arm cell-meet=results-cell-meet.json \
        --arm bm25-floats=results-bm25-floats.json \
        --arm rrf-exact=results-rrf-exact.json \
        --arm cell-meet-shuffled=results-cell-meet-shuffled.json

The speed numbers are quantiles **of the measured sample** (n is printed with them); they
are not bounds on anybody's latency. The count agreement is a count agreement: the AOL
query set carries no relevance labels, so the reference engines' counts are the only
ground truth available for this protocol.
"""

import argparse
import json
import statistics
import sys


def load(path):
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


def percentile(samples, p):
    """The p-th percentile by the nearest-rank rule, of this sample."""
    if not samples:
        return 0
    ordered = sorted(samples)
    rank = max(1, -(-p * len(ordered) // 100)) - 1
    return ordered[min(rank, len(ordered) - 1)]


def summarise(entries):
    """The speed column: the quantiles of the measured sample, with n."""
    samples = [d for entry in entries for d in entry.get("duration", [])]
    answered = [entry for entry in entries if entry.get("count", -1) >= 0]
    return {
        "n_queries": len(entries),
        "answered": len(answered),
        "n_samples": len(samples),
        "median": statistics.median(samples) if samples else 0,
        "p95": percentile(samples, 95),
        "max": max(samples) if samples else 0,
    }


def counts_of(entries):
    return {entry["query"]: entry.get("count", -1) for entry in entries}


def agreement(mine, theirs):
    """The fraction of the queries the two engines count the same way."""
    common = sorted(set(mine) & set(theirs))
    if not common:
        return 0, 0
    same = sum(1 for q in common if mine[q] == theirs[q])
    return same, len(common)


def overlap(mine_entries, theirs_entries):
    """The mean top-ten overlap between two rankings."""
    mine = {e["query"]: e.get("ranking", []) for e in mine_entries}
    theirs = {e["query"]: e.get("ranking", []) for e in theirs_entries}
    shared = sorted(set(mine) & set(theirs))
    scored = [s for s in shared if mine[s] and theirs[s]]
    if not scored:
        return 0.0, 0
    total = 0.0
    for query in scored:
        a, b = set(mine[query][:10]), set(theirs[query][:10])
        total += len(a & b) / max(1, min(len(a), len(b)))
    return total / len(scored), len(scored)


def shape_of(tags):
    """The query shape the reference's tags carry."""
    kinds = {tag.split(":")[0] for tag in tags}
    for shape in ("phrase", "intersection", "union"):
        if shape in kinds:
            return shape
    return "other"


def per_shape(entries):
    """The median latency per shape, with the sample count."""
    buckets = {}
    for entry in entries:
        for duration in entry.get("duration", []):
            buckets.setdefault(shape_of(entry.get("tags", [])), []).append(duration)
    return {
        shape: {"median": statistics.median(samples), "n": len(samples)}
        for shape, samples in sorted(buckets.items())
    }


def read_evidence(path):
    """The evidence row the run wrote: `key: value` lines."""
    if not path:
        return {}
    evidence = {}
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            if ":" in line:
                key, _, value = line.partition(":")
                evidence[key.strip()] = value.strip()
    return evidence


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, help="the reference's results.json")
    parser.add_argument(
        "--arm",
        action="append",
        default=[],
        metavar="NAME=PATH",
        help="an arm's results file (repeatable)",
    )
    parser.add_argument("--reference", default="tantivy-0.25", help="the reference engine")
    parser.add_argument("--floor", default="bm25-floats", help="the floor arm")
    parser.add_argument("--evidence", default=None, help="the run's evidence row (key: value)")
    parser.add_argument("--json", default=None, help="write the evidence artifact here")
    args = parser.parse_args(argv)

    baseline = load(args.baseline)
    arms = {}
    for spec in args.arm:
        name, _, path = spec.partition("=")
        arms[name] = load(path)

    commands = sorted({c for c in baseline["results"]})
    evidence = read_evidence(args.evidence)
    out = []
    out.append("## The three columns, per arm and per command\n")
    out.append(
        f"Corpus: the reference's 100,000-article English Wikipedia slice. "
        f"Queries: the reference's AOL query set. "
        f"Speed is a quantile of the measured sample (n printed); quality is the count "
        f"agreement with the reference engine `{args.reference}`.\n"
    )
    artifact = {"evidence": evidence, "arms": {}, "baseline": {}}
    for command in commands:
        out.append(f"### {command}\n")
        out.append(
            "| arm | answered | n samples | median us | p95 us | max us | "
            f"count agreement vs `{args.reference}` | top-10 overlap vs `{args.floor}` |"
        )
        out.append("|---|---|---|---|---|---|---|---|")
        reference_entries = baseline["results"][command].get(args.reference)
        reference_counts = counts_of(reference_entries) if reference_entries else {}
        floor_entries = None
        if args.floor in arms:
            floor_entries = arms[args.floor]["results"].get(command, {}).get(args.floor)
        for name, arm in arms.items():
            entries = arm["results"].get(command, {}).get(name)
            if entries is None:
                continue
            stats = summarise(entries)
            same, total = agreement(counts_of(entries), reference_counts)
            overlap_mean, overlap_n = overlap(entries, floor_entries or [])
            agreement_text = f"{same}/{total}" if total else "n/a"
            overlap_text = f"{overlap_mean:.3f} (n={overlap_n})" if overlap_n else "n/a"
            out.append(
                f"| `{name}` | {stats['answered']}/{stats['n_queries']} | {stats['n_samples']} | "
                f"{stats['median']:.0f} | {stats['p95']} | {stats['max']} | "
                f"{agreement_text} | {overlap_text} |"
            )
            artifact["arms"].setdefault(name, {})[command] = {
                **stats,
                "count_agreement": f"{same}/{total}",
                "top10_overlap": overlap_mean,
                "per_shape": per_shape(entries),
                "unranked": sum(
                    1
                    for entry in entries
                    if entry.get("count", -1) > 0 and not entry.get("ranking")
                ),
            }
        # The baseline: the reference engines, on the same split.
        for engine, entries in sorted(baseline["results"][command].items()):
            stats = summarise(entries)
            out.append(
                f"| _(baseline)_ `{engine}` | {stats['answered']}/{stats['n_queries']} | "
                f"{stats['n_samples']} | {stats['median']:.0f} | {stats['p95']} | {stats['max']} | "
                f"_baseline_ | _baseline_ |"
            )
            artifact["baseline"].setdefault(engine, {})[command] = {
                **stats,
                "per_shape": per_shape(entries),
            }
        out.append("")
    print("\n".join(out))
    if args.json:
        with open(args.json, "w", encoding="utf-8") as handle:
            json.dump(artifact, handle, indent=2, sort_keys=True)
            handle.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
