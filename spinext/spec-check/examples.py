# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
import os
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from proto import *  # noqa


def show_raster(name, segs, rule, x0, x1, y0, y1):
    print('==', name)
    print('segments:', segs)
    for s in segs:
        r = cut(s)
        if not r:
            print('  seg', s, 'horizontal: no pieces')
            continue
        pieces, kinds = r
        print('  seg', s, 'cut kinds', kinds)
        for p in pieces:
            print('    piece', p, '->', contrib(p))
    rv = raster_value(segs)
    print('raster value:', sorted(rv.items(), key=lambda kv: (kv[0][1], kv[0][0])))
    cov, vs = coverage(rv, rule, x0, x1, y0, y1)
    for j in range(y0, y1):
        print('  row', j, 'V:', [vs[(i, j)] for i in range(x0, x1)])
        print('  row', j, 'cov:', [cov[(i, j)] for i in range(x0, x1)])
    return rv


# E1 pixel-aligned rectangle
segs = prepare([('M', (1, 1)), ('L', (3, 1)), ('L', (3, 2)), ('L', (1, 2)), ('Z',)])
rect = show_raster('E1 rect', segs, 'nonzero', 0, 5, 0, 3)

# E2 triangle
segs = prepare([('M', (0.5, 0.25)), ('L', (4.6, 1.8)), ('L', (0.5, 1.8)), ('Z',)])
show_raster('E2 triangle', segs, 'nonzero', 0, 6, 0, 2)

# E3 fill rules
p = [('M', (0, 0)), ('L', (2, 0)), ('L', (2, 1)), ('L', (0, 1)), ('Z',),
     ('M', (1.5, 0)), ('L', (3.5, 0)), ('L', (3.5, 1)), ('L', (1.5, 1)), ('Z',)]
segs = prepare(p)
show_raster('E3 nonzero', segs, 'nonzero', 0, 5, 0, 1)
show_raster('E3 evenodd', segs, 'evenodd', 0, 5, 0, 1)

# Curve
tr = []
segs = prepare([('M', (0, 0)), ('Q', (2, 4), (4, 0)), ('Z',)], trace=tr)
print('== curve', tr)
print('segments', segs)
tr = []
segs = prepare([('M', (0, 0)), ('C', (0, 2), (3, 2), (3, 0)), ('Z',)], m=(2.0, 0.0, 0.0, 1.0), trace=tr)
print('== cubic', tr)
print('segments', segs)

# crossing example from research note: (0,0)->(100,37) at x=32
print('rhu col', rhu(0 * (100 - 32) + 37 * (32 - 0), 100))

# E4 two overlapping semi-transparent instances
half = prepare([('M', (0, 0)), ('L', (0.5, 0)), ('L', (0.5, 1)), ('L', (0, 1)), ('Z',)])
full = prepare([('M', (0, 0)), ('L', (1, 0)), ('L', (1, 1)), ('L', (0, 1)), ('Z',)])
rasters = {'full': (raster_value(full), 'nonzero'), 'half': (raster_value(half), 'nonzero')}
print('half cov', coverage(rasters['half'][0], 'nonzero', 0, 1, 0, 1))
fr = {'W': 1, 'H': 1, 'bg': (255, 255, 255, 255), 'instances': [
    {'raster': 'full', 'off': (0, 0), 'color': (128, 0, 0, 128), 'opacity': 255,
     'clip': (0, 0, 1, 1), 'group': 0},
    {'raster': 'half', 'off': (0, 0), 'color': (0, 0, 200, 200), 'opacity': 128,
     'clip': (0, 0, 1, 1), 'group': 0}]}
print('E4', render_full(fr, rasters))
s = div255(128 * 128)
print('E4 s', s, [div255(c * s) for c in (0, 0, 200, 200)])
d1 = over((255, 255, 255, 255), (128, 0, 0, 128))
print('E4 after 1', d1)

# E5 group with opacity
fr = {'W': 1, 'H': 1, 'bg': (0, 0, 0, 0), 'groups': {1: (0, 128)}, 'instances': [
    {'raster': 'full', 'off': (0, 0), 'color': (255, 0, 0, 255), 'opacity': 255,
     'clip': (0, 0, 1, 1), 'group': 1},
    {'raster': 'full', 'off': (0, 0), 'color': (0, 0, 255, 255), 'opacity': 255,
     'clip': (0, 0, 1, 1), 'group': 1}]}
fr['bg'] = (255, 255, 255, 255)
print('E5 group', render_full(fr, rasters))
fr2 = dict(fr)
fr2['groups'] = {}
fr2['instances'] = [dict(i, group=0, opacity=128) for i in fr['instances']]
print('E5 no group, per-instance opacity', render_full(fr2, rasters))

# E5b nested groups
fr3 = {'W': 1, 'H': 1, 'bg': (255, 255, 255, 255), 'groups': {1: (0, 200), 2: (1, 100)}, 'instances': [
    {'raster': 'full', 'off': (0, 0), 'color': (255, 0, 0, 255), 'opacity': 255,
     'clip': (0, 0, 1, 1), 'group': 1},
    {'raster': 'full', 'off': (0, 0), 'color': (0, 0, 255, 255), 'opacity': 255,
     'clip': (0, 0, 1, 1), 'group': 2}]}
print('E5b nested', render_full(fr3, rasters))

# E6 damage
W, H = 20, 12
for T in (4, 8, 16):
    w = grow([(5, 3, 13, 4), (18, 10, 30, 11), (7, 7, 7, 9)], T, W, H)
    xs = [p[0] for p in w]
    ys = [p[1] for p in w]
    print('E6 T', T, len(w), 'pixels; rows', sorted(set(ys))[:1], sorted(set(ys))[-1:],
          'cols', min(xs), max(xs))
    # list rects
    print('   rows by y:', {y: (min(x for x, yy in w if yy == y), max(x for x, yy in w if yy == y)) for y in sorted(set(ys))})
