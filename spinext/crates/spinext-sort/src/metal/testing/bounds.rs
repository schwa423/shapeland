// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bound kernels of design/004's measurement, in `src/bounds.metal`:
//! read every key, copy every key (one thread per key, or one thread per
//! block as the sort's kernels read), and scatter every key to a
//! destination computed from its index, in one of three [`Pattern`]s or
//! in the staged pattern ([`staged_destination`]).
//!
//! None counts or ranks anything, so on the same machine their rates are
//! what moving the sort's bytes alone achieves. The CPU functions
//! [`destination`] and [`read_expected`] give what each kernel must
//! write, for tests.

use crate::MAX_COUNT;
use crate::metal::{
    Buffer, CommandBuffer, CreateError, Device, Encoder, Pipeline, compute_encoder, keys_in,
    set_buffer, set_bytes, to_u32,
};
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLCommandEncoder, MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLLibrary,
    MTLSize,
};

/// Keys each thread of the read kernel reads.
pub const READ_ITEMS: usize = 4;

/// Output streams of [`Pattern::Streams`].
pub const STREAMS: usize = 256;

/// The most threads per threadgroup the bound kernels dispatch.
const THREADGROUP_WIDTH: usize = 256;

const SHADER_SOURCE: &str = include_str!("../../bounds.metal");

/// Where the scatter bound writes key `i`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// To `i`.
    Identity,
    /// To a fixed permutation of its place within its block of
    /// `block_size` keys (a power of two); a partial last block keeps its
    /// order.
    Shuffled,
    /// To stream `i mod 256`, after that stream's earlier keys: each
    /// stream's keys are contiguous in the output, in input order, as a
    /// radix pass with evenly spread digits writes them.
    Streams,
}

impl Pattern {
    /// Every pattern.
    pub const ALL: [Self; 3] = [Self::Identity, Self::Shuffled, Self::Streams];

    /// The pattern's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Shuffled => "shuffled",
            Self::Streams => "streams",
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Identity => 0,
            Self::Shuffled => 1,
            Self::Streams => 2,
        }
    }
}

/// The destination of key `i` of `count` under `pattern`, with blocks of
/// `block_size` keys for [`Pattern::Shuffled`]; matches `destination` in
/// `src/bounds.metal`. For each pattern, a permutation of `0..count`.
pub fn destination(i: usize, count: usize, block_size: usize, pattern: Pattern) -> usize {
    debug_assert!(i < count);
    match pattern {
        Pattern::Identity => i,
        Pattern::Shuffled => {
            debug_assert!(block_size.is_power_of_two());
            let start = i & !(block_size - 1);
            if count - start < block_size {
                return i;
            }
            let j = i - start;
            // As the kernel computes it, in 32 bits.
            let shuffled = (j as u32).wrapping_mul(167).wrapping_add(89) as usize;
            start + (shuffled & (block_size - 1))
        }
        Pattern::Streams => {
            let (q, r) = (count / STREAMS, count % STREAMS);
            let s = i % STREAMS;
            s * q + s.min(r) + i / STREAMS
        }
    }
}

/// The destination of key `i` of `count` under the staged pattern, with
/// blocks of `block_size` keys (a positive multiple of [`STREAMS`]);
/// matches `bound_scatter_staged` in `src/bounds.metal`. A permutation of
/// `0..count`: the `count / block_size` whole blocks each split into
/// [`STREAMS`] runs of `block_size / STREAMS` consecutive keys, run `s` of
/// block `b` going to stream `s` after the same stream's runs of blocks
/// `0..b`; the keys of a partial last block keep their places.
pub fn staged_destination(i: usize, count: usize, block_size: usize) -> usize {
    debug_assert!(i < count);
    debug_assert!(block_size > 0 && block_size.is_multiple_of(STREAMS));
    let whole = count / block_size;
    let block = i / block_size;
    if block >= whole {
        return i;
    }
    let run = block_size / STREAMS;
    let local = i - block * block_size;
    let s = local / run;
    s * whole * run + block * run + local % run
}

