#!/usr/bin/env python3
"""Generate the benchmark fixture sites from defects.json.

Output (default ./fixtures):
  pages-site/            control page + one page per page-scope defect (/d/<id>.html) + clean pages
  site-<defect-id>/      small site, clean except for one site-scope defect
  clean-site/            fully clean site
  ground_truth.json      planted (page, defect) pairs and clean pages for every site

Every page is rendered from the same template. Title, description, H1, image alt text, dates and prose
are generated per page from a seed (the page key), so no two pages share a title or description and
cross-page duplicate rules cannot fire by accident. A defect is then planted by applying its
declarative `html` operations to the rendered page; each operation asserts how many times its
pattern matched, so a stale pattern fails loudly instead of planting nothing.

The clean template is meant to be clean: it is a plain article with real structure (subheadings, a
table, two authoritative external links, related links, a JSON-LD graph with @ids, a WebP hero with a
srcset, a custom 404 page, security headers and a security.txt). Rules the template cannot satisfy on a
loopback fixture are listed in clean_baseline.md.

Operation types used in defects.json `html` lists:
  {"op": "sub", "old": str, "new": str, "count": 1, "new_repeat": {"text": str, "n": int}}
      literal replacement. new_repeat text is repeated n times and placed before `new`.
      `{page}` in `new` is replaced by the path of the page being planted.
  {"op": "re", "pattern": str, "repl": str, "count": 1, "flags": "s"}
      regex replacement (Python re syntax, backreferences as \\1). count 0 means "one or more".

Extra per-defect data (optional): "extra": {"routes": {...}, "files": {...}, "headers": {...}},
where header keys may use the placeholder "{page}" for the page being planted.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import shutil
import struct
import sys
import zlib
from datetime import date, timedelta
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_CATALOGUE = HERE / "defects.json"
DEFAULT_OUT = HERE / "fixtures"

SECURITY_HEADERS = {
    "Strict-Transport-Security": "max-age=31536000; includeSubDomains; preload",
    "Content-Security-Policy": ("default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; "
                                "object-src 'none'; base-uri 'self'; frame-ancestors 'none'; "
                                "require-trusted-types-for 'script'"),
    "X-Frame-Options": "DENY",
    "X-Content-Type-Options": "nosniff",
    "Referrer-Policy": "strict-origin-when-cross-origin",
    "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
    "Cross-Origin-Opener-Policy": "same-origin",
}
CACHE_CONTROL = "public, max-age=86400"

SITE_NAME = "Harbor Garden Guides"
SITE_CONTACT_EMAIL = "hello@example.org"
SITE_PHONE = "+1-555-0100"
SECURITY_TXT = (
    "Contact: mailto:security@example.org\n"
    "Expires: 2027-12-31T23:59:59Z\n"
    "Preferred-Languages: en\n"
)
# External links go to the second origin, the reference library that the benchmark serves itself on a
# second loopback address (serve.py, __ORIGIN2__). No real host is reachable from a fixture.
AUTHORITY_LINKS = (
    ("__ORIGIN2__/guides/raised-beds.html", "raised bed reference"),
    ("__ORIGIN2__/guides/compost.html", "compost reference"),
)
REFERENCE_PAGES = {
    "/index.html": ("Reference library", "Reference notes for the guides on this site, kept as plain static pages.",
                    ["Reference library", "This small library holds two reference notes. The guides on the other "
                     "origin link to these notes for background on raised beds and compost."]),
    "/guides/raised-beds.html": ("Raised bed reference notes", "Plain reference notes on raised beds for home growers.",
                                 ["Raised bed reference", "A raised bed is a planting area with a frame, filled with a "
                                  "mix of topsoil and compost. The soil in a raised bed warms earlier in spring than "
                                  "ground soil, which lets gardeners start cool crops sooner.",
                                  "Keep the bed no wider than an arm can reach so no one has to step on the soil. "
                                  "Water deeply and check the moisture with a finger before watering again."]),
    "/guides/compost.html": ("Compost reference notes", "Plain reference notes on compost for home growers.",
                             ["Compost reference", "Compost is decomposed plant and food waste. A pile needs a mix of "
                              "wet greens and dry browns, enough air, and regular turning to break down evenly.",
                              "Finished compost is dark, crumbly, and smells earthy. Spread a layer about two inches "
                              "deep over a bed in the fall and let the winter rain work it into the soil."]),
}

TOPICS = [
    "Raised Bed Gardens", "Composting Kitchen Scraps", "Rainwater Barrels", "Native Pollinator Plants",
    "Drip Irrigation", "Seed Saving", "Winter Greens", "Container Tomatoes", "Soil Testing",
    "Straw Mulch", "Cover Crops", "Fruit Tree Pruning", "Herb Spirals", "Spring Bulbs",
    "Backyard Chickens", "Worm Bins", "Succession Planting", "Shade Gardens", "Hedge Trimming",
    "Garden Tool Care", "Vertical Trellises", "Potting Mix", "Compost Tea", "Frost Protection",
    "Pollinator Hotels", "Seedling Trays", "Garden Paths", "Cold Frames", "Greywater Reuse",
    "Edible Borders", "Windowsill Herbs", "Balcony Strawberries", "Lawn Alternatives",
    "Bee Watering Stations", "Hand Weeding", "Hardy Perennials", "Garden Journals",
    "Compost Sifting", "Leaf Mold Piles", "Cut Flower Beds", "Garden Hoses",
]
ANGLES = [
    "Beginner Guide", "Seasonal Checklist", "Budget Plan", "Troubleshooting Guide",
    "Weekend Project", "Tools Overview", "Common Mistakes", "Small Yard Plan",
    "Starter Notes", "Practical Overview", "Field Guide", "Quick Reference",
]
TITLE_PATTERNS = [
    # one site suffix on every page, so the title pattern rules see one convention
    "{a} for {t} | Harbor Garden",
    "{a} for {t} at Home | Harbor Garden",
    "Practical {a} for {t} | Harbor Garden",
    "{a} on {t} for Busy Gardeners | Harbor Garden",
    "{t}: {a} for Home Gardeners | Harbor Garden",
    "{a}: {t} | Harbor Garden",
    "{t} {a} for Small Spaces | Harbor Garden",
    "{a} for {t}: Tips | Harbor Garden",
    "{t}: {a} | Harbor Garden",
]
# Titles are 46 to 56 characters: about 550 px at the search snippet font, under the 580 px truncation point.
TITLE_MIN, TITLE_MAX = 46, 56
# Descriptions are 122 to 130 characters: short enough for a 920 px search snippet, long enough for
# the 120 to 160 character guidance.
DESC_MIN, DESC_MAX = 122, 130
DESC_LEADS = [
    "Practical notes on {t} for home growers who want steady results.",
    "A plain guide to {t} for home growers, with checklists and planning steps.",
    "Notes on {t} for home growers: what to plan, what to buy and when to start.",
    "A short handbook on {t} for small yards and balconies.",
    "Everything you need to know about {t}, explained in plain language.",
    "Guidance on {t} for busy households with a few hours each week.",
    "Step by step notes on {t} for growers of every experience level.",
]
DESC_ENDINGS = [
    "Checklists are included.",
    "Keep it simple.",
    "Start small and learn.",
    "Local seasons matter most.",
    "Plain steps, no jargon.",
    "Read it once, then return to the parts you need.",
    "Costs and timing are covered in plain words.",
    "Each step explains why it matters.",
]

# Plain sentences. Short words and short sentences keep the Flesch reading ease in the 60 to 70 band.
# {topic} and {Topic} are filled with the page topic.
BANK = [
    "Good results usually start with a clear plan that is written down before any digging begins.",
    "Start with a small area so that the work stays easy to manage during a busy season.",
    "Write down what you plant, where you plant it, and the date you first put it in the ground.",
    "A simple notebook helps you remember which methods worked well and which ones need changing.",
    "Check your plants at least once each week, because small problems are simpler to solve early.",
    "Plants need enough light, a steady supply of water, and soil that drains well and holds nutrients.",
    "Healthy soil holds moisture between waterings and gives the roots a steady supply of food.",
    "Adding compost every season keeps the soil rich, crumbly, and easier to work with a fork.",
    "Watering deeply once or twice a week encourages roots to grow downward instead of staying near the surface.",
    "Water in the morning so that the leaves have time to dry before the cool evening air arrives.",
    "A layer of mulch keeps the soil moist during hot weather and slows the growth of unwanted weeds.",
    "Weeds are much easier to remove when the soil is damp, because the roots slide out more cleanly.",
    "Pull weeds while they are still small and young, before they flower and scatter their seeds.",
    "Look under the leaves for pests every few days, since many insects hide on the undersides of plants.",
    "Many insects are helpful, including ladybugs and lacewings, so it is wise to leave them alone.",
    "Rotating crops from one bed to another each year helps prevent soil problems from building up.",
    "Plant the tallest crops on the north side of the bed so that they do not shade the shorter plants.",
    "Choose varieties that are known to grow well in your region, because local conditions matter a great deal.",
    "Local shops and extension offices can tell you which plants perform best in your particular climate.",
    "Neighbors who grow vegetables nearby can share useful details about timing, soil, and common pests.",
    "Frost dates can change from one year to the next, so it is worth checking the forecast often.",
    "A simple calendar with planting dates, harvest dates, and notes about the weather is very helpful.",
    "Spring is often the busiest time of the year, so it helps to plan your tasks in advance.",
    "Summer plants need regular watering, especially during long stretches of hot and dry weather.",
    "Fall is a good time to plant garlic and cover crops, which protect the soil through the winter.",
    "Winter is an ideal season for reviewing last year's notes and planning the layout for next year.",
    "Clean your tools after each use, because dirt left on blades can slowly dull them and cause rust.",
    "Dry tools rust far less, so wipe them off thoroughly before putting them away in the shed.",
    "Wear gloves and sturdy shoes when you work outside, especially when you handle thorns or sharp stakes.",
    "Lift heavy bags of soil with your legs rather than your back, and ask for help with very large loads.",
    "Working in short sessions protects your energy and makes it easier to return to the task tomorrow.",
    "Take a short break about every half hour, and remember to drink water on warm and sunny days.",
    "A kneeling pad protects your knees during long jobs such as planting seedlings or pulling weeds.",
    "A small stool lets you sit close to the ground, which makes weeding easier on the back and knees.",
    "Label each row with the name and the sowing date so that you always know what is growing where.",
    "Plant each seed at the depth printed on the packet, since seeds sown too deep often fail to appear.",
    "Thin seedlings when they are a few inches tall, so that the remaining plants have room to develop.",
    "Crowded plants compete with one another for light, water, and nutrients, which lowers the total harvest.",
    "Install a trellis before a climbing plant needs support, so that the stems never have to be forced.",
    "Tie stems loosely with soft cloth so that the plant can keep growing without being squeezed.",
    "Harvest vegetables often, because frequent picking encourages most plants to keep producing new fruit.",
    "Pick herbs in the morning, after the dew has dried, for the strongest and most pleasant flavor.",
    "Store harvested crops in a cool and dry place, away from direct sunlight and from strong smelling foods.",
    "Peas and lettuce prefer mild weather, so they do best when the air is cool and the days are not too long.",
    "Tomatoes need full sun and warm days, and they will produce far less fruit in a shaded corner.",
    "Flowers that bloom at different times of the year provide food for bees and other pollinators all season.",
    "Bees need a reliable source of water as well as flowers, especially during long periods of dry weather.",
    "Set a shallow dish of water with a few stones in it so that bees have a safe place to land and drink.",
    "Native plants are adapted to local rainfall and soil, so they often need less water and less daily care.",
    "Leave some seed heads standing through winter, since many small birds depend on them for food.",
    "A compost bin turns kitchen scraps and yard waste into dark, rich soil that improves almost any bed.",
    "Keep a balance of wet greens, such as vegetable trimmings, and dry browns, such as fallen leaves and straw.",
    "Chop large scraps into smaller pieces, because small pieces break down far faster in the bin.",
    "Leave meat, dairy, and oily foods out of the compost pile, since they attract pests and smell unpleasant.",
    "Turn the pile every few weeks with a fork to bring air into the center where the decomposition happens.",
    "Finished compost looks dark and crumbly and smells pleasantly earthy, rather than sour or rotten.",
    "Test your soil once every few years to learn its pH level and the amounts of the main nutrients.",
    "A simple soil test shows whether the soil is too acidic or too alkaline for the crops you want to grow.",
    "Most vegetables grow best in soil that is close to neutral, so check the test results before adding lime.",
    "Sandy soil drains quickly and loses nutrients with rain, so it needs more frequent watering and feeding.",
    "Clay soil holds water for a long time and often benefits from regular additions of organic matter.",
    "Adding sand to heavy clay does not improve it, and compost is a much more reliable way to change its texture.",
    "Raised beds warm up sooner in the spring, which lets you plant earlier than you could in cold ground.",
    "Raised beds keep the soil loose and easy to work, and they reduce how often you need to bend and kneel.",
    "Build each bed no wider than your arm can comfortably reach, so that you never need to step on the soil.",
    "Leave paths wide enough for a wheelbarrow, since a narrow path makes every trip to the beds more difficult.",
    "Cardboard placed under a thick layer of mulch smothers grass and weeds without the need for digging.",
    "Remove the grass from the area before starting a new bed, because grass roots can grow back through the soil.",
    "Drip hoses deliver water slowly to the roots, which saves water and keeps the leaves dry and healthy.",
    "Check hoses and connections for leaks at the start of each season, before the busy watering months arrive.",
    "A rain barrel placed under a roof gutter can collect a surprising amount of water during a single storm.",
    "Keep a tight lid on the barrel so that mosquitoes cannot lay their eggs in the stored water.",
    "Rain water is usually softer than tap water, and many plants respond well to it during the growing season.",
    "Group plants that need similar amounts of water together, so that each bed can be watered on its own schedule.",
    "Set a timer or a reminder on your phone so that you remember to water during long and dry spells.",
    "Saving seed from healthy plants can lower your costs each year and help you adapt varieties to your yard.",
    "Let some pods dry fully on the plant before you pick them, because seeds need time to mature.",
    "Store dry seeds in paper envelopes inside a cool and dry room, away from humidity and direct light.",
    "Write the variety name and the year on every envelope, since unlabeled seeds are very hard to identify later.",
    "Buy seed in small amounts when you are new to a crop, so that you do not waste money on unused packets.",
    "Start tomatoes indoors about six weeks before the date of the last spring frost in your area.",
    "Set seedlings outside for a week before planting them in the bed, so that their leaves can adjust to sun and wind.",
    "Plant seedlings on a mild and cloudy day if you can, because the roots suffer less stress in gentle weather.",
    "Water seedlings from below, by standing the tray in a shallow dish, so that the stems and leaves stay dry.",
    "Cover young plants with a light cloth on cold nights, and remove the cover again when the day is warm.",
    "Notice how much direct sun each spot receives during the day, because light is one of the most important factors.",
    "Most fruiting plants need at least six to eight hours of direct sun each day to set a good crop.",
    "Leafy greens tolerate partial shade better than fruiting plants, which makes them a good choice for shady spots.",
    "Watch a spot for a full day before you plant there, since the amount of sun can change with the seasons.",
    "Small changes to watering, feeding, and spacing can make a surprisingly large difference to the final harvest.",
    "Keep notes about pests, weather, and yields, because patterns become clear only after several seasons of records.",
    "Review your notes in winter and change the methods that did not work, while keeping the ones that did.",
    "Expect some failures, since every season teaches something new about soil, weather, and the habits of pests.",
    "Try one new crop each year and learn from it, rather than trying to change everything in a single season.",
    "Share extra produce with neighbors or with a local food bank, which reduces waste and builds community ties.",
    "Reclaimed boards and donated containers can work very well for small beds, as long as they are sound and clean.",
    "Check old wooden boards for chemical treatments before you use them, because some preservatives can enter the soil.",
    "Choose untreated wood for vegetable beds whenever you can, since it is safer for the soil and for the people who eat the food.",
    "A simple shed keeps tools dry and makes them easier to find, which saves time on busy mornings.",
    "Hang tools on hooks along the wall so that they are always within reach and never left lying on the ground.",
    "Keep paths clear of clutter, so that you can move safely with a full bucket or a wheelbarrow of soil.",
    "Plan the layout on paper before you dig anything, because a simple sketch shows spacing and sun exposure clearly.",
    "Measure each bed carefully, so that you know how many plants will fit before you buy any seedlings.",
    "Read the seed packet for the spacing and the number of days to harvest, since both details vary by variety.",
    "Most seeds sprout within one to two weeks when the soil is warm, moist, and free from heavy crusting.",
    "If nothing grows, check the soil moisture and the temperature, because cold or waterlogged soil stops germination.",
    "Slow growth often comes from cold soil, shade, or a shortage of nutrients rather than from a single disease.",
    "Yellow leaves can mean that the plant is getting too much water or too little nitrogen from the soil.",
    "Brown leaf edges often point to dry soil, strong heat, or a sudden change in the weather during the week.",
    "Holes in leaves usually come from chewing insects, so look closely at the plant to identify the culprit.",
    "Spots on leaves can mean a fungal problem, so remove the worst affected leaves before the disease spreads.",
    "Bag sick plant parts and throw them away instead of adding them to the compost, because the spores can survive.",
    "Good airflow between plants reduces many fungal problems, which is one reason why spacing matters so much.",
    "Water the soil at the base of each plant rather than the leaves, because wet foliage can spread disease quickly.",
    "When a plant fails, write down what happened and what the weather was like, and then try again next season.",
    "Water about 2 inches each week during dry spells, and check the soil with your finger before adding more.",
    "Plan about 3 hours of work each week during the busy season, so that the tasks do not pile up unexpectedly.",
    "Leave about 18 inches between tomato plants so that air can move freely and the fruit can ripen evenly.",
    "Spread a layer of compost about 2 inches deep over the bed in the fall, and let the winter rain work it in.",
    "I suggest starting with one bed before you build more, because a small success is a good way to learn.",
    "In my experience, simple routines last longer than ambitious plans, especially during the busiest weeks.",
    "We think short weekly visits work well for most people, because they keep the work manageable and enjoyable.",
    "We recommend checking the forecast before you plant, since a late frost can damage tender seedlings overnight.",
    "I like to keep a small pot of herbs near the back door, because fresh basil and parsley are easy to reach.",
    "Starting {topic} with one simple bed is a sensible way to learn the basics before expanding.",
    "{Topic} rewards patience much more than speed, because most results appear slowly over several seasons.",
    "Keeping {topic} simple during the first season makes it easier to notice what is really working.",
    "A short weekly check of {topic} saves a great deal of time and trouble later in the year.",
    "Many people find {topic} much easier after they have completed one full year of careful notes.",
    "Reading about {topic} before buying any supplies helps you avoid spending money on items you do not need.",
]
# Sentences that every page carries, so the first-person and numeric checks are always met.
FORCED = [
    "I suggest starting with one bed before you build more.",
    "We think short weekly visits work well for most people.",
    "Water about 2 inches each week during dry spells.",
    "Plan about 3 hours of work each week during the busy season.",
]
BODY_WORDS = 830  # words of body sentences per page (the article is then about 950 words with the rest)

# (section heading, two subheadings). The first heading is the one the heading-level-skip defect edits.
SECTIONS = [
    ("Getting started", ("Pick a good spot", "Plan the layout")),
    ("Choosing the right setup", ("Beds and containers", "Tools and supplies")),
    ("Seasonal timing", ("Spring and summer", "Fall and winter")),
    ("Common questions", ("Why plants fail", "How much time it takes")),
]
SEASON_TABLE = {
    "caption": "Seasonal checklist. Source: Harbor Garden Guides editorial team.",
    "head": ("Task", "When", "Notes"),
    "rows": [
        ("Sow cool crops", "Early spring", "Peas and lettuce tolerate cold soil"),
        ("Plant warm crops", "After the last frost", "Tomatoes need full sun and heat"),
        ("Mulch beds", "Early summer", "Keeps the soil moist and cool"),
        ("Add compost", "Fall", "Spread about 2 inches deep"),
        ("Clean tools", "Late fall", "Wipe, sharpen and oil before storage"),
    ],
}

LAYOUT_CSS = (
    "html{font-family:Georgia,serif}\n"
    "body{margin:0;color:#1d2b1f;background:#ffffff;line-height:1.6;font-size:18px}\n"
    "main{max-width:44rem;margin:0 auto;padding:1.5rem}\n"
    "nav ul{list-style:none;display:flex;flex-wrap:wrap;gap:0.5rem 2rem;padding:0;margin:0}\n"
    "nav a{display:block;min-width:3rem;padding:0.75rem 0.5rem;line-height:1.5;text-align:center}\n"
    "nav li{margin:0 1rem 0 0}\n"
    "a{color:#1a5c2e}\n"
    "footer a{display:inline-block;line-height:3rem;padding:0 0.5rem}\n"
    "main article a{display:inline-block;line-height:3rem;padding:0 0.125rem}\n"
    "input,button{min-height:48px;font-size:1rem}\n"
    ".table-responsive{overflow-x:auto}\n"
    "table{border-collapse:collapse;width:100%}\n"
    "th,td{text-align:left;padding:0.5rem;border-bottom:1px solid #cfd8cf}\n"
    "img{max-width:100%;height:auto}\n"
    ".skip-link{position:absolute;left:-999px}\n"
    ".skip-link:focus{left:1rem;top:1rem}\n"
    "footer{max-width:44rem;margin:0 auto;padding:1rem 1.5rem;color:#2f3e31}\n"
)

CONTROL_EXTRA_STYLE = ""
LONG_DESCRIPTION = (
    "Raised bed gardening covers site selection, soil mixing, drip watering, seasonal planting calendars, "
    "pest checks, companion planting, mulching routines, tool care, winter protection, and simple record "
    "keeping that helps small yards produce steady harvests for families in many climates and budgets."
)
LONG_TITLE = (
    "Raised bed gardening guide covering site planning, soil mixing, watering, pests, seasonal calendars "
    "and many other practical details for every yard"
)


class PlantError(RuntimeError):
    """Raised when a defect operation does not match the rendered page exactly as expected."""


# ----------------------------------------------------------------------------------------------
# images and static assets
# ----------------------------------------------------------------------------------------------
def make_png(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


class _BitWriter:
    """LSB-first bit writer, as used by the WebP lossless bitstream."""

    def __init__(self) -> None:
        self.value = 0
        self.nbits = 0

    def write(self, value: int, bits: int) -> None:
        if value < 0 or value >= (1 << bits):
            raise ValueError(f"value {value} does not fit in {bits} bits")
        self.value |= value << self.nbits
        self.nbits += bits

    def to_bytes(self) -> bytes:
        n = (self.nbits + 7) // 8
        return self.value.to_bytes(max(n, 1), "little")


def _vp8l_single_symbol(bw: _BitWriter, symbol: int, alphabet_is_8bit: bool = True) -> None:
    """A prefix code with exactly one symbol: 0 bits per decoded symbol."""
    bw.write(1, 1)  # simple code
    bw.write(0, 1)  # one symbol
    if symbol < 256:
        bw.write(1, 1)  # first symbol fits in 8 bits
        bw.write(symbol, 8)
    else:
        bw.write(0, 1)
        bw.write(symbol, 1)


def make_webp(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    """A lossless WebP (VP8L) image of one solid colour, using single-symbol prefix codes.

    Every pixel decodes to the same colour, so the image data needs no bits per pixel. The file is a
    valid WebP; PIL decodes it in the test run. Standard library only.
    """
    if not (1 <= width <= 16384 and 1 <= height <= 16384):
        raise ValueError("bad WebP size")
    bw = _BitWriter()
    bw.write(0x2F, 8)  # VP8L signature
    bw.write(width - 1, 14)
    bw.write(height - 1, 14)
    bw.write(0, 1)  # alpha_is_used
    bw.write(0, 3)  # version
    bw.write(0, 1)  # no transform
    bw.write(0, 1)  # no colour cache
    bw.write(0, 1)  # no meta prefix codes: one group
    _vp8l_single_symbol(bw, rgb[1])  # green
    _vp8l_single_symbol(bw, rgb[0])  # red
    _vp8l_single_symbol(bw, rgb[2])  # blue
    _vp8l_single_symbol(bw, 255)  # alpha
    _vp8l_single_symbol(bw, 0)  # distance
    payload = bw.to_bytes()
    chunk = b"VP8L" + struct.pack("<I", len(payload)) + payload
    if len(payload) % 2:
        chunk += b"\x00"
    return b"RIFF" + struct.pack("<I", 4 + len(chunk)) + b"WEBP" + chunk


def make_logo_svg() -> str:
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="112" height="112" viewBox="0 0 112 112">'
            '<rect width="112" height="112" rx="16" fill="#1a5c2e"/>'
            '<path d="M28 74 L56 34 L84 74 Z" fill="#f4f1e8"/></svg>\n')


BASE_ASSETS: dict[str, bytes | str] = {
    "assets/site.css": LAYOUT_CSS,
    "js/app.js": "document.documentElement.classList.add('js');\n",
    "js/heavy.js": "window.harborHeavy = { version: 1 };\n",
    "favicon.svg": (
        '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">'
        '<rect width="32" height="32" rx="6" fill="#1a5c2e"/></svg>\n'
    ),
    "images/logo.svg": make_logo_svg(),
    "js/decor.js": (
        "// Decorative only: adds an ornament with no text and no link. Built with DOM calls (Trusted Types).\n"
        "document.addEventListener('DOMContentLoaded', function () {\n"
        "  var main = document.querySelector('main');\n"
        "  var ns = 'http://www.w3.org/2000/svg';\n"
        "  var svg = document.createElementNS(ns, 'svg');\n"
        "  svg.setAttribute('width', '48');\n"
        "  svg.setAttribute('height', '12');\n"
        "  svg.setAttribute('viewBox', '0 0 48 12');\n"
        "  svg.setAttribute('focusable', 'false');\n"
        "  var line = document.createElementNS(ns, 'path');\n"
        "  line.setAttribute('d', 'M0 6H20M28 6H48');\n"
        "  line.setAttribute('stroke', '#1a5c2e');\n"
        "  line.setAttribute('stroke-width', '2');\n"
        "  svg.appendChild(line);\n"
        "  var dot = document.createElementNS(ns, 'circle');\n"
        "  dot.setAttribute('cx', '24');\n"
        "  dot.setAttribute('cy', '6');\n"
        "  dot.setAttribute('r', '3');\n"
        "  dot.setAttribute('fill', '#1a5c2e');\n"
        "  svg.appendChild(dot);\n"
        "  var ornament = document.createElement('div');\n"
        "  ornament.setAttribute('aria-hidden', 'true');\n"
        "  ornament.className = 'ornament';\n"
        "  ornament.appendChild(svg);\n"
        "  main.insertBefore(ornament, main.firstChild);\n"
        "});\n"
    ),
}
BINARY_ASSETS = {
    "images/hero.webp": lambda: make_webp(800, 450, (120, 170, 110)),
    "images/hero-400.webp": lambda: make_webp(400, 225, (120, 170, 110)),
    "images/IMG_0001.png": lambda: make_png(800, 450, (120, 170, 110)),
    "images/og.png": lambda: make_png(1200, 630, (26, 92, 46)),
}


# ----------------------------------------------------------------------------------------------
# page content
# ----------------------------------------------------------------------------------------------
def _fmt(sentence: str, topic: str) -> str:
    return sentence.replace("{topic}", topic.lower()).replace("{Topic}", topic)


FUNCTION_WORDS = set(
    "the and a an to of in on for with at by from that this these those it its is are be was were as or if so "
    "you your we our i my they them their can will do does not no yes more most each every than then there here "
    "when while what which who how all any some such also into about over under only just other many much very "
    "one two three four five six seven eight ten week weeks inch inches hour hours".split())
CONTENT_WORD_CAP = 8  # per page: no content word may appear more often than this


def _content_words(sentence: str) -> list[str]:
    return [w for w in re.findall(r"[a-z]+", sentence.lower()) if len(w) > 3 and w not in FUNCTION_WORDS]


def _body_chunks(rng: random.Random, topic: str) -> list[list[str]]:
    """Eight groups of sentences for the eight subsections, each about BODY_WORDS / 8 words."""
    picks = [s for s in BANK if s not in FORCED]
    rng.shuffle(picks)
    chosen = list(FORCED)
    counts: dict[str, int] = {}
    for sentence in chosen:
        for w in _content_words(_fmt(sentence, topic)):
            counts[w] = counts.get(w, 0) + 1
    words = sum(len(_fmt(s, topic).split()) for s in chosen)
    for candidate in picks:
        if words >= BODY_WORDS:
            break
        formatted = _fmt(candidate, topic)
        found = _content_words(formatted)
        if any(counts.get(w, 0) + found.count(w) > CONTENT_WORD_CAP for w in set(found)):
            continue
        chosen.append(candidate)
        for w in found:
            counts[w] = counts.get(w, 0) + 1
        words += len(formatted.split())
    for _ in range(200):
        rng.shuffle(chosen)
        sentences = [_fmt(s, topic) for s in chosen]
        groups: list[list[str]] = [[] for _ in range(8)]
        for idx, sentence in enumerate(sentences):
            groups[idx % 8].append(sentence)
        document = [s for g in groups for s in g]
        if not any(_edge_words(a) & _edge_words(b) for a, b in zip(document, document[1:])):
            break
    return groups


def _edge_words(sentence: str) -> set[str]:
    """The last and first word of a sentence, lower-cased and without punctuation."""
    words = [re.sub(r"[^a-z]", "", w.lower()) for w in sentence.split()]
    words = [w for w in words if w]
    return {words[0], words[-1]} if words else set()


class PageContent:
    __slots__ = ("key", "topic", "title", "description", "h1", "alt", "sections", "published", "modified")

    def __init__(self, key: str, used_titles: set[str], used_descs: set[str]):
        seed = int(hashlib.sha256(key.encode("utf-8")).hexdigest()[:16], 16)
        rng = random.Random(seed)
        self.key = key
        self.topic = rng.choice(TOPICS)
        self.title = _title(rng, self.topic, used_titles)
        used_titles.add(self.title)
        self.description = _description(rng, self.topic, used_descs)
        used_descs.add(self.description)
        self.h1 = self.title.split(" | ")[0]
        self.alt = f"Labelled diagram of {self.topic.lower()} in a small yard"
        groups = _body_chunks(rng, self.topic)
        self.sections = []
        for s, (heading, subs) in enumerate(SECTIONS):
            blocks = []
            for k in range(2):
                chunk = groups[s * 2 + k]
                half = (len(chunk) + 1) // 2
                paras = [" ".join(chunk[:half]), " ".join(chunk[half:])]
                blocks.append((subs[k], [p for p in paras if p]))
            self.sections.append((heading, blocks))
        start = date(2026, 1, 15)
        self.published = start + timedelta(days=rng.randint(0, 60))
        self.modified = self.published + timedelta(days=rng.randint(20, 200))


def _title(rng: random.Random, topic: str, used: set[str]) -> str:
    combos = [(p, a) for p in TITLE_PATTERNS for a in ANGLES]
    rng.shuffle(combos)
    for pattern, angle in combos:
        candidate = pattern.format(a=angle, t=topic)
        if TITLE_MIN <= len(candidate) <= TITLE_MAX and candidate not in used:
            return candidate
    raise PlantError(f"no unique {TITLE_MIN}-{TITLE_MAX} character title for topic {topic!r}")


def _description(rng: random.Random, topic: str, used: set[str]) -> str:
    t = topic.lower()
    leads = [lead.replace("{t}", t) for lead in DESC_LEADS]
    rng.shuffle(leads)
    for lead in leads:
        endings = list(DESC_ENDINGS)
        rng.shuffle(endings)
        for e1 in endings:
            candidates = [f"{lead} {e1}"] + [f"{lead} {e1} {e2}" for e2 in endings if e2 != e1]
            for candidate in candidates:
                if DESC_MIN <= len(candidate) <= DESC_MAX and candidate not in used:
                    return candidate
    raise PlantError(f"no unique {DESC_MIN}-{DESC_MAX} character description for topic {topic!r}")


def _esc(s: str) -> str:
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;")


def short_title(title: str) -> str:
    """The title without the site suffix, for link text."""
    return title.split(" | ")[0]


def _lastmod_text(d: date) -> str:
    return f"{d.day} {d.strftime('%B')} {d.year}"


def _jsonld(content: PageContent, path: str, kind: str) -> str:
    canonical = f"__BASE__{public_path(path)}"
    org_id, site_id, person_id = "__BASE__/#organization", "__BASE__/#website", "__BASE__/authors/ana-reyes.html#person"
    graph: list[dict] = [
        {"@type": "Organization", "@id": org_id, "name": SITE_NAME, "url": "__BASE__/",
         "logo": {"@type": "ImageObject", "@id": "__BASE__/#logo", "url": "__BASE__/images/logo.svg"},
         "contactPoint": {"@type": "ContactPoint", "contactType": "customer service",
                          "telephone": SITE_PHONE, "email": SITE_CONTACT_EMAIL}},
        {"@type": "WebSite", "@id": site_id, "name": SITE_NAME, "url": "__BASE__/",
         "publisher": {"@id": org_id},
         "potentialAction": {"@type": "SearchAction", "target": "__BASE__/?q={search_term_string}",
                             "query-input": "required name=search_term_string"}},
        {"@type": "Person", "@id": person_id, "name": "Ana Reyes", "url": "__BASE__/authors/ana-reyes.html"},
    ]
    if kind == "index":
        graph.append({"@type": "CollectionPage", "@id": canonical + "#page", "name": content.h1,
                      "description": content.description, "url": canonical,
                      "isPartOf": {"@id": site_id}})
    else:
        main: dict = {"@type": "Article" if kind == "article" else "WebPage", "@id": canonical + "#page"}
        if kind == "article":
            main["headline"] = content.h1
        else:
            main["name"] = content.h1
        main.update({
            "description": content.description,
            "url": canonical,
            "mainEntityOfPage": {"@id": canonical + "#page"},
            "image": "__BASE__/images/og.png",
            "datePublished": content.published.isoformat(),
            "dateModified": content.modified.isoformat(),
        })
        main["author"] = {"@id": person_id}
        main["publisher"] = {"@id": org_id}
        main["isPartOf"] = {"@id": site_id}
        if path != "/index.html" and path != "/":
            main["breadcrumb"] = {"@id": canonical + "#breadcrumb"}
        graph.append(main)
        if path != "/index.html" and path != "/":
            graph.append({"@type": "BreadcrumbList", "@id": canonical + "#breadcrumb",
                          "itemListElement": [
                              {"@type": "ListItem", "position": 1, "name": "Home", "item": {"@id": "__BASE__/#page"}},
                              {"@type": "ListItem", "position": 2, "name": content.h1,
                               "item": {"@id": canonical + "#page"}}]})
    return json.dumps({"@context": "https://schema.org", "@graph": graph}, separators=(",", ":"))


def _body_html(content: PageContent) -> str:
    parts: list[str] = []
    for s, (heading, blocks) in enumerate(content.sections):
        parts.append(f"<h2>{heading}</h2>")
        for sub, paragraphs in blocks:
            parts.append(f"<h3>{sub}</h3>")
            parts.extend(f"<p>{p}</p>" for p in paragraphs)
        if heading == "Seasonal timing":
            rows = "".join("<tr>" + "".join(f"<td>{_esc(c)}</td>" for c in row) + "</tr>" for row in SEASON_TABLE["rows"])
            head = "".join(f'<th scope="col">{_esc(c)}</th>' for c in SEASON_TABLE["head"])
            parts.append('<div class="table-responsive"><table>'
                         f"<caption>{SEASON_TABLE['caption']}</caption>"
                         f"<thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>")
    return "\n".join(parts)


def _further_reading() -> str:
    links = " and ".join(f'<a href="{href}">{_esc(text)}</a>' for href, text in AUTHORITY_LINKS)
    return f"<p>Further reading is in the reference library: {links}.</p>"


def build_reference_library(out: Path) -> None:
    """The second origin. Plain static pages with no defects; never crawled by the tools, only linked."""
    pages = {}
    for path, (title, desc, paras) in REFERENCE_PAGES.items():
        body = "".join(f"<p>{_esc(p)}</p>" for p in paras[1:])
        pages[path] = (f'<!DOCTYPE html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n'
                       f'<meta name="viewport" content="width=device-width, initial-scale=1">\n'
                       f'<title>{_esc(title)} | Harbor Garden</title>\n'
                       f'<meta name="description" content="{_esc(desc)}">\n'
                       f'<link rel="canonical" href="__BASE__{path}">\n'
                       f'<link rel="stylesheet" href="/assets/site.css">\n</head>\n<body>\n<main id="main">'
                       f'<article><h1>{_esc(paras[0])}</h1>{body}</article></main>\n'
                       f'<footer><p>Reference library for Harbor Garden.</p></footer>\n</body>\n</html>\n')
    write_site(out, pages, indexable=list(pages))


def render_page(content: PageContent, path: str, *, footer_links: list[str], nav_links: list[tuple[str, str]],
                kind: str = "article", related: list[tuple[str, str]] | None = None, body_extra: str = "",
                index_links: list[tuple[str, str]] | None = None, body_title: str | None = None) -> str:
    """Render the clean template for one page. Returns the clean HTML (no defects applied).

    kind: "article" (Article schema), "web" (WebPage schema) or "index" (CollectionPage schema).
    """
    t = content.title
    d = content.description
    h1 = body_title or content.h1
    canonical = f"__BASE__{public_path(path)}"
    jsonld_text = _jsonld(content, path, kind)
    nav = "".join(f'<li><a href="{href}">{_esc(text)}</a></li>' for href, text in nav_links)
    footer = " ".join(footer_links)
    body = _body_html(content) if kind != "index" else f"<p>{INDEX_INTRO}</p>"
    related_block = ""
    if related:
        items = "".join(f'<li><a href="{href}">{_esc(text)}</a></li>' for href, text in related)
        related_block = f"<h2>Related guides</h2>\n<ul>{items}</ul>\n"
    index_block = ""
    if index_links:
        items = "".join(f'<li><a href="{href}">{_esc(text)}</a></li>' for href, text in index_links)
        index_block = f"<h2>All guides</h2>\n<ul>{items}</ul>\n"
    byline_date = _lastmod_text(content.modified)
    og_type = "article" if kind == "article" else "website"
    html = f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{_esc(t)}</title>
<meta name="description" content="{_esc(d)}">
<link rel="canonical" href="{canonical}">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<meta property="og:type" content="{og_type}">
<meta property="og:title" content="{_esc(t)}">
<meta property="og:description" content="{_esc(d)}">
<meta property="og:url" content="{canonical}">
<meta property="og:image" content="__BASE__/images/og.png">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{_esc(t)}">
<meta name="twitter:description" content="{_esc(d)}">
<meta name="twitter:image" content="__BASE__/images/og.png">
<script type="application/ld+json">{jsonld_text}</script>
<link rel="preload" as="image" href="/images/hero.webp" type="image/webp">
<link rel="stylesheet" href="/assets/site.css">
<script src="/js/app.js" defer></script>
</head>
<body>
<a class="skip-link" href="#main">Skip to main content</a>
<header>
<nav aria-label="Primary"><ul>{nav}</ul></nav>
</header>
<main id="main">
<article>
<h1>{_esc(h1)}</h1>
<p class="byline">By <span rel="author"><a href="/authors/ana-reyes.html">Ana Reyes</a></span> &middot; Updated <time datetime="{content.modified.isoformat()}">{byline_date}</time></p>
<img src="__BASE__/images/hero.webp" srcset="__BASE__/images/hero-400.webp 400w, __BASE__/images/hero.webp 800w" sizes="(max-width: 44rem) 100vw, 44rem" width="360" height="202" alt="{_esc(content.alt)}" fetchpriority="high">
{body}
{_further_reading()}
{body_extra}
{related_block}{index_block}<form action="/" method="get">
<label for="q">Search the guides</label>
<input id="q" name="q" type="search">
<button type="submit">Search</button>
</form>
</article>
</main>
<footer><p>&copy; 2026 {SITE_NAME}. {footer}</p></footer>
</body>
</html>
"""
    return html


