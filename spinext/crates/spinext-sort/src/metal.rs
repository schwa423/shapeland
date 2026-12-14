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
//! together. Count and scan are the same for both. A third path,
//! [`Ranking::LookBack`], replaces each pass's count and scan with one
//! histogram read before the first pass and look-back between the
//! blocks of each pass's scatter, with the Decoupled Fallback
//! (`src/lookback.metal`; the crate's README, "Look-back with Decoupled
//! Fallback").
//!
//! Two choices sit beside these paths: [`Count`] selects, for the ranking
//! scatter, a count kernel with one threadgroup per block, and
//! [`LookBackOptions::order`] selects the order of a look-back block's
//! steps ([`PostOrder`]). The look-back path takes blocks of up to
//! [`MAX_LARGE_LOOKBACK_BLOCK`] keys. [`WriteOut`] selects, for the
//! ranking scatter ([`MetalSorter::with_write`]) and the look-back scatter
//! ([`LookBackOptions::write`]), whether a block's keys are written from
//! registers or staged in threadgroup memory in local sorted order first.
//!
//! [`SuiteSorter`] puts a [`MetalSorter`] behind the suite's
//! [`SorterUnderTest`] seam. [`bounds`] holds the kernels the sort is
//! measured against, [`gpu_seconds`] reads a completed command buffer's
//! GPU time, and [`timestamps`] samples GPU timestamps at the start and
//! end of compute passes ([`MetalSorter::sort_sampled`]).

use crate::model::{
    LookBackCounters, MAX_LARGE_LOOKBACK_BLOCK, MAX_LOOKBACK_BLOCK, MAX_RANKED_BLOCK,
    MAX_STAGED_BLOCK, SIMD_WIDTH, block_count, rank_threads,
};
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

/// The fewest table rows per scan chunk.
pub const SCAN_MIN_ROWS: usize = 16;

/// The most table rows per scan chunk, which the scan kernels enforce:
/// the square root of [`crate::MAX_COUNT`] blocks of one key.
pub const SCAN_MAX_ROWS: usize = 1 << 14;

/// Table rows per scan chunk for `blocks` blocks, which one thread of the
/// scan's first and last dispatches walks: the smallest power of two, at
/// least [`SCAN_MIN_ROWS`], whose square is at least `blocks`, clamped to
/// [`SCAN_MAX_ROWS`]. For at most `SCAN_MAX_ROWS²` blocks the chunk count
/// `ceil(blocks / rows)`, which one thread of the second dispatch walks,
/// is at most the row count. Matches `scan_rows` in `src/sort.metal`.
pub fn scan_rows(blocks: usize) -> usize {
    let bits = if blocks > 1 {
        usize::BITS - (blocks - 1).leading_zeros()
    } else {
        0
    };
    (1usize << bits.div_ceil(2)).clamp(SCAN_MIN_ROWS, SCAN_MAX_ROWS)
}

/// The most scan chunks of any block count up to `max_blocks`, which the
/// chunk-totals buffer must hold. The chunk count does not grow with the
/// block count (256 blocks give 16 chunks, 257 give 9), so this is not
/// the maximum's own chunk count: `scan_rows` grows with the block count
/// and the chunk count is at most the row count, so no count up to the
/// maximum has more chunks than `scan_rows(max_blocks)`, nor more than
/// `ceil(max_blocks / SCAN_MIN_ROWS)`.
fn max_scan_chunks(max_blocks: usize) -> usize {
    scan_rows(max_blocks).min(max_blocks.div_ceil(SCAN_MIN_ROWS))
}

/// The most threads per threadgroup the sorter dispatches.
const THREADGROUP_WIDTH: usize = 256;

const SHADER_SOURCE: &str = include_str!("sort.metal");

/// The look-back path's kernels, compiled after [`SHADER_SOURCE`] for a
/// sorter of [`Ranking::LookBack`].
const LOOKBACK_SOURCE: &str = include_str!("lookback.metal");

/// Words of the look-back path's control buffer: the clamped count, the
/// block size, the block count and the histogram's tile count (words 0
/// to 3), then the threadgroup counts of the histogram (words 4 to 6) and
/// of the scatter (words 7 to 9), each as
/// `MTLDispatchThreadgroupsIndirectArguments`.
pub const LB_CONTROL_WORDS: usize = 10;

/// The first word of the histogram's indirect arguments.
pub const LB_CONTROL_HIST_GROUPS: usize = 4;

/// The first word of the look-back scatter's indirect arguments.
pub const LB_CONTROL_SCATTER_GROUPS: usize = 7;

/// Keys per threadgroup of the look-back path's histogram.
pub const LB_HIST_KEYS: usize = 8192;

/// Threads per threadgroup of the look-back path's histogram.
const LB_HIST_THREADS: usize = 256;

/// Words of the look-back path's counter buffer.
pub const LB_COUNTER_WORDS: usize = 16;

// The look-back path's counter words; match `LB_STARTED` to `LB_DELAYS`
// in `src/lookback.metal`.
const LB_COUNTER_STARTED: usize = 0;
const LB_COUNTER_COMPLETED: usize = 1;
const LB_COUNTER_INSERTIONS: usize = 2;
const LB_COUNTER_FOUND: usize = 3;
const LB_COUNTER_MISMATCHES: usize = 4;
const LB_COUNTER_REREADS: usize = 5;
const LB_COUNTER_EXHAUSTED: usize = 6;
const LB_COUNTER_WAITS: usize = 7;
/// The word the test variant's busy loop reads; it stays zero and is not
/// a counter.
#[allow(dead_code)]
const LB_COUNTER_SPIN: usize = 8;
const LB_COUNTER_VISITS: usize = 9;
/// Written by the test variant only.
const LB_COUNTER_DELAYS: usize = 10;

/// The most passes, and so histograms, of a sort.
const MAX_PASSES: usize = 8;

/// The re-read limit of [`LookBackOptions::default`].
pub const DEFAULT_REREADS: u32 = 16;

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
    /// The second version's second step: every pass's histogram from one
    /// read of the keys, then per pass one scatter in which one
    /// threadgroup owns a block, ranks it as [`Ranking::Threadgroup`]
    /// does, and finds its output positions by look-back with the
    /// Decoupled Fallback (`src/lookback.metal`). Blocks of at most
    /// [`MAX_LARGE_LOOKBACK_BLOCK`] keys; above [`MAX_LOOKBACK_BLOCK`],
    /// the scatter is compiled with more rounds.
    LookBack,
}

impl Ranking {
    /// All three, the first version first.
    pub const ALL: [Self; 3] = [Self::OneThread, Self::Threadgroup, Self::LookBack];

    /// The ranking's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::OneThread => "one_thread",
            Self::Threadgroup => "threadgroup",
            Self::LookBack => "lookback",
        }
    }
}

/// Who counts a block's digits in the count stage of the first two
/// paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Count {
    /// The first version's `sort_count`: one thread walks a block.
    #[default]
    OneThread,
    /// `sort_count_grouped`: one threadgroup per block, its threads
    /// counting with threadgroup atomics; the same table. With
    /// [`Ranking::Threadgroup`] only.
    Threadgroup,
}

