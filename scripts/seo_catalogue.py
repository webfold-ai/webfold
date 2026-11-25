#!/usr/bin/env python3
"""Check and correct src/seo_report/catalogue.rs against what the rules emit under test.

    WEBFOLD_SEO_CATALOGUE_DUMP=/tmp/seo-codes.tsv cargo test --lib -p webfold seo_
    python3 scripts/seo_catalogue.py /tmp/seo-codes.tsv [--write]

The dump has one line per finding code a test built: code, categories, highest severity, scored
(see `seo_rules::catalogue_probe`). For each catalogue row whose code was emitted:
- the category is replaced when the rules emit the code under exactly one category;
- the severity is raised to the highest one emitted (a row is never lowered: a test may not reach
  the failing branch);
- the row becomes scored when any emitted finding was scored.
Without --write the differences are printed and the exit status is 1 when there are any.
"""
import re, sys

ROW = re.compile(r'^    \("([A-Z0-9_]+)", "([a-z0-9_]+)", "(fail|warn|info)", (true|false), "(.*)"\),$')
RANK = {"info": 0, "warn": 1, "fail": 2}

def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) != 1:
        sys.exit(__doc__)
    seen = {}
    for line in open(args[0]):
        code, cats, sev, scored = line.rstrip("\n").split("\t")
        seen[code] = (cats.split("|"), sev, scored == "true")
    path = "src/seo_report/catalogue.rs"
    out, changes, rows = [], [], set()
    for line in open(path).read().split("\n"):
        m = ROW.match(line)
        if not m:
            out.append(line)
            continue
        code, cat, sev, scored, desc = m.group(1), m.group(2), m.group(3), m.group(4) == "true", m.group(5)
        rows.add(code)
        if code in seen:
            cats, seen_sev, seen_scored = seen[code]
            new_cat = cats[0] if len(cats) == 1 else cat
            new_sev = seen_sev if RANK[seen_sev] > RANK[sev] else sev
            new_scored = scored or seen_scored
            if (new_cat, new_sev, new_scored) != (cat, sev, scored):
                changes.append(f"{code}: {cat}/{sev}/{scored} -> {new_cat}/{new_sev}/{new_scored}")
                cat, sev, scored = new_cat, new_sev, new_scored
        out.append(f'    ("{code}", "{cat}", "{sev}", {str(scored).lower()}, "{desc}"),')
    emitted_not_listed = sorted(set(seen) - rows)
    never_emitted = sorted(rows - set(seen))
    print(f"rows {len(rows)}; emitted under test {len(set(seen) & rows)}; rows to change {len(changes)}")
    for c in changes:
        print("  " + c)
    print(f"emitted but not in the catalogue ({len(emitted_not_listed)}): {emitted_not_listed}")
    print(f"in the catalogue but not recorded under test (some findings are not built through seo_rules::finding) ({len(never_emitted)}): {never_emitted}")
    if "--write" in sys.argv:
        open(path, "w").write("\n".join(out))
    elif changes or emitted_not_listed:
        sys.exit(1)

if __name__ == "__main__":
    main()