# ----------------------------------------------------------------------------------------------
# operations
# ----------------------------------------------------------------------------------------------
def apply_ops(html: str, ops: list[dict], page: str, defect_id: str) -> str:
    for op in ops:
        kind = op["op"]
        count = op.get("count", 1)
        if kind == "sub":
            old = op["old"]
            new = op.get("new", "").replace("{page}", page)
            if "new_repeat" in op:
                rep = op["new_repeat"]
                new = op.get("new_prefix", "") + rep["text"] * int(rep["n"]) + new
            elif "new_prefix" in op:
                new = op["new_prefix"] + new
            found = html.count(old)
            if (count == 0 and found < 1) or (count != 0 and found != count):
                raise PlantError(f"{defect_id}: sub pattern {old[:60]!r} matched {found} times on {page}, expected {count}")
            html = html.replace(old, new) if count == 0 else html.replace(old, new, count)
        elif kind == "re":
            flags = re.S if "s" in op.get("flags", "") else 0
            pat = re.compile(op["pattern"], flags)
            found = len(pat.findall(html))
            if (count == 0 and found < 1) or (count != 0 and found != count):
                raise PlantError(f"{defect_id}: regex {op['pattern'][:60]!r} matched {found} times on {page}, expected {count}")
            html = pat.sub(op["repl"], html)
        else:
            raise PlantError(f"{defect_id}: unknown op {kind!r}")
    return html


