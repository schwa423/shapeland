// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model (design/006, "Terms"): plain Rust, built on every
//! host, that runs the four stages (rasterize, place, sort, composite,
//! with segment between sort and composite) on the CPU and writes exactly
//! the bytes the kernels must write at every stage boundary, in the
//! formats of `spinext_core::layout`.
//!
//! [`ModelRenderer`] is a complete renderer under SPEC: its pixels and
//! raster values must equal `cpu`'s. Its stage outputs are read through
//! the accessors of [`testing`].
//!
//! `ModelRenderer` is the whole-renderer reference in design/006's form:
//! unpacked keys ([`spinext_core::layout::KEY`] and `PIECE_KEY`), no
//! opaque skip, and bands chosen from key counts. Its own tests compare
//! it with `cpu`. `metal`'s per-frame pipeline (design/007) is not
//! compared with it as a whole; each of its stages is checked against
//! the functions of [`packed`], [`solid`] and [`batch`].

pub mod band;
pub mod batch;
pub mod composite;
pub mod flat;
pub mod image;
pub mod outside;
pub mod packed;
pub mod place;
pub mod pool;
pub mod rasterize;
pub mod solid;
pub mod sort;
pub mod timeline;

use std::collections::BTreeMap;

use spinext_core::layout::{
    COUNT_ERROR, COUNT_ROWS, COUNT_TOTAL, MAX_KEY_CAPACITY, PlaceItem, TILE, TileRange,
};
use spinext_core::{
    Error, Frame, ImageDesc, ImageId, PreparedFill, RasterId, RasterValue, Rect, Renderer, Target,
    TexelRect, TileSize, TimelineValue, validate_frame_with_images, validate_prepared_fill,
    validate_render_with_images,
};

use self::band::Band;
use self::composite::{CompositeInputs, Rgba8};
use self::image::{ImageInputs, ImageRow, ImageTables, Ranges, Uploads};
use self::place::{Damage, FrameTables, Placed};
use self::pool::RasterPool;

/// A held raster: its header index in the pool and its piece count.
#[derive(Clone, Copy, Debug)]
struct Held {
    header: u32,
    pieces: u64,
}

/// Every buffer one render's stages wrote, from the frame tables to the
/// target buffer.
#[derive(Clone, Debug, Default)]
pub struct RenderBuffers {
    /// The frame tables.
    pub tables: FrameTables,
    /// The damaged tiles, bitmask and box.
    pub damage: Damage,
    /// The place items.
    pub items: Vec<PlaceItem>,
    /// Place's keys, records and counts; composite may set the error
    /// word of the counts.
    pub placed: Placed,
    /// The sorted keys.
    pub sorted: Vec<u64>,
    /// The tile ranges.
    pub ranges: Vec<TileRange>,
}

/// The staged model as a [`Renderer`]. `rasterize` runs prepare's
/// output through the rasterize stage and keeps the raster in a raster
/// pool as an entry list; `render` runs place, sort, segment and
/// composite over the damaged tiles and copies the target buffer's
/// pixels of D_T into the caller's target.
#[derive(Debug, Default)]
pub struct ModelRenderer {
    /// The id the next raster gets; ids are never reused.
    next_id: u32,
    rasters: BTreeMap<RasterId, Held>,
    pool: RasterPool,
    /// The last successful render's buffers.
    last: RenderBuffers,
    /// The target buffer, W × H `RGBA8` words, kept between renders of
    /// one surface size.
    target: Vec<u32>,
    /// A forced key capacity of one pass, in place of
    /// [`MAX_KEY_CAPACITY`].
    forced_capacity: Option<u32>,
    images: Images,
}

/// The model's images: `metal`'s image pool, uploads and growth copy, run
/// at once by the functions of [`image`]. A write is staged, and uploaded
/// by the next render that names the image.
#[derive(Debug, Default)]
struct Images {
    /// The id the next image gets; ids are never reused.
    next_id: u32,
    held: BTreeMap<ImageId, (ImageDesc, ImageRow)>,
    /// The image pool.
    pool: Vec<u32>,
    ranges: Ranges,
    uploads: Uploads,
}

/// The value every range of the model's image pool waits for: nothing the
/// model starts is ever unfinished.
const DONE: TimelineValue = TimelineValue::new(0);

impl Images {
    fn desc(&self, image: ImageId) -> Option<ImageDesc> {
        self.held.get(&image).map(|&(desc, _)| desc)
    }

    fn create(&mut self, desc: ImageDesc) -> ImageId {
        let id = ImageId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("image ids exhausted: ids are never reused");
        let mut row = image::image_row(desc, 0);
        let align = image::align_of(desc.kind);
        row.base = match self.ranges.take(row.words, align, DONE) {
            Some(base) => base,
            None => {
                self.grow(row.words, align);
                self.ranges
                    .take(row.words, align, DONE)
                    .expect("the pool was grown for these words")
            }
        };
        self.uploads.stage_zeros(id, &row);
        self.held.insert(id, (desc, row));
        id
    }

