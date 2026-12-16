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

use objc2::rc::Retained;
use objc2_metal::{MTLDevice, MTLResourceOptions};
use spinext_core::layout::{Entry, MAX_KEY_CAPACITY, PIECE_SORT_LO, RasterHeader, Segment};
use spinext_sort::metal::{IndirectCount, MetalSorter, ResultBuffer};

use crate::kernels::{Kernels, make_pipeline, upload, values_of};
use crate::metal::{
    Buffer, CommandBuffer, Device, Pipeline, commit_and_wait, compile, dispatch, private_buffer,
    read_shared_range,
};
use crate::model::rasterize::RasterBuffers;

/// The rasterize kernels' source, after the generated header.
pub const RASTER_SOURCE: &str = include_str!("rasterize.metal");

/// Threads per threadgroup of every rasterize kernel (`RASTER_THREADS`).
const RASTER_THREADS: usize = 256;

/// Values per block of the scan (`SCAN_BLOCK`).
const SCAN_BLOCK: usize = 1024;

/// Words of the counts buffer, as `rasterize.metal` names them.
const RC_KEYS: u32 = 0;
const RC_RUNS: u32 = 1;
const RC_ENTRIES: u32 = 2;
const RC_MIN_I: u32 = 3;
const RC_MAX_I: u32 = 4;
const RC_SEGMENTS: u32 = 6;
/// The counts buffer's length in words.
const RC_WORDS: usize = 8;

/// The piece capacity a renderer starts with: 2^20 pieces, 8 MB in each
/// of `A` and `B`. A fill whose bound exceeds it is rasterized in chunks.
pub const PIECE_CAPACITY: u32 = 1 << 20;

/// The most merge keys of a chunked rasterize: the sorter's maximum.
const MERGE_CAPACITY: usize = MAX_KEY_CAPACITY as usize;

/// The rasterize stage's pipelines.
pub(crate) struct RasterPipelines {
    count: Retained<Pipeline>,
    emit: Retained<Pipeline>,
    scan_reduce: Retained<Pipeline>,
    scan_sums: Retained<Pipeline>,
    scan_blocks: Retained<Pipeline>,
    heads: Retained<Pipeline>,
    run_starts: Retained<Pipeline>,
    run_sums: Retained<Pipeline>,
    compact: Retained<Pipeline>,
    rows: Retained<Pipeline>,
    header: Retained<Pipeline>,
}