/// What the read kernel writes for `keys`, with SIMD-groups of
/// `simd_width` threads: for each SIMD-group with work, the XOR of the
/// keys its threads read.
pub fn read_expected(keys: &[u64], simd_width: usize) -> Vec<u64> {
    let threads = read_threads(keys.len());
    let mut out = vec![0u64; threads.div_ceil(simd_width)];
    for t in 0..threads {
        for k in 0..READ_ITEMS {
            if let Some(key) = keys.get(t + k * threads) {
                out[t / simd_width] ^= key;
            }
        }
    }
    out
}

/// Threads of the read kernel with work for `count` keys.
fn read_threads(count: usize) -> usize {
    count.div_ceil(READ_ITEMS)
}

/// Matches `BoundParams` in `src/bounds.metal`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct BoundParams {
    count: u32,
    block_size: u32,
    pattern: u32,
    threads: u32,
}

/// The bound kernels' pipelines.
#[derive(Debug)]
pub struct Bounds {
    read: Retained<Pipeline>,
    copy: Retained<Pipeline>,
    copy_blocked: Retained<Pipeline>,
    scatter: Retained<Pipeline>,
    scatter_staged: Retained<Pipeline>,
    group_width: usize,
    simd_width: usize,
}

impl Bounds {
    /// Compiles the bound kernels for `device`.
    pub fn new(device: &Device) -> Result<Self, CreateError> {
        let source = format!("#define READ_ITEMS {READ_ITEMS}u\n{SHADER_SOURCE}");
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
        let read = pipeline("bound_read")?;
        let copy = pipeline("bound_copy")?;
        let copy_blocked = pipeline("bound_copy_blocked")?;
        let scatter = pipeline("bound_scatter")?;
        let scatter_staged = pipeline("bound_scatter_staged")?;
        let group_width = [&read, &copy, &copy_blocked, &scatter, &scatter_staged]
            .iter()
            .map(|p| p.maxTotalThreadsPerThreadgroup())
            .min()
            .unwrap_or(1)
            .clamp(1, THREADGROUP_WIDTH);
        let simd_width = read.threadExecutionWidth().max(1);
        // The read kernel's SIMD-groups must each lie within one
        // threadgroup and start at a multiple of the SIMD width.
        assert!(
            group_width.is_multiple_of(simd_width),
            "group width {group_width} is not a multiple of the SIMD width {simd_width}"
        );
        Ok(Self {
            read,
            copy,
            copy_blocked,
            scatter,
            scatter_staged,
            group_width,
            simd_width,
        })
    }

    /// Threads per SIMD-group of the read kernel.
    pub fn simd_width(&self) -> usize {
        self.simd_width
    }

    /// Words of `u64` the read kernel writes for `count` keys.
    pub fn read_out_len(&self, count: usize) -> usize {
        read_threads(count).div_ceil(self.simd_width)
    }

    /// Encodes the read bound over the first `count` keys of `keys`,
    /// writing [`read_expected`] to `out`.
    ///
    /// # Panics
    ///
    /// If `count` is zero or above [`MAX_COUNT`], a buffer is too short,
    /// or the command buffer does not retain the objects it uses.
    pub fn encode_read(
        &self,
        command_buffer: &CommandBuffer,
        keys: &Buffer,
        count: usize,
        out: &Buffer,
    ) {
        check_count(count);
        assert!(keys_in(keys) >= count, "key buffer too short");
        assert!(
            keys_in(out) >= self.read_out_len(count),
            "output buffer too short"
        );
        let threads = read_threads(count);
        let params = BoundParams {
            count: to_u32(count),
            block_size: 1,
            pattern: 0,
            threads: to_u32(threads),
        };
        let encoder = compute_encoder(command_buffer);
        encoder.setComputePipelineState(&self.read);
        set_buffer(&encoder, keys, 0);
        set_buffer(&encoder, out, 1);
        set_bytes(&encoder, &params, 2);
        self.dispatch(&encoder, threads);
        encoder.endEncoding();
    }

