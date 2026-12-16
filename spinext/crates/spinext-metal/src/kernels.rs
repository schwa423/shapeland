// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The segment and composite kernels (`composite.metal`, design/006
//! "Stage 1"): their pipelines, their parameter words, and the buffers
//! they bind, in the formats of `spinext_core::layout`.

use objc2::rc::Retained;
use objc2_metal::{MTLCommandQueue, MTLComputePipelineState, MTLDevice};
use spinext_core::layout::{Entry, GroupRow, InstanceRow, RasterHeader, TileRange};
use spinext_core::{SurfaceSize, TileSize};

use crate::metal::{Buffer, CommandBuffer, Device, Pipeline, compile, dispatch, pipeline};
use crate::model::place::Damage;

/// The kernels' source, after the generated header.
pub const SOURCE: &str = include_str!("composite.metal");

/// Threads per threadgroup of the segment kernel.
const SEGMENT_THREADS: usize = 64;

/// The most threadgroup memory a kernel may use, so that shader
/// validation (which about doubles it) still fits in 32 KB (design/006,
/// "What runs under validation").
const MAX_THREADGROUP_MEMORY: usize = 16 * 1024;

/// A type whose values are plain little-endian words with no padding, so
/// that a slice of them is its own buffer bytes.
///
/// # Safety
///
/// The type is `#[repr(C)]` (or a primitive integer), every bit pattern
/// is a valid value, and it has no padding.
pub unsafe trait Plain: Copy + Default {}

// SAFETY: primitive integers.
unsafe impl Plain for u32 {}
// SAFETY: primitive integers.
unsafe impl Plain for u64 {}
// SAFETY: each is `#[repr(C)]` with only `u32` and `i32` fields
// (`spinext_core::layout`, whose tests require contiguous words).
unsafe impl Plain for Entry {}
// SAFETY: as for `Entry`.
unsafe impl Plain for RasterHeader {}
// SAFETY: as for `Entry`.
unsafe impl Plain for InstanceRow {}
// SAFETY: as for `Entry`.
unsafe impl Plain for GroupRow {}
// SAFETY: as for `Entry`.
unsafe impl Plain for TileRange {}

/// The bytes of `values`.
pub fn bytes_of<T: Plain>(values: &[T]) -> &[u8] {
    // SAFETY: `T: Plain` has no padding, so every byte of the slice is
    // initialized, and the bytes live as long as `values`.
    unsafe { core::slice::from_raw_parts(values.as_ptr().cast::<u8>(), size_of_val(values)) }
}

/// `bytes` as values of `T`; a trailing partial value is dropped.
pub fn values_of<T: Plain>(bytes: &[u8]) -> Vec<T> {
    let n = bytes.len() / size_of::<T>();
    let mut values = vec![T::default(); n];
    // SAFETY: `values` holds `n · size_of::<T>()` bytes, distinct from
    // `bytes`, which holds at least as many; every bit pattern is a valid
    // `T` (`Plain`).
    unsafe {
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            values.as_mut_ptr().cast::<u8>(),
            n * size_of::<T>(),
        );
    }
    values
}

/// A shared buffer holding `values`, at least 16 bytes long so that an
/// empty table can still be bound.
pub fn upload<T: Plain>(device: &Device, values: &[T]) -> Retained<Buffer> {
    let bytes = bytes_of(values);
    if bytes.len() >= 16 {
        crate::metal::shared_buffer(device, bytes)
    } else {
        let mut padded = bytes.to_vec();
        padded.resize(16, 0);
        crate::metal::shared_buffer(device, &padded)
    }
}

/// The segment kernel's parameters (`SegmentParams` in the source): the
/// sorted keys given, then D_T's box (left and top tile, width and height
/// in tiles).
pub fn segment_params(keys: u32, damage: &Damage) -> [u32; 5] {
    [
        keys,
        damage.tx0,
        damage.ty0,
        damage.width(),
        damage.height(),
    ]
}

/// The composite kernel's parameters (`CompositeParams` in the source).
pub fn composite_params(
    tile: TileSize,
    size: SurfaceSize,
    background: u32,
    keys: u32,
    damage: &Damage,
) -> [u32; 8] {
    [
        tile.pixels(),
        size.width,
        size.height,
        background,
        keys,
        damage.tx0,
        damage.ty0,
        damage.width(),
    ]
}

