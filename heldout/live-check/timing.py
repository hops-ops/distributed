#!/usr/bin/env python3
"""The statistics of timing runs: `timing.py [-v] <folder>/trials.jsonl...`.

For each case and probe, the times after a commit denied to the user against
those after nothing and after a commit elsewhere: the Mann-Whitney U test
(two-sided, normal approximation with ties), the chance that a time after the
denied commit is the larger of two (`auc`, 0.5 when nothing can be told), and the
Kolmogorov-Smirnov test, which also finds a few trials that are far off. `sees`
is the smallest shift of all times that the first test finds at p < 0.01 in 8 of
10 samples of this size, drawn from the times without a denied commit.

A read that is answered at ticks waits for 0 to 200 ms, most of which a user can
foretell: they learn from their own frames in which 50 of every 150 ms the ticks
come. So for such a read `us` is first reduced by what is usual for a commit made
where in the 150 ms it was. `-v` adds a line for each delay."""
import bisect
import collections
import json
import math
import random
import sys

SLOT, SPREAD = 150.0, 50.0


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


def furthest(left, right):
    """p of the Kolmogorov-Smirnov test."""
    left, right = sorted(left), sorted(right)
    apart = max(
        abs(bisect.bisect_right(left, x) / len(left) - bisect.bisect_right(right, x) / len(right))
        for x in left + right
    )
    size = math.sqrt(len(left) * len(right) / (len(left) + len(right)))
    scaled = (size + 0.12 + 0.11 / size) * apart
    return min(1.0, max(0.0, 2 * sum((-1) ** (k - 1) * math.exp(-2 * (k * scaled) ** 2) for k in range(1, 101))))


def sees(times, size, other, rng):
    for shift in (0.05, 0.1, 0.2, 0.3, 0.5, 0.75, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 15, 20, 30, 50):
        found = 0
        for _ in range(60):
            left = rng.choices(times, k=other)
            right = [time + shift for time in rng.choices(times, k=size)]
            found += compare(left, right)[1] < 0.01
        if found >= 48:
            return f"{shift:g}ms"
    return ">50ms"


def part(times, share):
    times = sorted(times)
    return times[min(len(times) - 1, int(share * len(times)))]


def first_phase(seen):
    """Where in each slot the earliest frames come, and the share that fits."""
    phases = sorted(at % SLOT for at in seen)
    twice = phases + [phase + SLOT for phase in phases]
    held = lambda start: bisect.bisect_right(twice, start + SPREAD + 2) - bisect.bisect_left(twice, start)
    best = max(phases, key=held)
    return best, held(best) / len(phases)


def read(names):
    trials = []
    for run, name in enumerate(names):
        for line in open(name):
            try:
                trial = json.loads(line)
            except ValueError:
                continue  # the last line of a run that goes on
            trial["run"] = run
            trial["ms"] = trial["us"] / 1000
            trials.append(trial)
    return trials


def reduce(trials):
    """Sets `left`: the time without what the phase of the commit explains."""
    groups = collections.defaultdict(list)
    for trial in trials:
        groups[trial["run"], trial["policy"], trial["probe"]].append(trial)
    ticked = set()
    for (run, policy, probe), group in groups.items():
        for trial in group:
            trial["left"] = trial["ms"]
        if probe != "frame" or "seen" not in group[0] or len(group) < 50:
            continue
        start, share = first_phase([trial["seen"] for trial in group])
        if share < 0.8:
            continue
        ticked.add(policy)
        usual = collections.defaultdict(list)
        place = lambda trial: int((trial["own"][0] - start) % SLOT / 10)
        for trial in group:
            if trial["happening"] != "denied":
                usual[place(trial)].append(trial["ms"])
        for trial in group:
            known = usual.get(place(trial)) or [part([t["ms"] for t in group], 0.5)]
            trial["left"] = trial["ms"] - sum(known) / len(known)
    return ticked


def main():
    names = [name for name in sys.argv[1:] if name != "-v"]
    trials = read(names)
    ticked = reduce(trials)
    told = collections.Counter()
    cells = collections.defaultdict(list)
    for trial in trials:
        told[trial["happening"]] += trial["told"] + trial["strays"]
        cells[trial["policy"], trial["probe"], trial["happening"]].append(trial)
    loads = [trial["load"] for trial in trials if "load" in trial]
    if loads:
        print(f"{len(trials)} trials at a load of {min(loads):.0f} to {max(loads):.0f}, median {part(loads, 0.5):.0f}")
    print("frames that no visible commit explains:", dict(told) or 0)
    rng = random.Random(1)
    print(f"{'':20}{'n':>6} | {'nothing':>15} | {'elsewhere':>15} | {'denied':>15} | against nothing    | against elsewhere  | sees")
    print(f"{'':20}{'':>6} | {'median':>7}{'p99':>8} | {'median':>7}{'p99':>8} | {'median':>7}{'p99':>8} | auc   p      KS p   | auc   p      KS p   |")
    for policy, probe in sorted({key[:2] for key in cells}):
        rows = [cells[policy, probe, happening] for happening in ("nothing", "elsewhere", "denied")]
        if min(map(len, rows)) < 5:
            continue
        delays = sorted({trial["delay"] for trial in rows[2]}) if "-v" in sys.argv else []
        for delay in [None, *delays]:
            some = [[t for t in row if delay in (None, t["delay"])] for row in rows]
            if min(map(len, some)) < 5:
                continue
            left = [[trial["left"] for trial in row] for row in some]
            line = f"{(policy + ' ' + probe if delay is None else f'  after {delay} ms'):20}{len(some[2]):>6} |"
            for row in some:
                times = [trial["ms"] for trial in row]
                line += f" {part(times, 0.5):7.2f}{part(times, 0.99):8.1f} |"
            for other in left[:2]:
                auc, p = compare(other, left[2])
                line += f" {auc:.3f} {p:<6.2g} {furthest(other, left[2]):<6.2g} |"
            line += " " + sees(left[0] + left[1], len(left[2]), len(left[0]), rng)
            print(line + (" at ticks" if policy in ticked and delay is None and probe == "frame" else ""))


if __name__ == "__main__":
    main()
