// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place kernels (`place.metal`, design/006 "Stage 3") and the
//! segment and composite kernels (`composite.metal`, "Stage 1"): their
//! pipelines, their parameter words, and the buffers they bind, in the
//! formats of `spinext_core::layout`. The rasterize kernels' pipelines
//! are made here too; their Rust is in [`crate::raster`].

use objc2::rc::Retained;
use objc2_metal::{MTLCommandEncoder, MTLCommandQueue, MTLComputePipelineState, MTLDevice};
use spinext_core::layout::{
    BatchFill, BatchItem, Entry, FrameKey, GroupRow, InstanceRow, KEY, PlaceItem, PoolState,
    RasterHeader, Segment, TileRange, record_words,
};
use spinext_core::{SurfaceSize, TileSize};

use crate::metal::{
    Buffer, CommandBuffer, Device, Pipeline, compile, compute_encoder, dispatch, dispatch_at,
    dispatch_in, pipeline,
};
use crate::model::place::Damage;
use crate::msl::{
    self, BatchParams, CompactParams, CompactRow, CompositeParams, IntoPool, LinkParams, NO_STATS,
    PLACE_SCAN_BLOCK, PLACE_THREADS, PlaceParams, RasterParams, ScanParams, SegmentParams,
};
use crate::raster::RasterPipelines;
use crate::renderer::testing::LevelType;

/// The segment and composite kernels' source, after the generated header:
/// the plain form of composite with its image blocks in it.
pub const COMPOSITE_SOURCE: &str = include_str!("composite.metal");

/// The functions and kernels of images, one image block.
const IMAGES_SOURCE: &str = include_str!("images.metal");

/// The macro that selects the composite kernel's level type `level`:
/// nothing for the exact mode.
fn level_macro(level: LevelType) -> &'static str {
    match level {
        LevelType::Exact => "",
        LevelType::Int16 => "#define SPINEXT_LEVEL_INT16 1\n",
        LevelType::Float16 => "#define SPINEXT_LEVEL_FLOAT16 1\n",
    }
}

/// The segment and composite kernels' source with the composite kernel's
/// level type `level`: [`COMPOSITE_SOURCE`] without its image blocks,
/// after the macro that selects the variant.
pub fn composite_source(level: LevelType) -> String {
    let mut source = level_macro(level).to_owned();
    source.push_str(&msl::without_images(COMPOSITE_SOURCE));
    source
}

/// The source of composite's image form and of the upload and the growth
/// copy: [`composite_source`] with the image blocks in it, so that a text
/// outside them is one text for both forms (design/024, section 5).
fn image_source(level: LevelType) -> String {
    let mut source = level_macro(level).to_owned();
    source.push_str(&msl::image_declarations());
    source.push_str(IMAGES_SOURCE);
    source.push_str(COMPOSITE_SOURCE);
    source
}

/// The place kernels' source, after the generated header and the block
/// scan ([`msl::with_scan()`]).
pub const PLACE_SOURCE: &str = include_str!("place.metal");

/// The word of [`SegmentParams`] holding the keys given.
pub const SEGMENT_KEYS_WORD: u32 = (core::mem::offset_of!(SegmentParams, keys) / 4) as u32;

/// The word of [`CompositeParams`] holding the keys given.
pub const COMPOSITE_KEYS_WORD: u32 = (core::mem::offset_of!(CompositeParams, keys) / 4) as u32;

/// Threads per threadgroup the composite kernel must run: T² at the
/// largest tile size.
fn composite_threads() -> usize {
    let max_tile = TileSize::ALL.iter().map(|t| t.pixels()).max().unwrap_or(16) as usize;
    max_tile * max_tile
}

/// Threads per threadgroup of the segment kernel.
const SEGMENT_THREADS: usize = 64;

/// The opaque skip's settings for one pass (design/007, "The opaque skip
/// (R41)").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skip {
    /// Whether place marks solid records and segment moves range starts.
    pub on: bool,
    /// The counts buffer's word that place adds the keys it marks solid
    /// to, and the word after it that segment adds the keys it skips to;
    /// [`NO_STATS`] for none.
    pub stats: u32,
}

