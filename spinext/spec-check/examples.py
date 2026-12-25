# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
import os
import sys
from fractions import Fraction as F
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from proto import *  # noqa


def expect(label, got, want):
    print(label, got, '(SPEC: %s)' % (want,))
    assert got == want, (label, got, want)


def show_raster(name, segs, rule, x0, x1, y0, y1):
    """Prints every band piece with its K, T, q and contributions, and
    returns the raster value, V and coverage row by row."""
    print('==', name)
    print('segments:', segs)
    for seg in segs:
        bands = band_pieces(seg)
        print('  seg', seg, '' if bands else 'horizontal: no band pieces')
        for b in bands:
            p, r = b.xl // 32, -(-b.xr // 32)
            print('    row', b.row, 's', b.s, 'h', b.h, (b.xa, b.ya), '->', (b.xb, b.yb), 'xl', b.xl,
                  'xr', b.xr, 'w', b.w, 'p', p, 'r', r, 'q', cover_column(b))
            print('      K', {32 * i: area_left(b, 32 * i) for i in range(p, r + 2)},
                  'T', {i: pixel_share(b, i) for i in range(p, r + 1)})
            print('      contributions (i, cover, area)', contributions(b))
    rv = raster_value(segs)
    print('raster value:', sorted(rv.items(), key=lambda kv: (kv[0][1], kv[0][0])))
    cov, vs = coverage(rv, rule, x0, x1, y0, y1)
    rows_v = [[vs[(i, j)] for i in range(x0, x1)] for j in range(y0, y1)]
    rows_c = [[cov[(i, j)] for i in range(x0, x1)] for j in range(y0, y1)]
    for j in range(y0, y1):
        print('  row', j, 'V:', rows_v[j - y0], 'cov:', rows_c[j - y0])
    return rv, rows_v, rows_c


def all_contributions(seg):
    return [(i, b.row, cover, area) for b in band_pieces(seg) for i, cover, area in contributions(b)]


# R3's examples
expect('R3 rhu', (rhu(1184, 100), rhu(32, 64), rhu(-32, 64), rhu(-32, -64)), (12, 1, 0, 1))

# E1 pixel-aligned rectangle
segs = prepare([('M', (1, 1)), ('L', (3, 1)), ('L', (3, 2)), ('L', (1, 2)), ('Z',)])
rv, vs, cs = show_raster('E1 rect', segs, 'nonzero', 0, 5, 0, 3)
expect('9.1 segments', segs, [((32, 32), (96, 32)), ((96, 32), (96, 64)), ((96, 64), (32, 64)),
                              ((32, 64), (32, 32))])
expect('9.1 contributions', [all_contributions(s) for s in segs],
       [[], [(3, 1, 32, 0)], [], [(1, 1, -32, 0)]])
b = band_pieces(segs[1])[0]
expect('9.1 K(96), K(128), T(3), q', (area_left(b, 96), area_left(b, 128), pixel_share(b, 3), cover_column(b)),
       (0, 2048, 2048, 3))
expect('9.1 raster value', rv, {(1, 1): (-32, 0), (3, 1): (32, 0)})
expect('9.1 V', vs, [[0] * 5, [0, -2048, -2048, 0, 0], [0] * 5])
expect('9.1 coverage', cs, [[0] * 5, [0, 255, 255, 0, 0], [0] * 5])

# E2 triangle
segs = prepare([('M', (0.5, 0.25)), ('L', (4.6, 1.8)), ('L', (0.5, 1.8)), ('Z',)])
rv, vs, cs = show_raster('E2 triangle', segs, 'nonzero', 0, 6, 0, 2)
expect('9.2 segments', segs, [((16, 8), (147, 58)), ((147, 58), (16, 58)), ((16, 58), (16, 8))])
b0, b1 = band_pieces(segs[0])
expect('9.2 row 0: h, xl, xr, w, q', (b0.h, b0.xl, b0.xr, b0.w, cover_column(b0)), (24, 16, 79, 63, 0))
expect('9.2 row 1: h, xl, xr, w, q', (b1.h, b1.xl, b1.xr, b1.w, cover_column(b1)), (26, 79, 147, 68, 2))
expect('9.2 row 0: K', [area_left(b0, c) for c in (0, 32, 64, 96)], [0, 97, 877, 2328])
expect('9.2 row 1: K', [area_left(b1, c) for c in (64, 96, 128, 160)], [0, 110, 918, 2444])
expect('9.2 T', ([pixel_share(b0, i) for i in range(4)], [pixel_share(b1, i) for i in range(2, 6)]),
       ([97, 780, 1451, 1536], [110, 808, 1526, 1664]))
