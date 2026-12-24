// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu`, Spinext's reference implementation of `spinext/SPEC.md`: a
//! scalar, single-threaded [`Renderer`] that the faster implementations
//! are compared against byte for byte.
//!
//! `cpu` keeps raster values untiled and applies the tile size only
//! through the written set D_T, which R30 and R44 allow: how a raster is
//! stored is not specified, and only D_T depends on the tile size.

mod arith;
pub mod counters;
mod coverage;
mod image;
mod rasterize;

use std::collections::BTreeMap;

use spinext_core::flat::validate_placed;
use spinext_core::flat_renderer::{FlatId, FlatRenderer, FlatStore};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, ImageDesc, ImageId, Instance, Intermediates, Placed,
    PreparedFill, RasterBytes, RasterId, RasterValue, Rect, Renderer, Target, TexelRect, TileSize,
    TimelineValue, grow_damage, transform_flat, validate_frame, validate_frame_with_images,
    validate_prepared_fill, validate_render_with_images,
};

use crate::arith::{div255, group_factor_at};
use crate::counters::{FrameCounts, RasterCounts, TileCounts};
use crate::coverage::Row;
use crate::image::{Image, painted, painted_clip};

/// R11: a retained raster, its raster value with its fill rule, and the
/// value's rows as R31 reads them, built once when the raster is made.
#[derive(Debug)]
struct Raster {
    value: RasterValue,
    rule: FillRule,
    /// The value's nonzero rows, ascending j, each with its entries in
    /// ascending i ([`coverage::rows`]).
    rows: Vec<(i32, Row)>,
    /// The prepared fill's segment count and its number of contributions
    /// other than (0, 0) (R26), recorded for `COUNTERS.md`'s per-raster
    /// counts.
    segments: u64,
    pieces: u64,
}

/// The `cpu` renderer. It rasterizes prepared fills (section 4), retains
/// their rasters, holds images (R49), and composites frames (sections 5 to
/// 7). Raster and image ids are never reused within one renderer.
#[derive(Debug)]
pub struct CpuRenderer {
    /// The id the next raster gets. Ids are handed out in increasing
    /// order and never decrease, so a released id is never returned
    /// again.
    next_id: u32,
    rasters: BTreeMap<RasterId, Raster>,
    /// The id the next image gets, as `next_id` for rasters.
    next_image_id: u32,
    images: BTreeMap<ImageId, Image>,
    /// The flattened paths uploaded (design/017).
    flats: FlatStore,
    /// The pixels of compositing buffer (the background's and each
    /// level's) the last render allocated.
    #[cfg(test)]
    buffer_pixels: usize,
}

impl CpuRenderer {
    /// A renderer holding no rasters and no images.
    pub fn new() -> Self {
        Self {
            next_id: 0,
            rasters: BTreeMap::new(),
            next_image_id: 0,
            images: BTreeMap::new(),
            flats: FlatStore::new(),
            #[cfg(test)]
            buffer_pixels: 0,
        }
    }

    /// `COUNTERS.md` "Per raster": the segment, piece and entry counts of
    /// a held raster, or `None` if the id is not held.
    pub fn raster_counts(&self, raster: RasterId) -> Option<RasterCounts> {
        self.rasters.get(&raster).map(|r| RasterCounts {
            segments: r.segments,
            pieces: r.pieces,
            entries: r.value.len() as u64,
        })
    }

    /// `COUNTERS.md` "Per raster": the edge and span tiles of a held
    /// raster for tile size `tile` and shift (`sx`, `sy`), or `None` if
    /// the id is not held.
    ///
    /// # Panics
    ///
    /// If `sx` or `sy` is not less than T.
    pub fn raster_tiles(
        &self,
        raster: RasterId,
        tile: TileSize,
        sx: u32,
        sy: u32,
    ) -> Option<TileCounts> {
        let t = tile.pixels();
        assert!(sx < t && sy < t, "shift ({sx}, {sy}) not less than T = {t}");
        let r = self.rasters.get(&raster)?;
        let map = counters::tile_map(&r.rows, t.into(), sx.into(), sy.into());
        Some(counters::tile_counts(&map))
    }

    /// `COUNTERS.md` "Per frame" and "Render-time translation": the counts
    /// of `frame` for tile size `tile` and the damage list `damage`, which
    /// is used in place of `frame.damage`. Checks the frame as
    /// [`Renderer::render`] does ([`validate_frame_with_images`]) and
    /// fails with the same errors. Both damage lists are checked:
    /// `frame.damage` first, as part of the frame, though it is otherwise
    /// unused, then `damage`, with the same error variants, so that an
    /// error such as `DamageOutOfRange { index: 1, .. }` can come from
    /// either list.
    pub fn frame_counts(
        &self,
        frame: &Frame,
        damage: &[Rect],
        tile: TileSize,
    ) -> Result<FrameCounts, Error> {
        validate_frame_with_images(
            frame,
            |id| self.rasters.contains_key(&id),
            |id| self.image_desc(id),
        )?;
        // The damage list used in place of the frame's is checked as the
        // frame's own is (R7).
        let mut checked = Frame::new(frame.size, frame.background);
        checked.damage = damage.to_vec();
        validate_frame(&checked, |_| true)?;
        Ok(counters::frame_counts(&self.rasters, frame, damage, tile))
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }

    fn unknown_image(image: ImageId) -> Error {
        Error::UnknownImage { image, paint: None }
    }

    /// What a held image is, or `None` if the id is not held.
    fn image_desc(&self, image: ImageId) -> Option<ImageDesc> {
        self.images.get(&image).map(|i| i.desc)
    }
}

impl Default for CpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for CpuRenderer {
    fn name(&self) -> &str {
        "cpu"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        validate_prepared_fill(fill)?;
        let (value, pieces) = rasterize::raster_value_and_pieces(&fill.segments);
        let rows = coverage::rows(&value);
        let id = RasterId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("raster ids exhausted: ids are never reused");
        self.rasters.insert(
            id,
            Raster {
                value,
                rule: fill.rule,
                rows,
                segments: fill.segments.len() as u64,
                pieces,
            },
        );
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.rasters
            .remove(&raster)
            .map(|_| ())
            .ok_or(Self::unknown(raster))
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.rasters
            .get(&raster)
            .map(|r| r.value.clone())
            .ok_or(Self::unknown(raster))
    }

    /// Renders a frame (R40, R44, R48, R50) after checking it (R7). On
    /// error the target is unchanged.
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render_with_images(
            frame,
            target,
            |id| self.rasters.contains_key(&id),
            |id| self.image_desc(id),
        )?;
        let allocated = render_frame(&self.rasters, &self.images, frame, tile, target);
        #[cfg(test)]
        {
            self.buffer_pixels = allocated;
        }
        #[cfg(not(test))]
        let _ = allocated;
        Ok(())
    }

    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        desc.validate()?;
        let id = ImageId(self.next_image_id);
        self.next_image_id = self
            .next_image_id
            .checked_add(1)
            .expect("image ids exhausted: ids are never reused");
        self.images.insert(id, Image::new(desc));
        Ok(id)
    }

    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        let held = self
            .images
            .get_mut(&image)
            .ok_or(Self::unknown_image(image))?;
        held.desc.validate_write(rect, bytes.len())?;
        held.write(rect, bytes);
        Ok(())
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.images
            .remove(&image)
            .map(|_| ())
            .ok_or(Self::unknown_image(image))
    }
}

