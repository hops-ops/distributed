import json,math,collections,statistics as st,sys
sys.path.insert(0,'target'); sys.argv=['x','']
import importlib.util
src=open('target/stouffer.py').read().split("for arg in sys.argv")[0]; exec(src)
T='target/timing/'
runs=['tick-sqlite','confirm-paged-sqlite','tick-gw','tick-pg','confirm-pg']
cs=['paged','worded','unindexed']
r=[z(T+f+'.jsonl',cs) for f in runs]
s=sum(x[1] for x in r)/math.sqrt(len(r)); print('five runs, denied against elsewhere: n',sum(x[0] for x in r),'z %.2f p %.2g'%(s,math.erfc(abs(s)/2**.5)))
c=[r[1],r[4]]; s=sum(x[1] for x in c)/2**.5; print('the two confirmations: z %.2f two-sided p %.2g, one-sided %.2g'%(s,math.erfc(abs(s)/2**.5),math.erfc(abs(s)/2**.5)/2))
c=[r[0],r[2],r[3]]; s=sum(x[1] for x in c)/3**.5; print('the three first runs: z %.2f p %.2g'%(s,math.erfc(abs(s)/2**.5)))
# shift and share of quick frames
for group,fs in (('sqlite',['tick-sqlite','confirm-paged-sqlite']),('gateway',['tick-gw']),('pg',['tick-pg','confirm-pg'])):
    d=collections.defaultdict(list)
    for f in fs:
        for l in open(T+f+'.jsonl'):
            try:t=json.loads(l)
            except ValueError: continue
            if t['policy'] in cs: d[t['happening']].append(max(0,t['seen']-t['own'][1]))
    print(group,{k:(len(v),'median %.1f'%st.median(v),'trimmed mean %.1f'%st.mean([min(x,300) for x in v]),'within 10 ms %.1f%%'%(100*sum(x<10 for x in v)/len(v))) for k,v in sorted(d.items())})
