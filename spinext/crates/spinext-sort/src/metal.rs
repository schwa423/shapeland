// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Metal sorter (design/004), with the count given on the CPU or read
//! on the GPU.
//!
//! [`MetalSorter`] compiles the kernels of `src/sort.metal` when it is
//! created, owns their pipelines and its internal buffers, and encodes
//! sorts into command buffers the caller supplies. Each pass is a count,
//! a scan (four dispatches) and a scatter, in one serial compute encoder,
//! alternating between buffers `A` and `B`. One GPU thread owns one block
//! of keys and processes them in order.
//!
//! Both forms run the same kernels. The direct form passes the sizes that
//! follow from the count as bytes and dispatches as many threadgroups as
//! they need. The indirect form first runs a one-thread setup kernel that
//! reads the count, clamps it, and writes the sizes and each later
//! dispatch's threadgroup counts into a control buffer; the later kernels
//! read their sizes from it and are dispatched with
//! `dispatchThreadgroupsWithIndirectBuffer`. Only each pass's digit is
//! passed from the CPU.
//!
//! The scatter is selectable ([`Ranking`]): the first version's, in which
//! one thread owns a block, or the second version's, in which one
//! threadgroup owns a block and its threads rank the block's keys
//! together. Count and scan are the same for both.
//!
//! [`SuiteSorter`] puts a [`MetalSorter`] behind the suite's
//! [`SorterUnderTest`] seam. [`bounds`] holds the kernels the sort is
//! measured against, [`gpu_seconds`] reads a completed command buffer's
//! GPU time, and [`timestamps`] samples GPU timestamps at the start and
//! end of compute passes ([`MetalSorter::sort_sampled`]).

use crate::model::{MAX_RANKED_BLOCK, SIMD_WIDTH, block_count, rank_threads};
use crate::suite::SorterUnderTest;
use crate::{
    Digit, RADIX, ResultBuffer, SortError, SortedBits, check_direct, check_indirect, check_maximum,
};
use core::ffi::c_void;
use core::fmt;
use core::ptr::NonNull;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions,
    MTLSize,
};

pub use objc2_metal::MTLCreateSystemDefaultDevice;

pub mod bounds;
pub mod timestamps;

/// A Metal device.
pub type Device = ProtocolObject<dyn MTLDevice>;
/// A Metal buffer.
pub type Buffer = ProtocolObject<dyn MTLBuffer>;
/// A Metal command buffer.
pub type CommandBuffer = ProtocolObject<dyn MTLCommandBuffer>;
/// A Metal command queue.
pub type CommandQueue = ProtocolObject<dyn MTLCommandQueue>;

type Encoder = ProtocolObject<dyn MTLComputeCommandEncoder>;
type Pipeline = ProtocolObject<dyn MTLComputePipelineState>;

/// Table rows summed by one thread of the scan's first and last
/// dispatches.
pub const SCAN_CHUNK: usize = 256;

/// The most threads per threadgroup the sorter dispatches.
const THREADGROUP_WIDTH: usize = 256;

const SHADER_SOURCE: &str = include_str!("sort.metal");

/// The words of the control buffer the setup kernel writes for an
/// indirect sort: the clamped count, the block size, the block count and
/// the scan's chunk count (words 0 to 3, the kernels' `Sizes`), then the
/// threadgroup counts of the dispatches of one thread per block (words 4
/// to 6), of one thread per scan chunk column (words 7 to 9) and of one
/// threadgroup per block (words 10 to 12), each laid out as
/// `MTLDispatchThreadgroupsIndirectArguments`.
pub const CONTROL_WORDS: usize = 13;

/// The first word of the indirect arguments for a dispatch of one thread
/// per block (count and scatter).
pub const CONTROL_BLOCK_GROUPS: usize = 4;

/// The first word of the indirect arguments for a dispatch of one thread
/// per table column of each scan chunk (the scan's first and last
/// dispatches).
pub const CONTROL_CHUNK_GROUPS: usize = 7;

/// The first word of the indirect arguments for a dispatch of one
/// threadgroup per block (the ranking scatter).
pub const CONTROL_BLOCK_THREADGROUPS: usize = 10;

