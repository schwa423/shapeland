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

use spinext_core::layout::{
    FrameKey, FrameKeyFields, PlaceItem, RasterHeader, Segment, TileRange, WHO_CLIP,
};
use spinext_core::{SurfaceSize, TileSize};

use super::band::Band;
use super::batch::fill_bound;
use super::composite::{CompositeInputs, Level, composite_with};
use super::place::{
    Damage, FrameTables, KeyFields, Placed, item_geometry, item_order, place_with, tiles_of,
};
use super::pool::PoolView;

/// Subpixels per pixel (R2).
const SUB: i64 = spinext_core::limits::SUBPIXELS_PER_PIXEL as i64;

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
        let (row0, column0, rows, columns) = fill_bound(segments);
        // Each row's net signed vertical extent, as a difference array
        // for the rows a segment crosses whole plus its partial rows.
        let n = rows as usize;
        let mut net = vec![0i64; n + 1];
        let mut whole = vec![0i64; n + 1];
        for s in segments.iter().filter(|s| s.y0 != s.y1) {
            let sign = if s.y1 > s.y0 { 1 } else { -1 };
            let (lo, hi) = (i64::from(s.y0.min(s.y1)), i64::from(s.y0.max(s.y1)));
            let ra = lo.div_euclid(SUB);
            let rb = (hi - 1).div_euclid(SUB);
            let at = |r: i64| (r - i64::from(row0)) as usize;
            if ra == rb {
                net[at(ra)] += sign * (hi - lo);
            } else {
                net[at(ra)] += sign * (SUB * (ra + 1) - lo);
                net[at(rb)] += sign * (hi - SUB * rb);
                whole[at(ra + 1)] += sign * SUB;
                whole[at(rb)] -= sign * SUB;
            }
        }
        let mut running = 0i64;
        let mut open = false;
        for r in 0..n {
            running += whole[r];
            open |= net[r] + running != 0;
        }
        Self {
            row0,
            column0,
            rows,
            columns,
            open,
        }
    }

    /// The exact bound of a raster whose header the CPU already has:
    /// `row0` `j0`, `rows` its rows, `column0` `i0`, `columns`
    /// `i1 − i0 + 1` (0 when `rows` is 0), `open` its `open`.
    pub fn of_header(header: &RasterHeader) -> Self {
        let columns = if header.rows == 0 {
            0
        } else {
            (i64::from(header.i1) - i64::from(header.i0) + 1) as u32
        };
        Self {
            row0: header.j0,
            column0: header.i0,
            rows: header.rows,
            columns,
            open: header.open == 1,
        }
    }
}

