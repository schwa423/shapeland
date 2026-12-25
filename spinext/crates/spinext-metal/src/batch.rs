// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The batched rasterize on the GPU (`rasterize.metal`'s batch and pool
//! kernels; design/007, "Rasterize: deferred, batched, written into the
//! pool"): one chain of a fixed number of dispatches and one sort per
//! batch, writing the rasters into the pool at its end, and the pool's
//! buffers, growth and compaction.
//!
//! **The chain.** [`encode_emit`] (batch_init, raster_count, the scan,
//! batch_emit: 6 dispatches, count and emit one thread per row of the
//! CPU's item table, design/008) and [`encode_sort_reduce`] (the piece sort,
//! then batch_heads, the scan, raster_run_starts, raster_run_sums, the
//! scan, batch_compact, batch_prefix, batch_header, batch_row_words and
//! batch_advance: 14 dispatches). Every size a dispatch needs comes from
//! the CPU's tables and bounds; every count the GPU decides stays in the
//! chain's counts buffer.
//!
//! **The pool.** [`GpuPool`] holds the entries, row words, headers and
//! state in shared buffers that the kernels append to. The CPU keeps an
//! upper bound of the ends, exact after [`GpuPool::learn`], which reads
//! the headers of the rasters made since and the state once their
//! command buffers have completed. Growth doubles a buffer and copies it
//! with `pool_copy`; compaction copies the held rasters into a second set
//! of buffers with `pool_compact` and swaps the sets, so that a render
//! still running reads the old set unchanged.

use core::ffi::c_void;
use core::ptr::NonNull;

use objc2::rc::Retained;
use objc2_metal::{
    MTLBuffer, MTLCommandEncoder, MTLComputeCommandEncoder, MTLDevice, MTLResourceOptions, MTLSize,
};
use spinext_core::layout::{
    BatchFill, BatchItem, BatchPieceKey, Entry, MAX_KEY_CAPACITY, PoolState, RasterHeader, Segment,
};
use spinext_sort::metal::{IndirectCount, MetalSorter, ResultBuffer};

use crate::kernels::{Kernels, Plain, bytes_of, upload, values_of};
use crate::metal::{
    Buffer, CommandBuffer, ComputeEncoder, Device, Pipeline, commit_and_wait, compute_encoder,
    count_read, read_shared_range, sort_indirect,
};
use crate::model::batch::{Batch, BatchRun, FillSegments, batch_tables};
use crate::model::pool::PoolBuffers;
use crate::model::rasterize::RasterBuffers;
use crate::model::timeline::TimelineValue;
use crate::msl::{
    BatchParams, CompactParams, CompactRow, FILL_WORDS, RASTER_SCAN_BLOCK, RASTER_THREADS,
    RasterParams, ScanParams,
};
use crate::raster::{PieceKeys, RC_ENTRIES, RC_ITEMS, RC_KEYS, RC_RUNS, RC_WORDS};

/// Dispatches of [`encode_emit`].
const EMIT_DISPATCHES: u32 = 6;

/// Dispatches of [`encode_sort_reduce`], the sort's own excluded.
const REDUCE_DISPATCHES: u32 = 14;

/// The alignment of a chain's tables in the staging buffers, in bytes.
/// Each table is bound at its offset, and 256 bytes is an offset Metal
/// accepts for a buffer argument in any address space on every Mac GPU;
/// chosen, not measured.
pub(crate) const TABLE_ALIGN: usize = 256;

/// The capacities a renderer's pool starts with: entries, row words and
/// header slots. Chosen, not measured: about 1.2 MB in all, and each
/// array grows by doubling when a flush needs more.
pub(crate) const POOL_START: (u32, u32, u32) = (1 << 16, 1 << 14, 1 << 12);

/// A kernel argument.
#[derive(Clone, Copy)]
pub(crate) enum Arg<'a> {
    /// A buffer from its start.
    Buf(&'a Buffer),
    /// A buffer from a byte offset.
    At(&'a Buffer, usize),
    /// Bytes Metal copies when the argument is set.
    Bytes(&'a [u8]),
}

/// Encodes `pipeline` on `threads` threads (in whole threadgroups of
/// [`RASTER_THREADS`], at least one) with `args` at indices 0, 1, and so on.
pub(crate) fn run(encoder: &ComputeEncoder, pipeline: &Pipeline, args: &[Arg<'_>], threads: usize) {
    encoder.setComputePipelineState(pipeline);
    for (index, arg) in args.iter().enumerate() {
        match arg {
            // SAFETY: a live buffer at an offset inside it (the callers'
            // offsets are of tables they wrote there), retained by the
            // command buffer until it completes; the index is below the
            // 31 binding slots.
            Arg::Buf(b) => unsafe { encoder.setBuffer_offset_atIndex(Some(b), 0, index) },
            // SAFETY: as above.
            Arg::At(b, offset) => unsafe {
                encoder.setBuffer_offset_atIndex(Some(b), *offset, index);
            },
            // SAFETY: a live slice of `bytes.len()` bytes, which Metal
            // copies before returning, matching the kernel's constant
            // argument at this index.
            Arg::Bytes(bytes) => unsafe {
                encoder.setBytes_length_atIndex(
                    NonNull::new(bytes.as_ptr().cast_mut().cast::<c_void>())
                        .expect("a slice's pointer is not null"),
                    bytes.len(),
                    index,
                );
            },
        }
    }
    let recorded = args.iter().map(|arg| match arg {
        Arg::Buf(b) => crate::metal::Bound::Buffer(b, 0),
        Arg::At(b, offset) => crate::metal::Bound::Buffer(b, *offset),
        Arg::Bytes(bytes) => crate::metal::Bound::Bytes(bytes.len()),
    });
    let groups = threads.div_ceil(RASTER_THREADS).max(1);
    crate::metal::record_dispatch(pipeline, recorded, groups, RASTER_THREADS);
    let size = |n| MTLSize {
        width: n,
        height: 1,
        depth: 1,
    };
    encoder.dispatchThreadgroups_threadsPerThreadgroup(size(groups), size(RASTER_THREADS));
}

/// A Metal buffer kept and grown by doubling; each new buffer is counted
/// in the caller's count of buffers created.
pub(crate) struct Grown {
    buffer: Option<Retained<Buffer>>,
    private: bool,
}

impl Grown {
    /// A buffer of shared storage, which the CPU writes or reads.
    pub(crate) const fn shared() -> Self {
        Self {
            buffer: None,
            private: false,
        }
    }

    /// A buffer of private storage.
    pub(crate) const fn private() -> Self {
        Self {
            buffer: None,
            private: true,
        }
    }

    /// The buffer's length in bytes; 0 before it is made.
    pub(crate) fn length(&self) -> usize {
        self.buffer.as_ref().map_or(0, |b| b.length())
    }

    /// The buffer, at least `bytes` (and 256) long; a shorter one is
    /// replaced by one of its length doubled until it holds `bytes`,
    /// whose contents are unspecified.
    ///
    /// # Panics
    ///
    /// If the buffer cannot be allocated.
    pub(crate) fn reserve(
        &mut self,
        device: &Device,
        bytes: usize,
        created: &mut u32,
    ) -> Retained<Buffer> {
        let have = self.buffer.as_ref().map_or(0, |b| b.length());
        if have < bytes.max(256) {
            let mut n = have.max(256);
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
                    .expect("a grown buffer"),
            );
            *created += 1;
        }
        self.buffer.clone().expect("reserved above")
    }
}

/// Writes `values` at byte `offset` of `buffer`.
///
/// # Panics
///
/// If the buffer is too short.
pub(crate) fn write_at<T: Plain>(buffer: &Buffer, offset: usize, values: &[T]) {
    MappedMut::of(buffer).write(offset, values);
}

/// A shared buffer's mapped storage for writing, with its length and base
/// address taken once: for the callers that write a table a row at a
/// time. Every write is checked against the length.
///
/// It stands for an exclusive borrow of the bytes. Over a buffer the
/// compiler does not enforce that, since Metal's buffers are shared
/// objects and [`MappedMut::of`] can only borrow one shared; two over one
/// buffer are sound, as each holds a pointer and makes no reference.
pub(crate) struct MappedMut<'a> {
    at: *mut u8,
    len: usize,
    storage: core::marker::PhantomData<&'a mut [u8]>,
}

impl<'a> MappedMut<'a> {
    /// The storage of `buffer`: shared, and at each write used by no
    /// pending GPU work (the callers wait for any that used it).
    pub(crate) fn of(buffer: &'a Buffer) -> Self {
        Self {
            at: buffer.contents().as_ptr().cast::<u8>(),
            len: buffer.length(),
            storage: core::marker::PhantomData,
        }
    }

    /// The bytes of `bytes` as storage, for the tests.
    #[cfg(test)]
    fn of_bytes(bytes: &'a mut [u8]) -> Self {
        Self {
            at: bytes.as_mut_ptr(),
            len: bytes.len(),
            storage: core::marker::PhantomData,
        }
    }

    /// Panics unless `bytes` bytes at byte `offset` lie in the storage.
    fn check(&self, offset: usize, bytes: usize) {
        let end = offset.checked_add(bytes).expect("a range within usize");
        assert!(
            end <= self.len,
            "bytes {offset}..{end} of a buffer of {}",
            self.len
        );
    }

    /// Writes `values` at byte `offset`.
    ///
    /// # Panics
    ///
    /// If the storage is too short.
    pub(crate) fn write<T: Plain>(&mut self, offset: usize, values: &[T]) {
        let bytes = bytes_of(values);
        self.check(offset, bytes.len());
        // SAFETY: `at` is the base of `len` bytes of storage that lives
        // for `'a`, holding `offset + bytes.len()` of them (checked
        // above): a shared buffer's (every buffer the CPU writes is
        // shared), used by no pending GPU work (the callers wait for any
        // that used it) and covered by no Rust reference, or a slice
        // borrowed mutably; `bytes` is a distinct allocation.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.at.add(offset), bytes.len());
        }
    }

    /// Writes `n` values at byte `offset`, the `k`th being `value(k)`.
    ///
    /// # Panics
    ///
    /// If the storage is too short.
    pub(crate) fn write_each<T: Plain>(
        &mut self,
        offset: usize,
        n: usize,
        mut value: impl FnMut(usize) -> T,
    ) {
        let bytes = n.checked_mul(size_of::<T>()).expect("a range within usize");
        self.check(offset, bytes);
        for k in 0..n {
            // SAFETY: as in `write`, the value's bytes lying within the
            // range checked above; the store is unaligned, so any offset
            // will do.
            unsafe {
                core::ptr::write_unaligned(
                    self.at.add(offset + k * size_of::<T>()).cast::<T>(),
                    value(k),
                );
            }
        }
    }
}

