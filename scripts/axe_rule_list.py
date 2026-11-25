#!/usr/bin/env python3
"""Generate src/lighthouse/axe/rule_ids.json from axe-core's own rule descriptors.

Provenance
----------
The list is read from the axe-core source tree, not from a number typed by hand:

* **axe-core 4.14.0** — the version **Lighthouse 13.6.0** depends on;
* the repository https://github.com/dequelabs/axe-core at the tag **v4.14.0**;
* one rule descriptor per file, ``lib/rules/<file>.json``, each carrying the rule's
  ``id``, ``impact`` and ``tags``.

The order of the list is the order axe's own build enumerates ``lib/rules/``: the rule
descriptor files sorted by file name.  The rule *id* comes from the descriptor's ``id``
field, which is not always the file name (``lib/rules/img-redundant-alt.json`` declares the
rule ``image-redundant-alt``), so the source file is recorded next to every rule.

The script refuses to write anything that is not exactly 105 rules long, and says why: a
list of a different length is evidence that the checkout is not the axe-core the port is
measured against.

Usage
-----
    python3 scripts/axe_rule_list.py <path-to-axe-core-checkout> [--out PATH] [--check]

``--check`` regenerates the list in memory and compares it with the committed file instead
of writing it (exit status 1 when they differ).
"""
import argparse
import json
import os
import sys

AXE_VERSION = "4.14.0"
AXE_TAG = "v4.14.0"
AXE_REPOSITORY = "https://github.com/dequelabs/axe-core"
LIGHTHOUSE_VERSION = "13.6.0"
RULES_SUBDIR = "lib/rules"
EXPECTED_RULE_COUNT = 105
DEFAULT_OUT = os.path.join("src", "lighthouse", "axe", "rule_ids.json")


def read_rules(checkout):
    """Read every rule descriptor under ``<checkout>/lib/rules``."""
    rules_dir = os.path.join(checkout, RULES_SUBDIR)
    if not os.path.isdir(rules_dir):
        raise SystemExit(
            "not an axe-core checkout: %s has no %s directory" % (checkout, RULES_SUBDIR))
    rules = []
    for name in sorted(os.listdir(rules_dir)):
        if not name.endswith(".json"):
            continue
        path = os.path.join(rules_dir, name)
        with open(path, encoding="utf-8") as handle:
            descriptor = json.load(handle)
        rule_id = descriptor.get("id")
        if not rule_id:
            raise SystemExit("rule descriptor %s has no id" % path)
        rules.append({
            "id": rule_id,
            "impact": descriptor.get("impact"),
            "tags": list(descriptor.get("tags", [])),
            "source": "%s/%s" % (RULES_SUBDIR, name),
        })
    return rules


def check_version(checkout):
    """Refuse a checkout that is not the axe-core version the port tracks."""
    manifest = os.path.join(checkout, "package.json")
    if not os.path.isfile(manifest):
        raise SystemExit("not an axe-core checkout: %s has no package.json" % checkout)
    with open(manifest, encoding="utf-8") as handle:
        version = json.load(handle).get("version")
    if version != AXE_VERSION:
        raise SystemExit(
            "axe-core %s is not the version the port tracks: the checkout is %s, "
            "the port tracks %s (tag %s)" % (AXE_VERSION, version, AXE_VERSION, AXE_TAG))


def build_list(rules):
    """The committed artifact: the provenance, the count and the rules."""
    return {
        "provenance": {
            "source": "axe-core",
            "version": AXE_VERSION,
            "tag": AXE_TAG,
            "repository": AXE_REPOSITORY,
            "rule_descriptors": "%s/<file>.json" % RULES_SUBDIR,
            "lighthouse": "Lighthouse %s depends on axe-core %s"
                          % (LIGHTHOUSE_VERSION, AXE_VERSION),
            "generated_by": "scripts/axe_rule_list.py",
            "order": "the order axe's build enumerates %s: the descriptor files by file name"
                     % RULES_SUBDIR,
            "note": "Generated file. Do not edit by hand: run "
                    "scripts/axe_rule_list.py <axe-core checkout>.",
        },
        "count": len(rules),
        "rules": rules,
    }


def render(rules):
    """The file as it is written: JSON, two spaces, one rule object per line."""
    lines = ["{"]
    lines.append('  "provenance": {')
    provenance = build_list(rules)["provenance"]
    items = list(provenance.items())
    for index, (key, value) in enumerate(items):
        comma = "," if index + 1 < len(items) else ""
        lines.append('    %s: %s%s' % (json.dumps(key), json.dumps(value), comma))
    lines.append("  },")
    lines.append('  "count": %d,' % len(rules))
    lines.append('  "rules": [')
    for index, rule in enumerate(rules):
        comma = "," if index + 1 < len(rules) else ""
        lines.append("    {")
        lines.append('      "id": %s,' % json.dumps(rule["id"]))
        lines.append('      "impact": %s,' % json.dumps(rule["impact"]))
        tags = ", ".join(json.dumps(tag) for tag in rule["tags"])
        lines.append('      "tags": [%s],' % tags)
        lines.append('      "source": %s' % json.dumps(rule["source"]))
        lines.append("    }%s" % comma)
    lines.append("  ]")
    lines.append("}")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("checkout", help="path to the axe-core checkout (tag v4.14.0)")
    parser.add_argument("--out", default=DEFAULT_OUT, help="where to write the list")
    parser.add_argument("--check", action="store_true",
                        help="compare with the committed file instead of writing it")
    args = parser.parse_args()

    checkout = os.path.abspath(args.checkout)
    check_version(checkout)
    rules = read_rules(checkout)
    print("read %d rule descriptors from %s" % (len(rules), os.path.join(checkout, RULES_SUBDIR)))
    if len(rules) != EXPECTED_RULE_COUNT:
        raise SystemExit(
            "refusing to write a list of %d rules: axe-core %s ships %d, and a list of another "
            "length is not evidence about the version the port is measured against"
            % (len(rules), AXE_VERSION, EXPECTED_RULE_COUNT))
    ids = [rule["id"] for rule in rules]
    if len(set(ids)) != len(ids):
        raise SystemExit("refusing to write a list with a repeated rule id")

    text = render(rules)
    if args.check:
        if not os.path.isfile(args.out):
            raise SystemExit("%s does not exist" % args.out)
        with open(args.out, encoding="utf-8") as handle:
            committed = handle.read()
        if committed != text:
            raise SystemExit("%s differs from the list generated from %s" % (args.out, checkout))
        print("%s is the list generated from %s" % (args.out, checkout))
        return
    with open(args.out, "w", encoding="utf-8") as handle:
        handle.write(text)
    print("wrote %d rules to %s" % (len(rules), args.out))


if __name__ == "__main__":
    main()
