# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
import random
import os
import sys
import math
from fractions import Fraction as F
from multiprocessing import Pool

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from proto import *  # noqa

Q = 1024  # off-grid vertex quantum, 1/1024 px
DELTA = F(1, 64)


def q(v, grid):
    if grid:
        return round(v * 32) / 32.0
    return round(v * Q) / float(Q)


def star_poly(rng, grid, convex=False):
    cx = rng.uniform(0, 4)
    cy = rng.uniform(0, 4)
    k = rng.randint(3, 12)
    angs = sorted(rng.uniform(0, 2 * math.pi) for _ in range(k))
    R = rng.uniform(0.3, 7)
    pts = []
    for a in angs:
        r = R if convex else rng.uniform(0.05, 1.0) * R
        pts.append((q(cx + r * math.cos(a), grid), q(cy + r * math.sin(a), grid)))
    if rng.random() < 0.5:
        pts.reverse()
    # remove consecutive duplicates
    out = []
    for p in pts:
        if not out or out[-1] != p:
            out.append(p)
    if len(out) > 1 and out[0] == out[-1]:
        out.pop()
    return out


def random_poly(rng, grid):
    k = rng.randint(3, 10)
    return [(q(rng.uniform(-1, 8), grid), q(rng.uniform(-1, 8), grid)) for _ in range(k)]


def path_of(pts):
    return [('M', pts[0])] + [('L', p) for p in pts[1:]] + [('Z',)]


def edges(pts):
    return [(pts[i], pts[(i + 1) % len(pts)]) for i in range(len(pts))]


def clip_interval(a, b, bx0, by0, bx1, by1):
    """Closed Liang-Barsky. Returns (t0,t1) or None. Fractions."""
    (x0, y0), (x1, y1) = a, b
    dx, dy = x1 - x0, y1 - y0
    t0, t1 = F(0), F(1)
    for p, qv in ((-dx, x0 - bx0), (dx, bx1 - x0), (-dy, y0 - by0), (dy, by1 - y0)):
        if p == 0:
            if qv < 0:
                return None
        else:
            r = F(qv) / p
            if p < 0:
                t0 = max(t0, r)
            else:
                t1 = min(t1, r)
    if t0 > t1:
        return None
    return t0, t1


def meets_open(a, b, bx0, by0, bx1, by1):
    iv = clip_interval(a, b, bx0, by0, bx1, by1)
    if iv is None:
        return False
    m = (iv[0] + iv[1]) / 2
    x = a[0] + (b[0] - a[0]) * m
    y = a[1] + (b[1] - a[1]) * m
    return bx0 < x < bx1 and by0 < y < by1


def winding_at(pts, px, py):
    w = 0
    for (x0, y0), (x1, y1) in edges(pts):
        if y0 <= py < y1 or y1 <= py < y0:
            xc = x0 + (x1 - x0) * (py - y0) / (y1 - y0)
            if xc < px:
                w += 1 if y1 > y0 else -1
    return w


def clip_area(pts, x0, y0, x1, y1):
    poly = pts
    for axis, val, keep_ge in ((0, x0, True), (0, x1, False), (1, y0, True), (1, y1, False)):
        out = []
        n = len(poly)
        if n == 0:
            break
        for i in range(n):
            P = poly[i]
            Qp = poly[(i + 1) % n]
            pin = (P[axis] >= val) if keep_ge else (P[axis] <= val)
            qin = (Qp[axis] >= val) if keep_ge else (Qp[axis] <= val)
            if pin:
                out.append(P)
            if pin != qin:
                t = (val - P[axis]) / (Qp[axis] - P[axis])
                out.append((P[0] + (Qp[0] - P[0]) * t, P[1] + (Qp[1] - P[1]) * t))
        poly = out
    s = F(0)
    n = len(poly)
    for i in range(n):
        a, b = poly[i], poly[(i + 1) % n]
        s += a[0] * b[1] - b[0] * a[1]
    return s / 2


def bbox_px(pts, pad=1):
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    return (math.floor(min(xs)) - pad, math.floor(min(ys)) - pad,
            math.floor(max(xs)) + 1 + pad, math.floor(max(ys)) + 1 + pad)


def ongrid(p):
    return (p[0] * 32).is_integer() and (p[1] * 32).is_integer()