    /// Replaces the pool by a larger one that holds the live ranges.
    fn grow(&mut self, words: u32, align: u32) {
        let n = image::grown_words(self.ranges.words(), words, align);
        let (rows, copied) = image::copy_table(&self.ranges.live());
        let mut new = vec![0; n as usize];
        image::copy_live(&rows, copied, &self.pool, &mut new);
        self.pool = new;
        self.ranges.grow(n);
    }

    fn write(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        let &(desc, row) = self.held.get(&image).ok_or(Self::unknown(image))?;
        desc.validate_write(rect, bytes.len())?;
        self.uploads.stage(image, &row, desc, rect, bytes);
        Ok(())
    }

    fn release(&mut self, image: ImageId) -> Result<(), Error> {
        let (_, row) = self.held.remove(&image).ok_or(Self::unknown(image))?;
        self.uploads.forget(image);
        self.ranges.give(row.base, Some(DONE));
        Ok(())
    }

    /// Runs the pending uploads of `images`.
    fn upload(&mut self, images: &[ImageId]) {
        image::upload(&self.uploads.take(images), &mut self.pool);
    }

    fn unknown(image: ImageId) -> Error {
        Error::UnknownImage { image, paint: None }
    }
}

impl ModelRenderer {
    /// A renderer holding no rasters, with no render yet: every render
    /// accessor of [`testing`] returns an empty slice until the first
    /// render.
    pub fn new() -> Self {
        Self::default()
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }

    /// Runs place, sort, segment and composite on `frame` at tile size
    /// `tile`, writing the target buffer, without checking the frame.
    /// Every raster the frame names must be held.
    ///
    /// One pass at the capacity ([`MAX_KEY_CAPACITY`] unless forced
    /// through [`testing`]) draws the frame when its keys fit. Otherwise
    /// that pass drew nothing, and the damage is drawn in bands chosen by
    /// [`band::bands`] from its per-row counts. Returns the buffers of the
    /// last pass; after bands, their error word is set if any band's was.
    pub fn run_stages(&mut self, frame: &Frame, tile: TileSize) -> RenderBuffers {
        let rasters = &self.rasters;
        let mut tables = place::frame_tables(frame, |id| rasters[&id].header);
        let held = &self.images.held;
        let images = image::image_tables(frame, &mut tables, |id| {
            let (desc, row) = held[&id];
            (row, desc)
        });
        let named: Vec<ImageId> = frame.paints.iter().map(|p| p.image).collect();
        self.images.upload(&named);
        let damage = Damage::of(&frame.damage, tile, frame.size);
        let capacity = self.capacity();
        let first = self.run_pass(frame, &tables, &images, damage.clone(), tile, capacity);
        let total = first.placed.counts[COUNT_TOTAL as usize];
        if total <= capacity {
            return first;
        }
        let rows = first.placed.counts[COUNT_ROWS as usize..].to_vec();
        let mut last = first;
        let mut error = 0;
        band::bands(Band::of(&damage), &rows, capacity, |b| {
            let buffers = self.run_pass(frame, &tables, &images, damage.band(b), tile, capacity);
            error |= buffers.placed.counts[COUNT_ERROR as usize];
            let total = buffers.placed.counts[COUNT_TOTAL as usize];
            last = buffers;
            total
        });
        last.placed.counts[COUNT_ERROR as usize] |= error;
        last
    }

    /// The key capacity of one pass.
    fn capacity(&self) -> u32 {
        self.forced_capacity.unwrap_or(MAX_KEY_CAPACITY)
    }

    /// One pass of place, sort, segment and composite over `damage` at
    /// `capacity`: when its keys exceed the capacity, segment and
    /// composite write nothing.
    fn run_pass(
        &mut self,
        frame: &Frame,
        tables: &FrameTables,
        images: &ImageTables,
        damage: Damage,
        tile: TileSize,
        capacity: u32,
    ) -> RenderBuffers {
        let size = frame.size;
        let pool = self.pool.view();
        let items = place::place_items(tables, pool.headers, &damage, tile, size);
        let mut placed = place::place(&items, tables, &pool, &damage, tile, capacity);
        let total = placed.counts[COUNT_TOTAL as usize];
        let sorted = sort::sort_keys(&placed.keys);
        let ranges = sort::segment(&sorted, &damage, total);
        let pixels = size.width as usize * size.height as usize;
        if self.target.len() != pixels {
            self.target = vec![0; pixels];
        }
        let inputs = CompositeInputs {
            tile,
            size,
            background: tables.background,
            sorted_keys: &sorted,
            tile_ranges: &ranges,
            records: &placed.records,
            pool,
            instances: &tables.instances,
            groups: &tables.groups,
            damage: &damage,
        };
        if images.paints.is_empty() {
            composite::composite::<Rgba8>(&inputs, &mut self.target, &mut placed.counts);
        } else {
            let images = ImageInputs {
                tables: images,
                pool: &self.images.pool,
            };
            image::composite_images::<Rgba8>(
                &inputs,
                &images,
                &mut self.target,
                &mut placed.counts,
            );
        }
        RenderBuffers {
            tables: tables.clone(),
            damage,
            items,
            placed,
            sorted,
            ranges,
        }
    }
}

