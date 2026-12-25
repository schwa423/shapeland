// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counters of `spinext/COUNTERS.md`: the work a tiled, key-sorting
//! pipeline would do on a raster or a frame, computed from raster values
//! and frames beside the renderer. Counting changes no pixel.
//!
//! The counts are read through [`CpuRenderer::raster_counts`],
//! [`CpuRenderer::raster_tiles`] and [`CpuRenderer::frame_counts`].
//!
//! [`CpuRenderer::raster_counts`]: crate::CpuRenderer::raster_counts
//! [`CpuRenderer::raster_tiles`]: crate::CpuRenderer::raster_tiles
//! [`CpuRenderer::frame_counts`]: crate::CpuRenderer::frame_counts
//!
//! Tile coordinates are i64 throughout: a raster's pixel indices and an
//! instance's offset each fit in i32 (R7), so their sums and floor
//! quotients fit in i64 without care.

use std::collections::{BTreeMap, HashMap, hash_map};

use spinext_core::{Frame, Instance, Paint, RasterId, Rect, TileSize, grow_damage};

use crate::Raster;
use crate::arith::{floor_div, group_factor_at};
use crate::coverage::{self, Row};
use crate::image::painted_clip;

/// `COUNTERS.md` "Per raster": the counts of a raster that do not depend
/// on tiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RasterCounts {
    /// The prepared fill's segment count (R21), horizontal segments
    /// included.
    pub segments: u64,
    /// The number of contributions (R26) other than (0, 0) over all band
    /// pieces (R24) of all segments, counted before any summing; a
    /// horizontal segment has none (R23).
    pub pieces: u64,
    /// The number of entries: pixels whose (cover, area) is not (0, 0).
    pub entries: u64,
}

/// `COUNTERS.md` "Per raster": a raster's tiles for one tile size T and
/// shift (sx, sy), under which raster pixel (i, j) is in tile
/// (⌊(i + sx)/T⌋, ⌊(j + sy)/T⌋).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TileCounts {
    /// Tiles that contain at least one entry.
    pub edge_tiles: u64,
    /// Tiles that contain no entry and that contain a pixel whose
    /// accumulated value V (R31) is not 0 and whose row has an entry to
    /// its right.
    pub span_tiles: u64,
}

impl TileCounts {
    /// `keys(T, sx, sy)`: `edge_tiles` + `span_tiles`, one key per tile
    /// the raster contributes anything to.
    pub fn keys(&self) -> u64 {
        self.edge_tiles + self.span_tiles
    }
}

/// `COUNTERS.md` "Per frame", "Render-time translation" and "Group
/// clips": the counts of one frame for one tile size T and one damage
/// list, which give the written set D_T (R43). Every count is over the
/// frame's instances in draw order, except the clip keys, which are over
/// its groups.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct FrameCounts {
    /// Keys (placed tiles) of every instance, over the whole surface.
    pub keys_all: u64,
    /// Keys whose surface tile lies in D_T.
    pub keys_damage: u64,
    /// Instances with at least one key anywhere on the surface.
    pub instances_all: u64,
    /// Instances with at least one key in D_T.
    pub instances_damage: u64,
    /// Equal to `keys_all`: a sort handles each key once per pass.
    pub sorted_all: u64,
    /// Equal to `keys_damage`.
    pub sorted_damage: u64,
    /// Surface tiles of D_T: tiles that meet D_T, a tile cut by the
    /// surface's right or bottom side counting once.
    pub tiles: u64,
    /// Tiles of D_T with at least one key.
    pub tiles_touched: u64,
    /// Keys in D_T whose kind is edge.
    pub edge_keys: u64,
    /// Keys in D_T whose kind is span.
    pub span_keys: u64,
    /// The sum of `entries` (raster entries landing in the placed tile,
    /// before the clip) over the edge keys in D_T.
    pub entries_read: u64,
    /// The largest number of keys on one tile of D_T; 0 when D_T is
    /// empty.
    pub max_keys_per_tile: u64,
    /// The histogram of keys per tile over the tiles of D_T:
    /// `keys_per_tile[n]` is the number of tiles of D_T with exactly n
    /// keys. Its length is `max_keys_per_tile + 1`.
    pub keys_per_tile: Vec<u64>,
    /// Pairs (instance, pixel of D_T) whose instance coverage (R37) is not
    /// 0.
    pub blends: u64,
    /// The largest number of groups in the chain (R13) of an instance with
    /// a key in D_T, whether R48 opens them or passes them through; 0 when
    /// there is none.
    pub max_depth: u64,
    /// The sum, over instances and the surface tiles of D_T that meet the
    /// instance's clip, of the number of source tiles: the raster's tiles
    /// under shift (0, 0) that are edge or span tiles and overlap the
    /// surface tile's pixels moved back by the offset.
    pub source_reads: u64,
    /// The sum of the entries of the edge tiles among the source tiles
    /// counted by `source_reads`, each source tile's entries counted
    /// whole.
    pub source_entries_read: u64,
    /// For each (instance, surface tile) pair with at least one source
    /// tile: the number of the raster's edge tiles (shift (0, 0)) in the
    /// raster tile rows the moved-back pixels overlap, wholly left of the
    /// leftmost raster tile column they overlap.
    pub carry_reads: u64,
    /// "Group clips": clip keys of every group, over the whole surface. A
    /// clip's keys are the surface tiles on which an edge or span tile of
    /// its raster lands under the shift of its offset, whether or not its
    /// group has anything there.
    pub clip_keys_all: u64,
    /// Clip keys whose surface tile lies in D_T.
    pub clip_keys_damage: u64,
    /// Clip keys in D_T whose kind is edge.
    pub clip_edge_keys: u64,
    /// Clip keys in D_T whose kind is span.
    pub clip_span_keys: u64,
    /// The sum of `entries` (clip raster entries landing in the tile) over
    /// the clip edge keys in D_T.
    pub clip_entries_read: u64,
    /// Pairs (group, tile of D_T) in which the group is wanted (some
    /// instance whose chain contains it has a key in the tile) and its
    /// factor f_g (R48) is 0 at every pixel of the tile on the surface.
    pub group_tiles_skipped: u64,
    /// Wanted pairs (group, tile of D_T) whose factor is 255 at every
    /// pixel of the tile on the surface.
    pub group_tiles_passed: u64,
    /// Wanted pairs (group, tile of D_T) that are neither skipped nor
    /// passed: the tile needs a buffer for the group.
    pub group_tiles_isolated: u64,
    /// The pairs counted in `group_tiles_isolated` in which some pixel of
    /// the tile on the surface has 0 < f_g < 255: the tile needs the
    /// group's buffer at that pixel, not only a choice between 0 and 255.
    pub group_tiles_partial: u64,
    /// Keys in D_T whose instance has, in its chain, a group that is
    /// skipped in the key's tile.
    pub keys_skipped: u64,
    /// The largest number, over the keys in D_T, of groups in the key's
    /// instance's chain that are isolated in the key's tile; 0 when there
    /// is none.
    pub max_levels: u64,
}

