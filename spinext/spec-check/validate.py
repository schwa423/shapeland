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
import gen_fixtures as gen  # noqa: E402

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


# ---------------------------------------------------------------- rule I
#
# The checks of R24 to R36 against proto.py: the rule's integers against
# rationals, and the checks of design/023 ("Checks") that concern the rule.
# They are seeded and do not depend on the number of cases on the command
# line. Areas are doubled square subpixels, 2048 to a pixel, as in R25.

COORD = 1 << 20


def left_exact(lo, hi, h, c):
    """Twice the area left of x = c and right of a straight line that spans
    x = lo..hi over a height h: rational lo and hi, no rounding."""
    if c <= lo:
        return F(0)
    if c >= hi:
        return F(h) * (2 * c - lo - hi)
    return h * (c - lo) ** 2 / F(hi - lo)


def left_by_clipping(b, c):
    """The same for a band piece, from the area of a clipped polygon."""
    far = max(b.xr, c) + 1
    poly = [(F(x), F(y)) for x, y in ((b.xa, b.ya), (far, b.ya), (far, b.yb), (b.xb, b.yb))]
    return 2 * clip_area(poly, F(b.xl), F(b.ya), F(c), F(b.yb)) if c > b.xl else F(0)


def exact_x(seg, y):
    (x0, y0), (x1, y1) = seg
    return x0 + F((x1 - x0) * (y - y0), y1 - y0)


def pair_of(b, i, q):
    """R26's pair at any pixel i, with T from rationals."""
    t = math.floor(left_by_clipping(b, 32 * i + 32)) - math.floor(left_by_clipping(b, 32 * i))
    return (b.s * b.h if i == q else 0), (-b.s * t if i < q else b.s * (64 * b.h - t))


def check_band(seg, b, rng, res):
    """One band piece: the ends, K at column lines, q, T and the pairs."""
    # Ends: the exact crossing rounded half up; a segment's end is exact.
    for x, y in ((b.xa, b.ya), (b.xb, b.yb)):
        e = exact_x(seg, y)
        assert x == math.floor(e + F(1, 2)), ('end', seg, y, x, e)
        res['ends'] += 1
        res['ties'] += e.denominator == 2
    assert 1 <= b.h <= 32 and 32 * b.row <= b.ya < b.yb <= 32 * b.row + 32
    assert (b.xl, b.xr, b.w) == (min(b.xa, b.xb), max(b.xa, b.xb), abs(b.xa - b.xb))
    p, r = math.floor(F(b.xl, 32)), math.ceil(F(b.xr, 32))
    full = 64 * b.h

    # q, by the unrounded form of its inequality.
    if math.floor(left_by_clipping(b, 32 * p + 32)) != 0:
        q = p
        assert b.h * (64 * (32 * (p + 1) - b.xl) + 1024) >= b.w, ('holds at p + 1', seg, b)
    else:
        q = max(p + 1, math.ceil((F(b.w, b.h) - 1024) / 2048 + F(b.xl, 32)))
        assert q <= r - 1, ('q below r', seg, b)
    assert cover_column(b) == q, ('q', seg, b, q)

    # The pairs, over every column that has one.
    pairs = contributions(b)
    assert 1 <= len(pairs) <= max(1, r - p), ('count', seg, b)
    assert all(p <= i <= max(p, r - 1) for i, _, _ in pairs)
    assert [(i, c) for i, c, _ in pairs if c != 0] == [(q, b.s * b.h)]
    at = {i: (c, a) for i, c, a in pairs}
    acc = total = 0
    for i in range(p, max(r, p + 1)):
        c, a = at.get(i, (0, 0))
        acc += c
        t = b.s * (64 * acc - a)  # the band piece's share of V, unsigned
        assert (t in (0, 1)) if i < q else (1 <= t <= full), ('T', seg, b, i, t)
        assert abs(a) <= (1 if i < q else 2047) and abs(c) <= 32, ('range', seg, b, i)
        total += t
        res['contributions'] += (c, a) != (0, 0)
        res['area'] = max(res['area'], abs(a))
    assert total == b.h * b.w + 2 * b.h * (32 * max(r, p + 1) - b.xr), ('sum of T', seg, b)

    # K at column lines: every one of a short band piece, a sample of a long.
    if r - p <= 12:
        cols = range(p - 1, r + 3)
    else:
        cols = {p - 1, p, p + 1, p + 2, q - 1, q, q + 1, q + 2, r - 2, r - 1, r, r + 1, r + 2}
        cols |= {rng.randrange(p, r + 1) for _ in range(8)}
    for i in cols:
        c = 32 * i
        e, k = left_by_clipping(b, c), area_left(b, c)
        assert e == left_exact(b.xl, b.xr, b.h, c), ('two exact areas', seg, b, c)
        assert k == math.floor(e) and 0 <= e - k < 1, ('K', seg, b, c, k, e)
        assert b.xl < c < b.xr or e == k, ('exact where not crossed', seg, b, c)
        assert k <= (1 << 26) + (1 << 12) or i > r + 1
        assert pair_of(b, i, q) == at.get(i, (0, 0)), ('pair', seg, b, i)
        # Step 4 of R36's derivation: against the segment itself.
        lo, hi = sorted((exact_x(seg, b.ya), exact_x(seg, b.yb)))
        d = abs(pixel_share(b, i) - left_exact(lo, hi, b.h, c + 32) + left_exact(lo, hi, b.h, c))
        assert d <= 32, ('crossing rounding', seg, b, i, d)
        assert lo < c + 32 and hi > c or d == 0, ('segment outside the open square', seg, b, i, d)
        res['share_error'] = max(res['share_error'], d)
        res['lines'] += 1