expect('9.2 slanted edge', all_contributions(segs[0]),
       [(0, 0, 24, 1439), (1, 0, 0, 756), (2, 0, 0, 85), (2, 1, 26, 1554), (3, 1, 0, 856), (4, 1, 0, 138)])
expect('9.2 horizontal edge', all_contributions(segs[1]), [])
expect('9.2 left edge', all_contributions(segs[2]), [(0, 0, -24, -768), (0, 1, -26, -832)])
expect('9.2 raster value', rv, {(0, 0): (0, 671), (1, 0): (0, 756), (2, 0): (0, 85), (0, 1): (-26, -832),
                                (2, 1): (26, 1554), (3, 1): (0, 856), (4, 1): (0, 138)})
expect('9.2 V', vs, [[-671, -756, -85, 0, 0, 0], [-832, -1664, -1554, -856, -138, 0]])
expect('9.2 coverage', cs, [[84, 94, 11, 0, 0, 0], [104, 207, 193, 107, 17, 0]])


def exact_levels(verts, i, j):
    """255 times the part of pixel (i, j) covered by a triangle whose left
    edge is vertical and whose bottom edge is horizontal: verts are its top
    left, bottom right and bottom left corners."""
    (xt, yt), (xr, yb), _ = [(F(x), F(y)) for x, y in verts]
    lo, hi = max(yt, F(j)), min(yb, F(j + 1))
    if lo >= hi:
        return F(0)
    slope = (xr - xt) / (yb - yt)

    def width(y):
        return max(F(0), min(xt + slope * (y - yt), F(i + 1)) - max(xt, F(i)))

    # width is linear between the heights where the edge meets a column line
    ys = sorted({lo, hi} | {y for y in ((c - xt) / slope + yt for c in (i, i + 1)) if lo < y < hi})
    return 255 * sum((width(a) + width(b)) / 2 * (b - a) for a, b in zip(ys, ys[1:]))


# SPEC's figures are those of the prepared polygon, whose bottom edge is at 58/32, not at 1.8.
prepared = [(F(16, 32), F(8, 32)), (F(147, 32), F(58, 32)), (F(16, 32), F(58, 32))]
exact = [[round(float(exact_levels(prepared, i, j)), 1) for i in range(n)] for j, n in ((0, 3), (1, 5))]
expect('9.2 exact 255*A', exact, [[83.5, 93.9, 10.5], [103.6, 207.2, 193.3, 106.5, 17.2]])

# E3 fill rules
p = [('M', (0, 0)), ('L', (2, 0)), ('L', (2, 1)), ('L', (0, 1)), ('Z',),
     ('M', (1.5, 0)), ('L', (3.5, 0)), ('L', (3.5, 1)), ('L', (1.5, 1)), ('Z',)]
segs = prepare(p)
_, vs, cs = show_raster('E3 nonzero', segs, 'nonzero', 0, 5, 0, 1)
expect('9.3 contributions', [c for s in segs for c in all_contributions(s)],
       [(2, 0, 32, 0), (0, 0, -32, 0), (3, 0, 32, 1024), (1, 0, -32, -1024)])
expect('9.3 V', vs, [[-2048, -3072, -2048, -1024, 0]])
expect('9.3 nonzero', cs, [[255, 255, 255, 128, 0]])
expect('9.3 evenodd', show_raster('E3 evenodd', segs, 'evenodd', 0, 5, 0, 1)[2], [[255, 128, 255, 128, 0]])

# Curve
tr = []
segs = prepare([('M', (0, 0)), ('Q', (2, 4), (4, 0)), ('Z',)], trace=tr)
print('== curve', tr)
print('segments', segs)
tr = []
segs = prepare([('M', (0, 0)), ('C', (0, 2), (3, 2), (3, 0)), ('Z',)], m=(2.0, 0.0, 0.0, 1.0), trace=tr)
print('== cubic', tr)
print('segments', segs)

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

# ---------------------------------------------------------------- clips
# Examples 9.7 to 9.9 (group clips, R48). Each value is printed and
# checked against the number SPEC.md states.


def rect_raster(x0, y0, x1, y1):
    return (raster_value(prepare([('M', (x0, y0)), ('L', (x1, y0)), ('L', (x1, y1)),
                                  ('L', (x0, y1)), ('Z',)])), 'nonzero')


def one_pixel_frame(W, bg, groups, insts):
    return {'W': W, 'H': 1, 'bg': bg, 'groups': groups, 'instances': [
        {'raster': r, 'off': (0, 0), 'color': c, 'opacity': 255, 'clip': (0, 0, W, 1), 'group': g}
        for r, c, g in insts]}


