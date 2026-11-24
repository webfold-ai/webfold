"""Structure extraction and scoring shared by every format.

A document (a tool's output, a golden, or a reference) is reduced to a Struct:
  text      plain text, all markup removed
  headings  [(level, text)]
  items     list-item texts (every nesting level)
  cells     table cells, [[row cells] per table]
  links     [(text, url)]
  images    count of image references
  notes     footnote bodies

Every tool's Markdown goes through the same parser, so no tool is helped by its own flavour.
"""
import bisect, collections, html as htmlmod, json, re, unicodedata

CJK = re.compile(r"[⺀-鿿가-힯豈-﫿぀-ヿ]")
WORD = re.compile(r"[^\W_]+", re.UNICODE)


def norm(s):
    s = unicodedata.normalize("NFKC", s or "")
    s = s.replace(" ", " ")
    return re.sub(r"\s+", " ", s).strip().casefold()


def tokens(s):
    s = norm(s)
    out = []
    for w in WORD.findall(s):
        if CJK.search(w):
            out.extend(ch if CJK.match(ch) else None for ch in w)
            out = [t for t in out if t]
        else:
            out.append(w)
    return out


NUM = re.compile(r"^[+-]?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?([eE][+-]?\d+)?%?$")


def cellnorm(s):
    s = norm(s)
    if NUM.match(s):
        pct = s.endswith("%")
        try:
            v = float(s.rstrip("%").replace(",", ""))
            return ("%.10g" % v) + ("%" if pct else "")
        except ValueError:
            pass
    return s


class Struct:
    def __init__(self):
        self.text = ""
        self.headings, self.items, self.tables, self.links, self.notes = [], [], [], [], []
        self.images = 0
        self.speaker_notes, self.comments, self.formula_values, self.spine = [], [], [], []

    def cells(self):
        return [c for t in self.tables for r in t for c in r]


# ---------- inline cleanup for Markdown ----------
_IMG = re.compile(r"!\[([^\]]*)\]\(([^)\s]*)[^)]*\)")
_LINK = re.compile(r"(?<!!)\[([^\]]*)\]\(([^)\s]*)[^)]*\)")
_FNREF = re.compile(r"\[\^[^\]]+\]")
_TAG = re.compile(r"<[^>]+>")


def inline_text(s):
    s = _IMG.sub(lambda m: m.group(1), s)
    s = _LINK.sub(lambda m: m.group(1), s)
    s = _FNREF.sub("", s)
    s = re.sub(r"<br\s*/?>", " ", s, flags=re.I)
    s = _TAG.sub("", s)
    s = htmlmod.unescape(s)
    s = re.sub(r"\\([\\`*_{}\[\]()#+\-.!|~<>$])", r"\1", s)
    s = re.sub(r"(\*\*|__|~~|\*|`)", "", s)
    s = re.sub(r"(?<!\w)_|_(?!\w)", "", s)
    return re.sub(r"\s+", " ", s).strip()


def _split_row(line):
    line = line.strip()
    if line.startswith("|"):
        line = line[1:]
    if line.endswith("|") and not line.endswith("\\|"):
        line = line[:-1]
    cells, cur, i = [], "", 0
    while i < len(line):
        if line[i] == "\\" and i + 1 < len(line) and line[i + 1] == "|":
            cur += "|"; i += 2; continue
        if line[i] == "|":
            cells.append(cur); cur = ""
        else:
            cur += line[i]
        i += 1
    cells.append(cur)
    return [inline_text(c) for c in cells]


_SEP = re.compile(r"^\s*\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)*\|?\s*$")