# ----------------------------------------------------------------------------------------------
# site writer
# ----------------------------------------------------------------------------------------------
NOT_FOUND_HTML = (
    '<!DOCTYPE html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n'
    '<meta name="viewport" content="width=device-width, initial-scale=1">\n'
    '<title>Page not found | Harbor Garden Guides</title>\n'
    '<meta name="description" content="The page you asked for is not here. Use the links below to find a guide.">\n'
    '<link rel="icon" href="/favicon.svg" type="image/svg+xml">\n'
    '<link rel="stylesheet" href="/assets/site.css">\n</head>\n<body>\n'
    '<header><nav aria-label="Primary"><ul><li><a href="/">Home</a></li>'
    '<li><a href="/about.html">About</a></li></ul></nav></header>\n'
    '<main id="main"><article><h1>Page not found</h1>\n'
    '<p>The address may be mistyped or the guide may have moved. Return to the <a href="/">home page</a> '
    'or read the <a href="/about.html">about page</a>.</p></article></main>\n'
    '<footer><p>&copy; 2026 Harbor Garden Guides.</p></footer>\n</body>\n</html>\n'
)


def write_file(root: Path, rel: str, data: bytes | str) -> None:
    target = root / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(data, str):
        data = data.encode("utf-8")
    target.write_bytes(data)