impl Skip {
    /// No skip: place and segment as without it.
    pub const OFF: Self = Self {
        on: false,
        stats: NO_STATS,
    };
}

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
unsafe impl Plain for u8 {}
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
// SAFETY: as for `Entry`.
unsafe impl Plain for PlaceItem {}
// SAFETY: as for `Entry`.
unsafe impl Plain for Segment {}
// SAFETY: as for `Entry`.
unsafe impl Plain for BatchFill {}
// SAFETY: as for `Entry`.
unsafe impl Plain for PoolState {}
// SAFETY: as for `Entry`.
unsafe impl Plain for BatchItem {}
// SAFETY: each is `#[repr(C)]` with only `u32` fields (`msl`, whose
// layout table and tests require contiguous words).
unsafe impl Plain for PlaceParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for SegmentParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for CompositeParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for BatchParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for RasterParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for ScanParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for CompactRow {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for CompactParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for IntoPool {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for LinkParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::ImageRow {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::PaintRow {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::ImageHead {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::UploadWord {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::UploadParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::CopyRow {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::CopyParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::FlatTransformParams {}
// SAFETY: as for `PlaceParams`.
unsafe impl Plain for crate::msl::FlatExpandParams {}
// SAFETY: `#[repr(C)]`, eight `u32` fields (32 bytes) then six `i64`
// fields, which start at byte 32, a multiple of their alignment: 80 bytes
// with no padding (`model_flat.rs` checks the size and offsets); every
// bit pattern is a valid value.
unsafe impl Plain for crate::model::flat::FlatRow {}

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

/// A shared buffer holding `values`, at least one value and 16 bytes
/// long (zeros after `values`) so that an empty table can still be bound.
pub fn upload<T: Plain>(device: &Device, values: &[T]) -> Retained<Buffer> {
    let bytes = bytes_of(values);
    let least = size_of::<T>().max(16);
    if bytes.len() >= least {
        crate::metal::shared_buffer(device, bytes)
    } else {
        let mut padded = bytes.to_vec();
        padded.resize(least, 0);
        crate::metal::shared_buffer(device, &padded)
    }
}

/// Where a pass's keys hold their fields, as the place, segment and
/// composite kernels take them: place packs the tile (counted from the
/// origin), the instance index and the slot at these shifts, segment
/// reads the tile from bit `tile_lo` up, composite reads the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyShifts {
    /// The shift of `ty`, at most 63.
    pub ty: u32,
    /// The shift of `tx`, at most 63.
    pub tx: u32,
    /// The shift of `k`, at most 63.
    pub k: u32,
    /// The shift of `slot`, at most 63.
    pub slot: u32,
    /// 1 when the key has a slot bit, else 0.
    pub slot_bits: u32,
    /// The width of `tx`.
    pub column_bits: u32,
    /// The width of `k`.
    pub instance_bits: u32,
    /// The lowest bit of the tile: 64 when the key has no tile bits.
    pub tile_lo: u32,
    /// The tile the key's `tx` and `ty` count from.
    pub origin_tx: u32,
    /// As `origin_tx`, for `ty`.
    pub origin_ty: u32,
}

impl KeyShifts {
    /// The shifts of `key` for a pass over `damage`, whose box's top-left
    /// tile is the origin. A field of width 0 holds 0, so its shift is
    /// clamped to 63.
    pub fn packed(key: FrameKey, damage: &Damage) -> Self {
        let slot = key.lo();
        let k = slot + key.slot_bits();
        let tx = k + key.instance_bits();
        let ty = tx + key.column_bits();
        Self {
            ty: ty.min(63),
            tx: tx.min(63),
            k: k.min(63),
            slot: slot.min(63),
            slot_bits: key.slot_bits(),
            column_bits: key.column_bits(),
            instance_bits: key.instance_bits(),
            tile_lo: key.tile_lo(),
            origin_tx: damage.tx0,
            origin_ty: damage.ty0,
        }
    }

