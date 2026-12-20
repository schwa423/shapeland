// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's model of the flat stage ("Test surfaces", "The model"):
//! the CPU's tables for (path, placement) pairs cut into chains, and the
//! words `flat_transform`, the scan and `flat_expand` write, in the
//! layout of "The layout, exactly".
//!
//! A skeleton for step g2-t: every function is `todo!()` until step g2
//! implements it (`spinext-metal/tests/model_flat.rs`).

use core::ops::Range;

use spinext_core::layout::{BatchItem, Segment};
use spinext_core::{FlatPath, Placed};

use super::batch::Batch;
use crate::msl::RC_WORDS;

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

/// The CPU's tables: each path appended to the arena in input order (a
/// path given twice is copied twice), chains of `chains`' lengths (in
/// fills) in order, each chain's bounds capped by `reserve` (pieces,
/// items; [u32::MAX; 2] for none).
pub fn flat_tables(
    fills: &[(&FlatPath, Placed)],
    chains: &[usize],
    reserve: [u32; 2],
) -> FlatTables {
    let _ = (fills, chains, reserve);
    todo!("design/017 step g2: flat_tables")
}

/// `flat_transform`: (segments, fill indices, item counts) per slot.
pub fn flat_transform(t: &FlatTables) -> (Vec<Segment>, Vec<u32>, Vec<u32>) {
    let _ = t;
    todo!("design/017 step g2: flat_transform")
}

/// The scan: exclusive positions of counts[..min(len, cap)], and the total.
pub fn flat_scan(counts: &[u32], len: u32, cap: u32) -> (Vec<u32>, u32) {
    let _ = (counts, len, cap);
    todo!("design/017 step g2: flat_scan")
}

/// `flat_expand`: items 0..min(total, bound), and whether total > bound.
pub fn flat_expand(positions: &[u32], total: u32, bound: u32) -> (Vec<BatchItem>, bool) {
    let _ = (positions, total, bound);
    todo!("design/017 step g2: flat_expand")
}

/// All of them for every chain, as the GPU stage leaves its buffers.
pub fn flat_stage(t: FlatTables) -> FlatStageOutput {
    let _ = t;
    todo!("design/017 step g2: flat_stage")
}

/// Chain `c`'s `Batch` as its kernels read it: segments, `fill_of` and
/// items from `out`'s region of the chain (items to its RC_ITEMS);
/// one `BatchFill` per fill of the chain, n = 0 ones included: the
/// corner box, `row_base` the prefix of rows + 1, `header` the fill's
/// index in the chain, `rule` its path's; `key` = `for_batch` of the
/// fill count and the largest corner-box rows and columns;
/// `pieces_bound` the chain's `piece_bound`; `row_words` Σ (rows + 1).
pub fn flat_batch(
    fills: &[(&FlatPath, Placed)],
    chains: &[usize],
    out: &FlatStageOutput,
    c: usize,
) -> Batch {
    let _ = (fills, chains, out, c);
    todo!("design/017 step g2: flat_batch")
}

/// `emit_batch_items`' count, scan and emit over `batch.items` as
/// given (without its check that they are the segments' whole table),
/// the pieces at the first min(total, `reserve`) positions kept, then
/// `sort_batch`.
pub fn flat_chain_keys(batch: &Batch, reserve: u64) -> Vec<u64> {
    let _ = (batch, reserve);
    todo!("design/017 step g2: flat_chain_keys")
}
