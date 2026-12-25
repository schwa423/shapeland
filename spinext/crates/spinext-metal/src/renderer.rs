// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`MetalRenderer`]: Spinext's Metal renderer (design/006, restructured
//! by design/007), and its test seams in [`testing`].
//!
//! Segment and composite run on the GPU (`kernels`); the sort
//! does at the [`Stages::Sort`] selection and later ones (`spinext-sort`'s
//! [`MetalSorter`], through `sort_indirect`), place at [`Stages::Place`]
//! and [`Stages::All`], and rasterize at [`Stages::All`] (batched and
//! deferred, `batch`), the default. At the shorter selections
//! the stages not selected run on the staged model, whose buffers are
//! copied into Metal buffers (design/006, "Feeding stages from the model
//! during bring-up"); its rasters are written into the GPU pool from the
//! CPU.
//!
//! A render builds its place items from what the CPU knows of each raster
//! without reading the pool back ([`RasterBound`]: the bound recorded
//! when its fill was queued, or the exact extents of a header already
//! read), and sizes the key and record buffers to their candidates before
//! encoding, so that no pass overflows (design/007, "Capacity without a
//! measuring pass"). A frame whose candidates exceed the most one pass
//! holds is drawn in bands chosen from the per-tile-row candidates by
//! [`packed::candidate_bands`], every band in the render's command
//! buffer. Each pass's keys are packed into the bits its damage box, the
//! instance count and the clip groups need ([`packed::frame_key`]), and
//! the sort runs on those bits only (design/007, "Keys packed into the
//! bits a frame uses").
//!
//! Every buffer a render uses persists between renders and grows by
//! doubling (design/007, "Rules every stage obeys" 3 and 4). The buffers
//! the CPU writes for a frame (its tables, parameters and counts) are
//! held in [`SLOTS`] sets, so that a render may be encoded while the one
//! before it still runs on the GPU; the buffers only the GPU writes are
//! shared by every render and ordered by Metal's hazard tracking.
//!
//! Every command buffer whose completion is later compared with gets a
//! value from one counter at its commit (design/014, "The counter", step
//! tl2): a render's (with the flush it joined), a flush's own, a chunked
//! fill's last. Those committed and waited for within one call (a chunked
//! fill's others, the stages below [`Stages::All`], the test hooks) get
//! none. Completion is learned by polling on the renderer's thread
//! (`SharedTimeline`, over the model's `Timeline`), and every CPU wait on
//! the GPU waits until a value: a frame slot's busy-until when it is
//! reclaimed; a staging set's busy-until when a flush finds both sets
//! busy; a raster's ready-at and the layout value before its entries are
//! read; the value of each flush not yet waited for before the whole pool
//! is read (`flush()`, the stages below [`Stages::Place`], test hooks);
//! and in an [`InPlace`] token, the values of its render, of the renders
//! before it and of the target's writers. The holders keep values: a
//! frame slot its busy-until, each staging set and the compaction's table
//! theirs, the pool each slot's ready-at, its layout value and last
//! writer, the target its ready-at. The CPU's writes of a
//! frame slot, a staging set and the compaction's table assert I2
//! (completed at least their busy-until), and its reads of a header, a
//! raster's entries and the `PoolState` assert I3 (completed at least
//! their ready-at and the layout value); I1 is the timeline's own.
//!
//! A command buffer that ends in error (design/030) is latched by the
//! first poll or wait that sees it: the calls that return a `Result` give
//! [`Error::GpuFailed`] from then on, commit nothing and read nothing the
//! GPU wrote; those that return none and would wait or read panic, each
//! with a `try_` twin that does not; `release` and drop go on from the
//! CPU's own record. A call the failure met half way is not undone:
//! [`MetalRenderer::recover`] drops what it left with everything held, and
//! the renderer goes on as a new one, its ids and values never repeating.
//!
//! Two staging sets hold the CPU-written tables of a flush's chains
//! (design/014, "The second staging set", Q3 (a)): a flush takes the
//! first set by index whose busy-until is complete, so set 0 whenever the
//! previous flush has completed; when both are busy it waits for the
//! older, one counted wait. Set 1's buffers are made or grown only when a
//! flush takes it.
//!
//! Early flushes (design/019): while fills are queued, a rasterize call
//! tracks each queue's open chain as the flush will cut it, and at a fill
//! that does not fit it by capacity (T1) flushes the queue, without that
//! fill, in a command buffer of its own, not waited for. The early
//! flushes since the last flush that is not early, with that flush, are a
//! group. The k-th early flush of a group writes early staging set k of
//! [`EARLY_SETS`], set `STAGING_SETS + k` here, and is made only when
//! that set is free, no fill over the piece capacity is queued, and, for
//! the first, a due compaction would wait for nothing (I9, I10); once one
//! is deferred the rest of the group goes to the closing flush. Only a
//! group's first flush may compact (I11). On by default; off at a forced
//! piece capacity or key width unless [`testing::Hooks::set_early`] turns
//! them on.
//!
//! `release` never waits and never commits (step tl4): a queued fill is
//! dropped from the queue; a held raster folds at once when its size is
//! learned, else it is pending and folds at a later fold point (a
//! `release`, `raster_value` or `flush()`); pending releases are settled
//! before a compaction is encoded. `raster_value` waits only until the
//! later of the raster's ready-at and the pool's layout value.
//!
//! Where the renderer differs from `crate::model::timeline`'s model: a
//! wait for every flush (before the whole pool is read) is one wait per
//! flush, and an [`InPlace`] waits once per earlier render and target
//! writer, so that those counted waits stay one per command buffer; the
//! model makes one wait per call. A flush without chains reserves set 0
//! without waiting for it, writing nothing into it; the model chooses no
//! set for it.
//!
//! The batch calls, a flush, a render and their parts are trace slices on
//! the calling thread (design/021; `spinext/TRACE.md` lists them), one a
//! call, a chain or a pass, never one a fill.

use core::ops::Range;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLDevice, MTLResourceOptions};
use spinext_core::flat::{
    CheckedFlat, CheckedPlaced, FlatFigures, PlacedBounds, validate_flat, validate_placed,
};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::layout::{
    BATCH_PIECE_MAX_BITS, BatchFill, BatchItem, BatchPieceKey, COUNT_ERROR, COUNT_ROWS,
    COUNT_TOTAL, FrameKey, ITEM_CELLS, MAX_KEY_CAPACITY, PlaceItem, Segment, TILE_TX, TILE_TY,
    TileRange, bits_for,
};
use spinext_core::{
    Error, FlatPath, Frame, ImageDesc, ImageId, Intermediates, Placed, PreparedFill, RasterBytes,
    RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize,
    transform_flat, validate_frame_with_images, validate_prepared_fill,
    validate_render_with_images,
};

use crate::batch::{
    Arg, ChainInput, ChainScratch, GpuPool, Grown, MappedMut, POOL_START, TABLE_ALIGN, encode_emit,
    encode_emit_after, encode_sort_reduce, overwrite, read_one, write_at,
};
use crate::flat::{
    FlatChainPlan, FlatFill, FlatLayout, ItemBuffers, QueuedFlat, UnreadWords, cut_flat_chains,
    encode_flat_items, encode_flat_transform, flat_rows,
};
use crate::images::ImagePool;
use crate::kernels::{
    CompositeBindings, Given, ImageBindings, Kernels, KeyShifts, PlaceBindings, Plain, Skip,
    bytes_of, composite_params, given_words, place_params, record_bytes, scratch_bytes,
    segment_params, values_of,
};
use crate::metal::{
    Buffer, CommandBuffer, Device, MTLCreateSystemDefaultDevice, Statuses, read_shared_range,
};
use crate::model::band::Band;
use crate::model::flat::FlatRow;
use crate::model::image::{self, ImageTables};
use crate::model::packed::{self, RasterBound};
use crate::model::place::{self, Damage, FrameTables};
use crate::model::pool::PoolView;
use crate::model::rasterize;
use crate::model::solid;
/// The first failed command buffer a renderer saw (design/030): see
/// [`MetalRenderer::failure`].
pub use crate::model::timeline::Failure;
/// A value on the renderer's timeline (design/014, "The public surface"):
/// see [`MetalRenderer::completed`].
pub use crate::model::timeline::TimelineValue;
use crate::model::timeline::{
    Completion, EARLY_SETS, RECOVER_LIMIT, STAGING_SETS, Timeline, WAIT_FAILED,
};
use crate::msl::ImageHead;
use crate::raster::{self, PIECE_CAPACITY, PieceKeys, TAIL_FLOOR};
use spinext_sort::metal::{Count, IndirectCount, MetalSorter, Path, ResultBuffer, WriteOut};
use spinext_trace::{scope, span};

use self::testing::{FlushLog, FrameLog, KeyLog, KeyPass, PassLog, Stages};

/// The sort path design/006 chose ("The sort"): the ranking scatter with
/// the threadgroup count and the direct write. No threadgroup of it waits
/// on another's progress, so it cannot stall on a GPU that does not run
/// every threadgroup at once, and it was the fastest of the measured
/// paths at the key counts a render sorts.
const SORT_PATH: Path = Path::Ranking {
    count: Count::Threadgroup,
    write: WriteOut::Direct,
};

/// Keys per block of the sort (design/006, "The sort"): with the ranking
/// scatter, blocks of 1024 were as fast as blocks of 256 at 2^16 keys and
/// are the size the path was measured at above that.
const SORT_BLOCK: usize = 1024;

/// The sets of frame buffers: one render may be encoded while the one
/// before it runs; a third waits for the first.
pub const SLOTS: usize = 2;

/// The sleep between two looks at the command buffers in flight while a
/// recovery waits for them, up to [`RECOVER_LIMIT`]: chosen, not measured.
const RECOVER_SLEEP: Duration = Duration::from_millis(1);

/// What [`testing::Hooks::lose_at_recovery`] writes over lost memory.
const LOST_WORD: u32 = 0xa5a5_a5a5;

/// The shortest persistent buffer, in bytes, so that an empty table can
/// still be bound.
const MIN_BYTES: usize = 16;

/// A Metal buffer kept between renders. It is replaced only to grow, by
/// doubling its length until it holds what is asked; each replacement
/// is counted in the frame log.
struct Persistent {
    buffer: Option<Retained<Buffer>>,
    private: bool,
}

impl Persistent {
    /// A buffer of shared storage, which the CPU writes.
    const fn shared() -> Self {
        Self {
            buffer: None,
            private: false,
        }
    }

    /// A buffer of private storage, which only the GPU reads and writes.
    const fn private() -> Self {
        Self {
            buffer: None,
            private: true,
        }
    }

    /// The buffer's length in bytes; 0 before it is first made.
    fn length(&self) -> usize {
        self.buffer.as_ref().map_or(0, |b| b.length())
    }

    /// The buffer.
    ///
    /// # Panics
    ///
    /// Before it is first made.
    fn get(&self) -> &Retained<Buffer> {
        self.buffer.as_ref().expect("a persistent buffer made")
    }

    /// The buffer, at least `bytes` (and [`MIN_BYTES`]) long. A shorter
    /// one is replaced by one of its length doubled until it holds
    /// `bytes`, whose contents are unspecified.
    ///
    /// # Panics
    ///
    /// If the buffer cannot be allocated.
    fn reserve(&mut self, device: &Device, log: &mut FrameLog, bytes: usize) -> Retained<Buffer> {
        let have = self.length();
        if have < bytes.max(MIN_BYTES) {
            let mut n = have.max(MIN_BYTES);
            while n < bytes {
                n = n.checked_mul(2).expect("a buffer length within usize");
            }
            let options = if self.private {
                MTLResourceOptions::StorageModePrivate
            } else {
                MTLResourceOptions::StorageModeShared
            };
            self.buffer = Some(
                device
                    .newBufferWithLength_options(n, options)
                    .expect("a persistent buffer"),
            );
            log.buffers_created += 1;
        }
        self.get().clone()
    }

    /// Writes `values` at the start of the buffer, grown to hold them (at
    /// least one value), and returns it.
    ///
    /// The caller has made sure that no GPU work that uses the buffer is
    /// pending: a frame slot reclaimed, or every render waited for.
    fn write<T: Plain>(
        &mut self,
        device: &Device,
        log: &mut FrameLog,
        values: &[T],
    ) -> Retained<Buffer> {
        let buffer = self.reserve(device, log, size_of_val(values).max(size_of::<T>()));
        self.write_at(log, 0, values);
        buffer
    }

    /// Writes `bytes` zero bytes at the start of the buffer, grown to hold
    /// them, and returns it. The same contract as [`Self::write`].
    fn zero(&mut self, device: &Device, log: &mut FrameLog, bytes: usize) -> Retained<Buffer> {
        let buffer = self.reserve(device, log, bytes);
        // SAFETY: shared storage of at least `bytes` bytes (reserved
        // above, and the persistent buffers the CPU writes are shared),
        // used by no pending GPU work (the caller's contract) and covered
        // by no Rust reference.
        unsafe { core::ptr::write_bytes(buffer.contents().as_ptr().cast::<u8>(), 0, bytes) };
        log.bytes_uploaded += bytes as u64;
        buffer
    }

    /// Writes `values` at byte `offset` of the buffer, which must hold
    /// them. The same contract as [`Self::write`].
    ///
    /// # Panics
    ///
    /// If the buffer is private, not made, or too short.
    fn write_at<T: Plain>(&self, log: &mut FrameLog, offset: usize, values: &[T]) {
        assert!(!self.private, "a CPU write to a private buffer");
        let buffer = self.get();
        let bytes = bytes_of(values);
        assert!(
            offset + bytes.len() <= buffer.length(),
            "bytes {offset}..{} of a buffer of {}",
            offset + bytes.len(),
            buffer.length()
        );
        // SAFETY: shared storage holding `offset + bytes.len()` bytes
        // (checked above), used by no pending GPU work (the caller's
        // contract) and covered by no Rust reference; `bytes` is a
        // distinct allocation.
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                buffer.contents().as_ptr().cast::<u8>().add(offset),
                bytes.len(),
            );
        }
        log.bytes_uploaded += bytes.len() as u64;
    }
}

/// The lowest bit a frame's pass sorts on, for a pass whose keys are
/// packed by `key`: `key.tile_lo()`, so the sort compares the tile row
/// and column only. Place writes each tile's keys in (`k`, slot) order
/// ([`crate::model::place::item_order`]) and the sort is stable, so the
/// bytes are those of the sort on every sorted field (design/010, "Why
/// the bytes are the same"). Both call sites of the pass encoder's sort
/// and [`testing::Hooks::run_sort_frame`] take it from here, and
/// [`KeyPass::sort_passes`] counts the passes it gives.
pub fn frame_sort_lo(key: FrameKey) -> u32 {
    key.tile_lo()
}

/// The sort stage on the GPU: the sorter, made once for
/// [`MAX_KEY_CAPACITY`] keys so that growth does not remake it, and its
/// key buffers `A` and `B`, two separate shared buffers with default
/// hazard tracking, grown by doubling to the most candidates a pass has.
/// The count buffer is the pass's counts buffer, a third.
pub(crate) struct SortStage {
    pub(crate) sorter: MetalSorter,
    a: Retained<Buffer>,
    b: Retained<Buffer>,
    /// The keys each of `A` and `B` holds.
    keys: usize,
}

/// A shared buffer of `keys` keys.
fn key_buffer(device: &Device, keys: usize) -> Retained<Buffer> {
    device
        .newBufferWithLength_options(
            keys.max(1) * size_of::<u64>(),
            MTLResourceOptions::StorageModeShared,
        )
        .expect("a key buffer")
}

impl SortStage {
    /// The sorter on `device` and buffers of one key.
    ///
    /// # Panics
    ///
    /// If the sorter cannot be created (the renderer has no other path)
    /// or a buffer cannot be allocated.
    fn new(device: &Device) -> Self {
        let sorter = MetalSorter::new(device, SORT_BLOCK, MAX_KEY_CAPACITY as usize, SORT_PATH)
            .unwrap_or_else(|e| panic!("internal error: the sorter could not be created: {e}"));
        Self {
            sorter,
            a: key_buffer(device, 1),
            b: key_buffer(device, 1),
            keys: 1,
        }
    }

    /// Grows `A` and `B` to hold at least `keys` keys, doubling; their
    /// contents are not kept.
    fn reserve(&mut self, device: &Device, log: &mut FrameLog, keys: usize) {
        if keys > self.keys {
            let mut n = self.keys.max(1);
            while n < keys {
                n *= 2;
            }
            self.a = key_buffer(device, n);
            self.b = key_buffer(device, n);
            self.keys = n;
            log.buffers_created += 2;
        }
    }

    /// Writes `keys` into the start of `A`. No GPU work that uses `A` may
    /// be pending.
    ///
    /// # Panics
    ///
    /// If `A` holds fewer keys.
    fn load(&self, log: &mut FrameLog, keys: &[u64]) {
        assert!(
            keys.len() <= self.keys,
            "{} keys exceed the sort's buffers of {}",
            keys.len(),
            self.keys
        );
        let contents = self.a.contents().as_ptr().cast::<u64>();
        // SAFETY: `A` has shared storage holding `self.keys` keys, no
        // command buffer that uses it is pending (the caller's contract),
        // and no Rust reference covers it.
        unsafe { core::ptr::copy_nonoverlapping(keys.as_ptr(), contents, keys.len()) };
        log.bytes_uploaded += size_of_val(keys) as u64;
    }

    /// Encodes the sort of `A`'s first keys on bits `lo` to 63, as many
    /// as word [`COUNT_TOTAL`] of `counts` holds when the command buffer
    /// runs, clamped to `max_count`, and returns the buffer that will hold
    /// the result and whether a compute pass was encoded: none when `lo`
    /// is 64 (no sorted bits; the keys stay in `A`) or `max_count` is 0.
    ///
    /// # Panics
    ///
    /// If the sorter refuses its arguments (`A` and `B` hold fewer than
    /// `max_count` keys).
    fn encode(
        &self,
        command_buffer: &CommandBuffer,
        counts: &Buffer,
        max_count: u32,
        lo: u32,
    ) -> (Retained<Buffer>, bool) {
        if lo >= 64 {
            return (self.a.clone(), false);
        }
        let count = IndirectCount {
            buffer: counts,
            offset: 4 * COUNT_TOTAL as usize,
            max_count: max_count as usize,
        };
        let result =
            crate::metal::sort_indirect(&self.sorter, command_buffer, &self.a, &self.b, count, lo)
                .unwrap_or_else(|e| panic!("internal error: the sort was refused: {e}"));
        let buffer = match result {
            ResultBuffer::A => self.a.clone(),
            ResultBuffer::B => self.b.clone(),
        };
        (buffer, max_count > 0)
    }
}

/// One set of the buffers the CPU writes for a frame, and the render
/// that last used them.
struct FrameSlot {
    /// The busy-until (design/014, "Per-buffer state"): the value of the
    /// render that last used the frame slot, until the frame slot is
    /// reclaimed.
    busy_until: Option<TimelineValue>,
    /// The busy-until the last reclaim waited for: the CPU writes the
    /// frame slot only once it is complete (I2, checked).
    reclaimed: TimelineValue,
    /// When the render of `busy_until` was issued, in the renderer's
    /// count of passes.
    issued: u64,
    /// Whether that render was rendered in place, its error word not read
    /// by the renderer.
    unread: bool,
    /// Incremented each time the frame slot is reclaimed; an [`InPlace`]
    /// reads the frame slot's error word only while it has not changed.
    generation: Arc<AtomicU64>,
    instances: Persistent,
    groups: Persistent,
    /// The image and paint rows, made at the first frame that the image
    /// form of composite draws ([`write_image_rows`]).
    image_rows: Persistent,
    /// One set per pass of a render: one, or one per band.
    passes: Vec<PassBuffers>,
    /// The sets that render used.
    used: usize,
}

/// The buffers the CPU writes for one pass of a render.
struct PassBuffers {
    items: Persistent,
    bitmask: Persistent,
    place_params: Persistent,
    counts: Persistent,
    given: Persistent,
    segment_params: Persistent,
    composite_params: Persistent,
    damaged: Persistent,
    /// The keys the model sorted, at [`Stages::Composite`].
    model_keys: Persistent,
    /// The records the model placed, below [`Stages::Place`].
    model_records: Persistent,
}

impl PassBuffers {
    fn new() -> Self {
        Self {
            items: Persistent::shared(),
            bitmask: Persistent::shared(),
            place_params: Persistent::shared(),
            counts: Persistent::shared(),
            given: Persistent::shared(),
            segment_params: Persistent::shared(),
            composite_params: Persistent::shared(),
            damaged: Persistent::shared(),
            model_keys: Persistent::shared(),
            model_records: Persistent::shared(),
        }
    }
}

impl FrameSlot {
    fn new() -> Self {
        Self {
            busy_until: None,
            reclaimed: TimelineValue::ZERO,
            issued: 0,
            unread: false,
            generation: Arc::new(AtomicU64::new(0)),
            instances: Persistent::shared(),
            groups: Persistent::shared(),
            image_rows: Persistent::shared(),
            passes: Vec::new(),
            used: 0,
        }
    }

    /// The counts buffers of the passes of the render that last used the
    /// frame slot.
    fn counts(&self) -> Vec<Retained<Buffer>> {
        self.passes[..self.used]
            .iter()
            .map(|p| p.counts.get().clone())
            .collect()
    }

    /// Whether the frame slot's last render is complete at `completed`
    /// (or there was none).
    fn is_free(&self, completed: TimelineValue) -> bool {
        self.busy_until.is_none_or(|b| b <= completed)
    }