    /// The shifts of design/006's [`KEY`], whose tile counts from tile
    /// (0, 0): the stage hooks of that layout.
    pub fn key() -> Self {
        Self {
            ty: KEY.field("ty").shift,
            tx: KEY.field("tx").shift,
            k: KEY.field("k").shift,
            slot: KEY.field("slot").shift,
            slot_bits: KEY.field("slot").width,
            column_bits: KEY.field("tx").width,
            instance_bits: KEY.field("k").width,
            tile_lo: KEY.field("tx").shift,
            origin_tx: 0,
            origin_ty: 0,
        }
    }
}

/// The segment kernel's parameters: the sorted keys given, D_T's box,
/// where a key holds its tile, and the opaque skip's settings.
pub fn segment_params(
    keys: u32,
    damage: &Damage,
    shifts: &KeyShifts,
    tile: TileSize,
    skip: Skip,
) -> SegmentParams {
    SegmentParams {
        keys,
        tx0: damage.tx0,
        ty0: damage.ty0,
        width: damage.width(),
        height: damage.height(),
        tile_lo: shifts.tile_lo,
        column_bits: shifts.column_bits,
        origin_tx: shifts.origin_tx,
        origin_ty: shifts.origin_ty,
        tile: tile.pixels(),
        k_shift: shifts.k,
        instance_bits: shifts.instance_bits,
        skip: u32::from(skip.on),
        stats: skip.stats,
    }
}

/// The composite kernel's parameters.
pub fn composite_params(
    tile: TileSize,
    size: SurfaceSize,
    background: u32,
    keys: u32,
    damage: &Damage,
    shifts: &KeyShifts,
) -> CompositeParams {
    CompositeParams {
        tile: tile.pixels(),
        width: size.width,
        height: size.height,
        background,
        keys,
        tx0: damage.tx0,
        ty0: damage.ty0,
        box_width: damage.width(),
        slot_shift: shifts.slot,
        slot_bits: shifts.slot_bits,
    }
}

/// The place kernels' parameters: the candidates, the items, the
/// capacity, T, D_T's box, the scan's blocks, the key's shifts and
/// origin, the surface's size and the opaque skip's settings.
pub fn place_params(
    items: &[PlaceItem],
    capacity: u32,
    tile: TileSize,
    size: SurfaceSize,
    damage: &Damage,
    shifts: &KeyShifts,
    skip: Skip,
) -> PlaceParams {
    let candidates = candidates(items);
    PlaceParams {
        candidates,
        items: items.len() as u32,
        capacity,
        tile: tile.pixels(),
        tx0: damage.tx0,
        ty0: damage.ty0,
        box_width: damage.width(),
        blocks: (candidates as usize).div_ceil(PLACE_SCAN_BLOCK) as u32,
        ty_shift: shifts.ty,
        tx_shift: shifts.tx,
        k_shift: shifts.k,
        slot_shift: shifts.slot,
        slot_bits: shifts.slot_bits,
        key_tx0: shifts.origin_tx,
        key_ty0: shifts.origin_ty,
        width: size.width,
        height: size.height,
        skip: u32::from(skip.on),
        stats: skip.stats,
        reserved0: 0,
    }
}

/// The (item, tile) candidates of `items`: the last item's prefix plus
/// its tile count.
pub fn candidates(items: &[PlaceItem]) -> u32 {
    items
        .last()
        .map_or(0, |i| i.prefix + (i.tx1 - i.tx0) * (i.ty1 - i.ty0))
}

/// The bytes of the records of `capacity` keys at tile size `tile`.
pub fn record_bytes(capacity: u32, tile: TileSize) -> usize {
    capacity as usize * record_words(tile.pixels()) as usize * 4
}

/// The buffers the place kernels bind.
pub struct PlaceBindings<'a> {
    /// The place items.
    pub items: &'a Buffer,
    /// The instance table.
    pub instances: &'a Buffer,
    /// The group table.
    pub groups: &'a Buffer,
    /// The raster headers.
    pub headers: &'a Buffer,
    /// The raster pool's entries.
    pub entries: &'a Buffer,
    /// The raster pool's row starts.
    pub row_starts: &'a Buffer,
    /// The damage bitmask.
    pub bitmask: &'a Buffer,
    /// [`place_params`].
    pub params: &'a Buffer,
    /// Scratch: one word per candidate.
    pub flags: &'a Buffer,
    /// Scratch: one word per candidate.
    pub positions: &'a Buffer,
    /// Scratch: one word per scan block.
    pub sums: &'a Buffer,
    /// The counts buffer, zeroed: the total, the error word and the
    /// tile rows' counts.
    pub counts: &'a Buffer,
    /// The keys, at least the capacity.
    pub keys: &'a Buffer,
    /// The records, at least [`record_bytes`] of the capacity.
    pub records: &'a Buffer,
}

/// The buffers of the kernel that writes the keys given into the segment
/// and composite parameters, from the counts buffer place wrote.
pub struct Given<'a> {
    /// [`given_words`].
    pub words: &'a Buffer,
    /// [`segment_params`], its keys-given word rewritten.
    pub segment_params: &'a Buffer,
    /// [`composite_params`], its keys-given word rewritten.
    pub composite_params: &'a Buffer,
}

/// The `place_given` kernel's words: the capacity and the keys-given
/// words of the segment and composite parameters.
pub fn given_words(capacity: u32) -> [u32; 3] {
    [capacity, SEGMENT_KEYS_WORD, COMPOSITE_KEYS_WORD]
}

/// The bytes of each scratch buffer place needs for `candidates`
/// candidates: flags, positions and the scan blocks' sums.
pub fn scratch_bytes(candidates: u32) -> [usize; 3] {
    let n = (candidates as usize).max(1);
    [4 * n, 4 * n, 4 * n.div_ceil(PLACE_SCAN_BLOCK)]
}

/// The scratch buffers place needs for `candidates` candidates: flags,
/// positions and the scan blocks' sums, in private storage.
pub fn place_scratch(device: &Device, candidates: u32) -> [Retained<Buffer>; 3] {
    scratch_bytes(candidates).map(|bytes| crate::metal::private_buffer(device, bytes))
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
    /// The buffer the pixels are written to, W × H `RGBA8` words from byte
    /// `target_offset`.
    pub target: &'a Buffer,
    /// See `target`: 0, or a colour image's first byte in the image pool.
    pub target_offset: usize,
    /// What the image form binds besides; `None` for the plain form.
    pub images: Option<ImageBindings<'a>>,
}

/// The buffers only composite's image form binds, after the plain form's.
#[derive(Clone, Copy, Debug)]
pub struct ImageBindings<'a> {
    /// The rows: an `ImageHead`, the image rows, the paint rows, at least
    /// one of each.
    pub rows: &'a Buffer,
    /// The image pool.
    pub pool: &'a Buffer,
}

/// The pipeline of kernel `name` in `library`.
///
/// # Panics
///
/// If it cannot be made, cannot run `threads` threads per threadgroup, or
/// needs more than 16 KB of threadgroup memory.
pub(crate) fn make_pipeline(
    device: &Device,
    library: &crate::metal::Library,
    name: &str,
    threads: usize,
) -> Retained<Pipeline> {
    let p = pipeline(device, library, name).unwrap_or_else(|e| panic!("{name}: {e}"));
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
}

/// The place stage's pipelines.
struct PlacePipelines {
    count: Retained<Pipeline>,
    reduce: Retained<Pipeline>,
    scan_sums: Retained<Pipeline>,
    scan_blocks: Retained<Pipeline>,
    write: Retained<Pipeline>,
    given: Retained<Pipeline>,
}

/// The device, a queue and the pipelines.
pub struct Kernels {
    /// The device.
    pub device: Retained<Device>,
    queue: Retained<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>>,
    segment: Retained<Pipeline>,
    composite: Retained<Pipeline>,
    /// Composite's image form.
    composite_images: Retained<Pipeline>,
    /// The upload of staged words into the image pool.
    pub(crate) image_upload: Retained<Pipeline>,
    /// The copy of a grown image pool's live ranges.
    pub(crate) image_copy: Retained<Pipeline>,
    place: PlacePipelines,
    /// The rasterize stage's pipelines.
    pub(crate) raster: RasterPipelines,
    /// design/017's flat stage's pipelines (`flat.metal`).
    pub(crate) flat: crate::flat::FlatPipelines,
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
        let library = compile(&device, &composite_source(LevelType::Exact))
            .unwrap_or_else(|e| panic!("composite.metal: {e}"));
        let image_library = compile(&device, &image_source(LevelType::Exact))
            .unwrap_or_else(|e| panic!("images.metal: {e}"));
        let place_library = compile(&device, &msl::with_scan("PLACE_THREADS", PLACE_SOURCE))
            .unwrap_or_else(|e| panic!("place.metal: {e}"));
        let make_in = |library: &crate::metal::Library, name: &str, threads: usize| {
            make_pipeline(&device, library, name, threads)
        };
        let make = |name: &str, threads: usize| make_in(&library, name, threads);
        let make_place = |name: &str| make_in(&place_library, name, PLACE_THREADS);
        let place = PlacePipelines {
            count: make_place("place_count"),
            reduce: make_place("place_reduce"),
            scan_sums: make_place("place_scan_sums"),
            scan_blocks: make_place("place_scan_blocks"),
            write: make_place("place_write"),
            given: make_in(&place_library, "place_given", 1),
        };
        let segment = make("segment", SEGMENT_THREADS);
        let composite = make("composite", composite_threads());
        let make_image = |name: &str| make_in(&image_library, name, composite_threads());
        let composite_images = make_image("composite");
        let image_upload = make_image("image_upload");
        let image_copy = make_image("image_copy");
        let raster = RasterPipelines::new(&device);
        let flat = crate::flat::FlatPipelines::new(&device);
        let queue = device.newCommandQueue().expect("a command queue");
        Self {
            device,
            queue,
            segment,
            composite,
            composite_images,
            image_upload,
            image_copy,
            place,
            raster,
            flat,
        }
    }

