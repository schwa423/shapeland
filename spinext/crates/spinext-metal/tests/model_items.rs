// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Count and emit per item in the staged model (design/008, "Rasterize
//! count and emit, bounded work per thread"), against a reference
//! written here from SPEC R3 and R23 to R26 and against the model's walk
//! of whole segments.
//!
//! For every segment of an exhaustive small grid (start points at
//! chosen subpixels of one pixel, on and off the grid lines, end points
//! at every subpixel of a window about 3.5 pixels across, so vertical,
//! horizontal, near-horizontal and diagonal segments in both directions
//! and segments through grid corners), and for generated long segments
//! up to R7's coordinate limit, at B = 1, 2, 3 and `ITEM_CELLS` cells
//! per item:
//!
//! - the major axis and the cell count are design/008's;
//! - the start state at each cell is the reference walk's state at its
//!   major line: the cut point there, the major lines consumed (the
//!   cell's index) and the minor lines whose parameter is at most the
//!   line's;
//! - each item's points are the reference's ends of its band pieces
//!   (R24): with the major axis y its cells, so that consecutive items
//!   share their boundary point, and with the major axis x those that
//!   enter its columns, so that consecutive items share a point or a band
//!   piece; the last item ends at (x1, y1);
//! - each item has at most 2·B pieces, and may have none: the pairs of
//!   R26 other than (0, 0) of its band pieces, or with the major axis x
//!   those in its columns; its count equals the pieces it emits; the
//!   items number ⌈cells / B⌉;
//! - the items' pieces, concatenated, equal the whole segment's walk;
//! - at B = `ITEM_CELLS`, a segment's items are its first cells 0, B,
//!   2B and so on, none for a horizontal segment.
//!
//! For batches of the hand-made fills of `model_batch.rs`, of long
//! segments across 1280 × 800, of the generated sequences and of the
//! multi-app scenes: the batch's item table is its segments' items in
//! order, the per-item counts are the items' pieces, and emit per item
//! gives the emitted buffer, the sorted buffer and the pool of the
//! per-segment emit, byte for byte.

mod common;
mod stage_check;

use core::cmp::Ordering;

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use spinext_core::PreparedFill;
use spinext_core::layout::{BatchItem, ITEM_CELLS, Segment as LayoutSegment};
use spinext_metal::model::batch::{batch_tables, emit_batch, reduce_batch, sort_batch};
use spinext_metal::model::rasterize;
use spinext_metal::model::testing::{
    FillSegments, MajorAxis, PoolBuffers, batch_items, cell_count, cell_start, count_item_pieces,
    emit_batch_items, item_counts, item_pieces, item_points, major_axis, rasterize_batch,
    segment_items, segment_pieces,
};
use stage_check::{hand_fill_batches, long_fill_batches, long_fills};

/// R7's largest prepared coordinate.
const LIMIT: i64 = 1 << 20;

// ------------------------------------------------------------ reference

/// The multiples of 32 strictly between `a` and `b`, in order from `a`.
fn lines(a: i64, b: i64) -> Vec<i64> {
    let mut out = Vec::new();
    if b > a {
        let mut v = 32 * (a.div_euclid(32) + 1);
        while v < b {
            out.push(v);
            v += 32;
        }
    } else if b < a {
        let mut v = 32 * (a - 1).div_euclid(32);
        while v > b {
            out.push(v);
            v -= 32;
        }
    }
    out
}

/// R3's rhu(n, d).
fn rhu(n: i64, d: i64) -> i64 {
    if d < 0 {
        rhu(-n, -d)
    } else {
        (2 * n + d).div_euclid(2 * d)
    }
}

/// A point of the segment on a grid line: its parameter num / den (den >
/// 0), its point, and whether it is on a row line, a column line or both
/// (a lattice point).
#[derive(Clone, Copy, Debug)]
struct Cut {
    num: i128,
    den: i128,
    x: i64,
    y: i64,
    row: bool,
    column: bool,
}

