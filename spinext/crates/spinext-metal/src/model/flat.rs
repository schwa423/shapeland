// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's model of the flat stage ("Test surfaces", "The model"):
//! the CPU's tables for (path, placement) pairs cut into chains, and the
//! words `flat_transform`, the scan and `flat_expand` write, in the
//! layout of "The layout, exactly".
//!
//! Every write index of the kernels is clamped here as the document gives
//! it, so that the model states, word for word, what the kernels write on
//! any input, and the overflow word is set as "When a bound is wrong"
//! defines it. Tested by `spinext-metal/tests/model_flat.rs`.

use core::ops::Range;

use spinext_core::flat::{item_bound, piece_bound, validate_flat, validate_placed};
use spinext_core::layout::{BatchFill, BatchItem, BatchPiece, BatchPieceKey, ITEM_CELLS, Segment};
use spinext_core::{FlatPath, Placed, transform_point};

use super::batch::{Batch, item_counts, sort_batch};
use super::rasterize::{cell_count, item_pieces, rule_word};
use crate::msl::{RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS, RC_OVERFLOW, RC_WORDS};

/// A chain's segment base is a multiple of this.
pub const FLAT_SEGMENT_ALIGN: u32 = 64;
/// A chain's item base is a multiple of this.
pub const FLAT_ITEM_ALIGN: u32 = 32;

/// The transform table's 80-byte row, one per fill with n > 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatRow {
    /// Σ n over the flush's earlier rows.
    pub dense_base: u32,
    /// The chain's `segment_base` plus Σ n over the chain's earlier rows.
    pub out_base: u32,
    /// The path's first word in the arena.
    pub arena_base: u32,
    /// n.
    pub segments: u32,
    /// `arena_base` + 2n: the path's first subpath end.
    pub ends_base: u32,
    /// The path's kept subpaths.
    pub subpaths: u32,
    /// The fill's index in its chain.
    pub fill: u32,
    /// 0.
    pub pad: u32,
    /// The placement's A.
    pub a: [i64; 4],
    /// The placement's C.
    pub c: [i64; 2],
}

/// One flat chain of the flush.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatChain {
    /// Its rows (fills with n > 0).
    pub rows: Range<u32>,
    /// A multiple of [`FLAT_SEGMENT_ALIGN`].
    pub segment_base: u32,
    /// Σ n: `RC_FLAT_LEN` and the scan's cap.
    pub segments: u32,
    /// A multiple of [`FLAT_ITEM_ALIGN`].
    pub item_base: u32,
    /// Σ I, or the forced reserve.
    pub item_bound: u32,
    /// Σ P, or the forced reserve.
    pub piece_bound: u64,
}

/// The CPU-written tables of a flush's flat fills.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatTables {
    /// The arena's used words.
    pub arena: Vec<u32>,
    /// The transform table.
    pub rows: Vec<FlatRow>,
    /// The chains, in order.
    pub chains: Vec<FlatChain>,
}

/// Every buffer the flat stage writes, as the GPU stage leaves them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatStageOutput {
    /// The tables the stage read.
    pub tables: FlatTables,
    /// Per slot; padding slots zero.
    pub segments: Vec<Segment>,
    /// Per slot: the fill's index in its chain; padding slots zero.
    pub fill_index: Vec<u32>,
    /// Per slot: the segment's item count; padding slots zero.
    pub item_count: Vec<u32>,
    /// Per chain from its `item_base`; slots past `RC_ITEMS` zero.
    pub items: Vec<BatchItem>,
    /// Per chain: `RC_FLAT_LEN`, `RC_FLAT_TOTAL`, `RC_ITEMS`,
    /// `RC_OVERFLOW` bit 1; others 0.
    pub rc: Vec<[u32; RC_WORDS]>,
}

/// The steps of the kernels' binary searches (design/017 "Kernels").
const SEARCH_STEPS: u32 = 32;

/// ⌈v / a⌉·a.
fn align_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// A count as a `u32`: every table index and size the kernels read is a
/// `uint`.
///
/// # Panics
///
/// If `v` exceeds `u32::MAX`.
fn word_of(v: usize) -> u32 {
    u32::try_from(v).expect("a table within 2^32 words")
}

/// The last index in 0..`len` whose value (`at`) is at most `key`, by the
/// kernels' search (`batch_row_words`' form): at most 32 halvings of
/// [lo, hi), starting from 0, which the caller ensures is at most `key`.
/// 0 when `len` is 0 or 1.
fn last_at_most(len: u32, key: u32, at: impl Fn(u32) -> u32) -> u32 {
    let (mut lo, mut hi) = (0u32, len);
    let mut step = 0;
    while step < SEARCH_STEPS && hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if at(mid) <= key {
            lo = mid;
        } else {
            hi = mid;
        }
        step += 1;
    }
    lo
}

