// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checks 2 to 6: raster values, P1, P2, P3 with R35, and P4 (R47 items
//! 2 to 6).

use spinext_core::limits::{MAX_PREPARED_COORDINATE, MAX_SEGMENTS_PER_FILL, SUBPIXELS_PER_PIXEL};
use spinext_core::{Error, FillRule, PreparedFill, RasterValue, Renderer, Segment, SurfaceSize};

use super::geometry::{self, Box2, Seg};
use super::{Check, Recorder, Report, Rng, observe_coverage, raster_value_of, rasterize, release};
use crate::fixtures::{self, examples};

/// Seeded closed polygons with integer subpixel vertices, for the
/// property checks that need no expected value beyond the property.
fn seeded_fills(seed: u64, count: usize) -> Vec<(String, PreparedFill)> {
    let mut rng = Rng::new(seed);
    (0..count)
        .map(|n| {
            let mut segments = Vec::new();
            for _ in 0..rng.range(1, 2) {
                let span = [20, 70, 200][rng.below(3)];
                let (cx, cy) = (rng.range(-150, 150), rng.range(-150, 150));
                let verts: Vec<(i32, i32)> = (0..rng.range(3, 7))
                    .map(|_| {
                        (
                            (cx + rng.range(-span, span)) as i32,
                            (cy + rng.range(-span, span)) as i32,
                        )
                    })
                    .collect();
                segments.extend(closed(&verts));
            }
            let rule = if rng.below(2) == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            (
                format!("seeded polygon {seed:#x}/{n}"),
                PreparedFill { segments, rule },
            )
        })
        .collect()
}

/// The closed polygon through `verts`, dropping zero-length segments.
fn closed(verts: &[(i32, i32)]) -> Vec<Segment> {
    (0..verts.len())
        .filter_map(|k| {
            let (a, b) = (verts[k], verts[(k + 1) % verts.len()]);
            (a != b).then(|| Segment::new(a.0, a.1, b.0, b.1))
        })
        .collect()
}

/// Check 2: the raster fixtures; section 9's raster values and the
/// coverage it states (R31 to R33); and rasterization's errors (R7).
pub fn check_raster_values(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::RasterValues);

    for case in fixtures::raster_cases() {
        rec.case();
        let name = format!("raster fixture {}", case.name);
        if let Some(v) = raster_value_of(&mut rec, r, "R29", &name, &case.fill) {
            compare_values(&mut rec, "R29", &name, &case.value, &v);
        }
    }

    for ex in examples::raster_examples() {
        rec.case();
        let name = format!("example {}", ex.name);
        let fill = ex.prepared(ex.fill.rule);
        if let Some(v) = raster_value_of(&mut rec, r, "R29", &name, &fill) {
            compare_values(&mut rec, "R29", &name, &ex.value, &v);
        }
        for row in &ex.coverage {
            rec.case();
            let rule_name = match row.rule {
                FillRule::NonZero => "R32",
                FillRule::EvenOdd => "R33",
            };
            let case = format!("example {} row {} {:?}", ex.name, row.row, row.rule);
            let Some(id) = rasterize(&mut rec, r, rule_name, &case, &ex.prepared(row.rule)) else {
                continue;
            };
            let w = row.coverage.len() as u32;
            let size = SurfaceSize::new(w, row.row as u32 + 1);
            if let Some(cov) = observe_coverage(&mut rec, r, &case, id, size, (0, 0)) {
                let got = &cov[(row.row as usize * w as usize)..][..w as usize];
                rec.expect_eq(rule_name, &case, &row.coverage.as_slice(), &got);
            }
            release(&mut rec, r, rule_name, &case, id);
        }
    }

    // R7 and R20: a prepared vertex beyond 2^20 subpixels.
    let m = MAX_PREPARED_COORDINATE;
    for (x, y) in [(m + 1, 0), (0, -m - 1)] {
        rec.case();
        let fill = PreparedFill {
            segments: vec![Segment::new(0, 0, 32, 32), Segment::new(32, 32, x, y)],
            rule: FillRule::NonZero,
        };
        expect_rasterize_error(
            &mut rec,
            r,
            "R7",
            &format!("prepared vertex ({x}, {y})"),
            &fill,
            Error::PreparedVertexOutOfRange {
                x: x.into(),
                y: y.into(),
            },
        );
    }
    // R7 and R21: more than 2^20 segments.
    rec.case();
    let fill = PreparedFill {
        segments: vec![Segment::new(0, 0, 0, 32); MAX_SEGMENTS_PER_FILL + 1],
        rule: FillRule::NonZero,
    };
    expect_rasterize_error(
        &mut rec,
        r,
        "R7",
        "2^20 + 1 prepared segments",
        &fill,
        Error::TooManySegments {
            count: MAX_SEGMENTS_PER_FILL + 1,
        },
    );

    rec.finish()
}

