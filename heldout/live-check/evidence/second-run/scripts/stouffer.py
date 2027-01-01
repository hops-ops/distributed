# one answer over several cases: van Elteren (a Mann-Whitney statistic in each case and delay, added up)
import json,sys,math,collections
def z(files,cases,a='denied',b='elsewhere'):
    g=collections.defaultdict(lambda:collections.defaultdict(list))
    for f in files.split(','):
        for l in open(f):
            try:t=json.loads(l)
            except ValueError: continue
            if t['policy'] in cases: g[(f,t['policy'],t['delay'],t['probe'])][t['happening']].append(t['us'])
    num=var=0;n=0
    for s in g.values():
        x,y=s[a],s[b]
        if not x or not y: continue
        al=sorted([(v,0) for v in x]+[(v,1) for v in y]); N=len(al); r=0;i=0
        while i<N:
            j=i
            while j<N and al[j][0]==al[i][0]: j+=1
            for k in range(i,j):
                if al[k][1]==0: r+=(i+j+1)/2
            i=j
        m=len(x);k=len(y); w=1/(N+1)
        num+=w*(r-m*(N+1)/2); var+=w*w*m*k*(N+1)/12; n+=m
    zz=num/math.sqrt(var); return n,zz,math.erfc(abs(zz)/math.sqrt(2))
for arg in sys.argv[2:]:
    for b in ('elsewhere','nothing'):
        print(arg.split('/')[-1][:60],'denied against',b,'n %d z %+.2f p %.2g'%z(arg,sys.argv[1].split(','),b=b))