impl Cut {
    fn order(&self, other: &Cut) -> Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// The points of `s` on grid lines in order of parameter, a row and a
/// column line's of equal parameter merged into one.
fn reference_cuts(s: &LayoutSegment) -> Vec<Cut> {
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    let (dx, dy) = (x1 - x0, y1 - y0);
    let mut cuts: Vec<Cut> = lines(y0, y1)
        .into_iter()
        .map(|yy| Cut {
            num: i128::from((yy - y0) * dy.signum()),
            den: i128::from(dy.abs()),
            x: rhu(x0 * (y1 - yy) + x1 * (yy - y0), dy),
            y: yy,
            row: true,
            column: false,
        })
        .collect();
    if dx != 0 {
        cuts.extend(lines(x0, x1).into_iter().map(|xx| Cut {
            num: i128::from((xx - x0) * dx.signum()),
            den: i128::from(dx.abs()),
            x: xx,
            y: rhu(y0 * (x1 - xx) + y1 * (xx - x0), dx),
            row: false,
            column: true,
        }));
    }
    cuts.sort_by(Cut::order);
    let mut merged: Vec<Cut> = Vec::with_capacity(cuts.len());
    for c in cuts {
        match merged.last_mut() {
            Some(m) if m.order(&c) == Ordering::Equal => {
                let (row, column) = if m.row { (*m, c) } else { (c, *m) };
                *m = Cut {
                    x: column.x,
                    y: row.y,
                    row: true,
                    column: true,
                    ..*m
                };
            }
            _ => merged.push(c),
        }
    }
    merged
}

/// R24: the ends of `s`'s band pieces, from (x0, y0) to (x1, y1), each
/// cut taken from the segment's upper end as the text says.
fn reference_points(s: &LayoutSegment) -> Vec<(i64, i64)> {
    let start = (i64::from(s.x0), i64::from(s.y0));
    let end = (i64::from(s.x1), i64::from(s.y1));
    let (top, bottom) = if start.1 < end.1 {
        (start, end)
    } else {
        (end, start)
    };
    let mut out = vec![start];
    out.extend(lines(start.1, end.1).into_iter().map(|y| {
        let x = top.0 + rhu((bottom.0 - top.0) * (y - top.1), bottom.1 - top.1);
        (x, y)
    }));
    out.push(end);
    out
}

/// R25 and R26: (i, j, cover, area) of the band piece `a` → `b` for each
/// column where the pair is not (0, 0), by increasing column when `right`
/// and by decreasing column otherwise. Its sign is R24's: +1 going down.
fn reference_band(a: (i64, i64), b: (i64, i64), right: bool) -> Vec<(i64, i64, i64, i64)> {
    let ((xa, ya), (xb, yb)) = (a, b);
    let (sign, h) = ((yb - ya).signum(), (yb - ya).abs());
    let (xl, xr) = (xa.min(xb), xa.max(xb));
    let w = xr - xl;
    let k = |c: i64| {
        if c <= xl {
            0
        } else if c >= xr {
            h * w + 2 * h * (c - xr)
        } else {
            (h * (c - xl) * (c - xl)).div_euclid(w)
        }
    };
    let t = |i: i64| k(32 * i + 32) - k(32 * i);
    let p = xl.div_euclid(32);
    let r = -(-xr).div_euclid(32);
    let mut q = p;
    if t(p) == 0 {
        let steepness = -(-w).div_euclid(h);
        q = p + 1;
        while 64 * (32 * q - xl) + 1024 < steepness {
            q += 1;
        }
    }
    let mut out: Vec<_> = (p..=r)
        .map(|i| {
            let cover = if i == q { sign * h } else { 0 };
            let area = if i < q {
                -sign * t(i)
            } else {
                sign * (64 * h - t(i))
            };
            (i, ya.min(yb).div_euclid(32), cover, area)
        })
        .filter(|&(_, _, cover, area)| (cover, area) != (0, 0))
        .collect();
    if !right {
        out.reverse();
    }
    out
}

/// The whole segment's pieces, as the model's per-segment walk gives
/// them.
fn whole_pieces(s: &LayoutSegment) -> Vec<(i64, i64, i64, i64)> {
    let mut out = Vec::new();
    segment_pieces(s, |px, py, cover, area| out.push((px, py, cover, area)));
    out
}

// ------------------------------------------------------- one segment

/// Checks the items of `s` at each B of `bs` against the reference; see
/// the module's documentation. Returns how many of them have no piece.
#[track_caller]
fn check_segment(s: LayoutSegment, bs: &[u32]) -> usize {
    let what = format!("{s:?}");
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    let (dx, dy) = (x1 - x0, y1 - y0);
    let axis = major_axis(&s);
    let want_axis = if dy.abs() >= dx.abs() {
        MajorAxis::Y
    } else {
        MajorAxis::X
    };
    assert_eq!(axis, want_axis, "{what}: major axis");
    let cells = cell_count(&s);
    if dy == 0 {
        assert_eq!(cells, 0, "{what}: a horizontal segment's cells");
        assert!(
            segment_items(&s, 3).is_empty(),
            "{what}: a horizontal segment's items"
        );
        return 0;
    }
    let major_lines = match axis {
        MajorAxis::Y => lines(y0, y1),
        MajorAxis::X => lines(x0, x1),
    };
    assert_eq!(cells as usize, major_lines.len() + 1, "{what}: cells");

    let cuts = reference_cuts(&s);
    let mut points = vec![(x0, y0)];
    points.extend(cuts.iter().map(|c| (c.x, c.y)));
    points.push((x1, y1));
    // The index in `points` of each major line's cut, in travel order.
    let major_at: Vec<usize> = cuts
        .iter()
        .enumerate()
        .filter(|(_, c)| match axis {
            MajorAxis::Y => c.row,
            MajorAxis::X => c.column,
        })
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(major_at.len(), major_lines.len(), "{what}: reference");

    let mut minors = Vec::with_capacity(cells as usize);
    for c in 0..cells {
        let st = cell_start(&s, c);
        let (point, minor) = if c == 0 {
            ((x0, y0), 0)
        } else {
            let i = major_at[c as usize - 1];
            let minor = cuts[..i]
                .iter()
                .filter(|k| match axis {
                    MajorAxis::Y => k.column,
                    MajorAxis::X => k.row,
                })
                .count();
            (points[i], minor as u32)
        };
        assert_eq!((st.x, st.y), point, "{what}: cell {c}'s start point");
        assert_eq!(st.major, c, "{what}: cell {c}'s major lines consumed");
        assert_eq!(st.minor, minor, "{what}: cell {c}'s minor lines consumed");
        minors.push(minor as usize);
    }

    let right = dx >= 0;
    let ends = reference_points(&s);
    let mut want_whole = Vec::new();
    // Where each band piece's pieces start in `want_whole`.
    let mut band_at = vec![0];
    for w in ends.windows(2) {
        want_whole.extend(reference_band(w[0], w[1], right));
        band_at.push(want_whole.len());
    }
    let whole = whole_pieces(&s);
    assert!(
        whole == want_whole,
        "{what}: the segment's pieces differ from R26's"
    );
    // With the major axis x a cell is a column; `along` counts them from
    // the segment's start, and never falls over the pieces in order.
    let (column0, step) = if right {
        (x0.div_euclid(32), 1)
    } else {
        ((x0 - 1).div_euclid(32), -1)
    };
    let along = |px: i64| (px - column0) * step;
    let mut empty = 0;
    for &b in bs {
        let what = format!("{what}, B = {b}");
        let mut joined = Vec::new();
        let mut last_end: Option<usize> = None;
        let mut items = 0;
        for first in (0..cells).step_by(b as usize) {
            let pts = item_points(&s, first, b);
            // The item's band pieces run between the points `start` to
            // `end`; its pieces are `want`.
            let (start, end, want) = match axis {
                MajorAxis::Y => {
                    let (start, end) = (first as usize, (first + b).min(cells) as usize);
                    (start, end, &whole[band_at[start]..band_at[end]])
                }
                MajorAxis::X => {
                    let start = minors[first as usize];
                    let last = column0 + step * i64::from(first + b - 1);
                    let end = (start + 1..ends.len() - 1)
                        .find(|&n| {
                            if right {
                                ends[n].0 >= 32 * last + 32
                            } else {
                                ends[n].0 <= 32 * last
                            }
                        })
                        .unwrap_or(ends.len() - 1);
                    let lo = whole.partition_point(|p| along(p.0) < i64::from(first));
                    let hi = whole.partition_point(|p| along(p.0) < i64::from(first + b));
                    (start, end, &whole[lo..hi])
                }
            };
            assert_eq!(
                pts,
                ends[start..=end],
                "{what}: points of the item at cell {first}"
            );
            if let Some(p) = last_end {
                assert!(
                    start == p || (axis == MajorAxis::X && start + 1 == p),
                    "{what}: item at cell {first}: boundary"
                );
            }
            last_end = Some(end);
            let mut pieces = Vec::new();
            item_pieces(&s, first, b, |px, py, cover, area| {
                pieces.push((px, py, cover, area));
            });
            assert!(
                pieces.len() <= 2 * b as usize,
                "{what}: item at cell {first}: {} pieces",
                pieces.len()
            );
            empty += usize::from(pieces.is_empty());
            assert_eq!(
                count_item_pieces(&s, first, b) as usize,
                pieces.len(),
                "{what}: item at cell {first}: count"
            );
            assert_eq!(pieces, want, "{what}: item at cell {first}: R26");
            joined.extend(pieces);
            items += 1;
        }
        assert_eq!(items, cells.div_ceil(b), "{what}: items");
        assert_eq!(
            last_end.map(|n| ends[n]),
            Some((x1, y1)),
            "{what}: the last item's end"
        );
        assert!(
            joined == whole,
            "{what}: the items' pieces differ from the segment's"
        );
    }

    let want_items: Vec<BatchItem> = (0..cells)
        .step_by(ITEM_CELLS as usize)
        .map(|first| BatchItem { segment: 7, first })
        .collect();
    assert_eq!(segment_items(&s, 7), want_items, "{what}: items");
    empty
}

fn segment(x0: i64, y0: i64, x1: i64, y1: i64) -> LayoutSegment {
    let c = |v: i64| i32::try_from(v.clamp(-LIMIT, LIMIT)).expect("within R7");
    LayoutSegment {
        x0: c(x0),
        y0: c(y0),
        x1: c(x1),
        y1: c(y1),
    }
}

/// Every segment from the start points (x0, y0), each coordinate one of
/// 0, 1, 2, 5, 15, 16, 17, 30 and 31 (on a grid line, beside one, at the
/// pixel's centre), to every end point in [−40, 73)²: about a million
/// segments of up to 3.5 pixels in every direction and slope, through
/// grid corners, on grid lines, and every tie of R24 in that window.
///
/// Items of B = 1, 2, 3 and `ITEM_CELLS` cells, some with no piece.
#[test]
fn items_of_every_small_segment_equal_the_segments_pieces() {
    const STARTS: [i64; 9] = [0, 1, 2, 5, 15, 16, 17, 30, 31];
    let mut empty = 0;
    for x0 in STARTS {
        for y0 in STARTS {
            for x1 in -40..73 {
                for y1 in -40..73 {
                    empty += check_segment(segment(x0, y0, x1, y1), &[1, 2, 3, ITEM_CELLS]);
                }
            }
        }
    }
    assert!(empty > 0, "every item has a piece");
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

/// Generated long segments, all within R7's coordinate limit: the
/// range's corners and edges, random end points over the whole range,
/// random segments of up to 20,000 subpixels, near-vertical and
/// near-horizontal segments of up to 50,000, segments through grid
/// corners at slopes 1, 2, 3, 5, 2/3 and their inverses with end points on
/// and off the grid, and the long fills' segments.
fn long_segments() -> Vec<LayoutSegment> {
    let l = LIMIT;
    let mut out = vec![
        segment(-l, -l, l, l),
        segment(l, -l, -l, l),
        segment(-l, -l, -l, l),
        segment(-l, 0, l, 1),
        segment(-l, l, l, -l),
        segment(l, l - 1, -l, l),
        segment(-l + 1, -l, l - 1, l),
    ];
    let mut rng = Rng(0x5eed_0008);
    for _ in 0..40 {
        out.push(segment(
            rng.range(-l, l),
            rng.range(-l, l),
            rng.range(-l, l),
            rng.range(-l, l),
        ));
    }
    for _ in 0..5000 {
        let (x0, y0) = (rng.range(-l, l), rng.range(-l, l));
        out.push(segment(
            x0,
            y0,
            x0 + rng.range(-20_000, 20_000),
            y0 + rng.range(-20_000, 20_000),
        ));
    }
    for _ in 0..1000 {
        let (x0, y0) = (rng.range(-l, l), rng.range(-l, l));
        let along = rng.range(-50_000, 50_000);
        let across = rng.range(-3, 3);
        out.push(segment(x0, y0, x0 + across, y0 + along));
        out.push(segment(x0, y0, x0 + along, y0 + across));
    }
    let slopes = [
        (1, 1),
        (1, 2),
        (2, 1),
        (1, 3),
        (3, 1),
        (1, 5),
        (5, 1),
        (2, 3),
        (3, 2),
    ];
    for (a, b) in slopes {
        for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            for offset in [0, 16, -7, 32] {
                let k = rng.range(1, 600);
                let (x0, y0) = (32 * rng.range(-500, 500), 32 * rng.range(-500, 500));
                let (x1, y1) = (x0 + sx * 32 * a * k, y0 + sy * 32 * b * k);
                out.push(segment(x0 + offset, y0 + offset, x1, y1));
                out.push(segment(
                    x0 - sx * a * offset,
                    y0 - sy * b * offset,
                    x1 + sx * a * offset,
                    y1 + sy * b * offset,
                ));
            }
        }
    }
    for (_, f) in long_fills() {
        out.extend(rasterize::segments_of(&f));
    }
    out
}

/// Generated long segments (see `long_segments`) at B = 1, 3 and
/// `ITEM_CELLS`, some items with no piece. The segments are independent
/// and are checked on several threads, at most the machine's parallelism;
/// a failing segment fails the test with its own message, which names it.
#[test]
fn items_of_long_segments_equal_the_segments_pieces() {
    let segments = long_segments();
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(segments.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let segments = &segments;
                scope.spawn(move || {
                    segments
                        .iter()
                        .skip(t)
                        .step_by(threads)
                        .map(|&s| check_segment(s, &[1, 3, ITEM_CELLS]))
                        .sum::<usize>()
                })
            })
            .collect();
        let mut empty = 0;
        for h in handles {
            match h.join() {
                Ok(n) => empty += n,
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        assert!(empty > 0, "every item has a piece");
    });
}