def write_static(root: Path) -> None:
    for rel, content in BASE_ASSETS.items():
        write_file(root, rel, content)
    for rel, maker in BINARY_ASSETS.items():
        write_file(root, rel, maker())


def public_path(path: str) -> str:
    """The address a page is linked and listed under: the home page is "/"."""
    return "/" if path == "/index.html" else path


def sitemap_xml(paths: list[str], lastmods: dict[str, date] | None = None) -> str:
    lastmods = lastmods or {}
    urls = "".join(
        f"<url><loc>__BASE__{public_path(p)}</loc><lastmod>{lastmods.get(p, date(2026, 5, 19)).isoformat()}</lastmod></url>\n"
        for p in paths)
    return ('<?xml version="1.0" encoding="UTF-8"?>\n'
            '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' + urls + "</urlset>\n")


def default_llms(pages: dict[str, str], indexable: list[str]) -> str:
    lines = [f"- [{short_title(_title_of(pages[p]))}](__BASE__{public_path(p)}): a reference article"
             for p in indexable if p in pages and p != "/index.html"][:6]
    return ("# Harbor Garden Guides\n\n"
            "> Practical garden guides for home growers, written for small yards.\n\n"
            "## Guides\n\n" + "\n".join(lines) + "\n")


DEFAULT_ROBOTS = "User-agent: *\nAllow: /\n\nSitemap: __BASE__/sitemap.xml\n"