impl ModelRenderer {
    /// Renders `frame` into the colour image `image` as
    /// `MetalRenderer::render_to_image` does, with `damage` in place of
    /// the frame's own: the pixels of D_T become the image's texels
    /// (R6's four bytes a pixel), and every other texel is left as it is.
    ///
    /// # Errors
    ///
    /// The first of: the frame's (`validate_frame_with_images`); more than
    /// `MAX_DAMAGE_RECTS` rectangles in `damage`, then the first out of
    /// range; [`Error::UnknownImage`] for an image not held;
    /// [`Error::ImageSizeMismatch`]; [`Error::RenderIntoCoverage`];
    /// [`Error::PaintReadsTarget`]. The image is then unchanged.
    pub fn render_into_image(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error> {
        validate_frame_with_images(
            frame,
            |id| self.rasters.contains_key(&id),
            |id| self.images.desc(id),
        )?;
        image::validate_render_into(frame, damage, image, self.images.desc(image))?;
        let frame = Frame {
            damage: damage.to_vec(),
            ..frame.clone()
        };
        self.images.upload(&[image]);
        let buffers = self.run_stages(&frame, tile);
        assert_eq!(
            buffers.placed.counts[COUNT_ERROR as usize], 0,
            "internal error: composite set the error word"
        );
        let (_, row) = self.images.held[&image];
        let (target, pool) = (&self.target, &mut self.images.pool);
        for_each_pixel(&frame, tile, |x, y| {
            let w = frame.size.width;
            pool[(row.base + y * row.stride + x) as usize] = target[(y * w + x) as usize];
        });
        self.last = buffers;
        Ok(())
    }
}

/// Calls `f` with each pixel of D_T of `frame` at tile size `tile`. The
/// whole D_T: after bands, the last pass's damage is one band.
fn for_each_pixel(frame: &Frame, tile: TileSize, mut f: impl FnMut(u32, u32)) {
    let t = tile.pixels();
    for &word in &Damage::of(&frame.damage, tile, frame.size).tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        for y in ty * t..((ty + 1) * t).min(frame.size.height) {
            for x in tx * t..((tx + 1) * t).min(frame.size.width) {
                f(x, y);
            }
        }
    }
}

impl Renderer for ModelRenderer {
    /// `"model"`.
    fn name(&self) -> &str {
        "model"
    }

    /// Validates the fill as `validate_prepared_fill` does, then runs the
    /// rasterize stage and stores the raster's entry list, row table and
    /// header in the pool.
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let segments = rasterize::segments_of(fill);
        let (buffers, pieces) = rasterize::rasterize(&segments, rasterize::rule_word(fill.rule));
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        let header = self.pool.add(buffers);
        self.rasters.insert(id, Held { header, pieces });
        Ok(id)
    }

    /// Releases a held raster; its id becomes unknown.
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        let held = self.rasters.remove(&raster).ok_or(Self::unknown(raster))?;
        self.pool.remove(held.header);
        Ok(())
    }

    /// The raster value built from the stored entry list: entry (i, j)
    /// with its cover and area for every entry of every row.
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let held = self.rasters.get(&raster).ok_or(Self::unknown(raster))?;
        let h = self.pool.header(held.header);
        let entries = self.pool.entries(held.header);
        let starts = self.pool.row_starts(held.header);
        let mut value = RasterValue::new();
        for r in 0..h.rows as usize {
            let j = h.j0 + r as i32;
            for e in &entries[starts[r] as usize..starts[r + 1] as usize] {
                value.add(e.i, j, e.cover.into(), e.area.into());
            }
        }
        Ok(value)
    }

    /// Validates as `validate_render_with_images` does, then runs place, sort,
    /// segment and composite at tile size `tile` and copies the pixels of
    /// D_T from the target buffer into `target`. The stage outputs stay
    /// readable through [`testing`] until the next render.
    ///
    /// # Panics
    ///
    /// If composite sets the error word: an internal error, which no
    /// valid frame causes (R7 bounds the stack); or, at a forced
    /// capacity, if one tile has more keys than the capacity.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render_with_images(
            frame,
            target,
            |id| self.rasters.contains_key(&id),
            |id| self.images.desc(id),
        )?;
        let buffers = self.run_stages(frame, tile);
        assert_eq!(
            buffers.placed.counts[COUNT_ERROR as usize], 0,
            "internal error: composite set the error word"
        );
        let w = frame.size.width;
        let bytes = target.as_bytes_mut();
        for_each_pixel(frame, tile, |x, y| {
            let q = (y * w + x) as usize;
            bytes[4 * q..4 * q + 4].copy_from_slice(&self.target[q].to_le_bytes());
        });
        self.last = buffers;
        Ok(())
    }

    /// An image in the image pool, which grows by the growth copy; every
    /// texel zero.
    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        desc.validate()?;
        Ok(self.images.create(desc))
    }

    /// Stages the write, which the next render that names the image
    /// uploads.
    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.images.write(image, rect, bytes)
    }

    /// Releases a held image; its id becomes unknown.
    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.images.release(image)
    }
}

