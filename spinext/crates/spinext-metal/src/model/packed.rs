// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Capacity from candidates and keys packed into the bits a pass uses
//! (design/007, "Capacity without a measuring pass", "Keys packed into
//! the bits a frame uses").
//!
//! The CPU builds the place items from what it knows of each raster
//! without reading the pool ([`RasterBound`]), so an item's rectangle may
//! be larger than design/006's, which [`super::place::place_items`]
//! takes from the headers. Its candidates (item, tile pairs) bound its
//! keys, and their count sizes the key and record buffers before the
//! pass is encoded, so that no pass overflows. A frame whose candidates
//! exceed the most one pass holds is drawn in bands chosen from the
//! per-tile-row candidate counts ([`candidate_bands`]).
//!
//! Place, sort, segment and composite here are design/006's on keys of a
//! [`FrameKey`]: place keeps the items' order and numbers candidates as
//! design/006 does, tiles row-major within an item, so a pass writes the
//! keys of [`super::place::place`] (each in its packed form, `ty` and
//! `tx` counted from the damage box's top-left tile) with the same
//! records, the same record indices and the same counts buffer. The
//! extra candidates of a larger rectangle lie outside the raster or the
//! damage and write nothing.

use spinext_core::layout::{FrameKey, PlaceItem, RasterHeader, Segment, TileRange};
use spinext_core::{SurfaceSize, TileSize};

use super::band::Band;
use super::composite::{CompositeInputs, Level};
use super::place::{Damage, FrameTables, Placed};
use super::pool::PoolView;

/// What the CPU knows of a raster without reading it back: a box of
/// pixel rows and columns holding every entry, and whether some row's
/// covers do not sum to 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RasterBound {
    /// The first pixel row.
    pub row0: i32,
    /// The first pixel column.
    pub column0: i32,
    /// The number of rows; 0 for a raster with no entries.
    pub rows: u32,
    /// The number of columns; 0 for a raster with no entries.
    pub columns: u32,
    /// The raster's `open`: some row's covers do not sum to 0, so its
    /// coverage right of its last entry is not zero and its keys may
    /// reach the surface's right edge.
    pub open: bool,
}

impl RasterBound {
    /// The bound the CPU records when a fill is queued, from its
    /// segments: rows, columns and their first as
    /// [`spinext_core::layout::BatchFill`]'s bound, and `open` computed
    /// exactly, as whether some pixel row's net signed vertical extent
    /// of the segments within it (the sum of its pieces' covers, R26) is
    /// not 0. Equal to the raster's header's `open`, and its box holds
    /// the header's rows and columns `i0` to `i1`.
    pub fn of_segments(segments: &[Segment]) -> Self {
        let _ = segments;
        unimplemented!("p5")
    }

    /// The exact bound of a raster whose header the CPU already has:
    /// `row0` `j0`, `rows` its rows, `column0` `i0`, `columns`
    /// `i1 − i0 + 1` (0 when `rows` is 0), `open` its `open`.
    pub fn of_header(header: &RasterHeader) -> Self {
        let _ = header;
        unimplemented!("p5")
    }
}

/// The place items of a frame as [`super::place::place_items`] builds
/// them, with `bounds[h]` in place of header `h`'s extents: the same
/// items in the same order with the same `who`, `header` and `k`, each
/// rectangle the tiles that meet the bound's box moved by the item's
/// offset (extended to the right without bound when `open`), cut by its
/// clip rectangle, the surface and D_T's box, as there; `prefix` the
/// exclusive prefix of the rectangles' tile counts. Each rectangle holds
/// design/006's for the same raster.
pub fn place_items_from_bounds(
    tables: &FrameTables,
    bounds: &[RasterBound],
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
) -> Vec<PlaceItem> {
    let _ = (tables, bounds, damage, tile, size);
    unimplemented!("p5")
}

/// The candidates of `items`: the sum of their rectangles' tile counts,
/// one place thread each.
pub fn candidates(items: &[PlaceItem]) -> u64 {
    let _ = items;
    unimplemented!("p5")
}

