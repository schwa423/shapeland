// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The opaque skip (design/007, "The opaque skip (R41)"): place marks a
//! key *solid* in its tile when its instance alone makes every pixel of
//! the tile on the surface its own colour on the root level, and segment
//! moves each tile's range start up to its last solid key, or to the
//! clip key that key's chain still needs, so that composite starts there.
//!
//! A key is solid in tile (tx, ty) exactly when all of these hold:
//!
//! - it is an instance key, not a group's clip key;
//! - its instance's opacity is 255 and its colour's alpha is 255 (the
//!   only paint SPEC has is a solid colour, so this is what opaque
//!   means; with coverage 255 the source's alpha is then 255, R38);
//! - its instance's clip rectangle holds every pixel of the tile that
//!   lies on the surface;
//! - its raster covers the tile *fully*: in every row of the tile that
//!   lies on the surface, its record has no entry (`n` is 0) and its
//!   carry gives coverage 255 under the raster's fill rule: |carry| ≥ 32
//!   under the non-zero rule (V = 64·carry, R32), |carry| mod 64 = 32
//!   under the even-odd rule (R33). Rows and columns of the tile beyond
//!   the surface do not count, but an entry in a counted row makes the
//!   coverage not full even when the entry lies beyond the surface's
//!   right edge;
//! - its instance composites onto the root level: every group of its
//!   chain (R13) has opacity 255 and either no clip, or a clip raster
//!   that covers the tile fully in the same sense, read from the pool:
//!   for each row y of the tile on the surface, the clip raster's row
//!   y − dy has no entry in the columns x0 − dx to x0 − dx + T − 1 (x0
//!   the tile's first column, dx and dy the clip's offset) and the sum
//!   of its covers left of them is full under the clip raster's fill
//!   rule. A group clip has no clip rectangle (R48), so nothing else
//!   applies. Each such group then has f_g = 255 at every pixel of the
//!   tile on the surface and is passed through there (R48), so the
//!   instance composites onto the root level (R40, step 2b).
//!
//! These conditions are sufficient, not necessary: a raster or clip
//! whose coverage is 255 throughout the tile while it has entries there
//! is not solid. A key solid here is always one that
//! `testing::keys_beneath_opaque` counts as an opaque root key.
//!
//! D_T is made of whole tiles, so a damaged tile is damaged throughout
//! and the damage adds no condition. Each key's mark is decided from its
//! own record, the frame tables and the pool alone: a solid key beneath
//! a later solid key keeps its mark, and the range starts from the last
//! one. A solid key may be its tile's last key.
//!
//! Where the range starts: composite needs the clip key of every group
//! with a clip on the chain of a key it composites, and a group's clip
//! key sorts at its first instance's index, before that instance's key.
//! So the mark carries `k0`: the first instance of the outermost group
//! with a clip on the solid key's chain, or the key's own instance when
//! there is none. The range starts at its first key whose instance index
//! is `k0` (that group's clip key, which exists in the tile since its
//! clip covers the tile fully), at or before the last solid key. The
//! keys between that start and the solid key stay: clip keys of nested
//! groups and earlier instances of the chain's groups, which composite
//! as R40 says and are then covered.
//!
//! Composite is unchanged and starts from the moved start. R41 allows
//! this: the solid key's source has alpha 255 at every pixel of the tile
//! on the surface and composites onto the root level, so R39 gives its
//! source whatever lay beneath (the background or any earlier key). No
//! group outside its chain is open at that start, since R15 keeps each
//! group's instances consecutive, and every clip key of its chain is
//! kept.

use spinext_core::layout::{
    FrameKey, GroupRow, NO_CLIP, PlaceItem, RECORD_HEAD_WORDS, RECORD_ROW_WORDS, RECORD_SOLID,
    RECORD_SOLID_START, RULE_EVEN_ODD, TileRange, WHO, record_words,
};
use spinext_core::{SurfaceSize, TileSize};

use super::packed::{place_packed, segment_packed};
use super::place::{Damage, FrameTables, Placed};
use super::pool::PoolView;