def write_site(root: Path, pages: dict[str, str], *, indexable: list[str], site: dict | None = None,
               page_headers: dict | None = None, extra_routes: dict | None = None,
               extra_files: dict | None = None, lastmods: dict[str, date] | None = None) -> None:
    """Write a complete site directory.

    pages: {url_path: html}. indexable: paths that belong in sitemap.xml (noindex pages are excluded
    by the caller). site: optional overrides {remove, robots, sitemap_urls, llms, headers_set,
    headers_remove, routes}.
    """
    site = site or {}
    if root.exists():
        shutil.rmtree(root)
    root.mkdir(parents=True)
    write_static(root)
    for path, html in pages.items():
        write_file(root, path.lstrip("/"), html)
    write_file(root, "_not-found.html", NOT_FOUND_HTML)
    write_file(root, ".well-known/security.txt", SECURITY_TXT)
    remove = set(site.get("remove", []))
    robots = site.get("robots", DEFAULT_ROBOTS)
    if "robots.txt" not in remove and robots is not None:
        write_file(root, "robots.txt", robots)
    sitemap_urls = site.get("sitemap_urls", indexable)
    if "sitemap.xml" not in remove:
        write_file(root, "sitemap.xml", sitemap_xml(sitemap_urls, lastmods))
    if "llms.txt" not in remove:
        write_file(root, "llms.txt", site.get("llms", default_llms(pages, indexable)))
    for rel in remove:
        target = root / rel
        if target.exists():
            target.unlink()
    for rel, data in (extra_files or {}).items():
        write_file(root, rel, data)
    headers_default = dict(SECURITY_HEADERS)
    headers_default.setdefault("Cache-Control", CACHE_CONTROL)
    for name in site.get("headers_remove", []):
        headers_default.pop(name, None)
    headers_default.update(site.get("headers_set", {}))
    headers_cfg: dict = {"default": headers_default}
    for path, hdrs in (page_headers or {}).items():
        headers_cfg[path] = hdrs
    (root / "_headers.json").write_text(json.dumps(headers_cfg, indent=2) + "\n", encoding="utf-8")
    routes = dict(site.get("routes", {}))
    routes.update(extra_routes or {})
    routes.setdefault("_fallback", {"status": 404, "file": "_not-found.html"})
    (root / "_routes.json").write_text(json.dumps(routes, indent=2) + "\n", encoding="utf-8")