/// Test seams: the model's stage outputs, in the formats of
/// `spinext_core::layout`. Not a stable interface.
///
/// The raster accessors describe a held raster as the next render reads
/// it. The render accessors describe the last successful render and are
/// empty before the first. "The box" is the bounding box of D_T in whole
/// tiles; its tiles are numbered row-major from its top-left tile, and it
/// is empty when D_T is.
pub mod testing {
    use spinext_core::layout::{
        Entry, MAX_LEVELS, NO_CLIP, PlaceItem, RasterHeader, SLOT_CLIP, TILE, TileRange, WHO,
        record_words,
    };
    use spinext_core::{RasterId, SurfaceSize, TileSize};

    pub use super::batch::{
        BatchRun, FillSegments, batch_items, emit_batch_items, item_counts, rasterize_batch,
    };
    pub use super::rasterize::{
        CellStart, MajorAxis, cell_count, cell_start, count_item_pieces, item_pieces, item_points,
        major_axis, segment_items,
    };

    /// Calls `emit` with (px, py, cover, area) of each piece of `s` in
    /// order of parameter (R24 to R26), walking the whole segment: the
    /// reference the item form is compared with. Never for a horizontal
    /// segment (R23).
    pub fn segment_pieces(s: &spinext_core::layout::Segment, emit: impl FnMut(i64, i64, i64, i64)) {
        super::rasterize::segment_pieces(s, emit);
    }
    pub use super::packed::{
        RasterBound, band_candidates, candidate_bands, candidates, candidates_per_row,
        composite_packed, frame_key, has_clip_items, key_capacity, place_items_from_bounds,
        place_packed, segment_packed, sort_packed,
    };
    pub use super::pool::PoolBuffers;
    pub use super::solid::{
        is_marked, is_solid, keys_skipped, place_solid, segment_solid, solid_keys, solid_start,
    };

    use super::ModelRenderer;
    use super::composite::record_coverage;
    use super::place::unpack_key;

    impl ModelRenderer {
        /// Forces the key capacity of one pass to `capacity` keys, in
        /// place of `MAX_KEY_CAPACITY`, so that frames with more keys
        /// render in bands. Every tile of every frame rendered must have
        /// at most `capacity` keys. After a banded render, the render
        /// accessors describe its last band's pass.
        ///
        /// # Panics
        ///
        /// If `capacity` is 0 or above `MAX_KEY_CAPACITY`.
        pub fn force_capacity(&mut self, capacity: u32) {
            assert!(
                (1..=spinext_core::layout::MAX_KEY_CAPACITY).contains(&capacity),
                "a forced capacity of {capacity} keys"
            );
            self.forced_capacity = Some(capacity);
        }

        /// The raster's header: `entry_base` and `row_base` are its
        /// positions in the pool (a record's `first` minus `entry_base`
        /// indexes [`ModelRenderer::raster_entries`]), `j0` and `rows`
        /// its rows, `i0` and `i1` its entries' extreme columns, `rule`
        /// its fill rule, `open` 1 when some row's covers do not sum to
        /// 0. `None` if the id is not held.
        pub fn raster_header(&self, raster: RasterId) -> Option<RasterHeader> {
            self.rasters
                .get(&raster)
                .map(|h| self.pool.header(h.header))
        }

        /// The raster's entry list: every pixel whose (cover, area) is not
        /// (0, 0), in row-major order (ascending row, then column), each
        /// with `prefix` the sum of its row's covers up to and including
        /// it. `None` if the id is not held.
        pub fn raster_entries(&self, raster: RasterId) -> Option<&[Entry]> {
            self.rasters
                .get(&raster)
                .map(|h| self.pool.entries(h.header))
        }

