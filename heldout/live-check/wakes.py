#!/usr/bin/env python3
"""Show what `checker --wakes yes` found: wakes.py <folder of a seed> [n]

For each commit that made a read execute for no reason that the contract names:
the written rows before and after, the policies of their tables, and the query.
"""
import json
import sys
from pathlib import Path


def policy(p, names=""):
    if p is None:
        return "everything"
    (kind, of), = p.items()
    operand = lambda o: o.get("Claim") or json.dumps(list(o["Lit"].values())[0] if isinstance(o["Lit"], dict) else o["Lit"])
    if kind in ("And", "Or"):
        return "(" + f" {kind.lower()} ".join(policy(x) for x in of) + ")"
    if kind == "Not":
        return f"not {policy(of)}"
    if kind == "Cmp":
        return f"{of[0]} {of[1]} {operand(of[2])}"
    if kind == "In":
        return f"{of['column']} {'not ' if of['negated'] else ''}in [{', '.join(map(operand, of['values']))}]"
    if kind == "IsNull":
        return f"{of[0]} is {'' if of[1] else 'not '}null"
    return f"{of[0]}{{{policy(of[1])}}}"


def main():
    folder = Path(sys.argv[1])
    app = json.loads((folder / "app.json").read_text())
    tables = app["tables"]
    found = json.loads((folder / "wakes.json").read_text())
    for finding in found[: int(sys.argv[2]) if len(sys.argv) > 2 else 5]:
        print(f"== seed {finding['seed']} commit {finding['commit']} by "
              f"{'another process' if finding['other'] else 'this one'}: {finding['reason']}")
        print("claims", finding["claims"])
        print("query", finding["query"])
        written = {next(iter(w.values()))["table"] for w in finding["writes"]}
        for at, table in enumerate(tables):
            rels = [f"{r['field']}:{r['kind']}->{tables[r['target']]['name']}({','.join(r['keys'])})" for r in table["rels"]]
            grants = [g for g in app["grants"] if g["table"] == at and g["role"] == finding["role"]]
            mark = "*" if at in written else " "
            rows = policy(grants[0]["rows"]) if grants else "NO GRANT"
            print(f" {mark} {table['name']} key {table['key']} indexes {table['indexes']} {' '.join(rels)}: {rows}")
        for write in finding["writes"][:6]:
            (kind, of), = write.items()
            print("  ", kind, tables[of["table"]]["name"], json.dumps(of.get("row") or [of.get("key"), of.get("set")])[:500])
        for row in finding["before"][:6]:
            print("   before", json.dumps(row)[:500])
        print("   read columns", [c["name"] + ":" + c["ty"] + ("?" if c["nullable"] else "") for at in written for c in tables[at]["columns"]])


main()
