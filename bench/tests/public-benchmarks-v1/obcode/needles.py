"""Derive per-ticket gold tokens ("needles") from the PUBLIC rows (protocol section 3, deviation D1) and validate them with the
runner's own judge code (imported unmodified from the pinned clone in data/runner)."""
import json
import re
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE / "data" / "runner")]
from coding_search.judge import comment_source_urls, score_needles  # noqa: E402  (official code, unmodified)
from coding_search.tasks import CodingTask  # noqa: E402

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


def load_rows():
    return [json.loads(l) for l in (HERE / "data" / "hf" / "eval.jsonl").read_text().splitlines() if l.strip()]


def code_lines(src):
    return [l for l in src.splitlines() if not l.lstrip().startswith("#")]


def idents(src):
    out = set()
    for l in code_lines(src):
        out.update(t for t in IDENT.findall(l) if len(t) >= 4)
    return out


def distinctive(tok):
    return "_" in tok or any(c.isdigit() for c in tok) or len(tok) >= 10 or bool(re.search(r"[a-z][A-Z]", tok))


def derive(rows):
    gold_sets = {r["task_id"]: idents(r["gold_code"]) for r in rows}
    common = {t for t, n in Counter(t for s in gold_sets.values() for t in s).items() if n >= 20}
    out = {}
    for r in rows:
        starter = r["starter_code"]
        ticket = r["ticket"].casefold()
        cand = sorted(t for t in gold_sets[r["task_id"]]
                      if t not in common and t not in starter
                      and not t.endswith("_hard")          # mock-server path placeholders (acct_hard, sys_id_hard ...), not documentation tokens
                      and t.casefold() not in ticket)      # tokens the ticket itself states are not something the page has to teach
        primary = [t for t in cand if distinctive(t)]
        out[r["task_id"]] = {
            "vendor": r["vendor"],
            "source_urls": comment_source_urls(r["gold_code"]),
            "candidates": cand,
            "primary": primary,
        }
    return out, sorted(common)


def validate(rows, derived):
    """Official judge: gold must pass and starter must fail with required = primary needles."""
    res = {}
    for r in rows:
        d = derived[r["task_id"]]
        if not d["primary"]:
            res[r["task_id"]] = {"scored": False, "why": "no primary needle"}
            continue
        t = CodingTask(id=r["task_id"], repo="", outfile="file.py", prompt="", required=list(d["primary"]), cite_urls=True)
        g = score_needles(r["gold_code"], t)
        s = score_needles(r["starter_code"], t)
        res[r["task_id"]] = {"scored": True, "gold_passes": g.passed, "starter_fails": not s.passed}
    return res


if __name__ == "__main__":
    rows = load_rows()
    d, common = derive(rows)
    v = validate(rows, d)
    print(json.dumps({"rows": len(rows), "dropped_common": common,
                      "tickets_with_primary": sum(1 for x in d.values() if x["primary"]),
                      "urls": sum(len(x["source_urls"]) for x in d.values()),
                      "validation_all_ok": all(x.get("gold_passes") and x.get("starter_fails") for x in v.values() if x["scored"])}, indent=1))
    for k, x in d.items():
        print(k, x["vendor"], len(x["source_urls"]), x["primary"][:6], len(x["candidates"]))