/// Who ranks a block's keys in the scatter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ranking {
    /// The first version: one thread owns a block and writes its keys in
    /// input order.
    #[default]
    OneThread,
    /// The second version's first step: one threadgroup owns a block and
    /// its threads rank the block's keys together (`sort_scatter_ranked`,
    /// described in the crate's README). Blocks of at most 2^16 keys.
    Threadgroup,
}

impl Ranking {
    /// Both, the first version first.
    pub const ALL: [Self; 2] = [Self::OneThread, Self::Threadgroup];

    /// The ranking's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::OneThread => "one_thread",
            Self::Threadgroup => "threadgroup",
        }
    }
}

/// The sizes that follow from a count; matches `Sizes` in
/// `src/sort.metal`. The scan reads only `blocks` and `chunks`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Sizes {
    count: u32,
    block_size: u32,
    blocks: u32,
    chunks: u32,
}

/// One pass's digit; matches `DigitParams` in `src/sort.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct DigitParams {
    shift: u32,
    mask: u32,
}

impl DigitParams {
    fn new(digit: Digit) -> Self {
        assert!(
            (1..=8).contains(&digit.width) && digit.shift + digit.width <= 64,
            "digit {digit:?} is not 1 to 8 bits within 64"
        );
        Self {
            shift: digit.shift,
            mask: to_u32(digit.mask() as usize),
        }
    }
}

/// The setup kernel's parameters; matches `SetupParams` in
/// `src/sort.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct SetupParams {
    max_count: u32,
    block_size: u32,
    group_width: u32,
}

/// Where the kernels of one sort find their [`Sizes`].
#[derive(Clone, Copy)]
enum SizesFrom<'a> {
    /// Known on the CPU and passed as bytes (the direct form).
    Cpu(Sizes),
    /// In the first words of a control buffer the setup kernel wrote
    /// earlier in the same encoder (the indirect form).
    Gpu(&'a Buffer),
}

/// The threads of a dispatch: one per block, one per table column of
/// each scan chunk, or one threadgroup of the ranking scatter's width per
/// block.
#[derive(Clone, Copy)]
enum Grid {
    Blocks,
    ChunkColumns,
    BlockThreadgroups,
}

/// Why a [`MetalSorter`] could not be created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateError {
    /// The block size is zero or the maximum count is above
    /// [`crate::MAX_COUNT`].
    Argument(SortError),
    /// The block size does not fit in 32 bits, as the kernels need.
    BlockSizeTooLarge {
        /// The block size asked for.
        block_size: usize,
    },
    /// The kernels did not compile; the compiler's message.
    Compile(String),
    /// A kernel was missing from the compiled library.
    MissingFunction(&'static str),
    /// A compute pipeline could not be created; the kernel and Metal's
    /// message.
    Pipeline(&'static str, String),
    /// The ranking scatter cannot run with this block size on this
    /// device: blocks above 2^16 keys, SIMD-groups not 32 wide, or fewer
    /// threads per threadgroup than it needs.
    Unsupported(String),
    /// An internal buffer could not be allocated.
    Allocation {
        /// Which buffer.
        what: &'static str,
        /// Its size in bytes.
        bytes: usize,
    },
}

impl fmt::Display for CreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Argument(e) => write!(f, "{e}"),
            Self::BlockSizeTooLarge { block_size } => {
                write!(f, "block size {block_size} does not fit in 32 bits")
            }
            Self::Compile(message) => write!(f, "kernels did not compile: {message}"),
            Self::MissingFunction(name) => write!(f, "kernel {name} missing from the library"),
            Self::Pipeline(name, message) => write!(f, "pipeline {name}: {message}"),
            Self::Unsupported(why) => write!(f, "ranking scatter unsupported: {why}"),
            Self::Allocation { what, bytes } => {
                write!(f, "could not allocate {what} ({bytes} bytes)")
            }
        }
    }
}

impl std::error::Error for CreateError {}

/// The compute pipelines, one per kernel.
#[derive(Debug)]
struct Pipelines {
    setup: Retained<Pipeline>,
    count: Retained<Pipeline>,
    scan_reduce: Retained<Pipeline>,
    scan_chunks: Retained<Pipeline>,
    scan_digits: Retained<Pipeline>,
    scan_down: Retained<Pipeline>,
    scatter: Retained<Pipeline>,
    scatter_ranked: Retained<Pipeline>,
}