    /// Replaces both forms of the composite pipeline with ones compiled with
    /// level type `level` ([`composite_source`]); the exact mode's are those
    /// [`Self::new`] makes.
    ///
    /// # Panics
    ///
    /// As [`Self::new`] does, for the composite kernel.
    pub(crate) fn set_composite_level(&mut self, level: LevelType) {
        let make = |source: &str| {
            let library = compile(&self.device, source)
                .unwrap_or_else(|e| panic!("composite.metal ({level:?}): {e}"));
            make_pipeline(&self.device, &library, "composite", composite_threads())
        };
        let forms = [composite_source(level), image_source(level)].map(|s| make(&s));
        [self.composite, self.composite_images] = forms;
    }

    /// A weak reference to the queue, which is freed once nothing holds
    /// it: the renderer's tests check that it is.
    pub fn queue_weak(
        &self,
    ) -> objc2::rc::Weak<objc2::runtime::ProtocolObject<dyn MTLCommandQueue>> {
        objc2::rc::Weak::from_retained(&self.queue)
    }

    /// A new command buffer on the queue, which retains the buffers its
    /// commands use: `spinext-sort`'s sorter refuses a command buffer
    /// with unretained references. Metal returns it autoreleased and it
    /// holds the queue; the autorelease is drained here, so that it
    /// lives only as long as the returned reference whether or not the
    /// caller drains a pool (as `metal::compute_encoder` does).
    pub fn command_buffer(&self) -> Retained<CommandBuffer> {
        objc2::rc::autoreleasepool(|_| self.queue.commandBuffer().expect("a command buffer"))
    }

