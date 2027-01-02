"""told.py <tells-*.jsonl>...: for each query shape, how often a commit executed the read. Denied rows, rows of
another table, plain SQL that names the table alone, rows of one's own; and the frames after denied commits."""
import collections, json, sys
for name in sys.argv[1:]:
    print(name.split("/")[-1]); by = collections.defaultdict(list)
    for line in open(name):
        d = json.loads(line)
        if "error" in d: by["not run: " + str(d["error"])[-60:]].append(d["case"]); continue
        n = d.get("trials", d.get("own"))
        by[f"denied {d['denied']}/{n}, elsewhere {d['elsewhere']}, announced {d['announced']}, own {d['own']}, frames {d['frames']}"].append(d["case"])
    for k, v in sorted(by.items()): print("  ", k, ":", ", ".join(v))
