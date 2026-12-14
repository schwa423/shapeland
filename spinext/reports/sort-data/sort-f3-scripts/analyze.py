# Medians of whole-sort and scan-stage times from measure.rs data files.
# usage: python3 -I analyze.py LABEL=FILE [LABEL=FILE ...]
import sys, statistics, gzip
from collections import defaultdict
PREFIX = {'one_thread': '', 'threadgroup': 'ranked_', 'threadgroup_count': 'rankedtg_',
          'lookback': 'lookback_', 'lookback_post_first': 'lbpost_',
          'lookback_staged': 'lbstaged_', 'lookback_post_first_staged': 'lbpoststaged_'}
ORDER = list(PREFIX)
def load(path):
    op = gzip.open if path.endswith('.gz') else open
    d = defaultdict(list)
    with op(path, 'rt') as f:
        for line in f:
            if line.startswith('#') or line.startswith('measurement'):
                continue
            m, keys, lo, dist, block, rep, sec = line.rstrip('\n').split('\t')
            d[(m, int(keys), lo, dist, block)].append(float(sec))
    return d
files = [a.split('=', 1) for a in sys.argv[1:]]
data = [(l, load(p)) for l, p in files]
def med(d, m, k, lo, dist, b):
    v = d.get((m, k, lo, dist, b))
    return statistics.median(v) * 1e3 if v else None
def rng(d, m, k, lo, dist, b):
    v = d.get((m, k, lo, dist, b))
    if not v: return ''
    md = statistics.median(v)
    return f'-{(md-min(v))/md*100:.0f}/+{(max(v)-md)/md*100:.0f}%'
def f(x):
    if x is None: return '-'
    return f'{x:.3g}' if x < 100 else f'{x:.0f}'
keys = sorted({k for _, d in data for (_, k, _, _, _) in d})
cases = [('0', 'uniform'), ('28', 'spinel_like')]
blocks_of = defaultdict(set)
for _, d in data:
    for (m, k, lo, dist, b) in d:
        for p, pre in PREFIX.items():
            if m == pre + 'sort':
                blocks_of[p].add(int(b))
print('Whole sort, one command buffer, median ms (range of the first file)')
hdr = '| keys | path | block | case | ' + ' | '.join(l for l, _ in data) + ' | ' + ' | '.join(f'{l}/{data[0][0]}' for l, _ in data[1:]) + ' | range |'
print(hdr); print('|' + '---|' * (hdr.count('|') - 1))
for k in keys:
    for p in ORDER:
        for b in sorted(blocks_of[p]):
            for lo, dist in cases:
                ms = [med(d, PREFIX[p] + 'sort', k, lo, dist, str(b)) for _, d in data]
                if all(x is None for x in ms): continue
                ratios = [f'{x/ms[0]:.2f}' if x and ms[0] else '-' for x in ms[1:]]
                print(f'| 2^{k.bit_length()-1} | {p} | {b} | lo {lo} {dist} | ' + ' | '.join(f(x) for x in ms) + ' | ' + ' | '.join(ratios) + f' | {rng(data[0][1], PREFIX[p]+"sort", k, lo, dist, str(b))} |')
print()
print('Stages in separate command buffers, median ms summed over passes: count / scan / scatter (scan share)')
hdr = '| keys | path | block | case | ' + ' | '.join(l for l, _ in data) + ' |'
print(hdr); print('|' + '---|' * (hdr.count('|') - 1))
for k in keys:
    for p in ['one_thread', 'threadgroup', 'threadgroup_count']:
        for b in sorted(blocks_of[p]):
            for lo, dist in cases:
                cells = []
                for _, d in data:
                    st = [med(d, PREFIX[p] + 'stage_' + s, k, lo, dist, str(b)) for s in ('count', 'scan', 'scatter')]
                    if None in st: cells.append('-'); continue
                    cells.append(f'{f(st[0])} / {f(st[1])} / {f(st[2])} ({st[1]/sum(st)*100:.0f}%)')
                print(f'| 2^{k.bit_length()-1} | {p} | {b} | lo {lo} {dist} | ' + ' | '.join(cells) + ' |')
