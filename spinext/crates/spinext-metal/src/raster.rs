// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize stage on the GPU (`rasterize.metal`, design/006 "Stage
//! 4"): count, scan and emit a fill's pieces, sort them with the render's
//! sorter on the piece key's sorted bits, and reduce them to the entry
//! list, row table and header, byte for byte the model's
//! (`crate::model::rasterize`).
//!
//! **Sizing.** The CPU bounds a segment's pieces by the pixel rows plus
//! the pixel columns it crosses plus one (0 for a horizontal segment),
//! and a fill's by the sum. Every buffer of a rasterize is sized by that
//! bound; the piece keys `A` and `B` are kept by the caller and grown.
//!
//! **Chunks.** A fill whose bound exceeds the piece capacity is
//! rasterized in chunks of consecutive segments, each chunk's bound at
//! most the capacity (a chunk holds at least one segment). Each chunk's
//! pieces are sorted and reduced to partial sums, one per pixel, written
//! as merge keys (the pixel's sorted bits, with the partial sum's index
//! below them) after those already merged; the merge keys are then
//! sorted by the same sorter and reduced again, to partial sums for the
//! next chunk or, after the last, to the entries. The partial sums of one
//! pixel add to the sum of its pieces, so the raster equals the
//! unchunked one.
//!
//! **Items.** Count and emit run one thread per item (design/008): the
//! CPU builds the item table of the fill's segments, or of a chunk's, so
//! that no thread walks more than 2·`ITEM_CELLS` pieces. Chunks stay cut
//! at segment boundaries: they exist for the piece capacity, not for a
//! thread's time.
//!
//! **A wrong bound.** `raster_emit()` skips the keys past the bound, clamps
//! the key count to it and sets a bit of the counts buffer's `RC_OVERFLOW`.
//! The CPU reads that word of every counts buffer it gave an emit
//! (`Rasterized`'s `counts`) and panics on a set one: `rasterize()` before
//! it returns, the renderer, which does not wait for a raster placed in the
//! pool, once the raster's command buffer is seen complete.
//!
//! The renderer rasterizes queued fills in batches ([`crate::batch`]);
//! the per-fill path here serves the test seam `run_rasterize` and fills
//! over the piece capacity, whose raster `rasterize_into_pool` places in
//! the pool.

use objc2::rc::Retained;
use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLResourceOptions};
use spinext_core::Error;
use spinext_core::layout::{
    BatchItem, BatchPieceKey, Entry, MAX_KEY_CAPACITY, PIECE_SORT_LO, PoolState, RasterHeader,
    Segment,
};
use spinext_sort::metal::{IndirectCount, MetalSorter, ResultBuffer};

use crate::batch::{Arg, PoolTarget, read_at, run, write_at};
use crate::flat::{GUARD, GUARD_WORDS};
use crate::kernels::{Kernels, Plain, bytes_of, make_pipeline, upload, values_of};
use crate::metal::{
    Buffer, CommandBuffer, Device, Pipeline, commit_and_wait, compile, compute_encoder, dispatch,
    private_buffer, read_shared_range, sort_indirect,
};
use crate::model::batch::batch_items;
use crate::model::packed::RasterBound;
use crate::model::rasterize::{RasterBuffers, push_segment_items};
use crate::msl::{
    BatchParams, FILL_WORDS, LinkParams, NO_WORD, RASTER_SCAN_BLOCK, RASTER_THREADS, RC_BASE,
    RC_LOOP_WORDS, RC_MAX_I, RC_MIN_I, RC_OVERFLOW, RasterParams, ScanParams,
};
use crate::renderer::SharedTimeline;
// The counts buffer's words, as the generated header gives them to
// `rasterize.metal`.
pub(crate) use crate::msl::{RC_ENTRIES, RC_ITEMS, RC_KEYS, RC_RUNS, RC_WORDS};

/// The rasterize kernels' source, after the generated header, the batch
/// structs, the flat counts words ([`crate::msl::flat_constants()`], for
/// `RC_OVERFLOW`) and the block scan ([`crate::msl::with_scan()`]).
pub const RASTER_SOURCE: &str = include_str!("rasterize.metal");

/// The piece capacity a renderer starts with: 2^21 pieces (design/007,
/// "Bounds and chunks"), the sorter's maximum, 16 MB in each of `A` and
/// `B` when reached. A fill whose bound exceeds it is rasterized in
/// chunks.
pub const PIECE_CAPACITY: u32 = 1 << 21;

/// design/019's tail floor (section 1, T2; section 6): at the end of a
/// batch call (`rasterize_all`, `rasterize_placed_all`,
/// `rasterize_checked_all`) with early flushes on, the queue is flushed
/// early when its piece bound is at least this: 2^19 pieces, a quarter
/// chain. [`crate::renderer::testing::Hooks::set_tail_floor`] overrides
/// it.
pub const TAIL_FLOOR: u32 = 1 << 19;

/// The most merge keys of a chunked rasterize: the sorter's maximum.
const MERGE_CAPACITY: usize = MAX_KEY_CAPACITY as usize;

/// The rasterize stage's pipelines.
pub(crate) struct RasterPipelines {
    pub(crate) count: Retained<Pipeline>,
    emit: Retained<Pipeline>,
    pub(crate) scan_reduce: Retained<Pipeline>,
    pub(crate) scan_sums: Retained<Pipeline>,
    pub(crate) scan_blocks: Retained<Pipeline>,
    heads: Retained<Pipeline>,
    pub(crate) run_starts: Retained<Pipeline>,
    pub(crate) run_sums: Retained<Pipeline>,
    compact: Retained<Pipeline>,
    rows: Retained<Pipeline>,
    header: Retained<Pipeline>,
    link: Retained<Pipeline>,
    into_pool: Retained<Pipeline>,
    pub(crate) batch_init: Retained<Pipeline>,
    pub(crate) batch_emit: Retained<Pipeline>,
    pub(crate) batch_heads: Retained<Pipeline>,
    pub(crate) batch_compact: Retained<Pipeline>,
    pub(crate) batch_prefix: Retained<Pipeline>,
    pub(crate) batch_header: Retained<Pipeline>,
    pub(crate) batch_row_words: Retained<Pipeline>,
    pub(crate) batch_advance: Retained<Pipeline>,
    pub(crate) pool_copy: Retained<Pipeline>,
    pub(crate) pool_compact: Retained<Pipeline>,
}

impl RasterPipelines {
    /// Compiles `rasterize.metal` on `device`.
    ///
    /// # Panics
    ///
    /// As [`make_pipeline`] does, or if the source does not compile.
    pub(crate) fn new(device: &Device) -> Self {
        let source = format!(
            "{}\n{}\n{}",
            crate::msl::batch_declarations(),
            crate::msl::flat_constants(),
            crate::msl::with_scan("RASTER_THREADS", RASTER_SOURCE)
        );
        let library = compile(device, &source).unwrap_or_else(|e| panic!("rasterize.metal: {e}"));
        let make = |name: &str| make_pipeline(device, &library, name, RASTER_THREADS);
        Self {
            count: make("raster_count"),
            emit: make("raster_emit"),
            scan_reduce: make("raster_scan_reduce"),
            scan_sums: make("raster_scan_sums"),
            scan_blocks: make("raster_scan_blocks"),
            heads: make("raster_heads"),
            run_starts: make("raster_run_starts"),
            run_sums: make("raster_run_sums"),
            compact: make("raster_compact"),
            rows: make("raster_rows"),
            header: make("raster_header"),
            link: make("raster_link"),
            into_pool: make("raster_into_pool"),
            batch_init: make("batch_init"),
            batch_emit: make("batch_emit"),
            batch_heads: make("batch_heads"),
            batch_compact: make("batch_compact"),
            batch_prefix: make("batch_prefix"),
            batch_header: make("batch_header"),
            batch_row_words: make("batch_row_words"),
            batch_advance: make("batch_advance"),
            pool_copy: make("pool_copy"),
            pool_compact: make("pool_compact"),
        }
    }
}

/// The grid lines (multiples of 32) strictly between `from` and `to`.
fn lines_between(from: i64, to: i64) -> u64 {
    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
    if hi - lo < 2 {
        return 0;
    }
    ((hi - 1).div_euclid(32) - lo.div_euclid(32)) as u64
}

/// The bound on a segment's pieces: the pixel rows plus the pixel columns
/// it crosses plus one, or 0 for a horizontal segment, which has none
/// (R23). `model::rasterize::segment_pieces()` says why it holds.
pub fn piece_bound(s: &Segment) -> u64 {
    if s.y0 == s.y1 {
        return 0;
    }
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    lines_between(y0, y1) + lines_between(x0, x1) + 1
}

/// The row starts a raster of `segments` can need: its pixel rows plus
/// one. Every piece's row lies between the rows of the least and the
/// greatest y of the non-horizontal segments.
fn rows_cap(segments: &[Segment]) -> usize {
    let ys = segments
        .iter()
        .filter(|s| s.y0 != s.y1)
        .flat_map(|s| [s.y0, s.y1]);
    match (ys.clone().min(), ys.max()) {
        (Some(lo), Some(hi)) => {
            let rows = i64::from(hi).div_euclid(32) - i64::from(lo).div_euclid(32) + 1;
            rows as usize + 1
        }
        _ => 1,
    }
}

/// A shared buffer of `bytes` bytes (at least 16), for results the CPU
/// reads back.
fn shared(device: &Device, bytes: usize) -> Retained<Buffer> {
    device
        .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
        .expect("a shared buffer")
}

