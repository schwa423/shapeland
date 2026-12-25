// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernels' walk written out in checked 32-bit arithmetic, against the
//! model's walk of items and of whole segments, and the bounds and field
//! ranges the emit relies on.

use super::*;

/// R7's largest prepared coordinate.
const LIMIT: i64 = 1 << 20;

fn seg(x0: i64, y0: i64, x1: i64, y1: i64) -> Segment {
    let c = |v: i64| v.clamp(-LIMIT, LIMIT) as i32;
    Segment {
        x0: c(x0),
        y0: c(y0),
        x1: c(x1),
        y1: c(y1),
    }
}

/// SplitMix64: a fixed, seeded sequence.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [lo, hi].
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// An i32 whose every operation panics past 32 bits.
fn w(v: i64) -> i64 {
    assert!(i32::try_from(v).is_ok(), "{v} exceeds 32 bits");
    v
}

/// A 32-bit value, or with `wide` one the kernel holds in 64 bits.
fn w_or(wide: bool, v: i64) -> i64 {
    if wide { v } else { w(v) }
}

type Piece = (i64, i64, i64, i64);

/// The band piece a kernel thread is in.
#[derive(Clone, Copy, Default)]
struct State {
    row: i64,
    sign: i64,
    h: i64,
    xl: i64,
    xr: i64,
    w: i64,
    q: i64,
}

/// `floor_sub()`: ⌊v / 32⌋ by a shift.
fn sub_floor(v: i64) -> i64 {
    w(v) >> 5
}

/// `floor_div()`: a division that truncates, then a step down where the
/// numerator is negative and not a multiple.
fn div_floor(a: i64, b: i64) -> i64 {
    let q = a / b;
    if a % b != 0 && a < 0 { q - 1 } else { q }
}

/// `anchored_rhu()`: the same with the step found by a product.
fn rhu_32(n: i64, d: i64) -> i64 {
    let (a, b) = (w(w(2 * n) + d), w(2 * d));
    let q = a / b;
    if w(q * b) > a { q - 1 } else { q }
}

/// `grid_lines()`: the first line, the step and how many.
fn grid_lines(from: i64, to: i64) -> (i64, i64, u32) {
    if to > from {
        let first = w(32 * (sub_floor(from) + 1));
        let count = if to > first {
            sub_floor(to - first + 31)
        } else {
            0
        };
        (first, 32, count as u32)
    } else {
        let first = w(32 * sub_floor(from - 1));
        let count = if first > to {
            sub_floor(first - to + 31)
        } else {
            0
        };
        (first, -32, count as u32)
    }
}

/// `walk_fits_32()` of `rasterize.metal`: the range test on wrapping
/// unsigned sums, the differences taken only past it.
fn kernel_fits_32(s: &Segment) -> bool {
    const COORD: u32 = 1 << 20;
    let in_range = |v: i32| (v as u32).wrapping_add(COORD) <= 2 * COORD;
    if !(in_range(s.x0) && in_range(s.y0) && in_range(s.x1) && in_range(s.y1)) {
        return false;
    }
    let (adx, ady) = ((s.x1 - s.x0).unsigned_abs(), (s.y1 - s.y0).unsigned_abs());
    u64::from(adx) * u64::from(ady) < 1 << 31 && (adx < 1 << 13 || adx <= 255 * ady)
}

/// `CLOSED_WIDTH`: the slope up to which a band piece's cover column and
/// count take no division.
const CLOSED_WIDTH: i64 = 1088;

/// `NARROW_SQUARE`: the largest d whose 32·d² is below 2^32.
const NARROW_SQUARE: i64 = 11585;

/// R25's K(c), the division in 64 bits when `wide` and far from xl.
fn k_of(b: &State, c: i64, wide: bool) -> i64 {
    if c <= b.xl {
        0
    } else if c >= b.xr {
        w(w(b.h * b.w) + w(2 * b.h * w(c - b.xr)))
    } else {
        let d = w(c - b.xl);
        let n = b.h * d * d;
        if !(wide && d > NARROW_SQUARE) {
            assert!(u32::try_from(n).is_ok(), "{n} exceeds 32 bits");
        }
        w(n / b.w)
    }
}

