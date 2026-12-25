// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test hooks of the deferred, batched rasterize (design/007,
//! "Rasterize: deferred, batched, written into the pool"), re-exported
//! from [`crate::renderer::testing`]. Not a stable interface.
//!
//! `rasterize()` and `rasterize_all()` validate and queue; the queue is
//! flushed by the next render, by `raster_value()` of a queued fill, or by
//! [`MetalRenderer::flush()`], and (design/019) early, by a rasterize call
//! at a fill that closes a chain by capacity; `release()` of a queued fill
//! drops it and flushes nothing (D-71). A flush cuts the queue,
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

use objc2::rc::Retained;
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder};
use spinext_core::Error;
use spinext_core::layout::{BatchItem, Entry, MAX_KEY_CAPACITY, PoolState, RasterHeader};
use spinext_sort::metal::{IndirectCount, ResultBuffer};

use crate::batch::{self, Arg, GpuPool, read_at, run, write_at};
use crate::kernels::{bytes_of, upload};
use crate::metal::{Buffer, CommandBuffer, ComputeEncoder, commit_and_wait, compute_encoder};
use crate::model::batch::{BatchRun, FillSegments, batch_tables};
use crate::model::pool::PoolBuffers;
use crate::msl::{
    BatchParams, FILL_WORDS, RASTER_SCAN_BLOCK, RASTER_THREADS, RasterParams, ScanParams,
};
use crate::raster::{PieceKeys, RC_ENTRIES, RC_ITEMS, RC_KEYS, RC_RUNS, RC_WORDS};
use crate::renderer::MetalRenderer;

/// What the last group of flushes did (design/019, section 7): the early
/// flushes since the last flush that was not early, and that flush (an
/// explicit [`MetalRenderer::flush()`], or the flush a render or
/// `raster_value()` makes of a non-empty queue; `release()` flushes
/// nothing, D-71), summed field by field; with no early flush, that flush
/// alone. A flush that finds nothing to do leaves the log of a group with
/// an early flush as the group's sum. Counts only the queue's rasterizing
/// (and a compaction encoded with it), not a render's stages.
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
    /// Compute passes (compute command encoders) the flush opened, over
    /// all of its chains and command buffers: each chain's emit pass,
    /// its sort's and its reduce pass, those of each chunked fill, and
    /// those of a compaction or growth encoded with it. Counted where
    /// each encoder is made.
    pub compute_passes: u32,
    /// Sorts run: one per chain whose key has sorted bits.
    pub sorts: u32,
    /// Sort passes over all of the chains' sorts: per sort, ⌈sorted bits
    /// / 8⌉.
    pub sort_passes: u32,
    /// Metal buffers created, pool growth included.
    pub buffers_created: u32,
    /// Bytes the CPU read back from Metal buffers during the flush
    /// itself: what the thread's [`crate::metal::Tally`] counted from the
    /// start of the flush of the queue to its return, a wait for an
    /// earlier flush, a chunked fill's counts word and the pool read that
    /// settles a due compaction included; and the overflow words not yet
    /// read of the prepared chains that last used the staging set taken (of
    /// every complete set when a due compaction is settled) and of the flat
    /// chains found complete. The read of the pool that
    /// [`MetalRenderer::flush()`], `raster_value()` and `release()` make
    /// (its headers, row words and state, to make the bounds exact;
    /// `release()` reads only what has completed) is not the flush's and
    /// is not included: below [`crate::renderer::testing::Stages::Place`] a render's is
    /// in its frame log's `bytes_read_back`, and the others' are counted
    /// only in the thread's tally.
    pub bytes_read_back: u64,
    /// Items (design/008) of the chains: the rows of their item tables,
    /// the chunked fills' excluded.
    pub items: u32,
    /// The most pieces any one emit thread of the chains walked: the
    /// largest per-item count, at most 2·`ITEM_CELLS`; 0 when the chains
    /// have no item.
    pub largest_walk: u32,
    /// design/017: flat fills rasterized from the flat queue, in flat
    /// chains. A flat fill over the piece capacity, transformed on the
    /// CPU and queued as a prepared fill, counts in [`Self::fills`] and
    /// in [`Self::chunked_fills`] or a prepared chain, never here.
    /// [`Self::fills`] includes these.
    pub flat_fills: u32,
    /// design/017: flat chains encoded. [`Self::chains`] includes them,
    /// and [`Self::dispatches`] and [`Self::sorts`] their dispatches (the
    /// flush's one transform dispatch, then per flat chain the scan's
    /// three and `flat_expand` before its twenty) and sorts.
    pub flat_chains: u32,
    /// design/019: the early flushes made in the group.
    pub early: u32,
    /// design/019: the T1s and T2s of the group at which early flushes
    /// were on and none was made.
    pub early_deferred: u32,
}