impl CpuRenderer {
    /// The renderer's store of uploaded paths (design/017 "Test
    /// surfaces"), so that a test installs
    /// `FlatStore::starting_at(u32::MAX - 1)` for the exhaustion case.
    #[doc(hidden)]
    pub fn flat_store_mut(&mut self) -> &mut FlatStore {
        &mut self.flats
    }

    /// The prepared fill of the path held under `flat` under `placed`:
    /// [`UnknownFlat`](Error::UnknownFlat) for an id not held, then
    /// `validate_placed`, then `transform_flat`.
    fn placed_fill(&self, flat: FlatId, placed: &Placed) -> Result<PreparedFill, Error> {
        let (path, figures) = self.flats.get(flat)?;
        validate_placed(figures, placed)?;
        Ok(transform_flat(path, placed))
    }
}

/// design/017's flat paths, held in a [`FlatStore`]: `rasterize_placed`
/// is `validate_placed`, `transform_flat`, `rasterize`.
impl FlatRenderer for CpuRenderer {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.flats.upload(flat)
    }

    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error> {
        let fill = self.placed_fill(flat, placed)?;
        self.rasterize(&fill)
    }

    /// Every pair is checked before any is rasterized, so a failure
    /// retains nothing.
    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        for (flat, placed) in fills {
            let (_, figures) = self.flats.get(*flat)?;
            validate_placed(figures, placed)?;
        }
        fills
            .iter()
            .map(|(flat, placed)| self.rasterize_placed(*flat, placed))
            .collect()
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.flats.release(flat)
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.flats.bytes(flat)
    }
}

/// `cpu` finishes every call before returning, so its timeline has only
/// [`TimelineValue::default()`], both issued and completed.
impl Intermediates for CpuRenderer {
    /// [`TimelineValue::default()`].
    fn completed(&self) -> TimelineValue {
        TimelineValue::default()
    }

    /// `Some(TimelineValue::default())` for a held raster.
    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        self.rasters
            .get(&raster)
            .map(|_| Some(TimelineValue::default()))
            .ok_or(Self::unknown(raster))
    }

    /// Returns at once for [`TimelineValue::default()`].
    ///
    /// # Panics
    ///
    /// If `value` is above it, the last value issued.
    fn wait_until(&self, value: TimelineValue) {
        let issued = TimelineValue::default();
        assert!(
            value <= issued,
            "wait_until({}) is above the last value issued, {}: it would never complete",
            value.get(),
            issued.get()
        );
    }

    /// Exact, in O(1): the value's entry count and the span of its
    /// nonzero rows, both kept with the raster.
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error> {
        let r = self.rasters.get(&raster).ok_or(Self::unknown(raster))?;
        let rows = match (r.rows.first(), r.rows.last()) {
            (Some(&(first, _)), Some(&(last, _))) => u64::from(last.abs_diff(first)) + 1,
            _ => 0,
        };
        Ok(RasterBytes {
            bytes: RasterBytes::size(r.value.len() as u64, rows + 1),
            exact: true,
        })
    }
}

/// The bounding box B of the written set D_T, inside the surface. Every
/// per-frame buffer holds B's pixels row-major: surface pixel (x, y) of B
/// is at index (y − y0)·(x1 − x0) + (x − x0).
#[derive(Clone, Copy, Debug)]
struct Bounds {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Bounds {
    /// The bounding box of the grown damage rectangles `grown` (R43), or
    /// None when D_T is empty. Where D_T is several separate rectangles
    /// the box also holds pixels between them that are in no rectangle:
    /// they are composited like the others but never written (R44).
    fn of(grown: &[Rect]) -> Option<Self> {
        grown.iter().fold(None, |b, r| {
            let r = Self {
                x0: r.x0.into(),
                y0: r.y0.into(),
                x1: r.x1.into(),
                y1: r.y1.into(),
            };
            Some(match b {
                None => r,
                Some(b) => Self {
                    x0: b.x0.min(r.x0),
                    y0: b.y0.min(r.y0),
                    x1: b.x1.max(r.x1),
                    y1: b.y1.max(r.y1),
                },
            })
        })
    }

    fn width(&self) -> usize {
        (self.x1 - self.x0) as usize
    }

    /// The number of pixels in the box.
    fn len(&self) -> usize {
        self.width() * (self.y1 - self.y0) as usize
    }

    /// The buffer index of surface pixel (x, y), which must be in the box.
    fn index(&self, x: i64, y: i64) -> usize {
        debug_assert!(self.x0 <= x && x < self.x1 && self.y0 <= y && y < self.y1);
        (y - self.y0) as usize * self.width() + (x - self.x0) as usize
    }
}

/// R43: the written set D_T as one flag per pixel of its bounding box `b`,
/// indexed as [`Bounds::index`].
fn written_set(grown: &[Rect], b: &Bounds) -> Vec<bool> {
    let mut written = vec![false; b.len()];
    for r in grown {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                written[b.index(x.into(), y.into())] = true;
            }
        }
    }
    written
}

/// A level of R40's stack that holds a buffer: the root's, or that of a
/// group isolated at some pixel of the box.
struct Level {
    /// The level's colour at every pixel of the box, indexed as
    /// [`Bounds::index`].
    buf: Vec<[u8; 4]>,
    /// The group's factor f_g (R48). The root's must be
    /// [`Factor::Uniform`], so that [`uniform_base`] stops there; its
    /// value is never read.
    factor: Factor,
}

/// A group's factor f_g over the box (R48).
enum Factor {
    /// The same factor, below 255, at every pixel: the group is isolated
    /// throughout the box.
    Uniform(u8),
    /// One factor per pixel of the box, indexed as [`Bounds::index`]; the
    /// group is passed through where it is 255 and isolated elsewhere.
    PerPixel(Vec<u8>),
}

impl Factor {
    /// f_g at buffer index `p`.
    fn at(&self, p: usize) -> u8 {
        match self {
            Factor::Uniform(f) => *f,
            Factor::PerPixel(f) => f[p],
        }
    }
}

/// The level that receives what is composited at buffer index `p` (R40):
/// the innermost level in `levels` whose group is isolated at `p`, or
/// the root's. `base` is the innermost level that is the root's or
/// isolated at every pixel; only levels above it are searched.
fn receiving_level(levels: &[Level], base: usize, p: usize) -> usize {
    (base + 1..levels.len())
        .rev()
        .find(|&l| levels[l].factor.at(p) < 255)
        .unwrap_or(base)
}

/// The innermost level of `levels` that is the root's or isolated at
/// every pixel: [`receiving_level`]'s `base`.
fn uniform_base(levels: &[Level]) -> usize {
    levels
        .iter()
        .rposition(|l| matches!(l.factor, Factor::Uniform(_)))
        .expect("the root level is uniform")
}

