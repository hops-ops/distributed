#!/usr/bin/env python3
"""Add up the log of a run: `results.py <log>...`."""
import collections
import json
import re
import sys

holds, fails, broken = [], [], []
total = collections.Counter()
findings = collections.defaultdict(collections.Counter)
for name in sys.argv[1:]:
    for line in open(name):
        if line.startswith("FINDING"):
            seed, kind = re.match(r"FINDING seed=(\d+) commit=\d+ ([^:]*):", line).groups()
            findings[seed][kind] += 1
        elif line.startswith("seed ") and "could not" in line:
            broken.append(line.strip()[:300])
        elif line.startswith("seed ") and "{" in line:
            (holds if " holds " in line else fails).append(line.split()[1])
            for key, value in json.loads(line[line.index("{"):]).items():
                if isinstance(value, dict):
                    for place, count in value.items():
                        total[f"{key}.{place}"] += count
                elif isinstance(value, int):
                    total[key] += value
                elif key == "shared" and value:
                    groups, consumers = map(int, value.split())
                    total["gateway groups"] += groups
                    total["gateway consumers"] += consumers
print(len(holds), "seeds hold,", len(fails), "fail", fails, len(broken), "could not run", broken[:3])
for seed, kinds in findings.items():
    print(seed, dict(kinds))
print(json.dumps(total))