fn expect_rasterize_error(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    fill: &PreparedFill,
    error: Error,
) {
    match r.rasterize(fill) {
        Err(e) => {
            rec.expect_eq(rule, case, &error, &e);
        }
        Ok(id) => {
            rec.fail(rule, case, format!("error {error:?}"), "a raster");
            release(rec, r, rule, case, id);
        }
    }
}

/// Records a failure if two raster values differ, naming the first
/// differing pixels.
fn compare_values(
    rec: &mut Recorder,
    rule: &'static str,
    case: &str,
    expected: &RasterValue,
    actual: &RasterValue,
) {
    if expected == actual {
        return;
    }
    let mut diffs = Vec::new();
    for (i, j, _, _) in expected.iter().chain(actual.iter()) {
        let (e, a) = (expected.get(i, j), actual.get(i, j));
        if e != a && !diffs.iter().any(|&(di, dj, _, _)| (di, dj) == (i, j)) {
            diffs.push((i, j, e, a));
        }
        if diffs.len() == 3 {
            break;
        }
    }
    let shown: Vec<String> = diffs
        .iter()
        .map(|(i, j, e, a)| format!("({i}, {j}): expected {e:?}, got {a:?}"))
        .collect();
    rec.fail(
        rule,
        case,
        format!("{} nonzero pixels", expected.len()),
        format!("{} nonzero pixels; {}", actual.len(), shown.join("; ")),
    );
}

/// Check 3 (P1): each raster fixture with its segments shuffled, and
/// reversed, gives the fixture's raster value.
pub fn check_p1_order(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::P1Order);
    let mut rng = Rng::new(0x5EED_0301);
    for case in fixtures::raster_cases() {
        let mut shuffled = case.fill.clone();
        rng.shuffle(&mut shuffled.segments);
        let mut reversed = case.fill.clone();
        reversed.segments.reverse();
        for (how, fill) in [("shuffled", shuffled), ("reversed", reversed)] {
            rec.case();
            let name = format!("raster fixture {} {how}", case.name);
            if let Some(v) = raster_value_of(&mut rec, r, "P1", &name, &fill) {
                compare_values(&mut rec, "P1", &name, &case.value, &v);
            }
        }
    }
    rec.finish()
}

/// Subpixels per pixel (R2), at the width of [`Seg`]'s coordinates.
const SUB: i64 = SUBPIXELS_PER_PIXEL as i64;

/// The range of whole-pixel offsets d with lo + 32·d ≥ −2^20 and
/// hi + 32·d ≤ 2^20, intersected with [−limit, limit].
fn offset_range(lo: i64, hi: i64, limit: i64) -> (i64, i64) {
    let m = i64::from(MAX_PREPARED_COORDINATE);
    let ceil_div = |a: i64| -(-a).div_euclid(SUB);
    (
        ceil_div(-m - lo).max(-limit),
        (m - hi).div_euclid(SUB).min(limit),
    )
}

/// Check 4 (P2): each raster fixture with its vertices moved by whole
/// pixels gives the fixture's raster value moved by the same amount.
pub fn check_p2_translation(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::P2Translation);
    let mut rng = Rng::new(0x5EED_0401);
    for case in fixtures::raster_cases() {
        let segs: Vec<Seg> = case.fill.segments.iter().map(|&s| s.into()).collect();
        let Some((x0, y0, x1, y1)) = geometry::bounds(&segs) else {
            continue;
        };
        let (dx_lo, dx_hi) = offset_range(x0, x1, 2000);
        let (dy_lo, dy_hi) = offset_range(y0, y1, 2000);
        if dx_lo > dx_hi || dy_lo > dy_hi {
            continue;
        }
        for _ in 0..2 {
            rec.case();
            let dx = rng.range(dx_lo, dx_hi) as i32;
            let dy = rng.range(dy_lo, dy_hi) as i32;
            let moved = PreparedFill {
                segments: case
                    .fill
                    .segments
                    .iter()
                    .map(|s| s.translated_pixels(dx, dy))
                    .collect(),
                rule: case.fill.rule,
            };
            let name = format!("raster fixture {} moved by ({dx}, {dy})", case.name);
            if let Some(v) = raster_value_of(&mut rec, r, "P2", &name, &moved) {
                compare_values(&mut rec, "P2", &name, &case.value.translated(dx, dy), &v);
            }
        }
    }
    rec.finish()
}

/// The largest surface side check 5 renders.
const MAX_OBSERVED_SIDE: i64 = 80;

