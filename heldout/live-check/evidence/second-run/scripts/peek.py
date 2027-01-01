import json,sys
for l in open(sys.argv[1]):
    t=json.loads(l); print(t["happening"], "wait", round(t["seen"]-t["own"][0],1), "phase", round(t["seen"]%150,1), "gap", round(t["own"][0]-t["happened"][0],1) if t["happened"] else None)
