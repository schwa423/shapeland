// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Batches chosen for where a fill's column bounds (its header's `i0` and
//! `i1`) could go wrong if they were folded row by row, and the check of
//! a pool against `cpu`, shared by `model_fill_bounds.rs` and
//! `gpu_fill_bounds.rs`.
//!
//! The check builds every expected word from `cpu`'s raster value alone:
//! the entries in row-major order with their running cover sums, the row
//! starts, the reserved row words up to the fill's bound (from the
//! batch's tables), and the whole header (entry and row bases, `j0`,
//! `rows`, `i0`, `i1`, rule and `open`, or the empty form: `j0` 0, `rows`
//! 0, `i0` 0, `i1` −1, `open` 0).

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_core::layout::{Entry, PoolState, RasterHeader, Segment as LayoutSegment};
use spinext_core::{FillRule, PreparedFill, Renderer, Segment};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::batch::{FillSegments, batch_tables};
use spinext_metal::model::pool::PoolBuffers;
use spinext_metal::model::rasterize;

/// Subpixels per pixel (R2).
pub const S: i32 = 32;

/// R20's largest coordinate.
pub const M: i32 = 1 << 20;

/// A named batch of prepared fills.
pub struct NamedBatch {
    pub name: String,
    pub fills: Vec<PreparedFill>,
}

fn batch(name: impl Into<String>, fills: Vec<PreparedFill>) -> NamedBatch {
    NamedBatch {
        name: name.into(),
        fills,
    }
}

/// Each fill alone, then all of them together.
fn each_and_all(named: Vec<(&str, PreparedFill)>, all: &str) -> Vec<NamedBatch> {
    let mut out: Vec<NamedBatch> = named
        .iter()
        .map(|(name, f)| batch(format!("{name} alone"), vec![f.clone()]))
        .collect();
    out.push(batch(all, named.into_iter().map(|(_, f)| f).collect()));
    out
}

// -------------------------------------------------------------- fills

/// A prepared fill.
pub fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
    PreparedFill { segments, rule }
}

/// The closed polygon through `points`, in subpixels.
pub fn polygon(points: &[(i32, i32)], rule: FillRule) -> PreparedFill {
    let n = points.len();
    fill(
        (0..n)
            .map(|k| {
                let (x0, y0) = points[k];
                let (x1, y1) = points[(k + 1) % n];
                Segment::new(x0, y0, x1, y1)
            })
            .collect(),
        rule,
    )
}

/// The closed polygon through `points`, in pixels.
pub fn pixel_polygon(points: &[(i32, i32)], rule: FillRule) -> PreparedFill {
    let scaled: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (x * S, y * S)).collect();
    polygon(&scaled, rule)
}

/// The clockwise rectangle [x0, x1) × [y0, y1), in pixels.
pub fn rect(x0: i32, y0: i32, x1: i32, y1: i32, rule: FillRule) -> PreparedFill {
    pixel_polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], rule)
}

/// An open fill: in each pixel row j of `j0..j1`, for each column c of
/// `columns`, one downward vertical piece inside pixel (c, j), so each
/// such row holds exactly the entries `columns`, each with cover 24.
pub fn ticks(columns: &[i32], j0: i32, j1: i32) -> PreparedFill {
    let mut segments = Vec::new();
    for j in j0..j1 {
        for &c in columns {
            segments.push(Segment::new(c * S + 8, j * S + 4, c * S + 8, j * S + 28));
        }
    }
    fill(segments, FillRule::NonZero)
}

/// An open fill of one entry per listed row: (row, column) pairs.
pub fn staircase(steps: &[(i32, i32)]) -> PreparedFill {
    fill(
        steps
            .iter()
            .map(|&(j, c)| Segment::new(c * S + 11, j * S + 3, c * S + 11, j * S + 30))
            .collect(),
        FillRule::NonZero,
    )
}