/// The piece keys `A` and `B`: two separate shared buffers with default
/// hazard tracking, grown by doubling to hold the largest bound
/// rasterized.
pub(crate) struct PieceKeys {
    pub(crate) a: Retained<Buffer>,
    pub(crate) b: Retained<Buffer>,
    keys: usize,
    /// The most keys a fill's or a chunk's emit reserves, whatever its
    /// bound, forced by a test; `u32::MAX` for none.
    pub(crate) forced: u32,
}

impl PieceKeys {
    /// Buffers of one key on `device`.
    pub(crate) fn new(device: &Device) -> Self {
        Self {
            a: shared(device, 8),
            b: shared(device, 8),
            keys: 1,
            forced: u32::MAX,
        }
    }

    /// Buffers of `bound` keys and [`GUARD_WORDS`] words on `device`, every
    /// word [`GUARD`], whose emit reserves at most `forced` keys: for a
    /// test, which finds a write past the keys reserved, however far, by
    /// [`Self::guards_intact`].
    fn guarded(device: &Device, bound: usize, forced: u32) -> Self {
        let words = vec![GUARD; 2 * bound.max(1) + GUARD_WORDS];
        Self {
            a: upload(device, &words),
            b: upload(device, &words),
            keys: bound.max(1),
            forced,
        }
    }

    /// Whether every word of `A` and `B` past the first `keys` keys is
    /// [`GUARD`], after every command buffer that wrote them completed.
    fn guards_intact(&self, keys: usize) -> bool {
        [&self.a, &self.b].into_iter().all(|buffer| {
            let words = buffer.length() / 4 - 2 * keys;
            read_at::<u32>(buffer, 8 * keys, words)
                .iter()
                .all(|&w| w == GUARD)
        })
    }

    /// The keys an emit bounded by `bound` pieces reserves: `bound`, or
    /// less when a test forced it.
    fn reserved(&self, bound: usize) -> usize {
        bound.min(self.forced as usize)
    }

    /// Grows `A` and `B` to hold at least `keys` keys: their length
    /// doubled until it holds them, but no more than [`PIECE_CAPACITY`]
    /// keys unless `keys` is more; their contents are not kept. Returns
    /// the buffers made.
    pub(crate) fn reserve(&mut self, device: &Device, keys: usize) -> u32 {
        if keys > self.keys {
            let mut n = self.keys.max(1);
            while n < keys {
                n = n.checked_mul(2).expect("a key count within usize");
            }
            let n = n.min(PIECE_CAPACITY as usize).max(keys);
            self.a = shared(device, 8 * n);
            self.b = shared(device, 8 * n);
            self.keys = n;
            2
        } else {
            0
        }
    }
}

/// What a rasterize produced.
pub(crate) struct Rasterized {
    /// The entry list, row table and header (`entry_base` and `row_base`
    /// 0).
    pub raster: RasterBuffers,
    /// With capture, the pieces after emit, every chunk's in order (which
    /// is the unchunked order); else empty.
    pub pieces: Vec<u64>,
    /// With capture, each chunk's pieces after the piece sort, chunk
    /// after chunk; else empty.
    pub sorted: Vec<u64>,
    /// The chunks the fill was rasterized in.
    pub chunks: u32,
    /// The command buffers committed.
    pub command_buffers: u32,
    /// The last command buffer committed, when the raster went into the
    /// pool without a wait.
    pub last: Option<Retained<CommandBuffer>>,
    /// The counts buffer of each emit, one per chunk, whose `RC_OVERFLOW`
    /// the CPU reads ([`overflows`]) once `last`, if any, is complete.
    pub counts: Vec<Retained<Buffer>>,
}

/// The panic when an emit's `RC_OVERFLOW` word is set: its raster lacks
/// pieces.
pub(crate) const PIECE_OVERFLOW: &str = "internal error: a fill's pieces exceeded their bound";

/// How many of the counts buffers `counts`, whose command buffers have
/// completed, have their `RC_OVERFLOW` word set.
pub(crate) fn overflows(counts: &[Retained<Buffer>]) -> u64 {
    let set = |rc: &&Retained<Buffer>| read_word(rc, RC_OVERFLOW) != 0;
    counts.iter().filter(set).count() as u64
}

/// The counts buffer, its sizes zero but for `keys` and `items`, and the
/// least and greatest column at their identities.
fn counts_buffer(device: &Device, keys: u32, items: u32) -> Retained<Buffer> {
    let mut words = [0u32; RC_WORDS];
    words[RC_KEYS as usize] = keys;
    words[RC_ITEMS as usize] = items;
    words[RC_MIN_I as usize] = i32::MAX as u32;
    words[RC_MAX_I as usize] = i32::MIN as u32;
    upload(device, &words)
}

/// A word of a counts buffer.
fn read_word(rc: &Buffer, word: u32) -> u32 {
    // SAFETY: shared storage, and every command buffer that wrote it has
    // completed (the callers read after `commit`).
    values_of::<u32>(&unsafe { read_shared_range(rc, 4 * word as usize, 4) })[0]
}

/// Commits and waits.
///
/// # Panics
///
/// If the command buffer does not complete.
fn commit(command_buffer: &CommandBuffer) {
    if let Err(e) = commit_and_wait(command_buffer) {
        panic!("internal error: rasterize's command buffer did not complete: {e}");
    }
}

/// Where a reduce writes.
enum Output<'a> {
    /// The raster: entries, their rows, the row table and the header.
    Raster {
        entries: &'a Buffer,
        entry_rows: &'a Buffer,
        row_starts: &'a Buffer,
        header: &'a Buffer,
    },
    /// Merge keys and partial sums, from the slot in the parameters.
    Partials {
        keys: &'a Buffer,
        values: &'a Buffer,
    },
}

/// The reduce kernels' parameters, for a reduce of at most `keys_cap`
/// keys (the `bound` given to [`Encoder::reduce`]) whose `values` buffer
/// holds `values_cap` partial sums (with `from_values`; else unread).
/// Both caps are written as at least 1, the length every reduce buffer
/// has.
fn raster_params(
    rule: u32,
    from_values: bool,
    to_partials: bool,
    rows_cap: usize,
    keys_cap: usize,
    values_cap: usize,
) -> [RasterParams; 1] {
    [RasterParams {
        rule,
        from_values: u32::from(from_values),
        to_partials: u32::from(to_partials),
        rows_cap: rows_cap as u32,
        keys_cap: keys_cap.max(1) as u32,
        values_cap: values_cap.max(1) as u32,
    }]
}

struct Encoder<'a> {
    k: &'a Kernels,
    command_buffer: &'a CommandBuffer,
}

impl Encoder<'_> {
    fn device(&self) -> &Device {
        &self.k.device
    }

    fn run(&self, pipeline: &Pipeline, buffers: &[&Buffer], threads: usize) {
        let groups = threads.div_ceil(RASTER_THREADS).max(1);
        dispatch(
            self.command_buffer,
            pipeline,
            buffers,
            groups,
            RASTER_THREADS,
        );
    }

    /// The exclusive scan of the first `rc[len_word]` words of `values`
    /// into `positions` (at most `bound` words), the total to
    /// `rc[total_word]`.
    fn scan(
        &self,
        values: &Buffer,
        positions: &Buffer,
        rc: &Buffer,
        len_word: u32,
        total_word: u32,
        bound: usize,
    ) {
        let p = &self.k.raster;
        let blocks = bound.div_ceil(RASTER_SCAN_BLOCK).max(1);
        let sums = private_buffer(self.device(), 4 * blocks);
        let sp = upload(
            self.device(),
            &[ScanParams {
                len_word,
                total_word,
                cap: bound as u32,
            }],
        );
        let cb = self.command_buffer;
        dispatch(
            cb,
            &p.scan_reduce,
            &[values, &sp, rc, &sums],
            blocks,
            RASTER_THREADS,
        );
        dispatch(cb, &p.scan_sums, &[&sums, &sp, rc], 1, RASTER_THREADS);
        dispatch(
            cb,
            &p.scan_blocks,
            &[values, &sp, rc, &sums, positions],
            blocks,
            RASTER_THREADS,
        );
    }

    /// Count, scan and emit: the pieces of `segments` into `keys`, one
    /// thread per row of the item table `items` (`count` rows), their
    /// number to `rc[RC_KEYS]`. `params` are the reduce's, whose `keys_cap`
    /// caps the keys written and that number: `bound`, at least 1, which
    /// `keys` must hold.
    #[expect(clippy::too_many_arguments, reason = "two internal call sites")]
    fn pieces(
        &self,
        segments: &Buffer,
        items: &Buffer,
        count: usize,
        rc: &Buffer,
        keys: &Buffer,
        params: &Buffer,
        bound: usize,
    ) {
        assert!(
            8 * bound.max(1) <= keys.length(),
            "internal error: {bound} keys in a buffer of {} bytes",
            keys.length()
        );
        let p = &self.k.raster;
        let counts = private_buffer(self.device(), 4 * count);
        let positions = private_buffer(self.device(), 4 * count);
        self.run(&p.count, &[segments, items, rc, &counts], count);
        self.scan(&counts, &positions, rc, RC_ITEMS, RC_KEYS, count);
        self.run(
            &p.emit,
            &[segments, items, rc, &positions, keys, params],
            count,
        );
    }

    /// Reduce: the first `rc[RC_KEYS]` sorted keys of `keys` (at most
    /// `bound`) summed per pixel into `out`.
    fn reduce(
        &self,
        keys: &Buffer,
        bound: usize,
        rc: &Buffer,
        params: &Buffer,
        values: &Buffer,
        out: &Output<'_>,
    ) {
        let p = &self.k.raster;
        let device = self.device();
        // At least one element of each, so that every binding holds one.
        let size = bound.max(1);
        let flags = private_buffer(device, 4 * size);
        let positions = private_buffer(device, 4 * size);
        let run_start = private_buffer(device, 4 * size);
        let run_sums = private_buffer(device, 8 * size);
        self.run(&p.heads, &[keys, rc, &flags], bound);
        self.scan(&flags, &positions, rc, RC_KEYS, RC_RUNS, bound);
        self.run(&p.run_starts, &[&flags, &positions, rc, &run_start], bound);
        // `flags` now holds which runs are kept, and `positions` their
        // numbers among the kept.
        self.run(
            &p.run_sums,
            &[keys, &run_start, rc, params, values, &run_sums, &flags],
            bound,
        );
        self.scan(&flags, &positions, rc, RC_RUNS, RC_ENTRIES, bound);
        let unused = upload::<u32>(device, &[0]);
        let (entries, entry_rows, out_keys, out_values) = match out {
            Output::Raster {
                entries,
                entry_rows,
                ..
            } => (*entries, *entry_rows, &*unused, &*unused),
            Output::Partials { keys, values } => (&*unused, &*unused, *keys, *values),
        };
        self.run(
            &p.compact,
            &[
                keys, &run_start, &run_sums, &flags, &positions, rc, params, entries, entry_rows,
                out_keys, out_values,
            ],
            bound,
        );
        if let Output::Raster {
            entries,
            entry_rows,
            row_starts,
            header,
        } = out
        {
            self.run(
                &p.rows,
                &[entry_rows, rc, params, entries, row_starts],
                bound,
            );
            self.run(&p.header, &[entry_rows, rc, params, header, row_starts], 1);
        }
    }
}

