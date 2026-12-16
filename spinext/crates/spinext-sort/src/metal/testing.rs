// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! For this crate's tests and measurement program; not a stable
//! interface.
//!
//! [`Hooks`] encodes one stage of a sort alone, a sort with GPU
//! timestamps per stage ([`Hooks::sort_sampled`]), and reads the
//! look-back path's counters. [`with_test_options`] makes a look-back
//! sorter with the test variant's fault switches ([`TestOptions`]).
//! [`SuiteSorter`] puts a [`MetalSorter`] behind the suite's
//! [`SorterUnderTest`] seam. [`bounds`] holds the kernels the sort is
//! measured against, [`timestamps`] samples GPU timestamps at the start
//! and end of compute passes, and the buffer helpers copy between slices
//! and buffers of shared storage. The constants give the layout of the
//! control buffer the kernels share with the CPU.

// The bound kernels and the timestamps sit beside `src/metal.rs`'s other
// files.
#[path = "bounds.rs"]
pub mod bounds;
#[path = "timestamps.rs"]
pub mod timestamps;

use super::{
    Buffer, CommandBuffer, Count, CreateError, Device, DigitParams, IndirectCount,
    LB_COUNTER_COMPLETED, LB_COUNTER_DELAYS, LB_COUNTER_EXHAUSTED, LB_COUNTER_FOUND,
    LB_COUNTER_INSERTIONS, LB_COUNTER_MISMATCHES, LB_COUNTER_REREADS, LB_COUNTER_STARTED,
    LB_COUNTER_VISITS, LB_COUNTER_WAITS, LB_COUNTER_WORDS, LbCount, LookBackOptions, MetalSorter,
    Path, ResultBuffer, Sizes, SizesFrom, SortError, check_distinct, keys_in, words_in,
};
use crate::model::LookBackCounters;
use crate::suite::SorterUnderTest;
use crate::{Digit, RADIX, SortedBits, check_direct, check_indirect};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLComputePipelineState, MTLDevice, MTLResourceOptions,
};

pub use objc2_metal::MTLCreateSystemDefaultDevice;

/// A Metal command queue.
pub type CommandQueue = ProtocolObject<dyn MTLCommandQueue>;

/// The fewest table rows per scan chunk.
pub const SCAN_MIN_ROWS: usize = 16;

/// The most table rows per scan chunk, which the scan kernels enforce:
/// the square root of [`crate::MAX_COUNT`] blocks of one key.
pub(crate) const SCAN_MAX_ROWS: usize = 1 << 14;

/// Table rows per scan chunk for `blocks` blocks, which one thread of the
/// scan's first and last dispatches walks: the smallest power of two, at
/// least [`SCAN_MIN_ROWS`], whose square is at least `blocks`, clamped to
/// `SCAN_MAX_ROWS` (2^14). For at most `SCAN_MAX_ROWS²` blocks the chunk
/// count `ceil(blocks / rows)`, which one thread of the second dispatch
/// walks, is at most the row count. Matches `scan_rows` in
/// `src/sort.metal`.
pub fn scan_rows(blocks: usize) -> usize {
    let bits = if blocks > 1 {
        usize::BITS - (blocks - 1).leading_zeros()
    } else {
        0
    };
    (1usize << bits.div_ceil(2)).clamp(SCAN_MIN_ROWS, SCAN_MAX_ROWS)
}

/// The words of the control buffer the setup kernel writes for an
/// indirect sort: the clamped count, the block size, the block count,
/// the scan's chunk count and its rows per chunk (words 0 to 4, the
/// kernels' `Sizes`), then the threadgroup counts of the dispatches of
/// one thread per block (words 5 to 7), of one thread per scan chunk
/// column (words 8 to 10) and of one threadgroup per block (words 11 to
/// 13), each laid out as `MTLDispatchThreadgroupsIndirectArguments`.
pub const CONTROL_WORDS: usize = 14;

/// The first word of the indirect arguments for a dispatch of one thread
/// per block (count and scatter).
pub const CONTROL_BLOCK_GROUPS: usize = 5;

/// The first word of the indirect arguments for a dispatch of one thread
/// per table column of each scan chunk (the scan's first and last
/// dispatches).
pub const CONTROL_CHUNK_GROUPS: usize = 8;

/// The first word of the indirect arguments for a dispatch of one
/// threadgroup per block (the ranking scatter).
pub const CONTROL_BLOCK_THREADGROUPS: usize = 11;