/// One vertical piece inside pixel (`c`, `j`): a fill of one entry.
pub fn one_entry(c: i32, j: i32) -> PreparedFill {
    fill(
        vec![Segment::new(c * S + 8, j * S + 8, c * S + 8, j * S + 20)],
        FillRule::NonZero,
    )
}

/// A fill with no segment.
pub fn empty() -> PreparedFill {
    fill(vec![], FillRule::NonZero)
}

/// Only a horizontal segment: no piece, no entry.
pub fn only_horizontal() -> PreparedFill {
    fill(
        vec![Segment::new(-3 * S, 5 * S + 7, 10 * S, 5 * S + 7)],
        FillRule::EvenOdd,
    )
}

/// Pieces that cancel pixel by pixel: a bound of several rows, no entry.
pub fn only_cancelling() -> PreparedFill {
    let s = [
        Segment::new(4 * S + 3, S + 4, 6 * S + 29, 2 * S + 27),
        Segment::new(-2 * S + 7, 3 * S + 3, 14 * S + 1, 9 * S + 5),
    ];
    fill(
        s.iter()
            .flat_map(|&s| [s, Segment::new(s.x1, s.y1, s.x0, s.y0)])
            .collect(),
        FillRule::NonZero,
    )
}

/// A diamond: its least and greatest columns both in its middle rows.
pub fn diamond() -> PreparedFill {
    pixel_polygon(&[(10, 0), (20, 10), (10, 20), (0, 10)], FillRule::NonZero)
}

/// A parallelogram leaning left: its greatest column in its first row,
/// its least in its last.
pub fn lean_left() -> PreparedFill {
    pixel_polygon(&[(10, 0), (20, 0), (10, 10), (0, 10)], FillRule::NonZero)
}

/// A parallelogram leaning right: its least column in its first row, its
/// greatest in its last.
pub fn lean_right() -> PreparedFill {
    pixel_polygon(&[(0, 0), (10, 0), (20, 10), (10, 10)], FillRule::NonZero)
}

/// A "<": its least column only in its middle rows, its greatest in every
/// row.
pub fn chevron_left() -> PreparedFill {
    pixel_polygon(
        &[(5, 0), (12, 0), (12, 10), (5, 10), (0, 5)],
        FillRule::NonZero,
    )
}

/// A ">": its greatest column only in its middle rows, its least in every
/// row.
pub fn chevron_right() -> PreparedFill {
    pixel_polygon(
        &[(0, 0), (7, 0), (12, 5), (7, 10), (0, 10)],
        FillRule::NonZero,
    )
}

/// Sloped edges off the pixel grid: pixels of several pieces, entries
/// with area, and the least and greatest columns in neither the first nor
/// the last row.
pub fn off_grid() -> PreparedFill {
    polygon(
        &[(70, 20), (610, 300), (40, 520), (-90, 250)],
        FillRule::NonZero,
    )
}

/// Two overlapping rectangles under even-odd: rows of four entries.
pub fn overlap() -> PreparedFill {
    let mut s = rect(1, 1, 12, 8, FillRule::EvenOdd).segments;
    s.extend(rect(6, 4, 17, 11, FillRule::EvenOdd).segments);
    fill(s, FillRule::EvenOdd)
}

/// A rectangle whose rows begin and end, inside, with pixels whose pieces
/// cancel (dropped entries next to the row's first and last), and rows
/// of only cancelling pieces between rows with entries.
pub fn cancel_inside() -> PreparedFill {
    let mut s = rect(1, 1, 10, 6, FillRule::NonZero).segments;
    for c in [
        Segment::new(S + 3, 2 * S + 4, 9 * S + 29, 3 * S + 27),
        Segment::new(-4 * S + 3, 8 * S + 2, 14 * S + 17, 9 * S + 30),
    ] {
        s.extend([c, Segment::new(c.x1, c.y1, c.x0, c.y0)]);
    }
    s.extend(rect(3, 11, 7, 13, FillRule::NonZero).segments);
    fill(s, FillRule::NonZero)
}

