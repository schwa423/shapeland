// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The batched rasterize stage (design/007, "Rasterize: deferred,
//! batched, written into the pool"): the fills queued for a frame
//! rasterized together, with the fill's index leading the piece key, and
//! their rasters written straight into the pool at its end.
//!
//! Each step is a function from its input buffers to its output buffers:
//! [`batch_tables`] (the CPU's part: the concatenated segments, the fill
//! word of each, the per-fill table, the key widths and the bounds),
//! [`emit_batch`] (count, scan and emit), [`sort_batch`] and
//! [`reduce_batch`]. [`rasterize_batch`] runs all four.
//!
//! A fill's raster in the pool equals, value for value, what
//! [`super::rasterize::rasterize`] gives for that fill alone: the same
//! entries in the same order, the same row table and the same header,
//! with `entry_base` and `row_base` its positions in the pool.

use spinext_core::layout::{BatchFill, BatchPieceKey, Segment};

use super::pool::PoolBuffers;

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
}

/// The batch tables and bounds for `fills`, in order. A batch of no fills
/// has empty tables, widths 0 and bounds 0.
///
/// # Panics
///
/// If the key widths would exceed `BATCH_PIECE_MAX_BITS`: the caller cuts
/// such a batch.
pub fn batch_tables(fills: &[FillSegments<'_>]) -> Batch {
    let _ = fills;
    unimplemented!("p3")
}

/// Count, scan and emit: every piece of every segment of the batch,
/// segments in batch order and each segment's pieces in order of
/// parameter (as [`super::rasterize::emit_pieces`]), packed as
/// `batch.key` with the fill's index, the row and column relative to the
/// fill's bound, cover and area. Horizontal pieces of sloped segments are
/// emitted too.
pub fn emit_batch(batch: &Batch) -> Vec<u64> {
    let _ = batch;
    unimplemented!("p3")
}

/// The piece sort: a stable sort on bits `key.lo()` to 63, so that the
/// pieces come in (fill, row, column) order and a pixel's pieces are
/// adjacent in emission order. Sorts nothing when `key.lo()` is 64.
pub fn sort_batch(pieces: &[u64], key: BatchPieceKey) -> Vec<u64> {
    let _ = (pieces, key);
    unimplemented!("p3")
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
    let _ = (sorted, batch, pool);
    unimplemented!("p3")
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
    let _ = (fills, pool);
    unimplemented!("p3")
}
