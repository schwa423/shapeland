// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`MetalRenderer`]: Spinext's Metal renderer (design/006), and its test
//! seams in [`testing`].
//!
//! The segment and composite kernels run on the GPU ([`crate::kernels`]),
//! and the sort does at the [`Stages::Sort`] selection (`spinext-sort`'s
//! [`MetalSorter`], through `sort_indirect`); rasterize and place, and
//! the sort at [`Stages::Composite`], run on the staged model, whose
//! buffers are copied into Metal buffers (design/006, "Feeding stages
//! from the model during bring-up"). Selections with more stages on the
//! GPU are the later steps'.

use std::collections::BTreeMap;

use objc2::rc::Retained;
use objc2_metal::{MTLBuffer, MTLDevice, MTLResourceOptions};
use spinext_core::layout::{
    COUNT_ERROR, COUNT_TOTAL, Entry, KEY_SORT_LO, MAX_KEY_CAPACITY, RasterHeader, TILE,
};
use spinext_core::{
    Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, SurfaceSize, Target, TileSize,
    validate_prepared_fill, validate_render,
};

use crate::kernels::{
    CompositeBindings, Kernels, composite_params, segment_params, upload, values_of,
};
use crate::metal::{
    Buffer, CommandBuffer, Device, commit_and_wait, read_shared, read_shared_range,
};
use crate::model::place::{self, Damage};
use crate::model::pool::RasterPool;
use crate::model::{rasterize, sort};
use spinext_sort::metal::{Count, IndirectCount, MetalSorter, Path, ResultBuffer, WriteOut};

use self::testing::Stages;

/// The sort path design/006 chose ("The sort"): the ranking scatter with
/// the threadgroup count and the direct write.
const SORT_PATH: Path = Path::Ranking {
    count: Count::Threadgroup,
    write: WriteOut::Direct,
};

/// Keys per block of the sort (design/006, "The sort").
const SORT_BLOCK: usize = 1024;

/// The key capacity of one pass when the sort runs on the GPU, fixed
/// until growth and bands (step s4-8): 2^20 keys, 8 MB in each of `A`
/// and `B`. The multi-app scenes place about 2^16 keys over the whole
/// surface at T = 8 (`spinext/reports/s2-measurements.md`, table 4a), so
/// every test scene fits; a frame with more keys panics.
const SORT_CAPACITY: u32 = 1 << 20;

/// The sort stage on the GPU: the sorter, and its key buffers `A` and
/// `B`, two separate shared buffers of [`SORT_CAPACITY`] keys with
/// default hazard tracking. The count buffer is the render's counts
/// buffer, a third.
struct SortStage {
    sorter: MetalSorter,
    a: Retained<Buffer>,
    b: Retained<Buffer>,
}

impl SortStage {
    /// The sorter on `device` and its buffers.
    ///
    /// # Panics
    ///
    /// If the sorter cannot be created (the renderer has no other path)
    /// or a buffer cannot be allocated.
    fn new(device: &Device) -> Self {
        let sorter = MetalSorter::new(device, SORT_BLOCK, SORT_CAPACITY as usize, SORT_PATH)
            .unwrap_or_else(|e| panic!("internal error: the sorter could not be created: {e}"));
        let key_buffer = || {
            device
                .newBufferWithLength_options(
                    SORT_CAPACITY as usize * size_of::<u64>(),
                    MTLResourceOptions::StorageModeShared,
                )
                .expect("a key buffer")
        };
        Self {
            sorter,
            a: key_buffer(),
            b: key_buffer(),
        }
    }

    /// Writes `keys` into the start of `A`.
    ///
    /// # Panics
    ///
    /// If there are more than [`SORT_CAPACITY`] keys.
    fn load(&self, keys: &[u64]) {
        assert!(
            keys.len() <= SORT_CAPACITY as usize,
            "{} keys exceed the sort's capacity of {SORT_CAPACITY}",
            keys.len()
        );
        let contents = self.a.contents().as_ptr().cast::<u64>();
        // SAFETY: `A` has shared storage holding SORT_CAPACITY keys, every
        // command buffer that used it has completed (each render and stage
        // call waits for its own), and no Rust reference covers it.
        unsafe { core::ptr::copy_nonoverlapping(keys.as_ptr(), contents, keys.len()) };
    }