/// A closed fill inside one pixel row, of several entries.
pub fn one_row_closed() -> PreparedFill {
    polygon(
        &[
            (2 * S + 5, 3 * S + 2),
            (9 * S + 20, 3 * S + 6),
            (7 * S + 3, 3 * S + 29),
        ],
        FillRule::NonZero,
    )
}

/// An open sloped edge: rows of several entries that do not sum to zero.
pub fn open_slope() -> PreparedFill {
    fill(
        vec![Segment::new(2 * S + 3, S + 5, 9 * S + 20, 6 * S + 11)],
        FillRule::NonZero,
    )
}

/// The same sloped upward edge twice and no return.
pub fn open_twice(rule: FillRule) -> PreparedFill {
    let s = Segment::new(9 * S + 4, 8 * S + 30, 3 * S + 17, 2 * S + 9);
    fill(vec![s, s], rule)
}

/// `f` moved by (`dx`, `dy`) pixels.
pub fn moved(f: &PreparedFill, dx: i32, dy: i32) -> PreparedFill {
    fill(
        f.segments
            .iter()
            .map(|s| Segment::new(s.x0 + dx * S, s.y0 + dy * S, s.x1 + dx * S, s.y1 + dy * S))
            .collect(),
        f.rule,
    )
}

// ------------------------------------------------------------ batches

/// A fill of one entry, a fill of one row, fills whose rows hold one
/// entry each.
pub fn single_batches() -> Vec<NamedBatch> {
    each_and_all(
        vec![
            ("one entry", one_entry(0, 1)),
            ("one entry, negative", one_entry(-5, -2)),
            ("one row, closed", one_row_closed()),
            ("one row, rectangle", rect(-4, 7, 6, 8, FillRule::NonZero)),
            ("one row, ticks", ticks(&[-3, 2, 9], 4, 5)),
            ("one entry a row, one column", ticks(&[3], 0, 6)),
            (
                "one entry a row, extremes inside",
                staircase(&[(0, 5), (1, -3), (2, 9), (3, 0), (4, 2)]),
            ),
            (
                "one entry a row, extremes at the ends",
                staircase(&[(0, -6), (1, 2), (3, 1), (4, 12)]),
            ),
        ],
        "every fill of one entry, one row or one entry a row",
    )
}

/// The least column in a row that is not the first, the greatest in one
/// that is not the last, and both in the same row.
pub fn extreme_batches() -> Vec<NamedBatch> {
    each_and_all(
        vec![
            ("diamond", diamond()),
            ("leaning left", lean_left()),
            ("leaning right", lean_right()),
            ("chevron left", chevron_left()),
            ("chevron right", chevron_right()),
            ("off grid", off_grid()),
            ("overlap", overlap()),
            ("cancelled inside", cancel_inside()),
            (
                "extremes in one row, ticks",
                fill(
                    [
                        ticks(&[2, 5], 0, 2).segments,
                        ticks(&[-4, 3, 11], 2, 3).segments,
                        ticks(&[1, 6], 3, 6).segments,
                    ]
                    .concat(),
                    FillRule::NonZero,
                ),
            ),
        ],
        "every fill with its extremes away from its ends",
    )
}