def from_markdown(md):
    st = Struct()
    lines = md.replace("\r\n", "\n").split("\n")
    plain, i, in_code = [], 0, False
    while i < len(lines):
        ln = lines[i]
        if ln.strip().startswith("```"):
            in_code = not in_code; i += 1; continue
        if in_code:
            plain.append(ln); i += 1; continue
        s = ln.strip()
        # HTML table blocks
        if s.lower().startswith("<table"):
            j, buf = i, []
            while j < len(lines):
                buf.append(lines[j])
                if "</table>" in lines[j].lower():
                    break
                j += 1
            st.tables.extend(_html_tables("\n".join(buf)))
            for t in st.tables[-1:]:
                plain.extend(c for r in t for c in r)
            i = j + 1; continue
        if s.startswith("|") or ("|" in s and i + 1 < len(lines) and _SEP.match(lines[i + 1]) and "-" in lines[i + 1]):
            rows = []
            while i < len(lines) and "|" in lines[i] and lines[i].strip():
                if not _SEP.match(lines[i]):
                    rows.append(_split_row(lines[i]))
                i += 1
            if rows:
                st.tables.append(rows)
                plain.extend(c for r in rows for c in r)
            continue
        m = re.match(r"^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$", ln)
        if m:
            t = inline_text(m.group(2))
            st.headings.append((len(m.group(1)), t)); plain.append(t); i += 1; continue
        m = re.match(r"^\[\^([^\]]+)\]:\s*(.*)$", ln)
        if m:
            t = inline_text(m.group(2))
            j = i + 1
            while j < len(lines) and (lines[j].startswith("    ") or lines[j].startswith("\t")) and lines[j].strip():
                t += " " + inline_text(lines[j]); j += 1
            st.notes.append(t); plain.append(t); i = j; continue
        m = re.match(r"^\s*([-*+]|\d+[.)])\s+(.*)$", ln)
        if m and not re.match(r"^\s*(\*\s*){3,}$|^\s*(-\s*){3,}$", ln):
            t = inline_text(re.sub(r"^\[[ xX]\]\s+", "", m.group(2)))
            st.items.append(t); plain.append(t)
        else:
            if s and not re.match(r"^[-=*_]{3,}$", s):
                plain.append(inline_text(ln))
        for mm in _LINK.finditer(ln):
            st.links.append((inline_text(mm.group(1)), mm.group(2)))
        st.images += len(_IMG.findall(ln))
        i += 1
    st.text = "\n".join(plain)
    return st


def _html_tables(h):
    from bs4 import BeautifulSoup
    soup = BeautifulSoup(h, "html.parser")
    out = []
    for t in soup.find_all("table"):
        if t.find_parent("table"):
            continue
        rows = [[re.sub(r"\s+", " ", c.get_text(" ")).strip() for c in tr.find_all(["td", "th"], recursive=False)] for tr in t.find_all("tr")]
        rows = [r for r in rows if r]
        if rows:
            out.append(rows)
    return out


def from_html(h):
    from bs4 import BeautifulSoup
    soup = BeautifulSoup(h, "html.parser")
    for x in soup(["script", "style", "head", "title"]):
        x.decompose()
    st = Struct()
    for lvl in range(1, 7):
        pass
    for hd in soup.find_all(re.compile(r"^h[1-6]$")):
        st.headings.append((int(hd.name[1]), re.sub(r"\s+", " ", hd.get_text(" ")).strip()))
    for li in soup.find_all("li"):
        own = []
        for c in li.children:
            if getattr(c, "name", None) in ("ul", "ol"):
                continue
            own.append(c.get_text(" ") if hasattr(c, "get_text") else str(c))
        st.items.append(re.sub(r"\s+", " ", " ".join(own)).strip())
    st.tables = _html_tables(str(soup))
    for a in soup.find_all("a", href=True):
        if not a["href"].startswith("#"):
            st.links.append((re.sub(r"\s+", " ", a.get_text(" ")).strip(), a["href"]))
    st.images = len(soup.find_all("img"))
    for n in soup.select("div[id^=sdfootnote], div.footnote"):
        t = re.sub(r"\s+", " ", n.get_text(" ")).strip()
        t = re.sub(r"^\d+\s*", "", t)
        st.notes.append(t)
    st.text = soup.get_text("\n")
    return st


# ---------- Pandoc native/JSON AST ----------
def _inl(xs):
    out = []
    for x in xs:
        t, c = x["t"], x.get("c")
        if t == "Str": out.append(c)
        elif t in ("Space", "SoftBreak", "LineBreak"): out.append(" ")
        elif t in ("Emph", "Strong", "Strikeout", "Underline", "Superscript", "Subscript", "SmallCaps"): out.append(_inl(c))
        elif t == "Quoted": out.append('"' + _inl(c[1]) + '"')
        elif t in ("Code",): out.append(c[1])
        elif t in ("Span",): out.append(_inl(c[1]))
        elif t == "Link": out.append(_inl(c[1]))
        elif t == "Image": out.append(_inl(c[1]))
        elif t == "Math": out.append(c[1])
        elif t == "Cite": out.append(_inl(c[1]))
        elif t == "Note": out.append("")
    return "".join(out)