/// `walk()` of `rasterize.metal`, statement for statement, with every
/// 32-bit quantity checked: the pieces of the item from cell `first` of
/// `s`, how many the kernel counts, and the steps its loop took. Without
/// `emit`, as the count kernel runs it, no pieces.
fn kernel_walk(s: &Segment, first: u32, wide: bool, emit: bool) -> (Vec<Piece>, u32, u32) {
    let b_cells = ITEM_CELLS;
    let (x0, y0, x1, y1) = ends(s);
    let (dx, dy) = (w(x1 - x0), w(y1 - y0));
    let mut out = Vec::new();
    let mut n = 0;
    if dy == 0 {
        return (out, n, 0);
    }
    let (rows_first, rows_step, rows_count) = grid_lines(y0, y1);
    let major_y = dy.abs() >= dx.abs();
    let (u0, v0) = if major_y { (y0, x0) } else { (x0, y0) };
    let (du, dv) = if major_y { (dy, dx) } else { (dx, dy) };
    let d = du.abs();
    let s_u = if du > 0 { 1 } else { -1 };
    let s_v = if dv < 0 { -1 } else { 1 };
    // The anchor, and the row lines behind the first band piece.
    let (mut u, mut q, mut r, mut a) = (u0, v0, 0, 0u32);
    if first > 0 {
        let base = if du > 0 {
            32 * (sub_floor(u0) + 1)
        } else {
            32 * sub_floor(u0 - 1)
        };
        u = w(base + s_u * 32 * i64::from(first - 1));
        let t = w_or(wide, w(s_u * dv) * w(u - u0));
        let qq = w(div_floor(t, d));
        r = w(t - w_or(wide, qq * d));
        q = w(v0 + qq);
        a = if major_y {
            first
        } else if dv > 0 {
            (sub_floor(q) - sub_floor(v0)) as u32
        } else {
            (sub_floor(v0 + 31) - sub_floor(q + i64::from(r != 0) + 31)) as u32
        };
    }
    // The cut of row line y: base + rhu(n0 + mul·(y − from), den).
    let (base, n0, mul, from, den) = if major_y {
        (q, r, s_u * dv, u, d)
    } else {
        (u, -s_v * s_u * r, s_v * du, q, dv.abs())
    };
    let cut = |y: i64| {
        let n = w(n0 + w(mul * w(y - from)));
        w(base + rhu_32(n, den))
    };
    // Columns times `sx` grow along the segment.
    let sx: i64 = if dx < 0 { -1 } else { 1 };
    let (mut lo, mut hi, mut end_line) = (i64::from(i32::MIN), i64::from(i32::MAX), 0);
    if !major_y {
        let c0 = if sx > 0 {
            sub_floor(x0)
        } else {
            sub_floor(x0 - 1)
        };
        lo = w(sx * c0 + i64::from(first));
        hi = lo + i64::from(b_cells) - 1;
        end_line = w(32 * (sx * hi) + if sx > 0 { 32 } else { 0 });
    }
    let line = |k: u32| w(rows_first + i64::from(k) * rows_step);
    let (mut yb, mut xb) = if a == 0 {
        (y0, x0)
    } else {
        (line(a - 1), cut(line(a - 1)))
    };
    let mut b = State {
        sign: if dy > 0 { 1 } else { -1 },
        ..State::default()
    };
    let (mut at, mut to, mut near, mut stop) = (1i64, 0i64, 0i64, false);
    let mut steps = 0;
    for _ in 0..2 * b_cells {
        if at > to {
            if stop {
                break;
            }
            let (ya, xa) = (yb, xb);
            if a < rows_count {
                yb = line(a);
                xb = cut(yb);
                a += 1;
                stop = if major_y {
                    a == first + b_cells
                } else if sx > 0 {
                    xb >= end_line
                } else {
                    xb <= end_line
                };
            } else {
                (yb, xb, stop) = (y1, x1, true);
            }
            b.row = sub_floor(ya.min(yb));
            b.h = (yb - ya).abs();
            (b.xl, b.xr) = (xa.min(xb), xa.max(xb));
            b.w = b.xr - b.xl;
            let p = sub_floor(b.xl);
            let last = p.max(sub_floor(b.xr + 31) - 1);
            b.q = p;
            let e = 32 * p + 32 - b.xl;
            if b.w > e && w(b.h * e * e) < b.w {
                b.q = if b.w <= CLOSED_WIDTH * b.h {
                    p + 1
                } else {
                    let need = w(b.w + b.h - 1) / b.h;
                    (p + 1).max(w(w(64 * b.xl) + need + 1023) >> 11)
                };
            }
            at = if sx > 0 { p } else { -last }.max(lo);
            to = if sx > 0 { last } else { -p }.min(hi);
            if !emit && b.w <= CLOSED_WIDTH * b.h {
                steps += 1;
                if at <= to {
                    let tail = b.xr - 32 * last;
                    n += (to - at + 1) as u32;
                    if b.q != p && (if sx > 0 { at } else { -to }) == p {
                        n -= 1;
                    }
                    if last > b.q
                        && (if sx > 0 { to } else { -at }) == last
                        && w(b.h * tail * tail) < b.w
                    {
                        n -= 1;
                    }
                    at = to + 1;
                }
                continue;
            }
            near = k_of(&b, 32 * (sx * at) + if sx > 0 { 0 } else { 32 }, wide);
        }
        steps += 1;
        if at <= to {
            let i = sx * at;
            let far = k_of(&b, 32 * i + if sx > 0 { 32 } else { 0 }, wide);
            let t = sx * (far - near);
            let cover = if i == b.q { b.sign * b.h } else { 0 };
            let area = b.sign * if i < b.q { -t } else { 64 * b.h - t };
            if cover != 0 || area != 0 {
                if emit {
                    out.push((i, b.row, cover, area));
                }
                n += 1;
            }
            near = far;
            at += 1;
        }
    }
    assert!(at > to && stop, "{s:?} from {first}: the loop ran out");
    (out, n, steps)
}

