"""Shared helpers for the Firecrawl scrape-content-dataset-v1 benchmark.

Dataset loading, text normalisation / tokenisation and the per-URL scoring
functions live here so that run.py and score.py cannot drift apart.

THE SCORER IS A REIMPLEMENTATION. Firecrawl has not published its scorer where
this sandbox can read it (see METHOD.md). Every choice below is ours.
"""
from __future__ import annotations

import csv
import re
import unicodedata
from collections import Counter
from pathlib import Path
from typing import Iterable
from urllib.parse import urlsplit

csv.field_size_limit(10**9)

HERE = Path(__file__).resolve().parent
DEFAULT_DATASET = HERE / "dataset" / "1-0-0.csv"

# Browser-like UA with an honest suffix: "normal browser-like" per the brief,
# "polite" because it identifies the benchmark and a way to filter it.
BASELINE_UA = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/153.0.0.0 Safari/537.36 bench/1.0 (research benchmark; "
    "1 request per URL)"
)

# ---------------------------------------------------------------- dataset


def tld_group(url: str) -> str:
    """DERIVED bucket (the dataset has NO category column). Coarse TLD class."""
    host = (urlsplit(url).hostname or "").lower()
    tld = host.rsplit(".", 1)[-1]
    if tld in ("com",):
        return "com"
    if tld in ("org", "net"):
        return "org/net"
    if tld in ("edu", "gov", "mil") or host.endswith((".ac.uk", ".gov.uk", ".edu.au", ".gov.au", ".ac.jp", ".go.jp")):
        return "edu/gov"
    if tld in ("io", "ai", "co", "app", "dev", "tech", "xyz", "info", "biz", "me", "tv"):
        return "tech/other-gtld"
    if len(tld) == 2:
        return "cc-tld"
    return "other"


def load_dataset(path: Path | str = DEFAULT_DATASET) -> list[dict]:
    rows = []
    with open(path, newline="", encoding="utf-8") as f:
        for r in csv.DictReader(f):
            rows.append(
                {
                    "id": int(r["id"]),
                    "url": r["url"].strip(),
                    "truth": (r["truth_text"] or "").replace("\r\n", "\n"),
                    "lie": (r["lie_text"] or "").replace("\r\n", "\n"),
                    "error": (r["error"] or "").strip(),
                    "tld_group": tld_group(r["url"].strip()),
                }
            )
    return rows


# ---------------------------------------------------------------- tokenisation

_CJK = "぀-ヿ㐀-䶿一-鿿가-힯豈-﫿"
_TOKEN_RE = re.compile(rf"[{_CJK}]|(?:(?![{_CJK}])[^\W_])+")
_MD_LINK_TARGET = re.compile(r"\]\((?:[^()\s]|\([^()]*\))*(?:\s+\"[^\"]*\")?\)")
_URL = re.compile(r"https?://\S+|www\.\S+")
_MD_SYNTAX = re.compile(r"[\[\]()*_`>|~#\\]")


def normalise(text: str) -> str:
    """NFKC + casefold; strip markdown link targets, bare URLs, markdown syntax.

    Applied identically to every tool's output (HTML-to-text tools simply have
    nothing to strip) so that no tool is favoured by its output format.
    """
    t = unicodedata.normalize("NFKC", text or "")
    t = _MD_LINK_TARGET.sub("]", t)
    t = _URL.sub(" ", t)
    t = _MD_SYNTAX.sub(" ", t)
    return t.casefold()


def tokens(text: str) -> list[str]:
    return _TOKEN_RE.findall(normalise(text))


def recall_counts(truth_tokens: list[str], out_counter: Counter) -> tuple[int, int]:
    """(multiset overlap, number of truth tokens)."""
    tc = Counter(truth_tokens)
    ov = sum(min(c, out_counter.get(t, 0)) for t, c in tc.items())
    return ov, len(truth_tokens)