impl Pipelines {
    fn new(device: &Device) -> Result<Self, CreateError> {
        let source = format!("#define SCAN_CHUNK {SCAN_CHUNK}u\n{SHADER_SOURCE}");
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(&source), None)
            .map_err(|e| CreateError::Compile(e.localizedDescription().to_string()))?;
        let pipeline = |name: &'static str| -> Result<Retained<Pipeline>, CreateError> {
            let function = library
                .newFunctionWithName(&NSString::from_str(name))
                .ok_or(CreateError::MissingFunction(name))?;
            device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| CreateError::Pipeline(name, e.localizedDescription().to_string()))
        };
        Ok(Self {
            setup: pipeline("sort_setup")?,
            count: pipeline("sort_count")?,
            scan_reduce: pipeline("sort_scan_reduce")?,
            scan_chunks: pipeline("sort_scan_chunks")?,
            scan_digits: pipeline("sort_scan_digits")?,
            scan_down: pipeline("sort_scan_down")?,
            scatter: pipeline("sort_scatter")?,
            scatter_ranked: pipeline("sort_scatter_ranked")?,
        })
    }

    /// The threads per threadgroup of every dispatch but the ranking
    /// scatter's: the smallest of the pipelines' limits, at most
    /// [`THREADGROUP_WIDTH`].
    fn group_width(&self) -> usize {
        [
            &self.setup,
            &self.count,
            &self.scan_reduce,
            &self.scan_chunks,
            &self.scan_digits,
            &self.scan_down,
            &self.scatter,
        ]
        .iter()
        .map(|p| p.maxTotalThreadsPerThreadgroup())
        .min()
        .unwrap_or(1)
        .clamp(1, THREADGROUP_WIDTH)
    }
}

/// A stable sort of 64-bit keys on bits `lo` to 63, on the GPU, for a
/// count known on the CPU ([`sort`](Self::sort)) or read on the GPU
/// ([`sort_indirect`](Self::sort_indirect)).
///
/// Created for a device, a block size and a maximum count. The sorts it
/// encodes share its internal buffers, so they must execute in the order
/// they were encoded: encode them into command buffers of one queue.
#[derive(Debug)]
pub struct MetalSorter {
    pipelines: Pipelines,
    block_size: usize,
    maximum: usize,
    max_blocks: usize,
    /// Threads per threadgroup of every dispatch but the ranking
    /// scatter's.
    group_width: usize,
    ranking: Ranking,
    /// Threads per threadgroup of the ranking scatter.
    rank_width: usize,
    /// One row of [`RADIX`] counts per block, then output positions.
    table: Retained<Buffer>,
    /// One row of [`RADIX`] column sums per scan chunk.
    chunk_totals: Retained<Buffer>,
    /// [`RADIX`] digit totals, then each digit's first position.
    digit_totals: Retained<Buffer>,
    /// [`CONTROL_WORDS`] words the setup kernel of an indirect sort
    /// writes.
    control: Retained<Buffer>,
}

fn private_buffer(
    device: &Device,
    what: &'static str,
    words: usize,
) -> Result<Retained<Buffer>, CreateError> {
    // A buffer of no bytes is not made; one word stands in for it.
    let bytes = words.max(1) * size_of::<u32>();
    device
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModePrivate)
        .ok_or(CreateError::Allocation { what, bytes })
}

impl MetalSorter {
    /// A sorter on `device` with blocks of `block_size` keys, taking at
    /// most `maximum` keys per sort, with the first version's scatter
    /// ([`Ranking::OneThread`]). Compiles the kernels and allocates the
    /// table: `ceil(maximum / block_size) * 256` words.
    pub fn new(device: &Device, block_size: usize, maximum: usize) -> Result<Self, CreateError> {
        Self::with_ranking(device, block_size, maximum, Ranking::OneThread)
    }