/// `COUNTERS.md` "Group clips": how a group's factor f_g (R48) behaves
/// over the pixels of one surface tile that are on the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupTile {
    /// f_g is 0 at every pixel: nothing of the group is drawn there.
    Skipped,
    /// f_g is 255 at every pixel: the group is passed through.
    Passed,
    /// Otherwise: the tile needs a buffer for the group. `partial` is
    /// whether some pixel has 0 < f_g < 255.
    Isolated { partial: bool },
}

/// The kind of a raster tile that holds a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The tile contains at least one entry.
    Edge,
    /// The tile contains no entry, and a pixel with V ≠ 0 that has an
    /// entry to its right in its row.
    Span,
}

/// A raster tile that is an edge or a span tile, with the number of the
/// raster's entries in it (0 for a span tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyTile {
    pub(crate) kind: Kind,
    pub(crate) entries: u64,
}

/// A raster's edge and span tiles for one tile size and shift, keyed by
/// (tile row, tile column) so that each tile row's tiles are consecutive
/// and in ascending column. Tiles that are neither are absent.
pub(crate) type TileMap = BTreeMap<(i64, i64), KeyTile>;

/// `COUNTERS.md` "Per raster": the edge and span tiles of the raster whose
/// rows are `rows` ([`coverage::rows`]) for tile size `t` and shift
/// (`sx`, `sy`): raster pixel (i, j) is in tile (⌊(i + sx)/t⌋,
/// ⌊(j + sy)/t⌋).
pub(crate) fn tile_map(rows: &[(i32, Row)], t: i64, sx: i64, sy: i64) -> TileMap {
    let mut map = TileMap::new();
    // Edge tiles: every entry's tile, with its entries counted.
    for (j, entries) in rows {
        let ty = floor_div(i64::from(*j) + sy, t);
        for e in entries {
            let tx = floor_div(i64::from(e.i) + sx, t);
            map.entry((ty, tx))
                .or_insert(KeyTile {
                    kind: Kind::Edge,
                    entries: 0,
                })
                .entries += 1;
        }
    }
    // Span tiles. Left of a row's first entry V is 0 (R31), and right of
    // its last entry no entry lies to the right, so the pixels to look at
    // are those between two consecutive entries a and b of the row. Such
    // a pixel has area 0, so R31 gives it V = 64·(the sum of the covers of
    // the row's entries up to a): one value for the whole gap. Entries'
    // own pixels lie in edge tiles. A row without entries has V = 0.
    for (j, entries) in rows {
        let ty = floor_div(i64::from(*j) + sy, t);
        let mut left = 0i64;
        for pair in entries.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            left += a.cover;
            if left == 0 || b.i - a.i < 2 {
                continue;
            }
            let tx0 = floor_div(i64::from(a.i) + 1 + sx, t);
            let tx1 = floor_div(i64::from(b.i) - 1 + sx, t);
            for tx in tx0..=tx1 {
                map.entry((ty, tx)).or_insert(KeyTile {
                    kind: Kind::Span,
                    entries: 0,
                });
            }
        }
    }
    map
}

/// The edge and span tile counts of a tile map.
pub(crate) fn tile_counts(map: &TileMap) -> TileCounts {
    let mut c = TileCounts::default();
    for tile in map.values() {
        match tile.kind {
            Kind::Edge => c.edge_tiles += 1,
            Kind::Span => c.span_tiles += 1,
        }
    }
    c
}

/// An offset d split by tile size t into (⌊d/t⌋, d mod t), the remainder
/// non-negative: d = t·q + s with 0 ≤ s < t. Raster tile c under shift s
/// lands on surface tile c + q, since ⌊(i + d)/t⌋ = ⌊(i + s)/t⌋ + q.
pub(crate) fn split_offset(d: i32, t: i64) -> (i64, i64) {
    let d = i64::from(d);
    let q = floor_div(d, t);
    (q, d - t * q)
}

/// The tiles of size t that meet the pixel range [lo, hi), as the
/// inclusive range of tile indices, or `None` when the range is empty.
pub(crate) fn tiles_meeting(lo: i64, hi: i64, t: i64) -> Option<(i64, i64)> {
    (lo < hi).then(|| (floor_div(lo, t), floor_div(hi - 1, t)))
}

/// The instance's clip, cut to the footprint of its paint if it has one,
/// intersected with the surface [0, w) × [0, h), as (x0, y0, x1, y1);
/// possibly empty.
fn visible_clip(k: &Instance, paint: Option<&Paint>, w: i64, h: i64) -> (i64, i64, i64, i64) {
    let (x0, y0, x1, y1) = painted_clip(k, paint);
    (x0.max(0), y0.max(0), x1.min(w), y1.min(h))
}

/// A raster's tiles under shift (0, 0), as render-time translation reads
/// them.
struct SourceTiles {
    map: TileMap,
    /// For each tile row with an edge tile, the columns of its edge tiles
    /// in ascending order.
    edge_columns: BTreeMap<i64, Vec<i64>>,
    /// The smallest and largest tile column and row holding a key, as
    /// (column min, column max, row min, row max); `None` when there is
    /// none.
    extent: Option<(i64, i64, i64, i64)>,
}

impl SourceTiles {
    fn new(raster: &Raster, t: i64) -> Self {
        let map = tile_map(&raster.rows, t, 0, 0);
        let mut edge_columns: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        let mut extent: Option<(i64, i64, i64, i64)> = None;
        for (&(ty, tx), tile) in &map {
            if tile.kind == Kind::Edge {
                // The map is in ascending (row, column), so each row's
                // columns arrive sorted.
                edge_columns.entry(ty).or_default().push(tx);
            }
            extent = Some(match extent {
                None => (tx, tx, ty, ty),
                Some((c0, c1, r0, r1)) => (c0.min(tx), c1.max(tx), r0.min(ty), r1.max(ty)),
            });
        }
        Self {
            map,
            edge_columns,
            extent,
        }
    }
}

