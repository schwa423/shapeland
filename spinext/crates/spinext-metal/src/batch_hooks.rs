// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test hooks of the deferred, batched rasterize (design/007,
//! "Rasterize: deferred, batched, written into the pool"), re-exported
//! from [`crate::renderer::testing`]. Not a stable interface.
//!
//! `rasterize` and `rasterize_all` validate and queue; the queue is
//! flushed by the next render, by `raster_value` or `release` of a
//! queued fill, or by [`MetalRenderer::flush`]. A flush cuts the queue,
//! in queue order, into chains whose summed piece bounds fit the piece
//! capacity (`force_piece_capacity` forces it, as for design/006's
//! chunks); a fill whose own bound exceeds the capacity is taken out of
//! the chains and rasterized in chunks, in a command buffer of its own.
//! Every chain of a flush is encoded in one command buffer: the render's
//! own for a render's flush (place on the GPU), else the flush's.
//!
//! A fresh renderer gives its rasters header slots 0, 1, 2 and so on in
//! the order they are queued, and reuses a released slot (the last
//! released first) as [`crate::model::pool::RasterPool`] does, so that
//! its pool can be compared with the model's.
//!
//! The pool is compacted when its holes exceed its live size, both
//! counted as entries plus row words (a raster's row words being its
//! fill's bound's `rows + 1`), with no lower limit.

#![cfg(target_os = "macos")]

use crate::batch::{self, GpuPool};
use crate::metal::commit_and_wait;
use crate::model::batch::{BatchRun, FillSegments};
use crate::model::pool::PoolBuffers;
use crate::raster::PieceKeys;
use crate::renderer::MetalRenderer;
use spinext_core::layout::BatchItem;

/// What the last flush did: an explicit [`MetalRenderer::flush`], or the
/// flush a render, `raster_value` or `release` makes of a non-empty
/// queue. Counts only the queue's rasterizing (and a compaction encoded
/// with it), not a render's stages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlushLog {
    /// Fills rasterized.
    pub fills: u32,
    /// Chains encoded: the batches the queue was cut into at the piece
    /// capacity, fills over the capacity left out.
    pub chains: u32,
    /// Fills over the piece capacity, each rasterized in chunks in a
    /// command buffer of its own.
    pub chunked_fills: u32,
    /// Command buffers the flush committed itself: 0 for a render's
    /// flush whose chains (and compaction and growth) went into the
    /// render's command buffer, plus those of each chunked fill.
    pub command_buffers: u32,
    /// Dispatches of the chains, the sorts' own dispatches and the
    /// chunked fills' excluded: a constant of the code path per chain.
    pub dispatches: u32,
    /// Sorts run: one per chain whose key has sorted bits.
    pub sorts: u32,
    /// Sort passes over all of the chains' sorts: per sort, ⌈sorted bits
    /// / 8⌉.
    pub sort_passes: u32,
    /// Metal buffers created, pool growth included.
    pub buffers_created: u32,
    /// Bytes the CPU read back from Metal buffers.
    pub bytes_read_back: u64,
    /// Items (design/008) of the chains: the rows of their item tables,
    /// the chunked fills' excluded.
    pub items: u32,
    /// The most pieces any one emit thread of the chains walked: the
    /// largest per-item count, at most 2·`ITEM_CELLS`; 0 when the chains
    /// have no item.
    pub largest_walk: u32,
}

/// The pool's capacity and what it did since the renderer was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolLog {
    /// Entries the pool's entry buffer holds.
    pub entry_capacity: u32,
    /// Words the pool's row buffer holds.
    pub row_capacity: u32,
    /// Times the pool grew (by doubling, with a GPU copy).
    pub grows: u32,
    /// Compactions run, forced or not.
    pub compactions: u32,
}

impl MetalRenderer {
    /// The number of fills queued and not yet rasterized.
    pub fn queued_fills(&self) -> u32 {
        self.queue.len() as u32
    }

    /// Rasterizes the queue now, in a command buffer of its own (two if a
    /// fill is chunked), and waits. With an empty queue, runs only a
    /// pending compaction, if any. After the wait the pool's bound is made
    /// exact (its state and the new rasters' headers are read, as a
    /// render does before it places); that read is not the flush's and
    /// is not in [`Self::flush_log`].
    ///
    /// # Panics
    ///
    /// As a render does, on an internal error.
    pub fn flush(&mut self) {
        self.flush_log = self.flush_queue(None).unwrap_or_default();
        self.sync_pool();
    }

