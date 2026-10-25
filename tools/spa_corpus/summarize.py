"""Summarise the JSONL written by tests/spa_live_corpus.rs: counts by framework and by host.
usage: python3 tools/spa_corpus/summarize.py out.jsonl"""
import json, sys, collections
rows = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
order = ["rendered", "rendered_sparse", "recovered", "shell", "wrong_content", "blocked", "http_error", "fetch_error"]
by_fw = collections.defaultdict(collections.Counter)
for r in rows:
    by_fw[r["framework"]][r["status"]] += 1
print("| framework | urls | " + " | ".join(order) + " |")
print("|---|---|" + "---|" * len(order))
tot = collections.Counter()
for fw, c in sorted(by_fw.items()):
    tot.update(c)
    print(f"| {fw} | {sum(c.values())} | " + " | ".join(str(c.get(k, 0)) for k in order) + " |")
print(f"| **all** | {sum(tot.values())} | " + " | ".join(str(tot.get(k, 0)) for k in order) + " |")
print()
for r in rows:
    if r["status"] not in ("rendered",):
        print(r["status"], r["host"], r["url"], r.get("http"), r.get("words"), r.get("flags"), r.get("attempts"), r.get("recovery_sources"))

print()
print("Payload-only recovery (rendered body removed; scripts and islands kept):")
print("| framework | urls | rendered words (median) | payload-only words (median) | payload-only >= 50 words | sources seen |")
print("|---|---|---|---|---|---|")
import statistics
for fw in sorted(by_fw):
    rs = [r for r in rows if r["framework"] == fw and "payload_only_words" in r]
    if not rs: continue
    src = collections.Counter(s for r in rs for s in r.get("payload_only_sources", []))
    print(f"| {fw} | {len(rs)} | {int(statistics.median(r['words'] for r in rs))} | {int(statistics.median(r['payload_only_words'] for r in rs))} | {sum(1 for r in rs if r['payload_only_words'] >= 50)} | {dict(src) or '-'} |")