/// Writes `n` copies of `value` at byte `offset` of `buffer`.
///
/// # Panics
///
/// If the buffer is too short.
pub(crate) fn fill_at<T: Plain>(buffer: &Buffer, offset: usize, n: usize, value: T) {
    MappedMut::of(buffer).write_each(offset, n, |_| value);
}

/// Writes `word` over every whole word of `buffer`, of shared storage and
/// used by no pending GPU work: what stands for memory lost
/// (`testing::Hooks::lose_at_recovery`).
pub(crate) fn overwrite(buffer: &Buffer, word: u32) {
    fill_at(buffer, 0, buffer.length() / 4, word);
}

/// Writes `bytes` bytes of 0 at byte `offset` of `buffer`.
///
/// # Panics
///
/// If the buffer is too short.
pub(crate) fn zero_at(buffer: &Buffer, offset: usize, bytes: usize) {
    let end = offset.checked_add(bytes).expect("a range within usize");
    assert!(
        end <= buffer.length(),
        "bytes {offset}..{end} of a buffer of {}",
        buffer.length()
    );
    // SAFETY: shared storage holding `end` bytes (checked above, and every
    // buffer the CPU writes is shared), of which no pending GPU work uses
    // these (the callers wait for any that used them) and no Rust
    // reference covers any.
    unsafe {
        core::ptr::write_bytes(
            buffer.contents().as_ptr().cast::<u8>().add(offset),
            0,
            bytes,
        );
    }
}

/// The value of `T` at byte `offset` of `buffer`, whose writers have
/// completed, read through a pointer into its mapped storage and counted
/// in the thread's [`crate::metal::Tally`].
///
/// # Panics
///
/// If the buffer is too short.
pub(crate) fn read_one<T: Plain>(buffer: &Buffer, offset: usize) -> T {
    Mapped::of(buffer).read(offset)
}

/// A buffer's mapped storage, whose writers have completed, with its
/// length and base address taken once: values read from it as
/// [`read_one`] reads them, their bytes counted in the thread's
/// [`crate::metal::Tally`] once, when it is dropped.
pub(crate) struct Mapped<'a> {
    at: *const u8,
    len: usize,
    /// Bytes read so far, not yet counted.
    read: usize,
    storage: core::marker::PhantomData<&'a [u8]>,
}

impl<'a> Mapped<'a> {
    /// The storage of `buffer`: shared, every command buffer that wrote
    /// it complete before any read (the callers wait first).
    pub(crate) fn of(buffer: &'a Buffer) -> Self {
        Self {
            at: buffer.contents().as_ptr().cast::<u8>().cast_const(),
            len: buffer.length(),
            read: 0,
            storage: core::marker::PhantomData,
        }
    }

    /// The bytes of `bytes` as storage, for the tests.
    #[cfg(test)]
    fn of_bytes(bytes: &'a [u8]) -> Self {
        Self {
            at: bytes.as_ptr(),
            len: bytes.len(),
            read: 0,
            storage: core::marker::PhantomData,
        }
    }

    /// The value of `T` at byte `offset`.
    ///
    /// # Panics
    ///
    /// If the storage is too short.
    pub(crate) fn read<T: Plain>(&mut self, offset: usize) -> T {
        let end = offset
            .checked_add(size_of::<T>())
            .expect("a range within usize");
        assert!(
            end <= self.len,
            "bytes {offset}..{end} of a buffer of {}",
            self.len
        );
        self.read += size_of::<T>();
        // SAFETY: `at` is the base of `len` bytes of storage that lives
        // for `'a` and that nothing writes meanwhile (shared, and every
        // command buffer that wrote it has completed: the callers wait
        // first; or a borrowed slice); `offset..end` lies within it
        // (checked above); the load is unaligned, so any offset will do,
        // and every bit pattern is a `T` (`Plain`).
        unsafe { core::ptr::read_unaligned(self.at.add(offset).cast::<T>()) }
    }
}

impl Drop for Mapped<'_> {
    fn drop(&mut self) {
        if self.read > 0 {
            count_read(self.read);
        }
    }
}

/// `n` values of `T` at byte `offset` of `buffer`, whose writers have
/// completed.
pub(crate) fn read_at<T: Plain>(buffer: &Buffer, offset: usize, n: usize) -> Vec<T> {
    // SAFETY: shared storage, and every command buffer that wrote it has
    // completed (the callers wait first).
    values_of(&unsafe { read_shared_range(buffer, offset, n * size_of::<T>()) })
}

/// The scratch buffers of a chain, shared by every chain: the GPU orders
/// one chain's use after the last's.
pub(crate) struct ChainScratch {
    counts: Grown,
    positions: Grown,
    sums: Grown,
    flags: Grown,
    run_start: Grown,
    run_sums: Grown,
    entry_fill: Grown,
    entry_row: Grown,
    fills: Grown,
}

impl ChainScratch {
    pub(crate) const fn new() -> Self {
        Self {
            counts: Grown::private(),
            positions: Grown::private(),
            sums: Grown::private(),
            flags: Grown::private(),
            run_start: Grown::private(),
            run_sums: Grown::private(),
            entry_fill: Grown::private(),
            entry_row: Grown::private(),
            fills: Grown::private(),
        }
    }
}

/// The scratch buffers of one chain, at its sizes ([`scratch_bytes`]).
pub(crate) struct Scratch {
    pub(crate) counts: Retained<Buffer>,
    pub(crate) positions: Retained<Buffer>,
    pub(crate) sums: Retained<Buffer>,
    pub(crate) flags: Retained<Buffer>,
    pub(crate) run_start: Retained<Buffer>,
    pub(crate) run_sums: Retained<Buffer>,
    pub(crate) entry_fill: Retained<Buffer>,
    pub(crate) entry_row: Retained<Buffer>,
    pub(crate) fills: Retained<Buffer>,
}

/// The bytes each of a chain's scratch buffers needs for `input`, in
/// [`Scratch`]'s field order.
pub(crate) fn scratch_bytes(input: &ChainInput<'_>) -> [usize; 9] {
    let pieces = input.pieces_bound;
    let longest = pieces.max(input.cell_run_count);
    let blocks = longest.div_ceil(RASTER_SCAN_BLOCK).max(1);
    [
        4 * input.cell_run_count,
        4 * longest,
        4 * blocks,
        4 * pieces,
        4 * pieces,
        8 * pieces,
        4 * pieces,
        4 * pieces,
        4 * FILL_WORDS * input.fill_count as usize,
    ]
}