/// The first index in 0..`len` whose value (`at`) exceeds `key`, by at
/// most 32 halvings of [lo, hi); `len` when none does.
fn first_above(len: u32, key: u32, at: impl Fn(u32) -> u32) -> u32 {
    let (mut lo, mut hi) = (0u32, len);
    let mut step = 0;
    while step < SEARCH_STEPS && lo < hi {
        let mid = lo + (hi - lo) / 2;
        if at(mid) > key {
            hi = mid;
        } else {
            lo = mid + 1;
        }
        step += 1;
    }
    lo
}

/// The CPU's tables: each path appended to the arena in input order (a
/// path given twice is copied twice), chains of `chains`' lengths (in
/// fills) in order, each chain's bounds capped by `reserve` (pieces,
/// items; [u32::MAX; 2] for none).
///
/// A chain's `piece_bound` is min(Σ P, `reserve[0]`) and its
/// `item_bound` min(Σ I, `reserve[1]`), the sums over all its fills
/// (n = 0 ones add 0), saturating.
///
/// # Panics
///
/// If `chains` does not sum to the fills, a path fails `validate_flat`,
/// or a table exceeds 2^32 words.
pub fn flat_tables(
    fills: &[(&FlatPath, Placed)],
    chains: &[usize],
    reserve: [u32; 2],
) -> FlatTables {
    assert_eq!(
        chains.iter().sum::<usize>(),
        fills.len(),
        "the chain lengths sum to the fills"
    );
    let mut t = FlatTables::default();
    let mut dense = 0u32;
    let (mut segment_base, mut item_base) = (0u32, 0u32);
    let mut first = 0usize;
    for &len in chains {
        let rows_start = word_of(t.rows.len());
        let mut in_chain = 0u32;
        let (mut pieces, mut items) = (0u64, 0u64);
        for (k, &(f, placed)) in fills[first..first + len].iter().enumerate() {
            let fig = validate_flat(f).expect("a path that passes validate_flat");
            pieces = pieces.saturating_add(piece_bound(&fig, placed.a));
            items = items.saturating_add(item_bound(&fig, placed.a));
            let n = fig.segments;
            if n == 0 {
                continue;
            }
            let arena_base = word_of(t.arena.len());
            // The kept subpaths' points, then one end per kept subpath,
            // counted from the path's first kept point.
            let mut ends = Vec::with_capacity(fig.subpaths as usize);
            let mut kept = 0u32;
            let mut start = 0usize;
            for &end in &f.subpath_ends {
                let sub = &f.points[start..end as usize];
                start = end as usize;
                if sub.len() < 2 {
                    continue;
                }
                for q in sub {
                    t.arena.push(q[0] as u32);
                    t.arena.push(q[1] as u32);
                }
                kept += word_of(sub.len());
                ends.push(kept);
            }
            debug_assert_eq!(kept, n, "n is the kept subpaths' points");
            let subpaths = word_of(ends.len());
            t.arena.extend_from_slice(&ends);
            t.rows.push(FlatRow {
                dense_base: dense,
                out_base: segment_base + in_chain,
                arena_base,
                segments: n,
                ends_base: arena_base + 2 * n,
                subpaths,
                fill: word_of(k),
                pad: 0,
                a: placed.a,
                c: placed.c,
            });
            dense += n;
            in_chain += n;
        }
        first += len;
        let item_bound = items.min(u64::from(reserve[1])) as u32;
        t.chains.push(FlatChain {
            rows: rows_start..word_of(t.rows.len()),
            segment_base,
            segments: in_chain,
            item_base,
            item_bound,
            piece_bound: pieces.min(u64::from(reserve[0])),
        });
        segment_base = align_up(segment_base + in_chain, FLAT_SEGMENT_ALIGN);
        item_base = align_up(item_base + item_bound, FLAT_ITEM_ALIGN);
    }
    t
}

/// The slots and items the tables' chains take: the last chain's
/// `segment_base` + `segments` and `item_base` + `item_bound`; 0 with no
/// chain.
fn lengths(t: &FlatTables) -> (usize, usize) {
    t.chains.last().map_or((0, 0), |c| {
        (
            (c.segment_base + c.segments) as usize,
            (c.item_base + c.item_bound) as usize,
        )
    })
}

