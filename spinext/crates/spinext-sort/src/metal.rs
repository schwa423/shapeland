// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Metal sorter, with the count given on the CPU (design/004).
//!
//! [`MetalSorter`] compiles the kernels of `src/sort.metal` when it is
//! created, owns their pipelines and its internal buffers, and encodes
//! sorts into command buffers the caller supplies. Each pass is a count,
//! a scan (four dispatches) and a scatter, in one serial compute encoder,
//! alternating between buffers `A` and `B`. One GPU thread owns one block
//! of keys and processes them in order.
//!
//! [`SuiteSorter`] puts a [`MetalSorter`] behind the suite's
//! [`SorterUnderTest`] seam. It has no indirect form.

use crate::model::block_count;
use crate::suite::SorterUnderTest;
use crate::{Digit, RADIX, ResultBuffer, SortError, check_direct, check_indirect, check_maximum};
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

/// One pass's parameters for count and scatter; matches `PassParams` in
/// `src/sort.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct PassParams {
    count: u32,
    block_size: u32,
    blocks: u32,
    shift: u32,
    mask: u32,
}

/// The scan's parameters; matches `ScanParams` in `src/sort.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct ScanParams {
    blocks: u32,
    chunks: u32,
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
    count: Retained<Pipeline>,
    scan_reduce: Retained<Pipeline>,
    scan_chunks: Retained<Pipeline>,
    scan_digits: Retained<Pipeline>,
    scan_down: Retained<Pipeline>,
    scatter: Retained<Pipeline>,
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
            count: pipeline("sort_count")?,
            scan_reduce: pipeline("sort_scan_reduce")?,
            scan_chunks: pipeline("sort_scan_chunks")?,
            scan_digits: pipeline("sort_scan_digits")?,
            scan_down: pipeline("sort_scan_down")?,
            scatter: pipeline("sort_scatter")?,
        })
    }
}