def row(img, W):
    return [img[(x, 0)] for x in range(W)]


cr = {'full3': rect_raster(0, 0, 3, 1), 'clip97': rect_raster(0, 0, 1.5, 1),
      'full': rect_raster(0, 0, 1, 1), 'half': rect_raster(0, 0, 0.5, 1)}
expect('9.7 clip coverage', [coverage(cr['clip97'][0], 'nonzero', 0, 3, 0, 1)[0][(i, 0)] for i in range(3)],
       [255, 128, 0])
expect('9.7 clip V pixel 1', coverage(cr['clip97'][0], 'nonzero', 0, 3, 0, 1)[1][(1, 0)], -1024)
expect('9.7 f pixels 0..2', [div255(c * 255) for c in (255, 128, 0)], [255, 128, 0])
GREY = (200, 200, 200, 255)
A, B = (128, 0, 0, 128), (0, 0, 128, 128)
fr97 = one_pixel_frame(3, GREY, {1: (0, 255, ('clip97', 0, 0))}, [('full3', A, 1), ('full3', B, 1)])
expect('9.7 pixel 0 after A', over(GREY, A), (228, 100, 100, 255))
expect('9.7 pixel 0 after B', over((228, 100, 100, 255), B), (114, 50, 178, 255))
expect('9.7 pixel 1 A onto (0, 0, 0, 0)', over((0, 0, 0, 0), A), (128, 0, 0, 128))
expect('9.7 pixel 1 buffer', over(over((0, 0, 0, 0), A), B), (64, 0, 128, 192))
expect('9.7 pixel 1 scaled by 128', tuple(div255(c * 128) for c in (64, 0, 128, 192)), (32, 0, 64, 96))
expect('9.7 div255(200*159)', div255(200 * 159), 125)
expect('9.7 F', row(render_full(fr97, cr), 3),
       [(114, 50, 178, 255), (157, 125, 189, 255), (200, 200, 200, 255)])
expect('9.7 isolated at pixel 0', over(GREY, (64, 0, 128, 192)), (113, 49, 177, 255))
expect('9.7 div255(200*63)', div255(200 * 63), 49)
fr = one_pixel_frame(3, GREY, {1: (0, 255)}, [('full3', A, 1), ('full3', B, 1)])
expect('9.7 no clip (P6)', row(render_full(fr, cr), 3), [(114, 50, 178, 255)] * 3)
fr = one_pixel_frame(3, GREY, {}, [('full3', A, 0), ('full3', B, 0)])
expect('9.7 no group', row(render_full(fr, cr), 3), [(114, 50, 178, 255)] * 3)
fr = one_pixel_frame(3, GREY, {1: (0, 128, ('clip97', 0, 0))}, [('full3', A, 1), ('full3', B, 1)])
expect('9.7 opacity 128 f', [div255(c * 128) for c in (255, 128, 0)], [128, 64, 0])
expect('9.7 opacity 128 pixel 1 scaled', tuple(div255(c * 64) for c in (64, 0, 128, 192)), (16, 0, 32, 48))
expect('9.7 div255(200*207)', div255(200 * 207), 162)
expect('9.7 opacity 128 F', row(render_full(fr, cr), 3),
       [(157, 125, 189, 255), (178, 162, 194, 255), (200, 200, 200, 255)])

WHITE = (255, 255, 255, 255)
RED, BLUE = (255, 0, 0, 255), (0, 0, 255, 255)
expect('9.8 half clip coverage', coverage(cr['half'][0], 'nonzero', 0, 1, 0, 1)[0][(0, 0)], 128)
expect('9.8 f_1, f_2', (div255(128 * 255), div255(128 * 200)), (128, 100))
expect('9.8 blue scaled by 100', tuple(div255(c * 100) for c in BLUE), (0, 0, 100, 100))
expect('9.8 onto group 1', over(RED, (0, 0, 100, 100)), (155, 0, 100, 255))
expect('9.8 scaled by 128', tuple(div255(c * 128) for c in (155, 0, 100, 255)), (78, 0, 50, 128))
fr98 = one_pixel_frame(1, WHITE, {1: (0, 255, ('half', 0, 0)), 2: (1, 200, ('half', 0, 0))},
                       [('full', RED, 1), ('full', BLUE, 2)])
expect('9.8 F', row(render_full(fr98, cr), 1), [(205, 127, 177, 255)])
fr = one_pixel_frame(1, WHITE, {1: (0, 255, ('full', 0, 0)), 2: (1, 255, ('half', 0, 0))},
                     [('full', RED, 1), ('full', BLUE, 2)])