impl FlushLog {
    /// The field-by-field sum of these two logs' counts, `early` and
    /// `early_deferred` as `self`'s.
    pub(crate) fn plus(&self, o: &Self) -> Self {
        Self {
            fills: self.fills + o.fills,
            chains: self.chains + o.chains,
            chunked_fills: self.chunked_fills + o.chunked_fills,
            command_buffers: self.command_buffers + o.command_buffers,
            dispatches: self.dispatches + o.dispatches,
            compute_passes: self.compute_passes + o.compute_passes,
            sorts: self.sorts + o.sorts,
            sort_passes: self.sort_passes + o.sort_passes,
            buffers_created: self.buffers_created + o.buffers_created,
            bytes_read_back: self.bytes_read_back + o.bytes_read_back,
            items: self.items + o.items,
            largest_walk: self.largest_walk.max(o.largest_walk),
            flat_fills: self.flat_fills + o.flat_fills,
            flat_chains: self.flat_chains + o.flat_chains,
            early: self.early,
            early_deferred: self.early_deferred,
        }
    }
}

/// The pool's capacity and what it did since the renderer was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolLog {
    /// Entries the pool's entry buffer holds.
    pub entry_capacity: u32,
    /// Words the pool's row buffer holds.
    pub row_capacity: u32,
    /// Header slots the pool's header buffer holds.
    pub header_capacity: u32,
    /// Times the pool grew (by doubling, with a GPU copy).
    pub grows: u32,
    /// Compactions run, forced or not.
    pub compactions: u32,
}

impl MetalRenderer {
    /// The number of fills queued and not yet rasterized, design/017's
    /// flat fills included. A caller that schedules its own work reads it
    /// to learn whether fills wait for a flush, and so whether to
    /// [`Self::flush`] them ahead of a frame.
    pub fn queued_fills(&self) -> u32 {
        (self.queue.len() + self.flat.queue.len()) as u32
    }

    /// Rasterizes the queue now, in a command buffer of its own (two if a
    /// fill is chunked), and waits. A caller uses it to start the queued
    /// fills' rasterizing ahead of a frame, so that the frame's render
    /// does not flush them; the call returns only when that rasterizing
    /// has completed, and so have the early flushes before it. With an
    /// empty queue, runs only a pending compaction, if any, and none after
    /// an early flush (design/019, section 2: the next group's first flush
    /// runs it). After the wait the pool's bound is made
    /// exact (its state and the new rasters' headers are read, as a
    /// render does before it places); that read is not the flush's and
    /// is not in [`crate::renderer::testing::Hooks::flush_log`].
    ///
    /// # Panics
    ///
    /// Where [`Self::try_flush`] fails, and as a render does, on an
    /// internal error.
    pub fn flush(&mut self) {
        let flushed = self.try_flush();
        self.timeline.or_panic(flushed);
    }

