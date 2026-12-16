// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The batched rasterize stage of the staged model (design/007,
//! "Rasterize: deferred, batched, written into the pool", "The model and
//! the layouts") against the single-fill stage of design/006 and `cpu`.
//!
//! Batches are drawn from hand-made fills (empty fills, fills of only
//! horizontal or only cancelling pieces, open rows, a fill of one piece,
//! negative coordinates, a fill spanning the whole of R20's range beside
//! fills of a few pixels, the same fill twice), from the generated
//! sequences and from the multi-app scenes, in batches of 1, 2 and
//! several hundred fills. For each:
//!
//! - the batch tables hold each fill's bound over its segments that are
//!   not horizontal, `row_base` the prefix of the bounds' `rows + 1`, the
//!   header slot and rule; the key widths are those of the fill count and
//!   the largest bound; the piece bound is design/006's;
//! - emit gives each fill's pieces from the single-fill emit, in order,
//!   repacked with the fill's index and relative row and column;
//! - the sort is a stable sort on bits `lo` to 63, which puts the pieces
//!   in (fill, row, column) order, and `lo` is 64 minus the widths' sum;
//! - in the pool, every fill's entries, row table and header equal, value
//!   for value, the single-fill model's for that fill alone, with bases
//!   shifted by the pool position; the reserved row words hold the entry
//!   count; the state is advanced by the batch's entries and row words;
//! - raster values read from the pool equal `cpu`'s;
//! - a batch appended to a non-empty pool leaves the earlier bytes and
//!   headers unchanged, and two batches give the pool one batch of both
//!   gives.
//!
//! The packed key's pack and unpack round-trip at every width boundary
//! (widths 0, 1 and the largest that fit: 32 for a field, 45 in all),
//! with each field where the layout puts it.

mod common;
mod stage_check;

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use spinext_core::layout::{
    BATCH_PIECE_LOW_BITS, BATCH_PIECE_MAX_BITS, BATCH_STRUCTS, BatchFill, BatchPiece,
    BatchPieceKey, PIECE_AREA_BIAS, PIECE_COVER_BIAS, PoolState, RasterHeader,
    Segment as LayoutSegment,
};
use spinext_core::{FillRule, PreparedFill, RasterValue, Renderer, Segment};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::batch::{batch_tables, emit_batch, reduce_batch, sort_batch};
use spinext_metal::model::rasterize::{self, RasterBuffers};
use spinext_metal::model::testing::{BatchRun, FillSegments, PoolBuffers, rasterize_batch};
use stage_check::{
    S, cancel_rows, fill, horizontal_pieces, only_cancelling, open_twice, overlap, rect, triangle,
};

// ------------------------------------------------------------ batches

/// A named batch of prepared fills.
struct NamedBatch {
    name: String,
    fills: Vec<PreparedFill>,
}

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

/// The batch's fills with header slots `headers`.
fn with_headers<'a>(q: &'a [Queued], headers: &[u32]) -> Vec<FillSegments<'a>> {
    assert_eq!(q.len(), headers.len());
    q.iter()
        .zip(headers)
        .map(|(q, &header)| FillSegments {
            segments: &q.segments,
            rule: q.rule,
            header,
        })
        .collect()
}

/// Header slots `first..first + n`.
fn slots(first: u32, n: usize) -> Vec<u32> {
    (first..first + n as u32).collect()
}

/// R20's largest coordinate.
const M: i32 = 1 << 20;

/// `f` moved by (`dx`, `dy`) pixels.
fn moved(f: &PreparedFill, dx: i32, dy: i32) -> PreparedFill {
    fill(
        f.segments
            .iter()
            .map(|s| Segment::new(s.x0 + dx * S, s.y0 + dy * S, s.x1 + dx * S, s.y1 + dy * S))
            .collect(),
        f.rule,
    )
}

/// A triangle over the whole of R20's range: 65,537 rows and columns of
/// bound, the widest each field gets.
fn huge() -> PreparedFill {
    fill(
        vec![
            Segment::new(-M, -M, M, M),
            Segment::new(M, M, -M, M),
            Segment::new(-M, M, -M, -M),
        ],
        FillRule::NonZero,
    )
}

