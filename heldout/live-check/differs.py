#!/usr/bin/env python3
"""Each place where a failed seed's answers differ from the expected ones, on
one short line: `differs.py <run folder> [most]`."""
import collections
import json
import sys


def differ(a, b, path=""):
    if isinstance(a, dict) and isinstance(b, dict):
        for name in sorted(set(a) | set(b)):
            yield from differ(a.get(name, "<absent>"), b.get(name, "<absent>"), f"{path}.{name}")
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            yield path, f"{len(a)} items", f"{len(b)} items"
        for place, (one, other) in enumerate(zip(a, b)):
            yield from differ(one, other, f"{path}[{place}]")
    elif a != b:
        yield path, a, b


story = json.load(open(f"{sys.argv[1]}/story.json"))
most = int(sys.argv[2]) if len(sys.argv) > 2 else 12
seen = collections.Counter()
for finding in story["findings"]:
    detail = finding["detail"]
    held = detail.get("held")
    answer = detail.get("answer")
    if held is None and isinstance(answer, dict):
        held = answer.get("data")
    ended = detail.get("ended") or (isinstance(answer, dict) and answer.get("errors"))
    if ended:
        what = f"ended: {str(ended)[:200]}"
    elif "expected" in detail:
        places = [f"{p}: {str(a)[:60]!r} for {str(b)[:60]!r}" for p, a, b in differ(held, detail["expected"])]
        what = f"{len(places)} places: " + "; ".join(places[:2])
    else:
        what = str(detail)[:200]
    seen[finding["kind"], what] += 1
for (kind, what), count in seen.most_common(most):
    print(count, kind, "|", what)