    /// Waits until the frame slot's busy-until (`timeline`'s
    /// [`SharedTimeline::try_wait_until`], one wait in the thread's `Tally`;
    /// one in `log` if it blocked), and frees the frame slot for the CPU
    /// to write. With `probe`, completes its entry of that render, frame
    /// slot `index`'s, if the render was in place and the entry is still
    /// open ([`testing::Probe`]). When a command buffer up to that render's
    /// did not complete, nothing is read and the frame slot stays busy.
    ///
    /// # Panics
    ///
    /// If the render was in place and set its error word.
    fn reclaim(
        &mut self,
        index: usize,
        timeline: &SharedTimeline,
        log: &mut FrameLog,
        probe: Option<&testing::Probe>,
    ) -> Result<(), Error> {
        let Some(busy_until) = self.busy_until else {
            return Ok(());
        };
        if timeline.try_wait_until(busy_until)? {
            log.waits += 1;
        }
        self.busy_until = None;
        self.reclaimed = busy_until;
        if let Some(probe) = probe {
            probe.complete(index);
        }
        if self.unread {
            for counts in self.counts() {
                assert_eq!(
                    error_word(&counts),
                    0,
                    "internal error: composite set the error word"
                );
            }
            self.unread = false;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// Frees the frame slot at a recovery (design/030, section 3), its
    /// last render finished: as [`Self::reclaim`], but nothing is waited
    /// for or read. The tokens of its renders read no error word after it.
    fn reset(&mut self) {
        if let Some(busy_until) = self.busy_until.take() {
            self.reclaimed = busy_until;
        }
        self.unread = false;
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

/// A fill queued for the next flush.
pub(crate) struct QueuedFill {
    /// Its header slot in the pool.
    header: u32,
    /// Its segments: `len` of the queue's segments from `first`.
    first: usize,
    len: usize,
    /// `RULE_NON_ZERO` or `RULE_EVEN_ODD`.
    rule: u32,
    /// The bound of its pieces.
    pieces: u64,
    /// Its cell runs (design/008's items, each up to `ITEM_CELLS`
    /// cells of one segment): `cell_runs_len` of the queue's cell runs
    /// from `cell_runs_first`, their `segment` counted from the fill's
    /// first segment.
    cell_runs_first: usize,
    cell_runs_len: usize,
    /// Its bound over its segments that are not horizontal, as
    /// `BatchFill`'s.
    row0: i32,
    column0: i32,
    rows: u32,
    columns: u32,
}

/// One value per table of a chain, in the order the staging buffers are
/// reserved: the staging buffers themselves, a chain's byte offsets in
/// them, or its tables' sizes.
#[derive(Clone, Copy, Default)]
struct Tables<T> {
    /// The segments, fills in chain order.
    segments: T,
    /// One word per segment: its fill's index in the chain.
    fill_of: T,
    /// One [`BatchFill`] per fill.
    fills: T,
    /// The counts buffer: `RC_WORDS` words, zero but for `RC_ITEMS`.
    rc: T,
    /// One [`BatchItem`] per cell run, in segment order.
    cell_runs: T,
}

impl Tables<usize> {
    /// These offsets, each advanced past a table of its size in `sizes`,
    /// rounded up to [`TABLE_ALIGN`].
    fn advanced(self, sizes: Self) -> Self {
        let align = |n: usize| n.next_multiple_of(TABLE_ALIGN);
        Self {
            segments: self.segments + align(sizes.segments),
            fill_of: self.fill_of + align(sizes.fill_of),
            fills: self.fills + align(sizes.fills),
            rc: self.rc + align(sizes.rc),
            cell_runs: self.cell_runs + align(sizes.cell_runs),
        }
    }

    /// The sum over the tables.
    fn total(self) -> usize {
        self.segments + self.fill_of + self.fills + self.rc + self.cell_runs
    }
}

impl Tables<Grown> {
    /// Each buffer, at least its table's `ends` long ([`Grown::reserve`]).
    fn reserve(
        &mut self,
        device: &Device,
        ends: &Tables<usize>,
        created: &mut u32,
    ) -> Tables<Retained<Buffer>> {
        Tables {
            segments: self.segments.reserve(device, ends.segments, created),
            fill_of: self.fill_of.reserve(device, ends.fill_of, created),
            fills: self.fills.reserve(device, ends.fills, created),
            rc: self.rc.reserve(device, ends.rc, created),
            cell_runs: self.cell_runs.reserve(device, ends.cell_runs, created),
        }
    }
}

/// One chain of a flush: its fills, what they sum to, and where its
/// tables go in the staging buffers.
struct ChainLayout {
    /// Its fills: these of the plan's `chained`, in queue order.
    fills: Range<usize>,
    /// The sum of its fills' piece bounds.
    pieces: u64,
    /// Its fills' segments.
    segments: usize,
    /// Its fills' cell runs.
    cell_runs: usize,
    /// The sum over its fills of `rows + 1`.
    row_words: u32,
    /// The most rows of a fill, and the most columns.
    rows: u32,
    columns: u32,
    /// Its tables' byte offsets in the staging buffers.
    at: Tables<usize>,
}

impl ChainLayout {
    /// A chain whose fills start at `first` of the plan's `chained`,
    /// holding none yet.
    fn new(first: usize) -> Self {
        Self {
            fills: first..first,
            pieces: 0,
            segments: 0,
            cell_runs: 0,
            row_words: 0,
            rows: 0,
            columns: 0,
            at: Tables::default(),
        }
    }

    /// Its fills, counted.
    fn fill_count(&self) -> u32 {
        self.fills.len() as u32
    }

    /// Whether `q` may join it: the pieces' sum stays within `capacity`
    /// and the key's widths within `max_bits`.
    fn takes(&self, q: &QueuedFill, capacity: u64, max_bits: u32) -> bool {
        let widths = bits_for(self.fill_count() + 1)
            + bits_for(self.rows.max(q.rows))
            + bits_for(self.columns.max(q.columns));
        self.pieces + q.pieces <= capacity && widths <= max_bits
    }

    /// Adds `q`, the next of the plan's `chained`.
    fn add(&mut self, q: &QueuedFill) {
        self.fills.end += 1;
        self.pieces += q.pieces;
        self.segments += q.len;
        self.cell_runs += q.cell_runs_len;
        self.row_words += q.rows + 1;
        self.rows = self.rows.max(q.rows);
        self.columns = self.columns.max(q.columns);
    }

    /// Its tables' sizes in bytes: what the CPU writes of each.
    fn sizes(&self) -> Tables<usize> {
        Tables {
            segments: size_of::<Segment>() * self.segments,
            fill_of: 4 * self.segments,
            fills: size_of::<BatchFill>() * self.fills.len(),
            rc: 4 * raster::RC_WORDS,
            cell_runs: size_of::<BatchItem>() * self.cell_runs,
        }
    }

    /// Its piece key's widths.
    fn key(&self) -> BatchPieceKey {
        BatchPieceKey::for_batch(self.fill_count(), self.rows, self.columns)
    }
}

/// What a flush does with the queue: its chains, laid out in the staging
/// buffers, and its fills rasterized in chunks.
struct FlushPlan {
    /// The chained fills' indices in the queue, one chain's after
    /// another's.
    chained: Vec<usize>,
    /// The chains, in queue order.
    chains: Vec<ChainLayout>,
    /// The fills over the piece capacity, in queue order: each one's
    /// index in the queue and the most entries it may leave.
    chunked: Vec<(usize, u64)>,
    /// Where the staging tables end: the bytes each buffer must hold.
    ends: Tables<usize>,
    /// design/017's flat chains (Q7 (a)), cut from the flat queue apart
    /// from the prepared fills ([`plan_flat`]), each with its tables' byte
    /// offsets in the staging buffers: its `BatchFill`s in `fills`, its
    /// counts row in `rc`.
    flat: Vec<(FlatChainPlan, Tables<usize>)>,
}

/// Cuts `queue`, in order, into chains of at most `capacity` pieces'
/// bound whose key widths take at most `max_bits`, leaving out each fill
/// over `capacity` to be rasterized in chunks, and lays out each chain's
/// tables after the last's, each at an offset aligned to
/// [`TABLE_ALIGN`].
fn plan_flush(queue: &[QueuedFill], capacity: u64, max_bits: u32) -> FlushPlan {
    let mut plan = FlushPlan {
        chained: Vec::with_capacity(queue.len()),
        chains: Vec::new(),
        chunked: Vec::new(),
        ends: Tables::default(),
        flat: Vec::new(),
    };
    let close = |plan: &mut FlushPlan, mut chain: ChainLayout| {
        chain.at = plan.ends;
        plan.ends = plan.ends.advanced(chain.sizes());
        plan.chains.push(chain);
    };
    let mut open: Option<ChainLayout> = None;
    for (n, q) in queue.iter().enumerate() {
        if q.pieces > capacity {
            plan.chunked
                .push((n, raster::chunked_entry_bound(q.pieces)));
            continue;
        }
        if let Some(chain) = open.take_if(|c| !c.takes(q, capacity, max_bits)) {
            close(&mut plan, chain);
        }
        open.get_or_insert_with(|| ChainLayout::new(plan.chained.len()))
            .add(q);
        plan.chained.push(n);
    }
    if let Some(chain) = open {
        close(&mut plan, chain);
    }
    plan
}

/// Cuts the flat queue `fills` into flat chains ([`cut_flat_chains`], the
/// rule of [`plan_flush`] at `capacity` and `max_bits`) and lays out their
/// tables after `plan`'s: per chain, its `BatchFill`s and counts row after
/// the last chain's, each at an offset aligned to [`TABLE_ALIGN`]. The
/// transform table, the flush's one, is the staging set's flat rows
/// buffer from offset 0 ([`crate::flat::FlatState::rows`]).
fn plan_flat(plan: &mut FlushPlan, fills: &[FlatFill], capacity: u64, max_bits: u32) {
    for chain in cut_flat_chains(fills, capacity, max_bits) {
        let at = plan.ends;
        plan.ends = plan.ends.advanced(Tables {
            fills: size_of::<BatchFill>() * chain.fills.len(),
            rc: 4 * raster::RC_WORDS,
            ..Tables::default()
        });
        plan.flat.push((chain, at));
    }
}

/// The staging sets: [`STAGING_SETS`] that flushes which are not early
/// take ([`choose_staging_set`]), then design/019's [`EARLY_SETS`], set
/// `STAGING_SETS + k` written only by the k-th early flush of a group.
pub(crate) const ALL_SETS: usize = STAGING_SETS + EARLY_SETS;

/// A queue's open chain as the flush will cut it (design/019, section 1,
/// "The tracker"): `plan_flush`'s rule for the prepared queue,
/// `cut_flat_chains`' for the flat queue.
#[derive(Clone, Copy, Debug, Default)]
struct OpenChain {
    fills: u32,
    pieces: u64,
    rows: u32,
    columns: u32,
}

impl OpenChain {
    /// Adds the next fill, of `pieces` pieces' bound and a box of `rows`
    /// and `columns`, as the plan does: it closes the open chain before
    /// the fill when the pieces' sum would pass `capacity` or the key's
    /// widths `max_bits`, and the fill opens the next. Returns whether the
    /// chain was closed by capacity (T1); a chain closed by key width
    /// alone triggers nothing.
    fn add(&mut self, pieces: u64, rows: u32, columns: u32, capacity: u64, max_bits: u32) -> bool {
        let open = self.fills > 0;
        let t1 = open && self.pieces.saturating_add(pieces) > capacity;
        let widths = bits_for(self.fills + 1)
            + bits_for(self.rows.max(rows))
            + bits_for(self.columns.max(columns));
        if t1 || (open && widths > max_bits) {
            *self = Self::default();
        }
        self.fills += 1;
        self.pieces = self.pieces.saturating_add(pieces);
        self.rows = self.rows.max(rows);
        self.columns = self.columns.max(columns);
        t1
    }
}

/// design/019's open group: the early flushes since the last flush that
/// was not early.
#[derive(Clone, Copy, Debug, Default)]
struct Group {
    /// The early flushes made in it: k, the early set the next writes.
    made: u32,
    /// Whether one was deferred: the rest of the group goes to the
    /// closing flush.
    deferred: bool,
    /// The T1s and T2s at which early flushes were on and none was made.
    deferrals: u32,
    /// The sum of its early flushes' logs.
    log: FlushLog,
}

/// A flush's choice of staging set ([`choose_staging_set`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StagingChoice {
    /// The set, free: its busy-until is complete or it was never read.
    Free(usize),
    /// The set, the older of the busy ones, and the busy-until to wait
    /// for before it is written.
    WaitFor(usize, TimelineValue),
}

/// Design/014 Q3 (a): the first staging set by index whose busy-until
/// (`busy`, `None` for a set never read) is at most `completed`; if every
/// set is busy, the one with the smallest busy-until, to be waited for.
fn choose_staging_set(
    busy: &[Option<TimelineValue>; STAGING_SETS],
    completed: TimelineValue,
) -> StagingChoice {
    if let Some(set) = (0..STAGING_SETS).find(|&k| busy[k].is_none_or(|b| b <= completed)) {
        return StagingChoice::Free(set);
    }
    let (set, value) = (0..STAGING_SETS)
        .filter_map(|k| busy[k].map(|b| (k, b)))
        .min_by_key(|&(_, b)| b)
        .expect("every set busy");
    StagingChoice::WaitFor(set, value)
}

/// The error word of a counts buffer whose command buffer has completed.
fn error_word(counts: &Buffer) -> u32 {
    // SAFETY: shared storage, and the command buffer that wrote it has
    // completed.
    values_of(&unsafe { read_shared_range(counts, 4 * COUNT_ERROR as usize, 4) })[0]
}

/// design/017: the dispatches a flat chain adds before its twenty: the
/// scan's three over its item counts and `flat_expand`.
const FLAT_ITEM_DISPATCHES: u32 = 4;

/// design/017 "Reporting": the panic when a read finds a flat chain's
/// `RC_OVERFLOW` word set.
const FLAT_OVERFLOW: &str = "internal error: a flat chain exceeded its piece or item bound";

/// Forgets each staging set's counts rows in `unread` whose value is at most
/// `completed`, and returns how many of their `RC_OVERFLOW` words were
/// non-zero.
fn take_overflows(unread: &mut [Option<UnreadWords>], completed: TimelineValue) -> u64 {
    let mut over = 0;
    for unread in unread {
        let ready = |u: &mut UnreadWords| u.value.is_some_and(|v| v <= completed);
        let Some(u) = unread.take_if(ready) else {
            continue;
        };
        for &at in &u.offsets {
            let word: u32 = read_one(&u.rc, at + 4 * crate::msl::RC_OVERFLOW as usize);
            over += u64::from(word != 0);
        }
    }
    over
}

/// Writes the buffer of the rows that the image form of composite reads
/// into `buffer`, under [`Persistent::write`]'s contract: an [`ImageHead`],
/// the image rows, the paint rows; one row of zeros for an empty table, so
/// that the kernel's clamps to the last row hold. `pool_words` is the image
/// pool's.
fn write_image_rows(
    buffer: &mut Persistent,
    device: &Device,
    log: &mut FrameLog,
    tables: &ImageTables,
    pool_words: u32,
) -> Retained<Buffer> {
    let mut images = tables.images.clone();
    let mut paints = tables.paints.clone();
    images.resize_with(images.len().max(1), Default::default);
    paints.resize_with(paints.len().max(1), Default::default);
    let head = ImageHead {
        images: images.len() as u32,
        paints: paints.len() as u32,
        pool_words,
        pad: 0,
    };
    let images_at = size_of::<ImageHead>();
    let paints_at = images_at + size_of_val(&images[..]);
    let bytes = paints_at + size_of_val(&paints[..]);
    let rows = buffer.reserve(device, log, bytes);
    buffer.write_at(log, 0, &[head]);
    buffer.write_at(log, images_at, &images);
    buffer.write_at(log, paints_at, &paints);
    rows
}

/// The header slot [`MetalRenderer`] records for a released raster's id.
const RELEASED: u32 = u32::MAX;

/// A render committed to the GPU.
struct Issued {
    command_buffer: Retained<CommandBuffer>,
    /// Its value.
    value: TimelineValue,
    /// The frame slot it uses.
    frame_slot: usize,
    /// Its passes' counts buffers.
    counts: Vec<Retained<Buffer>>,
}

/// The error words of a render not waited for: its passes' counts buffers,
/// its frame slot's generation, and that generation when it was issued.
pub(crate) struct ErrorWords {
    counts: Vec<Retained<Buffer>>,
    generation: Arc<AtomicU64>,
    issued: u64,
}

impl ErrorWords {
    /// Reads them, the render being complete.
    ///
    /// # Panics
    ///
    /// If one is set. A frame slot reused since was reclaimed by the
    /// renderer, which read this render's error words then.
    pub(crate) fn check(&self) {
        if self.generation.load(Ordering::Acquire) != self.issued {
            return;
        }
        for counts in &self.counts {
            assert_eq!(
                error_word(counts),
                0,
                "internal error: composite set the error word"
            );
        }
    }
}

/// A render committed and not waited for ([`MetalRenderer::render_unwaited`]).
pub(crate) struct Unwaited {
    /// Its value.
    pub(crate) value: TimelineValue,
    pub(crate) command_buffer: Retained<CommandBuffer>,
    frame_slot: usize,
    pub(crate) error: ErrorWords,
}

/// Where composite writes a frame's pixels: from byte `offset` of `buffer`.
struct Pixels<'a> {
    buffer: &'a Buffer,
    offset: usize,
    /// The target buffer's; `None` for an image's texels.
    writers: Option<&'a Writers>,
}

/// A frame's images: its rows, and every image its command buffer names,
/// the one it is rendered into with them.
#[derive(Default)]
struct FrameImages {
    tables: ImageTables,
    named: Vec<ImageId>,
}

/// One pass of a render, planned on the CPU: the tiles it covers, its
/// damage and place items, and its candidates.
struct PassPlan {
    band: Band,
    damage: Damage,
    items: Vec<PlaceItem>,
    candidates: u64,
}

/// The renderer's timeline (design/014, "The counter"): one counter
/// over its valued command buffers, shared with its [`InPlace`] tokens,
/// which poll and wait on it (interior mutability, as design/014's "The
/// public surface" says, so that a token needs no renderer). Neither the
/// renderer nor a token is `Send`, so one thread uses it.
///
/// Every valued commit goes through [`Self::commit`], and every commit
/// without a value but the test hooks' own through
/// [`Self::commit_and_wait`]; the status classifier and the latch of the
/// first failure are the timeline's, over [`Statuses`] (design/030,
/// section 1: the first poll or wait that sees a command buffer ended in
/// error latches it, for the renderer and its tokens alike). Completion is
/// polled on the calling thread (pick (A)): no thread, no completion
/// handler.
#[derive(Clone)]
pub(crate) struct SharedTimeline(Rc<RefCell<Timeline<Statuses>>>);

impl SharedTimeline {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(Timeline::new(Statuses::default()))))
    }

    /// The timeline, borrowed for one call of it: no call of it calls
    /// back here, so the borrow never overlaps another.
    fn lock(&self) -> std::cell::RefMut<'_, Timeline<Statuses>> {
        self.0.borrow_mut()
    }

    /// Gives `command_buffer`, just committed, the next value.
    pub(crate) fn commit(&self, command_buffer: Retained<CommandBuffer>) -> TimelineValue {
        let mut timeline = self.lock();
        timeline.source_mut().committed(&command_buffer);
        timeline.commit(command_buffer)
    }

    /// Commits `command_buffer`, which gets no value, and waits for it
    /// (one wait in the thread's [`crate::metal::Tally`]).
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] if it did not complete, which is latched, or
    /// while a failure is latched, without a commit.
    pub(crate) fn commit_and_wait(
        &self,
        command_buffer: &Retained<CommandBuffer>,
    ) -> Result<(), Error> {
        let mut timeline = self.lock();
        timeline.check()?;
        command_buffer.commit();
        timeline.source_mut().committed(command_buffer);
        crate::metal::count_wait();
        let waited = timeline.source_mut().wait(command_buffer);
        waited.map_err(|e| timeline.latch(None, e))
    }

    /// [`Error::GpuFailed`] while a failure is latched. Never polls.
    pub(crate) fn check(&self) -> Result<(), Error> {
        self.lock().check()
    }

    /// As [`Self::check`], and if the work of one of `values` is lost.
    pub(crate) fn check_kept(&self, values: &[TimelineValue]) -> Result<(), Error> {
        self.check()?;
        if values.iter().any(|&v| self.is_lost(v)) {
            return Err(Error::GpuFailed);
        }
        Ok(())
    }

    /// The failure latched, if any.
    fn failure(&self) -> Option<Failure> {
        self.lock().failure().cloned()
    }

    /// Whether the work of `value` is lost ([`Timeline::is_lost`]).
    fn is_lost(&self, value: TimelineValue) -> bool {
        self.lock().is_lost(value)
    }

    /// The value of a call that panics where its `try_` twin fails.
    ///
    /// # Panics
    ///
    /// If `result` is an error, with [`Timeline::panic_text`].
    #[track_caller]
    pub(crate) fn or_panic<T>(&self, result: Result<T, Error>) -> T {
        match result {
            Ok(value) => value,
            Err(_) => {
                let text = self.lock().panic_text();
                panic!("{text}");
            }
        }
    }

    /// Ends a failure (design/030, section 3, steps 1 and 2): waits, up to
    /// [`RECOVER_LIMIT`], until every command buffer in flight has
    /// finished, completed or not, then resets the timeline. Every command
    /// buffer committed without a value has finished already, waited for
    /// where it was committed. Counts no wait.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] if one still runs at the limit; nothing is
    /// changed.
    fn reset(&self) -> Result<(), Error> {
        let start = Instant::now();
        let mut timeline = self.lock();
        timeline.wait_finished(RECOVER_LIMIT, |_| {
            std::thread::sleep(RECOVER_SLEEP);
            start.elapsed()
        })?;
        timeline.reset()
    }

    /// Polls and returns completed ([`Timeline::try_poll`]). Never
    /// blocks.
    pub(crate) fn try_poll(&self) -> Result<TimelineValue, Error> {
        self.lock().try_poll()
    }

    /// Polls; whether the work of `value` has completed, and is not lost.
    /// Never blocks.
    pub(crate) fn poll_for(&self, value: TimelineValue) -> bool {
        // Completed, which a failure freezes, answers either way.
        let _ = self.try_poll();
        value <= self.completed() && !self.is_lost(value)
    }

    /// Asks for the `n`-th command buffer committed from now to be
    /// reported failed ([`Statuses::fail_commit`]).
    fn fail_commit(&self, n: u64) {
        self.lock().source_mut().fail_commit(n);
    }

    /// Completed as last seen, without polling.
    fn completed(&self) -> TimelineValue {
        self.lock().completed()
    }

    /// The value of the last command buffer committed.
    pub(crate) fn issued(&self) -> TimelineValue {
        self.lock().issued()
    }

    /// Returns once `value` is complete, counting one wait in the
    /// thread's [`crate::metal::Tally`] (as one `metal::wait` call did);
    /// returns whether it blocked (`value` above completed after a poll,
    /// as `!is_finished` decided). While a failure is latched it fails at
    /// once and counts nothing ([`Timeline::try_wait_until`]).
    ///
    /// # Panics
    ///
    /// Above issued, with no failure latched.
    pub(crate) fn try_wait_until(&self, value: TimelineValue) -> Result<bool, Error> {
        let mut timeline = self.lock();
        timeline.check()?;
        crate::metal::count_wait();
        timeline.try_wait_until(value)
    }

    /// [`Self::try_wait_until`] of each of `values` in order, through
    /// [`try_wait_each`]; returns how many blocked.
    fn try_wait_each(&self, values: &[TimelineValue]) -> Result<u32, Error> {
        let mut blocked = 0;
        try_wait_each::<_, Error>(values, |&v| {
            blocked += u32::from(self.try_wait_until(v)?);
            Ok(())
        })?;
        Ok(blocked)
    }
}

/// What was issued into one target buffer, shared by the renderer and the
/// buffer's tokens.
type Writers = Arc<Mutex<TargetWriters>>;

/// See [`Writers`].
#[derive(Default)]
struct TargetWriters {
    /// The values of the renders issued into it and not seen complete when
    /// the last was issued, oldest first; the last is the target's
    /// ready-at (design/014, "Per-buffer state"). A read of the buffer
    /// waits until each of them, one wait each, as the command buffers
    /// this list held before design/014 were waited for: the earlier
    /// values are kept for that count alone.
    values: Vec<TimelineValue>,
    /// Whether a command buffer without a value that drew into it failed
    /// (a band's below [`Stages::Place`]): the buffer then holds no
    /// render's pixels, though no value says so.
    lost: bool,
}

/// A render committed by [`MetalRenderer::render_in_place()`]: its pixels
/// are in the renderer's target buffer once it completes.
///
/// It holds the target buffer, not the renderer, so the renderer may
/// render again before it completes; that render is encoded after this
/// one on the same queue, so it sees this one's pixels. The renderer
/// keeps one target buffer, shared by [`MetalRenderer::render()`] and
/// [`MetalRenderer::render_in_place()`], made (zeroed) when a render's
/// surface size differs from the last render's, and at the first render
/// after a recovery ([`MetalRenderer::recover`]).
///
/// [`Self::pixels`] copies the whole W × H surface after waiting for
/// every render issued into the target buffer up to the read, so the
/// pixels read after a later render was issued are that render's within
/// its damaged tiles, never a mix of two renders. Outside the frame's
/// damaged tiles they are what the renders since the last size change
/// left, through either entry point, or zero.
///
/// A failed command buffer (design/030) loses the render, or a later one
/// into the same target buffer, unless it had completed before: the token
/// then never gives pixels. From the failure until the renderer recovers
/// no token does.
#[must_use = "a render in place is read through its token"]
pub struct InPlace {
    /// The render's value; `None` when there was nothing to render (a
    /// frame with no damaged tile).
    value: Option<TimelineValue>,
    /// What [`Self::value`] returns when `value` is `None`: issued at
    /// the token's return (design/014, "Values given"). Kept apart from
    /// `value` so that [`Self::wait`] and [`Self::is_complete`] wait and
    /// poll as before.
    returned: TimelineValue,
    /// The values of the renders issued before it and not complete then.
    /// The GPU's writes reach the CPU when their command buffer
    /// completes, so the target buffer holds this render's pixels only
    /// once these have completed too. Each is waited for, one wait each,
    /// as each of their command buffers was before design/014; `value`
    /// alone would do.
    earlier: Vec<TimelineValue>,
    /// The renderer's timeline.
    timeline: SharedTimeline,
    target: Retained<Buffer>,
    /// The renders issued into `target`, shared with the renderer, which
    /// adds each later one.
    writers: Writers,
    size: SurfaceSize,
    error: Option<ErrorWords>,
}

impl core::fmt::Debug for InPlace {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("InPlace")
            .field("size", &self.size)
            .field("complete", &self.is_complete())
            .finish_non_exhaustive()
    }
}

impl InPlace {
    /// The surface size of the target buffer.
    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    /// The render's value on the renderer's timeline (design/014, "The
    /// public surface"): once [`MetalRenderer::completed`] is at least
    /// it, the render has completed. When there was nothing to render (a
    /// frame with no damaged tile), the value issued when
    /// [`MetalRenderer::render_in_place`] returned: the last command
    /// buffer the renderer had committed then, or 0 if none. Never
    /// polls, never blocks.
    pub fn value(&self) -> TimelineValue {
        self.value.unwrap_or(self.returned)
    }

    /// Whether the render, and every render issued before it, has
    /// completed on the GPU; false for good once a failed command buffer
    /// lost one of them. Polls, never blocks.
    ///
    /// It says nothing of the target buffer, which a render issued since
    /// may have written, or a failure of one lost: before a read of the
    /// buffer, ask [`Self::try_wait`].
    pub fn is_complete(&self) -> bool {
        // Completed, which a failure freezes, answers either way.
        let _ = self.timeline.try_poll();
        let completed = self.timeline.completed();
        let done = |&v: &TimelineValue| v <= completed && !self.timeline.is_lost(v);
        self.value.iter().chain(&self.earlier).all(done)
    }

    /// [`Error::GpuFailed`] while a failure is latched, and for good if one
    /// lost the render, a render before it or one issued into its target
    /// buffer since. Never polls.
    fn check_kept(&self) -> Result<(), Error> {
        self.timeline.check_kept(self.value.as_slice())?;
        self.timeline.check_kept(&self.earlier)?;
        let writers = self.writers.lock().expect("the writers' lock");
        if writers.lost {
            return Err(Error::GpuFailed);
        }
        self.timeline.check_kept(&writers.values)
    }

    /// Waits until the render, and every render issued before it, has
    /// completed; returns at once after that.
    ///
    /// # Panics
    ///
    /// Where [`Self::try_wait`] fails, and on an internal error: a set
    /// error word.
    pub fn wait(&self) {
        self.timeline.or_panic(self.try_wait());
    }

    /// [`Self::wait`], a failed command buffer an error.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] from a failed command buffer until the
    /// renderer recovers ([`MetalRenderer::recover`]), and for good if it
    /// lost the render, a render before it or one issued into its target
    /// buffer since.
    ///
    /// # Panics
    ///
    /// On an internal error: a set error word.
    pub fn try_wait(&self) -> Result<(), Error> {
        self.check_kept()?;
        self.timeline.try_wait_each(&self.earlier)?;
        let Some(value) = self.value else {
            return Ok(());
        };
        self.timeline.try_wait_until(value)?;
        if let Some(error) = &self.error {
            error.check();
        }
        Ok(())
    }

    /// Waits for the render, and for every render issued up to this call
    /// into the same target buffer, then copies the whole target buffer:
    /// W × H `RGBA8` pixels, row by row from the top, as
    /// [`Target::as_bytes`] lays them out.
    ///
    /// # Panics
    ///
    /// As [`Self::wait`], and if a later render's command buffer does not
    /// complete.
    pub fn pixels(&self) -> Vec<u8> {
        self.timeline.or_panic(self.try_pixels())
    }

    /// [`Self::pixels`], a failed command buffer an error.
    ///
    /// # Errors
    ///
    /// As [`Self::try_wait`], and if a later render's command buffer does
    /// not complete; no pixel is then read.
    ///
    /// # Panics
    ///
    /// As [`Self::try_wait`].
    pub fn try_pixels(&self) -> Result<Vec<u8>, Error> {
        self.try_wait()?;
        let writers = self.writers.lock().expect("the writers' lock");
        let values = writers.values.clone();
        drop(writers);
        self.timeline.try_wait_each(&values)?;
        let len = 4 * self.size.width as usize * self.size.height as usize;
        // SAFETY: shared storage holding the surface's pixels, written by
        // no pending GPU work: every render issued into it up to here has
        // completed (waited for above), and none is issued during the
        // copy: neither the token nor the renderer is `Send`, so the
        // renderer lives on the thread running this call.
        Ok(unsafe { read_shared_range(&self.target, 0, len) })
    }
}

/// Reclaims every frame slot, oldest render first, the waits counted in
/// `log`, completing `probe`'s open entries ([`FrameSlot::reclaim`]).
fn reclaim_all(
    frame_slots: &mut [FrameSlot; SLOTS],
    timeline: &SharedTimeline,
    log: &mut FrameLog,
    probe: Option<&testing::Probe>,
) -> Result<(), Error> {
    timeline.check()?;
    let mut order: Vec<usize> = (0..SLOTS).collect();
    order.sort_by_key(|&i| frame_slots[i].issued);
    for i in order {
        frame_slots[i].reclaim(i, timeline, log, probe)?;
    }
    Ok(())
}

/// Waits for each of `buffers` in order with `wait`, up to the first wait
/// that returns an error, which it returns.
fn try_wait_each<T, E>(buffers: &[T], mut wait: impl FnMut(&T) -> Result<(), E>) -> Result<(), E> {
    for buffer in buffers {
        wait(buffer)?;
    }
    Ok(())
}

/// As [`try_wait_each`].
///
/// # Panics
///
/// On the first wait that returns an error, with that error.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the panicking form its tests call; the renderer passes errors up"
    )
)]
fn wait_each<T>(buffers: &[T], wait: impl FnMut(&T) -> Result<(), String>) {
    if let Err(e) = try_wait_each(buffers, wait) {
        panic!("{WAIT_FAILED}: {e}");
    }
}

/// The Metal renderer: rasterize, place, sort, segment and composite on
/// the system's default Metal device (design/006, "The pipeline, and what
/// stays on the CPU").
///
/// Its pixels and raster values equal `cpu`'s. Validation, damage growth,
/// the frame tables and allocation stay on the CPU. `rasterize()` and
/// `rasterize_all()` queue fills; the next render rasterizes the queue in
/// its own command buffer, ahead of its passes (design/007, "The
/// frame"), and reads nothing of it back: place reads the headers from
/// the pool on the GPU, and the CPU builds the place items from the
/// bounds it recorded when the fills were queued. `render()` waits for its
/// command buffer and copies the damaged tiles back;
/// [`Self::render_in_place()`] does neither. A command
/// buffer that does not complete is [`Error::GpuFailed`] from every later
/// call that returns a `Result` and a panic, with the error's text, from
/// the others that would wait or read (design/030; [`Self::failure`]),
/// until [`Self::recover`] makes the renderer as new. A kernel that sets
/// the counts buffer's error word is an internal error and panics.
pub struct MetalRenderer {
    stages: Stages,
    pub(crate) kernels: Kernels,
    /// The sort on the GPU; `None` when the model sorts.
    pub(crate) sort: Option<SortStage>,
    /// The most keys one pass holds.
    pub(crate) max_capacity: u32,
    /// The passes and banded renders since the renderer was made.
    pub(crate) log: PassLog,
    /// What the last render did ([`testing::FrameLog`]).
    frame_log: FrameLog,
    /// What the last render did with keys ([`testing::KeyLog`]).
    pub(crate) key_log: KeyLog,
    /// The last render's passes' counts buffers, each with the index of
    /// its opaque skip stats words: the keys marked solid, then the keys
    /// skipped.
    pub(crate) skip_stats: Vec<(Retained<Buffer>, u32)>,
    /// Each header slot's bound as the CPU knows it without a read-back:
    /// from its fill's segments when queued, exact once its header is
    /// read.
    bounds: Vec<RasterBound>,
    /// The records place writes on the GPU, private, grown with the
    /// candidates and the tile size.
    records: Persistent,
    /// Place's scratch: flags, positions, the scan blocks' sums.
    scratch: [Persistent; 3],
    /// The tile ranges segment writes and composite reads.
    ranges: Persistent,
    /// The buffers the CPU writes for a frame.
    frame_slots: [FrameSlot; SLOTS],
    /// Passes issued since the renderer was made.
    issued: u64,
    /// The piece keys `A` and `B` of rasterize on the GPU, grown to the
    /// largest fill's bound; `None` until rasterize first runs there.
    pub(crate) pieces: Option<PieceKeys>,
    /// The most pieces' bound one rasterize chunk holds.
    piece_capacity: u32,
    /// The most bits a chain's piece key may give its widths:
    /// `BATCH_PIECE_MAX_BITS`, or the forced limit.
    piece_max_bits: u32,
    /// Whether every pass of a later render starts with its error word
    /// set, as a kernel sets it on an internal error.
    force_error: bool,
    /// The chunks the last rasterize on the GPU took.
    last_chunks: u32,
    /// Per fill rasterized in chunks into the pool, the value of its last
    /// command buffer and its counts buffers, whose overflow words no read
    /// has seen.
    chunk_counts: Vec<(TimelineValue, Vec<Retained<Buffer>>)>,
    /// Per staging set, the counts rows of the prepared chains its last
    /// flush wrote, whose overflow words no read has seen
    /// ([`Self::read_chain_words`]).
    chain_words: [Option<UnreadWords>; ALL_SETS],
    /// The most keys a prepared chain reserves: `u32::MAX`, or the forced
    /// reserve.
    chain_reserve: u32,
    /// The id the next raster gets; ids are never reused.
    pub(crate) next_id: u32,
    /// Each id's header slot in the pool, indexed by the id: the held or
    /// queued raster's slot, or [`RELEASED`] once its raster is released.
    /// Ids are never reused, so it grows by 4 bytes per id ever issued.
    rasters: Vec<u32>,
    /// The raster pool on the GPU.
    pub(crate) pool: GpuPool,
    /// The images held and their pool.
    pub(crate) images: ImagePool,
    /// The fills queued for the next flush, in order.
    pub(crate) queue: Vec<QueuedFill>,
    /// The queued fills' segments, one after another.
    queue_segments: Vec<Segment>,
    /// The queued fills' cell runs, one fill's after another's, each
    /// naming its segment by its index in its fill.
    queue_cell_runs: Vec<BatchItem>,
    /// `queue_fill`'s scratch for a fill's `open`: one pair per row of
    /// the fill's box, kept for its capacity
    /// ([`raster::walk_open_and_items`]).
    bound_rows: Vec<[i64; 2]>,
    /// The last flush's queued segments and cell runs, swapped out of
    /// the queue's lists, and its chained fills as (first segment, first
    /// cell run, cell runs): what [`Self::last_largest_walk`] walks when
    /// a test hook asks.
    last_segments: Vec<Segment>,
    last_cell_runs: Vec<BatchItem>,
    last_chained: Vec<(usize, usize, usize)>,
    /// The timeline (design/014): every valued command buffer, polled
    /// and waited on here and by the [`InPlace`] tokens.
    pub(crate) timeline: SharedTimeline,
    /// The values of the flushes committed and not yet waited for or seen
    /// complete: a chunked fill's last command buffer, a flush's own, a
    /// render's that joined a flush. The calls that wait for every flush
    /// before reading the whole pool (`flush()`, the pool read of the
    /// test hooks, the stages below [`Stages::Place`]) wait until each
    /// value, one wait each, so that their counted waits stay one per
    /// flush. A flush's choice of staging set does not read it: each set
    /// keeps its own busy-until.
    flushes: Vec<TimelineValue>,
    /// What the last flush did.
    pub(crate) flush_log: FlushLog,
    /// The bytes the last flush wrote into the staging buffers.
    flush_uploaded: u64,
    /// The waits that blocked in the last flush's choice of staging set
    /// (0 or 1), which a render adds to its frame log.
    flush_set_waits: u32,
    /// The staging sets ([`ALL_SETS`]): the chains' tables as the CPU
    /// writes them, one buffer per table in each set. A flush that is not
    /// early takes the first free of sets 0 and 1 by index
    /// ([`choose_staging_set`]); the k-th early flush of a group takes set
    /// `STAGING_SETS + k`. A set's buffers are made only when a flush
    /// takes it.
    staging: [Tables<Grown>; ALL_SETS],
    /// Each staging set's busy-until: the value of the command buffer
    /// whose chains last read it (I2, I10: written only once it is
    /// complete).
    staging_busy_until: [Option<TimelineValue>; ALL_SETS],
    /// The staging set whose chains were encoded into a command buffer
    /// not yet given a value, if any.
    staging_uncommitted: Option<usize>,
    /// The chains' scratch buffers.
    pub(crate) chain: ChainScratch,
    /// The target buffer, its surface, and the renders issued into it
    /// that an [`InPlace`] read waits for, kept between renders of one
    /// surface size.
    target: Option<(SurfaceSize, Retained<Buffer>, Writers)>,
    /// What [`testing`] records of each pass; `None` records nothing.
    probe: Option<testing::Probe>,
    /// design/017's arena, flat ids and forced reserve.
    pub(crate) flat: crate::flat::FlatState,
    /// design/019: whether early flushes are on, when a test hook set it
    /// ([`testing::Hooks::set_early`]); `None` for the default.
    early_set: Option<bool>,
    /// The early sets a test hook holds busy.
    early_held: [bool; EARLY_SETS],
    /// T2's floor ([`TAIL_FLOOR`], or as [`testing::Hooks::set_tail_floor`]
    /// set it); `u32::MAX`: no T2.
    tail_floor: u32,
    /// See [`testing::Hooks::lose_at_recovery`].
    lose_at_recovery: bool,
    /// The open group.
    group: Group,
    /// The open chain of the prepared queue and of the flat queue.
    open: OpenChain,
    open_flat: OpenChain,
    /// The piece bounds of every fill in both queues, summed: T2's bound.
    /// Added to where a fill is pushed (`queue_fill`, `place_flat`), 0
    /// where the queues are cleared (`flush_queue_as`), recomputed with
    /// the open chains (`rebuild_tracker`, after a drop).
    queued_pieces: u64,
    /// The queued prepared fills over the piece capacity.
    chunked_queued: u32,
    /// At a T1 in `queue_fill`, the fill's segments, moved aside while
    /// the early flush takes the queue's; kept for its capacity.
    moved_segments: Vec<Segment>,
}

impl core::fmt::Debug for MetalRenderer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MetalRenderer")
            .field("stages", &self.stages)
            .field("kernels", &self.kernels)
            .field("max_capacity", &self.max_capacity)
            .field(
                "rasters",
                &self.rasters.iter().filter(|&&h| h != RELEASED).count(),
            )
            .finish_non_exhaustive()
    }
}

impl MetalRenderer {
    /// A renderer on the system's default Metal device holding no
    /// rasters, every stage on the GPU, one pass holding at most
    /// `MAX_KEY_CAPACITY` keys. `None` when there is no default device.
    pub fn new() -> Option<Self> {
        Self::build(Stages::All)
    }

    /// A renderer with only `stages` on the GPU, as [`Self::new`]
    /// describes otherwise. `None` when there is no default device.
    ///
    /// # Panics
    ///
    /// If the sorter cannot be created.
    fn build(stages: Stages) -> Option<Self> {
        // Compiling the kernels and making the pipelines returns
        // objects autoreleased (about 0.6 MB per renderer); draining
        // them here keeps a caller that drains no pool from
        // accumulating them over many renderers.
        objc2::rc::autoreleasepool(|_| {
            let gpu_sort = stages != Stages::Composite;
            let device = MTLCreateSystemDefaultDevice()?;
            let pool = GpuPool::new(&device, POOL_START.0, POOL_START.1, POOL_START.2);
            Some(Self {
                stages,
                sort: gpu_sort.then(|| SortStage::new(&device)),
                kernels: Kernels::new(device),
                max_capacity: MAX_KEY_CAPACITY,
                log: PassLog::default(),
                frame_log: FrameLog::default(),
                key_log: KeyLog::default(),
                skip_stats: Vec::new(),
                bounds: Vec::new(),
                records: Persistent::private(),
                scratch: [
                    Persistent::private(),
                    Persistent::private(),
                    Persistent::private(),
                ],
                ranges: Persistent::private(),
                frame_slots: core::array::from_fn(|_| FrameSlot::new()),
                issued: 0,
                pieces: None,
                piece_capacity: PIECE_CAPACITY,
                piece_max_bits: BATCH_PIECE_MAX_BITS,
                force_error: false,
                last_chunks: 0,
                chunk_counts: Vec::new(),
                chain_words: core::array::from_fn(|_| None),
                chain_reserve: u32::MAX,
                next_id: 0,
                rasters: Vec::new(),
                pool,
                images: ImagePool::default(),
                queue: Vec::new(),
                queue_segments: Vec::new(),
                queue_cell_runs: Vec::new(),
                bound_rows: Vec::new(),
                last_segments: Vec::new(),
                last_cell_runs: Vec::new(),
                last_chained: Vec::new(),
                timeline: SharedTimeline::new(),
                flushes: Vec::new(),
                flush_log: FlushLog::default(),
                flush_uploaded: 0,
                flush_set_waits: 0,
                staging: core::array::from_fn(|_| Tables {
                    segments: Grown::shared(),
                    fill_of: Grown::shared(),
                    fills: Grown::shared(),
                    rc: Grown::shared(),
                    cell_runs: Grown::shared(),
                }),
                staging_busy_until: [None; ALL_SETS],
                staging_uncommitted: None,
                chain: ChainScratch::new(),
                target: None,
                probe: None,
                flat: crate::flat::FlatState::new(),
                early_set: None,
                early_held: [false; EARLY_SETS],
                tail_floor: TAIL_FLOOR,
                lose_at_recovery: false,
                group: Group::default(),
                open: OpenChain::default(),
                open_flat: OpenChain::default(),
                queued_pieces: 0,
                chunked_queued: 0,
                moved_segments: Vec::new(),
            })
        })
    }