/// A stable sort of 64-bit keys on bits `lo` to 63, on the GPU, for a
/// count known on the CPU.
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
    /// One row of [`RADIX`] counts per block, then output positions.
    table: Retained<Buffer>,
    /// One row of [`RADIX`] column sums per scan chunk.
    chunk_totals: Retained<Buffer>,
    /// [`RADIX`] digit totals, then each digit's first position.
    digit_totals: Retained<Buffer>,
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
    /// most `maximum` keys per sort. Compiles the kernels and allocates
    /// the table: `ceil(maximum / block_size) * 256` words.
    pub fn new(device: &Device, block_size: usize, maximum: usize) -> Result<Self, CreateError> {
        if block_size == 0 {
            return Err(CreateError::Argument(SortError::BlockSizeZero));
        }
        if u32::try_from(block_size).is_err() {
            return Err(CreateError::BlockSizeTooLarge { block_size });
        }
        check_maximum(maximum).map_err(CreateError::Argument)?;
        let pipelines = Pipelines::new(device)?;
        let max_blocks = block_count(maximum, block_size);
        let max_chunks = max_blocks.div_ceil(SCAN_CHUNK);
        Ok(Self {
            pipelines,
            block_size,
            maximum,
            max_blocks,
            table: private_buffer(device, "table", max_blocks * RADIX)?,
            chunk_totals: private_buffer(device, "chunk totals", max_chunks * RADIX)?,
            digit_totals: private_buffer(device, "digit totals", RADIX)?,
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
        let (mut src, mut dst) = (a, b);
        for digit in bits.digits() {
            self.count_pass(&encoder, src, count, digit, &self.table);
            self.scan(&encoder, &self.table, block_count(count, self.block_size));
            self.scatter_pass(&encoder, src, dst, count, digit, &self.table);
            (src, dst) = (dst, src);
        }
        encoder.endEncoding();
        Ok(bits.result_buffer())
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
        let encoder = self.encoder(command_buffer);
        self.count_pass(&encoder, src, count, digit, table);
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
        let encoder = self.encoder(command_buffer);
        self.scan(&encoder, table, blocks);
        encoder.endEncoding();
    }

    /// Encodes the scatter dispatch alone: writes the first `count` keys
    /// of `src` to `dst` at the positions in `table`, as
    /// [`crate::model::scatter`] does. Advances each row of `table` past
    /// its block's keys.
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
        let encoder = self.encoder(command_buffer);
        self.scatter_pass(&encoder, src, dst, count, digit, table);
        encoder.endEncoding();
    }

    fn encoder(&self, command_buffer: &CommandBuffer) -> Retained<Encoder> {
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

    fn pass_params(&self, src: &Buffer, count: usize, digit: Digit, table: &Buffer) -> PassParams {
        assert!(
            count <= self.maximum,
            "count {count} above {}",
            self.maximum
        );
        assert!(
            keys_in(src) >= count,
            "source holds fewer than {count} keys"
        );
        assert!(
            (1..=8).contains(&digit.width) && digit.shift + digit.width <= 64,
            "digit {digit:?} is not 1 to 8 bits within 64"
        );
        let blocks = block_count(count, self.block_size);
        assert!(words_in(table) >= blocks * RADIX, "table too short");
        PassParams {
            count: to_u32(count),
            block_size: to_u32(self.block_size),
            blocks: to_u32(blocks),
            shift: digit.shift,
            mask: to_u32(digit.mask() as usize),
        }
    }

    fn count_pass(
        &self,
        encoder: &Encoder,
        src: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    ) {
        let params = self.pass_params(src, count, digit, table);
        if params.blocks == 0 {
            return;
        }
        encoder.setComputePipelineState(&self.pipelines.count);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, table, 1);
        set_bytes(encoder, &params, 2);
        dispatch(encoder, &self.pipelines.count, params.blocks as usize);
    }

    fn scan(&self, encoder: &Encoder, table: &Buffer, blocks: usize) {
        assert!(
            blocks <= self.max_blocks,
            "{blocks} blocks above the sorter's {}",
            self.max_blocks
        );
        assert!(words_in(table) >= blocks * RADIX, "table too short");
        if blocks == 0 {
            return;
        }
        let chunks = blocks.div_ceil(SCAN_CHUNK);
        let params = ScanParams {
            blocks: to_u32(blocks),
            chunks: to_u32(chunks),
        };
        let p = &self.pipelines;

        encoder.setComputePipelineState(&p.scan_reduce);
        set_buffer(encoder, table, 0);
        set_buffer(encoder, &self.chunk_totals, 1);
        set_bytes(encoder, &params, 2);
        dispatch(encoder, &p.scan_reduce, chunks * RADIX);

        encoder.setComputePipelineState(&p.scan_chunks);
        set_buffer(encoder, &self.chunk_totals, 0);
        set_buffer(encoder, &self.digit_totals, 1);
        set_bytes(encoder, &params, 2);
        dispatch(encoder, &p.scan_chunks, RADIX);

        encoder.setComputePipelineState(&p.scan_digits);
        set_buffer(encoder, &self.digit_totals, 0);
        dispatch(encoder, &p.scan_digits, 1);

        encoder.setComputePipelineState(&p.scan_down);
        set_buffer(encoder, table, 0);
        set_buffer(encoder, &self.chunk_totals, 1);
        set_buffer(encoder, &self.digit_totals, 2);
        set_bytes(encoder, &params, 3);
        dispatch(encoder, &p.scan_down, chunks * RADIX);
    }

    fn scatter_pass(
        &self,
        encoder: &Encoder,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        digit: Digit,
        table: &Buffer,
    ) {
        let params = self.pass_params(src, count, digit, table);
        assert!(
            keys_in(dst) >= count,
            "destination holds fewer than {count} keys"
        );
        if params.blocks == 0 {
            return;
        }
        encoder.setComputePipelineState(&self.pipelines.scatter);
        set_buffer(encoder, src, 0);
        set_buffer(encoder, dst, 1);
        set_buffer(encoder, table, 2);
        set_bytes(encoder, &params, 3);
        dispatch(encoder, &self.pipelines.scatter, params.blocks as usize);
    }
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

/// Dispatches at least `threads` threads in one dimension; the kernels
/// return early for threads past their work.
fn dispatch(encoder: &Encoder, pipeline: &Pipeline, threads: usize) {
    let width = pipeline
        .maxTotalThreadsPerThreadgroup()
        .clamp(1, THREADGROUP_WIDTH);
    encoder.dispatchThreadgroups_threadsPerThreadgroup(
        MTLSize {
            width: threads.div_ceil(width),
            height: 1,
            depth: 1,
        },
        MTLSize {
            width,
            height: 1,
            depth: 1,
        },
    );
}

/// The words a buffer of shared storage can be filled from and read into.
pub trait Word: Copy + Default + sealed::Sealed {}
impl Word for u32 {}
impl Word for u64 {}
mod sealed {
    pub trait Sealed {}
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
    // every bit pattern is a valid u32 or u64, and `words` is a distinct
    // Rust slice.
    unsafe { core::ptr::copy_nonoverlapping(contents, words.as_mut_ptr(), words.len()) };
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
/// into shared buffers, encodes, commits, waits, and copies both buffers
/// back whole. It has no indirect form.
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
        let sorter = MetalSorter::new(&device, block_size, maximum)?;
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

    /// Checks the arguments as an indirect sort would.
    ///
    /// # Panics
    ///
    /// If they are valid: this sorter has no indirect form, and the suite
    /// does not run indirect cases on it.
    fn sort_indirect(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count_source: &[u8],
        count_offset: usize,
        max_count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        check_indirect(
            lo,
            max_count,
            self.sorter.max_count(),
            a.len(),
            b.len(),
            count_offset,
            count_source.len(),
        )?;
        panic!("the Metal sorter has no indirect form yet");
    }

    fn has_indirect(&self) -> bool {
        false
    }
}
