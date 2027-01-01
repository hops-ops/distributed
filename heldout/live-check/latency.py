#!/usr/bin/env python3
"""From commit to frame: `latency.py [--answered] <name>=<trials.jsonl> ...`.

One column for each name, one row for each case: the median and the 99th
percentile in ms of the trials in which nothing else happened. The time counts
from the start of the commit, or with `--answered` from its answer: a disk that
stalls holds up the write, whoever serves the frame."""
import collections
import json
import sys

from timing import part

columns = []
answered = "--answered" in sys.argv
for argument in sys.argv[1:]:
    if argument == "--answered":
        continue
    name, files = argument.split("=", 1)
    times, loads = collections.defaultdict(list), []
    for file in files.split(","):
        for line in open(file):
            try:
                trial = json.loads(line)
            except ValueError:
                continue
            if trial["happening"] == "nothing" and trial["probe"] == "frame":
                since = max(0, trial["seen"] - trial["own"][1]) if answered else trial["us"] / 1000
                times[trial["policy"]].append(since)
                loads.append(trial["load"])
    columns.append((name, times))
    count = sorted(len(some) for some in times.values())
    print(f"{name}: {count[0]} to {count[-1]} trials a case at a load of {min(loads):.0f} to {max(loads):.0f}, median {part(loads, 0.5):.0f}")
print("| case | " + " | ".join(f"{name} median | p99" for name, _ in columns) + " |")
print("| --- |" + " ---: | ---: |" * len(columns))
for case in sorted({case for _, times in columns for case in times}):
    cells = [f"{part(t[case], 0.5):.1f} | {part(t[case], 0.99):.0f}" if t.get(case) else "- | -" for _, t in columns]
    print(f"| {case} | " + " | ".join(cells) + " |")