    /// Validates as [`Renderer::render()`] does, without a target, and
    /// validates `damage` as the frame's damage is validated (its count,
    /// then each rectangle's range, the error naming its index in
    /// `damage`); then encodes and commits the same work as `render()`
    /// with `damage`, the damage rendered, in place of the frame's own
    /// into the renderer's target buffer, and returns without waiting and
    /// without copying pixels. The returned [`InPlace`] waits for the
    /// render and reads the target buffer. A render issued while this one
    /// runs is encoded after it on the same queue.
    ///
    /// What the CPU knows of a raster: from `rasterize()` until its
    /// header is learned, the bound recorded when its fill was queued
    /// (from the fill's segments), which a render's flush does not
    /// change; once learned (by a release, a raster-value read or
    /// `flush()` after the flush that wrote it completed), its exact
    /// extents, read from its header. A frame's place items,
    /// candidates and key capacity come from those bounds, so nothing the
    /// frame encodes waits for a value only the GPU knows, and the queued
    /// fills' rasterizing and the frame's passes go into one command
    /// buffer, committed once. The fills flushed early by the rasterize
    /// calls before it (design/019) are in command buffers of their own,
    /// committed before it.
    /// A fill over the piece capacity is rasterized in command buffers of
    /// its own, committed before the frame's.
    ///
    /// It waits inside only when it cannot avoid it: when both frame
    /// slots ([`SLOTS`]) hold renders still running (for the older), when
    /// fills are queued while both staging sets are read by flushes still
    /// running (for the older set's), and below [`Stages::Place`], where
    /// the model reads the pool. It reads nothing back. The target buffer is
    /// made, zeroed, when the surface size changes.
    ///
    /// # Errors
    ///
    /// As [`Renderer::render()`], except that there is no target to
    /// mismatch; and [`Error::TooManyDamageRects`] or
    /// [`Error::DamageOutOfRange`] for `damage` as for the frame's. Before
    /// them all, [`Error::GpuFailed`] at a failed command buffer seen
    /// before this call (design/030); one seen inside it, which may be the
    /// call's own, is the same error, though command buffers of the call
    /// may have been committed.
    ///
    /// # Panics
    ///
    /// On an internal error: a set error word. The error word of a render
    /// whose token was dropped unread is reported by a later render that
    /// reclaims its frame slot.
    pub fn render_in_place(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
    ) -> Result<InPlace, Error> {
        self.timeline.check()?;
        {
            scope!("validate");
            validate_frame_with_images(
                frame,
                |id| self.header_of(id).is_some(),
                |id| self.images.desc(id),
            )?;
        }
        image::validate_damage(damage)?;
        self.count_reads_and_waits(|r| {
            let issued = r.render_unwaited(frame, tile, damage, None)?;
            let (target, writers) = r.target_buffer(frame.size);
            let completed = r.timeline.try_poll()?;
            let mut earlier: Vec<(u64, TimelineValue)> = r
                .frame_slots
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    issued.as_ref().is_none_or(|x| x.frame_slot != *i) && !s.is_free(completed)
                })
                .filter_map(|(_, s)| Some((s.issued, s.busy_until?)))
                .collect();
            earlier.sort_by_key(|(at, _)| *at);
            let earlier = earlier.into_iter().map(|(_, v)| v).collect();
            let timeline = r.timeline.clone();
            let returned = timeline.issued();
            Ok(InPlace {
                value: issued.as_ref().map(|x| x.value),
                returned,
                earlier,
                timeline,
                target,
                writers,
                size: frame.size,
                error: issued.map(|x| x.error),
            })
        })
    }

    /// Commits a render of the valid `frame` with `damage` in place of its
    /// own, into `into`'s texels or the target buffer, without a wait for
    /// it: the error word is left to the token, or to the reclaim of its
    /// frame slot. `None` when no tile is damaged. Called inside
    /// [`Self::count_reads_and_waits`].
    pub(crate) fn render_unwaited(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        into: Option<ImageId>,
    ) -> Result<Option<Unwaited>, Error> {
        let (_, issued) = self.render_stages(frame, tile, damage, None, into)?;
        let Some(issued) = issued else {
            return Ok(None);
        };
        if let Some(probe) = &self.probe {
            probe.open(&issued.command_buffer, issued.frame_slot, &issued.counts);
        }
        let frame_slot = &mut self.frame_slots[issued.frame_slot];
        frame_slot.unread = true;
        let generation = frame_slot.generation.clone();
        let at = generation.load(Ordering::Acquire);
        Ok(Some(Unwaited {
            value: issued.value,
            command_buffer: issued.command_buffer,
            frame_slot: issued.frame_slot,
            error: ErrorWords {
                counts: issued.counts,
                generation,
                issued: at,
            },
        }))
    }

    /// The renderer's completed value (design/014, "The public surface"):
    /// the largest value such that every command buffer the renderer
    /// committed with a value up to it has finished; 0 before any.
    /// Values are given at commit, 1, 2, 3 in commit order: to a render
    /// (with the flush it joined), to a flush committed apart, and to a
    /// chunked fill's last command buffer. Polls the command buffers in
    /// flight, oldest first, on this thread; never blocks and counts
    /// nothing.
    ///
    /// A command buffer that ended in error stops it (design/030): the
    /// failure is latched ([`Self::failure`]) and the value returned stays
    /// the last before it. That a value's work has finished does not say
    /// that it was not lost; [`Self::is_lost`] does.
    pub fn completed(&self) -> TimelineValue {
        // Completed, which a failure freezes, answers either way.
        let _ = self.timeline.try_poll();
        self.timeline.completed()
    }

    /// The first command buffer seen ended in error (design/030), by a
    /// call of the renderer or of a token; `None` when there is none.
    /// Never polls, never blocks.
    pub fn failure(&self) -> Option<Failure> {
        self.timeline.failure()
    }

    /// Whether the work of `value` is lost (design/030): it was committed,
    /// and had not been seen complete when a command buffer was seen ended
    /// in error. A value lost stays so. Never polls, never blocks.
    pub fn is_lost(&self, value: TimelineValue) -> bool {
        self.timeline.is_lost(value)
    }

    /// Makes the renderer as new after a failed command buffer
    /// (design/030, section 3); does nothing without one
    /// ([`Self::failure`]). It does not look for one: a command buffer
    /// that ended in error unseen by any call so far leaves it `Ok`, and
    /// the next call that polls or waits reports it.
    ///
    /// Waits until every command buffer in flight has finished, completed
    /// or not, then ends the failure: [`Self::completed`] becomes the last
    /// value issued, and the values above what it was are lost for good
    /// ([`Self::is_lost`]). Every raster, flat path and image is released,
    /// queued fills included, whose ids are unknown from then on; no id or
    /// value is ever given twice. The next render makes a new, zeroed
    /// target buffer. The device, the compiled kernels and the buffers'
    /// capacities stay.
    ///
    /// The caller then makes its images, paths and rasters again (a layer
    /// that keeps ids forgets them all) and draws with the whole surface
    /// damaged. A token whose render was lost, or a render into its target
    /// buffer, gives [`Error::GpuFailed`] for good; any other goes on. When
    /// to stop trying is the caller's to decide.
    ///
    /// Counts no wait and reads nothing the GPU wrote.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] when a command buffer still runs after 2
    /// seconds: nothing is changed, and it may be called again.
    pub fn recover(&mut self) -> Result<(), Error> {
        if self.timeline.check().is_ok() {
            return Ok(());
        }
        self.timeline.reset()?;
        if self.lose_at_recovery {
            self.overwrite_lost();
        }
        self.release_all();
        Ok(())
    }

    /// The recovery's step 3 (design/030, section 3), nothing being in
    /// flight: releases every raster, flat path and image, drops the
    /// target, and drops what a call the failure met left half way: the
    /// queues, the open group and chains, marks that wait for a value, the
    /// unread error words, and overflow words of flat rows, chunked fills
    /// and prepared chains, the timing probe's open entries. The overflow
    /// words must go: `completed` passes the lost values at the reset, so
    /// the next poll would read them as those of work that ran. The staging
    /// sets keep their busy-until, which is complete.
    fn release_all(&mut self) {
        self.rasters.fill(RELEASED);
        self.bounds.clear();
        self.pool.reset();
        self.flat.reset();
        self.chunk_counts.clear();
        self.chain_words = core::array::from_fn(|_| None);
        self.images.reset();
        self.target = None;
        self.queue.clear();
        self.queue_segments.clear();
        self.queue_cell_runs.clear();
        self.group = Group::default();
        self.rebuild_tracker();
        self.staging_uncommitted = None;
        self.flushes.clear();
        self.forget_last_chains();
        self.skip_stats.clear();
        for frame_slot in &mut self.frame_slots {
            frame_slot.reset();
        }
        if let Some(probe) = &self.probe {
            probe.forget_open(|value| self.timeline.is_lost(value));
        }
    }

    /// Hook 2 of design/030 (section 5): writes over the memory a recovery
    /// is to drop, nothing being in flight. See
    /// [`testing::Hooks::lose_at_recovery`].
    fn overwrite_lost(&self) {
        if let Some((_, target, _)) = &self.target {
            overwrite(target, LOST_WORD);
        }
        self.pool.overwrite(LOST_WORD);
        if let Some(arena) = self.flat.arena.buffer_opt() {
            overwrite(arena, LOST_WORD);
        }
        self.images.overwrite(LOST_WORD);
        let passes = self.frame_slots.iter().flat_map(|s| &s.passes);
        for counts in passes.filter_map(|p| p.counts.buffer.as_ref()) {
            write_at(counts, 4 * COUNT_ERROR as usize, &[1u32]);
        }
        let overflow = 4 * crate::msl::RC_OVERFLOW as usize;
        let sets = self.flat.unread.iter().chain(&self.chain_words);
        for unread in sets.flatten() {
            for &at in &unread.offsets {
                write_at(&unread.rc, at + overflow, &[1u32]);
            }
        }
        for rc in self.chunk_counts.iter().flat_map(|(_, counts)| counts) {
            write_at(rc, overflow, &[1u32]);
        }
    }

    /// The value after which `raster` can be read (design/014, "The
    /// public surface"): the later of its ready-at, the value of the
    /// command buffer that wrote it (0 for a raster written from the
    /// CPU), and the pool's layout value, the last command buffer that
    /// grew or compacted the pool, since that moves every held raster's
    /// entries. Both are taken as they stand at the call, so a flush
    /// committed later that grows or compacts the pool makes the answer
    /// larger; a caller asks again after each frame it issues. `None`
    /// while its fill is queued, since no flush has committed it yet; a
    /// render naming it then rasterizes it first. Never polls, never
    /// blocks.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] while a failure is latched (design/030);
    /// [`Error::UnknownRaster`] if `raster` is not held: never issued, or
    /// released.
    pub fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        self.timeline.check()?;
        let header = self.header_of(raster).ok_or(Self::unknown(raster))?;
        Ok(self.pool.ready_at(header))
    }

    /// Returns once [`Self::completed`] is at least `value`: the one
    /// call of these that blocks (design/014, "The public surface").
    /// Returns at once if it already is; else waits for each command
    /// buffer in flight with a value up to `value`, oldest first.
    ///
    /// Each call counts one wait in the thread's [`crate::metal::Tally`],
    /// whether or not it blocked, as a render's own waits are counted.
    /// It enters no [`testing::FrameLog`]: a frame log counts the waits
    /// made inside a render call (`waits_made`, `waits`), so a caller
    /// that waits here between renders sees them there only if it
    /// differences the `Tally` itself.
    ///
    /// # Panics
    ///
    /// If `value` is above the last value issued (it would never
    /// complete), and where [`Self::try_wait_until`] fails.
    pub fn wait_until(&self, value: TimelineValue) {
        self.timeline.or_panic(self.try_wait_until(value));
    }

    /// [`Self::wait_until`], a failed command buffer an error.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] at a command buffer that ended in error, seen
    /// here or before (design/030), whatever `value`.
    ///
    /// # Panics
    ///
    /// If `value` is above the last value issued, with no failure seen
    /// before.
    pub fn try_wait_until(&self, value: TimelineValue) -> Result<(), Error> {
        self.timeline.check()?;
        let issued = self.timeline.issued();
        assert!(
            value <= issued,
            "wait_until({}) is above the last value issued, {}: it would never complete",
            value.get(),
            issued.get()
        );
        self.timeline.try_wait_until(value)?;
        Ok(())
    }

    /// The rasterize stage on the GPU; with `capture`, the pieces after
    /// emit and after the piece sort are read back too.
    ///
    /// # Panics
    ///
    /// At a selection without the sort on the GPU, or if a command buffer
    /// does not complete.
    fn gpu_rasterize(
        &mut self,
        segments: &[Segment],
        rule: u32,
        capture: bool,
    ) -> raster::Rasterized {
        let device = &self.kernels.device;
        let pieces = self.pieces.get_or_insert_with(|| PieceKeys::new(device));
        let sorter = &self
            .sort
            .as_ref()
            .expect("rasterize on the GPU sorts on the GPU")
            .sorter;
        let out = raster::rasterize(
            &self.kernels,
            sorter,
            pieces,
            segments,
            rule,
            self.piece_capacity,
            capture,
        );
        self.last_chunks = out.chunks;
        out
    }

    /// Queues `fill`, validated, under a new id and header slot. When the
    /// fill does not fit the queue's open chain by capacity (design/019's
    /// T1) and the guard holds, the queue is first flushed early, without
    /// the fill, which then opens the new queue. Fails only at a failed
    /// command buffer that flush, or the guard's poll, meets.
    fn queue_fill(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        // The fill's segments are converted straight onto the queue's,
        // measured as they are, and walked there once more.
        let mut first = self.queue_segments.len();
        let (b, cell_runs) = queue_walk_segments(fill, &mut self.queue_segments);
        let capacity = u64::from(self.piece_capacity);
        if b.pieces > capacity {
            // The plan chunks it, out of every chain.
            self.chunked_queued += 1;
        } else if self
            .open
            .add(b.pieces, b.rows, b.columns, capacity, self.piece_max_bits)
            && self.early_guard()?
        {
            // The fill's segments are moved aside, the queue flushed, and
            // they become the new list's first.
            let mut moved = core::mem::take(&mut self.moved_segments);
            moved.clear();
            moved.extend(self.queue_segments.drain(first..));
            self.early_flush()?;
            first = self.queue_segments.len();
            self.queue_segments.extend_from_slice(&moved);
            self.moved_segments = moved;
            self.open
                .add(b.pieces, b.rows, b.columns, capacity, self.piece_max_bits);
        }
        let segments = &self.queue_segments[first..];
        let header = self.pool.assign(b.rows + 1, b.pieces);
        let cell_runs_first = self.queue_cell_runs.len();
        let bound = queue_walk_cell_runs(
            segments,
            &b,
            cell_runs,
            &mut self.bound_rows,
            &mut self.queue_cell_runs,
        );
        let len = segments.len();
        self.set_bound(header, bound);
        let q = QueuedFill {
            header,
            first,
            len,
            rule: rasterize::rule_word(fill.rule),
            pieces: b.pieces,
            cell_runs_first,
            cell_runs_len: self.queue_cell_runs.len() - cell_runs_first,
            row0: b.row0,
            column0: b.column0,
            rows: b.rows,
            columns: b.columns,
        };
        self.queue.push(q);
        self.queued_pieces = self.queued_pieces.saturating_add(b.pieces);
        Ok(self.new_id(header))
    }

    /// A new id for the raster in header slot `header`.
    fn new_id(&mut self, header: u32) -> RasterId {
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        debug_assert_eq!(self.rasters.len(), id.0 as usize);
        self.rasters.push(header);
        id
    }

    /// The header slot of the raster `id` names; `None` when the id was
    /// never issued or its raster was released.
    pub(crate) fn header_of(&self, id: RasterId) -> Option<u32> {
        self.rasters
            .get(id.0 as usize)
            .copied()
            .filter(|&h| h != RELEASED)
    }

    /// Rasterizes `fill`, validated, on the model and writes its raster
    /// into the pool from the CPU, under a new id: the stages below
    /// [`Stages::All`]. Waits for every render and flush first.
    fn add_on_cpu(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let segments = rasterize::segments_of(fill);
        let (raster, _) = rasterize::rasterize(&segments, rasterize::rule_word(fill.rule));
        let (_, _, rows, _) = raster::fill_box(&segments);
        self.wait_all()?;
        self.sync_pool()?;
        let entries = raster.entries.len() as u64;
        let header = self.pool.assign(rows + 1, entries);
        if !self.pool.fits(entries, u64::from(rows) + 1) {
            let command_buffer = self.kernels.command_buffer();
            let mut created = 0;
            self.pool.encode_grow(
                &self.kernels,
                &command_buffer,
                entries,
                u64::from(rows) + 1,
                &mut created,
            );
            self.timeline.commit_and_wait(&command_buffer)?;
            self.pool.waited();
        }
        self.pool.cpu_add(header, &raster);
        self.set_bound(header, RasterBound::of_header(&raster.header));
        Ok(self.new_id(header))
    }

    /// Records header slot `header`'s bound.
    fn set_bound(&mut self, header: u32, bound: RasterBound) {
        let at = header as usize;
        if self.bounds.len() <= at {
            self.bounds.resize(at + 1, RasterBound::default());
        }
        self.bounds[at] = bound;
    }

    /// Rasterizes the queue (design/007, "Rasterize: deferred, batched,
    /// written into the pool"), and first compacts the pool if a release
    /// asked for it; nothing when there is neither. Commits without
    /// waiting, in the order the work runs: first each fill over the piece
    /// capacity, in queue order, in command buffers of its own (one, more
    /// if its merged partial sums reach the merge's capacity); then every
    /// chain in one command buffer, the flush's own, or with `into`, a
    /// render's command buffer not yet committed, the render's, which the
    /// caller commits after. The compaction and the pool's growth go
    /// before all of it: into the first chunked fill's first command
    /// buffer, else into the chains' command buffer. So the sorts execute
    /// in the order they are encoded, as the sorter requires. Returns the
    /// flush's own log (its command buffers being those it committed
    /// itself).
    ///
    /// It is not early, so it closes design/019's group: it compacts only
    /// when the group made no early flush (else a due compaction stays due
    /// for the next group), and records the group's log, the sum of its
    /// early flushes' and its own ([`Self::flush_log`]); with nothing to
    /// flush it records the group's alone when the group made an early
    /// flush, and nothing otherwise.
    ///
    /// The queue is cut, in order, into chains ([`plan_flush`]): a chain
    /// ends before the fill whose piece bound would take the chain's sum
    /// past the piece capacity, or whose bound would take the key's widths
    /// past `BATCH_PIECE_MAX_BITS` (or the forced limit). A fill whose own
    /// bound exceeds the capacity is left out of the chains and
    /// rasterized in chunks before them.
    ///
    /// The chains' tables are written into a staging set
    /// ([`choose_staging_set`]): the first by index whose busy-until is
    /// complete, else the older after one wait until its busy-until,
    /// whose blocking is recorded in `flush_set_waits`. A flush without
    /// chains writes no staging set and waits for none.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] while a failure is latched, and if a poll or a
    /// wait of it sees a command buffer that did not complete. The queue
    /// and the group are then as the flush left them, and command buffers
    /// of it may have been committed.
    ///
    /// # Panics
    ///
    /// At a selection without the sort on the GPU with fills queued.
    pub(crate) fn flush_queue(
        &mut self,
        into: Option<&CommandBuffer>,
    ) -> Result<Option<FlushLog>, Error> {
        self.timeline.check()?;
        let group = core::mem::take(&mut self.group);
        let own = self.flush_queue_as(into, None, group.made == 0)?;
        let closed = |log: FlushLog| FlushLog {
            early: group.made,
            early_deferred: group.deferrals,
            ..group.log.plus(&log)
        };
        match own {
            Some(log) => self.flush_log = closed(log),
            None if group.made > 0 => self.flush_log = closed(FlushLog::default()),
            None => {}
        }
        Ok(own)
    }

    /// design/019's early flush at a T1 or a T2 whose guard held
    /// ([`Self::early_guard`]): the whole queue in a command buffer of its
    /// own, not waited for, its chains' tables in early set k (k the early
    /// flushes the group made before it), the due compaction encoded only
    /// when k is 0. Adds its log to the group's.
    fn early_flush(&mut self) -> Result<(), Error> {
        let k = self.group.made as usize;
        let log = self
            .flush_queue_as(None, Some(k), k == 0)?
            .expect("internal error: an early flush with nothing queued");
        self.group.made += 1;
        self.group.log = self.group.log.plus(&log);
        Ok(())
    }

    /// Whether a T1 or a T2 makes an early flush: early flushes are on and the
    /// guard of design/019 section 2 holds, after one poll and never a
    /// wait. The group has not deferred, k (the early flushes it made) is
    /// below [`EARLY_SETS`], early set k is neither held nor busy past
    /// completed, no fill over the piece capacity is queued, and for k = 0
    /// a due compaction would wait for nothing: neither for its settling
    /// nor for its table. When early flushes are on and the guard fails,
    /// the trigger is deferred and the group makes no further early flush.
    fn early_guard(&mut self) -> Result<bool, Error> {
        let on = self.early_set.unwrap_or(
            self.piece_capacity == PIECE_CAPACITY && self.piece_max_bits == BATCH_PIECE_MAX_BITS,
        );
        if !on {
            return Ok(false);
        }
        let k = self.group.made as usize;
        let made = !self.group.deferred
            && k < EARLY_SETS
            && !self.early_held[k]
            && self.chunked_queued == 0
            && {
                let completed = self.poll_flushes()?;
                let waits = |v: Option<TimelineValue>| v.is_some_and(|v| v > completed);
                !waits(self.staging_busy_until[STAGING_SETS + k])
                    && !(k == 0
                        && self.pool.compact_pending
                        && (waits(self.pool.settle_value()) || waits(self.pool.table_busy_until())))
            };
        if !made {
            self.group.deferred = true;
            self.group.deferrals += 1;
        }
        Ok(made)
    }

    /// design/019's T2, at the end of a batch call (`rasterize_all`,
    /// `rasterize_placed_all`, `rasterize_checked_all`) once its last fill
    /// is queued, never on its error path: when the queue's bound is at
    /// least the tail floor and the guard holds, the queue is flushed
    /// early. The bound is the whole queue's: the piece bounds of every
    /// fill queued and not yet flushed, in both queues, earlier calls'
    /// included (`queued_pieces`). An empty queue makes no T2,
    /// whatever the floor; a floor of `u32::MAX` none.
    fn tail_trigger(&mut self) -> Result<(), Error> {
        let empty = self.queue.is_empty() && self.flat.queue.is_empty();
        if !empty
            && self.tail_floor != u32::MAX
            && self.queued_pieces >= u64::from(self.tail_floor)
            && self.early_guard()?
        {
            self.early_flush()?;
        }
        Ok(())
    }

    /// Rebuilds the open chains, the count of queued chunked fills and
    /// the queued pieces' sum from the queues (after a drop, or a change of the capacity or key width).
    fn rebuild_tracker(&mut self) {
        let capacity = u64::from(self.piece_capacity);
        let bits = self.piece_max_bits;
        self.open = OpenChain::default();
        self.open_flat = OpenChain::default();
        self.chunked_queued = 0;
        self.queued_pieces = 0;
        for q in &self.queue {
            self.queued_pieces = self.queued_pieces.saturating_add(q.pieces);
            if q.pieces > capacity {
                self.chunked_queued += 1;
            } else {
                self.open.add(q.pieces, q.rows, q.columns, capacity, bits);
            }
        }
        for f in &self.flat.queue {
            let b = &f.bounds;
            self.queued_pieces = self.queued_pieces.saturating_add(b.pieces);
            self.open_flat
                .add(b.pieces, b.rows, b.columns, capacity, bits);
        }
    }

    /// [`Self::flush_queue`]'s work: with `early`, Some(k), an early
    /// flush into early set k; else a flush that is not early, into a
    /// staging set [`choose_staging_set`] takes. A due compaction is
    /// settled and encoded only when `may_compact`; without it a flush
    /// with nothing queued does nothing.
    fn flush_queue_as(
        &mut self,
        into: Option<&CommandBuffer>,
        early: Option<usize>,
        may_compact: bool,
    ) -> Result<Option<FlushLog>, Error> {
        let compaction_due = may_compact && self.pool.compact_pending;
        if self.queue.is_empty() && self.flat.queue.is_empty() && !compaction_due {
            return Ok(None);
        }
        let mut flush_slice = span!("flush");
        // design/019: under a probe, the call's wall time for the entry of
        // a flush committed in a command buffer of its own.
        let started = self.probe.is_some().then(std::time::Instant::now);
        let call = crate::metal::tally();
        if compaction_due {
            let blocked = {
                scope!("settle");
                self.settle_for_compaction()?
            };
            if into.is_some() {
                self.frame_log.waits += blocked;
            }
        }
        // design/017: the arena is compacted on the CPU before the flush
        // writes its tables, then each queued flat fill's base is its
        // path's as moved. Only a compaction moves a path, and only here,
        // so without one each fill keeps the base `place_flat` read.
        if self.flat.arena.book.needs_compaction() {
            self.flat.arena.compact(&self.kernels.device);
            for (f, q) in self.flat.queue.iter_mut().zip(&self.flat.queued) {
                f.arena_base = self
                    .flat
                    .arena
                    .book
                    .record_mut(q.id)
                    .expect("internal error: a queued flat fill's path is kept")
                    .base;
            }
        }
        let plan_slice = span!("plan");
        let mut plan = plan_flush(
            &self.queue,
            u64::from(self.piece_capacity),
            self.piece_max_bits,
        );
        plan_flat(
            &mut plan,
            &self.flat.queue,
            u64::from(self.piece_capacity),
            self.piece_max_bits,
        );
        drop(plan_slice);
        let chained = !plan.chains.is_empty() || !plan.flat.is_empty();
        // The chains' tables are written below into the set taken here,
        // which no uncompleted command buffer reads. A flush without
        // chains writes nothing: it reserves set 0 (as every flush does,
        // so that the buffers made stay those of one set) and neither
        // waits nor writes, whether or not set 0 is busy.
        // An early flush writes its own early set, which the guard found
        // free: no wait (I9, I10).
        let (set, blocked) = match early {
            Some(k) => (STAGING_SETS + k, 0),
            None if chained => self.take_staging_set()?,
            None => (0, 0),
        };
        self.flush_set_waits = blocked;
        assert!(
            !chained || self.staging_busy_until[set].is_none_or(|b| b <= self.timeline.completed()),
            "internal error: I2: staging set {set} written at completed {:?}, busy until {:?}",
            self.timeline.completed(),
            self.staging_busy_until[set]
        );
        if chained {
            // The set's last chains are complete, and their counts rows are
            // about to be written over. This set's alone: which others are
            // complete depends on the GPU's speed, and the logs count the
            // bytes read.
            self.read_chain_words(set..set + 1, self.timeline.completed());
        }
        let mut log = FlushLog {
            fills: (self.queue.len() + self.flat.queue.len()) as u32,
            flat_fills: self.flat.queue.len() as u32,
            ..FlushLog::default()
        };
        let mut created = 0u32;
        let tables = self.staging[set].reserve(&self.kernels.device, &plan.ends, &mut created);
        let mut tables_slice = span!("write_tables");
        self.flush_uploaded = self.write_tables(&plan, &tables, set);
        let (flat, flat_rows_table, flat_bytes) =
            self.write_flat_tables(&plan, &tables, set, &mut created);
        self.flush_uploaded += flat_bytes;
        tables_slice.arg("bytes", self.flush_uploaded);
        drop(tables_slice);
        // The chains are encoded below into the command buffer whose value
        // becomes the set's busy-until (`on_commit`); the chunked fills'
        // command buffers, committed before it, do not read the set.
        if chained {
            self.staging_uncommitted = Some(set);
        }
        let start = crate::metal::tally();
        let own = self.encode_and_commit(
            into,
            &plan,
            &tables,
            (&flat, flat_rows_table.as_deref()),
            &mut log,
            &mut created,
            compaction_due,
        )?;
        log.compute_passes = crate::metal::tally().since(start).encoders as u32;
        log.buffers_created = created;
        let clear_slice = span!("clear");
        self.queue.clear();
        self.open = OpenChain::default();
        self.open_flat = OpenChain::default();
        self.queued_pieces = 0;
        self.chunked_queued = 0;
        // The flushed flat fills no longer name their paths.
        for q in &self.flat.queued {
            if let Some(r) = self.flat.arena.book.record_mut(q.id) {
                r.queued -= 1;
            }
        }
        self.flat.queue.clear();
        self.flat.queued.clear();
        // The queue's lists become the last flush's; the last flush's,
        // emptied, the queue's: no allocation in the steady state.
        core::mem::swap(&mut self.queue_segments, &mut self.last_segments);
        core::mem::swap(&mut self.queue_cell_runs, &mut self.last_cell_runs);
        self.queue_segments.clear();
        self.queue_cell_runs.clear();
        drop(clear_slice);
        log.bytes_read_back = crate::metal::tally().since(call).bytes_read;
        if let (Some(probe), Some(started), Some((command_buffer, value, committed))) =
            (&self.probe, started, own)
        {
            probe.record_flush(
                command_buffer,
                value,
                early.is_some(),
                started.elapsed().as_secs_f64(),
                committed,
            );
        }
        flush_slice.arg("fills", log.fills);
        flush_slice.arg("chains", log.chains);
        flush_slice.arg("early", u32::from(early.is_some()));
        flush_slice.arg("items", log.items);
        Ok(Some(log))
    }

    /// Takes a staging set for a flush's chains ([`choose_staging_set`]):
    /// polls, takes the first set by index whose busy-until is complete,
    /// else waits until the older set's busy-until (one wait, counted in
    /// the thread's [`crate::metal::Tally`]) and takes it. Returns the set
    /// and the waits that blocked (0 or 1).
    fn take_staging_set(&mut self) -> Result<(usize, u32), Error> {
        let completed = self.poll_flushes()?;
        let busy: &[Option<TimelineValue>; STAGING_SETS] = self.staging_busy_until[..STAGING_SETS]
            .try_into()
            .expect("the first sets are the flushes' that are not early");
        match choose_staging_set(busy, completed) {
            StagingChoice::Free(set) => Ok((set, 0)),
            StagingChoice::WaitFor(set, value) => {
                let blocked = u32::from(self.timeline.try_wait_until(value)?);
                self.poll_flushes()?;
                Ok((set, blocked))
            }
        }
    }

    /// Writes `plan`'s chains' tables into the staging buffers `tables`,
    /// each chain's at its offsets, and records the chained fills for
    /// [`Self::last_largest_walk`] and the counts rows as staging set
    /// `set`'s unread words; returns the bytes written.
    ///
    /// # Panics
    ///
    /// If there are chains and the set holds committed words of prepared
    /// chains that no read has seen.
    fn write_tables(
        &mut self,
        plan: &FlushPlan,
        tables: &Tables<Retained<Buffer>>,
        set: usize,
    ) -> u64 {
        self.last_chained.clear();
        let mut uploaded = 0u64;
        for chain in &plan.chains {
            let at = chain.at;
            let mut segments_table = MappedMut::of(&tables.segments);
            let mut fill_of_table = MappedMut::of(&tables.fill_of);
            let mut cell_runs_table = MappedMut::of(&tables.cell_runs);
            let mut fills_table = MappedMut::of(&tables.fills);
            // The chain's segments, cell runs and row words before the fill.
            let (mut s, mut runs, mut row_base) = (0usize, 0usize, 0u32);
            for (local, &n) in plan.chained[chain.fills.clone()].iter().enumerate() {
                let q = &self.queue[n];
                let segments = &self.queue_segments[q.first..q.first + q.len];
                segments_table.write(at.segments + size_of::<Segment>() * s, segments);
                fill_of_table.write_each(at.fill_of + 4 * s, q.len, |_| local as u32);
                // The fill's cell runs, renumbered to the chain's segments.
                let base = s as u32;
                let fill_runs =
                    &self.queue_cell_runs[q.cell_runs_first..q.cell_runs_first + q.cell_runs_len];
                cell_runs_table.write_each(
                    at.cell_runs + size_of::<BatchItem>() * runs,
                    fill_runs.len(),
                    |k| BatchItem {
                        segment: base + fill_runs[k].segment,
                        first: fill_runs[k].first,
                    },
                );
                self.last_chained
                    .push((q.first, q.cell_runs_first, q.cell_runs_len));
                let fill = BatchFill {
                    row0: q.row0,
                    column0: q.column0,
                    rows: q.rows,
                    columns: q.columns,
                    row_base,
                    header: q.header,
                    rule: q.rule,
                    reserved0: 0,
                };
                fills_table.write(at.fills + size_of::<BatchFill>() * local, &[fill]);
                s += q.len;
                runs += q.cell_runs_len;
                row_base += q.rows + 1;
            }
            debug_assert_eq!(
                (s, runs, row_base),
                (chain.segments, chain.cell_runs, chain.row_words)
            );
            let mut rc = [0u32; raster::RC_WORDS];
            rc[raster::RC_ITEMS as usize] = chain.cell_runs as u32;
            write_at(&tables.rc, at.rc, &rc);
            uploaded += chain.sizes().total() as u64;
        }
        if !plan.chains.is_empty() {
            assert!(
                self.chain_words[set]
                    .as_ref()
                    .is_none_or(|u| u.value.is_none()),
                "internal error: staging set {set}'s counts rows rewritten unread"
            );
            self.chain_words[set] = Some(UnreadWords {
                rc: tables.rc.clone(),
                offsets: plan.chains.iter().map(|c| c.at.rc).collect(),
                value: None,
            });
        }
        uploaded
    }

    /// Writes `plan`'s flat chains' tables into staging set `set`
    /// (design/017, "CPU-written tables"): the transform table's rows
    /// ([`flat_rows`], under the forced reserve) into the set's flat rows
    /// buffer, grown as needed (each new buffer counted in `created`), and
    /// per flat chain, into the buffers `tables`, its `BatchFill`s (its
    /// fills' corner boxes and header slots) and its counts row, zero but
    /// for `RC_FLAT_LEN`, its segments. Records the counts rows as the
    /// set's unread words. Returns the layout, the rows buffer (none
    /// without a flat chain) and the bytes written.
    ///
    /// # Panics
    ///
    /// If a row's path lies past the arena's used words, or the set holds
    /// committed words no read has seen.
    fn write_flat_tables(
        &mut self,
        plan: &FlushPlan,
        tables: &Tables<Retained<Buffer>>,
        set: usize,
        created: &mut u32,
    ) -> (FlatLayout, Option<Retained<Buffer>>, u64) {
        if plan.flat.is_empty() {
            return (FlatLayout::default(), None, 0);
        }
        let arena_words = self.flat.arena.book.log().end;
        let lens: Vec<usize> = plan.flat.iter().map(|(c, _)| c.fills.len()).collect();
        let rows = self.flat.queue.iter().filter(|f| f.segments > 0).count();
        let rows_table = self.flat.rows[set].reserve(
            &self.kernels.device,
            size_of::<FlatRow>() * rows.max(1),
            created,
        );
        let mut rows_out = MappedMut::of(&rows_table);
        let layout = flat_rows(&self.flat.queue, &lens, self.flat.reserve, |r, row| {
            assert!(
                u64::from(row.ends_base) + u64::from(row.subpaths) <= arena_words
                    && row.ends_base == row.arena_base + 2 * row.segments,
                "internal error: a flat row's path past the arena's {arena_words} words"
            );
            rows_out.write(size_of::<FlatRow>() * r as usize, &[row]);
        });
        let mut bytes = (size_of::<FlatRow>() * layout.rows as usize) as u64;
        let mut offsets = Vec::with_capacity(plan.flat.len());
        for ((chain, at), laid) in plan.flat.iter().zip(&layout.chains) {
            let mut fills_table = MappedMut::of(&tables.fills);
            let mut row_base = 0u32;
            for (local, n) in chain.fills.clone().enumerate() {
                let b = self.flat.queue[n].bounds;
                let fill = BatchFill {
                    row0: b.row0,
                    column0: b.column0,
                    rows: b.rows,
                    columns: b.columns,
                    row_base,
                    header: self.flat.queued[n].header,
                    rule: self.flat.queue[n].rule,
                    reserved0: 0,
                };
                fills_table.write(at.fills + size_of::<BatchFill>() * local, &[fill]);
                row_base += b.rows + 1;
            }
            debug_assert_eq!(row_base, chain.row_words);
            let mut rc = [0u32; raster::RC_WORDS];
            rc[crate::msl::RC_FLAT_LEN as usize] = laid.segments;
            write_at(&tables.rc, at.rc, &rc);
            offsets.push(at.rc);
            bytes += (size_of::<BatchFill>() * chain.fills.len() + 4 * raster::RC_WORDS) as u64;
        }
        assert!(
            self.flat.unread[set]
                .as_ref()
                .is_none_or(|u| u.value.is_none()),
            "internal error: staging set {set}'s flat counts rows rewritten unread"
        );
        self.flat.unread[set] = Some(UnreadWords {
            rc: tables.rc.clone(),
            offsets,
            value: None,
        });
        (layout, Some(rows_table), bytes)
    }

    /// Encodes `plan`'s work and commits it, in the order
    /// [`Self::flush_queue`] gives: the compaction and growth, the
    /// chunked fills, then the chains from the staging buffers `tables`.
    /// Counts what it encodes and commits in `log`, and the buffers it
    /// makes in `created`. With `compaction_due` (a compaction was due
    /// when the flush began), its own command buffer is committed with a
    /// value even when the settling cancelled the compaction and nothing
    /// else was encoded (design/014, "A cancelled compaction").
    ///
    /// Under a probe, returns the command buffer of the flush's own that
    /// holds its chains (or its compaction and growth alone), its value
    /// and the instant its commit returned (design/019's [`FlushTimes`]);
    /// `None` without a probe, with `into`, or when no such command
    /// buffer was committed (a chunked fill's are not). Fails only at a
    /// chunked fill's command buffer waited for that did not complete.
    ///
    /// [`FlushTimes`]: testing::FlushTimes
    #[expect(
        clippy::too_many_arguments,
        reason = "the flush's plan, tables, flat layout, log and counts"
    )]
    fn encode_and_commit(
        &mut self,
        into: Option<&CommandBuffer>,
        plan: &FlushPlan,
        tables: &Tables<Retained<Buffer>>,
        flat: (&FlatLayout, Option<&Buffer>),
        log: &mut FlushLog,
        created: &mut u32,
        compaction_due: bool,
    ) -> Result<Option<(Retained<CommandBuffer>, TimelineValue, std::time::Instant)>, Error> {
        let encode_slice = span!("encode");
        // `own` is the flush's own command buffer. The compaction and
        // growth go into it when a fill is chunked (it becomes that
        // fill's first command buffer), else where the chains go.
        let own = self.kernels.command_buffer();
        let pre: &CommandBuffer = match into {
            Some(into) if plan.chunked.is_empty() => into,
            _ => &own,
        };
        let mut encoded = compaction_due;
        if compaction_due && self.pool.compact_pending {
            let completed = self.timeline.completed();
            self.pool
                .encode_compact(&self.kernels, pre, created, completed);
            encoded = true;
        }
        let row_words: u64 = self
            .queue
            .iter()
            .map(|q| u64::from(q.rows) + 1)
            .chain(self.flat.queue.iter().map(|f| u64::from(f.bounds.rows) + 1))
            .sum();
        let entries: u64 = plan
            .chains
            .iter()
            .map(|c| c.pieces)
            .chain(plan.chunked.iter().map(|&(_, bound)| bound))
            .chain(flat.0.chains.iter().map(|c| c.piece_bound))
            .sum();
        encoded |= self
            .pool
            .encode_grow(&self.kernels, pre, entries, row_words, created);

        // Only fills need the sorter: a compaction alone runs at every
        // selection.
        let sort = self.sort.as_ref().map(|s| &s.sorter);
        let sorter = || sort.expect("rasterize on the GPU sorts on the GPU");
        let device = &*self.kernels.device;
        let keys = self.pieces.get_or_insert_with(|| PieceKeys::new(device));

        // The chunked fills, committed in queue order, the first in `own`
        // after the compaction and growth. They are encoded before the
        // chains so that every sort executes in the order it was encoded.
        let mut own = Some(own);
        for &(n, bound) in &plan.chunked {
            let q = &self.queue[n];
            self.pool.set_entry_bound(q.header, bound);
            let segments = &self.queue_segments[q.first..q.first + q.len];
            let into = raster::IntoPool {
                pool: self.pool.target(),
                header: q.header,
                first: own.take(),
                timeline: &self.timeline,
            };
            let placed = raster::rasterize_into_pool(
                &self.kernels,
                sorter(),
                keys,
                segments,
                q.rule,
                self.piece_capacity,
                into,
            )?;
            log.command_buffers += placed.command_buffers;
            self.last_chunks = placed.chunks;
            log.chunked_fills += 1;
            self.pool.flushed(&[q.header], bound, u64::from(q.rows) + 1);
            // Committed by `rasterize_into_pool`, the fill's last command
            // buffer gets its value now; nothing is committed in between.
            // (As `Self::committed`, but for the staging set, whose chains
            // are not encoded yet.)
            let last = placed.last.expect("a raster placed in the pool");
            let value = self.timeline.commit(last);
            self.pool.committed(value);
            self.flushes.push(value);
            self.chunk_counts.push((value, placed.counts));
        }
        // The chains go into `into` when given. Else into `own` if no
        // chunked fill took it (it may hold the compaction and growth),
        // or into a new command buffer if there are chains.
        let chain_own = match (into, own) {
            (None, Some(own)) => Some(own),
            (None, None) if !plan.chains.is_empty() || !plan.flat.is_empty() => {
                Some(self.kernels.command_buffer())
            }
            _ => None,
        };
        let chain_cb: Option<&CommandBuffer> = into.or(chain_own.as_deref());
        for chain in &plan.chains {
            scope!("chain", fills = chain.fill_count());
            let chain_cb = chain_cb.expect("a command buffer for the chains");
            let at = chain.at;
            let input = ChainInput {
                segments: (&tables.segments, at.segments),
                fill_of: (&tables.fill_of, at.fill_of),
                cell_runs: (&tables.cell_runs, at.cell_runs),
                fills: (&tables.fills, at.fills),
                rc: (&tables.rc, at.rc),
                cell_run_count: chain.cell_runs,
                fill_count: chain.fill_count(),
                row_words: chain.row_words,
                key: chain.key(),
                pieces_bound: chain.pieces.min(u64::from(self.chain_reserve)) as usize,
            };
            log.items += chain.cell_runs as u32;
            log.dispatches += encode_emit(
                &self.kernels,
                chain_cb,
                &mut self.chain,
                keys,
                &input,
                created,
            );
            let reduced = encode_sort_reduce(
                &self.kernels,
                sorter(),
                chain_cb,
                &mut self.chain,
                keys,
                &input,
                &self.pool.target(),
            );
            log.dispatches += reduced.dispatches;
            if let Some(passes) = reduced.sort_passes {
                log.sorts += 1;
                log.sort_passes += passes;
            }
            log.chains += 1;
            self.last_chunks = 1;
        }
        let flushed: Vec<u32> = plan.chained.iter().map(|&n| self.queue[n].header).collect();
        let chain_rows: u64 = plan
            .chained
            .iter()
            .map(|&n| u64::from(self.queue[n].rows) + 1)
            .sum();
        let chain_pieces: u64 = plan.chains.iter().map(|c| c.pieces).sum();
        self.pool.flushed(&flushed, chain_pieces, chain_rows);
        if let (false, (layout, Some(rows))) = (plan.flat.is_empty(), flat) {
            let chain_cb = chain_cb.expect("a command buffer for the chains");
            self.encode_flat_chains(chain_cb, plan, tables, (layout, rows), log, created);
        }
        drop(encode_slice);
        if let Some(own) = chain_own
            && (encoded || !plan.chains.is_empty() || !plan.flat.is_empty())
        {
            let mut submit_slice = span!("submit");
            own.commit();
            let committed = self.probe.is_some().then(std::time::Instant::now);
            let kept = committed.map(|_| own.clone());
            log.command_buffers += 1;
            let value = self.committed(own);
            submit_slice.arg("value", value.get());
            drop(submit_slice);
            self.flushes.push(value);
            return Ok(kept.zip(committed).map(|(cb, at)| (cb, value, at)));
        }
        Ok(None)
    }

    /// Encodes the flush's flat chains into `command_buffer` (design/017,
    /// "The per-frame work"): in the first flat chain's emit pass the
    /// transform, one thread per dense segment; per flat chain, in its emit
    /// pass before `batch_init`, the scan over its item counts and
    /// `flat_expand`; then its twenty dispatches and its sort as a prepared
    /// chain's, its segments, fill indices and items from the GPU-private
    /// buffers at its bases, its `BatchFill`s and counts row from the
    /// staging set. Marks the flat fills' slots flushed. Every size, offset
    /// and count given to a kernel is checked against its buffer's length
    /// first. Counts what it encodes in `log`, the buffers it makes in
    /// `created`.
    ///
    /// # Panics
    ///
    /// If a check fails (an internal error), or without the sort on the
    /// GPU.
    fn encode_flat_chains(
        &mut self,
        command_buffer: &CommandBuffer,
        plan: &FlushPlan,
        tables: &Tables<Retained<Buffer>>,
        (flat, rows_table): (&FlatLayout, &Buffer),
        log: &mut FlushLog,
        created: &mut u32,
    ) {
        /// A table of `bytes` bytes from byte `at` lies in `buffer`.
        fn holds(buffer: &Buffer, at: usize, bytes: usize, what: &str) {
            assert!(
                at.checked_add(bytes)
                    .is_some_and(|end| end <= buffer.length()),
                "internal error: {what}: bytes {at}..+{bytes} of a buffer of {}",
                buffer.length()
            );
        }
        let k = &self.kernels;
        let device = &*k.device;
        let sorter = &self
            .sort
            .as_ref()
            .expect("rasterize on the GPU sorts on the GPU")
            .sorter;
        let keys = self.pieces.get_or_insert_with(|| PieceKeys::new(device));
        let fs = &mut self.flat.scratch;
        let slots = flat.slots as usize;
        let longest = flat
            .chains
            .iter()
            .map(|c| c.segments as usize)
            .max()
            .unwrap_or(0);
        let blocks = longest.div_ceil(crate::msl::RASTER_SCAN_BLOCK).max(1);
        let segments = fs
            .segments
            .reserve(device, size_of::<Segment>() * slots.max(1), created);
        let fill_index = fs.fill_index.reserve(device, 4 * slots.max(1), created);
        let item_count = fs.item_count.reserve(device, 4 * slots.max(1), created);
        let items = fs.items.reserve(
            device,
            size_of::<BatchItem>() * (flat.items as usize).max(1),
            created,
        );
        let positions = fs.positions.reserve(device, 4 * longest.max(1), created);
        let sums = fs.sums.reserve(device, 4 * blocks, created);
        // The arena, or before any path with points, a stand-in no thread
        // reads: with no segment every transform thread returns first.
        let arena_words = self.flat.arena.book.log().end;
        let arena = match self.flat.arena.buffer_opt() {
            Some(b) => b,
            None => {
                assert_eq!(flat.segments, 0, "internal error: segments with no arena");
                rows_table
            }
        };
        let params = crate::msl::FlatTransformParams {
            segments: flat.segments,
            rows: flat.rows,
            arena_words: u32::try_from(arena_words).expect("an arena within 2^32 words"),
            slots: flat.slots,
        };
        // The transform's reads and writes: the rows, the arena's used
        // words, and each output buffer's slots (every count at least 1,
        // as the kernel's clamps take it).
        holds(
            rows_table,
            0,
            size_of::<FlatRow>() * (flat.rows as usize).max(1),
            "the transform table",
        );
        holds(arena, 0, 4 * (arena_words as usize).max(1), "the arena");
        holds(
            &segments,
            0,
            size_of::<Segment>() * slots.max(1),
            "the flat segments",
        );
        holds(&fill_index, 0, 4 * slots.max(1), "the flat fill indices");
        holds(&item_count, 0, 4 * slots.max(1), "the flat item counts");
        assert!(
            flat.segments <= flat.slots,
            "internal error: {} flat segments in {} slots",
            flat.segments,
            flat.slots
        );
        let mut headers = Vec::with_capacity(self.flat.queued.len());
        for (c, ((chain, at), laid)) in plan.flat.iter().zip(&flat.chains).enumerate() {
            scope!("chain", fills = chain.fill_count());
            let n = laid.segments as usize;
            let base = laid.segment_base as usize;
            let bound = laid.piece_bound as usize;
            // The chain's regions of the flush's buffers, its counts row and
            // `BatchFill`s, the scan's positions and sums, and its items.
            assert!(
                base.is_multiple_of(crate::model::flat::FLAT_SEGMENT_ALIGN as usize)
                    && laid
                        .item_base
                        .is_multiple_of(crate::model::flat::FLAT_ITEM_ALIGN),
                "internal error: a flat chain's bases unaligned"
            );
            holds(
                &segments,
                size_of::<Segment>() * base,
                size_of::<Segment>() * n,
                "a flat chain's segments",
            );
            holds(&fill_index, 4 * base, 4 * n, "a flat chain's fill indices");
            holds(&item_count, 4 * base, 4 * n, "a flat chain's item counts");
            holds(&positions, 0, 4 * n, "a flat chain's positions");
            holds(
                &sums,
                0,
                4 * n.div_ceil(crate::msl::RASTER_SCAN_BLOCK).max(1),
                "a flat chain's block sums",
            );
            holds(
                &items,
                size_of::<BatchItem>() * laid.item_base as usize,
                size_of::<BatchItem>() * laid.item_bound as usize,
                "a flat chain's items",
            );
            holds(
                &tables.rc,
                at.rc,
                4 * raster::RC_WORDS,
                "a flat chain's counts row",
            );
            holds(
                &tables.fills,
                at.fills,
                size_of::<BatchFill>() * chain.fills.len(),
                "a flat chain's fills",
            );
            let input = ChainInput {
                segments: (&segments, size_of::<Segment>() * base),
                fill_of: (&fill_index, 4 * base),
                cell_runs: (&items, size_of::<BatchItem>() * laid.item_base as usize),
                fills: (&tables.fills, at.fills),
                rc: (&tables.rc, at.rc),
                cell_run_count: laid.item_bound as usize,
                fill_count: chain.fill_count(),
                row_words: chain.row_words,
                key: chain.key(),
                pieces_bound: bound,
            };
            *created += keys.reserve(device, bound);
            holds(&keys.a, 0, 8 * bound.max(1), "the piece keys A");
            holds(&keys.b, 0, 8 * bound.max(1), "the piece keys B");
            let item_buffers = ItemBuffers {
                item_count: &item_count,
                positions: &positions,
                sums: &sums,
                items: &items,
            };
            log.dispatches += encode_emit_after(
                k,
                command_buffer,
                &mut self.chain,
                keys,
                &input,
                created,
                |encoder| {
                    if c == 0 {
                        encode_flat_transform(
                            k,
                            encoder,
                            rows_table,
                            arena,
                            params,
                            &segments,
                            &fill_index,
                            &item_count,
                        );
                    }
                    encode_flat_items(k, encoder, laid, Arg::At(&tables.rc, at.rc), &item_buffers);
                },
            );
            log.dispatches += FLAT_ITEM_DISPATCHES + u32::from(c == 0);
            let reduced = encode_sort_reduce(
                k,
                sorter,
                command_buffer,
                &mut self.chain,
                keys,
                &input,
                &self.pool.target(),
            );
            log.dispatches += reduced.dispatches;
            if let Some(passes) = reduced.sort_passes {
                log.sorts += 1;
                log.sort_passes += passes;
            }
            log.chains += 1;
            log.flat_chains += 1;
            self.last_chunks = 1;
            headers.extend(chain.fills.clone().map(|n| self.flat.queued[n].header));
        }
        let entries: u64 = flat.chains.iter().map(|c| c.piece_bound).sum();
        let row_words: u64 = plan.flat.iter().map(|(c, _)| u64::from(c.row_words)).sum();
        self.pool.flushed(&headers, entries, row_words);
    }

    /// The most pieces any one cell run of the last flush's chains walks:
    /// [`FlushLog::largest_walk`], computed on the CPU only when asked.
    pub(crate) fn last_largest_walk(&self) -> u32 {
        self.last_chained
            .iter()
            .flat_map(|&(first, runs_first, runs_len)| {
                self.last_cell_runs[runs_first..runs_first + runs_len]
                    .iter()
                    .map(move |r| (first, r))
            })
            .map(|(first, r)| {
                rasterize::count_item_pieces(
                    &self.last_segments[first + r.segment as usize],
                    r.first,
                    ITEM_CELLS,
                )
            })
            .max()
            .unwrap_or(0)
    }

    /// Forgets the last flush's chains: [`Self::last_largest_walk`] is 0.
    pub(crate) fn forget_last_chains(&mut self) {
        self.last_chained.clear();
    }

    /// Gives `command_buffer`, just committed, the timeline's next value,
    /// and gives that value to what was encoded into it: the pool's
    /// ready-at, layout value, table's busy-until and last writer
    /// ([`GpuPool::committed`]), and the busy-until of the staging set
    /// whose chains are in it, if any. Returns the value.
    fn committed(&mut self, command_buffer: Retained<CommandBuffer>) -> TimelineValue {
        let value = self.timeline.commit(command_buffer);
        self.on_commit(value);
        value
    }

    /// Gives `value`, just committed, to what was encoded into its
    /// command buffer (see [`Self::committed`]).
    fn on_commit(&mut self, value: TimelineValue) {
        self.pool.committed(value);
        if let Some(set) = self.staging_uncommitted.take() {
            self.staging_busy_until[set] = Some(value);
            for unread in [&mut self.flat.unread[set], &mut self.chain_words[set]] {
                if let Some(u) = unread
                    && u.value.is_none()
                {
                    u.value = Some(value);
                }
            }
        }
    }

    /// design/017 "Reporting": reads each staging set whose flat counts
    /// rows are unread and whose value is at most `completed` (shared and
    /// complete: no wait), adds one per non-zero `RC_OVERFLOW` word to the
    /// overflow count and forgets the rows; the same for each fill
    /// rasterized in chunks, a word per chunk. Then, if a word was non-zero
    /// and the thread is not already panicking, panics with the report.
    /// Counting and forgetting come before the panic. The prepared chains'
    /// words are [`Self::read_chain_words`]'s.
    fn read_overflow_words(&mut self, completed: TimelineValue) {
        let over = take_overflows(&mut self.flat.unread, completed);
        let mut chunked = 0u64;
        self.chunk_counts.retain(|(value, counts)| {
            let ready = *value <= completed;
            if ready {
                chunked += raster::overflows(counts);
            }
            !ready
        });
        self.flat.bound_overflows += over + chunked;
        if over + chunked > 0 && !std::thread::panicking() {
            panic!(
                "{}",
                if over > 0 {
                    FLAT_OVERFLOW
                } else {
                    raster::PIECE_OVERFLOW
                }
            );
        }
    }

    /// As [`Self::read_overflow_words`], for the prepared chains of the
    /// staging sets `sets`, 4 bytes per chain: every set's with what else
    /// their flushes wrote for the CPU, the pool's headers
    /// ([`Self::learn_complete`]), and at the renderer's drop; else one
    /// set's, by the flush with chains that takes the set next, before it
    /// writes over the rows. So a render that neither learns nor carries a
    /// flush with chains reads none of them.
    fn read_chain_words(&mut self, sets: core::ops::Range<usize>, completed: TimelineValue) {
        let over = take_overflows(&mut self.chain_words[sets], completed);
        self.flat.bound_overflows += over;
        if over > 0 && !std::thread::panicking() {
            panic!("{}", raster::PIECE_OVERFLOW);
        }
    }

    /// Before the last read of the overflow words, at the renderer's drop:
    /// polls if any set's or chunked fill's are unread, then waits for the
    /// last value of those with flat rows or a chunked fill's counts.
    fn wait_unread(&self) -> Result<(), Error> {
        let last = self
            .flat
            .unread
            .iter()
            .flatten()
            .filter(|u| !u.offsets.is_empty())
            .filter_map(|u| u.value)
            .chain(self.chunk_counts.iter().map(|&(value, _)| value))
            .max();
        if last.is_none() && self.chain_words.iter().all(Option::is_none) {
            return Ok(());
        }
        let completed = self.timeline.try_poll()?;
        if let Some(last) = last
            && last > completed
        {
            self.timeline.try_wait_until(last)?;
        }
        Ok(())
    }

    /// The timeline's completed value as last seen, without polling.
    pub(crate) fn timeline_completed(&self) -> TimelineValue {
        self.timeline.completed()
    }

    /// Waits until each flush committed and not yet waited for (each
    /// value of [`Self::flushes`], one wait each); returns how many
    /// blocked. Fails also with nothing to wait for while a failure is
    /// latched, so that what follows it may read the pool.
    pub(crate) fn wait_flushes(&mut self) -> Result<u32, Error> {
        self.timeline.check()?;
        let flushes = core::mem::take(&mut self.flushes);
        self.timeline.try_wait_each(&flushes)
    }

    /// Waits for the flushes committed, reads what they wrote of the pool
    /// and folds the pending releases ([`Self::learn_complete`],
    /// `GpuPool::fold_pending`); returns the waits that blocked.
    pub(crate) fn sync_pool(&mut self) -> Result<u32, Error> {
        let blocked = self.wait_flushes()?;
        let completed = self.timeline.completed();
        self.read_overflow_words(completed);
        self.learn_complete(completed);
        self.pool.fold_pending(completed);
        Ok(blocked)
    }

    /// Reads, without waiting, what the flushes wrote of the pool as far as
    /// `completed` covers it (`GpuPool::learn`), each learned raster's
    /// bound becoming its header's; before that, the overflow words of the
    /// prepared chains that made it ([`Self::read_chain_words`]).
    fn learn_complete(&mut self, completed: TimelineValue) {
        self.read_chain_words(0..ALL_SETS, completed);
        for header in self.pool.learn(completed) {
            let bound = RasterBound::of_header(&self.pool.mirror[header as usize]);
            self.set_bound(header, bound);
        }
    }

    /// Polls, forgets the flushes seen complete (they need no wait), and
    /// returns completed.
    fn poll_flushes(&mut self) -> Result<TimelineValue, Error> {
        let completed = self.timeline.try_poll()?;
        self.flushes.retain(|&v| v > completed);
        self.read_overflow_words(completed);
        Ok(completed)
    }

    /// Settles the pool before a due compaction is encoded (design/014 Q2
    /// (a), "Pending releases at a compaction"): learns what is complete;
    /// waits once, only when it is not complete, until the largest
    /// max(ready-at, layout value) over the unlearned rasters and the
    /// pending releases, and learns again; folds the pending releases,
    /// oldest first; then re-checks the threshold, which may cancel the
    /// compaction. If it does not, waits until the last compaction, which
    /// reads the table the CPU writes next, is complete (I2): it may still
    /// run when every raster is learned and no release is pending. Returns
    /// the waits that blocked (0 to 2).
    fn settle_for_compaction(&mut self) -> Result<u32, Error> {
        let mut completed = self.poll_flushes()?;
        self.learn_complete(completed);
        let mut blocked = 0;
        if let Some(need) = self.pool.settle_value()
            && need > completed
        {
            blocked = u32::from(self.timeline.try_wait_until(need)?);
            completed = self.poll_flushes()?;
            self.learn_complete(completed);
        }
        self.pool.fold_pending(completed);
        if self.pool.recheck_compaction()
            && let Some(busy) = self.pool.table_busy_until()
            && busy > completed
        {
            blocked += u32::from(self.timeline.try_wait_until(busy)?);
        }
        Ok(blocked)
    }

    /// Drops the queued fill of header slot `header` from the queue: its
    /// segments and cell runs stay in the queue's lists unreferenced until
    /// the next flush clears them, so nothing of it is flushed; its slot
    /// goes on the free list. The open chains are rebuilt from the queues
    /// (design/019, section 1).
    fn drop_queued(&mut self, header: u32) {
        if let Some(at) = self.queue.iter().position(|q| q.header == header) {
            self.queue.remove(at);
        } else {
            let at = self
                .flat
                .queued
                .iter()
                .position(|q| q.header == header)
                .expect("internal error: a queued slot's fill is in a queue");
            let q = self.flat.queued.remove(at);
            self.flat.queue.remove(at);
            if let Some(r) = self.flat.arena.book.record_mut(q.id) {
                r.queued -= 1;
            }
        }
        self.pool.drop_queued(header);
        self.rebuild_tracker();
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }

    /// Whether place runs on the GPU.
    fn gpu_place(&self) -> bool {
        matches!(self.stages, Stages::Place | Stages::All)
    }

    /// Waits for every render still running (counted in the frame log)
    /// and frees every frame slot.
    pub(crate) fn wait_all(&mut self) -> Result<(), Error> {
        reclaim_all(
            &mut self.frame_slots,
            &self.timeline,
            &mut self.frame_log,
            self.probe.as_ref(),
        )
    }

    /// As [`Self::wait_all`], the waits counted in `log` instead of the
    /// frame log.
    pub(crate) fn wait_all_into(&mut self, log: &mut FrameLog) -> Result<(), Error> {
        reclaim_all(
            &mut self.frame_slots,
            &self.timeline,
            log,
            self.probe.as_ref(),
        )
    }

    /// A frame slot free for the CPU to write: the first whose last
    /// render has finished, else the oldest, after waiting for it.
    fn free_frame_slot(&mut self) -> Result<usize, Error> {
        let completed = self.timeline.try_poll()?;
        let i = (0..SLOTS)
            .find(|&i| self.frame_slots[i].is_free(completed))
            .unwrap_or_else(|| {
                (0..SLOTS)
                    .min_by_key(|&i| self.frame_slots[i].issued)
                    .expect("at least one frame slot")
            });
        self.frame_slots[i].reclaim(i, &self.timeline, &mut self.frame_log, self.probe.as_ref())?;
        Ok(i)
    }

    /// The target buffer for a surface of `size`, made (zeroed) when the
    /// size changes.
    fn target_buffer(&mut self, size: SurfaceSize) -> (Retained<Buffer>, Writers) {
        match &self.target {
            Some((s, buffer, writers)) if *s == size => (buffer.clone(), writers.clone()),
            _ => {
                let pixels = size.width as usize * size.height as usize;
                let mut buffer = Persistent::shared();
                let buffer = buffer.zero(&self.kernels.device, &mut self.frame_log, 4 * pixels);
                let writers = Writers::default();
                self.target = Some((size, buffer.clone(), writers.clone()));
                (buffer, writers)
            }
        }
    }

    /// Runs `f`, then sets the frame log's bytes read back and waits
    /// made to what the thread's [`crate::metal::Tally`] counted during
    /// it. `render()`, `render_in_place()` and `render_unchecked()` run
    /// all they do after validating the frame inside it, so that every
    /// read and wait of the call is counted.
    pub(crate) fn count_reads_and_waits<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let start = crate::metal::tally();
        let out = f(self);
        let counted = crate::metal::tally().since(start);
        self.frame_log.bytes_read_back = counted.bytes_read;
        self.frame_log.waits_made = counted.waits as u32;
        out
    }

    /// Runs the stages on `frame` with damage `damage` in place of its
    /// own, at tile size `tile`, without checking it, and returns the
    /// error word, set if any pass set it, when the render was waited for.
    ///
    /// The place items come from the CPU's bounds, so their candidates
    /// bound the keys: one pass when they fit the most one pass holds,
    /// else one per band of [`packed::candidate_bands`], all in one
    /// command buffer (below [`Stages::Place`], one per band, each waited
    /// for but the last).
    ///
    /// With `target`, the render is waited for and the target buffer's
    /// pixels of D_T are copied into `target`. Without, it is committed
    /// and returned without waiting. With `into` (and no `target`), the
    /// pixels are that held colour image's texels, and the target buffer is
    /// neither made nor written.
    ///
    /// Resets the frame log and fills it, but for its bytes read back
    /// and waits made: those cover the whole entry point that calls it
    /// (`render()`, `render_in_place()`, `render_unchecked()`), which
    /// runs it inside [`Self::count_reads_and_waits`].
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] if a poll or a wait sees a command buffer that
    /// did not complete, the render's own included: `target` is then
    /// untouched, and no error word is read.
    ///
    /// # Panics
    ///
    /// If one tile has more candidates than one pass holds.
    fn render_stages(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        target: Option<&mut Target>,
        into: Option<ImageId>,
    ) -> Result<(u32, Option<Issued>), Error> {
        self.frame_log = FrameLog::default();
        self.key_log = KeyLog {
            max_capacity: self.max_capacity,
            ..KeyLog::default()
        };
        self.skip_stats.clear();
        // Flushes that finished need no wait, though the timeline's poll
        // still checks each status up to the first running; one still
        // running is waited for only if this render flushes again while
        // both staging sets are busy (the older).
        self.poll_flushes()?;
        // With place on the GPU, the flush is encoded into the frame's
        // command buffer, ahead of its passes; below, the model reads the
        // pool from the CPU, so the flush runs (and is waited for) first.
        let frame_cb = self.gpu_place().then(|| self.kernels.command_buffer());
        let mut joined = false;
        if let Some(flush) = self.flush_queue(frame_cb.as_deref())? {
            self.frame_log.waits += self.flush_set_waits;
            self.frame_log.command_buffers += flush.command_buffers;
            self.frame_log.buffers_created += flush.buffers_created;
            self.frame_log.bytes_uploaded += self.flush_uploaded;
            joined = frame_cb.is_some();
        }
        let size = frame.size;
        let damage = Damage::of(damage, tile, size);
        let (target_buffer, target_offset, writers) = match into {
            Some(image) => {
                let (row, _) = self.images.row(image);
                let (pool, _) = self.images.pool(&self.kernels.device);
                (pool, 4 * row.base as usize, None)
            }
            None => {
                let (buffer, writers) = self.target_buffer(size);
                (buffer, 0, Some(writers))
            }
        };
        if damage.tiles.is_empty() {
            if let Some(cb) = frame_cb.filter(|_| joined) {
                // The flush alone.
                let mut submit_slice = span!("submit");
                cb.commit();
                self.frame_log.command_buffers += 1;
                let value = self.committed(cb);
                submit_slice.arg("value", value.get());
                drop(submit_slice);
                self.flushes.push(value);
            }
            return Ok((0, None));
        }
        // Validation has checked every id (`render_unchecked()`'s caller
        // promises it); the assert keeps a released one from reaching the
        // GPU as a header slot.
        let rasters = &self.rasters;
        let tables_slice = span!("frame_tables");
        let mut tables = place::frame_tables(frame, |id| {
            let header = rasters[id.0 as usize];
            assert_ne!(header, RELEASED, "a frame names released raster {}", id.0);
            header
        });
        let mut images = FrameImages::default();
        if !frame.paints.is_empty() {
            images.tables = image::image_tables(frame, &mut tables, |id| self.images.row(id));
            images.named.extend(frame.paints.iter().map(|p| p.image));
        }
        images.named.extend(into);
        drop(tables_slice);
        let items_slice = span!("place_items");
        let items = packed::place_items_from_bounds(&tables, &self.bounds, &damage, tile, size);
        let candidates = packed::candidates(&items);
        self.key_log.candidates = candidates;
        let plans = match packed::key_capacity(candidates, self.max_capacity) {
            Some(_) => vec![PassPlan {
                band: Band::of(&damage),
                damage,
                items,
                candidates,
            }],
            None => packed::candidate_bands(&items, &damage, self.max_capacity)
                .into_iter()
                .filter_map(|band| {
                    let d = damage.band(band);
                    if d.tiles.is_empty() {
                        return None;
                    }
                    let items =
                        packed::place_items_from_bounds(&tables, &self.bounds, &d, tile, size);
                    let candidates = packed::candidates(&items);
                    Some(PassPlan {
                        band,
                        damage: d,
                        items,
                        candidates,
                    })
                })
                .collect(),
        };
        drop(items_slice);
        let pixels = Pixels {
            buffer: &target_buffer,
            offset: target_offset,
            writers: writers.as_ref(),
        };
        let issued = self.issue(&tables, images, &plans, tile, size, &pixels, frame_cb)?;
        self.on_commit(issued.value);
        if let Some(writers) = writers {
            // The render writes the target buffer whether or not the poll
            // meets a failure: the tokens of the renders before it learn
            // here that its value is theirs to wait for, or lost.
            let polled = self.timeline.try_poll();
            let completed = self.timeline.completed();
            let mut writers = writers.lock().expect("the writers' lock");
            writers.values.retain(|&v| v > completed);
            writers.values.push(issued.value);
            polled?;
        }
        if joined {
            // The flush in it: its staging set's busy-until is this value
            // (`on_commit`), and a wait for every flush waits for it.
            self.flushes.push(issued.value);
        }
        self.log.passes += plans.len() as u32;
        if plans.len() > 1 {
            self.log.banded_renders += 1;
        }
        self.key_log.repeated = plans.iter().enumerate().any(|(n, a)| {
            plans[n + 1..].iter().any(|b| {
                a.band.tx0 < b.band.tx1
                    && b.band.tx0 < a.band.tx1
                    && a.band.ty0 < b.band.ty1
                    && b.band.ty0 < a.band.ty1
            })
        });

        let Some(target) = target else {
            return Ok((0, Some(issued)));
        };
        // Earlier renders' writes reach the CPU when their command
        // buffers complete; this render's frame slot is not unread, so its
        // error words are read here.
        self.wait_all()?;
        let error = issued.counts.iter().fold(0, |e, c| e | error_word(c));
        if let Some(probe) = &self.probe {
            probe.record(&issued.command_buffer, issued.frame_slot, &issued.counts);
        }
        copy_damaged(&target_buffer, &plans_damage(&plans), tile, size, target);
        Ok((error, None))
    }

    /// Encodes the passes `plans` (each with a damaged tile) of one render
    /// and commits them: per pass, place (on the GPU at [`Stages::Place`],
    /// else on the model), the sort on the pass key's sorted bits (on the
    /// GPU at [`Stages::Sort`] and later, else on the model), segment and
    /// composite into `pixels`. Every buffer is grown first to the
    /// most candidates a pass has, which no pass's keys exceed. The passes
    /// are encoded into `command_buffer` when given (after what it already
    /// holds: the frame's flush), else into a new one. The growth copy and
    /// the uploads pending to `images`' named ones go ahead of the passes,
    /// and composite is its image form if there is a paint.
    #[expect(
        clippy::too_many_arguments,
        reason = "one render's tables, plan, place and command buffer"
    )]
    fn issue(
        &mut self,
        tables: &FrameTables,
        images: FrameImages,
        plans: &[PassPlan],
        tile: TileSize,
        size: SurfaceSize,
        pixels: &Pixels<'_>,
        command_buffer: Option<Retained<CommandBuffer>>,
    ) -> Result<Issued, Error> {
        let gpu_place = self.gpu_place();
        if !gpu_place {
            // The model reads the pool and writes its keys into `A` from
            // the CPU.
            self.wait_all()?;
            self.frame_log.waits += self.sync_pool()?;
        }
        let index = self.free_frame_slot()?;
        self.issued += 1;
        let most = plans.iter().map(|p| p.candidates).max().unwrap_or(0);
        let most = u32::try_from(most).expect("a pass's candidates within its capacity");
        let most_tiles = plans
            .iter()
            .map(|p| (p.damage.width() * p.damage.height()) as usize)
            .max()
            .unwrap_or(0);
        let Self {
            kernels: k,
            sort,
            frame_log: log,
            key_log,
            skip_stats,
            records,
            scratch,
            ranges,
            frame_slots,
            pool,
            probe,
            issued,
            force_error,
            timeline,
            images: image_pool,
            ..
        } = self;
        let device = &k.device;
        if let Some(s) = sort.as_mut() {
            s.reserve(device, log, most as usize);
        }
        let records = gpu_place.then(|| {
            records.reserve(device, log, record_bytes(most, tile).max(4));
            records.get().clone()
        });
        let [flags, positions, sums] = {
            let bytes = scratch_bytes(if gpu_place { most } else { 0 });
            [0, 1, 2].map(|i| scratch[i].reserve(device, log, bytes[i]))
        };
        let ranges = ranges.reserve(device, log, most_tiles * size_of::<TileRange>());
        let frame_slot = &mut frame_slots[index];
        assert!(
            frame_slot.busy_until.is_none() && frame_slot.reclaimed <= timeline.completed(),
            "internal error: I2: frame slot {index} written at completed {:?}, busy until {:?}",
            timeline.completed(),
            frame_slot.busy_until.unwrap_or(frame_slot.reclaimed)
        );
        while frame_slot.passes.len() < plans.len() {
            frame_slot.passes.push(PassBuffers::new());
        }
        let marks = probe.as_ref().filter(|p| p.samples_stages());
        let mark = |command_buffer: &CommandBuffer, i: usize, buffers: &[&Buffer]| {
            if let Some(p) = marks {
                p.mark(command_buffer, index, i, buffers);
            }
        };
        if marks.is_some() {
            log.compute_passes += testing::MARKS as u32;
        }
        let encode_slice = span!("encode", passes = plans.len());
        let mut command_buffer = command_buffer.unwrap_or_else(|| k.command_buffer());
        log.command_buffers += 1;
        let instances = frame_slot.instances.write(device, log, &tables.instances);
        let groups = frame_slot.groups.write(device, log, &tables.groups);
        let image_buffers =
            (image_pool.force_form || !images.tables.paints.is_empty()).then(|| {
                let (pool, words) = image_pool.pool(device);
                let rows = &mut frame_slot.image_rows;
                let rows = write_image_rows(rows, device, log, &images.tables, words);
                (rows, pool)
            });
        let head = image_pool.encode_head(k, &command_buffer, images.named, timeline.completed());
        log.compute_passes += u32::from(head.encoded);
        log.buffers_created += head.buffers_created;
        log.bytes_uploaded += head.bytes_uploaded;
        let headers = &pool.headers;
        let entries = &pool.entries;
        let row_starts = &pool.rows;
        let mut counts_out = Vec::with_capacity(plans.len());
        for (n, plan) in plans.iter().enumerate() {
            scope!("pass");
            // Probe markers sample the first pass only.
            let mark = |command_buffer: &CommandBuffer, i: usize, buffers: &[&Buffer]| {
                if n == 0 {
                    mark(command_buffer, i, buffers);
                }
            };
            if !gpu_place && n > 0 {
                // The model's keys of this pass are written into `A` from
                // the CPU: the pass before must be done with it.
                if let Err(e) = timeline.commit_and_wait(&command_buffer) {
                    // It drew into the target, and has no value that would
                    // say so to the tokens of the renders before.
                    if let Some(writers) = pixels.writers {
                        writers.lock().expect("the writers' lock").lost = true;
                    }
                    return Err(e);
                }
                log.waits += 1;
                command_buffer = k.command_buffer();
                log.command_buffers += 1;
            }
            let damage = &plan.damage;
            let pb = &mut frame_slot.passes[n];
            let capacity =
                u32::try_from(plan.candidates).expect("a pass's candidates within its capacity");
            let key = packed::frame_key(tables, &plan.items, damage);
            let shifts = KeyShifts::packed(key, damage);
            let rows = COUNT_ROWS as usize + damage.height() as usize;
            // The opaque skip's stats words follow the tile rows' counts.
            let skip = Skip {
                on: true,
                stats: rows as u32,
            };
            let (counts, keys, records, seg_params, comp_params) = if gpu_place {
                let params = pb.place_params.write(
                    device,
                    log,
                    &[place_params(
                        &plan.items,
                        capacity,
                        tile,
                        size,
                        damage,
                        &shifts,
                        skip,
                    )],
                );
                let items = pb.items.write(device, log, &plan.items);
                let bitmask = pb.bitmask.write(device, log, &damage.bitmask);
                let counts = pb.counts.zero(device, log, 4 * (rows + 2));
                let s = sort.as_ref().expect("place on the GPU sorts on the GPU");
                let records = records.clone().expect("records for place on the GPU");
                mark(&command_buffer, 0, &[&counts, &s.a, &records]);
                let seg_params = pb.segment_params.write(
                    device,
                    log,
                    &[segment_params(0, damage, &shifts, tile, skip)],
                );
                let comp_params = pb.composite_params.write(
                    device,
                    log,
                    &[composite_params(
                        tile,
                        size,
                        tables.background,
                        0,
                        damage,
                        &shifts,
                    )],
                );
                let given = pb.given.write(device, log, &given_words(capacity));
                log.compute_passes += k.encode_place(
                    &command_buffer,
                    &PlaceBindings {
                        items: &items,
                        instances: &instances,
                        groups: &groups,
                        headers,
                        entries,
                        row_starts,
                        bitmask: &bitmask,
                        params: &params,
                        flags: &flags,
                        positions: &positions,
                        sums: &sums,
                        counts: &counts,
                        keys: &s.a,
                        records: &records,
                    },
                    capacity,
                    Some(&Given {
                        words: &given,
                        segment_params: &seg_params,
                        composite_params: &comp_params,
                    }),
                );
                mark(
                    &command_buffer,
                    1,
                    &[&counts, &s.a, &records, &seg_params, &comp_params],
                );
                let (keys, sorted) =
                    s.encode(&command_buffer, &counts, capacity, frame_sort_lo(key));
                log.compute_passes += u32::from(sorted);
                (counts, keys, records, seg_params, comp_params)
            } else {
                // The model reads the pool from the CPU: every render and
                // flush was waited for above.
                let held = pool.read_all(timeline.completed());
                let view = PoolView {
                    entries: &held.entries,
                    row_starts: &held.row_starts,
                    headers: &pool.mirror,
                };
                let placed =
                    solid::place_solid(&plan.items, tables, &view, damage, tile, size, key);
                let mut words = placed.counts.clone();
                words.extend([solid::solid_keys(&placed.records, tile) as u32, 0]);
                let counts = pb.counts.write(device, log, &words);
                mark(&command_buffer, 0, &[&counts]);
                mark(&command_buffer, 1, &[&counts]);
                let keys = match sort.as_ref() {
                    Some(s) => {
                        s.load(log, &placed.keys);
                        let (keys, sorted) =
                            s.encode(&command_buffer, &counts, capacity, frame_sort_lo(key));
                        log.compute_passes += u32::from(sorted);
                        keys
                    }
                    None => {
                        pb.model_keys
                            .write(device, log, &packed::sort_packed(&placed.keys, key))
                    }
                };
                let n = placed.keys.len() as u32;
                let seg_params = pb.segment_params.write(
                    device,
                    log,
                    &[segment_params(n, damage, &shifts, tile, skip)],
                );
                let comp_params = pb.composite_params.write(
                    device,
                    log,
                    &[composite_params(
                        tile,
                        size,
                        tables.background,
                        n,
                        damage,
                        &shifts,
                    )],
                );
                let records = pb.model_records.write(device, log, &placed.records);
                (counts, keys, records, seg_params, comp_params)
            };
            if *force_error {
                pb.counts.write_at(log, 4 * COUNT_ERROR as usize, &[1u32]);
            }
            let box_tiles = (damage.width() * damage.height()) as usize;
            let damaged = pb.damaged.write(device, log, &damage.tiles);
            mark(&command_buffer, 2, &[&keys, &counts]);
            k.encode_segment(
                &command_buffer,
                &keys,
                &counts,
                &seg_params,
                &ranges,
                &records,
                box_tiles,
            );
            mark(&command_buffer, 3, &[&ranges]);
            k.encode_composite(
                &command_buffer,
                &CompositeBindings {
                    keys: &keys,
                    ranges: &ranges,
                    records: &records,
                    entries,
                    headers,
                    instances: &instances,
                    groups: &groups,
                    damaged: &damaged,
                    params: &comp_params,
                    counts: &counts,
                    target: pixels.buffer,
                    target_offset: pixels.offset,
                    images: image_buffers
                        .as_ref()
                        .map(|(rows, pool)| ImageBindings { rows, pool }),
                },
                tile,
                damage.tiles.len(),
            );
            log.compute_passes += 2;
            mark(&command_buffer, 4, &[pixels.buffer, &counts]);
            skip_stats.push((counts.clone(), skip.stats));
            counts_out.push(counts);
            key_log.passes.push(KeyPass {
                band: plan.band,
                candidates: plan.candidates,
                capacity,
                sorted_bits: key.sorted_bits(),
                sort_passes: (64 - frame_sort_lo(key)).div_ceil(8),
            });
        }
        drop(encode_slice);
        let mut submit_slice = span!("submit");
        command_buffer.commit();
        // The caller gives the value to what the frame's flush encoded
        // (`Self::on_commit`) before anything else commits.
        let value = timeline.commit(command_buffer.clone());
        submit_slice.arg("value", value.get());
        drop(submit_slice);
        image_pool.committed(head, value);
        frame_slot.busy_until = Some(value);
        frame_slot.used = plans.len();
        frame_slot.issued = *issued;
        frame_slot.unread = false;
        Ok(Issued {
            command_buffer,
            value,
            frame_slot: index,
            counts: counts_out,
        })
    }
}

