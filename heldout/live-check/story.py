#!/usr/bin/env python3
"""Show what a finding says: `story.py <run folder> [number]`."""
import json
import sys

folder = sys.argv[1]
story = json.load(open(folder + "/story.json"))
app = json.load(open(folder + "/app.json"))


def differ(a, b, path=""):
    if isinstance(a, dict) and isinstance(b, dict):
        for name in sorted(set(a) | set(b)):
            yield from differ(a.get(name, "<absent>"), b.get(name, "<absent>"), f"{path}.{name}")
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            yield path, f"{len(a)} items", f"{len(b)} items"
        for place, (x, y) in enumerate(zip(a, b)):
            yield from differ(x, y, f"{path}[{place}]")
    elif a != b:
        yield path, a, b


if len(sys.argv) < 3:
    for place, finding in enumerate(story["findings"]):
        who = finding["detail"]
        who = who.get("who", {}) if isinstance(who, dict) else {}
        print(place, finding["commit"], finding["place"], finding["kind"], who.get("user"), who.get("query"))
    sys.exit()

finding = story["findings"][int(sys.argv[2])]
detail = finding["detail"]
print(finding["kind"], finding["place"], "after commit", finding["commit"])
print(json.dumps(detail["who"], indent=1)[:3000])
role = next(r for n, r, _ in story["users"] if n == detail["who"]["user"])
for grant in app["grants"]:
    if grant["role"] == role:
        print(app["tables"][grant["table"]]["name"], json.dumps({k: grant[k] for k in ("columns", "rows", "limit")}))
held = detail.get("held", detail.get("frame"))
if isinstance(held, dict) and "expected" in detail:
    for path, a, b in differ(held, detail["expected"]):
        print(path, "| held:", json.dumps(a)[:200], "| expected:", json.dumps(b)[:200])
elif "moments" in detail:
    for place, moment in enumerate(detail["moments"]):
        for path, a, b in differ(held, moment):
            print(place, path, "| frame:", json.dumps(a)[:200], "| moment:", json.dumps(b)[:200])
else:
    print({k: v for k, v in detail.items() if k != "who"})
last = finding["commit"]
count = 0
for commit in story["commits"][1:][max(0, last - 2):last]:
    for write in commit["writes"][:8]:
        (kind, body), = write.items()
        print(kind, app["tables"][body["table"]]["name"], json.dumps({k: v for k, v in body.items() if k != "table"})[:500])
    print("--")
