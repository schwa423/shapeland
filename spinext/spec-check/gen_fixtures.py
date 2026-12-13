#!/usr/bin/env python3
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Writes the conformance fixtures of spinext-testkit from proto.py.

Run from anywhere: python3 spinext/spec-check/gen_fixtures.py

Output: spinext/crates/spinext-testkit/fixtures/{prepare,raster,frame}.json,
and the frames with group clips (R13, R48) in
spinext/crates/spinext-testkit/fixtures-clip/frame-clip.json, a separate
directory so that the existing loader and check-fixtures.sh do not see it.
The output is deterministic: a fixed-seed generator defined here (not
Python's `random`), sorted keys, no timestamps. Every f64 is written as
the 16 hex digits of its IEEE 754 bit pattern; target bytes are written
as hex strings, row-major, 4 bytes per pixel (R6).

Expected values come only from proto.py. Where proto.py raises SpecError
the case records the error kind as spinext-core names it and the index
of the command that raised it (found by preparing ever longer prefixes
of the path).
"""
import json
import math
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import proto  # noqa: E402

OUT = os.path.normpath(os.path.join(HERE, '..', 'crates', 'spinext-testkit', 'fixtures'))
OUT_CLIP = os.path.normpath(os.path.join(HERE, '..', 'crates', 'spinext-testkit', 'fixtures-clip'))
MASK = (1 << 64) - 1
IDENT = (1.0, 0.0, 0.0, 1.0)


class Rng:
    """xorshift64*, the same generator as spinext-testkit's tests."""

    def __init__(self, seed):
        self.s = (seed & MASK) or 1

    def next(self):
        s = self.s
        s ^= s >> 12
        s ^= (s << 25) & MASK
        s ^= s >> 27
        self.s = s
        return (s * 0x2545F4914F6CDD1D) & MASK

    def below(self, n):
        return self.next() % n

    def range(self, lo, hi):
        """Integer in [lo, hi]."""
        return lo + self.below(hi - lo + 1)

    def unit(self):
        """f64 in [0, 1)."""
        return (self.next() >> 11) * (1.0 / (1 << 53))

    def real(self, lo, hi):
        return lo + (hi - lo) * self.unit()

    def pick(self, seq):
        return seq[self.below(len(seq))]


def h(v):
    return struct.pack('>d', float(v)).hex()


def enc_path(path):
    out = []
    for cmd in path:
        row = [cmd[0]]
        for p in cmd[1:]:
            row += [h(p[0]), h(p[1])]
        out.append(row)
    return out


def enc_segs(segs):
    return [[a[0], a[1], b[0], b[1]] for a, b in segs]


def enc_value(rv):
    return [[i, j, c, a] for (i, j), (c, a) in sorted(rv.items(), key=lambda kv: (kv[0][1], kv[0][0]))]


# ------------------------------------------------------------------ prepare

def classify(path, m, err):
    """Maps a SpecError from proto.prepare to spinext-core's error."""
    msg = str(err)
    if msg == 'non-finite transform':
        return {'kind': 'NonFiniteTransform'}
    k = None
    for n in range(1, len(path) + 1):
        try:
            proto.prepare(path[:n], m)
        except proto.SpecError:
            k = n - 1
            break
    assert k is not None, (path, msg)
    after_close = k > 0 and path[k - 1][0] == 'Z'
    if msg == 'control point out of range':
        return {'kind': 'ControlPointOutOfRange', 'command': k}
    if msg == 'Z without M':
        g = 'CommandAfterClose' if after_close else 'CloseWithoutMoveTo'
        return {'kind': 'PathGrammar', 'command': k, 'grammar': g}
    if msg == 'draw without M':
        g = 'CommandAfterClose' if after_close else 'DrawingWithoutMoveTo'
        return {'kind': 'PathGrammar', 'command': k, 'grammar': g}
    raise AssertionError('unexpected proto error %r for %r' % (msg, path))


def prepare_case(name, path, m=IDENT, rule='nonzero'):
    case = {'name': name, 'path': enc_path(path), 'transform': [h(v) for v in m], 'rule': rule}
    try:
        case['segments'] = enc_segs(proto.prepare(path, m))
    except proto.SpecError as e:
        case['error'] = classify(path, m, e)
    return case


def rand_pt(rng, lo, hi):
    return (rng.real(lo, hi), rng.real(lo, hi))


def rand_subpath(rng, lo, hi, kinds, close):
    path = [('M', rand_pt(rng, lo, hi))]
    for _ in range(rng.range(1, 5)):
        k = rng.pick(kinds)
        if k == 'L':
            path.append(('L', rand_pt(rng, lo, hi)))
        elif k == 'Q':
            path.append(('Q', rand_pt(rng, lo, hi), rand_pt(rng, lo, hi)))
        else:
            path.append(('C', rand_pt(rng, lo, hi), rand_pt(rng, lo, hi), rand_pt(rng, lo, hi)))
    if close:
        path.append(('Z',))
    return path


def transforms():
    c, s = math.cos(math.pi / 6), math.sin(math.pi / 6)
    return [
        ('identity', IDENT),
        ('scale-2.5', (2.5, 0.0, 0.0, 2.5)),
        ('rotate-30', (c, -s, s, c)),
        ('shear', (1.0, 0.75, 0.0, 1.0)),
        ('flip-x', (-1.0, 0.0, 0.0, 1.0)),
        ('flip-y', (1.0, 0.0, 0.0, -1.0)),
        ('negate', (-1.0, 0.0, 0.0, -1.0)),
        ('swap-axes', (0.0, 1.0, 1.0, 0.0)),
        ('singular-rank-1', (1.0, 2.0, 2.0, 4.0)),
        ('singular-zero', (0.0, 0.0, 0.0, 0.0)),
        ('singular-collapse-y', (1.5, 0.0, 0.0, 0.0)),
        ('negative-zero-entries', (-0.0, 1.25, -0.75, -0.0)),
        ('tiny', (1e-3, 0.0, 0.0, 1e-3)),
        ('large', (100.0, 0.0, 0.0, 100.0)),
        ('negative-anisotropic', (-0.3, 0.2, -1.7, 0.9)),
    ]


def gen_prepare():
    cases = []
    add = cases.append

    # Worked examples (R18, R19, R20, section 9).
    add(prepare_case('r18-transform', [('M', (0.0, 0.0)), ('L', (1.5, 2.0)), ('L', (0.0, 2.0)), ('Z',)],
                     (2.0, 0.0, 0.0, 1.0)))
    add(prepare_case('r19-quad', [('M', (0.0, 0.0)), ('Q', (2.0, 4.0), (4.0, 0.0))]))
    add(prepare_case('r19-cubic', [('M', (0.0, 0.0)), ('C', (0.0, 2.0), (6.0, 2.0), (6.0, 0.0))]))
    add(prepare_case('r20-rounding', [('M', (0.0, 0.0)), ('L', (4.6, 0.015625)), ('L', (-0.015625, 1.0))]))
    add(prepare_case('9.1-rectangle', [('M', (1.0, 1.0)), ('L', (3.0, 1.0)), ('L', (3.0, 2.0)),
                                       ('L', (1.0, 2.0)), ('Z',)]))
    add(prepare_case('9.2-triangle', [('M', (0.5, 0.25)), ('L', (4.6, 1.8)), ('L', (0.5, 1.8)), ('Z',)]))
    add(prepare_case('9.3-two-subpaths', [
        ('M', (0.0, 0.0)), ('L', (2.0, 0.0)), ('L', (2.0, 1.0)), ('L', (0.0, 1.0)), ('Z',),
        ('M', (1.5, 0.0)), ('L', (3.5, 0.0)), ('L', (3.5, 1.0)), ('L', (1.5, 1.0)), ('Z',)], rule='evenodd'))

    # Degenerate input (R22).
    add(prepare_case('empty-path', []))
    add(prepare_case('lone-move', [('M', (3.0, 4.0))]))
    add(prepare_case('move-move-close', [('M', (3.0, 4.0)), ('M', (5.0, 6.0)), ('Z',)]))
    add(prepare_case('rounds-to-one-point', [('M', (0.001, 0.0)), ('L', (0.01, 0.002)), ('L', (0.0, 0.012))]))
    add(prepare_case('collinear', [('M', (0.0, 0.0)), ('L', (2.0, 2.0)), ('L', (4.0, 4.0))]))
    add(prepare_case('degenerate-quad', [('M', (1.0, 1.0)), ('Q', (1.0, 1.0), (1.0, 1.0)), ('L', (3.0, 1.0))]))
    add(prepare_case('degenerate-cubic', [('M', (1.0, 2.0)), ('C', (1.0, 2.0), (1.0, 2.0), (1.0, 2.0)),
                                          ('L', (2.0, 5.0))]))
    add(prepare_case('straight-quad', [('M', (0.0, 0.0)), ('Q', (1.0, 1.0), (2.0, 2.0)), ('L', (0.0, 3.0))]))
    add(prepare_case('cubic-loop', [('M', (0.0, 0.0)), ('C', (6.0, 4.0), (0.0, 4.0), (6.0, 0.0))]))
    add(prepare_case('cubic-cusp', [('M', (0.0, 4.0)), ('C', (6.0, 0.0), (0.0, 0.0), (6.0, 4.0))], rule='evenodd'))
    add(prepare_case('self-intersecting', [('M', (0.0, 0.0)), ('L', (4.0, 3.0)), ('L', (4.0, 0.0)),
                                           ('L', (0.0, 3.0)), ('Z',)], rule='evenodd'))

    # Rounding ties: v·32 with fractional part exactly 1/2, both signs.
    tie_vals = [0.015625, -0.015625, 1.015625, -1.015625, 2.984375, -2.984375, 0.046875, -0.046875,
                10.515625, -10.515625]
    for i in range(0, len(tie_vals) - 2, 2):
        a, b, c = tie_vals[i], tie_vals[i + 1], tie_vals[i + 2]
        add(prepare_case('ties-%d' % i, [('M', (a, b)), ('L', (c, a)), ('L', (b, c)), ('L', (a, c))]))
    # Ties produced by the transform.
    add(prepare_case('ties-from-scale', [('M', (1.0 / 32, 3.0 / 32)), ('L', (-5.0 / 32, 7.0 / 32)),
                                         ('L', (9.0 / 32, -11.0 / 32))], (0.5, 0.0, 0.0, 0.5)))
    add(prepare_case('ties-from-negation', [('M', (1.0 / 64, 3.0 / 64)), ('L', (5.0 / 64, -7.0 / 64)),
                                            ('L', (-9.0 / 64, 11.0 / 64))], (-1.0, 0.0, 0.0, -1.0)))
    add(prepare_case('ties-from-sum', [('M', (0.25, 0.25)), ('L', (0.75, -0.25)), ('L', (-0.75, 1.25))],
                     (0.0625, 0.0, 0.0, -0.0625)))
    # Values just either side of a tie.
    e = 2.0 ** -40
    add(prepare_case('near-ties', [('M', (0.015625 + e, 0.015625 - e)), ('L', (-0.015625 + e, 1.0)),
                                   ('L', (-0.015625 - e, -1.0))]))

    # Limits (R17, R20): exactly 2^15 px is allowed.
    lim = 32768.0
    add(prepare_case('limit-corners', [('M', (-lim, -lim)), ('L', (lim, -lim)), ('L', (lim, lim)),
                                       ('L', (-lim, lim)), ('Z',)]))
    add(prepare_case('limit-near-corner', [('M', (lim, lim)), ('L', (lim - 1.5, lim)), ('L', (lim, lim - 2.25))]))
    add(prepare_case('limit-big-quad', [('M', (-lim, -lim)), ('Q', (0.0, lim), (lim, -lim))]))
    add(prepare_case('limit-big-cubic', [('M', (-lim, -lim)), ('C', (lim, lim), (-lim, lim), (lim, -lim))]))
    add(prepare_case('limit-control-only', [('M', (0.0, 0.0)), ('Q', (lim, 0.0), (0.0, 1.0))]))

    # Random paths.
    rng = Rng(0x5EED_F1)
    tr = transforms()
    for n in range(30):
        path = rand_subpath(rng, -20.0, 20.0, ['L'], rng.below(2) == 0)
        add(prepare_case('lines-%02d' % n, path, rng.pick(tr)[1], rng.pick(['nonzero', 'evenodd'])))
    for n in range(20):
        path = rand_subpath(rng, -30.0, 30.0, ['Q', 'L'], rng.below(2) == 0)
        add(prepare_case('quads-%02d' % n, path, rng.pick(tr)[1], rng.pick(['nonzero', 'evenodd'])))
    for n in range(20):
        path = rand_subpath(rng, -30.0, 30.0, ['C', 'L'], rng.below(2) == 0)
        add(prepare_case('cubics-%02d' % n, path, rng.pick(tr)[1], rng.pick(['nonzero', 'evenodd'])))
    for n in range(15):
        path = []
        for _ in range(rng.range(2, 4)):
            path += rand_subpath(rng, -12.0, 12.0, ['L', 'Q', 'C'], rng.below(2) == 0)
        add(prepare_case('subpaths-%02d' % n, path, rng.pick(tr)[1], rng.pick(['nonzero', 'evenodd'])))
    # One path under every transform.
    shape = [('M', (1.0, 0.5)), ('Q', (4.0, -1.0), (5.0, 2.0)), ('C', (6.0, 5.0), (2.0, 6.0), (0.5, 4.0)),
             ('L', (2.0, 2.5)), ('Z',)]
    for tname, m in tr:
        add(prepare_case('transform-' + tname, shape, m))

    # Errors (R9, R17).
    nan, inf = float('nan'), float('inf')
    tri = [('M', (0.0, 0.0)), ('L', (2.0, 0.0)), ('L', (0.0, 2.0)), ('Z',)]
    for i in range(4):
        for bad, label in ((nan, 'nan'), (inf, 'inf'), (-inf, 'neg-inf')):
            m = list(IDENT)
            m[i] = bad
            add(prepare_case('error-transform-%d-%s' % (i, label), tri, tuple(m)))
    add(prepare_case('error-nan-move', [('M', (nan, 0.0)), ('L', (1.0, 1.0))]))
    add(prepare_case('error-inf-line', [('M', (0.0, 0.0)), ('L', (1.0, 1.0)), ('L', (0.0, inf))]))
    add(prepare_case('error-nan-quad-control', [('M', (0.0, 0.0)), ('Q', (nan, 1.0), (2.0, 0.0))]))
    add(prepare_case('error-inf-cubic-control', [('M', (0.0, 0.0)), ('C', (1.0, 1.0), (2.0, -inf), (3.0, 0.0))]))
    add(prepare_case('error-overflow-times-32', [('M', (0.0, 0.0)), ('L', (1e308, 0.0))]))
    add(prepare_case('error-overflow-in-transform', [('M', (0.0, 0.0)), ('L', (1e10, 1.0))],
                     (1e300, 0.0, 0.0, 1.0)))
    add(prepare_case('error-zero-times-inf', [('M', (0.0, 0.0)), ('L', (inf, 1.0))], (0.0, 0.0, 0.0, 1.0)))
    big = math.nextafter(lim, inf)
    add(prepare_case('error-just-past-limit', [('M', (0.0, 0.0)), ('L', (big, 0.0)), ('L', (0.0, 1.0))]))
    add(prepare_case('error-negative-past-limit', [('M', (0.0, -big)), ('L', (1.0, 0.0))]))
    add(prepare_case('error-scaled-past-limit', [('M', (0.0, 0.0)), ('L', (16384.0, 16384.5))],
                     (2.0, 0.0, 0.0, 2.0)))
    add(prepare_case('error-quad-control-past-limit', [('M', (0.0, 0.0)), ('Q', (40000.0, 0.0), (0.0, 1.0))]))
    add(prepare_case('error-cubic-control-past-limit', [('M', (0.0, 0.0)), ('L', (1.0, 0.0)),
                                                        ('C', (1.0, 1.0), (0.0, -33000.0), (0.0, 1.0))]))
    add(prepare_case('error-second-subpath', tri + [('M', (5.0, 5.0)), ('L', (5.0, 1e7))]))
    add(prepare_case('error-line-first', [('L', (1.0, 1.0)), ('M', (0.0, 0.0))]))
    add(prepare_case('error-quad-first', [('Q', (1.0, 1.0), (2.0, 0.0))]))
    add(prepare_case('error-cubic-first', [('C', (1.0, 1.0), (2.0, 1.0), (3.0, 0.0))]))
    add(prepare_case('error-close-first', [('Z',), ('M', (0.0, 0.0))]))
    add(prepare_case('error-line-after-close', tri + [('L', (5.0, 5.0))]))
    add(prepare_case('error-quad-after-close', tri + [('Q', (5.0, 5.0), (6.0, 6.0))]))
    add(prepare_case('error-cubic-after-close', tri + [('C', (5.0, 5.0), (6.0, 6.0), (7.0, 5.0))]))
    add(prepare_case('error-close-after-close', tri + [('Z',)]))
    return cases


# ------------------------------------------------------------------ raster

def bbox(segs):
    xs = [p[0] for s in segs for p in s]
    ys = [p[1] for s in segs for p in s]
    return min(xs), min(ys), max(xs), max(ys)


def raster_case(name, segs, rule):
    return {'name': name, 'rule': rule, 'segments': enc_segs(segs), 'value': enc_value(proto.raster_value(segs))}


def closed(verts):
    k = len(verts)
    return [(verts[i], verts[(i + 1) % k]) for i in range(k) if verts[i] != verts[(i + 1) % k]]


def gen_raster(prep_cases):
    cases = []
    # Prepared fills from the prepare fixtures, when small.
    for c in prep_cases:
        if 'segments' not in c or not c['segments']:
            continue
        segs = [((s[0], s[1]), (s[2], s[3])) for s in c['segments']]
        x0, y0, x1, y1 = bbox(segs)
        if x1 - x0 <= 64 * 32 and y1 - y0 <= 64 * 32:
            cases.append(raster_case('prepared-' + c['name'], segs, c['rule']))

    # Hand-picked geometry in subpixels.
    hand = [
        ('on-grid-square', [(0, 0), (64, 0), (64, 64), (0, 64)]),
        ('on-grid-lines-vertical', [(32, -32), (96, -32), (96, 96), (32, 96)]),
        ('diagonal-through-lattice', [(0, 0), (96, 96), (0, 96)]),
        ('anti-diagonal-through-lattice', [(96, 0), (0, 96), (96, 96)]),
        ('corner-touching', [(32, 32), (64, 64), (32, 64), (64, 32)]),
        ('negative-coordinates', [(-100, -37), (-5, -90), (-33, -1), (-64, -64)]),
        ('straddles-origin', [(-47, -13), (29, -61), (51, 40), (-20, 33)]),
        ('sliver', [(0, 0), (500, 1), (500, 2)]),
        ('tall-sliver', [(3, 0), (4, 500), (5, 0)]),
        ('one-subpixel', [(16, 16), (17, 16), (17, 17)]),
        ('pixel-edge-vertical', [(32, 0), (32, 64), (40, 64), (40, 0)]),
        ('rhu-ties', [(0, 0), (3, 64), (1, 128), (-3, 64)]),
        ('large-x', [(1048576, 0), (1048543, 9600), (1048500, 30)]),
        ('large-negative', [(-1048576, -1048576), (-1048000, -1048570), (-1048200, -1048200)]),
        ('large-y-span-numerators', [(1048000, -1048576), (1048020, -1038976), (1047990, -1040000)]),
    ]
    for name, verts in hand:
        for rule in ('nonzero', 'evenodd'):
            cases.append(raster_case('%s-%s' % (name, rule), closed(verts), rule))
    # Same polygon both orientations, and overlapping loops.
    sq = [(10, 10), (90, 15), (85, 95), (5, 80)]
    cases.append(raster_case('reversed-loop', closed(list(reversed(sq))), 'nonzero'))
    cases.append(raster_case('two-loops-same-way', closed(sq) + closed([(p[0] + 40, p[1] + 20) for p in sq]),
                             'nonzero'))
    cases.append(raster_case('two-loops-opposite', closed(sq) +
                             closed(list(reversed([(p[0] + 40, p[1] + 20) for p in sq]))), 'evenodd'))

    # Random polygons with integer subpixel vertices.
    rng = Rng(0x5EED_A2)
    for n in range(40):
        loops = []
        for _ in range(rng.range(1, 3)):
            span = rng.pick([40, 100, 300])
            cx, cy = rng.range(-200, 200), rng.range(-200, 200)
            verts = [(cx + rng.range(-span, span), cy + rng.range(-span, span)) for _ in range(rng.range(3, 8))]
            loops += closed(verts)
        if not loops:
            continue
        cases.append(raster_case('random-%02d' % n, loops, rng.pick(['nonzero', 'evenodd'])))
    return cases


# ------------------------------------------------------------------ frames

def rand_color(rng):
    kind = rng.below(6)
    if kind == 0:
        return (0, 0, 0, 0)
    a = 255 if kind == 1 else rng.range(1, 255)
    return (rng.range(0, a), rng.range(0, a), rng.range(0, a), a)


def rand_opacity(rng):
    kind = rng.below(5)
    if kind == 0:
        return 255
    if kind == 1:
        return 0
    return rng.range(1, 254)


def rand_fill(rng, size):
    """A small prepared fill near the origin: lines and curves."""
    while True:
        path = []
        for _ in range(rng.range(1, 2)):
            path += rand_subpath(rng, -2.0, size, ['L', 'L', 'Q', 'C'], rng.below(2) == 0)
        segs = proto.prepare(path, IDENT)
        if segs:
            return segs, rng.pick(['nonzero', 'evenodd'])


def rand_tree(rng, n_inst, max_depth, n_rasters, W, H):
    groups = []
    insts = []
    budget = [n_inst]

    def emit(parent, depth):
        for _ in range(rng.range(1, 3)):
            if budget[0] == 0:
                return
            if depth < max_depth and rng.below(3) == 0:
                groups.append((parent, rand_opacity(rng)))
                g = len(groups)
                if rng.below(5) == 0:
                    continue  # an empty group
                emit(g, depth + 1)
            else:
                insts.append(rand_instance(rng, parent, n_rasters, W, H))
                budget[0] -= 1

    while budget[0] > 0:
        emit(0, 0)
    return groups, insts


def rand_clip(rng, W, H):
    kind = rng.below(4)
    if kind == 0:
        return (0, 0, W, H)
    if kind == 1:
        return (-100, -100, W + 100, H + 100)
    if kind == 2 and rng.below(3) == 0:
        x = rng.range(0, W)
        return (x, 0, x, H)  # empty
    x0, y0 = rng.range(-3, W), rng.range(-3, H)
    return (x0, y0, x0 + rng.range(0, W), y0 + rng.range(0, H))


def rand_instance(rng, group, n_rasters, W, H):
    return {
        'raster': rng.below(n_rasters),
        'dx': rng.range(-8, W + 2),
        'dy': rng.range(-8, H + 2),
        'color': rand_color(rng),
        'opacity': rand_opacity(rng),
        'clip': rand_clip(rng, W, H),
        'group': group,
    }


def rand_damage(rng, W, H):
    kind = rng.below(4)
    if kind == 0:
        return [(0, 0, W, H)]
    rects = []
    for _ in range(rng.range(0, 4)):
        x0, y0 = rng.range(-6, W + 2), rng.range(-6, H + 2)
        rects.append((x0, y0, x0 + rng.range(-1, W), y0 + rng.range(-1, H)))
    return rects


def assert_contiguous(name, groups, insts):
    """R15: for every group, the instances whose chain contains it are
    consecutive. The prototype renders without checking this, so a case
    that breaks it would be an invalid frame with an expected target."""
    for g in range(1, len(groups) + 1):
        at = []
        for k, i in enumerate(insts):
            q = i['group']
            while q != 0 and q != g:
                q = groups[q - 1][0]
            if q == g:
                at.append(k)
        assert not at or at[-1] - at[0] + 1 == len(at), (name, 'R15', g, at)


def frame_case(name, W, H, bg, rasters, groups, insts, damage, prev):
    """rasters: list of (segs, rule). prev: bytes, row-major RGBA."""
    assert_contiguous(name, groups, insts)
    pf = {
        'W': W, 'H': H, 'bg': bg,
        'groups': {g + 1: groups[g] for g in range(len(groups))},
        'instances': [{'raster': i['raster'], 'off': (i['dx'], i['dy']), 'color': i['color'],
                       'opacity': i['opacity'], 'clip': i['clip'], 'group': i['group']} for i in insts],
        'damage': damage,
    }
    rs = {k: (proto.raster_value(segs), rule) for k, (segs, rule) in enumerate(rasters)}
    prev_px = {(x, y): tuple(prev[4 * (y * W + x):4 * (y * W + x) + 4]) for y in range(H) for x in range(W)}
    expected = {}
    for T in (4, 8, 16):
        img, _ = proto.render_damage(pf, rs, prev_px, T)
        expected[str(T)] = bytes(c for y in range(H) for x in range(W) for c in img[(x, y)]).hex()
    return {
        'name': name, 'width': W, 'height': H, 'background': list(bg),
        'rasters': [{'rule': rule, 'segments': enc_segs(segs)} for segs, rule in rasters],
        'groups': [list(g) for g in groups],
        'instances': [{'raster': i['raster'], 'dx': i['dx'], 'dy': i['dy'], 'color': list(i['color']),
                       'opacity': i['opacity'], 'clip': list(i['clip']), 'group': i['group']} for i in insts],
        'damage': [list(r) for r in damage],
        'previous': bytes(prev).hex(),
        'expected': expected,
    }


def rand_bytes(rng, n):
    return bytes(rng.below(256) for _ in range(n))


def gen_frames():
    cases = []
    rng = Rng(0x5EED_F3)

    # Random frames.
    for n in range(36):
        W, H = rng.range(5, 18), rng.range(5, 18)
        rasters = [rand_fill(rng, rng.pick([3.0, 8.0, 14.0])) for _ in range(rng.range(1, 4))]
        groups, insts = rand_tree(rng, rng.range(1, 7), rng.range(0, 3), len(rasters), W, H)
        damage = rand_damage(rng, W, H)
        bg = rand_color(rng)
        prev = rand_bytes(rng, 4 * W * H)
        cases.append(frame_case('random-%02d' % n, W, H, bg, rasters, groups, insts, damage, prev))

    # Rasters larger than the surface, extending past every side.
    W, H = 12, 10
    big = proto.prepare([('M', (-6.0, -5.5)), ('L', (19.25, -4.0)), ('Q', (22.0, 8.0), (17.5, 16.0)),
                         ('L', (-4.0, 15.5)), ('Z',)], IDENT)
    ring = proto.prepare([('M', (-3.0, -3.0)), ('L', (15.0, -3.0)), ('L', (15.0, 13.0)), ('L', (-3.0, 13.0)), ('Z',),
                          ('M', (2.5, 2.5)), ('L', (2.5, 7.5)), ('L', (9.5, 7.5)), ('L', (9.5, 2.5)), ('Z',)], IDENT)
    for k, (dx, dy) in enumerate([(0, 0), (-3, -2), (2, 3), (-20, 0), (0, -14), (13, 0), (0, 11)]):
        insts = [
            {'raster': 0, 'dx': dx, 'dy': dy, 'color': (200, 100, 50, 220), 'opacity': 255,
             'clip': (-50, -50, 50, 50), 'group': 0},
            {'raster': 1, 'dx': -dx, 'dy': dy, 'color': (0, 60, 120, 120), 'opacity': 180,
             'clip': (1, 1, W - 1, H - 1), 'group': 0},
        ]
        cases.append(frame_case('overhang-%d' % k, W, H, (255, 255, 255, 255),
                                [(big, 'nonzero'), (ring, 'evenodd')], [], insts,
                                [(0, 0, W, H)], rand_bytes(rng, 4 * W * H)))

    # Fully transparent and fully opaque instances.
    tri = proto.prepare([('M', (0.5, 0.25)), ('L', (7.6, 3.8)), ('L', (1.5, 6.8)), ('Z',)], IDENT)
    for k, (color, opacity) in enumerate([((0, 0, 0, 0), 255), ((90, 30, 200, 255), 0), ((0, 0, 0, 0), 0),
                                          ((255, 0, 0, 255), 255), ((10, 20, 30, 255), 255)]):
        insts = [
            {'raster': 0, 'dx': 1, 'dy': 0, 'color': (0, 128, 0, 128), 'opacity': 200, 'clip': (0, 0, 8, 8),
             'group': 0},
            {'raster': 0, 'dx': 0, 'dy': 1, 'color': color, 'opacity': opacity, 'clip': (0, 0, 8, 8), 'group': 0},
        ]
        cases.append(frame_case('alpha-extremes-%d' % k, 8, 8, (20, 20, 40, 60), [(tri, 'nonzero')], [], insts,
                                [(0, 0, 8, 8)], rand_bytes(rng, 256)))

    # Groups nested to depth 32, some empty.
    W, H = 6, 6
    sq = proto.prepare([('M', (0.25, 0.5)), ('L', (5.5, 0.75)), ('L', (5.0, 5.5)), ('L', (0.5, 4.75)), ('Z',)],
                       IDENT)
    groups = [(g, rng.range(100, 255)) for g in range(32)]  # group g+1 has parent g
    insts = []
    for depth in (0, 1, 5, 17, 31, 32):
        insts.append({'raster': 0, 'dx': depth % 3 - 1, 'dy': depth % 2, 'color': rand_color(rng),
                      'opacity': rng.range(100, 255), 'clip': (0, 0, W, H), 'group': depth})
    cases.append(frame_case('depth-32', W, H, (255, 255, 255, 255), [(sq, 'nonzero')], groups, insts,
                            [(0, 0, W, H)], rand_bytes(rng, 4 * W * H)))
    deep_only = [{'raster': 0, 'dx': 0, 'dy': 0, 'color': (0, 0, 200, 200), 'opacity': 255, 'clip': (0, 0, W, H),
                  'group': 32}]
    cases.append(frame_case('depth-32-single', W, H, (255, 255, 255, 255), [(sq, 'nonzero')], groups,
                            deep_only, [(1, 1, 5, 3)], rand_bytes(rng, 4 * W * H)))
    # Empty groups between populated ones.
    groups = [(0, 128), (0, 50), (2, 255), (0, 77)]
    insts = [
        {'raster': 0, 'dx': 0, 'dy': 0, 'color': (255, 0, 0, 255), 'opacity': 255, 'clip': (0, 0, W, H), 'group': 1},
        {'raster': 0, 'dx': 1, 'dy': 1, 'color': (0, 0, 255, 255), 'opacity': 255, 'clip': (0, 0, W, H), 'group': 1},
        {'raster': 0, 'dx': -1, 'dy': 0, 'color': (0, 90, 0, 90), 'opacity': 255, 'clip': (0, 0, W, H), 'group': 4},
    ]
    cases.append(frame_case('empty-groups', W, H, (255, 255, 255, 255), [(sq, 'nonzero')], groups, insts,
                            [(0, 0, W, H)], rand_bytes(rng, 4 * W * H)))
    # A frame with no instances: background only, under damage.
    cases.append(frame_case('background-only', 9, 7, (0, 0, 255, 255), [(sq, 'nonzero')], [(0, 200)], [],
                            [(2, 1, 5, 3), (8, 6, 20, 20)], rand_bytes(rng, 4 * 9 * 7)))
    return cases


# ------------------------------------------------------------- clip frames
#
# A frame case as above, plus "group_clips": one entry per group, in the
# order of "groups", either null (no clip) or {"raster": k, "dx": dx,
# "dy": dy}, where k indexes "rasters" like an instance's raster. A group
# is given here as (parent, opacity) or (parent, opacity, (k, dx, dy)).

def clip_frame_case(name, W, H, bg, rasters, groups, insts, damage, prev):
    case = frame_case(name, W, H, bg, rasters, groups, insts, damage, prev)
    case['groups'] = [[g[0], g[1]] for g in groups]
    case['group_clips'] = [None if len(g) < 3 or g[2] is None else
                           {'raster': g[2][0], 'dx': g[2][1], 'dy': g[2][2]} for g in groups]
    return case


def rect_path(x0, y0, x1, y1):
    return [('M', (x0, y0)), ('L', (x1, y0)), ('L', (x1, y1)), ('L', (x0, y1)), ('Z',)]


def rounded_rect_path(x0, y0, x1, y1, r):
    return [('M', (x0 + r, y0)), ('L', (x1 - r, y0)), ('Q', (x1, y0), (x1, y0 + r)),
            ('L', (x1, y1 - r)), ('Q', (x1, y1), (x1 - r, y1)), ('L', (x0 + r, y1)),
            ('Q', (x0, y1), (x0, y1 - r)), ('L', (x0, y0 + r)), ('Q', (x0, y0), (x0 + r, y0)), ('Z',)]


def inst(raster, color, group, dx=0, dy=0, opacity=255, clip=(-64, -64, 64, 64)):
    return {'raster': raster, 'dx': dx, 'dy': dy, 'color': color, 'opacity': opacity, 'clip': clip,
            'group': group}


def remove_group(groups, insts, g):
    """The frame P6 names: group g (1-based) removed, its instances and
    subgroups moved to p(g), later groups renumbered."""
    parent = groups[g - 1][0]

    def renum(k):
        if k == g:
            return parent
        return k - 1 if k > g else k

    new_groups = [(renum(q[0]),) + tuple(q[1:]) for i, q in enumerate(groups) if i + 1 != g]
    new_insts = [dict(i, group=renum(i['group'])) for i in insts]
    return new_groups, new_insts


def gen_clip_frames():
    cases = []
    rng = Rng(0x5EED_C1)
    full = proto.prepare(rect_path(0, 0, 1, 1), IDENT)
    left = proto.prepare(rect_path(0, 0, 0.5, 1), IDENT)
    right = proto.prepare(rect_path(0.5, 0, 1, 1), IDENT)
    r_full, r_left, r_right = (full, 'nonzero'), (left, 'nonzero'), (right, 'nonzero')

    def add(name, W, H, bg, rasters, groups, insts, damage=None):
        damage = [(0, 0, W, H)] if damage is None else damage
        c = clip_frame_case(name, W, H, bg, rasters, groups, insts, damage, rand_bytes(rng, 4 * W * H))
        cases.append(c)
        return c

    # The three cases of R48 at one pixel: f = 255 (passed through),
    # between (isolated and scaled), 0 (nothing). Two overlapping instances
    # with partial alpha, so passing through and isolating differ at f = 255.
    bg = (30, 60, 90, 255)
    a, b = (90, 40, 0, 140), (0, 70, 110, 170)
    for label, clip in (('f255', (2, 0, 0)), ('between', (1, 0, 0)), ('f0', (2, 3, 0))):
        c = add('r48-%s' % label, 1, 1, bg, [r_full, r_left, r_full],
                [(0, 255, clip)], [inst(0, a, 1), inst(0, b, 1)])
        if label == 'f255':
            isolated = proto.over(bg, proto.over(proto.over((0, 0, 0, 0), a), b))
            assert c['expected']['4'] != bytes(isolated).hex(), 'f255 case must tell pass-through from isolation'

    # Example 9.7: the clip covers pixel 0, the left half of pixel 1, not
    # pixel 2. Opacity 255 and 128.
    clip97 = proto.prepare(rect_path(0, 0, 1.5, 1), IDENT)
    full3 = proto.prepare(rect_path(0, 0, 3, 1), IDENT)
    want97 = {255: '7232b2ff9d7dbdffc8c8c8ff', 128: '9d7dbdffb2a2c2ffc8c8c8ff'}
    for op in (255, 128):
        c = add('9.7-opacity-%d' % op, 3, 1, (200, 200, 200, 255), [(full3, 'nonzero'), (clip97, 'nonzero')],
                [(0, op, (1, 0, 0))], [inst(0, (128, 0, 0, 128), 1), inst(0, (0, 0, 128, 128), 1)])
        assert all(v == want97[op] for v in c['expected'].values()), (op, c['expected'])

    # Example 9.8 and its variant.
    white = (255, 255, 255, 255)
    red, blue = (255, 0, 0, 255), (0, 0, 255, 255)
    c = add('9.8-nested', 1, 1, white, [r_full, r_left], [(0, 255, (1, 0, 0)), (1, 200, (1, 0, 0))],
            [inst(0, red, 1), inst(0, blue, 2)])
    assert c['expected']['4'] == 'cd7fb1ff', c['expected']
    c = add('9.8-variant', 1, 1, white, [r_full, r_left], [(0, 255, (0, 0, 0)), (1, 255, (1, 0, 0))],
            [inst(0, red, 1), inst(0, blue, 2)])
    assert c['expected']['4'] == '7f0080ff', c['expected']

    # Example 9.9: one pixel, the clip is its left half.
    for label, r, want in (('same-half', 1, 'ffbfbfff'), ('opposite-half', 2, 'ffbfbfff'),
                           ('full-instance', 0, 'ff7f7fff')):
        c = add('9.9-%s' % label, 1, 1, white, [r_full, r_left, r_right], [(0, 255, (1, 0, 0))],
                [inst(r, red, 1)])
        assert c['expected']['4'] == want, (label, c['expected'])

    # P5: a whole-pixel rectangular clip Q against the frame with Q
    # intersected into every instance's clip rectangle.
    W, H = 11, 9
    q = (2, 1, 8, 7)  # x0, y0, x1, y1
    shapes = [(proto.prepare([('M', (-1.0, 0.5)), ('L', (9.5, 2.25)), ('Q', (6.0, 9.0), (0.5, 8.5)), ('Z',)],
                             IDENT), 'nonzero'),
              (proto.prepare(rect_path(3.25, -1.0, 12.0, 5.5), IDENT), 'evenodd'),
              (proto.prepare(rect_path(q[0], q[1], q[2], q[3]), IDENT), 'nonzero')]
    body = [inst(0, (0, 90, 140, 200), 1, clip=(0, 0, W, H)),
            inst(1, (150, 30, 0, 170), 1, dx=-1, dy=1, opacity=200, clip=(1, -5, 20, 6)),
            inst(0, (20, 20, 20, 90), 1, dx=2, dy=-1, clip=(0, 0, W, H))]

    def isect(r):
        return (max(r[0], q[0]), max(r[1], q[1]), min(r[2], q[2]), min(r[3], q[3]))

    for op in (255, 128):
        prev = rand_bytes(rng, 4 * W * H)
        dmg = [(0, 0, W, H), (3, 2, 5, 4)]
        bg = (250, 240, 200, 255)
        outer = [inst(1, (0, 0, 0, 255), 0, dx=-4, clip=(0, 0, W, H))]
        clipped = clip_frame_case('p5-clip-opacity-%d' % op, W, H, bg, shapes, [(0, op, (2, 0, 0))],
                                  outer + body, dmg, prev)
        rects = clip_frame_case('p5-rects-opacity-%d' % op, W, H, bg, shapes, [(0, op)],
                                outer + [dict(i, clip=isect(i['clip'])) for i in body], dmg, prev)
        assert clipped['expected'] == rects['expected'], op
        cases += [clipped, rects]

    # P6: a group of opacity 255 without a clip against the frame with
    # the group removed: alone, nested inside an isolated group, and
    # around one.
    W, H = 8, 7
    blob = (proto.prepare([('M', (0.3, 0.6)), ('C', (7.5, -2.0), (9.0, 6.0), (2.5, 6.4)), ('Z',)], IDENT),
            'nonzero')
    tri = (proto.prepare([('M', (1.2, 0.2)), ('L', (6.8, 3.1)), ('L', (0.4, 6.6)), ('Z',)], IDENT), 'evenodd')
    rs = [blob, tri]
    cols = [(120, 0, 40, 160), (0, 80, 60, 130), (10, 10, 90, 200), (70, 70, 0, 110)]
    layouts = {
        # name: (groups, instance groups, group to remove)
        'alone': ([(0, 255)], [0, 1, 1, 0], 1),
        'inside-isolated': ([(0, 140), (1, 255)], [1, 2, 2, 1], 2),
        'around-isolated': ([(0, 255), (1, 120)], [1, 2, 2, 1], 1),
    }
    for label, (groups, gs, g) in layouts.items():
        insts = [inst(k % 2, cols[k], gs[k], dx=k - 1, dy=(k * 2) % 3 - 1, opacity=255 - 20 * k)
                 for k in range(4)]
        prev = rand_bytes(rng, 4 * W * H)
        dmg = [(0, 0, W, H)]
        bg = (40, 40, 40, 255)
        with_g = clip_frame_case('p6-%s-group' % label, W, H, bg, rs, groups, insts, dmg, prev)
        ng, ni = remove_group(groups, insts, g)
        without = clip_frame_case('p6-%s-removed' % label, W, H, bg, rs, ng, ni, dmg, prev)
        assert with_g['expected'] == without['expected'], label
        cases += [with_g, without]

    # A clip raster that is also used by an instance, inside the clipped
    # group and outside it, at a different offset.
    W, H = 10, 8
    disc = (proto.prepare(rounded_rect_path(0.5, 0.5, 7.5, 6.5, 3.0), IDENT), 'nonzero')
    bar = (proto.prepare(rect_path(-1.0, 2.25, 11.0, 4.75), IDENT), 'nonzero')
    add('clip-raster-shared', W, H, (255, 255, 255, 255), [disc, bar], [(0, 200, (0, 1, 1))],
        [inst(0, (0, 0, 120, 180), 0, dx=2, dy=0), inst(1, (200, 100, 0, 255), 1),
         inst(0, (0, 120, 0, 140), 1, dx=1, dy=1)])

    # A clipped group whose overlapping, partly transparent instances share
    # the clip's edge: the clip alone supplies the edge, with no seam.
    W, H = 12, 10
    rr = (proto.prepare(rounded_rect_path(1.25, 1.5, 10.5, 8.75, 2.5), IDENT), 'nonzero')
    lhalf = (proto.prepare(rect_path(-1.0, -1.0, 6.5, 11.0), IDENT), 'nonzero')
    rhalf = (proto.prepare(rect_path(5.5, -1.0, 13.0, 11.0), IDENT), 'nonzero')
    stripe = (proto.prepare(rect_path(-1.0, 3.5, 13.0, 6.0), IDENT), 'nonzero')
    for op in (255, 190):
        add('clip-edge-overlap-opacity-%d' % op, W, H, (230, 230, 230, 255), [rr, lhalf, rhalf, stripe],
            [(0, op, (0, 0, 0))],
            [inst(1, (0, 0, 160, 160), 1), inst(2, (140, 0, 0, 180), 1), inst(3, (0, 90, 30, 120), 1)],
            damage=[(0, 0, W, H)] if op == 255 else [(1, 1, 6, 3), (9, 6, 12, 10)])
    return cases


# ------------------------------------------------------------------ output

def write(name, cases, out=OUT):
    body = ',\n'.join(json.dumps(c, sort_keys=True, separators=(',', ':')) for c in cases)
    text = '{"cases":[\n' + body + '\n],"generator":"spinext/spec-check/gen_fixtures.py"}\n'
    with open(os.path.join(out, name), 'w', newline='\n') as f:
        f.write(text)
    return len(cases), len(text)


def main():
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(OUT_CLIP, exist_ok=True)
    prep = gen_prepare()
    raster = gen_raster(prep)
    frames = gen_frames()
    for name, cases in (('prepare.json', prep), ('raster.json', raster), ('frame.json', frames)):
        n, size = write(name, cases)
        print('%s: %d cases, %d bytes' % (name, n, size))
    n, size = write('frame-clip.json', gen_clip_frames(), OUT_CLIP)
    print('fixtures-clip/frame-clip.json: %d cases, %d bytes' % (n, size))


if __name__ == '__main__':
    main()
