// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The batched rasterize stage (design/007, "Rasterize: deferred,
//! batched, written into the pool"): the fills queued for a frame
//! rasterized together, with the fill's index leading the piece key, and
//! their rasters written straight into the pool at its end.
//!
//! Each step is a function from its input buffers to its output buffers:
//! [`batch_tables`] (the CPU's part: the concatenated segments, the fill
//! word of each, the per-fill table, the key widths, the bounds and the
//! item table), [`emit_batch_items`] (count, scan and emit per item, as
//! the kernels run them; [`emit_batch`], per segment, is its reference),
//! [`sort_batch`] and [`reduce_batch`]. [`rasterize_batch`] runs all
//! four.
//!
//! A fill's raster in the pool equals, value for value, what
//! [`super::rasterize::rasterize`] gives for that fill alone: the same
//! entries in the same order, the same row table and the same header,
//! with `entry_base` and `row_base` its positions in the pool.

use spinext_core::layout::{
    BatchFill, BatchItem, BatchPiece, BatchPieceKey, RasterHeader, Segment,
};

use super::pool::PoolBuffers;
use super::rasterize::{
    count_item_pieces, item_pieces, push_segment_items, reduce_runs, segment_pieces,
};
use spinext_core::layout::ITEM_CELLS;

/// Subpixels per pixel (R2).
const SUB: i32 = spinext_core::limits::SUBPIXELS_PER_PIXEL;

/// The grid lines (multiples of 32) strictly between `a` and `b`.
fn lines_between(a: i32, b: i32) -> u64 {
    let (lo, hi) = (i64::from(a.min(b)), i64::from(a.max(b)));
    if lo == hi {
        0
    } else {
        ((hi - 1).div_euclid(SUB.into()) - lo.div_euclid(SUB.into())) as u64
    }
}

/// design/006's bound on a segment's pieces: 1 plus the grid lines its
/// y and x cross, or 0 for a horizontal segment (R23 to R25).
fn piece_bound(s: &Segment) -> u64 {
    if s.y0 == s.y1 {
        0
    } else {
        1 + lines_between(s.y0, s.y1) + lines_between(s.x0, s.x1)
    }
}

/// A fill's bound over its segments that are not horizontal: (row0,
/// column0, rows, columns), all 0 when there are none.
pub(crate) fn fill_bound(segments: &[Segment]) -> (i32, i32, u32, u32) {
    let mut bound: Option<(i32, i32, i32, i32)> = None;
    for s in segments.iter().filter(|s| s.y0 != s.y1) {
        let (ra, rb) = (s.y0.div_euclid(SUB), s.y1.div_euclid(SUB));
        let (ca, cb) = (s.x0.div_euclid(SUB), s.x1.div_euclid(SUB));
        let (r0, r1, c0, c1) = bound.unwrap_or((ra, ra, ca, ca));
        bound = Some((
            r0.min(ra).min(rb),
            r1.max(ra).max(rb),
            c0.min(ca).min(cb),
            c1.max(ca).max(cb),
        ));
    }
    match bound {
        None => (0, 0, 0, 0),
        Some((r0, r1, c0, c1)) => (r0, c0, (r1 - r0 + 1) as u32, (c1 - c0 + 1) as u32),
    }
}

/// One fill of a batch as the caller queues it.
#[derive(Clone, Copy, Debug)]
pub struct FillSegments<'a> {
    /// The fill's segments in order, in the `layout` format.
    pub segments: &'a [Segment],
    /// [`spinext_core::layout::RULE_NON_ZERO`] or
    /// [`spinext_core::layout::RULE_EVEN_ODD`].
    pub rule: u32,
    /// The index of the raster header its raster is written to.
    pub header: u32,
}

/// What the CPU writes for a batch before the kernels run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// Every fill's segments, fills in batch order, each fill's in its
    /// own order.
    pub segments: Vec<Segment>,
    /// One word per segment: the index in the batch of its fill.
    pub fill_of: Vec<u32>,
    /// One row per fill, in batch order: its bound, `row_base`, header
    /// index and rule.
    pub fills: Vec<BatchFill>,
    /// The key widths: [`BatchPieceKey::for_batch`] of the fill count and
    /// the largest `rows` and `columns` of [`Batch::fills`].
    pub key: BatchPieceKey,
    /// An upper bound of the batch's pieces, which sizes the piece
    /// buffers: per segment that is not horizontal, 1 plus the number of
    /// multiples of 32 strictly between its end points' y plus the same
    /// for x (design/006, "Stage 4"); 0 per horizontal segment.
    pub pieces_bound: u64,
    /// The row words the batch takes in the pool: the sum over its fills
    /// of `rows + 1`.
    pub row_words: u32,
    /// The item table (design/008): [`batch_items`] of
    /// [`Batch::segments`], one row per item, the items of each segment
    /// in segment order. Count and emit run one thread per item.
    pub items: Vec<BatchItem>,
}