def from_pandoc_json(doc):
    st = Struct()
    plain = []

    def inl_walk(xs):
        for x in xs:
            t, c = x["t"], x.get("c")
            if t == "Link":
                st.links.append((norm_ws(_inl(c[1])), c[2][0])); inl_walk(c[1])
            elif t == "Image":
                st.images += 1
            elif t == "Note":
                st.notes.append(norm_ws(" ".join(block_text(b) for b in c)))
                blocks(c, True)
            elif t in ("Emph", "Strong", "Strikeout", "Underline", "Superscript", "Subscript", "SmallCaps", "Quoted"):
                inl_walk(c if t != "Quoted" else c[1])
            elif t in ("Span", "Cite"):
                inl_walk(c[1])

    def block_text(b):
        t, c = b["t"], b.get("c")
        if t in ("Plain", "Para"): return _inl(c)
        if t == "Header": return _inl(c[2])
        if t == "CodeBlock": return c[1]
        if t == "LineBlock": return " ".join(_inl(l) for l in c)
        return ""

    def cell_text(blks):
        out = []
        for b in blks:
            if b["t"] in ("Plain", "Para"): out.append(_inl(b["c"]))
            elif b["t"] in ("BulletList", "OrderedList"):
                items = b["c"] if b["t"] == "BulletList" else b["c"][1]
                for it in items: out.append(cell_text(it))
            elif b["t"] == "CodeBlock": out.append(b["c"][1])
        return norm_ws(" ".join(out))

    def blocks(bs, in_note=False):
        for b in bs:
            t, c = b["t"], b.get("c")
            if t in ("Plain", "Para"):
                plain.append(_inl(c)); inl_walk(c)
            elif t == "Header":
                st.headings.append((c[0], norm_ws(_inl(c[2])))); plain.append(_inl(c[2])); inl_walk(c[2])
            elif t in ("BulletList", "OrderedList"):
                items = c if t == "BulletList" else c[1]
                for it in items:
                    first = next((x for x in it if x["t"] in ("Plain", "Para")), None)
                    st.items.append(norm_ws(_inl(first["c"])) if first else "")
                    blocks(it, in_note)
            elif t == "Table":
                rows = []
                for r in c[3][1]:
                    rows.append([cell_text(cl[4]) for cl in r[1]])
                for body in c[4]:
                    for r in body[2] + body[3]:
                        rows.append([cell_text(cl[4]) for cl in r[1]])
                for r in c[5][1]:
                    rows.append([cell_text(cl[4]) for cl in r[1]])
                st.tables.append(rows)
                for r in rows: plain.extend(r)
                for part in [c[3][1]] + [b2[2] + b2[3] for b2 in c[4]]:
                    for r in part:
                        for cl in r[1]:
                            blocks(cl[4], True)
            elif t in ("BlockQuote", "Div"):
                blocks(c if t == "BlockQuote" else c[1], in_note)
            elif t == "Figure":
                st.images += 1
                blocks(c[2], in_note)
                for cb in c[1][1]:
                    blocks([cb], in_note)
            elif t == "CodeBlock":
                plain.append(c[1])
            elif t == "LineBlock":
                for l in c: plain.append(_inl(l))
            elif t == "DefinitionList":
                for term, defs in c:
                    plain.append(_inl(term))
                    for d in defs: blocks(d, in_note)

    blocks(doc["blocks"])
    st.text = "\n".join(plain)
    return st


def norm_ws(s):
    return re.sub(r"\s+", " ", s or "").strip()


# ---------- scoring ----------
def f1_multiset(pred, gold, key=norm):
    p = collections.Counter(key(x) for x in pred if key(x))
    g = collections.Counter(key(x) for x in gold if key(x))
    if not g and not p:
        return None
    if not g or not p:
        return 0.0
    ov = sum((p & g).values())
    if ov == 0:
        return 0.0
    pr, rc = ov / sum(p.values()), ov / sum(g.values())
    return 2 * pr * rc / (pr + rc)


def token_f1(pred_text, gold_text, extra_text=""):
    """Bag-of-token F1. Tokens in `extra_text` (e.g. review comments, which a reader may or may not
    expose) are neither rewarded nor penalised: surplus output tokens they explain are discounted."""
    p, g = collections.Counter(tokens(pred_text)), collections.Counter(tokens(gold_text))
    if extra_text:
        p = p - ((p - g) & collections.Counter(tokens(extra_text)))
    if not p and not g:
        return None
    ov = sum((p & g).values())
    if not p or not g or not ov:
        return 0.0
    pr, rc = ov / sum(p.values()), ov / sum(g.values())
    return 2 * pr * rc / (pr + rc)


def _lis(seq):
    tails = []
    for x in seq:
        i = bisect.bisect_left(tails, x)
        if i == len(tails): tails.append(x)
        else: tails[i] = x
    return len(tails)