/// The raster's buffers for at most `bound` entries and `rows_cap` row
/// starts.
struct RasterOut {
    entries: Retained<Buffer>,
    entry_rows: Retained<Buffer>,
    row_starts: Retained<Buffer>,
    header: Retained<Buffer>,
}

impl RasterOut {
    fn new(device: &Device, bound: usize, rows_cap: usize) -> Self {
        Self {
            entries: shared(device, size_of::<Entry>() * bound),
            entry_rows: private_buffer(device, 4 * bound),
            row_starts: shared(device, 4 * rows_cap),
            header: shared(device, size_of::<RasterHeader>()),
        }
    }

    fn output(&self) -> Output<'_> {
        Output::Raster {
            entries: &self.entries,
            entry_rows: &self.entry_rows,
            row_starts: &self.row_starts,
            header: &self.header,
        }
    }

    /// The raster written, after its command buffer completed with the
    /// counts buffer `rc`.
    ///
    /// # Panics
    ///
    /// If the header's rows exceed the row table's buffer.
    fn read(&self, rc: &Buffer, rows_cap: usize) -> RasterBuffers {
        // SAFETY (each read): shared storage, and the command buffer that
        // wrote it has completed.
        let header: RasterHeader =
            values_of(&unsafe { read_shared_range(&self.header, 0, size_of::<RasterHeader>()) })[0];
        let rows = header.rows as usize;
        assert!(
            rows < rows_cap,
            "internal error: a raster of {rows} rows, bound {}",
            rows_cap - 1
        );
        let row_starts: Vec<u32> =
            values_of(&unsafe { read_shared_range(&self.row_starts, 0, 4 * (rows + 1)) });
        let n = read_word(rc, RC_ENTRIES) as usize;
        let entries =
            values_of(&unsafe { read_shared_range(&self.entries, 0, size_of::<Entry>() * n) });
        RasterBuffers {
            entries,
            row_starts,
            header,
        }
    }
}

/// The keys `rc[RC_KEYS]` says `buffer` holds.
fn read_keys(buffer: &Buffer, rc: &Buffer) -> Vec<u64> {
    let n = read_word(rc, RC_KEYS) as usize;
    // SAFETY: shared storage, and the command buffer that wrote it has
    // completed.
    values_of(&unsafe { read_shared_range(buffer, 0, 8 * n) })
}

/// The buffer of `keys` a sort's result names.
fn result_of<'a>(result: ResultBuffer, a: &'a Buffer, b: &'a Buffer) -> &'a Buffer {
    match result {
        ResultBuffer::A => a,
        ResultBuffer::B => b,
    }
}

/// Rasterizes `segments` under fill rule `rule` on the GPU, in chunks of
/// at most `capacity` pieces' bound, with `sorter` and the piece keys
/// `keys`, waiting for it. With `capture`, each chunk's emit is committed
/// alone so that its pieces can be read before the sort reuses `A`.
///
/// # Panics
///
/// If a command buffer does not complete, the sorter refuses its
/// arguments, a chunked fill's merged partial sums and next segment
/// exceed the sorter's maximum (a raster of about 2^21 entries), or an
/// emit found more pieces than its bound.
pub(crate) fn rasterize(
    k: &Kernels,
    sorter: &MetalSorter,
    keys: &mut PieceKeys,
    segments: &[Segment],
    rule: u32,
    capacity: u32,
    capture: bool,
) -> Rasterized {
    let bounds: Vec<u64> = segments.iter().map(piece_bound).collect();
    let total: u64 = bounds.iter().sum();
    let rows_cap = rows_cap(segments);
    let out = if total <= u64::from(capacity) {
        whole(
            k,
            sorter,
            keys,
            segments,
            total as usize,
            rule,
            rows_cap,
            capture,
        )
    } else {
        let chunks = Chunks {
            k,
            sorter,
            segments,
            bounds: &bounds,
            total,
            rule,
            rows_cap,
            capacity,
        };
        chunks
            .run(keys, capture, None)
            .expect("internal error: without a timeline a failure panics")
    };
    assert!(overflows(&out.counts) == 0, "{PIECE_OVERFLOW}");
    out
}

/// What [`rasterize_guarded`] leaves.
pub(crate) struct GuardedRun {
    /// The rasterize, with capture.
    pub out: Rasterized,
    /// Its counts buffer's words.
    pub rc: [u32; RC_WORDS],
    /// The keys reserved.
    pub reserved: usize,
    /// Every word past the keys reserved as written before the run, in
    /// both key buffers.
    pub guards_intact: bool,
}

/// [`rasterize()`] of `segments` unchunked and with capture, for a test:
/// into key buffers of its own that reserve min(bound, `reserve`) keys and
/// hold guard words from there to their end. An overflow is returned, not
/// a panic.
///
/// # Panics
///
/// As [`rasterize()`] but for the overflow; if `reserve` is 0; if the
/// bound exceeds [`PIECE_CAPACITY`].
pub(crate) fn rasterize_guarded(
    k: &Kernels,
    sorter: &MetalSorter,
    segments: &[Segment],
    rule: u32,
    reserve: u32,
) -> GuardedRun {
    assert!(reserve > 0, "a reserve of no keys");
    let total: u64 = segments.iter().map(piece_bound).sum();
    assert!(
        total <= u64::from(PIECE_CAPACITY),
        "a guarded rasterize of {total} pieces' bound"
    );
    let bound = total as usize;
    let mut keys = PieceKeys::guarded(&k.device, bound, reserve);
    let out = whole(
        k,
        sorter,
        &mut keys,
        segments,
        bound,
        rule,
        rows_cap(segments),
        true,
    );
    let reserved = keys.reserved(bound);
    GuardedRun {
        rc: read_at::<u32>(&out.counts[0], 0, RC_WORDS)
            .try_into()
            .expect("RC_WORDS words"),
        reserved,
        guards_intact: keys.guards_intact(reserved),
        out,
    }
}

/// Where a fill rasterized in chunks is placed: the pool's buffers, the
/// raster's header slot and row words, and a command buffer to encode into
/// first (holding the pool's growth, say), if any; and the timeline that
/// latches the failure of a command buffer waited for.
pub(crate) struct IntoPool<'a> {
    pub pool: PoolTarget<'a>,
    pub header: u32,
    pub first: Option<Retained<CommandBuffer>>,
    pub timeline: &'a SharedTimeline,
}

/// The most entries a fill of `segments`' bound `total` rasterized in
/// chunks can leave: the merge's capacity, or less.
pub(crate) fn chunked_entry_bound(total: u64) -> u64 {
    total.min(MERGE_CAPACITY as u64)
}

/// Rasterizes `segments` under fill rule `rule` in chunks of at most
/// `capacity` pieces' bound, as [`rasterize()`] does, and places the raster
/// at the end of `into.pool` (header at `into.header`, the fill's rows + 1
/// row words), advancing the pool's state, without waiting for it unless
/// the merged partial sums' bound reaches the merge's capacity (then it
/// waits for the count). Returns what [`Rasterized`] says of a raster in
/// the pool: the command buffers committed, the last of them, the chunks,
/// and the counts buffers, whose overflow words the caller reads once the
/// last command buffer is complete.
///
/// # Errors
///
/// [`Error::GpuFailed`] if a command buffer it waits for did not
/// complete.
///
/// # Panics
///
/// As [`rasterize()`], but for that and for an emit's overflow.
pub(crate) fn rasterize_into_pool(
    k: &Kernels,
    sorter: &MetalSorter,
    keys: &mut PieceKeys,
    segments: &[Segment],
    rule: u32,
    capacity: u32,
    into: IntoPool<'_>,
) -> Result<Rasterized, Error> {
    let bounds: Vec<u64> = segments.iter().map(piece_bound).collect();
    let chunks = Chunks {
        k,
        sorter,
        segments,
        bounds: &bounds,
        total: bounds.iter().sum(),
        rule,
        rows_cap: rows_cap(segments),
        capacity,
    };
    chunks.run(keys, false, Some(into))
}