/// The batch tables and bounds for `fills`, in order. A batch of no fills
/// has empty tables, widths 0 and bounds 0.
///
/// # Panics
///
/// If the key widths would exceed `BATCH_PIECE_MAX_BITS`: the caller cuts
/// such a batch.
pub fn batch_tables(fills: &[FillSegments<'_>]) -> Batch {
    let mut batch = Batch::default();
    let (mut max_rows, mut max_columns) = (0, 0);
    for (n, f) in fills.iter().enumerate() {
        let (row0, column0, rows, columns) = fill_bound(f.segments);
        batch.fills.push(BatchFill {
            row0,
            column0,
            rows,
            columns,
            row_base: batch.row_words,
            header: f.header,
            rule: f.rule,
            reserved0: 0,
        });
        batch.row_words += rows + 1;
        max_rows = max_rows.max(rows);
        max_columns = max_columns.max(columns);
        batch.segments.extend_from_slice(f.segments);
        batch
            .fill_of
            .extend(core::iter::repeat_n(n as u32, f.segments.len()));
        batch.pieces_bound += f.segments.iter().map(piece_bound).sum::<u64>();
    }
    batch.items = batch_items(&batch.segments);
    let count = u32::try_from(fills.len()).expect("a batch within 2^32 fills");
    batch.key = BatchPieceKey::for_batch(count, max_rows, max_columns);
    batch
}

/// Count, scan and emit: every piece of every segment of the batch,
/// segments in batch order and each segment's pieces in order of
/// parameter (as [`super::rasterize::emit_pieces`]), packed as
/// `batch.key` with the fill's index, the row and column relative to the
/// fill's bound, cover and area. Horizontal pieces of sloped segments are
/// emitted too.
pub fn emit_batch(batch: &Batch) -> Vec<u64> {
    // Count: each segment's pieces.
    let counts: Vec<usize> = batch
        .segments
        .iter()
        .map(|s| {
            let mut c = 0;
            segment_pieces(s, |_, _, _, _| c += 1);
            c
        })
        .collect();
    // Scan: each segment's first position.
    let mut starts = Vec::with_capacity(counts.len());
    let mut total = 0usize;
    for &c in &counts {
        starts.push(total);
        total += c;
    }
    // Emit: one segment at a time, at its position.
    let mut out = vec![0u64; total];
    for ((s, &fill), &start) in batch.segments.iter().zip(&batch.fill_of).zip(&starts) {
        let bound = batch.fills[fill as usize];
        let mut n = 0;
        segment_pieces(s, |px, py, cover, area| {
            out[start + n] = batch.key.pack(BatchPiece {
                fill,
                row: (py - i64::from(bound.row0)) as u32,
                column: (px - i64::from(bound.column0)) as u32,
                cover: cover as i32,
                area: area as i32,
            });
            n += 1;
        });
    }
    out
}

/// The item table of a batch's `segments`: each segment's
/// [`super::rasterize::segment_items`], with its index in `segments`,
/// appended in segment order. Horizontal segments have no item.
pub fn batch_items(segments: &[Segment]) -> Vec<BatchItem> {
    let mut out = Vec::new();
    for (n, s) in segments.iter().enumerate() {
        push_segment_items(s, n as u32, &mut out);
    }
    out
}

/// The count step over items: per row of [`Batch::items`], the number of
/// pieces of that item ([`super::rasterize::count_item_pieces`] with
/// `ITEM_CELLS` cells), at most 2·`ITEM_CELLS`.
pub fn item_counts(batch: &Batch) -> Vec<u32> {
    batch
        .items
        .iter()
        .map(|i| count_item_pieces(&batch.segments[i.segment as usize], i.first, ITEM_CELLS))
        .collect()
}

/// Count, scan and emit over items: [`item_counts`], their exclusive
/// scan as each item's first position, and each item's pieces
/// ([`super::rasterize::item_pieces`]) written from there, packed as
/// [`emit_batch`] packs them. Equal, word for word, to [`emit_batch`]
/// of the same batch, which walks whole segments and is the reference.
///
/// # Panics
///
/// If [`Batch::items`] is not [`batch_items`] of [`Batch::segments`].
pub fn emit_batch_items(batch: &Batch) -> Vec<u64> {
    assert!(
        batch.items == batch_items(&batch.segments),
        "the item table is not the segments' items"
    );
    // Count: each item's pieces.
    let counts = item_counts(batch);
    // Scan: each item's first position.
    let mut starts = Vec::with_capacity(counts.len());
    let mut total = 0usize;
    for &c in &counts {
        starts.push(total);
        total += c as usize;
    }
    // Emit: one item at a time, at its position.
    let mut out = vec![0u64; total];
    for (item, &start) in batch.items.iter().zip(&starts) {
        let fill = batch.fill_of[item.segment as usize];
        let bound = batch.fills[fill as usize];
        let s = &batch.segments[item.segment as usize];
        let mut n = 0;
        item_pieces(s, item.first, ITEM_CELLS, |px, py, cover, area| {
            out[start + n] = batch.key.pack(BatchPiece {
                fill,
                row: (py - i64::from(bound.row0)) as u32,
                column: (px - i64::from(bound.column0)) as u32,
                cover: cover as i32,
                area: area as i32,
            });
            n += 1;
        });
    }
    out
}

/// The piece sort: a stable sort on bits `key.lo()` to 63, so that the
/// pieces come in (fill, row, column) order and a pixel's pieces are
/// adjacent in emission order. Sorts nothing when `key.lo()` is 64.
pub fn sort_batch(pieces: &[u64], key: BatchPieceKey) -> Vec<u64> {
    let mut sorted = pieces.to_vec();
    spinext_sort::sort_reference(&mut sorted, key.lo());
    sorted
}

/// The reduce step into the pool: each run of sorted pieces with the same
/// (fill, row, column) summed into an entry, entries of (0, 0) dropped,
/// `prefix` the running cover sum of the entry's row, as
/// [`super::rasterize::reduce`] does for one fill.
///
/// The batch's entries are appended at `pool.state.entry_end`, fill by
/// fill in batch order. Each fill's row table goes at
/// `pool.state.row_end + row_base` and is followed by its reserved words,
/// each holding the fill's entry count. Each fill's header is written at
/// its `header` index, `pool.headers` growing with default headers to
/// reach it; other headers are untouched. Then the state is advanced by
/// the batch's entry count and `batch.row_words`.
///
/// # Panics
///
/// If `pool`'s arrays are not exactly as long as its state says.
pub fn reduce_batch(sorted: &[u64], batch: &Batch, pool: &mut PoolBuffers) {
    let state = pool.state;
    assert_eq!(pool.entries.len(), state.entry_end as usize, "entry array");
    assert_eq!(pool.row_starts.len(), state.row_end as usize, "row array");
    let key = batch.key;
    let lo = key.lo();
    // The sorted part: equal for the pieces of one (fill, row, column).
    let pixel = |n: usize| if lo < 64 { sorted[n] >> lo } else { 0 };
    pool.row_starts
        .resize(state.row_end as usize + batch.row_words as usize, 0);
    let mut n = 0;
    for (f, bound) in batch.fills.iter().enumerate() {
        // The fill's pieces: a contiguous run, as the fill leads the key.
        let start = n;
        while n < sorted.len() && key.unpack(sorted[n]).fill == f as u32 {
            n += 1;
        }
        let run = &sorted[start..n];
        let raster = reduce_runs(
            run.len(),
            |m| pixel(start + m),
            |m| {
                let p = key.unpack(run[m]);
                (
                    bound.column0 + p.column as i32,
                    bound.row0 + p.row as i32,
                    p.cover,
                    p.area,
                )
            },
            bound.rule,
        );
        let entry_base = u32::try_from(pool.entries.len()).expect("pool within 2^32 entries");
        let row_base = state.row_end + bound.row_base;
        let count = raster.entries.len() as u32;
        let words = &mut pool.row_starts[row_base as usize..][..bound.rows as usize + 1];
        assert!(
            raster.row_starts.len() <= words.len(),
            "a raster's rows exceed its fill's bound"
        );
        words.fill(count);
        words[..raster.row_starts.len()].copy_from_slice(&raster.row_starts);
        pool.entries.extend_from_slice(&raster.entries);
        let h = bound.header as usize;
        if pool.headers.len() <= h {
            pool.headers.resize(h + 1, RasterHeader::default());
        }
        pool.headers[h] = RasterHeader {
            entry_base,
            row_base,
            ..raster.header
        };
    }
    assert_eq!(n, sorted.len(), "a piece's fill is outside the batch");
    pool.state.entry_end = u32::try_from(pool.entries.len()).expect("pool within 2^32 entries");
    pool.state.row_end = state.row_end + batch.row_words;
}

/// Every buffer one batch's stages wrote, besides the pool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchRun {
    /// The tables the CPU wrote.
    pub batch: Batch,
    /// The pieces after emit.
    pub pieces: Vec<u64>,
    /// The pieces after the sort.
    pub sorted: Vec<u64>,
}

/// The whole stage for one batch: tables, emit, sort, reduce into
/// `pool`. Returns the buffers before the pool.
pub fn rasterize_batch(fills: &[FillSegments<'_>], pool: &mut PoolBuffers) -> BatchRun {
    let batch = batch_tables(fills);
    let pieces = emit_batch_items(&batch);
    let sorted = sort_batch(&pieces, batch.key);
    reduce_batch(&sorted, &batch, pool);
    BatchRun {
        batch,
        pieces,
        sorted,
    }
}