/// `flat_transform`: (segments, fill indices, item counts) per slot.
///
/// One thread per dense segment g, 0 to Σ n over the rows: its row f, the
/// last whose `dense_base` is at most g; l = g − `dense_base`; its
/// subpath, the first whose end exceeds l; the successor l + 1, or the
/// subpath's first point at its end; both points by R19b's vertex rule
/// (k = 39); written at `out_base` + l with the row's `fill` and the
/// segment's item count (0 if horizontal, else ⌈(M + 1)/8⌉). Clamped: f
/// to max(rows, 1) − 1, l to max(n, 1) − 1, every arena index to the
/// arena's words less one, the subpath to max(count, 1) − 1, the output
/// index to the slots less one.
pub fn flat_transform(t: &FlatTables) -> (Vec<Segment>, Vec<u32>, Vec<u32>) {
    let (slots, _) = lengths(t);
    let mut segments = vec![Segment::default(); slots];
    let mut fill_index = vec![0u32; slots];
    let mut item_count = vec![0u32; slots];
    let rows = word_of(t.rows.len());
    let total = t
        .rows
        .iter()
        .fold(0u32, |sum, r| sum.wrapping_add(r.segments));
    let last_word = word_of(t.arena.len()).saturating_sub(1);
    let arena = |i: u32| t.arena[i.min(last_word) as usize];
    let last_slot = word_of(slots).saturating_sub(1);
    for g in 0..total {
        let f = last_at_most(rows, g, |r| t.rows[r as usize].dense_base);
        let row = &t.rows[f.min(rows.max(1) - 1) as usize];
        let l = g.wrapping_sub(row.dense_base).min(row.segments.max(1) - 1);
        let end_of = |s: u32| arena(row.ends_base.wrapping_add(s));
        let sub = first_above(row.subpaths, l, end_of).min(row.subpaths.max(1) - 1);
        let start = if sub == 0 { 0 } else { end_of(sub - 1) };
        let next = if l.wrapping_add(1) == end_of(sub) {
            start
        } else {
            l.wrapping_add(1)
        };
        let placed = Placed { a: row.a, c: row.c };
        let vertex = |i: u32| {
            let at = row.arena_base.wrapping_add(i.wrapping_mul(2));
            let q = [arena(at) as i32, arena(at.wrapping_add(1)) as i32];
            transform_point(&placed, q)
        };
        let ([x0, y0], [x1, y1]) = (vertex(l), vertex(next));
        let s = Segment { x0, y0, x1, y1 };
        let out = row.out_base.wrapping_add(l).min(last_slot) as usize;
        segments[out] = s;
        fill_index[out] = row.fill;
        item_count[out] = cell_count(&s).div_ceil(ITEM_CELLS);
    }
    (segments, fill_index, item_count)
}

/// The scan: exclusive positions of counts[..min(len, cap)], and the total.
///
/// The total is a `uint` sum, as the scan's kernels compute it.
///
/// # Panics
///
/// If min(len, cap) exceeds `counts`' length.
pub fn flat_scan(counts: &[u32], len: u32, cap: u32) -> (Vec<u32>, u32) {
    let values = &counts[..len.min(cap) as usize];
    let mut positions = Vec::with_capacity(values.len());
    let mut total = 0u32;
    for &v in values {
        positions.push(total);
        total = total.wrapping_add(v);
    }
    (positions, total)
}

/// `flat_expand`: items 0..min(total, bound), and whether total > bound.
///
/// Item `gid`: the last segment j whose position is at most `gid`, by a
/// search of at most 32 steps, with `first` = (`gid` − `positions[j]`)·
/// `ITEM_CELLS`.
///
/// # Panics
///
/// If `positions` is empty while min(total, bound) is not 0.
pub fn flat_expand(positions: &[u32], total: u32, bound: u32) -> (Vec<BatchItem>, bool) {
    let len = word_of(positions.len());
    let items = (0..total.min(bound))
        .map(|gid| {
            let j = last_at_most(len, gid, |k| positions[k as usize]);
            BatchItem {
                segment: j,
                first: gid
                    .wrapping_sub(positions[j as usize])
                    .wrapping_mul(ITEM_CELLS),
            }
        })
        .collect();
    (items, total > bound)
}