    /// As [`new`](Self::new), with the scatter `ranking` selects. For
    /// [`Ranking::Threadgroup`], blocks hold at most 2^16 keys, and the
    /// device must run the ranking scatter with SIMD-groups of 32 and
    /// threadgroups of [`rank_threads`] threads.
    pub fn with_ranking(
        device: &Device,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
    ) -> Result<Self, CreateError> {
        if block_size == 0 {
            return Err(CreateError::Argument(SortError::BlockSizeZero));
        }
        if u32::try_from(block_size).is_err() {
            return Err(CreateError::BlockSizeTooLarge { block_size });
        }
        check_maximum(maximum).map_err(CreateError::Argument)?;
        let pipelines = Pipelines::new(device)?;
        let rank_width = rank_threads(block_size);
        if ranking == Ranking::Threadgroup {
            if block_size > MAX_RANKED_BLOCK {
                return Err(CreateError::Unsupported(format!(
                    "blocks of {block_size} keys, above {MAX_RANKED_BLOCK}"
                )));
            }
            let p = &pipelines.scatter_ranked;
            if p.threadExecutionWidth() != SIMD_WIDTH {
                return Err(CreateError::Unsupported(format!(
                    "SIMD-groups of {} threads, not {SIMD_WIDTH}",
                    p.threadExecutionWidth()
                )));
            }
            if p.maxTotalThreadsPerThreadgroup() < rank_width {
                return Err(CreateError::Unsupported(format!(
                    "at most {} threads per threadgroup, {rank_width} needed",
                    p.maxTotalThreadsPerThreadgroup()
                )));
            }
        }
        let max_blocks = block_count(maximum, block_size);
        let max_chunks = max_blocks.div_ceil(SCAN_CHUNK);
        Ok(Self {
            group_width: pipelines.group_width(),
            ranking,
            rank_width,
            pipelines,
            block_size,
            maximum,
            max_blocks,
            table: private_buffer(device, "table", max_blocks * RADIX)?,
            chunk_totals: private_buffer(device, "chunk totals", max_chunks * RADIX)?,
            digit_totals: private_buffer(device, "digit totals", RADIX)?,
            control: private_buffer(device, "control", CONTROL_WORDS)?,
        })
    }

    /// The keys one block holds.
    pub fn block_size(&self) -> usize {
        self.block_size
    }

    /// The most keys one sort may take.
    pub fn max_count(&self) -> usize {
        self.maximum
    }

    /// The threads per threadgroup of every dispatch the sorter encodes
    /// but the ranking scatter's.
    pub fn group_width(&self) -> usize {
        self.group_width
    }

    /// Which scatter the sorter runs.
    pub fn ranking(&self) -> Ranking {
        self.ranking
    }

    /// The threads per threadgroup of the ranking scatter, when it is
    /// selected: [`rank_threads`] of the block size.
    pub fn rank_width(&self) -> usize {
        self.rank_width
    }

    /// Encodes a sort of the first `count` keys of `a` on bits `lo` to
    /// 63 into `command_buffer`, using `b` as scratch, and returns the
    /// buffer that will hold the result once the command buffer
    /// completes. Does not commit.
    ///
    /// The arguments are checked as [`check_direct`] checks them, with
    /// each buffer's length in whole keys, before anything is encoded.
    /// Nothing at or after `count` in either buffer is read or written.
    /// A sort of no keys encodes nothing.
    ///
    /// # Panics
    ///
    /// If `command_buffer` does not retain the objects it uses, or
    /// already has an encoder open.
    pub fn sort(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_direct(lo, count, self.maximum, keys_in(a), keys_in(b))?;
        if count == 0 {
            return Ok(bits.result_buffer());
        }
        let encoder = self.encoder(command_buffer);
        self.passes(&encoder, a, b, bits, SizesFrom::Cpu(self.sizes(count)));
        encoder.endEncoding();
        Ok(bits.result_buffer())
    }