/// The place items of a frame as [`super::place::place_items`] builds
/// them, with `bounds[h]` in place of header `h`'s extents: the same
/// items in the same order ([`item_order`]) with the same `who`, `header`
/// and `k`, each
/// rectangle the tiles that meet the bound's box moved by the item's
/// offset (extended to the right without bound when `open`), cut by its
/// clip rectangle, the surface and D_T's box, as there; `prefix` the
/// exclusive prefix of the rectangles' tile counts. Each rectangle holds
/// design/006's for the same raster.
///
/// The prefix is summed in u64, as the whole damage's candidates may
/// exceed u32 (a frame then drawn in bands, whose items are built
/// again); an item's `prefix` is exact while it fits in u32 and
/// `u32::MAX` past that. Every prefix of a pass whose candidates fit
/// its capacity (at most `u32::MAX`) is exact.
pub fn place_items_from_bounds(
    tables: &FrameTables,
    bounds: &[RasterBound],
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
) -> Vec<PlaceItem> {
    let t = i64::from(tile.pixels());
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let mut prefix = 0u64;
    item_order(tables)
        .into_iter()
        .map(|(who, header, k)| {
            let b = &bounds[header as usize];
            let (dx, dy, clip) = item_geometry(tables, who);
            let clip = clip.unwrap_or([0, 0, w, h]);
            let mut rect = [0u32; 4];
            if b.rows > 0 && b.columns > 0 {
                let x0 = i64::from(b.column0) + dx;
                let x1 = if b.open {
                    i64::MAX / 2
                } else {
                    x0 + i64::from(b.columns)
                };
                let y0 = i64::from(b.row0) + dy;
                let y1 = y0 + i64::from(b.rows);
                let (cx0, cy0) = (clip[0].max(0), clip[1].max(0));
                let (cx1, cy1) = (clip[2].min(w), clip[3].min(h));
                if cx0 < cx1 && cy0 < cy1 {
                    let (bx0, bx1) = tiles_of(x0, x1, t);
                    let (by0, by1) = tiles_of(y0, y1, t);
                    let (ux0, ux1) = tiles_of(cx0, cx1, t);
                    let (uy0, uy1) = tiles_of(cy0, cy1, t);
                    let tx0 = bx0.max(ux0).max(damage.tx0.into());
                    let tx1 = bx1.min(ux1).min(damage.tx1.into());
                    let ty0 = by0.max(uy0).max(damage.ty0.into());
                    let ty1 = by1.min(uy1).min(damage.ty1.into());
                    if tx0 < tx1 && ty0 < ty1 {
                        rect = [tx0 as u32, ty0 as u32, tx1 as u32, ty1 as u32];
                    }
                }
            }
            let item = PlaceItem {
                who,
                header,
                k,
                prefix: u32::try_from(prefix).unwrap_or(u32::MAX),
                tx0: rect[0],
                ty0: rect[1],
                tx1: rect[2],
                ty1: rect[3],
            };
            prefix += u64::from(rect[2] - rect[0]) * u64::from(rect[3] - rect[1]);
            item
        })
        .collect()
}

/// The candidates of `items`: the sum of their rectangles' tile counts,
/// one place thread each.
pub fn candidates(items: &[PlaceItem]) -> u64 {
    items.iter().map(area).sum()
}

/// An item's tile count.
fn area(i: &PlaceItem) -> u64 {
    u64::from(i.tx1 - i.tx0) * u64::from(i.ty1 - i.ty0)
}

/// The candidates of `items` in each tile row of D_T's box, from its
/// top: row `r` holds, per item whose rectangle meets row
/// `damage.ty0 + r`, the rectangle's width. They sum to
/// [`candidates`].
pub fn candidates_per_row(items: &[PlaceItem], damage: &Damage) -> Vec<u64> {
    let mut rows = vec![0u64; damage.height() as usize];
    for i in items {
        for ty in i.ty0..i.ty1 {
            rows[(ty - damage.ty0) as usize] += u64::from(i.tx1 - i.tx0);
        }
    }
    rows
}

/// The candidates of `items` whose tile lies in `band`: the sum of the
/// rectangles' intersections with it.
pub fn band_candidates(items: &[PlaceItem], band: Band) -> u64 {
    items
        .iter()
        .map(|i| {
            let w = i.tx1.min(band.tx1).saturating_sub(i.tx0.max(band.tx0));
            let h = i.ty1.min(band.ty1).saturating_sub(i.ty0.max(band.ty0));
            u64::from(w) * u64::from(h)
        })
        .sum()
}

/// The key capacity of one pass over `candidates` candidates, at most
/// `max` keys: `Some(candidates)` when it fits, which no pass can
/// overflow, or `None` when the frame must be drawn in bands.
pub fn key_capacity(candidates: u64, max: u32) -> Option<u32> {
    (candidates <= u64::from(max)).then_some(candidates as u32)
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
    let whole = Band::of(damage);
    if candidates(items) <= u64::from(capacity) {
        return vec![whole];
    }
    let per_row = candidates_per_row(items, damage);
    let cap = u64::from(capacity);
    let mut bands = Vec::new();
    let mut r = 0;
    while r < per_row.len() {
        let row = Band {
            ty0: whole.ty0 + r as u32,
            ty1: whole.ty0 + r as u32 + 1,
            ..whole
        };
        if per_row[r] > cap {
            split_columns(items, row, cap, &mut bands);
            r += 1;
            continue;
        }
        let mut end = r;
        let mut sum = 0u64;
        while end < per_row.len() && sum + per_row[end] <= cap {
            sum += per_row[end];
            end += 1;
        }
        bands.push(Band {
            ty1: whole.ty0 + end as u32,
            ..row
        });
        r = end;
    }
    bands
}