// ----------------------------------------------------------- batches

/// A fill's segments and rule as the model takes them.
struct Queued {
    segments: Vec<LayoutSegment>,
    rule: u32,
}

fn queued(fills: &[PreparedFill]) -> Vec<Queued> {
    fills
        .iter()
        .map(|f| Queued {
            segments: rasterize::segments_of(f),
            rule: rasterize::rule_word(f.rule),
        })
        .collect()
}

/// The batch's fills with header slots 0, 1, 2 and so on.
fn in_slots(q: &[Queued]) -> Vec<FillSegments<'_>> {
    q.iter()
        .enumerate()
        .map(|(n, q)| FillSegments {
            segments: &q.segments,
            rule: q.rule,
            header: n as u32,
        })
        .collect()
}

fn prepared(name: &str, sequence: &spinext_testkit::generate::Sequence) -> Vec<PreparedFill> {
    sequence_fills(sequence)
        .values()
        .map(|f| spinext_core::prepare(f).unwrap_or_else(|e| panic!("{name}: preparing: {e}")))
        .collect()
}

/// The hand-made batches, the long ones, one per generated sequence and
/// one per multi-app scene, plain and rounded.
fn all_batches() -> Vec<(String, Vec<PreparedFill>)> {
    let mut out = hand_fill_batches();
    out.extend(long_fill_batches());
    for case in generated_cases()
        .into_iter()
        .chain(multiapp_cases(None))
        .chain(rounded_multiapp_cases())
    {
        let fills = prepared(&case.name, &case.sequence);
        out.push((case.name, fills));
    }
    out
}