/// Who ranks a block's keys in the scatter: the scatter of each [`Path`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ranking {
    /// The first version's ([`Path::Reference`]): one thread owns a block
    /// and writes its keys in input order.
    OneThread,
    /// [`Path::Ranking`]'s: one threadgroup owns a block and its threads
    /// rank the block's keys together.
    Threadgroup,
    /// [`Path::LookBack`]'s: ranks as [`Ranking::Threadgroup`] does and
    /// finds the block's output positions by look-back.
    LookBack,
}

impl Ranking {
    /// All three, the first version first.
    pub const ALL: [Self; 3] = [Self::OneThread, Self::Threadgroup, Self::LookBack];

    /// The path with this scatter and every other choice at its first
    /// value: [`Path::Reference`], [`Path::Ranking`] with
    /// [`Count::OneThread`] and
    /// [`WriteOut::Direct`](super::WriteOut::Direct), or
    /// [`Path::LookBack`] with [`LookBackOptions::default`].
    pub fn path(self) -> Path {
        match self {
            Self::OneThread => Path::Reference,
            Self::Threadgroup => Path::Ranking {
                count: Count::OneThread,
                write: super::WriteOut::Direct,
            },
            Self::LookBack => Path::LookBack(LookBackOptions::default()),
        }
    }
}

/// The look-back path's test switches, for [`with_test_options`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestOptions {
    /// Fault flags by block index (`model::FAULT_*`). When present, the
    /// kernels are compiled with the fault switches and the extra
    /// counters (`#define LB_TEST 1`); otherwise neither is in the source
    /// the compiler sees, which is then the source of
    /// [`MetalSorter::new`] with the same options.
    pub faults: Option<Vec<u32>>,
    /// Iterations of a fault's busy loop.
    pub delay: u32,
}

/// A sorter of [`Path::LookBack`] with `options`, as [`MetalSorter::new`]
/// makes it, and the test switches of `test`.
pub fn with_test_options(
    device: &Device,
    block_size: usize,
    maximum: usize,
    options: LookBackOptions,
    test: &TestOptions,
) -> Result<MetalSorter, CreateError> {
    MetalSorter::create(
        device,
        block_size,
        maximum,
        Path::LookBack(options),
        Some(test),
    )
}

/// A [`MetalSorter`]'s stage encoders, timestamped sort, counter readout
/// and sizes, for tests and measurement.
pub trait Hooks {
    /// Encodes the same sort as [`sort`](MetalSorter::sort), with each
    /// stage of each pass (count, scan, scatter) in its own compute pass,
    /// all in `command_buffer`. Stage `k` (pass `k / 3`; count, scan or
    /// scatter for `k % 3` of 0, 1, 2) writes its pass's start and end
    /// GPU timestamps to entries `2k` and `2k + 1` of `samples`. The
    /// arguments are checked, and the buffers must be, as for
    /// [`sort`](MetalSorter::sort).
    ///
    /// For [`Ranking::LookBack`] the stages are the histogram (init,
    /// histogram and offsets, stage 0) and each pass's scatter (stage
    /// `1 + pass`), [`stages`](Self::stages) of them.
    ///
    /// # Panics
    ///
    /// If `samples` holds fewer than 6 entries per pass, or as
    /// [`sort`](MetalSorter::sort) panics.
    fn sort_sampled(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
        samples: &timestamps::StageSamples,
    ) -> Result<ResultBuffer, SortError>;

    /// Encodes the setup kernel alone: reads the `u32` at byte
    /// `count_offset` of `count_buffer`, clamps it to `max_count`, and
    /// writes the first [`CONTROL_WORDS`] words of `control`: the clamped
    /// count `n`, the block size, the block count `ceil(n / block size)`,
    /// the chunk count `ceil(blocks / rows)` and the rows per chunk
    /// `rows = scan_rows(blocks)` ([`scan_rows`]), then
    /// `max(1, ceil(blocks / group width)), 1, 1`,
    /// `max(1, ceil(chunks * 256 / group width)), 1, 1` and
    /// `max(1, blocks), 1, 1`, with the group width of
    /// [`group_width`](Self::group_width).
    ///
    /// # Panics
    ///
    /// If `max_count` is above the maximum, `count_offset` is not a
    /// 4-byte aligned word within `count_buffer`, `control` is shorter
    /// than [`CONTROL_WORDS`] words, or as [`sort`](MetalSorter::sort)
    /// panics.
    fn encode_setup(
        &self,
        command_buffer: &CommandBuffer,
        count_buffer: &Buffer,
        count_offset: usize,
        max_count: usize,
        control: &Buffer,
    );

