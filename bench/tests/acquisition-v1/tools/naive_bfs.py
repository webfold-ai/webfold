"""Naive BFS baseline: requests + lxml, same-host <a href> only, exact-URL de-duplication, no robots, no canonical handling, 1500-page cap."""
import sys
from collections import deque
from urllib.parse import urljoin, urlsplit, urldefrag
import requests, lxml.html

base = sys.argv[1]
host = urlsplit(base).netloc
seen, q, n = {base + "/"}, deque([base + "/"]), 0
s = requests.Session()
while q and n < 1500:
    u = q.popleft()
    try:
        r = s.get(u, timeout=15)
    except Exception:
        continue
    n += 1
    if "html" not in r.headers.get("content-type", ""):
        continue
    try:
        doc = lxml.html.fromstring(r.content)
    except Exception:
        continue
    for h in doc.xpath("//a/@href"):
        v = urldefrag(urljoin(r.url, h))[0]
        if urlsplit(v).netloc == host and v not in seen:
            seen.add(v)
            q.append(v)