/// One vertical piece inside pixel (0, 1): an open fill of one piece.
fn one_piece() -> PreparedFill {
    fill(vec![Segment::new(8, 40, 8, 52)], FillRule::NonZero)
}

/// The small hand-made fills, by name.
fn small_fills() -> Vec<(&'static str, PreparedFill)> {
    vec![
        ("empty", fill(vec![], FillRule::NonZero)),
        (
            "only horizontal",
            fill(
                vec![Segment::new(0, 5 * S, 10 * S, 5 * S)],
                FillRule::EvenOdd,
            ),
        ),
        ("only cancelling", only_cancelling(FillRule::NonZero)),
        ("cancel rows, non-zero", cancel_rows(FillRule::NonZero)),
        ("cancel rows, even-odd", cancel_rows(FillRule::EvenOdd)),
        ("open twice", open_twice(FillRule::NonZero)),
        ("one piece", one_piece()),
        ("triangle", triangle()),
        ("overlap", overlap()),
        ("horizontal pieces", horizontal_pieces(FillRule::NonZero)),
        ("negative", fill(rect(-20, -7, -3, 5), FillRule::NonZero)),
    ]
}

/// Batches of hand-made fills: each alone, pairs, the same fill twice,
/// widely differing bounds, all together, and 330 small fills moved
/// about with the huge one last.
fn hand_batches() -> Vec<NamedBatch> {
    let small = small_fills();
    let mut out = Vec::new();
    for (name, f) in &small {
        out.push(NamedBatch {
            name: format!("{name} alone"),
            fills: vec![f.clone()],
        });
    }
    out.push(NamedBatch {
        name: "huge alone".into(),
        fills: vec![huge()],
    });
    out.push(NamedBatch {
        name: "empty, triangle".into(),
        fills: vec![fill(vec![], FillRule::EvenOdd), triangle()],
    });
    out.push(NamedBatch {
        name: "triangle twice".into(),
        fills: vec![triangle(), triangle()],
    });
    out.push(NamedBatch {
        name: "one piece, huge, one piece".into(),
        fills: vec![one_piece(), huge(), one_piece()],
    });
    let mut all: Vec<PreparedFill> = small.iter().map(|(_, f)| f.clone()).collect();
    all.push(huge());
    all.push(triangle());
    out.push(NamedBatch {
        name: "every hand-made fill".into(),
        fills: all,
    });
    let mut many = Vec::new();
    for k in 0..330 {
        let f = &small[k % small.len()].1;
        many.push(moved(
            f,
            (k as i32 * 37) % 211 - 90,
            (k as i32 * 53) % 149 - 60,
        ));
    }
    many.push(huge());
    out.push(NamedBatch {
        name: "330 small fills and the huge one".into(),
        fills: many,
    });
    out
}

/// Every fill of each generated sequence, one batch per sequence.
fn generated_batches() -> Vec<NamedBatch> {
    generated_cases()
        .into_iter()
        .map(|case| NamedBatch {
            fills: prepared(&case.name, &case.sequence),
            name: case.name,
        })
        .collect()
}

/// Every fill of each multi-app scene, plain and rounded: batches of
/// several hundred.
fn multiapp_batches() -> Vec<NamedBatch> {
    multiapp_cases(None)
        .into_iter()
        .chain(rounded_multiapp_cases())
        .map(|case| NamedBatch {
            fills: prepared(&case.name, &case.sequence),
            name: case.name,
        })
        .collect()
}

fn prepared(name: &str, sequence: &spinext_testkit::generate::Sequence) -> Vec<PreparedFill> {
    sequence_fills(sequence)
        .values()
        .map(|f| spinext_core::prepare(f).unwrap_or_else(|e| panic!("{name}: preparing: {e}")))
        .collect()
}

fn all_batches() -> Vec<NamedBatch> {
    let mut out = hand_batches();
    out.extend(generated_batches());
    out.extend(multiapp_batches());
    out
}

// ------------------------------------------------------------ reference

/// ⌊v / 32⌋.
fn pixel(v: i32) -> i32 {
    v.div_euclid(S)
}