/// R37 to R44 for a valid frame. Runs R40's per-pixel procedure for every
/// pixel of D_T at once: each level of the stack is a buffer over D_T's
/// bounding box, and each step of R40 is applied to every written pixel.
/// Writes exactly the pixels of D_T.
///
/// A group gets a level when it is isolated (R48) at some pixel of the
/// box; a group passed through at every pixel of the box gets none (R41).
/// Where a group with a level is passed through, its buffer is left at
/// (0, 0, 0, 0) and never composited: what R40 composites there goes to
/// the innermost level isolated at that pixel ([`receiving_level`]).
///
/// Cost and memory per frame are therefore proportional to the size of
/// D_T's bounding box times the number of levels at once, plus, per
/// instance and per group clip, its raster rows that land in the box. A
/// closed group's buffer is reused by the next level. Returns the number
/// of pixels of compositing buffer allocated.
fn render_frame(
    rasters: &BTreeMap<RasterId, Raster>,
    images: &BTreeMap<ImageId, Image>,
    frame: &Frame,
    tile: TileSize,
    target: &mut Target,
) -> usize {
    let grown = grow_damage(&frame.damage, tile, frame.size);
    let Some(b) = Bounds::of(&grown) else {
        // R44: D_T is empty, so nothing is written.
        return 0;
    };
    let n = b.len();
    let written = written_set(&grown, &b);

    // R40 step 1: the stack holds the background colour; no groups are
    // open.
    let mut levels: Vec<Level> = vec![Level {
        buf: vec![frame.background.to_bytes(); n],
        factor: Factor::Uniform(0),
    }];
    let mut allocated = n;
    // Buffers and factor maps of closed groups, kept for the next level.
    let mut spare: Vec<Vec<[u8; 4]>> = Vec::new();
    let mut spare_factors: Vec<Vec<u8>> = Vec::new();
    // The open groups, each with whether it has a level.
    let mut open: Vec<(u32, bool)> = Vec::new();
    // Instance k's chain C_k, and one row of R31's values; both reused.
    let mut c: Vec<u32> = Vec::new();
    let mut values: Vec<i64> = Vec::new();
    // R14: the paints are in increasing instance order.
    let mut paints = frame.paints.iter().peekable();

    for (index, k) in frame.instances.iter().enumerate() {
        // R40 step 2, chain C_k (R13).
        frame.chain_into(k.group, &mut c);
        // R40 step 2a: while the open groups are not a prefix of C_k,
        // close the innermost open group.
        while !is_prefix(&open, &c) {
            let (_, has_level) = open
                .pop()
                .expect("the empty list is a prefix of every chain");
            if has_level {
                let (buf, factor) = close_group(&mut levels, &written);
                spare.push(buf);
                if let Factor::PerPixel(f) = factor {
                    spare_factors.push(f);
                }
            }
        }
        // R40 step 2b: while the open groups are a proper prefix of C_k,
        // open the next group of C_k.
        while open.len() < c.len() {
            let g = c[open.len()];
            let mut f = spare_factors.pop().unwrap_or_default();
            let factor = group_factor(rasters, frame, g, &b, &mut f, &mut values);
            // `group_factor` moves the map into `Factor::PerPixel` with
            // `mem::take`, leaving no capacity; a map with capacity was not
            // used by the new level and stays spare.
            if f.capacity() > 0 {
                spare_factors.push(f);
            }
            open.push((g, factor.is_some()));
            if let Some(factor) = factor {
                // Isolated at some pixel: push (0, 0, 0, 0).
                let buf = match spare.pop() {
                    Some(mut buf) => {
                        buf.fill([0; 4]);
                        buf
                    }
                    None => {
                        allocated += n;
                        vec![[0; 4]; n]
                    }
                };
                levels.push(Level { buf, factor });
            }
        }
        // R40 step 2c: composite instance k's src onto the top of the
        // stack, at each pixel the innermost level isolated there.
        let paint = paints.next_if(|p| p.instance as usize == index);
        let color = k.color.to_bytes();
        let raster = &rasters[&k.raster];
        let clip = painted_clip(k, paint);
        let pixels = (&b, &written[..]);
        match paint {
            None => {
                let src = |_, _, cov| source_color(cov, k.opacity, color);
                composite_instance(raster, k, clip, src, pixels, &mut levels, &mut values);
            }
            Some(paint) => {
                let image = &images[&paint.image];
                let src = |x, y, cov| {
                    let (cov, color) = painted(paint, image, x, y, cov, color);
                    source_color(cov, k.opacity, color)
                };
                composite_instance(raster, k, clip, src, pixels, &mut levels, &mut values);
            }
        }
    }
    // R40 step 3: close all open groups, innermost first.
    while let Some((_, has_level)) = open.pop() {
        if has_level {
            close_group(&mut levels, &written);
        }
    }
    // R40: F is the single colour left on the stack.
    let out = levels.pop().expect("the stack holds the background").buf;
    debug_assert!(levels.is_empty());

    // R44: write exactly D_T; every other pixel keeps its bytes.
    let w = frame.size.width as usize;
    let bytes = target.as_bytes_mut();
    for y in b.y0..b.y1 {
        for x in b.x0..b.x1 {
            let p = b.index(x, y);
            if written[p] {
                let q = y as usize * w + x as usize;
                bytes[4 * q..4 * q + 4].copy_from_slice(&out[p]);
            }
        }
    }
    allocated
}

/// Whether the groups of `open`, in order, are the first groups of
/// `chain`.
fn is_prefix(open: &[(u32, bool)], chain: &[u32]) -> bool {
    open.len() <= chain.len() && open.iter().zip(chain).all(|(&(g, _), &h)| g == h)
}

/// R48: group `g`'s factor f_g = div255(c_g·o_g) over the box `b`, or
/// None when it is 255 at every pixel of the box, where the group is
/// passed through and needs no level (R41). `scratch` is a factor map to
/// fill and return inside [`Factor::PerPixel`]; `values` is scratch
/// space for one row of R31's values.
fn group_factor(
    rasters: &BTreeMap<RasterId, Raster>,
    frame: &Frame,
    g: u32,
    b: &Bounds,
    scratch: &mut Vec<u8>,
    values: &mut Vec<i64>,
) -> Option<Factor> {
    let group = frame.group(g).expect("an open group exists");
    let o = group.opacity;
    let Some(clip) = group.clip else {
        // R48: without a clip c_g = 255, so f_g = o_g at every pixel.
        return (o < 255).then_some(Factor::Uniform(o));
    };
    let raster = &rasters[&clip.raster];
    let (dx, dy) = (i64::from(clip.dx), i64::from(clip.dy));
    // Where the clip raster has no row, or V is 0, c_g = 0 and
    // f_g = div255(0) = 0.
    scratch.clear();
    scratch.resize(b.len(), 0);
    let first_row = raster
        .rows
        .partition_point(|(j, _)| i64::from(*j) + dy < b.y0);
    for (j, entries) in &raster.rows[first_row..] {
        let y = i64::from(*j) + dy;
        if y >= b.y1 {
            break;
        }
        let Some((x0, x1)) = row_span(entries, dx, b.x0, b.x1) else {
            continue;
        };
        // R48: surface pixel x shows clip raster pixel x − dx.
        let i0 = i32::try_from(x0 - dx).expect("raster column fits in i32");
        let i1 = i32::try_from(x1 - dx).expect("raster column fits in i32");
        coverage::row_values_into(entries, i0, i1, values);
        let row = b.index(x0, y);
        for (f, &v) in scratch[row..row + values.len()]
            .iter_mut()
            .zip(values.iter())
        {
            let c = coverage::coverage(v, raster.rule);
            *f = group_factor_at(c, o);
        }
    }
    if scratch.iter().all(|&f| f == 255) {
        None
    } else {
        Some(Factor::PerPixel(std::mem::take(scratch)))
    }
}