    /// Encodes a sort of keys of `a` on bits `lo` to 63 into
    /// `command_buffer`, using `b` as scratch, with the count read on the
    /// GPU when the command buffer runs: the little-endian `u32` at byte
    /// `count_offset` of `count_buffer`, clamped to `max_count`. Returns
    /// the buffer that will hold the result, which depends only on `lo`.
    /// Does not commit, and does not read the count on the CPU.
    ///
    /// The arguments are checked as [`check_indirect`] checks them, with
    /// each buffer's length in whole keys and the count buffer's in
    /// bytes, before anything is encoded: `a` and `b` hold at least
    /// `max_count` keys, `max_count` is at most the sorter's maximum, and
    /// `count_offset` is a multiple of 4 with the word there inside the
    /// count buffer. Nothing at or after the clamped count in either
    /// buffer is read or written, and the count buffer is only read. A
    /// `max_count` of zero encodes nothing.
    ///
    /// The count may be written by earlier GPU work in the same command
    /// buffer: the sort's first dispatch reads it, after that work, as
    /// Metal's hazard tracking orders it.
    ///
    /// # Panics
    ///
    /// As [`sort`](Self::sort) panics.
    #[allow(clippy::too_many_arguments)]
    pub fn sort_indirect(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count_buffer: &Buffer,
        count_offset: usize,
        max_count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_indirect(
            lo,
            max_count,
            self.maximum,
            keys_in(a),
            keys_in(b),
            count_offset,
            count_buffer.length(),
        )?;
        if max_count == 0 {
            return Ok(bits.result_buffer());
        }
        let encoder = self.encoder(command_buffer);
        self.setup(
            &encoder,
            count_buffer,
            count_offset,
            max_count,
            &self.control,
        );
        self.passes(&encoder, a, b, bits, SizesFrom::Gpu(&self.control));
        encoder.endEncoding();
        Ok(bits.result_buffer())
    }