/// All of them for every chain, as the GPU stage leaves its buffers.
///
/// Per chain: the scan over its item counts from its `segment_base`, with
/// length (`RC_FLAT_LEN`) and cap its `segments`; `flat_expand` up to its
/// `item_bound`, written from its `item_base`; its counts row holding
/// `RC_FLAT_LEN`, `RC_FLAT_TOTAL` (the scan's total), `RC_ITEMS` (min(total,
/// bound)) and `RC_OVERFLOW` bit 1 when the total exceeds the bound.
pub fn flat_stage(t: FlatTables) -> FlatStageOutput {
    let (segments, fill_index, item_count) = flat_transform(&t);
    let (_, items_len) = lengths(&t);
    let mut items = vec![BatchItem::default(); items_len];
    let mut rc = Vec::with_capacity(t.chains.len());
    for chain in &t.chains {
        let counts = &item_count[chain.segment_base as usize..];
        let (positions, total) = flat_scan(counts, chain.segments, chain.segments);
        let (expanded, overflow) = flat_expand(&positions, total, chain.item_bound);
        let base = chain.item_base as usize;
        items[base..base + expanded.len()].copy_from_slice(&expanded);
        let mut words = [0u32; RC_WORDS];
        words[RC_FLAT_LEN as usize] = chain.segments;
        words[RC_FLAT_TOTAL as usize] = total;
        words[RC_ITEMS as usize] = total.min(chain.item_bound);
        if overflow {
            words[RC_OVERFLOW as usize] |= 2;
        }
        rc.push(words);
    }
    FlatStageOutput {
        tables: t,
        segments,
        fill_index,
        item_count,
        items,
        rc,
    }
}

/// Chain `c`'s `Batch` as its kernels read it: segments, `fill_of` and
/// items from `out`'s region of the chain (items to its RC_ITEMS);
/// one `BatchFill` per fill of the chain, n = 0 ones included: the
/// corner box, `row_base` the prefix of rows + 1, `header` the fill's
/// index in the chain, `rule` its path's; `key` = `for_batch` of the
/// fill count and the largest corner-box rows and columns;
/// `pieces_bound` the chain's `piece_bound`; `row_words` Σ (rows + 1).
///
/// # Panics
///
/// If `c` is not a chain of `out`, `chains` does not cover the fills
/// up to chain `c`, or a fill fails `validate_flat` or
/// `validate_placed`.
pub fn flat_batch(
    fills: &[(&FlatPath, Placed)],
    chains: &[usize],
    out: &FlatStageOutput,
    c: usize,
) -> Batch {
    let chain = &out.tables.chains[c];
    let (lo, hi) = (
        chain.segment_base as usize,
        (chain.segment_base + chain.segments) as usize,
    );
    let kept = out.rc[c][RC_ITEMS as usize] as usize;
    let ib = chain.item_base as usize;
    let mut batch = Batch {
        segments: out.segments[lo..hi].to_vec(),
        fill_of: out.fill_index[lo..hi].to_vec(),
        items: out.items[ib..ib + kept].to_vec(),
        pieces_bound: chain.piece_bound,
        ..Batch::default()
    };
    let first: usize = chains[..c].iter().sum();
    let (mut rows, mut columns) = (0u32, 0u32);
    for (k, &(f, placed)) in fills[first..first + chains[c]].iter().enumerate() {
        let fig = validate_flat(f).expect("a path that passes validate_flat");
        let b = validate_placed(&fig, &placed).expect("a placement that passes validate_placed");
        batch.fills.push(BatchFill {
            row0: b.row0,
            column0: b.column0,
            rows: b.rows,
            columns: b.columns,
            row_base: batch.row_words,
            header: word_of(k),
            rule: rule_word(f.rule),
            reserved0: 0,
        });
        batch.row_words += b.rows + 1;
        rows = rows.max(b.rows);
        columns = columns.max(b.columns);
    }
    batch.key = BatchPieceKey::for_batch(word_of(chains[c]), rows, columns);
    batch
}