# ----------------------------------------------------------------------------------------------
# fixture builders
# ----------------------------------------------------------------------------------------------
INDEX_TITLE = "Harbor Garden Guides: Practical Articles for Home Gardeners"
INDEX_DESC = ("Browse every guide on this site, from raised beds and compost to pollinator plants "
              "and winter greens, with seasonal checklists.")
INDEX_INTRO = (
    "This page lists every guide on the site in one place. Each guide covers one practical topic, "
    "written in plain language for people who grow food and flowers at home. Pick a title below to open a guide. "
    "The guides are short enough to read in one sitting, and most include a checklist you can print. "
    "New guides are added as the seasons change, so check back often to see what is new."
)
FOOTER_FULL = ['<a href="/privacy.html">Privacy</a>', '<a href="/terms.html">Terms</a>']
NAV = [("/", "Home"), ("/about.html", "About"), ("/contact.html", "Contact"),
       ("/editorial-policy.html", "Editorial policy")]
AUTHOR_PATH = "/authors/ana-reyes.html"
EDITORIAL_PATH = "/editorial-policy.html"
STATIC_PATHS = ["/about.html", "/contact.html", "/privacy.html", "/terms.html", AUTHOR_PATH, EDITORIAL_PATH]
KIND_BY_PATH = {"/about.html": "web", "/contact.html": "web", "/privacy.html": "web", "/terms.html": "web",
                AUTHOR_PATH: "web", EDITORIAL_PATH: "web"}