/// The surface columns [x0, x1) within [lo, hi) where a raster row with
/// nonzero entries `entries`, placed at column offset `dx`, can have
/// nonzero coverage, or None if there are none.
///
/// R31: left of the row's first entry V is 0. Right of its last entry V is
/// 64 times the row's cover sum, which P3 makes 0 for every fill
/// `prepare` gives; a prepared fill built otherwise need not be closed,
/// so the sum is checked.
fn row_span(entries: &[coverage::Entry], dx: i64, lo: i64, hi: i64) -> Option<(i64, i64)> {
    let (first, last) = (entries.first()?.i, entries.last()?.i);
    let closed = entries.iter().map(|e| e.cover).sum::<i64>() == 0;
    let x0 = lo.max(i64::from(first) + dx);
    let x1 = if closed {
        hi.min(i64::from(last) + 1 + dx)
    } else {
        hi
    };
    (x0 < x1).then_some((x0, x1))
}

/// R40 step 4: closes the group of the top level at every written pixel.
/// Pops the level; where the group is isolated, scales its colour t by
/// f_g and composites the result onto the innermost remaining level
/// isolated there, or the root's. Returns the popped buffer and factor,
/// for reuse.
///
/// Where f_g = 255 the group is passed through (R48): what R40 composited
/// there went to an outer level, and the buffer there stays (0, 0, 0, 0)
/// and is not composited. Passing through there is required, not an
/// optimisation: isolating the group at those pixels would change bytes
/// (SPEC example 9.7). Where f_g = 0 (outside a clip, at opacity 0, or
/// where c·o rounds to 0) the scaled colour is (0, 0, 0, 0), and
/// source-over of it leaves dst unchanged (R39 with R4's
/// div255(x·255) = x), so those pixels are skipped too.
fn close_group(levels: &mut Vec<Level>, written: &[bool]) -> (Vec<[u8; 4]>, Factor) {
    let Level { buf: t, factor } = levels.pop().expect("an open group has a level");
    let base = uniform_base(levels);
    if base + 1 == levels.len() {
        let dst = &mut levels[base].buf;
        for (p, (dst, &t)) in dst.iter_mut().zip(&t).enumerate() {
            let f = factor.at(p);
            if written[p] && f != 0 && f < 255 {
                *dst = source_over(scale(t, f), *dst);
            }
        }
    } else {
        for (p, &t) in t.iter().enumerate() {
            let f = factor.at(p);
            if written[p] && f != 0 && f < 255 {
                let l = receiving_level(levels, base, p);
                let dst = &mut levels[l].buf[p];
                *dst = source_over(scale(t, f), *dst);
            }
        }
    }
    (t, factor)
}

/// R40 step 4: t' = (div255(t_r·f_g), div255(t_g·f_g), div255(t_b·f_g),
/// div255(t_a·f_g)).
fn scale(t: [u8; 4], f: u8) -> [u8; 4] {
    t.map(|c| div255(u32::from(c) * u32::from(f)) as u8)
}

/// R37 to R39, R40 step 2c: composites the src of instance `k` at every
/// written pixel of the box, onto the innermost level of `levels` isolated
/// at that pixel, or the root's. `clip` is the instance's
/// [`painted_clip`]; `src` gives R38's src from a surface pixel's x and y
/// and its coverage; `pixels` is the box and its [`written_set`]. Pixels
/// where the instance's coverage is 0 are skipped, which R41 allows: src
/// is then (0, 0, 0, 0) and leaves the level unchanged. `values` is
/// scratch space for one row of R31's values.
fn composite_instance(
    raster: &Raster,
    k: &Instance,
    clip: (i64, i64, i64, i64),
    src: impl Fn(i64, i64, u8) -> [u8; 4],
    (b, written): (&Bounds, &[bool]),
    levels: &mut [Level],
    values: &mut Vec<i64>,
) {
    let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
    // R37: surface pixels inside the clip, the paint's footprint and the
    // box, which lies inside the surface; R41 allows skipping the rest.
    let (cx0, cy0, cx1, cy1) = clip;
    let (x0, x1) = (cx0.max(b.x0), cx1.min(b.x1));
    let (y0, y1) = (cy0.max(b.y0), cy1.min(b.y1));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // When the top level is isolated at every pixel it receives every
    // pixel; otherwise each pixel looks up its level.
    let base = uniform_base(levels);
    let uniform = base + 1 == levels.len();
    // R12: raster row j lands on surface row j + dy. Rows are in
    // ascending j, so the rows landing in y0..y1 are consecutive.
    let first_row = raster
        .rows
        .partition_point(|(j, _)| i64::from(*j) + dy < y0);
    for (j, entries) in &raster.rows[first_row..] {
        let y = i64::from(*j) + dy;
        if y >= y1 {
            break;
        }
        // Where V is 0 the coverage is 0 and the pixel is skipped (R41),
        // so only the row's span can change a level.
        let Some((x0, x1)) = row_span(entries, dx, x0, x1) else {
            continue;
        };
        // R37: surface pixel x shows raster pixel x − dx. Within R7 these
        // indices fit in i32.
        let i0 = i32::try_from(x0 - dx).expect("raster column fits in i32");
        let i1 = i32::try_from(x1 - dx).expect("raster column fits in i32");
        coverage::row_values_into(entries, i0, i1, values);
        for (x, &v) in (x0..x1).zip(values.iter()) {
            let p = b.index(x, y);
            if !written[p] {
                continue;
            }
            let cov = coverage::coverage(v, raster.rule);
            if cov == 0 {
                continue;
            }
            let src = src(x, y, cov);
            let l = if uniform {
                base
            } else {
                receiving_level(levels, base, p)
            };
            let dst = &mut levels[l].buf[p];
            *dst = source_over(src, *dst);
        }
    }
}

/// R38: the source colour of an instance with coverage `cov`, opacity
/// `o` and colour `color`; for an instance with a paint, both as
/// [`painted`] gives them.
fn source_color(cov: u8, o: u8, color: [u8; 4]) -> [u8; 4] {
    // R38: s = div255(cov·o).
    let s = div255(u32::from(cov) * u32::from(o));
    // R38: src = (div255(r·s), div255(g·s), div255(b·s), div255(a·s)).
    color.map(|c| div255(u32::from(c) * s) as u8)
}