/// The buffers the composite kernel binds, in its binding order.
pub struct CompositeBindings<'a> {
    /// The sorted keys.
    pub keys: &'a Buffer,
    /// The tile ranges of D_T's box.
    pub ranges: &'a Buffer,
    /// The records.
    pub records: &'a Buffer,
    /// The raster pool's entries.
    pub entries: &'a Buffer,
    /// The raster headers.
    pub headers: &'a Buffer,
    /// The instance table.
    pub instances: &'a Buffer,
    /// The group table.
    pub groups: &'a Buffer,
    /// The damaged tiles, as `TILE` words.
    pub damaged: &'a Buffer,
    /// [`composite_params`].
    pub params: &'a Buffer,
    /// The counts buffer: the total read, the error word written.
    pub counts: &'a Buffer,
    /// The target buffer, W × H `RGBA8` words.
    pub target: &'a Buffer,
}

/// The device, a queue and the two pipelines.
pub struct Kernels {
    /// The device.
    pub device: Retained<Device>,
    queue: Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
    segment: Retained<Pipeline>,
    composite: Retained<Pipeline>,
}

impl core::fmt::Debug for Kernels {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Kernels")
            .field("device", &self.device.name().to_string())
            .finish_non_exhaustive()
    }
}

impl Kernels {
    /// Compiles the kernels on `device`.
    ///
    /// # Panics
    ///
    /// If they do not compile, or a pipeline cannot run T² = 256 threads
    /// per threadgroup or needs more than 16 KB of threadgroup memory:
    /// the renderer targets Apple GPU family 7 and has no fallback.
    pub fn new(device: Retained<Device>) -> Self {
        let library = compile(&device, SOURCE).unwrap_or_else(|e| panic!("composite.metal: {e}"));
        let make = |name: &str, threads: usize| {
            let p = pipeline(&device, &library, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                p.maxTotalThreadsPerThreadgroup() >= threads,
                "{name}: at most {} threads per threadgroup, {threads} needed",
                p.maxTotalThreadsPerThreadgroup()
            );
            assert!(
                p.staticThreadgroupMemoryLength() <= MAX_THREADGROUP_MEMORY,
                "{name}: {} bytes of threadgroup memory",
                p.staticThreadgroupMemoryLength()
            );
            p
        };
        let segment = make("segment", SEGMENT_THREADS);
        let max_tile = TileSize::ALL.iter().map(|t| t.pixels()).max().unwrap_or(16) as usize;
        let composite = make("composite", max_tile * max_tile);
        let queue = device.newCommandQueue().expect("a command queue");
        Self {
            device,
            queue,
            segment,
            composite,
        }
    }

    /// A new command buffer on the queue.
    pub fn command_buffer(&self) -> Retained<CommandBuffer> {
        self.queue.commandBuffer().expect("a command buffer")
    }

    /// The static threadgroup memory of the segment and composite
    /// pipelines, in bytes.
    pub fn threadgroup_memory(&self) -> [usize; 2] {
        [
            self.segment.staticThreadgroupMemoryLength(),
            self.composite.staticThreadgroupMemoryLength(),
        ]
    }

    /// Encodes the segment kernel: one thread per tile of D_T's box
    /// (`tiles` of them) writes its range into `ranges`.
    pub fn encode_segment(
        &self,
        command_buffer: &CommandBuffer,
        keys: &Buffer,
        counts: &Buffer,
        params: &Buffer,
        ranges: &Buffer,
        tiles: usize,
    ) {
        dispatch(
            command_buffer,
            &self.segment,
            &[keys, counts, params, ranges],
            tiles.div_ceil(SEGMENT_THREADS),
            SEGMENT_THREADS,
        );
    }

    /// Encodes the composite kernel: one threadgroup of T² threads per
    /// damaged tile (`tiles` of them).
    pub fn encode_composite(
        &self,
        command_buffer: &CommandBuffer,
        b: &CompositeBindings<'_>,
        tile: TileSize,
        tiles: usize,
    ) {
        let t = tile.pixels() as usize;
        dispatch(
            command_buffer,
            &self.composite,
            &[
                b.keys,
                b.ranges,
                b.records,
                b.entries,
                b.headers,
                b.instances,
                b.groups,
                b.damaged,
                b.params,
                b.counts,
                b.target,
            ],
            tiles,
            t * t,
        );
    }
}