/// The batch's item table is its segments' items in segment order; each
/// per-item count is the item's pieces, at most 2·`ITEM_CELLS`; emit per
/// item equals the per-segment emit word for word, and so do the sorted
/// buffer and the pool after it, and the whole chain's.
#[test]
fn emit_per_item_equals_emit_per_segment() {
    for (name, fills) in all_batches() {
        let q = queued(&fills);
        let fs = in_slots(&q);
        let batch = batch_tables(&fs);
        let items = batch_items(&batch.segments);
        let mut want_items = Vec::new();
        for (n, s) in batch.segments.iter().enumerate() {
            want_items.extend(segment_items(s, n as u32));
        }
        assert_eq!(items, want_items, "{name}: item table");
        assert_eq!(batch.items, items, "{name}: the batch's item table");

        let counts = item_counts(&batch);
        assert_eq!(counts.len(), items.len(), "{name}: counts");
        for (k, (item, &count)) in items.iter().zip(&counts).enumerate() {
            let s = &batch.segments[item.segment as usize];
            assert_eq!(
                count,
                count_item_pieces(s, item.first, ITEM_CELLS),
                "{name}: item {k}: count"
            );
            assert!(count <= 2 * ITEM_CELLS, "{name}: item {k}: {count} pieces");
        }

        let pieces = emit_batch_items(&batch);
        let want = emit_batch(&batch);
        assert_eq!(
            counts.iter().map(|&c| c as usize).sum::<usize>(),
            pieces.len(),
            "{name}: counts against pieces"
        );
        assert_eq!(pieces.len(), want.len(), "{name}: piece count");
        assert!(pieces == want, "{name}: emitted pieces differ");

        let sorted = sort_batch(&pieces, batch.key);
        let want_sorted = sort_batch(&want, batch.key);
        assert!(sorted == want_sorted, "{name}: sorted pieces differ");
        let mut pool = PoolBuffers::default();
        reduce_batch(&sorted, &batch, &mut pool);
        let mut want_pool = PoolBuffers::default();
        reduce_batch(&want_sorted, &batch, &mut want_pool);
        assert!(pool == want_pool, "{name}: pools differ");

        let mut chain_pool = PoolBuffers::default();
        let run = rasterize_batch(&fs, &mut chain_pool);
        assert_eq!(run.batch, batch, "{name}: the chain's tables");
        assert!(run.pieces == pieces, "{name}: the chain's pieces");
        assert!(run.sorted == sorted, "{name}: the chain's sorted pieces");
        assert!(chain_pool == pool, "{name}: the chain's pool");
    }
}