expect('9.8 variant red onto white', over(WHITE, RED), (255, 0, 0, 255))
expect('9.8 variant f_2', div255(128 * 255), 128)
expect('9.8 variant blue scaled', tuple(div255(c * 128) for c in BLUE), (0, 0, 128, 128))
expect('9.8 variant F', row(render_full(fr, cr), 1), [(127, 0, 128, 255)])

expect('9.9 s', div255(128 * 255), 128)
expect('9.9 src', tuple(div255(c * 128) for c in RED), (128, 0, 0, 128))
expect('9.9 scaled', tuple(div255(c * 128) for c in (128, 0, 0, 128)), (64, 0, 0, 64))
fr = one_pixel_frame(1, WHITE, {1: (0, 255, ('half', 0, 0))}, [('half', RED, 1)])
expect('9.9 F', row(render_full(fr, cr), 1), [(255, 191, 191, 255)])
fr = one_pixel_frame(1, WHITE, {1: (0, 255, ('half', 0, 0))}, [('full', RED, 1)])
expect('9.9 full instance buffer scaled', tuple(div255(c * 128) for c in RED), (128, 0, 0, 128))
expect('9.9 full instance F', row(render_full(fr, cr), 1), [(255, 127, 127, 255)])

# R48: f = 255 exactly when c = 255 and o = 255; f = 0 when either is 0.
for c in range(256):
    for o in range(256):
        f = div255(c * o)
        assert (f == 255) == (c == 255 and o == 255), (c, o)
        if c == 0 or o == 0:
            assert f == 0
print('R48 factor: f = 255 iff c = o = 255, and f = 0 if c = 0 or o = 0, for all 65536 pairs')

# ---------------------------------------------------------------- images
# Example 9.11 (a paint, R50, and its source colour, R38).
im911 = make_image(2, 1, 'color', data=bytes((200, 0, 0, 200, 0, 0, 100, 255)))
p911 = {'instance': 0, 'image': 'im', 'source': (0, 0, 2, 1), 'origin': (0, 0), 'm': 1}
expect('9.11 footprint', footprint(p911), (0, 0, 4, 2))
expect('9.11 row 0: ny, j, wy, V0, V1', paint_axis(0, 0, 2, 0, 1), (-1, -1, 3, 0, 0))
expect('9.11 pixels 0..3: nx, i, wx', [paint_axis(x, 0, 2, 0, 2)[:3] for x in range(4)],
       [(-1, -1, 3), (1, 0, 1), (3, 0, 3), (5, 1, 1)])
expect('9.11 p', [paint_value(p911, im911, x, 0) for x in range(4)],
       [(200, 0, 0, 200), (150, 0, 25, 214), (50, 0, 75, 241), (0, 0, 100, 255)])
expect('9.11 pixel 1 alpha before rounding', F(weigh(2, 1, 3, 200, 255, 200, 255) - 2 * 2 * 2, 4 * 2 * 2),
       F(21375, 100))
expect('9.11 (3*200 + 255)*4/16', F((3 * 200 + 255) * 4, 16), F(21375, 100))
expect('9.11 s', div255(255 * 128), 128)
expect('9.11 src', paint_source('color', (150, 0, 25, 214), 255, 128, (0, 0, 0, 0)), (75, 0, 13, 107))
cr['foot911'] = rect_raster(0, 0, 4, 2)
fr = {'W': 4, 'H': 2, 'bg': WHITE, 'paints': [p911], 'instances': [
    {'raster': 'foot911', 'off': (0, 0), 'color': (0, 0, 0, 0), 'opacity': 128, 'clip': (0, 0, 4, 2),
     'group': 0}]}
expect('9.11 F at pixel 1', render_full(fr, cr, {'im': im911})[(1, 0)], (223, 148, 161, 255))
cov911 = make_image(1, 1, 'coverage', data=bytes((96,)))
expect('9.11 coverage paint s', div255(div255(255 * 96) * 255), 96)
expect('9.11 coverage paint src', paint_source('coverage', (96,), 255, 255, (0, 0, 0, 128)), (0, 0, 0, 48))
fr = {'W': 1, 'H': 1, 'bg': (0, 0, 0, 0), 'instances': [
    {'raster': 'full', 'off': (0, 0), 'color': (0, 0, 0, 128), 'opacity': 255, 'clip': (0, 0, 1, 1),
     'group': 0}],
      'paints': [{'instance': 0, 'image': 'im', 'source': (0, 0, 1, 1), 'origin': (0, 0), 'm': 0}]}
expect('9.11 coverage paint over nothing', render_full(fr, cr, {'im': cov911})[(0, 0)], (0, 0, 0, 48))