    /// Encodes the same sort as [`sort`](Self::sort), with each stage of
    /// each pass (count, scan, scatter) in its own compute pass, all in
    /// `command_buffer`. Stage `k` (pass `k / 3`; count, scan or scatter
    /// for `k % 3` of 0, 1, 2) writes its pass's start and end GPU
    /// timestamps to entries `2k` and `2k + 1` of `samples`.
    ///
    /// # Panics
    ///
    /// If `samples` holds fewer than 6 entries per pass, or as
    /// [`sort`](Self::sort) panics.
    pub fn sort_sampled(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
        samples: &timestamps::StageSamples,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_direct(lo, count, self.maximum, keys_in(a), keys_in(b))?;
        let needed = 6 * bits.passes() as usize;
        assert!(
            samples.len() >= needed,
            "{} samples, {needed} needed",
            samples.len()
        );
        if count == 0 {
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

    /// Encodes the setup kernel alone: reads the `u32` at byte
    /// `count_offset` of `count_buffer`, clamps it to `max_count`, and
    /// writes the first [`CONTROL_WORDS`] words of `control`: the clamped
    /// count `n`, the block size, the block count `ceil(n / block size)`,
    /// the chunk count `ceil(blocks / SCAN_CHUNK)`, then
    /// `max(1, ceil(blocks / group width)), 1, 1`,
    /// `max(1, ceil(chunks * 256 / group width)), 1, 1` and
    /// `max(1, blocks), 1, 1`, with the group width of
    /// [`group_width`](Self::group_width).
    ///
    /// # Panics
    ///
    /// If `max_count` is above the maximum, `count_offset` is not a
    /// 4-byte aligned word within `count_buffer`, `control` is shorter
    /// than [`CONTROL_WORDS`] words, or as [`sort`](Self::sort) panics.
    pub fn encode_setup(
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

    /// Encodes the count dispatch alone: for each block of the first
    /// `count` keys of `src`, the counts of `digit`'s values, into
    /// `table` (entry `block * 256 + digit`), as [`crate::model::count`]
    /// computes them.
    ///
    /// # Panics
    ///
    /// If `count` is above the maximum, a buffer is too short, `digit`
    /// is not 1 to 8 bits within 64, or as [`sort`](Self::sort) panics.
    pub fn encode_count(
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

    /// Encodes the scan alone: turns the counts of `blocks` rows of
    /// `table` into output positions in place, as [`crate::model::scan`]
    /// does.
    ///
    /// # Panics
    ///
    /// If `blocks` is above the sorter's maximum block count, `table`
    /// is too short, or as [`sort`](Self::sort) panics.
    pub fn encode_scan(&self, command_buffer: &CommandBuffer, table: &Buffer, blocks: usize) {
        assert!(
            blocks <= self.max_blocks,
            "{blocks} blocks above the sorter's {}",
            self.max_blocks
        );
        assert!(words_in(table) >= blocks * RADIX, "table too short");
        let sizes = Sizes {
            // The scan reads only the block and chunk counts.
            count: 0,
            block_size: to_u32(self.block_size),
            blocks: to_u32(blocks),
            chunks: to_u32(blocks.div_ceil(SCAN_CHUNK)),
        };
        let encoder = self.encoder(command_buffer);
        if blocks > 0 {
            self.scan(&encoder, table, SizesFrom::Cpu(sizes));
        }
        encoder.endEncoding();
    }

    /// Encodes the scatter dispatch alone: writes the first `count` keys
    /// of `src` to `dst` at the positions in `table`, as
    /// [`crate::model::scatter`] does. With [`Ranking::OneThread`] it
    /// advances each row of `table` past its block's keys; with
    /// [`Ranking::Threadgroup`] it leaves `table` unchanged.
    ///
    /// # Panics
    ///
    /// As [`encode_count`](Self::encode_count) panics, or if `dst` is
    /// too short.
    pub fn encode_scatter(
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

    fn encoder(&self, command_buffer: &CommandBuffer) -> Retained<Encoder> {
        compute_encoder(command_buffer)
    }

    /// The sizes for a count known on the CPU, at most the maximum.
    fn sizes(&self, count: usize) -> Sizes {
        assert!(
            count <= self.maximum,
            "count {count} above {}",
            self.maximum
        );
        let blocks = block_count(count, self.block_size);
        Sizes {
            count: to_u32(count),
            block_size: to_u32(self.block_size),
            blocks: to_u32(blocks),
            chunks: to_u32(blocks.div_ceil(SCAN_CHUNK)),
        }
    }

    /// [`sizes`](Self::sizes), after checking that `src` holds `count`
    /// keys and `table` a row per block.
    fn checked_sizes(&self, src: &Buffer, count: usize, table: &Buffer) -> Sizes {
        let sizes = self.sizes(count);
        assert!(
            keys_in(src) >= count,
            "source holds fewer than {count} keys"
        );
        assert!(
            words_in(table) >= sizes.blocks as usize * RADIX,
            "table too short"
        );
        sizes
    }

    /// Every pass of a sort, alternating between `a` and `b`.
    fn passes(
        &self,
        encoder: &Encoder,
        a: &Buffer,
        b: &Buffer,
        bits: SortedBits,
        sizes: SizesFrom,
    ) {
        let (mut src, mut dst) = (a, b);
        for digit in bits.digits() {
            let digit = DigitParams::new(digit);
            self.count_pass(encoder, src, &self.table, sizes, digit);
            self.scan(encoder, &self.table, sizes);
            self.scatter_pass(encoder, src, dst, &self.table, sizes, digit);
            (src, dst) = (dst, src);
        }
    }

    fn setup(
        &self,
        encoder: &Encoder,
        count_buffer: &Buffer,
        count_offset: usize,
        max_count: usize,
        control: &Buffer,
    ) {
        assert!(
            max_count <= self.maximum,
            "maximum count {max_count} above {}",
            self.maximum
        );
        assert!(
            count_offset.is_multiple_of(4)
                && count_offset
                    .checked_add(4)
                    .is_some_and(|end| end <= count_buffer.length()),
            "count offset {count_offset} is not an aligned word within the count buffer"
        );
        assert!(
            words_in(control) >= CONTROL_WORDS,
            "control buffer too short"
        );
        let params = SetupParams {
            max_count: to_u32(max_count),
            block_size: to_u32(self.block_size),
            group_width: to_u32(self.group_width),
        };
        encoder.setComputePipelineState(&self.pipelines.setup);
        // SAFETY: as in `set_buffer`; the offset is a multiple of 4, the
        // size of the `uint` the kernel reads there, and the word at it
        // lies within the buffer (checked above).
        unsafe { encoder.setBuffer_offset_atIndex(Some(count_buffer), count_offset, 0) };
        set_buffer(encoder, control, 1);
        set_bytes(encoder, &params, 2);
        self.dispatch_threads(encoder, 1);
    }

    fn count_pass(
        &self,
        encoder: &Encoder,
        src: &Buffer,
        table: &Buffer,
        sizes: SizesFrom,
        digit: DigitParams,
    ) {
        encoder.setComputePipelineState(&self.pipelines.count);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, table, 1);
        bind_sizes(encoder, sizes, 2);
        set_bytes(encoder, &digit, 3);
        self.dispatch_over(encoder, sizes, Grid::Blocks);
    }

    fn scan(&self, encoder: &Encoder, table: &Buffer, sizes: SizesFrom) {
        let p = &self.pipelines;

        encoder.setComputePipelineState(&p.scan_reduce);
        set_buffer(encoder, table, 0);
        set_buffer(encoder, &self.chunk_totals, 1);
        bind_sizes(encoder, sizes, 2);
        self.dispatch_over(encoder, sizes, Grid::ChunkColumns);

        encoder.setComputePipelineState(&p.scan_chunks);
        set_buffer(encoder, &self.chunk_totals, 0);
        set_buffer(encoder, &self.digit_totals, 1);
        bind_sizes(encoder, sizes, 2);
        self.dispatch_threads(encoder, RADIX);

        encoder.setComputePipelineState(&p.scan_digits);
        set_buffer(encoder, &self.digit_totals, 0);
        self.dispatch_threads(encoder, 1);

        encoder.setComputePipelineState(&p.scan_down);
        set_buffer(encoder, table, 0);
        set_buffer(encoder, &self.chunk_totals, 1);
        set_buffer(encoder, &self.digit_totals, 2);
        bind_sizes(encoder, sizes, 3);
        self.dispatch_over(encoder, sizes, Grid::ChunkColumns);
    }

    fn scatter_pass(
        &self,
        encoder: &Encoder,
        src: &Buffer,
        dst: &Buffer,
        table: &Buffer,
        sizes: SizesFrom,
        digit: DigitParams,
    ) {
        let (pipeline, grid) = match self.ranking {
            Ranking::OneThread => (&self.pipelines.scatter, Grid::Blocks),
            Ranking::Threadgroup => (&self.pipelines.scatter_ranked, Grid::BlockThreadgroups),
        };
        encoder.setComputePipelineState(pipeline);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, dst, 1);
        set_buffer(encoder, table, 2);
        bind_sizes(encoder, sizes, 3);
        set_bytes(encoder, &digit, 4);
        self.dispatch_over(encoder, sizes, grid);
    }

    /// Dispatches at least `threads` threads, which must not be zero, in
    /// one dimension; the kernels return early for threads past their
    /// work.
    fn dispatch_threads(&self, encoder: &Encoder, threads: usize) {
        assert!(threads > 0, "a dispatch of no threads");
        encoder.dispatchThreadgroups_threadsPerThreadgroup(
            MTLSize {
                width: threads.div_ceil(self.group_width),
                height: 1,
                depth: 1,
            },
            self.threadgroup(),
        );
    }

    /// Dispatches `grid`'s threads: counted on the CPU for the direct
    /// form, which encodes no sort of no keys, or taken from the control
    /// buffer's indirect arguments, at least one threadgroup, for the
    /// indirect form.
    fn dispatch_over(&self, encoder: &Encoder, sizes: SizesFrom, grid: Grid) {
        let threadgroup = match grid {
            Grid::Blocks | Grid::ChunkColumns => self.threadgroup(),
            Grid::BlockThreadgroups => MTLSize {
                width: self.rank_width,
                height: 1,
                depth: 1,
            },
        };
        match sizes {
            SizesFrom::Cpu(s) => match grid {
                Grid::Blocks => self.dispatch_threads(encoder, s.blocks as usize),
                Grid::ChunkColumns => self.dispatch_threads(encoder, s.chunks as usize * RADIX),
                Grid::BlockThreadgroups => {
                    assert!(s.blocks > 0, "a dispatch of no threadgroups");
                    encoder.dispatchThreadgroups_threadsPerThreadgroup(
                        MTLSize {
                            width: s.blocks as usize,
                            height: 1,
                            depth: 1,
                        },
                        threadgroup,
                    );
                }
            },
            SizesFrom::Gpu(control) => {
                let word = match grid {
                    Grid::Blocks => CONTROL_BLOCK_GROUPS,
                    Grid::ChunkColumns => CONTROL_CHUNK_GROUPS,
                    Grid::BlockThreadgroups => CONTROL_BLOCK_THREADGROUPS,
                };
                debug_assert!(words_in(control) >= word + 3);
                // SAFETY: `control` is the sorter's own buffer of
                // `CONTROL_WORDS` words, retained by the sorter and by
                // the command buffer (checked in `encoder`). The offset is
                // a multiple of 4, as Metal requires, and the three words
                // there lie within it. The setup kernel, earlier in this
                // serial encoder, wrote them as three threadgroup counts
                // (`MTLDispatchThreadgroupsIndirectArguments`), each at
                // least 1 and at most 2^28 (one threadgroup per block of
                // at least one key), and the kernel returns early for
                // threads and threadgroups past its work.
                unsafe {
                    encoder
                        .dispatchThreadgroupsWithIndirectBuffer_indirectBufferOffset_threadsPerThreadgroup(
                            control,
                            word * size_of::<u32>(),
                            threadgroup,
                        )
                };
            }
        }
    }

    fn threadgroup(&self) -> MTLSize {
        MTLSize {
            width: self.group_width,
            height: 1,
            depth: 1,
        }
    }
}

/// A compute encoder on `command_buffer`, which must retain the objects
/// it uses.
fn compute_encoder(command_buffer: &CommandBuffer) -> Retained<Encoder> {
    // Buffers are bound without being retained by the encoder (see
    // `set_buffer`); a command buffer that retains them keeps them
    // alive until it completes.
    assert!(
        command_buffer.retainedReferences(),
        "the command buffer must retain the objects it uses"
    );
    command_buffer
        .computeCommandEncoder()
        .expect("a compute encoder: the command buffer may already have one open")
}

/// A value the sorter has checked to be below 2^32: a count, a block
/// size or a block count, each at most [`crate::MAX_COUNT`] or checked
/// at creation.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).expect("checked to fit in 32 bits")
}

fn keys_in(buffer: &Buffer) -> usize {
    buffer.length() / size_of::<u64>()
}

fn words_in(buffer: &Buffer) -> usize {
    buffer.length() / size_of::<u32>()
}

fn set_buffer(encoder: &Encoder, buffer: &Buffer, index: usize) {
    // SAFETY: `encoder` was made by `MetalSorter::encoder`, which checked
    // that its command buffer retains the buffers it uses until it
    // completes. The offset is 0, the index below the 31 binding slots,
    // and the callers checked that the buffer holds the u64 keys or u32
    // words the kernel reads at this index.
    unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), 0, index) };
}