def check_poly(args):
    seed, kind = args
    rng = random.Random(seed)
    grid = rng.random() < 0.3
    res = {'interior': 0, 'exterior': 0, 'max_err': 0.0, 'max_ratio': 0.0,
           'err_pixels': 0, 'worst': None, 'grid_max_err': 0.0, 'ok': True, 'msgs': []}
    if kind == 'simple':
        pts = star_poly(rng, grid)
    else:
        pts = random_poly(rng, grid)
    if len(pts) < 3:
        return res
    segs = prepare(path_of(pts))
    rv = raster_value(segs)
    fpts = [(F(x), F(y)) for x, y in pts]
    bx0, by0, bx1, by1 = bbox_px(pts, 2)
    rules = ['nonzero', 'evenodd']
    covs = {r: coverage(rv, r, bx0, bx1, by0, by1)[0] for r in rules}
    # outside the box, everything must be zero: check a margin column / row
    fedges = edges(fpts)
    for j in range(by0, by1):
        for i in range(bx0, bx1):
            # far test: original path does not meet open square expanded by delta
            near = any(meets_open(a, b, i - DELTA, j - DELTA, i + 1 + DELTA, j + 1 + DELTA)
                       for a, b in fedges)
            if not near:
                w = winding_at(fpts, F(2 * i + 1, 2), F(2 * j + 1, 2))
                for r in rules:
                    inside = (w != 0) if r == 'nonzero' else (w % 2 != 0)
                    want = 255 if inside else 0
                    got = covs[r][(i, j)]
                    if got != want:
                        res['ok'] = False
                        res['msgs'].append(('far', seed, i, j, r, got, want))
                    if inside:
                        res['interior'] += 1
                    else:
                        res['exterior'] += 1
            if kind != 'simple':
                continue
            # bound check for simple polygons
            nc = 0
            for (xa, ya), (xb, yb) in segs:
                if ya == yb:
                    continue
                if clip_interval((xa, ya), (xb, yb), 32 * i, 32 * j, 32 * i + 32, 32 * j + 32):
                    nc += 1
            nv = 0
            e2 = F(1, 32)
            for (a, b), (fa, fb) in zip(edges(pts), fedges):
                if ongrid(a) and ongrid(b):
                    continue
                if clip_interval(fa, fb, i - e2, j - e2, i + 1 + e2, j + 1 + e2):
                    nv += 1
            if nc == 0 and nv == 0 and not near:
                continue
            A = abs(clip_area(fpts, i, j, i + 1, j + 1))
            got = covs['nonzero'][(i, j)]
            err = abs(got - 255 * A)
            bound = F(1, 2) + 255 * (nc * F(129, 8192) + nv * F(137, 4096))
            ferr = float(err)
            res['err_pixels'] += 1
            if ferr > res['max_err']:
                res['max_err'] = ferr
                res['worst'] = (seed, i, j, nc, nv, ferr, float(bound))
            if grid:
                res['grid_max_err'] = max(res['grid_max_err'], ferr)
            ratio = float(err / bound)
            res['max_ratio'] = max(res['max_ratio'], ratio)
            if err > bound:
                res['ok'] = False
                res['msgs'].append(('bound', seed, i, j, nc, nv, ferr, float(bound)))
            # even-odd agrees with nonzero for a simple polygon
            if covs['evenodd'][(i, j)] != got:
                res['ok'] = False
                res['msgs'].append(('eo', seed, i, j))
    return res