/// R39: src composited onto dst, per channel
/// out_c = src_c + div255(dst_c·(255 − src_a)).
fn source_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let inv = 255 - u32::from(src[3]);
    std::array::from_fn(|c| (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::{Color, Group, GroupClip, Segment, SurfaceSize, in_written_set};

    fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
        PreparedFill { segments, rule }
    }

    /// Example 9.1's prepared rectangle.
    fn rectangle() -> PreparedFill {
        fill(
            vec![
                Segment::new(32, 32, 96, 32),
                Segment::new(96, 32, 96, 64),
                Segment::new(96, 64, 32, 64),
                Segment::new(32, 64, 32, 32),
            ],
            FillRule::NonZero,
        )
    }

    /// A unit square at the origin, clockwise, covering pixel (0, 0).
    fn whole_pixel() -> PreparedFill {
        fill(
            vec![
                Segment::new(0, 0, 32, 0),
                Segment::new(32, 0, 32, 32),
                Segment::new(32, 32, 0, 32),
                Segment::new(0, 32, 0, 0),
            ],
            FillRule::NonZero,
        )
    }

    /// The left half of pixel (0, 0), V = −1024 (example 9.4).
    fn left_half() -> PreparedFill {
        fill(
            vec![
                Segment::new(0, 0, 16, 0),
                Segment::new(16, 0, 16, 32),
                Segment::new(16, 32, 0, 32),
                Segment::new(0, 32, 0, 0),
            ],
            FillRule::NonZero,
        )
    }

    fn instance(raster: RasterId, color: Color, opacity: u8, size: SurfaceSize) -> Instance {
        Instance {
            raster,
            dx: 0,
            dy: 0,
            color,
            opacity,
            clip: Rect::of_surface(size),
            group: 0,
        }
    }

    #[test]
    fn name() {
        assert_eq!(CpuRenderer::new().name(), "cpu");
    }

    #[test]
    fn r29_raster_value_and_r11_retention() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let expected: RasterValue = [(1, 1, -32, 0), (3, 1, 32, 0)].into_iter().collect();
        assert_eq!(r.raster_value(id), Ok(expected.clone()));
        // Reading the value does not change the raster.
        assert_eq!(r.raster_value(id), Ok(expected));
    }

    #[test]
    fn r22_empty_fill_gives_empty_raster() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&PreparedFill::default()).unwrap();
        assert_eq!(r.raster_value(id), Ok(RasterValue::new()));
    }

    #[test]
    fn r7_prepared_fill_limits_are_errors() {
        let mut r = CpuRenderer::new();
        let m = spinext_core::limits::MAX_PREPARED_COORDINATE;
        let bad = fill(vec![Segment::new(0, 0, m + 1, 5)], FillRule::NonZero);
        assert_eq!(
            r.rasterize(&bad),
            Err(Error::PreparedVertexOutOfRange {
                x: (m + 1).into(),
                y: 5.into()
            })
        );
        // A failed rasterize holds nothing and uses no id.
        let id = r.rasterize(&rectangle()).unwrap();
        assert_eq!(id, RasterId(0));
    }

    #[test]
    fn raster_ids_are_never_reused() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&rectangle()).unwrap();
        let b = r.rasterize(&rectangle()).unwrap();
        assert_ne!(a, b);
        r.release(a).unwrap();
        r.release(b).unwrap();
        let c = r.rasterize(&rectangle()).unwrap();
        assert!(c != a && c != b);
        // Equal fills give equal raster values under distinct ids (R30).
        let d = r.rasterize(&rectangle()).unwrap();
        assert_ne!(c, d);
        assert_eq!(r.raster_value(c), r.raster_value(d));
    }

    #[test]
    fn release_and_unknown_ids() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        r.release(id).unwrap();
        let unknown = Error::UnknownRaster {
            raster: id,
            instance: None,
        };
        assert_eq!(r.release(id), Err(unknown));
        assert_eq!(r.raster_value(id), Err(unknown));
        let never = RasterId(77);
        assert_eq!(
            r.release(never),
            Err(Error::UnknownRaster {
                raster: never,
                instance: None
            })
        );
    }

    #[test]
    fn r37_coverage_frame_example_9_1() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(5, 3);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T8, &mut target).unwrap();
        let red: Vec<u8> = target
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0])
            .collect();
        #[rustfmt::skip]
        assert_eq!(red, vec![
            0, 0, 0, 0, 0,
            0, 255, 255, 0, 0,
            0, 0, 0, 0, 0,
        ]);
    }

    #[test]
    fn r37_offset_and_clip() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(4, 2);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        let mut k = instance(id, Color::WHITE, 255, size);
        // Raster pixels (1, 1), (2, 1) land on (0, 0), (1, 0); the clip
        // keeps only column 1.
        k.dx = -1;
        k.dy = -1;
        k.clip = Rect::new(1, -5, 9, 9);
        frame.instances.push(k);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        let red: Vec<u8> = target
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0])
            .collect();
        assert_eq!(red, vec![0, 255, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn r37_covers_left_of_the_surface_count() {
        // The rectangle's left edge lies left of the surface.
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        let mut k = instance(id, Color::WHITE, 255, size);
        k.dx = -2;
        k.dy = -1;
        frame.instances.push(k);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[255, 255, 255, 255]);
    }

    #[test]
    fn r31_unclosed_row_covers_right_of_its_last_entry() {
        // One edge and no return: the row's cover sum is not 0, so R31
        // gives V = 64·Σcover right of the edge, out to the surface's
        // right side.
        let mut r = CpuRenderer::new();
        let id = r
            .rasterize(&fill(vec![Segment::new(0, 32, 0, 0)], FillRule::NonZero))
            .unwrap();
        let size = SurfaceSize::new(4, 1);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame
            .instances
            .push(instance(id, Color::new(255, 0, 0, 255), 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(&target.as_bytes()[12..16], &[255, 0, 0, 255]);
    }

    #[test]
    fn r48_unclosed_clip_row_covers_right_of_its_last_entry() {
        // The one-edge raster of the test above as a group clip: R31 gives
        // V = 64·Σcover right of the edge, so c_g is 255 out to the
        // surface's right side and the clipped instance shows there.
        let mut r = CpuRenderer::new();
        let clip = r
            .rasterize(&fill(vec![Segment::new(0, 32, 0, 0)], FillRule::NonZero))
            .unwrap();
        let a = r
            .rasterize(&rect_fill(0, 0, 4 * 32, 32, FillRule::NonZero))
            .unwrap();
        let size = SurfaceSize::new(4, 1);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame.groups = vec![Group {
            parent: 0,
            opacity: 255,
            clip: Some(GroupClip {
                raster: clip,
                dx: 0,
                dy: 0,
            }),
        }];
        let mut k = instance(a, Color::new(255, 0, 0, 255), 255, size);
        k.group = 1;
        frame.instances.push(k);
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(&target.as_bytes()[12..16], &[255, 0, 0, 255]);
    }

    #[test]
    fn r38_r39_example_9_4() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let b = r.rasterize(&left_half()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame
            .instances
            .push(instance(a, Color::new(128, 0, 0, 128), 255, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[255, 127, 127, 255]);

        frame
            .instances
            .push(instance(b, Color::new(0, 0, 200, 200), 128, size));
        r.render(&frame, TileSize::T4, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[205, 102, 152, 255]);
    }

    #[test]
    fn r38_r39_example_9_5_root_variant() {
        // Both instances in the root with opacity 128 each.
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame
            .instances
            .push(instance(a, Color::new(255, 0, 0, 255), 128, size));
        frame
            .instances
            .push(instance(a, Color::new(0, 0, 255, 255), 128, size));
        let mut target = Target::new(size);
        r.render(&frame, TileSize::T16, &mut target).unwrap();
        assert_eq!(target.as_bytes(), &[127, 63, 191, 255]);
    }

    #[test]
    fn r44_writes_exactly_d_t() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&whole_pixel()).unwrap();
        let size = SurfaceSize::new(20, 12);
        let mut frame = Frame::new(size, Color::new(10, 20, 30, 40));
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        // Example 9.6's damage.
        frame.damage = vec![
            Rect::new(5, 3, 13, 4),
            Rect::new(18, 10, 30, 11),
            Rect::new(7, 7, 7, 9),
        ];
        let previous = Color::new(1, 2, 3, 4);
        for (tile, written) in [
            (TileSize::T4, 64),
            (TileSize::T8, 144),
            (TileSize::T16, 240),
        ] {
            let mut target = Target::filled(size, previous);
            r.render(&frame, tile, &mut target).unwrap();
            let px: &[[u8; 4]] = target.as_bytes().as_chunks::<4>().0;
            let changed = px.iter().filter(|p| **p != previous.to_bytes()).count();
            assert_eq!(changed, written, "{tile:?}");
            // Pixel (0, 0) holds the instance where written; (2, 2) the
            // background where written. R43 grows the damage to whole
            // tiles: at T4, (5, 3)-(13, 4) becomes x 4..16, y 0..4, which
            // misses both pixels; at T8 and T16 it covers both.
            let at = |x: usize, y: usize| &px[y * 20 + x];
            if tile != TileSize::T4 {
                assert_eq!(at(0, 0), &[255, 255, 255, 255]);
                assert_eq!(at(2, 2), &[10, 20, 30, 40]);
            } else {
                assert_eq!(at(2, 2), &previous.to_bytes());
            }
        }
    }

    #[test]
    fn render_errors_leave_target_unchanged() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&whole_pixel()).unwrap();
        r.release(id).unwrap();
        let size = SurfaceSize::new(2, 2);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.instances.push(instance(id, Color::WHITE, 255, size));
        let mut target = Target::new(size);
        assert_eq!(
            r.render(&frame, TileSize::T4, &mut target),
            Err(Error::UnknownRaster {
                raster: id,
                instance: Some(0)
            })
        );
        assert_eq!(target, Target::new(size));
    }

    /// A 1 × 1 frame on white with full-coverage instances of `raster`,
    /// one per (colour, opacity, group).
    fn one_pixel_frame(
        raster: RasterId,
        groups: Vec<Group>,
        items: &[([u8; 4], u8, u32)],
    ) -> Frame {
        let size = SurfaceSize::new(1, 1);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = groups;
        for &([r, g, b, a], opacity, group) in items {
            let mut k = instance(raster, Color::new(r, g, b, a), opacity, size);
            k.group = group;
            frame.instances.push(k);
        }
        frame
    }

    fn render_one(r: &mut CpuRenderer, frame: &Frame) -> [u8; 4] {
        let mut target = Target::new(frame.size);
        r.render(frame, TileSize::T4, &mut target).unwrap();
        target.as_bytes().try_into().unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    #[test]
    fn r40_step_4_scale() {
        assert_eq!(scale([0, 0, 255, 255], 128), [0, 0, 128, 128]);
        assert_eq!(scale([155, 0, 100, 255], 200), [122, 0, 78, 200]);
        assert_eq!(scale([9, 8, 7, 6], 255), [9, 8, 7, 6]);
        assert_eq!(scale([9, 8, 7, 6], 0), [0; 4]);
    }

    #[test]
    fn r40_example_9_5_group() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 128,
                clip: None,
            }],
            &[(RED, 255, 1), (BLUE, 255, 1)],
        );
        assert_eq!(render_one(&mut r, &frame), [127, 127, 255, 255]);
    }

    #[test]
    fn r40_example_9_5_nested() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![
                Group {
                    parent: 0,
                    opacity: 200,
                    clip: None,
                },
                Group {
                    parent: 1,
                    opacity: 100,
                    clip: None,
                },
            ],
            &[(RED, 255, 1), (BLUE, 255, 2)],
        );
        assert_eq!(render_one(&mut r, &frame), [177, 55, 133, 255]);
    }

    #[test]
    fn r40_step_2a_closes_until_prefix() {
        // Group 1 holds group 2; group 3 is a sibling of 1. Instance
        // order: in 2, then in 3 (closes 2 and 1, opens 3), then in the
        // root (closes 3).
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let frame = one_pixel_frame(
            a,
            vec![
                Group {
                    parent: 0,
                    opacity: 200,
                    clip: None,
                },
                Group {
                    parent: 1,
                    opacity: 100,
                    clip: None,
                },
                Group {
                    parent: 0,
                    opacity: 50,
                    clip: None,
                },
            ],
            &[(RED, 255, 2), (BLUE, 255, 3), ([0, 64, 0, 128], 255, 0)],
        );
        // By hand, R40: group 2's buffer is red; closing it gives
        // scale(red, 100) = (100, 0, 0, 100) onto (0, 0, 0, 0) in group 1;
        // closing 1: scale by 200 = (78, 0, 0, 78) onto white =
        // (78 + div255(255·177), ...) = (255, 177, 177, 255). Group 3:
        // blue, scaled by 50 = (0, 0, 50, 50) onto that = (div255(255·205),
        // div255(177·205), 50 + div255(177·205), 50 + div255(255·205)) =
        // (205, 142, 192, 255). Then (0, 64, 0, 128) in the root:
        // (div255(205·127), 64 + div255(142·127), div255(192·127),
        // 128 + div255(255·127)) = (102, 135, 96, 255).
        assert_eq!(render_one(&mut r, &frame), [102, 135, 96, 255]);
    }

    #[test]
    fn r41_single_instance_group_at_full_opacity_equals_root() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&left_half()).unwrap();
        let grouped = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 255,
                clip: None,
            }],
            &[([0, 0, 200, 200], 128, 1)],
        );
        let root = one_pixel_frame(a, vec![], &[([0, 0, 200, 200], 128, 0)]);
        assert_eq!(render_one(&mut r, &grouped), render_one(&mut r, &root));
    }

    #[test]
    fn r15_empty_group_has_no_effect() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let with = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 7,
                clip: None,
            }],
            &[([128, 0, 0, 128], 255, 0)],
        );
        let without = one_pixel_frame(a, vec![], &[([128, 0, 0, 128], 255, 0)]);
        assert_eq!(render_one(&mut r, &with), [255, 127, 127, 255]);
        assert_eq!(render_one(&mut r, &with), render_one(&mut r, &without));
    }

    #[test]
    fn r40_nesting_to_depth_32() {
        // A chain of 32 groups holding one opaque instance in the
        // innermost. At opacity 255 every group is passed through (P6)
        // and gets no level, so F is the instance's colour. At opacity
        // 254 every group is isolated and each close changes it.
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        for (opacity, expected) in [
            (255u8, BLUE),
            (254, {
                // R40 step 4 applied 32 times to (0, 0, 255, 255), each onto
                // (0, 0, 0, 0), then the last onto white.
                let mut t = BLUE;
                for _ in 0..31 {
                    t = source_over(scale(t, 254), [0; 4]);
                }
                source_over(scale(t, 254), [255; 4])
            }),
        ] {
            let groups = (0..32)
                .map(|g| Group {
                    parent: g,
                    opacity,
                    clip: None,
                })
                .collect();
            let frame = one_pixel_frame(a, groups, &[(BLUE, 255, 32)]);
            assert_eq!(render_one(&mut r, &frame), expected, "opacity {opacity}");
        }
    }

    #[test]
    fn r44_groups_write_exactly_d_t() {
        // A group spanning the surface with damage on part of it: written
        // pixels hold F, the others their previous bytes.
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&rectangle()).unwrap();
        let size = SurfaceSize::new(6, 6);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = vec![Group {
            parent: 0,
            opacity: 128,
            clip: None,
        }];
        let mut k = instance(id, Color::new(255, 0, 0, 255), 255, size);
        k.group = 1;
        frame.instances.push(k);
        frame.damage = vec![Rect::new(1, 1, 2, 2)];
        let previous = Color::new(1, 2, 3, 4);
        let mut full = Target::filled(size, previous);
        let mut whole = frame.clone();
        whole.damage = vec![Rect::of_surface(size)];
        r.render(&whole, TileSize::T4, &mut full).unwrap();
        // Example 9.1's rectangle covers (1, 1) and (2, 1): red at
        // opacity 128 over white.
        assert_eq!(full.pixel(1, 1), Color::new(255, 127, 127, 255));
        assert_eq!(full.pixel(0, 1), Color::WHITE);
        for tile in TileSize::ALL {
            let mut target = Target::filled(size, previous);
            r.render(&frame, tile, &mut target).unwrap();
            let t = tile.pixels();
            for y in 0..6 {
                for x in 0..6 {
                    let expected = if x < t && y < t {
                        full.pixel(x, y)
                    } else {
                        previous
                    };
                    assert_eq!(target.pixel(x, y), expected, "{tile:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn r7_group_errors_leave_target_unchanged() {
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let previous = Color::new(1, 2, 3, 4);
        // An instance in an unknown group, a parent not below its group,
        // and a group reopened after closing (R15).
        let unknown = one_pixel_frame(a, vec![], &[(RED, 255, 1)]);
        let parent = one_pixel_frame(
            a,
            vec![Group {
                parent: 1,
                opacity: 9,
                clip: None,
            }],
            &[],
        );
        let reopened = one_pixel_frame(
            a,
            vec![Group {
                parent: 0,
                opacity: 9,
                clip: None,
            }],
            &[(RED, 255, 1), (RED, 255, 0), (RED, 255, 1)],
        );
        for (frame, err) in [
            (
                unknown,
                Error::UnknownGroup {
                    instance: 0,
                    group: 1,
                },
            ),
            (
                parent,
                Error::InvalidParent {
                    group: 1,
                    parent: 1,
                },
            ),
            (
                reopened,
                Error::NotContiguous {
                    group: 1,
                    instance: 2,
                },
            ),
        ] {
            let mut target = Target::filled(frame.size, previous);
            assert_eq!(r.render(&frame, TileSize::T8, &mut target), Err(err));
            assert_eq!(target, Target::filled(frame.size, previous));
        }
    }

    /// A valid 1 × 1 frame whose one group, holding a red instance of
    /// `raster`, is clipped by `clip`.
    fn clipped_frame(raster: RasterId, clip: RasterId) -> Frame {
        one_pixel_frame(
            raster,
            vec![Group {
                parent: 0,
                opacity: 255,
                clip: Some(GroupClip {
                    raster: clip,
                    dx: 0,
                    dy: 0,
                }),
            }],
            &[(RED, 255, 1)],
        )
    }

    #[test]
    fn r13_group_clip_errors_from_render_and_frame_counts() {
        // A clip naming a released raster is an error (R13), reported as
        // for any invalid frame, and the target is unchanged.
        let mut r = CpuRenderer::new();
        let a = r.rasterize(&whole_pixel()).unwrap();
        let c = r.rasterize(&left_half()).unwrap();
        r.release(c).unwrap();
        let frame = clipped_frame(a, c);
        let err = Err(Error::UnknownGroupClipRaster {
            group: 1,
            raster: c,
        });
        let previous = Color::new(1, 2, 3, 4);
        let mut target = Target::filled(frame.size, previous);
        assert_eq!(r.render(&frame, TileSize::T8, &mut target), err);
        assert_eq!(target, Target::filled(frame.size, previous));
        assert_eq!(
            r.frame_counts(&frame, &frame.damage, TileSize::T8)
                .map(|_| ()),
            err
        );
    }

    /// A clockwise rectangle with corners (x0, y0) and (x1, y1) in
    /// subpixels.
    fn rect_fill(x0: i32, y0: i32, x1: i32, y1: i32, rule: FillRule) -> PreparedFill {
        fill(
            vec![
                Segment::new(x0, y0, x1, y0),
                Segment::new(x1, y0, x1, y1),
                Segment::new(x1, y1, x0, y1),
                Segment::new(x0, y1, x0, y0),
            ],
            rule,
        )
    }

    /// A triangle with slanted edges, about 30 × 26 px, corners off the
    /// pixel grid.
    fn triangle() -> PreparedFill {
        fill(
            vec![
                Segment::new(13, 7, 971, 301),
                Segment::new(971, 301, 405, 843),
                Segment::new(405, 843, 13, 7),
            ],
            FillRule::NonZero,
        )
    }

    #[test]
    fn r44_buffers_follow_the_damage_not_the_surface() {
        // R7's largest surface, one 16 × 16 damage rectangle away from
        // the origin, and a chain of 4 groups, then a sibling chain of 2
        // opened after the first closes.
        let mut r = CpuRenderer::new();
        let a = r
            .rasterize(&rect_fill(
                5,
                9,
                40 * 32 + 3,
                30 * 32 + 17,
                FillRule::NonZero,
            ))
            .unwrap();
        let size = SurfaceSize::new(8192, 8192);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = vec![
            Group {
                parent: 0,
                opacity: 200,
                clip: None,
            },
            Group {
                parent: 1,
                opacity: 150,
                clip: None,
            },
            Group {
                parent: 2,
                opacity: 100,
                clip: None,
            },
            Group {
                parent: 3,
                opacity: 50,
                clip: None,
            },
            Group {
                parent: 0,
                opacity: 120,
                clip: None,
            },
            Group {
                parent: 5,
                opacity: 220,
                clip: None,
            },
        ];
        let levels = 4;
        for (group, dx, dy) in [
            (4, 5000, 3000),
            (3, 5010, 3010),
            (6, 4990, 2995),
            (0, 5005, 3005),
        ] {
            let mut k = instance(a, Color::new(0, 100, 200, 200), 255, size);
            k.group = group;
            k.dx = dx;
            k.dy = dy;
            frame.instances.push(k);
        }
        frame.damage = vec![Rect::new(5003, 3001, 5019, 3017)];
        for tile in TileSize::ALL {
            let mut target = Target::new(size);
            r.render(&frame, tile, &mut target).unwrap();
            let grown = grow_damage(&frame.damage, tile, size);
            let box_pixels = Bounds::of(&grown).unwrap().len();
            assert!(box_pixels <= 32 * 32, "{tile:?}");
            assert!(r.buffer_pixels > 0, "{tile:?}");
            assert!(
                r.buffer_pixels <= (levels + 1) * box_pixels,
                "{tile:?}: {} pixels allocated, box {box_pixels}",
                r.buffer_pixels
            );
            // Inside the damage the instances were composited: the pixel
            // is not the background.
            assert_ne!(target.pixel(5010, 3010), Color::WHITE, "{tile:?}");
        }
    }

    #[test]
    fn r48_clipped_group_covering_the_box_gets_no_buffer() {
        // A group of opacity 255 clipped to the whole pixels 2..30 of a
        // 32 × 32 surface. Where the damage box lies inside the clip the
        // group is passed through at every pixel of the box (R48) and
        // gets no level (R41): only the root's box is allocated. Damage
        // across the clip's edge isolates the group there and allocates a
        // second box.
        let mut r = CpuRenderer::new();
        let clip = r
            .rasterize(&rect_fill(
                2 * 32,
                2 * 32,
                30 * 32,
                30 * 32,
                FillRule::NonZero,
            ))
            .unwrap();
        let a = r
            .rasterize(&rect_fill(0, 0, 32 * 32, 32 * 32, FillRule::NonZero))
            .unwrap();
        let size = SurfaceSize::new(32, 32);
        let mut frame = Frame::new(size, Color::WHITE);
        frame.groups = vec![Group {
            parent: 0,
            opacity: 255,
            clip: Some(GroupClip {
                raster: clip,
                dx: 0,
                dy: 0,
            }),
        }];
        let mut k = instance(a, Color::new(0, 100, 200, 255), 255, size);
        k.group = 1;
        frame.instances.push(k);
        for (damage, boxes) in [(Rect::new(8, 8, 16, 16), 1), (Rect::new(0, 0, 8, 8), 2)] {
            frame.damage = vec![damage];
            let mut target = Target::new(size);
            r.render(&frame, TileSize::T4, &mut target).unwrap();
            assert_eq!(r.buffer_pixels, boxes * 64, "damage {damage:?}");
        }
    }

    #[test]
    #[should_panic(expected = "not less than T")]
    fn raster_tiles_panics_on_a_shift_x_of_t() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&triangle()).unwrap();
        r.raster_tiles(id, TileSize::T4, 4, 0);
    }

    #[test]
    #[should_panic(expected = "not less than T")]
    fn raster_tiles_panics_on_a_shift_y_of_t() {
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&triangle()).unwrap();
        r.raster_tiles(id, TileSize::T16, 0, 16);
    }

    /// A target whose every byte differs from its neighbours', so that a
    /// pixel written in the wrong place shows.
    fn patterned(size: SurfaceSize) -> Target {
        let n = size.width as usize * size.height as usize * 4;
        Target::from_bytes(size, (0..n).map(|b| (b * 7 % 251) as u8).collect())
    }

    #[test]
    fn r44_small_damage_matches_whole_surface_inside_d_t() {
        // A surface that is not a multiple of any tile size, instances and
        // groups straddling the damage boxes' edges, and damages whose
        // box does not start at the origin.
        let mut r = CpuRenderer::new();
        let tri = r.rasterize(&triangle()).unwrap();
        let bar = r
            .rasterize(&rect_fill(
                -37,
                50,
                30 * 32 + 11,
                7 * 32 + 3,
                FillRule::NonZero,
            ))
            .unwrap();
        let ring = r
            .rasterize(&fill(
                [
                    rect_fill(0, 0, 20 * 32 + 5, 18 * 32 + 9, FillRule::EvenOdd).segments,
                    rect_fill(
                        4 * 32 + 16,
                        5 * 32 + 8,
                        12 * 32,
                        11 * 32 + 20,
                        FillRule::EvenOdd,
                    )
                    .segments,
                ]
                .concat(),
                FillRule::EvenOdd,
            ))
            .unwrap();
        let size = SurfaceSize::new(37, 29);
        let mut frame = Frame::new(size, Color::new(30, 40, 50, 200));
        frame.groups = vec![
            Group {
                parent: 0,
                opacity: 180,
                clip: None,
            },
            Group {
                parent: 1,
                opacity: 100,
                clip: None,
            },
            Group {
                parent: 0,
                opacity: 77,
                clip: None,
            },
        ];
        // (raster, colour, opacity, group, dx, dy, clip) per instance.
        type Item = (RasterId, [u8; 4], u8, u32, i32, i32, Rect);
        let items: [Item; 7] = [
            (tri, [200, 0, 0, 255], 255, 0, 3, 2, Rect::of_surface(size)),
            (
                bar,
                [0, 150, 0, 150],
                200,
                1,
                9,
                14,
                Rect::new(-50, -50, 100, 100),
            ),
            (
                tri,
                [0, 0, 220, 220],
                128,
                2,
                12,
                -6,
                Rect::new(5, 3, 33, 27),
            ),
            (
                ring,
                [90, 90, 0, 120],
                255,
                2,
                18,
                9,
                Rect::of_surface(size),
            ),
            (
                bar,
                [10, 20, 30, 40],
                255,
                1,
                -4,
                22,
                Rect::new(2, 0, 35, 29),
            ),
            (
                ring,
                [0, 120, 120, 255],
                90,
                3,
                -6,
                13,
                Rect::new(0, 15, 30, 29),
            ),
            (
                bar,
                [255, 255, 255, 255],
                60,
                0,
                20,
                3,
                Rect::new(21, 0, 37, 20),
            ),
        ];
        for (raster, [cr, cg, cb, ca], opacity, group, dx, dy, clip) in items {
            frame.instances.push(Instance {
                raster,
                dx,
                dy,
                color: Color::new(cr, cg, cb, ca),
                opacity,
                clip,
                group,
            });
        }
        let damages: [&[Rect]; 9] = [
            // Inside one tile.
            &[Rect::new(9, 9, 10, 10)],
            // Across a tile corner.
            &[Rect::new(14, 14, 18, 18)],
            // At each surface edge.
            &[Rect::new(-3, 10, 2, 13)],
            &[Rect::new(35, 5, 40, 8)],
            &[Rect::new(20, -2, 23, 1)],
            &[Rect::new(5, 27, 9, 31)],
            // Two separate rectangles, and two in the far corners.
            &[Rect::new(5, 5, 7, 6), Rect::new(30, 22, 33, 26)],
            &[Rect::new(0, 0, 1, 1), Rect::new(36, 28, 37, 29)],
            // No damage at all.
            &[],
        ];
        for tile in TileSize::ALL {
            let mut full = patterned(size);
            let mut whole = frame.clone();
            whole.damage = vec![Rect::of_surface(size)];
            r.render(&whole, tile, &mut full).unwrap();
            for damage in damages {
                let mut f = frame.clone();
                f.damage = damage.to_vec();
                let previous = patterned(size);
                let mut target = previous.clone();
                r.render(&f, tile, &mut target).unwrap();
                for y in 0..size.height {
                    for x in 0..size.width {
                        let inside = in_written_set(damage, tile, size, x as i32, y as i32);
                        let expected = if inside { &full } else { &previous };
                        assert_eq!(
                            target.pixel(x, y),
                            expected.pixel(x, y),
                            "{tile:?} {damage:?} ({x}, {y}), inside D_T: {inside}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rows_built_at_rasterize_match_the_raster_value() {
        // Every raster fixture: the rows kept in the raster are exactly
        // the value's nonzero entries, grouped by row in ascending j, each
        // row in ascending i.
        let mut r = CpuRenderer::new();
        let cases = spinext_testkit::fixtures::raster_cases();
        assert!(!cases.is_empty());
        for case in cases {
            let id = r.rasterize(&case.fill).unwrap();
            let raster = &r.rasters[&id];
            let mut expected: BTreeMap<i32, Vec<coverage::Entry>> = BTreeMap::new();
            for (i, j, cover, area) in case.value.iter() {
                expected
                    .entry(j)
                    .or_default()
                    .push(coverage::Entry { i, cover, area });
            }
            for row in expected.values_mut() {
                row.sort_by_key(|e| e.i);
            }
            let expected: Vec<(i32, Row)> = expected.into_iter().collect();
            assert_eq!(raster.rows, expected, "{}", case.name);
        }
    }

    #[test]
    fn r39_source_over_opaque_and_clear() {
        assert_eq!(source_over([0, 0, 0, 0], [9, 8, 7, 200]), [9, 8, 7, 200]);
        assert_eq!(source_over([1, 2, 3, 255], [9, 8, 7, 200]), [1, 2, 3, 255]);
        assert_eq!(source_color(0, 255, [255; 4]), [0; 4]);
        assert_eq!(source_color(128, 128, [0, 0, 200, 200]), [0, 0, 50, 50]);
    }
}