impl Count {
    /// The count's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::OneThread => "one_thread",
            Self::Threadgroup => "threadgroup",
        }
    }
}

/// The order of a look-back scatter block's steps before its walk back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PostOrder {
    /// Rank the keys, then post the counts the ranking gives.
    #[default]
    RankThenPost,
    /// Read the keys and count their digits with threadgroup atomics,
    /// rank, then post the counted values: the count's cost without the
    /// earlier post.
    CountRankPost,
    /// Read the keys and count their digits, post the counted values,
    /// then rank: blocks after this one can find its post while it ranks.
    CountPostRank,
}

impl PostOrder {
    /// All three, today's first.
    pub const ALL: [Self; 3] = [Self::RankThenPost, Self::CountRankPost, Self::CountPostRank];

    /// The order's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::RankThenPost => "rank_post",
            Self::CountRankPost => "count_rank_post",
            Self::CountPostRank => "count_post_rank",
        }
    }

    /// The value of `LB_ORDER` in `src/lookback.metal`.
    fn define(self) -> u32 {
        match self {
            Self::RankThenPost => 0,
            Self::CountRankPost => 1,
            Self::CountPostRank => 2,
        }
    }
}

/// How a threadgroup scatter writes its block's keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WriteOut {
    /// Each thread writes the keys it ranked straight to their output
    /// positions.
    #[default]
    Direct,
    /// The block's keys are first placed in threadgroup memory at their
    /// local sorted positions (each digit's first position within the
    /// block plus the key's stable rank among the block's keys with that
    /// digit), then written out in local order, each digit's run to that
    /// digit's output start for the block, so that consecutive threads
    /// write consecutive addresses within a run. Threadgroup memory of 8
    /// bytes a key besides the kernel's own, which bounds the block size
    /// (checked when the sorter is created).
    Staged,
}

impl WriteOut {
    /// Both, the direct write first.
    pub const ALL: [Self; 2] = [Self::Direct, Self::Staged];

    /// The write-out's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Staged => "staged",
        }
    }
}

/// The look-back path's settings ([`MetalSorter::with_lookback`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookBackOptions {
    /// How many times a block re-reads an earlier block's word that is
    /// not posted before it falls back and counts that block's keys
    /// itself. Compiled into the kernel as a constant.
    pub rereads: u32,
    /// Test only: fault flags by block index (`model::FAULT_*`). When
    /// present, the kernels are compiled with the fault switches and the
    /// extra counters (`#define LB_TEST 1`); otherwise neither is in the
    /// source the compiler sees.
    pub faults: Option<Vec<u32>>,
    /// Test only: iterations of a fault's busy loop.
    pub delay: u32,
    /// The order of a block's ranking, count and post.
    pub order: PostOrder,
    /// How the scatter writes a block's keys. [`WriteOut::Staged`] stages
    /// them before the walk back (`#define LB_STAGE_KEYS`).
    pub write: WriteOut,
}

impl Default for LookBackOptions {
    fn default() -> Self {
        Self {
            rereads: DEFAULT_REREADS,
            faults: None,
            delay: 0,
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
        }
    }
}

/// The sizes that follow from a count; matches `Sizes` in
/// `src/sort.metal`. The scan reads only `blocks`, `chunks` and `rows`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Sizes {
    count: u32,
    block_size: u32,
    blocks: u32,
    chunks: u32,
    rows: u32,
}

impl Sizes {
    /// The sizes of `count` keys in `blocks` blocks of `block_size`.
    fn new(count: usize, block_size: usize, blocks: usize) -> Self {
        let rows = scan_rows(blocks);
        Self {
            count: to_u32(count),
            block_size: to_u32(block_size),
            blocks: to_u32(blocks),
            chunks: to_u32(blocks.div_ceil(rows)),
            rows: to_u32(rows),
        }
    }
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

/// The look-back init kernels' parameters; matches `LbInitParams` in
/// `src/lookback.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct LbInitParams {
    count: u32,
    max_count: u32,
    block_size: u32,
}

/// The digits of every pass, for the histogram and the offsets; matches
/// `LbDigits` in `src/lookback.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct LbDigits {
    lo: u32,
    passes: u32,
}

/// One pass of the look-back scatter; matches `LbPass` in
/// `src/lookback.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct LbPass {
    shift: u32,
    mask: u32,
    pass: u32,
    parity: u32,
}

/// The test variant's parameters; matches `LbTest` in
/// `src/lookback.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct LbTest {
    delay: u32,
}

/// Where the look-back path's init kernel finds the count.
#[derive(Clone, Copy)]
enum LbCount<'a> {
    /// Known on the CPU (the direct form).
    Cpu(usize),
    /// The `u32` at a byte offset of a buffer, clamped to a maximum (the
    /// indirect form).
    Gpu(&'a Buffer, usize, usize),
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
/// block (the ranking scatter and the threadgroup count).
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
    /// The ranking scatter, the threadgroup count or the look-back path
    /// cannot run with this block size on this device, or the count or
    /// the staged write-out was asked for with another scatter: blocks
    /// above 2^16 keys (above [`MAX_LARGE_LOOKBACK_BLOCK`] for the
    /// look-back path), SIMD-groups not 32 wide, fewer threads per
    /// threadgroup than it needs, or a staged scatter needing more
    /// threadgroup memory than the device has.
    ///
    /// The variant holds both the caller's errors (an option combination
    /// the constructor refuses, a block size above a path's limit) and
    /// the device's limits (SIMD width, threads per threadgroup,
    /// threadgroup memory); only the message tells them apart. The
    /// combinations refused are [`Count::Threadgroup`] without
    /// [`Ranking::Threadgroup`], and [`WriteOut::Staged`] through
    /// [`MetalSorter::with_write`] without [`Ranking::Threadgroup`].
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
            Self::Unsupported(why) => write!(f, "unsupported: {why}"),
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
    count_grouped: Retained<Pipeline>,
    scan_reduce: Retained<Pipeline>,
    scan_chunks: Retained<Pipeline>,
    scan_digits: Retained<Pipeline>,
    scan_down: Retained<Pipeline>,
    scatter: Retained<Pipeline>,
    scatter_ranked: Retained<Pipeline>,
}

/// The look-back path's compute pipelines.
#[derive(Debug)]
struct LbPipelines {
    init_direct: Retained<Pipeline>,
    init_indirect: Retained<Pipeline>,
    histogram: Retained<Pipeline>,
    offsets: Retained<Pipeline>,
    scatter: Retained<Pipeline>,
}