CONTACT_BLOCK = (
    f'<section><h2>Contact us</h2><p>Email <a href="mailto:{SITE_CONTACT_EMAIL}">{SITE_CONTACT_EMAIL}</a> '
    f'or call <a href="tel:{SITE_PHONE}">{SITE_PHONE}</a> on weekdays.</p></section>'
)


def _key(path: str) -> str:
    return path.strip("/").replace("/", "-").replace(".html", "")


LEGAL_PATHS = {"/privacy.html", "/terms.html"}


def _related(path: str, pool: list[str], contents: dict[str, PageContent], n: int = 6) -> list[tuple[str, str]]:
    """Up to n other pool pages, rotated by a hash of the path so each page links to a different set."""
    # legal pages are linked from the footer only: a related-guide link to them would make a privacy or terms
    # link look present on every page, which hides the privacy-link-missing defect from the tools
    others = [p for p in pool if p != path and p not in LEGAL_PATHS]
    if not others:
        return []
    start = int(hashlib.sha256(path.encode("utf-8")).hexdigest()[:8], 16) % len(others)
    picked = [others[(start + i) % len(others)] for i in range(min(n, len(others)))]
    return [(public_path(p), short_title(contents[p].title)) for p in picked]


_NOT_RING_TARGET = ("noindex", "nofollow", "canonical", "redirect", "robots", "hreflang", "soft-404", "broken",
                    "error", "orphan", "js-", "duplicate", "thin", "cookie", "header")


def _ring_target(defect: dict) -> bool:
    """A defect page other defect pages may link to without the link itself becoming a finding."""
    return not defect.get("extra") and not any(word in defect["id"] for word in _NOT_RING_TARGET)


def _ring_links(path: str, ring: list[str], contents: dict[str, "PageContent"], n: int = 3) -> list[tuple[str, str]]:
    """The next n ring pages after `path` (or after its hashed position when `path` is not in the ring)."""
    if len(ring) < n + 1:
        return []
    if path in ring:
        start = ring.index(path) + 1
    else:
        start = int(hashlib.sha256(path.encode("utf-8")).hexdigest()[:8], 16) % len(ring)
    picked = []
    i = 0
    while len(picked) < n and i < len(ring):
        candidate = ring[(start + i) % len(ring)]
        if candidate != path:
            picked.append(candidate)
        i += 1
    return [(public_path(p), short_title(contents[p].title)) for p in picked]


def _page_kind(path: str) -> str:
    if path == "/index.html":
        return "index"
    return KIND_BY_PATH.get(path, "article")


def _render_set(paths: list[str], contents: dict[str, PageContent], pool: list[str],
                footer: list[str], nav: list[tuple[str, str]], extra: dict[str, str] | None = None) -> dict[str, str]:
    extra = extra or {}
    out = {}
    for p in paths:
        out[p] = render_page(contents[p], p, footer_links=footer, nav_links=nav, kind=_page_kind(p),
                             related=_related(p, pool, contents), body_extra=extra.get(p, ""))
    return out


def build_pages_site(catalogue: dict, out: Path) -> dict:
    defects = [d for d in catalogue["defects"] if d["scope"] == "page"]
    used_titles: set[str] = set()
    used_descs: set[str] = set()
    clean_paths = [f"/clean/{n}.html" for n in range(1, 7)]
    control_path = "/control.html"
    contents: dict[str, PageContent] = {control_path: PageContent("control", used_titles, used_descs)}
    for p in STATIC_PATHS + clean_paths:
        contents[p] = PageContent(f"page:{_key(p)}", used_titles, used_descs)
    pool = [control_path] + STATIC_PATHS + clean_paths
    pages = _render_set(pool, contents, pool, FOOTER_FULL, NAV, extra={CONTACT_PATH: CONTACT_BLOCK})
    # Negative control: a clean page whose script adds only a decorative element (no content, no link).
    pages[DECOR_PATH] = pages[DECOR_PATH].replace("</head>", '<script src="/js/decor.js" defer></script>\n</head>')
    headers_cfg: dict = {}
    routes_cfg: dict = {}
    files_cfg: dict = {}
    planted: list[list[str]] = []
    noindex_paths: list[str] = []

    # Every defect page gets its content first, so defect pages can link to each other.
    for d in defects:
        contents[f"/d/{d['id']}.html"] = PageContent(f"defect:{d['id']}", used_titles, used_descs)
    # Inbound links: the control and clean pages are linked from many pages, while a defect page was linked
    # from the index only, so every tool with a "few inbound links" rule reported it on every defect page.
    # Defect pages now also link to three other defect pages each, in a ring. A page whose defect changes how
    # it may be linked to (noindex, redirect, canonical elsewhere, error status, script-dependent, served with
    # special headers or routes) is not a ring target, so linking to it cannot create a finding on the linker.
    ring = [f"/d/{d['id']}.html" for d in defects if _ring_target(d)]

    for d in defects:
        path = f"/d/{d['id']}.html"
        content = contents[path]
        related = _related(path, pool, contents) + _ring_links(path, ring, contents)
        clean_html = render_page(content, path, footer_links=FOOTER_FULL, nav_links=NAV, kind="article",
                                 related=related)
        html = apply_ops(clean_html, d["html"], path, d["id"])
        pages[path] = html
        planted.append([path, d["id"]])
        extra = d.get("extra", {})
        for rel, data in extra.get("files", {}).items():
            files_cfg[rel] = _js_fill(data, clean_html, content)
        for route_path, route in extra.get("routes", {}).items():
            routes_cfg[route_path] = route
        for header_path, hdrs in extra.get("headers", {}).items():
            headers_cfg[header_path.replace("{page}", path)] = hdrs
        if any(op.get("repl", "").find("noindex") >= 0 or op.get("new", "").find("noindex") >= 0 for op in d["html"]) \
                or "noindex" in json.dumps(extra.get("headers", {})):
            noindex_paths.append(path)

    # index links to every page on the site, so crawlers reach each defect page
    all_paths = [control_path] + STATIC_PATHS + clean_paths + [p for p, _ in planted]
    index_links = [(public_path(p), short_title(_title_of(pages[p]))) for p in all_paths]
    contents["/index.html"] = _index_content(used_titles, used_descs)
    pages["/index.html"] = render_page(contents["/index.html"], "/index.html", footer_links=FOOTER_FULL,
                                       nav_links=NAV, kind="index", index_links=index_links)

    indexable = [p for p in ["/index.html"] + all_paths if p not in noindex_paths]
    lastmods = {p: contents[p].modified for p in contents}
    write_site(out, pages, indexable=indexable, page_headers=headers_cfg, extra_routes=routes_cfg,
               extra_files=files_cfg, lastmods=lastmods)
    return {
        "planted": planted,
        "clean_pages": ["/", control_path] + STATIC_PATHS + clean_paths,
        "page_count": len(pages),
    }