/// The expected bound of a fill: (row0, column0, rows, columns) over its
/// segments that are not horizontal, all 0 when there are none.
fn expected_bound(segments: &[LayoutSegment]) -> (i32, i32, u32, u32) {
    let live: Vec<_> = segments.iter().filter(|s| s.y0 != s.y1).collect();
    if live.is_empty() {
        return (0, 0, 0, 0);
    }
    let ys = live.iter().flat_map(|s| [pixel(s.y0), pixel(s.y1)]);
    let xs = live.iter().flat_map(|s| [pixel(s.x0), pixel(s.x1)]);
    let (r0, r1) = (ys.clone().min().unwrap(), ys.max().unwrap());
    let (c0, c1) = (xs.clone().min().unwrap(), xs.max().unwrap());
    (r0, c0, (r1 - r0 + 1) as u32, (c1 - c0 + 1) as u32)
}

/// The multiples of 32 strictly between `a` and `b`.
fn lines_between(a: i32, b: i32) -> u64 {
    let (lo, hi) = (a.min(b), a.max(b));
    if lo == hi {
        0
    } else {
        ((hi - 1).div_euclid(S) - lo.div_euclid(S)) as u64
    }
}

/// design/006's piece bound of a segment.
fn segment_bound(s: &LayoutSegment) -> u64 {
    if s.y0 == s.y1 {
        0
    } else {
        1 + lines_between(s.y0, s.y1) + lines_between(s.x0, s.x1)
    }
}

/// The single-fill model's raster of each fill.
fn alone(q: &[Queued]) -> Vec<RasterBuffers> {
    q.iter()
        .map(|q| rasterize::rasterize(&q.segments, q.rule).0)
        .collect()
}

/// The raster value of the raster with header `h` in `pool`.
fn value_in(pool: &PoolBuffers, h: &RasterHeader) -> RasterValue {
    let mut value = RasterValue::new();
    let starts = &pool.row_starts[h.row_base as usize..][..h.rows as usize + 1];
    for r in 0..h.rows as usize {
        let j = h.j0 + r as i32;
        let base = h.entry_base as usize;
        for e in &pool.entries[base + starts[r] as usize..base + starts[r + 1] as usize] {
            value.add(e.i, j, e.cover.into(), e.area.into());
        }
    }
    value
}

/// Requires `pool`, after `run` reduced a batch of `q` with header slots
/// `headers` into a pool whose state was `before`, to hold each fill's
/// single-fill raster at the expected place.
#[track_caller]
fn check_pool(
    what: &str,
    q: &[Queued],
    headers: &[u32],
    run: &BatchRun,
    before: PoolState,
    pool: &PoolBuffers,
) {
    let mut entry_at = before.entry_end;
    let mut row_words = 0u32;
    for (n, want) in alone(q).into_iter().enumerate() {
        let what = format!("{what}, fill {n}");
        let bf = run.batch.fills[n];
        assert_eq!(bf.row_base, row_words, "{what}: row_base");
        assert!(
            want.row_starts.len() <= bf.rows as usize + 1,
            "{what}: the raster's rows exceed its bound"
        );
        let mut header = want.header;
        header.entry_base = entry_at;
        header.row_base = before.row_end + bf.row_base;
        let got = pool.headers[headers[n] as usize];
        assert_eq!(got, header, "{what}: header at slot {}", headers[n]);
        let e = entry_at as usize;
        assert_eq!(
            &pool.entries[e..e + want.entries.len()],
            &want.entries[..],
            "{what}: entries"
        );
        let r = header.row_base as usize;
        let reserved = &pool.row_starts[r..r + bf.rows as usize + 1];
        assert_eq!(
            &reserved[..want.row_starts.len()],
            &want.row_starts[..],
            "{what}: row table"
        );
        let count = want.entries.len() as u32;
        assert!(
            reserved[want.row_starts.len()..]
                .iter()
                .all(|&w| w == count),
            "{what}: reserved row words hold the entry count {count}"
        );
        entry_at += count;
        row_words += bf.rows + 1;
    }
    assert_eq!(run.batch.row_words, row_words, "{what}: row_words");
    assert_eq!(
        pool.state,
        PoolState {
            entry_end: entry_at,
            row_end: before.row_end + row_words,
        },
        "{what}: state"
    );
    assert_eq!(pool.entries.len(), entry_at as usize, "{what}: entry array");
    assert_eq!(
        pool.row_starts.len(),
        pool.state.row_end as usize,
        "{what}: row array"
    );
}