    /// Encodes the copy bound: key `i` of `src` to `dst[i]`, one thread
    /// per key.
    ///
    /// # Panics
    ///
    /// As [`encode_read`](Self::encode_read) panics.
    pub fn encode_copy(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
    ) {
        self.encode_keys(command_buffer, &self.copy, src, dst, count, 1, 0, count);
    }

    /// Encodes the copy bound with the sort's threads: one thread per
    /// block of `block_size` keys, copying them in order.
    ///
    /// # Panics
    ///
    /// As [`encode_read`](Self::encode_read) panics, or if `block_size`
    /// is zero.
    pub fn encode_copy_blocked(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        block_size: usize,
    ) {
        assert!(block_size > 0, "block size zero");
        let blocks = count.div_ceil(block_size);
        self.encode_keys(
            command_buffer,
            &self.copy_blocked,
            src,
            dst,
            count,
            block_size,
            0,
            blocks,
        );
    }

    /// Encodes the scatter bound: key `i` of `src` to
    /// `dst[destination(i, count, block_size, pattern)]`.
    ///
    /// # Panics
    ///
    /// As [`encode_read`](Self::encode_read) panics, or if `block_size`
    /// is not a power of two.
    pub fn encode_scatter(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        block_size: usize,
        pattern: Pattern,
    ) {
        assert!(
            block_size.is_power_of_two(),
            "block size not a power of two"
        );
        self.encode_keys(
            command_buffer,
            &self.scatter,
            src,
            dst,
            count,
            block_size,
            pattern.code(),
            count,
        );
    }

    /// Encodes the staged scatter bound: key `i` of `src` to
    /// `dst[staged_destination(i, count, block_size)]`, one thread per key.
    ///
    /// # Panics
    ///
    /// As [`encode_read`](Self::encode_read) panics, or if `block_size`
    /// is not a positive multiple of [`STREAMS`].
    pub fn encode_scatter_staged(
        &self,
        command_buffer: &CommandBuffer,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        block_size: usize,
    ) {
        assert!(
            block_size > 0 && block_size.is_multiple_of(STREAMS),
            "block size not a positive multiple of {STREAMS}"
        );
        self.encode_keys(
            command_buffer,
            &self.scatter_staged,
            src,
            dst,
            count,
            block_size,
            0,
            count,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_keys(
        &self,
        command_buffer: &CommandBuffer,
        pipeline: &Pipeline,
        src: &Buffer,
        dst: &Buffer,
        count: usize,
        block_size: usize,
        pattern: u32,
        threads: usize,
    ) {
        check_count(count);
        assert!(keys_in(src) >= count, "source too short");
        assert!(keys_in(dst) >= count, "destination too short");
        let params = BoundParams {
            count: to_u32(count),
            block_size: u32::try_from(block_size).expect("block size fits in 32 bits"),
            pattern,
            threads: to_u32(threads),
        };
        let encoder = compute_encoder(command_buffer);
        encoder.setComputePipelineState(pipeline);
        set_buffer(&encoder, src, 0);
        set_buffer(&encoder, dst, 1);
        set_bytes(&encoder, &params, 2);
        self.dispatch(&encoder, threads);
        encoder.endEncoding();
    }

    fn dispatch(&self, encoder: &Encoder, threads: usize) {
        encoder.dispatchThreadgroups_threadsPerThreadgroup(
            MTLSize {
                width: threads.div_ceil(self.group_width),
                height: 1,
                depth: 1,
            },
            MTLSize {
                width: self.group_width,
                height: 1,
                depth: 1,
            },
        );
    }
}

fn check_count(count: usize) {
    assert!(
        (1..=MAX_COUNT).contains(&count),
        "count {count} is not 1 to {MAX_COUNT}"
    );
}