fn set_bytes<T: Copy>(encoder: &Encoder, value: &T, index: usize) {
    // SAFETY: the pointer is to a live `T` of `size_of::<T>()` bytes,
    // which Metal copies before returning; `T` is a `#[repr(C)]` struct
    // of u32 fields matching the kernel's argument at this index.
    unsafe {
        encoder.setBytes_length_atIndex(
            NonNull::from(value).cast::<c_void>(),
            size_of::<T>(),
            index,
        )
    };
}

/// Binds a sort's sizes at `index`: the bytes of [`Sizes`], or the start
/// of the control buffer that holds them.
fn bind_sizes(encoder: &Encoder, sizes: SizesFrom, index: usize) {
    match sizes {
        SizesFrom::Cpu(s) => set_bytes(encoder, &s, index),
        SizesFrom::Gpu(control) => set_buffer(encoder, control, index),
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
/// encodes, commits, waits, and copies both key buffers back whole.
#[derive(Debug)]
pub struct SuiteSorter {
    device: Retained<Device>,
    queue: Retained<CommandQueue>,
    sorter: MetalSorter,
}

impl SuiteSorter {
    /// A suite sorter on `device`; see [`MetalSorter::new`].
    pub fn new(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
    ) -> Result<Self, CreateError> {
        Self::with_ranking(device, block_size, maximum, Ranking::OneThread)
    }

    /// A suite sorter on `device` with the scatter `ranking` selects; see
    /// [`MetalSorter::with_ranking`].
    pub fn with_ranking(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
    ) -> Result<Self, CreateError> {
        let sorter = MetalSorter::with_ranking(&device, block_size, maximum, ranking)?;
        let queue = device.newCommandQueue().expect("a command queue");
        Ok(Self {
            device,
            queue,
            sorter,
        })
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
            let result = self.sorter.sort_indirect(
                &command_buffer,
                &a_buffer,
                &b_buffer,
                &count_buffer,
                count_offset,
                max_count,
                lo,
            );
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("indirect sort from bit {lo}, maximum {max_count}: {e}");
            }
            // SAFETY: both buffers were made by `shared_buffer`, and the
            // only command buffer that uses them has completed.
            unsafe {
                read_shared(&a_buffer, a);
                read_shared(&b_buffer, b);
            }
            result
        })
    }
}