    /// Encodes the sort of `A`'s first keys on bits [`KEY_SORT_LO`] to 63,
    /// as many as word [`COUNT_TOTAL`] of `counts` holds when the command
    /// buffer runs, and returns the buffer that will hold the result.
    ///
    /// # Panics
    ///
    /// If the sorter refuses its arguments.
    fn encode(&self, command_buffer: &CommandBuffer, counts: &Buffer) -> Retained<Buffer> {
        let count = IndirectCount {
            buffer: counts,
            offset: 4 * COUNT_TOTAL as usize,
            max_count: SORT_CAPACITY as usize,
        };
        let result = self
            .sorter
            .sort_indirect(command_buffer, &self.a, &self.b, count, KEY_SORT_LO)
            .unwrap_or_else(|e| panic!("internal error: the sort was refused: {e}"));
        match result {
            ResultBuffer::A => self.a.clone(),
            ResultBuffer::B => self.b.clone(),
        }
    }
}

/// The raster pool's three arrays in Metal buffers, copied from the
/// model's pool.
struct PoolBuffers {
    entries: Retained<Buffer>,
    row_starts: Retained<Buffer>,
    headers: Retained<Buffer>,
}

/// The Metal renderer: rasterize, place, sort, segment and composite on
/// the system's default Metal device (design/006, "The pipeline, and what
/// stays on the CPU").
///
/// Its pixels and raster values equal `cpu`'s. Validation, damage growth,
/// the frame tables, allocation and readback stay on the CPU; `render`
/// and `rasterize` wait for their command buffers. A command buffer that
/// does not complete, or a kernel that sets the counts buffer's error
/// word, is an internal error and panics, with the error's text in the
/// message.
pub struct MetalRenderer {
    stages: Stages,
    kernels: Kernels,
    /// The sort on the GPU; `None` when the model sorts.
    sort: Option<SortStage>,
    /// The id the next raster gets; ids are never reused.
    next_id: u32,
    /// Each held raster's header index in the pool.
    rasters: BTreeMap<RasterId, u32>,
    /// The raster pool, as the model's stages read it.
    pool: RasterPool,
    /// The pool's Metal copy; `None` when the pool has changed since.
    pool_buffers: Option<PoolBuffers>,
    /// The target buffer and its surface, kept between renders of one
    /// surface size.
    target: Option<(SurfaceSize, Retained<Buffer>)>,
}

impl core::fmt::Debug for MetalRenderer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MetalRenderer")
            .field("stages", &self.stages)
            .field("kernels", &self.kernels)
            .field("rasters", &self.rasters.len())
            .finish_non_exhaustive()
    }
}

impl MetalRenderer {
    /// A renderer on the system's default Metal device holding no
    /// rasters, every stage on the GPU, with the starting key capacity
    /// design/006 gives ("Capacity, overflow and bands"). `None` when
    /// there is no default device.
    pub fn new() -> Option<Self> {
        unimplemented!("s4-9")
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }

    /// The pool's Metal copy, made again if the pool has changed.
    fn pool_buffers(&mut self) -> &PoolBuffers {
        let device = &self.kernels.device;
        let pool = &self.pool;
        self.pool_buffers.get_or_insert_with(|| {
            let view = pool.view();
            PoolBuffers {
                entries: upload(device, view.entries),
                row_starts: upload(device, view.row_starts),
                headers: upload(device, view.headers),
            }
        })
    }

    /// The target buffer for a surface of `size`, made (zeroed) when the
    /// size changes.
    fn target_buffer(&mut self, size: SurfaceSize) -> Retained<Buffer> {
        match &self.target {
            Some((s, buffer)) if *s == size => buffer.clone(),
            _ => {
                let pixels = size.width as usize * size.height as usize;
                let buffer = upload::<u32>(&self.kernels.device, &vec![0; pixels]);
                self.target = Some((size, buffer.clone()));
                buffer
            }
        }
    }