/// Appends `band`, one tile row whose candidates exceed `capacity`, as
/// column halves, each split again while its candidates exceed it. The
/// depth is at most log₂ of the band's width.
fn split_columns(items: &[PlaceItem], band: Band, capacity: u64, bands: &mut Vec<Band>) {
    assert!(
        band.width() > 1,
        "tile ({}, {}) has more candidates than one pass's capacity of {capacity}",
        band.tx0,
        band.ty0
    );
    let mid = band.tx0 + band.width() / 2;
    for half in [Band { tx1: mid, ..band }, Band { tx0: mid, ..band }] {
        if band_candidates(items, half) > capacity {
            split_columns(items, half, capacity, bands);
        } else {
            bands.push(half);
        }
    }
}

/// Whether a frame's key has a slot bit: some item is a clipped group's
/// (its `who` has the clip bit).
pub fn has_clip_items(items: &[PlaceItem]) -> bool {
    items.iter().any(|i| WHO_CLIP.get(i.who.into()) == 1)
}

/// The key of a pass over `damage` in a frame of `tables` whose items
/// are `items`: [`FrameKey::for_frame`] of the box's rows and columns,
/// the instance count and [`has_clip_items`].
pub fn frame_key(tables: &FrameTables, items: &[PlaceItem], damage: &Damage) -> FrameKey {
    FrameKey::for_frame(
        damage.height(),
        damage.width(),
        tables.instances.len() as u32,
        has_clip_items(items),
    )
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
    let capacity = u32::try_from(candidates(items)).expect("a pass within 2^32 candidates");
    place_with(
        items,
        tables,
        pool,
        damage,
        tile,
        capacity,
        |f: KeyFields| {
            key.pack(FrameKeyFields {
                ty: f.ty - damage.ty0,
                tx: f.tx - damage.tx0,
                k: f.k,
                slot: f.slot,
                record: f.record,
            })
        },
    )
}

/// The sort stage on packed keys: `spinext_sort::sort_reference` on bits
/// `key.lo()` to 63, the bytes `sort_indirect` must give; the keys
/// unchanged when `key` has no sorted bits.
pub fn sort_packed(keys: &[u64], key: FrameKey) -> Vec<u64> {
    let mut sorted = keys.to_vec();
    if key.sorted_bits() > 0 {
        spinext_sort::sort_reference(&mut sorted, key.lo());
    }
    sorted
}

/// The frame's sort stage on packed keys, the bytes a frame's pass must
/// give: `spinext_sort::sort_reference` on bits `key.tile_lo()` to 63,
/// the tile row and column only; the keys unchanged when that is no bit.
/// On keys placed in [`item_order`]'s order it gives the bytes of
/// [`sort_packed`]: each tile's keys arrive in (`k`, slot) order and the
/// sort is stable (design/010, "Why the bytes are the same").
pub fn sort_frame(keys: &[u64], key: FrameKey) -> Vec<u64> {
    let mut sorted = keys.to_vec();
    spinext_sort::sort_reference(&mut sorted, key.tile_lo());
    sorted
}

/// The segment stage on packed keys: as [`super::sort::segment`] with
/// every key's tile read through `key` (from bit [`FrameKey::tile_lo`])
/// and counted from D_T's box, for a pass that did not overflow.
pub fn segment_packed(sorted: &[u64], damage: &Damage, key: FrameKey) -> Vec<TileRange> {
    let mut ranges = vec![TileRange::default(); (damage.width() * damage.height()) as usize];
    let tile_lo = key.tile_lo();
    let tile_of = |k: u64| k.checked_shr(tile_lo).unwrap_or(0);
    let mut start = 0;
    while start < sorted.len() {
        let tile = tile_of(sorted[start]);
        let mut end = start + 1;
        while end < sorted.len() && tile_of(sorted[end]) == tile {
            end += 1;
        }
        let f = key.unpack(sorted[start]);
        ranges[damage.index(f.tx + damage.tx0, f.ty + damage.ty0)] = TileRange {
            start: start as u32,
            end: end as u32,
        };
        start = end;
    }
    ranges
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
    composite_with::<L>(inp, target, counts, |k| {
        let f = key.unpack(k);
        (f.slot, f.record)
    });
}

