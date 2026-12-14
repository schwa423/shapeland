# Staged over direct whole-sort medians, look-back paths, from a data file.
import gzip,statistics,sys
from collections import defaultdict
d=defaultdict(list)
p=sys.argv[1]
op=gzip.open if p.endswith('.gz') else open
for line in op(p,'rt'):
    if line[0] in '#m': continue
    m,k,lo,dist,b,r,s=line.split('\t')
    if b=='-': continue
    d[(m,int(k),lo,dist,int(b))].append(float(s))
med=lambda key: statistics.median(d[key])*1e3 if key in d else None
sizes=sorted({k for (_,k,_,_,_) in d})
for st,di,name in (('lbstaged_sort','lookback_sort','rank then post'),('lbpoststaged_sort','lbpost_sort','count, post, rank')):
  for b in (256,1024,2048):
    for k in sizes:
      row=[]
      for lo in '0','28':
        for dist in 'uniform','spinel_like':
          a=med((st,k,lo,dist,b)); c=med((di,k,lo,dist,b))
          row.append(f'{(a/c-1)*100:+.0f}% ({c:.3g}->{a:.3g})' if a and c else '-')
      if any(x!='-' for x in row): print(name,b,f'2^{k.bit_length()-1}',' | '.join(row))