    /// [`Self::flush`], a failed command buffer an error.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] at a failed command buffer, seen here or
    /// before (design/030); nothing of the pool is then read.
    ///
    /// # Panics
    ///
    /// As a render does, on an internal error.
    pub fn try_flush(&mut self) -> Result<(), Error> {
        self.timeline.check()?;
        let early = self.early_made();
        if self.flush_queue(None)?.is_none() && early == 0 {
            self.forget_last_chains();
            self.flush_log = FlushLog::default();
        }
        self.sync_pool()?;
        Ok(())
    }

    /// See [`crate::renderer::testing::Hooks::flush_log`].
    pub(crate) fn flush_log(&self) -> FlushLog {
        FlushLog {
            largest_walk: self.last_largest_walk(),
            ..self.flush_log
        }
    }

    /// See [`crate::renderer::testing::Hooks::run_batch`].
    pub(crate) fn run_batch(
        &mut self,
        fills: &[FillSegments<'_>],
        pool: &mut PoolBuffers,
    ) -> BatchRun {
        let device = &*self.kernels.device;
        let keys = self.pieces.get_or_insert_with(|| PieceKeys::new(device));
        let sorter = &self
            .sort
            .as_ref()
            .expect("rasterize on the GPU sorts on the GPU")
            .sorter;
        batch::run_batch(&self.kernels, sorter, &mut self.chain, keys, fills, pool).0
    }

    /// See [`crate::renderer::testing::Hooks::run_batch_items`].
    pub(crate) fn run_batch_items(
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

    /// See [`crate::renderer::testing::Hooks::pool`].
    pub(crate) fn pool(&mut self) -> PoolBuffers {
        let waited = self.wait_flushes();
        self.timeline.or_panic(waited);
        self.pool.read_all(self.timeline_completed())
    }

    /// See [`crate::renderer::testing::Hooks::pool_log`].
    pub(crate) fn pool_log(&self) -> PoolLog {
        let (entry_capacity, row_capacity, header_capacity) = self.pool.capacity();
        PoolLog {
            entry_capacity,
            row_capacity,
            header_capacity,
            grows: self.pool.grows,
            compactions: self.pool.compactions,
        }
    }

    /// See [`crate::renderer::testing::Hooks::pool_estimated_ends`].
    pub(crate) fn pool_estimated_ends(&self) -> (u64, u64) {
        self.pool.estimated_ends()
    }

    /// See [`crate::renderer::testing::Hooks::force_pool_capacity`].
    pub(crate) fn force_pool_capacity(&mut self, entries: u32, row_words: u32) {
        assert!(
            self.next_id == 0,
            "the pool's capacity is forced before any fill"
        );
        assert!(
            entries > 0 && row_words > 0,
            "a forced pool capacity of {entries} entries and {row_words} row words"
        );
        self.pool = GpuPool::new(&self.kernels.device, entries, row_words, row_words);
    }

    /// See [`crate::renderer::testing::Hooks::force_compaction`].
    pub(crate) fn force_compaction(&mut self) {
        self.flush();
        let synced = self.sync_pool();
        self.timeline.or_panic(synced);
        let command_buffer = self.kernels.command_buffer();
        let mut created = 0;
        let completed = self.timeline_completed();
        self.pool
            .encode_compact(&self.kernels, &command_buffer, &mut created, completed);
        if let Err(e) = commit_and_wait(&command_buffer) {
            panic!("internal error: the compaction did not complete: {e}");
        }
        self.pool.waited();
    }

    /// See [`crate::renderer::testing::Hooks::flush_no_wait`].
    pub(crate) fn flush_no_wait(&mut self) {
        let early = self.early_made();
        let flushed = self.flush_queue(None);
        if self.timeline.or_panic(flushed).is_none() && early == 0 {
            self.flush_log = FlushLog::default();
        }
    }

    /// See [`crate::renderer::testing::Hooks::time_queue_parts`].
    pub(crate) fn time_queue_parts(
        fills: &[spinext_core::PreparedFill],
        segments: &mut Vec<spinext_core::layout::Segment>,
        items: &mut Vec<BatchItem>,
    ) -> [f64; 3] {
        use crate::model::rasterize::segments_of;
        use std::hint::black_box;
        use std::time::Instant;
        segments.clear();
        items.clear();
        let t0 = Instant::now();
        let mut ends = Vec::with_capacity(fills.len());
        for fill in fills {
            let s = segments_of(fill);
            segments.extend_from_slice(&s);
            ends.push(segments.len());
        }
        let t1 = Instant::now();
        let mut boxes = Vec::with_capacity(fills.len());
        let mut first = 0;
        for &end in &ends {
            boxes.push(crate::raster::walk_box(&segments[first..end]));
            first = end;
        }
        let t2 = Instant::now();
        let mut rows = Vec::new();
        let mut first = 0;
        for (&end, b) in ends.iter().zip(&boxes) {
            black_box(crate::raster::walk_open_and_items(
                &segments[first..end],
                b,
                &mut rows,
                items,
            ));
            first = end;
        }
        let t3 = Instant::now();
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        [us(t0, t1), us(t1, t2), us(t2, t3)]
    }
}

/// One batch's chain staged for timing ([`MetalRenderer::batch_stages`]):
/// its tables, scratch, keys and a pool target, in shared buffers made
/// once, so that [`MetalRenderer::time_batch_stages`] runs the same
/// dispatches again and again on them.
pub struct BatchStages {
    cell_run_count: usize,
    fill_count: u32,
    row_words: u32,
    bound: usize,
    lo: u32,
    params: BatchParams,
    header_count: usize,
    segments: Retained<Buffer>,
    fill_of: Retained<Buffer>,
    cell_runs: Retained<Buffer>,
    fills: Retained<Buffer>,
    rc: Retained<Buffer>,
    counts: Retained<Buffer>,
    positions: Retained<Buffer>,
    sums: Retained<Buffer>,
    flags: Retained<Buffer>,
    run_start: Retained<Buffer>,
    run_sums: Retained<Buffer>,
    entry_fill: Retained<Buffer>,
    entry_row: Retained<Buffer>,
    fill_scratch: Retained<Buffer>,
    keys_a: Retained<Buffer>,
    keys_b: Retained<Buffer>,
    entries: Retained<Buffer>,
    rows: Retained<Buffer>,
    headers: Retained<Buffer>,
    state: Retained<Buffer>,
    sorted: ResultBuffer,
    /// Whether the next run reads the pieces back after emit, before the
    /// sort reuses their buffer.
    keep_pieces: bool,
    pieces: Vec<u64>,
}

impl BatchStages {
    /// Makes the next [`MetalRenderer::time_batch_stages`] read the
    /// pieces back after emit (between two timed command buffers), for
    /// [`MetalRenderer::batch_stages_output`].
    pub fn keep_pieces(&mut self) {
        self.keep_pieces = true;
    }
}

impl core::fmt::Debug for BatchStages {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BatchStages")
            .field("cell_runs", &self.cell_run_count)
            .field("fills", &self.fill_count)
            .field("pieces_bound", &self.bound)
            .finish_non_exhaustive()
    }
}

/// GPU time in seconds (`GPUEndTime - GPUStartTime`) of each stage of a
/// batch's chain, each stage committed in a command buffer of its own and
/// waited for before the next is encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BatchStageTimes {
    /// The fills' scratch reset (`batch_init`).
    pub init: f64,
    /// Count, one thread per item.
    pub count: f64,
    /// The scan of the counts (three dispatches).
    pub scan: f64,
    /// Emit, one thread per item.
    pub emit: f64,
    /// The piece sort (its own passes); 0 when the key sorts nothing.
    pub sort: f64,
    /// Reduce: heads, two scans, runs, entries, prefix, headers, row
    /// words and the pool's advance (fourteen dispatches).
    pub reduce: f64,
}