#[cfg(test)]
mod tests {
    use spinext_core::layout::{GroupRow, InstanceRow, NO_CLIP, RasterHeader, WHO_CLIP};
    use spinext_core::{Rect, SurfaceSize, TileSize};

    use super::super::place::{Damage, FrameTables, NO_INSTANCE, item_order, place_items};
    use super::{RasterBound, place_items_from_bounds};

    /// A frame of five instances in four groups: group 1 clipped with
    /// instances, group 2 unclipped, group 3 clipped with no instance,
    /// group 4 clipped and nested in group 1. Every raster a 20 × 20 box.
    fn tables() -> FrameTables {
        let group = |parent, clip_header, first_instance| GroupRow {
            parent,
            opacity: 255,
            clip_header,
            first_instance,
            ..GroupRow::default()
        };
        let instance = |header, group| InstanceRow {
            header,
            clip_x0: -1 << 20,
            clip_y0: -1 << 20,
            clip_x1: 1 << 20,
            clip_y1: 1 << 20,
            group,
            ..InstanceRow::default()
        };
        FrameTables {
            groups: vec![
                group(0, NO_CLIP, 0),
                group(0, 5, 2),
                group(0, NO_CLIP, 0),
                group(0, 6, NO_INSTANCE),
                group(1, 7, 3),
            ],
            instances: vec![
                instance(0, 0),
                instance(1, 2),
                instance(2, 1),
                instance(3, 4),
                instance(4, 0),
            ],
            background: 0,
        }
    }

    /// Both builders of place items, design/006's from headers and the
    /// renderer's from bounds, give their items in [`item_order`]'s order,
    /// and that order holds each clipped group with an instance once (its
    /// `k` the group's first instance) and each instance once.
    ///
    /// Mutation checked: `place_items_from_bounds` building its own order
    /// with the instances before the clip items fails the second
    /// assertion.
    #[test]
    fn items_follow_item_order() {
        let t = tables();
        let size = SurfaceSize::new(64, 64);
        let tile = TileSize::T16;
        let damage = Damage::of(&[Rect::of_surface(size)], tile, size);
        let headers = vec![
            RasterHeader {
                rows: 20,
                i0: 0,
                i1: 19,
                ..RasterHeader::default()
            };
            8
        ];
        let bounds = vec![
            RasterBound {
                row0: 0,
                column0: 0,
                rows: 20,
                columns: 20,
                open: false,
            };
            8
        ];
        let order = item_order(&t);
        let of = |items: &[spinext_core::layout::PlaceItem]| -> Vec<(u32, u32, u32)> {
            items.iter().map(|i| (i.who, i.header, i.k)).collect()
        };
        assert_eq!(of(&place_items(&t, &headers, &damage, tile, size)), order);
        assert_eq!(
            of(&place_items_from_bounds(&t, &bounds, &damage, tile, size)),
            order
        );
        let mut clips: Vec<(u32, u32)> = order
            .iter()
            .filter(|i| WHO_CLIP.get(i.0.into()) == 1)
            .map(|i| (i.1, i.2))
            .collect();
        clips.sort_unstable();
        assert_eq!(clips, [(5, 2), (7, 3)]);
        let instances: Vec<u32> = order
            .iter()
            .filter(|i| WHO_CLIP.get(i.0.into()) == 0)
            .map(|i| i.0)
            .collect();
        assert_eq!(instances, [0, 1, 2, 3, 4]);
    }
}
