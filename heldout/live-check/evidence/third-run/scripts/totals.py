import glob,json,os,re,collections,sys
base=sys.argv[1] if len(sys.argv)>1 else 'heldout/live-check/evidence/third-run/campaign'
for where in ('sqlite','pg'):
  for kind in ('plain','projected','all'):
    seeds={}; cannot=[]; c=collections.Counter()
    for p in sorted(glob.glob(f'{base}/{where}-*.log')):
        name=os.path.basename(p)[len(where)+1:-4]
        projected=name in ('projected','open','ptiny','plarge','rprojected','nprojected','nopen','pworker')
        if kind=='plain' and projected or kind=='projected' and not projected: continue
        for l in open(p,errors='replace'):
            if l.startswith('seed') and 'could not run' in l: cannot.append((name,l.split()[1]))
            m=re.search(r'seed (\d+) (holds|FAILS|fails|has)\b.*?(\d+) findings (\{.*)',l)
            if not m: continue
            if m[1] in seeds: print('twice',m[1]); continue
            seeds[m[1]]=int(m[3])
            try: j=json.loads(m[4])
            except Exception: print('unreadable',p,m[1]); continue
            for k,v in j.items():
                if isinstance(v,int): c[k]+=v
                elif isinstance(v,dict):
                    for a,b in v.items(): c[k+'.'+a]+=b
    bad=[s for s,n in seeds.items() if n]
    print(f"{where} {kind}: {len(seeds)} seeds, {len(bad)} with findings {bad}, could not run {cannot}")
    print('  ',dict(sorted(c.items())))