/// `emit_batch_items`' count, scan and emit over `batch.items` as
/// given (without its check that they are the segments' whole table),
/// the pieces at the first min(total, `reserve`) positions kept, then
/// `sort_batch`.
pub fn flat_chain_keys(batch: &Batch, reserve: u64) -> Vec<u64> {
    // Count: each item's pieces.
    let counts = item_counts(batch);
    // Scan: each item's first position.
    let mut starts = Vec::with_capacity(counts.len());
    let mut total = 0u64;
    for &n in &counts {
        starts.push(total);
        total += u64::from(n);
    }
    // Emit: each item's pieces from its position, those at or past the
    // reserve skipped.
    let kept = total.min(reserve);
    let mut out = vec![0u64; kept as usize];
    for (item, &start) in batch.items.iter().zip(&starts) {
        let fill = batch.fill_of[item.segment as usize];
        let bound = batch.fills[fill as usize];
        let s = &batch.segments[item.segment as usize];
        let mut at = start;
        item_pieces(s, item.first, ITEM_CELLS, |px, py, cover, area| {
            if at < kept {
                out[at as usize] = batch.key.pack(BatchPiece {
                    fill,
                    row: (py - i64::from(bound.row0)) as u32,
                    column: (px - i64::from(bound.column0)) as u32,
                    cover: cover as i32,
                    area: area as i32,
                });
            }
            at += 1;
        });
    }
    sort_batch(&out, batch.key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A = 2^39·I, C = 0: each vertex is its stored point.
    const UNIT: ([i64; 4], [i64; 2]) = ([1 << 39, 0, 0, 1 << 39], [0, 0]);

    fn seg(x0: i32, y0: i32, x1: i32, y1: i32) -> Segment {
        Segment { x0, y0, x1, y1 }
    }

    /// Tables of one chain of `slots` slots over `arena` and `rows`.
    fn tables(arena: Vec<u32>, rows: Vec<FlatRow>, slots: u32) -> FlatTables {
        let n = word_of(rows.len());
        FlatTables {
            arena,
            rows,
            chains: vec![FlatChain {
                rows: 0..n,
                segment_base: 0,
                segments: slots,
                item_base: 0,
                item_bound: 0,
                piece_bound: 0,
            }],
        }
    }

    /// The row of a path of `n` points at arena word 0, its ends at 2n.
    fn row(n: u32, subpaths: u32) -> FlatRow {
        FlatRow {
            segments: n,
            ends_base: 2 * n,
            subpaths,
            a: UNIT.0,
            c: UNIT.1,
            ..FlatRow::default()
        }
    }

    /// The output index clamped to the slots less one: a row whose
    /// `out_base` lies past the slots writes every segment to the last
    /// slot, the last thread's last.
    ///
    /// Mutation caught: the output clamp removed (an index out of
    /// bounds).
    #[test]
    fn output_index_clamped() {
        let mut r = row(2, 1);
        r.out_base = 5;
        let (s, f, c) = flat_transform(&tables(vec![1, 2, 3, 4, 2], vec![r], 2));
        assert_eq!(s, vec![Segment::default(), seg(3, 4, 1, 2)]);
        assert_eq!((f, c), (vec![0, 0], vec![0, 1]));
    }

    /// Every arena index clamped to the arena's words less one: a row
    /// whose `arena_base` lies past the arena reads its last word for
    /// every coordinate.
    ///
    /// Mutation caught: the arena clamp removed (an index out of bounds).
    #[test]
    fn arena_index_clamped() {
        let mut r = row(2, 1);
        r.arena_base = 100;
        let (s, _, _) = flat_transform(&tables(vec![1, 2, 3, 4, 2], vec![r], 2));
        assert_eq!(s, vec![seg(2, 2, 2, 2), seg(2, 2, 2, 2)]);
    }

    /// The subpath index clamped to max(count, 1) − 1: with a subpath end
    /// (1) below n (2), the search for l = 1 finds no end above it; the
    /// clamp keeps subpath 0, whose end 1 is not l + 1, so the successor
    /// is point 2 (the words after the ends, (1, 2)).
    ///
    /// Mutation caught: the subpath clamp removed (subpath 1, whose end
    /// is the next word, 2: the successor becomes its first point, 1).
    #[test]
    fn subpath_index_clamped() {
        let (s, _, _) = flat_transform(&tables(vec![0, 0, 10, 0, 1, 2], vec![row(2, 1)], 2));
        assert_eq!(s, vec![seg(0, 0, 0, 0), seg(10, 0, 1, 2)]);
    }

    /// l clamped to max(n, 1) − 1: a row of n = 3 whose successor's
    /// dense base is 5 takes threads 0 to 3; thread 3 writes as thread 2
    /// does, leaving slot 3 zero.
    ///
    /// Mutation caught: the l clamp removed (slot 3 written).
    #[test]
    fn local_index_clamped() {
        let mut second = row(1, 1);
        second.dense_base = 5;
        let arena = vec![0, 0, 64, 0, 0, 64, 3];
        let (s, _, _) = flat_transform(&tables(arena, vec![row(3, 1), second], 4));
        assert_eq!(
            s,
            vec![
                seg(0, 0, 64, 0),
                seg(64, 0, 0, 64),
                seg(0, 64, 0, 0),
                Segment::default()
            ]
        );
    }
}