/// The first of [`MetalRenderer::queue_fill`]'s two walks of `fill`'s
/// segments: appends them to `segments` as
/// [`rasterize::segments_into`] does, and returns the fill's box and
/// piece bound, equal to [`raster::walk_box`]'s, with the number of cell
/// runs its item table holds (the sum of [`rasterize::cell_count`] over
/// [`ITEM_CELLS`], rounded up, per segment).
fn queue_walk_segments(
    fill: &PreparedFill,
    segments: &mut Vec<Segment>,
) -> (raster::FillBox, usize) {
    segments.reserve(fill.segments.len());
    let (mut r0, mut r1, mut c0, mut c1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let mut pieces = 0u64;
    let mut cell_runs = 0usize;
    // Selects rather than branches, as in `walk_box`.
    for s in &fill.segments {
        segments.push(Segment {
            x0: s.x0,
            y0: s.y0,
            x1: s.x1,
            y1: s.y1,
        });
        let keep = s.y0 != s.y1;
        let (ra, rb) = (s.y0.div_euclid(32), s.y1.div_euclid(32));
        let (ca, cb) = (s.x0.div_euclid(32), s.x1.div_euclid(32));
        r0 = if keep { r0.min(ra).min(rb) } else { r0 };
        r1 = if keep { r1.max(ra).max(rb) } else { r1 };
        c0 = if keep { c0.min(ca).min(cb) } else { c0 };
        c1 = if keep { c1.max(ca).max(cb) } else { c1 };
        let (lines_y, lines_x) = (raster::crossed(s.y0, s.y1), raster::crossed(s.x0, s.x1));
        pieces += if keep { lines_y + lines_x + 1 } else { 0 };
        // `cell_count`: the major axis is y when |dy| ≥ |dx|.
        let dy = (i64::from(s.y1) - i64::from(s.y0)).abs();
        let dx = (i64::from(s.x1) - i64::from(s.x0)).abs();
        let cells = (if dy >= dx { lines_y } else { lines_x }) as u32 + 1;
        cell_runs += if keep {
            cells.div_ceil(ITEM_CELLS) as usize
        } else {
            0
        };
    }
    if r0 > r1 {
        return (raster::FillBox::default(), cell_runs);
    }
    let b = raster::FillBox {
        row0: r0,
        column0: c0,
        rows: (r1 - r0 + 1) as u32,
        columns: (c1 - c0 + 1) as u32,
        pieces,
    };
    (b, cell_runs)
}

/// The second of [`MetalRenderer::queue_fill`]'s two walks, of the
/// fill's `segments` after [`queue_walk_segments`] gave `b` and
/// `cell_runs`: appends the fill's item table to `items` and returns its
/// [`RasterBound`], both equal to [`raster::walk_open_and_items`]', which
/// `rows` is the scratch of as there. The items, each segment's
/// `push_segment_items` numbered by its index in `segments`, are written
/// by a plain loop into `cell_runs` entries reserved once.
fn queue_walk_cell_runs(
    segments: &[Segment],
    b: &raster::FillBox,
    cell_runs: usize,
    rows: &mut Vec<[i64; 2]>,
    items: &mut Vec<BatchItem>,
) -> RasterBound {
    const SUB: i64 = 32;
    let n = b.rows as usize;
    rows.clear();
    rows.resize(n + 1, [0, 0]);
    items.reserve(cell_runs);
    let row0 = i64::from(b.row0);
    for (i, s) in segments.iter().enumerate() {
        if s.y0 == s.y1 {
            continue;
        }
        let sign = if s.y1 > s.y0 { 1 } else { -1 };
        let (lo, hi) = (i64::from(s.y0.min(s.y1)), i64::from(s.y0.max(s.y1)));
        let ra = lo.div_euclid(SUB);
        let rb = (hi - 1).div_euclid(SUB);
        // `cell_count`: the major axis is y when |dy| ≥ |dx|; rb − ra is
        // the multiples of 32 strictly between lo and hi.
        let dx = (i64::from(s.x1) - i64::from(s.x0)).abs();
        let major = if hi - lo >= dx {
            (rb - ra) as u64
        } else {
            raster::crossed(s.x0, s.x1)
        };
        let cells = major as u32 + 1;
        let segment = i as u32;
        for k in 0..cells.div_ceil(ITEM_CELLS) {
            items.push(BatchItem {
                segment,
                first: k * ITEM_CELLS,
            });
        }
        let at = |r: i64| (r - row0) as usize;
        // As in `walk_open_and_items`: no branch for ra = rb.
        rows[at(ra)][0] += sign * (SUB * (ra + 1) - lo);
        rows[at(rb)][0] += sign * (hi - SUB * rb);
        rows[at(ra + 1)][1] += sign * SUB;
        rows[at(rb)][1] -= sign * SUB;
    }
    let mut running = 0i64;
    let mut open = false;
    for &[net, whole] in &rows[..n] {
        running += whole;
        open |= net + running != 0;
    }
    RasterBound {
        row0: b.row0,
        column0: b.column0,
        rows: b.rows,
        columns: b.columns,
        open,
    }
}

/// The damaged tiles of every pass of `plans`, in one [`Damage`] whose
/// tile list [`copy_damaged`] reads.
fn plans_damage(plans: &[PassPlan]) -> Damage {
    Damage {
        tiles: plans
            .iter()
            .flat_map(|p| p.damage.tiles.iter().copied())
            .collect(),
        ..Damage::default()
    }
}

/// Copies the pixels of `damage`'s tiles from `target_buffer`, a
/// completed render's target, into `target`; the bytes copied are counted
/// in the thread's [`crate::metal::Tally`].
fn copy_damaged(
    target_buffer: &Buffer,
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
    target: &mut Target,
) {
    let t = tile.pixels();
    let w = size.width;
    let len = 4 * w as usize * size.height as usize;
    assert!(
        len <= target_buffer.length(),
        "a target buffer of the surface"
    );
    // SAFETY: shared storage holding the surface's pixels; the render
    // that wrote them has completed and no later one is pending (the
    // renderer is borrowed mutably), and nothing writes it while the
    // slice lives.
    let pixels = unsafe {
        core::slice::from_raw_parts(
            target_buffer.contents().as_ptr().cast::<u8>().cast_const(),
            len,
        )
    };
    let bytes = target.as_bytes_mut();
    let mut copy = |a: usize, b: usize| {
        crate::metal::count_read(b - a);
        bytes[a..b].copy_from_slice(&pixels[a..b]);
    };
    let columns = w.div_ceil(t);
    let tile_of = |word: u32| {
        (
            TILE_TX.get(word.into()) as u32,
            TILE_TY.get(word.into()) as u32,
        )
    };
    // Pixel rows y0..y1 of whole-width tile rows not yet copied, as one
    // contiguous range.
    let mut full: Option<(u32, u32)> = None;
    let mut last: Option<(u32, u32)> = None;
    let mut i = 0;
    while i < damage.tiles.len() {
        // One tile row: `damage.tiles` is row-major, asserted here (a
        // run and a full row depend on it).
        let (_, ty) = tile_of(damage.tiles[i]);
        let mut j = i;
        while j < damage.tiles.len() {
            let (tx, y) = tile_of(damage.tiles[j]);
            if y != ty {
                break;
            }
            assert!(
                tx < columns && last.is_none_or(|p| (ty, tx) > p),
                "damage tiles in row-major order, inside the surface"
            );
            last = Some((ty, tx));
            j += 1;
        }
        let row = &damage.tiles[i..j];
        let (y0, y1) = (ty * t, ((ty + 1) * t).min(size.height));
        if row.len() as u32 == columns {
            // Every tile of the row: its pixel rows join the range when
            // they follow it.
            full = match full {
                Some((a, b)) if b == y0 => Some((a, y1)),
                _ => {
                    if let Some((a, b)) = full {
                        copy(4 * (a * w) as usize, 4 * (b * w) as usize);
                    }
                    Some((y0, y1))
                }
            };
        } else {
            if let Some((a, b)) = full.take() {
                copy(4 * (a * w) as usize, 4 * (b * w) as usize);
            }
            // Each run of adjacent tiles: one copy per pixel row.
            let mut k = 0;
            while k < row.len() {
                let (first, _) = tile_of(row[k]);
                let mut end = first + 1;
                k += 1;
                while k < row.len() && tile_of(row[k]).0 == end {
                    end += 1;
                    k += 1;
                }
                let (x0, x1) = (first * t, (end * t).min(w));
                for y in y0..y1 {
                    copy(4 * (y * w + x0) as usize, 4 * (y * w + x1) as usize);
                }
            }
        }
        i = j;
    }
    if let Some((a, b)) = full {
        copy(4 * (a * w) as usize, 4 * (b * w) as usize);
    }
}

impl Renderer for MetalRenderer {
    /// `"metal"`.
    fn name(&self) -> &str {
        "metal"
    }

    /// Validates the fill as `validate_prepared_fill` does, then, at
    /// [`Stages::All`], queues it and returns its id: its raster exists on
    /// the GPU once the next flush (the next render, `raster_value()` of
    /// it, [`MetalRenderer::flush()`], or an early flush of a later
    /// rasterize call, design/019) completes; a `release()` while it is
    /// queued drops it. When it does not fit the queue's open chain by
    /// capacity, the queue may first be flushed early. Below
    /// [`Stages::All`], rasterizes it on the model and writes it into the
    /// pool at once. Before the validation, and from such a flush,
    /// [`Error::GpuFailed`] (design/030).
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.timeline.check()?;
        validate_prepared_fill(fill)?;
        if self.stages == Stages::All {
            self.queue_fill(fill)
        } else {
            self.add_on_cpu(fill)
        }
    }

    /// Validates every fill first, failing with the first invalid fill's
    /// error and queueing nothing, then does what one
    /// [`Renderer::rasterize()`] call per fill would, in slice order. At a
    /// failed command buffer no id is returned, though rasters of the call
    /// may be held.
    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        scope!("rasterize_all");
        self.timeline.check()?;
        for fill in fills {
            validate_prepared_fill(fill)?;
        }
        // One allocation: collecting into a `Result` loses the length.
        let mut ids = Vec::with_capacity(fills.len());
        for fill in fills {
            ids.push(if self.stages == Stages::All {
                self.queue_fill(fill)?
            } else {
                self.add_on_cpu(fill)?
            });
        }
        self.tail_trigger()?;
        Ok(ids)
    }

    /// Releases a raster; its id becomes unknown. Never waits and never
    /// commits (design/014, "Release, fold and reuse"). A fold point only
    /// when the pool holds a pending release or the raster is held and not
    /// yet learned (`GpuPool::release_learns`): then it first polls, learns
    /// what the flushes complete wrote of the pool and folds the pending
    /// releases that can be. Otherwise it touches neither the timeline
    /// nor the command buffers. Then a queued fill is dropped from the
    /// queue (nothing of it is flushed) and its slot freed; a held raster
    /// whose size is learned is folded (its size added to the pool's
    /// holes, its slot freed); one not yet learned is pending, and folds
    /// at a later fold point. When the holes exceed the live size, the
    /// next flush compacts the pool. A failed command buffer, seen here or
    /// before, fails nothing: nothing is learned or folded at the fold
    /// point, and the rest is done from the CPU's own record.
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        let header = self.header_of(raster).ok_or(Self::unknown(raster))?;
        self.rasters[raster.0 as usize] = RELEASED;
        if self.pool.release_learns(header)
            && let Ok(completed) = self.poll_flushes()
        {
            self.learn_complete(completed);
            self.pool.fold_pending(completed);
        }
        if self.pool.is_queued(header) {
            self.drop_queued(header);
        } else {
            self.pool.release(header);
        }
        Ok(())
    }

    /// The raster value read back from the raster's entry list in the
    /// Metal raster pool, after flushing the queue if the raster is queued
    /// and waiting until the later of the raster's ready-at and the pool's
    /// layout value (not for later flushes). A fold point, as `release`.
    /// [`Error::GpuFailed`] at a failed command buffer, seen here or before.
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.timeline.check()?;
        let header = self.header_of(raster).ok_or(Self::unknown(raster))?;
        if self.pool.is_queued(header) {
            self.flush_queue(None)?;
        }
        let ready = self
            .pool
            .ready_at(header)
            .expect("internal error: a flushed raster has a ready-at");
        self.timeline.try_wait_until(ready)?;
        let completed = self.timeline.completed();
        self.flushes.retain(|&v| v > completed);
        self.read_overflow_words(completed);
        self.learn_complete(completed);
        let (h, starts, entries) = self.pool.raster(header, completed);
        self.pool.fold_pending(completed);
        let mut value = RasterValue::new();
        for r in 0..h.rows as usize {
            let j = h.j0 + r as i32;
            for e in &entries[starts[r] as usize..starts[r + 1] as usize] {
                value.add(e.i, j, e.cover.into(), e.area.into());
            }
        }
        Ok(value)
    }

    /// Validates as `validate_render_with_images()` does, then flushes the queue and
    /// runs place, sort, segment and composite at tile size `tile` (each
    /// on the model when it is not selected), rendering in bands when the
    /// candidates exceed one pass, waits once, and copies the target
    /// buffer's pixels of D_T into `target`.
    ///
    /// What the CPU knows of a raster, and why the queued fills'
    /// rasterizing and the frame's passes go into one command buffer, is
    /// as [`MetalRenderer::render_in_place()`] says. Below
    /// [`Stages::Place`] the flush has a command buffer of its own,
    /// waited for before the model places.
    ///
    /// Before the validation, and when a command buffer it polls or waits
    /// for did not complete, [`Error::GpuFailed`] (design/030), `target`
    /// untouched.
    ///
    /// # Panics
    ///
    /// On an internal error: a set error word.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.timeline.check()?;
        {
            scope!("validate");
            validate_render_with_images(
                frame,
                target,
                |id| self.header_of(id).is_some(),
                |id| self.images.desc(id),
            )?;
        }
        self.count_reads_and_waits(|r| {
            let (error, _) = r.render_stages(frame, tile, &frame.damage, Some(target), None)?;
            assert_eq!(error, 0, "internal error: composite set the error word");
            Ok(())
        })
    }

    /// An image in the image pool, which grows when it has no room (a
    /// GPU copy, at the head of the next command buffer that names an
    /// image). Never waits. [`Error::GpuFailed`] at a failed command
    /// buffer, seen here or before (design/030).
    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        self.make_image(desc)
    }

    /// Writes in place when nothing on the GPU has still to use the image,
    /// else stages the bytes for the next command buffer that names it.
    /// Never waits. [`Error::GpuFailed`] as [`Self::create_image`].
    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.upload_to_image(image, rect, bytes)
    }

    /// Releases an image, whose words are given out again once every
    /// command buffer that named it is complete. Never waits.
    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.drop_image(image)
    }
}