    /// Runs the stages on `frame` at tile size `tile` without checking
    /// it: the model's place, the sort (on the GPU at [`Stages::Sort`],
    /// in the same command buffer, else on the model), then segment and
    /// composite on the GPU into the target buffer; copies the target
    /// buffer's pixels of D_T into `target` and returns the counts
    /// buffer's error word.
    ///
    /// # Panics
    ///
    /// If the command buffer does not complete, or the keys exceed one
    /// pass's capacity ([`SORT_CAPACITY`] with the sort on the GPU; growth
    /// and bands are step s4-8's).
    fn render_stages(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> u32 {
        let size = frame.size;
        let damage = Damage::of(&frame.damage, tile, size);
        if damage.tiles.is_empty() {
            return 0;
        }
        let rasters = &self.rasters;
        let tables = place::frame_tables(frame, |id| rasters[&id]);
        let view = self.pool.view();
        let items = place::place_items(&tables, view.headers, &damage, tile, size);
        let placed = place::place(&items, &tables, &view, &damage, tile, MAX_KEY_CAPACITY);
        let total = placed.counts[COUNT_TOTAL as usize];
        let capacity = match self.sort {
            Some(_) => SORT_CAPACITY,
            None => MAX_KEY_CAPACITY,
        };
        assert!(
            total <= capacity,
            "{total} keys exceed one pass's capacity of {capacity}; growth and bands are step s4-8's"
        );

        let target_buffer = self.target_buffer(size);
        self.pool_buffers();
        let pool = self.pool_buffers.as_ref().expect("the pool's buffers");
        let k = &self.kernels;
        let device = &k.device;
        let counts = upload(device, &placed.counts);
        let command_buffer = k.command_buffer();
        let keys = match &self.sort {
            Some(s) => {
                s.load(&placed.keys);
                s.encode(&command_buffer, &counts)
            }
            None => upload(device, &sort::sort_keys(&placed.keys)),
        };
        let box_tiles = (damage.width() * damage.height()) as usize;
        let ranges = upload(device, &vec![0u64; box_tiles]);
        // The keys place wrote, all of them since the total is within the
        // capacity.
        let n = placed.keys.len() as u32;
        let seg_params = upload(device, &segment_params(n, &damage));
        let comp_params = upload(
            device,
            &composite_params(tile, size, tables.background, n, &damage),
        );
        let records = upload(device, &placed.records);
        let instances = upload(device, &tables.instances);
        let groups = upload(device, &tables.groups);
        let damaged = upload(device, &damage.tiles);

        k.encode_segment(
            &command_buffer,
            &keys,
            &counts,
            &seg_params,
            &ranges,
            box_tiles,
        );
        k.encode_composite(
            &command_buffer,
            &CompositeBindings {
                keys: &keys,
                ranges: &ranges,
                records: &records,
                entries: &pool.entries,
                headers: &pool.headers,
                instances: &instances,
                groups: &groups,
                damaged: &damaged,
                params: &comp_params,
                counts: &counts,
                target: &target_buffer,
            },
            tile,
            damage.tiles.len(),
        );
        if let Err(e) = commit_and_wait(&command_buffer) {
            panic!("internal error: the render's command buffer did not complete: {e}");
        }

        // SAFETY: both buffers have shared storage and the command buffer
        // that wrote them has completed.
        let (counts, pixels) = unsafe { (read_shared(&counts), read_shared(&target_buffer)) };
        let error = u32::from_le_bytes(
            counts[4 * COUNT_ERROR as usize..4 * COUNT_ERROR as usize + 4]
                .try_into()
                .expect("four bytes"),
        );
        let t = tile.pixels();
        let w = size.width;
        let bytes = target.as_bytes_mut();
        for &word in &damage.tiles {
            let tx = TILE.field("tx").get(word.into()) as u32;
            let ty = TILE.field("ty").get(word.into()) as u32;
            for y in ty * t..((ty + 1) * t).min(size.height) {
                let x0 = tx * t;
                let x1 = ((tx + 1) * t).min(w);
                let (a, b) = (4 * (y * w + x0) as usize, 4 * (y * w + x1) as usize);
                bytes[a..b].copy_from_slice(&pixels[a..b]);
            }
        }
        error
    }
}

impl Renderer for MetalRenderer {
    /// `"metal"`.
    fn name(&self) -> &str {
        "metal"
    }

    /// Validates the fill as `validate_prepared_fill` does, then runs the
    /// rasterize stage (on the model when it is not selected, see
    /// [`testing::Stages`]) and places the raster's entry list, row table
    /// and header in the Metal raster pool.
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let segments = rasterize::segments_of(fill);
        let (buffers, _) = rasterize::rasterize(&segments, rasterize::rule_word(fill.rule));
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        let header = self.pool.add(buffers);
        self.rasters.insert(id, header);
        self.pool_buffers = None;
        Ok(id)
    }