/// Fills with no entry (no segment, only horizontal, only cancelling)
/// first, last and in the middle of batches.
pub fn empty_batches() -> Vec<NamedBatch> {
    vec![
        batch("empty alone", vec![empty()]),
        batch("only horizontal alone", vec![only_horizontal()]),
        batch("only cancelling alone", vec![only_cancelling()]),
        batch(
            "every fill with no entry",
            vec![empty(), only_cancelling(), only_horizontal(), empty()],
        ),
        batch(
            "empty first",
            vec![empty(), diamond(), lean_left(), chevron_right()],
        ),
        batch(
            "only cancelling first",
            vec![only_cancelling(), lean_right(), off_grid()],
        ),
        batch(
            "empty last",
            vec![diamond(), chevron_left(), lean_left(), empty()],
        ),
        batch(
            "only cancelling last",
            vec![off_grid(), lean_left(), only_cancelling()],
        ),
        batch(
            "no entry in the middle",
            vec![
                lean_left(),
                empty(),
                chevron_left(),
                only_cancelling(),
                only_horizontal(),
                diamond(),
            ],
        ),
        batch(
            "no entry first, middle and last",
            vec![
                only_horizontal(),
                overlap(),
                empty(),
                empty(),
                cancel_inside(),
                only_cancelling(),
            ],
        ),
    ]
}

/// Neighbouring fills whose rows have the same numbers and whose columns
/// interleave.
pub fn neighbour_batches() -> Vec<NamedBatch> {
    let a = || ticks(&[0, 4, 8], 0, 4);
    let b = || ticks(&[2, 6, 10], 0, 4);
    let c = || ticks(&[-1, 5, 7], 0, 4);
    let ra = || rect(0, 0, 8, 4, FillRule::NonZero);
    let rb = || rect(2, 0, 10, 4, FillRule::EvenOdd);
    let rc = || rect(1, 0, 9, 4, FillRule::NonZero);
    vec![
        batch("ticks 0 4 8, then 2 6 10", vec![a(), b()]),
        batch("ticks 2 6 10, then 0 4 8", vec![b(), a()]),
        batch(
            "ticks interleaved three ways",
            vec![a(), b(), c(), a(), c()],
        ),
        batch("rectangles interleaved", vec![ra(), rb(), rc(), ra()]),
        batch(
            "ticks and rectangles interleaved",
            vec![ra(), b(), rc(), a(), rb()],
        ),
        batch(
            "shared rows, offset row ranges",
            vec![
                ticks(&[0, 4, 8], 0, 4),
                ticks(&[2, 6, 10], 2, 6),
                ticks(&[-1, 3], 3, 5),
            ],
        ),
        batch(
            "the same leaning fills twice",
            vec![lean_left(), lean_left(), lean_right(), lean_right()],
        ),
    ]
}

/// Negative columns and columns near the ends of the allowed range.
pub fn range_batches() -> Vec<NamedBatch> {
    let wide = polygon(
        &[(-M, 0), (M, 0), (M, 2 * S), (-M, 2 * S)],
        FillRule::NonZero,
    );
    let wide_slope = polygon(
        &[
            (-M, 5 * S + 3),
            (M, 5 * S + 10),
            (M, 8 * S),
            (-M + 7, 7 * S + 5),
        ],
        FillRule::NonZero,
    );
    let top_left = polygon(
        &[(-M, -M), (-M + 5 * S + 3, -M), (-M, -M + 7 * S + 9)],
        FillRule::NonZero,
    );
    let bottom_right = polygon(
        &[(M, M), (M - 6 * S - 5, M), (M, M - 4 * S - 11)],
        FillRule::EvenOdd,
    );
    let edges = fill(
        vec![
            Segment::new(-M, 3 * S, -M, 4 * S + 5),
            Segment::new(-M + 1, 2 * S + 9, -M + 1, 5 * S),
            Segment::new(M, 4 * S + 3, M, 4 * S + 30),
            Segment::new(M - 1, S, M - 1, 3 * S + 7),
        ],
        FillRule::NonZero,
    );
    each_and_all(
        vec![
            (
                "negative rectangle",
                rect(-30, -12, -3, -5, FillRule::NonZero),
            ),
            ("negative diamond", moved(&diamond(), -40, -25)),
            (
                "negative staircase",
                staircase(&[(-9, -2), (-8, -17), (-7, -1), (-6, -8)]),
            ),
            ("across the range", wide),
            ("sloped across the range", wide_slope),
            ("at the top left end", top_left),
            ("at the bottom right end", bottom_right),
            ("open edges at both ends", edges),
            ("small, near zero", one_row_closed()),
        ],
        "every fill at negative columns or the range's ends",
    )
}