/// design/017 "The API": flattened paths kept in the renderer's arena and
/// rasterized under a placement. At [`Stages::All`] a flat fill is queued
/// apart from the prepared fills and rasterized by the next flush in flat
/// chains of its own, its segments and items made on the GPU; a fill whose
/// piece bound P exceeds the piece capacity, and every flat fill below
/// [`Stages::All`], is `transform_flat` of the path as the arena holds it,
/// rasterized as `rasterize` does.
impl FlatRenderer for MetalRenderer {
    /// `validate_flat`, then the path's kept points and subpath ends
    /// appended to the arena under the next id. Never waits, never
    /// commits, reads nothing back. [`Error::GpuFailed`], here and from the
    /// rasterize calls below, as [`Renderer::rasterize`].
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.timeline.check()?;
        let figures = validate_flat(flat)?;
        self.upload_validated(flat, figures)
    }

    /// `validate_placed`, then the flat fill queued (at [`Stages::All`]
    /// with P within the piece capacity): its header slot reserving P
    /// entries and the corner box's rows, its bound the corner box
    /// (`open` false), its id issued. Otherwise as `rasterize` of
    /// `transform_flat`.
    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error> {
        self.timeline.check()?;
        let record = *self.flat.arena.book.get(flat.0)?;
        let bounds = validate_placed(&record.figures, placed)?;
        self.place_flat(flat.0, *placed, bounds)
    }

    /// Validates every pair (a path held, `validate_placed`) before any
    /// is queued, so a failure retains nothing; then one
    /// `rasterize_placed` per pair in order.
    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        scope!("rasterize_placed_all");
        self.timeline.check()?;
        let mut bounds = Vec::with_capacity(fills.len());
        for (flat, placed) in fills {
            let record = self.flat.arena.book.get(flat.0)?;
            bounds.push(validate_placed(&record.figures, placed)?);
        }
        let mut ids = Vec::with_capacity(fills.len());
        for ((flat, placed), b) in fills.iter().zip(bounds) {
            ids.push(self.place_flat(flat.0, *placed, b)?);
        }
        self.tail_trigger()?;
        Ok(ids)
    }

    /// design/018 section 3: as `upload_flat` with the witness's path and
    /// figures, which `validate_flat` gave; the path is not validated
    /// again.
    fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
        self.timeline.check()?;
        self.upload_validated(flat.path(), *flat.figures())
    }

    /// design/018 section 3: every pair's path held and its witness
    /// fitting the record's figures (else `PlacedOutOfRange`), checked
    /// before any is queued, so a failure retains nothing; then one
    /// flat fill per pair in order, under the witness's bounds. Equal
    /// fields and the same placement give the bounds `validate_placed`
    /// would give, so it is not run again.
    fn rasterize_checked_all(
        &mut self,
        fills: &[(FlatId, CheckedPlaced)],
    ) -> Result<Vec<RasterId>, Error> {
        scope!("rasterize_checked_all");
        self.timeline.check()?;
        for (flat, checked) in fills {
            let record = self.flat.arena.book.get(flat.0)?;
            if !checked.fits(&record.figures) {
                return Err(Error::PlacedOutOfRange);
            }
        }
        let mut ids = Vec::with_capacity(fills.len());
        for (flat, checked) in fills {
            ids.push(self.place_flat(flat.0, checked.placed(), checked.bounds())?);
        }
        self.tail_trigger()?;
        Ok(ids)
    }

    /// Marks the path released, its words holes of the arena; a queued
    /// fill naming it still reads it. Never waits, never commits.
    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.flat.arena.book.release(flat.0)
    }

    /// 8·n + 4·subpaths: the arena's words for the path.
    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        let f = &self.flat.arena.book.get(flat.0)?.figures;
        Ok(8 * u64::from(f.segments) + 4 * u64::from(f.subpaths))
    }
}

impl MetalRenderer {
    /// `flat`, whose `validate_flat` gave `figures`, appended to the arena
    /// under the next id.
    fn upload_validated(&mut self, flat: &FlatPath, figures: FlatFigures) -> Result<FlatId, Error> {
        let id = self.flat.next_id;
        if id == u32::MAX {
            return Err(Error::FlatIdsExhausted);
        }
        self.flat
            .arena
            .upload(&self.kernels.device, id, flat, figures);
        self.flat.next_id = id + 1;
        Ok(FlatId(id))
    }

