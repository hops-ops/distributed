#!/usr/bin/env python3
"""What an aiming user learns: `attack.py <folder>/trials.jsonl...`, files of
one attack (`checker/src/attack.rs`) in one setting.

Each trial becomes the one thing that the user sees of it, put into a few boxes.
On half of the trials this learns how often each box comes after a commit that
they may not learn of, and how often without; the other half is then judged by
the logarithm of the ratio. `right` is how often one probe is judged rightly when
both are as likely (0.5: nothing learned). `probes` is how many probes, each
after such a commit or each without, are judged rightly 99 times in 100."""
import bisect
import collections
import json
import math
import random
import sys

from timing import SLOT, SPREAD, compare, first_phase, part, read

TRIES = 1500


def edge(trial):
    """Whether the frame came at the tick of the slot aimed at."""
    return trial["seen"] - trial["start"] < (SLOT + SPREAD) / 2


def learned(box, without, after, rng):
    """Right answers of one probe, and how many make a sure one."""
    halves = []
    for group in (without, after):
        group = list(group)
        rng.shuffle(group)
        halves.append((group[::2], group[1::2]))
    (taught0, judged0), (taught1, judged1) = halves
    counts = [collections.Counter(b for trial in taught for b in box(trial)) for taught in (taught0, taught1)]
    boxes = set(counts[0]) | set(counts[1])
    sizes = [sum(count.values()) + len(boxes) + 1 for count in counts]
    weigh = lambda trial: sum(
        math.log((counts[1][b] + 1) / sizes[1]) - math.log((counts[0][b] + 1) / sizes[0]) for b in box(trial)
    )
    scores = [[weigh(trial) for trial in judged] for judged in (judged0, judged1)]

    def right(many):
        sums = [[sum(rng.choices(score, k=many)) for _ in range(TRIES)] for score in scores]
        low = sorted(sums[0])
        # The best line between the two, as the attacker would draw it.
        lines = sorted(set(sums[0] + sums[1]))
        lines = lines[:: max(1, len(lines) // 200)]
        high = sorted(sums[1])
        best = 0.5
        for line in lines:
            below = bisect.bisect_right(low, line) / TRIES
            above = 1 - bisect.bisect_right(high, line) / TRIES
            best = max(best, (below + above) / 2)
        return best

    single = right(1)
    for many in (1, 2, 3, 4, 5, 7, 10, 15, 20, 30, 50, 75, 100, 150, 200, 300, 500, 1000):
        if right(many) >= 0.99:
            return single, str(many)
    return single, ">1000"


def show(title, box, groups, rng):
    for name, after in groups.items():
        if name in ("nothing", "elsewhere") or len(after) < 20:
            continue
        for other in "nothing", "elsewhere":
            if len(groups.get(other, [])) < 20:
                continue
            single, probes = learned(box, groups[other], after, rng)
            print(f"  {title}: {name} against {other}: right {single:.2f}, probes {probes}")


def by(trials, key):
    groups = collections.defaultdict(list)
    for trial in trials:
        groups[key(trial)].append(trial)
    return groups


def main():
    trials = []
    for run, name in enumerate(sys.argv[1:]):
        for line in open(name):
            try:
                trials.append({**json.loads(line), "run": run})
            except ValueError:
                continue
    attack = trials[0]["attack"]
    loads = [trial["load"] for trial in trials]
    print(f"{attack} {trials[0].get('case', '')}: {len(trials)} trials at a load of {min(loads):.0f} to {max(loads):.0f}, median {part(loads, 0.5):.0f};",
          "frames that no visible commit explains:", sum(trial["told"] for trial in trials))
    rng = random.Random(1)
    if attack in ("edge", "dear"):
        for trial in trials:
            trial["aim"] = trial["own"][0] - trial["start"]
            trial["ms"] = trial["seen"] - trial["own"][0]
        # A busy host lets some commits come long after they were meant to.
        trials = [trial for trial in trials if trial["aim"] < 60]
        low = min(trial["aim"] for trial in trials) if attack == "dear" else -40
        width = 10
        places = by(trials, lambda trial: int((trial["aim"] - low) // width))
        print(f"{'commit at':>12} | " + " | ".join(f"{h:^22}" for h in ("nothing", "elsewhere", "denied")))
        for place in sorted(places):
            groups = by(places[place], lambda trial: trial["happening"])
            line = f"{low + place * width:+6.0f} to {low + (place + 1) * width:+3.0f} | "
            for happening in "nothing", "elsewhere", "denied":
                some = groups.get(happening, [])
                if not some:
                    line += f"{'-':^22} | "
                elif attack == "edge":
                    hits = sum(map(edge, some))
                    line += f"{hits:4}/{len(some):<4} at it {hits / len(some):4.0%} | "
                else:
                    times = [trial["ms"] for trial in some]
                    line += f"{part(times, .5):6.1f} p90 {part(times, .9):6.1f} n{len(some):<3} | "
            print(line)
        box = (lambda trial: [edge(trial)]) if attack == "edge" else (lambda trial: [int(trial["ms"] // 4)])
        spans = [(-40, 0), (0, 20), (0, 40), (20, 50)] if attack == "edge" else [(low, 60), (-20, 20), (0, 50)]
        for start, end in spans:
            some = [trial for trial in trials if start <= trial["aim"] < end]
            show(f"aimed at {start:+.0f} to {end:+.0f} ms", box, by(some, lambda trial: trial["happening"]), rng)
    elif attack == "many":
        for trial in trials:
            trial["waits"] = [seen - trial["own"][0] for seen in trial["seen"]]
        groups = by(trials, lambda trial: trial["happening"])
        for name, some in sorted(groups.items()):
            waits = [wait for trial in some for wait in trial["waits"]]
            least = [min(trial["waits"]) for trial in some]
            line = ", ".join(f"<{most}: {sum(w < most for w in waits) / len(some):.2f}" for most in (2, 3, 4, 5, 6, 8, 10, 15, 20, 50))
            print(f"  {name}: {len(some)} probes of {len(some[0]['seen'])} reads; frames a probe within ms {line}; median {part(waits, .5):.1f}; first {part(least, .5):.1f}")
        for other in "nothing", "elsewhere":
            left = [sum(t["waits"]) / len(t["waits"]) for t in groups.get(other, [])]
            right = [sum(t["waits"]) / len(t["waits"]) for t in groups.get("denied", [])]
            if left and right:
                print(f"  mean wait, denied against {other}: auc, p", compare(left, right))
        # A frame on the wire may pass another by a little.
        for lead in 0, 0.5, 1, 2:
            early = lambda trial: sum(seen < trial["herald"] - lead for seen in trial["seen"])
            shares = [f"{name} {sum(early(t) > 0 for t in some)}/{len(some)}" for name, some in sorted(groups.items())]
            print(f"  probes in which a read showed the change more than {lead} ms before the herald:", ", ".join(shares))
        early = lambda trial: sum(seen < trial["herald"] for seen in trial["seen"])
        show("before the herald", lambda trial: [min(early(trial), 3)], groups, rng)
    else:
        for trial in trials:
            trial["ms"] = trial["seen"] - trial["own"][0]
        runs = by(trials, lambda trial: trial["run"])
        for group in runs.values():
            start, share = first_phase([t["seen"] for t in group if t["happening"] in ("nothing", "elsewhere")])
            for trial in group:
                trial["off"] = (trial["seen"] - start) % SLOT > SPREAD + 4
        # Where nothing happened while the change waited, nothing can be told.
        groups = by([t for t in trials if t["happened"]], lambda trial: trial["happening"])
        every = by(trials, lambda trial: trial["happening"])
        for name, some in sorted(groups.items()):
            off = sum(trial["off"] for trial in some)
            after = [trial["seen"] - trial["happened"][0] for trial in some]
            print(f"  {name}: {len(some)} of {len(every[name])} probes waited when it happened; frame off the ticks {off}/{len(some)} {off / len(some):.0%}; from it to the frame: median {part(after, .5):.1f} p90 {part(after, .9):.1f}")
        show("while it waited", lambda trial: [trial["off"]], groups, rng)


if __name__ == "__main__":
    main()