/// The surface tile grid: the tiles of size t that meet [0, w) × [0, h),
/// one slot per tile, row-major.
struct Grid {
    columns: i64,
    rows: i64,
}

impl Grid {
    fn index(&self, tx: i64, ty: i64) -> usize {
        debug_assert!((0..self.columns).contains(&tx) && (0..self.rows).contains(&ty));
        (ty * self.columns + tx) as usize
    }
}

/// `COUNTERS.md` "Per frame", "Render-time translation" and "Group
/// clips" for a valid frame whose rasters, of instances and of group
/// clips, are all in `rasters`, with `damage` in place of the frame's
/// damage list.
pub(crate) fn frame_counts(
    rasters: &BTreeMap<RasterId, Raster>,
    frame: &Frame,
    damage: &[Rect],
    tile: TileSize,
) -> FrameCounts {
    let t = i64::from(tile.pixels());
    let (w, h) = (i64::from(frame.size.width), i64::from(frame.size.height));
    let grid = Grid {
        columns: (w + t - 1) / t,
        rows: (h + t - 1) / t,
    };
    let cells = (grid.columns * grid.rows) as usize;

    // R43: D_T. The grown rectangles start on tile lines and are clipped
    // to the surface, so a tile meets D_T iff it meets one of them.
    let grown = grow_damage(damage, tile, frame.size);
    let mut in_damage = vec![false; cells];
    for r in &grown {
        let (tx0, tx1) = tiles_meeting(r.x0.into(), r.x1.into(), t).expect("grown is not empty");
        let (ty0, ty1) = tiles_meeting(r.y0.into(), r.y1.into(), t).expect("grown is not empty");
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                in_damage[grid.index(tx, ty)] = true;
            }
        }
    }

    let mut c = FrameCounts::default();
    let mut keys_per_tile = vec![0u64; cells];
    // Tile maps are the same for every instance of one raster at one
    // shift; they are built once per frame.
    let mut shifted: BTreeMap<(RasterId, i64, i64), TileMap> = BTreeMap::new();
    let mut sources: BTreeMap<RasterId, SourceTiles> = BTreeMap::new();
    let mut chain = Vec::new();
    let mut values = Vec::new();
    // "Group clips": the wanted pairs (group, cell of D_T) met so far, each
    // with its case. A pair is counted when it is first met.
    let mut group_tiles: HashMap<(u32, usize), GroupTile> = HashMap::new();

    // R14: the paints are in increasing instance order.
    let mut paints = frame.paints.iter().peekable();

    for (index, k) in frame.instances.iter().enumerate() {
        let raster = &rasters[&k.raster];
        let (qx, sx) = split_offset(k.dx, t);
        let (qy, sy) = split_offset(k.dy, t);
        let paint = paints.next_if(|p| p.instance as usize == index);
        let clip = visible_clip(k, paint, w, h);
        let (cx0, cy0, cx1, cy1) = clip;
        let clip_tiles = tiles_meeting(cx0, cx1, t).zip(tiles_meeting(cy0, cy1, t));
        // R40 step 2: when instance k is composited the open groups are
        // its chain.
        frame.chain_into(k.group, &mut chain);

        // Place: the raster's tiles under the shift (dx mod T, dy mod T),
        // moved to the surface, that meet the clip within the surface.
        let map = shifted
            .entry((k.raster, sx, sy))
            .or_insert_with(|| tile_map(&raster.rows, t, sx, sy));
        let (mut any_key, mut any_damage_key) = (false, false);
        if let Some(((ctx0, ctx1), (cty0, cty1))) = clip_tiles {
            // As COUNTERS.md says, a key's kind is decided before the clip
            // (a clipped edge tile is still an edge tile), and its
            // `entries` are all the raster's entries in the tile, also
            // counted before the clip.
            for (&(rty, rtx), key) in map.iter() {
                let (tx, ty) = (rtx + qx, rty + qy);
                if !(ctx0..=ctx1).contains(&tx) || !(cty0..=cty1).contains(&ty) {
                    continue;
                }
                c.keys_all += 1;
                any_key = true;
                let cell = grid.index(tx, ty);
                if !in_damage[cell] {
                    continue;
                }
                c.keys_damage += 1;
                any_damage_key = true;
                keys_per_tile[cell] += 1;
                match key.kind {
                    Kind::Edge => {
                        c.edge_keys += 1;
                        c.entries_read += key.entries;
                    }
                    Kind::Span => c.span_keys += 1,
                }
                // "Group clips": every group of the chain is wanted in this
                // tile.
                let (mut skipped, mut levels) = (false, 0u64);
                for &g in &chain {
                    let case = match group_tiles.entry((g, cell)) {
                        hash_map::Entry::Occupied(e) => *e.get(),
                        hash_map::Entry::Vacant(e) => {
                            let case =
                                group_tile(rasters, frame, g, (tx, ty), t, (w, h), &mut values);
                            match case {
                                GroupTile::Skipped => c.group_tiles_skipped += 1,
                                GroupTile::Passed => c.group_tiles_passed += 1,
                                GroupTile::Isolated { partial } => {
                                    c.group_tiles_isolated += 1;
                                    c.group_tiles_partial += u64::from(partial);
                                }
                            }
                            *e.insert(case)
                        }
                    };
                    match case {
                        GroupTile::Skipped => skipped = true,
                        GroupTile::Passed => {}
                        GroupTile::Isolated { .. } => levels += 1,
                    }
                }
                c.keys_skipped += u64::from(skipped);
                c.max_levels = c.max_levels.max(levels);
            }
        }
        c.instances_all += u64::from(any_key);
        c.instances_damage += u64::from(any_damage_key);
        if any_damage_key {
            c.max_depth = c.max_depth.max(chain.len() as u64);
        }

        c.blends += blends(raster, k, clip, t, &grid, &in_damage, &mut values);

        if let Some(((ctx0, ctx1), (cty0, cty1))) = clip_tiles {
            let src = sources
                .entry(k.raster)
                .or_insert_with(|| SourceTiles::new(raster, t));
            translation(
                src,
                k,
                t,
                (w, h),
                (ctx0, ctx1, cty0, cty1),
                &grid,
                &in_damage,
                &mut c,
            );
        }
    }

    // "Group clips": a clip's keys are placed as an instance of its raster
    // at its offset whose clip rectangle covers the surface would be.
    for group in &frame.groups {
        let Some(clip) = group.clip else {
            continue;
        };
        let raster = &rasters[&clip.raster];
        let (qx, sx) = split_offset(clip.dx, t);
        let (qy, sy) = split_offset(clip.dy, t);
        let map = shifted
            .entry((clip.raster, sx, sy))
            .or_insert_with(|| tile_map(&raster.rows, t, sx, sy));
        for (&(rty, rtx), key) in map.iter() {
            let (tx, ty) = (rtx + qx, rty + qy);
            if !(0..grid.columns).contains(&tx) || !(0..grid.rows).contains(&ty) {
                continue;
            }
            c.clip_keys_all += 1;
            if !in_damage[grid.index(tx, ty)] {
                continue;
            }
            c.clip_keys_damage += 1;
            match key.kind {
                Kind::Edge => {
                    c.clip_edge_keys += 1;
                    c.clip_entries_read += key.entries;
                }
                Kind::Span => c.clip_span_keys += 1,
            }
        }
    }

    c.sorted_all = c.keys_all;
    c.sorted_damage = c.keys_damage;
    let mut histogram = vec![0u64; 1];
    for (cell, &n) in keys_per_tile.iter().enumerate() {
        if !in_damage[cell] {
            continue;
        }
        c.tiles += 1;
        let n = n as usize;
        if histogram.len() <= n {
            histogram.resize(n + 1, 0);
        }
        histogram[n] += 1;
    }
    c.max_keys_per_tile = (histogram.len() - 1) as u64;
    c.tiles_touched = c.tiles - histogram[0];
    c.keys_per_tile = histogram;
    c
}