    /// The flat fill of the held path `id` under `placed`, whose
    /// `validate_placed` gave `b`: at [`Stages::All`] with P within the
    /// piece capacity, pushed on the flat queue; otherwise the CPU's
    /// fallback, `transform_flat` of the path read from the arena,
    /// queued as a prepared fill (which the flush may chunk) or, below
    /// [`Stages::All`], rasterized on the model. Fails as
    /// [`Self::queue_fill`] or [`Self::add_on_cpu`].
    ///
    /// # Panics
    ///
    /// If `id` is not held, or the fallback's fill fails
    /// `validate_prepared_fill` (an internal error: `validate_placed`
    /// keeps every vertex within the limit).
    fn place_flat(&mut self, id: u32, placed: Placed, b: PlacedBounds) -> Result<RasterId, Error> {
        let record = *self
            .flat
            .arena
            .book
            .get(id)
            .expect("internal error: a validated flat path is held");
        let gpu = self.stages == Stages::All;
        if !gpu || b.pieces > u64::from(self.piece_capacity) {
            let fill = transform_flat(&self.flat.arena.path(&record), &placed);
            validate_prepared_fill(&fill).unwrap_or_else(|e| {
                panic!("internal error: a placed flat fill is not a valid prepared fill: {e:?}")
            });
            return if gpu {
                self.queue_fill(&fill)
            } else {
                self.add_on_cpu(&fill)
            };
        }
        // design/019's T1 for the flat queue: the bound is known before
        // the fill is queued, so the early flush precedes it.
        let capacity = u64::from(self.piece_capacity);
        if self
            .open_flat
            .add(b.pieces, b.rows, b.columns, capacity, self.piece_max_bits)
            && self.early_guard()?
        {
            self.early_flush()?;
            self.open_flat
                .add(b.pieces, b.rows, b.columns, capacity, self.piece_max_bits);
        }
        // The early flush may have compacted the arena, moving the path.
        let record = *self
            .flat
            .arena
            .book
            .get(id)
            .expect("internal error: a validated flat path is held");
        let fig = &record.figures;
        let header = self.pool.assign(b.rows + 1, b.pieces);
        self.set_bound(
            header,
            RasterBound {
                row0: b.row0,
                column0: b.column0,
                rows: b.rows,
                columns: b.columns,
                open: false,
            },
        );
        self.flat.queue.push(FlatFill {
            arena_base: record.base,
            segments: fig.segments,
            subpaths: fig.subpaths,
            rule: rasterize::rule_word(fig.rule),
            placed,
            bounds: b,
        });
        self.queued_pieces = self.queued_pieces.saturating_add(b.pieces);
        self.flat.queued.push(QueuedFlat { header, id });
        self.flat
            .arena
            .book
            .record_mut(id)
            .expect("held above")
            .queued += 1;
        Ok(self.new_id(header))
    }
}

/// design/017 "Reporting": a renderer whose staging set holds flat counts
/// rows not yet read, or with a chunked fill's counts not yet read, waits,
/// at teardown only, for the last value of such a set or fill and reads
/// them. The counts rows of prepared chains add no wait: they are read if a
/// poll, or that wait, finds them complete. On a thread already panicking it
/// neither polls nor waits: it counts what is known complete and does not
/// panic. At a failed command buffer, seen here or before, it reads nothing
/// and returns (design/030).
impl Drop for MetalRenderer {
    fn drop(&mut self) {
        let looked = if std::thread::panicking() {
            self.timeline.check()
        } else {
            self.wait_unread()
        };
        if looked.is_err() {
            return;
        }
        let completed = self.timeline.completed();
        self.read_overflow_words(completed);
        self.read_chain_words(0..ALL_SETS, completed);
    }
}

/// The timeline's queries delegate to the inherent methods of the same
/// names; [`Intermediates::bytes`] reads only the CPU's own record of the
/// raster's slot.
impl Intermediates for MetalRenderer {
    fn completed(&self) -> TimelineValue {
        MetalRenderer::completed(self)
    }

    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        MetalRenderer::ready_at(self, raster)
    }

    fn wait_until(&self, value: TimelineValue) {
        MetalRenderer::wait_until(self, value)
    }

    /// Exact once the slot's entries are learned (read back after the
    /// flush that wrote it completed); before that an upper bound, the
    /// entries the flush's bound adds to the pool's end for the fill:
    /// its pieces' bound, or `raster::chunked_entry_bound` of it for a
    /// fill over the piece capacity, which a queued fill gets from the
    /// capacity now and a flushed one kept from its flush. Never polls,
    /// waits or flushes.
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error> {
        let header = self.header_of(raster).ok_or(Self::unknown(raster))?;
        let (row_words, entries) = self.pool.size(header);
        let (entries, exact) = match entries {
            Ok(entries) => (u64::from(entries), true),
            Err(pieces) if self.pool.is_queued(header) => {
                if pieces > u64::from(self.piece_capacity) {
                    (raster::chunked_entry_bound(pieces), false)
                } else {
                    (pieces, false)
                }
            }
            Err(bound) => (bound, false),
        };
        Ok(RasterBytes {
            bytes: RasterBytes::size(entries, u64::from(row_words)),
            exact,
        })
    }
}

/// Test seams: which stages run on the GPU, a forced key capacity, a
/// render that skips frame validation, and each stage run alone on
/// buffers the caller supplies. Not a stable interface; it serves tests
/// and diagnosing a stage (design/006, "Feeding stages from the model
/// during bring-up").
///
/// Every buffer is in the format of `spinext_core::layout`, and every
/// stage function takes the arguments of the model's function for that
/// stage (in [`crate::model`]) and returns what it returns, so a test
/// compares the two directly.
pub mod testing {
    pub use crate::batch_hooks::{FlushLog, PoolLog};
    pub use crate::frame_hooks::{CHAIN_COUNT_BYTES, KeyLog, KeyPass};
    pub use crate::image_hooks::{ImageHooks, ImageLog};
    pub use crate::metal::{Encoded, EncodedArg, Recording, record, take_recording};
    pub use crate::raster::{LoopKernel, LoopOutput, TAIL_FLOOR};

    use spinext_core::layout::{
        BATCH_PIECE_MAX_BITS, BatchItem, COUNT_ROWS, COUNT_TOTAL, FrameKey, KEY_SORT_LO,
        MAX_KEY_CAPACITY, PlaceItem, Segment, TileRange, record_words,
    };
    use spinext_core::{Error, Frame, SurfaceSize, Target, TileSize};

    use super::{MetalRenderer, Persistent, write_image_rows};
    use crate::batch_hooks::{BatchStageTimes, BatchStages};
    use crate::kernels::{
        CompositeBindings, ImageBindings, KeyShifts, PlaceBindings, Skip, candidates,
        composite_params, place_params, place_scratch, segment_params, upload, values_of,
    };
    use crate::metal::{commit_and_wait, read_shared, read_shared_range};
    use crate::model::batch::{BatchRun, FillSegments};
    use crate::model::composite::CompositeInputs;
    use crate::model::image::ImageInputs;
    use crate::model::place::{Damage, FrameTables, Placed};
    use crate::model::pool::{PoolBuffers, PoolView};
    use crate::model::rasterize::RasterBuffers;
    use crate::msl::{NO_STATS, RC_WORDS};

    use core::cell::RefCell;
    use core::ptr::NonNull;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_foundation::NSRange;
    use objc2_metal::{
        MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommonCounterSetTimestamp,
        MTLComputeCommandEncoder, MTLComputePassDescriptor, MTLCounterErrorValue,
        MTLCounterSampleBuffer, MTLCounterSampleBufferDescriptor, MTLCounterSamplingPoint,
        MTLCounterSet, MTLDevice, MTLSize, MTLStorageMode,
    };

    use crate::metal::{Buffer, CommandBuffer, Device, Pipeline, compile, pipeline};