def ngram_recall(truth_tokens: list[str], out_tokens: list[str], n: int = 5) -> float | None:
    """Set-based n-gram recall: fraction of DISTINCT truth n-grams found among the
    output's n-grams (n=5 is the same idea as the internal Rust `webfold`
    bin). Contiguity makes it far more discriminating than bag-of-tokens. Truth
    shorter than n tokens -> 0.0 (no vacuous credit), as in that bin."""
    tg = {tuple(truth_tokens[i:i + n]) for i in range(len(truth_tokens) - n + 1)}
    if not tg:
        return 0.0
    og = {tuple(out_tokens[i:i + n]) for i in range(len(out_tokens) - n + 1)}
    return len(tg & og) / len(tg)


def lie_leak(lie_text: str, out_token_str: str) -> tuple[int, int]:
    """(leaked lines, total non-empty lines). A lie line leaks when its token
    sequence appears contiguously (word-bounded) in the tool output."""
    padded = f" {out_token_str} "
    leaked = total = 0
    for line in lie_text.split("\n"):
        tk = tokens(line)
        if not tk:
            continue
        total += 1
        if f" {' '.join(tk)} " in padded:
            leaked += 1
    return leaked, total


def score_row(row: dict, out_text: str) -> dict:
    """All per-URL metrics for one tool output (out_text '' = nothing returned)."""
    out_tok = tokens(out_text)
    oc = Counter(out_tok)
    res: dict = {
        "id": row["id"],
        "has_truth": bool(row["truth"].strip()),
        "has_lie": bool(row["lie"].strip()),
        "out_tokens_words": len(out_tok),
    }
    if res["has_truth"]:
        tt = tokens(row["truth"])
        ov, n = recall_counts(tt, oc)
        res["truth_tokens"] = n
        # loose bag-of-tokens recall: NOT used for the primary coverage (see METHOD.md:
        # on mismatched pages it passes the 10% rule ~50% of the time, stop-words)
        res["recall_uni"] = ov / n if n else None
        res["precision_literal"] = (ov / len(out_tok)) if out_tok else None
        res["covered_uni"] = bool(n) and (ov / n) >= 0.10
        # PRIMARY: distinct token-bigram recall (0% false positives on mismatched pages)
        res["recall"] = ngram_recall(tt, out_tok, 2)
        res["covered"] = res["recall"] >= 0.10
        res["recall_5gram"] = ngram_recall(tt, out_tok, 5)
        res["covered_5gram"] = res["recall_5gram"] >= 0.10
    else:
        res["recall"] = res["precision_literal"] = res["recall_uni"] = None
        res["covered"] = res["covered_uni"] = None
        res["recall_5gram"] = res["covered_5gram"] = None
    if res["has_lie"]:
        lk, tot = lie_leak(row["lie"], " ".join(out_tok))
        res["lie_lines"] = tot
        res["lie_leaked"] = lk
        res["precision_lie"] = (1 - lk / tot) if tot else None
    else:
        res["precision_lie"] = None
    p, r = res.get("precision_lie"), res.get("recall")
    if p is not None and r is not None:
        res["f1_lie"] = 0.0 if (p + r) == 0 or r == 0 else 2 * p * r / (p + r)
    else:
        res["f1_lie"] = None
    return res


# ---------------------------------------------------------------- misc

BLOCK_RE = re.compile(
    r"(access denied|captcha|are you a (?:robot|human)|verify (?:you are|that you are) (?:a )?human|"
    r"just a moment|attention required|request blocked|unusual traffic|bot detection|"
    r"enable javascript and cookies|checking your browser|you have been blocked|sorry, you have been blocked|"
    r"pardon our interruption|px-captcha|incapsula incident)",
    re.I,
)


def looks_blocked(text: str) -> bool:
    return len(text) < 2500 and bool(BLOCK_RE.search(text))


def percentile(sorted_vals: list[float], q: float) -> float | None:
    """Linear-interpolation percentile (numpy default), q in [0,100]."""
    if not sorted_vals:
        return None
    if len(sorted_vals) == 1:
        return sorted_vals[0]
    k = (len(sorted_vals) - 1) * q / 100
    f = int(k)
    c = min(f + 1, len(sorted_vals) - 1)
    return sorted_vals[f] + (sorted_vals[c] - sorted_vals[f]) * (k - f)


def read_jsonl(path: Path | str) -> Iterable[dict]:
    import json

    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                yield json.loads(line)
