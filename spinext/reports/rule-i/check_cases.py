#!/usr/bin/env python3 -I
"""Arithmetic check for cases.md (step r0). Standalone; reads and writes no file.

Two functions compute a segment's contributions:
  by_text():  written from the draft SPEC.md text (R23 to R26 as drafted).
  by_study(): a line-by-line transcription, made by reading, of the study's
              rule_i.rs (band_pieces, k, t, q with its "i == r" clause, and
              contributions with its loop over p..=r).
The script prints every case of cases.md and then compares the two on
random segments. It also counts how often the clause "i = r" decided q.
"""
import random
import sys


def rhu(n, d):
    if d < 0:
        n, d = -n, -d
    return (2 * n + d) // (2 * d)


# ---------------------------------------------------------------- by the text
def bands_text(seg):
    x0, y0, x1, y1 = seg
    if y0 == y1:
        return []
    s = 1
    if y0 > y1:
        x0, y0, x1, y1, s = x1, y1, x0, y0, -1
    dx, dy = x1 - x0, y1 - y0
    out = []
    Y = 32 * (y0 // 32)
    while Y < y1:
        if Y + 32 > y0:
            ya, yb = max(y0, Y), min(y1, Y + 32)
            xa = x0 if ya == y0 else x0 + rhu(dx * (ya - y0), dy)
            xb = x1 if yb == y1 else x0 + rhu(dx * (yb - y0), dy)
            out.append(dict(j=Y // 32, s=s, h=yb - ya, ya=ya, yb=yb, xa=xa, xb=xb,
                            xl=min(xa, xb), xr=max(xa, xb), w=abs(xa - xb)))
        Y += 32
    return out


def K(b, c):
    if c <= b["xl"]:
        return 0
    if c >= b["xr"]:
        return b["h"] * b["w"] + 2 * b["h"] * (c - b["xr"])
    return (b["h"] * (c - b["xl"]) ** 2) // b["w"]


def T(b, i):
    return K(b, 32 * i + 32) - K(b, 32 * i)


def q_text(b):
    p = b["xl"] // 32
    if T(b, p) != 0:
        return p
    need = -((-b["w"]) // b["h"])
    i = p + 1
    while 64 * (32 * i - b["xl"]) + 1024 < need:
        i += 1
    return i


def contribs_text(b):
    p, r = b["xl"] // 32, -((-b["xr"]) // 32)
    q = q_text(b)
    s, h = b["s"], b["h"]
    out = []
    for i in range(p, max(p, r - 1) + 1):
        t = T(b, i)
        cover = s * h if i == q else 0
        area = -s * t if i < q else s * (64 * h - t)
        if (cover, area) != (0, 0):
            out.append((i, b["j"], cover, area))
    return out


def by_text(seg):
    out = []
    for b in bands_text(seg):
        out += contribs_text(b)
    return out


# --------------------------------------------- by the study's code, transcribed
def by_study(seg, stats=None):
    x0, y0, x1, y1 = seg
    sign = -1 if y0 > y1 else 1
    if y0 > y1:
        x0, y0, x1, y1 = x1, y1, x0, y0
    dx, dy = x1 - x0, y1 - y0
    rows = range(0) if dy == 0 else range(y0 // 32, (y1 - 1) // 32 + 1)
    out = []
    for j in rows:
        yy = 32 * j
        ya, yb = max(y0, yy), min(y1, yy + 32)
        cut = lambda y: x0 + rhu(dx * (y - y0), dy)
        h = yb - ya
        xa = x0 if ya == y0 else cut(ya)
        xb = x1 if yb == y1 else cut(yb)
        xl, xr = min(xa, xb), max(xa, xb)
        p, r = xl // 32, -((-xr) // 32)

        def k(c):
            if c <= xl:
                return 0
            if c >= xr:
                return h * (xr - xl) + 2 * h * (c - xr)
            return (h * (c - xl) * (c - xl)) // (xr - xl)

        if k(32 * p + 32) - k(32 * p) != 0:
            q = p
        else:
            need = -((-(xr - xl)) // h)
            q = None
            for i in range(p + 1, r + 1):
                holds = 2 * 32 * (32 * i - xl) + 1024 >= need
                if i == r or holds:
                    if stats is not None and not holds:
                        stats["clause_decided"] += 1
                    q = i
                    break
            assert q is not None
        if stats is not None:
            stats["bands"] += 1
            if q == r and p != r:
                stats["q_at_r"] += 1
        before = 0
        for i in range(p, r + 1):
            kk = k(32 * i + 32)
            t = kk - before
            before = kk
            cover = sign * h if i == q else 0
            area = -sign * t if i < q else sign * (64 * h - t)
            if cover != 0 or area != 0:
                out.append((i, j, cover, area))
    return out


# -------------------------------------------------------------------- display
def cov_nonzero(v):
    return (255 * min(abs(v), 2048) + 1024) // 2048


def show(name, seg, columns=None):
    print("==", name, seg)
    bs = bands_text(seg)
    if not bs:
        print("   horizontal: nothing")
    for b in bs:
        p, r = b["xl"] // 32, -((-b["xr"]) // 32)
        q = q_text(b)
        print("   row j=%d s=%+d ya=%d yb=%d h=%d xa=%d xb=%d xl=%d xr=%d w=%d p=%d r=%d q=%d"
              % (b["j"], b["s"], b["ya"], b["yb"], b["h"], b["xa"], b["xb"], b["xl"],
                 b["xr"], b["w"], p, r, q))
        cols = columns if columns is not None else range(p, r + 1)
        if len(list(cols)) <= 12:
            print("     K at lines:", [(32 * i, K(b, 32 * i)) for i in list(cols) + [list(cols)[-1] + 1]])
            print("     T:", [(i, T(b, i)) for i in cols])
        cs = contribs_text(b)
        if len(cs) <= 12:
            print("     contributions (i, j, cover, area):", cs)
        else:
            print("     %d contributions; first %s ... last %s" % (len(cs), cs[:3], cs[-2:]))
        if len(list(cols)) <= 12:
            print("     V of this piece alone (s*T):", [(i, b["s"] * T(b, i)) for i in cols],
                  "coverage:", [cov_nonzero(T(b, i)) for i in cols])
    assert by_text(seg) == by_study(seg), "text and study differ on %r" % (seg,)


def fill_rows(segs, i0, i1):
    val = {}
    for sg in segs:
        for (i, j, c, a) in by_text(sg):
            cc, aa = val.get((i, j), (0, 0))
            val[(i, j)] = (cc + c, aa + a)
    val = {k: v for k, v in val.items() if v != (0, 0)}
    print("   raster value:", sorted(val.items(), key=lambda kv: (kv[0][1], kv[0][0])))
    for j in sorted({k[1] for k in val}):
        acc, vs = 0, []
        lo = min(k[0] for k in val if k[1] == j)
        for i in range(min(lo, i0), i1 + 1):
            c, a = val.get((i, j), (0, 0))
            acc += c
            if i >= i0:
                vs.append(64 * acc - a)
        print("   row %d: V %s coverage %s" % (j, vs, [cov_nonzero(v) for v in vs]))


CASES = [
    ("1 vertical inside a pixel", (16, 0, 16, 32)),
    ("2 vertical on a column line", (64, 0, 64, 32)),
    ("3 vertical, going up, negative x", (-16, 32, -16, 0)),
    ("4 horizontal", (5, 32, 90, 32)),
    ("5 inside one pixel", (4, 3, 20, 29)),
    ("6 down and right over one column line", (16, 0, 48, 32)),
    ("7 down and left, the mirror of 6", (48, 0, 16, 32)),
    ("8 case 6 reversed (going up)", (48, 32, 16, 0)),
    ("9 ends exactly on a column line", (24, 0, 32, 32)),
    ("10 starts exactly on a column line", (32, 0, 40, 32)),
    ("11 ends exactly on a row line, two rows", (0, 16, 40, 64)),
    ("12 through pixel corners", (0, 0, 64, 64)),
    ("13 row cut on a tie, dx > 0", (0, 16, 1, 48)),
    ("14 row cut on a tie, dx < 0", (0, 16, -1, 48)),
    ("15 negative coordinates, slanted", (-50, -40, 30, 10)),
    ("16 negative coordinates, going up and left", (-10, -5, -75, -37)),
    ("17 steep, three rows", (10, 0, 20, 96)),
    ("18 shallow: last pixel entered by one subpixel", (0, 0, 33, 1)),
    ("19 shallow: T(p) = 0, q = p + 1", (31, 0, 33, 1)),
    ("20 shallow, h = 1, w = 200", (0, 0, 200, 1)),
    ("21 shallow, h = 1, w = 5000: q = p + 2", (0, 0, 5000, 1)),
    ("22 shallow, full row, w = 1000", (0, 0, 1000, 32)),
    ("24 example 9.2, slanted segment", (16, 8, 147, 58)),
    ("25 example 9.2, vertical segment", (16, 58, 16, 8)),
]


def main():
    for name, seg in CASES:
        show(name, seg)

    # 23: design/023 section 2's case, h = 1, w = 2,093,348, moved 32,768
    # pixels left so that both ends are within R7.
    seg = (-1048576, 0, 1044772, 1)
    assert all(abs(v) <= 2**20 for v in seg)
    b = bands_text(seg)[0]
    p, r = b["xl"] // 32, -((-b["xr"]) // 32)
    q = q_text(b)
    first = next(i for i in range(p, r) if T(b, i) != 0)
    print("== 23 very wide", seg, "w=%d p=%d r=%d q=%d (p+%d) first nonzero T at i=%d (p+%d)" %
          (b["w"], p, r, q, q - p, first, first - p))
    print("     T(p+%d..p+%d) = %s" % (first - p - 1, first - p + 4, [T(b, i) for i in range(first - 1, first + 5)]))
    print("     T(q-3..q+2) = %s" % ([T(b, i) for i in range(q - 3, q + 3)],))
    cs = contribs_text(b)
    print("     pairs at q-1, q, q+1:", [c for c in cs if q - 1 <= c[0] <= q + 1])
    print("     contributions before q:", sum(1 for c in cs if c[0] < q),
          "of", q - p, "pixels; all contributions:", len(cs))
    assert all(T(b, i) in (0, 1) for i in range(p, q)) and all(T(b, i) >= 1 for i in range(q, r))
    assert by_text(seg) == by_study(seg)

    print("== 26 example 9.2, the whole fill")
    fill_rows([(16, 8, 147, 58), (147, 58, 16, 58), (16, 58, 16, 8)], 0, 5)

    # Random comparison of the text with the study's code.
    rng = random.Random(20261224)
    stats = dict(bands=0, clause_decided=0, q_at_r=0)
    n = 0
    for kind in range(9000):
        m = kind % 6
        if m == 0:
            lim = 200
            seg = tuple(rng.randint(-lim, lim) for _ in range(4))
        elif m == 1:  # shallow and wide
            x0, y0 = rng.randint(-5000, 5000), rng.randint(-100, 100)
            seg = (x0, y0, x0 + rng.choice((-1, 1)) * rng.randint(0, 6000), y0 + rng.randint(-3, 3))
        elif m == 2:  # the limits of R7
            seg = (rng.choice((-2**20, 2**20, rng.randint(-2**20, 2**20))),
                   rng.randint(-2**20, 2**20 - 40),
                   rng.choice((-2**20, 2**20, rng.randint(-2**20, 2**20))), 0)
            seg = (seg[0], seg[1], seg[2], seg[1] + rng.randint(-40, 40))
        elif m == 3:  # ends on grid lines
            seg = tuple(32 * rng.randint(-6, 6) + rng.choice((0, 0, 1, -1, 16)) for _ in range(4))
        elif m == 4:  # tiny widths over a line
            x0, y0 = 32 * rng.randint(-3, 3) + rng.randint(-2, 2), rng.randint(-70, 70)
            seg = (x0, y0, x0 + rng.randint(-40, 40), y0 + rng.randint(-34, 34))
        else:
            x0, y0 = rng.randint(-300, 300), rng.randint(-300, 300)
            seg = (x0, y0, x0 + rng.randint(-3000, 3000), y0 + rng.randint(-200, 200))
        if m == 2 and abs(seg[2] - seg[0]) > 100000 and kind % 900 != 2:
            continue  # keep the run short: few of the very widest
        a, bb = by_text(seg), by_study(seg, stats)
        assert a == bb, seg
        # Reversal negates (P4).
        rev = (seg[2], seg[3], seg[0], seg[1])
        assert by_text(rev) == [(i, j, -c, -ar) for (i, j, c, ar) in a], seg
        for (_, _, c, ar) in a:
            assert abs(c) <= 32 and abs(ar) <= 2047
        n += 1
    print("random: %d segments, %d band pieces: text == study's code on all;" % (n, stats["bands"]))
    print("        clause 'i = r' decided q in %d; q = r with p < r in %d" %
          (stats["clause_decided"], stats["q_at_r"]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