/// Check 5 (P3 and R35). For each raster fixture and seeded polygon
/// small enough to render whole: every row of the raster value has covers
/// summing to zero (P3); rendered with a one-pixel margin, coverage is 0
/// outside the bounding box of the prepared vertices (P3); and every
/// pixel whose open square no prepared segment meets has coverage 255 or
/// 0 as R35 gives from the winding number at its centre.
pub fn check_p3_r35_coverage(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::P3R35Coverage);
    let mut cases: Vec<(String, PreparedFill)> = fixtures::raster_cases()
        .iter()
        .map(|c| (format!("raster fixture {}", c.name), c.fill.clone()))
        .collect();
    cases.extend(seeded_fills(0x5EED_0501, 30));

    for (name, fill) in &cases {
        let segs: Vec<Seg> = fill.segments.iter().map(|&s| s.into()).collect();
        let Some((bx0, by0, bx1, by1)) = geometry::bounds(&segs) else {
            continue;
        };
        // Pixel range touched by the bounding box, plus a margin of one.
        let (px0, py0) = (bx0.div_euclid(SUB) - 1, by0.div_euclid(SUB) - 1);
        let (px1, py1) = (
            (bx1 + SUB - 1).div_euclid(SUB) + 1,
            (by1 + SUB - 1).div_euclid(SUB) + 1,
        );
        let (w, h) = (px1 - px0, py1 - py0);
        if w > MAX_OBSERVED_SIDE || h > MAX_OBSERVED_SIDE {
            continue;
        }
        rec.case();

        let Some(id) = rasterize(&mut rec, r, "P3", name, fill) else {
            continue;
        };
        match r.raster_value(id) {
            Ok(v) => {
                let mut rows: std::collections::BTreeMap<i32, i128> = Default::default();
                for (_, j, c, _) in v.iter() {
                    *rows.entry(j).or_default() += i128::from(c);
                }
                for (j, sum) in rows {
                    if sum != 0 {
                        rec.fail("P3", format!("{name} row {j}"), "covers summing to 0", sum);
                    }
                }
            }
            Err(e) => rec.fail("P3", name, "a raster value", format!("error: {e}")),
        }

        // Surface pixel (x, y) shows raster pixel (x + px0, y + py0).
        let size = SurfaceSize::new(w as u32, h as u32);
        let offset = (-px0 as i32, -py0 as i32);
        let cov = observe_coverage(&mut rec, r, name, id, size, offset);
        release(&mut rec, r, "P3", name, id);
        let Some(cov) = cov else {
            continue;
        };

        let mut met = vec![false; (w * h) as usize];
        for s in &segs {
            let (i0, i1) = (
                s.x0.min(s.x1).div_euclid(SUB),
                s.x0.max(s.x1).div_euclid(SUB),
            );
            let (j0, j1) = (
                s.y0.min(s.y1).div_euclid(SUB),
                s.y0.max(s.y1).div_euclid(SUB),
            );
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let open = Box2 {
                        x0: SUB * i,
                        y0: SUB * j,
                        x1: SUB * i + SUB,
                        y1: SUB * j + SUB,
                        open: true,
                    };
                    if geometry::meets(*s, open) {
                        met[((j - py0) * w + (i - px0)) as usize] = true;
                    }
                }
            }
        }
        let (mut p3_bad, mut r35_bad) = (Vec::new(), Vec::new());
        for y in 0..h {
            for x in 0..w {
                let (i, j) = (x + px0, y + py0);
                let got = cov[(y * w + x) as usize];
                let outside = SUB * (i + 1) <= bx0
                    || SUB * i >= bx1
                    || SUB * (j + 1) <= by0
                    || SUB * j >= by1;
                if outside && got != 0 {
                    p3_bad.push((i, j, got));
                }
                if !met[(y * w + x) as usize] {
                    let wn = geometry::winding(&segs, SUB * i + SUB / 2, SUB * j + SUB / 2);
                    let filled = match fill.rule {
                        FillRule::NonZero => wn != 0,
                        FillRule::EvenOdd => wn % 2 != 0,
                    };
                    let want = if filled { 255 } else { 0 };
                    if got != want {
                        r35_bad.push((i, j, wn, want, got));
                    }
                }
            }
        }
        if !p3_bad.is_empty() {
            rec.fail(
                "P3",
                name,
                "coverage 0 outside the prepared bounding box",
                format!(
                    "{} pixels nonzero, e.g. (i, j, coverage) {:?}",
                    p3_bad.len(),
                    &p3_bad[..p3_bad.len().min(3)]
                ),
            );
        }
        if !r35_bad.is_empty() {
            rec.fail(
                "R35",
                name,
                "coverage 0 or 255 by winding where no segment meets the open square",
                format!(
                    "{} pixels wrong, e.g. (i, j, winding, expected, got) {:?}",
                    r35_bad.len(),
                    &r35_bad[..r35_bad.len().min(3)]
                ),
            );
        }
    }
    rec.finish()
}

