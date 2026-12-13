# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Prototype of SPEC.md sections 3 to 7: part of the test kit and the source
of the conformance fixtures. Where it and SPEC.md disagree, SPEC.md wins;
design/003-spinext.md, "Fixtures from the prototype", says what happens then.
"""
import math
from fractions import Fraction as F

SUB = 32
TOL_QUAD = 4.0  # 1 / (4 * tol), tol = 1/16 px
TOL_CUBIC = 12.0  # 3 / (4 * tol)
COORD_LIMIT = 1 << 20
MAX_SEGMENTS = 1 << 20


class SpecError(Exception):
    pass


# ---------------------------------------------------------------- section 3

def round_to_grid(v):
    """v is an f64 in pixels. Returns the nearest 1/32 grid integer, ties up."""
    x = v * 32.0
    if not math.isfinite(x):
        raise SpecError("non-finite")
    r = math.floor(x)
    f = x - r
    if f >= 0.5:
        r += 1
    if abs(r) > COORD_LIMIT:
        raise SpecError("out of range")
    return int(r)


def xform(m, p):
    m00, m01, m10, m11 = m
    x, y = p
    return ((m00 * x) + (m01 * y), (m10 * x) + (m11 * y))


def check_ctrl(p):
    for c in p:
        x = c * 32.0
        if not math.isfinite(x) or abs(x) > COORD_LIMIT:
            raise SpecError("control point out of range")


def wang_n(pts):
    if len(pts) == 3:
        (x0, y0), (x1, y1), (x2, y2) = pts
        ux = (x0 - (2.0 * x1)) + x2
        uy = (y0 - (2.0 * y1)) + y2
        m = math.sqrt((ux * ux) + (uy * uy))
        n = math.ceil(math.sqrt(m * TOL_QUAD))
    else:
        (x0, y0), (x1, y1), (x2, y2), (x3, y3) = pts
        ux = (x0 - (2.0 * x1)) + x2
        uy = (y0 - (2.0 * y1)) + y2
        vx = (x1 - (2.0 * x2)) + x3
        vy = (y1 - (2.0 * y2)) + y3
        m = max(math.sqrt((ux * ux) + (uy * uy)), math.sqrt((vx * vx) + (vy * vy)))
        n = math.ceil(math.sqrt(m * TOL_CUBIC))
    return max(1, int(n))


def eval_quad(pts, t):
    (x0, y0), (x1, y1), (x2, y2) = pts
    mt = 1.0 - t
    a = mt * mt
    b = (2.0 * mt) * t
    c = t * t
    return (((a * x0) + (b * x1)) + (c * x2), ((a * y0) + (b * y1)) + (c * y2))


def eval_cubic(pts, t):
    (x0, y0), (x1, y1), (x2, y2), (x3, y3) = pts
    mt = 1.0 - t
    a = (mt * mt) * mt
    b = ((3.0 * mt) * mt) * t
    c = ((3.0 * mt) * t) * t
    d = (t * t) * t
    return ((((a * x0) + (b * x1)) + (c * x2)) + (d * x3),
            (((a * y0) + (b * y1)) + (c * y2)) + (d * y3))


def prepare(path, m=(1.0, 0.0, 0.0, 1.0), trace=None):
    """path: list of ('M',p) ('L',p) ('Q',c,p) ('C',c1,c2,p) ('Z',)."""
    for v in m:
        if not math.isfinite(v):
            raise SpecError("non-finite transform")
    subpaths = []
    cur = None  # list of rounded vertices
    last = None  # transformed f64 current point
    for cmd in path:
        op = cmd[0]
        if op == 'M':
            if cur is not None:
                subpaths.append(cur)
            p = xform(m, cmd[1])
            check_ctrl(p)
            cur = [(round_to_grid(p[0]), round_to_grid(p[1]))]
            last = p
        elif op == 'Z':
            if cur is None:
                raise SpecError("Z without M")
            subpaths.append(cur)
            cur = None
        else:
            if cur is None:
                raise SpecError("draw without M")
            ctrl = [last] + [xform(m, q) for q in cmd[1:]]
            for q in ctrl[1:]:
                check_ctrl(q)
            if op == 'L':
                pts = []
            else:
                n = wang_n(ctrl)
                ev = eval_quad if op == 'Q' else eval_cubic
                pts = []
                for i in range(1, n):
                    t = float(i) / float(n)
                    pts.append(ev(ctrl, t))
                if trace is not None:
                    trace.append((op, n, pts))
            pts.append(ctrl[-1])
            for q in pts:
                cur.append((round_to_grid(q[0]), round_to_grid(q[1])))
            last = ctrl[-1]
    if cur is not None:
        subpaths.append(cur)
    segs = []
    for sp in subpaths:
        k = len(sp)
        for i in range(k):
            a = sp[i]
            b = sp[(i + 1) % k]
            if a != b:
                segs.append((a, b))
    if len(segs) > MAX_SEGMENTS:
        raise SpecError("too many segments")
    return segs


# ---------------------------------------------------------------- section 4

def rhu(num, den):
    """Nearest integer to num/den, ties toward +inf."""
    if den < 0:
        num, den = -num, -den
    return (2 * num + den) // (2 * den)


def cut(seg):
    (x0, y0), (x1, y1) = seg
    if y0 == y1:
        return []
    dx, dy = x1 - x0, y1 - y0
    cuts = []
    lo, hi = min(y0, y1), max(y0, y1)
    Y = (lo // 32 + 1) * 32
    while Y < hi:
        cuts.append((F(Y - y0, dy), (rhu(x0 * (y1 - Y) + x1 * (Y - y0), dy), Y), 'row'))
        Y += 32
    if dx != 0:
        lo, hi = min(x0, x1), max(x0, x1)
        X = (lo // 32 + 1) * 32
        while X < hi:
            cuts.append((F(X - x0, dx), (X, rhu(y0 * (x1 - X) + y1 * (X - x0), dx)), 'col'))
            X += 32
    cuts.sort(key=lambda c: c[0])
    pts = [(x0, y0)]
    kinds = []
    lt = None
    for t, p, k in cuts:
        if t == lt:
            assert p == pts[-1]
            kinds[-1] = 'corner'
            continue
        pts.append(p)
        kinds.append(k)
        lt = t
    pts.append((x1, y1))
    return list(zip(pts, pts[1:])), kinds


def contrib(piece):
    (xa, ya), (xb, yb) = piece
    if ya == yb:
        return None
    px = (xa + xb) // 64
    py = (ya + yb) // 64
    la, lb = xa - 32 * px, xb - 32 * px
    assert 0 <= la <= 32 and 0 <= lb <= 32 and la + lb < 64
    assert 32 * py <= min(ya, yb) and max(ya, yb) <= 32 * py + 32
    c = yb - ya
    return px, py, c, c * (la + lb)


def raster_value(segs):
    rv = {}
    for s in segs:
        r = cut(s)
        if not r:
            continue
        for pc in r[0]:
            k = contrib(pc)
            if k is None:
                continue
            px, py, c, a = k
            cc, aa = rv.get((px, py), (0, 0))
            rv[(px, py)] = (cc + c, aa + a)
    return {k: v for k, v in rv.items() if v != (0, 0)}


# ---------------------------------------------------------------- section 5

def cov_of_v(V, rule):
    if rule == 'nonzero':
        v = min(abs(V), 2048)
    else:
        v = abs(V) % 4096
        if v > 2048:
            v = 4096 - v
    return (v * 255 + 1024) // 2048


def coverage(rv, rule, x0, x1, y0, y1):
    """Coverage for raster pixels [x0,x1) x [y0,y1). Returns dict and V dict."""
    rows = {}
    for (px, py), (c, a) in rv.items():
        rows.setdefault(py, []).append((px, c, a))
    out = {}
    vs = {}
    for j in range(y0, y1):
        cells = {px: (c, a) for px, c, a in rows.get(j, [])}
        S = sum(c for px, (c, a) in cells.items() if px < x0)
        for i in range(x0, x1):
            c, a = cells.get(i, (0, 0))
            V = 64 * (S + c) - a
            vs[(i, j)] = V
            out[(i, j)] = cov_of_v(V, rule)
            S += c
    return out, vs


# ---------------------------------------------------------------- section 6

def div255(v):
    r = (v + 128 + ((v + 128) >> 8)) >> 8
    return r


def over(dst, src):
    return tuple(src[k] + div255(dst[k] * (255 - src[3])) for k in range(4))


def render_full(frame, rasters):
    """frame: dict W,H,bg,instances[{raster,off,color,opacity,clip,group}],
    groups{g:(parent,opacity)} or {g:(parent,opacity,(raster,dx,dy))} for a
    group with a clip (R13). rasters: name -> (rv, rule)."""
    W, H = frame['W'], frame['H']
    groups = frame.get('groups', {})

    def chain(g):
        c = []
        while g != 0:
            c.append(g)
            g = groups[g][0]
        return list(reversed(c))

    covs = []
    for inst in frame['instances']:
        rv, rule = rasters[inst['raster']]
        ox, oy = inst['off']
        cv, _ = coverage(rv, rule, -ox, W - ox, -oy, H - oy)
        covs.append(cv)
    # R48: clip coverage c_g of every clipped group over the surface; no
    # clip rectangle applies to it.
    clip_covs = {}
    for g, spec in groups.items():
        if len(spec) > 2 and spec[2] is not None:
            r, cdx, cdy = spec[2]
            rv, rule = rasters[r]
            cv, _ = coverage(rv, rule, -cdx, W - cdx, -cdy, H - cdy)
            clip_covs[g] = (cv, cdx, cdy)

    def factor(g, x, y):
        """R48: f_g = div255(c_g * o_g), with c_g = 255 without a clip."""
        if g in clip_covs:
            cv, cdx, cdy = clip_covs[g]
            c = cv[(x - cdx, y - cdy)]
        else:
            c = 255
        return div255(c * groups[g][1])

    img = {}
    for y in range(H):
        for x in range(W):
            stack = [frame['bg']]
            path = []  # open groups, outermost first
            pushed = []  # for each open group: (pushed a buffer, f_g)

            def close():
                path.pop()
                was_pushed, f = pushed.pop()
                if not was_pushed:
                    return  # passed through (R40 step 4)
                buf = stack.pop()
                buf = tuple(div255(c * f) for c in buf)
                stack[-1] = over(stack[-1], buf)

            for inst, cv in zip(frame['instances'], covs):
                want = chain(inst['group'])
                # leave groups not in want
                k = 0
                while k < len(path) and k < len(want) and path[k] == want[k]:
                    k += 1
                while len(path) > k:
                    close()
                while len(path) < len(want):
                    g = want[len(path)]
                    path.append(g)
                    f = factor(g, x, y)
                    if f == 255:
                        pushed.append((False, f))  # passed through (R48)
                    else:
                        pushed.append((True, f))
                        stack.append((0, 0, 0, 0))
                ox, oy = inst['off']
                cx0, cy0, cx1, cy1 = inst['clip']
                if cx0 <= x < cx1 and cy0 <= y < cy1:
                    cov = cv[(x - ox, y - oy)]
                else:
                    cov = 0
                s = div255(cov * inst['opacity'])
                src = tuple(div255(c * s) for c in inst['color'])
                stack[-1] = over(stack[-1], src)
            while path:
                close()
            assert len(stack) == 1
            img[(x, y)] = stack[0]
    return img


# ---------------------------------------------------------------- section 7

def grow(rects, T, W, H):
    out = set()
    for (x0, y0, x1, y1) in rects:
        if x0 >= x1 or y0 >= y1:
            continue
        gx0 = max(0, (x0 // T) * T)
        gy0 = max(0, (y0 // T) * T)
        gx1 = min(W, -((-x1) // T) * T)
        gy1 = min(H, -((-y1) // T) * T)
        for y in range(gy0, gy1):
            for x in range(gx0, gx1):
                out.add((x, y))
    return out


def render_damage(frame, rasters, prev, T):
    full = render_full(frame, rasters)
    w = grow(frame['damage'], T, frame['W'], frame['H'])
    out = dict(prev)
    for p in w:
        out[p] = full[p]
    return out, w