// ------------------------------------------------------------ the key

/// The widths of a batch's key come from its fill count and largest
/// bound, `lo` is 64 minus their sum, and the batch layouts are words.
///
/// Mutation checked: widths of ⌈log₂(n + 1)⌉ (one bit for a batch of one
/// fill) fail this test.
#[test]
#[ignore = "p3"]
fn key_widths_follow_the_batch() {
    let cases = [
        ((0, 0, 0), (0, 0, 0)),
        ((1, 1, 1), (0, 0, 0)),
        ((2, 2, 2), (1, 1, 1)),
        ((3, 4, 5), (2, 2, 3)),
        ((385, 64, 64), (9, 6, 6)),
        ((385, 65, 33), (9, 7, 6)),
        ((1, 65_537, 65_537), (0, 17, 17)),
        ((2048, 65_537, 65_537), (11, 17, 17)),
    ];
    for ((fills, rows, columns), (f, r, c)) in cases {
        let key = BatchPieceKey::for_batch(fills, rows, columns);
        let what = format!("{fills} fills, {rows} rows, {columns} columns");
        assert_eq!(key, BatchPieceKey::new(f, r, c), "{what}");
        assert_eq!(
            (key.fill_bits, key.row_bits, key.column_bits),
            (f, r, c),
            "{what}"
        );
        assert_eq!(key.sorted_bits(), f + r + c, "{what}");
        assert_eq!(key.lo(), 64 - (f + r + c), "{what}");
    }
    assert_eq!(BATCH_PIECE_LOW_BITS + BATCH_PIECE_MAX_BITS, 64);
    for s in BATCH_STRUCTS {
        let mut offset = 0;
        for f in s.fields {
            assert_eq!(f.offset, offset, "{}.{}", s.name, f.name);
            offset += f.scalar.bytes();
        }
        assert_eq!(s.size, offset, "{} size", s.name);
        assert_eq!(s.align, 4, "{} align", s.name);
    }
    assert_eq!(BatchFill::LAYOUT.size, 32);
    assert_eq!(PoolState::LAYOUT.size, 8);
}

