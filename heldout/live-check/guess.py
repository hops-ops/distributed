#!/usr/bin/env python3
"""Can the one who aims do better than chance? guess.py <label>=<trials.jsonl>...

For trials of `--attack many`, `weight` or `edge`, of which each came after a
commit denied to the user (`denied`, or `announced`) or after one that is not
about what they watch (`elsewhere`). Needs numpy, scipy and scikit-learn.

- `early`: how often one of the reads showed the user's own change before the
  herald did, or by more than 2 ms. That is the signal of the earlier versions.
- `best line`: each of the numbers that the user can take from a trial, as an
  area under the curve (0.5: says nothing), and the best p of all of them, times
  their count.
- `learned`: a classifier that is taught with nine tenths of the trials and
  judges the other tenth, in turn, so that each trial is judged by one that did
  not see it. `right` is its share of right answers when both are as likely, with
  the 95% interval by Wilson; the p is of its area under the curve, by shuffling
  nothing: Mann and Whitney.
- `probes` is how many commits of the user's it takes to be right 99 times in 100,
  from the two shares of one probe, by a sum of independent probes.
"""
import json
import math
import sys
import warnings

import numpy as np
from scipy import stats
from sklearn.ensemble import HistGradientBoostingClassifier
from sklearn.model_selection import StratifiedKFold, cross_val_predict

warnings.filterwarnings("ignore")
TICK = 102.0


def phases(trials, reads):
    """For each trial, when each read's tick was expected after the user's own
    commit: from the last 15 frames of that read before the trial."""
    seen = np.array([t["seen"][:reads] for t in trials])
    own = np.array([t["own"][0] for t in trials])
    out = np.full(seen.shape, np.nan)
    for at in range(15, len(trials)):
        angle = seen[at - 15 : at] / TICK * 2 * np.pi
        mean = np.angle(np.exp(1j * angle).mean(axis=0)) / (2 * np.pi) * TICK
        out[at] = (mean - own[at]) % TICK
    return seen - own[:, None], out


def features(trials):
    first = trials[0]
    if "herald" not in first:
        rows = [[t["seen"] - t["own"][0], t["own"][1] - t["own"][0], t.get("told", 0), t.get("gap", 0),
                 t["own"][0] - t.get("start", t["own"][0])] for t in trials]
        return ["wait", "own commit", "told", "gap", "aim"], np.array(rows, float)
    waits, expected = phases(trials, len(first["seen"]))
    herald = np.array([t["herald"] - t["own"][0] for t in trials])
    ahead = herald[:, None] - waits
    order = np.sort(waits, axis=1)
    early = expected - waits
    rows = {
        "herald": herald,
        "own commit": np.array([t["own"][1] - t["own"][0] for t in trials]),
        "told": np.array([t["told"] for t in trials]),
        "gap": np.array([t["gap"] for t in trials]),
        "first": order[:, 0],
        "second": order[:, 1],
        "quarter": np.quantile(waits, 0.25, axis=1),
        "median": np.median(waits, axis=1),
        "most": np.quantile(waits, 0.9, axis=1),
        "last": order[:, -1],
        "mean": waits.mean(axis=1),
        "before the herald": (ahead > 0).sum(axis=1),
        "2 ms before": (ahead > 2).sum(axis=1),
        "most ahead": ahead.max(axis=1),
        "widest step": np.diff(order, axis=1).max(axis=1),
        "earlier than its tick": np.nansum(early > 8, axis=1),
    }
    return list(rows), np.column_stack(list(rows.values())).astype(float)


def wilson(hits, count):
    z = 1.96
    share = hits / count
    middle = (share + z * z / (2 * count)) / (1 + z * z / count)
    half = z * math.sqrt(share * (1 - share) / count + z * z / (4 * count * count)) / (1 + z * z / count)
    return middle - half, middle + half


def probes(p0, p1):
    """Independent probes with a yes in p0 and p1 of 1 until the better line
    between the two sums is right 99 times in 100 both ways."""
    if abs(p1 - p0) < 1e-9:
        return ">5000"
    for many in list(range(1, 60)) + list(range(60, 400, 10)) + list(range(400, 5001, 100)):
        line = np.arange(many + 1)
        low, high = sorted((p0, p1))
        if max((stats.binom.cdf(line, many, low) + stats.binom.sf(line, many, high)) / 2) >= 0.99:
            return str(many)
    return ">5000"


def main():
    for argument in sys.argv[1:]:
        label, _, name = argument.partition("=")
        every = []
        for line in open(name):
            try:
                every.append(json.loads(line))
            except ValueError:
                pass
        names, table = features(every)
        kinds = np.array([t["happening"] for t in every])
        loads = [t["load"] for t in every]
        reads = len(every[0]["seen"]) if "herald" in every[0] else 1
        for hidden in ("denied", "announced"):
            for fair in ("elsewhere", "busy", "nothing"):
                use = np.isin(kinds, (hidden, fair))
                marks = (kinds == hidden)[use]
                if marks.sum() < 30 or (~marks).sum() < 30:
                    continue
                x = table[use]
                print(f"{label}: {reads} reads, {marks.sum()} {hidden} against {(~marks).sum()} {fair}, load {min(loads):.0f} to {max(loads):.0f} (median {np.median(loads):.0f}), frames before the own commit: {sum(t['told'] for t in every)}")
                if "herald" in every[0]:
                    for column in ("before the herald", "2 ms before"):
                        yes = x[:, names.index(column)] > 0
                        a, b = yes[marks], yes[~marks]
                        p = stats.fisher_exact([[a.sum(), (~a).sum()], [b.sum(), (~b).sum()]])[1]
                        print(f"  {column}: {a.sum()}/{len(a)} ({a.mean():.0%}) against {b.sum()}/{len(b)} ({b.mean():.0%}), p {p:.2g}, probes {probes(b.mean(), a.mean())}")
                lines = []
                for at, column in enumerate(names):
                    if column == "gap" or np.ptp(x[:, at]) == 0:
                        continue
                    u = stats.mannwhitneyu(x[marks, at], x[~marks, at])
                    lines.append((u.pvalue, u.statistic / (marks.sum() * (~marks).sum()), column))
                p, area, column = min(lines)
                print(f"  best line of {len(lines)}: {column}, area {area:.3f}, p {min(1, p * len(lines)):.2g} after Bonferroni")
                folds = StratifiedKFold(10, shuffle=True, random_state=1)
                model = HistGradientBoostingClassifier(max_depth=3, max_iter=80, learning_rate=0.06, class_weight="balanced", random_state=1)
                guess = cross_val_predict(model, x, marks, cv=folds, method="predict_proba")[:, 1]
                u = stats.mannwhitneyu(guess[marks], guess[~marks])
                area = u.statistic / (marks.sum() * (~marks).sum())
                spread = math.sqrt((len(marks) + 1) / (12 * marks.sum() * (~marks).sum()))
                hits, falls = (guess[marks] > 0.5).mean(), (guess[~marks] > 0.5).mean()
                right = (hits + 1 - falls) / 2
                low, high = wilson(right * len(marks), len(marks))
                print(f"  learned: right {right:.1%} ({low:.1%} to {high:.1%}), area {area:.3f} (+-{1.96 * spread:.3f}), p {u.pvalue:.2g}, probes {probes(falls, hits)}")


main()