def check_structural(seed):
    rng = random.Random(seed)
    grid = rng.random() < 0.3
    out = {'ok': True, 'msgs': [], 'shared': 0, 'shared_pixels': 0, 'trans': 0, 'shuffle': 0,
           'cov_sum_maxdiff': 0}
    # shared edge
    pts = star_poly(rng, grid, convex=True)
    if len(pts) >= 4:
        m = rng.randint(2, len(pts) - 2)
        A = pts[:m + 1]
        B = pts[m:] + [pts[0]]
        rA = raster_value(prepare(path_of(A)))
        rB = raster_value(prepare(path_of(B)))
        rU = raster_value(prepare(path_of(pts)))
        s = {}
        for d in (rA, rB):
            for k, (c, a) in d.items():
                cc, aa = s.get(k, (0, 0))
                s[k] = (cc + c, aa + a)
        s = {k: v for k, v in s.items() if v != (0, 0)}
        if s != rU:
            out['ok'] = False
            out['msgs'].append(('shared', seed))
        bx0, by0, bx1, by1 = bbox_px(pts, 1)
        for r in ('nonzero', 'evenodd'):
            ca, va = coverage(rA, r, bx0, bx1, by0, by1)
            cb, vb = coverage(rB, r, bx0, bx1, by0, by1)
            cu, vu = coverage(rU, r, bx0, bx1, by0, by1)
            for k in cu:
                if va[k] + vb[k] != vu[k]:
                    out['ok'] = False
                    out['msgs'].append(('sharedV', seed, k))
                out['cov_sum_maxdiff'] = max(out['cov_sum_maxdiff'], abs(ca[k] + cb[k] - cu[k]))
                out['shared_pixels'] += 1
        out['shared'] += 1
    # translation and shuffle on a random polygon
    pts = random_poly(rng, grid) if rng.random() < 0.5 else star_poly(rng, grid)
    if len(pts) >= 3:
        segs = prepare(path_of(pts))
        rv = raster_value(segs)
        dx, dy = rng.randint(-40, 40), rng.randint(-40, 40)
        moved = [((a[0] + 32 * dx, a[1] + 32 * dy), (b[0] + 32 * dx, b[1] + 32 * dy)) for a, b in segs]
        rm = raster_value(moved)
        want = {(k[0] + dx, k[1] + dy): v for k, v in rv.items()}
        if rm != want:
            out['ok'] = False
            out['msgs'].append(('trans', seed))
        # translation of the input path in f64 (exact here) as well
        tp = [(x + dx, y + dy) for x, y in pts]
        if prepare(path_of(tp)) != moved:
            out['ok'] = False
            out['msgs'].append(('trans-prep', seed))
        out['trans'] += 1
        sh = list(segs)
        rng.shuffle(sh)
        if raster_value(sh) != rv:
            out['ok'] = False
            out['msgs'].append(('shuffle', seed))
        out['shuffle'] += 1
    return out


if __name__ == '__main__':
    N = int(sys.argv[1]) if len(sys.argv) > 1 else 3000
    # div255 exhaustive
    for v in range(0, 255 * 255 + 1):
        r = div255(v)
        assert abs(F(v, 255) - r) < F(1, 2), v
    print('div255: exact rounding for all v in [0, 65025]')
    # R48 factor, exhaustive over clip coverage c and group opacity o
    for c in range(256):
        for o in range(256):
            f = div255(c * o)
            assert (f == 255) == (c == 255 and o == 255), (c, o)
            if c == 0 or o == 0:
                assert f == 0, (c, o)
    print('R48 factor div255(c*o): 255 iff c = o = 255, 0 if c = 0 or o = 0, all 65536 pairs')
    with Pool() as pool:
        simple = pool.map(check_poly, [(s, 'simple') for s in range(N)], chunksize=20)
        rnd = pool.map(check_poly, [(100000 + s, 'random') for s in range(N)], chunksize=20)
        st = pool.map(check_structural, range(200000, 200000 + N))
    allres = simple + rnd
    bad = [m for r in allres + st for m in r['msgs']]
    print('simple polygons', len(simple), 'random polygons', len(rnd))
    print('interior/exterior pixel checks:',
          sum(r['interior'] for r in allres), 'interior,',
          sum(r['exterior'] for r in allres), 'exterior (x2 rules counted separately)')
    print('bound checks (pixels):', sum(r['err_pixels'] for r in simple))
    print('max coverage error (levels):', max(r['max_err'] for r in simple))
    w = max(simple, key=lambda r: r['max_err'])['worst']
    print('worst (seed,i,j,nc,nv,err,bound):', w)
    print('max error on grid-vertex polygons:', max(r['grid_max_err'] for r in simple))
    print('max err/bound ratio:', max(r['max_ratio'] for r in simple))
    print('shared-edge cases:', sum(r['shared'] for r in st), 'pixels',
          sum(r['shared_pixels'] for r in st),
          'max |covA+covB-covU|:', max(r['cov_sum_maxdiff'] for r in st))
    print('translation cases:', sum(r['trans'] for r in st), 'shuffle cases:', sum(r['shuffle'] for r in st))
    print('failures:', len(bad))
    for m in bad[:20]:
        print('  ', m)