    /// Which stages run on the GPU: a suffix of the pipeline (design/006,
    /// "Feeding stages from the model during bring-up"). For the stages
    /// not selected the staged model writes their output into the same
    /// Metal buffers the GPU stages read.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Stages {
        /// Segment and composite on the GPU; place, sort and rasterize
        /// on the model.
        Composite,
        /// Sort, segment and composite on the GPU; place and rasterize on
        /// the model.
        Sort,
        /// Place, sort, segment and composite on the GPU; rasterize on
        /// the model.
        Place,
        /// Every stage on the GPU, rasterize included: the default.
        All,
    }

    /// The element type of the composite kernel's stack levels, with its
    /// blend functions (`composite.metal`): the exact mode, which every
    /// renderer uses unless [`Hooks::set_level_type`] changes it,
    /// and two variants for timing only (design/006, "What S4's report
    /// must show" item 9). A renderer with a variant does not render as
    /// SPEC requires: no test runs one and its pixels are not compared
    /// with `cpu`'s.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum LevelType {
        /// Four premultiplied bytes per level, as SPEC section 6 requires.
        Exact,
        /// 16 bits per channel, rounded to 8 bits once when stored.
        Int16,
        /// `half` per channel in [0, 1], rounded to 8 bits once when
        /// stored.
        Float16,
    }

    /// A weak reference to a renderer's command queue.
    pub struct QueueWeak(
        objc2::rc::Weak<objc2::runtime::ProtocolObject<dyn objc2_metal::MTLCommandQueue>>,
    );

    impl QueueWeak {
        /// Whether the queue has not been freed.
        pub fn is_alive(&self) -> bool {
            self.0.load().is_some()
        }
    }

    impl core::fmt::Debug for QueueWeak {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            write!(f, "QueueWeak {{ alive: {} }}", self.is_alive())
        }
    }

    /// The passes over every render since the renderer was made.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PassLog {
        /// Render passes run: one per band.
        pub passes: u32,
        /// Renders drawn in more than one band.
        pub banded_renders: u32,
    }

    /// What the last render did (design/007, "Rules every stage obeys"):
    /// counted from the start of each `render()`, `render_in_place()` and
    /// `render_unchecked()` call to its end, the flush of the queue it
    /// makes included except in `compute_passes`, and reset at the start
    /// of the next. A token's own wait ([`super::InPlace::wait`]) is not
    /// counted.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FrameLog {
        /// Metal buffers created: persistent buffers made or grown, the
        /// target buffer made for a new surface size.
        pub buffers_created: u32,
        /// Bytes the CPU wrote into Metal buffers: frame tables,
        /// parameters, zeroed counts, raster pool uploads.
        pub bytes_uploaded: u64,
        /// Command buffers committed: the frame's, which holds its flush,
        /// and those a chunked fill's rasterizing takes (or, below
        /// [`Stages::Place`], the flush's own).
        pub command_buffers: u32,
        /// Waits that blocked for a command buffer: the render's own,
        /// waits for an earlier render still running, and for an earlier
        /// flush still running when the render flushes while both staging
        /// sets are busy (the older set's).
        pub waits: u32,
        /// Compute passes (compute command encoders) the frame's own
        /// stages encoded, the probe's markers included. The passes of a
        /// flush the render carried are not included: they are in
        /// [`Hooks::flush_log`]'s [`FlushLog::compute_passes`].
        pub compute_passes: u32,
        /// Bytes the CPU read from buffers the GPU wrote, at every read
        /// the call made, a flush it carried included: the copy of the
        /// damaged tiles back into the `Target` (`render()`,
        /// `render_unchecked()`); the error words of the counts buffers,
        /// 4 bytes per pass, of the render's own passes (`render()`) and
        /// of each reclaimed frame slot whose last render was in place;
        /// below [`Stages::Place`], the pool's headers, row words and
        /// state, which the model reads; the counts word a chunked fill
        /// waits for; and the probe's key counts and samples, of the
        /// render's own passes (`render()`, `render_unchecked()`) and of
        /// an in-place render whose frame slot the call reclaims while
        /// its entry is open ([`Probe`]); and design/017's `RC_OVERFLOW`
        /// words, 4 bytes per flat chain, of each staging set the call
        /// finds complete with its flat counts rows unread, and 4 bytes per
        /// chunk of each chunked fill it finds complete and unread; and 4
        /// bytes per prepared chain whose word is unread, of every staging
        /// set complete when the call learns the pool, and of the set that a
        /// flush with chains it carries takes, no other. A
        /// steady `render_in_place()` reads only the error words of the
        /// frame slot it reuses when an in-place render last used it and
        /// has not been reclaimed: 4 bytes for that render's one pass, else
        /// 0.
        pub bytes_read_back: u64,
        /// Waits made for a command buffer, each counted whether or not
        /// it blocked: every reclaimed frame slot holding a render, every
        /// flush waited for, the render's own wait in `render()`, and the
        /// waits of rasterizing below [`Stages::Place`] or in chunks.
        /// [`Self::waits`] counts those of them that blocked.
        pub waits_made: u32,
    }

    /// Every output buffer of the rasterize stage for one fill.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct RasterizeOutput {
        /// The piece buffer after emit, as `PIECE_KEY` words: the model's
        /// `rasterize::emit_pieces`.
        pub pieces: Vec<u64>,
        /// The pieces after the piece sort: `rasterize::sort_pieces`.
        pub sorted_pieces: Vec<u64>,
        /// The entry list, row table and header after reduce, with
        /// `entry_base` and `row_base` 0: `rasterize::reduce`.
        pub raster: RasterBuffers,
    }

    /// What [`Hooks::run_rasterize_guarded`] reads back.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct GuardedRasterize {
        /// [`Hooks::run_rasterize`]'s output, of the pieces the reserve
        /// holds.
        pub output: RasterizeOutput,
        /// The counts words after the reduce: `RC_KEYS` the keys kept,
        /// `RC_OVERFLOW` 1 when the emit clamped them.
        pub rc: [u32; RC_WORDS],
        /// The keys reserved: min(the bound, the reserve given).
        pub reserved: u32,
        /// Every word past the keys reserved as written before the run,
        /// after the emit, the sort and the reduce, in both key buffers:
        /// they hold the unforced bound's keys and guard words after them,
        /// so that a key written past the reserve lands in one.
        pub guards_intact: bool,
    }

    /// design/017: what [`Hooks::run_flat_chains`] reads back.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct FlatChainsOutput {
        /// [`Hooks::run_flat_stage`]'s output for the same pairs.
        pub stage: crate::model::flat::FlatStageOutput,
        /// Per chain, its counts words after its sort.
        pub rc: Vec<[u32; RC_WORDS]>,
        /// Per chain, its keys after its sort, to `RC_KEYS`.
        pub keys: Vec<Vec<u64>>,
        /// Every guard word as written.
        pub guards_intact: bool,
    }

    /// design/017: the arena's capacity and counts, in u32 words; counts
    /// since the renderer was made.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ArenaLog {
        /// The buffer's capacity.
        pub words: u64,
        /// Words appended: the next base.
        pub end: u64,
        /// Words of paths not released.
        pub live: u64,
        /// Words of released paths.
        pub holes: u64,
        /// Replacements by a buffer of twice the size.
        pub growths: u32,
        /// Compactions.
        pub compactions: u32,
    }

    /// The test hooks of [`MetalRenderer`]: the seam through which the
    /// tests and the timing programs drive one stage alone, force a
    /// capacity, and read the logs, the statistics read back from the GPU
    /// and the timing probe. Not a stable interface: what a production
    /// caller observes is designed apart from these seams. Each method
    /// forwards to the renderer's crate-private method of the same name.
    ///
    /// A hook is reached only with this trait imported:
    ///
    /// ```compile_fail,E0624
    /// use spinext_metal::renderer::MetalRenderer;
    ///
    /// fn log(r: &MetalRenderer) -> spinext_metal::renderer::testing::FrameLog {
    ///     r.frame_log()
    /// }
    /// ```
    ///
    /// ```no_run
    /// use spinext_metal::renderer::MetalRenderer;
    /// use spinext_metal::renderer::testing::Hooks;
    ///
    /// fn log(r: &MetalRenderer) -> spinext_metal::renderer::testing::FrameLog {
    ///     r.frame_log()
    /// }
    /// let r = MetalRenderer::new().expect("a Metal device");
    /// let _ = log(&r);
    /// ```
    ///
    /// Mutation checked: with the inherent `frame_log()` made `pub`, the
    /// `compile_fail` example compiles and fails as a test.
    pub trait Hooks: Sized {
        /// [`MetalRenderer::new`] with only `stages` on the GPU. `None`
        /// when there is no default device.
        ///
        /// # Panics
        ///
        /// If the sorter cannot be created.
        fn with_stages(stages: Stages) -> Option<Self>;

        /// Recompiles the composite kernel with level type `level`, for
        /// timing only ([`LevelType`]); later renders composite with it.
        /// A render already committed keeps the pipeline it was encoded
        /// with (its command buffer holds it).
        ///
        /// # Panics
        ///
        /// If the kernel does not compile, cannot run T² = 256 threads per
        /// threadgroup or needs more than 16 KB of threadgroup memory.
        fn set_level_type(&mut self, level: LevelType);

        /// Whether the renderer's command queue is still alive, through a
        /// weak reference taken now: once the renderer is dropped, nothing
        /// may keep the queue (a GPU context) alive.
        fn queue_weak(&self) -> QueueWeak;

        /// The passes since the renderer was made.
        fn pass_log(&self) -> PassLog;

        /// What the last render did: buffers created, bytes uploaded,
        /// command buffers, waits, compute passes, bytes read back and
        /// waits made.
        fn frame_log(&self) -> FrameLog;

        /// Renders as `render()` does but without `validate_render()`, for
        /// frames built past validation (a chain of groups deeper than R7
        /// allows), and without panicking on the error word: returns the
        /// counts buffer's error word, non-zero when a kernel stopped on
        /// an internal error such as a push beyond `MAX_LEVELS` levels.
        /// Writes only pixels of D_T into `target`, whose values are
        /// unspecified when the error word is set; writes no byte outside
        /// the target buffer. Every raster the frame names must be held.
        fn render_unchecked(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> u32;

        /// Sets (`on`) or clears the forced error word: while set, every
        /// pass of a render starts with its counts buffer's error word set,
        /// as a kernel sets it on an internal error, so that the paths
        /// that read the word see it set: `render()` panics, and so does an
        /// [`super::InPlace`]'s wait, or a later render that reclaims the
        /// in-place render's frame slot first.
        fn force_error_word(&mut self, on: bool);

        /// The rasterize stage alone on the GPU: count, scan and emit the
        /// pieces of `segments`, sort them and reduce them under fill
        /// rule `rule` (`RULE_NON_ZERO` or `RULE_EVEN_ODD`). Holds no
        /// raster afterwards.
        ///
        /// A fill rasterized in chunks (see [`Self::force_piece_capacity`])
        /// returns every chunk's pieces after emit in order, which is the
        /// unchunked order, and each chunk's sorted pieces one chunk after
        /// another, which is not the unchunked sort.
        ///
        /// # Panics
        ///
        /// At a selection without the sort on the GPU, or if an emit found
        /// more pieces than its reserve (see [`Self::force_fill_reserve`]).
        fn run_rasterize(&mut self, segments: &[Segment], rule: u32) -> RasterizeOutput;

        /// [`Self::run_rasterize`] unchunked, whatever the piece capacity,
        /// into key buffers of its own with guard words past the keys
        /// reserved, min(the fill's bound, `reserve`) of them (`u32::MAX`
        /// for the bound). An emit that finds more keeps the first of them
        /// and says so in the counts words returned; it does not panic.
        ///
        /// # Panics
        ///
        /// If `reserve` is 0, if the fill's bound exceeds the piece
        /// capacity a renderer starts with, or at a selection without the
        /// sort on the GPU.
        fn run_rasterize_guarded(
            &mut self,
            segments: &[Segment],
            rule: u32,
            reserve: u32,
        ) -> GuardedRasterize;

        /// Each fill or chunk the per-fill kernels rasterize reserves
        /// min(its bound, `pieces`) keys, the cap its kernels take; fills
        /// are still cut into chunks by their bound. `u32::MAX` restores.
        /// An emit that finds more is an error: [`Self::run_rasterize`]
        /// panics, and for a chunked fill placed in the pool the renderer
        /// adds one per chunk to [`Self::bound_overflows`] and panics where
        /// it reads the words.
        ///
        /// # Panics
        ///
        /// If `pieces` is 0.
        fn force_fill_reserve(&mut self, pieces: u32);

        /// Each prepared (not flat) chain a later flush makes reserves
        /// min(its bound, `pieces`) keys, for its buffers and its kernels'
        /// caps alike; chains are still cut by their bounds. `u32::MAX`
        /// restores. An emit that finds more is an error: the renderer adds
        /// one per chain to [`Self::bound_overflows`] and panics where it
        /// reads the words, with the text of [`Self::force_fill_reserve`]'s
        /// panic: at `flush()`, `raster_value()`, a `release()` or a due
        /// compaction that learns the pool, a render below
        /// [`Stages::Place`], the flush with chains that takes the chain's
        /// staging set next (a flush that takes another set does not read
        /// it), or the renderer's drop if the chain is complete by then.
        ///
        /// # Panics
        ///
        /// If `pieces` is 0.
        fn force_chain_reserve(&mut self, pieces: u32);

        /// One rasterize kernel whose loop length an earlier kernel writes
        /// (`raster_run_sums()`, `raster_rows()`, `batch_prefix()` or the
        /// scan), run alone on the GPU on the words `kernel` gives and the
        /// counts buffer `rc`: its buffers made as the reduce or the chain
        /// makes them for key bound `bound`, its parameters holding the
        /// CPU's bounds for `bound`. Returns the command buffer's result and
        /// what the kernel wrote ([`LoopOutput`]).
        ///
        /// # Panics
        ///
        /// If an input vector exceeds its buffer; if the scan's `len_word`
        /// or `total_word` is not below `RC_LOOP_WORDS`, or they are equal; if
        /// an `entry_fill` value is not 0, the batch's one fill. The kernels
        /// do not clamp these words, which index the counts buffer and the
        /// fill's scratch words, so the hook checks them before it makes
        /// any buffer.
        fn run_loop_kernel(
            &mut self,
            kernel: &LoopKernel,
            bound: usize,
            rc: [u32; RC_WORDS],
        ) -> LoopOutput;

        /// Forces the piece capacity: a fill whose pieces' bound exceeds
        /// `pieces` is rasterized on the GPU in chunks of segments whose
        /// bound is at most `pieces` (a chunk holds at least one segment).
        ///
        /// # Panics
        ///
        /// If `pieces` is 0 or above `MAX_KEY_CAPACITY`.
        fn force_piece_capacity(&mut self, pieces: u32);

        /// Forces the most bits a chain's piece key may give its widths
        /// (fill, row and column), in place of `BATCH_PIECE_MAX_BITS`: a
        /// flush ends a chain before the fill that would take the widths
        /// past `bits`, so that the cut on widths runs on small scenes. A
        /// chain holds at least one fill, whatever its widths.
        ///
        /// # Panics
        ///
        /// If `bits` is above `BATCH_PIECE_MAX_BITS`.
        fn force_piece_bits(&mut self, bits: u32);

        /// The chunks the last rasterize on the GPU took; 0 before the
        /// first. A flush counts as rasterizing its fills in the order they
        /// run, the fills over the piece capacity first, then the chains:
        /// its chunks for a fill over the capacity, 1 for a fill in a
        /// chain.
        fn rasterize_chunks(&self) -> u32;

        /// The place stage alone on the GPU, as the model's
        /// `place::place`: from the place items, frame tables, a raster
        /// pool and the damage, the keys and records written below
        /// `capacity` (the first min(total, capacity) of each) and the
        /// counts buffer (true total, error word 0, per-tile-row counts).
        fn run_place(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            capacity: u32,
        ) -> Placed;

        /// The sort stage alone on the GPU, as the model's
        /// `sort::sort_keys`: `keys` sorted stably on bits `KEY_SORT_LO`
        /// to 63 by `sort_indirect`, the count read on the GPU.
        ///
        /// # Panics
        ///
        /// At a selection without the sort on the GPU, or for more than
        /// `MAX_KEY_CAPACITY` keys.
        fn run_sort(&mut self, keys: &[u64]) -> Vec<u64>;

        /// The segment kernel alone on the GPU, as the model's
        /// `sort::segment`: one range per tile of D_T's box, every range
        /// (0, 0) when `total` exceeds the keys given (an overflowed
        /// pass).
        fn run_segment(&mut self, sorted: &[u64], damage: &Damage, total: u32) -> Vec<TileRange>;

        /// The composite kernel alone on the GPU, as the model's
        /// `composite::composite` at `Rgba8`: `target` (W × H `RGBA8`
        /// words) is uploaded, composite writes the pixels of every
        /// damaged tile and no other, and the target buffer is read back
        /// into `target`; `counts` likewise, composite setting its error
        /// word on a push beyond `MAX_LEVELS`. Writes nothing when the
        /// count buffer's total exceeds the sorted keys given.
        fn run_composite(
            &mut self,
            inputs: &CompositeInputs<'_>,
            target: &mut [u32],
            counts: &mut [u32],
        );

        /// Starts recording every render ([`Probe`]), with GPU
        /// timestamps at the stage boundaries when `stages`; replaces an
        /// earlier probe and its record. Fails, recording nothing, when
        /// `stages` and the device cannot sample them.
        fn set_probe(&mut self, stages: bool) -> Result<(), String>;

        /// Stops recording; drops the record.
        fn clear_probe(&mut self);

        /// The renders recorded since the probe was set and not yet
        /// returned, oldest first (in the order they were issued), one
        /// entry per render ([`RenderTimes`]), up to but not including the
        /// first render in place whose command buffer has not completed at
        /// this call (checked without waiting): that render and every
        /// later one are returned by a later call. So after
        /// [`super::InPlace::wait`] on the token of the last render issued,
        /// or after a `render()`, every render recorded is returned. Empty
        /// without a probe. Reads the key counts and samples of the
        /// renders in place it completes ([`Probe`]), and waits for
        /// nothing.
        fn take_render_times(&mut self) -> Vec<RenderTimes>;

        /// design/019 (section 6): the flushes committed in command
        /// buffers of their own while a probe is set ([`FlushTimes`]),
        /// oldest first, up to the first not complete at this call (one
        /// poll, no wait); those returned are removed. Empty without a
        /// probe.
        fn take_flush_times(&mut self) -> Vec<FlushTimes>;

        /// design/019 (sections 1 and 6, step f2): turns early flushes on
        /// or off, overriding the default: on, unless the piece capacity
        /// or the key width limit has been forced
        /// ([`Self::force_piece_capacity`], [`Self::force_piece_bits`]).
        fn set_early(&mut self, on: bool);

        /// design/019 (sections 2 and 6, step f2): holds early staging set
        /// `k` busy (`held`) or releases it, so that an early flush that
        /// would write it is deferred without a race.
        ///
        /// # Panics
        ///
        /// If `k` is not below [`EARLY_SETS`].
        ///
        /// [`EARLY_SETS`]: crate::model::timeline::EARLY_SETS
        fn hold_early_set(&mut self, k: usize, held: bool);

        /// design/019 (section 6, step f2): each early staging set's table
        /// bytes, 0 for a set not made.
        fn early_set_bytes(&self) -> [u64; crate::model::timeline::EARLY_SETS];

        /// design/019 (sections 1 and 6, step f3): sets the tail floor,
        /// in place of [`TAIL_FLOOR`]: the piece bound of the queue at
        /// or above which the end of a batch call makes T2's early
        /// flush; `u32::MAX`: no T2.
        fn set_tail_floor(&mut self, pieces: u32);

        /// The target buffer `token` refers to: the renderer's target
        /// buffer when the render was issued (a later size change makes the
        /// renderer a new one; the token keeps its own), W × H `RGBA8`
        /// pixels laid out as [`super::InPlace::pixels`] returns them.
        /// Borrowed for as long as the token lives, which holds it. Its
        /// contents are the pixels `pixels()` would return once
        /// [`super::InPlace::wait`] has returned and every render issued
        /// into it up to the read has completed; a render issued later
        /// writes it on the GPU, so a read meanwhile sees a mix. Nothing
        /// may be written to it. Never polls: a failure not yet seen is
        /// for the wait to find.
        ///
        /// # Panics
        ///
        /// Where [`Self::try_in_place_buffer`] fails.
        fn in_place_buffer<'a>(&self, token: &'a super::InPlace) -> &'a Buffer;

        /// [`Self::in_place_buffer`], with [`Error::GpuFailed`] where
        /// [`super::InPlace::try_wait`] would give it without waiting
        /// (design/030).
        fn try_in_place_buffer<'a>(&self, token: &'a super::InPlace) -> Result<&'a Buffer, Error>;

        /// design/030 (section 5, hook 1): the `n`-th command buffer the
        /// renderer commits from now, from 1, is reported ended in error
        /// once it has finished; it runs as any other. Those without a
        /// value count too, but for the ones only a test hook commits. 0
        /// takes back a request whose command buffer is not yet committed,
        /// and a second call replaces it.
        fn fail_commit(&mut self, n: u64);

        /// design/030 (section 5, hook 2): whether each later
        /// [`super::MetalRenderer::recover`] that ends a failure, once
        /// nothing is in flight and before it drops them, overwrites the
        /// raster pool with its state, the arena, the image pool and the
        /// target buffer with a pattern, and the renders' error words and
        /// the unread overflow words (of flat rows, prepared chains and
        /// chunked fills) with 1. So the loss a failure may
        /// mean is real. It waits for nothing itself. A token not lost
        /// reads the pattern too, from the target buffer it holds.
        fn lose_at_recovery(&mut self, on: bool);

        /// The Metal device the renderer runs on, whose objects its
        /// buffers and command queue are.
        fn device(&self) -> &Device;

        /// What the last render did with keys.
        fn key_log(&self) -> KeyLog;

        /// Forces the most keys one pass holds to `max`, in place of
        /// `MAX_KEY_CAPACITY`, so that frames whose candidates exceed it
        /// render in bands. Every tile of every frame rendered must meet at
        /// most `max` place items.
        ///
        /// # Panics
        ///
        /// If `max` is 0 or above `MAX_KEY_CAPACITY`.
        fn force_key_capacity(&mut self, max: u32);

        /// The place stage alone on the GPU on packed keys, as the model's
        /// `packed::place_packed`: the keys, records and counts buffer.
        fn run_place_packed(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            key: FrameKey,
        ) -> Placed;

        /// The sort stage alone on the GPU on packed keys, as the model's
        /// `packed::sort_packed`: `sort_indirect` on bits `key.lo()` to 63,
        /// the count read on the GPU.
        ///
        /// # Panics
        ///
        /// At a selection without the sort on the GPU, or for more than
        /// `MAX_KEY_CAPACITY` keys.
        fn run_sort_packed(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64>;

        /// The frame's sort alone on the GPU, as a frame's pass runs it:
        /// `keys` loaded into the sort's buffer `A` and sorted by
        /// `sort_indirect` on bits [`super::frame_sort_lo`]`(key)` to 63
        /// (nothing when that is 64), the count read on the GPU. Its bytes
        /// are the model's `packed::sort_frame`.
        ///
        /// # Panics
        ///
        /// At a selection without the sort on the GPU, or for more than
        /// `MAX_KEY_CAPACITY` keys.
        fn run_sort_frame(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64>;

        /// The segment kernel alone on the GPU on packed keys, as the model's
        /// `packed::segment_packed`.
        fn run_segment_packed(
            &mut self,
            sorted: &[u64],
            damage: &Damage,
            key: FrameKey,
        ) -> Vec<TileRange>;

        /// The composite kernel alone on the GPU on packed keys, as the
        /// model's `packed::composite_packed` at `Rgba8`: `target` and
        /// `counts` are uploaded, written and read back.
        fn run_composite_packed(
            &mut self,
            inputs: &CompositeInputs<'_>,
            key: FrameKey,
            target: &mut [u32],
            counts: &mut [u32],
        );

        /// The keys the opaque skip left out of the last `render`,
        /// `render_unchecked` or `render_in_place`: the sum over its passes
        /// of [`crate::model::solid::keys_skipped`] for each pass. 0 after a
        /// render with no damaged tile. Waits for every render still
        /// running first.
        fn keys_skipped(&mut self) -> u64;

        /// The keys place marked solid in the last render, over all its
        /// passes, as [`Self::keys_skipped`] counts them: the sum of
        /// [`crate::model::solid::solid_keys`] for each pass. Waits for
        /// every render still running first.
        fn solid_keys(&mut self) -> u64;

        /// The place stage alone on the GPU on packed keys with the solid
        /// mark, as the model's `solid::place_solid`: the keys, records and
        /// counts buffer.
        #[expect(
            clippy::too_many_arguments,
            reason = "run_place's inputs, the surface and the key"
        )]
        fn run_place_solid(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            size: SurfaceSize,
            key: FrameKey,
        ) -> Placed;

        /// The segment kernel alone on the GPU on packed keys with the opaque
        /// skip, as the model's `solid::segment_solid`: `records` are place's
        /// records, marked.
        fn run_segment_solid(
            &mut self,
            sorted: &[u64],
            records: &[u32],
            damage: &Damage,
            key: FrameKey,
            tile: TileSize,
        ) -> Vec<TileRange>;

        /// What the last group of flushes did (design/019, section 7): its
        /// early flushes and the flush that closed it, summed; see
        /// [`FlushLog`].
        fn flush_log(&self) -> FlushLog;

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
        fn run_batch(&mut self, fills: &[FillSegments<'_>], pool: &mut PoolBuffers) -> BatchRun;

        /// [`Self::run_batch`], also returning, read back from the GPU's
        /// buffers after the chain, the item table (design/008) and the count
        /// step's output, one word per item: its number of pieces.
        ///
        /// # Panics
        ///
        /// As [`Self::run_batch`].
        fn run_batch_items(
            &mut self,
            fills: &[FillSegments<'_>],
            pool: &mut PoolBuffers,
        ) -> (BatchRun, Vec<BatchItem>, Vec<u32>);

        /// The renderer's pool read back, after waiting for work already
        /// committed (the queue is not flushed): entries to
        /// `state.entry_end`, row words to `state.row_end`, and the headers of
        /// slots 0 to the highest slot ever assigned. A released slot's
        /// header is unspecified.
        fn pool(&mut self) -> PoolBuffers;

        /// The pool's capacity and counts.
        fn pool_log(&self) -> PoolLog;

        /// The CPU's current estimate of the pool's ends, entries and row
        /// words: an upper bound that the growth of the next flush starts
        /// from, exact only after a read-back. Waits for nothing and reads
        /// nothing back.
        fn pool_estimated_ends(&self) -> (u64, u64);

        /// Sets the pool's capacity, so that growth runs on small scenes:
        /// `entries` entries, `row_words` row words and as many header slots
        /// as row words, from which each grows by doubling.
        ///
        /// # Panics
        ///
        /// If the renderer has ever queued a fill, or either is 0.
        fn force_pool_capacity(&mut self, entries: u32, row_words: u32);

        /// Flushes the queue, then compacts the pool whatever its holes, in a
        /// command buffer of its own, and waits. Every held raster keeps its
        /// value; the pool's ends become its live size. The compaction does not
        /// change [`Self::flush_log`].
        ///
        /// # Panics
        ///
        /// As a render does, on an internal error.
        fn force_compaction(&mut self);

        /// Flushes the queue as a render's flush would without a render: one
        /// command buffer of its own, committed, not waited for (a later
        /// flush waits for it only when both staging sets are busy and its
        /// set is the older; a read waits for its own raster's). For timing
        /// the flush's CPU part apart from the render's.
        fn flush_no_wait(&mut self);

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
        fn time_queue_parts(
            fills: &[spinext_core::PreparedFill],
            segments: &mut Vec<spinext_core::layout::Segment>,
            items: &mut Vec<BatchItem>,
        ) -> [f64; 3];

        /// Stages `fills` as one batch into an empty pool for
        /// [`Self::time_batch_stages`]: the CPU's tables as
        /// [`crate::model::batch::batch_tables`] makes them, and every buffer
        /// the chain uses, sized as the flush sizes them.
        ///
        /// # Panics
        ///
        /// If the batch's piece bound exceeds `MAX_KEY_CAPACITY`, or the
        /// renderer has no sort on the GPU.
        fn batch_stages(&mut self, fills: &[FillSegments<'_>]) -> BatchStages;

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
        fn time_batch_stages(&mut self, s: &mut BatchStages) -> BatchStageTimes;

        /// What [`Self::time_batch_stages`] of `s` wrote: the pieces after
        /// emit of the last run after `BatchStages::keep_pieces()`, the pieces
        /// after the last run's sort, and its pool (entries to
        /// `state.entry_end`, row words to `state.row_end`, the batch's
        /// headers), as [`Self::run_batch`] returns them for the same fills
        /// into an empty pool.
        fn batch_stages_output(&self, s: &BatchStages) -> (Vec<u64>, Vec<u64>, PoolBuffers);

        /// Flushes the queue, then compacts the pool whatever its holes, as
        /// [`Self::force_compaction`] does, and returns the compaction's
        /// command buffer's GPU time in seconds.
        ///
        /// # Panics
        ///
        /// As [`Self::force_compaction`].
        fn time_compaction(&mut self) -> f64;

        /// design/017: runs `validate_flat` and `validate_placed` on every
        /// pair and panics on a failure (no kernel sees a `Placed` past
        /// G6: `long` overflow is undefined in MSL); uploads the paths to a
        /// fresh arena, writes `flat_tables`' tables (under the forced
        /// reserve) with the renderer's own writer, runs `flat_transform`
        /// and per chain the scan and `flat_expand` alone, and reads
        /// everything back. Every buffer is cleared first and has 64 guard
        /// words past its used length; panics if a guard word changed.
        fn run_flat_stage(
            &mut self,
            fills: &[(&spinext_core::FlatPath, spinext_core::Placed)],
            chains: &[usize],
        ) -> crate::model::flat::FlatStageOutput;

        /// design/017: [`Self::run_flat_stage`], then each chain's twenty
        /// dispatches and its sort into a scratch pool; keys, chain scratch
        /// and the pool's reserved range also get 64 guard words.
        fn run_flat_chains(
            &mut self,
            fills: &[(&spinext_core::FlatPath, spinext_core::Placed)],
            chains: &[usize],
        ) -> FlatChainsOutput;

        /// design/017: each flat chain's reserve becomes min(Σ P, `pieces`)
        /// keys and min(Σ I, `items`) items, for its buffers and its
        /// kernels' caps alike; chains are still cut by Σ P. (u32::MAX,
        /// u32::MAX) restores.
        ///
        /// # Panics
        ///
        /// If either is 0.
        fn force_flat_reserve(&mut self, pieces: u32, items: u32);

        /// design/017: the flat chains' overflow words read since the
        /// renderer was made ("Reporting"), those of the prepared chains,
        /// and those of the chunks of fills rasterized in chunks into the
        /// pool.
        fn bound_overflows(&self) -> u64;

        /// design/017: the arena's capacity and counts.
        fn arena_log(&self) -> ArenaLog;

        /// design/017: the next `FlatId` issued becomes `next`.
        fn force_next_flat_id(&mut self, next: u32);
    }

    impl Hooks for MetalRenderer {
        fn with_stages(stages: Stages) -> Option<Self> {
            MetalRenderer::with_stages(stages)
        }

        fn set_level_type(&mut self, level: LevelType) {
            MetalRenderer::set_level_type(self, level)
        }

        fn queue_weak(&self) -> QueueWeak {
            MetalRenderer::queue_weak(self)
        }

        fn pass_log(&self) -> PassLog {
            MetalRenderer::pass_log(self)
        }

        fn frame_log(&self) -> FrameLog {
            MetalRenderer::frame_log(self)
        }

        fn render_unchecked(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> u32 {
            MetalRenderer::render_unchecked(self, frame, tile, target)
        }

        fn force_error_word(&mut self, on: bool) {
            MetalRenderer::force_error_word(self, on)
        }

        fn run_rasterize(&mut self, segments: &[Segment], rule: u32) -> RasterizeOutput {
            MetalRenderer::run_rasterize(self, segments, rule)
        }

        fn run_rasterize_guarded(
            &mut self,
            segments: &[Segment],
            rule: u32,
            reserve: u32,
        ) -> GuardedRasterize {
            MetalRenderer::run_rasterize_guarded(self, segments, rule, reserve)
        }

        fn force_fill_reserve(&mut self, pieces: u32) {
            MetalRenderer::force_fill_reserve(self, pieces)
        }

        fn force_chain_reserve(&mut self, pieces: u32) {
            assert!(pieces > 0, "a forced chain reserve of no keys");
            self.chain_reserve = pieces;
        }

        fn run_loop_kernel(
            &mut self,
            kernel: &LoopKernel,
            bound: usize,
            rc: [u32; RC_WORDS],
        ) -> LoopOutput {
            MetalRenderer::run_loop_kernel(self, kernel, bound, rc)
        }

        fn force_piece_capacity(&mut self, pieces: u32) {
            MetalRenderer::force_piece_capacity(self, pieces)
        }

        fn force_piece_bits(&mut self, bits: u32) {
            MetalRenderer::force_piece_bits(self, bits)
        }

        fn rasterize_chunks(&self) -> u32 {
            MetalRenderer::rasterize_chunks(self)
        }

        fn run_place(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            capacity: u32,
        ) -> Placed {
            MetalRenderer::run_place(self, items, tables, pool, damage, tile, capacity)
        }

        fn run_sort(&mut self, keys: &[u64]) -> Vec<u64> {
            MetalRenderer::run_sort(self, keys)
        }

        fn run_segment(&mut self, sorted: &[u64], damage: &Damage, total: u32) -> Vec<TileRange> {
            MetalRenderer::run_segment(self, sorted, damage, total)
        }

        fn run_composite(
            &mut self,
            inputs: &CompositeInputs<'_>,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            MetalRenderer::run_composite(self, inputs, target, counts)
        }

        fn set_probe(&mut self, stages: bool) -> Result<(), String> {
            MetalRenderer::set_probe(self, stages)
        }

        fn clear_probe(&mut self) {
            MetalRenderer::clear_probe(self)
        }

        fn take_render_times(&mut self) -> Vec<RenderTimes> {
            MetalRenderer::take_render_times(self)
        }

        fn take_flush_times(&mut self) -> Vec<FlushTimes> {
            MetalRenderer::take_flush_times(self)
        }

        fn set_early(&mut self, on: bool) {
            MetalRenderer::set_early(self, on)
        }

        fn hold_early_set(&mut self, k: usize, held: bool) {
            MetalRenderer::hold_early_set(self, k, held)
        }

        fn early_set_bytes(&self) -> [u64; crate::model::timeline::EARLY_SETS] {
            MetalRenderer::early_set_bytes(self)
        }

        fn set_tail_floor(&mut self, pieces: u32) {
            MetalRenderer::set_tail_floor(self, pieces)
        }

        fn in_place_buffer<'a>(&self, token: &'a super::InPlace) -> &'a Buffer {
            MetalRenderer::in_place_buffer(self, token)
        }

        fn try_in_place_buffer<'a>(&self, token: &'a super::InPlace) -> Result<&'a Buffer, Error> {
            MetalRenderer::try_in_place_buffer(self, token)
        }

        fn fail_commit(&mut self, n: u64) {
            MetalRenderer::fail_commit(self, n)
        }

        fn lose_at_recovery(&mut self, on: bool) {
            MetalRenderer::lose_at_recovery(self, on)
        }

        fn device(&self) -> &Device {
            MetalRenderer::device(self)
        }

        fn key_log(&self) -> KeyLog {
            MetalRenderer::key_log(self)
        }

        fn force_key_capacity(&mut self, max: u32) {
            MetalRenderer::force_key_capacity(self, max)
        }

        fn run_place_packed(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            key: FrameKey,
        ) -> Placed {
            MetalRenderer::run_place_packed(self, items, tables, pool, damage, tile, key)
        }

        fn run_sort_packed(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64> {
            MetalRenderer::run_sort_packed(self, keys, key)
        }

        fn run_sort_frame(&mut self, keys: &[u64], key: FrameKey) -> Vec<u64> {
            MetalRenderer::run_sort_frame(self, keys, key)
        }

        fn run_segment_packed(
            &mut self,
            sorted: &[u64],
            damage: &Damage,
            key: FrameKey,
        ) -> Vec<TileRange> {
            MetalRenderer::run_segment_packed(self, sorted, damage, key)
        }

        fn run_composite_packed(
            &mut self,
            inputs: &CompositeInputs<'_>,
            key: FrameKey,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            MetalRenderer::run_composite_packed(self, inputs, key, target, counts)
        }

        fn keys_skipped(&mut self) -> u64 {
            MetalRenderer::keys_skipped(self)
        }

        fn solid_keys(&mut self) -> u64 {
            MetalRenderer::solid_keys(self)
        }

        fn run_place_solid(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            size: SurfaceSize,
            key: FrameKey,
        ) -> Placed {
            MetalRenderer::run_place_solid(self, items, tables, pool, damage, tile, size, key)
        }

        fn run_segment_solid(
            &mut self,
            sorted: &[u64],
            records: &[u32],
            damage: &Damage,
            key: FrameKey,
            tile: TileSize,
        ) -> Vec<TileRange> {
            MetalRenderer::run_segment_solid(self, sorted, records, damage, key, tile)
        }

        fn flush_log(&self) -> FlushLog {
            MetalRenderer::flush_log(self)
        }

        fn run_batch(&mut self, fills: &[FillSegments<'_>], pool: &mut PoolBuffers) -> BatchRun {
            MetalRenderer::run_batch(self, fills, pool)
        }

        fn run_batch_items(
            &mut self,
            fills: &[FillSegments<'_>],
            pool: &mut PoolBuffers,
        ) -> (BatchRun, Vec<BatchItem>, Vec<u32>) {
            MetalRenderer::run_batch_items(self, fills, pool)
        }

        fn pool(&mut self) -> PoolBuffers {
            MetalRenderer::pool(self)
        }

        fn pool_log(&self) -> PoolLog {
            MetalRenderer::pool_log(self)
        }

        fn pool_estimated_ends(&self) -> (u64, u64) {
            MetalRenderer::pool_estimated_ends(self)
        }

        fn force_pool_capacity(&mut self, entries: u32, row_words: u32) {
            MetalRenderer::force_pool_capacity(self, entries, row_words)
        }

        fn force_compaction(&mut self) {
            MetalRenderer::force_compaction(self)
        }

        fn flush_no_wait(&mut self) {
            MetalRenderer::flush_no_wait(self)
        }

        fn time_queue_parts(
            fills: &[spinext_core::PreparedFill],
            segments: &mut Vec<spinext_core::layout::Segment>,
            items: &mut Vec<BatchItem>,
        ) -> [f64; 3] {
            MetalRenderer::time_queue_parts(fills, segments, items)
        }

        fn batch_stages(&mut self, fills: &[FillSegments<'_>]) -> BatchStages {
            MetalRenderer::batch_stages(self, fills)
        }

        fn time_batch_stages(&mut self, s: &mut BatchStages) -> BatchStageTimes {
            MetalRenderer::time_batch_stages(self, s)
        }

        fn batch_stages_output(&self, s: &BatchStages) -> (Vec<u64>, Vec<u64>, PoolBuffers) {
            MetalRenderer::batch_stages_output(self, s)
        }

        fn time_compaction(&mut self) -> f64 {
            MetalRenderer::time_compaction(self)
        }

        fn run_flat_stage(
            &mut self,
            fills: &[(&spinext_core::FlatPath, spinext_core::Placed)],
            chains: &[usize],
        ) -> crate::model::flat::FlatStageOutput {
            MetalRenderer::run_flat_stage(self, fills, chains)
        }

        fn run_flat_chains(
            &mut self,
            fills: &[(&spinext_core::FlatPath, spinext_core::Placed)],
            chains: &[usize],
        ) -> FlatChainsOutput {
            MetalRenderer::run_flat_chains(self, fills, chains)
        }

        fn force_flat_reserve(&mut self, pieces: u32, items: u32) {
            MetalRenderer::force_flat_reserve(self, pieces, items)
        }

        fn bound_overflows(&self) -> u64 {
            self.flat.bound_overflows
        }

        fn arena_log(&self) -> ArenaLog {
            MetalRenderer::arena_log(self)
        }

        fn force_next_flat_id(&mut self, next: u32) {
            MetalRenderer::force_next_flat_id(self, next)
        }
    }

    impl MetalRenderer {
        /// See [`crate::renderer::testing::Hooks::with_stages`].
        pub(crate) fn with_stages(stages: Stages) -> Option<Self> {
            Self::build(stages)
        }

        /// See [`crate::renderer::testing::Hooks::set_level_type`].
        pub(crate) fn set_level_type(&mut self, level: LevelType) {
            objc2::rc::autoreleasepool(|_| self.kernels.set_composite_level(level));
        }

        /// See [`crate::renderer::testing::Hooks::queue_weak`].
        pub(crate) fn queue_weak(&self) -> QueueWeak {
            QueueWeak(self.kernels.queue_weak())
        }

        /// See [`crate::renderer::testing::Hooks::pass_log`].
        pub(crate) fn pass_log(&self) -> PassLog {
            self.log
        }

        /// See [`crate::renderer::testing::Hooks::frame_log`].
        pub(crate) fn frame_log(&self) -> FrameLog {
            self.frame_log
        }

        /// See [`crate::renderer::testing::Hooks::render_unchecked`].
        pub(crate) fn render_unchecked(
            &mut self,
            frame: &Frame,
            tile: TileSize,
            target: &mut Target,
        ) -> u32 {
            let drawn = self.count_reads_and_waits(|r| {
                r.render_stages(frame, tile, &frame.damage, Some(target), None)
            });
            self.timeline.or_panic(drawn).0
        }

        /// See [`crate::renderer::testing::Hooks::force_error_word`].
        pub(crate) fn force_error_word(&mut self, on: bool) {
            self.force_error = on;
        }

        /// See [`crate::renderer::testing::Hooks::run_rasterize`].
        pub(crate) fn run_rasterize(&mut self, segments: &[Segment], rule: u32) -> RasterizeOutput {
            let out = self.gpu_rasterize(segments, rule, true);
            RasterizeOutput {
                pieces: out.pieces,
                sorted_pieces: out.sorted,
                raster: out.raster,
            }
        }

        /// See [`crate::renderer::testing::Hooks::run_rasterize_guarded`].
        pub(crate) fn run_rasterize_guarded(
            &mut self,
            segments: &[Segment],
            rule: u32,
            reserve: u32,
        ) -> GuardedRasterize {
            let sorter = &self
                .sort
                .as_ref()
                .expect("rasterize on the GPU sorts on the GPU")
                .sorter;
            let run =
                crate::raster::rasterize_guarded(&self.kernels, sorter, segments, rule, reserve);
            GuardedRasterize {
                output: RasterizeOutput {
                    pieces: run.out.pieces,
                    sorted_pieces: run.out.sorted,
                    raster: run.out.raster,
                },
                rc: run.rc,
                reserved: run.reserved as u32,
                guards_intact: run.guards_intact,
            }
        }

        /// See [`crate::renderer::testing::Hooks::force_fill_reserve`].
        pub(crate) fn force_fill_reserve(&mut self, pieces: u32) {
            assert!(pieces > 0, "a forced fill reserve of no keys");
            let device = &self.kernels.device;
            self.pieces
                .get_or_insert_with(|| crate::raster::PieceKeys::new(device))
                .forced = pieces;
        }

        /// See [`crate::renderer::testing::Hooks::run_loop_kernel`].
        pub(crate) fn run_loop_kernel(
            &mut self,
            kernel: &LoopKernel,
            bound: usize,
            rc: [u32; RC_WORDS],
        ) -> LoopOutput {
            objc2::rc::autoreleasepool(|_| {
                crate::raster::run_loop_kernel(&self.kernels, kernel, bound, rc)
            })
        }

        /// See [`crate::renderer::testing::Hooks::set_early`].
        pub(crate) fn set_early(&mut self, on: bool) {
            self.early_set = Some(on);
        }

        /// See [`crate::renderer::testing::Hooks::hold_early_set`].
        pub(crate) fn hold_early_set(&mut self, k: usize, held: bool) {
            use crate::model::timeline::EARLY_SETS;
            assert!(k < EARLY_SETS, "early set {k} of {EARLY_SETS}");
            self.early_held[k] = held;
        }

        /// See [`crate::renderer::testing::Hooks::early_set_bytes`].
        pub(crate) fn early_set_bytes(&self) -> [u64; crate::model::timeline::EARLY_SETS] {
            core::array::from_fn(|k| {
                let set = crate::model::timeline::STAGING_SETS + k;
                let t = &self.staging[set];
                [&t.segments, &t.fill_of, &t.fills, &t.rc, &t.cell_runs]
                    .iter()
                    .map(|g| g.length() as u64)
                    .sum::<u64>()
                    + self.flat.rows[set].length() as u64
            })
        }

        /// See [`crate::renderer::testing::Hooks::set_tail_floor`].
        pub(crate) fn set_tail_floor(&mut self, pieces: u32) {
            self.tail_floor = pieces;
        }

        /// The early flushes the open group has made (design/019).
        pub(crate) fn early_made(&self) -> u32 {
            self.group.made
        }

        /// See [`crate::renderer::testing::Hooks::force_piece_capacity`].
        pub(crate) fn force_piece_capacity(&mut self, pieces: u32) {
            assert!(
                (1..=MAX_KEY_CAPACITY).contains(&pieces),
                "a forced piece capacity of {pieces}"
            );
            self.piece_capacity = pieces;
            self.rebuild_tracker();
        }

        /// See [`crate::renderer::testing::Hooks::force_piece_bits`].
        pub(crate) fn force_piece_bits(&mut self, bits: u32) {
            assert!(
                bits <= BATCH_PIECE_MAX_BITS,
                "a forced piece key width limit of {bits} bits"
            );
            self.piece_max_bits = bits;
            self.rebuild_tracker();
        }

        /// See [`crate::renderer::testing::Hooks::rasterize_chunks`].
        pub(crate) fn rasterize_chunks(&self) -> u32 {
            self.last_chunks
        }

        /// See [`crate::renderer::testing::Hooks::run_place`].
        pub(crate) fn run_place(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            capacity: u32,
        ) -> Placed {
            let shifts = KeyShifts::key();
            self.place_alone(items, tables, pool, damage, tile, capacity, &shifts, None)
        }

        /// The place stage alone on the GPU, keys packed at `shifts`,
        /// with the opaque skip's solid mark on a surface of `solid`'s
        /// size when it is given.
        #[expect(
            clippy::too_many_arguments,
            reason = "run_place's inputs, the shifts and the solid mark"
        )]
        pub(crate) fn place_alone(
            &mut self,
            items: &[PlaceItem],
            tables: &FrameTables,
            pool: &PoolView<'_>,
            damage: &Damage,
            tile: TileSize,
            capacity: u32,
            shifts: &KeyShifts,
            solid: Option<SurfaceSize>,
        ) -> Placed {
            let k = &self.kernels;
            let device = &k.device;
            let n = candidates(items);
            let words = record_words(tile.pixels()) as usize;
            let [flags, positions, sums] = place_scratch(device, n);
            let rows = COUNT_ROWS as usize + damage.height() as usize;
            let buffers = [
                upload(device, items),
                upload(device, &tables.instances),
                upload(device, &tables.groups),
                upload(device, pool.headers),
                upload(device, pool.entries),
                upload(device, pool.row_starts),
                upload(device, &damage.bitmask),
                upload(
                    device,
                    &[place_params(
                        items,
                        capacity,
                        tile,
                        solid.unwrap_or(SurfaceSize::new(0, 0)),
                        damage,
                        shifts,
                        Skip {
                            on: solid.is_some(),
                            stats: NO_STATS,
                        },
                    )],
                ),
                upload(device, &vec![0u32; rows]),
                upload(device, &vec![0u64; capacity as usize]),
                upload(device, &vec![0u32; capacity as usize * words]),
            ];
            let [
                items_b,
                instances,
                groups,
                headers,
                entries,
                row_starts,
                bitmask,
                params,
                counts,
                keys,
                records,
            ] = &buffers;
            let command_buffer = k.command_buffer();
            k.encode_place(
                &command_buffer,
                &PlaceBindings {
                    items: items_b,
                    instances,
                    groups,
                    headers,
                    entries,
                    row_starts,
                    bitmask,
                    params,
                    flags: &flags,
                    positions: &positions,
                    sums: &sums,
                    counts,
                    keys,
                    records,
                },
                n,
                None,
            );
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: place's command buffer did not complete: {e}");
            }
            // SAFETY (each read): shared storage, and its command buffer
            // has completed.
            let mut counts: Vec<u32> = values_of(&unsafe { read_shared(counts) });
            counts.truncate(rows);
            let written = counts[COUNT_TOTAL as usize].min(capacity) as usize;
            let keys = values_of(&unsafe { read_shared_range(keys, 0, 8 * written) });
            let records = values_of(&unsafe { read_shared_range(records, 0, 4 * words * written) });
            Placed {
                keys,
                records,
                counts,
            }
        }

        /// See [`crate::renderer::testing::Hooks::run_sort`].
        pub(crate) fn run_sort(&mut self, keys: &[u64]) -> Vec<u64> {
            self.sort_alone(keys, KEY_SORT_LO)
        }

        /// The sort stage alone on the GPU on bits `lo` to 63, as a
        /// frame's pass encodes it: the keys as loaded when `lo` is 64.
        pub(crate) fn sort_alone(&mut self, keys: &[u64], lo: u32) -> Vec<u64> {
            // `reserve` and `load` write `A`, which no render in flight may
            // still be using.
            let waited = self.wait_all();
            self.timeline.or_panic(waited);
            let k = &self.kernels;
            let s = self
                .sort
                .as_mut()
                .expect("run_sort needs a selection with the sort on the GPU");
            let mut log = FrameLog::default();
            s.reserve(&k.device, &mut log, keys.len());
            s.load(&mut log, keys);
            let mut counts = [0u32; 2];
            counts[COUNT_TOTAL as usize] = keys.len() as u32;
            let counts = upload(&k.device, &counts);
            let command_buffer = k.command_buffer();
            let (result, _) = s.encode(&command_buffer, &counts, s.keys as u32, lo);
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: the sort's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and its command buffer has completed.
            let bytes = unsafe { read_shared_range(&result, 0, size_of_val(keys)) };
            values_of(&bytes)
        }

        /// See [`crate::renderer::testing::Hooks::run_segment`].
        pub(crate) fn run_segment(
            &mut self,
            sorted: &[u64],
            damage: &Damage,
            total: u32,
        ) -> Vec<TileRange> {
            self.segment_alone(sorted, damage, total, &KeyShifts::key(), None)
        }

        /// The segment kernel alone on the GPU, keys' tiles read at
        /// `shifts`, with the opaque skip reading `solid`'s records (at
        /// its tile size) when it is given.
        pub(crate) fn segment_alone(
            &mut self,
            sorted: &[u64],
            damage: &Damage,
            total: u32,
            shifts: &KeyShifts,
            solid: Option<(&[u32], TileSize)>,
        ) -> Vec<TileRange> {
            let tiles = (damage.width() * damage.height()) as usize;
            if tiles == 0 {
                return Vec::new();
            }
            let k = &self.kernels;
            let device = &k.device;
            let keys = upload(device, sorted);
            let mut counts = [0u32; 2];
            counts[COUNT_TOTAL as usize] = total;
            let counts = upload(device, &counts);
            let (records, tile, skip) = match solid {
                Some((records, tile)) => (
                    upload(device, records),
                    tile,
                    Skip {
                        on: true,
                        stats: NO_STATS,
                    },
                ),
                None => (upload(device, &[0u32]), TileSize::T16, Skip::OFF),
            };
            let params = upload(
                device,
                &[segment_params(
                    sorted.len() as u32,
                    damage,
                    shifts,
                    tile,
                    skip,
                )],
            );
            let ranges = upload(device, &vec![u64::MAX; tiles]);
            let command_buffer = k.command_buffer();
            k.encode_segment(
                &command_buffer,
                &keys,
                &counts,
                &params,
                &ranges,
                &records,
                tiles,
            );
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: segment's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and its command buffer has completed.
            let bytes = unsafe { read_shared(&ranges) };
            let mut ranges: Vec<TileRange> = values_of(&bytes);
            ranges.truncate(tiles);
            ranges
        }

        /// See [`crate::renderer::testing::Hooks::run_composite`].
        pub(crate) fn run_composite(
            &mut self,
            inputs: &CompositeInputs<'_>,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            self.composite_alone(inputs, &KeyShifts::key(), target, counts);
        }

        /// The composite kernel alone on the GPU, keys' slots read at
        /// `shifts`.
        pub(crate) fn composite_alone(
            &mut self,
            inputs: &CompositeInputs<'_>,
            shifts: &KeyShifts,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            self.composite_forms_alone(inputs, shifts, None, target, counts);
        }

        /// The composite kernel alone on the GPU, in its image form when
        /// `images` is given.
        pub(crate) fn composite_forms_alone(
            &mut self,
            inputs: &CompositeInputs<'_>,
            shifts: &KeyShifts,
            images: Option<&ImageInputs<'_>>,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            let damage = inputs.damage;
            if damage.tiles.is_empty() {
                return;
            }
            let k = &self.kernels;
            let device = &k.device;
            let images = images.map(|i| {
                let mut rows = Persistent::shared();
                // `upload()` pads an empty pool to at least a word.
                let (log, words) = (&mut FrameLog::default(), i.pool.len().max(1) as u32);
                let rows = write_image_rows(&mut rows, device, log, i.tables, words);
                (rows, upload(device, i.pool))
            });
            let keys = upload(device, inputs.sorted_keys);
            let ranges = upload(device, inputs.tile_ranges);
            let records = upload(device, inputs.records);
            let entries = upload(device, inputs.pool.entries);
            let headers = upload(device, inputs.pool.headers);
            let instances = upload(device, inputs.instances);
            let groups = upload(device, inputs.groups);
            let damaged = upload(device, &damage.tiles);
            let params = upload(
                device,
                &[composite_params(
                    inputs.tile,
                    inputs.size,
                    inputs.background,
                    inputs.sorted_keys.len() as u32,
                    damage,
                    shifts,
                )],
            );
            let counts_buffer = upload(device, counts);
            let target_buffer = upload(device, target);
            let command_buffer = k.command_buffer();
            k.encode_composite(
                &command_buffer,
                &CompositeBindings {
                    keys: &keys,
                    ranges: &ranges,
                    records: &records,
                    entries: &entries,
                    headers: &headers,
                    instances: &instances,
                    groups: &groups,
                    damaged: &damaged,
                    params: &params,
                    counts: &counts_buffer,
                    target: &target_buffer,
                    target_offset: 0,
                    images: images
                        .as_ref()
                        .map(|(rows, pool)| ImageBindings { rows, pool }),
                },
                inputs.tile,
                damage.tiles.len(),
            );
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: composite's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and their command buffer has completed.
            let (c, t) = unsafe { (read_shared(&counts_buffer), read_shared(&target_buffer)) };
            let c: Vec<u32> = values_of(&c);
            let t: Vec<u32> = values_of(&t);
            counts.copy_from_slice(&c[..counts.len()]);
            target.copy_from_slice(&t[..target.len()]);
        }
    }

    /// The stage boundaries a stage-sampling [`Probe`] marks in a pass:
    /// marker 0 before place, 1 after place (and the dispatch that writes
    /// segment's and composite's parameters), 2 after the sort, 3 after
    /// segment and 4 after composite. Stage `i` runs between marker `i`'s
    /// end and marker `i + 1`'s start: place, sort, segment, composite.
    pub const MARKS: usize = 5;

    /// The buffers a marker binds.
    const MARK_BUFFERS: usize = 5;

    /// The marker kernel: one thread that writes nothing. Its buffers
    /// make Metal's hazard tracking order it after the stage before it,
    /// which wrote them, and the stage after it, which reads them, after
    /// it.
    const MARK_SOURCE: &str = "
kernel void probe_mark(device uint *b0 [[buffer(0)]], device uint *b1 [[buffer(1)]],
                       device uint *b2 [[buffer(2)]], device uint *b3 [[buffer(3)]],
                       device uint *b4 [[buffer(4)]], uint gid [[thread_position_in_grid]]) {
    if (gid > 1u) { b0[0] = 0u; b1[0] = 0u; b2[0] = 0u; b3[0] = 0u; b4[0] = 0u; }
}
";

    /// What a [`Probe`] recorded of one render: one entry per `render()`,
    /// `render_unchecked()` or `render_in_place()` call that drew a
    /// damaged tile, whatever its passes (bands). [`Self::in_place`] says
    /// which entry point made it: `render_in_place()`, or one of the
    /// other two (which are not told apart).
    #[derive(Clone, Debug, PartialEq)]
    pub struct RenderTimes {
        /// The render's command buffer's GPU time in seconds:
        /// `GPUEndTime - GPUStartTime`, host times the driver records.
        /// It holds every pass of the render and, when the render
        /// flushed queued fills into it, that flush's rasterizing too.
        pub gpu_seconds: f64,
        /// The command buffer's `GPUStartTime` as the driver reports it:
        /// host time in seconds, on the clock of `CACurrentMediaTime`
        /// (Mach absolute time converted to seconds).
        pub gpu_start: f64,
        /// The command buffer's `GPUEndTime`, on the same clock as
        /// [`Self::gpu_start`]. [`Self::gpu_seconds`] is
        /// `gpu_end - gpu_start`.
        pub gpu_end: f64,
        /// Whether `render_in_place()` made the entry.
        pub in_place: bool,
        /// The render's true key count: word `COUNT_TOTAL` of each pass's
        /// counts, summed over its passes.
        pub keys: u32,
        /// With stage sampling, each marker's ([`MARKS`]) start and end
        /// timestamps in GPU ticks in the render's first pass, `None`
        /// where a sample failed; `None` without.
        pub marks: Option<[[Option<u64>; 2]; MARKS]>,
    }

    /// design/019 (section 6, step f0): what a [`Probe`] recorded of one
    /// flush committed in a command buffer of its own: `flush()`,
    /// `flush_no_wait`, `raster_value()`'s, and each early flush; not a
    /// render's joined flush, not a chunked fill's buffers.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct FlushTimes {
        /// Its command buffer's value.
        pub value: super::TimelineValue,
        /// Whether it was an early flush.
        pub early: bool,
        /// Wall time of the `flush_queue` call that made it, seconds.
        pub cpu_seconds: f64,
        /// Read as its commit returns.
        pub committed: std::time::Instant,
        /// Its command buffer's `GPUStartTime`, host seconds, on the
        /// clock of [`RenderTimes::gpu_start`].
        pub gpu_start: f64,
        /// Its command buffer's `GPUEndTime`, on the same clock.
        pub gpu_end: f64,
    }

    /// The marker pipeline and its counter sample buffers, one per frame
    /// slot ([`super::SLOTS`]): a render samples into its frame slot's,
    /// which no later render writes before the frame slot is reclaimed.
    struct Marker {
        pipeline: Retained<Pipeline>,
        samples: Vec<Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>>,
    }

    /// One recorded render: completed, or an in-place render whose
    /// command buffer had not been seen completed yet.
    enum Entry {
        Done(RenderTimes),
        Open {
            command_buffer: Retained<CommandBuffer>,
            /// Its frame slot, whose sample buffer it wrote.
            slot: usize,
            /// Its passes' counts buffers, the frame slot's, which a
            /// later render rewrites only after reclaiming the frame slot.
            counts: Vec<Retained<Buffer>>,
        },
    }

    /// Records each render's command-buffer times and key count
    /// ([`RenderTimes`]) and, when it samples stages, GPU timestamps at
    /// the stage boundaries ([`MARKS`]) of its first pass: one compute
    /// pass of one thread per boundary, in the render's command buffer,
    /// with the timestamp counter sampled at its start and end
    /// (stage-boundary sampling, as `spinext-sort`'s measurement does).
    /// The markers add work and order the stages, so a sampled render's
    /// times are read beside an unsampled one's. A probe changes no pixel
    /// and no key.
    ///
    /// A `render()` or `render_unchecked()` waits for its command buffer
    /// anyway, and is recorded complete at once: its key counts (4 bytes
    /// per pass) and samples are read then, counted in its
    /// [`FrameLog::bytes_read_back`]. A `render_in_place()` call is not
    /// waited for, and the probe adds no wait and no read to it: its entry
    /// is opened when it is issued and completed, its key counts and
    /// samples read, at the first of these after its command buffer has
    /// completed:
    ///
    /// - [`Hooks::take_render_times`], if its command buffer has completed
    ///   by then (checked without waiting): the read is that call's, no
    ///   render's;
    /// - the reclaiming of its frame slot by a later render, or by any
    ///   call that waits for every render: the read is counted in that
    ///   call's [`FrameLog::bytes_read_back`], 4 bytes per pass and the
    ///   samples, beside the 4 bytes per pass of the error words it reads
    ///   without a probe. A caller that takes the times after each
    ///   [`super::InPlace::wait`] meets only the first case.
    ///
    /// It also records each flush committed in a command buffer of its
    /// own ([`FlushTimes`]): its command buffer is kept, unread, until
    /// [`Hooks::take_flush_times`] sees it completed.
    pub struct Probe {
        marker: Option<Marker>,
        log: RefCell<Vec<Entry>>,
        flushes: RefCell<Vec<FlushEntry>>,
    }

    /// One recorded flush: its times but the GPU's, and its command
    /// buffer, whose GPU times are read once it has completed.
    struct FlushEntry {
        command_buffer: Retained<CommandBuffer>,
        value: super::TimelineValue,
        early: bool,
        cpu_seconds: f64,
        committed: std::time::Instant,
    }

    impl core::fmt::Debug for Probe {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.debug_struct("Probe")
                .field("stages", &self.marker.is_some())
                .field("renders", &self.log.borrow().len())
                .field("flushes", &self.flushes.borrow().len())
                .finish()
        }
    }

    impl Probe {
        /// A probe on `device`, sampling stages with `stages`; why not,
        /// when the device has no timestamp counter set or does not
        /// sample at stage boundaries.
        fn new(device: &Device, stages: bool) -> Result<Self, String> {
            let marker = if stages {
                let name = timestamp_set_name();
                let sets = device
                    .counterSets()
                    .ok_or("the device has no counter sets")?;
                let set: Retained<ProtocolObject<dyn MTLCounterSet>> = (0..sets.count())
                    .map(|i| sets.objectAtIndex(i))
                    .find(|s| s.name().to_string() == name)
                    .ok_or_else(|| format!("the device has no {name} counter set"))?;
                if !device.supportsCounterSampling(MTLCounterSamplingPoint::AtStageBoundary) {
                    return Err("the device does not sample at stage boundaries".into());
                }
                let descriptor = MTLCounterSampleBufferDescriptor::new();
                descriptor.setCounterSet(Some(&set));
                descriptor.setStorageMode(MTLStorageMode::Shared);
                // SAFETY: a small positive count.
                unsafe { descriptor.setSampleCount(2 * MARKS) };
                let samples = (0..super::SLOTS)
                    .map(|_| {
                        device
                            .newCounterSampleBufferWithDescriptor_error(&descriptor)
                            .map_err(|e| e.localizedDescription().to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let library = compile(device, MARK_SOURCE)?;
                let pipeline = pipeline(device, &library, "probe_mark")?;
                Some(Marker { pipeline, samples })
            } else {
                None
            };
            Ok(Self {
                marker,
                log: RefCell::new(Vec::new()),
                flushes: RefCell::new(Vec::new()),
            })
        }

        /// Records a flush just committed in `command_buffer`, its own,
        /// with `value`, early or not, by a `flush_queue` call of
        /// `cpu_seconds` whose commit returned at `committed`; nothing is
        /// read.
        pub(super) fn record_flush(
            &self,
            command_buffer: Retained<CommandBuffer>,
            value: super::TimelineValue,
            early: bool,
            cpu_seconds: f64,
            committed: std::time::Instant,
        ) {
            self.flushes.borrow_mut().push(FlushEntry {
                command_buffer,
                value,
                early,
                cpu_seconds,
                committed,
            });
        }

        /// The flushes recorded and not yet taken, oldest first, up to the
        /// first whose command buffer has not completed (checked once
        /// each, without waiting); those returned are removed.
        fn take_flushes(&self) -> Vec<FlushTimes> {
            let mut flushes = self.flushes.borrow_mut();
            let done = flushes
                .iter()
                .position(|e| e.command_buffer.status() != MTLCommandBufferStatus::Completed)
                .unwrap_or(flushes.len());
            flushes
                .drain(..done)
                .map(|e| FlushTimes {
                    value: e.value,
                    early: e.early,
                    cpu_seconds: e.cpu_seconds,
                    committed: e.committed,
                    gpu_start: e.command_buffer.GPUStartTime(),
                    gpu_end: e.command_buffer.GPUEndTime(),
                })
                .collect()
        }

        /// Drops the entries not completed, at a recovery (design/030):
        /// the renders in place still open, whose counts buffers later
        /// renders write, and the flushes that `is_lost` holds for. A
        /// completed flush not yet taken stays.
        pub(super) fn forget_open(&self, is_lost: impl Fn(super::TimelineValue) -> bool) {
            self.log
                .borrow_mut()
                .retain(|e| matches!(e, Entry::Done(_)));
            self.flushes.borrow_mut().retain(|e| !is_lost(e.value));
        }

        /// Whether the probe samples stages, encoding markers.
        pub(super) fn samples_stages(&self) -> bool {
            self.marker.is_some()
        }

        /// Encodes marker `index` with `buffers` (at least one, at most
        /// [`MARK_BUFFERS`]) bound, sampling into frame slot `slot`'s
        /// sample buffer, when the probe samples stages.
        pub(super) fn mark(
            &self,
            command_buffer: &CommandBuffer,
            slot: usize,
            index: usize,
            buffers: &[&Buffer],
        ) {
            let Some(m) = &self.marker else {
                return;
            };
            assert!(index < MARKS && !buffers.is_empty() && buffers.len() <= MARK_BUFFERS);
            objc2::rc::autoreleasepool(|_| {
                let descriptor = MTLComputePassDescriptor::computePassDescriptor();
                // SAFETY: index 0 is below the four sample buffer
                // attachments a compute pass has.
                let attachment = unsafe {
                    descriptor
                        .sampleBufferAttachments()
                        .objectAtIndexedSubscript(0)
                };
                attachment.setSampleBuffer(Some(&m.samples[slot]));
                // SAFETY: both indices are below the buffer's 2 · MARKS
                // samples.
                unsafe {
                    attachment.setStartOfEncoderSampleIndex(2 * index);
                    attachment.setEndOfEncoderSampleIndex(2 * index + 1);
                }
                let encoder = command_buffer
                    .computeCommandEncoderWithDescriptor(&descriptor)
                    .expect("a sampled compute encoder");
                crate::metal::count_encoder();
                encoder.setComputePipelineState(&m.pipeline);
                for i in 0..MARK_BUFFERS {
                    let b = buffers.get(i).copied().unwrap_or(buffers[0]);
                    // SAFETY: a live buffer; the kernel writes none of it
                    // (one thread, whose position is 0).
                    unsafe { encoder.setBuffer_offset_atIndex(Some(b), 0, i) };
                }
                let one = MTLSize {
                    width: 1,
                    height: 1,
                    depth: 1,
                };
                encoder.dispatchThreadgroups_threadsPerThreadgroup(one, one);
                encoder.endEncoding();
            });
        }

        /// Records a completed `render()` or `render_unchecked()` in
        /// frame slot `slot` whose passes' counts buffers are `counts`.
        pub(super) fn record(
            &self,
            command_buffer: &CommandBuffer,
            slot: usize,
            counts: &[Retained<Buffer>],
        ) {
            let times = self.times(command_buffer, slot, counts, false);
            self.log.borrow_mut().push(Entry::Done(times));
        }

        /// Opens the entry of a render in place just issued in frame slot
        /// `slot`, whose passes' counts buffers are `counts`; nothing is
        /// read.
        pub(super) fn open(
            &self,
            command_buffer: &Retained<CommandBuffer>,
            slot: usize,
            counts: &[Retained<Buffer>],
        ) {
            self.log.borrow_mut().push(Entry::Open {
                command_buffer: command_buffer.clone(),
                slot,
                counts: counts.to_vec(),
            });
        }

        /// Completes the open entry of frame slot `slot`, whose last
        /// render has completed, if there is one: a frame slot holds at
        /// most one open entry, its last render's, since a render into it
        /// follows the reclaim that completes the one before.
        pub(super) fn complete(&self, slot: usize) {
            let mut log = self.log.borrow_mut();
            let found = log
                .iter()
                .position(|e| matches!(e, Entry::Open { slot: s, .. } if *s == slot));
            if let Some(i) = found {
                self.complete_at(&mut log, i);
            }
        }

        /// Completes entry `i`, open and its command buffer completed.
        fn complete_at(&self, log: &mut [Entry], i: usize) {
            let Entry::Open {
                command_buffer,
                slot,
                counts,
            } = &log[i]
            else {
                return;
            };
            let times = self.times(command_buffer, *slot, counts, true);
            log[i] = Entry::Done(times);
        }

        /// The entries recorded and not yet taken, oldest first, up to the
        /// first whose command buffer has not completed: open entries
        /// before it are completed here, without waiting.
        fn take(&self) -> Vec<RenderTimes> {
            let mut log = self.log.borrow_mut();
            let mut done = 0;
            while done < log.len() {
                if let Entry::Open { command_buffer, .. } = &log[done] {
                    if command_buffer.status() != MTLCommandBufferStatus::Completed {
                        break;
                    }
                    self.complete_at(&mut log, done);
                }
                done += 1;
            }
            log.drain(..done)
                .map(|e| match e {
                    Entry::Done(times) => times,
                    Entry::Open { .. } => unreachable!("entries before `done` are complete"),
                })
                .collect()
        }

        /// The times of a completed render in frame slot `slot`: its
        /// command buffer's GPU times, its key count read from `counts`,
        /// and its markers' timestamps when the probe samples stages.
        fn times(
            &self,
            command_buffer: &CommandBuffer,
            slot: usize,
            counts: &[Retained<Buffer>],
            in_place: bool,
        ) -> RenderTimes {
            let (gpu_start, gpu_end) = (command_buffer.GPUStartTime(), command_buffer.GPUEndTime());
            let keys = counts
                .iter()
                // SAFETY: shared storage, and its command buffer has
                // completed.
                .map(|c| {
                    let at = 4 * COUNT_TOTAL as usize;
                    values_of::<u32>(&unsafe { read_shared_range(c, at, 4) })[0]
                })
                .sum();
            let marks = self.marker.as_ref().map(|m| {
                // SAFETY: the range lies within the buffer's 2 · MARKS
                // samples, which has shared storage, and the command
                // buffer that wrote them has completed.
                let data = unsafe {
                    m.samples[slot].resolveCounterRange(NSRange {
                        location: 0,
                        length: 2 * MARKS,
                    })
                }
                .expect("resolved counter data");
                let bytes = data.to_vec();
                crate::metal::count_read(bytes.len());
                let mut out = [[None; 2]; MARKS];
                for (i, b) in bytes.as_chunks::<8>().0.iter().enumerate().take(2 * MARKS) {
                    let t = u64::from_ne_bytes(*b);
                    out[i / 2][i % 2] = (t != 0 && t != MTLCounterErrorValue).then_some(t);
                }
                out
            });
            RenderTimes {
                gpu_seconds: gpu_end - gpu_start,
                gpu_start,
                gpu_end,
                in_place,
                keys,
                marks,
            }
        }
    }

    /// The CPU's and the GPU's clocks as Metal reads them together.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ClockPair {
        /// The CPU half: host nanoseconds, Mach absolute time through the
        /// timebase.
        pub cpu: u64,
        /// The GPU half: GPU ticks, on the clock of [`RenderTimes::marks`].
        pub gpu: u64,
    }

    /// Reads both clocks of `device` (OQ-48, D-129): one call of
    /// `MTLDevice`'s `sampleTimestamps:gpuTimestamp:`, which touches no
    /// renderer, encodes nothing and waits for nothing.
    pub fn sample_clocks(device: &Device) -> ClockPair {
        let mut pair = ClockPair { cpu: 0, gpu: 0 };
        // SAFETY: two valid, writable words of an `MTLTimestamp` (64 bits),
        // which live past the call.
        unsafe {
            device.sampleTimestamps_gpuTimestamp(
                NonNull::from(&mut pair.cpu),
                NonNull::from(&mut pair.gpu),
            );
        }
        pair
    }

    /// The name of the device's timestamp counter set.
    fn timestamp_set_name() -> String {
        // SAFETY: a constant `NSString` Metal exports, read only.
        unsafe { MTLCommonCounterSetTimestamp }.to_string()
    }

    impl MetalRenderer {
        /// See [`crate::renderer::testing::Hooks::set_probe`].
        pub(crate) fn set_probe(&mut self, stages: bool) -> Result<(), String> {
            self.probe = None;
            self.probe = Some(Probe::new(&self.kernels.device, stages)?);
            Ok(())
        }

        /// See [`crate::renderer::testing::Hooks::clear_probe`].
        pub(crate) fn clear_probe(&mut self) {
            self.probe = None;
        }

        /// See [`crate::renderer::testing::Hooks::take_render_times`].
        /// None once the GPU has failed: the count words it wrote are not
        /// to be read then.
        pub(crate) fn take_render_times(&mut self) -> Vec<RenderTimes> {
            if self.timeline.check().is_err() {
                return Vec::new();
            }
            self.probe.as_ref().map(Probe::take).unwrap_or_default()
        }

        /// See [`crate::renderer::testing::Hooks::take_flush_times`].
        pub(crate) fn take_flush_times(&mut self) -> Vec<FlushTimes> {
            self.probe
                .as_ref()
                .map(Probe::take_flushes)
                .unwrap_or_default()
        }

        /// See [`crate::renderer::testing::Hooks::in_place_buffer`].
        pub(crate) fn in_place_buffer<'a>(&self, token: &'a super::InPlace) -> &'a Buffer {
            self.timeline.or_panic(self.try_in_place_buffer(token))
        }

        /// See [`crate::renderer::testing::Hooks::try_in_place_buffer`].
        pub(crate) fn try_in_place_buffer<'a>(
            &self,
            token: &'a super::InPlace,
        ) -> Result<&'a Buffer, Error> {
            token.check_kept()?;
            Ok(&token.target)
        }

        /// See [`crate::renderer::testing::Hooks::fail_commit`].
        pub(crate) fn fail_commit(&mut self, n: u64) {
            self.timeline.fail_commit(n);
        }

        /// See [`crate::renderer::testing::Hooks::lose_at_recovery`].
        pub(crate) fn lose_at_recovery(&mut self, on: bool) {
            self.lose_at_recovery = on;
        }

        /// See [`crate::renderer::testing::Hooks::device`].
        pub(crate) fn device(&self) -> &Device {
            &self.kernels.device
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tv(n: u64) -> TimelineValue {
        TimelineValue::new(n)
    }

    /// Set 0 whenever it is free, whatever set 1 holds: never read, its
    /// busy-until complete, or busy.
    ///
    /// Mutation checked: alternating sets (taking the set after the last
    /// written, here set 1 when set 0's busy-until is the larger) fails
    /// this test.
    #[test]
    fn a_flush_takes_set_0_whenever_it_is_free() {
        for set_1 in [None, Some(tv(2)), Some(tv(7))] {
            for (set_0, completed) in [(None, tv(0)), (Some(tv(3)), tv(3)), (Some(tv(3)), tv(5))] {
                assert_eq!(
                    choose_staging_set(&[set_0, set_1], completed),
                    StagingChoice::Free(0),
                    "set 0 {set_0:?}, set 1 {set_1:?}, completed {completed:?}"
                );
            }
        }
    }

    /// Set 1 when set 0 is busy and set 1 free; with both busy, a wait for
    /// the older (the smaller busy-until), whichever index it has.
    ///
    /// Mutation checked: returning `Free(0)` when every set is busy (no
    /// wait, the busy set written) fails this test; so does waiting for
    /// the newer (`max_by_key`).
    #[test]
    fn a_busy_set_0_gives_set_1_or_a_wait_for_the_older() {
        assert_eq!(
            choose_staging_set(&[Some(tv(4)), None], tv(3)),
            StagingChoice::Free(1)
        );
        assert_eq!(
            choose_staging_set(&[Some(tv(4)), Some(tv(2))], tv(3)),
            StagingChoice::Free(1)
        );
        assert_eq!(
            choose_staging_set(&[Some(tv(4)), Some(tv(5))], tv(3)),
            StagingChoice::WaitFor(0, tv(4))
        );
        assert_eq!(
            choose_staging_set(&[Some(tv(6)), Some(tv(5))], tv(3)),
            StagingChoice::WaitFor(1, tv(5))
        );
    }

    /// Mutation checked: `wait_each()` looping over
    /// `buffers.iter().take(0)` fails this test (nothing waited for).
    #[test]
    fn wait_each_waits_for_every_buffer_once_in_order() {
        let mut waited = Vec::new();
        wait_each(&[3, 1, 4, 2], |&n| {
            waited.push(n);
            Ok(())
        });
        assert_eq!(waited, [3, 1, 4, 2]);
    }

    #[test]
    fn wait_each_panics_with_the_first_error() {
        let result = std::panic::catch_unwind(|| {
            wait_each(&[1, 2, 3], |&n| {
                if n == 2 {
                    Err("boom".to_string())
                } else {
                    Ok(())
                }
            });
        });
        let payload = result.expect_err("a failed wait panics");
        let message = payload
            .downcast_ref::<String>()
            .expect("a formatted panic message");
        assert!(
            message.contains("internal error: a render's command buffer did not complete"),
            "{message}"
        );
        assert!(message.contains("boom"), "{message}");
    }

    /// Of two failing waits, the first's error is the panic's, and no
    /// buffer after it is waited for.
    ///
    /// Mutation checked: `wait_each()` keeping the last error and
    /// panicking after the loop fails this test.
    #[test]
    fn wait_each_stops_at_the_first_of_two_errors() {
        let waited = std::cell::RefCell::new(Vec::new());
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_each(&[1, 2, 3], |&n| {
                waited.borrow_mut().push(n);
                match n {
                    2 => Err("boom".to_string()),
                    3 => Err("bang".to_string()),
                    _ => Ok(()),
                }
            });
        }));
        let payload = result.expect_err("a failed wait panics");
        let message = payload
            .downcast_ref::<String>()
            .expect("a formatted panic message");
        assert!(message.contains("boom"), "{message}");
        assert!(!message.contains("bang"), "{message}");
        assert_eq!(*waited.borrow(), [1, 2], "the waits");
    }

    /// A queued fill with only the fields [`plan_flush`] reads: one
    /// segment and one cell run.
    fn fill(pieces: u64, rows: u32, columns: u32) -> QueuedFill {
        QueuedFill {
            header: 0,
            first: 0,
            len: 1,
            rule: 0,
            pieces,
            cell_runs_first: 0,
            cell_runs_len: 1,
            row0: 0,
            column0: 0,
            rows,
            columns,
        }
    }

    /// `plan`'s chains, each as its fills' indices in the queue, and its
    /// chunked fills' indices.
    fn shape(plan: &FlushPlan) -> (Vec<Vec<usize>>, Vec<usize>) {
        let chains = plan
            .chains
            .iter()
            .map(|c| plan.chained[c.fills.clone()].to_vec())
            .collect();
        let chunked = plan.chunked.iter().map(|&(n, _)| n).collect();
        (chains, chunked)
    }

    /// The width limit of these tests: a fill of 2^8 rows and 2^8 columns
    /// reaches it alone.
    const MAX_BITS: u32 = 16;

    /// A fill whose widths reach [`MAX_BITS`] alone, then small ones: the
    /// first small one cuts the chain (one bit for two fills), and the
    /// small ones share the next.
    ///
    /// Mutation checked: `ChainLayout::takes()` with
    /// `bits_for(q.rows) + bits_for(q.columns)` (the joining fill's widths
    /// alone) fails this test, and so does `bits_for(self.fill_count())`
    /// (the chain counted without the joining fill).
    #[test]
    fn plan_flush_cuts_after_a_wide_fill() {
        let queue = [
            fill(10, 256, 256),
            fill(1, 1, 1),
            fill(1, 2, 2),
            fill(1, 1, 1),
        ];
        let plan = plan_flush(&queue, 1000, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0], vec![1, 2, 3]], vec![]));
    }

    /// Small fills, then one whose widths reach [`MAX_BITS`] alone: it
    /// starts a chain of its own.
    #[test]
    fn plan_flush_cuts_before_a_wide_fill() {
        let queue = [
            fill(1, 1, 1),
            fill(1, 2, 2),
            fill(1, 1, 1),
            fill(10, 256, 256),
        ];
        let plan = plan_flush(&queue, 1000, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0, 1, 2], vec![3]], vec![]));
    }

    /// Widths summing exactly to [`MAX_BITS`] join (1 + 7 + 8); one bit
    /// over cuts (1 + 8 + 8).
    ///
    /// Mutation checked: `ChainLayout::takes()` with
    /// `bits_for(self.fill_count() + 2)` fails this test, and so does
    /// `widths < max_bits` for `widths <= max_bits`.
    #[test]
    fn plan_flush_width_limit_boundary() {
        let at = [fill(1, 128, 256), fill(1, 1, 1)];
        assert_eq!(
            shape(&plan_flush(&at, 1000, MAX_BITS)),
            (vec![vec![0, 1]], vec![])
        );
        let over = [fill(1, 129, 256), fill(1, 1, 1)];
        assert_eq!(
            shape(&plan_flush(&over, 1000, MAX_BITS)),
            (vec![vec![0], vec![1]], vec![])
        );
    }

    /// Pieces' bounds summing exactly to the capacity join; one over
    /// cuts.
    ///
    /// Mutation checked: `ChainLayout::takes()` with
    /// `self.pieces + q.pieces < capacity` for `<=` fails this test.
    #[test]
    fn plan_flush_capacity_boundary() {
        let at = [fill(60, 1, 1), fill(40, 1, 1)];
        assert_eq!(
            shape(&plan_flush(&at, 100, MAX_BITS)),
            (vec![vec![0, 1]], vec![])
        );
        let over = [fill(60, 1, 1), fill(41, 1, 1)];
        assert_eq!(
            shape(&plan_flush(&over, 100, MAX_BITS)),
            (vec![vec![0], vec![1]], vec![])
        );
    }

    /// A fill over the capacity goes to the chunked list with its entry
    /// bound, and the small fills around it share one chain.
    #[test]
    fn plan_flush_chunks_a_fill_over_the_capacity() {
        let queue = [fill(10, 1, 1), fill(200, 4, 4), fill(10, 1, 1)];
        let plan = plan_flush(&queue, 100, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0, 2]], vec![1]));
        assert_eq!(plan.chunked, [(1, raster::chunked_entry_bound(200))]);
    }

    /// A fill of exactly the capacity is chained, alone, not chunked.
    ///
    /// Mutation checked: `plan_flush()` with `q.pieces >= capacity` for
    /// `q.pieces > capacity` fails this test.
    #[test]
    fn plan_flush_chains_a_fill_of_the_capacity() {
        let queue = [fill(100, 1, 1), fill(1, 1, 1)];
        let plan = plan_flush(&queue, 100, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0], vec![1]], vec![]));
    }

    /// A chain's pieces are the sum of its fills': two fills of 40 join
    /// at capacity 100, and a third cuts.
    ///
    /// Mutation checked: `ChainLayout::add()` with `self.pieces =
    /// q.pieces;` fails this test.
    #[test]
    fn plan_flush_sums_a_chains_pieces() {
        let queue = [fill(40, 1, 1), fill(40, 1, 1), fill(40, 1, 1)];
        let plan = plan_flush(&queue, 100, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0, 1], vec![2]], vec![]));
    }

    /// A chain's rows and columns are its fills' greatest: after a fill of
    /// 128 rows and 256 columns and a small one (1 + 7 + 8 bits), a third
    /// fill needs 2 + 7 + 8, past [`MAX_BITS`], and cuts.
    ///
    /// Mutation checked: `ChainLayout::add()` with `self.rows = q.rows;`
    /// fails this test, and so does `self.columns = q.columns;`.
    #[test]
    fn plan_flush_keeps_a_chains_greatest_rows_and_columns() {
        let queue = [fill(1, 128, 256), fill(1, 1, 1), fill(1, 1, 1)];
        let plan = plan_flush(&queue, 1000, MAX_BITS);
        assert_eq!(shape(&plan), (vec![vec![0, 1], vec![2]], vec![]));
    }
}

