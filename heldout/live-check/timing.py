#!/usr/bin/env python3
"""The statistics of a timing run: `timing.py <folder>/trials.jsonl...`.

For each policy and probe, the times after a commit to rows denied to the user
against those after nothing and after a commit elsewhere: the Mann-Whitney U
test (two-sided, normal approximation with ties), and the chance that a time
after the denied commit is the larger of two (`auc`, 0.5 when nothing can be
told). `sees` is the smallest shift of all times that the test finds at
p < 0.01 in 8 of 10 samples of this size, drawn from the times without a denied
commit."""
import bisect
import collections
import json
import math
import random
import sys


def compare(left, right):
    """The chance that one of `right` is larger than one of `left`, and p."""
    both = sorted(left + right)
    total, size = len(both), len(left) * len(right)
    low = sorted(left)
    wins = sum((bisect.bisect_left(low, x) + bisect.bisect_right(low, x)) / 2 for x in right)
    ties = sum(count**3 - count for count in collections.Counter(both).values())
    deviation = math.sqrt(size / 12 * ((total + 1) - ties / (total * (total - 1))))
    z = (wins - size / 2) / deviation if deviation else 0.0
    return wins / size, math.erfc(abs(z) / math.sqrt(2))


def sees(times, size, rng):
    for shift in (25, 50, 100, 200, 300, 500, 750, 1000, 1500, 2000, 3000, 5000, 10000, 20000, 50000):
        found = 0
        for _ in range(60):
            left = rng.choices(times, k=size)
            right = [time + shift for time in rng.choices(times, k=size)]
            found += compare(left, right)[1] < 0.01
        if found >= 48:
            return f"{shift / 1000:g}ms"
    return ">50ms"


def spread(times):
    times = sorted(times)
    at = lambda part: times[min(len(times) - 1, int(part * len(times)))] / 1000
    return f"{at(0.1):.2f}/{at(0.5):.2f}/{at(0.9):.2f}"


cells = collections.defaultdict(list)
delays = collections.defaultdict(list)
told = collections.Counter()
for name in sys.argv[1:]:
    for line in open(name):
        try:
            trial = json.loads(line)
        except ValueError:
            continue  # the last line of a run that goes on
        key = trial["policy"], trial["probe"]
        cells[(*key, trial["happening"])].append(trial["us"])
        delays[(*key, trial["delay"], trial["happening"])].append(trial["us"])
        told[trial["happening"]] += trial["told"] + trial["strays"]
print("frames that no visible commit explains:", dict(told) or 0)
print("times in ms: 10th percentile/median/90th")
rng = random.Random(1)
for policy, probe in sorted({key[:2] for key in cells}):
    nothing, elsewhere, denied = (cells[policy, probe, h] for h in ("nothing", "elsewhere", "denied"))
    if min(len(nothing), len(elsewhere), len(denied)) < 5:
        continue
    print(f"\n{policy} {probe}: n={len(nothing)}+{len(elsewhere)}+{len(denied)}",
          f"nothing {spread(nothing)} elsewhere {spread(elsewhere)} denied {spread(denied)}")
    for name, other in ("nothing", nothing), ("elsewhere", elsewhere):
        auc, p = compare(other, denied)
        print(f"  denied against {name}: auc {auc:.3f} p {p:.2g}", "<-- TELLS" if p < 0.001 else "")
    auc, p = compare(nothing, elsewhere)
    print(f"  elsewhere against nothing: auc {auc:.3f} p {p:.2g}")
    print("  sees", sees(nothing + elsewhere, len(denied), rng))
    for delay in sorted({key[2] for key in delays if key[:2] == (policy, probe)}):
        mine = delays[policy, probe, delay, "denied"]
        line = f"  {delay}ms before the probe: median {spread(mine).split('/')[1] if mine else '-'}"
        for happening in "nothing", "elsewhere":
            other = delays[policy, probe, delay, happening]
            if len(mine) > 4 and len(other) > 4:
                auc, p = compare(other, mine)
                line += f"; {happening} {spread(other).split('/')[1]} auc {auc:.3f} p {p:.2g}"
        print(line)