impl RasterPipelines {
    /// Compiles `rasterize.metal` on `device`.
    ///
    /// # Panics
    ///
    /// As [`make_pipeline`] does, or if the source does not compile.
    pub(crate) fn new(device: &Device) -> Self {
        let library =
            compile(device, RASTER_SOURCE).unwrap_or_else(|e| panic!("rasterize.metal: {e}"));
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
/// (R23 to R25).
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
/// hazard tracking, grown to the largest bound rasterized.
pub(crate) struct PieceKeys {
    a: Retained<Buffer>,
    b: Retained<Buffer>,
    keys: usize,
}

impl PieceKeys {
    /// Buffers of one key on `device`.
    pub(crate) fn new(device: &Device) -> Self {
        Self {
            a: shared(device, 8),
            b: shared(device, 8),
            keys: 1,
        }
    }

    /// Grows `A` and `B` to hold at least `keys` keys; their contents are
    /// not kept.
    fn reserve(&mut self, device: &Device, keys: usize) {
        if keys > self.keys {
            self.a = shared(device, 8 * keys);
            self.b = shared(device, 8 * keys);
            self.keys = keys;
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
}

/// The counts buffer, its sizes zero but for `keys` and `segments`, and
/// the least and greatest column at their identities.
fn counts_buffer(device: &Device, keys: u32, segments: u32) -> Retained<Buffer> {
    let mut words = [0u32; RC_WORDS];
    words[RC_KEYS as usize] = keys;
    words[RC_SEGMENTS as usize] = segments;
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

/// The reduce kernels' parameters (`RasterParams`).
fn raster_params(
    rule: u32,
    from_values: bool,
    to_partials: bool,
    base: usize,
    rows_cap: usize,
) -> [u32; 5] {
    [
        rule,
        u32::from(from_values),
        u32::from(to_partials),
        base as u32,
        rows_cap as u32,
    ]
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
        let blocks = bound.div_ceil(SCAN_BLOCK).max(1);
        let sums = private_buffer(self.device(), 4 * blocks);
        let sp = upload(self.device(), &[len_word, total_word]);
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

    /// Count, scan and emit: the pieces of `segments` into `keys`, their
    /// number to `rc[RC_KEYS]`.
    fn pieces(&self, segments: &Buffer, count: usize, rc: &Buffer, keys: &Buffer) {
        let p = &self.k.raster;
        let counts = private_buffer(self.device(), 4 * count);
        let positions = private_buffer(self.device(), 4 * count);
        self.run(&p.count, &[segments, rc, &counts], count);
        self.scan(&counts, &positions, rc, RC_SEGMENTS, RC_KEYS, count);
        self.run(&p.emit, &[segments, rc, &positions, keys], count);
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
/// `keys`. With `capture`, each chunk's emit is committed alone so that
/// its pieces can be read before the sort reuses `A`.
///
/// # Panics
///
/// If a command buffer does not complete, the sorter refuses its
/// arguments, or a chunked fill's merged partial sums and next segment
/// exceed the sorter's maximum (a raster of about 2^21 entries).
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
    if total <= u64::from(capacity) {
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
        chunked(
            k, sorter, keys, segments, &bounds, total, rule, rows_cap, capacity, capture,
        )
    }
}

/// The bound on the pieces of a fill of `segments`: the sum of
/// [`piece_bound`] over them.
pub(crate) fn fill_bound(segments: &[Segment]) -> u64 {
    segments.iter().map(piece_bound).sum()
}

/// A fill whose rasterize is encoded in a group's command buffer, read
/// after it completes.
struct Pending {
    rc: Retained<Buffer>,
    out: RasterOut,
    rows_cap: usize,
}

/// Rasterizes every fill of `fills` (segments and fill rule) on the GPU
/// in one command buffer and one wait, and returns their rasters in
/// order. Each fill has piece keys of its own, sized by its bound, so
/// that no fill's work waits on another's; the caller keeps the sum of
/// the bounds within the piece capacity. Each raster equals what
/// [`rasterize`] gives for the fill unchunked.
///
/// # Panics
///
/// If the command buffer does not complete, or the sorter refuses its
/// arguments.
pub(crate) fn rasterize_group(
    k: &Kernels,
    sorter: &MetalSorter,
    fills: &[(Vec<Segment>, u32)],
) -> Vec<RasterBuffers> {
    let device = &*k.device;
    let command_buffer = k.command_buffer();
    let pending: Vec<Pending> = fills
        .iter()
        .map(|(segments, rule)| {
            let bound = fill_bound(segments) as usize;
            let rows_cap = rows_cap(segments);
            let mut keys = PieceKeys::new(device);
            keys.reserve(device, bound);
            let rc = counts_buffer(device, 0, segments.len() as u32);
            let segs = upload(device, segments);
            let out = RasterOut::new(device, bound, rows_cap);
            let params = upload(device, &raster_params(*rule, false, false, 0, rows_cap));
            let encoder = Encoder {
                k,
                command_buffer: &command_buffer,
            };
            encoder.pieces(&segs, segments.len(), &rc, &keys.a);
            let result = sort_pieces(sorter, &command_buffer, &keys, &rc, bound);
            let sorted = result_of(result, &keys.a, &keys.b);
            encoder.reduce(sorted, bound, &rc, &params, &params, &out.output());
            Pending { rc, out, rows_cap }
        })
        .collect();
    commit(&command_buffer);
    pending
        .iter()
        .map(|p| p.out.read(&p.rc, p.rows_cap))
        .collect()
}

/// One rasterize of every segment: count, scan, emit, sort, reduce.
#[expect(clippy::too_many_arguments, reason = "one internal call site")]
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
    let rc = counts_buffer(device, 0, segments.len() as u32);
    let segs = upload(device, segments);
    let out = RasterOut::new(device, bound, rows_cap);
    let params = upload(device, &raster_params(rule, false, false, 0, rows_cap));
    let mut command_buffer = k.command_buffer();
    Encoder {
        k,
        command_buffer: &command_buffer,
    }
    .pieces(&segs, segments.len(), &rc, &keys.a);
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
    sorter
        .sort_indirect(command_buffer, &keys.a, &keys.b, count, PIECE_SORT_LO)
        .unwrap_or_else(|e| panic!("internal error: the piece sort was refused: {e}"))
}

/// A rasterize in chunks of segments, merged by the sort (the module's
/// "Chunks").
#[expect(clippy::too_many_arguments, reason = "one internal call site")]
fn chunked(
    k: &Kernels,
    sorter: &MetalSorter,
    keys: &mut PieceKeys,
    segments: &[Segment],
    bounds: &[u64],
    total: u64,
    rule: u32,
    rows_cap: usize,
    capacity: u32,
    capture: bool,
) -> Rasterized {
    let device = &*k.device;
    let merge_cap = MERGE_CAPACITY.min(total as usize);
    // The merge keys and partial sums, in two of each: a merge round reads
    // one and writes the other.
    let mut merge = [shared(device, 8 * merge_cap), shared(device, 8 * merge_cap)];
    let mut values = [
        private_buffer(device, 8 * merge_cap),
        private_buffer(device, 8 * merge_cap),
    ];
    let mut merged = 0usize;
    let mut pieces = Vec::new();
    let mut sorted = Vec::new();
    let mut chunks = 0u32;
    let mut next = 0usize;
    loop {
        // The chunk: segments from `next` while their bound fits.
        let room = (capacity as usize).min(merge_cap - merged);
        let first = next;
        let mut bound = 0usize;
        while next < segments.len() && (next == first || bound + bounds[next] as usize <= room) {
            bound += bounds[next] as usize;
            next += 1;
        }
        assert!(
            merged + bound <= merge_cap,
            "internal error: a chunked rasterize needs more than {merge_cap} merge keys"
        );
        let last = next == segments.len();
        chunks += 1;

        // The chunk's pieces, sorted and reduced to partial sums after the
        // `merged` already held.
        keys.reserve(device, bound);
        let chunk = &segments[first..next];
        let rc = counts_buffer(device, 0, chunk.len() as u32);
        let segs = upload(device, chunk);
        let params = upload(device, &raster_params(rule, false, true, merged, rows_cap));
        let mut command_buffer = k.command_buffer();
        Encoder {
            k,
            command_buffer: &command_buffer,
        }
        .pieces(&segs, chunk.len(), &rc, &keys.a);
        if capture {
            commit(&command_buffer);
            pieces.extend(read_keys(&keys.a, &rc));
            command_buffer = k.command_buffer();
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
        commit(&command_buffer);
        if capture {
            sorted.extend(read_keys(sorted_buffer, &rc));
        }
        let n = merged + read_word(&rc, RC_ENTRIES) as usize;

        // The merge: every partial sum so far, sorted by pixel and summed.
        let rc = counts_buffer(device, n as u32, 0);
        let command_buffer = k.command_buffer();
        let result = sorter
            .sort(&command_buffer, &merge[0], &merge[1], n, PIECE_SORT_LO)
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
            let params = upload(device, &raster_params(rule, true, false, 0, rows_cap));
            encoder.reduce(
                &merge[sorted_merge],
                n,
                &rc,
                &params,
                &values[0],
                &out.output(),
            );
            commit(&command_buffer);
            return Rasterized {
                raster: out.read(&rc, rows_cap),
                pieces,
                sorted,
                chunks,
            };
        }
        let params = upload(device, &raster_params(rule, true, true, 0, rows_cap));
        encoder.reduce(
            &merge[sorted_merge],
            n,
            &rc,
            &params,
            &values[0],
            &Output::Partials {
                keys: &merge[other],
                values: &values[1],
            },
        );
        commit(&command_buffer);
        merged = read_word(&rc, RC_ENTRIES) as usize;
        if other == 1 {
            merge.swap(0, 1);
        }
        values.swap(0, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::rasterize::count_pieces;

    /// The bound is at least each segment's pieces, and equals them when
    /// no cut is shared: segments of every direction, through lattice
    /// points and not, horizontal and vertical.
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
        assert!(exact > 4000, "the bound is exact for only {exact} segments");
        let diagonal = Segment {
            x0: 16,
            y0: 16,
            x1: 48,
            y1: 48,
        };
        assert_eq!((piece_bound(&diagonal), count_pieces(&diagonal)), (3, 2));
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