        /// The raster's row table: `rows + 1` starts relative to its first
        /// entry; row `j0 + r` holds entries `starts[r]..starts[r + 1]`.
        /// `None` if the id is not held.
        pub fn raster_row_starts(&self, raster: RasterId) -> Option<&[u32]> {
            self.rasters
                .get(&raster)
                .map(|h| self.pool.row_starts(h.header))
        }

        /// The number of pieces (R25) the rasterize stage emitted for the
        /// raster: `COUNTERS.md`'s `pieces`. `None` if the id is not held.
        pub fn raster_pieces(&self, raster: RasterId) -> Option<u64> {
            self.rasters.get(&raster).map(|h| h.pieces)
        }

        /// The place items in [`crate::model::place::item_order`]'s
        /// order: every instance in ascending index, each clipped group
        /// with at least one instance just before its first instance's
        /// item, each with its tile rectangle and the exclusive prefix of
        /// the rectangles' tile counts.
        pub fn place_items(&self) -> &[PlaceItem] {
            &self.last.items
        }

        /// Place's keys in the order place wrote them, as `KEY` words:
        /// one per (item, damaged tile) where the item's raster has an
        /// entry or a nonzero carry in some row of the tile. Its length
        /// is the key count.
        pub fn keys(&self) -> &[u64] {
            &self.last.placed.keys
        }

        /// Place's records as 32-bit words, `record_words(T)` per record,
        /// one record per key: record r starts at word
        /// `r · record_words(T)` and is a `RecordHead` then T `RecordRow`s.
        pub fn records(&self) -> &[u32] {
            &self.last.placed.records
        }

        /// The counts buffer: `COUNT_TOTAL` the number of keys,
        /// `COUNT_ERROR` 0, then one word per tile row of the box (from
        /// its top) holding that row's number of keys.
        pub fn counts(&self) -> &[u32] {
            &self.last.placed.counts
        }

        /// The keys after the sort: [`ModelRenderer::keys`] sorted stably
        /// on bits `KEY_SORT_LO` to 63.
        pub fn sorted_keys(&self) -> &[u64] {
            &self.last.sorted
        }

        /// Segment's output: one range per tile of the box, the run of
        /// sorted keys with that tile, or an empty range for a tile with
        /// no keys.
        pub fn tile_ranges(&self) -> &[TileRange] {
            &self.last.ranges
        }

        /// The target buffer after composite: W × H `RGBA8` words, row
        /// major. Its pixels of D_T are what the render wrote into the
        /// caller's target; its other pixels are unspecified.
        pub fn target(&self) -> &[u32] {
            &self.target
        }

        /// What stopping below opaque content (R41) could save in the
        /// last render, at tile size `tile` on a surface of `size`: the
        /// sum, over the damaged tiles, of the keys in the tile's sorted
        /// run before its last *opaque root key*. An opaque root key is
        /// an instance key whose instance has opacity 255 and an opaque
        /// colour, whose clip rectangle holds every pixel of the tile on
        /// the surface, whose coverage is 255 at each of those pixels,
        /// and every group of whose chain has opacity 255 and a clip
        /// coverage of 255 there (no clip, or its clip key's coverage),
        /// so that no group pushes a level: the instance composites onto
        /// the root level and hides everything beneath it. Counts only;
        /// no renderer skips anything on that account (design/006, the
        /// report's item 8, OQ-30). Call after a render that drew in
        /// one pass.
        pub fn keys_beneath_opaque(&self, tile: TileSize, size: SurfaceSize) -> u64 {
            let last = &self.last;
            let view = self.pool.view();
            let t = tile.pixels() as usize;
            let words = record_words(t as u32) as usize;
            let mut cov = vec![0u8; t * t];
            let mut beneath = 0u64;
            for &word in &last.damage.tiles {
                let tx = TILE.field("tx").get(word.into()) as u32;
                let ty = TILE.field("ty").get(word.into()) as u32;
                let range = last.ranges[last.damage.index(tx, ty)];
                let keys = &last.sorted[range.start as usize..range.end as usize];
                let (x0, y0) = (i64::from(tx) * t as i64, i64::from(ty) * t as i64);
                // The tile's pixels on the surface: columns and rows from
                // its top-left corner.
                let cols = (i64::from(size.width) - x0).min(t as i64) as usize;
                let rows = (i64::from(size.height) - y0).min(t as i64) as usize;
                let full = |cov: &[u8]| {
                    (0..rows).all(|r| cov[r * t..r * t + cols].iter().all(|&c| c == 255))
                };
                let mut clips: Vec<Option<(u32, usize)>> = vec![None; MAX_LEVELS as usize];
                let mut below = 0usize;
                for (i, &key) in keys.iter().enumerate() {
                    let f = unpack_key(key);
                    let rec = f.record as usize * words;
                    let who = last.placed.records[rec];
                    let index = WHO.field("index").get(who.into()) as u32;
                    if f.slot == SLOT_CLIP {
                        let depth = last.tables.groups[index as usize].depth as usize;
                        if let Some(c) = clips.get_mut(depth) {
                            *c = Some((index, rec));
                        }
                        continue;
                    }
                    let ins = &last.tables.instances[index as usize];
                    if ins.opacity != 255 || ins.color >> 24 != 255 {
                        continue;
                    }
                    if i64::from(ins.clip_x0) > x0
                        || i64::from(ins.clip_y0) > y0
                        || i64::from(ins.clip_x1) < x0 + cols as i64
                        || i64::from(ins.clip_y1) < y0 + rows as i64
                    {
                        continue;
                    }
                    let h = &view.headers[ins.header as usize];
                    let records = &last.placed.records;
                    record_coverage(
                        records,
                        rec,
                        view.entries,
                        h.rule,
                        x0 - i64::from(ins.dx),
                        t,
                        &mut cov,
                    );
                    if !full(&cov) {
                        continue;
                    }
                    let mut root = true;
                    let mut g = ins.group;
                    while g != 0 && root {
                        let row = &last.tables.groups[g as usize];
                        root = row.opacity == 255;
                        if root && row.clip_header != NO_CLIP {
                            root = match clips.get(row.depth as usize).copied().flatten() {
                                Some((cg, crec)) if cg == g => {
                                    let ch = &view.headers[row.clip_header as usize];
                                    let c0 = x0 - i64::from(row.clip_dx);
                                    record_coverage(
                                        records,
                                        crec,
                                        view.entries,
                                        ch.rule,
                                        c0,
                                        t,
                                        &mut cov,
                                    );
                                    full(&cov)
                                }
                                _ => false,
                            };
                        }
                        g = row.parent;
                    }
                    if root {
                        below = i;
                    }
                }
                beneath += below as u64;
            }
            beneath
        }
    }
}

