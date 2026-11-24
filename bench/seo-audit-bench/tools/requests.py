"""Which paths does a tool request, and how many times? The request log is the answer.

Usage: requests.py BINARY [SITE] [--max-pages N]
"""
import collections, json, os, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from serve import FixtureServer

binary = sys.argv[1]
site = sys.argv[2] if len(sys.argv) > 2 and not sys.argv[2].startswith("--") else "fixtures/pages-site"
max_pages = 120
if "--max-pages" in sys.argv:
    max_pages = int(sys.argv[sys.argv.index("--max-pages") + 1])
env = dict(os.environ, WEBFOLD_ALLOW_LOOPBACK="1")
with FixtureServer(site, port=0, tls=False, alt_base=None) as server:
    before = len(server.request_log)
    t0 = time.perf_counter()
    subprocess.run([binary, "seo-audit", server.base + "/", "--json", "--max-pages", str(max_pages)],
                   env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wall = time.perf_counter() - t0
    paths = collections.Counter()
    for entry in server.request_log[before:]:
        paths[entry.get("path", "?")] += 1
print(f"wall={wall:.2f}s  requests={sum(paths.values())}  distinct={len(paths)}")
print("the paths, by how many times each was requested:")
for path, n in paths.most_common(15):
    print(f"  {n:5d}  {path}")