/// The bound on the pieces of a fill of `segments`: the sum of
/// [`piece_bound`] over them.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the reference `walk_box`'s piece bound is tested against"
    )
)]
pub(crate) fn fill_bound(segments: &[Segment]) -> u64 {
    segments.iter().map(piece_bound).sum()
}

/// A fill's bound over its segments that are not horizontal, as
/// `model::batch` computes it for `BatchFill`: (row0, column0, rows,
/// columns), all 0 when there are none.
pub(crate) fn fill_box(segments: &[Segment]) -> (i32, i32, u32, u32) {
    let mut bound: Option<(i32, i32, i32, i32)> = None;
    for s in segments.iter().filter(|s| s.y0 != s.y1) {
        let (ra, rb) = (s.y0.div_euclid(32), s.y1.div_euclid(32));
        let (ca, cb) = (s.x0.div_euclid(32), s.x1.div_euclid(32));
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

/// What [`walk_box()`] finds of a fill: its box as [`fill_box()`] returns it
/// and its piece bound as [`fill_bound`] returns it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FillBox {
    /// The first pixel row.
    pub row0: i32,
    /// The first pixel column.
    pub column0: i32,
    /// The number of rows; 0 when every segment is horizontal.
    pub rows: u32,
    /// The number of columns; 0 when every segment is horizontal.
    pub columns: u32,
    /// The bound on the fill's pieces.
    pub pieces: u64,
}

/// [`lines_between`] of `a` and `b` without a branch: the multiples of
/// 32 strictly between them. ⌊(hi − 1) / 32⌋ − ⌊lo / 32⌋ counts them
/// for hi > lo and is −1 or 0 for hi = lo.
pub(crate) fn crossed(a: i32, b: i32) -> u64 {
    let (lo, hi) = (i64::from(a.min(b)), i64::from(a.max(b)));
    ((hi - 1).div_euclid(32) - lo.div_euclid(32)).max(0) as u64
}

/// The first walk of a fill's segments: its box (equal to
/// [`fill_box()`]'s) and its piece bound (equal to [`fill_bound()`]'s), both
/// over the segments that are not horizontal.
pub(crate) fn walk_box(segments: &[Segment]) -> FillBox {
    let (mut r0, mut r1, mut c0, mut c1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let mut pieces = 0u64;
    // Selects rather than branches: whether a segment is horizontal, and
    // whether it crosses a line, follow the data.
    for s in segments {
        let keep = s.y0 != s.y1;
        let (ra, rb) = (s.y0.div_euclid(32), s.y1.div_euclid(32));
        let (ca, cb) = (s.x0.div_euclid(32), s.x1.div_euclid(32));
        r0 = if keep { r0.min(ra).min(rb) } else { r0 };
        r1 = if keep { r1.max(ra).max(rb) } else { r1 };
        c0 = if keep { c0.min(ca).min(cb) } else { c0 };
        c1 = if keep { c1.max(ca).max(cb) } else { c1 };
        // `piece_bound` of a segment that is not horizontal.
        let count = crossed(s.y0, s.y1) + crossed(s.x0, s.x1) + 1;
        pieces += if keep { count } else { 0 };
    }
    if r0 > r1 {
        return FillBox::default();
    }
    FillBox {
        row0: r0,
        column0: c0,
        rows: (r1 - r0 + 1) as u32,
        columns: (c1 - c0 + 1) as u32,
        pieces,
    }
}

/// The second walk of a fill's segments, after [`walk_box()`] gave `b`:
/// appends the fill's item table to `items` (each segment's
/// [`push_segment_items`], numbered by its index in `segments`) and
/// returns the fill's [`RasterBound`], equal to
/// [`RasterBound::of_segments`]' (its `open` computed as there: whether
/// some pixel row's net signed vertical extent is not 0). `rows` is
/// scratch, one pair per row of the box and one past it (the partial
/// rows' extents and the whole rows' difference array), cleared and
/// refilled, so that
/// nothing is allocated once it has grown to the tallest fill.
pub(crate) fn walk_open_and_items(
    segments: &[Segment],
    b: &FillBox,
    rows: &mut Vec<[i64; 2]>,
    items: &mut Vec<BatchItem>,
) -> RasterBound {
    const SUB: i64 = 32;
    let n = b.rows as usize;
    rows.clear();
    rows.resize(n + 1, [0, 0]);
    let row0 = i64::from(b.row0);
    for (i, s) in segments.iter().enumerate() {
        push_segment_items(s, i as u32, items);
        if s.y0 == s.y1 {
            continue;
        }
        let sign = if s.y1 > s.y0 { 1 } else { -1 };
        let (lo, hi) = (i64::from(s.y0.min(s.y1)), i64::from(s.y0.max(s.y1)));
        let ra = lo.div_euclid(SUB);
        let rb = (hi - 1).div_euclid(SUB);
        let at = |r: i64| (r - row0) as usize;
        // When ra = rb the four terms leave row ra with
        // sign · (32 + hi − lo) − sign · 32 = sign · (hi − lo), its value
        // in `RasterBound::of_segments`, and row ra + 1 (at most the
        // extra pair past the box) with 0, so no branch is needed.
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

/// One rasterize of every segment: count, scan, emit, sort, reduce. The
/// caller reads the overflow word of the counts buffer returned.
#[expect(clippy::too_many_arguments, reason = "two internal call sites")]
fn whole(
    k: &Kernels,
    sorter: &MetalSorter,
    keys: &mut PieceKeys,
    segments: &[Segment],
    bound: usize,
    rule: u32,
    rows_cap: usize,
    capture: bool,
) -> Rasterized {
    let device = &*k.device;
    keys.reserve(device, bound);
    let bound = keys.reserved(bound);
    let items = batch_items(segments);
    let rc = counts_buffer(device, 0, items.len() as u32);
    let segs = upload(device, segments);
    let item_table = upload(device, &items);
    let out = RasterOut::new(device, bound, rows_cap);
    let params = upload(
        device,
        &raster_params(rule, false, false, rows_cap, bound, 1),
    );
    let mut command_buffer = k.command_buffer();
    Encoder {
        k,
        command_buffer: &command_buffer,
    }
    .pieces(
        &segs,
        &item_table,
        items.len(),
        &rc,
        &keys.a,
        &params,
        bound,
    );
    let mut pieces = Vec::new();
    if capture {
        commit(&command_buffer);
        pieces = read_keys(&keys.a, &rc);
        command_buffer = k.command_buffer();
    }
    let result = sort_pieces(sorter, &command_buffer, keys, &rc, bound);
    let sorted_buffer = result_of(result, &keys.a, &keys.b);
    Encoder {
        k,
        command_buffer: &command_buffer,
    }
    .reduce(sorted_buffer, bound, &rc, &params, &params, &out.output());
    commit(&command_buffer);
    let sorted = if capture {
        read_keys(sorted_buffer, &rc)
    } else {
        Vec::new()
    };
    Rasterized {
        raster: out.read(&rc, rows_cap),
        pieces,
        sorted,
        chunks: 1,
        command_buffers: if capture { 2 } else { 1 },
        last: None,
        counts: vec![rc],
    }
}

/// Encodes the piece sort of `A`'s first `rc[RC_KEYS]` keys, at most
/// `bound`, on bits `PIECE_SORT_LO` to 63.
fn sort_pieces(
    sorter: &MetalSorter,
    command_buffer: &CommandBuffer,
    keys: &PieceKeys,
    rc: &Buffer,
    bound: usize,
) -> ResultBuffer {
    let count = IndirectCount {
        buffer: rc,
        offset: 4 * RC_KEYS as usize,
        max_count: bound,
    };
    sort_indirect(
        sorter,
        command_buffer,
        &keys.a,
        &keys.b,
        count,
        PIECE_SORT_LO,
    )
    .unwrap_or_else(|e| panic!("internal error: the piece sort was refused: {e}"))
}

/// A rasterize in chunks of segments, merged by the sort (the module's
/// "Chunks"). The counts stay on the GPU: each chunk's partial sums go
/// after those merged so far, at the slot its counts buffer's `RC_BASE`
/// receives (`raster_link`), and each merge sorts as many keys as the
/// chunk's counts say. Without capture everything is encoded into one
/// command buffer, unless the bound of the merged partial sums reaches
/// the merge's capacity: then the work so far is committed and waited
/// for, and the exact count read.
struct Chunks<'a> {
    k: &'a Kernels,
    sorter: &'a MetalSorter,
    segments: &'a [Segment],
    bounds: &'a [u64],
    total: u64,
    rule: u32,
    rows_cap: usize,
    capacity: u32,
}

impl Chunks<'_> {
    /// Runs the chunks; with `into`, places the raster in the pool instead
    /// of reading it back (and returns an empty raster). A command buffer
    /// waited for that did not complete is an error with `into`, whose
    /// timeline latches it, and a panic without.
    fn run(
        &self,
        keys: &mut PieceKeys,
        capture: bool,
        into: Option<IntoPool<'_>>,
    ) -> Result<Rasterized, Error> {
        let Self {
            k,
            sorter,
            segments,
            bounds,
            total,
            rule,
            rows_cap,
            capacity,
        } = *self;
        let device = &*k.device;
        let merge_cap = MERGE_CAPACITY.min(total as usize);
        // The merge keys and partial sums, in two of each: a merge round
        // reads one and writes the other.
        let mut merge = [shared(device, 8 * merge_cap), shared(device, 8 * merge_cap)];
        let mut values = [
            private_buffer(device, 8 * merge_cap),
            private_buffer(device, 8 * merge_cap),
        ];
        let (pool, header, first, timeline) = match into {
            Some(i) => (Some(i.pool), i.header, i.first, Some(i.timeline)),
            None => (None, 0, None, None),
        };
        let wait = |cb: &Retained<CommandBuffer>| match timeline {
            Some(timeline) => timeline.commit_and_wait(cb),
            None => {
                commit(cb);
                Ok(())
            }
        };
        let mut command_buffers = 0u32;
        let mut command_buffer = first.unwrap_or_else(|| k.command_buffer());
        let submit = |cb: &mut Retained<CommandBuffer>, count: &mut u32| -> Result<(), Error> {
            wait(cb)?;
            *count += 1;
            *cb = k.command_buffer();
            Ok(())
        };
        // The counts buffer of the last merge, whose `RC_ENTRIES` is the
        // partial sums merged so far, and a bound on them.
        let mut merged: Option<Retained<Buffer>> = None;
        let mut merged_bound = 0usize;
        let mut pieces = Vec::new();
        let mut sorted = Vec::new();
        let mut counts = Vec::new();
        let mut chunks = 0u32;
        let mut next = 0usize;
        let mut left = total as usize;
        loop {
            if let Some(rc) = &merged
                && merged_bound + (capacity as usize).min(left) > merge_cap
            {
                submit(&mut command_buffer, &mut command_buffers)?;
                merged_bound = read_word(rc, RC_ENTRIES) as usize;
            }
            // The chunk: segments from `next` while their bound fits.
            let room = (capacity as usize).min(merge_cap - merged_bound);
            let first = next;
            let mut bound = 0usize;
            while next < segments.len() && (next == first || bound + bounds[next] as usize <= room)
            {
                bound += bounds[next] as usize;
                next += 1;
            }
            left -= bound;
            assert!(
                merged_bound + bound <= merge_cap,
                "internal error: a chunked rasterize needs more than {merge_cap} merge keys"
            );
            let last = next == segments.len();
            chunks += 1;

            // The chunk's pieces, sorted and reduced to partial sums after
            // those merged.
            keys.reserve(device, bound);
            let bound = keys.reserved(bound);
            let chunk = &segments[first..next];
            let items = batch_items(chunk);
            let rc = counts_buffer(device, 0, items.len() as u32);
            if let Some(m) = &merged {
                link(k, &command_buffer, m, [RC_ENTRIES, NO_WORD], &rc, RC_BASE);
            }
            let segs = upload(device, chunk);
            let item_table = upload(device, &items);
            let params = upload(
                device,
                &raster_params(rule, false, true, rows_cap, bound, 1),
            );
            Encoder {
                k,
                command_buffer: &command_buffer,
            }
            .pieces(
                &segs,
                &item_table,
                items.len(),
                &rc,
                &keys.a,
                &params,
                bound,
            );
            if capture {
                submit(&mut command_buffer, &mut command_buffers)?;
                pieces.extend(read_keys(&keys.a, &rc));
            }
            let result = sort_pieces(sorter, &command_buffer, keys, &rc, bound);
            let sorted_buffer = result_of(result, &keys.a, &keys.b);
            Encoder {
                k,
                command_buffer: &command_buffer,
            }
            .reduce(
                sorted_buffer,
                bound,
                &rc,
                &params,
                &params,
                &Output::Partials {
                    keys: &merge[0],
                    values: &values[0],
                },
            );
            if capture {
                submit(&mut command_buffer, &mut command_buffers)?;
                sorted.extend(read_keys(sorted_buffer, &rc));
            }

            // The merge: every partial sum so far, sorted by pixel and
            // summed.
            let n = merged_bound + bound;
            let mrc = counts_buffer(device, 0, 0);
            link(
                k,
                &command_buffer,
                &rc,
                [RC_BASE, RC_ENTRIES],
                &mrc,
                RC_KEYS,
            );
            counts.push(rc);
            let count = IndirectCount {
                buffer: &mrc,
                offset: 4 * RC_KEYS as usize,
                max_count: n,
            };
            let result = sort_indirect(
                sorter,
                &command_buffer,
                &merge[0],
                &merge[1],
                count,
                PIECE_SORT_LO,
            )
            .unwrap_or_else(|e| panic!("internal error: the merge sort was refused: {e}"));
            let (sorted_merge, other) = match result {
                ResultBuffer::A => (0, 1),
                ResultBuffer::B => (1, 0),
            };
            let encoder = Encoder {
                k,
                command_buffer: &command_buffer,
            };
            if last {
                let out = RasterOut::new(device, n, rows_cap);
                let params = upload(
                    device,
                    &raster_params(rule, true, false, rows_cap, n, merge_cap),
                );
                encoder.reduce(
                    &merge[sorted_merge],
                    n,
                    &mrc,
                    &params,
                    &values[0],
                    &out.output(),
                );
                let (raster, last) = match &pool {
                    Some(pool) => {
                        into_pool(k, &command_buffer, &out, &mrc, pool, header, n, rows_cap);
                        command_buffer.commit();
                        (RasterBuffers::default(), Some(command_buffer))
                    }
                    None => {
                        wait(&command_buffer)?;
                        (out.read(&mrc, rows_cap), None)
                    }
                };
                return Ok(Rasterized {
                    raster,
                    pieces,
                    sorted,
                    chunks,
                    command_buffers: command_buffers + 1,
                    last,
                    counts,
                });
            }
            let params = upload(
                device,
                &raster_params(rule, true, true, rows_cap, n, merge_cap),
            );
            encoder.reduce(
                &merge[sorted_merge],
                n,
                &mrc,
                &params,
                &values[0],
                &Output::Partials {
                    keys: &merge[other],
                    values: &values[1],
                },
            );
            merged_bound = n;
            merged = Some(mrc);
            if other == 1 {
                merge.swap(0, 1);
            }
            values.swap(0, 1);
        }
    }
}

/// Encodes `raster_link`: word `words[0]` of `src`, plus word `words[1]`
/// unless it is [`NO_WORD`], into word `word` of `dst`.
fn link(
    k: &Kernels,
    command_buffer: &CommandBuffer,
    src: &Buffer,
    words: [u32; 2],
    dst: &Buffer,
    word: u32,
) {
    let params = [LinkParams {
        a: words[0],
        b: words[1],
        dst: word,
    }];
    let encoder = compute_encoder(command_buffer);
    run(
        &encoder,
        &k.raster.link,
        &[Arg::Buf(src), Arg::Bytes(bytes_of(&params)), Arg::Buf(dst)],
        1,
    );
    encoder.endEncoding();
}

/// Encodes `raster_into_pool` and `batch_advance`: the raster in `out`
/// (at most `bound` entries, `rows_cap` row words, its entry count in
/// `rc`) placed at the end of `pool` with its header at `header`.
#[expect(clippy::too_many_arguments, reason = "one internal call site")]
fn into_pool(
    k: &Kernels,
    command_buffer: &CommandBuffer,
    out: &RasterOut,
    rc: &Buffer,
    pool: &PoolTarget<'_>,
    header: u32,
    bound: usize,
    rows_cap: usize,
) {
    let params = [crate::msl::IntoPool {
        slot: header,
        row_words: rows_cap as u32,
    }];
    // `batch_advance()` reads only `row_words`.
    let advance = [BatchParams {
        row_words: rows_cap as u32,
        lo: 64,
        ..BatchParams::default()
    }];
    let encoder = compute_encoder(command_buffer);
    run(
        &encoder,
        &k.raster.into_pool,
        &[
            Arg::Buf(&out.header),
            Arg::Buf(&out.entries),
            Arg::Buf(&out.row_starts),
            Arg::Buf(rc),
            Arg::Bytes(bytes_of(&params)),
            Arg::Buf(pool.state),
            Arg::Buf(pool.entries),
            Arg::Buf(pool.rows),
            Arg::Buf(pool.headers),
        ],
        bound.max(rows_cap),
    );
    run(
        &encoder,
        &k.raster.batch_advance,
        &[
            Arg::Buf(rc),
            Arg::Bytes(bytes_of(&advance)),
            Arg::Buf(pool.state),
        ],
        1,
    );
    encoder.endEncoding();
}

/// One rasterize kernel whose loop length comes from a word an earlier
/// kernel writes, with the input words a test gives it
/// ([`crate::renderer::testing::Hooks::run_loop_kernel`]). Each vector is
/// written at the start of its buffer and must fit it; the rest of the
/// buffer is zero.
#[derive(Clone, Debug)]
pub enum LoopKernel {
    /// `raster_run_sums()`.
    RunSums {
        /// The sorted keys.
        keys: Vec<u64>,
        /// Each run's first key.
        run_start: Vec<u32>,
        /// With `from_values` set, the partial sums (cover, area) the
        /// keys, then merge keys, index; else `None`.
        values: Option<Vec<[i32; 2]>>,
    },
    /// `raster_rows()`.
    Rows {
        /// Each entry's row.
        entry_rows: Vec<i32>,
        /// The entries.
        entries: Vec<Entry>,
        /// The row starts the row table holds.
        rows_cap: usize,
    },
    /// `batch_prefix()` of a batch of one fill, the pool's state's
    /// `entry_end` 0.
    BatchPrefix {
        /// Each entry's fill: 0, the batch's one fill. The kernel indexes
        /// the fill's scratch words with it, unclamped.
        entry_fill: Vec<u32>,
        /// Each entry's row.
        entry_row: Vec<u32>,
        /// The pool's entries.
        entries: Vec<Entry>,
    },
    /// The scan's three kernels, `raster_scan_reduce()`,
    /// `raster_scan_sums()` and `raster_scan_blocks()`.
    Scan {
        /// The values scanned.
        values: Vec<u32>,
        /// The counts word holding the length: below [`RC_LOOP_WORDS`]. The
        /// kernels index the counts buffer with it, unclamped.
        len_word: u32,
        /// The counts word the total goes to: below [`RC_LOOP_WORDS`] and not
        /// `len_word`. The kernels index the counts buffer with it,
        /// unclamped.
        total_word: u32,
    },
}

/// What [`LoopKernel`]'s run left.
#[derive(Clone, Debug)]
pub struct LoopOutput {
    /// The command buffer's result: `Err` with its error's text if it did
    /// not complete.
    pub completed: Result<(), String>,
    /// The counts buffer.
    pub rc: Vec<u32>,
    /// The kernel's word output: the run sums as cover and area words
    /// (`RunSums`), the row starts (`Rows`), the fill's scratch words
    /// (`BatchPrefix`) or the positions (`Scan`).
    pub words: Vec<u32>,
    /// The keep flags (`RunSums`); else empty.
    pub keep: Vec<u32>,
    /// The entries (`Rows`, `BatchPrefix`); else empty.
    pub entries: Vec<Entry>,
}

/// A zeroed shared buffer of `len` values of `T` (at least one) with
/// `values` written at its start.
fn seeded<T: Plain>(device: &Device, len: usize, values: &[T]) -> Retained<Buffer> {
    assert!(
        values.len() <= len.max(1),
        "{} input values for a buffer of {len}",
        values.len()
    );
    let buffer = upload(device, &vec![T::default(); len.max(1)]);
    write_at(&buffer, 0, values);
    buffer
}

/// Panics unless `kernel`'s index inputs, which no kernel clamps, are in
/// range: the scan's `len_word` and `total_word` index the counts buffer
/// and must be distinct words of it, and every `entry_fill` value indexes
/// the scratch words of the batch's one fill, so must be 0.
fn check_loop_input(kernel: &LoopKernel) {
    match kernel {
        LoopKernel::Scan {
            len_word,
            total_word,
            ..
        } => {
            assert!(
                (*len_word as usize) < RC_LOOP_WORDS,
                "the scan's len_word {len_word} is not a counts word"
            );
            assert!(
                (*total_word as usize) < RC_LOOP_WORDS,
                "the scan's total_word {total_word} is not a counts word"
            );
            assert!(
                len_word != total_word,
                "the scan's len_word and total_word are both {len_word}"
            );
        }
        LoopKernel::BatchPrefix { entry_fill, .. } => {
            assert!(
                entry_fill.iter().all(|&f| f == 0),
                "an entry_fill value is not 0, the batch's one fill"
            );
        }
        LoopKernel::RunSums { .. } | LoopKernel::Rows { .. } => {}
    }
}

/// Runs `kernel` alone at key bound `bound` with the counts buffer `rc`:
/// its buffers sized as the reduce or the chain sizes them for `bound`
/// (shared, so that the CPU writes the inputs), its parameters built by
/// the production builders for `bound`, dispatched as they dispatch it;
/// waits.
///
/// # Panics
///
/// If an input vector exceeds its buffer; if the scan's `len_word` or
/// `total_word` is not below [`RC_LOOP_WORDS`], or they are equal; if an
/// `entry_fill` value is not 0. The kernels do not clamp these words, so
/// they are checked before any buffer is made.
pub(crate) fn run_loop_kernel(
    k: &Kernels,
    kernel: &LoopKernel,
    bound: usize,
    rc: [u32; RC_WORDS],
) -> LoopOutput {
    check_loop_input(kernel);
    let device = &*k.device;
    let p = &k.raster;
    let size = bound.max(1);
    let rc_buffer = upload(device, &rc);
    let command_buffer = k.command_buffer();
    let groups = bound.div_ceil(RASTER_THREADS).max(1);
    let one = |pipeline: &Pipeline, buffers: &[&Buffer], groups: usize| {
        dispatch(&command_buffer, pipeline, buffers, groups, RASTER_THREADS);
    };
    let mut keep_buffer = None;
    let mut entries_buffer = None;
    let words_buffer = match kernel {
        LoopKernel::RunSums {
            keys,
            run_start,
            values,
        } => {
            // The piece keys as `PieceKeys::reserve` makes them for a
            // first bound; the merge values at the merge capacity, here
            // `bound`, or (without `from_values`) one unread value.
            let key_len = bound.next_power_of_two().min(PIECE_CAPACITY as usize);
            let keys = seeded(device, key_len.max(bound), keys);
            let run_start = seeded(device, size, run_start);
            let (from_values, values_cap, values) = match values {
                Some(v) => {
                    let words: Vec<u32> = v.iter().flatten().map(|&x| x as u32).collect();
                    (true, bound, seeded(device, 2 * bound, &words))
                }
                None => (false, 1, seeded::<u32>(device, 2, &[])),
            };
            let params = upload(
                device,
                &raster_params(0, from_values, false, 1, bound, values_cap),
            );
            let run_sums = seeded::<u32>(device, 2 * size, &[]);
            let keep = seeded::<u32>(device, size, &[]);
            one(
                &p.run_sums,
                &[
                    &keys, &run_start, &rc_buffer, &params, &values, &run_sums, &keep,
                ],
                groups,
            );
            keep_buffer = Some((keep, size));
            (run_sums, 2 * size)
        }
        LoopKernel::Rows {
            entry_rows,
            entries,
            rows_cap,
        } => {
            let words: Vec<u32> = entry_rows.iter().map(|&r| r as u32).collect();
            let entry_rows = seeded(device, size, &words);
            let entries = seeded(device, size, entries);
            let row_starts = seeded::<u32>(device, *rows_cap, &[]);
            let params = upload(device, &raster_params(0, false, false, *rows_cap, bound, 1));
            one(
                &p.rows,
                &[&entry_rows, &rc_buffer, &params, &entries, &row_starts],
                groups,
            );
            entries_buffer = Some((entries, size));
            (row_starts, (*rows_cap).max(1))
        }
        LoopKernel::BatchPrefix {
            entry_fill,
            entry_row,
            entries,
        } => {
            // `ChainScratch::reserve`'s lengths: a `Grown` of at least
            // 256 bytes, doubled until it holds the bytes asked for.
            let grown = |bytes: usize| {
                let mut n = 256usize;
                while n < bytes {
                    n *= 2;
                }
                n / 4
            };
            let entry_fill = seeded(device, grown(4 * bound), entry_fill);
            let entry_row = seeded(device, grown(4 * bound), entry_row);
            let state = upload(device, &[PoolState::default()]);
            let entries = seeded(device, size, entries);
            let scratch_len = grown(4 * FILL_WORDS);
            let scratch = seeded::<u32>(device, scratch_len, &[]);
            let key = BatchPieceKey::new(0, 0, 0);
            let params = upload(device, &[crate::batch::batch_params(1, 0, key, bound)]);
            one(
                &p.batch_prefix,
                &[
                    &entry_fill,
                    &entry_row,
                    &rc_buffer,
                    &state,
                    &entries,
                    &scratch,
                    &params,
                ],
                groups,
            );
            entries_buffer = Some((entries, size));
            (scratch, scratch_len)
        }
        LoopKernel::Scan {
            values,
            len_word,
            total_word,
        } => {
            let values = seeded(device, size, values);
            let positions = seeded::<u32>(device, size, &[]);
            Encoder {
                k,
                command_buffer: &command_buffer,
            }
            .scan(
                &values,
                &positions,
                &rc_buffer,
                *len_word,
                *total_word,
                bound,
            );
            (positions, size)
        }
    };
    let completed = commit_and_wait(&command_buffer);
    let (words_buffer, words_len) = words_buffer;
    LoopOutput {
        completed,
        rc: read_at(&rc_buffer, 0, RC_WORDS),
        words: read_at(&words_buffer, 0, words_len),
        keep: keep_buffer.map_or_else(Vec::new, |(b, n)| read_at(&b, 0, n)),
        entries: entries_buffer.map_or_else(Vec::new, |(b, n)| read_at(&b, 0, n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::rasterize::count_pieces;

    /// The bound is at least each segment's pieces, and equals them when
    /// no cut is shared and no column of a band piece has the pair (0, 0):
    /// segments of every direction, through lattice points and not,
    /// horizontal and vertical.
    ///
    /// Mutation checked: dropping the "+ 1" makes this test fail.
    #[test]
    fn piece_bound_bounds_the_pieces() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 400) as i32 - 200
        };
        let mut exact = 0;
        for _ in 0..5000 {
            let s = Segment {
                x0: next(),
                y0: next(),
                x1: next(),
                y1: next(),
            };
            let pieces = u64::from(count_pieces(&s));
            let bound = piece_bound(&s);
            assert!(bound >= pieces, "{s:?}: bound {bound} < {pieces} pieces");
            exact += usize::from(bound == pieces);
        }
        assert!(exact > 3800, "the bound is exact for only {exact} segments");
        let diagonal = Segment {
            x0: 16,
            y0: 16,
            x1: 48,
            y1: 48,
        };
        assert_eq!((piece_bound(&diagonal), count_pieces(&diagonal)), (3, 2));
    }

    /// Checks the two walks on `segments` against the reference
    /// functions, with `rows` and `items` as left by earlier lists.
    fn check_walks(segments: &[Segment], rows: &mut Vec<[i64; 2]>, items: &mut Vec<BatchItem>) {
        let b = walk_box(segments);
        let (row0, column0, rows_n, columns) = fill_box(segments);
        assert_eq!(
            (b.row0, b.column0, b.rows, b.columns),
            (row0, column0, rows_n, columns),
            "box of {segments:?}"
        );
        assert_eq!(b.pieces, fill_bound(segments), "pieces of {segments:?}");
        let first = items.len();
        let bound = walk_open_and_items(segments, &b, rows, items);
        assert_eq!(bound, RasterBound::of_segments(segments), "{segments:?}");
        let mut want = Vec::new();
        for (n, s) in segments.iter().enumerate() {
            push_segment_items(s, n as u32, &mut want);
        }
        assert_eq!(&items[first..], &want[..], "items of {segments:?}");
    }

    /// The two walks `queue_fill` makes give the box, piece bound,
    /// `RasterBound` and item table of the reference functions exactly:
    /// on an empty list, an all-horizontal one, single segments, the
    /// fills of the Glyph and Line timing scenes, and 3,000 seeded random
    /// lists (coordinates over all of R7's range and in small windows;
    /// horizontal, vertical, sub-row and many-row segments; closed and
    /// open outlines), the scratch reused throughout.
    ///
    /// Mutations checked: the box's last row or column off by one, `open`
    /// computed without a segment's partial last row, and a horizontal
    /// segment counted in the piece bound each make this test fail.
    #[test]
    fn walks_equal_the_reference() {
        use spinext_testkit::multiapp::{Config, Granularity, MultiApp};

        let mut rows = Vec::new();
        let mut items = Vec::new();
        let seg = |x0, y0, x1, y1| Segment { x0, y0, x1, y1 };
        check_walks(&[], &mut rows, &mut items);
        check_walks(
            &[seg(0, 5, 300, 5), seg(300, 5, -40, 5), seg(7, -90, 7, -90)],
            &mut rows,
            &mut items,
        );
        for s in [
            seg(3, 4, 5, 6),
            seg(10, 70, 10, 3),
            seg(-1000, -33, 2000, 640),
            seg(31, 31, 33, 33),
            seg(0, 32, 0, 64),
        ] {
            check_walks(&[s], &mut rows, &mut items);
        }

        let mut scene_segments = 0;
        for granularity in [Granularity::Glyph, Granularity::Line] {
            let desc = MultiApp::new(Config {
                granularity,
                ..Config::default()
            })
            .expect("synthetic glyphs need no font file")
            .scene()
            .0;
            for fill in desc.fills.values() {
                let prepared = spinext_core::prepare(fill).expect("prepares");
                let segments = crate::model::rasterize::segments_of(&prepared);
                scene_segments += segments.len();
                check_walks(&segments, &mut rows, &mut items);
            }
        }
        assert!(scene_segments > 80_000, "{scene_segments} scene segments");

        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let limit = spinext_core::limits::MAX_PREPARED_COORDINATE;
        let mut open_seen = [0usize; 2];
        for case in 0..3000 {
            let full = case % 2 == 0;
            // Coordinates in [base - spread, base + spread], within R7.
            let spread = if full {
                i64::from(limit)
            } else {
                [8, 40, 100, 400][(next() % 4) as usize]
            };
            let base = if full {
                0
            } else {
                (next() % (2 * (i64::from(limit) - spread) as u64 + 1)) as i64
                    - (i64::from(limit) - spread)
            };
            let coordinate = |r: u64| (base + (r % (2 * spread as u64 + 1)) as i64 - spread) as i32;
            let len = (next() % 24) as usize;
            let mut points: Vec<(i32, i32)> = Vec::with_capacity(len + 1);
            for _ in 0..=len {
                let (mut x, mut y) = (coordinate(next()), coordinate(next()));
                if let Some(&(px, py)) = points.last() {
                    match next() % 6 {
                        0 => y = py,
                        1 => x = px,
                        // Within the previous point's pixel row.
                        2 => y = py - py.rem_euclid(32) + (next() % 32) as i32,
                        _ => {}
                    }
                }
                points.push((x, y));
            }
            let closed = next() % 3 != 0;
            if closed && len > 1 {
                let p0 = points[0];
                points.push(p0);
            }
            let segments: Vec<Segment> = points
                .windows(2)
                .map(|w| seg(w[0].0, w[0].1, w[1].0, w[1].1))
                .collect();
            open_seen[usize::from(RasterBound::of_segments(&segments).open)] += 1;
            check_walks(&segments, &mut rows, &mut items);
        }
        assert!(
            open_seen[0] > 500 && open_seen[1] > 500,
            "closed / open bounds: {open_seen:?}"
        );
    }

    /// `batch_params()` writes `pieces_cap` as the pieces bound, at least
    /// 1: the length of every batch buffer a chain sizes by it.
    ///
    /// Mutation checked: `pieces_cap: 1` in `batch_params()` makes this
    /// test fail.
    #[test]
    fn batch_params_caps_the_pieces_at_the_bound() {
        let key = BatchPieceKey::new(0, 0, 0);
        for (bound, cap) in [(0, 1), (1, 1), (1000, 1000)] {
            let p = crate::batch::batch_params(1, 0, key, bound);
            assert_eq!(p.pieces_cap, cap, "pieces_cap at bound {bound}");
        }
    }

    /// `raster_params()` writes `keys_cap` and `values_cap` as given, at
    /// least 1, and `rows_cap` as given.
    ///
    /// Mutation checked: `keys_cap: keys_cap as u32` in `raster_params()`
    /// makes this test fail.
    #[test]
    fn raster_params_write_the_caps() {
        for (rows, keys, values, want) in [
            (0, 0, 0, [0, 1, 1]),
            (1, 1, 1, [1, 1, 1]),
            (7, 64, 1000, [7, 64, 1000]),
        ] {
            let [p] = raster_params(0, true, false, rows, keys, values);
            assert_eq!(
                [p.rows_cap, p.keys_cap, p.values_cap],
                want,
                "rows_cap, keys_cap and values_cap given {rows}, {keys} and {values}"
            );
        }
    }

    /// The scan of 2048 values with the given length and total words.
    fn scan_words(len_word: u32, total_word: u32) -> LoopKernel {
        LoopKernel::Scan {
            values: vec![1; 2048],
            len_word,
            total_word,
        }
    }

    /// A batch prefix of 64 entries on one row, of the fills given.
    fn prefix_fills(entry_fill: Vec<u32>) -> LoopKernel {
        LoopKernel::BatchPrefix {
            entry_row: vec![0; entry_fill.len()],
            entries: vec![Entry::default(); entry_fill.len()],
            entry_fill,
        }
    }

    /// `run_loop_kernel()` refuses a scan length word past the counts
    /// buffer.
    ///
    /// Mutation checked: deleting the `len_word < RC_WORDS` assertion in
    /// `check_loop_input()` makes this test fail.
    #[test]
    #[should_panic(expected = "the scan's len_word 8 is not a counts word")]
    fn loop_input_refuses_a_len_word_past_the_counts() {
        check_loop_input(&scan_words(8, RC_RUNS));
    }

    /// `run_loop_kernel()` refuses a scan total word past the counts
    /// buffer.
    ///
    /// Mutation checked: deleting the `total_word < RC_WORDS` assertion in
    /// `check_loop_input()` makes this test fail.
    #[test]
    #[should_panic(expected = "the scan's total_word 8 is not a counts word")]
    fn loop_input_refuses_a_total_word_past_the_counts() {
        check_loop_input(&scan_words(RC_KEYS, 8));
    }

    /// `run_loop_kernel()` refuses a scan whose total would overwrite its
    /// length.
    ///
    /// Mutation checked: deleting the `len_word != total_word` assertion
    /// in `check_loop_input()` makes this test fail.
    #[test]
    #[should_panic(expected = "the scan's len_word and total_word are both 0")]
    fn loop_input_refuses_one_word_for_length_and_total() {
        check_loop_input(&scan_words(RC_KEYS, RC_KEYS));
    }

    /// `run_loop_kernel()` refuses a batch entry of a fill other than the
    /// batch's one fill.
    ///
    /// Mutation checked: deleting the `entry_fill` assertion in
    /// `check_loop_input()` makes this test fail.
    #[test]
    #[should_panic(expected = "an entry_fill value is not 0, the batch's one fill")]
    fn loop_input_refuses_a_second_fill() {
        let mut fills = vec![0; 64];
        fills[63] = 1;
        check_loop_input(&prefix_fills(fills));
    }

    /// The index inputs of the `gpu_bounded_loops` cases pass
    /// `check_loop_input()`: the scan's length word `RC_KEYS` and total
    /// word `RC_RUNS`, a batch of one fill, and the run sums and rows
    /// kernels, which take no such input.
    ///
    /// Mutation checked: `.all(|&f| f != 0)` in place of
    /// `.all(|&f| f == 0)` in `check_loop_input()` makes this test fail.
    #[test]
    fn loop_input_passes_the_bounded_loop_cases() {
        let run_sums = |run_start: Vec<u32>, values: Option<Vec<[i32; 2]>>| LoopKernel::RunSums {
            keys: vec![0; 64],
            run_start,
            values,
        };
        let rows = |entry_rows: Vec<i32>, rows_cap| LoopKernel::Rows {
            entries: vec![Entry::default(); entry_rows.len()],
            entry_rows,
            rows_cap,
        };
        let cases = [
            run_sums(vec![0, 0xFFFF_FFF0], None),
            run_sums(vec![0], None),
            run_sums(vec![0], Some(vec![[0, 0]; 64])),
            rows(vec![7, 3], 4),
            rows(vec![5; 64], 4),
            prefix_fills(vec![0; 64]),
            scan_words(RC_KEYS, RC_RUNS),
            scan_words(RC_KEYS, RC_RUNS),
            run_sums((0..64).collect(), None),
            rows(vec![0, 9, 3], 4),
        ];
        for kernel in &cases {
            check_loop_input(kernel);
        }
    }
}

/// The chunked rasterize on this machine's GPU. Runs only when
/// `SPINEXT_REQUIRE_METAL=1` is set (D-21), in a child process (this test
/// binary run again) under API and shader validation with a timeout, as
/// the crate's GPU harness runs its cases.
#[cfg(test)]
mod gpu_tests {
    use std::env;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use spinext_core::layout::{RULE_EVEN_ODD, RULE_NON_ZERO, Segment};

    use crate::model::rasterize;
    use crate::renderer::MetalRenderer;
    use crate::renderer::testing::Stages;

    /// Set in the child.
    const CHILD_VAR: &str = "SPINEXT_METAL_RASTER_CHUNK_CHILD";
    /// The child prints this when the case passed.
    const PASSED: &str = "SPINEXT-METAL RASTER CHUNK CASE PASSED";
    /// The child's timeout: a few hundred small command buffers.
    const TIMEOUT: Duration = Duration::from_secs(120);

    /// A closed polygon of `n` vertices around (cx, cy) in subpixels,
    /// alternating between radii `r0` and `r1`, as segments.
    fn star(cx: i32, cy: i32, r0: f64, r1: f64, n: usize) -> Vec<Segment> {
        let points: Vec<(i32, i32)> = (0..n)
            .map(|q| {
                let a = q as f64 * core::f64::consts::TAU / n as f64;
                let r = if q % 2 == 0 { r0 } else { r1 };
                (cx + (r * a.cos()) as i32, cy + (r * a.sin()) as i32)
            })
            .collect();
        (0..n)
            .map(|q| {
                let (x0, y0) = points[q];
                let (x1, y1) = points[(q + 1) % n];
                Segment { x0, y0, x1, y1 }
            })
            .collect()
    }

    /// `n` segments with endpoints from a fixed xorshift sequence in
    /// [-2000, 6000) subpixels: an open fill, horizontal segments and
    /// shared lattice points included.
    fn scatter(n: usize) -> Vec<Segment> {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 8000) as i32 - 2000
        };
        (0..n)
            .map(|q| {
                let (x0, y0, x1) = (next(), next(), next());
                let y1 = match q % 7 {
                    0 => y0,
                    1 => y0 + 32 * ((x1 - x0) / 32),
                    _ => next(),
                };
                Segment { x0, y0, x1, y1 }
            })
            .collect()
    }

    /// Segments with horizontal pieces (a shallow segment whose column cuts
    /// round to one y) and pixels whose pieces sum to (0, 0) (a segment and
    /// its reverse), beside a closed triangle.
    fn shallow_and_cancelling() -> Vec<Segment> {
        let seg = |x0, y0, x1, y1| Segment { x0, y0, x1, y1 };
        vec![
            seg(5, 10, 2000, 40),
            seg(100, 100, 900, 700),
            seg(900, 700, 100, 100),
            seg(1200, 300, 1900, 900),
            seg(1900, 900, 1000, 800),
            seg(1000, 800, 1200, 300),
        ]
    }

    /// The fills: two stars over each other, the scattered segments, a
    /// single long segment, and [`shallow_and_cancelling`].
    fn fills() -> Vec<(&'static str, Vec<Segment>, u32)> {
        let mut stars = star(3000, 2500, 2400.0, 900.0, 40);
        stars.extend(star(3600, 2900, 1500.0, 1300.0, 26));
        vec![
            ("stars, non-zero", stars.clone(), RULE_NON_ZERO),
            ("stars, even-odd", stars, RULE_EVEN_ODD),
            ("scatter", scatter(300), RULE_NON_ZERO),
            (
                "one segment",
                vec![Segment {
                    x0: -900,
                    y0: 17,
                    x1: 7000,
                    y1: 3001,
                }],
                RULE_NON_ZERO,
            ),
            (
                "shallow and cancelling",
                shallow_and_cancelling(),
                RULE_NON_ZERO,
            ),
        ]
    }

    /// The case, in the child: each fill rasterized unchunked, its pieces
    /// after emit and after the sort and its raster equal to the model's,
    /// then at piece capacities that make 2 to hundreds of chunks (1: a
    /// chunk per segment, each over the capacity), every raster equal
    /// byte for byte to the unchunked one, and the pieces after emit
    /// equal too. The shallow and cancelling fill has a horizontal piece
    /// and a pixel summing to (0, 0), so that a dropped horizontal piece
    /// or a kept (0, 0) entry differs from the model.
    fn case() {
        let shallow = shallow_and_cancelling();
        let pieces = rasterize::emit_pieces(&shallow);
        assert!(
            pieces.iter().any(|&k| rasterize::unpack_piece(k).2 == 0),
            "the shallow segment has a horizontal piece"
        );
        let (raster, _) = rasterize::rasterize(&shallow, RULE_NON_ZERO);
        let summed: std::collections::BTreeSet<(i32, i32)> = pieces
            .iter()
            .map(|&k| {
                let (px, py, _, _) = rasterize::unpack_piece(k);
                (px, py)
            })
            .collect();
        assert!(
            summed.len() > raster.entries.len(),
            "some pixel of the cancelling segments sums to (0, 0)"
        );

        let mut whole = MetalRenderer::with_stages(Stages::All).expect("a Metal device");
        for (name, segments, rule) in fills() {
            let pieces = rasterize::emit_pieces(&segments);
            let sorted = rasterize::sort_pieces(&pieces);
            let model = rasterize::reduce(&sorted, rule);
            let want = whole.run_rasterize(&segments, rule);
            assert_eq!(whole.rasterize_chunks(), 1, "{name}: unchunked");
            assert_eq!(want.pieces, pieces, "{name}: pieces against the model");
            assert_eq!(
                want.sorted_pieces, sorted,
                "{name}: sorted against the model"
            );
            assert_eq!(want.raster, model, "{name}: unchunked against the model");
            let total = want.pieces.len() as u32;
            for capacity in [1, 37, total / 5, total / 2 + 1] {
                let mut r = MetalRenderer::with_stages(Stages::All).expect("a Metal device");
                r.force_piece_capacity(capacity.max(1));
                let got = r.run_rasterize(&segments, rule);
                let what = format!("{name}, piece capacity {capacity}");
                assert!(
                    segments.len() == 1 || r.rasterize_chunks() > 1,
                    "{what}: {} chunk",
                    r.rasterize_chunks()
                );
                assert_eq!(got.pieces, want.pieces, "{what}: pieces after emit");
                assert_eq!(got.raster, want.raster, "{what}: raster");
            }
        }
    }

    /// A chunked rasterize equals the unchunked one byte for byte, and the
    /// unchunked one equals the model.
    ///
    /// Mutation checked: in `chunked`, reading each merge round's partial
    /// sums from the buffer it writes (`values` not swapped after a round)
    /// makes this test fail at "stars, non-zero, piece capacity 1"; in
    /// `rasterize.metal`, dropping horizontal pieces fails it at "stars,
    /// non-zero: pieces against the model", and keeping runs that sum to
    /// (0, 0) at "stars, non-zero: unchunked against the model".
    #[test]
    fn chunked_rasterize_equals_unchunked() {
        if env::var(CHILD_VAR).is_ok() {
            case();
            println!("{PASSED}");
            return;
        }
        if env::var("SPINEXT_REQUIRE_METAL").as_deref() != Ok("1") {
            eprintln!("chunked rasterize skipped: set SPINEXT_REQUIRE_METAL=1 to run it");
            return;
        }
        let start = Instant::now();
        let mut command = Command::new(env::current_exe().expect("the test binary's path"));
        command
            .args([
                "--exact",
                "raster::gpu_tests::chunked_rasterize_equals_unchunked",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_VAR, "1")
            .env("MTL_DEBUG_LAYER", "1");
        for name in [
            "MTL_SHADER_VALIDATION",
            "MTL_SHADER_VALIDATION_GLOBAL_MEMORY",
            "MTL_SHADER_VALIDATION_ENABLE_ERROR_REPORTING",
            "MTL_SHADER_VALIDATION_REPORT_TO_STDERR",
            "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
        ] {
            command.env(name, "1");
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the child starts");
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            thread::spawn(move || {
                let mut text = String::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_string(&mut text);
                }
                text
            })
        };
        let out = drain(
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let err = drain(
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let status = loop {
            if let Some(status) = child.try_wait().expect("the child's status") {
                break Some(status);
            }
            if start.elapsed() >= TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            thread::sleep(Duration::from_millis(20));
        };
        let (out, err) = (
            out.join().unwrap_or_default(),
            err.join().unwrap_or_default(),
        );
        let output = format!("--- stdout\n{out}\n--- stderr\n{err}");
        eprintln!("chunked rasterize: {:.1?} in the child", start.elapsed());
        let status = status.unwrap_or_else(|| panic!("timed out after {TIMEOUT:?}\n{output}"));
        assert!(status.success(), "the child failed ({status})\n{output}");
        let validation: Vec<&str> = out
            .lines()
            .chain(err.lines())
            .filter(|line| {
                let lower = line.to_ascii_lowercase();
                (lower.contains("validation") && !lower.contains("validation enabled"))
                    || lower.contains("failed assertion")
                    || lower.contains("invalid device")
                    || lower.contains("executing kernel function")
            })
            .collect();
        assert!(validation.is_empty(), "validation messages\n{output}");
        assert!(out.contains(PASSED), "the child did not pass\n{output}");
    }
}