def check_segment(seg, rng, res):
    (x0, y0), (x1, y1) = seg
    bands = band_pieces(seg)
    if y0 == y1:
        assert not bands
        return
    # The band pieces cover the segment's height, one a row, and share ends.
    assert [b.row for b in bands] == list(range(min(y0, y1) // 32, (max(y0, y1) - 1) // 32 + 1))
    assert (bands[0].xa, bands[0].ya) == min((x0, y0), (x1, y1), key=lambda v: v[1])
    assert (bands[-1].xb, bands[-1].yb) == max((x0, y0), (x1, y1), key=lambda v: v[1])
    assert all((a.xb, a.yb) == (b.xa, b.ya) for a, b in zip(bands, bands[1:]))
    assert all(b.s == (1 if y1 > y0 else -1) for b in bands)
    if len(bands) > 40:  # a tall segment: its ends and a sample
        bands = bands[:3] + rng.sample(bands[3:-3], 20) + bands[-3:]
    for b in bands:
        check_band(seg, b, rng, res)
    res['bands'] += len(bands)
    res['segments'] += 1


def new_counts():
    return {k: 0 for k in ('segments', 'bands', 'ends', 'ties', 'lines', 'contributions', 'area', 'share_error')}


def merge_counts(rs):
    out = new_counts()
    for r in rs:
        for k, v in r.items():
            out[k] = max(out[k], v) if k in ('area', 'share_error') else out[k] + v
    return out


def extreme_segments():
    """Segments between points at the limits of R7 and next to the origin."""
    m = COORD
    pts = [(x, y) for x in (-m, -m + 1, -1, 0, 1, m - 1, m) for y in (-m, -33, -1, 0, 1, 31, 32, m)]
    out = [(a, b) for a in pts for b in pts if a[1] != b[1]]
    for h in (1, 2, 3, 31, 32):
        for y in (-m, -32, 0, m - 32):
            out += [((-m, y), (m, y + h)), ((m, y), (-m, y + h)), ((-m, y + h), (m, y))]
    return out


def check_extremes(k):
    """Part k of 16 of the extreme segments."""
    rng, res = random.Random(400000 + k), new_counts()
    for seg in extreme_segments()[k::16]:
        check_segment(seg, rng, res)
    return res


def check_integers(seed):
    """Random segments: short ones on either side of zero, moderate ones,
    and ones made to have ties (dx * k / dy a half) at row lines."""
    rng, res = random.Random(seed), new_counts()
    for n in range(100):
        kind = n % 4
        size = rng.choice((40, 200, 1500))
        x0, y0 = rng.randint(-size, size), rng.randint(-size, size)
        if kind == 0:
            seg = ((x0, y0), (rng.randint(-size, size), rng.randint(-size, size)))
        elif kind == 1:  # dy = 2 * k with k odd, y0 on a row line's odd multiple: ties
            k = 2 * rng.randint(0, 6) + 1
            y0 = 32 * rng.randint(-20, 20)
            seg = ((x0, y0), (x0 + rng.choice((-1, 1)) * (2 * rng.randint(0, 400) + 1) * k, y0 + 64 * k))
        elif kind == 2:  # about one band high and wide
            seg = ((x0, y0), (x0 + rng.randint(-5000, 5000), y0 + rng.randint(-40, 40)))
        else:  # far from the origin
            fx, fy = (rng.choice((-1, 1)) * rng.randint(COORD - 9000, COORD) for _ in range(2))
            seg = ((fx, fy), (min(COORD, max(-COORD, fx + x0)), min(COORD, max(-COORD, fy + y0))))
        if rng.random() < 0.5:
            seg = (seg[1], seg[0])
        check_segment(seg, rng, res)
    return res


def check_thresholds(seed):
    """Flat segments one band high whose w is at, just below or just above
    the largest for which R26's inequality holds at some column line."""
    rng, res = random.Random(seed), new_counts()
    for _ in range(20):
        h, x0, row = rng.randint(1, 32), rng.randint(-5000, 5000), rng.randint(-9, 9)
        i = x0 // 32 + 1 + rng.choice((0, 1, 1, 2, 3, rng.randint(4, 20)))
        w = h * (64 * (32 * i - x0) + 1024) + rng.choice((-1, 0, 1, h - 1, h))
        y0 = 32 * row + rng.randint(0, 32 - h)
        ends = [(x0, y0), (x0 + w, y0 + h)] if rng.random() < 0.5 else [(x0 + w, y0), (x0, y0 + h)]
        check_segment(tuple(ends), rng, res)
    return res


def check_long(seed):
    """Segments up to 2^21 wide and 1 to 100 high, or long and steep."""
    rng, res = random.Random(seed), new_counts()
    for _ in range(10):
        if rng.random() < 0.5:
            w = min(2 * COORD, int(2 ** rng.uniform(5, 21.01)))
            h = rng.randint(1, 100)
        else:
            h = int(2 ** rng.uniform(5, 17))
            w = rng.randint(0, max(1, h // rng.choice((1, 2, 8, 100))))
        x0, y0 = rng.randint(-COORD, COORD - w), rng.randint(-COORD, COORD - h)
        ends = [(x0, y0), (x0 + w, y0 + h)]
        if rng.random() < 0.5:
            ends = [(x0 + w, y0), (x0, y0 + h)]
        if rng.random() < 0.5:
            ends.reverse()
        check_segment(tuple(ends), rng, res)
    return res


def check_crossing_rounding():
    """Step 4 of R36's derivation at h = 32, w <= 64: both ends off by half
    a subpixel to the same side, every xl mod 32 and pixel."""
    worst, n = F(0), 0
    for w in range(65):
        for xl in range(32):
            b = Band(0, 1, 32, xl, 0, xl + w, 32, xl, xl + w, w)
            for side in (F(-1, 2), F(1, 2)):
                lo, hi = xl + side, xl + w + side
                for i in range(-1, 4):
                    e = left_exact(lo, hi, 32, 32 * i + 32) - left_exact(lo, hi, 32, 32 * i)
                    worst = max(worst, abs(pixel_share(b, i) - e))
                    n += 1
    assert worst <= 32, worst
    return n, worst


# The rule that rule I replaces: a segment is cut at row lines and at column
# lines, and each piece contributes to the one pixel it lies in.

def cut_value(segs):
    rv = {}
    for (x0, y0), (x1, y1) in segs:
        if y0 == y1:
            continue
        dx, dy = x1 - x0, y1 - y0
        cuts = {F(0): (x0, y0), F(1): (x1, y1)}
        for Y in range((min(y0, y1) // 32 + 1) * 32, max(y0, y1), 32):
            cuts[F(Y - y0, dy)] = (rhu(x0 * (y1 - Y) + x1 * (Y - y0), dy), Y)
        for X in range((min(x0, x1) // 32 + 1) * 32, max(x0, x1), 32):
            cuts[F(X - x0, dx)] = (X, rhu(y0 * (x1 - X) + y1 * (X - x0), dx))
        pts = [cuts[t] for t in sorted(cuts)]
        for (xa, ya), (xb, yb) in zip(pts, pts[1:]):
            if ya == yb:
                continue
            i, j = (xa + xb) // 64, (ya + yb) // 64
            c, a = rv.get((i, j), (0, 0))
            rv[(i, j)] = (c + yb - ya, a + (yb - ya) * (xa + xb - 64 * i))
    return {k: v for k, v in rv.items() if v != (0, 0)}


def check_unchanged(seed):
    """Vertical segments, rectangles and segments that cross no column line:
    the raster value of the rule replaced."""
    rng = random.Random(seed)
    span = 700
    for _ in range(200):
        x = rng.choice((32 * rng.randint(-20, 20), rng.randint(-span, span)))
        seg = ((x, rng.randint(-span, span)), (x, rng.randint(-span, span)))
        assert raster_value([seg]) == cut_value([seg]), ('vertical', seg)
    for _ in range(30):
        x0, x1, y0, y1 = (rng.randint(-span, span) for _ in range(4))
        v = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        segs = list(zip(v, v[1:] + v[:1]))
        assert raster_value(segs) == cut_value(segs), ('rectangle', v)
    for _ in range(2000):
        i = rng.randint(-20, 20)
        seg = tuple((32 * i + rng.randint(0, 32), rng.randint(-150, 150)) for _ in range(2))
        assert raster_value([seg]) == cut_value([seg]), ('in one column', seg)
    return 200, 30, 2000


def exact_pixels(segs, bx0, by0, bx1, by1):
    """For each pixel of a box: 2048 times the integral of the winding
    number of the segments themselves (rational), how many segments that
    are not horizontal meet its open square, and how many horizontal ones
    do."""
    out = {(i, j): [F(0), 0, 0] for j in range(by0, by1) for i in range(bx0, bx1)}
    for seg in segs:
        ya, yb = sorted((seg[0][1], seg[1][1]))
        if ya == yb:
            lo, hi = sorted((seg[0][0], seg[1][0]))
            if ya % 32 != 0:
                for i in range(bx0, bx1):
                    out[(i, ya // 32)][2] += lo < 32 * i + 32 and hi > 32 * i
            continue
        s = 1 if seg[1][1] > seg[0][1] else -1
        for j in range(by0, by1):
            lo_y, hi_y = max(ya, 32 * j), min(yb, 32 * j + 32)
            if lo_y >= hi_y:
                continue
            lo, hi = sorted((exact_x(seg, lo_y), exact_x(seg, hi_y)))
            left = left_exact(lo, hi, hi_y - lo_y, 32 * bx0)
            for i in range(bx0, bx1):
                right = left_exact(lo, hi, hi_y - lo_y, 32 * i + 32)
                cell = out[(i, j)]
                cell[0] += s * (right - left)
                cell[1] += lo < 32 * i + 32 and hi > 32 * i
                left = right
    return out


def add_values(*values):
    out = {}
    for rv in values:
        for k, (c, a) in rv.items():
            cc, aa = out.get(k, (0, 0))
            out[k] = (cc + c, aa + a)
    return {k: v for k, v in out.items() if v != (0, 0)}


def check_fill(seed):
    """One closed polygon of 3 to 7 vertices on the grid: P1 to P4, R31 and
    R35, and step 4 of R36's derivation summed over its segments. Returns
    the pixels, those that no sloped or vertical segment enters (V is then
    the exact integral), those that no segment at all enters (R35: the
    winding number is then constant in the pixel), those of them with a
    winding number other than 0, and the largest error of V."""
    rng = random.Random(seed)
    side = rng.randint(40, 640)
    ox, oy = rng.randint(-700, 700), rng.randint(-700, 700)
    v = [(ox + rng.randint(0, side), oy + rng.randint(0, side)) for _ in range(rng.randint(3, 7))]
    segs = [(a, b) for a, b in zip(v, v[1:] + v[:1]) if a != b]
    rv = raster_value(segs)
    if not segs:
        return 0, 0, 0, 0, 0

    shuffled = rng.sample(segs, len(segs))
    assert raster_value(shuffled) == rv, ('P1', seed)
    dx, dy = rng.randint(-50, 49), rng.randint(-50, 49)
    moved = [tuple((x + 32 * dx, y + 32 * dy) for x, y in seg) for seg in segs]
    assert raster_value(moved) == {(i + dx, j + dy): p for (i, j), p in rv.items()}, ('P2', seed)
    for a, b in segs:
        assert raster_value([(b, a)]) == {k: (-c, -t) for k, (c, t) in raster_value([(a, b)]).items()}, ('P4', seed)
    k = rng.randrange(2, len(v))  # the chord v[0] v[k - 1]
    one, two = v[:k], v[k - 1:] + v[:1]
    halves = [raster_value(list(zip(part, part[1:] + part[:1]))) for part in (one, two)]
    assert add_values(*halves) == rv, ('chord', seed)
    sums = {}
    for (i, j), (c, _) in rv.items():
        sums[j] = sums.get(j, 0) + c
    assert not any(sums.values()), ('P3', seed)

    box = (min(x for x, _ in v) // 32 - 1, min(y for _, y in v) // 32 - 1,
           max(x for x, _ in v) // 32 + 2, max(y for _, y in v) // 32 + 2)
    exact = exact_pixels(segs, *box)
    vs = coverage(rv, 'nonzero', box[0], box[2], box[1], box[3])
    odd = coverage(rv, 'evenodd', box[0], box[2], box[1], box[3])[0]
    # R31's integral, of the band pieces.
    bands = {}
    for seg in segs:
        for b in band_pieces(seg):
            bands.setdefault(b.row, []).append(b)
    fv = [(F(x, 32), F(y, 32)) for x, y in v]
    integral_exact, clean, inside, worst = 0, 0, 0, F(0)
    for (i, j), (e, entered, flat) in exact.items():
        V = vs[1][(i, j)]
        L, R = 32 * i, 32 * i + 32
        mine = [b for b in bands.get(j, []) if b.xl < R]
        integral = sum(b.s * (left_exact(b.xl, b.xr, b.h, R) - left_exact(b.xl, b.xr, b.h, L)) for b in mine)
        crossing = sum(b.xl < L < b.xr or b.xl < R < b.xr for b in mine)
        assert abs(V - integral) < crossing if crossing else V == integral, ('R31', seed, i, j)
        assert abs(V - e) <= 32 * entered, ('step 4', seed, i, j, V, e, entered)
        worst = max(worst, abs(V - e))
        integral_exact += entered == 0
        if entered == 0 and flat == 0:
            clean += 1
            w = winding_at(fv, F(2 * i + 1, 2), F(2 * j + 1, 2))
            inside += w != 0
            assert V == 2048 * w, ('R35', seed, i, j, V, w)
            assert vs[0][(i, j)] == (255 if w else 0) and odd[(i, j)] == (255 if w % 2 else 0)
        if (i + j) % 16 == 0:  # the counts and the integral once more, from the vertices
            met = [a[1] == b[1] for a, b in edges(fv) if a != b and meets_open(a, b, i, j, i + 1, j + 1)]
            assert (met.count(False), met.count(True)) == (entered, flat), ('open square', seed, i, j)
            assert e == -2048 * clip_area(fv, i, j, i + 1, j + 1), ('integral', seed, i, j)
    return len(exact), integral_exact, clean, inside, worst


def check_rule(pool):
    r = merge_counts(pool.imap_unordered(check_extremes, range(16)))
    print('rule integers against rationals, segments at the limits: %(segments)d segments, %(bands)d band '
          'pieces, %(ties)d ties, %(lines)d column lines, largest |area| %(area)d' % r)
    r = merge_counts(pool.imap_unordered(check_integers, range(410000, 410150), chunksize=2))
    print('rule integers against rationals, random: %(segments)d segments, %(bands)d band pieces, %(ends)d ends '
          'of which %(ties)d ties, %(lines)d column lines, largest |area| %(area)d' % r)
    print('  largest error of a segment in a pixel, of 2048 (R36 step 4: at most 32):', float(r['share_error']))
    r = merge_counts(pool.imap_unordered(check_thresholds, range(415000, 415100), chunksize=2))
    print('segments at the threshold of q: %(segments)d segments, %(contributions)d contributions' % r)
    r = merge_counts(pool.imap_unordered(check_long, range(420000, 420400), chunksize=2))
    print('long segments: %(segments)d segments, %(contributions)d contributions, largest |area| %(area)d' % r)
    n, worst = check_crossing_rounding()
    print('R36 step 4 at h = 32, w <= 64: cases', n, 'largest', float(worst))
    r = pool.map(check_unchanged, range(430000, 430100), chunksize=2)
    print('as under the rule replaced: %d vertical segments, %d rectangles, %d segments in one column'
          % tuple(sum(c) for c in zip(*r)))
    r = pool.map(check_fill, range(440000, 446000), chunksize=20)
    pixels, integral_exact, clean, inside = (sum(c) for c in list(zip(*r))[:4])
    print('closed polygons (P1 to P4, R31, R35): %d polygons, %d pixels; V is the exact integral in %d that no '
          'sloped or vertical segment enters' % (len(r), pixels, integral_exact))
    print('  R35 in %d that no segment enters, %d of them with a winding number other than 0; largest error of V: %s'
          % (clean, inside, float(max(c[4] for c in r))))


# ---------------------------------------------------------------- images
#
# The checks of design/024's Appendix B on R49, R50, R38 and P7 to P9,
# against proto.py. They are seeded and do not depend on the number of
# cases on the command line. The draws of random_images and of
# check_weights, in this order from Random(24), are those of Appendix B's
# own program, so the two counts that depend on the draws match by
# construction; both checks run again from a second seed.

def rand_premul(rng):
    k = rng.random()
    a = 255 if k < 0.2 else 0 if k < 0.3 else rng.randrange(256)
    return tuple(rng.choice([0, a, rng.randrange(a + 1)]) for _ in range(3)) + (a,)


def rand_image(rng, w, h, kind):
    if kind == 'color':
        data = bytes(b for _ in range(w * h) for b in rand_premul(rng))
    else:
        data = bytes(rng.choice([0, 255, rng.randrange(256)]) for _ in range(w * h))
    return make_image(w, h, kind, data=data)


def make_paint(source, origin, m):
    return {'instance': 0, 'image': 0, 'source': source, 'origin': origin, 'm': m}


def random_images(rng):
    """Whole images of 1 to 5 by 1 to 4 texels, and the pixels to look at:
    the footprint and S + 2 pixels around it, sampled above m = 4."""
    out = []
    for m in range(9):
        S = 1 << m
        for trial in range(60 if m <= 4 else 12):
            w, h = rng.randrange(1, 6), rng.randrange(1, 5)
            im = rand_image(rng, w, h, 'color' if trial % 3 else 'coverage')
            ax, ay = rng.randrange(-50, 50), rng.randrange(-50, 50)
            xs = range(ax - S - 2, ax + S * w + S + 2)
            ys = range(ay - S - 2, ay + S * h + S + 2)
            if m > 4:
                xs = sorted(rng.sample(xs, min(len(xs), 70)))
                ys = sorted(rng.sample(ys, min(len(ys), 50)))
            out.append((im, make_paint((0, 0, w, h), (ax, ay), m), list(xs), list(ys)))
    return out


def edge(k, n):
    return 0 if k < 0 else n - 1 if k >= n else k


def round_up(v):
    """The integer nearest to a rational, ties up."""
    return math.floor(v + F(1, 2))


def bilinear_axis(k, origin, S, lo, n):
    """The two texel indices next to pixel k's centre and the second's
    weight, in texel units: texel u's centre is at u + 1/2."""
    pos = F(2 * (k - origin) + 1, 2 * S) - F(1, 2)
    u = math.floor(pos)
    return lo + edge(u, n), lo + edge(u + 1, n), pos - u


def wide_axis(k, origin, m, lo, n, bits=12):
    """The same in binary fractions of a texel, as a rule for any scale
    would have it."""
    pos = (2 * (k - origin) + 1 - (1 << m)) << (bits - m - 1)
    u = pos >> bits
    return lo + edge(u, n), lo + edge(u + 1, n), pos & ((1 << bits) - 1)


def check_image(args):
    im, p, xs, ys = args
    S, m, (ax, ay) = 1 << p['m'], p['m'], p['origin']
    w, h, t = im['W'], im['H'], im['texels']
    one, half = 1 << 12, 1 << 23
    ex = {x: bilinear_axis(x, ax, S, 0, w) for x in xs}
    ey = {y: bilinear_axis(y, ay, S, 0, h) for y in ys}
    wx = {x: wide_axis(x, ax, m, 0, w) for x in xs}
    wy = {y: wide_axis(y, ay, m, 0, h) for y in ys}
    for y in ys:
        v0, v1, fy = ey[y]
        wv0, wv1, gy = wy[y]
        for x in xs:
            got = filter_paint(p, im, x, y)
            u0, u1, fx = ex[x]
            c = zip(t[v0 * w + u0], t[v0 * w + u1], t[v1 * w + u0], t[v1 * w + u1])
            want = tuple(round_up((1 - fy) * ((1 - fx) * a + fx * b) + fy * ((1 - fx) * d + fx * e))
                         for a, b, d, e in c)
            assert got == want, ('R50 against rationals', p, x, y, got, want)
            u0, u1, gx = wx[x]
            c = zip(t[wv0 * w + u0], t[wv0 * w + u1], t[wv1 * w + u0], t[wv1 * w + u1])
            wide = tuple(((one - gx) * (one - gy) * a + gx * (one - gy) * b + (one - gx) * gy * d
                          + gx * gy * e + half) >> 24 for a, b, d, e in c)
            assert got == wide, ('R50 against 12 fraction bits', p, x, y, got, wide)
            if im['kind'] == 'color':
                assert max(got) == got[3], ('premultiplied', p, x, y, got)
                assert paint_value(p, im, x, y) == got
            if m == 0 and 0 <= x - ax < w and 0 <= y - ay < h:
                assert got == t[(y - ay) * w + x - ax], ('P7', p, x, y)
    return len(xs) * len(ys)


def check_weights(rng):
    """Every pair of weights up to m = 5, sampled above; texels 0, 255 and
    mixed. Returns the cases and the largest numerator."""
    n = top = 0
    for m in range(9):
        S = 1 << m
        D = 2 * S
        if m <= 5:
            ws = range(D)
        else:
            ws = sorted({1, 3, D - 1, D - 3, S - 1, S + 1} | {rng.randrange(D) | 1 for _ in range(40)})
        for wx in ws:
            for wy in ws:
                if m >= 1 and (wx % 2 == 0 or wy % 2 == 0):
                    continue  # R50 gives odd weights above m = 0
                mixed = tuple(rng.randrange(256) for _ in range(4))
                for t in ((255,) * 4, (0,) * 4, (255, 0, 0, 255), (0, 255, 255, 0), mixed):
                    num = weigh(S, wx, wy, *t)
                    fx, fy = F(wx, D), F(wy, D)
                    exact = (1 - fy) * ((1 - fx) * t[0] + fx * t[1]) + fy * ((1 - fx) * t[2] + fx * t[3])
                    assert num < 1 << 32 and num // (4 * S * S) == round_up(exact), (m, wx, wy, t)
                    if len(set(t)) == 1:
                        assert num // (4 * S * S) == t[0]
                    top = max(top, num)
                    n += 1
    return n, top


def check_tent(seed):
    """R50 as a sum over all texels of an edge-extended source rectangle,
    each with the weight max(0, 1 - distance) on each axis; source
    rectangles inside the image, origins to 2^20."""
    rng = random.Random(seed)
    n = 0
    for _ in range(20):
        m = rng.randrange(9)
        S = 1 << m
        W, H = rng.randrange(1, 8), rng.randrange(1, 7)
        im = rand_image(rng, W, H, rng.choice(['color', 'coverage']))
        u0, v0 = rng.randrange(W), rng.randrange(H)
        u1, v1 = rng.randrange(u0, W) + 1, rng.randrange(v0, H) + 1
        far = 1 << 20
        ax, ay = (rng.choice([-far, far, rng.randrange(-far, far + 1), rng.randrange(-9, 10)]) for _ in range(2))
        p = make_paint((u0, v0, u1, v1), (ax, ay), m)
        x0, y0, x1, y1 = footprint(p)

        def tent(k, origin, lo, hi):
            c = F(2 * (k - origin) + 1, 2 * S)
            near = math.floor(c)
            out = {}
            for i in range(near - 2, near + 3):
                w = 1 - abs(c - i - F(1, 2))
                if w > 0:
                    u = lo + edge(i, hi - lo)
                    out[u] = out.get(u, 0) + w
            assert sum(out.values()) == 1
            return out

        for _ in range(8):
            x = rng.choice([x0, x1 - 1, rng.randrange(x0, x1)])
            y = rng.choice([y0, y1 - 1, rng.randrange(y0, y1)])
            tx, ty = tent(x, ax, u0, u1), tent(y, ay, v0, v1)
            total = [F(0)] * len(im['texels'][0])
            for v, b in ty.items():
                for u, a in tx.items():
                    for c, byte in enumerate(im['texels'][v * W + u]):
                        total[c] += a * b * byte
            want = tuple(round_up(v) for v in total)
            assert filter_paint(p, im, x, y) == want, ('R50 against tents', seed, p, x, y)
            n += 1
    return n


def check_group_identity():
    """P8's identity: an instance with a paint of value t, coverage cov and
    opacity o composites as a group with the buffer t and f = div255(cov*o)."""
    rng = random.Random(25)
    n = 0
    for cov in range(256):
        for o in range(256):
            f = div255(cov * o)
            for _ in range(3):
                t, dst = rand_premul(rng), rand_premul(rng)
                out = over(dst, paint_source('color', t, cov, o, (0, 0, 0, 0)))
                assert out == over(dst, tuple(div255(c * f) for c in t)), (cov, o, t, dst)
                assert max(out) == out[3] <= 255
                n += 1
    return n


def check_coverage_paint():
    rng = random.Random(26)
    n = 400000
    for _ in range(n):
        cov, p, o = (rng.choice([0, 255, rng.randrange(256)]) for _ in range(3))
        color, dst = rand_premul(rng), rand_premul(rng)
        src = paint_source('coverage', (p,), cov, o, color)
        out = over(dst, src)
        assert max(out) == out[3] <= 255, (cov, p, o, color, dst)
        if p == 255:
            assert src == tuple(div255(c * div255(cov * o)) for c in color)
        if cov == 255:
            assert src == tuple(div255(c * div255(p * o)) for c in color)
    return n


def check_clamp():
    """A texel that breaks R5 stays within 255 after R39, unmarked and
    marked."""
    rng = random.Random(27)
    n = 300000
    images = [make_image(1, 1, 'color', opaque) for opaque in (False, True)]
    for _ in range(n):
        t = tuple(rng.randrange(256) for _ in range(4))
        s, dst = rng.randrange(256), rand_premul(rng)
        for im in images:
            p = finish_paint(im, t)
            assert max(p) == p[3] and p[3] == (255 if im['opaque'] else t[3])
            out = over(dst, paint_source('color', p, 255, s, (0, 0, 0, 0)))
            assert max(out) == out[3] <= 255, (t, s, dst)
    return n


def check_moves():
    """P9."""
    rng = random.Random(28)
    n = 0
    for m in range(9):
        im = rand_image(rng, 4, 3, 'color')
        for _ in range(300):
            x, y = rng.randrange(-40, 600), rng.randrange(-40, 600)
            k, l = rng.randrange(-10**6, 10**6), rng.randrange(-10**6, 10**6)
            old, new = make_paint((0, 0, 4, 3), (5, 7), m), make_paint((0, 0, 4, 3), (5 + k, 7 + l), m)
            assert paint_value(old, im, x, y) == paint_value(new, im, x + k, y + l), (m, x, y, k, l)
            n += 1
    return n


def check_readers():
    """The note after R45: the pixels that read a texel, on each axis."""
    n = 0
    for m in range(9):
        S = 1 << m
        for w in (1, 2, 3, 7):
            for u in range(w):
                blank, dot = bytes(w), bytes(255 * (k == u) for k in range(w))
                note = {d for d in range(S * w)
                        if (2 * S * u - S <= 2 * d < 2 * S * u + 3 * S if m >= 1 else d == u)}
                row, column = make_paint((0, 0, w, 1), (0, 0), m), make_paint((0, 0, 1, w), (0, 0), m)
                for p, size, at in ((row, (w, 1), lambda d: (d, 0)), (column, (1, w), lambda d: (0, d))):
                    a, b = (make_image(*size, 'coverage', data=data) for data in (blank, dot))
                    readers = {d for d in range(S * w) if paint_value(p, a, *at(d)) != paint_value(p, b, *at(d))}
                    assert readers <= note, (m, w, u)
                    # At m = 8 the farthest weight is 1/512 and changes no byte.
                    assert m == 8 or readers == note, (m, w, u)
                n += 1
    return n


def check_group_images(seed):
    """P8 on whole compositions: a random frame of nested groups, clips and
    paints against the frame P8 names, for each group that holds
    instances. Returns the pixels whose factor is below 255, which must be
    equal, and those of 255, where the image holds arbitrary texels and P8
    claims nothing."""
    rng = gen.Rng(0x5EED_2B0000 + seed)
    W, H = rng.range(3, 6), rng.range(3, 6)
    rasters = [gen.rand_fill(rng, 6.0), gen.rand_fill(rng, 6.0), gen.rect_raster(0, 0, W, H)]
    groups, insts = gen.rand_tree(rng, rng.range(2, 6), 4, len(rasters), W, H)
    groups = gen.rand_clipped(rng, groups, len(rasters))
    images = [gen.rand_image(rng, 3, 2, 'color'), gen.rand_image(rng, 2, 3, 'coverage'),
              gen.rand_image(rng, 2, 2, 'color', True)]
    paints = [gen.rand_paint(rng, k, images, W, H) for k in range(len(insts)) if rng.below(3) == 0]
    bg = gen.rand_color(rng)

    def render(rasters, groups, insts, images, paints):
        pf, rs = gen.proto_frame(W, H, bg, rasters, groups, insts, paints=paints)
        return render_full(pf, rs, dict(enumerate(images)))

    parts = (rasters, groups, insts, images, paints)
    before = render(*parts)
    below = at_255 = 0
    for g in range(1, len(groups) + 1):
        if not any(gen.in_group(groups, g, i['group']) for i in insts):
            continue
        other, isolated = gen.group_as_image(rng, W, H, bg, *parts, g)
        gen.assert_contiguous(('P8', seed), other[1], other[2])
        after = render(*other)
        for q in before:
            if q in isolated:
                assert after[q] == before[q], ('P8', seed, g, q)
                below += 1
            else:
                at_255 += 1
    return below, at_255


def check_images(pool):
    # Appendix B's seed, then one of this program's own.
    pixels, weights = [], []
    for seed in (24, 0x5EED_1B):
        rng = random.Random(seed)
        pixels.append(sum(pool.imap_unordered(check_image, random_images(rng), chunksize=4)))
        n, top = check_weights(rng)
        assert top == 255 * 4 * 256 * 256 + 2 * 256 * 256 == 66977792
        weights.append(n)
    print('R50 against rationals and against 12 fraction bits, P7 at m = 0: pixels', pixels[0],
          'second seed', pixels[1])
    print('R50 weight pairs times texels:', weights[0], 'second seed', weights[1], 'largest intermediate:', top)
    print('R50 against tent weights, inner source rectangles, origins to 2^20: pixels',
          sum(pool.map(check_tent, range(300000, 300300), chunksize=10)))
    print('P8 identity, every (cov, o): cases', check_group_identity())
    print('coverage paints: cases', check_coverage_paint())
    print('clamp of texels that break R5: cases', check_clamp())
    print('P9 whole-pixel moves:', check_moves())
    print('pixels that read a texel (note after R45): cases', check_readers())
    r = pool.map(check_group_images, range(4000), chunksize=20)
    print('P8 on whole compositions: pixels with a factor below 255', sum(a for a, _ in r),
          'all equal; of 255, not compared,', sum(b for _, b in r))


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
    with Pool() as pool:
        check_rule(pool)
    print('rule checks: all held')
    with Pool() as pool:
        check_images(pool)
    print('image checks: all held')