    /// Releases a held raster; its id becomes unknown.
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        let header = self.rasters.remove(&raster).ok_or(Self::unknown(raster))?;
        self.pool.remove(header);
        self.pool_buffers = None;
        Ok(())
    }

    /// The raster value read back from the raster's entry list in the
    /// Metal raster pool.
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let index = *self.rasters.get(&raster).ok_or(Self::unknown(raster))?;
        let pool = self.pool_buffers();
        let header = size_of::<RasterHeader>();
        // SAFETY (each read): the pool's buffers have shared storage and no
        // GPU work writes them, since the kernels only read the pool.
        let h: RasterHeader = values_of(&unsafe {
            read_shared_range(&pool.headers, index as usize * header, header)
        })[0];
        let starts: Vec<u32> = values_of(&unsafe {
            read_shared_range(
                &pool.row_starts,
                4 * h.row_base as usize,
                4 * (h.rows as usize + 1),
            )
        });
        let n = starts[h.rows as usize] as usize;
        let entry = size_of::<Entry>();
        let entries: Vec<Entry> = values_of(&unsafe {
            read_shared_range(&pool.entries, h.entry_base as usize * entry, n * entry)
        });
        let mut value = RasterValue::new();
        for r in 0..h.rows as usize {
            let j = h.j0 + r as i32;
            for e in &entries[starts[r] as usize..starts[r + 1] as usize] {
                value.add(e.i, j, e.cover.into(), e.area.into());
            }
        }
        Ok(value)
    }

    /// Validates as `validate_render` does, then runs place, sort,
    /// segment and composite at tile size `tile` (each on the model when
    /// it is not selected), growing the key capacity or rendering in
    /// bands when a pass overflows, and copies the target buffer's pixels
    /// of D_T into `target`.
    ///
    /// # Panics
    ///
    /// On an internal error: a command buffer that does not complete, or
    /// a set error word.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        let error = self.render_stages(frame, tile, target);
        assert_eq!(error, 0, "internal error: composite set the error word");
        Ok(())
    }
}

/// Test seams: which stages run on the GPU, a forced key capacity, a
/// render that skips frame validation, and each stage run alone on
/// buffers the caller supplies. Not a stable interface; kept after S4 for
/// diagnosing a stage (design/006, "Feeding stages from the model during
/// bring-up").
///
/// Every buffer is in the format of `spinext_core::layout`, and every
/// stage function takes the arguments of the model's function for that
/// stage (in [`crate::model`]) and returns what it returns, so a test
/// compares the two directly.
pub mod testing {
    use std::collections::BTreeMap;

    use spinext_core::layout::{COUNT_TOTAL, PlaceItem, Segment, TileRange};
    use spinext_core::{Frame, Target, TileSize};

    use super::{MetalRenderer, SortStage};
    use crate::kernels::{
        CompositeBindings, Kernels, composite_params, segment_params, upload, values_of,
    };
    use crate::metal::{
        MTLCreateSystemDefaultDevice, commit_and_wait, read_shared, read_shared_range,
    };
    use crate::model::composite::CompositeInputs;
    use crate::model::place::{Damage, FrameTables, Placed};
    use crate::model::pool::{PoolView, RasterPool};
    use crate::model::rasterize::RasterBuffers;