impl Pipelines {
    /// Compiles the kernels; with `lookback`, the look-back path's too,
    /// with its re-read limit, its test variant when it has faults, its
    /// order, its write-out, and for blocks of `block_size` above
    /// [`MAX_LOOKBACK_BLOCK`] keys the rounds they need. `ranked` is the
    /// ranking scatter's write-out.
    fn new(
        device: &Device,
        lookback: Option<&LookBackOptions>,
        block_size: usize,
        ranked: WriteOut,
    ) -> Result<(Self, Option<LbPipelines>), CreateError> {
        let source = kernel_source(lookback, block_size, ranked);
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
        let lb = match lookback {
            Some(_) => Some(LbPipelines {
                init_direct: pipeline("lb_init_direct")?,
                init_indirect: pipeline("lb_init_indirect")?,
                histogram: pipeline("lb_histogram")?,
                offsets: pipeline("lb_offsets")?,
                scatter: pipeline("lb_scatter")?,
            }),
            None => None,
        };
        Ok((
            Self {
                setup: pipeline("sort_setup")?,
                count: pipeline("sort_count")?,
                count_grouped: pipeline("sort_count_grouped")?,
                scan_reduce: pipeline("sort_scan_reduce")?,
                scan_chunks: pipeline("sort_scan_chunks")?,
                scan_digits: pipeline("sort_scan_digits")?,
                scan_down: pipeline("sort_scan_down")?,
                scatter: pipeline("sort_scatter")?,
                scatter_ranked: pipeline("sort_scatter_ranked")?,
            },
            lb,
        ))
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

/// The source `Pipelines::new` compiles: the define lines for the
/// options, then `src/sort.metal`, then, with `lookback`,
/// `src/lookback.metal`. `ranked` is the ranking scatter's write-out.
/// Needs no device.
fn kernel_source(
    lookback: Option<&LookBackOptions>,
    block_size: usize,
    ranked: WriteOut,
) -> String {
    let mut source =
        format!("#define SCAN_MIN_ROWS {SCAN_MIN_ROWS}u\n#define SCAN_MAX_ROWS {SCAN_MAX_ROWS}u\n");
    if ranked == WriteOut::Staged {
        let rounds = block_size.div_ceil(rank_threads(block_size));
        source.push_str(&format!(
            "#define RANK_STAGE_KEYS {block_size}u\n#define RANK_STAGE_ROUNDS {rounds}u\n"
        ));
    }
    if let Some(options) = lookback {
        source.push_str(&format!("#define LB_REREADS {}u\n", options.rereads));
        if options.faults.is_some() {
            source.push_str("#define LB_TEST 1\n");
        }
        if block_size > MAX_LOOKBACK_BLOCK {
            let rounds = block_size.div_ceil(rank_threads(block_size));
            source.push_str(&format!("#define LB_MAX_ROUNDS {rounds}u\n"));
        }
        if options.order != PostOrder::RankThenPost {
            source.push_str(&format!("#define LB_ORDER {}\n", options.order.define()));
        }
        if options.write == WriteOut::Staged {
            source.push_str(&format!("#define LB_STAGE_KEYS {block_size}u\n"));
        }
    }
    source.push_str(SHADER_SOURCE);
    if lookback.is_some() {
        source.push_str(LOOKBACK_SOURCE);
    }
    source
}

/// A stable sort of 64-bit keys on bits `lo` to 63, on the GPU, for a
/// count known on the CPU ([`sort`](Self::sort)) or read on the GPU
/// ([`sort_indirect`](Self::sort_indirect)).
///
/// Created for a device, a block size and a maximum count. The sorts it
/// encodes share its internal buffers, so they must execute in the order
/// they were encoded: encode them into command buffers of one queue.
///
/// Neither `Send` nor `Sync` (it holds Metal buffers, which objc2-metal
/// does not mark thread-safe); this also keeps two threads from encoding
/// sorts that share its internal buffers.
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
    /// Which count kernel the first two paths run.
    count: Count,
    /// How the ranking or look-back scatter writes a block's keys.
    write: WriteOut,
    /// Threads per threadgroup of the ranking scatter, the threadgroup
    /// count and the look-back scatter.
    rank_width: usize,
    /// One row of [`RADIX`] counts per block, then output positions.
    /// For [`Ranking::LookBack`], which uses neither it nor the next
    /// three buffers, one word, as are they.
    table: Retained<Buffer>,
    /// One row of [`RADIX`] column sums per scan chunk.
    chunk_totals: Retained<Buffer>,
    /// [`RADIX`] digit totals, then each digit's first position.
    digit_totals: Retained<Buffer>,
    /// [`CONTROL_WORDS`] words the setup kernel of an indirect sort
    /// writes.
    control: Retained<Buffer>,
    /// The look-back path's pipelines and buffers, for
    /// [`Ranking::LookBack`].
    lookback: Option<LookBack>,
}

/// The look-back path's pipelines, settings and buffers.
#[derive(Debug)]
struct LookBack {
    pipelines: LbPipelines,
    /// Threads per threadgroup of the init kernels.
    init_width: usize,
    /// The test variant's busy-loop iterations.
    delay: u32,
    /// The order of a block's ranking, count and post.
    order: PostOrder,
    /// Two status arrays of `max_blocks * 256` words.
    status: Retained<Buffer>,
    /// [`MAX_PASSES`] histograms of 256 words, which `lb_offsets` turns
    /// into each pass's digit starts in place.
    hist: Retained<Buffer>,
    /// One block ticket counter per pass.
    tickets: Retained<Buffer>,
    /// [`LB_COUNTER_WORDS`] counters, shared storage.
    counters: Retained<Buffer>,
    /// [`LB_CONTROL_WORDS`] words the init kernels write.
    control: Retained<Buffer>,
    /// The test variant's fault flags, one word per block, shared storage.
    faults: Option<Retained<Buffer>>,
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
    /// table: `ceil(maximum / block_size) * 256` words. Refuses no
    /// combination of options (it takes none); it fails only on its
    /// arguments, the device, compilation or allocation.
    ///
    /// The first version is the reference path, and the slowest measured
    /// at every size: at 2^24 uniform keys, `lo` 0 and blocks of 256 a
    /// sort takes 238 ms on the M1 Max where the look-back path at blocks
    /// of 2048 takes 32.7 ms, and at 2^16 keys 5.32 ms against 0.400 ms.
    /// `spinext/reports/sort.md` gives the fastest configurations by
    /// size: "One more round of our own ideas" (the table of every path's
    /// whole sort, and the paragraph after it) and "The staged write-out"
    /// (the ranking path with the threadgroup count, staged, at blocks of
    /// 1024: 27.2 ms at 2^24 uniform keys).
    pub fn new(device: &Device, block_size: usize, maximum: usize) -> Result<Self, CreateError> {
        Self::with_ranking(device, block_size, maximum, Ranking::OneThread)
    }

    /// As [`new`](Self::new), with the scatter `ranking` selects. For
    /// [`Ranking::Threadgroup`], blocks hold at most 2^16 keys, and the
    /// device must run the ranking scatter with SIMD-groups of 32 and
    /// threadgroups of [`rank_threads`] threads. [`Ranking::LookBack`]
    /// takes [`LookBackOptions::default()`];
    /// [`with_lookback`](Self::with_lookback) sets the options. Refuses
    /// no combination of options; a block size above a path's limit and
    /// the device's limits are [`CreateError::Unsupported`].
    ///
    /// [`Ranking::Threadgroup`] here runs the first version's count: at
    /// 2^24 uniform keys, `lo` 0 and blocks of 256 it takes 69.2 ms
    /// (238 ms for [`new`](Self::new)), and at 2^16 keys 3.42 ms, where
    /// the threadgroup count takes 43.1 ms and 1.92 ms.
    /// [`new`](Self::new) says where the report names the fastest.
    pub fn with_ranking(
        device: &Device,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
    ) -> Result<Self, CreateError> {
        Self::with_count(device, block_size, maximum, ranking, Count::OneThread)
    }