/// The candidates of `items` in each tile row of D_T's box, from its
/// top: row `r` holds, per item whose rectangle meets row
/// `damage.ty0 + r`, the rectangle's width. They sum to
/// [`candidates`].
pub fn candidates_per_row(items: &[PlaceItem], damage: &Damage) -> Vec<u64> {
    let _ = (items, damage);
    unimplemented!("p5")
}

/// The candidates of `items` whose tile lies in `band`: the sum of the
/// rectangles' intersections with it.
pub fn band_candidates(items: &[PlaceItem], band: Band) -> u64 {
    let _ = (items, band);
    unimplemented!("p5")
}

/// The key capacity of one pass over `candidates` candidates, at most
/// `max` keys: `Some(candidates)` when it fits, which no pass can
/// overflow, or `None` when the frame must be drawn in bands.
pub fn key_capacity(candidates: u64, max: u32) -> Option<u32> {
    let _ = (candidates, max);
    unimplemented!("p5")
}

/// The bands of a frame whose candidates exceed `capacity`, from the
/// CPU's counts alone: tile rows of D_T's box grouped greedily from the
/// top while their [`candidates_per_row`] fit; a single row whose
/// candidates exceed `capacity` split into column halves, each split
/// again while its [`band_candidates`] exceed `capacity`. Each band's
/// candidates are at most `capacity`, and the bands cover every tile of
/// the box exactly once, top to bottom and left to right. One band, the
/// box, when the candidates fit.
///
/// # Panics
///
/// If a single tile has more candidates than `capacity`: the caller
/// gives a capacity of at least the most items any one tile meets.
pub fn candidate_bands(items: &[PlaceItem], damage: &Damage, capacity: u32) -> Vec<Band> {
    let _ = (items, damage, capacity);
    unimplemented!("p5")
}

/// Whether a frame's key has a slot bit: some item is a clipped group's
/// (its `who` has the clip bit).
pub fn has_clip_items(items: &[PlaceItem]) -> bool {
    let _ = items;
    unimplemented!("p5")
}

/// The key of a pass over `damage` in a frame of `tables` whose items
/// are `items`: [`FrameKey::for_frame`] of the box's rows and columns,
/// the instance count and [`has_clip_items`].
pub fn frame_key(tables: &FrameTables, items: &[PlaceItem], damage: &Damage) -> FrameKey {
    let _ = (tables, items, damage);
    unimplemented!("p5")
}

/// The place stage on packed keys: as [`super::place::place`] at a
/// capacity of [`candidates`], every key written as `key` packs it with
/// `ty − damage.ty0` and `tx − damage.tx0`. Its records and counts
/// buffer are design/006's; it has at most [`candidates`] keys and
/// never overflows.
pub fn place_packed(
    items: &[PlaceItem],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    key: FrameKey,
) -> Placed {
    let _ = (items, tables, pool, damage, tile, key);
    unimplemented!("p5")
}

/// The sort stage on packed keys: `spinext_sort::sort_reference` on bits
/// `key.lo()` to 63, the bytes `sort_indirect` must give; the keys
/// unchanged when `key` has no sorted bits.
pub fn sort_packed(keys: &[u64], key: FrameKey) -> Vec<u64> {
    let _ = (keys, key);
    unimplemented!("p5")
}

/// The segment stage on packed keys: as [`super::sort::segment`] with
/// every key's tile read through `key` (from bit [`FrameKey::tile_lo`])
/// and counted from D_T's box, for a pass that did not overflow.
pub fn segment_packed(sorted: &[u64], damage: &Damage, key: FrameKey) -> Vec<TileRange> {
    let _ = (sorted, damage, key);
    unimplemented!("p5")
}

/// The composite stage on packed keys: as
/// [`super::composite::composite`], each key's slot and record read
/// through `key`.
pub fn composite_packed<L: Level>(
    inp: &CompositeInputs<'_>,
    key: FrameKey,
    target: &mut [u32],
    counts: &mut [u32],
) {
    let _ = (inp, key, target, counts);
    unimplemented!("p5")
}