    /// Which stages run on the GPU: a suffix of the pipeline (design/006,
    /// "Feeding stages from the model during bring-up"). For the stages
    /// not selected the staged model writes their output into the same
    /// Metal buffers the GPU stages read.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Stages {
        /// Segment and composite (step s4-6).
        Composite,
        /// Sort, segment and composite (step s4-7).
        Sort,
        /// Place, sort, segment and composite (step s4-8).
        Place,
        /// Every stage, rasterize included (step s4-9): the default.
        All,
    }

    /// A forced key capacity, so that the grow and band paths run on
    /// ordinary scenes (design/006, "Capacity, overflow and bands").
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Capacity {
        /// The capacity of the next pass, in keys, at least 1.
        pub start: u32,
        /// The most it grows to, in place of 2^21, at least `start`. A
        /// frame whose keys exceed it renders in bands. Every tile of
        /// every frame rendered must have at most `max` keys, since a
        /// band holds at least one tile.
        pub max: u32,
    }

    /// What the capacity did over every render since the renderer was
    /// made or its capacity forced.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PassLog {
        /// Render passes run: one per band, plus one per pass that
        /// overflowed.
        pub passes: u32,
        /// Passes that overflowed and made the capacity grow.
        pub grows: u32,
        /// Renders drawn in more than one band.
        pub banded_renders: u32,
    }

    /// Every output buffer of the rasterize stage for one fill.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct RasterizeOutput {
        /// The piece buffer after emit, as `PIECE_KEY` words: the model's
        /// `rasterize::emit_pieces`.
        pub pieces: Vec<u64>,
        /// The pieces after the piece sort: `rasterize::sort_pieces`.
        pub sorted_pieces: Vec<u64>,
        /// The entry list, row table and header after reduce, with
        /// `entry_base` and `row_base` 0: `rasterize::reduce`.
        pub raster: RasterBuffers,
    }

    impl MetalRenderer {
        /// [`MetalRenderer::new`] with only `stages` on the GPU. `None`
        /// when there is no default device.
        ///
        /// # Panics
        ///
        /// For a selection whose stages are not built yet, `Place` (step
        /// s4-8) and `All` (s4-9), and if the sorter cannot be created.
        pub fn with_stages(stages: Stages) -> Option<Self> {
            let gpu_sort = match stages {
                Stages::Composite => false,
                Stages::Sort => true,
                Stages::Place => unimplemented!("s4-8"),
                Stages::All => unimplemented!("s4-9"),
            };
            let device = MTLCreateSystemDefaultDevice()?;
            Some(Self {
                stages,
                sort: gpu_sort.then(|| SortStage::new(&device)),
                kernels: Kernels::new(device),
                next_id: 0,
                rasters: BTreeMap::new(),
                pool: RasterPool::default(),
                pool_buffers: None,
                target: None,
            })
        }

        /// Forces the key capacity: the next pass holds `capacity.start`
        /// keys, an overflow doubles it up to `capacity.max`, and a frame
        /// that needs more renders in bands. Resets [`Self::pass_log`].
        pub fn force_capacity(&mut self, _capacity: Capacity) {
            unimplemented!("s4-8")
        }

        /// What the key capacity did since the renderer was made or its
        /// capacity last forced.
        pub fn pass_log(&self) -> PassLog {
            unimplemented!("s4-8")
        }

        /// Renders as `render` does but without `validate_render`, for
        /// frames built past validation (a chain of groups deeper than R7
        /// allows), and without panicking on the error word: returns the
        /// counts buffer's error word, non-zero when a kernel stopped on
        /// an internal error such as a push beyond `MAX_LEVELS` levels.
        /// Writes only pixels of D_T into `target`, whose values are
        /// unspecified when the error word is set; writes no byte outside
        /// the target buffer. Every raster the frame names must be held.
        pub fn render_unchecked(
            &mut self,
            frame: &Frame,
            tile: TileSize,
            target: &mut Target,
        ) -> u32 {
            self.render_stages(frame, tile, target)
        }

        /// The rasterize stage alone on the GPU: count, scan and emit the
        /// pieces of `segments`, sort them and reduce them under fill
        /// rule `rule` (`RULE_NON_ZERO` or `RULE_EVEN_ODD`). Holds no
        /// raster afterwards.
        pub fn run_rasterize(&mut self, _segments: &[Segment], _rule: u32) -> RasterizeOutput {
            unimplemented!("s4-9")
        }

        /// The place stage alone on the GPU, as the model's
        /// `place::place`: from the place items, frame tables, a raster
        /// pool and the damage, the keys and records written below
        /// `capacity` (the first min(total, capacity) of each) and the
        /// counts buffer (true total, error word 0, per-tile-row counts).
        pub fn run_place(
            &mut self,
            _items: &[PlaceItem],
            _tables: &FrameTables,
            _pool: &PoolView<'_>,
            _damage: &Damage,
            _tile: TileSize,
            _capacity: u32,
        ) -> Placed {
            unimplemented!("s4-8")
        }

        /// The sort stage alone on the GPU, as the model's
        /// `sort::sort_keys`: `keys` sorted stably on bits `KEY_SORT_LO`
        /// to 63 by `sort_indirect`, the count read on the GPU.
        ///
        /// # Panics
        ///
        /// At a selection without the sort on the GPU, or for more keys
        /// than the sort's capacity.
        pub fn run_sort(&mut self, keys: &[u64]) -> Vec<u64> {
            let k = &self.kernels;
            let s = self
                .sort
                .as_ref()
                .expect("run_sort needs a selection with the sort on the GPU");
            s.load(keys);
            let mut counts = [0u32; 2];
            counts[COUNT_TOTAL as usize] = keys.len() as u32;
            let counts = upload(&k.device, &counts);
            let command_buffer = k.command_buffer();
            let result = s.encode(&command_buffer, &counts);
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: the sort's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and its command buffer has completed.
            let bytes = unsafe { read_shared_range(&result, 0, size_of_val(keys)) };
            values_of(&bytes)
        }

        /// The segment kernel alone on the GPU, as the model's
        /// `sort::segment`: one range per tile of D_T's box, every range
        /// (0, 0) when `total` exceeds the keys given (an overflowed
        /// pass).
        pub fn run_segment(
            &mut self,
            sorted: &[u64],
            damage: &Damage,
            total: u32,
        ) -> Vec<TileRange> {
            let tiles = (damage.width() * damage.height()) as usize;
            if tiles == 0 {
                return Vec::new();
            }
            let k = &self.kernels;
            let device = &k.device;
            let keys = upload(device, sorted);
            let mut counts = [0u32; 2];
            counts[COUNT_TOTAL as usize] = total;
            let counts = upload(device, &counts);
            let params = upload(device, &segment_params(sorted.len() as u32, damage));
            let ranges = upload(device, &vec![u64::MAX; tiles]);
            let command_buffer = k.command_buffer();
            k.encode_segment(&command_buffer, &keys, &counts, &params, &ranges, tiles);
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: segment's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and its command buffer has completed.
            let bytes = unsafe { read_shared(&ranges) };
            let mut ranges: Vec<TileRange> = values_of(&bytes);
            ranges.truncate(tiles);
            ranges
        }

        /// The composite kernel alone on the GPU, as the model's
        /// `composite::composite` at `Rgba8`: `target` (W × H `RGBA8`
        /// words) is uploaded, composite writes the pixels of every
        /// damaged tile and no other, and the target buffer is read back
        /// into `target`; `counts` likewise, composite setting its error
        /// word on a push beyond `MAX_LEVELS`. Writes nothing when the
        /// count buffer's total exceeds the sorted keys given.
        pub fn run_composite(
            &mut self,
            inputs: &CompositeInputs<'_>,
            target: &mut [u32],
            counts: &mut [u32],
        ) {
            let damage = inputs.damage;
            if damage.tiles.is_empty() {
                return;
            }
            let k = &self.kernels;
            let device = &k.device;
            let keys = upload(device, inputs.sorted_keys);
            let ranges = upload(device, inputs.tile_ranges);
            let records = upload(device, inputs.records);
            let entries = upload(device, inputs.pool.entries);
            let headers = upload(device, inputs.pool.headers);
            let instances = upload(device, inputs.instances);
            let groups = upload(device, inputs.groups);
            let damaged = upload(device, &damage.tiles);
            let params = upload(
                device,
                &composite_params(
                    inputs.tile,
                    inputs.size,
                    inputs.background,
                    inputs.sorted_keys.len() as u32,
                    damage,
                ),
            );
            let counts_buffer = upload(device, counts);
            let target_buffer = upload(device, target);
            let command_buffer = k.command_buffer();
            k.encode_composite(
                &command_buffer,
                &CompositeBindings {
                    keys: &keys,
                    ranges: &ranges,
                    records: &records,
                    entries: &entries,
                    headers: &headers,
                    instances: &instances,
                    groups: &groups,
                    damaged: &damaged,
                    params: &params,
                    counts: &counts_buffer,
                    target: &target_buffer,
                },
                inputs.tile,
                damage.tiles.len(),
            );
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("internal error: composite's command buffer did not complete: {e}");
            }
            // SAFETY: shared storage, and their command buffer has completed.
            let (c, t) = unsafe { (read_shared(&counts_buffer), read_shared(&target_buffer)) };
            let c: Vec<u32> = values_of(&c);
            let t: Vec<u32> = values_of(&t);
            counts.copy_from_slice(&c[..counts.len()]);
            target.copy_from_slice(&t[..target.len()]);
        }
    }
}
