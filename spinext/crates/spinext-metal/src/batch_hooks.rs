// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test hooks of the deferred, batched rasterize (design/007,
//! "Rasterize: deferred, batched, written into the pool"), re-exported
//! from [`crate::renderer::testing`]. Not a stable interface.
//!
//! `rasterize()` and `rasterize_all()` validate and queue; the queue is
//! flushed by the next render, by `raster_value()` or `release()` of a
//! queued fill, or by [`MetalRenderer::flush()`]. A flush cuts the queue,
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

/// What the last flush did: an explicit [`MetalRenderer::flush()`], or the
/// flush a render, `raster_value()` or `release()` makes of a non-empty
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
    /// Header slots the pool's header buffer holds.
    pub header_capacity: u32,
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
        self.flush_log = self.flush_queue(None).unwrap_or_else(|| {
            self.forget_last_chains();
            FlushLog::default()
        });
        self.sync_pool();
    }

    /// What the last flush did.
    pub fn flush_log(&self) -> FlushLog {
        FlushLog {
            largest_walk: self.last_largest_walk(),
            ..self.flush_log
        }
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
        let (entry_capacity, row_capacity, header_capacity) = self.pool.capacity();
        PoolLog {
            entry_capacity,
            row_capacity,
            header_capacity,
            grows: self.pool.grows,
            compactions: self.pool.compactions,
        }
    }

    /// The CPU's current estimate of the pool's ends, entries and row
    /// words: an upper bound that the growth of the next flush starts
    /// from, exact only after a read-back. Waits for nothing and reads
    /// nothing back.
    pub fn pool_estimated_ends(&self) -> (u64, u64) {
        self.pool.estimated_ends()
    }

    /// Sets the pool's capacity, so that growth runs on small scenes:
    /// `entries` entries, `row_words` row words and as many header slots
    /// as row words, from which each grows by doubling.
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
        self.pool = GpuPool::new(&self.kernels.device, entries, row_words, row_words);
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

    /// Flushes the queue as a render's flush would without a render: one
    /// command buffer of its own, committed, not waited for (a later
    /// render, release or read waits for it). For timing the flush's CPU
    /// part apart from the render's.
    pub fn flush_no_wait(&mut self) {
        self.flush_log = self.flush_queue(None).unwrap_or_default();
    }

    /// Queues nothing: does the CPU work `queue_fill` does for `fills` in
    /// three passes over all of them, and returns each pass's wall time
    /// in microseconds: the segments (converted, then copied into
    /// `segments`), the bounds (the first walk of each fill's segments,
    /// `raster::walk_box()`: its box and piece bound) and the items (the
    /// second walk, `raster::walk_open_and_items`, which builds the item
    /// table into `items` and computes the `RasterBound`'s `open` in the
    /// same pass; that walk is counted here, in the items). Both lists are
    /// cleared first and keep their capacity, as the queue's do; the
    /// second walk's row scratch is made once per call and reused across
    /// the fills, as the renderer's is. For timing `queue_fill`'s parts.
    pub fn time_queue_parts(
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
    /// Stages `fills` as one batch into an empty pool for
    /// [`Self::time_batch_stages`]: the CPU's tables as
    /// [`crate::model::batch::batch_tables`] makes them, and every buffer
    /// the chain uses, sized as the flush sizes them.
    ///
    /// # Panics
    ///
    /// If the batch's piece bound exceeds `MAX_KEY_CAPACITY`, or the
    /// renderer has no sort on the GPU.
    pub fn batch_stages(&mut self, fills: &[FillSegments<'_>]) -> BatchStages {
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

    /// Runs `s`'s chain on the GPU, the dispatches and arguments of the
    /// flush's chain, into an empty pool, each stage in a command buffer
    /// of its own, committed and waited for before the next; returns each
    /// stage's GPU time. [`Self::batch_stages_output`] then reads what it
    /// wrote.
    ///
    /// # Panics
    ///
    /// If a command buffer does not complete, or the sorter refuses its
    /// arguments.
    pub fn time_batch_stages(&mut self, s: &mut BatchStages) -> BatchStageTimes {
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
            s.sorted = sorter
                .sort_indirect(&cb, &s.keys_a, &s.keys_b, count, s.lo)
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
                    Arg::Buf(&s.fill_scratch),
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

    /// What [`Self::time_batch_stages`] of `s` wrote: the pieces after
    /// emit of the last run after `BatchStages::keep_pieces()`, the pieces
    /// after the last run's sort, and its pool (entries to
    /// `state.entry_end`, row words to `state.row_end`, the batch's
    /// headers), as [`Self::run_batch`] returns them for the same fills
    /// into an empty pool.
    pub fn batch_stages_output(&self, s: &BatchStages) -> (Vec<u64>, Vec<u64>, PoolBuffers) {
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

    /// Flushes the queue, then compacts the pool whatever its holes, as
    /// [`Self::force_compaction`] does, and returns the compaction's
    /// command buffer's GPU time in seconds.
    ///
    /// # Panics
    ///
    /// As [`Self::force_compaction`].
    pub fn time_compaction(&mut self) -> f64 {
        self.flush();
        self.sync_pool();
        let command_buffer = self.kernels.command_buffer();
        let mut created = 0;
        self.pool
            .encode_compact(&self.kernels, &command_buffer, &mut created);
        timed(&command_buffer)
    }
}