impl ChainScratch {
    fn reserve(&mut self, device: &Device, input: &ChainInput<'_>, created: &mut u32) -> Scratch {
        let [
            counts,
            positions,
            sums,
            flags,
            run_start,
            run_sums,
            entry_fill,
            entry_row,
            fills,
        ] = scratch_bytes(input);
        let mut r = |g: &mut Grown, bytes: usize| g.reserve(device, bytes, created);
        Scratch {
            counts: r(&mut self.counts, counts),
            positions: r(&mut self.positions, positions),
            sums: r(&mut self.sums, sums),
            flags: r(&mut self.flags, flags),
            run_start: r(&mut self.run_start, run_start),
            run_sums: r(&mut self.run_sums, run_sums),
            entry_fill: r(&mut self.entry_fill, entry_fill),
            entry_row: r(&mut self.entry_row, entry_row),
            fills: r(&mut self.fills, fills),
        }
    }
}

/// One chain's tables, each in a buffer at a byte offset, and its sizes.
pub(crate) struct ChainInput<'a> {
    /// The segments, fills in batch order.
    pub segments: (&'a Buffer, usize),
    /// One word per segment: its fill's index in the batch.
    pub fill_of: (&'a Buffer, usize),
    /// The cell-run table: one [`BatchItem`] per run of up to
    /// `ITEM_CELLS` cells of one segment, in segment order.
    pub cell_runs: (&'a Buffer, usize),
    /// One [`BatchFill`] per fill.
    pub fills: (&'a Buffer, usize),
    /// The counts buffer: [`RC_WORDS`] words, zero but for `RC_ITEMS`.
    pub rc: (&'a Buffer, usize),
    /// The cell runs.
    pub cell_run_count: usize,
    /// The fills.
    pub fill_count: u32,
    /// The row words: the sum over the fills of `rows + 1`.
    pub row_words: u32,
    /// The key widths.
    pub key: BatchPieceKey,
    /// The bound of the batch's pieces.
    pub pieces_bound: usize,
}

impl ChainInput<'_> {
    /// The chain's [`BatchParams`].
    fn params(&self) -> BatchParams {
        batch_params(self.fill_count, self.row_words, self.key, self.pieces_bound)
    }
}

/// The [`BatchParams`] of a batch of `fills` fills and `row_words` row
/// words whose piece keys have the widths of `key`: from the lowest
/// sorted bit up, its column, row and fill fields; its piece bound
/// `pieces_bound`, written as at least 1.
pub(crate) fn batch_params(
    fills: u32,
    row_words: u32,
    key: BatchPieceKey,
    pieces_bound: usize,
) -> BatchParams {
    let lo = key.lo();
    let row_shift = lo + key.column_bits();
    let fill_shift = row_shift + key.row_bits();
    BatchParams {
        fills,
        row_words,
        lo,
        fill_shift,
        fill_bits: key.fill_bits(),
        row_shift,
        row_bits: key.row_bits(),
        column_shift: lo,
        column_bits: key.column_bits(),
        pieces_cap: pieces_bound.max(1) as u32,
    }
}

/// A table of a [`ChainInput`] as an argument.
fn at<'a>(table: (&'a Buffer, usize)) -> Arg<'a> {
    Arg::At(table.0, table.1)
}

/// The pool's buffers as a chain writes them.
pub(crate) struct PoolTarget<'a> {
    pub entries: &'a Buffer,
    pub rows: &'a Buffer,
    pub headers: &'a Buffer,
    pub state: &'a Buffer,
}

/// The exclusive scan of the first `rc[len_word]` words of `values` into
/// `positions` (at most `bound` words), its total to `rc[total_word]`:
/// three dispatches.
fn scan(
    k: &Kernels,
    encoder: &ComputeEncoder,
    s: &Scratch,
    values: &Buffer,
    rc: Arg<'_>,
    words: ScanParams,
    bound: usize,
) {
    scan_into(
        k,
        encoder,
        Arg::Buf(values),
        rc,
        words,
        bound,
        &s.sums,
        &s.positions,
    );
}

/// [`scan`]'s three dispatches with `values` given as an argument, bound
/// at an offset or from its start (design/017's variant binds a flat
/// chain's item counts at the chain's offset), the block sums in `sums`
/// (at least ⌈`bound` / `RASTER_SCAN_BLOCK`⌉ words) and the positions in
/// `positions` (at least `bound` words).
#[expect(
    clippy::too_many_arguments,
    reason = "the scan's three bindings and its words"
)]
pub(crate) fn scan_into(
    k: &Kernels,
    encoder: &ComputeEncoder,
    values: Arg<'_>,
    rc: Arg<'_>,
    words: ScanParams,
    bound: usize,
    sums: &Buffer,
    positions: &Buffer,
) {
    let p = &k.raster;
    let blocks = bound.div_ceil(RASTER_SCAN_BLOCK).max(1);
    let sp = bytes_of(core::slice::from_ref(&words));
    run(
        encoder,
        &p.scan_reduce,
        &[values, Arg::Bytes(sp), rc, Arg::Buf(sums)],
        blocks * RASTER_THREADS,
    );
    run(
        encoder,
        &p.scan_sums,
        &[Arg::Buf(sums), Arg::Bytes(sp), rc],
        RASTER_THREADS,
    );
    run(
        encoder,
        &p.scan_blocks,
        &[
            values,
            Arg::Bytes(sp),
            rc,
            Arg::Buf(sums),
            Arg::Buf(positions),
        ],
        blocks * RASTER_THREADS,
    );
}

/// Encodes a chain's first half into `command_buffer`, in one compute
/// pass: the fills' scratch reset, then count, scan and emit, one thread
/// per item, of every segment's pieces into `keys.a`, their number to the counts buffer's
/// `RC_KEYS`. Grows `keys` and `scratch` to the chain; returns the
/// dispatches encoded.
pub(crate) fn encode_emit(
    k: &Kernels,
    command_buffer: &CommandBuffer,
    scratch: &mut ChainScratch,
    keys: &mut PieceKeys,
    input: &ChainInput<'_>,
    created: &mut u32,
) -> u32 {
    encode_emit_after(k, command_buffer, scratch, keys, input, created, |_| {})
}

/// [`encode_emit`] with `before` encoded into the same compute pass ahead
/// of `batch_init`: design/017's flat transform and a flat chain's scan
/// and `flat_expand`, which make the item table the chain reads. Returns
/// the chain's dispatches, `before`'s excluded.
pub(crate) fn encode_emit_after(
    k: &Kernels,
    command_buffer: &CommandBuffer,
    scratch: &mut ChainScratch,
    keys: &mut PieceKeys,
    input: &ChainInput<'_>,
    created: &mut u32,
    before: impl FnOnce(&ComputeEncoder),
) -> u32 {
    let device = &*k.device;
    *created += keys.reserve(device, input.pieces_bound);
    let s = scratch.reserve(device, input, created);
    let encoder = compute_encoder(command_buffer);
    before(&encoder);
    encode_emit_into(k, &encoder, &s, &keys.a, input);
    encoder.endEncoding();
    EMIT_DISPATCHES
}

/// [`encode_emit`]'s six dispatches into `encoder`, on the scratch `s` and
/// the key buffer `keys_a`, both at least the sizes `input` needs
/// ([`scratch_bytes`], 8 bytes a key of the piece bound).
pub(crate) fn encode_emit_into(
    k: &Kernels,
    encoder: &ComputeEncoder,
    s: &Scratch,
    keys_a: &Buffer,
    input: &ChainInput<'_>,
) {
    let p = &k.raster;
    let params = [input.params()];
    let params = bytes_of(&params);
    run(
        encoder,
        &p.batch_init,
        &[Arg::Bytes(params), Arg::Buf(&s.fills)],
        input.fill_count as usize,
    );
    run(
        encoder,
        &p.count,
        &[
            at(input.segments),
            at(input.cell_runs),
            at(input.rc),
            Arg::Buf(&s.counts),
        ],
        input.cell_run_count,
    );
    scan(
        k,
        encoder,
        s,
        &s.counts,
        at(input.rc),
        ScanParams {
            len_word: RC_ITEMS,
            total_word: RC_KEYS,
            cap: input.cell_run_count as u32,
        },
        input.cell_run_count,
    );
    run(
        encoder,
        &p.batch_emit,
        &[
            at(input.segments),
            at(input.cell_runs),
            at(input.rc),
            Arg::Buf(&s.positions),
            at(input.fill_of),
            at(input.fills),
            Arg::Bytes(params),
            Arg::Buf(keys_a),
        ],
        input.cell_run_count,
    );
}

/// What [`encode_sort_reduce`] encoded.
pub(crate) struct Reduced {
    /// Dispatches, the sort's own excluded.
    pub dispatches: u32,
    /// The sort's passes; `None` when the key has no sorted bits and
    /// nothing is sorted.
    pub sort_passes: Option<u32>,
    /// The key buffer holding the sorted pieces.
    pub sorted: ResultBuffer,
}

