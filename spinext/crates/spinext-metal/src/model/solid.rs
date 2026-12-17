// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The opaque skip (design/007, "The opaque skip (R41)"): place marks a
//! key *solid* in its tile when its instance alone makes every pixel of
//! the tile on the surface its own colour, and segment moves each tile's
//! range start up to its last solid key, so that composite starts there.
//!
//! A key is solid in tile (tx, ty) exactly when all of these hold:
//!
//! - it is an instance key, not a group's clip key;
//! - its instance is at the root level: its group is 0 (an instance in
//!   any group, even one of opacity 255 without a clip, is not solid);
//! - its instance's opacity is 255 and its colour's alpha is 255 (the
//!   only paint SPEC has is a solid colour, so this is what opaque
//!   means; with coverage 255 the source's alpha is then 255, R38);
//! - its instance's clip rectangle holds every pixel of the tile that
//!   lies on the surface;
//! - in every row of the tile that lies on the surface, its record has
//!   no entry (`n` is 0) and its carry gives coverage 255 under the
//!   raster's fill rule: |carry| ≥ 32 under the non-zero rule (V =
//!   64·carry, R32), |carry| mod 64 = 32 under the even-odd rule (R33).
//!   Rows and columns of the tile beyond the surface do not count, but
//!   an entry in a counted row makes the key not solid even when the
//!   entry lies beyond the surface's right edge.
//!
//! D_T is made of whole tiles, so a damaged tile is damaged throughout
//! and the damage adds no condition. Each key's mark is decided from its
//! own record alone: a solid key beneath a later solid key keeps its
//! mark, and the range starts at the last one. A solid key may be its
//! tile's last key; its range then holds that key alone.
//!
//! Composite is unchanged and starts from the moved start. R41 allows
//! this: the solid key's source has alpha 255 at every pixel of the tile
//! on the surface and composites onto the root level, so R39 gives its
//! source whatever lay beneath (the background or any earlier key), and
//! no group is open at a root-level instance (R15 keeps a group's
//! instances consecutive), so no clip key is skipped whose group is
//! still to be opened.

use spinext_core::layout::{FrameKey, PlaceItem, TileRange};
use spinext_core::{SurfaceSize, TileSize};

use super::place::{Damage, FrameTables, Placed};
use super::pool::PoolView;

/// Whether the key whose record is `record` (one record's
/// `record_words(T)` words, as place writes it without the mark) is
/// solid in tile (`tx`, `ty`) (absolute tile coordinates) of a surface of
/// `size` at tile size `tile`, by the conditions of the module's
/// documentation. Reads the instance row and the raster header's rule.
pub fn is_solid(
    record: &[u32],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    tx: u32,
    ty: u32,
    tile: TileSize,
    size: SurfaceSize,
) -> bool {
    let _ = (record, tables, pool, tx, ty, tile, size);
    unimplemented!("p6")
}

/// The place stage on packed keys with the solid mark: as
/// [`super::packed::place_packed`], with the same keys, the same counts
/// and the same records, except that each record that [`is_solid`] has
/// its row 0's `first` set to `RECORD_SOLID`.
pub fn place_solid(
    items: &[PlaceItem],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
    key: FrameKey,
) -> Placed {
    let _ = (items, tables, pool, damage, tile, size, key);
    unimplemented!("p6")
}

/// Whether record `record` of `records` (records at tile size `tile`, as
/// [`place_solid`] writes them) carries the solid mark: its row 0's
/// `first` is `RECORD_SOLID`.
pub fn is_marked(records: &[u32], record: u32, tile: TileSize) -> bool {
    let _ = (records, record, tile);
    unimplemented!("p6")
}

/// The segment stage on packed keys with the opaque skip: as
/// [`super::packed::segment_packed`], except that each tile whose range
/// holds a key marked solid in `records` ([`is_marked`]) starts at the
/// last such key. Every range's end, and every range of a tile without
/// a solid key, are `segment_packed`'s.
pub fn segment_solid(
    sorted: &[u64],
    records: &[u32],
    damage: &Damage,
    key: FrameKey,
    tile: TileSize,
) -> Vec<TileRange> {
    let _ = (sorted, records, damage, key, tile);
    unimplemented!("p6")
}

/// The keys the skip leaves out of a pass: the sum, over the tiles of
/// D_T's box, of `moved[n].start − unmoved[n].start`, where `unmoved`
/// are [`super::packed::segment_packed`]'s ranges and `moved`
/// [`segment_solid`]'s for the same sorted keys.
pub fn keys_skipped(unmoved: &[TileRange], moved: &[TileRange]) -> u64 {
    let _ = (unmoved, moved);
    unimplemented!("p6")
}

/// The records of `records` (at tile size `tile`) that carry the solid
/// mark.
pub fn solid_keys(records: &[u32], tile: TileSize) -> u64 {
    let _ = (records, tile);
    unimplemented!("p6")
}
