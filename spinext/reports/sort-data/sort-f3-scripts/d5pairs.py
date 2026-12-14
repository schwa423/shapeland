# Per configuration: whole-sort medians of each counters (c) and no-counters (n) run,
# the ratio n/c of each adjacent pair, and the median of the pair ratios.
import sys, statistics, glob
from collections import defaultdict
S = sys.argv[1]; P = sys.argv[2] if len(sys.argv) > 2 else 'd5b'
def load(p):
    d = defaultdict(list)
    for line in open(p):
        if line[0] in '#m': continue
        m, k, lo, dist, b, r, s = line.rstrip('\n').split('\t')
        if m in ('lookback_sort', 'lbpoststaged_sort'):
            d[(m, int(k), lo, dist, int(b))].append(float(s))
    return {k: statistics.median(v) * 1e3 for k, v in d.items()}
runs = {}
for i in range(1, 5):
    for t in 'cn':
        p = f'{S}/{P}-{t}{i}.tsv'
        if glob.glob(p): runs[(t, i)] = load(p)
pairs = sorted({i for (_, i) in runs if ('c', i) in runs and ('n', i) in runs})
keys = sorted(runs[('c', 1)])
print('| path | block | keys | case | counters ms (runs) | no counters ms (runs) | no/with per pair | median |')
print('|---|---|---|---|---|---|---|---|')
allr = defaultdict(list)
for k in keys:
    m, n, lo, dist, b = k
    c = [runs[('c', i)][k] for i in pairs]; x = [runs[('n', i)][k] for i in pairs]
    r = [b_ / a for a, b_ in zip(c, x)]
    allr[(m, b)].append(statistics.median(r))
    print(f"| {'lookback' if m=='lookback_sort' else 'lbpoststaged'} | {b} | 2^{n.bit_length()-1} | lo {lo} {dist} | " + ', '.join(f'{v:.3g}' for v in c) + ' | ' + ', '.join(f'{v:.3g}' for v in x) + ' | ' + ', '.join(f'{v:.2f}' for v in r) + f' | {statistics.median(r):.3f} |')
for k, v in allr.items(): print(k, f'{min(v):.3f}..{max(v):.3f}')
