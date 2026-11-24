"""DevDex docs-track gold-snippet survival (PROTOCOL.md). One command: sh run.sh"""
import html, json, re, statistics as st, sys, time
from pathlib import Path
HERE = Path(__file__).resolve().parent
OB = HERE.parent / "obcode"
sys.path[:0] = [str(OB), str(HERE)]
import run_proxy as RP  # noqa: E402  (extractors, tokenizer, decode, webfold wrappers shared with the OB-Code proxy)
import fetch_pages  # noqa: E402

WORD = re.compile(r"[^\s`]+")
UNESC = re.compile(r"\\([_*`\[\]()#+\-.!>~|])")


def collapse(s): return re.sub(r"\s+", " ", s)


def anchors(ans):
    out = []
    for m in re.findall(r"`([^`]+)`", ans):
        out.append(collapse(m.strip()))
    plain = re.sub(r"`[^`]+`", " ", ans)
    for t in WORD.findall(plain):
        t = t.strip(".,;:!?()[]{}\"'")
        if len(t) < 3: continue
        has_d, has_l = any(c.isdigit() for c in t), any(c.isalpha() for c in t)
        if (has_d and (len(t) >= 3)) or (has_d and has_l) or "_" in t or "::" in t or re.search(r"[a-z][A-Z]", t) or re.fullmatch(r"[A-Za-z_][\w]*(\.[A-Za-z_][\w]*)+", t):
            out.append(t)
    seen, res = set(), []
    for a in out:
        if a and a not in seen: seen.add(a); res.append(a)
    return res


def visible_text(raw_html):
    from lxml import html as LH
    doc = LH.fromstring(raw_html)
    for bad in doc.xpath("//script|//style|//noscript"): bad.getparent().remove(bad)
    return collapse(doc.text_content())


def norm_out(t): return collapse(UNESC.sub(r"\1", t))


def med(x): return round(st.median(x), 1) if x else None


def main(outdir, live=True):
    out = Path(outdir); out.mkdir(parents=True, exist_ok=True)
    recs = [json.loads(l) for l in (HERE / "data" / "docs_public.jsonl").read_text().splitlines()]
    res = {r["id"]: r for r in json.loads((HERE / "data" / "resolved.json").read_text())}
    todo = []
    excl = {"no_anchor": 0, "unresolved": 0, "ambiguous": 0}
    for r in recs:
        a = anchors(r["expected_answer"])
        rs = res[r["id"]]
        if not a: excl["no_anchor"] += 1; continue
        if rs["status"] == "none": excl["unresolved"] += 1; continue
        if rs["status"] == "ambiguous": excl["ambiguous"] += 1; continue
        todo.append((len(todo), r, rs["url"], a))
    pdir = HERE / "data" / "pages"; manifest = out / "pages.json"
    if manifest.exists() and pdir.exists(): recs_f = json.loads(manifest.read_text())
    else: recs_f = fetch_pages.run([(i, u) for i, _, u, _ in todo], pdir, manifest)
    fm = {x["idx"]: x for x in recs_f}
    count = RP.tok_counter()
    names = list(RP.EXTRACTORS) + (["webfold_live"] if live else [])
    rows, texts = [], {n: {} for n in names}
    for i, r, u, a in todo:
        f = fm[i]; row = {"i": i, "id": r["id"], "site": r["canonical_sources"]["site"], "url": u, "status": f["status"], "http": f.get("http"), "anchors": a, "ex": {}}
        if f["status"] == "ok":
            raw = (pdir / f"{i}.html").read_bytes()
            h = RP.decode(raw)
            try: vis = visible_text(h)
            except Exception: vis = ""
            row["page_tokens"] = count(vis); row["ceiling"] = all(x in vis for x in a)
            for n, fn in RP.EXTRACTORS.items():
                o = RP.run_one(fn, h, u); texts[n][i] = o["text"]
                t = norm_out(o["text"]); fnd = [x for x in a if x in t]
                row["ex"][n] = {"error": o["error"], "chars": len(o["text"]), "tokens": count(o["text"]), "found": len(fnd), "missing": [x for x in a if x not in t], "all": len(fnd) == len(a)}
            if f.get("http") == 200 and f["status"] == "ok" and not f.get("robots"):
                time.sleep(0)  # live pass below
        rows.append(row)
    for row in rows if live else []:
        if row["status"] != "ok": continue
        fetch_pages.polite_wait(row["url"].split("/")[2])
        o = RP.run_one(RP.ex_webfold_live, row["url"]); texts["webfold_live"][row["i"]] = o["text"]
        t = norm_out(o["text"]); fnd = [x for x in row["anchors"] if x in t]
        row["ex"]["webfold_live"] = {"error": o["error"], "chars": len(o["text"]), "tokens": count(o["text"]), "found": len(fnd), "missing": [x for x in row["anchors"] if x not in t], "all": len(fnd) == len(row["anchors"])}
    # false-positive control: anchors of another record on the same site vs this record's output
    fp = {}
    for n in names:
        tr = hit = 0
        for row in rows:
            t = norm_out(texts[n].get(row["i"], ""))
            if not t: continue
            for o in rows:
                if o["i"] == row["i"] or o["site"] != row["site"]: continue
                tr += 1; hit += all(x in t for x in o["anchors"])
        fp[n] = {"trials": tr, "all_present": hit}
    summ = {}
    ok = [r for r in rows if r["status"] == "ok"]; ce = [r for r in ok if r["ceiling"]]
    for n in names:
        rs = [r for r in ce if n in r["ex"]]
        summ[n] = {"ceiling_records": len(rs), "survive_all": sum(r["ex"][n]["all"] for r in rs), "mean_recall": round(sum(r["ex"][n]["found"] / len(r["anchors"]) for r in rs) / len(rs), 4) if rs else None,
                   "gap_ids": [r["id"] for r in rs if not r["ex"][n]["all"]], "tokens_median_all_fetched": med([r["ex"][n]["tokens"] for r in ok if n in r["ex"] and not r["ex"][n]["error"]]),
                   "tokens_median_ceiling": med([r["ex"][n]["tokens"] for r in rs if not r["ex"][n]["error"]]), "errors": sum(1 for r in ok if n in r["ex"] and r["ex"][n]["error"] and r["ex"][n]["error"] != "empty"),
                   "empty": sum(1 for r in ok if n in r["ex"] and r["ex"][n]["error"] == "empty"), "fp": fp[n]}
    fs = {}
    for r in rows: fs[r["status"]] = fs.get(r["status"], 0) + 1
    env = {"date_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "webfold": RP.WEBFOLD_BIN, "tokenizer": f"tiktoken {RP.metadata.version('tiktoken')} {RP.TOKENIZER}",
           "versions": {p: RP.metadata.version(p) for p in ("trafilatura", "readability-lxml", "html2text", "lxml")}}
    (out / "per_record.json").write_text(json.dumps(rows, indent=1))
    (out / "summary.json").write_text(json.dumps({"env": env, "records_total": len(recs), "excluded": excl, "scored_records": len(rows), "fetch_status": fs, "pages_ok": len(ok), "page_ceiling_true": len(ce),
                                                  "page_tokens_median_visible_text": med([r["page_tokens"] for r in ok]), "summary": summ}, indent=1))
    print(json.dumps({"excluded": excl, "scored": len(rows), "fetch": fs, "ceiling": len(ce), "summary": {n: {k: v[k] for k in ("survive_all", "mean_recall", "tokens_median_ceiling")} for n, v in summ.items()}}, indent=1))


if __name__ == "__main__":
    main(sys.argv[1], live="--no-live" not in sys.argv)