/// The carry (a sum of covers, R26) whose accumulated value 64·carry is
/// full coverage: 2048 (R32, R33).
const FULL_CARRY: u32 = 32;

/// Whether the key whose record is `record` (one record's
/// `record_words(T)` words, as place writes it without the mark) is
/// solid in tile (`tx`, `ty`) (absolute tile coordinates) of a surface of
/// `size` at tile size `tile`, by the conditions of the module's
/// documentation. Reads the instance row, the raster header's rule,
/// and for each group of the chain its row and its clip raster's rows in
/// the pool.
pub fn is_solid(
    record: &[u32],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    tx: u32,
    ty: u32,
    tile: TileSize,
    size: SurfaceSize,
) -> bool {
    solid_start(record, tables, pool, tx, ty, tile, size).is_some()
}

/// Whether a carry (a sum of covers left of a tile, R26) is coverage 255
/// under the rule `rule` (R32, R33).
fn full(carry: i32, rule: u32) -> bool {
    let c = carry.unsigned_abs();
    if rule == RULE_EVEN_ODD {
        c % 64 == FULL_CARRY
    } else {
        c >= FULL_CARRY
    }
}

/// The rows of tile row `ty` that lie on a surface `height` pixels high,
/// at tile size `t`.
fn rows_on_surface(ty: u32, t: u32, height: u32) -> u32 {
    (height - ty * t).min(t)
}

/// Whether the clip raster of group row `g` covers tile (`tx`, `ty`)
/// fully in every row on the surface, read from the pool (see the
/// module's documentation).
fn clip_covers(
    g: &GroupRow,
    pool: &PoolView<'_>,
    tx: u32,
    ty: u32,
    t: u32,
    size: SurfaceSize,
) -> bool {
    let h = &pool.headers[g.clip_header as usize];
    let c0 = i64::from(tx * t) - i64::from(g.clip_dx);
    let c1 = c0 + i64::from(t);
    (0..rows_on_surface(ty, t, size.height)).all(|r| {
        let j = i64::from(ty * t + r) - i64::from(g.clip_dy);
        let Some((_, row)) = pool.row(h, j) else {
            return false;
        };
        let p = row.partition_point(|e| i64::from(e.i) < c0);
        let end = row.partition_point(|e| i64::from(e.i) < c1);
        let carry = if p > 0 { row[p - 1].prefix } else { 0 };
        end == p && full(carry, h.rule)
    })
}

/// `k0` of the key whose record is `record` in tile (`tx`, `ty`), as for
/// [`is_solid`]: `Some` exactly when the key is solid, holding the first
/// instance of the outermost group with a clip on its instance's chain,
/// or its own instance index when the chain has no group with a clip.
pub fn solid_start(
    record: &[u32],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    tx: u32,
    ty: u32,
    tile: TileSize,
    size: SurfaceSize,
) -> Option<u32> {
    let who = u64::from(record[0]);
    if WHO.field("clip").get(who) == 1 {
        return None;
    }
    let k = WHO.field("index").get(who) as u32;
    let ins = &tables.instances[k as usize];
    if ins.opacity != 255 || ins.color >> 24 != 255 {
        return None;
    }
    let t = tile.pixels();
    let (x0, y0) = (i64::from(tx * t), i64::from(ty * t));
    let x1 = (x0 + i64::from(t)).min(i64::from(size.width));
    let y1 = (y0 + i64::from(t)).min(i64::from(size.height));
    if i64::from(ins.clip_x0) > x0
        || i64::from(ins.clip_y0) > y0
        || i64::from(ins.clip_x1) < x1
        || i64::from(ins.clip_y1) < y1
    {
        return None;
    }
    let rule = pool.headers[ins.header as usize].rule;
    let covered = (0..rows_on_surface(ty, t, size.height)).all(|r| {
        let at = (RECORD_HEAD_WORDS + RECORD_ROW_WORDS * r) as usize;
        record[at + 1] == 0 && full(record[at + 2] as i32, rule)
    });
    if !covered {
        return None;
    }
    // The chain, innermost first; the last clipped group met is the
    // outermost.
    let mut k0 = k;
    let mut g = ins.group;
    while g != 0 {
        let row = &tables.groups[g as usize];
        if row.opacity != 255 {
            return None;
        }
        if row.clip_header != NO_CLIP {
            if !clip_covers(row, pool, tx, ty, t, size) {
                return None;
            }
            k0 = row.first_instance;
        }
        g = row.parent;
    }
    Some(k0)
}