    /// Encodes the count dispatch alone: for each block of the first
    /// `count` keys of `src`, the counts of `digit`'s values, into
    /// `table` (entry `block * 256 + digit`), as [`crate::model::count`]
    /// computes them, with the count kernel of the sorter's
    /// [`Path::Ranking`] ([`Count::OneThread`] for the first version's).
    ///
    /// # Panics
    ///
    /// If `count` is above the maximum, a buffer is too short, `digit`
    /// is not 1 to 8 bits within 64, or as [`sort`](MetalSorter::sort)
    /// panics.
    fn encode_count(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    );

    /// Encodes the scan alone: turns the counts of `blocks` rows of
    /// `table` into output positions in place, as [`crate::model::scan`]
    /// does.
    ///
    /// # Panics
    ///
    /// If the sorter is [`Ranking::LookBack`] (which has no scan
    /// buffers), `blocks` is above the sorter's maximum block count,
    /// `table` is too short, or as [`sort`](MetalSorter::sort) panics.
    fn encode_scan(&self, command_buffer: &CommandBuffer, table: &Buffer, blocks: usize);

    /// Encodes the scatter dispatch alone: writes the first `count` keys
    /// of `src` to `dst` at the positions in `table`, as
    /// [`crate::model::scatter`] does. With [`Ranking::OneThread`] it
    /// advances each row of `table` past its block's keys; with
    /// [`Ranking::Threadgroup`] it leaves `table` unchanged.
    ///
    /// # Panics
    ///
    /// As [`encode_count`](Self::encode_count) panics, if `dst` is too
    /// short, or for [`Ranking::LookBack`], whose scatter
    /// [`encode_lookback_pass`](Self::encode_lookback_pass) encodes.
    fn encode_scatter(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    );

    /// The compute passes [`sort_sampled`](Self::sort_sampled) encodes
    /// for a sort on `bits`: 3 per pass, or for [`Ranking::LookBack`] one
    /// for the histogram and one per pass. Each writes two timestamps.
    ///
    /// # Panics
    ///
    /// If `lo` is above 63.
    fn stages(&self, lo: u32) -> usize;

    /// For [`Ranking::LookBack`], encodes stage `stage` of a sort of the
    /// first `count` keys of `a` on bits `lo` to 63, with `b` as scratch,
    /// in its own compute pass: stage 0 is the init, the histogram read
    /// and the digit starts; stage `1 + p` is pass `p`'s scatter. Encoding
    /// stages 0 to [`stages`](Self::stages) - 1 in order, into command
    /// buffers of one queue, sorts as [`sort`](MetalSorter::sort) does; the
    /// stages share the sorter's buffers, so each needs the ones before
    /// it.
    ///
    /// # Panics
    ///
    /// If the sorter is not [`Ranking::LookBack`], the arguments are
    /// invalid for [`sort`](MetalSorter::sort), `count` is zero, `stage`
    /// is not below the stage count, or as [`sort`](MetalSorter::sort)
    /// panics.
    fn encode_lookback_stage(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
        stage: usize,
    );

    /// For [`Ranking::LookBack`], encodes the init kernel and one pass's
    /// scatter alone, as the first pass of a sort: reads the first
    /// `count` keys of `src`, writes them to `dst` by `digit` using
    /// `starts` (256 words, each digit's first output position) and the
    /// status words in `status` (two arrays of `ceil(count / block size)
    /// * 256` words: the first, which the caller zeroes, is the pass's;
    /// the second the pass zeroes for the next), as
    /// [`crate::model::lookback_pass`] does. The counters are read with
    /// [`lookback_counters`](Self::lookback_counters).
    ///
    /// # Panics
    ///
    /// If the sorter is not [`Ranking::LookBack`], `count` is zero or
    /// above the maximum, a buffer is too short, `digit` is not 1 to 8
    /// bits within 64, or as [`sort`](MetalSorter::sort) panics.
    #[allow(clippy::too_many_arguments)]
    fn encode_lookback_pass(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        digit: Digit,
        starts: &Buffer,
        status: &Buffer,
    );