/// Pack and unpack round-trip at every width boundary (0, 1, and up to
/// 32 bits a field with up to 45 in all), each field where the layout
/// puts it: fill, row and column left-aligned from bit 63, zero
/// bits down to bit 19, cover and area biased below.
///
/// Mutation checked: packing `column` at bit 19 instead of `lo` (right
/// alignment) fails this test.
#[test]
#[ignore = "p3"]
fn key_packs_and_unpacks_at_every_width_boundary() {
    const WIDTHS: [u32; 8] = [0, 1, 2, 13, 15, 17, 31, 32];
    let values = |w: u32| -> Vec<u32> {
        let max = if w == 0 { 0 } else { ((1u64 << w) - 1) as u32 };
        let mut v = vec![0, max];
        if w >= 1 {
            v.push(1);
        }
        if w >= 2 {
            v.push(max - 1);
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut combos = 0;
    for f in WIDTHS {
        for r in WIDTHS {
            for c in WIDTHS {
                if f + r + c > BATCH_PIECE_MAX_BITS {
                    continue;
                }
                combos += 1;
                let key = BatchPieceKey::new(f, r, c);
                let lo = key.lo();
                assert_eq!(lo, 64 - (f + r + c));
                for fill in values(f) {
                    for row in values(r) {
                        for column in values(c) {
                            for (cover, area) in [(-32, -2016), (0, 0), (-1, 1), (32, 2016)] {
                                let piece = BatchPiece {
                                    fill,
                                    row,
                                    column,
                                    cover,
                                    area,
                                };
                                let what = format!("widths ({f}, {r}, {c}), {piece:?}");
                                let k = key.pack(piece);
                                assert_eq!(key.unpack(k), piece, "{what}");
                                let low = ((cover + PIECE_COVER_BIAS as i32) as u64) << 12
                                    | (area + PIECE_AREA_BIAS as i32) as u64;
                                assert_eq!(k & ((1 << BATCH_PIECE_LOW_BITS) - 1), low, "{what}");
                                if lo > BATCH_PIECE_LOW_BITS {
                                    let gap = (k >> BATCH_PIECE_LOW_BITS)
                                        & ((1u64 << (lo - BATCH_PIECE_LOW_BITS)) - 1);
                                    assert_eq!(gap, 0, "{what}: bits 19 to lo");
                                }
                                if lo < 64 {
                                    let sorted = (u64::from(fill) << (r + c))
                                        | (u64::from(row) << c)
                                        | u64::from(column);
                                    assert_eq!(k >> lo, sorted, "{what}: sorted part");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(combos > 100);
}

// ------------------------------------------------------------ stages

/// The tables hold each fill's bound, row base, header and rule; the
/// segments and their fill words are the fills' in order; the widths
/// and the piece bound are the batch's.
///
/// Mutation checked: a bound of ⌈y_max / 32⌉ − 1 as the last row (which
/// misses a horizontal piece on a pixel edge at a segment's end) fails
/// this test.
#[test]
#[ignore = "p3"]
fn tables_hold_each_fills_bound() {
    for b in all_batches() {
        let q = queued(&b.fills);
        let headers: Vec<u32> = (0..q.len() as u32).rev().collect();
        let fills = with_headers(&q, &headers);
        let batch = batch_tables(&fills);
        let what = &b.name;
        assert_eq!(batch.fills.len(), q.len(), "{what}");
        let mut row_base = 0;
        let mut segments = Vec::new();
        let mut fill_of = Vec::new();
        let mut bound = 0u64;
        let (mut max_rows, mut max_columns) = (0, 0);
        for (n, f) in q.iter().enumerate() {
            let (row0, column0, rows, columns) = expected_bound(&f.segments);
            assert_eq!(
                batch.fills[n],
                BatchFill {
                    row0,
                    column0,
                    rows,
                    columns,
                    row_base,
                    header: headers[n],
                    rule: f.rule,
                    reserved0: 0,
                },
                "{what}, fill {n}"
            );
            row_base += rows + 1;
            segments.extend_from_slice(&f.segments);
            fill_of.extend(std::iter::repeat_n(n as u32, f.segments.len()));
            bound += f.segments.iter().map(segment_bound).sum::<u64>();
            max_rows = max_rows.max(rows);
            max_columns = max_columns.max(columns);
        }
        assert_eq!(batch.segments, segments, "{what}: segments");
        assert_eq!(batch.fill_of, fill_of, "{what}: fill words");
        assert_eq!(batch.row_words, row_base, "{what}: row words");
        assert_eq!(batch.pieces_bound, bound, "{what}: piece bound");
        assert_eq!(
            batch.key,
            BatchPieceKey::for_batch(q.len() as u32, max_rows, max_columns),
            "{what}: widths"
        );
    }
}

/// Emit gives each fill's pieces, as the single-fill emit gives them, in
/// batch order, repacked with the fill's index and its row and column
/// relative to the fill's bound; the count is within the piece bound.
///
/// Mutation checked: rows relative to the fill's first entry row instead
/// of its bound fails this test.
#[test]
#[ignore = "p3"]
fn emit_is_each_fills_pieces_in_order() {
    for b in all_batches() {
        let q = queued(&b.fills);
        let fills = with_headers(&q, &slots(0, q.len()));
        let batch = batch_tables(&fills);
        let got = emit_batch(&batch);
        let mut want = Vec::new();
        for (n, f) in q.iter().enumerate() {
            let bf = batch.fills[n];
            for k in rasterize::emit_pieces(&f.segments) {
                let (px, py, cover, area) = rasterize::unpack_piece(k);
                let (row, column) = (py - bf.row0, px - bf.column0);
                assert!(
                    (0..bf.rows as i32).contains(&row) && (0..bf.columns as i32).contains(&column),
                    "{}, fill {n}: piece ({px}, {py}) outside the bound",
                    b.name
                );
                want.push(batch.key.pack(BatchPiece {
                    fill: n as u32,
                    row: row as u32,
                    column: column as u32,
                    cover,
                    area,
                }));
            }
        }
        assert_eq!(got.len(), want.len(), "{}: piece count", b.name);
        assert!(got.len() as u64 <= batch.pieces_bound, "{}: bound", b.name);
        assert!(got == want, "{}: pieces differ", b.name);
    }
}

/// The sort is stable on bits `lo` to 63, the pieces come out in
/// (fill, row, column) order, and the sorted bits are the widths' sum.
///
/// Mutation checked: sorting on bits 0 to 63 (cover and area too) fails
/// this test.
#[test]
#[ignore = "p3"]
fn sort_orders_by_fill_row_column() {
    for b in all_batches() {
        let q = queued(&b.fills);
        let fills = with_headers(&q, &slots(0, q.len()));
        let batch = batch_tables(&fills);
        let key = batch.key;
        let bits = key.fill_bits + key.row_bits + key.column_bits;
        assert!(bits <= BATCH_PIECE_MAX_BITS, "{}", b.name);
        assert_eq!(key.lo(), 64 - bits, "{}: lo", b.name);
        let pieces = emit_batch(&batch);
        let got = sort_batch(&pieces, key);
        let mut want = pieces.clone();
        if key.lo() < 64 {
            want.sort_by_key(|k| k >> key.lo());
        }
        assert!(
            got == want,
            "{}: not a stable sort on bits lo to 63",
            b.name
        );
        let order: Vec<_> = got
            .iter()
            .map(|&k| {
                let p = key.unpack(k);
                (p.fill, p.row, p.column)
            })
            .collect();
        assert!(
            order.is_sorted(),
            "{}: not in (fill, row, column) order",
            b.name
        );
    }
}

/// Every fill's entries, row table and header in the pool equal the
/// single-fill model's, with bases at the pool position, and the whole
/// chain equals the stage functions run one after another.
///
/// Mutation checked: keeping entries of (0, 0) fails this test, and so
/// does writing every fill's row table at `row_end` without its
/// `row_base`.
#[test]
#[ignore = "p3"]
fn each_fill_in_the_pool_equals_the_fill_alone() {
    for b in all_batches() {
        let q = queued(&b.fills);
        let headers = slots(0, q.len());
        let fills = with_headers(&q, &headers);
        let mut pool = PoolBuffers::default();
        let run = rasterize_batch(&fills, &mut pool);
        check_pool(&b.name, &q, &headers, &run, PoolState::default(), &pool);

        let batch = batch_tables(&fills);
        let pieces = emit_batch(&batch);
        let sorted = sort_batch(&pieces, batch.key);
        let mut staged = PoolBuffers::default();
        reduce_batch(&sorted, &batch, &mut staged);
        assert_eq!(run.batch, batch, "{}: tables", b.name);
        assert!(run.pieces == pieces, "{}: pieces", b.name);
        assert!(run.sorted == sorted, "{}: sorted pieces", b.name);
        assert!(pool == staged, "{}: pool", b.name);
    }
}

/// Raster values read from the pool equal `cpu`'s.
///
/// Mutation checked: summing a run per (row, column) without the fill
/// (two fills' pixels merged) fails this test on "triangle twice".
#[test]
#[ignore = "p3"]
fn raster_values_equal_cpu() {
    for b in all_batches() {
        let q = queued(&b.fills);
        let headers = slots(0, q.len());
        let mut pool = PoolBuffers::default();
        rasterize_batch(&with_headers(&q, &headers), &mut pool);
        let mut cpu = CpuRenderer::new();
        for (n, f) in b.fills.iter().enumerate() {
            let id = cpu
                .rasterize(f)
                .unwrap_or_else(|e| panic!("{}, fill {n}: cpu: {e}", b.name));
            let want = cpu.raster_value(id).expect("cpu raster value");
            let got = value_in(&pool, &pool.headers[headers[n] as usize]);
            assert!(got == want, "{}, fill {n}: raster value differs", b.name);
            cpu.release(id).expect("cpu release");
        }
    }
}

/// A batch appended to a non-empty pool, with header slots out of order
/// and past the end, leaves the earlier rasters' bytes and headers as
/// they were, and its own fills are each the fill alone.
///
/// Mutation checked: appending at index 0 instead of the state's ends
/// fails this test.
#[test]
#[ignore = "p3"]
fn appending_leaves_earlier_rasters_unchanged() {
    let hand = hand_batches();
    let first = &hand[hand.len() - 2];
    let q0 = queued(&first.fills);
    let mut pool = PoolBuffers::default();
    rasterize_batch(&with_headers(&q0, &slots(0, q0.len())), &mut pool);
    let earlier = pool.clone();
    for b in generated_batches()
        .into_iter()
        .chain(multiapp_batches().into_iter().take(1))
    {
        let q = queued(&b.fills);
        let mut headers = slots(earlier.headers.len() as u32, q.len());
        headers.reverse();
        if let Some(h) = headers.first_mut() {
            *h += 5;
        }
        let mut after = earlier.clone();
        let run = rasterize_batch(&with_headers(&q, &headers), &mut after);
        let what = format!("{} after {}", b.name, first.name);
        assert!(
            after.entries[..earlier.entries.len()] == earlier.entries[..],
            "{what}: earlier entries"
        );
        assert!(
            after.row_starts[..earlier.row_starts.len()] == earlier.row_starts[..],
            "{what}: earlier row words"
        );
        assert_eq!(
            &after.headers[..earlier.headers.len()],
            &earlier.headers[..],
            "{what}: earlier headers"
        );
        let end = headers
            .iter()
            .map(|&h| h as usize + 1)
            .max()
            .unwrap_or(0)
            .max(earlier.headers.len());
        assert_eq!(after.headers.len(), end, "{what}: header count");
        let start = earlier.headers.len();
        for (slot, h) in after.headers.iter().enumerate().skip(start) {
            if !headers.contains(&(slot as u32)) {
                assert_eq!(*h, RasterHeader::default(), "{what}: unused slot {slot}");
            }
        }
        check_pool(&what, &q, &headers, &run, earlier.state, &after);
    }
}

/// Two batches give the pool that one batch of both gives.
///
/// Mutation checked: starting each batch's row words at 0 instead of
/// the state's `row_end` fails this test.
#[test]
#[ignore = "p3"]
fn two_batches_equal_one_batch_of_both() {
    let hand = hand_batches();
    let generated = generated_batches();
    let multiapp = multiapp_batches();
    let mut pairs: Vec<(String, Vec<PreparedFill>, Vec<PreparedFill>)> = vec![
        (
            "hand-made, then multi-app".into(),
            hand[hand.len() - 3].fills.clone(),
            multiapp[0].fills.clone(),
        ),
        (
            "two generated".into(),
            generated[0].fills.clone(),
            generated[1].fills.clone(),
        ),
        (
            "one fill, then the rest".into(),
            vec![one_piece()],
            hand[hand.len() - 1].fills.clone(),
        ),
        (
            "an empty batch, then the rest".into(),
            vec![],
            generated[2].fills.clone(),
        ),
    ];
    let split = multiapp[1].fills.clone();
    let (a, c) = split.split_at(split.len() / 2);
    pairs.push(("a multi-app scene halved".into(), a.to_vec(), c.to_vec()));
    for (what, a, c) in pairs {
        let (qa, qc) = (queued(&a), queued(&c));
        let mut two = PoolBuffers::default();
        rasterize_batch(&with_headers(&qa, &slots(0, qa.len())), &mut two);
        rasterize_batch(
            &with_headers(&qc, &slots(qa.len() as u32, qc.len())),
            &mut two,
        );
        let both: Vec<PreparedFill> = a.iter().chain(&c).cloned().collect();
        let qb = queued(&both);
        let mut one = PoolBuffers::default();
        rasterize_batch(&with_headers(&qb, &slots(0, qb.len())), &mut one);
        assert_eq!(two.state, one.state, "{what}: state");
        assert!(two.entries == one.entries, "{what}: entries");
        assert!(two.row_starts == one.row_starts, "{what}: row words");
        assert!(two.headers == one.headers, "{what}: headers");
    }
}