/// `COUNTERS.md` "Group clips": the case of group `g` in surface tile
/// (`tx`, `ty`) of size `t`, from its factor f_g = div255(c_g·o_g) (R48)
/// at the tile's pixels on the surface of `w` × `h`. `values` is scratch
/// space for one row of R31's values.
fn group_tile(
    rasters: &BTreeMap<RasterId, Raster>,
    frame: &Frame,
    g: u32,
    (tx, ty): (i64, i64),
    t: i64,
    (w, h): (i64, i64),
    values: &mut Vec<i64>,
) -> GroupTile {
    let group = frame.group(g).expect("a chain's group exists");
    let o = group.opacity;
    let Some(clip) = group.clip else {
        // R48: without a clip c_g = 255, so f_g = o_g at every pixel.
        return match o {
            0 => GroupTile::Skipped,
            255 => GroupTile::Passed,
            _ => GroupTile::Isolated { partial: true },
        };
    };
    let raster = &rasters[&clip.raster];
    let (dx, dy) = (i64::from(clip.dx), i64::from(clip.dy));
    let (x0, x1) = (t * tx, (t * tx + t).min(w));
    let (y0, y1) = (t * ty, (t * ty + t).min(h));
    // R48: surface pixel (x, y) shows clip raster pixel (x − dx, y − dy).
    // Within R7 the raster columns of surface pixels fit in i32.
    let i0 = i32::try_from(x0 - dx).expect("raster column fits in i32");
    let i1 = i32::try_from(x1 - dx).expect("raster column fits in i32");
    let (mut all_zero, mut all_full, mut partial) = (true, true, false);
    for y in y0..y1 {
        let row = i32::try_from(y - dy).ok().and_then(|j| {
            raster
                .rows
                .binary_search_by_key(&j, |(row, _)| *row)
                .ok()
                .map(|n| &raster.rows[n].1)
        });
        match row {
            // A row without entries has V = 0 (R31), so c_g = 0 and
            // f_g = div255(0) = 0 along it.
            None => all_full = false,
            Some(entries) => {
                coverage::row_values_into(entries, i0, i1, values);
                for &v in values.iter() {
                    let c = coverage::coverage(v, raster.rule);
                    let f = group_factor_at(c, o);
                    all_zero &= f == 0;
                    all_full &= f == 255;
                    partial |= f != 0 && f != 255;
                }
            }
        }
        // A partial pixel decides both the case and `partial`; without
        // one, the rest of the tile may still hold one.
        if partial {
            return GroupTile::Isolated { partial };
        }
    }
    if all_zero {
        GroupTile::Skipped
    } else if all_full {
        GroupTile::Passed
    } else {
        GroupTile::Isolated { partial }
    }
}

/// `COUNTERS.md` "Render-time translation" for instance `k`: adds its
/// `source_reads`, `source_entries_read` and `carry_reads` to `c`. The
/// surface tiles considered are those of D_T that meet the clip within
/// the surface, whose tile ranges are `clip_tiles` = (column min, column
/// max, row min, row max). A tile's pixels are its pixels on the
/// surface.
#[allow(clippy::too_many_arguments)]
fn translation(
    src: &SourceTiles,
    k: &Instance,
    t: i64,
    (w, h): (i64, i64),
    (ctx0, ctx1, cty0, cty1): (i64, i64, i64, i64),
    grid: &Grid,
    in_damage: &[bool],
    c: &mut FrameCounts,
) {
    let Some((kc0, kc1, kr0, kr1)) = src.extent else {
        return;
    };
    let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
    // Only surface tiles whose moved-back pixels overlap the raster's key
    // tiles can have a source tile; the others add nothing. Those pixels
    // span raster columns [t·kc0, t·kc1 + t), surface columns that plus
    // dx; likewise for rows.
    let (sx0, sx1) = tiles_meeting(t * kc0 + dx, t * kc1 + t + dx, t).expect("one tile wide");
    let (sy0, sy1) = tiles_meeting(t * kr0 + dy, t * kr1 + t + dy, t).expect("one tile high");
    for ty in sy0.max(cty0)..=sy1.min(cty1) {
        // The tile's pixel rows on the surface, moved back by dy, and the
        // raster tile rows they overlap.
        let (r0, r1) = tiles_meeting(t * ty - dy, (t * ty + t).min(h) - dy, t)
            .expect("a surface tile has a pixel");
        for tx in sx0.max(ctx0)..=sx1.min(ctx1) {
            if !in_damage[grid.index(tx, ty)] {
                continue;
            }
            let (c0, c1) = tiles_meeting(t * tx - dx, (t * tx + t).min(w) - dx, t)
                .expect("a surface tile has a pixel");
            let mut reads = 0;
            for row in r0..=r1 {
                for (_, key) in src.map.range((row, c0)..=(row, c1)) {
                    reads += 1;
                    if key.kind == Kind::Edge {
                        c.source_entries_read += key.entries;
                    }
                }
            }
            if reads == 0 {
                continue;
            }
            c.source_reads += reads;
            for row in r0..=r1 {
                if let Some(columns) = src.edge_columns.get(&row) {
                    c.carry_reads += columns.partition_point(|&col| col < c0) as u64;
                }
            }
        }
    }
}

