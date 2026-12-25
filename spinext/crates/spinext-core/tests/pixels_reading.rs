// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Paint::pixels_reading` (design/028, section 4) against a count made from
//! the weights of `SPEC.md` R50 in two dimensions.
//!
//! Expected, from the design and R50 alone: a pixel of the footprint reads
//! the texel (U, V) if one of the four products of weights that go to that
//! texel is not 0. The pixels that read a texel of a rectangle anywhere in
//! the image are exactly the rectangle returned, and `None` is returned if
//! there is no such pixel. The rectangle need not meet the source, may be
//! empty, and may hold it.

use std::ops::RangeInclusive;

use spinext_core::limits::{MAX_IMAGE_DIMENSION, MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN};
use spinext_core::{ImageId, Paint, Rect, TexelRect};

/// SplitMix64: a fixed, seeded sequence.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn within(&mut self, range: RangeInclusive<i64>) -> i64 {
        let n = (range.end() - range.start() + 1) as u64;
        range.start() + (self.next() % n) as i64
    }
}

/// R50 at surface pixel (x, y) of the footprint: the four texels and the
/// weight of each, as the rule's sum pairs them.
fn weights(p: &Paint, x: i64, y: i64) -> [(i64, i64, i64); 4] {
    let s = 1i64 << p.m;
    let r = p.source;
    let (u0, v0) = (i64::from(r.u0), i64::from(r.v0));
    let (w, h) = (i64::from(r.u1) - u0, i64::from(r.v1) - v0);
    let clamp = |k: i64, n: i64| k.max(0).min(n - 1);
    let nx = 2 * (x - i64::from(p.ax)) + 1 - s;
    let ny = 2 * (y - i64::from(p.ay)) + 1 - s;
    let (i, j) = (nx.div_euclid(2 * s), ny.div_euclid(2 * s));
    let (wx, wy) = (nx - 2 * s * i, ny - 2 * s * j);
    // At S = 1 both are 0 by the rule's last sentence.
    let (cu0, cu1) = (u0 + clamp(i, w), u0 + clamp(i + 1, w));
    let (cv0, cv1) = (v0 + clamp(j, h), v0 + clamp(j + 1, h));
    [
        (cu0, cv0, (2 * s - wx) * (2 * s - wy)),
        (cu1, cv0, wx * (2 * s - wy)),
        (cu0, cv1, (2 * s - wx) * wy),
        (cu1, cv1, wx * wy),
    ]
}

fn reads(p: &Paint, x: i64, y: i64, c: &TexelRect) -> bool {
    weights(p, x, y).iter().any(|&(u, v, weight)| {
        weight != 0
            && i64::from(c.u0) <= u
            && u < i64::from(c.u1)
            && i64::from(c.v0) <= v
            && v < i64::from(c.v1)
    })
}

fn footprint(p: &Paint) -> (i64, i64, i64, i64) {
    let r = p.source;
    let (x, y) = (i64::from(p.ax), i64::from(p.ay));
    let side = |a: u32, b: u32| i64::from(b - a) << p.m;
    (x, y, x + side(r.u0, r.u1), y + side(r.v0, r.v1))
}

/// Counts over the whole footprint and compares.
fn check(p: &Paint, c: TexelRect) -> bool {
    let (x0, y0, x1, y1) = footprint(p);
    let mut bounds: Option<(i64, i64, i64, i64)> = None;
    let mut count = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if reads(p, x, y, &c) {
                let b = bounds.get_or_insert((x, y, x + 1, y + 1));
                *b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
                count += 1;
            }
        }
    }
    let expected = bounds.map(|(x0, y0, x1, y1)| {
        assert_eq!(count, (x1 - x0) * (y1 - y0), "not a rectangle: {p:?} {c:?}");
        Rect::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32)
    });
    assert_eq!(p.pixels_reading(c), expected, "{p:?} {c:?}");
    expected.is_some()
}

/// A changed rectangle about the source: inside it, across its edges, away
/// from it, holding it, or empty.
fn changed_near(rng: &mut Rng, s: TexelRect) -> TexelRect {
    let edge = |rng: &mut Rng, a: u32, b: u32| {
        rng.within(i64::from(a.saturating_sub(3))..=i64::from(b + 3)) as u32
    };
    let (mut u0, mut u1) = (edge(rng, s.u0, s.u1), edge(rng, s.u0, s.u1));
    let (mut v0, mut v1) = (edge(rng, s.v0, s.v1), edge(rng, s.v0, s.v1));
    // One in eight is left as drawn, and so may be empty or inverted.
    if rng.within(0..=7) != 0 {
        (u0, u1) = (u0.min(u1), u0.max(u1).max(u0.min(u1) + 1));
        (v0, v1) = (v0.min(v1), v0.max(v1).max(v0.min(v1) + 1));
    }
    TexelRect::new(u0, v0, u1, v1)
}