#[cfg(test)]
mod tests {
    use spinext_core::layout::{COUNT_ERROR, KEY, KEY_SORT_LO, SLOT_CLIP, SLOT_INSTANCE};
    use spinext_core::{
        Color, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
        Segment, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;

    use super::ModelRenderer;
    use super::place::{KeyFields, pack_key, unpack_key};

    /// Subpixels per pixel.
    const S: i32 = 32;

    /// The clockwise rectangle [x0, x1) × [y0, y1), in pixels.
    fn rect(x0: i32, y0: i32, x1: i32, y1: i32, rule: FillRule) -> PreparedFill {
        let (x0, y0, x1, y1) = (x0 * S, y0 * S, x1 * S, y1 * S);
        PreparedFill {
            segments: vec![
                Segment::new(x0, y0, x1, y0),
                Segment::new(x1, y0, x1, y1),
                Segment::new(x1, y1, x0, y1),
                Segment::new(x0, y1, x0, y0),
            ],
            rule,
        }
    }

    fn instance(raster: RasterId, dx: i32, dy: i32, group: u32) -> Instance {
        Instance {
            raster,
            dx,
            dy,
            color: Color::new(0, 120, 200, 220),
            opacity: 200,
            clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
            group,
        }
    }

    /// Renders `frame` on the model and on `cpu` (from the same fills,
    /// rasterized in the same order so ids agree) at every tile size, and
    /// requires the same bytes and a zero error word.
    #[track_caller]
    fn assert_renders_as_cpu(fills: &[PreparedFill], frame: &Frame) {
        for tile in TileSize::ALL {
            let mut m = ModelRenderer::new();
            let mut cpu = CpuRenderer::new();
            for f in fills {
                assert_eq!(m.rasterize(f).unwrap(), cpu.rasterize(f).unwrap());
            }
            let mut got = Target::new(frame.size);
            let mut want = Target::new(frame.size);
            m.render(frame, tile, &mut got).expect("model render");
            cpu.render(frame, tile, &mut want).expect("cpu render");
            assert!(got == want, "T{}: differs from cpu", tile.pixels());
            assert_eq!(m.counts()[COUNT_ERROR as usize], 0);
        }
    }

    /// `depth` groups nested in a chain, each of opacity 200 so that
    /// every one pushes a level, and one instance in the innermost.
    fn chain_frame(r: RasterId, depth: u32) -> Frame {
        let mut f = Frame::new(SurfaceSize::new(9, 7), Color::new(30, 30, 30, 255));
        f.groups = (0..depth)
            .map(|g| Group {
                parent: g,
                opacity: 200,
                clip: None,
            })
            .collect();
        f.instances = vec![instance(r, 0, 0, depth)];
        f
    }

    /// The stack bound: a chain of depth 32, the deepest R7 allows, needs
    /// the background and 32 pushed levels, 33 in all, and renders as
    /// `cpu` does with the error word 0; a frame with a chain of 33 (built
    /// past validation) pushes a 34th level, which sets the error word.
    ///
    /// Mutation checked: bounding a pixel's levels at `MAX_LEVELS - 1`
    /// makes the depth-32 render set the error word and panic; not
    /// setting the error word on overflow fails the depth-33 assertion.
    #[test]
    fn thirty_three_levels_suffice_and_a_push_beyond_sets_the_error_word() {
        let fills = [rect(1, 1, 8, 6, FillRule::NonZero)];
        assert_renders_as_cpu(&fills, &chain_frame(RasterId(0), 32));

        let mut m = ModelRenderer::new();
        let r = m.rasterize(&fills[0]).unwrap();
        let mut frame = chain_frame(r, 33);
        frame.damage = vec![Rect::new(0, 0, 9, 7)];
        let buffers = m.run_stages(&frame, TileSize::T4);
        assert_ne!(buffers.placed.counts[COUNT_ERROR as usize], 0);
    }

    /// At a forced capacity of four keys, the most any tile has here, a
    /// frame of three overlapping instances (one in a clipped group) on a
    /// 24 × 28 surface, empty below row 18, renders in bands (heavy rows
    /// split by columns, the empty rows grouped) and gives `cpu`'s bytes
    /// at tile sizes 4 and 8.
    ///
    /// Mutation checked: dropping the last band in `band::bands`
    /// (leaving its loop before passing a group of rows that reaches the
    /// bottom) leaves the bottom tiles unwritten and fails this test.
    #[test]
    fn a_forced_capacity_renders_in_bands_as_cpu() {
        let fills = [
            rect(1, 1, 20, 15, FillRule::NonZero),
            rect(3, 2, 23, 18, FillRule::EvenOdd),
            rect(0, 4, 24, 12, FillRule::NonZero),
        ];
        let mut frame = Frame::new(SurfaceSize::new(24, 28), Color::new(9, 9, 9, 255));
        frame.groups = vec![Group {
            parent: 0,
            opacity: 180,
            clip: Some(GroupClip {
                raster: RasterId(2),
                dx: 0,
                dy: 0,
            }),
        }];
        frame.instances = vec![
            instance(RasterId(0), 0, 0, 0),
            instance(RasterId(1), 0, 0, 1),
            instance(RasterId(0), 2, 3, 0),
        ];
        frame.damage = vec![Rect::new(0, 0, 24, 28)];
        for tile in [TileSize::T4, TileSize::T8] {
            let mut probe = ModelRenderer::new();
            let mut m = ModelRenderer::new();
            let mut cpu = CpuRenderer::new();
            for f in &fills {
                probe.rasterize(f).unwrap();
                assert_eq!(m.rasterize(f).unwrap(), cpu.rasterize(f).unwrap());
            }
            let mut whole = Target::new(frame.size);
            probe
                .render(&frame, tile, &mut whole)
                .expect("model render");
            let total = probe.counts()[0];
            assert!(total > 4, "T{}: only {total} keys", tile.pixels());
            assert!(probe.tile_ranges().iter().all(|r| r.end - r.start <= 4));
            m.force_capacity(4);
            let mut got = Target::new(frame.size);
            let mut want = Target::new(frame.size);
            m.render(&frame, tile, &mut got)
                .expect("model render in bands");
            cpu.render(&frame, tile, &mut want).expect("cpu render");
            assert!(got == want, "T{}: bands differ from cpu", tile.pixels());
            assert!(m.counts()[0] <= 4, "the last pass was a band");
        }
    }

    /// Key packing at the field limits: every field at its largest value
    /// sets every bit, each field alone sets exactly its own bits, and
    /// unpacking gives the values back; the sorted bits order keys by
    /// tile row, tile column, k, then slot.
    ///
    /// Mutation checked: packing `k` one bit higher (shift 23) fails the
    /// round trip and the per-field mask.
    #[test]
    fn key_packing_at_the_field_limits() {
        let max = KeyFields {
            ty: (1 << 11) - 1,
            tx: (1 << 11) - 1,
            k: (1 << 20) - 1,
            slot: 1,
            record: (1 << 21) - 1,
        };
        assert_eq!(pack_key(max), u64::MAX);
        assert_eq!(unpack_key(u64::MAX), max);
        let zero = KeyFields {
            ty: 0,
            tx: 0,
            k: 0,
            slot: 0,
            record: 0,
        };
        assert_eq!(pack_key(zero), 0);
        let alone = [
            ("ty", KeyFields { ty: max.ty, ..zero }),
            ("tx", KeyFields { tx: max.tx, ..zero }),
            ("k", KeyFields { k: max.k, ..zero }),
            ("slot", KeyFields { slot: 1, ..zero }),
            (
                "record",
                KeyFields {
                    record: max.record,
                    ..zero
                },
            ),
        ];
        for (name, f) in alone {
            let field = KEY.field(name);
            assert_eq!(pack_key(f), field.mask() << field.shift, "{name}");
            assert_eq!(unpack_key(pack_key(f)), f, "{name}");
        }
        let order = [
            KeyFields {
                slot: SLOT_CLIP,
                k: 5,
                ..zero
            },
            KeyFields {
                slot: SLOT_INSTANCE,
                k: 5,
                record: 0,
                ..zero
            },
            KeyFields { k: 6, ..zero },
            KeyFields { tx: 1, ..zero },
            KeyFields { ty: 1, ..zero },
        ];
        for w in order.windows(2) {
            assert!(pack_key(w[0]) >> KEY_SORT_LO < pack_key(w[1]) >> KEY_SORT_LO);
        }
    }

    /// The place scan on a scene with several items per tile: three
    /// instances on the same four tiles and a fourth on two of them. Keys
    /// are at positions item by item, tiles row-major within an item, and
    /// each key's record index is its position; the counts hold the total
    /// and each tile row's keys; the sort puts each tile's keys in
    /// instance order.
    ///
    /// Mutation checked: numbering a candidate's tiles column-major
    /// within its item fails the key list; an inclusive scan (positions
    /// one too high) fails it too.
    #[test]
    fn place_scan_positions_with_several_items_per_tile() {
        let mut m = ModelRenderer::new();
        let r = m.rasterize(&rect(1, 1, 7, 7, FillRule::NonZero)).unwrap();
        let mut frame = Frame::new(SurfaceSize::new(8, 8), Color::new(0, 0, 0, 255));
        frame.instances = vec![
            instance(r, 0, 0, 0),
            instance(r, 0, 0, 0),
            instance(r, 0, 0, 0),
            instance(r, 4, 0, 0),
        ];
        frame.damage = vec![Rect::new(0, 0, 8, 8)];
        let mut target = Target::new(frame.size);
        m.render(&frame, TileSize::T4, &mut target).unwrap();
        let key = |ty, tx, k, record| {
            pack_key(KeyFields {
                ty,
                tx,
                k,
                slot: SLOT_INSTANCE,
                record,
            })
        };
        let mut want = Vec::new();
        for k in 0..3 {
            for (ty, tx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                want.push(key(ty, tx, k, want.len() as u32));
            }
        }
        want.push(key(0, 1, 3, 12));
        want.push(key(1, 1, 3, 13));
        assert_eq!(m.keys(), want);
        let prefixes: Vec<u32> = m.place_items().iter().map(|i| i.prefix).collect();
        assert_eq!(prefixes, [0, 4, 8, 12]);
        assert_eq!(m.counts(), [14, 0, 7, 7]);
        let records = |ty, tx| -> Vec<u32> {
            m.sorted_keys()
                .iter()
                .map(|&k| unpack_key(k))
                .filter(|f| (f.ty, f.tx) == (ty, tx))
                .map(|f| f.record)
                .collect()
        };
        assert_eq!(records(0, 1), [1, 5, 9, 12]);
        assert_eq!(records(1, 0), [2, 6, 10]);
    }

    /// Two upward edges with no return: the rows right of them have
    /// V = −4096, coverage 255 under NonZero and 0 under EvenOdd. Drawn
    /// as instances and as a group's clip, under each rule, at every tile
    /// size, the model gives `cpu`'s bytes.
    ///
    /// Mutation checked: taking coverage under the other rule where a
    /// pixel of an open raster lies right of its row's entries in the
    /// tile fails this test.
    #[test]
    fn open_rows_wind_twice_under_both_rules() {
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            let edge = Segment::new(2 * S, 4 * S, 2 * S + 5, S);
            let open = PreparedFill {
                segments: vec![edge, edge],
                rule,
            };
            let fills = [open, rect(0, 0, 20, 7, FillRule::NonZero)];
            let mut f = Frame::new(SurfaceSize::new(19, 9), Color::new(9, 9, 9, 255));
            f.groups = vec![Group {
                parent: 0,
                opacity: 255,
                clip: Some(GroupClip {
                    raster: RasterId(0),
                    dx: 3,
                    dy: 4,
                }),
            }];
            f.instances = vec![
                instance(RasterId(0), 1, 0, 0),
                instance(RasterId(1), 0, 0, 1),
            ];
            f.damage = vec![Rect::new(0, 0, 19, 9)];
            assert_renders_as_cpu(&fills, &f);
        }
    }
}