    /// For [`Ranking::LookBack`], the counters of the last sort (or pass)
    /// the sorter encoded, summed over its passes. `rereads`, `exhausted`,
    /// `waits` and `delays` are counted only by the test variant (a sorter
    /// made with [`TestOptions::faults`]) and are zero otherwise.
    /// `None` for the other paths.
    ///
    /// # Safety
    ///
    /// The command buffer of the last sort the sorter encoded has
    /// completed, and no later one that uses the sorter is committed.
    unsafe fn lookback_counters(&self) -> Option<LookBackCounters>;

    /// The threads per threadgroup of every dispatch the sorter encodes
    /// but the ranking scatter's.
    fn group_width(&self) -> usize;

    /// The scatter the sorter runs.
    fn ranking(&self) -> Ranking;

    /// The threadgroup memory, in bytes, of one threadgroup of the
    /// scatter kernel the sorter runs (zero for the first version's, which
    /// uses none), and the device's limit.
    fn scatter_threadgroup_memory(&self) -> (usize, usize);
}

impl Hooks for MetalSorter {
    fn sort_sampled(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
        samples: &timestamps::StageSamples,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_direct(lo, count, self.maximum, keys_in(a), keys_in(b))?;
        check_distinct(a, b)?;
        let needed = 6 * bits.passes() as usize;
        assert!(
            samples.len() >= needed,
            "{} samples, {needed} needed",
            samples.len()
        );
        if count == 0 {
            return Ok(bits.result_buffer());
        }
        if self.ranking == Ranking::LookBack {
            for stage in 0..self.stage_count(bits) {
                let encoder = timestamps::sampled_encoder(command_buffer, samples, 2 * stage);
                self.lookback_stage(&encoder, a, b, count, bits, stage);
                encoder.endEncoding();
            }
            return Ok(bits.result_buffer());
        }
        let sizes = SizesFrom::Cpu(self.sizes(count));
        let (mut src, mut dst) = (a, b);
        for (pass, digit) in bits.digits().enumerate() {
            let digit = DigitParams::new(digit);
            for stage in 0..3 {
                let encoder =
                    timestamps::sampled_encoder(command_buffer, samples, 2 * (3 * pass + stage));
                match stage {
                    0 => self.count_pass(&encoder, src, &self.table, sizes, digit),
                    1 => self.scan(&encoder, &self.table, sizes),
                    _ => self.scatter_pass(&encoder, src, dst, &self.table, sizes, digit),
                }
                encoder.endEncoding();
            }
            (src, dst) = (dst, src);
        }
        Ok(bits.result_buffer())
    }

    fn encode_setup(
        &self,
        command_buffer: &CommandBuffer,
        count_buffer: &Buffer,
        count_offset: usize,
        max_count: usize,
        control: &Buffer,
    ) {
        let encoder = self.encoder(command_buffer);
        self.setup(&encoder, count_buffer, count_offset, max_count, control);
        encoder.endEncoding();
    }

    fn encode_count(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    ) {
        let sizes = self.checked_sizes(src, count, table);
        let digit = DigitParams::new(digit);
        let encoder = self.encoder(command_buffer);
        if sizes.blocks > 0 {
            self.count_pass(&encoder, src, table, SizesFrom::Cpu(sizes), digit);
        }
        encoder.endEncoding();
    }

    fn encode_scan(&self, command_buffer: &CommandBuffer, table: &Buffer, blocks: usize) {
        assert!(
            self.ranking != Ranking::LookBack,
            "a look-back sorter has no scan buffers"
        );
        assert!(
            blocks <= self.max_blocks,
            "{blocks} blocks above the sorter's {}",
            self.max_blocks
        );
        assert!(words_in(table) >= blocks * RADIX, "table too short");
        // The scan reads only the block count and the chunk sizes.
        let sizes = Sizes::new(0, self.block_size, blocks);
        let encoder = self.encoder(command_buffer);
        if blocks > 0 {
            self.scan(&encoder, table, SizesFrom::Cpu(sizes));
        }
        encoder.endEncoding();
    }

    fn encode_scatter(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    ) {
        let sizes = self.checked_sizes(src, count, table);
        assert!(
            keys_in(dst) >= count,
            "destination holds fewer than {count} keys"
        );
        let digit = DigitParams::new(digit);
        let encoder = self.encoder(command_buffer);
        if sizes.blocks > 0 {
            self.scatter_pass(&encoder, src, dst, table, SizesFrom::Cpu(sizes), digit);
        }
        encoder.endEncoding();
    }