/// `COUNTERS.md` `blends` for instance `k`, whose [`visible_clip`] is
/// (x0, y0, x1, y1): the pixels of D_T where the instance's coverage (R37)
/// is not 0. D_T is a union of tiles cut to the surface, so a surface
/// pixel is in it iff its tile is (`in_damage`). `values` is scratch space
/// for one row of R31's values.
fn blends(
    raster: &Raster,
    k: &Instance,
    (x0, y0, x1, y1): (i64, i64, i64, i64),
    t: i64,
    grid: &Grid,
    in_damage: &[bool],
    values: &mut Vec<i64>,
) -> u64 {
    let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
    // R37: coverage is 0 outside the clip; D_T lies inside the surface.
    if x0 >= x1 || y0 >= y1 {
        return 0;
    }
    let mut n = 0;
    for (j, entries) in &raster.rows {
        let y = i64::from(*j) + dy;
        if y < y0 || y >= y1 {
            continue;
        }
        let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
            continue;
        };
        // R31: V is 0 left of the row's first entry, and right of its last
        // it is 64 times the row's cover sum, constant out to the clip.
        // Coverage 0 adds no blend, so only [first, last] and, when the
        // sum is not 0, the pixels right of it can.
        let sum: i64 = entries.iter().map(|e| e.cover).sum();
        let lo = x0.max(i64::from(first.i) + dx);
        let hi = if sum == 0 {
            x1.min(i64::from(last.i) + 1 + dx)
        } else {
            x1
        };
        if lo >= hi {
            continue;
        }
        // Within R7 raster columns fit in i32.
        let i0 = i32::try_from(lo - dx).expect("raster column fits in i32");
        let i1 = i32::try_from(hi - dx).expect("raster column fits in i32");
        coverage::row_values_into(entries, i0, i1, values);
        for (x, &v) in (lo..hi).zip(values.iter()) {
            let cell = grid.index(floor_div(x, t), floor_div(y, t));
            if in_damage[cell] && coverage::coverage(v, raster.rule) != 0 {
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CpuRenderer;
    use std::collections::BTreeSet;

    use spinext_core::{
        Color, Error, FillRule, Group, PreparedFill, Renderer, Segment, SurfaceSize,
        in_written_set, prepare,
    };
    use spinext_testkit::rng::Rng;

    /// `tile_map()` computed pixel by pixel straight from the definition:
    /// every pixel of every row from the row's first entry to its last,
    /// with V from R31.
    fn tile_map_per_pixel(rows: &[(i32, Row)], t: i64, sx: i64, sy: i64) -> TileMap {
        let mut map = TileMap::new();
        for (j, entries) in rows {
            let ty = floor_div(i64::from(*j) + sy, t);
            for e in entries {
                let tx = floor_div(i64::from(e.i) + sx, t);
                map.entry((ty, tx))
                    .or_insert(KeyTile {
                        kind: Kind::Edge,
                        entries: 0,
                    })
                    .entries += 1;
            }
        }
        let mut values = Vec::new();
        for (j, entries) in rows {
            let (first, last) = (entries[0].i, entries[entries.len() - 1].i);
            let ty = floor_div(i64::from(*j) + sy, t);
            coverage::row_values_into(entries, first, last, &mut values);
            for (i, &v) in (first..last).zip(&values) {
                // Every pixel left of `last` has an entry to its right.
                if v != 0 {
                    let tx = floor_div(i64::from(i) + sx, t);
                    map.entry((ty, tx)).or_insert(KeyTile {
                        kind: Kind::Span,
                        entries: 0,
                    });
                }
            }
        }
        map
    }

    fn fill(segments: Vec<Segment>) -> PreparedFill {
        PreparedFill {
            segments,
            rule: FillRule::NonZero,
        }
    }

    /// The clockwise rectangle [x0, x1) × [y0, y1) in pixels.
    fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
        rect_subpixels(x0 * 32, y0 * 32, x1 * 32, y1 * 32)
    }

    /// The clockwise rectangle [x0, x1) × [y0, y1) in subpixels.
    fn rect_subpixels(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
        vec![
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ]
    }

    #[test]
    fn span_tiles_by_gap_equal_span_tiles_by_pixel() {
        // Generated scenes' fills, a fixture of every raster test case,
        // and hand-built fills that are not closed or whose covers cancel
        // inside a row, at every tile size and a spread of shifts.
        let mut r = CpuRenderer::new();
        let mut fills: Vec<PreparedFill> = Vec::new();
        for seed in [1, 2, 3, 5, 8] {
            let scene = spinext_testkit::generate::scene(seed, SurfaceSize::new(64, 48));
            fills.extend(scene.fills.values().map(|f| prepare(f).unwrap()));
        }
        fills.extend(
            spinext_testkit::fixtures::raster_cases()
                .iter()
                .map(|c| c.fill.clone()),
        );
        fills.push(fill(vec![Segment::new(5, 70, 5, 0)]));
        fills.push(fill(
            [
                rect(-9, -3, 3, 2),
                rect(-5, -2, 1, 1)
                    .into_iter()
                    .rev()
                    .map(Segment::reversed)
                    .collect(),
            ]
            .concat(),
        ));
        let mut checked = 0;
        for f in fills {
            let id = r.rasterize(&f).unwrap();
            let rows = &r.rasters[&id].rows;
            for tile in TileSize::ALL {
                let t = i64::from(tile.pixels());
                for (sx, sy) in [(0, 0), (1, 2), (t - 1, 3), (t / 2, t - 1)] {
                    assert_eq!(
                        tile_map(rows, t, sx, sy),
                        tile_map_per_pixel(rows, t, sx, sy),
                        "{f:?} {tile:?} ({sx}, {sy})"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 100);
    }

    /// A raster as `COUNTERS.md` reads it, pixel by pixel.
    struct PixelRaster {
        /// The entries (R29): (j, i) to (cover, area).
        value: BTreeMap<(i64, i64), (i64, i64)>,
        rule: FillRule,
    }

    impl PixelRaster {
        fn new(raster: &Raster) -> Self {
            let value = raster
                .value
                .iter()
                .map(|(i, j, cover, area)| ((i64::from(j), i64::from(i)), (cover, area)))
                .collect();
            Self {
                value,
                rule: raster.rule,
            }
        }

        /// R31: V(i, j) = 64·Σ_{i' ≤ i} cover(i', j) − area(i, j).
        fn v(&self, i: i64, j: i64) -> i64 {
            let covers: i64 = self
                .value
                .range((j, i64::MIN)..=(j, i))
                .map(|(_, &(cover, _))| cover)
                .sum();
            64 * covers - self.value.get(&(j, i)).map_or(0, |&(_, area)| area)
        }

        /// Whether row j has an entry right of column i.
        fn entry_right_of(&self, i: i64, j: i64) -> bool {
            self.value
                .range((j, i + 1)..=(j, i64::MAX))
                .next()
                .is_some()
        }

        /// The kind of the tile of raster pixels [i0, i0 + t) × [j0, j0 + t)
        /// and the number of entries in it, or `None` when it is neither an
        /// edge nor a span tile.
        fn tile(&self, i0: i64, j0: i64, t: i64) -> Option<(Kind, u64)> {
            let pixels = || (j0..j0 + t).flat_map(move |j| (i0..i0 + t).map(move |i| (i, j)));
            let entries = pixels()
                .filter(|&(i, j)| self.value.contains_key(&(j, i)))
                .count() as u64;
            if entries > 0 {
                return Some((Kind::Edge, entries));
            }
            pixels()
                .any(|(i, j)| self.v(i, j) != 0 && self.entry_right_of(i, j))
                .then_some((Kind::Span, 0))
        }
    }

    /// `COUNTERS.md` "Per frame" and "Render-time translation" computed
    /// from the definitions, pixel by pixel: every surface tile is tested
    /// against every instance, and D_T and the clip pixel by pixel.
    fn frame_counts_per_pixel(
        rasters: &BTreeMap<RasterId, PixelRaster>,
        frame: &Frame,
        damage: &[Rect],
        tile: TileSize,
    ) -> FrameCounts {
        let t = i64::from(tile.pixels());
        let (w, h) = (i64::from(frame.size.width), i64::from(frame.size.height));
        let in_d = |x: i64, y: i64| in_written_set(damage, tile, frame.size, x as i32, y as i32);
        // Every surface tile meeting the surface, with its pixels on the
        // surface as [x0, x1) × [y0, y1).
        let mut tiles = Vec::new();
        for ty in 0..(h + t - 1) / t {
            for tx in 0..(w + t - 1) / t {
                tiles.push((
                    tx,
                    ty,
                    t * tx,
                    t * ty,
                    (t * tx + t).min(w),
                    (t * ty + t).min(h),
                ));
            }
        }
        let pixels_of = |&(_, _, x0, y0, x1, y1): &(i64, i64, i64, i64, i64, i64)| {
            (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (x, y)))
        };
        let in_dt: Vec<bool> = tiles
            .iter()
            .map(|p| pixels_of(p).any(|(x, y)| in_d(x, y)))
            .collect();

        let mut c = FrameCounts::default();
        let mut keys_on = vec![0u64; tiles.len()];
        for k in &frame.instances {
            let r = &rasters[&k.raster];
            let (dx, dy) = (i64::from(k.dx), i64::from(k.dy));
            let in_clip = |x: i64, y: i64| {
                (i64::from(k.clip.x0)..i64::from(k.clip.x1)).contains(&x)
                    && (i64::from(k.clip.y0)..i64::from(k.clip.y1)).contains(&y)
            };
            // The raster's edge tiles under shift (0, 0).
            let edge_tiles: BTreeSet<(i64, i64)> = r
                .value
                .keys()
                .map(|&(j, i)| (floor_div(j, t), floor_div(i, t)))
                .collect();
            let (mut any_key, mut any_damage_key) = (false, false);
            for (n, p) in tiles.iter().enumerate() {
                let &(tx, ty, ..) = p;
                if !pixels_of(p).any(|(x, y)| in_clip(x, y)) {
                    continue;
                }
                // The raster tile that lands on (tx, ty) under the shift
                // (dx mod T, dy mod T) holds the raster pixels of the whole
                // surface tile moved back by the offset.
                if let Some((kind, entries)) = r.tile(t * tx - dx, t * ty - dy, t) {
                    c.keys_all += 1;
                    any_key = true;
                    if in_dt[n] {
                        c.keys_damage += 1;
                        any_damage_key = true;
                        keys_on[n] += 1;
                        match kind {
                            Kind::Edge => {
                                c.edge_keys += 1;
                                c.entries_read += entries;
                            }
                            Kind::Span => c.span_keys += 1,
                        }
                    }
                }
                if !in_dt[n] {
                    continue;
                }
                // Render-time translation: the raster tiles (shift (0, 0))
                // the tile's surface pixels moved back by the offset overlap,
                // as (row, column).
                let overlapped: BTreeSet<(i64, i64)> = pixels_of(p)
                    .map(|(x, y)| (floor_div(y - dy, t), floor_div(x - dx, t)))
                    .collect();
                let sources: Vec<(Kind, u64)> = overlapped
                    .iter()
                    .filter_map(|&(ry, rx)| r.tile(t * rx, t * ry, t))
                    .collect();
                if sources.is_empty() {
                    continue;
                }
                c.source_reads += sources.len() as u64;
                c.source_entries_read += sources
                    .iter()
                    .filter(|s| s.0 == Kind::Edge)
                    .map(|s| s.1)
                    .sum::<u64>();
                let leftmost = overlapped.iter().map(|o| o.1).min().expect("a pixel");
                let rows: BTreeSet<i64> = overlapped.iter().map(|o| o.0).collect();
                c.carry_reads += edge_tiles
                    .iter()
                    .filter(|&&(ry, rx)| rows.contains(&ry) && rx < leftmost)
                    .count() as u64;
            }
            c.instances_all += u64::from(any_key);
            c.instances_damage += u64::from(any_damage_key);
            if any_damage_key {
                c.max_depth = c.max_depth.max(frame.chain(k.group).len() as u64);
            }
            for y in 0..h {
                for x in 0..w {
                    if in_d(x, y)
                        && in_clip(x, y)
                        && coverage::coverage(r.v(x - dx, y - dy), r.rule) != 0
                    {
                        c.blends += 1;
                    }
                }
            }
        }
        c.sorted_all = c.keys_all;
        c.sorted_damage = c.keys_damage;
        let max = (0..tiles.len())
            .filter(|&n| in_dt[n])
            .map(|n| keys_on[n])
            .max()
            .unwrap_or(0);
        c.keys_per_tile = vec![0; max as usize + 1];
        for n in (0..tiles.len()).filter(|&n| in_dt[n]) {
            c.tiles += 1;
            c.tiles_touched += u64::from(keys_on[n] > 0);
            c.keys_per_tile[keys_on[n] as usize] += 1;
        }
        c.max_keys_per_tile = max;
        c
    }

    /// A random prepared fill: a ring (two rectangles wound opposite ways,
    /// leaving a hole) or a few polygons, small or large, at a random
    /// place that may be negative; one in six drops its last segment, so
    /// that it is not closed.
    fn random_fill(g: &mut Rng) -> PreparedFill {
        let rule = if g.below(2) == 0 {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let mut segments = Vec::new();
        if g.below(3) == 0 {
            let (x0, y0) = (g.range(-8 * 32, 30 * 32), g.range(-8 * 32, 30 * 32));
            let (sw, sh) = (g.range(12 * 32, 36 * 32), g.range(12 * 32, 36 * 32));
            let inset = g.range(2 * 32, sw.min(sh) / 2 - 2 * 32);
            let c = |v: i64| i32::try_from(v).expect("small");
            segments.extend(rect_subpixels(c(x0), c(y0), c(x0 + sw), c(y0 + sh)));
            segments.extend(
                rect_subpixels(
                    c(x0 + inset),
                    c(y0 + inset),
                    c(x0 + sw - inset),
                    c(y0 + sh - inset),
                )
                .into_iter()
                .rev()
                .map(Segment::reversed),
            );
        } else {
            for _ in 0..g.range(1, 3) {
                let spread = if g.below(2) == 0 { 8 * 32 } else { 40 * 32 };
                let (ox, oy) = (g.range(-10 * 32, 30 * 32), g.range(-10 * 32, 30 * 32));
                let points: Vec<(i32, i32)> = (0..g.range(3, 6))
                    .map(|_| {
                        let x = ox + g.range(0, spread);
                        let y = oy + g.range(0, spread);
                        (x as i32, y as i32)
                    })
                    .collect();
                for (n, &(x0, y0)) in points.iter().enumerate() {
                    let (x1, y1) = points[(n + 1) % points.len()];
                    segments.push(Segment::new(x0, y0, x1, y1));
                }
            }
        }
        if g.below(6) == 0 {
            segments.pop();
        }
        PreparedFill { segments, rule }
    }

    /// A random rectangle with its top-left corner in [lo, hi] and sides 0
    /// to `side`, possibly empty.
    fn random_rect(g: &mut Rng, lo: i64, hi: i64, side: i64) -> Rect {
        let (x0, y0) = (g.range(lo, hi) as i32, g.range(lo, hi) as i32);
        let (w, h) = (g.range(0, side) as i32, g.range(0, side) as i32);
        Rect::new(x0, y0, x0 + w, y0 + h)
    }

    /// `counts` with the counters of "Group clips" set to 0:
    /// [`frame_counts_per_pixel`] computes the others only.
    /// `tests/counters_clips_brute.rs` cross-checks the ones set to 0.
    fn without_group_clips(counts: FrameCounts) -> FrameCounts {
        FrameCounts {
            clip_keys_all: 0,
            clip_keys_damage: 0,
            clip_edge_keys: 0,
            clip_span_keys: 0,
            clip_entries_read: 0,
            group_tiles_skipped: 0,
            group_tiles_passed: 0,
            group_tiles_isolated: 0,
            group_tiles_partial: 0,
            keys_skipped: 0,
            max_levels: 0,
            ..counts
        }
    }

    #[test]
    fn frame_counts_match_a_per_pixel_count() {
        // Seeded random frames: rings with holes, open and closed
        // polygons under both fill rules, offsets that are negative and
        // not tile-aligned, surfaces whose sides need not be multiples of
        // T and that may be wider than a raster's extent, partial clips,
        // group chains up to depth 4, and damage that is empty, the whole
        // surface, or a few rectangles.
        let mut g = Rng::new(0x005e_edb2);
        // Frames where the deepest instance with a key in D_T has depth 3
        // or more; where D_T is not empty and a deeper instance has keys
        // only outside D_T; where D_T is empty; and where an instance with
        // a key in D_T comes after a deeper one with a key in D_T, so that
        // `max_depth` must be the largest depth and not the last one.
        let (mut deep, mut deeper_outside, mut empty, mut shallower_after) = (0, 0, 0, 0);
        for case in 0..200 {
            let mut r = CpuRenderer::new();
            let mut rasters = BTreeMap::new();
            let ids: Vec<RasterId> = (0..g.range(1, 3))
                .map(|_| {
                    let id = r.rasterize(&random_fill(&mut g)).unwrap();
                    rasters.insert(id, PixelRaster::new(&r.rasters[&id]));
                    id
                })
                .collect();
            let size = SurfaceSize::new(g.range(5, 60) as u32, g.range(5, 50) as u32);
            let mut frame = Frame::new(size, Color::TRANSPARENT);
            // Groups 1 to 4 form a chain of depth 4; group 5 is a child of
            // group 1, so its chain [1, 5] sorts after [1, 2, 3, 4].
            frame.groups = [0, 1, 2, 3, 1]
                .map(|parent| Group {
                    parent,
                    opacity: 255,
                    clip: None,
                })
                .to_vec();
            let mut instances: Vec<Instance> = (0..g.range(1, 6))
                .map(|_| Instance {
                    raster: ids[g.below(ids.len())],
                    dx: g.range(-40, 50) as i32,
                    dy: g.range(-40, 50) as i32,
                    color: Color::WHITE,
                    opacity: 255,
                    clip: if g.below(3) == 0 {
                        Rect::of_surface(size)
                    } else {
                        random_rect(&mut g, -10, 50, 50)
                    },
                    group: g.range(0, 5) as u32,
                })
                .collect();
            // R15: each group's instances are contiguous.
            instances.sort_by_key(|k| frame.chain(k.group));
            frame.instances = instances;
            frame.damage = match g.below(6) {
                0 => Vec::new(),
                1 => vec![Rect::of_surface(size)],
                _ => (0..g.range(1, 3))
                    .map(|_| random_rect(&mut g, -8, 60, 20))
                    .collect(),
            };
            for tile in TileSize::ALL {
                let got = without_group_clips(r.frame_counts(&frame, &frame.damage, tile).unwrap());
                let want = frame_counts_per_pixel(&rasters, &frame, &frame.damage, tile);
                assert_eq!(got, want, "case {case}, {tile:?}, {frame:?}");
                // Each instance's counts in a frame holding it alone.
                let alone: Vec<FrameCounts> = frame
                    .instances
                    .iter()
                    .map(|&k| {
                        let mut f = frame.clone();
                        f.instances = vec![k];
                        r.frame_counts(&f, &frame.damage, tile).unwrap()
                    })
                    .collect();
                let depth = |k: &Instance| frame.chain(k.group).len() as u64;
                deep += u64::from(want.max_depth >= 3);
                deeper_outside += u64::from(
                    want.tiles > 0
                        && frame
                            .instances
                            .iter()
                            .zip(&alone)
                            .any(|(k, c)| depth(k) > want.max_depth && c.keys_all > 0),
                );
                empty += u64::from(want.tiles == 0);
                let mut deepest_so_far = None;
                let mut after = false;
                for (k, c) in frame.instances.iter().zip(&alone) {
                    if c.keys_damage == 0 {
                        continue;
                    }
                    after |= deepest_so_far.is_some_and(|d| d > depth(k));
                    deepest_so_far = deepest_so_far.max(Some(depth(k)));
                }
                shallower_after += u64::from(after);
            }
        }
        assert!(deep > 0 && deeper_outside > 0 && empty > 0 && shallower_after > 0);
    }

    #[test]
    fn split_offset_is_floor_and_non_negative_remainder() {
        for (d, t, expected) in [
            (0, 4, (0, 0)),
            (3, 4, (0, 3)),
            (4, 4, (1, 0)),
            (-1, 4, (-1, 3)),
            (-4, 4, (-1, 0)),
            (-5, 4, (-2, 3)),
            (-1, 16, (-1, 15)),
            (-17, 8, (-3, 7)),
            (37, 16, (2, 5)),
        ] {
            assert_eq!(split_offset(d, t), expected, "d = {d}, t = {t}");
        }
        for t in [4, 8, 16] {
            for d in -40..40 {
                let (q, s) = split_offset(d, t);
                assert!((0..t).contains(&s));
                assert_eq!(t * q + s, i64::from(d));
            }
        }
    }

    #[test]
    fn tiles_meeting_a_pixel_range() {
        assert_eq!(tiles_meeting(0, 4, 4), Some((0, 0)));
        assert_eq!(tiles_meeting(0, 5, 4), Some((0, 1)));
        assert_eq!(tiles_meeting(3, 4, 4), Some((0, 0)));
        assert_eq!(tiles_meeting(-1, 0, 4), Some((-1, -1)));
        assert_eq!(tiles_meeting(-5, -3, 4), Some((-2, -1)));
        assert_eq!(tiles_meeting(-16, 16, 16), Some((-1, 0)));
        assert_eq!(tiles_meeting(4, 4, 4), None);
        assert_eq!(tiles_meeting(5, 2, 8), None);
    }

    #[test]
    fn tiles_of_a_raster_at_negative_pixels() {
        // [−3, 5) × [−6, −1) at T = 4, shift (0, 0): entries in columns
        // −3 (tile ⌊−3/4⌋ = −1) and 5 (tile 1); the gap −2..=4 lies in
        // tiles −1, 0, 1, so tile 0 is a span tile. Rows −6..=−2: tile
        // rows −2 (−6, −5) and −1 (−4..=−2). Edge 2·2, span 2·1.
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&fill(rect(-3, -6, 5, -1))).unwrap();
        assert_eq!(
            r.raster_tiles(id, TileSize::T4, 0, 0),
            Some(TileCounts {
                edge_tiles: 4,
                span_tiles: 2
            })
        );
    }

    #[test]
    fn blends_of_an_unclosed_row_reach_the_clip() {
        // One upward edge on x = 0 of row 0: entry (0, 0) = (−32, 0), and
        // R31 gives V = −2048 at every pixel of row 0 from column 0 on,
        // as the renderer draws it (`r31_unclosed_row_covers_right_of_its_
        // last_entry`). On a 10 × 4 surface with whole-surface damage that
        // is 10 blends, 4 with the clip [3, 7) × [0, 4).
        let mut r = CpuRenderer::new();
        let id = r.rasterize(&fill(vec![Segment::new(0, 32, 0, 0)])).unwrap();
        let size = SurfaceSize::new(10, 4);
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        let k = Instance {
            raster: id,
            dx: 0,
            dy: 0,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        };
        frame.instances.push(k);
        let whole = [Rect::of_surface(size)];
        let c = r.frame_counts(&frame, &whole, TileSize::T4).unwrap();
        assert_eq!(c.blends, 10);
        // The one entry makes one edge tile and nothing lies to its right.
        assert_eq!((c.keys_all, c.edge_keys), (1, 1));
        frame.instances[0].clip = Rect::new(3, 0, 7, 4);
        let c = r.frame_counts(&frame, &whole, TileSize::T4).unwrap();
        assert_eq!(c.blends, 4);
    }

    #[test]
    fn frame_counts_checks_the_damage_it_is_given() {
        // The frame's own damage is valid; the list passed in is not.
        let r = CpuRenderer::new();
        let frame = Frame::new(SurfaceSize::new(8, 8), Color::TRANSPARENT);
        let bad = [Rect::new(0, 0, 1, 1), Rect::new(i32::MIN, 0, 0, 0)];
        assert!(matches!(
            r.frame_counts(&frame, &bad, TileSize::T4),
            Err(Error::DamageOutOfRange { index: 1, .. })
        ));
        assert!(r.frame_counts(&frame, &bad[..1], TileSize::T4).is_ok());
    }

    /// Times `frame_counts()` on the multi-app scenes at T = 4 with
    /// whole-surface damage. A note, not a check: it reads the clock, so
    /// it is ignored by default.
    ///
    /// ```text
    /// cargo test --release -p spinext-cpu --lib frame_counts_timing -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "timing note; reads the wall clock"]
    fn frame_counts_timing() {
        use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
        for g in Granularity::ALL {
            let mut app = MultiApp::new(Config {
                granularity: g,
                ..Config::default()
            })
            .expect("synthetic glyphs need no font file");
            let (desc, _) = app.scene();
            let mut r = CpuRenderer::new();
            let rasters = desc
                .fills
                .iter()
                .map(|(&id, f)| (id, r.rasterize(&prepare(f).unwrap()).unwrap()))
                .collect();
            let frame = desc.to_frame(&rasters).unwrap();
            let damage = [Rect::of_surface(frame.size)];
            let start = std::time::Instant::now();
            let c = r.frame_counts(&frame, &damage, TileSize::T4).unwrap();
            let elapsed = start.elapsed();
            eprintln!(
                "{g:?}: {} × {}, {} instances, keys {}, blends {}: {elapsed:?}",
                frame.size.width,
                frame.size.height,
                frame.instances.len(),
                c.keys_all,
                c.blends
            );
        }
    }
}