    /// Encodes the place stage for `candidates` candidates in one compute
    /// pass: count, the scan's three dispatches (reduce, scan of the
    /// sums, scan within blocks) and write, each seeing the writes of the
    /// one before it; then, with `given`, the kernel that writes
    /// min(total, capacity) into the keys-given words of the segment and
    /// composite parameters. With no candidates only `given` is encoded,
    /// which leaves the zeroed counts buffer as it is; with neither,
    /// nothing. Returns the compute passes encoded (0 or 1).
    pub fn encode_place(
        &self,
        command_buffer: &CommandBuffer,
        b: &PlaceBindings<'_>,
        candidates: u32,
        given: Option<&Given<'_>>,
    ) -> u32 {
        if candidates == 0 && given.is_none() {
            return 0;
        }
        let encoder = compute_encoder(command_buffer);
        let p = &self.place;
        if candidates > 0 {
            let n = candidates as usize;
            let groups = n.div_ceil(PLACE_THREADS);
            let blocks = n.div_ceil(PLACE_SCAN_BLOCK);
            let tables = [
                b.items,
                b.instances,
                b.groups,
                b.headers,
                b.entries,
                b.row_starts,
                b.bitmask,
                b.params,
            ];
            let mut count = tables.to_vec();
            count.push(b.flags);
            dispatch_in(&encoder, &p.count, &count, groups, PLACE_THREADS);
            dispatch_in(
                &encoder,
                &p.reduce,
                &[b.flags, b.params, b.sums],
                blocks,
                PLACE_THREADS,
            );
            dispatch_in(
                &encoder,
                &p.scan_sums,
                &[b.sums, b.params, b.counts],
                1,
                PLACE_THREADS,
            );
            dispatch_in(
                &encoder,
                &p.scan_blocks,
                &[b.flags, b.params, b.sums, b.positions],
                blocks,
                PLACE_THREADS,
            );
            let mut write = tables.to_vec();
            write.extend([b.flags, b.positions, b.counts, b.keys, b.records]);
            dispatch_in(&encoder, &p.write, &write, groups, PLACE_THREADS);
        }
        if let Some(g) = given {
            dispatch_in(
                &encoder,
                &p.given,
                &[b.counts, g.words, g.segment_params, g.composite_params],
                1,
                1,
            );
        }
        encoder.endEncoding();
        1
    }