/// Open fills: some row's covers do not sum to zero.
pub fn open_batches() -> Vec<NamedBatch> {
    each_and_all(
        vec![
            ("open slope", open_slope()),
            ("open twice, non-zero", open_twice(FillRule::NonZero)),
            ("open twice, even-odd", open_twice(FillRule::EvenOdd)),
            ("open ticks", ticks(&[-2, 3, 7], 1, 5)),
            ("open, one entry", one_entry(3, 3)),
            (
                "open and closed rows",
                fill(
                    [
                        rect(0, 0, 6, 3, FillRule::NonZero).segments,
                        vec![Segment::new(9 * S + 5, 4 * S + 2, 2 * S + 3, 6 * S + 1)],
                    ]
                    .concat(),
                    FillRule::NonZero,
                ),
            ),
            ("closed, beside", lean_left()),
        ],
        "every open fill and a closed one",
    )
}

/// The small fills the many-fill batches cycle through.
fn small_cycle() -> Vec<PreparedFill> {
    vec![
        one_entry(0, 0),
        one_row_closed(),
        staircase(&[(0, 2), (1, -1), (2, 4)]),
        moved(&lean_left(), 0, 0),
        empty(),
        open_slope(),
        rect(0, 0, 3, 2, FillRule::EvenOdd),
        chevron_right(),
        only_cancelling(),
        ticks(&[0, 2, 5], 0, 2),
        overlap(),
        chevron_left(),
    ]
}

/// `n` small fills moved about, negative positions among them.
pub fn many_small(n: usize) -> Vec<PreparedFill> {
    let small = small_cycle();
    (0..n)
        .map(|k| {
            moved(
                &small[k % small.len()],
                (k as i32 * 37) % 211 - 90,
                (k as i32 * 53) % 149 - 60,
            )
        })
        .collect()
}

/// A batch of several hundred small fills.
pub fn many_batches() -> Vec<NamedBatch> {
    vec![
        batch("420 small fills", many_small(420)),
        batch("300 small fills in one place", {
            let small = small_cycle();
            (0..300).map(|k| small[k % small.len()].clone()).collect()
        }),
    ]
}

// ------------------------------------------------------- the checking

/// A fill's segments and rule as the model takes them.
pub struct Queued {
    pub segments: Vec<LayoutSegment>,
    pub rule: u32,
}

pub fn queued(fills: &[PreparedFill]) -> Vec<Queued> {
    fills
        .iter()
        .map(|f| Queued {
            segments: rasterize::segments_of(f),
            rule: rasterize::rule_word(f.rule),
        })
        .collect()
}

/// The batch's fills with header slots `first`, `first + 1` and so on.
pub fn with_slots(q: &[Queued], first: u32) -> Vec<FillSegments<'_>> {
    q.iter()
        .zip(first..)
        .map(|(q, header)| FillSegments {
            segments: &q.segments,
            rule: q.rule,
            header,
        })
        .collect()
}