    /// What the last flush did.
    pub fn flush_log(&self) -> FlushLog {
        self.flush_log
    }

    /// One batch on the GPU, as the model's
    /// [`crate::model::batch::rasterize_batch`]: the CPU's tables, emit,
    /// sort and reduce as one chain, into a pool loaded from `pool`,
    /// which is then replaced by the pool read back (entries to
    /// `state.entry_end`, row words to `state.row_end`, headers as many
    /// as the model leaves). Returns every stage's output read back:
    /// segments, fill words and fill table from the GPU's buffers, the
    /// key widths and bounds as the CPU computed them, the pieces after
    /// emit and after the sort.
    ///
    /// Ignores the forced piece capacity and leaves the renderer's own
    /// pool, queue and rasters as they were.
    ///
    /// # Panics
    ///
    /// If the batch's piece bound exceeds `MAX_KEY_CAPACITY`, or `pool`'s
    /// arrays are not as long as its state says.
    pub fn run_batch(&mut self, fills: &[FillSegments<'_>], pool: &mut PoolBuffers) -> BatchRun {
        let device = &*self.kernels.device;
        let keys = self.pieces.get_or_insert_with(|| PieceKeys::new(device));
        let sorter = &self
            .sort
            .as_ref()
            .expect("rasterize on the GPU sorts on the GPU")
            .sorter;
        batch::run_batch(&self.kernels, sorter, &mut self.chain, keys, fills, pool).0
    }

    /// [`Self::run_batch`], also returning, read back from the GPU's
    /// buffers after the chain, the item table (design/008) and the count
    /// step's output, one word per item: its number of pieces.
    ///
    /// # Panics
    ///
    /// As [`Self::run_batch`].
    pub fn run_batch_items(
        &mut self,
        fills: &[FillSegments<'_>],
        pool: &mut PoolBuffers,
    ) -> (BatchRun, Vec<BatchItem>, Vec<u32>) {
        let device = &*self.kernels.device;
        let keys = self.pieces.get_or_insert_with(|| PieceKeys::new(device));
        let sorter = &self
            .sort
            .as_ref()
            .expect("rasterize on the GPU sorts on the GPU")
            .sorter;
        batch::run_batch(&self.kernels, sorter, &mut self.chain, keys, fills, pool)
    }

    /// The renderer's pool read back, after waiting for work already
    /// committed (the queue is not flushed): entries to
    /// `state.entry_end`, row words to `state.row_end`, and the headers of
    /// slots 0 to the highest slot ever assigned. A released slot's
    /// header is unspecified.
    pub fn pool(&mut self) -> PoolBuffers {
        self.wait_flushes();
        self.pool.read_all()
    }

    /// The pool's capacity and counts.
    pub fn pool_log(&self) -> PoolLog {
        let (entry_capacity, row_capacity) = self.pool.capacity();
        PoolLog {
            entry_capacity,
            row_capacity,
            grows: self.pool.grows,
            compactions: self.pool.compactions,
        }
    }

    /// Sets the pool's capacity, so that growth runs on small scenes:
    /// `entries` entries and `row_words` row words, from which it grows by
    /// doubling.
    ///
    /// # Panics
    ///
    /// If the renderer has ever queued a fill, or either is 0.
    pub fn force_pool_capacity(&mut self, entries: u32, row_words: u32) {
        assert!(
            self.next_id == 0,
            "the pool's capacity is forced before any fill"
        );
        assert!(
            entries > 0 && row_words > 0,
            "a forced pool capacity of {entries} entries and {row_words} row words"
        );
        self.pool = GpuPool::new(&self.kernels.device, entries, row_words);
    }

    /// Flushes the queue, then compacts the pool whatever its holes, in a
    /// command buffer of its own, and waits. Every held raster keeps its
    /// value; the pool's ends become its live size. The compaction does not
    /// change [`Self::flush_log`].
    ///
    /// # Panics
    ///
    /// As a render does, on an internal error.
    pub fn force_compaction(&mut self) {
        self.flush();
        self.sync_pool();
        let command_buffer = self.kernels.command_buffer();
        let mut created = 0;
        self.pool
            .encode_compact(&self.kernels, &command_buffer, &mut created);
        if let Err(e) = commit_and_wait(&command_buffer) {
            panic!("internal error: the compaction did not complete: {e}");
        }
    }
}