/// Encodes a chain's second half into `command_buffer` after
/// [`encode_emit`] (with the same `scratch` and `keys`): the piece sort on
/// bits `key.lo()` to 63 (none when it is 64), then, in one compute pass,
/// the runs, the entries at the pool's end, the running sums, each fill's
/// header and row words, and the pool's state moved past the batch.
///
/// # Panics
///
/// If the sorter refuses its arguments.
pub(crate) fn encode_sort_reduce(
    k: &Kernels,
    sorter: &MetalSorter,
    command_buffer: &CommandBuffer,
    scratch: &mut ChainScratch,
    keys: &PieceKeys,
    input: &ChainInput<'_>,
    pool: &PoolTarget<'_>,
) -> Reduced {
    let mut created = 0;
    let s = scratch.reserve(&k.device, input, &mut created);
    debug_assert_eq!(created, 0, "encode_emit reserved the scratch");
    encode_sort_reduce_into(
        k,
        sorter,
        command_buffer,
        &s,
        (&keys.a, &keys.b),
        input,
        pool,
    )
}

/// [`encode_sort_reduce`] on the scratch `s` and the key buffers `keys`
/// (`A`, `B`), as [`encode_emit_into`] left them.
///
/// # Panics
///
/// If the sorter refuses its arguments.
pub(crate) fn encode_sort_reduce_into(
    k: &Kernels,
    sorter: &MetalSorter,
    command_buffer: &CommandBuffer,
    s: &Scratch,
    keys: (&Buffer, &Buffer),
    input: &ChainInput<'_>,
    pool: &PoolTarget<'_>,
) -> Reduced {
    let p = &k.raster;
    let bound = input.pieces_bound;
    let lo = input.key.lo();
    let (sorted, sort_passes) = if lo < 64 {
        let count = IndirectCount {
            buffer: input.rc.0,
            offset: input.rc.1 + 4 * RC_KEYS as usize,
            max_count: bound,
        };
        let result = sort_indirect(sorter, command_buffer, keys.0, keys.1, count, lo)
            .unwrap_or_else(|e| panic!("internal error: the batch's piece sort was refused: {e}"));
        (result, Some((64 - lo).div_ceil(8)))
    } else {
        (ResultBuffer::A, None)
    };
    let sorted_keys = match sorted {
        ResultBuffer::A => keys.0,
        ResultBuffer::B => keys.1,
    };
    let params = [input.params()];
    let params = bytes_of(&params);
    // `raster_run_sums()` reads `from_values`, 0: a key's value is its
    // own piece, and `keys_cap`, the piece bound the scratch is sized for.
    let raster_params = [RasterParams {
        keys_cap: bound.max(1) as u32,
        values_cap: 1,
        ..RasterParams::default()
    }];
    let raster_params = bytes_of(&raster_params);
    let rc = || at(input.rc);
    let fills = || at(input.fills);
    let encoder = compute_encoder(command_buffer);
    run(
        &encoder,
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
        k,
        &encoder,
        s,
        &s.flags,
        rc(),
        ScanParams {
            len_word: RC_KEYS,
            total_word: RC_RUNS,
            cap: bound as u32,
        },
        bound,
    );
    run(
        &encoder,
        &p.run_starts,
        &[
            Arg::Buf(&s.flags),
            Arg::Buf(&s.positions),
            rc(),
            Arg::Buf(&s.run_start),
        ],
        bound,
    );
    // `flags` now holds which runs are kept, and `positions` their numbers
    // among the kept.
    run(
        &encoder,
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
        k,
        &encoder,
        s,
        &s.flags,
        rc(),
        ScanParams {
            len_word: RC_RUNS,
            total_word: RC_ENTRIES,
            cap: bound as u32,
        },
        bound,
    );
    run(
        &encoder,
        &p.batch_compact,
        &[
            Arg::Buf(sorted_keys),
            Arg::Buf(&s.run_start),
            Arg::Buf(&s.run_sums),
            Arg::Buf(&s.flags),
            Arg::Buf(&s.positions),
            rc(),
            Arg::Bytes(params),
            fills(),
            Arg::Buf(pool.state),
            Arg::Buf(pool.entries),
            Arg::Buf(&s.entry_fill),
            Arg::Buf(&s.entry_row),
        ],
        bound,
    );
    run(
        &encoder,
        &p.batch_prefix,
        &[
            Arg::Buf(&s.entry_fill),
            Arg::Buf(&s.entry_row),
            rc(),
            Arg::Buf(pool.state),
            Arg::Buf(pool.entries),
            Arg::Buf(&s.fills),
            Arg::Bytes(params),
        ],
        bound,
    );
    run(
        &encoder,
        &p.batch_header,
        &[
            fills(),
            Arg::Bytes(params),
            rc(),
            Arg::Buf(pool.state),
            Arg::Buf(&s.entry_fill),
            Arg::Buf(&s.entry_row),
            Arg::Buf(&s.fills),
            Arg::Buf(pool.headers),
        ],
        input.fill_count as usize,
    );
    // `batch_row_words` reads the entry ranges `batch_header` stored in
    // the fill scratch: it stays after it in the chain.
    run(
        &encoder,
        &p.batch_row_words,
        &[
            fills(),
            Arg::Bytes(params),
            rc(),
            Arg::Buf(pool.state),
            Arg::Buf(&s.fills),
            Arg::Buf(&s.entry_row),
            Arg::Buf(pool.rows),
        ],
        input.row_words as usize,
    );
    run(
        &encoder,
        &p.batch_advance,
        &[rc(), Arg::Bytes(params), Arg::Buf(pool.state)],
        1,
    );
    encoder.endEncoding();
    Reduced {
        dispatches: REDUCE_DISPATCHES,
        sort_passes,
        sorted,
    }
}

/// Runs `fills` as one batch on the GPU into a pool loaded from `pool`,
/// which is replaced by the pool read back, and returns every stage's
/// output read back (the hooks `MetalRenderer::run_batch` and
/// `run_batch_items`), with the item table and the count step's output,
/// one word per item, which a copy after emit makes readable. Emit is
/// committed and waited for alone, so that its pieces can be read before
/// the sort reuses their buffer.
///
/// # Panics
///
/// If the batch's piece bound exceeds `MAX_KEY_CAPACITY`, `pool`'s arrays
/// are not as long as its state says, or a command buffer does not
/// complete.
pub(crate) fn run_batch(
    k: &Kernels,
    sorter: &MetalSorter,
    scratch: &mut ChainScratch,
    keys: &mut PieceKeys,
    fills: &[FillSegments<'_>],
    pool: &mut PoolBuffers,
) -> (BatchRun, Vec<BatchItem>, Vec<u32>) {
    let device = &*k.device;
    let batch = batch_tables(fills);
    assert!(
        batch.pieces_bound <= u64::from(MAX_KEY_CAPACITY),
        "a batch of {} pieces' bound",
        batch.pieces_bound
    );
    let state = pool.state;
    assert_eq!(pool.entries.len(), state.entry_end as usize, "entry array");
    assert_eq!(pool.row_starts.len(), state.row_end as usize, "row array");
    let bound = batch.pieces_bound as usize;
    let header_count = batch
        .fills
        .iter()
        .map(|f| f.header as usize + 1)
        .max()
        .unwrap_or(0)
        .max(pool.headers.len());
    let mut entries = pool.entries.clone();
    entries.resize(state.entry_end as usize + bound, Entry::default());
    let mut rows = pool.row_starts.clone();
    rows.resize(state.row_end as usize + batch.row_words as usize, 0);
    let mut headers = pool.headers.clone();
    headers.resize(header_count, RasterHeader::default());
    let target_entries = upload(device, &entries);
    let target_rows = upload(device, &rows);
    let target_headers = upload(device, &headers);
    let target_state = upload(device, &[state]);
    let segments = upload(device, &batch.segments);
    let fill_of = upload(device, &batch.fill_of);
    let fill_table = upload(device, &batch.fills);
    let cell_run_table = upload(device, &batch.items);
    let cell_run_count = batch.items.len();
    let mut rc_words = [0u32; RC_WORDS];
    rc_words[RC_ITEMS as usize] = cell_run_count as u32;
    let rc = upload(device, &rc_words);
    let input = ChainInput {
        segments: (&segments, 0),
        fill_of: (&fill_of, 0),
        cell_runs: (&cell_run_table, 0),
        fills: (&fill_table, 0),
        rc: (&rc, 0),
        cell_run_count,
        fill_count: batch.fills.len() as u32,
        row_words: batch.row_words,
        key: batch.key,
        pieces_bound: bound,
    };
    let complete = |cb: &CommandBuffer| {
        commit_and_wait(cb)
            .unwrap_or_else(|e| panic!("internal error: a batch did not complete: {e}"));
    };
    let mut created = 0;
    let cb = k.command_buffer();
    encode_emit(k, &cb, scratch, keys, &input, &mut created);
    let counts_out = upload(device, &vec![0u32; cell_run_count]);
    let counts = scratch
        .counts
        .buffer
        .clone()
        .expect("reserved by encode_emit");
    let encoder = compute_encoder(&cb);
    let words = cell_run_count as u32;
    run(
        &encoder,
        &k.raster.pool_copy,
        &[
            Arg::Buf(&counts),
            Arg::Buf(&counts_out),
            Arg::Bytes(bytes_of(&[words])),
        ],
        cell_run_count,
    );
    encoder.endEncoding();
    complete(&cb);
    let item_counts = read_at::<u32>(&counts_out, 0, cell_run_count);
    let count = read_at::<u32>(&rc, 4 * RC_KEYS as usize, 1)[0] as usize;
    let pieces = read_at::<u64>(&keys.a, 0, count);
    let cb = k.command_buffer();
    let target = PoolTarget {
        entries: &target_entries,
        rows: &target_rows,
        headers: &target_headers,
        state: &target_state,
    };
    let reduced = encode_sort_reduce(k, sorter, &cb, scratch, keys, &input, &target);
    complete(&cb);
    let sorted_keys = match reduced.sorted {
        ResultBuffer::A => &keys.a,
        ResultBuffer::B => &keys.b,
    };
    let sorted = read_at::<u64>(sorted_keys, 0, count);
    let new_state = read_at::<PoolState>(&target_state, 0, 1)[0];
    *pool = PoolBuffers {
        entries: read_at(&target_entries, 0, new_state.entry_end as usize),
        row_starts: read_at(&target_rows, 0, new_state.row_end as usize),
        headers: read_at(&target_headers, 0, header_count),
        state: new_state,
    };
    let items = read_at::<BatchItem>(&cell_run_table, 0, cell_run_count);
    let run = BatchRun {
        batch: Batch {
            segments: read_at::<Segment>(&segments, 0, batch.segments.len()),
            fill_of: read_at(&fill_of, 0, batch.fill_of.len()),
            fills: read_at::<BatchFill>(&fill_table, 0, batch.fills.len()),
            items: items.clone(),
            ..batch
        },
        pieces,
        sorted,
    };
    (run, items, item_counts)
}

// ---------------------------------------------------------------- pool

/// Where a header slot's raster is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SlotState {
    /// No raster: free for reuse.
    #[default]
    Free,
    /// Its fill is queued.
    Queued,
    /// Its raster is in the pool (or will be when the flush that made it
    /// completes).
    Held,
    /// Released before its size was learned: folded once it is learned
    /// (design/014, "Release, fold and reuse").
    Pending,
}