    fn stages(&self, lo: u32) -> usize {
        self.stage_count(SortedBits::new(lo).expect("lo in 0 to 63"))
    }

    fn encode_lookback_stage(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
        stage: usize,
    ) {
        let bits = check_direct(lo, count, self.maximum, keys_in(a), keys_in(b))
            .and_then(|bits| check_distinct(a, b).map(|()| bits))
            .expect("valid sort arguments");
        assert!(count > 0, "a stage of a sort of no keys");
        assert!(stage < self.stage_count(bits), "stage {stage}");
        let encoder = self.encoder(command_buffer);
        self.lookback_stage(&encoder, a, b, count, bits, stage);
        encoder.endEncoding();
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_lookback_pass(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        digit: Digit,
        starts: &Buffer,
        status: &Buffer,
    ) {
        assert!(count > 0, "a pass of no keys");
        let sizes = self.sizes(count);
        assert!(
            keys_in(src) >= count && keys_in(dst) >= count,
            "key buffer too short"
        );
        assert!(words_in(starts) >= RADIX, "starts too short");
        assert!(
            words_in(status) >= 2 * sizes.blocks as usize * RADIX,
            "status too short"
        );
        let digit = DigitParams::new(digit);
        let encoder = self.encoder(command_buffer);
        self.lookback_init(&encoder, LbCount::Cpu(count));
        self.lookback_scatter(&encoder, src, dst, 0, digit, Some(count), status, starts);
        encoder.endEncoding();
    }

    unsafe fn lookback_counters(&self) -> Option<LookBackCounters> {
        let lb = self.lookback.as_ref()?;
        let mut words = [0u32; LB_COUNTER_WORDS];
        // SAFETY: the counter buffer has shared storage and the caller
        // guarantees no GPU work that writes it is pending.
        unsafe { read_shared(&lb.counters, &mut words) };
        Some(LookBackCounters {
            started: words[LB_COUNTER_STARTED].into(),
            completed: words[LB_COUNTER_COMPLETED].into(),
            insertions: words[LB_COUNTER_INSERTIONS].into(),
            found_posted: words[LB_COUNTER_FOUND].into(),
            mismatches: words[LB_COUNTER_MISMATCHES].into(),
            rereads: words[LB_COUNTER_REREADS].into(),
            exhausted: words[LB_COUNTER_EXHAUSTED].into(),
            waits: words[LB_COUNTER_WAITS].into(),
            visits: words[LB_COUNTER_VISITS].into(),
            delays: words[LB_COUNTER_DELAYS].into(),
        })
    }

    fn group_width(&self) -> usize {
        self.group_width
    }

    fn ranking(&self) -> Ranking {
        self.ranking
    }

    fn scatter_threadgroup_memory(&self) -> (usize, usize) {
        let used = match (&self.lookback, self.ranking) {
            (Some(lb), _) => lb.pipelines.scatter.staticThreadgroupMemoryLength(),
            (None, Ranking::Threadgroup) => self
                .pipelines
                .scatter_ranked
                .staticThreadgroupMemoryLength(),
            (None, _) => self.pipelines.scatter.staticThreadgroupMemoryLength(),
        };
        let device = self.pipelines.scatter.device();
        (used, device.maxThreadgroupMemoryLength())
    }
}

impl MetalSorter {
    /// The compute passes [`Hooks::sort_sampled`] encodes for a sort on
    /// `bits`: 3 per pass, or for [`Ranking::LookBack`] one for the
    /// histogram and one per pass.
    fn stage_count(&self, bits: SortedBits) -> usize {
        let passes = bits.passes() as usize;
        match self.ranking {
            Ranking::LookBack => 1 + passes,
            _ => 3 * passes,
        }
    }
}

/// The words a buffer of shared storage can be filled from and read into.
pub trait Word: Copy + Default + sealed::Sealed {}
impl Word for u8 {}
impl Word for u32 {}
impl Word for u64 {}
mod sealed {
    pub trait Sealed {}
    impl Sealed for u8 {}
    impl Sealed for u32 {}
    impl Sealed for u64 {}
}

/// A buffer of shared storage holding a copy of `words`, which must not
/// be empty.
///
/// # Panics
///
/// If `words` is empty or the buffer cannot be allocated.
pub fn shared_buffer<T: Word>(device: &Device, words: &[T]) -> Retained<Buffer> {
    assert!(!words.is_empty(), "a Metal buffer of no bytes");
    let buffer = device
        .newBufferWithLength_options(size_of_val(words), MTLResourceOptions::StorageModeShared)
        .expect("a shared buffer");
    let contents = buffer.contents().as_ptr().cast::<T>();
    assert!(contents.is_aligned(), "buffer contents not aligned");
    // SAFETY: the buffer was just made with shared storage, so `contents`
    // points to `size_of_val(words)` bytes the CPU may write, aligned
    // (checked above), that no GPU work uses yet and that no Rust
    // reference covers.
    unsafe { core::ptr::copy_nonoverlapping(words.as_ptr(), contents, words.len()) };
    buffer
}

/// Copies the start of a buffer of shared storage into `words`.
///
/// # Safety
///
/// `buffer` has shared storage, and no GPU work that writes it is
/// pending: every command buffer that uses it has completed.
///
/// # Panics
///
/// If the buffer is shorter than `words`.
pub unsafe fn read_shared<T: Word>(buffer: &Buffer, words: &mut [T]) {
    assert!(buffer.length() >= size_of_val(words), "buffer too short");
    if words.is_empty() {
        return;
    }
    let contents = buffer.contents().as_ptr().cast::<T>().cast_const();
    assert!(contents.is_aligned(), "buffer contents not aligned");
    // SAFETY: the buffer holds at least `size_of_val(words)` bytes at
    // `contents` (checked above), aligned (checked above), readable by the
    // CPU and written by no pending GPU work (the caller's contract);
    // every bit pattern is a valid u8, u32 or u64, and `words` is a distinct
    // Rust slice.
    unsafe { core::ptr::copy_nonoverlapping(contents, words.as_mut_ptr(), words.len()) };
}

/// Copies `words` into the start of a buffer of shared storage.
///
/// # Safety
///
/// `buffer` has shared storage, and no GPU work that reads or writes it
/// is pending: every command buffer that uses it has completed.
///
/// # Panics
///
/// If the buffer is shorter than `words`.
pub unsafe fn write_shared<T: Word>(buffer: &Buffer, words: &[T]) {
    assert!(buffer.length() >= size_of_val(words), "buffer too short");
    if words.is_empty() {
        return;
    }
    let contents = buffer.contents().as_ptr().cast::<T>();
    assert!(contents.is_aligned(), "buffer contents not aligned");
    // SAFETY: the buffer holds at least `size_of_val(words)` bytes at
    // `contents` (checked above), aligned (checked above), writable by the
    // CPU and used by no pending GPU work (the caller's contract), and no
    // Rust reference covers them; `words` is a distinct Rust slice.
    unsafe { core::ptr::copy_nonoverlapping(words.as_ptr(), contents, words.len()) };
}

/// The GPU time of a completed command buffer, in seconds: its
/// `GPUEndTime` less its `GPUStartTime`, both host times the driver
/// records.
///
/// # Panics
///
/// If the command buffer has not completed.
pub fn gpu_seconds(command_buffer: &CommandBuffer) -> f64 {
    assert_eq!(
        command_buffer.status(),
        MTLCommandBufferStatus::Completed,
        "GPU time of a command buffer that has not completed"
    );
    command_buffer.GPUEndTime() - command_buffer.GPUStartTime()
}

/// Commits `command_buffer`, waits for it, and returns the error's text
/// if it ended in an error.
pub fn commit_and_wait(command_buffer: &CommandBuffer) -> Result<(), String> {
    command_buffer.commit();
    command_buffer.waitUntilCompleted();
    match command_buffer.status() {
        MTLCommandBufferStatus::Completed => Ok(()),
        MTLCommandBufferStatus::Error => Err(command_buffer.error().map_or_else(
            || "command buffer error with no NSError".to_owned(),
            |e| e.localizedDescription().to_string(),
        )),
        other => Err(format!("command buffer status {} after waiting", other.0)),
    }
}

/// A [`MetalSorter`] behind the suite's seam: copies the suite's slices
/// (and for an indirect sort the count's bytes) into shared buffers,
/// encodes, commits, waits, and copies both key buffers back whole. For
/// [`Path::LookBack`] it adds each sort's counters to a total.
#[derive(Debug)]
pub struct SuiteSorter {
    device: Retained<Device>,
    queue: Retained<CommandQueue>,
    sorter: MetalSorter,
    counters: LookBackCounters,
    sorts: usize,
}

impl SuiteSorter {
    /// A suite sorter on `device`; see [`MetalSorter::new`].
    pub fn new(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
        path: Path,
    ) -> Result<Self, CreateError> {
        let sorter = MetalSorter::new(&device, block_size, maximum, path)?;
        Ok(Self::wrap(device, sorter))
    }

