# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
"""Prototype of SPEC.md sections 3 to 7, images (R49) included: part of the test kit and the source
of the conformance fixtures. Where it and SPEC.md disagree, SPEC.md wins;
design/003-spinext.md, "Fixtures from the prototype", says what happens then.
"""
import math
from collections import namedtuple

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


# One band piece (R24): its pixel row, the segment's sign, its height, its
# two ends as R24 names them, and xl, xr, w.
Band = namedtuple('Band', 'row s h xa ya xb yb xl xr w')


def band_pieces(seg):
    """R23 and R24: the band pieces of one prepared segment, top row first."""
    (x0, y0), (x1, y1) = seg
    if y0 == y1:
        return []
    s = 1
    if y0 > y1:
        x0, y0, x1, y1 = x1, y1, x0, y0
        s = -1
    dx, dy = x1 - x0, y1 - y0
    out = []
    Y = 32 * (y0 // 32)  # the least multiple of 32 with Y + 32 > y0
    while Y < y1:
        ya, yb = max(y0, Y), min(y1, Y + 32)
        xa = x0 if ya == y0 else x0 + rhu(dx * (ya - y0), dy)
        xb = x1 if yb == y1 else x0 + rhu(dx * (yb - y0), dy)
        xl, xr = min(xa, xb), max(xa, xb)
        out.append(Band(Y // 32, s, yb - ya, xa, ya, xb, yb, xl, xr, xr - xl))
        Y += 32
    return out


def area_left(b, c):
    """R25's K(c) for band piece b."""
    if c <= b.xl:
        return 0
    if c >= b.xr:
        return b.h * b.w + 2 * b.h * (c - b.xr)
    return b.h * (c - b.xl) ** 2 // b.w


def pixel_share(b, i):
    """R26's T(i)."""
    return area_left(b, 32 * i + 32) - area_left(b, 32 * i)


def cover_column(b):
    """R26's q."""
    p = b.xl // 32
    if pixel_share(b, p) != 0:
        return p
    need = -(-b.w // b.h)
    i = p + 1
    while 64 * (32 * i - b.xl) + 1024 < need:
        i += 1
    return i


def contributions(b):
    """R26: the contributions of band piece b other than (0, 0), as (i,
    cover, area) from left to right. Columns outside the range walked here
    have none."""
    p, r, q = b.xl // 32, -(-b.xr // 32), cover_column(b)
    out = []
    left = area_left(b, 32 * p)
    for i in range(p, max(r, p + 1)):
        right = area_left(b, 32 * i + 32)
        t = right - left
        left = right
        cover = b.s * b.h if i == q else 0
        area = -b.s * t if i < q else b.s * (64 * b.h - t)
        if cover != 0 or area != 0:
            out.append((i, cover, area))
    return out


def raster_value(segs):
    """R27 and R29, without the pixels whose pair is (0, 0)."""
    rv = {}
    for seg in segs:
        for b in band_pieces(seg):
            for i, cover, area in contributions(b):
                c, a = rv.get((i, b.row), (0, 0))
                rv[(i, b.row)] = (c + cover, a + area)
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


# Images and paints. An image is a dict: W, H, kind ('color' or 'coverage'),
# opaque (the mark), texels (a row-major list of byte tuples, four bytes a
# colour texel, one a coverage texel). A paint is a dict: instance, image,
# source (u0, v0, u1, v1), origin (ax, ay), m.

IMAGE_SIDE_LIMIT = 8192
IMAGE_TEXEL_LIMIT = 1 << 25
ENLARGEMENT_LIMIT = 8
ORIGIN_LIMIT = 1 << 20


def make_image(W, H, kind, opaque=False, data=None):
    """R49, with R7's limits. data: the texels' bytes, row by row; without
    it every texel is zero. SPEC.md gives the mark to colour images only."""
    if not (1 <= W <= IMAGE_SIDE_LIMIT and 1 <= H <= IMAGE_SIDE_LIMIT):
        raise SpecError("image side out of range")
    if W * H > IMAGE_TEXEL_LIMIT:
        raise SpecError("too many texels")
    assert kind == 'color' or (kind == 'coverage' and not opaque)
    n = 4 if kind == 'color' else 1
    if data is None:
        data = bytes(n * W * H)
    if len(data) != n * W * H:
        raise SpecError("image bytes")
    return {'W': W, 'H': H, 'kind': kind, 'opaque': opaque,
            'texels': [tuple(data[k:k + n]) for k in range(0, len(data), n)]}


def check_paints(frame, images):
    """R7's checks of a frame's paints, in its order."""
    last = -1
    for p in frame.get('paints', []):
        k = p['instance']
        if not 0 <= k < len(frame['instances']):
            raise SpecError("paint: no such instance")
        if k <= last:
            raise SpecError("paint: instance order")
        last = k
        if p['image'] not in images:
            raise SpecError("paint: unknown image")
        im = images[p['image']]
        u0, v0, u1, v1 = p['source']
        if not (0 <= u0 < u1 <= im['W'] and 0 <= v0 < v1 <= im['H']):
            raise SpecError("paint: source rectangle")
        if not 0 <= p['m'] <= ENLARGEMENT_LIMIT:
            raise SpecError("paint: enlargement")
        if abs(p['origin'][0]) > ORIGIN_LIMIT or abs(p['origin'][1]) > ORIGIN_LIMIT:
            raise SpecError("paint: origin")


def footprint(paint):
    """R50: the footprint as (x0, y0, x1, y1)."""
    S = 1 << paint['m']
    ax, ay = paint['origin']
    u0, v0, u1, v1 = paint['source']
    return ax, ay, ax + S * (u1 - u0), ay + S * (v1 - v0)


def paint_axis(k, origin, S, lo, hi):
    """R50 along one axis, for pixel k and the source range [lo, hi):
    nx, i, wx, U0, U1 (or ny, j, wy, V0, V1)."""
    def clamp(c, n):
        return min(max(c, 0), n - 1)

    n = 2 * (k - origin) + 1 - S
    i = n // (2 * S)
    w = n - 2 * S * i
    return n, i, w, lo + clamp(i, hi - lo), lo + clamp(i + 1, hi - lo)


def weigh(S, wx, wy, t00, t10, t01, t11):
    """R50's numerator for one byte: t00 is t(U0, V0), t10 is t(U1, V0)."""
    D = 2 * S
    return ((D - wx) * (D - wy) * t00 + wx * (D - wy) * t10
            + (D - wx) * wy * t01 + wx * wy * t11 + 2 * S * S)


def finish_paint(image, p):
    """R50's last two steps: the opaque mark, then the clamp to alpha."""
    if image['kind'] == 'coverage':
        return p
    r, g, b, a = p
    if image['opaque']:
        a = 255
    return min(r, a), min(g, a), min(b, a), a


def filter_paint(paint, image, x, y):
    """R50's p_c for every byte, before its last two steps."""
    S = 1 << paint['m']
    u0, v0, u1, v1 = paint['source']
    _, _, wx, U0, U1 = paint_axis(x, paint['origin'][0], S, u0, u1)
    _, _, wy, V0, V1 = paint_axis(y, paint['origin'][1], S, v0, v1)
    t, W = image['texels'], image['W']
    corners = zip(t[V0 * W + U0], t[V0 * W + U1], t[V1 * W + U0], t[V1 * W + U1])
    return tuple(weigh(S, wx, wy, *c) // (4 * S * S) for c in corners)


def paint_value(paint, image, x, y):
    """R50: the paint's value at surface pixel (x, y)."""
    return finish_paint(image, filter_paint(paint, image, x, y))


def scale(color, s):
    return tuple(div255(c * s) for c in color)


def paint_source(kind, p, cov, opacity, color):
    """R38 for an instance with a paint of value p."""
    if kind == 'color':
        return scale(p, div255(cov * opacity))
    return scale(color, div255(div255(cov * p[0]) * opacity))


def render_full(frame, rasters, images=None, buffers=None):
    """frame: dict W,H,bg,instances[{raster,off,color,opacity,clip,group}],
    groups{g:(parent,opacity)} or {g:(parent,opacity,(raster,dx,dy))} for a
    group with a clip (R13), and optionally paints (R50), a list as R14
    orders it. rasters: name -> (rv, rule). images: name -> make_image's
    dict. buffers, a dict, receives {(g, x, y): (t, f_g)} for every group
    closed with a buffer (R40 step 4)."""
    W, H = frame['W'], frame['H']
    groups = frame.get('groups', {})
    images = {} if images is None else images
    check_paints(frame, images)
    paints = {p['instance']: p for p in frame.get('paints', [])}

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
                g = path.pop()
                was_pushed, f = pushed.pop()
                if not was_pushed:
                    return  # passed through (R40 step 4)
                buf = stack.pop()
                if buffers is not None:
                    buffers[(g, x, y)] = (buf, f)
                buf = tuple(div255(c * f) for c in buf)
                stack[-1] = over(stack[-1], buf)

            for k_inst, (inst, cv) in enumerate(zip(frame['instances'], covs)):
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
                paint = paints.get(k_inst)
                if paint is None:
                    s = div255(cov * inst['opacity'])
                    src = tuple(div255(c * s) for c in inst['color'])
                else:
                    fx0, fy0, fx1, fy1 = footprint(paint)
                    if not (fx0 <= x < fx1 and fy0 <= y < fy1):
                        cov = 0  # R37's cut to the footprint
                    image = images[paint['image']]
                    src = paint_source(image['kind'], paint_value(paint, image, x, y), cov,
                                       inst['opacity'], inst['color'])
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


def render_damage(frame, rasters, prev, T, images=None):
    full = render_full(frame, rasters, images)
    w = grow(frame['damage'], T, frame['W'], frame['H'])
    out = dict(prev)
    for p in w:
        out[p] = full[p]
    return out, w