/// The place stage on packed keys with the solid mark: as
/// [`super::packed::place_packed`], with the same keys, the same counts
/// and the same records, except that each record for which
/// [`solid_start`] gives `Some(k0)` has its row 0's `first` set to
/// `RECORD_SOLID | k0`.
pub fn place_solid(
    items: &[PlaceItem],
    tables: &FrameTables,
    pool: &PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    size: SurfaceSize,
    key: FrameKey,
) -> Placed {
    let mut placed = place_packed(items, tables, pool, damage, tile, key);
    let words = record_words(tile.pixels()) as usize;
    for &k in &placed.keys {
        let f = key.unpack(k);
        let r = f.record as usize * words;
        let record = &placed.records[r..r + words];
        let (tx, ty) = (f.tx + damage.tx0, f.ty + damage.ty0);
        if let Some(k0) = solid_start(record, tables, pool, tx, ty, tile, size) {
            placed.records[r + RECORD_HEAD_WORDS as usize] = RECORD_SOLID | k0;
        }
    }
    placed
}

/// Whether record `record` of `records` (records at tile size `tile`, as
/// [`place_solid`] writes them) carries the solid mark: its row 0's
/// `first` has the `RECORD_SOLID` bit.
pub fn is_marked(records: &[u32], record: u32, tile: TileSize) -> bool {
    let at = record as usize * record_words(tile.pixels()) as usize + RECORD_HEAD_WORDS as usize;
    records[at] & RECORD_SOLID != 0
}

/// The mark's `k0` of record `record` of `records`, which carries it.
fn marked_start(records: &[u32], record: u32, tile: TileSize) -> u32 {
    let at = record as usize * record_words(tile.pixels()) as usize + RECORD_HEAD_WORDS as usize;
    records[at] & RECORD_SOLID_START
}

/// The segment stage on packed keys with the opaque skip: as
/// [`super::packed::segment_packed`], except that each tile whose range
/// holds a key marked solid in `records` ([`is_marked`]) starts at the
/// first key of the range whose instance index is the `k0` of the last
/// such key's mark (`RECORD_SOLID_START`'s bits). Every range's end,
/// and every range of a tile without a solid key, are
/// `segment_packed`'s.
pub fn segment_solid(
    sorted: &[u64],
    records: &[u32],
    damage: &Damage,
    key: FrameKey,
    tile: TileSize,
) -> Vec<TileRange> {
    let mut ranges = segment_packed(sorted, damage, key);
    for range in &mut ranges {
        let record = |at: u32| key.unpack(sorted[at as usize]).record;
        if let Some(last) = (range.start..range.end)
            .rev()
            .find(|&at| is_marked(records, record(at), tile))
        {
            let k0 = marked_start(records, record(last), tile);
            range.start = (range.start..=last)
                .find(|&at| key.unpack(sorted[at as usize]).k == k0)
                .expect("the key at k0 lies in the range");
        }
    }
    ranges
}

/// The keys the skip leaves out of a pass: the sum, over the tiles of
/// D_T's box, of `moved[n].start − unmoved[n].start`, where `unmoved`
/// are [`super::packed::segment_packed`]'s ranges and `moved`
/// [`segment_solid`]'s for the same sorted keys.
pub fn keys_skipped(unmoved: &[TileRange], moved: &[TileRange]) -> u64 {
    unmoved
        .iter()
        .zip(moved)
        .map(|(u, m)| u64::from(m.start - u.start))
        .sum()
}

/// The records of `records` (at tile size `tile`) that carry the solid
/// mark.
pub fn solid_keys(records: &[u32], tile: TileSize) -> u64 {
    let words = record_words(tile.pixels()) as usize;
    (0..records.len() / words)
        .filter(|&r| is_marked(records, r as u32, tile))
        .count() as u64
}