    /// Encodes the segment kernel: one thread per tile of D_T's box
    /// (`tiles` of them) writes its range into `ranges`, moved by the
    /// opaque skip when its parameters turn it on (reading place's
    /// `records`).
    #[expect(
        clippy::too_many_arguments,
        reason = "one buffer per binding of the segment kernel"
    )]
    pub fn encode_segment(
        &self,
        command_buffer: &CommandBuffer,
        keys: &Buffer,
        counts: &Buffer,
        params: &Buffer,
        ranges: &Buffer,
        records: &Buffer,
        tiles: usize,
    ) {
        dispatch(
            command_buffer,
            &self.segment,
            &[keys, counts, params, ranges, records],
            tiles.div_ceil(SEGMENT_THREADS),
            SEGMENT_THREADS,
        );
    }

    /// Encodes the composite kernel, its image form when `b` has images:
    /// one threadgroup of T² threads per damaged tile (`tiles` of them).
    pub fn encode_composite(
        &self,
        command_buffer: &CommandBuffer,
        b: &CompositeBindings<'_>,
        tile: TileSize,
        tiles: usize,
    ) {
        let t = tile.pixels() as usize;
        let mut buffers = vec![
            (b.keys, 0),
            (b.ranges, 0),
            (b.records, 0),
            (b.entries, 0),
            (b.headers, 0),
            (b.instances, 0),
            (b.groups, 0),
            (b.damaged, 0),
            (b.params, 0),
            (b.counts, 0),
            (b.target, b.target_offset),
        ];
        let pipeline = match b.images {
            None => &self.composite,
            Some(images) => {
                buffers.extend([(images.rows, 0), (images.pool, 0)]);
                &self.composite_images
            }
        };
        dispatch_at(command_buffer, pipeline, &buffers, tiles, t * t);
    }
}