    /// As [`with_ranking`](Self::with_ranking), with the count kernel
    /// `count` selects. [`Count::Threadgroup`] needs
    /// [`Ranking::Threadgroup`], and threadgroups of [`rank_threads`]
    /// threads in SIMD-groups of 32. Refuses [`Count::Threadgroup`] with
    /// [`Ranking::OneThread`] or [`Ranking::LookBack`]
    /// ([`CreateError::Unsupported`]).
    pub fn with_count(
        device: &Device,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
        count: Count,
    ) -> Result<Self, CreateError> {
        Self::with_write(
            device,
            block_size,
            maximum,
            ranking,
            count,
            WriteOut::Direct,
        )
    }

    /// As [`with_count`](Self::with_count), with the ranking scatter's
    /// write-out `write` selects. [`WriteOut::Staged`] needs
    /// [`Ranking::Threadgroup`] (the look-back path takes it in
    /// [`LookBackOptions::write`]) and blocks whose keys, at 8 bytes each,
    /// fit in the device's threadgroup memory beside the kernel's own:
    /// [`CreateError::Unsupported`] otherwise. Refuses, as
    /// [`CreateError::Unsupported`], [`Count::Threadgroup`] without
    /// [`Ranking::Threadgroup`], and [`WriteOut::Staged`] with
    /// [`Ranking::OneThread`] or [`Ranking::LookBack`].
    pub fn with_write(
        device: &Device,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
        count: Count,
        write: WriteOut,
    ) -> Result<Self, CreateError> {
        if count == Count::Threadgroup && ranking != Ranking::Threadgroup {
            return Err(CreateError::Unsupported(format!(
                "the threadgroup count with {ranking:?}; it needs Ranking::Threadgroup"
            )));
        }
        if write == WriteOut::Staged && ranking != Ranking::Threadgroup {
            return Err(CreateError::Unsupported(format!(
                "the staged write-out with {ranking:?} through with_write; it needs \
                 Ranking::Threadgroup, or LookBackOptions::write for the look-back path"
            )));
        }
        let options = LookBackOptions::default();
        let lookback = (ranking == Ranking::LookBack).then_some(&options);
        Self::create(device, block_size, maximum, ranking, count, write, lookback)
    }

    /// A sorter of [`Ranking::LookBack`] with `options`: blocks of 1 to
    /// [`MAX_LARGE_LOOKBACK_BLOCK`] keys, SIMD-groups of 32, and
    /// threadgroups of [`rank_threads`] threads for the scatter and 256
    /// for the histogram. Blocks of more than [`MAX_LOOKBACK_BLOCK`] keys
    /// take `ceil(block_size / 256)` rounds of one key per thread, with
    /// each thread's keys and ranks in its own arrays. Allocates two
    /// status arrays of `ceil(maximum / block_size) * 256` words; the
    /// first version's table and scan buffers are not allocated. Refuses
    /// no combination of options: every [`PostOrder`] and [`WriteOut`]
    /// is accepted. Blocks above [`MAX_LARGE_LOOKBACK_BLOCK`] keys, a
    /// staged block above [`crate::model::MAX_STAGED_BLOCK`] keys or
    /// beyond the device's threadgroup memory, and the device's other
    /// limits are [`CreateError::Unsupported`].
    pub fn with_lookback(
        device: &Device,
        block_size: usize,
        maximum: usize,
        options: &LookBackOptions,
    ) -> Result<Self, CreateError> {
        Self::create(
            device,
            block_size,
            maximum,
            Ranking::LookBack,
            Count::OneThread,
            options.write,
            Some(options),
        )
    }