#[derive(Clone, Copy, Debug, Default)]
struct SlotInfo {
    state: SlotState,
    /// Its entries, once learned.
    entries: u32,
    /// Its row words: its fill's bound's rows + 1.
    row_words: u32,
    /// An upper bound on its entries until they are learned, `None` once
    /// they are: while queued, its fill's pieces' bound; from the flush
    /// that writes it, the entries that flush's bound gives it.
    entry_bound: Option<u64>,
    /// The value of the command buffer that wrote its raster (design/014,
    /// "Per-buffer state"): its header and entries are read only once it
    /// and the pool's layout value are complete (I3). 0 for a raster the
    /// CPU wrote, and until its flush is committed.
    ready_at: TimelineValue,
}

/// Whether a release needs to know what is complete
/// ([`GpuPool::release_learns`]): with `pending` a pending release held,
/// and the released slot's `state` and `entry_bound` (`None` once
/// learned).
fn release_learns(pending: bool, state: SlotState, entry_bound: Option<u64>) -> bool {
    pending || (state == SlotState::Held && entry_bound.is_some())
}

/// What a flush encoded into a command buffer not yet given a value: set
/// as it is encoded, given the value at the commit
/// ([`GpuPool::committed`]).
#[derive(Debug, Default)]
struct Uncommitted {
    /// Slots whose rasters it writes.
    slots: Vec<u32>,
    /// Whether it replaces the pool's buffers (a growth or compaction).
    layout: bool,
    /// Whether it reads the compaction's table.
    table: bool,
}

/// The raster pool in GPU buffers, and what the CPU knows of it.
pub(crate) struct GpuPool {
    /// The entries, row words and headers, shared buffers.
    pub(crate) entries: Retained<Buffer>,
    pub(crate) rows: Retained<Buffer>,
    pub(crate) headers: Retained<Buffer>,
    /// The [`PoolState`], which the kernels advance.
    pub(crate) state: Retained<Buffer>,
    /// The buffers a compaction writes, then swapped with the others.
    spare: [Grown; 3],
    /// The compaction's table.
    table: Grown,
    entry_cap: u32,
    row_cap: u32,
    header_cap: u32,
    /// An upper bound of the state: entries and row words; exact when
    /// `exact`.
    end: (u64, u64),
    exact: bool,
    /// Each slot's header, as the CPU knows it: the frame tables read
    /// them. A slot not yet learned holds an unspecified header.
    pub(crate) mirror: Vec<RasterHeader>,
    info: Vec<SlotInfo>,
    /// Free slots, the last freed (by a fold or a drop) first.
    free: Vec<u32>,
    /// Slots made by flushes whose headers are not read yet, held or
    /// pending.
    unlearned: Vec<u32>,
    /// The pending releases, oldest first.
    pending: Vec<u32>,
    /// Entries plus row words of the held rasters learned.
    live: u64,
    /// Entries plus row words of the rasters released since the last
    /// compaction.
    holes: u64,
    /// Whether the next flush compacts first.
    pub(crate) compact_pending: bool,
    /// Times a buffer grew.
    pub(crate) grows: u32,
    /// Compactions run.
    pub(crate) compactions: u32,
    /// The layout value (design/014, "Terms"): the last valued command
    /// buffer that grew or compacted the pool. A growth or compaction
    /// committed and waited for in one call (the stages below
    /// `Stages::All`, the test hooks) needs no value and leaves it.
    layout_at: TimelineValue,
    /// The last valued command buffer that wrote the pool: the
    /// `PoolState` is read only once it is complete (I3).
    last_writer: TimelineValue,
    /// The compaction's table's busy-until: the command buffer that last
    /// read it; the CPU writes it only once that is complete (I2).
    table_busy_until: Option<TimelineValue>,
    /// What was encoded since the last valued commit.
    uncommitted: Uncommitted,
}

/// A shared buffer of `bytes` bytes, zeroed.
fn zeroed(device: &Device, bytes: usize) -> Retained<Buffer> {
    let buffer = device
        .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
        .expect("a pool buffer");
    // SAFETY: a new shared buffer of at least `bytes` bytes, used by
    // nothing yet.
    unsafe { core::ptr::write_bytes(buffer.contents().as_ptr().cast::<u8>(), 0, bytes) };
    buffer
}

impl GpuPool {
    /// An empty pool holding `entries` entries, `row_words` row words and
    /// the headers of `slots` slots.
    pub(crate) fn new(device: &Device, entries: u32, row_words: u32, slots: u32) -> Self {
        Self {
            entries: zeroed(device, size_of::<Entry>() * entries as usize),
            rows: zeroed(device, 4 * row_words as usize),
            headers: zeroed(device, size_of::<RasterHeader>() * slots as usize),
            state: zeroed(device, size_of::<PoolState>()),
            spare: [Grown::shared(), Grown::shared(), Grown::shared()],
            table: Grown::shared(),
            entry_cap: entries,
            row_cap: row_words,
            header_cap: slots,
            end: (0, 0),
            exact: true,
            mirror: Vec::new(),
            info: Vec::new(),
            free: Vec::new(),
            unlearned: Vec::new(),
            pending: Vec::new(),
            live: 0,
            holes: 0,
            compact_pending: false,
            grows: 0,
            compactions: 0,
            layout_at: TimelineValue::ZERO,
            last_writer: TimelineValue::ZERO,
            table_busy_until: None,
            uncommitted: Uncommitted::default(),
        }
    }

    /// Gives `value`, the value of a command buffer just committed, to
    /// what was encoded into it since the last commit given a value: the
    /// ready-at of the slots it writes, the layout value if it grew or
    /// compacted the pool, the table's busy-until if it compacted, and
    /// the last writer if it wrote the pool at all. A command buffer
    /// committed earlier and given no value (a chunked fill's first, which
    /// may hold the compaction and growth) is covered: it completes before
    /// the valued one after it on the one queue.
    pub(crate) fn committed(&mut self, value: TimelineValue) {
        let u = core::mem::take(&mut self.uncommitted);
        for &slot in &u.slots {
            self.info[slot as usize].ready_at = value;
        }
        if u.layout {
            self.layout_at = value;
        }
        if u.table {
            self.table_busy_until = Some(value);
        }
        if u.layout || !u.slots.is_empty() {
            self.last_writer = value;
        }
    }

