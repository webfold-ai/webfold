#!/usr/bin/env python3
"""Generate the dev-search-bench offline fixture corpus: 3 sites, HTML pages with internal
links, per-site sitemap.xml, fixtures/gold.json (known metadata + query relevance judgments),
and fixtures/registry.json (sha256 per REGRESSION-PLAN.md's fixture-registry convention).
Run once; output is committed, not regenerated at bench-run time."""
import hashlib
import json
import os

ROOT = os.path.join(os.path.dirname(__file__), "..", "bench", "dev-search-bench", "fixtures")

def page(title, description, keywords, heading, body_html, links):
    link_html = "\n".join(f'<li><a href="{href}">{text}</a></li>' for href, text in links)
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<meta name="description" content="{description}">
<meta name="keywords" content="{keywords}">
</head>
<body>
<h1>{heading}</h1>
{body_html}
<div class="related-links"><ul>
{link_html}
</ul></div>
</body>
</html>
"""

SITES = {}

# ── Site 1: gearhaven — outdoor gear store ──────────────────────────────────
gh_pages = {
    "index.html": page(
        "GearHaven — Outdoor Gear for Every Trail",
        "GearHaven sells tents, backpacks, sleeping bags and hiking boots for backcountry trips.",
        "outdoor gear, camping, hiking equipment",
        "Welcome to GearHaven",
        "<p>GearHaven is your source for outdoor gear: tents, backpacks, sleeping bags and hiking boots, tested on real trails before we sell them.</p>",
        [("tents.html", "Tents"), ("backpacks.html", "Backpacks"),
         ("sleeping-bags.html", "Sleeping Bags"), ("boots.html", "Hiking Boots"),
         ("about.html", "About Us")],
    ),
    "tents.html": page(
        "Tents — GearHaven",
        "Four-season and three-season backpacking tents reviewed for weight and weatherproofing.",
        "tents, backpacking tent, four-season tent, waterproof shelter",
        "Backpacking Tents",
        "<p>Our tent lineup covers ultralight three-season shelters and rugged four-season "
        "mountaineering tents. Every tent is seam-taped and tested in real rain and wind before "
        "it ships. A good tent is the single most important piece of camping gear you own.</p>",
        [("index.html", "Home"), ("backpacks.html", "Backpacks")],
    ),
    "backpacks.html": page(
        "Backpacks — GearHaven",
        "Multi-day backpacking packs from 40L to 65L with adjustable torso length.",
        "backpacks, backpacking pack, hiking backpack, internal frame",
        "Backpacking Packs",
        "<p>Carrying camping gear on a multi-day hike means a pack that fits. Our internal-frame "
        "backpacks range from 40L weekend packs to 65L expedition packs, each with adjustable "
        "torso length and a rain cover included.</p>",
        [("index.html", "Home"), ("tents.html", "Tents")],
    ),
    "sleeping-bags.html": page(
        "Sleeping Bags — GearHaven",
        "Down and synthetic sleeping bags rated from 15F to 32F for three-season camping.",
        "sleeping bags, down sleeping bag, camping gear, temperature rating",
        "Sleeping Bags",
        "<p>A warm night's sleep starts with the right sleeping bag. We stock down bags for low "
        "pack weight and synthetic bags for wet climates, rated from 15F to 32F.</p>",
        [("index.html", "Home"), ("boots.html", "Hiking Boots")],
    ),
    "boots.html": page(
        "Hiking Boots — GearHaven",
        "Waterproof hiking boots with ankle support for backcountry and day-hike trails.",
        "hiking boots, waterproof boots, trail footwear, ankle support",
        "Hiking Boots",
        "<p>Trail footwear matters as much as your tent. Our hiking boots are waterproof, "
        "offer real ankle support on rocky trails, and come in wide and narrow fits.</p>",
        [("index.html", "Home"), ("sleeping-bags.html", "Sleeping Bags")],
    ),
    "about.html": page(
        "About — GearHaven",
        "GearHaven is a small outdoor gear shop founded by backcountry guides.",
        "about gearhaven, company, outdoor guides",
        "About GearHaven",
        "<p>GearHaven was founded by backcountry guides who were tired of gear that failed on "
        "real trips. Every product we sell, we've carried ourselves.</p>",
        [("index.html", "Home")],
    ),
}
SITES["gearhaven"] = gh_pages

# ── Site 2: kitchentales — recipe blog ──────────────────────────────────────
kt_pages = {
    "index.html": page(
        "KitchenTales — Recipes Worth Repeating",
        "KitchenTales is a recipe blog covering pasta, baking, curry and bread recipes.",
        "recipes, cooking blog, home cooking",
        "Welcome to KitchenTales",
        "<p>KitchenTales collects recipes worth repeating: pasta carbonara, chocolate cake, "
        "Thai green curry and sourdough bread, tested in a real home kitchen.</p>",
        [("pasta-carbonara.html", "Pasta Carbonara"), ("chocolate-cake.html", "Chocolate Cake"),
         ("thai-green-curry.html", "Thai Green Curry"), ("sourdough-bread.html", "Sourdough Bread"),
         ("about.html", "About")],
    ),
    "pasta-carbonara.html": page(
        "Pasta Carbonara — KitchenTales",
        "Classic Roman pasta carbonara with eggs, pecorino, guanciale and black pepper.",
        "pasta carbonara, italian recipe, pasta, eggs",
        "Pasta Carbonara",
        "<p>Real carbonara has no cream — just eggs, pecorino romano, guanciale and black "
        "pepper, tossed with hot pasta off the heat so the eggs turn silky, not scrambled.</p>",
        [("index.html", "Home"), ("chocolate-cake.html", "Chocolate Cake")],
    ),
    "chocolate-cake.html": page(
        "Chocolate Cake — KitchenTales",
        "A dense, moist chocolate cake recipe with a simple ganache frosting.",
        "chocolate cake, baking, dessert, ganache",
        "Chocolate Cake",
        "<p>This chocolate cake is dense and moist, made with melted butter instead of oil, "
        "and finished with a two-ingredient ganache frosting that sets to a glossy shine.</p>",
        [("index.html", "Home"), ("pasta-carbonara.html", "Pasta Carbonara")],
    ),
    "thai-green-curry.html": page(
        "Thai Green Curry — KitchenTales",
        "Weeknight Thai green curry with coconut milk, green curry paste and vegetables.",
        "thai green curry, curry recipe, coconut milk, thai food",
        "Thai Green Curry",
        "<p>Thai green curry comes together fast on a weeknight: fry green curry paste in "
        "coconut cream, add the rest of the coconut milk, then vegetables and protein.</p>",
        [("index.html", "Home"), ("sourdough-bread.html", "Sourdough Bread")],
    ),
    "sourdough-bread.html": page(
        "Sourdough Bread — KitchenTales",
        "A beginner sourdough bread recipe using an active starter and a long cold proof.",
        "sourdough bread, baking, starter, bread recipe",
        "Sourdough Bread",
        "<p>This sourdough bread recipe uses a long cold proof in the fridge overnight, which "
        "develops flavor without needing a strong, mature starter.</p>",
        [("index.html", "Home"), ("thai-green-curry.html", "Thai Green Curry")],
    ),
    "about.html": page(
        "About — KitchenTales",
        "KitchenTales is written by a home cook documenting recipes that actually work.",
        "about kitchentales, home cook, blog",
        "About KitchenTales",
        "<p>KitchenTales is written by a home cook who got tired of recipes that don't work "
        "as written. Every recipe here has been made at least three times before it's posted.</p>",
        [("index.html", "Home")],
    ),
}
SITES["kitchentales"] = kt_pages

# ── Site 3: devnotes — technical docs site ──────────────────────────────────
dn_pages = {
    "index.html": page(
        "DevNotes — API Documentation",
        "DevNotes documents getting started, the API reference, authentication and deployment.",
        "api documentation, developer docs, reference",
        "DevNotes Documentation",
        "<p>DevNotes documents everything you need to integrate: getting started, the full "
        "API reference, authentication, and deployment.</p>",
        [("getting-started.html", "Getting Started"), ("api-reference.html", "API Reference"),
         ("authentication.html", "Authentication"), ("deployment.html", "Deployment"),
         ("faq.html", "FAQ")],
    ),
    "getting-started.html": page(
        "Getting Started — DevNotes",
        "Install the client, set an API key, and make your first API request in five minutes.",
        "getting started, quickstart, installation, tutorial",
        "Getting Started",
        "<p>Install the client library, set your API key as an environment variable, and make "
        "your first request. Most integrations take under five minutes to get a 200 response.</p>",
        [("index.html", "Home"), ("api-reference.html", "API Reference")],
    ),
    "api-reference.html": page(
        "API Reference — DevNotes",
        "Full endpoint reference: request parameters, response shapes and error codes.",
        "api reference, endpoints, parameters, error codes",
        "API Reference",
        "<p>Every endpoint is documented here with request parameters, response shapes, and "
        "the error codes it can return. Rate limits are listed per endpoint, not globally.</p>",
        [("index.html", "Home"), ("authentication.html", "Authentication")],
    ),
    "authentication.html": page(
        "Authentication — DevNotes",
        "API key and OAuth2 authentication, token refresh, and scopes.",
        "authentication, api key, oauth2, token refresh",
        "Authentication",
        "<p>Two authentication modes are supported: a static API key for server-to-server "
        "calls, and OAuth2 with refresh tokens for user-facing apps. Scopes are per-resource.</p>",
        [("index.html", "Home"), ("deployment.html", "Deployment")],
    ),
    "deployment.html": page(
        "Deployment — DevNotes",
        "Deploying to production: environment variables, health checks and rollback.",
        "deployment, production, environment variables, health checks",
        "Deployment",
        "<p>Production deployment needs three environment variables set, a health-check "
        "endpoint wired to your load balancer, and a rollback plan before you ship.</p>",
        [("index.html", "Home"), ("faq.html", "FAQ")],
    ),
    "faq.html": page(
        "FAQ — DevNotes",
        "Frequently asked questions about rate limits, API keys and support.",
        "faq, frequently asked questions, support",
        "Frequently Asked Questions",
        "<p>Common questions: how do I raise my rate limit, where do I rotate an API key, and "
        "how do I reach support. Answers to all three are on this page.</p>",
        [("index.html", "Home")],
    ),
}
SITES["devnotes"] = dn_pages

# ── Write pages + sitemap.xml per site ──────────────────────────────────────
for site, pages in SITES.items():
    site_dir = os.path.join(ROOT, site)
    os.makedirs(site_dir, exist_ok=True)
    for name, html in pages.items():
        with open(os.path.join(site_dir, name), "w") as f:
            f.write(html)
    urls = "\n".join(
        f"<url><loc>file://{os.path.abspath(os.path.join(site_dir, name))}</loc></url>"
        for name in pages
    )
    sitemap = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
        f"{urls}\n</urlset>\n"
    )
    with open(os.path.join(site_dir, "sitemap.xml"), "w") as f:
        f.write(sitemap)

# ── gold.json: known metadata + query relevance judgments ──────────────────
gold = {
    "sites": {},
    "queries": [
        {"site": "gearhaven", "query": "tent", "relevant": ["gearhaven/tents.html"]},
        {"site": "gearhaven", "query": "waterproof boots",
         "relevant": ["gearhaven/boots.html"]},
        {"site": "gearhaven", "query": "sleeping bag temperature rating",
         "relevant": ["gearhaven/sleeping-bags.html"]},
        {"site": "kitchentales", "query": "carbonara",
         "relevant": ["kitchentales/pasta-carbonara.html"]},
        {"site": "kitchentales", "query": "chocolate cake ganache",
         "relevant": ["kitchentales/chocolate-cake.html"]},
        {"site": "kitchentales", "query": "sourdough starter",
         "relevant": ["kitchentales/sourdough-bread.html"]},
        {"site": "devnotes", "query": "oauth2 authentication",
         "relevant": ["devnotes/authentication.html"]},
        {"site": "devnotes", "query": "rate limit",
         "relevant": ["devnotes/api-reference.html", "devnotes/faq.html"]},
        {"site": "devnotes", "query": "deployment rollback",
         "relevant": ["devnotes/deployment.html"]},
    ],
}
for site, pages in SITES.items():
    gold["sites"][site] = {
        "seed": f"{site}/index.html",
        "page_count": len(pages),
        "pages": {},
    }
    for name, html in pages.items():
        title = html.split("<title>")[1].split("</title>")[0]
        desc = html.split('name="description" content="')[1].split('"')[0]
        kw = html.split('name="keywords" content="')[1].split('"')[0]
        gold["sites"][site]["pages"][f"{site}/{name}"] = {
            "title": title,
            "description": desc,
            "keywords": kw,
        }

with open(os.path.join(ROOT, "gold.json"), "w") as f:
    json.dump(gold, f, indent=2, sort_keys=True)
    f.write("\n")

# ── registry.json: sha256 per fixture, per REGRESSION-PLAN.md §2 ──────────
registry = {"fixtures": []}
for dirpath, _dirnames, filenames in os.walk(ROOT):
    for fn in sorted(filenames):
        if fn in ("gold.json", "registry.json"):
            continue
        full = os.path.join(dirpath, fn)
        rel = os.path.relpath(full, ROOT)
        with open(full, "rb") as f:
            digest = hashlib.sha256(f.read()).hexdigest()
        registry["fixtures"].append({
            "path": f"fixtures/{rel}",
            "sha256": digest,
            "domain": "html" if fn.endswith((".html", ".htm")) else "sitemap",
        })
registry["fixtures"].sort(key=lambda e: e["path"])
with open(os.path.join(ROOT, "registry.json"), "w") as f:
    json.dump(registry, f, indent=2)
    f.write("\n")

total_pages = sum(len(p) for p in SITES.values())
print(f"wrote {total_pages} pages across {len(SITES)} sites, gold.json, registry.json ({len(registry['fixtures'])} entries)")