    fn create(
        device: &Device,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
        count: Count,
        write: WriteOut,
        lookback: Option<&LookBackOptions>,
    ) -> Result<Self, CreateError> {
        if block_size == 0 {
            return Err(CreateError::Argument(SortError::BlockSizeZero));
        }
        if u32::try_from(block_size).is_err() {
            return Err(CreateError::BlockSizeTooLarge { block_size });
        }
        check_maximum(maximum).map_err(CreateError::Argument)?;
        if lookback.is_some() && block_size > MAX_LARGE_LOOKBACK_BLOCK {
            return Err(CreateError::Unsupported(format!(
                "blocks of {block_size} keys, above {MAX_LARGE_LOOKBACK_BLOCK}"
            )));
        }
        if write == WriteOut::Staged && block_size > MAX_STAGED_BLOCK {
            return Err(CreateError::Unsupported(format!(
                "staged blocks of {block_size} keys, above {MAX_STAGED_BLOCK}"
            )));
        }
        let ranked_write = if ranking == Ranking::Threadgroup {
            write
        } else {
            WriteOut::Direct
        };
        // A staged scatter whose threadgroup memory is above the device's
        // limit may already fail here, when its pipeline is made.
        let (pipelines, lb_pipelines) = Pipelines::new(device, lookback, block_size, ranked_write)
            .map_err(|e| match e {
                CreateError::Pipeline(name, message) if write == WriteOut::Staged => {
                    CreateError::Unsupported(format!(
                        "staged blocks of {block_size} keys: pipeline {name}: {message}"
                    ))
                }
                e => e,
            })?;
        let rank_width = rank_threads(block_size);
        // A staged scatter's threadgroup memory grows with the block.
        let check_memory = |p: &Pipeline| -> Result<(), CreateError> {
            let needed = p.staticThreadgroupMemoryLength();
            let limit = device.maxThreadgroupMemoryLength();
            if needed > limit {
                return Err(CreateError::Unsupported(format!(
                    "staged blocks of {block_size} keys need {needed} bytes of threadgroup \
                     memory, above the device's {limit}"
                )));
            }
            Ok(())
        };
        let check_simd = |p: &Pipeline, threads: usize| -> Result<(), CreateError> {
            if p.threadExecutionWidth() != SIMD_WIDTH {
                return Err(CreateError::Unsupported(format!(
                    "SIMD-groups of {} threads, not {SIMD_WIDTH}",
                    p.threadExecutionWidth()
                )));
            }
            if p.maxTotalThreadsPerThreadgroup() < threads {
                return Err(CreateError::Unsupported(format!(
                    "at most {} threads per threadgroup, {threads} needed",
                    p.maxTotalThreadsPerThreadgroup()
                )));
            }
            Ok(())
        };
        if ranking == Ranking::Threadgroup {
            if block_size > MAX_RANKED_BLOCK {
                return Err(CreateError::Unsupported(format!(
                    "blocks of {block_size} keys, above {MAX_RANKED_BLOCK}"
                )));
            }
            check_simd(&pipelines.scatter_ranked, rank_width)?;
            check_memory(&pipelines.scatter_ranked)?;
            if count == Count::Threadgroup {
                check_simd(&pipelines.count_grouped, rank_width)?;
            }
        }
        let max_blocks = block_count(maximum, block_size);
        let max_chunks = max_scan_chunks(max_blocks);
        let lookback = match (lookback, lb_pipelines) {
            (Some(options), Some(lb)) => {
                check_simd(&lb.scatter, rank_width)?;
                check_memory(&lb.scatter)?;
                check_simd(&lb.histogram, LB_HIST_THREADS)?;
                // `lb_offsets` runs as one threadgroup of a thread per pass.
                if lb.offsets.maxTotalThreadsPerThreadgroup() < MAX_PASSES {
                    return Err(CreateError::Unsupported(format!(
                        "at most {} threads per threadgroup for lb_offsets, {MAX_PASSES} needed",
                        lb.offsets.maxTotalThreadsPerThreadgroup()
                    )));
                }
                let init_width = lb
                    .init_direct
                    .maxTotalThreadsPerThreadgroup()
                    .min(lb.init_indirect.maxTotalThreadsPerThreadgroup())
                    .clamp(1, THREADGROUP_WIDTH);
                let faults = options.faults.as_ref().map(|f| {
                    let mut words = vec![0u32; max_blocks.max(1)];
                    for (w, &f) in words.iter_mut().zip(f) {
                        *w = f;
                    }
                    shared_buffer(device, &words)
                });
                Some(LookBack {
                    init_width,
                    delay: options.delay,
                    order: options.order,
                    status: private_buffer(device, "status", 2 * max_blocks * RADIX)?,
                    hist: private_buffer(device, "histograms", MAX_PASSES * RADIX)?,
                    tickets: private_buffer(device, "tickets", MAX_PASSES)?,
                    counters: shared_buffer(device, &[0u32; LB_COUNTER_WORDS]),
                    control: private_buffer(device, "look-back control", LB_CONTROL_WORDS)?,
                    faults,
                    pipelines: lb,
                })
            }
            _ => None,
        };
        // The look-back path uses neither the table nor the scan and
        // control buffers; one word stands in for each.
        let first = |words: usize| {
            if ranking == Ranking::LookBack {
                0
            } else {
                words
            }
        };
        Ok(Self {
            group_width: pipelines.group_width(),
            ranking,
            count,
            write,
            rank_width,
            pipelines,
            block_size,
            maximum,
            max_blocks,
            table: private_buffer(device, "table", first(max_blocks * RADIX))?,
            chunk_totals: private_buffer(device, "chunk totals", first(max_chunks * RADIX))?,
            digit_totals: private_buffer(device, "digit totals", first(RADIX))?,
            control: private_buffer(device, "control", first(CONTROL_WORDS))?,
            lookback,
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

    /// Which count kernel the first two paths run.
    pub fn count_kind(&self) -> Count {
        self.count
    }

    /// How the ranking or look-back scatter writes a block's keys
    /// ([`WriteOut::Direct`] for the first version's).
    pub fn write_out(&self) -> WriteOut {
        self.write
    }

    /// The threadgroup memory, in bytes, of one threadgroup of the
    /// scatter kernel the sorter runs (zero for the first version's, which
    /// uses none), and the device's limit.
    pub fn scatter_threadgroup_memory(&self) -> (usize, usize) {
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

    /// For [`Ranking::LookBack`], the order of a block's ranking, count
    /// and post; `None` for the other paths.
    pub fn post_order(&self) -> Option<PostOrder> {
        self.lookback.as_ref().map(|lb| lb.order)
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
    /// each buffer's length in whole keys, and then `a` and `b` are
    /// checked to be two different buffers ([`SortError::SameBuffer`]),
    /// before anything is encoded. Nothing at or after `count` in either
    /// buffer is read or written. A sort of no keys encodes nothing.
    ///
    /// The caller's buffers: `a` and `b` must be two different buffers
    /// that do not overlap in memory (two overlapping suballocations of
    /// one heap are not detected). Every pass reads one and writes the
    /// other in one dispatch. The sort sees earlier GPU writes to `a` and
    /// later GPU work sees its result only if Metal's hazard tracking
    /// orders them: buffers are tracked unless made untracked, and
    /// resources from an `MTLHeap` are untracked by default; for
    /// untracked buffers the caller orders the sort against their writers
    /// and readers with fences or events.
    ///
    /// # Panics
    ///
    /// If `command_buffer` does not retain the objects it uses, or
    /// already has an encoder open. The sorter binds buffers without the
    /// encoder retaining them; a command buffer that retains its
    /// references keeps them alive until it completes, so one made with
    /// unretained references is refused.
    pub fn sort(
        &self,
        command_buffer: &CommandBuffer,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_direct(lo, count, self.maximum, keys_in(a), keys_in(b))?;
        check_distinct(a, b)?;
        if count == 0 {
            return Ok(bits.result_buffer());
        }
        let encoder = self.encoder(command_buffer);
        if self.ranking == Ranking::LookBack {
            self.lookback_passes(&encoder, a, b, bits, LbCount::Cpu(count));
        } else {
            self.passes(&encoder, a, b, bits, SizesFrom::Cpu(self.sizes(count)));
        }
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
    /// count buffer; then `a` and `b` are checked to be two different
    /// buffers ([`SortError::SameBuffer`]). Nothing at or after the
    /// clamped count in either buffer is read or written, and the count
    /// buffer is only read. A `max_count` of zero encodes nothing.
    ///
    /// The caller's buffers: `a`, `b` and the count buffer must not
    /// overlap in memory, and `a` and `b` must be two different buffers
    /// (two overlapping suballocations of one heap are not detected).
    /// The count and the keys may be written by earlier GPU work, in the
    /// same command buffer or an earlier one: the sort reads them after
    /// that work only if Metal's hazard tracking orders it, and later
    /// work sees the result the same way. Buffers are tracked unless made
    /// untracked, and resources from an `MTLHeap` are untracked by
    /// default; for untracked buffers the caller orders the sort against
    /// the writers and readers of the keys and the count with fences or
    /// events.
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
        check_distinct(a, b)?;
        if max_count == 0 {
            return Ok(bits.result_buffer());
        }
        let encoder = self.encoder(command_buffer);
        if self.ranking == Ranking::LookBack {
            let count = LbCount::Gpu(count_buffer, count_offset, max_count);
            self.lookback_passes(&encoder, a, b, bits, count);
        } else {
            self.setup(
                &encoder,
                count_buffer,
                count_offset,
                max_count,
                &self.control,
            );
            self.passes(&encoder, a, b, bits, SizesFrom::Gpu(&self.control));
        }
        encoder.endEncoding();
        Ok(bits.result_buffer())
    }

    /// Encodes the same sort as [`sort`](Self::sort), with each stage of
    /// each pass (count, scan, scatter) in its own compute pass, all in
    /// `command_buffer`. Stage `k` (pass `k / 3`; count, scan or scatter
    /// for `k % 3` of 0, 1, 2) writes its pass's start and end GPU
    /// timestamps to entries `2k` and `2k + 1` of `samples`. The
    /// arguments are checked, and the buffers must be, as for
    /// [`sort`](Self::sort).
    ///
    /// For [`Ranking::LookBack`] the stages are the histogram (init,
    /// histogram and offsets, stage 0) and each pass's scatter (stage
    /// `1 + pass`), [`stages`](Self::stages) of them.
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
            for stage in 0..self.stages(bits) {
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
    /// computes them, with the kernel [`count_kind`](Self::count_kind)
    /// names.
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
    /// If the sorter is [`Ranking::LookBack`] (which has no scan
    /// buffers), `blocks` is above the sorter's maximum block count,
    /// `table` is too short, or as [`sort`](Self::sort) panics.
    pub fn encode_scan(&self, command_buffer: &CommandBuffer, table: &Buffer, blocks: usize) {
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

    /// The compute passes [`sort_sampled`](Self::sort_sampled) encodes
    /// for a sort on `bits`: 3 per pass, or for [`Ranking::LookBack`] one
    /// for the histogram and one per pass. Each writes two timestamps.
    pub fn stages(&self, bits: SortedBits) -> usize {
        let passes = bits.passes() as usize;
        match self.ranking {
            Ranking::LookBack => 1 + passes,
            _ => 3 * passes,
        }
    }

    /// For [`Ranking::LookBack`], encodes stage `stage` of a sort of the
    /// first `count` keys of `a` on bits `lo` to 63, with `b` as scratch,
    /// in its own compute pass: stage 0 is the init, the histogram read
    /// and the digit starts; stage `1 + p` is pass `p`'s scatter. Encoding
    /// stages 0 to [`stages`](Self::stages) - 1 in order, into command
    /// buffers of one queue, sorts as [`sort`](Self::sort) does; the
    /// stages share the sorter's buffers, so each needs the ones before
    /// it.
    ///
    /// # Panics
    ///
    /// If the sorter is not [`Ranking::LookBack`], the arguments are
    /// invalid for [`sort`](Self::sort), `count` is zero, `stage` is not
    /// below the stage count, or as [`sort`](Self::sort) panics.
    pub fn encode_lookback_stage(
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
        assert!(stage < self.stages(bits), "stage {stage}");
        let encoder = self.encoder(command_buffer);
        self.lookback_stage(&encoder, a, b, count, bits, stage);
        encoder.endEncoding();
    }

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
    /// bits within 64, or as [`sort`](Self::sort) panics.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_lookback_pass(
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

    /// For [`Ranking::LookBack`], the counters of the last sort (or pass)
    /// the sorter encoded, summed over its passes. `rereads`, `exhausted`,
    /// `waits` and `delays` are counted only by the test variant (a sorter
    /// made with [`LookBackOptions::faults`]) and are zero otherwise.
    /// `None` for the other paths.
    ///
    /// # Safety
    ///
    /// The command buffer of the last sort the sorter encoded has
    /// completed, and no later one that uses the sorter is committed.
    pub unsafe fn lookback_counters(&self) -> Option<LookBackCounters> {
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

    fn encoder(&self, command_buffer: &CommandBuffer) -> Retained<Encoder> {
        compute_encoder(command_buffer)
    }

    fn lb(&self) -> &LookBack {
        self.lookback
            .as_ref()
            .expect("the look-back path's state: the sorter is not Ranking::LookBack")
    }

    /// A whole sort by the look-back path.
    fn lookback_passes(
        &self,
        encoder: &Encoder,
        a: &Buffer,
        b: &Buffer,
        bits: SortedBits,
        count: LbCount,
    ) {
        self.lookback_front(encoder, a, bits, count);
        let direct = match count {
            LbCount::Cpu(n) => Some(n),
            LbCount::Gpu(..) => None,
        };
        let lb = self.lb();
        let (mut src, mut dst) = (a, b);
        for (pass, digit) in bits.digits().enumerate() {
            let digit = DigitParams::new(digit);
            self.lookback_scatter(encoder, src, dst, pass, digit, direct, &lb.status, &lb.hist);
            (src, dst) = (dst, src);
        }
    }

    /// One stage of a direct sort by the look-back path ([`encode_lookback_stage`](Self::encode_lookback_stage)).
    fn lookback_stage(
        &self,
        encoder: &Encoder,
        a: &Buffer,
        b: &Buffer,
        count: usize,
        bits: SortedBits,
        stage: usize,
    ) {
        if stage == 0 {
            self.lookback_front(encoder, a, bits, LbCount::Cpu(count));
            return;
        }
        let pass = stage - 1;
        let (src, dst) = if pass.is_multiple_of(2) {
            (a, b)
        } else {
            (b, a)
        };
        let digit = DigitParams::new(bits.digit(to_u32(pass)));
        let lb = self.lb();
        self.lookback_scatter(
            encoder,
            src,
            dst,
            pass,
            digit,
            Some(count),
            &lb.status,
            &lb.hist,
        );
    }

    /// The init, the histogram read and the digit starts.
    fn lookback_front(&self, encoder: &Encoder, a: &Buffer, bits: SortedBits, count: LbCount) {
        let lb = self.lb();
        self.lookback_init(encoder, count);
        let digits = LbDigits {
            lo: bits.lo(),
            passes: bits.passes(),
        };
        encoder.setComputePipelineState(&lb.pipelines.histogram);
        set_buffer(encoder, a, 0);
        set_buffer(encoder, &lb.hist, 1);
        set_buffer(encoder, &lb.status, 2);
        set_buffer(encoder, &lb.control, 3);
        set_bytes(encoder, &digits, 4);
        let tiles = match count {
            LbCount::Cpu(n) => Some(n.div_ceil(LB_HIST_KEYS)),
            LbCount::Gpu(..) => None,
        };
        self.lb_dispatch(encoder, tiles, LB_CONTROL_HIST_GROUPS, LB_HIST_THREADS);

        // One threadgroup of a thread per pass, within the pipeline's
        // limit (checked when the sorter is created).
        encoder.setComputePipelineState(&lb.pipelines.offsets);
        set_buffer(encoder, &lb.hist, 0);
        set_bytes(encoder, &digits, 1);
        encoder.dispatchThreadgroups_threadsPerThreadgroup(
            MTLSize {
                width: 1,
                height: 1,
                depth: 1,
            },
            MTLSize {
                width: MAX_PASSES,
                height: 1,
                depth: 1,
            },
        );
    }

    /// The init kernel: zeroes the histograms, tickets and counters and
    /// writes the control buffer.
    fn lookback_init(&self, encoder: &Encoder, count: LbCount) {
        let lb = self.lb();
        let mut params = LbInitParams {
            count: 0,
            max_count: 0,
            block_size: to_u32(self.block_size),
        };
        match count {
            LbCount::Cpu(n) => {
                assert!(n <= self.maximum, "count {n} above {}", self.maximum);
                params.count = to_u32(n);
                encoder.setComputePipelineState(&lb.pipelines.init_direct);
            }
            LbCount::Gpu(buffer, offset, max_count) => {
                assert!(
                    max_count <= self.maximum,
                    "maximum count {max_count} above {}",
                    self.maximum
                );
                assert!(
                    offset.is_multiple_of(4)
                        && offset
                            .checked_add(4)
                            .is_some_and(|end| end <= buffer.length()),
                    "count offset {offset} is not an aligned word within the count buffer"
                );
                params.max_count = to_u32(max_count);
                encoder.setComputePipelineState(&lb.pipelines.init_indirect);
                // SAFETY: as in `set_buffer`; the offset is a multiple of
                // 4, the size of the `uint` the kernel reads there, and the
                // word at it lies within the buffer (checked above).
                unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), offset, 5) };
            }
        }
        set_buffer(encoder, &lb.control, 0);
        set_buffer(encoder, &lb.hist, 1);
        set_buffer(encoder, &lb.tickets, 2);
        set_buffer(encoder, &lb.counters, 3);
        set_bytes(encoder, &params, 4);
        encoder.dispatchThreadgroups_threadsPerThreadgroup(
            MTLSize {
                width: 1,
                height: 1,
                depth: 1,
            },
            MTLSize {
                width: lb.init_width,
                height: 1,
                depth: 1,
            },
        );
    }

    /// Pass `pass`'s scatter, from `src` to `dst`, with the status arrays
    /// in `status` and the digit starts in `starts` (`pass * 256 +
    /// digit`); `direct` is the count for a direct dispatch.
    #[allow(clippy::too_many_arguments)]
    fn lookback_scatter(
        &self,
        encoder: &Encoder,
        src: &Buffer,
        dst: &Buffer,
        pass: usize,
        digit: DigitParams,
        direct: Option<usize>,
        status: &Buffer,
        starts: &Buffer,
    ) {
        let lb = self.lb();
        let params = LbPass {
            shift: digit.shift,
            mask: digit.mask,
            pass: to_u32(pass),
            parity: to_u32(pass % 2),
        };
        encoder.setComputePipelineState(&lb.pipelines.scatter);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, dst, 1);
        set_buffer(encoder, status, 2);
        set_buffer(encoder, starts, 3);
        set_buffer(encoder, &lb.control, 4);
        set_bytes(encoder, &params, 5);
        set_buffer(encoder, &lb.tickets, 6);
        set_buffer(encoder, &lb.counters, 7);
        if let Some(faults) = &lb.faults {
            set_buffer(encoder, faults, 8);
            set_bytes(encoder, &LbTest { delay: lb.delay }, 9);
        }
        let blocks = direct.map(|n| block_count(n, self.block_size));
        self.lb_dispatch(encoder, blocks, LB_CONTROL_SCATTER_GROUPS, self.rank_width);
    }

    /// Dispatches `groups` threadgroups of `width` threads, or for the
    /// indirect form (`None`) the threadgroup counts at word `word` of
    /// the look-back control buffer.
    fn lb_dispatch(&self, encoder: &Encoder, groups: Option<usize>, word: usize, width: usize) {
        let threadgroup = MTLSize {
            width,
            height: 1,
            depth: 1,
        };
        match groups {
            Some(groups) => {
                assert!(groups > 0, "a dispatch of no threadgroups");
                encoder.dispatchThreadgroups_threadsPerThreadgroup(
                    MTLSize {
                        width: groups,
                        height: 1,
                        depth: 1,
                    },
                    threadgroup,
                );
            }
            None => {
                let control = &self.lb().control;
                debug_assert!(words_in(control) >= word + 3);
                // SAFETY: `control` is the sorter's own buffer of
                // `LB_CONTROL_WORDS` words, retained by the sorter and by
                // the command buffer (checked in `encoder`). The offset is
                // a multiple of 4 and the three words there lie within it.
                // The init kernel, earlier in this serial encoder, wrote
                // them as three threadgroup counts, each at least 1 and at
                // most 2^28, and the kernels return early for threadgroups
                // past their work.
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

    /// The sizes for a count known on the CPU, at most the maximum.
    fn sizes(&self, count: usize) -> Sizes {
        assert!(
            count <= self.maximum,
            "count {count} above {}",
            self.maximum
        );
        Sizes::new(count, self.block_size, block_count(count, self.block_size))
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
        let (pipeline, grid) = match self.count {
            Count::OneThread => (&self.pipelines.count, Grid::Blocks),
            Count::Threadgroup => (&self.pipelines.count_grouped, Grid::BlockThreadgroups),
        };
        encoder.setComputePipelineState(pipeline);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, table, 1);
        bind_sizes(encoder, sizes, 2);
        set_bytes(encoder, &digit, 3);
        self.dispatch_over(encoder, sizes, grid);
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
            Ranking::LookBack => {
                panic!("the look-back path's scatter is encoded by encode_lookback_pass")
            }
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

/// Checks that the key buffers `a` and `b` are two different buffers.
fn check_distinct(a: &Buffer, b: &Buffer) -> Result<(), SortError> {
    if core::ptr::eq(a, b) {
        Err(SortError::SameBuffer)
    } else {
        Ok(())
    }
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
/// encodes, commits, waits, and copies both key buffers back whole. For
/// [`Ranking::LookBack`] it adds each sort's counters to a total.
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
        Ok(Self::wrap(device, sorter))
    }

    /// A suite sorter on `device` with the scatter `ranking` selects and
    /// the count `count` selects; see [`MetalSorter::with_count`].
    pub fn with_count(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
        count: Count,
    ) -> Result<Self, CreateError> {
        let sorter = MetalSorter::with_count(&device, block_size, maximum, ranking, count)?;
        Ok(Self::wrap(device, sorter))
    }

    /// A suite sorter on `device` with the scatter `ranking` selects, the
    /// count `count` selects and the write-out `write` selects; see
    /// [`MetalSorter::with_write`].
    pub fn with_write(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
        ranking: Ranking,
        count: Count,
        write: WriteOut,
    ) -> Result<Self, CreateError> {
        let sorter = MetalSorter::with_write(&device, block_size, maximum, ranking, count, write)?;
        Ok(Self::wrap(device, sorter))
    }

    /// A suite sorter on `device` with the look-back path and `options`;
    /// see [`MetalSorter::with_lookback`].
    pub fn with_lookback(
        device: Retained<Device>,
        block_size: usize,
        maximum: usize,
        options: &LookBackOptions,
    ) -> Result<Self, CreateError> {
        let sorter = MetalSorter::with_lookback(&device, block_size, maximum, options)?;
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

    /// For [`Ranking::LookBack`], the counters summed over every sort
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
            self.tally(result.is_ok() && max_count > 0);
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LOOKBACK_SOURCE, LookBackOptions, PostOrder, SCAN_MAX_ROWS, SCAN_MIN_ROWS, SHADER_SOURCE,
        Sizes, WriteOut, kernel_source, max_scan_chunks, scan_rows,
    };

    /// `scan_rows` at every block count up to 2^16 and around every power
    /// of two up to `MAX_COUNT` (2^28) blocks: a power of two within
    /// `SCAN_MIN_ROWS..=SCAN_MAX_ROWS`, its square at least the block
    /// count, half of it too small unless at the minimum, never smaller
    /// for more blocks, and the chunk count at most the row count. With
    /// each count taken as a maximum, `max_scan_chunks` is at least the
    /// chunk count of every count walked up to it. Above `MAX_COUNT` the
    /// rows are clamped to `SCAN_MAX_ROWS`. Mutations checked:
    /// `max_scan_chunks` returning `max_blocks.div_ceil(scan_rows(max_blocks))`
    /// fails this test (at a maximum of 257 blocks); `scan_rows` with
    /// `.max(SCAN_MIN_ROWS)` in place of its `.clamp(..)` fails it.
    #[test]
    fn scan_rows_bounds() {
        let mut counts: Vec<usize> = (0..=1 << 16).collect();
        for b in 16..=28 {
            let p = 1usize << b;
            counts.extend([p - 1, p, p + 1]);
        }
        counts.retain(|&n| n <= crate::MAX_COUNT);
        counts.sort_unstable();
        let mut last = 0;
        let mut most_chunks = 0;
        for blocks in counts {
            let rows = scan_rows(blocks);
            most_chunks = most_chunks.max(blocks.div_ceil(rows));
            assert!(
                max_scan_chunks(blocks) >= most_chunks,
                "maximum {blocks}: {} chunks, {most_chunks} needed",
                max_scan_chunks(blocks)
            );
            assert!(rows.is_power_of_two(), "{blocks}: {rows}");
            assert!(
                (SCAN_MIN_ROWS..=SCAN_MAX_ROWS).contains(&rows),
                "{blocks}: {rows}"
            );
            assert!(rows * rows >= blocks, "{blocks}: {rows}");
            assert!(
                rows == SCAN_MIN_ROWS || (rows / 2) * (rows / 2) < blocks,
                "{blocks}: {rows}"
            );
            assert!(rows >= last, "{blocks}: {rows} after {last}");
            assert!(blocks.div_ceil(rows) <= rows, "{blocks}: {rows}");
            last = rows;
        }
        assert_eq!(scan_rows(crate::MAX_COUNT), SCAN_MAX_ROWS);
        assert_eq!(scan_rows(crate::MAX_COUNT + 1), SCAN_MAX_ROWS);
        assert_eq!(scan_rows(usize::MAX), SCAN_MAX_ROWS);
    }

    /// The sizes the direct form builds take their rows and chunks from
    /// `scan_rows` of their own block count, not of a maximum: at block
    /// counts on both sides of row changes (256 and 257 blocks give 16
    /// and 32 rows) and at 2^20 blocks, with blocks of 1 and of 7 keys.
    /// Mutation checked: `let rows = SCAN_MAX_ROWS;` in `Sizes::new`
    /// fails this test.
    #[test]
    fn sizes_take_rows_from_their_block_count() {
        let expected_rows = [
            (0, 16),
            (1, 16),
            (256, 16),
            (257, 32),
            (4097, 128),
            (1 << 20, 1024),
        ];
        for block_size in [1, 7] {
            for (blocks, rows) in expected_rows {
                let count = blocks * block_size;
                let sizes = Sizes::new(count, block_size, blocks);
                let what = format!("{blocks} blocks of {block_size}: {sizes:?}");
                assert_eq!(scan_rows(blocks), rows, "{what}");
                assert_eq!(sizes.rows as usize, rows, "{what}");
                assert_eq!(sizes.chunks as usize, blocks.div_ceil(rows), "{what}");
                assert_eq!(sizes.blocks as usize, blocks, "{what}");
                assert_eq!(sizes.count as usize, count, "{what}");
                assert_eq!(sizes.block_size as usize, block_size, "{what}");
            }
        }
    }

    /// The define lines of `source`, which must end with the shader
    /// sources: `src/sort.metal`, then `src/lookback.metal` for a
    /// look-back sorter.
    fn defines(source: &str, lookback: bool) -> &str {
        let source = if lookback {
            source
                .strip_suffix(LOOKBACK_SOURCE)
                .expect("ends with the look-back source")
        } else {
            source
        };
        source
            .strip_suffix(SHADER_SOURCE)
            .expect("ends with the shader source")
    }

    /// The define lines `kernel_source` writes, exactly, for the ranking
    /// scatter's two write-outs and for every look-back option that
    /// reaches the source: re-read limits of 0 and 16, with and without
    /// faults (the test variant), each order, each write-out, and blocks
    /// at and above `MAX_LOOKBACK_BLOCK`. The expected lines are written
    /// out here rather than computed by the sorter's helpers. Without
    /// faults the source is the measured kernel's, so a limit that does
    /// not reach it, or a test define in it, fails here without a GPU.
    /// Mutation checked: `kernel_source` writing `#define LB_REREADS 16u`
    /// whenever `faults` is `None` fails this test.
    #[test]
    fn kernel_source_define_lines() {
        let head = "#define SCAN_MIN_ROWS 16u\n#define SCAN_MAX_ROWS 16384u\n";
        assert_eq!(
            defines(&kernel_source(None, 7, WriteOut::Direct), false),
            head
        );
        assert_eq!(
            defines(&kernel_source(None, 7, WriteOut::Staged), false),
            format!("{head}#define RANK_STAGE_KEYS 7u\n#define RANK_STAGE_ROUNDS 1u\n")
        );
        assert_eq!(
            defines(&kernel_source(None, 1280, WriteOut::Staged), false),
            format!("{head}#define RANK_STAGE_KEYS 1280u\n#define RANK_STAGE_ROUNDS 5u\n")
        );
        // (block size, the LB_MAX_ROUNDS line it needs).
        let blocks = [
            (7, ""),
            (1024, ""),
            (1280, "#define LB_MAX_ROUNDS 5u\n"),
            (8192, "#define LB_MAX_ROUNDS 32u\n"),
        ];
        let mut checked = 0;
        for rereads in [0, 16] {
            for faults in [None, Some(vec![0, 2, 0])] {
                for order in PostOrder::ALL {
                    for write in WriteOut::ALL {
                        for (block_size, rounds) in blocks {
                            let options = LookBackOptions {
                                rereads,
                                faults: faults.clone(),
                                delay: 1000,
                                order,
                                write,
                            };
                            let mut expected = format!("{head}#define LB_REREADS {rereads}u\n");
                            if faults.is_some() {
                                expected.push_str("#define LB_TEST 1\n");
                            }
                            expected.push_str(rounds);
                            expected.push_str(match order {
                                PostOrder::RankThenPost => "",
                                PostOrder::CountRankPost => "#define LB_ORDER 1\n",
                                PostOrder::CountPostRank => "#define LB_ORDER 2\n",
                            });
                            if write == WriteOut::Staged {
                                expected
                                    .push_str(&format!("#define LB_STAGE_KEYS {block_size}u\n"));
                            }
                            // A look-back sorter's ranking scatter is
                            // compiled with the direct write-out.
                            let source =
                                kernel_source(Some(&options), block_size, WriteOut::Direct);
                            assert_eq!(
                                defines(&source, true),
                                expected,
                                "rereads {rereads}, faults {faults:?}, {order:?}, {write:?}, \
                                 block {block_size}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 2 * 2 * 3 * 2 * 4);
    }
}