    fn wrap(device: Retained<Device>, sorter: MetalSorter) -> Self {
        let queue = device.newCommandQueue().expect("a command queue");
        Self {
            device,
            queue,
            sorter,
            counters: LookBackCounters::default(),
            sorts: 0,
        }
    }

    /// For [`Path::LookBack`], the counters summed over every sort
    /// that encoded work, and the number of those sorts.
    pub fn lookback_counters(&self) -> (LookBackCounters, usize) {
        (self.counters, self.sorts)
    }

    /// Adds the last sort's counters to the total; called after its
    /// command buffer has completed.
    fn tally(&mut self, encoded: bool) {
        if !encoded {
            return;
        }
        // SAFETY: the caller waited for the only command buffer this
        // adapter's sorter used, and no other is committed.
        if let Some(c) = unsafe { self.sorter.lookback_counters() } {
            self.counters.add(&c);
            self.sorts += 1;
        }
    }
}

impl SorterUnderTest for SuiteSorter {
    fn block_size(&self) -> usize {
        self.sorter.block_size()
    }

    fn max_count(&self) -> usize {
        self.sorter.max_count()
    }

    /// # Panics
    ///
    /// If the command buffer ends in an error, with the error's text.
    fn sort(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        if a.is_empty() || b.is_empty() {
            // No Metal buffer of no bytes exists; a sort of no keys writes
            // nothing, so only the arguments are checked.
            return check_direct(lo, count, self.sorter.max_count(), a.len(), b.len())
                .map(|bits| bits.result_buffer());
        }
        autoreleasepool(|_| {
            let a_buffer = shared_buffer(&self.device, a);
            let b_buffer = shared_buffer(&self.device, b);
            let command_buffer = self.queue.commandBuffer().expect("a command buffer");
            let result = self
                .sorter
                .sort(&command_buffer, &a_buffer, &b_buffer, count, lo);
            // Committed even after an error, so that anything encoded
            // before it would show in the buffers.
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("sort of {count} keys from bit {lo}: {e}");
            }
            // SAFETY: both buffers were made by `shared_buffer`, and the
            // only command buffer that uses them has completed.
            unsafe {
                read_shared(&a_buffer, a);
                read_shared(&b_buffer, b);
            }
            self.tally(result.is_ok() && count > 0);
            result
        })
    }