    /// Forgets the growth or compaction just committed and waited for in
    /// one call: complete, it needs no value (design/014, "Which command
    /// buffers get values").
    pub(crate) fn waited(&mut self) {
        debug_assert!(
            self.uncommitted.slots.is_empty(),
            "internal error: a waited command buffer with flushed slots"
        );
        self.uncommitted = Uncommitted::default();
    }

    /// Makes the pool a new one's, holding nothing, in the buffers it has
    /// (design/030, section 3): every slot, pending release and mark
    /// without a value is forgotten. Every command buffer that used the
    /// buffers must have finished. What the buffers hold but the state is
    /// unspecified, as after a growth; the counts of growths and
    /// compactions go on.
    pub(crate) fn reset(&mut self) {
        let state = PoolState {
            entry_end: 0,
            row_end: 0,
        };
        write_at(&self.state, 0, &[state]);
        self.end = (0, 0);
        self.exact = true;
        self.mirror.clear();
        self.info.clear();
        self.free.clear();
        self.unlearned.clear();
        self.pending.clear();
        self.live = 0;
        self.holes = 0;
        self.compact_pending = false;
        self.layout_at = TimelineValue::ZERO;
        self.last_writer = TimelineValue::ZERO;
        self.table_busy_until = None;
        self.uncommitted = Uncommitted::default();
    }

    /// [`overwrite`]s the pool, its state and a compaction's spare buffers
    /// with `word`.
    pub(crate) fn overwrite(&self, word: u32) {
        for buffer in [&self.entries, &self.rows, &self.headers, &self.state] {
            overwrite(buffer, word);
        }
        for buffer in self.spare.iter().filter_map(|s| s.buffer.as_ref()) {
            overwrite(buffer, word);
        }
    }

    /// I3 (design/014): a CPU read of the pool's memory guarded by
    /// `ready_at` happens only when `completed` is at least it and the
    /// layout value.
    fn check_read(&self, what: &str, ready_at: TimelineValue, completed: TimelineValue) {
        assert!(
            ready_at.max(self.layout_at) <= completed,
            "internal error: I3: {what} read at completed {}, ready at {}, layout {}",
            completed.get(),
            ready_at.get(),
            self.layout_at.get()
        );
    }

    /// The capacities: entries, row words and header slots.
    pub(crate) fn capacity(&self) -> (u32, u32, u32) {
        (self.entry_cap, self.row_cap, self.header_cap)
    }

    /// The CPU's current bound on the pool's ends: entries and row words,
    /// exact only after a read-back.
    pub(crate) fn estimated_ends(&self) -> (u64, u64) {
        self.end
    }