/// `cpu`'s raster of each fill as the pool lays it out: its entries in
/// row-major order with their running cover sums, its row starts and its
/// header with entry and row bases 0.
pub fn cpu_rasters(fills: &[PreparedFill]) -> Vec<(Vec<Entry>, Vec<u32>, RasterHeader)> {
    let mut cpu = CpuRenderer::new();
    fills
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let id = cpu
                .rasterize(f)
                .unwrap_or_else(|e| panic!("cpu rasterize of fill {k}: {e}"));
            let value = cpu.raster_value(id).expect("cpu raster value");
            let rule = rasterize::rule_word(f.rule);
            let pixels: Vec<(i32, i32, i64, i64)> = value.iter().collect();
            let mut header = RasterHeader {
                rule,
                i0: 0,
                i1: -1,
                ..RasterHeader::default()
            };
            if pixels.is_empty() {
                return (Vec::new(), vec![0], header);
            }
            let first = pixels[0].1;
            let last = pixels[pixels.len() - 1].1;
            let mut entries = Vec::new();
            let mut starts = Vec::new();
            let mut p = 0;
            for j in first..=last {
                starts.push(entries.len() as u32);
                let mut prefix = 0i64;
                while p < pixels.len() && pixels[p].1 == j {
                    let (i, _, cover, area) = pixels[p];
                    prefix += cover;
                    entries.push(Entry {
                        i,
                        cover: cover.try_into().expect("cover fits"),
                        area: area.try_into().expect("area fits"),
                        prefix: prefix.try_into().expect("prefix fits"),
                    });
                    p += 1;
                }
                if prefix != 0 {
                    header.open = 1;
                }
            }
            starts.push(entries.len() as u32);
            header.j0 = first;
            header.rows = (last - first + 1) as u32;
            header.i0 = pixels.iter().map(|p| p.0).min().expect("an entry");
            header.i1 = pixels.iter().map(|p| p.0).max().expect("an entry");
            (entries, starts, header)
        })
        .collect()
}

/// Requires `pool` to hold, for one chain of `fills` with header slots
/// from `first_slot`, reduced into a pool whose state was `before`, each
/// fill's raster as `cpu` gives it: every header word, the entries, the
/// row starts and the reserved row words (the fill's entry count) to its
/// bound's end. Returns the state after the chain.
#[track_caller]
pub fn check_chain_against_cpu(
    what: &str,
    fills: &[PreparedFill],
    first_slot: u32,
    before: PoolState,
    pool: &PoolBuffers,
) -> PoolState {
    let q = queued(fills);
    let tables = batch_tables(&with_slots(&q, first_slot));
    let mut entry_at = before.entry_end;
    for (n, (entries, starts, mut header)) in cpu_rasters(fills).into_iter().enumerate() {
        let what = format!("{what}, fill {n}");
        let bound = tables.fills[n];
        header.entry_base = entry_at;
        header.row_base = before.row_end + bound.row_base;
        let slot = first_slot as usize + n;
        assert!(
            slot < pool.headers.len(),
            "{what}: no header at slot {slot}"
        );
        assert_eq!(pool.headers[slot], header, "{what}: header at slot {slot}");
        let e = entry_at as usize;
        assert!(
            e + entries.len() <= pool.entries.len(),
            "{what}: the pool's entries end at {}",
            pool.entries.len()
        );
        assert_eq!(
            &pool.entries[e..e + entries.len()],
            &entries[..],
            "{what}: entries"
        );
        let mut words = starts.clone();
        assert!(
            words.len() <= bound.rows as usize + 1,
            "{what}: cpu's rows exceed the fill's bound"
        );
        words.resize(bound.rows as usize + 1, entries.len() as u32);
        let r = header.row_base as usize;
        assert!(
            r + words.len() <= pool.row_starts.len(),
            "{what}: the pool's row words end at {}",
            pool.row_starts.len()
        );
        assert_eq!(
            &pool.row_starts[r..r + words.len()],
            &words[..],
            "{what}: row words"
        );
        entry_at += entries.len() as u32;
    }
    PoolState {
        entry_end: entry_at,
        row_end: before.row_end + tables.row_words,
    }
}

/// Requires `pool`'s state and array lengths to be `state`.
#[track_caller]
pub fn check_ends(what: &str, pool: &PoolBuffers, state: PoolState) {
    assert_eq!(pool.state, state, "{what}: state");
    assert_eq!(
        pool.entries.len(),
        state.entry_end as usize,
        "{what}: entries"
    );
    assert_eq!(
        pool.row_starts.len(),
        state.row_end as usize,
        "{what}: row words"
    );
}