CONTACT_PATH = "/contact.html"
DECOR_PATH = "/clean/6.html"


def _index_content(used_titles: set[str], used_descs: set[str]) -> PageContent:
    content = PageContent("index", used_titles, used_descs)
    content.title = INDEX_TITLE
    content.description = INDEX_DESC
    content.h1 = "Harbor Garden Guides"
    used_titles.add(INDEX_TITLE)
    used_descs.add(INDEX_DESC)
    return content


def _title_of(html: str) -> str:
    m = re.search(r"<title>(.*?)</title>", html, re.S)
    return m.group(1) if m else "Guide"


def build_site_defect(defect: dict, out: Path) -> dict:
    used_titles: set[str] = set()
    used_descs: set[str] = set()
    site = dict(defect.get("site", {}))
    extra_specs = site.get("pages", {})
    pages_list = list(STATIC_PATHS)
    contents: dict[str, PageContent] = {}
    for p in pages_list:
        contents[p] = PageContent(f"site:{defect['id']}:{_key(p)}", used_titles, used_descs)
    for extra_path in extra_specs:
        contents[extra_path] = PageContent(f"site:{defect['id']}:{extra_path}", used_titles, used_descs)
    pool = list(pages_list)  # defect-only pages (orphans, hidden pages) never receive inbound links
    pages = _render_set(pages_list, contents, pool, FOOTER_FULL, NAV, extra={CONTACT_PATH: CONTACT_BLOCK})
    extra_files = dict(site.get("files", {}))
    extra_routes = dict(site.get("routes", {}))
    noindex_paths: list[str] = []
    for extra_path, spec in extra_specs.items():
        extra_html = render_page(contents[extra_path], extra_path, footer_links=FOOTER_FULL, nav_links=NAV,
                                 kind="article", related=_related(extra_path, pool, contents))
        extra_html = apply_ops(extra_html, spec.get("html_ops", []), extra_path, defect["id"])
        pages[extra_path] = extra_html
        if spec.get("noindex"):
            noindex_paths.append(extra_path)
    for path, ops in site.get("page_ops", {}).items():
        if path not in pages:
            raise PlantError(f"{defect['id']}: page_ops target {path} is not a page of this site")
        pages[path] = apply_ops(pages[path], ops, path, defect["id"])
    # pages linked from the index: the base pages plus extra pages unless the spec says linked=false
    index_links = [(public_path(p), short_title(_title_of(pages[p]))) for p in pages_list]
    index_links += [(public_path(p), short_title(_title_of(pages[p])))
                    for p, spec in extra_specs.items() if spec.get("linked", True)]
    index_links += [(l[0], l[1]) for l in site.get("index_extra_links", [])]
    contents["/index.html"] = _index_content(used_titles, used_descs)
    pages["/index.html"] = render_page(contents["/index.html"], "/index.html", footer_links=FOOTER_FULL,
                                       nav_links=NAV, kind="index", index_links=_dedup(index_links))
    # sitemap: every indexable page, minus noindex pages, plus explicit additions, minus explicit exclusions
    in_sitemap = [p for p in pages if p not in noindex_paths and extra_specs.get(p, {}).get("in_sitemap", True)]
    if "sitemap_urls" in site:
        sitemap_urls = site["sitemap_urls"]
    else:
        sitemap_urls = in_sitemap + list(site.get("sitemap_add", []))
        sitemap_urls = [p for p in sitemap_urls if p not in site.get("sitemap_exclude", [])]
    site_cfg = {k: v for k, v in site.items() if k in ("remove", "robots", "llms", "headers_set", "headers_remove")}
    site_cfg["sitemap_urls"] = sitemap_urls
    lastmods = {p: contents[p].modified for p in contents}
    write_site(out, pages, indexable=in_sitemap, site=site_cfg, extra_routes=extra_routes,
               extra_files=extra_files, lastmods=lastmods)
    # the pages a site-level defect edits carry the defect, so they are not clean
    edited = set(site.get("page_ops", {}))
    clean = (["/"] + [p for p in pages_list if p not in edited]
             + [p for p, s in extra_specs.items() if not s.get("noindex") and s.get("clean", True)])
    return {"planted": [["(site)", defect["id"]]], "clean_pages": clean, "page_count": len(pages)}


def _js_fill(data: str, clean_html: str, content: PageContent) -> str:
    """Fill the page-specific tokens of a defect's script file from the page's clean rendering.

    __PAGE_BODY_JSON__ is the article body from the first subheading to the end of the article, as a JS string.
    The defect ops remove that body from the static HTML, so the script is the only source of it.
    """
    if "__PAGE_" not in data:
        return data
    body = "<h2>Getting started</h2>" + clean_html.split("<h2>Getting started</h2>", 1)[1].split("</article>", 1)[0]
    # headings and paragraphs as [tag, text] pairs: the script builds them with createElement and textContent,
    # which the page's Trusted Types policy allows (string HTML sinks such as innerHTML are blocked)
    blocks = [[m.group(1), m.group(2)] for m in re.finditer(r"<(h2|h3|p)>([^<]*)</\1>", body)]
    return (data.replace("__PAGE_BLOCKS_JSON__", json.dumps(blocks))
                .replace("__PAGE_TITLE_JSON__", json.dumps(content.title))
                .replace("__PAGE_DESC_JSON__", json.dumps(content.description)))


def _dedup(links: list[tuple[str, str]]) -> list[tuple[str, str]]:
    dedup = []
    seen = set()
    for href, text in links:
        if href in seen:
            continue
        seen.add(href)
        dedup.append((href, text))
    return dedup


def build_clean_site(out: Path) -> dict:
    used_titles: set[str] = set()
    used_descs: set[str] = set()
    article_paths = [f"/articles/{n}.html" for n in range(1, 6)]
    contents = {p: PageContent(f"clean:{_key(p)}", used_titles, used_descs) for p in STATIC_PATHS + article_paths}
    pool = STATIC_PATHS + article_paths
    pages = _render_set(pool, contents, pool, FOOTER_FULL, NAV, extra={CONTACT_PATH: CONTACT_BLOCK})
    index_links = [(public_path(p), short_title(_title_of(pages[p]))) for p in pool]
    contents["/index.html"] = _index_content(used_titles, used_descs)
    pages["/index.html"] = render_page(contents["/index.html"], "/index.html", footer_links=FOOTER_FULL,
                                       nav_links=NAV, kind="index", index_links=index_links)
    lastmods = {p: contents[p].modified for p in contents}
    write_site(out, pages, indexable=["/index.html"] + pool, lastmods=lastmods)
    return {"planted": [], "clean_pages": ["/"] + pool, "page_count": len(pages)}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--catalogue", default=str(DEFAULT_CATALOGUE))
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    args = ap.parse_args(argv)
    catalogue = json.loads(Path(args.catalogue).read_text(encoding="utf-8"))
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    truth: dict = {"generated_for": catalogue.get("version", 1), "sites": {}}

    pages_info = build_pages_site(catalogue, out / "pages-site")
    truth["sites"]["pages-site"] = {"kind": "pages", **pages_info}
    for d in catalogue["defects"]:
        if d["scope"] != "site":
            continue
        name = f"site-{d['id']}"
        info = build_site_defect(d, out / name)
        truth["sites"][name] = {"kind": "site", **info}
    clean_info = build_clean_site(out / "clean-site")
    truth["sites"]["clean-site"] = {"kind": "clean", **clean_info}
    build_reference_library(out / "reference-library")  # the second origin; not a scored site

    (out / "ground_truth.json").write_text(json.dumps(truth, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {len(truth['sites'])} sites to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