/// Checks every item of `s`; returns whether one of them is empty.
fn check(s: &Segment) -> bool {
    let mut whole = Vec::new();
    segment_pieces(s, |i, j, c, a| whole.push((i, j, c, a)));
    // The bound, the box and the ranges of the key's fields.
    // The bound is `segment_pieces`' own statement, not
    // `raster::piece_bound()`: that module is built for macOS alone.
    let (x0, y0, x1, y1) = ends(s);
    let bound = if y0 == y1 {
        0
    } else {
        1 + lines_of(y0, y1).count + lines_of(x0, x1).count
    };
    assert!(whole.len() as u64 <= bound, "{s:?}: {bound}");
    let within =
        |v: i64, a: i64, b: i64| (a.min(b).div_euclid(32)..=a.max(b).div_euclid(32)).contains(&v);
    for &(i, j, c, a) in &whole {
        assert!(within(i, x0, x1) && within(j, y0, y1), "{s:?}: ({i}, {j})");
        assert!(c.abs() <= 32 && a.abs() <= 2047, "{s:?}: ({c}, {a})");
        assert_eq!(
            unpack_piece(pack_piece(i, j, c, a)),
            (i as i32, j as i32, c as i32, a as i32)
        );
    }
    assert_eq!(kernel_fits_32(s), walk_fits_32(s), "{s:?}: the narrow walk");
    let mut joined = Vec::new();
    let mut empty = false;
    for first in (0..cell_count(s)).step_by(ITEM_CELLS as usize) {
        assert_eq!(
            anchored_item_points(s, first, ITEM_CELLS),
            item_points(s, first, ITEM_CELLS),
            "{s:?} from {first}"
        );
        let mut item = Vec::new();
        item_pieces(s, first, ITEM_CELLS, |i, j, c, a| item.push((i, j, c, a)));
        for wide in [true, false] {
            if wide || walk_fits_32(s) {
                let (got, n, steps) = kernel_walk(s, first, wide, true);
                assert_eq!(got, item, "{s:?} from {first}, wide {wide}");
                assert_eq!(n as usize, item.len(), "{s:?} from {first}, wide {wide}");
                assert!(steps <= 2 * ITEM_CELLS);
                // The count kernel's pass: the scan places the emit's keys
                // by it, so it must be the emit's number, in no more steps.
                let (_, counted, count_steps) = kernel_walk(s, first, wide, false);
                assert_eq!(counted, n, "{s:?} from {first}, wide {wide}: the count");
                assert!(
                    count_steps <= steps,
                    "{s:?} from {first}: the count's steps"
                );
            }
        }
        empty |= item.is_empty();
        joined.extend(item);
    }
    assert!(joined == whole, "{s:?}: the items' pieces");
    empty
}