#[test]
fn equals_the_count_on_generated_paints() {
    let mut rng = Rng(0x0280_0001);
    for m in 0..=MAX_PAINT_ENLARGEMENT {
        // At most this many texels a side, so that a footprint is at most
        // 2^9 pixels a side.
        let side = (512i64 >> m).clamp(2, 12);
        let cases = if m < 6 { 220 } else { 40 };
        let mut some = 0;
        for _ in 0..cases {
            let (u0, v0) = (rng.within(0..=9) as u32, rng.within(0..=9) as u32);
            let (w, h) = (rng.within(1..=side) as u32, rng.within(1..=side) as u32);
            let p = Paint {
                instance: rng.within(0..=9) as u32,
                image: ImageId(3),
                source: TexelRect::new(u0, v0, u0 + w, v0 + h),
                ax: rng.within(-600..=600) as i32,
                ay: rng.within(-600..=600) as i32,
                m,
                opaque: rng.within(0..=1) == 1,
            };
            let c = changed_near(&mut rng, p.source);
            some += usize::from(check(&p, c));
            // The source itself, and the whole of any image, read the
            // footprint.
            let (x0, y0, x1, y1) = footprint(&p);
            let whole = Some(Rect::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32));
            assert_eq!(p.pixels_reading(p.source), whole);
            let all = TexelRect::new(0, 0, MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION);
            assert_eq!(p.pixels_reading(all), whole);
        }
        // Both answers are seen at each m.
        assert!(some * 8 > cases && some < cases, "m {m}: {some} of {cases}");
    }
}

/// The largest sources, enlargements and origins R7 lets through, where the
/// footprint is too large to count: the pixels along both sides of each edge
/// returned are counted instead, and a band through the whole length.
#[test]
fn equals_the_count_at_the_limits() {
    let mut rng = Rng(0x0280_0002);
    let last = MAX_IMAGE_DIMENSION;
    for k in 0..400 {
        let m = if k % 2 == 0 {
            MAX_PAINT_ENLARGEMENT
        } else {
            rng.within(0..=8) as u8
        };
        let origin = |rng: &mut Rng| match rng.within(0..=2) {
            0 => -MAX_PAINT_ORIGIN,
            1 => MAX_PAINT_ORIGIN,
            _ => rng.within(-99_999..=99_999) as i32,
        };
        let from = rng.within(0..=5) as u32;
        let p = Paint {
            instance: 0,
            image: ImageId(0),
            source: TexelRect::new(from, 0, last - rng.within(0..=5) as u32, last),
            ax: origin(&mut rng),
            ay: origin(&mut rng),
            m,
            opaque: false,
        };
        let pick = |rng: &mut Rng| {
            let a = match rng.within(0..=2) {
                0 => rng.within(0..=9) as u32,
                1 => last - rng.within(1..=9) as u32,
                _ => rng.within(0..=i64::from(last) - 1) as u32,
            };
            (a, (a + rng.within(1..=40) as u32).min(last))
        };
        let ((u0, u1), (v0, v1)) = (pick(&mut rng), pick(&mut rng));
        let c = TexelRect::new(u0, v0, u1, v1);
        let got = p.pixels_reading(c);
        let (fx0, fy0, fx1, fy1) = footprint(&p);
        let Some(got) = got else {
            // Then no texel of it is in the source.
            assert!(u1 <= p.source.u0 || u0 >= p.source.u1, "{p:?} {c:?}");
            continue;
        };
        let g = [got.x0, got.y0, got.x1, got.y1].map(i64::from);
        let near = |a: i64, b: i64| (a - 2..a + 2).chain(b - 2..b + 2);
        for y in near(g[1], g[3]) {
            for x in near(g[0], g[2]) {
                if x < fx0 || x >= fx1 || y < fy0 || y >= fy1 {
                    continue;
                }
                let inside = g[0] <= x && x < g[2] && g[1] <= y && y < g[3];
                assert_eq!(reads(&p, x, y, &c), inside, "{p:?} {c:?} at {x}, {y}");
            }
        }
        assert!(fx0 <= g[0] && g[0] < g[2] && g[2] <= fx1, "{p:?} {c:?}");
        assert!(fy0 <= g[1] && g[1] < g[3] && g[3] <= fy1, "{p:?} {c:?}");
        // Steps across the footprint: nothing far away reads it.
        for _ in 0..50 {
            let (x, y) = (rng.within(fx0..=fx1 - 1), rng.within(fy0..=fy1 - 1));
            let inside = g[0] <= x && x < g[2] && g[1] <= y && y < g[3];
            assert_eq!(reads(&p, x, y, &c), inside, "{p:?} {c:?} at {x}, {y}");
        }
    }
}