    /// Copies `count_source` into a buffer and sorts with
    /// [`MetalSorter::sort_indirect`]; the count is read on the GPU only.
    ///
    /// # Panics
    ///
    /// If the command buffer ends in an error, with the error's text.
    fn sort_indirect(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count_source: &[u8],
        count_offset: usize,
        max_count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        if a.is_empty() || b.is_empty() || count_source.is_empty() {
            // No Metal buffer of no bytes exists. Empty key buffers allow
            // only a maximum count of zero, which sorts nothing, and an
            // empty count source holds no count; only the arguments are
            // checked.
            return check_indirect(
                lo,
                max_count,
                self.sorter.max_count(),
                a.len(),
                b.len(),
                count_offset,
                count_source.len(),
            )
            .map(|bits| bits.result_buffer());
        }
        autoreleasepool(|_| {
            let a_buffer = shared_buffer(&self.device, a);
            let b_buffer = shared_buffer(&self.device, b);
            let count_buffer = shared_buffer(&self.device, count_source);
            let command_buffer = self.queue.commandBuffer().expect("a command buffer");
            let count = IndirectCount {
                buffer: &count_buffer,
                offset: count_offset,
                max_count,
            };
            let result =
                self.sorter
                    .sort_indirect(&command_buffer, &a_buffer, &b_buffer, count, lo);
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("indirect sort from bit {lo}, maximum {max_count}: {e}");
            }
            // SAFETY: both buffers were made by `shared_buffer`, and the
            // only command buffer that uses them has completed.
            unsafe {
                read_shared(&a_buffer, a);
                read_shared(&b_buffer, b);
            }
            self.tally(result.is_ok() && max_count > 0);
            result
        })
    }
}
