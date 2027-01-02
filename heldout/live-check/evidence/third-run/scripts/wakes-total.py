import json,sys,re,collections
for name in sys.argv[1:]:
    pairs=collections.defaultdict(lambda:[0,0]); c=collections.Counter(); seeds=bad=0
    for l in open(name):
        m=re.match(r'seed (\d+) (holds|FAILS|has|fails).*?: (\d+) findings (\{.*)',l)
        if not m: continue
        seeds+=1; bad+=int(m[3])>0; j=json.loads(m[4])
        for k,v in j['pairs'].items():
            pairs[k][0]+=v[0]; pairs[k][1]+=v[1]
        for k in ('reads','commits','closed_rows','unknown_statements'): c[k]+=j[k]
    print(name,seeds,'seeds',bad,'with findings',dict(c))
    for k,v in sorted(pairs.items()): print(f'   {k}: {v[1]} of {v[0]} executed')