    /// The buffers as a chain writes them.
    pub(crate) fn target(&self) -> PoolTarget<'_> {
        PoolTarget {
            entries: &self.entries,
            rows: &self.rows,
            headers: &self.headers,
            state: &self.state,
        }
    }

    /// A slot for a raster of `row_words` row words and at most
    /// `entry_bound` entries, queued: the last freed, else a new one.
    pub(crate) fn assign(&mut self, row_words: u32, entry_bound: u64) -> u32 {
        let info = SlotInfo {
            state: SlotState::Queued,
            entries: 0,
            row_words,
            entry_bound: Some(entry_bound),
            ready_at: TimelineValue::ZERO,
        };
        match self.free.pop() {
            Some(slot) => {
                self.info[slot as usize] = info;
                slot
            }
            None => {
                self.info.push(info);
                self.mirror.push(RasterHeader::default());
                (self.info.len() - 1) as u32
            }
        }
    }

    /// `slot`'s row words and its entries: `Ok` once learned, else
    /// `Err` with the upper bound kept since it was queued or flushed.
    /// Reads only the CPU's own state.
    pub(crate) fn size(&self, slot: u32) -> (u32, Result<u32, u64>) {
        let info = &self.info[slot as usize];
        let entries = match info.entry_bound {
            None => Ok(info.entries),
            Some(bound) => Err(bound),
        };
        (info.row_words, entries)
    }

    /// Records `entries` as the upper bound on the queued `slot`'s
    /// entries that the flush writing it gives it.
    pub(crate) fn set_entry_bound(&mut self, slot: u32, entries: u64) {
        let info = &mut self.info[slot as usize];
        debug_assert_eq!(info.state, SlotState::Queued);
        info.entry_bound = Some(entries);
    }

    /// Whether `slot`'s fill is queued.
    pub(crate) fn is_queued(&self, slot: u32) -> bool {
        self.info[slot as usize].state == SlotState::Queued
    }

    /// The value after which `slot`'s raster can be read (design/014,
    /// "The public surface"): `None` while its fill is queued, else the
    /// later of its ready-at (the value of the command buffer that wrote
    /// its raster, 0 for a raster the CPU wrote) and the layout value,
    /// as they stand now.
    pub(crate) fn ready_at(&self, slot: u32) -> Option<TimelineValue> {
        let info = &self.info[slot as usize];
        (info.state != SlotState::Queued).then_some(info.ready_at.max(self.layout_at))
    }

    /// Marks the queued `slots` held, their rasters written by a flush
    /// whose bound adds `entries` entries and `row_words` row words.
    pub(crate) fn flushed(&mut self, slots: &[u32], entries: u64, row_words: u64) {
        for &slot in slots {
            self.info[slot as usize].state = SlotState::Held;
            self.unlearned.push(slot);
            self.uncommitted.slots.push(slot);
        }
        self.end.0 += entries;
        self.end.1 += row_words;
        self.exact = false;
    }

    /// Reads, without waiting, what the flushes wrote of the pool as far
    /// as `completed`, the timeline's completed value, covers it: the
    /// header and entry count of each unlearned slot (held or pending)
    /// whose ready-at and the layout value are complete, and the state if
    /// its last writer is. Returns the slots learned. Each read is checked
    /// (I3).
    pub(crate) fn learn(&mut self, completed: TimelineValue) -> Vec<u32> {
        assert!(
            self.uncommitted.slots.is_empty() && !self.uncommitted.layout,
            "internal error: the pool learned with a flush not yet given a value"
        );
        let mut learned = Vec::new();
        let mut kept = Vec::new();
        let (mut headers, mut rows) = (Mapped::of(&self.headers), Mapped::of(&self.rows));
        for slot in core::mem::take(&mut self.unlearned) {
            if self.info[slot as usize].ready_at.max(self.layout_at) > completed {
                kept.push(slot);
                continue;
            }
            self.check_read("a header", self.info[slot as usize].ready_at, completed);
            let h: RasterHeader = headers.read(slot as usize * size_of::<RasterHeader>());
            let n: u32 = rows.read(4 * (h.row_base + h.rows) as usize);
            self.mirror[slot as usize] = h;
            let info = &mut self.info[slot as usize];
            info.entries = n;
            info.entry_bound = None;
            if info.state == SlotState::Held {
                self.live += u64::from(n) + u64::from(info.row_words);
            }
            learned.push(slot);
        }
        drop((headers, rows));
        self.unlearned = kept;
        if !self.exact && self.last_writer <= completed {
            self.check_read("the pool's state", self.last_writer, completed);
            let s: PoolState = read_one(&self.state, 0);
            self.end = (s.entry_end.into(), s.row_end.into());
            self.exact = true;
        }
        learned
    }

    /// Whether releasing `slot` needs to know what is complete: a pending
    /// release is held, or `slot` holds a raster not yet learned. A queued
    /// fill, or a learned raster with no pending release, drops or folds
    /// without it.
    pub(crate) fn release_learns(&self, slot: u32) -> bool {
        let info = &self.info[slot as usize];
        release_learns(!self.pending.is_empty(), info.state, info.entry_bound)
    }

    /// Releases the held raster of `slot`, without waiting: folded at
    /// once when learned, else recorded pending, to fold once learned
    /// ([`Self::fold_pending`]).
    pub(crate) fn release(&mut self, slot: u32) {
        let info = &mut self.info[slot as usize];
        assert_eq!(info.state, SlotState::Held, "a released raster is held");
        if info.entry_bound.is_none() {
            self.live -= u64::from(info.entries) + u64::from(info.row_words);
            self.fold(slot);
        } else {
            info.state = SlotState::Pending;
            self.pending.push(slot);
        }
    }

    /// Frees the queued `slot`, whose fill was dropped from the queue
    /// before any flush: on the free list without a fold, since no size
    /// of it entered the live size or the holes.
    pub(crate) fn drop_queued(&mut self, slot: u32) {
        let info = &mut self.info[slot as usize];
        assert_eq!(info.state, SlotState::Queued, "a dropped fill is queued");
        info.state = SlotState::Free;
        self.free.push(slot);
    }

    /// Adds the learned size of `slot`, released, to the holes and puts it
    /// on the free list; the next flush compacts when the holes exceed the
    /// live size.
    fn fold(&mut self, slot: u32) {
        let info = &mut self.info[slot as usize];
        info.state = SlotState::Free;
        self.holes += u64::from(info.entries) + u64::from(info.row_words);
        self.free.push(slot);
        if self.holes > self.live {
            self.compact_pending = true;
        }
    }

    /// Folds, oldest first, every pending release that is learned and
    /// whose ready-at and the layout value are complete at `completed`.
    pub(crate) fn fold_pending(&mut self, completed: TimelineValue) {
        let mut kept = Vec::new();
        for slot in core::mem::take(&mut self.pending) {
            let info = &self.info[slot as usize];
            if info.entry_bound.is_none() && info.ready_at.max(self.layout_at) <= completed {
                self.fold(slot);
            } else {
                kept.push(slot);
            }
        }
        self.pending = kept;
    }

    /// The value a compaction waits until before it is encoded (design/014
    /// Q2 (a), "Pending releases at a compaction"): the largest max(ready-at,
    /// layout value) over the unlearned slots (held or pending) and the
    /// pending releases; `None` when there are none.
    pub(crate) fn settle_value(&self) -> Option<TimelineValue> {
        self.unlearned
            .iter()
            .chain(&self.pending)
            .map(|&slot| self.info[slot as usize].ready_at.max(self.layout_at))
            .max()
    }

    /// The compaction's table's busy-until (`None` before any compaction
    /// with a value).
    pub(crate) fn table_busy_until(&self) -> Option<TimelineValue> {
        self.table_busy_until
    }

    /// After the pending releases are settled, whether a compaction is
    /// still due: the holes exceed the live size, now exact. A due
    /// compaction no longer due is cancelled.
    pub(crate) fn recheck_compaction(&mut self) -> bool {
        self.compact_pending = self.holes > self.live;
        self.compact_pending
    }

    /// Encodes into `command_buffer` the growth of each buffer that might
    /// not hold the pool after `entries` more entries and `row_words` more
    /// row words: a new buffer of twice the length (repeatedly) and a copy
    /// of the old. The headers hold every slot made so far: slots are made
    /// only on the CPU, when a fill is queued or added, so their count is
    /// known when growth is encoded, before any kernel writes a header.
    /// Returns whether anything grew.
    pub(crate) fn encode_grow(
        &mut self,
        k: &Kernels,
        command_buffer: &CommandBuffer,
        entries: u64,
        row_words: u64,
        created: &mut u32,
    ) -> bool {
        let need = [
            self.end.0 + entries,
            self.end.1 + row_words,
            self.mirror.len() as u64,
        ];
        let sizes = [size_of::<Entry>(), 4, size_of::<RasterHeader>()];
        let mut grew = false;
        for (i, &need) in need.iter().enumerate() {
            let cap = [self.entry_cap, self.row_cap, self.header_cap][i];
            if need <= u64::from(cap) {
                continue;
            }
            let mut n = u64::from(cap).max(1);
            while n < need {
                n *= 2;
            }
            let n = u32::try_from(n).expect("a pool within 2^32 values");
            let old = [&self.entries, &self.rows, &self.headers][i].clone();
            let new = k
                .device
                .newBufferWithLength_options(
                    sizes[i] * n as usize,
                    MTLResourceOptions::StorageModeShared,
                )
                .expect("a pool buffer");
            *created += 1;
            // Past 2^32 words the old buffer would be a 16 GiB entry
            // buffer, out of reach in practice.
            let words =
                u32::try_from(sizes[i] * cap as usize / 4).expect("a pool copy within 2^32 words");
            let encoder = compute_encoder(command_buffer);
            run(
                &encoder,
                &k.raster.pool_copy,
                &[
                    Arg::Buf(&old),
                    Arg::Buf(&new),
                    Arg::Bytes(bytes_of(&[words])),
                ],
                words as usize,
            );
            encoder.endEncoding();
            match i {
                0 => (self.entries, self.entry_cap) = (new, n),
                1 => (self.rows, self.row_cap) = (new, n),
                _ => (self.headers, self.header_cap) = (new, n),
            }
            grew = true;
        }
        if grew {
            self.grows += 1;
            self.uncommitted.layout = true;
        }
        grew
    }

    /// Encodes into `command_buffer` the compaction: every held raster, in
    /// slot order, copied to the front of the spare buffers with its
    /// header's bases moved, and the state set to the held sizes; then
    /// swaps the sets. Every held raster must be learned and no release
    /// pending, and the table's
    /// last reader complete at `completed`, the timeline's completed value
    /// (I2, checked: a table written too early misplaces rasters).
    pub(crate) fn encode_compact(
        &mut self,
        k: &Kernels,
        command_buffer: &CommandBuffer,
        created: &mut u32,
        completed: TimelineValue,
    ) {
        assert!(
            self.unlearned.is_empty() && self.pending.is_empty(),
            "internal error: a compaction before the pool was learned and its releases folded"
        );
        let device = &*k.device;
        let mut table = Vec::new();
        let (mut e, mut r) = (0u32, 0u32);
        for (slot, info) in self.info.iter().enumerate() {
            if info.state != SlotState::Held {
                continue;
            }
            let h = &mut self.mirror[slot];
            table.push(CompactRow {
                slot: slot as u32,
                src_entry: h.entry_base,
                dst_entry: e,
                entries: info.entries,
                src_row: h.row_base,
                dst_row: r,
                rows: info.row_words,
                reserved: 0,
            });
            h.entry_base = e;
            h.row_base = r;
            e += info.entries;
            r += info.row_words;
        }
        let table_buffer = self.table.reserve(
            device,
            size_of_val(table.as_slice()).max(size_of::<CompactRow>()),
            created,
        );
        assert!(
            self.table_busy_until.is_none_or(|b| b <= completed),
            "internal error: I2: the compaction's table written at completed {}, busy until {:?}",
            completed.get(),
            self.table_busy_until
        );
        write_at(&table_buffer, 0, &table);
        let [se, sr, sh] = &mut self.spare;
        let new_entries = se.reserve(device, self.entries.length(), created);
        let new_rows = sr.reserve(device, self.rows.length(), created);
        let new_headers = sh.reserve(device, self.headers.length(), created);
        let params = [CompactParams {
            rasters: table.len() as u32,
            entries: e,
            row_words: r,
        }];
        let encoder = compute_encoder(command_buffer);
        run(
            &encoder,
            &k.raster.pool_compact,
            &[
                Arg::Buf(&table_buffer),
                Arg::Bytes(bytes_of(&params)),
                Arg::Buf(&self.entries),
                Arg::Buf(&self.rows),
                Arg::Buf(&self.headers),
                Arg::Buf(&new_entries),
                Arg::Buf(&new_rows),
                Arg::Buf(&new_headers),
                Arg::Buf(&self.state),
            ],
            (e + r) as usize + table.len(),
        );
        encoder.endEncoding();
        let old = [
            core::mem::replace(&mut self.entries, new_entries),
            core::mem::replace(&mut self.rows, new_rows),
            core::mem::replace(&mut self.headers, new_headers),
        ];
        for (spare, old) in self.spare.iter_mut().zip(old) {
            *spare = Grown {
                buffer: Some(old),
                private: false,
            };
        }
        self.end = (e.into(), r.into());
        self.exact = true;
        self.holes = 0;
        self.compact_pending = false;
        self.compactions += 1;
        self.uncommitted.layout = true;
        self.uncommitted.table = true;
    }

    /// Writes `raster`, made on the CPU, for the queued `slot` at the
    /// pool's end, as a batch of it alone would: entries, the row table
    /// followed by words holding its entry count up to `row_words`, the
    /// header and the state. The ends must be exact, the capacity
    /// enough, and no GPU work that uses the pool pending.
    pub(crate) fn cpu_add(&mut self, slot: u32, raster: &RasterBuffers) {
        assert!(self.exact, "internal error: a CPU write at an inexact end");
        let row_words = self.info[slot as usize].row_words;
        let (e, r) = (self.end.0 as u32, self.end.1 as u32);
        let n = raster.entries.len() as u32;
        let mut words = raster.row_starts.clone();
        words.resize(row_words as usize, n);
        write_at(
            &self.entries,
            size_of::<Entry>() * e as usize,
            &raster.entries,
        );
        write_at(&self.rows, 4 * r as usize, &words);
        let header = RasterHeader {
            entry_base: e,
            row_base: r,
            ..raster.header
        };
        write_at(
            &self.headers,
            size_of::<RasterHeader>() * slot as usize,
            &[header],
        );
        let state = PoolState {
            entry_end: e + n,
            row_end: r + row_words,
        };
        write_at(&self.state, 0, &[state]);
        self.end = (state.entry_end.into(), state.row_end.into());
        self.mirror[slot as usize] = header;
        let info = &mut self.info[slot as usize];
        info.state = SlotState::Held;
        info.entries = n;
        info.entry_bound = None;
        self.live += u64::from(n) + u64::from(row_words);
    }

    /// Whether `entries` more entries and `row_words` more row words, and
    /// the headers of every slot, fit without growth.
    pub(crate) fn fits(&self, entries: u64, row_words: u64) -> bool {
        self.end.0 + entries <= u64::from(self.entry_cap)
            && self.end.1 + row_words <= u64::from(self.row_cap)
            && self.mirror.len() as u64 <= u64::from(self.header_cap)
    }

    /// The header, row table and entries of `slot`'s raster, learned, read
    /// at `completed`, the timeline's completed value (I3, checked in
    /// every build).
    pub(crate) fn raster(
        &self,
        slot: u32,
        completed: TimelineValue,
    ) -> (RasterHeader, Vec<u32>, Vec<Entry>) {
        self.check_read("a raster", self.info[slot as usize].ready_at, completed);
        let h = self.mirror[slot as usize];
        let starts: Vec<u32> = read_at(&self.rows, 4 * h.row_base as usize, h.rows as usize + 1);
        let n = starts[h.rows as usize] as usize;
        let entries = read_at(&self.entries, size_of::<Entry>() * h.entry_base as usize, n);
        (h, starts, entries)
    }

    /// The pool read back: entries and row words to the state's ends, and
    /// the headers of every slot. Every command buffer that writes the
    /// pool must have completed: `completed` is the timeline's completed
    /// value (I3, checked).
    pub(crate) fn read_all(&self, completed: TimelineValue) -> PoolBuffers {
        self.check_read("the pool", self.last_writer, completed);
        let state: PoolState = read_at(&self.state, 0, 1)[0];
        PoolBuffers {
            entries: read_at(&self.entries, 0, state.entry_end as usize),
            row_starts: read_at(&self.rows, 0, state.row_end as usize),
            headers: read_at(
                &self.headers,
                0,
                self.mirror.len().min(self.header_cap as usize),
            ),
            state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A release learns only with a pending release held or a held raster
    /// not learned; a queued fill and a learned raster alone do not.
    ///
    /// Mutation checked: dropping `pending ||` fails this test (a learned
    /// raster with a pending release held would not learn); so does
    /// dropping `&& entry_bound.is_some()` (a learned raster alone would).
    #[test]
    fn a_release_learns_only_with_a_pending_release_or_an_unlearned_raster() {
        use SlotState::{Held, Queued};
        assert!(!release_learns(false, Queued, Some(8)));
        assert!(!release_learns(false, Held, None));
        assert!(release_learns(false, Held, Some(8)));
        assert!(release_learns(true, Held, None));
        assert!(release_learns(true, Queued, Some(8)));
        assert!(release_learns(true, Held, Some(8)));
    }

    /// The storage `learn` reads: seeded bytes, a word at an odd offset
    /// so the reads are unaligned.
    fn seeded_bytes(n: usize) -> Vec<u8> {
        let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
        (0..n)
            .map(|_| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng as u8
            })
            .collect()
    }

    /// `Mapped` reads the values `read_one` reads (each `T` copied from
    /// its bytes, at any offset) and, once dropped, has counted in the
    /// tally the bytes of every read and nothing else, as one `read_one`
    /// a value counts: a learn of headers and row counts as `learn`
    /// makes them, on a seeded storage.
    ///
    /// Mutations caught: the offset ignored (`self.at` read for every
    /// value); `read` not added to (0 counted); `+=` of 4 rather than
    /// `size_of::<T>()` (32 counted per header as 4); the count made at
    /// every read and again at the drop (twice the bytes).
    #[test]
    fn mapped_reads_and_counts_as_read_one() {
        let bytes = seeded_bytes(4099);
        let header = size_of::<RasterHeader>();
        let mut rng = 0x2545_f491_4f6c_dd1d_u64;
        let mut want_headers = Vec::new();
        let mut want_rows = Vec::new();
        let mut expected = 0u64;
        let start = crate::metal::tally();
        let (mut headers, mut rows) = (Mapped::of_bytes(&bytes), Mapped::of_bytes(&bytes[1..]));
        let (mut got_headers, mut got_rows) = (Vec::new(), Vec::new());
        for _ in 0..200 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let h_at = rng as usize % (bytes.len() - header + 1);
            let r_at = (rng >> 32) as usize % (bytes.len() - 1 - 4 + 1);
            want_headers.push(values_of::<RasterHeader>(&bytes[h_at..h_at + header])[0]);
            want_rows.push(u32::from_ne_bytes(
                bytes[1 + r_at..1 + r_at + 4]
                    .try_into()
                    .expect("four bytes"),
            ));
            got_headers.push(headers.read::<RasterHeader>(h_at));
            got_rows.push(rows.read::<u32>(r_at));
            expected += (header + 4) as u64;
        }
        drop((headers, rows));
        assert_eq!(got_headers, want_headers, "the headers read");
        assert_eq!(got_rows, want_rows, "the row counts read");
        assert_eq!(
            crate::metal::tally().since(start).bytes_read,
            expected,
            "the bytes counted"
        );
        let nothing = crate::metal::tally();
        drop(Mapped::of_bytes(&bytes));
        assert_eq!(crate::metal::tally().since(nothing).bytes_read, 0);
    }

    /// A read past the storage panics as `read_one`'s does, at the last
    /// value that fits plus one byte.
    ///
    /// Mutation caught: the bound `end <= len` as `end < len` (the last
    /// value that fits refused).
    #[test]
    #[should_panic(expected = "bytes 13..17 of a buffer of 16")]
    fn mapped_refuses_a_read_past_the_storage() {
        let bytes = seeded_bytes(16);
        let mut m = Mapped::of_bytes(&bytes);
        assert_eq!(
            m.read::<u32>(12),
            u32::from_ne_bytes(bytes[12..].try_into().expect("four bytes"))
        );
        let _: u32 = m.read(13);
    }

    /// `MappedMut` writes the bytes of each value at its offset, aligned
    /// or not, and no other byte: rows and runs of rows at seeded offsets
    /// against a copy written through slices, the last row that fits
    /// among them, and an empty write at the end.
    #[test]
    fn mapped_mut_writes_as_a_slice_copy() {
        const ROW: usize = size_of::<BatchItem>();
        let mut got = seeded_bytes(4099);
        let mut want = got.clone();
        let len = got.len();
        let mut rng = 0x2545_f491_4f6c_dd1d_u64;
        let mut table = MappedMut::of_bytes(&mut got);
        for step in 0..300u32 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let n = (rng >> 40) as usize % 5;
            let rows: Vec<BatchItem> = (0..n as u32)
                .map(|k| BatchItem {
                    segment: step ^ rng as u32,
                    first: step + k,
                })
                .collect();
            let at = match step {
                0 => len - n * ROW,
                _ => rng as usize % (len - n * ROW + 1),
            };
            if step % 2 == 0 {
                table.write(at, &rows);
            } else {
                table.write_each(at, n, |k| rows[k]);
            }
            want[at..at + n * ROW].copy_from_slice(bytes_of(&rows));
        }
        table.write(len - ROW, &[BatchItem::default()]);
        want[len - ROW..].fill(0);
        table.write::<u32>(len, &[]);
        assert!(got == want, "the storage after the writes");
    }

    /// A row written past the storage panics as `write_at`'s does, one
    /// byte past the last row that fits.
    #[test]
    #[should_panic(expected = "bytes 13..17 of a buffer of 16")]
    fn mapped_mut_refuses_a_write_past_the_storage() {
        let mut bytes = seeded_bytes(16);
        let mut m = MappedMut::of_bytes(&mut bytes);
        m.write(12, &[1u32]);
        m.write(13, &[1u32]);
    }

    /// So does a run whose last value alone is past it, before any value
    /// is made.
    #[test]
    #[should_panic(expected = "bytes 4..20 of a buffer of 16")]
    fn mapped_mut_refuses_a_run_past_the_storage() {
        let mut bytes = seeded_bytes(16);
        let mut m = MappedMut::of_bytes(&mut bytes);
        m.write_each(4, 3, |k| k as u32);
        m.write_each(4, 4, |_| -> u32 {
            panic!("a value made for a refused run")
        });
    }

    /// And an offset whose end wraps.
    #[test]
    #[should_panic(expected = "a range within usize")]
    fn mapped_mut_refuses_an_end_past_usize() {
        let mut bytes = seeded_bytes(16);
        MappedMut::of_bytes(&mut bytes).write(usize::MAX - 1, &[1u32]);
    }
}