#[test]
fn kernel_walk_of_every_small_segment() {
    for x0 in (0..32).step_by(5) {
        for y0 in [0, 1, 7, 16, 31] {
            for x1 in -70..100 {
                for y1 in -40..73 {
                    check(&seg(x0, y0, x1, y1));
                }
            }
        }
    }
}

/// Long, flat, steep and corner-to-corner segments over R7's range, in all
/// directions, some of whose items emit nothing.
#[test]
fn kernel_walk_of_long_segments() {
    let mut rng = Rng(0x5eed_0034);
    let mut empty = 0;
    for n in 0..60_000 {
        let (x0, y0) = (rng.range(-LIMIT, LIMIT), rng.range(-LIMIT, LIMIT));
        let along = rng.range(-20_000, 20_000);
        let s = match n % 6 {
            0 => seg(x0, y0, x0 + along, y0 + rng.range(-20_000, 20_000)),
            1 => seg(x0, y0, x0 + along, y0 + rng.range(-3, 3)),
            2 => seg(x0, y0, x0 + rng.range(-3, 3), y0 + along),
            3 => seg(x0, y0, x0 + along, y0 + rng.range(-90, 90)),
            // Through lattice points, on the grid and half a pixel off it.
            4 => {
                let (m, t) = (rng.range(1, 5), rng.range(-120, 120));
                let (x, y) = (32 * (x0 / 32), 32 * (y0 / 32) + 16 * rng.range(0, 1));
                seg(x, y, x + 32 * t * m, y + 32 * t)
            }
            // Around the slope and the width the narrow walk ends at.
            _ => {
                let h = rng.range(1, 40);
                seg(x0, y0, x0 + 255 * h + rng.range(-2, 2), y0 + h)
            }
        };
        empty += usize::from(check(&s));
    }
    let l = LIMIT;
    for (x0, y0, x1, y1) in [
        (-l, -l, l, l),
        (l, -l, -l, l - 1),
        (-l, 0, l, 1),
        (l, 1, -l, 0),
        (-l, l, l, l - 31),
        (l, -l, -l, -l + 33),
        (-l, -l, l, -l + 1023),
        (-l, -l, l, -l + 1024),
        (-l, -l, -l, l),
        (l, l, l, -l),
        (-l, l, -l + 1023, -l),
        (8191, 0, 0, 32),
        (8192, 0, 0, 32),
    ] {
        empty += usize::from(check(&seg(x0, y0, x1, y1)));
    }
    assert!(
        empty > 10,
        "only {empty} segments have an item with no piece"
    );
}

/// Segments on both sides of the limits of a narrow band piece, |dx| <
/// 2^13 and |dx| ≤ 255·|dy|, in all four directions and from both ends,
/// from a pixel's corner (a whole row, so h = 32 and h·d² comes nearest
/// 2^31) and off it.
#[test]
fn kernel_walk_at_the_narrow_limits() {
    for (dx, dy, narrow) in [
        (8191, 32, true),
        (8192, 32, false),
        (8191, 1, true),
        (8192, 1, false),
        (8415, 33, true),
        (8416, 33, false),
        (10_200, 40, true),
        (10_201, 40, false),
    ] {
        for (x, y) in [(0, 0), (-5, -7)] {
            for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (x1, y1) = (x + sx * dx, y + sy * dy);
                for s in [seg(x, y, x1, y1), seg(x1, y1, x, y)] {
                    assert_eq!(kernel_fits_32(&s), narrow, "{s:?}");
                    check(&s);
                }
            }
        }
    }
}

