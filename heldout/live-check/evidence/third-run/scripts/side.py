"""side.py label=trials.jsonl...: the attacks that guess.py does not judge.
order: which frame is first, by what came before. weight, and the plain timing: the
wait after a denied commit against the one after a commit elsewhere (and after none)."""
import json, sys, collections
import numpy as np
from scipy import stats
for argument in sys.argv[1:]:
    label, _, name = argument.partition("=")
    t = [json.loads(l) for l in open(name) if l.startswith("{")]
    load = [x["load"] for x in t]
    print(f"{label}: {len(t)} trials, load {min(load):.0f} to {max(load):.0f} (median {np.median(load):.0f})")
    if t[0].get("attack") == "order":
        first = collections.defaultdict(list)
        for x in t: first[x["happening"]].append(x["seen"][0] < x["seen"][1])
        for k, v in sorted(first.items()): print(f"   after a hidden row below {k}: the first post's frame is first in {sum(v)} of {len(v)} ({np.mean(v):.0%})")
        a, b = first["first"], first["second"]
        print("   first against second, Fisher p", f"{stats.fisher_exact([[sum(a), len(a)-sum(a)], [sum(b), len(b)-sum(b)]])[1]:.2g}")
        continue
    groups = collections.defaultdict(lambda: collections.defaultdict(list))
    for x in t:
        groups[(x.get("case") or x.get("policy"), x.get("probe", "frame"))][x["happening"]].append((x["seen"] - x["own"][0], x.get("told", 0)))
    for key, by in sorted(groups.items()):
        line = f"   {key[0]} {key[1]}:"
        for k, v in sorted(by.items()):
            w = [a for a, _ in v]
            line += f" {k} {np.median(w):.2f} ms ({len(w)}, {sum(b for _, b in v)} frames told)"
        print(line)
        d = [a for a, _ in by["denied"]]
        for other in ("elsewhere", "nothing"):
            o = [a for a, _ in by.get(other, [])]
            if len(o) < 20 or len(d) < 20: continue
            u = stats.mannwhitneyu(d, o)
            diffs = np.subtract.outer(d, o)
            rng = np.random.default_rng(1)
            boot = [np.median(rng.choice(d, len(d))) - np.median(rng.choice(o, len(o))) for _ in range(1000)]
            print(f"      denied against {other}: p {u.pvalue:.2g}, area {u.statistic/len(d)/len(o):.3f}, shift {np.median(diffs):+.2f} ms (95% of the medians' difference {np.quantile(boot,.025):+.2f} to {np.quantile(boot,.975):+.2f})")