/// Commits `command_buffer`, waits, and returns its GPU time in seconds.
fn timed(command_buffer: &CommandBuffer) -> f64 {
    if let Err(e) = commit_and_wait(command_buffer) {
        panic!("internal error: a timed stage did not complete: {e}");
    }
    command_buffer.GPUEndTime() - command_buffer.GPUStartTime()
}

impl MetalRenderer {
    /// See [`crate::renderer::testing::Hooks::batch_stages`].
    pub(crate) fn batch_stages(&mut self, fills: &[FillSegments<'_>]) -> BatchStages {
        let device = &*self.kernels.device;
        let batch = batch_tables(fills);
        assert!(
            batch.pieces_bound <= u64::from(MAX_KEY_CAPACITY),
            "a batch of {} pieces' bound",
            batch.pieces_bound
        );
        let bound = batch.pieces_bound as usize;
        let cell_run_count = batch.items.len();
        let fill_count = batch.fills.len() as u32;
        let params = batch::batch_params(fill_count, batch.row_words, batch.key, bound);
        let lo = params.lo;
        let header_count = batch
            .fills
            .iter()
            .map(|f| f.header as usize + 1)
            .max()
            .unwrap_or(0);
        let longest = bound.max(cell_run_count);
        let blocks = longest.div_ceil(RASTER_SCAN_BLOCK).max(1);
        let zeros = |words: usize| upload(device, &vec![0u32; words.max(1)]);
        BatchStages {
            cell_run_count,
            fill_count,
            row_words: batch.row_words,
            bound,
            lo,
            params,
            header_count,
            segments: upload(device, &batch.segments),
            fill_of: upload(device, &batch.fill_of),
            cell_runs: upload(device, &batch.items),
            fills: upload(device, &batch.fills),
            rc: zeros(RC_WORDS),
            counts: zeros(cell_run_count),
            positions: zeros(longest),
            sums: zeros(blocks),
            flags: zeros(bound),
            run_start: zeros(bound),
            run_sums: zeros(2 * bound),
            entry_fill: zeros(bound),
            entry_row: zeros(bound),
            fill_scratch: zeros(FILL_WORDS * fill_count as usize),
            keys_a: zeros(2 * bound),
            keys_b: zeros(2 * bound),
            entries: upload(device, &vec![Entry::default(); bound.max(1)]),
            rows: zeros(batch.row_words as usize),
            headers: upload(device, &vec![RasterHeader::default(); header_count.max(1)]),
            state: upload(device, &[PoolState::default()]),
            sorted: ResultBuffer::A,
            keep_pieces: false,
            pieces: Vec::new(),
        }
    }

    /// See [`crate::renderer::testing::Hooks::time_batch_stages`].
    pub(crate) fn time_batch_stages(&mut self, s: &mut BatchStages) -> BatchStageTimes {
        let mut rc = [0u32; RC_WORDS];
        rc[RC_ITEMS as usize] = s.cell_run_count as u32;
        write_at(&s.rc, 0, &rc);
        write_at(&s.state, 0, &[PoolState::default()]);
        let k = &self.kernels;
        let p = &k.raster;
        let params = bytes_of(core::slice::from_ref(&s.params));
        let rc = || Arg::Buf(&s.rc);
        let one = |encode: &dyn Fn(&ComputeEncoder)| {
            let cb = k.command_buffer();
            let encoder = compute_encoder(&cb);
            encode(&encoder);
            encoder.endEncoding();
            timed(&cb)
        };
        let scan = |encoder: &ComputeEncoder, values: &Buffer, words: ScanParams, bound: usize| {
            let blocks = bound.div_ceil(RASTER_SCAN_BLOCK).max(1);
            let sp = bytes_of(core::slice::from_ref(&words));
            run(
                encoder,
                &p.scan_reduce,
                &[Arg::Buf(values), Arg::Bytes(sp), rc(), Arg::Buf(&s.sums)],
                blocks * RASTER_THREADS,
            );
            run(
                encoder,
                &p.scan_sums,
                &[Arg::Buf(&s.sums), Arg::Bytes(sp), rc()],
                RASTER_THREADS,
            );
            run(
                encoder,
                &p.scan_blocks,
                &[
                    Arg::Buf(values),
                    Arg::Bytes(sp),
                    rc(),
                    Arg::Buf(&s.sums),
                    Arg::Buf(&s.positions),
                ],
                blocks * RASTER_THREADS,
            );
        };
        let mut t = BatchStageTimes {
            init: one(&|e| {
                run(
                    e,
                    &p.batch_init,
                    &[Arg::Bytes(params), Arg::Buf(&s.fill_scratch)],
                    s.fill_count as usize,
                );
            }),
            count: one(&|e| {
                run(
                    e,
                    &p.count,
                    &[
                        Arg::Buf(&s.segments),
                        Arg::Buf(&s.cell_runs),
                        rc(),
                        Arg::Buf(&s.counts),
                    ],
                    s.cell_run_count,
                );
            }),
            scan: one(&|e| {
                scan(
                    e,
                    &s.counts,
                    ScanParams {
                        len_word: RC_ITEMS,
                        total_word: RC_KEYS,
                        cap: s.cell_run_count as u32,
                    },
                    s.cell_run_count,
                )
            }),
            emit: one(&|e| {
                run(
                    e,
                    &p.batch_emit,
                    &[
                        Arg::Buf(&s.segments),
                        Arg::Buf(&s.cell_runs),
                        rc(),
                        Arg::Buf(&s.positions),
                        Arg::Buf(&s.fill_of),
                        Arg::Buf(&s.fills),
                        Arg::Bytes(params),
                        Arg::Buf(&s.keys_a),
                    ],
                    s.cell_run_count,
                );
            }),
            ..BatchStageTimes::default()
        };
        if std::mem::take(&mut s.keep_pieces) {
            let count = read_at::<u32>(&s.rc, 4 * RC_KEYS as usize, 1)[0] as usize;
            s.pieces = read_at::<u64>(&s.keys_a, 0, count);
        }
        let bound = s.bound;
        s.sorted = ResultBuffer::A;
        if s.lo < 64 {
            let sorter = &self
                .sort
                .as_ref()
                .expect("rasterize on the GPU sorts on the GPU")
                .sorter;
            let cb = k.command_buffer();
            let count = IndirectCount {
                buffer: &s.rc,
                offset: 4 * RC_KEYS as usize,
                max_count: bound,
            };
            s.sorted = crate::metal::sort_indirect(sorter, &cb, &s.keys_a, &s.keys_b, count, s.lo)
                .unwrap_or_else(|e| panic!("internal error: the piece sort was refused: {e}"));
            t.sort = timed(&cb);
        }
        let sorted_keys = match s.sorted {
            ResultBuffer::A => &s.keys_a,
            ResultBuffer::B => &s.keys_b,
        };
        let raster_params = [RasterParams {
            keys_cap: bound.max(1) as u32,
            values_cap: 1,
            ..RasterParams::default()
        }];
        let raster_params = bytes_of(&raster_params);
        t.reduce = one(&|e| {
            run(
                e,
                &p.batch_heads,
                &[
                    Arg::Buf(sorted_keys),
                    rc(),
                    Arg::Bytes(params),
                    Arg::Buf(&s.flags),
                ],
                bound,
            );
            scan(
                e,
                &s.flags,
                ScanParams {
                    len_word: RC_KEYS,
                    total_word: RC_RUNS,
                    cap: bound as u32,
                },
                bound,
            );
            run(
                e,
                &p.run_starts,
                &[
                    Arg::Buf(&s.flags),
                    Arg::Buf(&s.positions),
                    rc(),
                    Arg::Buf(&s.run_start),
                ],
                bound,
            );
            run(
                e,
                &p.run_sums,
                &[
                    Arg::Buf(sorted_keys),
                    Arg::Buf(&s.run_start),
                    rc(),
                    Arg::Bytes(raster_params),
                    Arg::Buf(&s.run_sums),
                    Arg::Buf(&s.run_sums),
                    Arg::Buf(&s.flags),
                ],
                bound,
            );
            scan(
                e,
                &s.flags,
                ScanParams {
                    len_word: RC_RUNS,
                    total_word: RC_ENTRIES,
                    cap: bound as u32,
                },
                bound,
            );
            run(
                e,
                &p.batch_compact,
                &[
                    Arg::Buf(sorted_keys),
                    Arg::Buf(&s.run_start),
                    Arg::Buf(&s.run_sums),
                    Arg::Buf(&s.flags),
                    Arg::Buf(&s.positions),
                    rc(),
                    Arg::Bytes(params),
                    Arg::Buf(&s.fills),
                    Arg::Buf(&s.state),
                    Arg::Buf(&s.entries),
                    Arg::Buf(&s.entry_fill),
                    Arg::Buf(&s.entry_row),
                ],
                bound,
            );
            run(
                e,
                &p.batch_prefix,
                &[
                    Arg::Buf(&s.entry_fill),
                    Arg::Buf(&s.entry_row),
                    rc(),
                    Arg::Buf(&s.state),
                    Arg::Buf(&s.entries),
                    Arg::Buf(&s.fill_scratch),
                    Arg::Bytes(params),
                ],
                bound,
            );
            run(
                e,
                &p.batch_header,
                &[
                    Arg::Buf(&s.fills),
                    Arg::Bytes(params),
                    rc(),
                    Arg::Buf(&s.state),
                    Arg::Buf(&s.entry_fill),
                    Arg::Buf(&s.entry_row),
                    Arg::Buf(&s.fill_scratch),
                    Arg::Buf(&s.headers),
                ],
                s.fill_count as usize,
            );
            run(
                e,
                &p.batch_row_words,
                &[
                    Arg::Buf(&s.fills),
                    Arg::Bytes(params),
                    rc(),
                    Arg::Buf(&s.state),
                    Arg::Buf(&s.fill_scratch),
                    Arg::Buf(&s.entry_row),
                    Arg::Buf(&s.rows),
                ],
                s.row_words as usize,
            );
            run(
                e,
                &p.batch_advance,
                &[rc(), Arg::Bytes(params), Arg::Buf(&s.state)],
                1,
            );
        });
        t
    }

    /// See [`crate::renderer::testing::Hooks::batch_stages_output`].
    pub(crate) fn batch_stages_output(&self, s: &BatchStages) -> (Vec<u64>, Vec<u64>, PoolBuffers) {
        let count = read_at::<u32>(&s.rc, 4 * RC_KEYS as usize, 1)[0] as usize;
        let pieces = s.pieces.clone();
        let sorted_keys = match s.sorted {
            ResultBuffer::A => &s.keys_a,
            ResultBuffer::B => &s.keys_b,
        };
        let sorted = read_at::<u64>(sorted_keys, 0, count);
        let state = read_at::<PoolState>(&s.state, 0, 1)[0];
        let pool = PoolBuffers {
            entries: read_at(&s.entries, 0, state.entry_end as usize),
            row_starts: read_at(&s.rows, 0, state.row_end as usize),
            headers: read_at(&s.headers, 0, s.header_count),
            state,
        };
        (pieces, sorted, pool)
    }

    /// See [`crate::renderer::testing::Hooks::time_compaction`].
    pub(crate) fn time_compaction(&mut self) -> f64 {
        self.flush();
        let synced = self.sync_pool();
        self.timeline.or_panic(synced);
        let command_buffer = self.kernels.command_buffer();
        let mut created = 0;
        let completed = self.timeline_completed();
        self.pool
            .encode_compact(&self.kernels, &command_buffer, &mut created, completed);
        let seconds = timed(&command_buffer);
        self.pool.waited();
        seconds
    }
}