/// Splits a prepared fill into closed loops of consecutive segments, or
/// `None` if its segments do not chain that way.
fn loops(segments: &[Segment]) -> Option<Vec<Vec<Segment>>> {
    let mut out = Vec::new();
    let mut current: Vec<Segment> = Vec::new();
    for &s in segments {
        if let Some(last) = current.last()
            && (last.x1, last.y1) != (s.x0, s.y0)
        {
            return None;
        }
        current.push(s);
        if (s.x1, s.y1) == (current[0].x0, current[0].y0) {
            out.push(std::mem::take(&mut current));
        }
    }
    current.is_empty().then_some(out)
}

/// Splits `fill` along a chord of its first loop with at least four
/// vertices: from vertex 0 to the middle vertex. Returns the two parts,
/// the second holding the chord's reverse, or `None` when no such chord
/// exists.
fn split(fill: &PreparedFill) -> Option<(PreparedFill, PreparedFill)> {
    let all = loops(&fill.segments)?;
    let k = all.iter().position(|l| l.len() >= 4)?;
    let l = &all[k];
    let mid = l.len() / 2;
    let (a, b) = ((l[0].x0, l[0].y0), (l[mid].x0, l[mid].y0));
    if a == b {
        return None;
    }
    let chord = Segment::new(b.0, b.1, a.0, a.1);
    let mut first: Vec<Segment> = l[..mid].to_vec();
    first.push(chord);
    let mut second: Vec<Segment> = l[mid..].to_vec();
    second.push(chord.reversed());
    for (n, other) in all.iter().enumerate() {
        if n != k {
            first.extend_from_slice(other);
        }
    }
    Some((
        PreparedFill {
            segments: first,
            rule: fill.rule,
        },
        PreparedFill {
            segments: second,
            rule: fill.rule,
        },
    ))
}

/// Check 6 (P4): a polygon split along a chord, the chord traversed once
/// in each part, gives raster values summing to the whole polygon's: the
/// fixture's value for raster fixtures, and the renderer's own value of
/// the whole for seeded polygons.
pub fn check_p4_shared_edges(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::P4SharedEdges);
    let mut cases: Vec<(String, PreparedFill, Option<RasterValue>)> = fixtures::raster_cases()
        .iter()
        .map(|c| {
            (
                format!("raster fixture {}", c.name),
                c.fill.clone(),
                Some(c.value.clone()),
            )
        })
        .collect();
    cases.extend(
        seeded_fills(0x5EED_0601, 30)
            .into_iter()
            .map(|(n, f)| (n, f, None)),
    );
    for (name, fill, expected) in cases {
        let Some((first, second)) = split(&fill) else {
            continue;
        };
        rec.case();
        let whole = match expected {
            Some(v) => v,
            None => match raster_value_of(&mut rec, r, "P4", &name, &fill) {
                Some(v) => v,
                None => continue,
            },
        };
        let a = raster_value_of(&mut rec, r, "P4", &format!("{name} part 1"), &first);
        let b = raster_value_of(&mut rec, r, "P4", &format!("{name} part 2"), &second);
        if let (Some(a), Some(b)) = (a, b) {
            compare_values(&mut rec, "P4", &format!("{name} split"), &whole, &(&a + &b));
        }
    }
    rec.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_range_keeps_vertices_in_limits() {
        let m = i64::from(MAX_PREPARED_COORDINATE);
        let (lo, hi) = offset_range(m - 40, m, 2000);
        assert_eq!(hi, 0);
        assert_eq!(lo, -2000);
        let (lo, hi) = offset_range(-m + 5, -m + 100, 2000);
        assert_eq!(lo, 0);
        assert!(hi > 0);
        let (lo, _) = offset_range(-m + 33, 0, 2000);
        assert_eq!(lo, -1);
        assert!(-m + 33 - 32 >= -m);
    }

    #[test]
    fn split_preserves_edges() {
        let fill = PreparedFill {
            segments: closed(&[(0, 0), (64, 0), (64, 64), (0, 64)]),
            rule: FillRule::NonZero,
        };
        let (a, b) = split(&fill).unwrap();
        assert_eq!(a.segments.len() + b.segments.len(), 6);
        assert!(a.segments.contains(&Segment::new(64, 64, 0, 0)));
        assert!(b.segments.contains(&Segment::new(0, 0, 64, 64)));
        assert!(loops(&a.segments).is_some());
        assert!(loops(&b.segments).is_some());
        assert!(loops(&[Segment::new(0, 0, 1, 1)]).is_none());
    }
}