def order_score(pred_text, gold_text, n=4):
    """Share of unique 4-grams of the gold, found once in the output too, that appear in the gold's order."""
    gt, pt = tokens(gold_text), tokens(pred_text)
    if len(gt) < 12 or not pt:
        return None
    def grams(t):
        d = collections.defaultdict(list)
        for i in range(len(t) - n + 1):
            d[tuple(t[i:i + n])].append(i)
        return d
    gg, pg = grams(gt), grams(pt)
    pairs = sorted((g[0], pg[k][0]) for k, g in gg.items() if len(g) == 1 and len(pg.get(k, [])) == 1)
    if len(pairs) < 5:
        return None
    return _lis([b for _, b in pairs]) / len(pairs)


def table_scores(pred, gold):
    """cell F1 (multiset of normalised cells) and the share of gold tables whose grid is reproduced exactly."""
    pc = [cellnorm(c) for c in pred.cells() if cellnorm(c)]
    gc = [cellnorm(c) for c in gold.cells() if cellnorm(c)]
    cell = f1_multiset(pc, gc, key=lambda x: x)
    exact = None
    if gold.tables:
        hits = 0
        pg = [[[cellnorm(c) for c in r] for r in t] for t in pred.tables]
        for t in gold.tables:
            g = [[cellnorm(c) for c in r] for r in t]
            g = [[c for c in r] for r in g if any(r)]
            if any([[c for c in r] for r in p if any(r)] == g for p in pg):
                hits += 1
        exact = hits / len(gold.tables)
    return cell, exact


def spine_scores(pred_text, spine, k=8):
    """EPUB reading order. Each spine item is identified by its first k tokens (items shorter than k tokens
    are skipped). coverage = share of items whose opening is found in the output; order = longest
    increasing subsequence of the found positions over the number found (1.0 = spine order kept)."""
    pt = tokens(pred_text)
    idx = collections.defaultdict(list)
    for i in range(len(pt) - k + 1):
        idx[tuple(pt[i:i + k])].append(i)
    pos, n = [], 0
    for item in spine:
        t = tokens(item)
        if len(t) < k:
            continue
        n += 1
        hit = idx.get(tuple(t[:k]))
        if hit:
            pos.append(hit[0])
    if n < 2:
        return None, None
    return len(pos) / n, (_lis(pos) / len(pos) if pos else 0.0)


def score(pred, gold):
    r = {}
    r["token_f1"] = token_f1(pred.text, gold.text, getattr(gold, "extra_text", ""))
    r["order"] = order_score(pred.text, gold.text)
    r["headings"] = f1_multiset([t for _, t in pred.headings], [t for _, t in gold.headings])
    lv = None
    if gold.headings and pred.headings:
        gm = collections.Counter((l, norm(t)) for l, t in gold.headings)
        pm = collections.Counter((l, norm(t)) for l, t in pred.headings)
        lv = sum((gm & pm).values()) / sum(gm.values())
    r["heading_levels"] = lv
    r["items"] = f1_multiset(pred.items, gold.items)
    r["cells"], r["tables_exact"] = table_scores(pred, gold)
    r["links"] = f1_multiset([u for _, u in pred.links], [u for _, u in gold.links], key=lambda x: x.strip())
    pt = " ".join(tokens(pred.text))
    def recall(items):
        items = [x for x in items if tokens(x)]
        if not items:
            return None
        return sum(1 for x in items if " ".join(tokens(x)) in pt) / len(items)
    # footnotes, speaker notes and review comments are each a recall of the note bodies found, in any
    # form, anywhere in the output text: tools put them inline, in a list or at the end.
    r["notes"] = recall(gold.notes)
    r["speaker_notes"] = recall(getattr(gold, "speaker_notes", []))
    r["comments"] = recall(getattr(gold, "comments", []))
    fv = [cellnorm(v) for v in getattr(gold, "formula_values", []) if cellnorm(v)]
    if fv:
        pc = collections.Counter(cellnorm(c) for c in pred.cells())
        pc.update(tokens(pred.text))
        need = collections.Counter(fv)
        r["formula_values"] = sum((need & pc).values()) / sum(need.values())
    else:
        r["formula_values"] = None
    sp = getattr(gold, "spine", [])
    if len(sp) >= 2:
        r["spine_cov"], r["spine_order"] = spine_scores(pred.text, sp)
    else:
        r["spine_cov"] = r["spine_order"] = None
    if gold.images or pred.images:
        r["images"] = 0.0 if not gold.images or not pred.images else min(gold.images, pred.images) / max(gold.images, pred.images)
    else:
        r["images"] = None
    parts = [r[k] for k in ("headings", "items", "cells", "links", "notes", "speaker_notes", "comments", "formula_values", "images") if r[k] is not None]
    r["structure"] = sum(parts) / len(parts) if parts else None
    comps = [x for x in (r["token_f1"], r["structure"]) if x is not None]
    r["overall"] = sum(comps) / len(comps) if comps else None
    return r
