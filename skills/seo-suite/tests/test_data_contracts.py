#!/usr/bin/env python3
"""Tier-B data contracts (item 782): the six data files land with the row
counts the coverage record measured from the source.

- data/playbooks.json        53 plays, 12 themes, 6 metrics_by_stage
- data/lifecycle.json        6 stage_thresholds, 6 stages, 7 change_events,
                             6 maturity_levels, 5 maturity dimensions,
                             6 dim_priority_by_stage
- data/launch-checklist.json 25 items
- data/loops.json            6 loops
- data/onboarding.json       6 rings
- data/markets.json          18 markets, 7 payment-word groups,
                             7 serp_occupancy tables, 5 complaint_lookalikes
"""
import json
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
DATA = os.path.join(PKG, "data")


def load(name):
    return json.load(open(os.path.join(DATA, name), encoding="utf-8"))


class Playbooks(unittest.TestCase):

    def test_53_plays_12_themes_6_metrics(self):
        m = load("playbooks.json")
        self.assertEqual(len(m.get("plays") or []), 53, "playbooks.json plays")
        self.assertEqual(len(m.get("themes") or []), 12, "playbooks.json themes")
        self.assertEqual(len(m.get("metrics_by_stage") or {}), 6, "metrics_by_stage")


class Lifecycle(unittest.TestCase):

    def setUp(self):
        self.m = load("lifecycle.json")

    def test_six_axis_counts(self):
        self.assertEqual(len(self.m.get("stage_thresholds") or []), 6)
        self.assertEqual(len(self.m.get("stages") or []), 6)
        self.assertEqual(len(self.m.get("change_events") or []), 7)
        self.assertEqual(len(self.m.get("maturity_levels") or []), 6)
        self.assertEqual(len(self.m.get("maturity") or []), 5)
        self.assertEqual(len(self.m.get("dim_priority_by_stage") or {}), 6)


class LaunchChecklist(unittest.TestCase):

    def test_25_items_with_the_recorded_ids(self):
        m = load("launch-checklist.json")
        items = m.get("items") or m
        if isinstance(items, dict):
            ids = set(items)
        else:
            ids = {i.get("id") for i in items}
        self.assertEqual(len(ids), 25)
        for want in ("reachable", "https", "robots", "noindex", "sitemap", "canonical",
                     "titles", "h1", "lang", "hreflang", "jsonld", "og", "viewport",
                     "not_found", "speed", "llms_txt", "ai_crawlers", "favicon",
                     "gsc_verify", "bing_verify", "conversion_tracking", "redirect_map",
                     "brand_profiles", "legal_pages", "cwv_field"):
            self.assertIn(want, ids, "launch-checklist item %s" % want)


class Loops(unittest.TestCase):

    def test_six_loops(self):
        m = load("loops.json")
        loops = m.get("loops") or m
        if isinstance(loops, dict):
            ids = set(loops)
        else:
            ids = {l.get("id") for l in loops}
        self.assertEqual(len(ids), 6)
        for want in ("weekly-ops", "profile-review", "quarterly-review", "product-change",
                     "stage-threshold", "site-move"):
            self.assertIn(want, ids)


class Onboarding(unittest.TestCase):

    def test_six_rings(self):
        m = load("onboarding.json")
        rings = m.get("rings") or m
        self.assertEqual(len(rings), 6)


class Markets(unittest.TestCase):

    def setUp(self):
        self.m = load("markets.json")

    def _markets(self):
        return self.m.get("markets") or {}

    def test_18_markets(self):
        self.assertEqual(len(self._markets()), 18)

    def test_payment_words_groups(self):
        pw = self.m.get("payment_words") or {}
        real = {k for k in pw if not k.startswith("_")}
        self.assertEqual(len(real), 7, "payment_words groups")

    def test_serp_occupancy_tables(self):
        so = self.m.get("serp_occupancy") or {}
        real = {k for k in so if not k.startswith("_")}
        self.assertEqual(len(real), 7, "serp_occupancy tables")

    def test_complaint_lookalikes(self):
        cl = self.m.get("complaint_lookalikes") or {}
        real = {k for k in cl if not k.startswith("_")}
        self.assertEqual(len(real), 5, "complaint_lookalikes markets")


if __name__ == "__main__":
    unittest.main()