/// Band pieces of every height on both sides of the slope up to which the
/// kernels count in closed form, in all four directions and from both ends,
/// off the pixel's corner by amounts that put the ends 1 to 32 from a column
/// line: the pairs (0, 0) come first and last there, and past the slope
/// between others too.
#[test]
fn kernel_walk_at_the_closed_counts_limit() {
    for h in 1..=32 {
        for dx in [
            33 * h,
            CLOSED_WIDTH * h - 1,
            CLOSED_WIDTH * h,
            CLOSED_WIDTH * h + 1,
        ] {
            for x in [0, 1, 15, 30, 31] {
                for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                    let y = if sy > 0 { 0 } else { 32 };
                    let (x1, y1) = (x + sx * dx, y + sy * h);
                    check(&seg(x, y, x1, y1));
                    check(&seg(x1, y1, x, y));
                }
            }
        }
    }
}

/// The largest d of R25 that takes 32 bits in a segment that does not fit
/// them otherwise: h·d² fits there for every h, and one more does not for
/// h = 32. `check` walks both sides, wide.
#[test]
fn the_narrow_square_is_the_largest() {
    assert!(u32::try_from(32 * NARROW_SQUARE * NARROW_SQUARE).is_ok());
    assert!(u32::try_from(32 * (NARROW_SQUARE + 1) * (NARROW_SQUARE + 1)).is_err());
    // From x = 32 − (NARROW_SQUARE mod 32), and one less, a column line lies
    // NARROW_SQUARE, and one more, from the band piece's left end.
    let x = 32 - NARROW_SQUARE % 32;
    for x in [x, x - 1] {
        for (y0, y1) in [(0, 32), (32, 0)] {
            check(&seg(x, y0, x + 12_000, y1));
            check(&seg(x + 12_000, y0, x, y1));
        }
    }
}

/// The kernel's range test, a wrapping one, against the model's on each
/// coordinate at 2^20 and one past it, and at the ends of i32, which no
/// prepared fill has.
#[test]
fn the_wrapping_range_test_is_the_models() {
    let m = 1 << 20;
    let inside = [-m, -m + 1, -1, 0, 1, m - 1, m];
    let outside = [
        i32::MIN,
        i32::MIN + 1,
        i32::MIN + m,
        -m - 1,
        m + 1,
        i32::MAX - m,
        i32::MAX,
    ];
    for v in inside.into_iter().chain(outside) {
        for at in 0..4 {
            let mut c = [0; 4];
            c[at] = v;
            let s = Segment {
                x0: c[0],
                y0: c[1],
                x1: c[2],
                y1: c[3],
            };
            assert_eq!(kernel_fits_32(&s), walk_fits_32(&s), "{s:?}");
            assert!(!(outside.contains(&v) && kernel_fits_32(&s)), "{s:?}");
        }
    }
}

/// The closed form of q against R26's text: the least i > p, tried in
/// turn, where T(p) = 0.
#[test]
fn the_cover_column_is_the_texts() {
    let mut rng = Rng(0x5eed_0026);
    let mut late = 0;
    for _ in 0..300_000 {
        let h = rng.range(1, 32);
        let xl = rng.range(-200, 200) + 32 * rng.range(-20, 20) * 1000;
        let width = [40, 3000, 40_000, 1 << 21][rng.range(0, 3) as usize];
        let xr = xl + rng.range(0, width);
        let b = Band {
            row: 0,
            sign: 1,
            h,
            xl,
            xr,
        };
        let p = xl.div_euclid(32);
        let q = if b.left_of(32 * p + 32) != b.left_of(32 * p) {
            p
        } else {
            let need = -(-(xr - xl)).div_euclid(h);
            (p + 1..)
                .find(|i| 64 * (32 * i - xl) + 1024 >= need)
                .expect("the left side grows with i")
        };
        assert_eq!(b.cover_column(), q, "{b:?}");
        late += usize::from(q > p + 1);
    }
    assert!(late > 1000, "only {late} covers past p + 1");
}