#[cfg(test)]
mod queue_walk_tests {
    use super::*;
    use crate::model::rasterize::{cell_count, push_segment_items, segments_into};
    use crate::raster::{fill_bound, fill_box, walk_box, walk_open_and_items};
    use spinext_core::FillRule;
    use spinext_core::limits::MAX_PREPARED_COORDINATE;

    fn fill_of(points: &[(i32, i32, i32, i32)]) -> PreparedFill {
        PreparedFill {
            segments: points
                .iter()
                .map(|&(x0, y0, x1, y1)| spinext_core::Segment::new(x0, y0, x1, y1))
                .collect(),
            rule: FillRule::NonZero,
        }
    }

    /// Checks `queue_fill`'s two walks of `fill` against the model and
    /// reference functions, appending onto `segments`, `rows` and `items`
    /// as earlier fills left them: the segment list, the box, the piece
    /// bound, the cell run count, the `RasterBound` and the item table,
    /// and the reference walks' results too.
    fn check(
        fill: &PreparedFill,
        segments: &mut Vec<Segment>,
        rows: &mut Vec<[i64; 2]>,
        items: &mut Vec<BatchItem>,
    ) {
        let mut want_segments = segments.clone();
        segments_into(fill, &mut want_segments);
        let first = segments.len();
        let (b, cell_runs) = queue_walk_segments(fill, segments);
        assert_eq!(segments, &want_segments, "segments of {fill:?}");
        let s = &segments[first..];
        let (row0, column0, rows_n, columns) = fill_box(s);
        assert_eq!(
            (b.row0, b.column0, b.rows, b.columns),
            (row0, column0, rows_n, columns),
            "box of {fill:?}"
        );
        assert_eq!(b.pieces, fill_bound(s), "pieces of {fill:?}");
        assert_eq!(b, walk_box(s), "walk_box of {fill:?}");
        let mut want_items = items.clone();
        for (n, seg) in s.iter().enumerate() {
            push_segment_items(seg, n as u32, &mut want_items);
        }
        let runs: usize = s
            .iter()
            .map(|seg| cell_count(seg).div_ceil(ITEM_CELLS) as usize)
            .sum();
        assert_eq!(cell_runs, runs, "cell runs of {fill:?}");
        assert_eq!(cell_runs, want_items.len() - items.len(), "{fill:?}");
        let mut reference_items = items.clone();
        let mut reference_rows = rows.clone();
        let reference = walk_open_and_items(s, &b, &mut reference_rows, &mut reference_items);
        let bound = queue_walk_cell_runs(s, &b, cell_runs, rows, items);
        assert_eq!(bound, RasterBound::of_segments(s), "bound of {fill:?}");
        assert_eq!(bound, reference, "walk_open_and_items of {fill:?}");
        assert_eq!(items, &want_items, "items of {fill:?}");
        assert_eq!(items, &reference_items, "{fill:?}");
        assert_eq!(rows, &reference_rows, "row scratch of {fill:?}");
    }

    /// The two walks equal the model's `segments_into`, `cell_count` and
    /// `push_segment_items`, `RasterBound::of_segments` and the reference
    /// box, bound and walks on: an empty fill; an all-horizontal one; one
    /// segment, within one cell and across many along either axis, in
    /// either direction, and on the diagonal where the major axis is
    /// decided by |dy| = |dx|; segments at the largest coordinates R7
    /// admits; and 3,000 seeded random fills over R7's whole range and
    /// in small windows, closed and open. The scratch is reused throughout,
    /// and each fill is appended after a prefix the fills before left.
    ///
    /// Mutations checked, each failing this test: in
    /// `queue_walk_segments`, `dy > dx` for `dy >= dx`, `cells / ITEM_CELLS`
    /// for the rounded-up division, a horizontal segment's pieces counted,
    /// and the box's last row one short (`r1 - r0`); in
    /// `queue_walk_cell_runs`, `hi - lo > dx` for `>=`, `first: k` for
    /// `k * ITEM_CELLS`, `segment` numbered from 1, a segment's partial
    /// last row left out of the scratch, and `open` without the partial
    /// rows (`open |= running != 0`).
    #[test]
    fn queue_walks_equal_the_model() {
        let mut segments = Vec::new();
        let mut rows = Vec::new();
        let mut items = Vec::new();
        let m = MAX_PREPARED_COORDINATE;
        let fixed: Vec<Vec<(i32, i32, i32, i32)>> = vec![
            vec![],
            vec![(0, 5, 300, 5), (300, 5, -40, 5)],
            vec![(3, 4, 5, 6)],
            vec![(5, 6, 3, 4)],
            vec![(10, 700, 10, 3)],
            vec![(10, 3, 10, 700)],
            vec![(-1000, -33, 2000, 640)],
            vec![(2000, 640, -1000, -33)],
            vec![(31, 0, 63, 32)],
            vec![(0, 31, 32, 63)],
            vec![(-5, -5, 300, 300)],
            vec![(0, 32, 0, 64), (0, 64, 0, 32)],
            vec![(-m, -m, m, m), (m, m, -m, -m)],
            vec![
                (-m, m, m, -m),
                (m, -m, m, m),
                (m, m, -m, m),
                (-m, m, -m, -m),
            ],
            vec![(-m, -m, -m, m), (m, -m, -m, -m + 1), (m, m - 1, -m, m)],
        ];
        // The lists keep a short prefix from the fills before, so that
        // each fill is appended after others without the cost of cloning
        // every fill's segments and items so far.
        let keep = |segments: &mut Vec<Segment>, items: &mut Vec<BatchItem>| {
            segments.truncate(7);
            items.truncate(7);
        };
        for points in &fixed {
            keep(&mut segments, &mut items);
            check(&fill_of(points), &mut segments, &mut rows, &mut items);
        }

        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let limit = i64::from(m);
        let mut open_seen = [0usize; 2];
        for case in 0..3000 {
            let full = case % 2 == 0;
            let spread = if full {
                limit
            } else {
                [8, 40, 100, 400][(next() % 4) as usize]
            };
            let base = if full {
                0
            } else {
                (next() % (2 * (limit - spread) as u64 + 1)) as i64 - (limit - spread)
            };
            let coordinate = |r: u64| (base + (r % (2 * spread as u64 + 1)) as i64 - spread) as i32;
            let len = (next() % 24) as usize;
            let mut points: Vec<(i32, i32)> = Vec::with_capacity(len + 2);
            for _ in 0..=len {
                let (mut x, mut y) = (coordinate(next()), coordinate(next()));
                if let Some(&(px, py)) = points.last() {
                    match next() % 6 {
                        0 => y = py,
                        1 => x = px,
                        2 => y = py - py.rem_euclid(32) + (next() % 32) as i32,
                        _ => {}
                    }
                }
                points.push((x, y));
            }
            if next() % 3 != 0 && len > 1 {
                points.push(points[0]);
            }
            let fill = fill_of(
                &points
                    .windows(2)
                    .map(|w| (w[0].0, w[0].1, w[1].0, w[1].1))
                    .collect::<Vec<_>>(),
            );
            keep(&mut segments, &mut items);
            let before = segments.len();
            check(&fill, &mut segments, &mut rows, &mut items);
            open_seen[usize::from(RasterBound::of_segments(&segments[before..]).open)] += 1;
        }
        assert!(
            open_seen[0] > 500 && open_seen[1] > 500,
            "closed / open bounds: {open_seen:?}"
        );
    }
}
